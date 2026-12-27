// SPDX-License-Identifier: AGPL-3.0-or-later
//! The addresses, and what answers each one.

use crate::answer::{Answer, Failure, busy, finish, protect, refuse};
use crate::asked::{Asked, Memory, longest_body, read_body};
use crate::config::Origin;
use crate::log::Entry;
use crate::screens::Screens;
use crate::serve::Limits;
use crate::work::{NoResult, Work};
use axum::Router;
use axum::extract::Request as HttpRequest;
use axum::http::Method as HttpMethod;
use axum::middleware::map_response;
use axum::response::Response;
use axum::routing::{MethodFilter, get, on};
use open_fatura_servidor_contract::{
    AboutCode, ChangePassword, Code, IssueDraft, List, ListDocuments, Method, RedeemCode, Request,
    SaveCustomer, SaveDraft, SaveProduct, Search, SignIn,
};
use std::sync::Arc;
use tokio::time::timeout;

struct App {
    origin: Origin,
    limits: Limits,
    memory: Memory,
    work: Arc<Work>,
}

/// Every request of the contract, `/health` and the screens. There is no `/api` yet, and when there is,
/// it never issues or cancels.
pub(crate) fn router(origin: Origin, screens: Screens, limits: Limits, work: Arc<Work>) -> Router {
    let app = Arc::new(App {
        origin,
        memory: Memory::new(limits.bodies, limits.room),
        limits,
        work,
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
    let (parts, body) = http.into_parts();
    let asked = Asked::check(request, &parts, &app.origin);
    let longest = if asked.is_ok() {
        longest_body(request)
    } else {
        0
    };
    let body = timeout(app.limits.body, read_body(body, longest, &app.memory)).await;
    let asked = asked.and_then(|asked| match body {
        Ok(body) => asked.with_body(request, body?),
        Err(_) => Err(busy()),
    });
    let asked = match asked {
        Ok(asked) => asked,
        Err(failure) => return finish(&entry, Err(failure)),
    };
    // The log is written inside, for when nobody is waiting any more.
    let ending = entry.clone();
    let task = async move { finish(&ending, answer(request, asked).await) };
    let failure = match app.work.run(task).await {
        Ok(response) => return response,
        Err(NoResult::Busy) => busy(),
        Err(NoResult::TooLong) => Failure::Internal("nobody waits any longer, but it goes on"),
        Err(NoResult::Panicked) => Failure::Internal("it panicked"),
    };
    finish(&entry, Err(failure))
}

/// Without one of the requests, this doesn't compile. Never add a `_`.
async fn answer(request: Request, asked: Asked) -> Result<Answer, Failure> {
    match request {
        Request::SignIn => {
            let SignIn { .. } = asked.body()?;
            Err(ACCESS)
        }
        Request::GetSession | Request::SignOut => Err(ACCESS),
        Request::AboutCode => {
            let AboutCode { .. } = asked.body()?;
            Err(ACCESS)
        }
        Request::RedeemCode => match asked.body()? {
            RedeemCode::Accept { .. } => {
                asked.session()?;
                Err(ACCESS)
            }
            RedeemCode::Join { .. } | RedeemCode::Recover { .. } => Err(ACCESS),
        },
        Request::ChangePassword => {
            let ChangePassword { .. } = asked.body()?;
            Err(ACCESS)
        }
        Request::GetCompany | Request::ListSeries => Err(ACCESS),
        Request::ListCustomers | Request::ListProducts => {
            let Search { .. } = asked.query()?;
            Err(DRAFTS)
        }
        Request::GetCustomer | Request::GetProduct => Err(DRAFTS),
        Request::SaveCustomer => {
            let SaveCustomer { .. } = asked.body()?;
            Err(DRAFTS)
        }
        Request::SaveProduct => {
            let SaveProduct { .. } = asked.body()?;
            Err(DRAFTS)
        }
        Request::ListDrafts => {
            let List { .. } = asked.query()?;
            Err(DRAFTS)
        }
        Request::SaveDraft => {
            let SaveDraft { .. } = asked.body()?;
            Err(DRAFTS)
        }
        Request::GetDraft | Request::DeleteDraft | Request::CheckDraft => Err(DRAFTS),
        Request::IssueDraft => {
            let IssueDraft { .. } = asked.body()?;
            Err(ISSUER)
        }
        Request::ListDocuments => {
            let ListDocuments { .. } = asked.query()?;
            Err(DRAFTS)
        }
        Request::GetDocument => Err(ISSUER),
        Request::PrintDocument => Err(PDF),
    }
}

// What each request still waits for. docs/servidor-http.md has the list.
const ACCESS: Failure = Failure::Internal("not connected yet: people and sessions");
const DRAFTS: Failure = Failure::Internal("not connected yet: drafts, records and lists");
const ISSUER: Failure = Failure::Internal("not connected yet: documents of people who signed in");
const PDF: Failure = Failure::Internal("not connected yet: the PDF");
