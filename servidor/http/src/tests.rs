// SPDX-License-Identifier: AGPL-3.0-or-later
//! Everything goes through a real connection, because part of what can go wrong is in there. Every answer
//! to a request of the contract goes through [`Got::answers`].
#![allow(clippy::unwrap_used)]

mod commands;
#[path = "../../tests/common/mod.rs"]
mod common;
mod connected;
mod starting;
mod through;

use crate::answer::{Answer, Failure};
use crate::app::router;
use crate::asked::{Asked, Memory, Pace, Revision, read_body};
use crate::companies::Companies;
use crate::config::{Config, Origin, Outside};
use crate::log;
use crate::screens::Screens;
use crate::serve::{Limits, serve};
use crate::services::{Rhythm, Services};
use crate::session;
use crate::stream::listen;
use crate::wind_down;
use crate::work::Work;
use axum::Router;
use axum::body::{Body, Bytes, HttpBody, to_bytes};
use axum::http::{Request as HttpRequest, StatusCode};
use axum::routing::get;
use common::{Company, Signing};
use connected::at_the_lock;
use hyper::body::Frame;
use open_fatura_servidor::{Producer, Session};
use open_fatura_servidor_contract::{
    COMMON_ERRORS, Code, Contact, Method, Problem, Request, SavedDraft, WITHHOLDING_LAWS,
};
use serde_json::{Value, json};
use sqlx::postgres::PgConnection;
use std::collections::{HashMap, VecDeque};
use std::fmt::Write;
use std::fs;
use std::future::pending;
use std::net::SocketAddr;
use std::ops::Deref;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::pin::{Pin, pin};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Weak};
use std::task::{Context, Poll, Waker};
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpSocket, TcpStream};
use tokio::sync::{Mutex, Notify, oneshot};
use tokio::task::{JoinHandle, JoinSet, yield_now};
use tokio::time::{sleep, timeout};
use uuid::Uuid;

const HERE: &str = "https://faturas.exemplo.pt";
/// If a protection is gone, a test fails instead of waiting forever.
const LONG: Duration = Duration::from_secs(20);
const SHORT: Duration = Duration::from_millis(100);

/// What the program needs. The tests that run at the same time share it, because each Postgres takes some
/// time to start. The last one to end takes it away.
struct Place {
    postgres: common::Server,
    signing: Signing,
    outside: Outside,
}

impl Place {
    async fn new() -> Self {
        Self::with(Signing::start).await
    }

    /// For the versions of [`common::real_producer`].
    async fn of_a_producer() -> Self {
        Self::with(Signing::of_a_producer).await
    }

    async fn with(sign: fn(&common::Server) -> Signing) -> Self {
        let postgres = common::Server::new().await;
        // The tests share this one, each with its own company.
        postgres.let_companies_share().await;
        let signing = sign(&postgres);
        Self {
            outside: outside(&postgres, &signing),
            postgres,
            signing,
        }
    }

    async fn shared() -> Arc<Self> {
        static SHARED: Mutex<Weak<Place>> = Mutex::const_new(Weak::new());
        let mut shared = SHARED.lock().await;
        if let Some(place) = shared.upgrade() {
            return place;
        }
        let place = Arc::new(Self::new().await);
        *shared = Arc::downgrade(&place);
        place
    }
}

/// Until this many others wait for what `holding` has. After some time instead, a slow computer would go on before anyone got
/// there.
async fn until_they_wait(holding: &mut PgConnection, how_many: i64) {
    let limit = Instant::now() + 3 * LONG;
    loop {
        let there = at_the_lock(holding).await;
        if there >= how_many {
            return;
        }
        assert!(
            Instant::now() < limit,
            "only {there} of the {how_many} are at the lock, and each one gives up after 10 seconds"
        );
        sleep(SHORT / 10).await;
    }
}

/// The configuration, as whoever installs the program writes it.
fn outside(postgres: &common::Server, signing: &Signing) -> Outside {
    let print = postgres.folder().join("print");
    // Not what a PDF looks like inside, which is only for the tests of the server.
    let script = "#!/bin/sh\ncat >/dev/null\nprintf '%%PDF-1.7\\n%%%%EOF\\n'\n";
    fs::write(&print, script).unwrap();
    fs::set_permissions(&print, fs::Permissions::from_mode(0o700)).unwrap();
    let variables = [
        ("ORIGIN", HERE.into()),
        ("DATABASE", postgres.address().into()),
        ("SIGNING", signing.socket().into_os_string()),
        ("PRINTING", print.into_os_string()),
        ("KEYS", signing.keys().into_os_string()),
    ];
    let variables = variables.map(|(name, value)| (format!("OPEN_FATURA_{name}").into(), value));
    let temporary = postgres.folder().join("temporary");
    fs::create_dir(&temporary).unwrap();
    Outside {
        temporary,
        ..Config::read(variables).unwrap().outside
    }
}

/// The program, in a port of its own.
struct Server {
    address: SocketAddr,
    work: Arc<Work>,
    stop: oneshot::Sender<()>,
    running: JoinHandle<()>,
}

/// The same, with a company that nobody else uses.
struct Connected {
    server: Server,
    companies: Arc<Companies>,
    /// The ones of `company`.
    services: Arc<Services>,
    company: Company,
    // After everything that uses it.
    place: Arc<Place>,
}

impl Deref for Connected {
    type Target = Server;

    fn deref(&self) -> &Server {
        &self.server
    }
}

impl Connected {
    async fn start(limits: Limits, screens: Screens) -> Self {
        Self::start_in(Place::shared().await, limits, screens).await
    }

    async fn start_in(place: Arc<Place>, limits: Limits, screens: Screens) -> Self {
        Self::start_by(common::producer(), place, limits, screens).await
    }

    /// A version made by this producer.
    async fn start_by(
        producer: Producer,
        place: Arc<Place>,
        limits: Limits,
        screens: Screens,
    ) -> Self {
        Self::start_as(producer, place, limits, screens, |it| it).await
    }

    /// With something that nobody can choose yet when starting the program.
    async fn start_as(
        producer: Producer,
        place: Arc<Place>,
        limits: Limits,
        screens: Screens,
        change: impl FnOnce(Companies) -> Companies,
    ) -> Self {
        let company = Company::new(&place.postgres, 2).await;
        let companies = Companies::open(&place.outside, producer).await;
        let companies = Arc::new(change(companies.unwrap()));
        let services = companies.of(company.id).await.unwrap();
        let origin = Origin::parse(HERE).unwrap();
        let server = Server::with(limits, |work| {
            let companies = Arc::clone(&companies);
            router(origin, screens, Some(contact()), limits, work, companies)
        });
        Self {
            server: server.await,
            companies,
            services,
            company,
            place,
        }
    }

    async fn usual() -> Self {
        Self::start(Limits::default(), Screens::default()).await
    }

    /// The example of the contract, from someone who works in this company.
    fn example(&self, request: Request) -> Asking {
        // Only administrators find out whether there is something to cancel.
        let session = match request {
            Request::CancelDocument => &self.company.chefe,
            _ => &self.company.ana,
        };
        let mut asking = Asking::example(request);
        let company = format!("/companies/{}", self.company.id);
        asking.path = asking.path.replace(EXAMPLE, &company);
        match request {
            // It would end the session that the other requests use.
            Request::SignOut | Request::SignOutOfAll => {
                asking.cookie(&made_up_cookie(self.company.id))
            }
            _ => asking.signed_in(session),
        }
    }
}

/// The one of the example of the contract.
fn contact() -> Contact {
    Contact {
        name: Some("Apoio da Empresa de Exemplo".into()),
        email: Some("apoio@exemplo.pt".into()),
        phone: Some("+351 200 000 000".into()),
    }
}

const EXAMPLE: &str = "/companies/01980000-0000-7000-8000-000000000001";

const ENTRY: &str = "Open-Fatura-Entry";

/// Like the ones of the program, but nobody has this session.
fn made_up_cookie(company: Uuid) -> String {
    format!("__Host-session-{}=1.{}", company.simple(), "a".repeat(64))
}

/// As the program writes it, with a time that is only for a browser with too many.
fn cookie_of(company: Uuid, session: &Session) -> String {
    format!("__Host-session-{}=1.{}", company.simple(), session.expose())
}

/// The session inside one of those.
fn session_in(cookie: &str) -> Option<Session> {
    let (_, value) = cookie.strip_prefix("__Host-session-")?.split_once('=')?;
    Session::parse(value.split_once('.')?.1)
}

/// The company in an address, or one that nobody has.
fn company_in(path: &str) -> Uuid {
    let company = path
        .split_once("/companies/")
        .and_then(|(_, rest)| rest.get(..36));
    company.and_then(|it| it.parse().ok()).unwrap_or_default()
}

impl Server {
    async fn with(limits: Limits, router: impl FnOnce(Arc<Work>) -> Router) -> Self {
        let listener = listen("127.0.0.1:0".parse().unwrap()).unwrap();
        let address = listener.local_addr().unwrap();
        let work = Arc::new(Work::new(limits.requests, limits.longest));
        let (stop, asked_to_stop) = oneshot::channel();
        let router = router(Arc::clone(&work));
        let running = tokio::spawn(serve(
            listener,
            router,
            Arc::clone(&work),
            limits,
            async move {
                let _ = asked_to_stop.await;
            },
        ));
        Self {
            address,
            work,
            stop,
            running,
        }
    }

    async fn connect(&self) -> TcpStream {
        TcpStream::connect(self.address).await.unwrap()
    }

    async fn send(&self, asking: &Asking) -> Got {
        self.send_bytes(&asking.bytes()).await
    }

    /// The server can take a moment to notice what happened in another connection.
    async fn send_until(&self, asking: &Asking, status: u16) -> Got {
        let limit = Instant::now() + LONG;
        loop {
            let got = self.send(asking).await;
            if got.status == status || Instant::now() > limit {
                return got;
            }
        }
    }

    async fn send_bytes(&self, bytes: &[u8]) -> Got {
        let mut connection = self.connect().await;
        connection.write_all(bytes).await.unwrap();
        let mut got = read_all(&mut connection).await;
        assert_eq!(got.len(), 1);
        got.remove(0)
    }
}

/// Reads until the server closes the connection.
async fn read_all(connection: &mut TcpStream) -> Vec<Got> {
    let mut bytes = Vec::new();
    timeout(LONG, connection.read_to_end(&mut bytes))
        .await
        .expect("the connection should have ended")
        .unwrap();
    let mut left = &bytes[..];
    let mut got = Vec::new();
    while !left.is_empty() {
        let end = left.windows(4).position(|it| it == b"\r\n\r\n").unwrap();
        let head = std::str::from_utf8(&left[..end]).unwrap();
        let mut lines = head.split("\r\n");
        let status = lines.next().unwrap().split(' ').nth(1).unwrap();
        let headers: HashMap<String, String> = lines
            .map(|line| line.split_once(": ").unwrap())
            .map(|(name, value)| (name.to_lowercase(), value.to_string()))
            .collect();
        let cookies = head
            .split("\r\n")
            .filter_map(|line| line.strip_prefix("set-cookie: "));
        let cookies = cookies.map(String::from).collect();
        let length = headers.get("content-length");
        let length = length.map_or(0, |length| length.parse().unwrap());
        let start = end + 4;
        got.push(Got {
            status: status.parse().unwrap(),
            cookies,
            headers,
            body: left[start..start + length].to_vec(),
        });
        left = &left[start + length..];
    }
    got
}

struct Got {
    status: u16,
    /// Every one that the browser gets. `headers` only has the last.
    cookies: Vec<String>,
    headers: HashMap<String, String>,
    body: Vec<u8>,
}

impl Got {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name).map(String::as_str)
    }

    /// What the contract asks of every answer to this request. Gives the body, or `null` without one.
    fn answers(&self, request: Request) -> Value {
        let is_file = request.spec().answer == "ExportedFile" && self.status == 200;
        let content = match self.body.is_empty() {
            true => Value::Null,
            // As `web/src/call.ts` gives it.
            false if is_file => {
                let place = self.header("content-disposition").unwrap();
                let name = place.strip_prefix("attachment; filename=\"").unwrap();
                json!({"file_name": name.strip_suffix('"').unwrap()})
            }
            false => serde_json::from_slice(&self.body).unwrap(),
        };
        // Without what it was, because some answers have a cookie or a name.
        assert!(request.is_answer(self.status, &content), "{request:?}");
        let kind = match self.status {
            204 => None,
            200 if is_file => Some("application/xml; charset=windows-1252"),
            200..300 => Some("application/json"),
            _ => Some("application/problem+json"),
        };
        assert_eq!(self.header("content-type"), kind);
        self.is_protected();
        let is_for_everyone = request == Request::GetInstallation && self.status == 200;
        let cache = if is_for_everyone {
            "max-age=300"
        } else {
            "no-store"
        };
        assert_eq!(self.header("cache-control"), Some(cache));
        let seconds = content["retry_after"].as_u64().map(|it| it.to_string());
        assert_eq!(self.header("retry-after"), seconds.as_deref());
        let code: Option<Code> = serde_json::from_value(content["code"].clone()).unwrap_or(None);
        let has_id = code.is_some_and(Code::has_support_id);
        assert_eq!(content["support_id"].is_string(), has_id);
        content
    }

    /// It did what was asked. [`Self::answers`] is also right when the server refuses, so whoever doesn't look at what it
    /// gives asks this instead.
    fn did(&self, request: Request) -> Value {
        let content = self.answers(request);
        let is_done = (200..300).contains(&self.status);
        assert!(is_done, "{request:?} was refused: {}", content["code"]);
        content
    }

    fn refuses(&self, request: Request, code: Code) -> Problem {
        let problem: Problem = serde_json::from_value(self.answers(request)).unwrap();
        assert_eq!(problem.code, code, "{request:?}");
        problem
    }

    /// Everything about the request was right, whatever it answers.
    fn got_through(&self, request: Request) {
        let content = self.answers(request);
        for refusal in [
            "invalid_request",
            "other_site",
            "too_large",
            "signed_out",
            "try_again",
            "precondition_required",
            "other_entry",
        ] {
            assert_ne!(content["code"], refusal, "{request:?}");
        }
    }

    fn is_protected(&self) {
        let policy = self.header("content-security-policy").unwrap();
        for part in [
            "default-src 'self'",
            "frame-ancestors 'none'",
            "form-action 'none'",
        ] {
            assert!(policy.contains(part), "{part}");
        }
        assert!(!policy.contains("unsafe"));
        for (name, value) in [
            ("x-content-type-options", "nosniff"),
            ("referrer-policy", "no-referrer"),
            ("cross-origin-opener-policy", "same-origin"),
            ("cross-origin-resource-policy", "same-origin"),
        ] {
            assert_eq!(self.header(name), Some(value));
        }
        assert_eq!(self.header("access-control-allow-origin"), None);
        // It would count for every port of the name, so it's a choice of whoever has the name.
        assert_eq!(self.header("strict-transport-security"), None);
    }
}

/// A request, as the screens make it.
#[derive(Clone)]
struct Asking {
    method: &'static str,
    path: String,
    headers: Vec<(&'static str, String)>,
    body: Vec<u8>,
}

impl Asking {
    fn new(method: &'static str, path: &str) -> Self {
        let mut headers = vec![
            ("Host", "faturas.exemplo.pt".into()),
            ("Sec-Fetch-Site", "same-origin".into()),
            ("Connection", "close".into()),
        ];
        if method != "GET" {
            headers.push(("Origin", HERE.into()));
            headers.push(("Content-Type", "application/json".into()));
        }
        Self {
            method,
            path: path.into(),
            headers,
            body: vec![],
        }
        .cookie(&made_up_cookie(company_in(path)))
    }

    /// From a browser with this cookie, on a page that knows which session it is.
    fn cookie(self, cookie: &str) -> Self {
        let session = session_in(cookie);
        let asking = self.without("Cookie").without(ENTRY).with("Cookie", cookie);
        match session {
            Some(session) => asking.with(ENTRY, &session.entry()),
            None => asking,
        }
    }

    /// The example of the contract, sent as `web/src/call.ts` does it.
    fn example(request: Request) -> Self {
        let name = request.spec();
        let file = format!("{request:?}")
            .chars()
            .flat_map(|it| {
                [
                    it.is_uppercase().then_some('_'),
                    Some(it.to_ascii_lowercase()),
                ]
            })
            .flatten()
            .skip(1)
            .collect::<String>();
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../contract/examples");
        let example = fs::read(folder.join(file).with_extension("json")).unwrap();
        let example: Value = serde_json::from_slice(&example).unwrap();
        let mut asking = Self::new(name.method.name(), example["path"].as_str().unwrap());
        if let Some(query) = example["query"].as_object() {
            let mut sent = form_urlencoded::Serializer::new(String::new());
            for (name, value) in query.iter().filter(|(_, value)| !value.is_null()) {
                let value = value.as_str().map_or(value.to_string(), String::from);
                sent.append_pair(name, &value);
            }
            write!(asking.path, "?{}", sent.finish()).unwrap();
        }
        if let Some(revision) = example["revision"].as_i64() {
            asking = asking.with("If-Match", &format!("\"{revision}\""));
        } else if name.needs_revision {
            asking = asking.with("If-None-Match", "*");
        }
        if !example["body"].is_null() {
            asking.body = example["body"].to_string().into();
        }
        asking
    }

    fn signed_in(self, session: &Session) -> Self {
        let cookie = cookie_of(company_in(&self.path), session);
        self.cookie(&cookie)
    }

    fn without(mut self, name: &str) -> Self {
        self.headers.retain(|(other, _)| *other != name);
        self
    }

    /// Adds a header, even if there is one already.
    fn with(mut self, name: &'static str, value: &str) -> Self {
        self.headers.push((name, value.into()));
        self
    }

    fn body(self, body: impl Into<Vec<u8>>) -> Self {
        Self {
            body: body.into(),
            ..self
        }
    }

    fn query(mut self, query: &str) -> Self {
        let path = self.path.split('?').next().unwrap();
        self.path = format!("{path}?{query}");
        self
    }

    fn head(&self) -> String {
        let mut head = format!("{} {} HTTP/1.1\r\n", self.method, self.path);
        for (name, value) in &self.headers {
            write!(head, "{name}: {value}\r\n").unwrap();
        }
        head
    }

    fn bytes(&self) -> Vec<u8> {
        let length = self.body.len();
        let head = self.head();
        let mut bytes = format!("{head}Content-Length: {length}\r\n\r\n").into_bytes();
        bytes.extend(&self.body);
        bytes
    }
}

fn changing() -> impl Iterator<Item = Request> {
    let requests = Request::ALL.iter().copied();
    requests.filter(|request| request.spec().method != Method::Get)
}

/// Each one gets to its own place, with what the contract says that it takes.
#[tokio::test]
async fn every_request_of_the_contract_has_an_answer() {
    let server = Connected::usual().await;
    for &request in Request::ALL {
        let got = server.send(&server.example(request)).await;
        let content = got.answers(request);
        // The names, the codes and the identifiers of the examples don't exist here.
        let expected = match request {
            Request::SignIn | Request::SignInByNif => "wrong_credentials",
            Request::AboutCode | Request::RedeemCode => "invalid_code",
            Request::ChangePassword => "wrong_password",
            // Whoever asks isn't an administrator.
            Request::ChangeCompany
            | Request::ChangeCompanyEmail
            | Request::ChangeParticulars
            | Request::ReviewRates
            | Request::ListPeople
            | Request::InvitePerson
            | Request::WithdrawInvitation
            | Request::ChangePerson
            | Request::RemovePerson
            | Request::OfferRecovery
            | Request::RequireNewPassword
            | Request::CreateSeries
            | Request::CancelReceipt
            | Request::MarkEmailMistake
            | Request::EraseSentAddress
            | Request::ExportSaft => "not_allowed",
            Request::GetCustomer
            | Request::SaveCustomer
            | Request::GetCustomerEmail
            | Request::SaveCustomerEmail
            | Request::ListCustomerEmails
            | Request::EraseCustomerEmail
            | Request::GetProduct
            | Request::SaveProduct
            | Request::ProposeLine
            | Request::GetDraft
            | Request::SaveDraft
            | Request::SaveNote
            | Request::DeleteDraft
            | Request::CheckDraft
            | Request::IssueDraft
            | Request::GetDocument
            | Request::PrintDocument
            | Request::PrintReceipt
            | Request::GetDocumentEmails
            | Request::SendDocument
            | Request::GetReceiptEmails
            | Request::SendReceipt
            | Request::GetCorrectable
            | Request::CancelDocument
            | Request::GetReceipt => "not_found",
            // It says which customer or line isn't there.
            Request::ProposeLines => "invalid_fields",
            // What the person saw comes before what is wrong with it.
            Request::IssueReceipt => "receipt_changed",
            // The content comes before what the person saw.
            Request::IssueReplacement => "replacement_changed",
            Request::GetInstallation
            | Request::GetSession
            | Request::ListSessions
            | Request::SignOutOfAll
            | Request::GetCompany
            | Request::ListSeries
            | Request::ListCustomers
            | Request::ListProducts
            | Request::ListDrafts
            | Request::ListDocuments
            | Request::CheckReceipt
            | Request::CheckReplacement
            | Request::ListReceipts
            | Request::ListOutstanding => {
                assert_eq!(got.status, 200);
                continue;
            }
            Request::SignOut => {
                assert_eq!(got.status, 204);
                continue;
            }
        };
        assert_eq!(content["code"], expected, "{request:?}");
    }
}

#[tokio::test]
async fn a_body_that_is_not_the_one_of_the_contract_is_refused() {
    let server = Connected::usual().await;
    for request in changing() {
        // One that has no body can't have one either.
        for wrong in ["{}", "[", r#"{"password": 1, "surprise": "segredo"}"#] {
            let asking = server.example(request).body(wrong);
            let got = server.send(&asking).await;
            let problem = got.refuses(request, Code::InvalidRequest);
            assert_eq!(problem.errors.len(), 1);
            assert!(!String::from_utf8_lossy(&got.body).contains("surprise"));
        }
    }
}

/// Another site can make a browser send a form, but not JSON.
#[tokio::test]
async fn what_changes_something_only_comes_in_json() {
    let server = Connected::usual().await;
    for request in changing() {
        let asking = server.example(request).without("Content-Type");
        for wrong in [
            None,
            Some("text/plain"),
            Some("application/x-www-form-urlencoded"),
            Some("multipart/form-data; boundary=application/json"),
            Some("application/jsonp"),
        ] {
            let asking = match wrong {
                Some(wrong) => asking.clone().with("Content-Type", wrong),
                None => asking.clone(),
            };
            let got = server.send(&asking).await;
            got.refuses(request, Code::InvalidRequest);
        }
        let twice = asking
            .clone()
            .with("Content-Type", "application/json")
            .with("Content-Type", "text/plain");
        let got = server.send(&twice).await;
        got.refuses(request, Code::InvalidRequest);
        let right = asking.with("Content-Type", "Application/JSON; charset=utf-8");
        server.send(&right).await.got_through(request);
    }
}

#[tokio::test]
async fn other_sites_are_refused() {
    let server = Connected::usual().await;
    for &request in Request::ALL {
        let reads = request.spec().method == Method::Get;
        let asking = server
            .example(request)
            .without("Sec-Fetch-Site")
            .without("Origin");
        let other = "https://outro.exemplo.pt";
        for (site, origin, is_right) in [
            (Some("same-origin"), Some(HERE), true),
            // An older browser.
            (None, Some(HERE), true),
            (Some("same-origin"), None, true),
            // It isn't a browser, so there is no session of anyone to use. It still changes nothing.
            (None, None, reads),
            // Someone wrote the address.
            (Some("none"), None, reads),
            (Some("cross-site"), Some(other), false),
            (Some("cross-site"), None, false),
            // Another name of the same domain.
            (Some("same-site"), None, false),
            (Some("same-site"), Some(other), false),
            (None, Some(other), false),
            (None, Some("null"), false),
            (None, Some("http://faturas.exemplo.pt"), false),
            (None, Some("https://faturas.exemplo.pt:8443"), false),
            (None, Some("https://faturas.exemplo.pt.outro.pt"), false),
            // Another name that leads here.
            (Some("same-origin"), Some(other), false),
            (Some("cross-site"), Some(HERE), false),
        ] {
            let mut asking = asking.clone();
            if let Some(site) = site {
                asking = asking.with("Sec-Fetch-Site", site);
            }
            if let Some(origin) = origin {
                asking = asking.with("Origin", origin);
            }
            let got = server.send(&asking).await;
            match is_right {
                true => got.got_through(request),
                false => drop(got.refuses(request, Code::OtherSite)),
            }
        }
        let twice = asking.with("Origin", HERE).with("Origin", other);
        server.send(&twice).await.refuses(request, Code::OtherSite);
    }
}

/// What a proxy adds or changes is never used, because anyone can write it.
#[tokio::test]
async fn a_proxy_changes_nothing() {
    let server = Connected::usual().await;
    let request = Request::SaveCustomer;
    let asking = server
        .example(request)
        .without("Host")
        .with("Host", "127.0.0.1:8080")
        .with("X-Forwarded-For", "192.0.2.1")
        .with("X-Forwarded-Proto", "http")
        .with("Via", "1.1 proxy");
    server.send(&asking).await.got_through(request);
    let other = asking
        .without("Origin")
        .with("Origin", "https://outro.exemplo.pt")
        .with("X-Forwarded-Host", "outro.exemplo.pt")
        .with("Forwarded", "host=outro.exemplo.pt;proto=https");
    server.send(&other).await.refuses(request, Code::OtherSite);
}

/// A proxy uses the same connection for many people. What is left of one request can never look like the
/// next one.
#[tokio::test]
async fn a_refused_request_leaves_the_connection_clean() {
    let server = Connected::usual().await;
    let next = server.example(Request::GetCompany);
    let mut inside = next.bytes();
    let refused = server
        .example(Request::SaveCustomer)
        .without("Connection")
        .without("Cookie");
    let sizes = [inside.len(), 70_000];
    for size in sizes {
        inside.resize(size, b' ');
        let mut connection = server.connect().await;
        let bytes = [refused.clone().body(inside.clone()).bytes(), next.bytes()].concat();
        connection.write_all(&bytes).await.unwrap();
        let got = read_all(&mut connection).await;
        assert_eq!(got.len(), 2);
        got[0].refuses(Request::SaveCustomer, Code::SignedOut);
        got[1].got_through(Request::GetCompany);
    }
}

#[tokio::test]
async fn without_a_session_only_some_requests_get_through() {
    let server = Connected::usual().await;
    let open = [
        Request::GetInstallation,
        Request::SignIn,
        Request::SignOut,
        Request::AboutCode,
        Request::RedeemCode,
        Request::SignInByNif,
        Request::ListSessions,
        Request::SignOutOfAll,
    ];
    for &request in Request::ALL {
        let mut asking = server.example(request).without("Cookie");
        if request == Request::RedeemCode {
            asking = asking.body(r#"{"action": "recover", "code": "a", "password": "b"}"#);
        }
        for cookie in ["a=1", "__Host-session-=", "session=1"] {
            let got = server.send(&asking.clone().with("Cookie", cookie)).await;
            match open.contains(&request) {
                true => got.got_through(request),
                false => drop(got.refuses(request, Code::SignedOut)),
            }
        }
    }
}

/// Every request is refused if the entry isn't the one of the cookie.
#[tokio::test]
async fn only_the_session_that_the_screen_says_gets_through() {
    let server = Connected::usual().await;
    let entry = |session: &Session| session.entry();
    let Company { ana, chefe, .. } = &server.company;
    let mut checked = 0;
    for &request in Request::ALL {
        if !request.spec().errors.contains(&Code::OtherEntry) {
            continue;
        }
        checked += 1;
        let asking = server.example(request).signed_in(ana);
        let says = |entry: &str| asking.clone().without(ENTRY).with(ENTRY, entry);
        for wrong in [
            &entry(chefe),
            "",
            "a",
            &entry(ana).to_uppercase(),
            &ana.expose(),
        ] {
            let got = server.send(&says(wrong)).await;
            got.refuses(request, Code::OtherEntry);
            assert_eq!(got.header("set-cookie"), None);
        }
        // A page from before this, or one that says it twice.
        let twice = says(&entry(ana)).with(ENTRY, &entry(chefe));
        for asking in [asking.clone().without(ENTRY), twice] {
            let got = server.send(&asking).await;
            got.refuses(request, Code::InvalidRequest);
        }
        // It comes before whatever else is wrong.
        let mut other = says(&entry(chefe))
            .without("If-Match")
            .without("If-None-Match");
        other.path += "?surprise=1";
        server.send(&other).await.refuses(request, Code::OtherEntry);
    }
    // All but the ones about the session itself, the codes, signing in and whom to talk to.
    assert_eq!(checked, Request::ALL.len() - 8);
    // Nobody signed out.
    for session in [ana, chefe] {
        let get = server.example(Request::GetSession).signed_in(session);
        assert_eq!(server.send(&get).await.status, 200);
    }
}

#[tokio::test]
async fn a_draft_only_changes_with_its_revision() {
    let server = Connected::usual().await;
    for request in Request::ALL.iter().copied() {
        if !request.spec().needs_revision {
            continue;
        }
        let asking = server
            .example(request)
            .without("If-Match")
            .without("If-None-Match");
        let got = server.send(&asking).await;
        got.refuses(request, Code::PreconditionRequired);
        for wrong in [
            "*",
            "3",
            "W/\"3\"",
            "\"\"",
            "\"-3\"",
            "\"+3\"",
            "\"3\", \"4\"",
            "\"a\"",
        ] {
            let got = server.send(&asking.clone().with("If-Match", wrong)).await;
            got.refuses(request, Code::InvalidRequest);
        }
        let too_much = format!("\"{}0\"", i64::MAX);
        let got = server
            .send(&asking.clone().with("If-Match", &too_much))
            .await;
        got.refuses(request, Code::InvalidRequest);
        let got = server
            .send(&asking.clone().with("If-None-Match", "\"3\""))
            .await;
        got.refuses(request, Code::InvalidRequest);
        // Nobody knows which of the two they meant.
        let both = asking
            .clone()
            .with("If-Match", "\"3\"")
            .with("If-None-Match", "*");
        server
            .send(&both)
            .await
            .refuses(request, Code::InvalidRequest);
        let twice = asking.with("If-Match", "\"3\"").with("If-Match", "\"4\"");
        server
            .send(&twice)
            .await
            .refuses(request, Code::InvalidRequest);
    }
}

/// What the ones that answer will get.
#[test]
fn what_is_in_the_request_is_what_arrives() {
    let company = Uuid::from_u128(1);
    let id = Uuid::from_u128(2);
    let session = Session::parse(&"a".repeat(64)).unwrap();
    let ask = |revision: (&str, &str)| {
        let (parts, ()) = HttpRequest::put(format!("/app/companies/{company}/drafts/{id}"))
            .header("Origin", HERE)
            .header("Content-Type", "application/json")
            .header("Cookie", cookie_of(company, &session))
            .header(ENTRY, session.entry())
            .header(revision.0, revision.1)
            .body(())
            .unwrap()
            .into_parts();
        let origin = Origin::parse(HERE).unwrap();
        let Ok(asked) = Asked::check(Request::SaveDraft, &parts, &origin) else {
            panic!("it should be right");
        };
        assert_eq!(asked.company().ok(), Some(company));
        assert_eq!(asked.id().ok(), Some(id));
        assert_eq!(
            asked.session().ok(),
            Session::parse(&"a".repeat(64)).as_ref()
        );
        asked.revision
    };
    assert_eq!(ask(("If-Match", "\"42\"")), Some(Revision::Read(42)));
    assert_eq!(ask(("If-None-Match", "*")), Some(Revision::New));
}

#[tokio::test]
async fn what_someone_looks_for_has_limits() {
    let server = Connected::usual().await;
    let customers = server.example(Request::ListCustomers);
    for right in [
        "",
        "limit=1",
        "limit=200&q=",
        &format!("q=caf%C3%A9+%26+ch%C3%A1&after={}", server.company.customer),
    ] {
        let got = server.send(&customers.clone().query(right)).await;
        got.got_through(Request::ListCustomers);
    }
    for (wrong, pointer) in [
        ("limit=0", "/limit"),
        ("limit=201", "/limit"),
        ("limit=-1", "/limit"),
        ("limit=99999999999999999999", "/limit"),
        ("limit=", "/limit"),
        ("limit=1.5", "/limit"),
        ("limit=10&limit=20", ""),
        ("q=a&q=b", ""),
        ("q=a%00b", ""),
        ("after=%00", ""),
        ("surprise=1", ""),
    ] {
        let got = server.send(&customers.clone().query(wrong)).await;
        let problem = got.refuses(Request::ListCustomers, Code::InvalidRequest);
        assert_eq!(problem.errors[0].pointer, pointer, "{wrong}");
        assert!(!String::from_utf8_lossy(&got.body).contains("surprise"));
    }
    let documents = server
        .example(Request::ListDocuments)
        .query("customer_id=1");
    let got = server.send(&documents).await;
    got.refuses(Request::ListDocuments, Code::InvalidRequest);
    let company = server.example(Request::GetCompany).query("limit=1");
    let got = server.send(&company).await;
    got.refuses(Request::GetCompany, Code::InvalidRequest);
}

#[tokio::test]
async fn an_address_that_does_not_exist_is_a_problem_too() {
    let server = Connected::usual().await;
    let company = "/app/companies/01980000-0000-7000-8000-000000000001";
    let get = Request::GetCustomer;
    for wrong in ["1", "..", "%00", "01980000-0000-7000-8000-00000000000g"] {
        let asking = Asking::new("GET", &format!("{company}/customers/{wrong}"));
        server.send(&asking).await.refuses(get, Code::NotFound);
    }
    for (method, path) in [
        ("GET", "/app"),
        ("GET", "/app/"),
        ("GET", "/app/session/"),
        ("GET", "/app/companies"),
        ("PATCH", "/app/session"),
        ("OPTIONS", "/app/session"),
        ("POST", "/health"),
        ("POST", "/"),
        ("GET", "/api"),
        ("GET", "/api/v1/companies"),
        // Issuing is only for the application.
        ("POST", "/api/v1/companies/1/drafts/1/issue"),
    ] {
        let got = server.send(&Asking::new(method, path)).await;
        got.refuses(get, Code::NotFound);
    }
}

#[tokio::test]
async fn whoever_watches_the_program_knows_that_it_runs() {
    let server = Connected::usual().await;
    let got = server.send_bytes(b"GET /health HTTP/1.0\r\n\r\n").await;
    assert_eq!((got.status, &got.body[..]), (200, &b"ok"[..]));
    got.is_protected();
}

/// The longest draft that can be issued, with letters that take two bytes.
fn longest_draft() -> Vec<u8> {
    let example = Asking::example(Request::SaveDraft).body;
    let mut draft: Value = serde_json::from_slice(&example).unwrap();
    let mut line = draft["lines"][0].clone();
    line["description"] = "ã".repeat(200).into();
    draft["lines"] = vec![line; 2000].into();
    draft.to_string().into()
}

#[tokio::test]
async fn a_body_can_not_be_too_long() {
    let server = Connected::usual().await;
    let request = Request::SaveDraft;
    let mut draft = longest_draft();
    let asking = server.example(request).body(draft.clone());
    server.send(&asking).await.got_through(request);
    // The space after it is part of the JSON, so only the length is wrong. Whoever sent it all still
    // reads the answer.
    for size in [2 * 1024 * 1024 + 1, 10 * 1024 * 1024] {
        draft.resize(size, b' ');
        let got = server.send(&asking.clone().body(draft.clone())).await;
        got.refuses(request, Code::TooLarge);
    }
    // The others are small.
    let request = Request::SignIn;
    let asking = server.example(request);
    for (size, is_right) in [(64 * 1024, true), (64 * 1024 + 1, false)] {
        let mut body = asking.body.clone();
        body.resize(size, b' ');
        // Without saying how long it is.
        let head = asking.head();
        let start = format!("{head}Transfer-Encoding: chunked\r\n\r\n{size:x}\r\n");
        let bytes = [start.as_bytes(), &body, b"\r\n0\r\n\r\n"].concat();
        let got = server.send_bytes(&bytes).await;
        match is_right {
            true => got.got_through(request),
            false => {
                let problem = got.refuses(request, Code::TooLarge);
                assert_eq!(problem.detail, Code::TooLarge.detail());
            }
        }
    }
}

/// A company can pay many invoices at once, and whoever writes it down has to know in how many receipts.
#[tokio::test]
async fn a_receipt_with_too_many_documents_says_how_many_fit() {
    let server = Connected::usual().await;
    let longest = WITHHOLDING_LAWS
        .iter()
        .max_by_key(|it| it.description.len());
    for request in [Request::CheckReceipt, Request::IssueReceipt] {
        let example = server.example(request);
        let of = |documents: usize, laws: usize| {
            let mut body: Value = serde_json::from_slice(&example.body).unwrap();
            let mut line = body["lines"][0].clone();
            line["received"] = "99999.99".into();
            let mut withheld = body["withholdings"][0].clone();
            withheld["description"] = longest.unwrap().description.into();
            withheld["amount"] = "99999.99".into();
            body["lines"] = vec![line; documents].into();
            body["withholdings"] = vec![withheld; laws].into();
            example.clone().body(body.to_string().into_bytes())
        };
        for asking in [of(260, 260), of(800, 0)] {
            server.send(&asking).await.got_through(request);
        }
        for asking in [of(300, 300), of(1000, 0)] {
            let problem = server.send(&asking).await.refuses(request, Code::TooLarge);
            for part in [
                "260 com uma só retenção",
                "800 sem retenções",
                "Com mais retenções, cabem menos",
                "vários recibos",
            ] {
                assert!(problem.detail.contains(part), "{part}: {}", problem.detail);
            }
        }
    }
}

/// Someone whose session ended still gets to know it, however long the draft.
#[tokio::test]
async fn a_long_body_does_not_hide_why_it_was_refused() {
    let server = Connected::usual().await;
    let asking = server.example(Request::SaveDraft).without("Cookie");
    let got = server.send(&asking.body(longest_draft())).await;
    got.refuses(Request::SaveDraft, Code::SignedOut);
}

/// Gives what it has, and then the connection is cut.
struct Cut(VecDeque<&'static str>);

impl HttpBody for Cut {
    type Data = Bytes;
    type Error = &'static str;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        _: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, &'static str>>> {
        let next = self.0.pop_front().ok_or("cut");
        Poll::Ready(Some(next.map(|it| Frame::data(it.into()))))
    }
}

/// Even if what got here could be read by itself.
#[tokio::test]
async fn half_a_request_is_never_done() {
    let pace = Pace::of(Request::AboutCode, &Limits::default());
    let cut = Body::new(Cut(["{\"code\":", "\"a\"}"].into()));
    assert!(read_body(cut, pace, &Memory::new(100, LONG)).await.is_err());
    // The same, through a connection.
    let server = Connected::usual().await;
    let asking = server.example(Request::AboutCode);
    let head = format!("{}Content-Length: 1000\r\n\r\n", asking.head());
    let mut connection = server.connect().await;
    connection.write_all(head.as_bytes()).await.unwrap();
    connection.write_all(&asking.body).await.unwrap();
    connection.shutdown().await.unwrap();
    for got in read_all(&mut connection).await {
        got.refuses(Request::AboutCode, Code::InvalidRequest);
    }
}

#[tokio::test]
async fn nobody_holds_a_connection_by_being_slow() {
    let limits = Limits {
        body: SHORT,
        idle: 3 * SHORT,
        ..Limits::default()
    };
    let server = Connected::start(limits, Screens::default()).await;
    // The body never gets here in full.
    let asking = server.example(Request::SignIn);
    let head = format!("{}Content-Length: 1000\r\n\r\n{{", asking.head());
    let got = server.send_bytes(head.as_bytes()).await;
    let problem = got.refuses(Request::SignIn, Code::TryAgain);
    assert!(problem.retry_after.is_some());
    // Neither do the headers.
    for start in ["", "GET /health HTTP/1.1\r\nHost: a\r\n"] {
        let mut connection = server.connect().await;
        connection.write_all(start.as_bytes()).await.unwrap();
        assert!(read_all(&mut connection).await.is_empty());
    }
}

/// A file that takes long to read.
const LARGE: usize = 3 * 512 * 1024;

async fn ask_for_a_large_file(address: SocketAddr) -> TcpStream {
    let socket = TcpSocket::new_v4().unwrap();
    socket.set_recv_buffer_size(64 * 1024).unwrap();
    let mut connection = socket.connect(address).await.unwrap();
    let ask = b"GET /assets/large.js HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n";
    connection.write_all(ask).await.unwrap();
    connection
}

#[tokio::test]
async fn nobody_holds_a_connection_by_not_reading() {
    let large = "a".repeat(LARGE);
    let folder = Folder::new(&[("index.html", ""), ("assets/large.js", &large)]);
    let limits = Limits {
        connections: 1,
        unread: 10 * SHORT,
        ..Limits::default()
    };
    let server = Connected::start(limits, Screens::load(&folder.0).unwrap()).await;
    // Slowly, in small parts: 512 KB in the time that an answer can stay without anyone reading it. The
    // system of whoever reads can wait until 256 KB are gone before it says that there is room for more.
    let mut slow = ask_for_a_large_file(server.address).await;
    let started = Instant::now();
    let (mut part, mut length) = (vec![0; 4 * 1024], 0);
    while let read @ 1.. = timeout(LONG, slow.read(&mut part)).await.unwrap().unwrap() {
        length += read;
        let expected = limits.unread.mul_f64(length as f64 / (512.0 * 1024.0));
        sleep(expected.saturating_sub(started.elapsed())).await;
    }
    assert!(length > LARGE);
    assert!(started.elapsed() > 2 * limits.unread);
    // This one never reads, and the next one is waiting for the place.
    let _unread = ask_for_a_large_file(server.address).await;
    let request = Request::GetCompany;
    let got = server.send(&server.example(request)).await;
    got.got_through(request);
}

/// docs/servidor-http.md says that 3 KB per second are enough.
#[test]
fn a_slow_network_has_time_to_read() {
    // The same as above, in KB.
    let read = 3 * Limits::default().unread.as_secs();
    assert!(read > 512);
}

#[tokio::test]
async fn a_draft_can_take_longer_than_the_others() {
    let limits = Limits {
        body: SHORT,
        draft: 20 * SHORT,
        pause: 5 * SHORT,
        ..Limits::default()
    };
    let server = Connected::start(limits, Screens::default()).await;
    let request = Request::SaveDraft;
    let draft = server.example(request);
    let start = async |length: usize| {
        let mut connection = server.connect().await;
        let head = format!("{}Content-Length: {length}\r\n\r\n", draft.head());
        connection.write_all(head.as_bytes()).await.unwrap();
        connection
    };
    // Slowly, but never stopping for long.
    let mut connection = start(draft.body.len()).await;
    for part in draft.body.chunks(draft.body.len().div_ceil(8)) {
        connection.write_all(part).await.unwrap();
        sleep(SHORT).await;
    }
    read_all(&mut connection).await[0].got_through(request);
    // It stopped.
    let started = Instant::now();
    let mut connection = start(1000).await;
    connection.write_all(b"{").await.unwrap();
    let got = read_all(&mut connection).await;
    got[0].refuses(request, Code::TryAgain);
    assert!(started.elapsed() < limits.draft);
    // It never stops, and never ends.
    let connection = start(1_000_000).await;
    let (mut read, mut write) = connection.into_split();
    let sending = tokio::spawn(async move {
        while write.write_all(b" ").await.is_ok() {
            sleep(SHORT).await;
        }
    });
    let mut byte = [0];
    timeout(LONG, read.read_exact(&mut byte))
        .await
        .expect("it should have been refused")
        .unwrap();
    sending.abort();
}

/// Only a draft that will be saved has the time of a draft.
#[tokio::test]
async fn a_refused_draft_has_as_little_time_as_the_others() {
    let limits = Limits {
        body: 3 * SHORT,
        draft: 10 * LONG,
        pause: 10 * LONG,
        ..Limits::default()
    };
    let server = Connected::start(limits, Screens::default()).await;
    let request = Request::SaveDraft;
    let refused = server.example(request).without("Cookie");
    let head = format!("{}Content-Length: 1000\r\n\r\n{{", refused.head());
    let got = server.send_bytes(head.as_bytes()).await;
    got.refuses(request, Code::SignedOut);
}

#[tokio::test]
async fn drafts_never_take_all_the_connections() {
    let limits = Limits {
        arriving: 1,
        pause: 10 * SHORT,
        ..Limits::default()
    };
    assert!(Limits::default().arriving < Limits::default().connections);
    let server = Connected::start(limits, Screens::default()).await;
    let request = Request::SaveDraft;
    let draft = server.example(request);
    let unfinished = format!("{}Content-Length: 1000\r\n\r\n{{", draft.head());
    // One that is still getting here.
    let mut first = server.connect().await;
    first.write_all(unfinished.as_bytes()).await.unwrap();
    let got = server.send_until(&draft, 503).await;
    let problem = got.refuses(request, Code::TryAgain);
    assert!(problem.retry_after.is_some());
    for request in [Request::SignIn, Request::IssueDraft, Request::GetDraft] {
        let got = server.send(&server.example(request)).await;
        got.got_through(request);
    }
    // The place is free again, however it ended.
    drop(first);
    server.send_until(&draft, 500).await.got_through(request);
    let stopped = server.send_bytes(unfinished.as_bytes()).await;
    stopped.refuses(request, Code::TryAgain);
    for (body, code) in [
        ("[".into(), Code::InvalidRequest),
        (" ".repeat(3 * 1024 * 1024), Code::TooLarge),
    ] {
        let got = server.send(&draft.clone().body(body)).await;
        got.refuses(request, code);
        server.send(&draft).await.got_through(request);
    }
}

#[tokio::test]
async fn all_the_drafts_share_the_same_memory() {
    let block = 64 * 1024;
    let limits = Limits {
        bodies: 2 * block,
        room: SHORT,
        ..Limits::default()
    };
    let server = Connected::start(limits, Screens::default()).await;
    let request = Request::SaveDraft;
    let with_length = |request, length| {
        let mut asking = server.example(request);
        asking.body.resize(length, b' ');
        asking
    };
    let large = with_length(request, 3 * block);
    // One that is still getting here.
    let mut first = server.connect().await;
    let head = format!("{}Content-Length: 1000000\r\n\r\n", large.head());
    first.write_all(head.as_bytes()).await.unwrap();
    first.write_all(&large.body[..2 * block]).await.unwrap();
    let got = server.send_until(&large, 503).await;
    let problem = got.refuses(request, Code::TryAgain);
    assert!(problem.retry_after.is_some());
    // The small ones never wait for that, and neither does a small draft.
    for request in [Request::SignIn, Request::SaveCustomer, request] {
        let got = server.send(&with_length(request, block)).await;
        got.got_through(request);
    }
    // What was cut, refused or answered doesn't take any of it.
    drop(first);
    let got = server.send_until(&large, 500).await;
    got.got_through(request);
    for _ in 0..3 {
        server.send(&large).await.got_through(request);
        let refused = large.clone().without("Cookie");
        let got = server.send(&refused).await;
        got.refuses(request, Code::SignedOut);
        let wrong = large.clone().body(vec![b'['; 3 * block]);
        let got = server.send(&wrong).await;
        got.refuses(request, Code::InvalidRequest);
    }
}

/// It's when nobody gets in that they need to know whom to talk to.
#[tokio::test]
async fn the_contact_is_there_when_nothing_else_is() {
    let limits = Limits {
        requests: 0,
        strangers: 0,
        checks: 0,
        room: SHORT,
        ..Limits::default()
    };
    let server = Connected::start(limits, Screens::default()).await;
    let asking = server.example(Request::GetInstallation).without("Cookie");
    let is_there = async || {
        let got = server.send(&asking).await.did(Request::GetInstallation);
        assert_eq!(got["contact"], serde_json::to_value(contact()).unwrap());
    };
    for request in [Request::SignIn, Request::SignInByNif, Request::GetCompany] {
        let got = server.send(&server.example(request)).await;
        got.refuses(request, Code::TryAgain);
    }
    is_there().await;
    // Nor any database.
    server.companies.close().await;
    is_there().await;
}

/// Anyone can ask for it, as many times as they want.
#[tokio::test]
async fn whoever_asks_for_the_contact_takes_nothing_from_the_others() {
    let server = Arc::new(Connected::usual().await);
    let is_over = Arc::new(AtomicBool::new(false));
    let mut asking = JoinSet::new();
    // Below the 128 connections that macOS lets wait. Over that, it refuses them before the program knows.
    for _ in 0..100 {
        let (server, is_over) = (Arc::clone(&server), Arc::clone(&is_over));
        asking.spawn(async move {
            let request = server.example(Request::GetInstallation).without("Cookie");
            while !is_over.load(Ordering::Relaxed) {
                server.send(&request).await.did(Request::GetInstallation);
            }
        });
    }
    // Someone who is there, and someone who is trying to get in.
    for _ in 0..20 {
        for request in [Request::GetCompany, Request::AboutCode] {
            let got = server.send(&server.example(request)).await;
            got.got_through(request);
        }
    }
    is_over.store(true, Ordering::Relaxed);
    while let Some(ended) = asking.join_next().await {
        ended.unwrap();
    }
}

#[tokio::test]
async fn only_some_connections_and_requests_at_a_time() {
    let limits = Limits {
        connections: 1,
        requests: 1,
        ..Limits::default()
    };
    let server = Connected::start(limits, Screens::default()).await;
    // The second one waits for the first one to end.
    let first = server.connect().await;
    let request = Request::GetCompany;
    let asking = server.example(request);
    let mut second = server.connect().await;
    second.write_all(&asking.bytes()).await.unwrap();
    let mut byte = [0];
    assert!(timeout(SHORT, second.peek(&mut byte)).await.is_err());
    drop(first);
    read_all(&mut second).await[0].got_through(request);

    let end = Arc::new(Notify::new());
    let (started, has_started) = oneshot::channel();
    let slow = tokio::spawn({
        let (work, end) = (Arc::clone(&server.work), Arc::clone(&end));
        async move {
            let task = async move {
                started.send(()).unwrap();
                end.notified().await;
            };
            work.run(task, LONG, |_| {}).await
        }
    });
    has_started.await.unwrap();
    let got = server.send(&asking).await;
    got.refuses(request, Code::TryAgain);
    end.notify_one();
    slow.await.unwrap().unwrap();
    server.send(&asking).await.got_through(request);
}

/// Something slow that was asked through a connection, and when it ends.
async fn slow_server(limits: Limits) -> (Server, Arc<Notify>, oneshot::Receiver<()>, TcpStream) {
    let (start, end) = (Arc::new(Notify::new()), Arc::new(Notify::new()));
    let (say, done) = oneshot::channel();
    let say = Arc::new(std::sync::Mutex::new(Some(say)));
    let server = Server::with(limits, |work| {
        let (start, end) = (Arc::clone(&start), Arc::clone(&end));
        let issue = async move || {
            let (start, end, say) = (Arc::clone(&start), Arc::clone(&end), Arc::clone(&say));
            let task = async move {
                start.notify_one();
                end.notified().await;
                let _ = say.lock().unwrap().take().unwrap().send(());
                "issued"
            };
            work.run(task, LONG, |_| {}).await.unwrap_or("lost")
        };
        Router::new().route("/issue", get(issue))
    })
    .await;
    let mut connection = server.connect().await;
    let ask = b"GET /issue HTTP/1.1\r\nHost: a\r\n\r\n";
    connection.write_all(ask).await.unwrap();
    timeout(LONG, start.notified()).await.unwrap();
    (server, end, done, connection)
}

#[tokio::test]
async fn what_started_ends_even_if_the_connection_is_cut() {
    let (_server, end, done, connection) = slow_server(Limits::default()).await;
    drop(connection);
    // Time for the server to notice.
    sleep(SHORT).await;
    end.notify_one();
    timeout(LONG, done).await.unwrap().unwrap();
}

#[tokio::test]
async fn stopping_waits_for_what_already_started() {
    let (server, end, _done, mut connection) = slow_server(Limits::default()).await;
    // Someone else is connected, and already has their answer.
    let mut idle = server.connect().await;
    let ask = b"GET /other HTTP/1.1\r\nHost: a\r\n\r\n";
    idle.write_all(ask).await.unwrap();
    timeout(LONG, idle.readable()).await.unwrap().unwrap();
    server.stop.send(()).unwrap();
    assert_eq!(read_all(&mut idle).await.len(), 1);
    sleep(SHORT).await;
    assert!(!server.running.is_finished());
    assert!(TcpStream::connect(server.address).await.is_err());
    end.notify_one();
    let got = read_all(&mut connection).await;
    assert_eq!(got[0].body, b"issued");
    timeout(LONG, server.running).await.unwrap().unwrap();
}

/// Someone asked to issue, and then their network failed.
#[tokio::test]
async fn stopping_waits_even_if_the_connection_was_cut() {
    let (server, end, done, connection) = slow_server(Limits::default()).await;
    drop(connection);
    server.stop.send(()).unwrap();
    sleep(2 * SHORT).await;
    assert!(!server.running.is_finished());
    end.notify_one();
    timeout(LONG, done).await.unwrap().unwrap();
    timeout(LONG, server.running).await.unwrap().unwrap();
}

/// Without this, whoever never sends the rest would keep the program from stopping.
#[tokio::test]
async fn stopping_does_not_wait_for_a_body_that_never_comes() {
    let limits = Limits {
        goodbye: SHORT,
        ..Limits::default()
    };
    let server = Connected::start(limits, Screens::default()).await;
    let mut connection = server.connect().await;
    let head = server.example(Request::SignIn).head();
    let head = format!("{head}Content-Length: 1000\r\n\r\n{{");
    connection.write_all(head.as_bytes()).await.unwrap();
    sleep(SHORT).await;
    let Connected { server, .. } = server;
    server.stop.send(()).unwrap();
    // Less than what a body can take.
    let most = limits.body / 3;
    timeout(most, server.running).await.unwrap().unwrap();
}

/// Writes in the log when it's dropped, which for a task that was aborted is when it really ends.
struct Says(&'static str);

impl Drop for Says {
    fn drop(&mut self) {
        log::note(self.0);
    }
}

/// Nothing here depends on the time: the check only ends when the test lets go of the only thread there is.
#[tokio::test]
async fn it_only_says_that_it_stopped_after_everything_ended() {
    let watching = tokio::spawn(async {
        let _says = Says("the check ended");
        pending::<()>().await;
    });
    yield_now().await;
    let close = async { log::note("Postgres is closed") };
    let mut ending = pin!(wind_down(watching, close, LONG));
    let first = ending
        .as_mut()
        .poll(&mut Context::from_waker(Waker::noop()));
    assert!(first.is_pending());
    let written = || log::WRITTEN.with_borrow(Vec::clone);
    assert_eq!(written(), [""; 0]);
    ending.await;
    let expected = ["the check ended", "Postgres is closed", "stopped"];
    assert_eq!(written(), expected);
}

/// Such as a query to a machine that is gone.
#[tokio::test]
async fn stopping_does_not_wait_for_postgres_forever() {
    let watching = tokio::spawn(async {});
    let ending = wind_down(watching, pending(), SHORT);
    timeout(LONG, ending).await.unwrap();
    assert_eq!(log::WRITTEN.with_borrow(Vec::clone), ["stopped"]);
}

/// The success of a request that isn't connected yet, and what a failure always has.
#[tokio::test]
async fn a_success_is_what_the_contract_says() {
    let saved = SavedDraft {
        id: Uuid::from_u128(1),
        revision: 1,
        changed_at: Some(0),
    };
    let entry = crate::log::Entry::new(Request::SaveDraft.spec(), &Origin::parse(HERE).unwrap());
    let respond = async |result: Result<Answer, Failure>| {
        let mut response = crate::answer::finish(&entry, result, &Limits::default());
        crate::answer::protect(&mut response);
        let (parts, body) = response.into_parts();
        let headers = parts.headers.iter();
        let headers =
            headers.map(|(name, value)| (name.to_string(), value.to_str().unwrap().into()));
        let Ok(body) = to_bytes(body, 10_000).await else {
            panic!("the body can't be read");
        };
        Got {
            status: parts.status.as_u16(),
            cookies: vec![],
            headers: headers.collect(),
            body: body.into(),
        }
    };
    let got = respond(Answer::json_with(StatusCode::CREATED, &saved)).await;
    assert_eq!(got.answers(Request::SaveDraft)["revision"], json!(1));
    let session = Session::parse(&"a".repeat(64)).unwrap();
    let cookies = session::start(Uuid::nil(), &session, &[]).unwrap();
    let entry_now = json!({"entry": session.entry()});
    let got = respond(Answer::json(&entry_now).map(|it| it.with_cookies(cookies))).await;
    assert_eq!(got.answers(Request::ChangePassword), entry_now);
    assert!(
        got.header("set-cookie")
            .unwrap()
            .starts_with("__Host-session-00000000000000000000000000000000=")
    );
    // However someone gets to it, an internal error can always be found in the log.
    for failure in [Failure::internal("on purpose"), Code::InternalError.into()] {
        let problem = respond(Err(failure)).await;
        let problem = problem.refuses(Request::SaveDraft, Code::InternalError);
        assert_eq!(problem.support_id, Some(entry.id.to_string()));
    }
    for &code in COMMON_ERRORS {
        respond(Err(code.into()))
            .await
            .refuses(Request::SaveDraft, code);
    }
}

/// The length goes first, so a file that ends before it can't look whole.
#[tokio::test]
async fn half_a_file_is_an_error() {
    let folder = Folder::new(&[("whole", "<AuditFile/>"), ("cut", "<AuditFile/>")]);
    for (name, is_whole) in [("whole", true), ("cut", false)] {
        let path = folder.0.join(name);
        let answer = Answer::file(fs::File::open(&path).unwrap(), "application/xml", "a.xml");
        if !is_whole {
            fs::write(&path, "<Audit").unwrap();
        }
        let entry =
            crate::log::Entry::new(Request::ExportSaft.spec(), &Origin::parse(HERE).unwrap());
        let response = crate::answer::finish(&entry, Ok(answer.unwrap()), &Limits::default());
        assert_eq!(response.body().size_hint().exact(), Some(12));
        let read = to_bytes(response.into_body(), 100).await;
        assert_eq!(read.is_ok(), is_whole, "{name}");
    }
}

/// Whoever comes behind slow connections waits as long as the files are, and not an hour for a small one.
#[tokio::test]
async fn a_longer_file_has_more_time_to_leave() {
    let folder = Folder::new(&[("file", &"a".repeat(1000))]);
    for (slowest, is_whole) in [(100, true), (1_000_000, false)] {
        let limits = Limits {
            download: SHORT,
            slowest,
            ..Limits::default()
        };
        let file = fs::File::open(folder.0.join("file")).unwrap();
        let answer = Answer::file(file, "application/xml", "a.xml").unwrap();
        let entry =
            crate::log::Entry::new(Request::ExportSaft.spec(), &Origin::parse(HERE).unwrap());
        let response = crate::answer::finish(&entry, Ok(answer), &limits);
        sleep(3 * SHORT).await;
        let read = to_bytes(response.into_body(), 2000).await;
        assert_eq!(read.is_ok(), is_whole, "{slowest}");
    }
}

/// Only runs when the next test asks for it, in another process.
#[test]
#[ignore = "it panics on purpose"]
fn panics() {
    crate::log::hide_panic_messages();
    panic!("segredo");
}

#[test]
fn a_panic_only_says_where() {
    let output = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "tests::panics", "--ignored", "--nocapture"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    let said = [output.stdout, output.stderr].concat();
    let said = String::from_utf8(said).unwrap();
    assert!(said.contains("panic at ") && said.contains("tests.rs:"));
    assert!(!said.contains("segredo"));
}

/// A folder that is deleted in the end.
struct Folder(PathBuf);

impl Folder {
    fn new(files: &[(&str, &str)]) -> Self {
        let folder = std::env::temp_dir().join(format!("open-fatura-{}", Uuid::new_v4()));
        for (name, content) in files {
            let file = folder.join(name);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, content).unwrap();
        }
        Self(folder)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[tokio::test]
async fn the_screens_are_served() {
    let folder = Folder::new(&[
        ("screens/index.html", "<!doctype html>"),
        ("screens/favicon.svg", "<svg/>"),
        ("screens/assets/index-abc.js", "1"),
        ("screens/.env", "segredo"),
        ("private.txt", "segredo"),
    ]);
    let screens = Screens::load(&folder.0.join("screens")).unwrap();
    let server = Connected::start(Limits::default(), screens).await;
    let page = "text/html; charset=utf-8";
    let forever = "public, max-age=31536000, immutable";
    for (path, kind, cache, body) in [
        ("/", page, "no-cache", "<!doctype html>"),
        ("/index.html", page, "no-cache", "<!doctype html>"),
        // Only the screens know this one.
        (
            "/empresas/1/rascunhos?a=1",
            page,
            "no-cache",
            "<!doctype html>",
        ),
        ("/application", page, "no-cache", "<!doctype html>"),
        ("/favicon.svg", "image/svg+xml", "no-cache", "<svg/>"),
        (
            "/assets/index-abc.js",
            "text/javascript; charset=utf-8",
            forever,
            "1",
        ),
    ] {
        // Whoever opens it from an email comes from another site.
        let asking = Asking::new("GET", path)
            .without("Sec-Fetch-Site")
            .with("Sec-Fetch-Site", "cross-site");
        let got = server.send(&asking).await;
        assert_eq!((got.status, got.header("content-type")), (200, Some(kind)));
        assert_eq!(got.header("cache-control"), Some(cache));
        assert_eq!(got.body, body.as_bytes());
        got.is_protected();
    }
    for path in [
        "/assets/index-old.js",
        "/assets/",
        "/old.js",
        "/.env",
        "/../private.txt",
        "/%2e%2e/private.txt",
        "/assets/../../private.txt",
        "/app/unknown",
        "/api/v1",
    ] {
        let got = server.send(&Asking::new("GET", path)).await;
        got.refuses(Request::GetCustomer, Code::NotFound);
    }
}

#[test]
fn a_folder_that_is_not_of_the_screens_is_refused() {
    let folder = Folder::new(&[("private.txt", "segredo")]);
    assert!(Screens::load(&folder.0).unwrap_err().contains("index.html"));
    fs::write(folder.0.join("index.html"), "").unwrap();
    assert!(Screens::load(&folder.0).is_ok());
    std::os::unix::fs::symlink("/etc/hosts", folder.0.join("hosts.txt")).unwrap();
    assert!(Screens::load(&folder.0).unwrap_err().contains("hosts.txt"));
    fs::remove_file(folder.0.join("hosts.txt")).unwrap();
    let large = fs::File::create(folder.0.join("large")).unwrap();
    large.set_len(64 * 1024 * 1024 + 1).unwrap();
    assert!(Screens::load(&folder.0).unwrap_err().contains("grande"));
}
