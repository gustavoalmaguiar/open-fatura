// SPDX-License-Identifier: AGPL-3.0-or-later
//! What's left when something dies half way: no gaps, no repeated numbers and no half documents.
#![allow(clippy::unwrap_used)]

mod common;

use common::{
    ADMIN, APP, Company, GUARDED, Receiver, Server, Signing, assert_intact, checker, children_of,
    issuer, may_pass, signal,
};
use open_fatura_servidor::{
    Cancellation, CorrectionError, Document, IssueError, Issuer, SignerError, SigningProgram,
};
use open_fatura_servidor_protocol::signing::{SignRequest, SignResponse};
use sqlx::Executor;
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::{FileExt, MetadataExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use tokio::task::JoinSet;
use tokio::time::{sleep, timeout};
use uuid::Uuid;

type Check = fn(&SignerError) -> bool;

/// Something in the place of the signing program, which does this with each connection.
fn impostor(
    server: &Server,
    mut answer: impl FnMut(UnixStream) + Send + 'static,
) -> SigningProgram {
    let socket = server
        .folder()
        .join(format!("i{}", Uuid::now_v7().simple()));
    let listener = UnixListener::bind(&socket).unwrap();
    std::thread::spawn(move || {
        listener
            .incoming()
            .for_each(|stream| answer(stream.unwrap()))
    });
    SigningProgram::new(socket).with_patience(Duration::from_millis(300))
}

fn read(stream: &UnixStream) -> String {
    let mut request = String::new();
    BufReader::new(stream).read_line(&mut request).unwrap();
    request
}

#[tokio::test]
async fn a_bad_signing_program_never_uses_a_number() {
    let server = Server::new().await;
    let signing = Signing::start(&server);
    let mut app = server.connect(APP).await;
    let company = Company::new(&server, 1).await;
    let draft = company.draft(&mut app).await;

    let signer = signing.signer();
    let nobody = SigningProgram::new(server.folder().join("nobody"));
    let silent = impostor(&server, |stream| {
        read(&stream);
        std::thread::sleep(Duration::from_secs(2));
    });
    let gone = impostor(&server, |stream| {
        read(&stream);
    });
    let nonsense = impostor(&server, |mut stream| {
        read(&stream);
        let _ = stream.write_all(b"nonsense\n");
    });
    let endless = impostor(&server, |mut stream| {
        read(&stream);
        while stream.write_all(&[b'a'; 1000]).is_ok() {}
    });
    let half = impostor(&server, |mut stream| {
        read(&stream);
        let _ = stream.write_all(b"{\"result\":\"signed\",\"signature\":\"");
    });
    let refuses = impostor(&server, |mut stream| {
        read(&stream);
        let _ = stream.write_all(b"{\"result\":\"refused\",\"reason\":\"no\"}\n");
    });
    // A true signature, but of another total.
    let other_document = impostor(&server, move |mut stream| {
        let mut request: SignRequest = serde_json::from_str(&read(&stream)).unwrap();
        request.gross = "1.00".into();
        let signature = signer.sign(&request).unwrap();
        let answer = SignResponse::Signed {
            signature,
            key_version: 1,
        };
        let _ = writeln!(stream, "{}", serde_json::to_string(&answer).unwrap());
    });

    let expected: [(SigningProgram, Check); 8] = [
        (nobody, |error| matches!(error, SignerError::Unavailable(_))),
        (silent, |error| matches!(error, SignerError::TimedOut)),
        (gone, |error| matches!(error, SignerError::Unavailable(_))),
        (nonsense, |error| matches!(error, SignerError::BadAnswer)),
        (endless, |error| matches!(error, SignerError::BadAnswer)),
        (half, |error| matches!(error, SignerError::BadAnswer)),
        (refuses, |error| matches!(error, SignerError::Refused(_))),
        (other_document, |error| {
            matches!(error, SignerError::BadAnswer)
        }),
    ];
    for (number, (signer, is_expected)) in expected.into_iter().enumerate() {
        let issuer = issuer(&server, signing.key(), signer).await;
        let start = Instant::now();
        let result = company.issue(&issuer, draft).await;
        assert!(start.elapsed() < Duration::from_secs(1), "{number}");
        let Err(IssueError::Signer(error)) = result else {
            panic!("{number}");
        };
        assert!(is_expected(&error), "{number}: {error}");
    }

    let issuer = issuer(&server, signing.key(), signing.program()).await;
    let document = company.issue(&issuer, draft).await;
    assert_eq!(document.unwrap().document_number, "FT A/1");
    assert_intact(&server, &signing, 1).await;
}

/// Something changes between the moment in which it's read and the one in which it's saved.
#[tokio::test]
async fn what_changes_half_way_is_read_again() {
    let server = Server::new().await;
    let signing = Signing::start(&server);
    let mut app = server.connect(APP).await;
    let mut other = server.connect(APP).await;
    let signer = signing.signer();
    let runtime = tokio::runtime::Handle::current();
    let (sender, changes) = std::sync::mpsc::channel::<(Company, &str)>();
    // The document waits here for its signature, so this is where someone else gets in.
    let meddler = impostor(&server, move |mut stream| {
        let request: SignRequest = serde_json::from_str(&read(&stream)).unwrap();
        if let Ok((company, change)) = changes.try_recv() {
            runtime.block_on(company.run(&mut other, change)).unwrap();
        }
        let answer = SignResponse::Signed {
            signature: signer.sign(&request).unwrap(),
            key_version: 1,
        };
        writeln!(stream, "{}", serde_json::to_string(&answer).unwrap()).unwrap();
    });
    let issuer = issuer(&server, signing.key(), meddler).await;
    for change in [
        "update customers set nif = null, name = 'Outro'",
        "update products set description = 'Outra'",
    ] {
        let company = Company::another(&server, 1).await;
        let draft = company.draft(&mut app).await;
        sender.send((company.clone(), change)).unwrap();
        let result = company.issue(&issuer, draft).await;
        assert!(matches!(result, Err(IssueError::Busy)), "{change}");
        let again = company.issue(&issuer, draft).await;
        assert_eq!(again.unwrap().document_number, "FT A/1", "{change}");
    }
    assert_intact(&server, &signing, 2).await;
}

/// Someone saves the draft while the document waits for its signature.
#[tokio::test]
async fn whoever_changes_a_draft_waits_while_it_is_issued() {
    let server = Server::new().await;
    let signing = Signing::start(&server);
    let mut app = server.connect(APP).await;
    let signer = signing.signer();
    let runtime = tokio::runtime::Handle::current();
    let (sender, saves) = std::sync::mpsc::channel();
    let slow = impostor(&server, move |mut stream| {
        let request: SignRequest = serde_json::from_str(&read(&stream)).unwrap();
        runtime.spawn(saves.recv().unwrap());
        std::thread::sleep(Duration::from_millis(100));
        let answer = SignResponse::Signed {
            signature: signer.sign(&request).unwrap(),
            key_version: 1,
        };
        writeln!(stream, "{}", serde_json::to_string(&answer).unwrap()).unwrap();
    });
    let issuer = issuer(&server, signing.key(), slow).await;
    for change in [
        "update draft_lines set quantity = 100",
        "update drafts set date = '2999-01-01'",
    ] {
        let company = Company::another(&server, 1).await;
        let draft = company.draft(&mut app).await;
        let mut other = server.connect(APP).await;
        let (done, saved) = tokio::sync::oneshot::channel();
        let changing = company.clone();
        let save = async move {
            let _ = done.send(changing.run(&mut other, change).await);
        };
        sender.send(save).unwrap();
        let document = company.issue(&issuer, draft).await.unwrap();
        assert_eq!(document.lines[0].quantity, "1.50");
        // There was nothing left to change, and whoever saved it finds out.
        assert_eq!(saved.await.unwrap().unwrap(), 0, "{change}");
    }
}

/// While a document waits for its signature, others can still write drafts for the same series.
#[tokio::test]
async fn others_go_on_writing_drafts_while_one_is_issued() {
    let server = Server::new().await;
    let signing = Signing::start(&server);
    let mut app = server.connect(APP).await;
    let mut other = server.connect(APP).await;
    // It only counts the time waiting for a lock, however busy the computer is.
    other.execute("set lock_timeout = '1s'").await.unwrap();
    let company = Company::new(&server, 1).await;
    let draft = company.draft(&mut app).await;
    let signer = signing.signer();
    let runtime = tokio::runtime::Handle::current();
    let writer = company.clone();
    let slow = impostor(&server, move |mut stream| {
        let request: SignRequest = serde_json::from_str(&read(&stream)).unwrap();
        // The signature only comes after the draft is saved, so a draft that waited for the document would
        // never be.
        runtime.block_on(writer.draft(&mut other));
        let answer = SignResponse::Signed {
            signature: signer.sign(&request).unwrap(),
            key_version: 1,
        };
        writeln!(stream, "{}", serde_json::to_string(&answer).unwrap()).unwrap();
    });
    let slow = slow.with_patience(Duration::from_secs(60));
    let issuer = issuer(&server, signing.key(), slow).await;
    let document = company.issue(&issuer, draft).await.unwrap();
    assert_eq!(document.number, 1);
}

/// Issues drafts from several tasks until they all come out, whatever happens meanwhile. Gives the
/// documents, by draft.
fn issue_all(issuer: &Arc<Issuer>, work: Vec<(Company, Uuid)>) -> JoinSet<HashMap<Uuid, Document>> {
    let mut tasks = JoinSet::new();
    for part in work.chunks(work.len().div_ceil(8)) {
        let (issuer, part) = (Arc::clone(issuer), part.to_vec());
        tasks.spawn(async move {
            let start = Instant::now();
            let mut documents = HashMap::new();
            for (company, draft) in part {
                let document = loop {
                    match company.issue(&issuer, draft).await {
                        Ok(document) => break document,
                        Err(IssueError::Stopped) => panic!("stopped"),
                        Err(error) => assert!(start.elapsed().as_secs() < 60, "{error}"),
                    }
                    sleep(Duration::from_millis(5)).await;
                };
                documents.insert(draft, document);
            }
            documents
        });
    }
    tasks
}

/// Drafts of two companies, most of them in the same series.
async fn work(server: &Server, drafts: usize) -> Vec<(Company, Uuid)> {
    let mut app = server.connect(APP).await;
    let companies = [
        Company::new(server, 1).await,
        Company::another(server, 2).await,
    ];
    let mut work = Vec::new();
    for number in 0..drafts {
        let (company, series) = match number % 6 {
            0 => (&companies[0], 0),
            1 => (&companies[1], 1),
            _ => (&companies[1], 0),
        };
        work.push((company.clone(), company.draft_in(&mut app, series).await));
    }
    work
}

/// Every draft became one document, and it's the one that whoever issued it got.
async fn assert_kept(issuer: &Issuer, work: &[(Company, Uuid)], told: &HashMap<Uuid, Document>) {
    for (company, draft) in work {
        let saved = company.issue(issuer, *draft).await.unwrap();
        assert!(told[draft] == saved);
    }
}

/// Someone connects while the server is being killed. If it made a process for them, that one could wait forever for
/// a lock of a dead one, and the next server wouldn't start.
#[tokio::test]
async fn no_process_is_left_when_postgres_is_killed() {
    let mut server = Server::new().await;
    let socket = server.folder().join(".s.PGSQL.5432");
    let before = server.children();
    let watched = server.id();
    let mut someone = None;
    server.crash_while(|| {
        // The system takes the connection, even if the server is stopped.
        someone = Some(UnixStream::connect(socket).unwrap());
        let start = Instant::now();
        while start.elapsed().as_secs() < 1 {
            let new = children_of(watched)
                .into_iter()
                .find(|it| !before.contains(it));
            if let Some(new) = new {
                // As one that waits for a lock: it doesn't even see that the server is gone.
                return signal("-STOP", [new]);
            }
        }
    });
    assert_eq!(server.processes(), Vec::<String>::new());
    server.restart();
}

/// Otherwise the test would wait forever for a stopped server, and never say why it failed.
#[tokio::test]
async fn a_failure_while_postgres_is_stopped_ends_the_test() {
    let mut server = Server::new().await;
    let id = server.id().to_string();
    let failing = std::thread::spawn(move || server.crash_while(|| panic!("on purpose")));
    let start = Instant::now();
    while !failing.is_finished() && start.elapsed().as_secs() < 10 {
        sleep(Duration::from_millis(10)).await;
    }
    let ended = failing.is_finished();
    // Or it would stay after this test.
    signal("-CONT", [id]);
    assert!(failing.join().is_err());
    assert!(ended, "it waited for a stopped server");
}

/// The same for one that never hears that the test ended. Here it's a program that ignores it.
#[tokio::test]
async fn a_postgres_that_does_not_end_says_so() {
    let mut server = Server::empty().await;
    let folder = server.folder().to_owned();
    server.crash();
    let mut deaf = std::process::Command::new("sh");
    deaf.args(["-c", "trap '' INT QUIT; echo ready; exec sleep 100"]);
    let mut deaf = deaf.stdout(std::process::Stdio::piped()).spawn().unwrap();
    let mut said = String::new();
    let mut output = BufReader::new(deaf.stdout.take().unwrap());
    output.read_line(&mut said).unwrap();
    assert_eq!(said, "ready\n");
    let id = deaf.id().to_string();
    server.put(deaf);
    let ended = tokio::task::spawn_blocking(move || drop(server));
    let ended = timeout(Duration::from_secs(60), ended).await.unwrap();
    let why = ended
        .unwrap_err()
        .into_panic()
        .downcast::<String>()
        .unwrap();
    assert!(why.starts_with("Postgres didn't stop in 20 s."), "{why}");
    // Nothing stays, not even what the one that was killed before had.
    let is_there = std::process::Command::new("ps").args(["-p", &id]).output();
    assert!(!is_there.unwrap().status.success());
    assert!(!folder.exists());
}

/// Otherwise nobody would know why a test failed in another computer.
#[tokio::test]
async fn a_server_that_does_not_start_says_why() {
    let mut server = Server::new().await;
    let survivor = server.children().remove(0);
    signal("-STOP", [&survivor]);
    server.kill_alone();
    let why = server.restart_in(Duration::from_secs(1)).unwrap_err();
    signal("-KILL", [&survivor]);
    server.restart();
    assert!(why.contains("pre-existing shared memory block"), "{why}");
    let left = why.split_once("still there").unwrap().1;
    assert!(left.contains(&survivor), "{why}");
}

/// The last attempt can still be starting when there is no more time. If it went on, it would take the data, and the next
/// ones would find it there.
#[tokio::test]
async fn an_attempt_that_was_given_up_does_not_start_later() {
    let mut server = Server::empty().await;
    server.crash();
    // Nothing else keeps it from starting.
    let why = server.restart_in(Duration::ZERO).unwrap_err();
    assert!(why.contains("still starting"), "{why}");
    assert_eq!(server.processes(), Vec::<String>::new());
    // It takes this away when it ends well. Killed half way, it can leave an empty one, and no server starts with that.
    assert!(!server.folder().join("data/postmaster.pid").exists());
    server.restart();
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_is_lost_when_postgres_dies() {
    let mut server = Server::new().await;
    let signing = Signing::start(&server);
    let work = work(&server, 150).await;
    let issuer = Arc::new(issuer(&server, signing.key(), signing.program()).await);
    let mut tasks = issue_all(&issuer, work.clone());
    let mut crashes = 0;
    let mut told = HashMap::new();
    loop {
        match timeout(Duration::from_millis(150), tasks.join_next()).await {
            Ok(Some(documents)) => told.extend(documents.unwrap()),
            Ok(None) => break,
            Err(_) if crashes < 5 => {
                server.crash();
                server.restart();
                crashes += 1;
            }
            Err(_) => {}
        }
    }
    assert!(crashes >= 3, "it ended too soon: {crashes}");
    assert_intact(&server, &signing, 150).await;
    assert_kept(&issuer, &work, &told).await;
}

/// A cancellation is either there with its record in the log, or not there at all.
#[tokio::test(flavor = "multi_thread")]
async fn cancellations_are_whole_when_postgres_dies() {
    let mut server = Server::new().await;
    let signing = Signing::start(&server);
    let work = work(&server, 150).await;
    let issuer = Arc::new(issuer(&server, signing.key(), signing.program()).await);
    issue_all(&issuer, work.clone()).join_all().await;
    let mut tasks = JoinSet::new();
    for part in work.chunks(work.len().div_ceil(8)) {
        let (issuer, part) = (Arc::clone(&issuer), part.to_vec());
        tasks.spawn(async move {
            let start = Instant::now();
            let mut told: Vec<(Company, Cancellation)> = Vec::new();
            for (company, document) in part {
                let cancellation = loop {
                    assert!(start.elapsed().as_secs() < 30);
                    match company.cancel(&issuer, document, "Engano").await {
                        Ok(cancellation) => break cancellation,
                        Err(error) => assert!(may_pass(&error), "{error}"),
                    }
                    sleep(Duration::from_millis(5)).await;
                };
                told.push((company, cancellation));
                // Slow enough to be caught half way.
                sleep(Duration::from_millis(20)).await;
            }
            told
        });
    }
    let mut crashes = 0;
    let mut told = Vec::new();
    loop {
        match timeout(Duration::from_millis(60), tasks.join_next()).await {
            Ok(Some(cancellations)) => told.extend(cancellations.unwrap()),
            Ok(None) => break,
            Err(_) if crashes < 4 => {
                server.crash();
                server.restart();
                crashes += 1;
            }
            Err(_) => {}
        }
    }
    assert!(crashes >= 3, "it ended too soon: {crashes}");
    assert_eq!(told.len(), 150);
    for (company, cancellation) in &told {
        let document = cancellation.document_id;
        let again = company.cancel(&issuer, document, "Outro").await;
        assert!(again.unwrap() == *cancellation);
    }
    for company in [&work[0].0, &work[1].0] {
        let problems = checker(&server, signing.key())
            .await
            .verify(company.id)
            .await
            .unwrap();
        assert_eq!(problems, Vec::<String>::new());
    }
    assert_intact(&server, &signing, 150).await;
}

/// A note waits for its signature with its invoice locked. If there is none, nothing stays behind.
#[tokio::test]
async fn a_note_without_a_signature_leaves_its_invoice_alone() {
    let server = Server::new().await;
    let signing = Signing::start(&server);
    let mut app = server.connect(APP).await;
    let company = Company::new(&server, 1).await;
    let series = company.add_series(&mut app, "NC", "N").await;
    let good = issuer(&server, signing.key(), signing.program()).await;
    let invoice = company.draft(&mut app).await;
    company.issue(&good, invoice).await.unwrap();
    let draft = company
        .note(&mut app, series, invoice, &[(1, "1.50", "10.01")])
        .await;
    let silent = impostor(&server, |stream| {
        read(&stream);
        std::thread::sleep(Duration::from_secs(2));
    });
    let nonsense = impostor(&server, |mut stream| {
        read(&stream);
        let _ = stream.write_all(b"nonsense\n");
    });
    let nobody = SigningProgram::new(server.folder().join("nobody"));
    for signer in [silent, nonsense, nobody] {
        let issuer = issuer(&server, signing.key(), signer).await;
        let start = Instant::now();
        let result = company.issue(&issuer, draft).await;
        assert!(matches!(result, Err(IssueError::Signer(_))));
        assert!(start.elapsed() < Duration::from_secs(1));
    }
    let note = company.issue(&good, draft).await.unwrap();
    assert_eq!(note.document_number, "NC N/1");
    company.cancel(&good, note.id, "Engano").await.unwrap();
    company.cancel(&good, invoice, "Engano").await.unwrap();
    assert_intact(&server, &signing, 2).await;
}

/// Nothing is signed for a note that can't exist. The tables would also refuse it, but only later.
#[tokio::test]
async fn a_refused_note_is_never_signed() {
    let server = Server::new().await;
    let signing = Signing::start(&server);
    let mut app = server.connect(APP).await;
    let company = Company::new(&server, 1).await;
    let series = company.add_series(&mut app, "NC", "N").await;
    let good = issuer(&server, signing.key(), signing.program()).await;
    let invoice = company.draft(&mut app).await;
    company.issue(&good, invoice).await.unwrap();
    let nobody = SigningProgram::new(server.folder().join("nobody"));
    let nobody = issuer(&server, signing.key(), nobody).await;
    for (quantity, is_expected) in [
        (
            "1.51",
            (|error| matches!(error, IssueError::CannotCorrect(_))) as fn(&_) -> bool,
        ),
        ("1.50", |error| matches!(error, IssueError::Signer(_))),
    ] {
        let lines = [(1, quantity, "10.01")];
        let draft = company.note(&mut app, series, invoice, &lines).await;
        let error = company.issue(&nobody, draft).await.unwrap_err();
        assert!(is_expected(&error), "{quantity}: {error}");
    }
}

/// While a note waits for its signature, nobody cancels its invoice or the other notes. Otherwise it
/// could come out after something that whoever issued it didn't see.
#[tokio::test]
async fn whoever_changes_what_a_note_corrects_waits_while_it_is_issued() {
    let server = Server::new().await;
    let signing = Signing::start(&server);
    let mut app = server.connect(APP).await;
    let company = Company::new(&server, 1).await;
    let series = company.add_series(&mut app, "NC", "N").await;
    let good = Arc::new(issuer(&server, signing.key(), signing.program()).await);
    let invoice = company.draft(&mut app).await;
    company.issue(&good, invoice).await.unwrap();
    let half = [(1, "0.75", "10.01")];
    let first = company.note(&mut app, series, invoice, &half).await;
    company.issue(&good, first).await.unwrap();
    let second = company.note(&mut app, series, invoice, &half).await;
    let signer = signing.signer();
    let runtime = tokio::runtime::Handle::current();
    let (other, admin) = (Arc::clone(&good), company.clone());
    let slow = impostor(&server, move |mut stream| {
        let request: SignRequest = serde_json::from_str(&read(&stream)).unwrap();
        let cancel = |document| {
            let cancel = admin.cancel(&other, document, "Engano");
            async move { timeout(Duration::from_millis(100), cancel).await.is_ok() }
        };
        let _inside = runtime.enter();
        let done = runtime.block_on(async { tokio::join!(cancel(invoice), cancel(first)) });
        if done != (false, false) {
            return;
        }
        let answer = SignResponse::Signed {
            signature: signer.sign(&request).unwrap(),
            key_version: 1,
        };
        writeln!(stream, "{}", serde_json::to_string(&answer).unwrap()).unwrap();
    });
    let issuer = issuer(&server, signing.key(), slow).await;
    let note = company.issue(&issuer, second).await.unwrap();
    assert_eq!(note.document_number, "NC N/2");
    company.cancel(&good, first, "Engano").await.unwrap();
}

/// Two corrections of the VAT of each invoice, when only one can be, and a return that has to go at
/// the right rate, while everything dies around them.
#[tokio::test(flavor = "multi_thread")]
async fn corrections_of_vat_are_whole_when_postgres_or_the_signing_program_die() {
    let mut server = Server::new().await;
    let mut signing = Signing::start(&server);
    let mut app = server.connect(APP).await;
    let company = Company::new(&server, 1).await;
    let series = [
        company.add_series(&mut app, "NC", "N").await,
        company.add_series(&mut app, "NC", "O").await,
    ];
    let issuer = Arc::new(issuer(&server, signing.key(), signing.program()).await);
    let mut drafts = Vec::new();
    for _ in 0..30 {
        let invoice = company.draft(&mut app).await;
        company.issue(&issuer, invoice).await.unwrap();
        for series in series {
            let draft = Uuid::now_v7();
            let sql = format!(
                "insert into drafts (company_id, id, series_id, corrects_document_id,
                         correction_reason)
                     values ('{0}', '{draft}', '{series}', '{invoice}', 'Taxa errada');
                 insert into draft_lines (company_id, draft_id, line_number, corrects_line,
                         corrects_vat, vat_category, vat_percent)
                     values ('{0}', '{draft}', 1, 1, true, 'RED', 6)",
                company.id
            );
            company.run(&mut app, &sql).await.unwrap();
            drafts.push(draft);
        }
        let line = [(1, "0.5", "10.01")];
        drafts.push(company.note(&mut app, series[0], invoice, &line).await);
    }
    let mut tasks = JoinSet::new();
    for first in 0..8 {
        let part: Vec<Uuid> = drafts.iter().skip(first).step_by(8).copied().collect();
        let (issuer, company) = (Arc::clone(&issuer), company.clone());
        tasks.spawn(async move {
            let start = Instant::now();
            let mut told = Vec::new();
            for draft in part {
                loop {
                    assert!(start.elapsed().as_secs() < 30);
                    sleep(Duration::from_millis(5)).await;
                    match company.issue(&issuer, draft).await {
                        Ok(document) => break told.push(document),
                        Err(IssueError::CannotCorrect(CorrectionError::SameRate)) => break,
                        Err(error) => assert!(may_pass(&error), "{error}"),
                    }
                }
                sleep(Duration::from_millis(20)).await;
            }
            told
        });
    }
    let mut deaths = 0;
    let mut told = Vec::new();
    loop {
        match timeout(Duration::from_millis(60), tasks.join_next()).await {
            Ok(Some(documents)) => told.extend(documents.unwrap()),
            Ok(None) => break,
            Err(_) if deaths < 6 => {
                if deaths % 2 == 0 {
                    server.crash();
                    server.restart();
                } else {
                    signing.kill();
                    signing.restart();
                }
                deaths += 1;
            }
            Err(_) => {}
        }
    }
    assert!(deaths >= 3, "it ended too soon: {deaths}");
    // One correction and one return for each invoice.
    assert_eq!(told.len(), 60);
    for note in &told {
        assert!(company.issue(&issuer, note.id).await.unwrap() == *note);
    }
    let problems = checker(&server, signing.key())
        .await
        .verify(company.id)
        .await
        .unwrap();
    assert_eq!(problems, Vec::<String>::new());
    assert_intact(&server, &signing, 90).await;
}

/// Four notes over each invoice, when only three fit, while everything dies around them.
#[tokio::test(flavor = "multi_thread")]
async fn notes_are_whole_when_postgres_or_the_signing_program_die() {
    let mut server = Server::new().await;
    let mut signing = Signing::start(&server);
    let mut app = server.connect(APP).await;
    let company = Company::new(&server, 1).await;
    let series = [
        company.add_series(&mut app, "NC", "N").await,
        company.add_series(&mut app, "NC", "O").await,
    ];
    let issuer = Arc::new(issuer(&server, signing.key(), signing.program()).await);
    let mut drafts = Vec::new();
    for _ in 0..30 {
        let invoice = company.draft(&mut app).await;
        company.issue(&issuer, invoice).await.unwrap();
        for number in 0..4 {
            let line = [(1, "0.5", "10.01")];
            let note = company.note(&mut app, series[number % 2], invoice, &line);
            drafts.push(note.await);
        }
    }
    let mut tasks = JoinSet::new();
    // The ones of the same invoice go to different tasks.
    for first in 0..8 {
        let part: Vec<Uuid> = drafts.iter().skip(first).step_by(8).copied().collect();
        let (issuer, company) = (Arc::clone(&issuer), company.clone());
        tasks.spawn(async move {
            let start = Instant::now();
            let mut told = Vec::new();
            for draft in part {
                loop {
                    assert!(start.elapsed().as_secs() < 30);
                    sleep(Duration::from_millis(5)).await;
                    match company.issue(&issuer, draft).await {
                        Ok(document) => break told.push(document),
                        Err(IssueError::CannotCorrect(CorrectionError::TooMuchQuantity)) => break,
                        Err(error) => assert!(may_pass(&error), "{error}"),
                    }
                }
                // Slow enough to be caught half way.
                sleep(Duration::from_millis(20)).await;
            }
            told
        });
    }
    let mut deaths = 0;
    let mut told = Vec::new();
    loop {
        match timeout(Duration::from_millis(60), tasks.join_next()).await {
            Ok(Some(documents)) => told.extend(documents.unwrap()),
            Ok(None) => break,
            Err(_) if deaths < 6 => {
                if deaths % 2 == 0 {
                    server.crash();
                    server.restart();
                } else {
                    signing.kill();
                    signing.restart();
                }
                deaths += 1;
            }
            Err(_) => {}
        }
    }
    assert!(deaths >= 4, "it ended too soon: {deaths}");
    assert_eq!(told.len(), 90);
    for note in &told {
        assert!(company.issue(&issuer, note.id).await.unwrap() == *note);
    }
    let problems = checker(&server, signing.key())
        .await
        .verify(company.id)
        .await
        .unwrap();
    assert_eq!(problems, Vec::<String>::new());
    assert_intact(&server, &signing, 120).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_is_lost_when_the_signing_program_dies() {
    let server = Server::new().await;
    let mut signing = Signing::start(&server);
    let work = work(&server, 150).await;
    let issuer = Arc::new(issuer(&server, signing.key(), signing.program()).await);
    let mut tasks = issue_all(&issuer, work.clone());
    let mut deaths = 0;
    let mut told = HashMap::new();
    loop {
        match timeout(Duration::from_millis(150), tasks.join_next()).await {
            Ok(Some(documents)) => told.extend(documents.unwrap()),
            Ok(None) => break,
            Err(_) if deaths < 5 => {
                signing.kill();
                sleep(Duration::from_millis(30)).await;
                signing.restart();
                deaths += 1;
            }
            Err(_) => {}
        }
    }
    assert!(deaths >= 3, "it ended too soon: {deaths}");
    assert_intact(&server, &signing, 150).await;
    assert_kept(&issuer, &work, &told).await;
}

/// The person closes the page, and the server drops the request at any point.
#[tokio::test(flavor = "multi_thread")]
async fn nothing_is_lost_when_whoever_asked_goes_away() {
    let server = Server::new().await;
    let signing = Signing::start(&server);
    let work = work(&server, 60).await;
    let issuer = Arc::new(issuer(&server, signing.key(), signing.program()).await);
    let mut gone = 0;
    for (number, (company, draft)) in work.iter().enumerate() {
        let patience = Duration::from_micros(number as u64 * 400);
        let issue = company.issue(&issuer, *draft);
        gone += usize::from(timeout(patience, issue).await.is_err());
    }
    assert!(gone >= 10, "{gone}");
    let told = issue_all(&issuer, work.clone()).join_all().await;
    let told = told.into_iter().flatten().collect();
    assert_intact(&server, &signing, 60).await;
    assert_kept(&issuer, &work, &told).await;
}

/// A Mac only has room for some of these, and then no test can start a Postgres.
#[tokio::test]
async fn a_server_that_was_killed_leaves_nothing_behind() {
    let mut server = Server::new().await;
    let listed = |option: &str| {
        let list = std::process::Command::new("ipcs").arg(option).output();
        let list = String::from_utf8(list.unwrap().stdout).unwrap();
        list.split_whitespace()
            .map(String::from)
            .collect::<Vec<_>>()
    };
    let memory = server.memory().unwrap();
    // Their keys come after the number of the folder. Only a Mac lists them, with the identifier before the key.
    let folder = std::fs::metadata(server.folder().join("data")).unwrap();
    let key = format!("0x{:08x}", folder.ino() as u32 + 1);
    let list = listed("-s");
    let place = list.iter().position(|it| *it == key);
    assert_eq!(place.is_some(), cfg!(target_os = "macos"));
    let semaphores = place.map(|place| list[place - 1].clone());
    let is_there = || {
        let semaphores = semaphores
            .as_ref()
            .is_some_and(|it| listed("-s").contains(it));
        (listed("-m").contains(&memory), semaphores)
    };
    let before = (true, semaphores.is_some());
    assert_eq!(is_there(), before);
    server.crash();
    assert_eq!(is_there(), before);
    drop(server);
    assert_eq!(is_there(), (false, false));
}

/// After `kill_alone`, a process of the old server can go on writing in its log. If the test took that for the new one,
/// it would ask it to stop before it can hear.
#[tokio::test]
async fn a_restart_only_listens_to_the_new_postgres() {
    let mut server = Server::empty().await;
    let log = server.folder().join("log");
    let old = std::fs::OpenOptions::new().write(true).open(&log).unwrap();
    server.crash();
    let is_done = AtomicBool::new(false);
    let restarted = std::thread::scope(|scope| {
        scope.spawn(|| {
            while !is_done.load(Ordering::Relaxed) {
                let said = b"LOG:  database system was not properly shut down\n";
                old.write_all_at(said, 0).unwrap();
                std::thread::sleep(Duration::from_millis(1));
            }
        });
        let restarted = server.restart_in(Duration::from_secs(10));
        is_done.store(true, Ordering::Relaxed);
        restarted
    });
    restarted.unwrap();
    let said = std::fs::read_to_string(&log).unwrap();
    let first = format!("[{}] LOG:  starting", server.id());
    assert!(said.contains(&first), "{said}");
    server.stop();
}

const WAITS: &str = "OPEN_FATURA_TEST_WAITS";

/// Not a test. The next one runs it, to kill it.
#[tokio::test]
#[ignore = "only runs inside other tests"]
async fn starts_everything_and_waits() {
    if std::env::var_os(WAITS).is_none() {
        return;
    }
    let server = Server::empty().await;
    let _signing = Signing::start(&server);
    let _receiver = Receiver::start(&server).await;
    println!("everything started");
    sleep(Duration::from_secs(100)).await;
}

/// These tests in another process, to kill it. It's also killed if the test fails before.
struct Others(std::process::Child);

impl Others {
    fn start(output: std::process::Stdio) -> Self {
        let mut tests = std::process::Command::new(std::env::current_exe().unwrap());
        tests.args(["--ignored", "--exact", "starts_everything_and_waits"]);
        tests.arg("--nocapture").env(WAITS, "1");
        Self(tests.stdout(output).spawn().unwrap())
    }

    /// The one of its first server.
    fn folder(&self) -> std::path::PathBuf {
        format!("/tmp/ofs-{}-0", self.0.id()).into()
    }
}

impl Drop for Others {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// The number and the command of whatever has this in its command.
fn running(what: &str) -> Vec<(String, String)> {
    let mut all = std::process::Command::new("ps");
    let all = all.args(["-axww", "-o", "pid=,command="]).output().unwrap();
    let all = String::from_utf8_lossy(&all.stdout).into_owned();
    let lines = all.lines().filter_map(|line| line.trim().split_once(' '));
    let of_it = lines.filter(|(_, command)| command.contains(what));
    of_it.map(|(id, it)| (id.into(), it.into())).collect()
}

/// Waits until nothing of these tests is there, not even the folder.
async fn nothing_left(folder: &std::path::Path) {
    let start = Instant::now();
    loop {
        let left = running(folder.to_str().unwrap());
        if left.is_empty() && !folder.exists() {
            return;
        }
        if start.elapsed().as_secs() >= 20 {
            // Or this one would leave them.
            signal("-QUIT", left.iter().map(|(id, _)| id));
            sleep(Duration::from_secs(2)).await;
            let _ = std::fs::remove_dir_all(folder);
            panic!("still there: {left:#?}");
        }
        sleep(Duration::from_millis(50)).await;
    }
}

/// As when someone stops a run half way. The program has no time to end what it started.
#[tokio::test]
async fn tests_that_are_killed_leave_nothing_running() {
    // Of other tests, that go on.
    let other = Server::empty().await;
    let mut tests = Others::start(std::process::Stdio::piped());
    let mut lines = BufReader::new(tests.0.stdout.take().unwrap()).lines();
    assert!(lines.any(|line| line.unwrap().contains("everything started")));
    let folder = tests.folder();
    let there = running(folder.to_str().unwrap());
    // The last one is the signing program, whichever it is.
    for part in ["postgres -D ", "pg_receivewal ", "/signing1"] {
        assert!(there.iter().any(|(_, it)| it.contains(part)), "{part}");
    }
    drop(tests);
    nothing_left(&folder).await;
    let mut admin = other.connect(ADMIN).await;
    admin.execute("select 1").await.unwrap();
    assert!(other.folder().join("data/PG_VERSION").exists());
}

/// While `initdb` makes the database, it uses servers of its own. If its folder went away before it ended, the memory of
/// the last one would stay in the computer.
#[tokio::test]
async fn tests_that_are_killed_at_the_start_wait_for_what_makes_the_database() {
    let tests = Others::start(std::process::Stdio::null());
    let folder = tests.folder();
    let start = Instant::now();
    let making = format!("--pgdata {}", folder.display());
    let making = loop {
        if let Some((id, _)) = running(&making).pop() {
            break id;
        }
        assert!(start.elapsed().as_secs() < 20, "it never started");
    };
    // It stays in the middle, for as long as this test wants.
    signal("-STOP", [&making]);
    drop(tests);
    sleep(Duration::from_secs(2)).await;
    let waited = folder.join("data").exists();
    signal("-CONT", [&making]);
    nothing_left(&folder).await;
    assert!(waited, "its folder went away before it ended");
}

/// It deletes folders in a place that everyone shares. The number of a process can be the start of another one.
#[test]
fn what_ends_killed_tests_only_takes_their_folders() {
    // No system gives a number like this to a process.
    let maker = 1_000_000_000 + std::process::id();
    let theirs = [format!("ofs-{maker}-0"), format!("ofs-{maker}-12")];
    let others = [
        format!("ofs-{maker}44-0"),
        format!("ofs-{maker}"),
        format!("ofs-{maker}-"),
        format!("ofs-{maker}-0-mine"),
        format!("ofs-1{maker}-0"),
        format!("my-ofs-{maker}-0"),
    ];
    let folder = |name: &String| std::path::Path::new("/tmp").join(name);
    for name in theirs.iter().chain(&others) {
        std::fs::create_dir_all(folder(name).join("data")).unwrap();
    }
    let mut guardian = std::process::Command::new(std::env::current_exe().unwrap());
    guardian.args(["--ignored", "--exact", "common::guardian"]);
    // The one that it waits for is already gone.
    let guardian = guardian.env(GUARDED, maker.to_string());
    let done = guardian.stdin(std::process::Stdio::null()).output();
    let there = |names: &[String]| {
        names
            .iter()
            .map(|it| folder(it).exists())
            .collect::<Vec<_>>()
    };
    let (left, kept) = (there(&theirs), there(&others));
    for name in &others {
        let _ = std::fs::remove_dir_all(folder(name));
    }
    assert!(done.unwrap().status.success());
    assert_eq!(left, [false; 2]);
    assert_eq!(kept, [true; 6], "{others:?}");
}

/// scripts/sabotage.py runs a sabotage again when Postgres ended by itself. One that a test stops isn't that.
#[tokio::test]
async fn a_postgres_that_a_test_stops_did_not_end_by_itself() {
    let mut server = Server::empty().await;
    for stop in [Server::crash, Server::kill_alone, Server::stop] {
        assert!(!server.ended_by_itself());
        stop(&mut server);
        assert!(!server.ended_by_itself());
        server.restart();
    }
    let id = server.id().to_string();
    let mut quit = std::process::Command::new("kill");
    assert!(quit.args(["-QUIT", &id]).status().unwrap().success());
    let start = Instant::now();
    while !server.ended_by_itself() {
        assert!(start.elapsed().as_secs() < 10);
        std::thread::sleep(Duration::from_millis(1));
    }
}
