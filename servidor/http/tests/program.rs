// SPDX-License-Identifier: AGPL-3.0-or-later
//! The program itself, as whoever installs it runs it.
#![allow(clippy::unwrap_used)]

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::process::{Child, Command, Stdio};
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

struct Running {
    child: Child,
    address: String,
    log: BufReader<std::process::ChildStderr>,
}

impl Running {
    fn start() -> Self {
        let mut child = program()
            .arg("serve")
            .env("OPEN_FATURA_ORIGIN", ORIGIN)
            .env("OPEN_FATURA_LISTEN", "127.0.0.1:0")
            .spawn()
            .unwrap();
        let mut log = BufReader::new(child.stderr.take().unwrap());
        let mut line = String::new();
        log.read_line(&mut line).unwrap();
        let address = line.trim().strip_prefix("ready at ").unwrap().into();
        Self {
            child,
            address,
            log,
        }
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
#[test]
fn nothing_of_a_request_gets_to_the_log() {
    let running = Running::start();
    let company = "01980000-0000-7000-8000-000000000001";
    let cookie = "c00c1e".repeat(11)[..64].to_string();
    let common = format!(
        "Host: segredo-host\r\nOrigin: {ORIGIN}\r\nSec-Fetch-Site: same-origin\r\n\
         User-Agent: segredo-agent\r\nX-Segredo-Header: segredo\r\nAuthorization: Bearer segredo\r\n\
         Cookie: __Host-session={cookie}; segredo=segredo\r\nConnection: close\r\n"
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
            "POST /app/codes/about".into(),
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
        answers.push(running.send(&format!(
            "{line} HTTP/1.1\r\n{common}Content-Type: {kind}\r\nContent-Length: {length}\r\n\r\n{body}"
        )));
    }
    // From another site.
    let other = common.replace(ORIGIN, "https://segredo.exemplo.pt");
    running.send(&format!("GET /app/session HTTP/1.1\r\n{other}\r\n"));
    // Not even HTTP. The connection can be cut before all of it is sent.
    let long = format!("GET /{} HTTP/1.1\r\n\r\n", "segredo".repeat(20_000));
    for wrong in ["segredo segredo segredo\r\n\r\n", &long] {
        let mut connection = running.connect();
        let _ = connection.write_all(wrong.as_bytes());
        let _ = connection.read_to_end(&mut Vec::new());
    }

    let log = running.stop("-TERM");
    let lower = log.to_lowercase();
    for secret in ["segredo", "599999993", &cookie, company] {
        assert!(!lower.contains(secret), "part of a request is in the log");
        assert!(answers.iter().all(|it| !it.to_lowercase().contains(secret)));
    }
    // It has what is needed to find what happened.
    let (_, id) = answers[0].split_once(r#""support_id":""#).unwrap();
    let line = log
        .lines()
        .find(|line| line.starts_with(&id[..36]))
        .unwrap();
    assert!(line.contains(" POST /app/session 500 InternalError "));
    // Whoever wrote the wrong address in the configuration finds it here.
    let expected = log
        .lines()
        .find(|line| line.contains(" OtherSite "))
        .unwrap();
    assert!(expected.ends_with(&format!(": expected {ORIGIN}")));
    let customers = "GET /app/companies/{company}/customers 400 InvalidRequest ";
    assert!(log.contains(customers));
}

#[test]
fn it_stops_when_asked() {
    for signal in ["-TERM", "-INT"] {
        let running = Running::start();
        // Someone is connected, and may have more to ask.
        let mut connection = running.connect();
        let ask = b"GET /health HTTP/1.1\r\nHost: a\r\n\r\n";
        connection.write_all(ask).unwrap();
        let mut start = [0; 12];
        connection.read_exact(&mut start).unwrap();
        assert_eq!(&start, b"HTTP/1.1 200");
        assert!(running.stop(signal).ends_with("stopped\n"));
    }
}

/// Whoever keeps the log can stop reading it.
#[test]
fn a_log_that_nobody_reads_stops_nothing() {
    let running = Running::start();
    let ask = "GET /app/session HTTP/1.1\r\nHost: a\r\n";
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

#[test]
fn a_wrong_start_says_why() {
    let output = program().output().unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(
        String::from_utf8(output.stderr)
            .unwrap()
            .contains("open-fatura serve")
    );

    let running = Running::start();
    for (name, value, reason) in [
        ("OPEN_FATURA_ORIGIN", "http://192.168.1.10", "HTTPS"),
        (
            "OPEN_FATURA_LISTEN",
            &*running.address,
            "Não foi possível usar",
        ),
        ("OPEN_FATURA_SCREENS", "/nowhere", "index.html"),
        ("OPEN_FATURA_SCREEN", "/nowhere", "não existe"),
    ] {
        let mut program = program();
        program.arg("serve").env("OPEN_FATURA_ORIGIN", ORIGIN);
        let output = program.env(name, value).output().unwrap();
        assert_eq!(output.status.code(), Some(1));
        let said = String::from_utf8(output.stderr).unwrap();
        assert!(said.contains(reason), "{said}");
    }
}
