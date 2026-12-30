// SPDX-License-Identifier: AGPL-3.0-or-later
//! Someone asks for the SAF-T file. What is in it is tested in `servidor/tests/saft.rs`.

use super::*;
use crate::exports::HELD;

/// The company of the server exports from a folder that no other test uses.
async fn alone(limits: Limits) -> Connected {
    let place = Arc::new(Place::new().await);
    Connected::start_in(place, limits, Screens::default()).await
}

/// What is in the folder for temporary files.
fn left_over(server: &Connected) -> usize {
    let entries = fs::read_dir(&server.place.outside.temporary).unwrap();
    entries.count()
}

async fn is_empty_soon(server: &Connected) {
    is_empty_in(server, LONG).await;
}

async fn is_empty_in(server: &Connected, time: Duration) {
    let limit = Instant::now() + time;
    while left_over(server) > 0 {
        assert!(Instant::now() < limit, "the file stays there");
        sleep(SHORT / 10).await;
    }
}

fn export(server: &Connected, session: &Session, year: u16, month: Option<u8>) -> Asking {
    export_of(&server.company, session, year, month)
}

fn export_of(company: &Company, session: &Session, year: u16, month: Option<u8>) -> Asking {
    let body = json!({"year": year, "month": month});
    let ask = asking(company.id, Request::ExportSaft, Uuid::nil(), &body);
    ask.signed_in(session)
}

async fn exports_in_log(server: &Connected) -> i64 {
    let mut app = server.place.postgres.connect(APP).await;
    let log = "select count(*) from audit_log where action = 'exported SAF-T'";
    server.company.get(&mut app, log).await
}

/// Until line 2000, each with a long description.
const LONG_INVOICE: &str =
    "insert into draft_lines (company_id, draft_id, line_number, product_id, description,
        quantity, unit_price, discount_percent, vat_category, vat_percent, exemption_code)
    select l.company_id, l.draft_id, n, l.product_id, repeat('a', 200), l.quantity, l.unit_price,
        l.discount_percent, l.vat_category, l.vat_percent, l.exemption_code
    from draft_lines l, generate_series(4, 2000) n
    where l.line_number = 1 and l.draft_id = (select id from drafts order by id desc limit 1)";

impl Issuing<'_> {
    /// An invoice with this date, after running something on its draft.
    async fn issue_on(&mut self, date: &str, change: &str) -> Document {
        let company = self.server.company.clone();
        self.issue_of(&company, date, change).await
    }

    async fn issue_of(&mut self, company: &Company, date: &str, change: &str) -> Document {
        let draft = company.draft(&mut self.app).await;
        let change = format!("update drafts set date = '{date}' where id = '{draft}'; {change}");
        company.run(&mut self.app, &change).await.unwrap();
        company.issue(&self.issuer, draft).await.unwrap()
    }

    /// One that is much longer than what a connection keeps.
    async fn issue_long(&mut self, date: &str) {
        self.issue_on(date, LONG_INVOICE).await;
    }

    /// Another company, with one invoice.
    async fn another(&mut self, change: &str) -> Company {
        let company = Company::new(&self.server.place.postgres, 1).await;
        self.issue_of(&company, "2026-01-31", change).await;
        company
    }
}

/// Nothing can be written in the log of the company until this ends, but everybody can read it. So an export
/// stops with its file made, just before it says so.
async fn stop_exports(server: &Connected) -> PgConnection {
    let mut admin = server.place.postgres.connect(ADMIN).await;
    let lock = "begin; lock table audit_log in exclusive mode";
    admin.execute(lock).await.unwrap();
    admin
}

/// Waits until this many exports wait for that.
async fn are_waiting(server: &Connected, exports: i64) {
    let mut admin = server.place.postgres.connect(ADMIN).await;
    let waiting = "select count(*) from pg_stat_activity
        where wait_event_type = 'Lock' and usename = 'open_fatura_app'";
    let limit = Instant::now() + LONG;
    while sqlx::query_scalar::<_, i64>(waiting)
        .fetch_one(&mut admin)
        .await
        .unwrap()
        != exports
    {
        assert!(Instant::now() < limit, "nobody is exporting");
        sleep(SHORT / 10).await;
    }
}

#[tokio::test]
async fn the_file_comes_whole_and_nothing_stays() {
    let server = alone(Limits::default()).await;
    let mut it = Issuing::new(&server).await;
    it.issue_on("2026-01-31", "").await;
    it.issue_long("2026-02-01").await;
    let request = Request::ExportSaft;
    let mut app = server.place.postgres.connect(APP).await;
    let reader = server.company.invite(&mut app, "conta", "reader").await;
    let nif = server
        .company
        .get::<String>(&mut app, "select nif from companies")
        .await;
    for (session, month, documents) in [
        (&server.company.chefe, Some(1), 1),
        // This is what an accountant is for.
        (&reader, Some(2), 1),
        (&reader, None, 2),
    ] {
        let got = server.send(&export(&server, session, 2026, month)).await;
        let month = month.map_or(String::new(), |month| format!("-{month:02}"));
        // Nobody takes it for the real thing (docs/duvidas-at.md, 6.15).
        let name = format!("TESTE-SAFT-{nif}-2026{month}.xml");
        assert_eq!(got.answers(request), json!({ "file_name": name }));
        assert_eq!(got.header("x-accel-buffering"), Some("no"));
        let length = got.header("content-length").unwrap();
        assert_eq!(length, got.body.len().to_string());
        let start = b"<?xml version=\"1.0\" encoding=\"Windows-1252\"?>";
        assert!(got.body.starts_with(start));
        assert!(got.body.trim_ascii_end().ends_with(b"</AuditFile>"));
        let numbers = got.body.windows(11).filter(|it| *it == b"<InvoiceNo>");
        assert_eq!(numbers.count(), documents);
        assert_eq!(left_over(&server), 0);
    }
    assert_eq!(exports_in_log(&server).await, 3);
}

#[tokio::test]
async fn only_whoever_can_export_gets_a_file() {
    let server = Connected::usual().await;
    let other = Connected::usual().await;
    server.companies.look_everywhere().await;
    let mut it = Issuing::new(&server).await;
    it.issue_on("2026-01-31", "").await;
    let request = Request::ExportSaft;
    let Company { ana, chefe, .. } = &server.company;
    let got = server.send(&export(&server, ana, 2026, Some(1))).await;
    got.refuses(request, Code::NotAllowed);
    // Of another company, nobody finds out that it exists.
    let got = server.send(&export(&other, chefe, 2026, Some(1))).await;
    got.refuses(request, Code::NotFound);
    let nobody = export(&server, chefe, 2026, Some(1));
    let nobody = nobody.cookie(&made_up_cookie(server.company.id));
    server.send(&nobody).await.refuses(request, Code::SignedOut);
    for body in [
        json!({"year": 2026}),
        json!({"year": "2026", "month": null}),
        json!({"year": 2026, "month": 1.5}),
        json!({"year": 2026, "month": 256}),
        json!({"year": 2026, "month": 1, "kind": "FT"}),
    ] {
        let ask = asking(server.company.id, request, Uuid::nil(), &body);
        let got = server.send(&ask.signed_in(chefe)).await;
        got.refuses(request, Code::InvalidRequest);
    }
    assert_eq!(exports_in_log(&server).await, 0);
}

/// Each one has its own reason, and there is never a file.
#[tokio::test]
async fn what_can_not_be_exported_says_why() {
    let server = alone(Limits::default()).await;
    let mut it = Issuing::new(&server).await;
    let mut app = server.place.postgres.connect(APP).await;
    let series = server.company.add_series(&mut app, "RG", "R").await;
    let first = it.issue_on("2026-01-15", "").await;
    let request = Request::ExportSaft;
    let chefe = &server.company.chefe;
    let refuses = async |year, month, code| {
        let got = server.send(&export(&server, chefe, year, month)).await;
        got.refuses(request, code);
        assert_eq!(left_over(&server), 0);
    };
    for (year, month) in [
        (2026, Some(0)),
        (2026, Some(13)),
        (1999, None),
        (9999, Some(1)),
    ] {
        refuses(year, month, Code::InvalidPeriod).await;
    }
    refuses(2025, None, Code::NothingToExport).await;
    refuses(2025, Some(12), Code::NothingToExport).await;

    // The invoice is of January, and it was paid in February.
    let content = ReceiptContent {
        series_id: series,
        date: Some("2026-02-01".into()),
        lines: vec![ReceiptContentLine {
            document_id: first.id,
            received: "1".into(),
        }],
        payments: vec![ReceiptContentPayment {
            mechanism: "TB".into(),
            amount: Some("1".into()),
            date: "2026-02-01".into(),
        }],
        withholdings: vec![],
        waives_withholding: false,
    };
    let receipt = ReceiptRequest {
        company: server.company.id,
        session: &server.company.ana,
        receipt: Uuid::now_v7(),
        content: &content,
        seen: None,
        confirmed: &[],
    };
    it.issuer.issue_as_seen(receipt).await.unwrap();
    assert_eq!(exports_in_log(&server).await, 0);
    // The second one only has the receipt.
    for month in [Some(1), Some(2), None] {
        let got = server.send(&export(&server, chefe, 2026, month)).await;
        assert_eq!(got.status, 200);
    }

    it.change(first.id).await;
    // The first time it's found here, and then it's already known.
    for _ in 0..2 {
        refuses(2026, Some(1), Code::CompanyStopped).await;
    }

    // Without a place for the file, whoever looks after the program can find why.
    fs::remove_dir(&server.place.outside.temporary).unwrap();
    let got = server.send(&export(&server, chefe, 2026, Some(1))).await;
    got.refuses(request, Code::InternalError);
}

/// How many files are being made, whatever is in them.
fn half_made(server: &Connected) -> usize {
    let folders = fs::read_dir(&server.place.outside.temporary).unwrap();
    let files = folders.map(|it| fs::read_dir(it.unwrap().path()).unwrap().count());
    files.sum()
}

/// What was asked goes on, but the file is only for whoever is there.
#[tokio::test]
async fn whoever_goes_away_leaves_no_file() {
    let server = alone(Limits::default()).await;
    Issuing::new(&server).await.issue_on("2026-01-31", "").await;
    let ask = export(&server, &server.company.chefe, 2026, None);

    let mut admin = stop_exports(&server).await;
    let mut gone = server.connect().await;
    gone.write_all(&ask.bytes()).await.unwrap();
    are_waiting(&server, 1).await;
    assert_eq!(half_made(&server), 1);
    drop(gone);
    admin.execute("rollback").await.unwrap();
    is_empty_soon(&server).await;
    assert_eq!(exports_in_log(&server).await, 1);
}

/// Only a month sends people to whoever runs the server, who then has to find it in the log.
fn says_its_number(problem: &Problem, line: &str) {
    let is_month = problem.code == Code::MonthTakesTooLong;
    assert_eq!(problem.support_id.is_some(), is_month);
    let id = problem.support_id.as_deref().unwrap_or_default();
    assert!(line.starts_with(id), "{id}: {line}");
}

/// Nobody waits any more, so it stops, instead of keeping the places from others.
#[tokio::test]
async fn a_file_that_takes_too_long_is_given_up() {
    let limits = Limits {
        answer: 30 * SHORT,
        making: 1,
        room: SHORT,
        ..Limits::default()
    };
    let server = alone(limits).await;
    Issuing::new(&server).await.issue_on("2026-01-31", "").await;
    let ask = export(&server, &server.company.chefe, 2026, None);
    let mut admin = stop_exports(&server).await;
    for (month, code) in [
        (None, Code::YearTakesTooLong),
        (Some(1), Code::MonthTakesTooLong),
    ] {
        let before = log::WRITTEN.with_borrow(Vec::len);
        let ask = export(&server, &server.company.chefe, 2026, month);
        let problem = server.send(&ask).await.refuses(Request::ExportSaft, code);
        // Whoever reads the log sees it once. A busy machine can choose who says it.
        let written = log::WRITTEN.with_borrow(|it| it[before..].to_vec());
        assert_eq!(written.len(), 1, "{written:?}");
        let either = ["was given up", "says how it ends"];
        assert!(
            either.iter().any(|it| written[0].ends_with(it)),
            "{written:?}"
        );
        says_its_number(&problem, &written[0]);
        // What stopped it is still there. By itself, it would only end after waiting for Postgres for 10 seconds.
        is_empty_in(&server, LONG / 4).await;
    }
    admin.execute("rollback").await.unwrap();
    assert_eq!(server.send_until(&ask, 200).await.status, 200);
    // The log never says that there was a file if there wasn't.
    assert_eq!(exports_in_log(&server).await, 1);
}

/// A machine with too much to do doesn't even give up in time, and that is when people need to know what to do.
#[tokio::test]
async fn whoever_waits_for_a_file_says_the_same() {
    let limits = Limits {
        answer: 10 * SHORT,
        ..Limits::default()
    };
    let server = alone(limits).await;
    Issuing::new(&server).await.issue_on("2026-01-31", "").await;
    let held = server.place.outside.temporary.join(HELD);
    for (month, code) in [
        (None, Code::YearTakesTooLong),
        (Some(1), Code::MonthTakesTooLong),
    ] {
        fs::write(&held, "").unwrap();
        let before = log::WRITTEN.with_borrow(Vec::len);
        let ask = export(&server, &server.company.chefe, 2026, month);
        let problem = server.send(&ask).await.refuses(Request::ExportSaft, code);
        assert!(held.exists(), "whoever makes it said it");
        let written = log::WRITTEN.with_borrow(|it| it[before..].to_vec());
        assert!(written[0].ends_with("says how it ends"), "{written:?}");
        says_its_number(&problem, &written[0]);
        fs::remove_file(&held).unwrap();
        is_empty_soon(&server).await;
    }
    assert_eq!(exports_in_log(&server).await, 0);
}

/// Making them takes Postgres from everybody else, and one company never keeps the others from theirs.
#[tokio::test]
async fn only_some_files_are_made_at_a_time() {
    let limits = Limits {
        room: 2 * SHORT,
        ..Limits::default()
    };
    assert_eq!(limits.making, 2);
    let server = alone(limits).await;
    let mut it = Issuing::new(&server).await;
    it.issue_on("2026-01-31", "").await;
    let (other, third) = (it.another("").await, it.another("").await);
    server.companies.look_everywhere().await;
    let mut app = server.place.postgres.connect(APP).await;
    let reader = server.company.invite(&mut app, "conta", "reader").await;
    let request = Request::ExportSaft;
    let of = |company: &Company| export_of(company, &company.chefe, 2026, None);

    let mut admin = stop_exports(&server).await;
    let mut making = vec![];
    for company in [&server.company, &other] {
        let mut connection = server.connect().await;
        connection.write_all(&of(company).bytes()).await.unwrap();
        making.push(connection);
        are_waiting(&server, making.len().try_into().unwrap()).await;
        // Someone else of the same company.
        let again = export(&server, &reader, 2026, None);
        server.send(&again).await.refuses(request, Code::TryAgain);
    }
    let got = server.send(&of(&third)).await;
    got.refuses(request, Code::TryAgain);
    // Everything else goes on.
    let get = server.example(Request::ListDocuments);
    assert_eq!(server.send(&get).await.status, 200);
    admin.execute("rollback").await.unwrap();
    for connection in &mut making {
        assert_eq!(read_all(connection).await[0].status, 200);
    }
    assert_eq!(server.send_until(&of(&third), 200).await.status, 200);
}

/// These tests have only one thread for everything else, as a small server can.
#[tokio::test]
async fn nobody_waits_while_a_file_is_written() {
    let server = alone(Limits::default()).await;
    let invoice = Issuing::new(&server).await.issue_on("2026-01-31", "").await;
    let held = server.place.outside.temporary.join(HELD);
    fs::write(&held, "").unwrap();
    let mut making = server.connect().await;
    let ask = export(&server, &server.company.chefe, 2026, None);
    making.write_all(&ask.bytes()).await.unwrap();
    // The folder of the file is there, besides the one that holds it.
    let limit = Instant::now() + LONG;
    // If the file goes on by itself, what matters is said below.
    while held.exists() && left_over(&server) < 2 {
        assert!(Instant::now() < limit, "nobody makes the file");
        sleep(SHORT / 10).await;
    }
    let request = Request::GetDocument;
    let ask = asking(server.company.id, request, invoice.id, &Value::Null);
    let got = server.send(&ask.signed_in(&server.company.ana)).await;
    assert_eq!(got.status, 200);
    assert!(held.exists(), "it only got an answer after the file");
    fs::remove_file(&held).unwrap();
    assert_eq!(read_all(&mut making).await[0].status, 200);
}

/// Someone who doesn't work there gets no place, or could keep it from whoever does.
#[tokio::test]
async fn nobody_takes_the_place_of_another_company() {
    let limits = Limits {
        room: LONG,
        ..Limits::default()
    };
    let server = alone(limits).await;
    let mut it = Issuing::new(&server).await;
    it.issue_on("2026-01-31", "").await;
    let other = it.another("").await;
    let mut admin = stop_exports(&server).await;
    let mut making = server.connect().await;
    let ask = export(&server, &server.company.chefe, 2026, None);
    making.write_all(&ask.bytes()).await.unwrap();
    are_waiting(&server, 1).await;
    // It doesn't even wait.
    let ask = export(&server, &other.chefe, 2026, None);
    let got = timeout(LONG / 2, server.send(&ask)).await.unwrap();
    got.refuses(Request::ExportSaft, Code::NotFound);
    admin.execute("rollback").await.unwrap();
    assert_eq!(read_all(&mut making).await[0].status, 200);
}

/// Each one takes room on the disk until the last byte, and the disk can be the one of Postgres.
#[tokio::test]
async fn only_some_files_leave_at_a_time() {
    let limits = Limits {
        leaving: 2,
        leaving_of_company: 1,
        room: SHORT,
        ..Limits::default()
    };
    let all = Limits::default();
    assert!(all.leaving_of_company < all.leaving);
    let server = alone(limits).await;
    let mut it = Issuing::new(&server).await;
    it.issue_long("2026-01-31").await;
    let (other, third) = (it.another(LONG_INVOICE).await, it.another("").await);
    server.companies.look_everywhere().await;
    let mut app = server.place.postgres.connect(APP).await;
    let reader = server.company.invite(&mut app, "conta", "reader").await;
    let request = Request::ExportSaft;
    let of = |company: &Company| export_of(company, &company.chefe, 2026, None);

    let (mut first, _) = start_reading(&server, &of(&server.company)).await;
    let again = export(&server, &reader, 2026, None);
    server.send(&again).await.refuses(request, Code::TryAgain);
    let (_second, _) = start_reading(&server, &of(&other)).await;
    let got = server.send(&of(&third)).await;
    got.refuses(request, Code::TryAgain);
    let rest = timeout(LONG, first.read_to_end(&mut vec![])).await;
    rest.unwrap().unwrap();
    assert_eq!(server.send_until(&of(&third), 200).await.status, 200);
}

/// Reads one part, and then only when it's told to.
async fn start_reading(server: &Connected, ask: &Asking) -> (TcpStream, Vec<u8>) {
    let socket = TcpSocket::new_v4().unwrap();
    socket.set_recv_buffer_size(64 * 1024).unwrap();
    let mut connection = socket.connect(server.address).await.unwrap();
    connection.write_all(&ask.bytes()).await.unwrap();
    let mut part = vec![0; 4 * 1024];
    let read = timeout(LONG, connection.read(&mut part)).await;
    part.truncate(read.unwrap().unwrap());
    assert!(part.starts_with(b"HTTP/1.1 200 "));
    (connection, part)
}

/// The time to make a file isn't the time to take it, and a slow network keeps nobody else waiting.
#[tokio::test]
async fn a_slow_network_gets_the_whole_file() {
    let limits = Limits {
        answer: 60 * SHORT,
        making: 1,
        room: SHORT,
        ..Limits::default()
    };
    let server = alone(limits).await;
    let mut it = Issuing::new(&server).await;
    it.issue_long("2026-01-31").await;
    let mut app = server.place.postgres.connect(APP).await;
    let reader = server.company.invite(&mut app, "conta", "reader").await;
    let request = Request::ExportSaft;
    let slow = export(&server, &server.company.chefe, 2026, None);
    let (mut connection, mut got) = start_reading(&server, &slow).await;
    // It has no name any more, so nothing stays if the program dies now.
    assert_eq!(left_over(&server), 0);
    let other = export(&server, &reader, 2026, None);
    assert_eq!(server.send(&other).await.status, 200);
    // But each person takes one at a time, or they could fill the disk.
    server.send(&slow).await.refuses(request, Code::TryAgain);
    sleep(limits.answer).await;
    let rest = timeout(LONG, connection.read_to_end(&mut got)).await;
    rest.unwrap().unwrap();
    assert!(got.len() > 1_000_000);
    assert!(got.trim_ascii_end().ends_with(b"</AuditFile>"));
    assert_eq!(server.send_until(&slow, 200).await.status, 200);
}

/// The program only lets go of Postgres after `serve` ends, and an export needs it until the last moment.
#[tokio::test]
async fn stopping_waits_for_a_file_that_is_being_made() {
    let server = alone(Limits::default()).await;
    Issuing::new(&server).await.issue_on("2026-01-31", "").await;
    let ask = export(&server, &server.company.chefe, 2026, None);
    let mut admin = stop_exports(&server).await;
    let mut waiting = server.connect().await;
    waiting.write_all(&ask.bytes()).await.unwrap();
    are_waiting(&server, 1).await;
    let Connected {
        server,
        companies,
        place,
        ..
    } = server;
    server.stop.send(()).unwrap();
    sleep(2 * SHORT).await;
    assert!(!server.running.is_finished());
    admin.execute("rollback").await.unwrap();
    let got = read_all(&mut waiting).await.remove(0);
    got.answers(Request::ExportSaft);
    assert_eq!(got.status, 200);
    assert!(got.body.trim_ascii_end().ends_with(b"</AuditFile>"));
    timeout(LONG, server.running).await.unwrap().unwrap();
    companies.close().await;
    let mut left = fs::read_dir(&place.outside.temporary).unwrap();
    assert!(left.next().is_none());
}

/// It would take up to an hour. Whoever was taking it asks again.
#[tokio::test]
async fn stopping_does_not_wait_for_a_file_that_is_leaving() {
    let limits = Limits {
        goodbye: SHORT,
        ..Limits::default()
    };
    let server = alone(limits).await;
    let mut it = Issuing::new(&server).await;
    it.issue_long("2026-01-31").await;
    let ask = export(&server, &server.company.chefe, 2026, None);
    let (_reading, _) = start_reading(&server, &ask).await;
    let Connected {
        server, companies, ..
    } = server;
    server.stop.send(()).unwrap();
    timeout(LONG, server.running).await.unwrap().unwrap();
    // It doesn't use Postgres any more, so nothing waits for it here either.
    timeout(LONG, companies.close()).await.unwrap();
}

/// A program that was still running when this one started, and that died later.
#[tokio::test]
async fn what_another_program_left_goes_away_once_a_day() {
    let server = alone(Limits::default()).await;
    let rhythm = Rhythm {
        day: SHORT,
        soon: SHORT,
        ..Rhythm::default()
    };
    let companies = Arc::clone(&server.companies);
    let watching = tokio::spawn(async move { companies.watch(rhythm).await });
    let name = format!("open-fatura-saft-{}", Uuid::new_v4());
    let dead = server.place.outside.temporary.join(name);
    fs::create_dir(&dead).unwrap();
    fs::write(dead.join("saft.xml.1.partial"), "<AuditFile>").unwrap();
    is_empty_soon(&server).await;
    watching.abort();
}

/// Someone who reads just enough to keep the connection. What they have never looks whole, because the answer
/// said how long it was.
#[tokio::test]
async fn a_file_does_not_wait_forever() {
    let limits = Limits {
        download: 10 * SHORT,
        slowest: u64::MAX,
        room: SHORT,
        ..Limits::default()
    };
    let server = alone(limits).await;
    let mut it = Issuing::new(&server).await;
    it.issue_long("2026-01-31").await;
    let ask = export(&server, &server.company.chefe, 2026, None);
    let (mut connection, mut got) = start_reading(&server, &ask).await;
    sleep(2 * limits.download).await;
    // It can also end as a connection that was cut.
    let _ = timeout(LONG, connection.read_to_end(&mut got))
        .await
        .unwrap();
    let end = got.windows(4).position(|it| it == b"\r\n\r\n").unwrap();
    let head = String::from_utf8_lossy(&got[..end]).to_lowercase();
    let length = head.split_once("content-length: ").unwrap().1;
    let length: usize = length.lines().next().unwrap().parse().unwrap();
    assert!(got.len() - end - 4 < length);
    // Whoever is quick has the same time, and it's enough.
    assert_eq!(server.send_until(&ask, 200).await.status, 200);
}
