// SPDX-License-Identifier: AGPL-3.0-or-later
//! The addresses, and what answers each one.

use crate::answer::{Answer, Failure, busy, finish, hold, protect, refuse};
use crate::asked::{Asked, Memory, Pace, needs_session, read_body};
use crate::companies::{Companies, NoCompany};
use crate::company;
use crate::config::Origin;
use crate::contact::Ready;
use crate::documents;
use crate::drafts;
use crate::emails;
use crate::exports::{self, Exports};
use crate::log::Entry;
use crate::people::{self, Places};
use crate::proposals;
use crate::receipts;
use crate::records;
use crate::replacements;
use crate::screens::Screens;
use crate::sending;
use crate::serve::Limits;
use crate::services::Services;
use crate::work::{NoResult, Work};
use axum::Router;
use axum::extract::Request as HttpRequest;
use axum::http::Method as HttpMethod;
use axum::middleware::map_response;
use axum::response::Response;
use axum::routing::{MethodFilter, get, on};
use open_fatura_servidor_contract::{Code, Contact, Effect, ExportSaft, Method, Problem, Request};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use tokio::time::{sleep_until, timeout};
use uuid::Uuid;

/// How long before the end of the time for an answer a file is given up.
const SOONER: Duration = Duration::from_secs(1);

struct App {
    origin: Origin,
    installation: Ready,
    limits: Limits,
    memory: Memory,
    /// A place for each draft that is getting here.
    arriving: Semaphore,
    places: Places,
    /// For each company, while it's answered and while someone comes in.
    answering_here: Places,
    arriving_here: Places,
    looked_at_here: Places,
    /// Whoever sees or leaves many companies at once waits for the slowest.
    lists: Arc<Semaphore>,
    /// The emails on their way, of each company and of all of them.
    mailing_here: Places,
    mailing: Arc<Semaphore>,
    /// One file for each person, until it left.
    files: Places,
    exports: Arc<Exports>,
    /// For the requests without a session, and to find out if a session still works. Whoever signed in
    /// always has the other places of `work`.
    strangers: Arc<Semaphore>,
    checks: Arc<Semaphore>,
    work: Arc<Work>,
    companies: Arc<Companies>,
}

/// Every request of the contract, `/health` and the screens. There is no `/api` yet, and when there is,
/// it never issues or cancels.
pub(crate) fn router(
    origin: Origin,
    screens: Screens,
    contact: Option<Contact>,
    limits: Limits,
    work: Arc<Work>,
    companies: Arc<Companies>,
) -> Router {
    let app = Arc::new(App {
        origin,
        installation: Ready::new(contact),
        memory: Memory::new(limits.bodies, limits.room),
        arriving: Semaphore::new(limits.arriving),
        places: Places::new(limits.person, limits.room),
        answering_here: Places::new(limits.company, limits.room),
        arriving_here: Places::new(limits.arriving_here, limits.room),
        looked_at_here: Places::new(limits.arriving_here, limits.room),
        lists: Arc::new(Semaphore::new(limits.lists)),
        // Whoever sends can ask again, and nobody has to wait for the mail server of someone else.
        mailing_here: Places::new(limits.mailing_of_company, Duration::ZERO),
        mailing: Arc::new(Semaphore::new(limits.mailing)),
        files: Places::new(1, limits.room),
        exports: Arc::new(Exports::new(&limits)),
        strangers: Arc::new(Semaphore::new(limits.strangers)),
        checks: Arc::new(Semaphore::new(limits.checks)),
        limits,
        work,
        companies,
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
    // Before every place and the log, because it's for when there is no room for anything else.
    if request == Request::GetInstallation {
        return match Asked::check(request, &http.into_parts().0, &app.origin) {
            Ok(_) => app.installation.answer(),
            Err(failure) => refuse(&failure.problem),
        };
    }
    let entry = Entry::new(request.spec(), &app.origin);
    let started = Instant::now();
    let (parts, body) = http.into_parts();
    let mut asked = match Asked::check(request, &parts, &app.origin) {
        Ok(asked) => match app.meet(request, &asked).await {
            Ok(()) => app.know_who_asks(request, asked).await,
            Err(failure) => Err(failure),
        },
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
        Ok(asked) => app
            .keep_a_place(request, Some(&asked))
            .await
            .map(|kept| (asked, kept)),
        Err(failure) => Err(failure),
    };
    let limits = app.limits;
    let (mut asked, kept) = match kept {
        Ok(kept) => kept,
        Err(failure) => return finish(&entry, Err(failure), &limits),
    };
    // The log is written inside, for when nobody is waiting any more.
    let ending = entry.clone();
    let companies = Arc::clone(&app.companies);
    let left = app.limits.answer.saturating_sub(spent);
    // A little sooner, so that the log says that the file was given up, and not only that nobody waits. If the
    // machine is too busy for that, whoever gives up first says it, and the other one is silent.
    let until = Instant::now() + left.saturating_sub(SOONER);
    let files = (Arc::clone(&app.exports), until);
    // Whoever makes the file may be too busy to give up, and then this is the answer. It has to say the same.
    let too_long = (request == Request::ExportSaft)
        .then(|| asked.body::<ExportSaft>().ok())
        .flatten()
        .map(|it| exports::too_long(it.month));
    let task = async move {
        let _kept = kept;
        let places = std::mem::take(&mut asked.places);
        let company = asked.company().ok();
        let answer = answer(&companies, &files, request, asked).await;
        let until = answer.as_ref().err().and_then(|it| it.until);
        doubt(&companies, company, answer.as_ref().err());
        (hold(finish(&ending, answer, &limits), places), until)
    };
    match app.work.run(task, left, never_ended(entry.clone())).await {
        Ok((response, until)) => {
            // Here nobody holds a place, not even of the ones without a session.
            if let Some(until) = until {
                sleep_until(until.into()).await;
            }
            response
        }
        Err(why) => {
            let code = too_long.filter(|_| matches!(why, NoResult::TooLong));
            let failure = Failure::from(why);
            let failure = match code {
                Some(code) => failure.saying(code),
                None => failure,
            };
            finish(&entry, Err(failure), &limits)
        }
    }
}

impl App {
    /// Outside of every place, because anyone can make up a company.
    async fn meet(&self, request: Request, asked: &Asked) -> Result<(), Failure> {
        // Without a cookie the answer is always the same, and nobody has to look for the company.
        if needs_session(request) {
            asked.session()?;
        }
        match asked.company() {
            Ok(company) => Ok(self.companies.meet(company).await?),
            Err(_) => Ok(()),
        }
    }

    /// Before the body, so that only someone who is signed in can send a draft, and only some at a time.
    async fn know_who_asks(&self, request: Request, mut asked: Asked) -> Result<Asked, Failure> {
        if !needs_session(request) {
            return Ok(asked);
        }
        let companies = Arc::clone(&self.companies);
        let session = asked.session()?.clone();
        let company = asked.company()?;
        let checks = Arc::clone(&self.checks);
        let room = self.limits.room;
        // Outside of the places that every company shares.
        let here = self.looked_at_here.one_for(&company.to_string()).await?;
        let task = async move {
            let _here = here;
            // First the connections, or whoever waits for them would keep others from being looked at.
            let services = companies.of(company).await.map_err(signed_out_of_nowhere)?;
            let _check = wait_to_check(checks, room).await?;
            // They go back before the body gets here, however long it takes.
            let person = people::who_asks(&services.access, &session, request).await;
            doubt(&companies, Some(company), person.as_ref().err());
            person
        };
        let person = match self.work.run(task, self.limits.answer, |_| {}).await {
            // Nothing that was asked for started yet.
            Err(NoResult::TooLong) => return Err(busy().because("the session took too long")),
            answer => answer??,
        };
        // The same name in another company is someone else.
        let person = format!("{company}/{}", person.login);
        asked.places.push(self.places.one_for(&person).await?);
        if request == Request::ExportSaft {
            asked.places.push(self.files.one_for(&person).await?);
        }
        Ok(asked)
    }

    /// Before the answer to a request without a session.
    async fn keep_a_place(
        &self,
        request: Request,
        asked: Option<&Asked>,
    ) -> Result<Vec<OwnedSemaphorePermit>, Failure> {
        let here = asked
            .and_then(|it| it.company().ok())
            .map(|it| it.to_string());
        if needs_session(request) {
            let Some(here) = here else {
                return Ok(Vec::new());
            };
            let mut places = Vec::new();
            // First, so that whoever has to come back later takes nothing from the others.
            if [Request::SendDocument, Request::SendReceipt].contains(&request) {
                let too_many = |_| busy().because("too many emails on their way");
                places.push(self.mailing_here.one_for(&here).await.map_err(too_many)?);
                let place = Arc::clone(&self.mailing).try_acquire_owned();
                places.push(place.map_err(|_| busy().because("too many emails on their way"))?);
            }
            places.push(self.answering_here.one_for(&here).await?);
            return Ok(places);
        }
        let mut places = Vec::new();
        if let Some(here) = here {
            places.push(self.arriving_here.one_for(&here).await?);
        }
        let has_sessions = matches!(request, Request::ListSessions | Request::SignOutOfAll)
            && asked.is_some_and(|it| !it.open.is_empty());
        // Whoever leaves signed in before, and it's as quick as looking at the session.
        if request == Request::SignOut || has_sessions {
            let from = if has_sessions {
                &self.lists
            } else {
                &self.checks
            };
            places.push(wait_to_check(Arc::clone(from), self.limits.room).await?);
            return Ok(places);
        }
        let place = Arc::clone(&self.strangers).try_acquire_owned();
        places.push(place.map_err(|_| busy().because("too many requests without a session"))?);
        Ok(places)
    }
}

/// Looking at a session takes a moment, so the next ones wait for their turn.
async fn wait_to_check(
    checks: Arc<Semaphore>,
    room: Duration,
) -> Result<OwnedSemaphorePermit, Failure> {
    match timeout(room, checks.acquire_owned()).await {
        Ok(Ok(check)) => Ok(check),
        _ => Err(busy().because("too many sessions to check")),
    }
}

/// It can be asked again, but maybe it never works: the next look at the databases finds out.
fn doubt(companies: &Companies, company: Option<Uuid>, failure: Option<&Failure>) {
    if let (Some(company), Some(failure)) = (company, failure)
        && [Code::TryAgain, Code::CompanyUnavailable].contains(&failure.problem.code)
    {
        companies.doubt(company);
    }
}

/// Nobody can have a session in a company that doesn't exist.
fn signed_out_of_nowhere(why: NoCompany) -> Failure {
    match why {
        NoCompany::Unknown => Code::SignedOut.into(),
        why => why.into(),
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
    companies: &Arc<Companies>,
    files: &(Arc<Exports>, Instant),
    request: Request,
    asked: Asked,
) -> Result<Answer, Failure> {
    // Before anyone is signed in, or for more than one company.
    match request {
        Request::SignIn => return people::sign_in(companies, &asked).await,
        Request::SignInByNif => return people::sign_in_by_nif(companies, &asked).await,
        Request::SignOut => return people::sign_out(companies, &asked).await,
        Request::ListSessions => return people::list_sessions(companies, &asked).await,
        Request::SignOutOfAll => return people::sign_out_of_all(companies, &asked).await,
        Request::AboutCode => return people::about_code(companies, &asked).await,
        Request::RedeemCode => return people::redeem_code(companies, &asked).await,
        _ => {}
    }
    // Again, because nobody kept them while the body was getting here.
    let services = companies.of(asked.company()?).await;
    let services = &services.map_err(signed_out_of_nowhere)?;
    let Services {
        access,
        issuer,
        printing,
        ..
    } = &**services;
    let mailer = companies.mailer();
    let doing = async {
        match request {
            Request::GetInstallation
            | Request::SignIn
            | Request::SignInByNif
            | Request::SignOut
            | Request::ListSessions
            | Request::SignOutOfAll
            | Request::AboutCode
            | Request::RedeemCode => Err(Failure::internal("it was answered before")),
            Request::GetSession => people::get_session(access, &asked).await,
            Request::ChangePassword => people::change_password(access, &asked).await,
            Request::GetCompany => documents::get_company(access, &asked).await,
            Request::ChangeCompany => company::change_company(access, &asked).await,
            Request::ChangeCompanyEmail => company::change_company_email(access, &asked).await,
            Request::ChangeParticulars => company::change_particulars(access, &asked).await,
            Request::ReviewRates => company::review_rates(access, &asked).await,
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
            Request::GetCustomerEmail => emails::get_customer_email(issuer, &asked).await,
            Request::SaveCustomerEmail => emails::save_customer_email(issuer, &asked).await,
            Request::ListCustomerEmails => emails::list_customer_emails(issuer, &asked).await,
            Request::EraseCustomerEmail => emails::erase_customer_email(issuer, &asked).await,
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
            Request::GetDocumentEmails => {
                sending::get_document_emails(issuer, mailer, &asked).await
            }
            Request::SendDocument => sending::send_document(services, mailer, &asked).await,
            Request::MarkEmailMistake => sending::mark_email_mistake(issuer, &asked).await,
            Request::EraseSentAddress => sending::erase_sent_address(issuer, &asked).await,
            Request::GetReceiptEmails => sending::get_receipt_emails(issuer, mailer, &asked).await,
            Request::SendReceipt => sending::send_receipt(services, mailer, &asked).await,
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
            Request::CheckReplacement => replacements::check_replacement(issuer, &asked).await,
            Request::IssueReplacement => replacements::issue_replacement(issuer, &asked).await,
            Request::PrintReceipt => documents::print_receipt(issuer, printing, &asked).await,
        }
    };
    match request.spec().effect {
        Effect::Reads => doing.await,
        Effect::Writes | Effect::Issues => {
            // Once a message left, nobody can say that nothing was done, so sending looks after itself.
            if [Request::SendDocument, Request::SendReceipt].contains(&request) {
                return doing.await;
            }
            let draws = [Request::PrintDocument, Request::PrintReceipt].contains(&request);
            services.save(!draws, doing).await
        }
    }
}
