// SPDX-License-Identifier: AGPL-3.0-or-later
//! The addresses, and what answers each one.

use crate::answer::{Answer, Failure, busy, finish, hold, protect, refuse};
use crate::asked::{Asked, Memory, Pace, needs_session, read_body};
use crate::company;
use crate::config::Origin;
use crate::documents;
use crate::drafts;
use crate::exports::{self, Exports};
use crate::log::Entry;
use crate::people::{self, Places};
use crate::proposals;
use crate::receipts;
use crate::records;
use crate::screens::Screens;
use crate::serve::Limits;
use crate::services::Services;
use crate::work::{NoResult, Work};
use axum::Router;
use axum::extract::Request as HttpRequest;
use axum::http::Method as HttpMethod;
use axum::middleware::map_response;
use axum::response::Response;
use axum::routing::{MethodFilter, get, on};
use open_fatura_servidor_contract::{Code, Method, Problem, Request};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use tokio::time::timeout;

/// How long before the end of the time for an answer a file is given up.
const SOONER: Duration = Duration::from_secs(1);

struct App {
    origin: Origin,
    limits: Limits,
    memory: Memory,
    /// A place for each draft that is getting here.
    arriving: Semaphore,
    places: Places,
    /// One file for each person, until it left.
    files: Places,
    exports: Arc<Exports>,
    /// For the requests without a session, and to find out if a session still works. Whoever signed in
    /// always has the other places of `work`.
    strangers: Arc<Semaphore>,
    checks: Arc<Semaphore>,
    work: Arc<Work>,
    services: Arc<Services>,
}

/// Every request of the contract, `/health` and the screens. There is no `/api` yet, and when there is,
/// it never issues or cancels.
pub(crate) fn router(
    origin: Origin,
    screens: Screens,
    limits: Limits,
    work: Arc<Work>,
    services: Arc<Services>,
) -> Router {
    let app = Arc::new(App {
        origin,
        memory: Memory::new(limits.bodies, limits.room),
        arriving: Semaphore::new(limits.arriving),
        places: Places::new(limits.person, limits.room),
        files: Places::new(1, limits.room),
        exports: Arc::new(Exports::new(&limits)),
        strangers: Arc::new(Semaphore::new(limits.strangers)),
        checks: Arc::new(Semaphore::new(limits.checks)),
        limits,
        work,
        services,
    });
    let mut router = Router::new();
    for &request in Request::ALL {
        let spec = request.spec();
        let method = match spec.method {
            Method::Get => MethodFilter::GET,
            Method::Post => MethodFilter::POST,
            Method::Put => MethodFilter::PUT,
            Method::Delete => MethodFilter::DELETE,
        };
        let app = Arc::clone(&app);
        let handler = move |http| handle(app, request, http);
        router = router.route(spec.path, on(method, handler));
    }
    let screens = Arc::new(screens);
    router
        // Only that the program is running. If it also asked the database, whoever watches it would
        // start it again for nothing.
        .route("/health", get(async || "ok"))
        .method_not_allowed_fallback(async || refuse(&Code::NotFound.into()))
        .fallback(async move |http: HttpRequest| {
            let path = http.uri().path();
            let is_program = ["/app", "/api"]
                .iter()
                .filter_map(|it| path.strip_prefix(it))
                .any(|rest| rest.is_empty() || rest.starts_with('/'));
            let reads = [HttpMethod::GET, HttpMethod::HEAD].contains(http.method());
            if is_program || !reads {
                return refuse(&Code::NotFound.into());
            }
            screens.get(path)
        })
        .layer(map_response(|mut response: Response| {
            protect(&mut response);
            std::future::ready(response)
        }))
}

async fn handle(app: Arc<App>, request: Request, http: HttpRequest) -> Response {
    let entry = Entry::new(request.spec(), &app.origin);
    let started = Instant::now();
    let (parts, body) = http.into_parts();
    let mut asked = match Asked::check(request, &parts, &app.origin) {
        Ok(asked) => app.know_who_asks(request, asked).await,
        refused => refused,
    };
    // Whoever asked waits for this and for the answer, and it's one time for both. It doesn't have the time
    // that the body takes to get here.
    let spent = started.elapsed();
    let mut place = None;
    if asked.is_ok() && matches!(request, Request::SaveDraft | Request::SaveNote) {
        match app.arriving.try_acquire() {
            Ok(free) => place = Some(free),
            Err(_) => asked = Err(busy()),
        }
    }
    let pace = match asked {
        Ok(_) => Pace::of(request, &app.limits),
        Err(_) => Pace::refused(&app.limits),
    };
    let body = read_body(body, pace, &app.memory).await;
    drop(place);
    let asked = asked.and_then(|asked| asked.with_body(request, body?));
    let kept = match asked {
        Ok(asked) => app.keep_a_place(request).await.map(|kept| (asked, kept)),
        Err(failure) => Err(failure),
    };
    let limits = app.limits;
    let (mut asked, kept) = match kept {
        Ok(kept) => kept,
        Err(failure) => return finish(&entry, Err(failure), &limits),
    };
    // The log is written inside, for when nobody is waiting any more.
    let ending = entry.clone();
    let services = Arc::clone(&app.services);
    let left = app.limits.answer.saturating_sub(spent);
    // A little sooner, so that the log says that the file was given up, and not only that nobody waits. If the
    // machine is too busy for that, whoever gives up first says it, and the other one is silent.
    let until = Instant::now() + left.saturating_sub(SOONER);
    let files = (Arc::clone(&app.exports), until);
    let task = async move {
        let _kept = kept;
        let places = std::mem::take(&mut asked.places);
        let answer = answer(&services, &files, request, asked).await;
        hold(finish(&ending, answer, &limits), places)
    };
    match app.work.run(task, left, never_ended(entry.clone())).await {
        Ok(response) => response,
        Err(why) => finish(&entry, Err(why.into()), &limits),
    }
}

impl App {
    /// Before the body, so that only someone who is signed in can send a draft, and only some at a time.
    async fn know_who_asks(&self, request: Request, mut asked: Asked) -> Result<Asked, Failure> {
        if !needs_session(request) {
            return Ok(asked);
        }
        let services = Arc::clone(&self.services);
        let session = asked.session()?.clone();
        let check = self.wait_to_check().await?;
        let task = async move {
            let _check = check;
            people::who_asks(&services.access, &session, request).await
        };
        let person = match self.work.run(task, self.limits.answer, |_| {}).await {
            // Nothing that was asked for started yet.
            Err(NoResult::TooLong) => return Err(busy().because("the session took too long")),
            person => person??,
        };
        asked.places.push(self.places.one_for(&person.login).await?);
        if request == Request::ExportSaft {
            asked.places.push(self.files.one_for(&person.login).await?);
        }
        Ok(asked)
    }

    /// These take a moment each, so the next ones wait for their turn.
    async fn wait_to_check(&self) -> Result<OwnedSemaphorePermit, Failure> {
        let check = Arc::clone(&self.checks).acquire_owned();
        match timeout(self.limits.room, check).await {
            Ok(Ok(check)) => Ok(check),
            _ => Err(busy().because("too many sessions to check")),
        }
    }

    /// Before the answer to a request without a session.
    async fn keep_a_place(
        &self,
        request: Request,
    ) -> Result<Option<OwnedSemaphorePermit>, Failure> {
        if needs_session(request) {
            return Ok(None);
        }
        // Whoever leaves signed in before, and it's as quick as looking at the session.
        if request == Request::SignOut {
            return self.wait_to_check().await.map(Some);
        }
        let place = Arc::clone(&self.strangers).try_acquire_owned();
        place
            .map(Some)
            .map_err(|_| busy().because("too many requests without a session"))
    }
}

/// Says it with the same `support_id` as the line before, which promised it. Whoever asked already has an answer.
pub(crate) fn never_ended(entry: Entry) -> impl FnOnce(NoResult) + Send + 'static {
    move |why| {
        let cause = match why {
            NoResult::Panicked => "it panicked after nobody waited",
            NoResult::TooLong | NoResult::Busy => "it never ended, and was given up",
        };
        let code = Code::InternalError;
        entry.end(Problem::from(code).status, Some(code), Some(&cause.into()));
    }
}

impl From<NoResult> for Failure {
    fn from(why: NoResult) -> Self {
        match why {
            NoResult::Busy => busy(),
            NoResult::TooLong => Self::given_up(
                "nobody waits any longer. If it goes on, another line says how it ends",
            ),
            NoResult::Panicked => Self::internal("it panicked"),
        }
    }
}

/// Without one of the requests, this doesn't compile. Never add a `_`. `files` has the places for files, and when
/// whoever asked gives up.
async fn answer(
    services: &Arc<Services>,
    files: &(Arc<Exports>, Instant),
    request: Request,
    asked: Asked,
) -> Result<Answer, Failure> {
    let Services {
        access,
        issuer,
        printing,
        ..
    } = &**services;
    match request {
        Request::SignIn => people::sign_in(access, &asked).await,
        Request::GetSession => people::get_session(access, &asked).await,
        Request::SignOut => people::sign_out(access, &asked).await,
        Request::AboutCode => people::about_code(access, &asked).await,
        Request::RedeemCode => people::redeem_code(access, &asked).await,
        Request::ChangePassword => people::change_password(access, &asked).await,
        Request::GetCompany => documents::get_company(access, &asked).await,
        Request::ChangeCompany => company::change_company(access, &asked).await,
        Request::ListPeople => company::list_people(access, &asked).await,
        Request::InvitePerson => company::invite_person(access, &asked).await,
        Request::WithdrawInvitation => company::withdraw_invitation(access, &asked).await,
        Request::ChangePerson => company::change_person(access, &asked).await,
        Request::RemovePerson => company::remove_person(access, &asked).await,
        Request::OfferRecovery => company::offer_recovery(access, &asked).await,
        Request::RequireNewPassword => company::require_new_password(access, &asked).await,
        Request::ListSeries => documents::list_series(access, &asked).await,
        Request::ListCustomers => records::list_customers(issuer, &asked).await,
        Request::GetCustomer => records::get_customer(issuer, &asked).await,
        Request::SaveCustomer => records::save_customer(issuer, &asked).await,
        Request::ListProducts => records::list_products(issuer, &asked).await,
        Request::GetProduct => records::get_product(issuer, &asked).await,
        Request::SaveProduct => records::save_product(issuer, &asked).await,
        Request::ProposeLine => proposals::propose_line(issuer, &asked).await,
        Request::ListDrafts => drafts::list_drafts(issuer, &asked).await,
        Request::GetDraft => drafts::get_draft(issuer, &asked).await,
        Request::SaveDraft => drafts::save_draft(issuer, &asked).await,
        Request::SaveNote => drafts::save_note(issuer, &asked).await,
        Request::DeleteDraft => drafts::delete_draft(issuer, &asked).await,
        Request::CheckDraft => drafts::check_draft(issuer, &asked).await,
        Request::IssueDraft => drafts::issue_draft(issuer, &asked).await,
        Request::ListDocuments => documents::list_documents(issuer, &asked).await,
        Request::GetDocument => documents::get_document(issuer, &asked).await,
        Request::PrintDocument => documents::print_document(issuer, printing, &asked).await,
        Request::GetCorrectable => documents::get_correctable(issuer, &asked).await,
        Request::CancelDocument => documents::cancel_document(issuer, &asked).await,
        Request::ExportSaft => {
            let (places, until) = files;
            exports::export_saft(services, places, *until, &asked).await
        }
        Request::CheckReceipt => receipts::check_receipt(issuer, &asked).await,
        Request::IssueReceipt => receipts::issue_receipt(issuer, &asked).await,
        Request::ListReceipts => receipts::list_receipts(issuer, &asked).await,
        Request::GetReceipt => receipts::get_receipt(issuer, &asked).await,
        Request::CancelReceipt => receipts::cancel_receipt(issuer, &asked).await,
        Request::ListOutstanding => receipts::list_outstanding(issuer, &asked).await,
        // docs/servidor-http.md has what is missing.
        Request::PrintReceipt => Err(Failure::internal("not connected yet: the PDF of receipts")),
    }
}
