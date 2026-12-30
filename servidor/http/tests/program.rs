// SPDX-License-Identifier: AGPL-3.0-or-later
//! The program itself, as whoever installs it runs it.
#![allow(clippy::unwrap_used)]

#[path = "../../tests/common/mod.rs"]
mod common;

use common::{ADMIN, APP, Company, OWNER, Server, Signing};
use open_fatura_servidor::{Issuer, is_migrated};
use sqlx::{AssertSqlSafe, Executor};
use std::ffi::OsString;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

const ORIGIN: &str = "https://faturas.exemplo.pt";

fn program() -> Command {
    let mut program = Command::new(env!("CARGO_BIN_EXE_open-fatura"));
    program
        .env_clear()
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    program
}

/// What the program needs. Nothing here prints.
struct Place {
    postgres: Server,
    signing: Signing,
}

impl Place {
    async fn new() -> Self {
        let postgres = Server::new().await;
        let signing = Signing::of_a_producer(&postgres);
        Self { postgres, signing }
    }

    fn variables(&self) -> Vec<(&'static str, OsString)> {
        vec![
            ("OPEN_FATURA_ORIGIN", ORIGIN.into()),
            ("OPEN_FATURA_LISTEN", "127.0.0.1:0".into()),
            ("OPEN_FATURA_DATABASE", self.postgres.address().into()),
            ("OPEN_FATURA_SIGNING", self.signing.socket().into()),
            ("OPEN_FATURA_PRINTING", "/bin/cat".into()),
            ("OPEN_FATURA_KEYS", self.signing.keys().into()),
            ("OPEN_FATURA_COMPANIES", "/nowhere/empresas".into()),
        ]
    }
}

/// The program here has no producer, so it only takes what was issued by a version with a real one.
async fn issuer(place: &Place) -> Issuer {
    let Place { postgres, signing } = place;
    let producer = common::real_producer();
    common::issuer_by(producer, postgres, signing.key(), signing.program()).await
}

struct Running {
    child: Child,
    address: String,
    log: BufReader<std::process::ChildStderr>,
}

impl Running {
    fn start(place: &Place) -> Self {
        let mut program = program();
        program.arg("serve").envs(place.variables());
        let mut child = program.spawn().unwrap();
        let log = BufReader::new(child.stderr.take().unwrap());
        // Before anything that can fail, because this is what ends the program.
        let mut running = Self {
            child,
            address: String::new(),
            log,
        };
        // Until there is a producer to put in it (src/producer.rs).
        let line = running.next_line();
        assert!(
            line.contains("não emite documentos, porque não diz quem a produz"),
            "{line}"
        );
        // Everyone works without the list of companies, and whoever reads this knows that nobody counts them.
        let line = running.next_line();
        assert!(line.contains("OPEN_FATURA_COMPANIES não existe"), "{line}");
        let line = running.next_line();
        running.address = line.trim().strip_prefix("ready at ").unwrap().into();
        running
    }

    fn connect(&self) -> TcpStream {
        let connection = TcpStream::connect(&self.address).unwrap();
        connection
            .set_read_timeout(Some(Duration::from_secs(20)))
            .unwrap();
        connection
    }

    fn send(&self, request: &str) -> String {
        let mut connection = self.connect();
        connection.write_all(request.as_bytes()).unwrap();
        let mut answer = String::new();
        connection.read_to_string(&mut answer).unwrap();
        answer
    }

    /// What it writes next. If it takes too long the program ends, and there is nothing to read.
    fn next_line(&mut self) -> String {
        let id = self.child.id().to_string();
        let (done, wait) = mpsc::channel::<()>();
        std::thread::spawn(move || {
            if wait.recv_timeout(Duration::from_secs(20)) == Err(RecvTimeoutError::Timeout) {
                let _ = Command::new("kill").args(["-KILL", &id]).status();
            }
        });
        let mut line = String::new();
        self.log.read_line(&mut line).unwrap();
        drop(done);
        line
    }

    /// Asks it to stop, and gives everything that it wrote.
    fn stop(mut self, signal: &str) -> String {
        let id = self.child.id().to_string();
        let sent = Command::new("kill").args([signal, &id]).status();
        assert!(sent.unwrap().success());
        let limit = Instant::now() + Duration::from_secs(20);
        let status = loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                break status;
            }
            assert!(Instant::now() < limit, "it doesn't stop");
            std::thread::sleep(Duration::from_millis(10));
        };
        assert!(status.success());
        let mut written = String::new();
        self.log.read_to_string(&mut written).unwrap();
        let mut output = self.child.stdout.take().unwrap();
        output.read_to_string(&mut written).unwrap();
        written
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.child.kill();
    }
}

/// Puts something that nobody else can know in every place where a request can have it.
#[tokio::test]
async fn nothing_of_a_request_gets_to_the_log() {
    let place = Place::new().await;
    let ours = Company::new(&place.postgres, 1).await;
    let running = Running::start(&place);
    let (company, cookie) = (&*ours.id.to_string(), ours.ana.expose());
    let entry = ours.ana.entry();
    let here = ours.id.simple();
    let common = format!(
        "Host: segredo-host\r\nOrigin: {ORIGIN}\r\nSec-Fetch-Site: same-origin\r\n\
         User-Agent: segredo-agent\r\nX-Segredo-Header: segredo\r\nAuthorization: Bearer segredo\r\n\
         Cookie: __Host-session-{here}=1.{cookie}; segredo=segredo\r\nOpen-Fatura-Entry: {entry}\r\n\
         Connection: close\r\n"
    );
    let customer = format!(
        r#"{{"code": null, "nif": "599999993", "name": "segredo", "address": "segredo",
            "city": null, "postal_code": null, "country": "PT", "{cookie}": 1}}"#
    );
    let mut answers = Vec::new();
    for (line, kind, body) in [
        (
            "POST /app/session".to_string(),
            "application/json",
            r#"{"nif": "599999993", "login": "segredo", "password": "segredo"}"#,
        ),
        (
            format!("POST /app/companies/{company}/session"),
            "application/json",
            r#"{"login": "segredo", "password": "segredo"}"#,
        ),
        // Someone writes the password in the wrong place, or the JSON is broken.
        (
            "POST /app/session?password=segredo".into(),
            "application/json",
            r#"{"login": "segredo", "password": 599999993}"#,
        ),
        (
            "POST /app/session".into(),
            "application/json",
            r#"{"segredo"#,
        ),
        ("POST /app/session".into(), "text/segredo", "segredo"),
        (
            format!("POST /app/companies/{company}/codes/about"),
            "application/json",
            r#"{"code": "segredo"}"#,
        ),
        (
            format!("PUT /app/companies/{company}/customers/{company}"),
            "application/json",
            &customer,
        ),
        (
            format!("GET /app/companies/{company}/customers?q=segredo&after=segredo"),
            "application/json",
            "",
        ),
        (
            format!("GET /app/companies/{company}/customers?segredo=599999993"),
            "application/json",
            "",
        ),
        (
            format!("GET /app/companies/segredo/drafts/{cookie}"),
            "application/json",
            "",
        ),
        ("GET /app/segredo".into(), "application/json", ""),
        (
            "GET /segredo?segredo=segredo".into(),
            "application/json",
            "",
        ),
        ("SEGREDO /app/session".into(), "application/json", ""),
    ] {
        let length = body.len();
        // Without it, nobody would look at the body of a record.
        let new = if line.starts_with("PUT ") {
            "If-None-Match: *\r\n"
        } else {
            ""
        };
        answers.push(running.send(&format!(
            "{line} HTTP/1.1\r\n{common}{new}Content-Type: {kind}\r\nContent-Length: {length}\r\n\r\n{body}"
        )));
    }
    // This one tells the person which company it is, and the log still says nothing.
    let sessions = running.send(&format!("GET /app/sessions HTTP/1.1\r\n{common}\r\n"));
    assert!(sessions.contains(company));
    // What Postgres says when something is wrong there can have a whole row.
    let mut admin = place.postgres.connect(common::ADMIN).await;
    let fail = "create or replace function about_session(p_session bytea, p_company uuid)
            returns table (login text, must_change boolean, company_name text, nif text, code text, role text)
            language plpgsql as $$
        begin
            raise exception 'segredo' using detail = 'segredo', constraint = 'o segredo';
        end $$";
    admin.execute(fail).await.unwrap();
    let failed = running.send(&format!(
        "GET /app/companies/{company}/session HTTP/1.1\r\n{common}\r\n"
    ));
    // From another site.
    let other = common.replace(ORIGIN, "https://segredo.exemplo.pt");
    running.send(&format!(
        "GET /app/companies/{company}/session HTTP/1.1\r\n{other}\r\n"
    ));
    // Not even HTTP. The connection can be cut before all of it is sent.
    let long = format!("GET /{} HTTP/1.1\r\n\r\n", "segredo".repeat(20_000));
    for wrong in ["segredo segredo segredo\r\n\r\n", &long] {
        let mut connection = running.connect();
        let _ = connection.write_all(wrong.as_bytes());
        let _ = connection.read_to_end(&mut Vec::new());
    }

    let log = running.stop("-TERM");
    let lower = log.to_lowercase();
    for secret in [
        "segredo",
        "599999993",
        &cookie,
        &entry,
        company,
        "empresa de exemplo",
    ] {
        assert!(!lower.contains(secret), "part of a request is in the log");
        assert!(answers.iter().all(|it| !it.to_lowercase().contains(secret)));
    }
    // It has what is needed to find what happened.
    let (_, id) = failed.split_once(r#""support_id":""#).unwrap();
    let line = log
        .lines()
        .find(|line| line.starts_with(&id[..36]))
        .unwrap();
    assert!(line.contains(" GET /app/companies/{company}/session 500 InternalError "));
    assert!(line.ends_with(": Postgres P0001, ?"));
    // Whoever wrote the wrong address in the configuration finds it here.
    let expected = log
        .lines()
        .find(|line| line.contains(" OtherSite "))
        .unwrap();
    assert!(expected.ends_with(&format!(": expected {ORIGIN}")));
    let customers = "GET /app/companies/{company}/customers 400 InvalidRequest ";
    assert!(log.contains(customers));
}

/// Whoever has it comes into the company.
#[tokio::test]
async fn a_code_to_come_in_is_only_in_the_answer_that_gives_it() {
    let place = Place::new().await;
    let ours = Company::new(&place.postgres, 1).await;
    let running = Running::start(&place);
    let (company, person) = (ours.id, ours.user);
    let (cookie, entry) = (ours.chefe.expose(), ours.chefe.entry());
    let here = company.simple();
    let ask = |line: &str, body: &str| {
        let length = body.len();
        running.send(&format!(
            "{line} HTTP/1.1\r\nHost: a\r\nOrigin: {ORIGIN}\r\nSec-Fetch-Site: same-origin\r\n\
             Cookie: __Host-session-{here}=1.{cookie}\r\nOpen-Fatura-Entry: {entry}\r\nConnection: close\r\n\
             Content-Type: application/json\r\nContent-Length: {length}\r\n\r\n{body}"
        ))
    };
    let code_in = |answer: &str| {
        let (_, code) = answer.split_once(r#""code":""#).unwrap();
        code[..39].to_string()
    };
    let invite = format!("POST /app/companies/{company}/invitations");
    let invited = ask(
        &invite,
        r#"{"user_code": "rita", "name": "Rita", "role": "member"}"#,
    );
    let recovery = format!("POST /app/companies/{company}/people/{person}/recovery");
    let offered = ask(&recovery, "");
    let codes = [code_in(&invited), code_in(&offered)];
    let about = |code: &str| format!(r#"{{"code": "{code}"}}"#);
    let mut answers = vec![
        ask(&format!("GET /app/companies/{company}/people"), ""),
        // Someone else with the same user code, and someone who asks for what doesn't exist.
        ask(
            &invite,
            r#"{"user_code": "rita", "name": "Rui", "role": "member"}"#,
        ),
        ask(
            &format!("GET /app/companies/{company}/codes/{}", codes[0]),
            "",
        ),
        ask(
            &format!("GET /app/companies/{company}/session?code={}", codes[0]),
            "",
        ),
    ];
    for code in &codes {
        answers.push(ask(
            &format!("POST /app/companies/{company}/codes/about"),
            &about(code),
        ));
    }
    assert!(answers[4].starts_with("HTTP/1.1 200"));
    let log = running.stop("-TERM");
    for code in &codes {
        assert_eq!(code.matches('-').count(), 7);
        for shown in [code.clone(), code.replace('-', "")] {
            assert!(!log.contains(&shown), "a code is in the log");
            assert!(answers.iter().all(|it| !it.contains(&shown)));
        }
    }
}

#[tokio::test]
async fn it_stops_when_asked() {
    let place = Place::new().await;
    Company::new(&place.postgres, 1).await;
    for signal in ["-TERM", "-INT"] {
        let running = Running::start(&place);
        // Someone is connected, and may have more to ask.
        let mut connection = running.connect();
        let ask = b"GET /health HTTP/1.1\r\nHost: a\r\n\r\n";
        connection.write_all(ask).unwrap();
        let mut start = [0; 12];
        connection.read_exact(&mut start).unwrap();
        assert_eq!(&start, b"HTTP/1.1 200");
        let log = running.stop(signal);
        assert!(log.ends_with("stopped\n"), "{log}");
    }
}

/// Whoever keeps the log can stop reading it.
#[tokio::test]
async fn a_log_that_nobody_reads_stops_nothing() {
    let place = Place::new().await;
    Company::new(&place.postgres, 1).await;
    let running = Running::start(&place);
    let nowhere = uuid::Uuid::nil();
    let ask = format!("GET /app/companies/{nowhere}/session HTTP/1.1\r\nHost: a\r\n");
    let asks = format!(
        "{}{ask}Connection: close\r\n\r\n",
        format!("{ask}\r\n").repeat(49)
    );
    // Much more than what fits between two programs.
    for _ in 0..200 {
        let answers = running.send(&asks);
        assert_eq!(answers.matches("HTTP/1.1 401 ").count(), 50);
    }
    running.stop("-TERM");
}

#[tokio::test]
async fn a_wrong_start_says_why() {
    let output = program().output().unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(
        String::from_utf8(output.stderr)
            .unwrap()
            .contains("open-fatura serve")
    );

    let place = Place::new().await;
    Company::new(&place.postgres, 1).await;
    let running = Running::start(&place);
    let elsewhere = place.postgres.address().replace("open_fatura", "other");
    for (name, value, reason) in [
        ("OPEN_FATURA_ORIGIN", "http://192.168.1.10", "HTTPS"),
        (
            "OPEN_FATURA_LISTEN",
            &*running.address,
            "Não foi possível usar",
        ),
        ("OPEN_FATURA_SCREENS", "/nowhere", "index.html"),
        ("OPEN_FATURA_SCREEN", "/nowhere", "não existe"),
        // Only the version with the made-up producer knows it.
        #[cfg(not(feature = "example-producer"))]
        ("OPEN_FATURA_EXAMPLE_EMAILS", "yes", "não existe"),
        ("OPEN_FATURA_KEYS", "/nowhere", "ler a pasta"),
        ("OPEN_FATURA_DATABASE", &elsewhere, "create-company"),
    ] {
        let mut program = program();
        program.arg("serve").envs(place.variables());
        // Where a password would be.
        program.env("PGPASSWORD", "segredo");
        let output = program.env(name, value).output().unwrap();
        assert_eq!(output.status.code(), Some(1));
        let said = String::from_utf8(output.stderr).unwrap();
        assert!(said.contains(reason), "{said}");
        assert!(!said.contains("segredo"), "{said}");
    }
}

/// Without anyone asking, and it never stays only in the log.
#[tokio::test]
async fn it_checks_the_documents_when_it_starts() {
    let place = Place::new().await;
    let postgres = &place.postgres;
    let company = Company::new(postgres, 1).await;
    let issuer = issuer(&place).await;
    let mut app = postgres.connect(APP).await;
    for _ in 0..2 {
        let draft = company.draft(&mut app).await;
        company.issue(&issuer, draft).await.unwrap();
    }
    let mut admin = postgres.connect(common::ADMIN).await;
    let change = "set session_replication_role = replica;
        update documents set customer_name = 'Outro' where number = 1";
    admin.execute(change).await.unwrap();
    let mut running = Running::start(&place);
    // It's in the database before it's in the log, and stopping in between would lose the line.
    let line = running.next_line();
    let expected = format!("company {} is stopped: 1 problems", company.id);
    assert!(line.starts_with(&expected), "{line}");
    // Whoever hosts it sees this before anything else.
    assert!(
        line.trim_end()
            .ends_with("open-fatura describe-stopped-company"),
        "{line}"
    );
    let stopped = "select count(*) from integrity_failures where closed_at is null";
    assert_eq!(company.get::<i64>(&mut app, stopped).await, 1);
}

/// A program that was killed while exporting left everything about the customers of a company there. It can also be
/// what fills the disk, and then there is no Postgres until it goes away.
#[test]
fn a_file_that_was_left_behind_goes_away_before_anything_else() {
    let temporary = std::env::temp_dir().join(format!("open-fatura-test-{}", uuid::Uuid::new_v4()));
    fs::create_dir(&temporary).unwrap();
    let [dead, in_use] = [1, 2].map(|id| {
        let name = format!("open-fatura-saft-{}", uuid::Uuid::from_u128(id));
        let folder = temporary.join(name);
        fs::create_dir(&folder).unwrap();
        fs::write(folder.join("saft.xml.1.partial"), "<AuditFile>").unwrap();
        folder
    });
    // The version from before, which is still ending.
    let lock = fs::File::open(&in_use).unwrap();
    lock.lock().unwrap();
    let nobody = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = nobody.local_addr().unwrap();
    drop(nobody);
    let variables = [
        ("OPEN_FATURA_ORIGIN", ORIGIN.into()),
        ("OPEN_FATURA_LISTEN", "127.0.0.1:0".into()),
        (
            "OPEN_FATURA_DATABASE",
            format!("postgres://{address}/open_fatura"),
        ),
        ("OPEN_FATURA_SIGNING", "/nowhere".into()),
        ("OPEN_FATURA_PRINTING", "/bin/cat".into()),
        ("OPEN_FATURA_KEYS", "/nowhere".into()),
        ("TMPDIR", temporary.to_str().unwrap().to_string()),
    ];
    let mut child = program().arg("serve").envs(variables).spawn().unwrap();
    let limit = Instant::now() + Duration::from_secs(20);
    while dead.exists() && Instant::now() < limit {
        std::thread::sleep(Duration::from_millis(10));
    }
    let _ = child.kill();
    let _ = child.wait();
    let left = (dead.exists(), in_use.join("saft.xml.1.partial").exists());
    fs::remove_dir_all(temporary).unwrap();
    assert_eq!(left, (false, true));
}

/// The company stops because someone opened a document, and not only once a day.
#[tokio::test]
async fn the_log_says_which_company_stopped() {
    let place = Place::new().await;
    let postgres = &place.postgres;
    let company = Company::new(postgres, 1).await;
    let issuer = issuer(&place).await;
    let mut app = postgres.connect(APP).await;
    let mut admin = postgres.connect(common::ADMIN).await;
    let mut running = Running::start(&place);
    // The first check has nothing to find.
    assert_eq!(
        running.next_line(),
        "checked the documents of 1 companies\n"
    );
    let mut documents = Vec::new();
    for _ in 0..2 {
        let draft = company.draft(&mut app).await;
        documents.push(company.issue(&issuer, draft).await.unwrap().id);
    }
    let change = "set session_replication_role = replica;
        update documents set customer_name = 'Outro'";
    admin.execute(change).await.unwrap();
    let common = format!(
        "Host: here\r\nOrigin: {ORIGIN}\r\nContent-Type: application/json\r\n\
         Cookie: __Host-session-{}=1.{}\r\nOpen-Fatura-Entry: {}\r\nConnection: close\r\n",
        company.id.simple(),
        company.ana.expose(),
        company.ana.entry()
    );
    let path = format!("/app/companies/{}/documents", company.id);
    let [first, second] = documents[..] else {
        unreachable!()
    };
    for line in [
        format!("GET {path}/{first}"),
        format!("POST {path}/{second}/pdf"),
    ] {
        let answer = running.send(&format!("{line} HTTP/1.1\r\n{common}\r\n"));
        assert!(answer.contains("company_stopped"), "{line}");
    }
    let log = running.stop("-TERM");
    let expected = format!("company {} is stopped: 1 problems", company.id);
    assert_eq!(log.matches(&expected).count(), 2, "{log}");
}

/// Whoever only has the log still knows what was missing.
#[tokio::test]
async fn the_log_says_the_code_of_a_busy_postgres() {
    let place = Place::new().await;
    let mut admin = place.postgres.connect(ADMIN).await;
    let full = "alter role open_fatura_app connection limit 0;
        alter role open_fatura_checks connection limit 0;
        alter role open_fatura_owner connection limit 0";
    admin.execute(full).await.unwrap();
    let mut child = program().arg("serve").envs(place.variables()).spawn();
    let child = child.as_mut().unwrap();
    let mut said = String::new();
    let mut log = BufReader::new(child.stderr.take().unwrap());
    log.read_line(&mut said).unwrap();
    let id = child.id().to_string();
    let sent = Command::new("kill").args(["-TERM", &id]).status();
    assert!(sent.unwrap().success());
    assert!(child.wait().unwrap().success());
    assert!(said.contains("À espera do Postgres."), "{said}");
    assert!(
        said.trim_end().ends_with("O código do erro é 53300."),
        "{said}"
    );
    assert!(!said.contains("too many"), "{said}");
}

/// Nobody has to guess that the machine or the port are wrong.
#[tokio::test]
async fn nobody_waits_for_postgres_without_knowing() {
    let place = Place::new().await;
    // Nothing answers in a port that was just closed.
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = port.local_addr().unwrap().to_string();
    drop(port);
    let database = format!("postgres://{address}/segredo");
    let expected = "Nada responde no endereço em OPEN_FATURA_DATABASE.";

    let mut serve = program();
    serve.arg("serve").envs(place.variables());
    let mut child = serve
        .env("OPEN_FATURA_DATABASE", &database)
        .spawn()
        .unwrap();
    let mut said = String::new();
    let mut log = BufReader::new(child.stderr.take().unwrap());
    log.read_line(&mut said).unwrap();
    // It goes on waiting, and still stops when asked.
    assert!(child.try_wait().unwrap().is_none());
    let id = child.id().to_string();
    let sent = Command::new("kill").args(["-TERM", &id]).status();
    assert!(sent.unwrap().success());
    assert!(child.wait().unwrap().success());

    let mut migrate = program();
    migrate
        .arg("migrate")
        .env("OPEN_FATURA_DATABASE", &database);
    let output = migrate.output().unwrap();
    assert_eq!(output.status.code(), Some(1));
    for said in [said, String::from_utf8(output.stderr).unwrap()] {
        assert!(said.contains(expected), "{said}");
        assert!(
            !said.contains(&address) && !said.contains("segredo"),
            "{said}"
        );
    }
}

/// Whoever writes a script stops there, and nothing changes in what isn't a copy.
#[tokio::test]
async fn a_version_is_only_tried_in_copies() {
    let postgres = Server::new().await;
    let keys = postgres.folder().join("keys");
    std::fs::create_dir(&keys).unwrap();
    let mut program = program();
    program.arg("try-update");
    program.env("OPEN_FATURA_DATABASE", postgres.address());
    program.env("OPEN_FATURA_KEYS", &keys);
    let output = program.output().unwrap();
    assert_eq!(output.status.code(), Some(1));
    let said = String::from_utf8(output.stderr).unwrap();
    assert!(said.contains("Nada mudou em nenhuma"), "{said}");
}

/// The two commands of a new installation, one after the other.
#[tokio::test]
async fn the_tables_are_made_with_a_command() {
    let postgres = Server::empty().await;
    let migrate = || {
        let mut program = program();
        program.arg("migrate");
        program.env("OPEN_FATURA_DATABASE", postgres.address());
        program.output().unwrap()
    };
    let mut app = postgres.connect(APP).await;
    assert!(!is_migrated(&mut app).await.unwrap());
    for _ in 0..2 {
        let output = migrate();
        assert!(output.status.success());
        assert!(output.stderr.is_empty());
    }
    assert!(is_migrated(&mut app).await.unwrap());

    // As if the extensions of Postgres were in a package that isn't installed. It says what to do, and works.
    let mut admin = postgres.connect(ADMIN).await;
    let name = "select current_database()";
    let name: String = sqlx::query_scalar(name)
        .fetch_one(&mut admin)
        .await
        .unwrap();
    let without =
        format!("drop extension fuzzystrmatch; revoke create on database {name} from {OWNER}");
    admin.execute(AssertSqlSafe(without)).await.unwrap();
    let output = migrate();
    assert!(output.status.success());
    let said = String::from_utf8(output.stderr).unwrap();
    assert!(
        said.contains("fuzzystrmatch") && said.contains("postgresql-contrib"),
        "{said}"
    );
    // There can be one database for each company, and an administrator has to know where to go.
    assert!(said.contains(&format!("in the database {name}")), "{said}");
}

/// From a new installation until someone can sign in, without anyone answering.
#[tokio::test]
async fn a_company_is_created_with_a_command() {
    let postgres = Server::empty().await;
    let folder = postgres.folder();
    let answers = folder.join("company.json");
    let company = r#"{"nif": "599999993", "name": "Empresa de Exemplo", "address": "Rua Um",
        "city": "Lisboa", "postal_code": "1000-001", "time_zone": "Europe/Lisbon",
        "kind": "sole_trader", "administrator": {"user_code": "rita", "name": "Rita"}}"#;
    std::fs::write(&answers, company).unwrap();
    let run = |arguments: &[&str]| {
        let mut program = program();
        program.args(arguments).stdin(Stdio::null());
        let output = program
            .env("OPEN_FATURA_DATABASE", postgres.address())
            .output()
            .unwrap();
        let said = [output.stdout, output.stderr].concat();
        (output.status.code(), String::from_utf8(said).unwrap())
    };
    let (answers, code) = (answers.to_str().unwrap(), folder.join("code"));
    let create = [
        "create-company",
        "--from",
        answers,
        "--yes",
        "--code-file",
        code.to_str().unwrap(),
    ];
    // First a place for the code, and then the company.
    let (status, said) = run(&create[..4]);
    assert_eq!(status, Some(1));
    assert!(said.contains("--code-file"), "{said}");
    let (status, said) = run(&create);
    assert_eq!(status, Some(0), "{said}");
    let kept = std::fs::read_to_string(&code).unwrap();
    assert!(!said.contains(kept.trim()));
    let once = open_fatura_servidor::Code::parse(&kept).unwrap();
    let pool = postgres.pool(APP).await;
    let access = open_fatura_servidor::Access::new(pool, Default::default());
    let access = access.await.unwrap();
    let password = common::made_up::made_up("right");
    access.join(&once, "rita", password).await.unwrap();
    access.sign_in("rita", password).await.unwrap();
    let (status, said) = run(&["list-companies"]);
    assert_eq!(status, Some(0));
    assert!(said.contains("entra como rita"), "{said}");
    // Whoever writes a script can tell this from something that failed.
    std::fs::remove_file(&code).unwrap();
    let (status, said) = run(&create);
    assert_eq!(status, Some(3));
    assert!(said.contains("Já existe uma empresa"), "{said}");

    // The same if it was done, and only then the screen is gone. Whoever tries again would lose the code.
    let login = folder.join("login.json");
    std::fs::write(&login, r#"{"login": "rita"}"#).unwrap();
    let mut admin = postgres.connect(common::ADMIN).await;
    let hold = "begin; select from sign_ins for update";
    admin.execute(hold).await.unwrap();
    let mut reset = program();
    reset.args(["reset-access", "--from", login.to_str().unwrap(), "--yes"]);
    reset.args(["--code-file", code.to_str().unwrap()]);
    reset.env("OPEN_FATURA_DATABASE", postgres.address());
    let reset = reset.stdin(Stdio::null()).stdout(Stdio::piped());
    let mut reset = reset.stderr(Stdio::piped()).spawn().unwrap();
    // Until the last thing that it says before doing it.
    let screen = BufReader::new(reset.stdout.take().unwrap());
    let mut lines = screen.lines().map(Result::unwrap);
    assert!(lines.any(|line| line.contains("podia gerar outro código")));
    drop(lines);
    admin.execute("rollback").await.unwrap();
    let output = reset.wait_with_output().unwrap();
    let said = String::from_utf8(output.stderr).unwrap();
    assert_eq!(output.status.code(), Some(4), "{said}");
    assert!(
        said.starts_with("A palavra-passe anterior já não serve"),
        "{said}"
    );
    let kept = std::fs::read_to_string(&code).unwrap();
    let again = open_fatura_servidor::Code::parse(&kept).unwrap();
    let password = common::made_up::made_up("other");
    access.recover(&again, password).await.unwrap();

    // Anything else in the arguments is a mistake, and isn't repeated.
    for wrong in [
        &["reset-access", "segredo"][..],
        &["segredo"],
        &["serve", "--yes"],
    ] {
        let (status, said) = run(wrong);
        assert_eq!(status, Some(2));
        assert!(said.contains("Uso:") && !said.contains("segredo"));
    }
    let refuse = "alter role open_fatura_owner nologin";
    admin.execute(refuse).await.unwrap();
    let (status, said) = run(&["list-companies"]);
    assert_eq!(status, Some(1));
    assert!(said.contains("a conta open_fatura_owner"), "{said}");
}

/// Someone put the database back in another machine, and lost the folder. What comes from the database is
/// only used after someone confirms it.
#[tokio::test]
async fn a_lost_key_comes_back_from_the_database() {
    let place = Place::new().await;
    let keys = place.postgres.folder().join("lost");
    std::fs::create_dir(&keys).unwrap();
    let run = |command: &str| {
        let mut program = program();
        program.arg(command).envs(place.variables());
        let output = program.env("OPEN_FATURA_KEYS", &keys).output().unwrap();
        let said = [output.stdout, output.stderr].concat();
        (output.status.success(), String::from_utf8(said).unwrap())
    };
    let (is_right, said) = run("recover-keys");
    assert!(!is_right && said.contains("ainda não tem chaves"), "{said}");
    let issuer = issuer(&place).await;
    let mut app = place.postgres.connect(APP).await;
    let company = Company::new(&place.postgres, 1).await;
    let draft = company.draft(&mut app).await;
    company.issue(&issuer, draft).await.unwrap();
    // One that isn't the one in the folder, and one from before the database kept them.
    let second = Signing::with_version(&place.postgres, 2);
    let others = format!(
        "insert into signing_keys (version, public_key) values (2, '{}'), (3, null)",
        second.key_text()
    );
    let mut owner = place.postgres.connect(common::OWNER).await;
    owner.execute(sqlx::AssertSqlSafe(others)).await.unwrap();

    let (is_right, said) = run("serve");
    assert!(
        !is_right && said.contains("open-fatura recover-keys"),
        "{said}"
    );
    // One of them is there, and is another.
    std::fs::copy(place.signing.keys().join("1.txt"), keys.join("2.txt")).unwrap();
    let (is_right, said) = run("serve");
    assert!(!is_right && said.contains("Falta a versão 1,"), "{said}");
    // The second time gives the same.
    for _ in 0..2 {
        let (is_right, said) = run("recover-keys");
        assert!(is_right, "{said}");
        for told in [
            "Versão 1: ficou em 1.por-confirmar.",
            "Versão 2: 2.txt é outra chave.",
            "Versão 3: a base de dados não a tem",
            "openssl pkey -in <chave privada> -pubout | diff - 1.por-confirmar",
        ] {
            assert!(said.contains(told), "{told}: {said}");
        }
    }
    // As the signing program and `openssl` write it.
    let made = std::fs::read(place.signing.keys().join("1.txt")).unwrap();
    let waiting = keys.join("1.por-confirmar");
    assert_eq!(std::fs::read(&waiting).unwrap(), made);
    let (is_right, said) = run("serve");
    assert!(!is_right && said.contains("ninguém a confirmou"), "{said}");
    assert!(
        said.contains("não a confirme: fale com quem produz"),
        "{said}"
    );
    // With the right one there too, changing the name would lose it.
    std::fs::write(keys.join("1.txt"), &made).unwrap();
    let (is_right, said) = run("serve");
    assert!(
        !is_right && said.contains("Tire de lá 1.por-confirmar"),
        "{said}"
    );
    assert!(!said.contains("no nome"), "{said}");
    std::fs::remove_file(keys.join("1.txt")).unwrap();
    std::fs::write(&waiting, "outra coisa").unwrap();
    let (is_right, _) = run("recover-keys");
    assert!(!is_right);
    assert_eq!(std::fs::read(&waiting).unwrap(), b"outra coisa");
    std::fs::rename(&waiting, keys.join("other")).unwrap();
    std::fs::write(keys.join("1.txt"), &made).unwrap();
    let (is_right, said) = run("recover-keys");
    assert!(is_right && said.contains("1.txt é a mesma."), "{said}");
    assert!(!said.contains("openssl"), "{said}");

    // With the right ones it starts, and says which version can't be used yet.
    std::fs::remove_file(keys.join("other")).unwrap();
    std::fs::copy(second.keys().join("2.txt"), keys.join("2.txt")).unwrap();
    let mut program = program();
    program.arg("serve").envs(place.variables());
    let mut child = program.env("OPEN_FATURA_KEYS", &keys).spawn().unwrap();
    let mut log = BufReader::new(child.stderr.take().unwrap()).lines();
    let said = log.next().unwrap().unwrap();
    let no_producer = log.next().unwrap().unwrap();
    let nobody_counts = log.next().unwrap().unwrap();
    let ready = log.next().unwrap().unwrap();
    child.kill().unwrap();
    child.wait().unwrap();
    assert!(said.contains("which key version 3 is"), "{said}");
    assert!(
        no_producer.contains("não diz quem a produz"),
        "{no_producer}"
    );
    assert!(
        nobody_counts.contains("ninguém dá por isso"),
        "{nobody_counts}"
    );
    assert!(ready.starts_with("ready at "), "{ready}");
}
