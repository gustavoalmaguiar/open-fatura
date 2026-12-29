// SPDX-License-Identifier: AGPL-3.0-or-later
//! Postgres can wait until another machine also has what was saved, so that losing this one loses no document. Here
//! that machine is one that never answers, except in the last test, which follows docs/servidor-http.md.
#![allow(clippy::unwrap_used)]

mod common;

use common::made_up::made_up;
use common::{ADMIN, APP, IssueAsSeen, OWNER, Receiver, Server, producer, setup};
use open_fatura_servidor::{
    Access, AccessError, CancelReceiptRequest, Document, Issuer, Keys, ReceiptContent,
    ReceiptContentLine, ReceiptContentPayment, ReceiptRequest, RestoredCopy, SecondCopy,
    SessionLimits, is_same_database, use_restored_copy,
};
use sqlx::{Connection, Executor};
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::task::JoinSet;
use tokio::time::sleep;
use uuid::Uuid;

/// Whether Postgres waits for a machine with this name.
async fn wait_for(server: &Server, name: Option<&str>) {
    let mut admin = server.connect(ADMIN).await;
    let change = match name {
        Some(name) => format!("alter system set synchronous_standby_names = '{name}'"),
        None => "alter system reset synchronous_standby_names".into(),
    };
    admin.execute(sqlx::AssertSqlSafe(change)).await.unwrap();
    admin.execute("select pg_reload_conf()").await.unwrap();
    let is_set = "select current_setting('synchronous_standby_names')";
    loop {
        let mut new = server.connect(APP).await;
        let now: String = sqlx::query_scalar(is_set)
            .fetch_one(&mut new)
            .await
            .unwrap();
        if now == name.unwrap_or_default() {
            break;
        }
        sleep(Duration::from_millis(20)).await;
    }
    // The connections that were open read it a moment later.
    sleep(Duration::from_millis(300)).await;
}

async fn waiting(server: &Server) -> i64 {
    let mut admin = server.connect(ADMIN).await;
    let waiting = "select count(*) from pg_stat_activity where wait_event = 'SyncRep'";
    sqlx::query_scalar(waiting)
        .fetch_one(&mut admin)
        .await
        .unwrap()
}

fn paying(series: Uuid, document: &Document, amount: &str) -> ReceiptContent {
    ReceiptContent {
        series_id: series,
        date: Some(document.date.clone()),
        lines: vec![ReceiptContentLine {
            document_id: document.id,
            received: amount.into(),
        }],
        payments: vec![ReceiptContentPayment {
            mechanism: "TB".into(),
            amount: Some(amount.into()),
            date: document.date.clone(),
        }],
        withholdings: Vec::new(),
        waives_withholding: false,
    }
}

/// Nobody gets a document, a receipt or what cancels them before the other machine has it. A session that lasts
/// longer in the same connection, right before, changes nothing.
#[tokio::test]
async fn whatever_is_issued_waits_for_the_other_machine() {
    let mut it = setup().await;
    let (to_cancel, paid, owed) = (it.issue().await, it.issue().await, it.issue().await);
    let series = it.company.add_series(&mut it.app, "RG", "R").await;
    let other = it.company.add_series(&mut it.app, "RG", "S").await;
    let content = paying(series, &paid, "1");
    let old = Uuid::now_v7();
    let receipt = |receipt, content| ReceiptRequest {
        company: it.company.id,
        session: &it.company.ana,
        receipt,
        content,
        seen: None,
        confirmed: &[],
    };
    it.issuer
        .issue_as_seen(receipt(old, &content))
        .await
        .unwrap();
    let draft = it.company.draft_in(&mut it.app, 1).await;
    let content = paying(other, &owed, "1");
    let mut admin = it.server.connect(ADMIN).await;
    wait_for(&it.server, Some("other")).await;

    // One connection for each, which a session used before.
    let mut asking = JoinSet::new();
    let it = Arc::new(it);
    for what in 0..4 {
        let (it, content) = (Arc::clone(&it), content.clone());
        asking.spawn(async move {
            let pool = it.server.pool_of(APP, 1).await;
            let access = Access::new(pool.clone(), SessionLimits::default())
                .await
                .unwrap();
            access.session(&it.company.chefe).await.unwrap();
            let keys = Keys::from([(1, it.signing.key())]);
            let program = it.signing.program();
            let issuer = Issuer::new(pool, keys, program, producer());
            let issuer = issuer.await.unwrap();
            match what {
                0 => drop(it.company.issue(&issuer, draft).await.unwrap()),
                1 => drop(it.company.cancel(&issuer, to_cancel.id, "x").await.unwrap()),
                2 => {
                    let request = ReceiptRequest {
                        company: it.company.id,
                        session: &it.company.ana,
                        receipt: Uuid::now_v7(),
                        content: &content,
                        seen: None,
                        confirmed: &[],
                    };
                    drop(issuer.issue_as_seen(request).await.unwrap());
                }
                _ => {
                    let request = CancelReceiptRequest {
                        company: it.company.id,
                        session: &it.company.chefe,
                        receipt: old,
                        reason: "x",
                        original_printed: false,
                        original_recovered: false,
                        confirmed: &[],
                    };
                    drop(issuer.cancel_receipt(request).await.unwrap());
                }
            }
            what
        });
    }
    let mut most = 0;
    for _ in 0..50 {
        most = most.max(waiting(&it.server).await);
        assert!(asking.try_join_next().is_none(), "someone didn't wait");
        sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(most, 4);
    let count = "select (select count(*) from documents) + (select count(*) from cancellations)
        + (select count(*) from receipts) + (select count(*) from receipt_cancellations)";
    let seen: i64 = sqlx::query_scalar(count)
        .fetch_one(&mut admin)
        .await
        .unwrap();
    assert_eq!(seen, 4);
    wait_for(&it.server, None).await;
    assert_eq!(asking.join_all().await.len(), 4);
    let seen: i64 = sqlx::query_scalar(count)
        .fetch_one(&mut admin)
        .await
        .unwrap();
    assert_eq!(seen, 8);
}

/// Whoever only looks at documents goes on, and can also sign in and out.
#[tokio::test]
async fn sessions_wait_for_nobody() {
    let it = setup().await;
    let access = Access::new(it.server.pool(APP).await, SessionLimits::default());
    let access = access.await.unwrap();
    let mut admin = it.server.connect(ADMIN).await;
    let long_ago = "update sessions set ends_at = ends_at - interval '2 minutes'";
    admin.execute(long_ago).await.unwrap();
    wait_for(&it.server, Some("other")).await;
    let all = async {
        assert_eq!(access.second_copy().await.unwrap(), SecondCopy::Stopped);
        access.session(&it.company.ana).await.unwrap();
        // A wrong password has to be counted, and that is saved too.
        let login = format!("chefe-{}", it.company.id);
        let wrong = access.sign_in(&login, made_up("other")).await;
        assert!(matches!(wrong, Err(AccessError::WrongCredentials)));
        access.sign_out(&it.company.chefe).await.unwrap();
    };
    tokio::time::timeout(Duration::from_secs(8), all)
        .await
        .unwrap();
    let longer = "select bool_and(ends_at > now() + interval '59 minutes') from sessions
        where user_id = (select user_id from memberships where code = 'ana')";
    let longer: bool = sqlx::query_scalar(longer)
        .fetch_one(&mut admin)
        .await
        .unwrap();
    assert!(longer);
    wait_for(&it.server, None).await;
    assert_eq!(access.second_copy().await.unwrap(), SecondCopy::NotNeeded);
}

/// The program says the same as Postgres, which is the one that waits: with a name that it didn't understand, nobody
/// could issue anything.
#[tokio::test]
async fn any_name_of_the_other_machine_works() {
    let server = Server::new().await;
    let mut receivers = Vec::new();
    for (number, name) in ["my.copy", "the copy", "twin", "twin", "copy 2 (home)"]
        .iter()
        .enumerate()
    {
        let wal = server.folder().join(format!("wal{number}"));
        receivers.push(Receiver::named(&server, name, &wal, &[]).await);
    }
    let mut admin = server.connect(ADMIN).await;
    let all = "select count(*) from pg_stat_replication where state = 'streaming'";
    let start = Instant::now();
    while sqlx::query_scalar::<_, i64>(all)
        .fetch_one(&mut admin)
        .await
        .unwrap()
        < 5
    {
        assert!(start.elapsed().as_secs() < 20, "some never connected");
        sleep(Duration::from_millis(50)).await;
    }
    let access = Access::new(server.pool(APP).await, SessionLimits::default());
    let access = access.await.unwrap();
    for (names, there) in [
        ("\"my.copy\"", SecondCopy::There),
        ("\"The Copy\"", SecondCopy::There),
        (
            "FIRST 2 (nobody, \"the copy\", \"my.copy\")",
            SecondCopy::There,
        ),
        ("ANY 2 (twin)", SecondCopy::There),
        ("\"copy 2 (home)\"", SecondCopy::There),
        ("2 (twin, nobody)", SecondCopy::There),
        ("2 (nobody, \"copy 2 (home)\")", SecondCopy::Stopped),
        ("\"copy\"", SecondCopy::Stopped),
        ("ANY 3 (twin)", SecondCopy::Stopped),
        ("ANY 2 (nobody, \"the copy\")", SecondCopy::Stopped),
    ] {
        wait_for(&server, Some(names)).await;
        assert_eq!(access.second_copy().await.unwrap(), there, "{names}");
        let mut admin = server.connect(ADMIN).await;
        let saving = admin.execute("comment on schema public is 'x'");
        let saved = tokio::time::timeout(Duration::from_secs(2), saving).await;
        assert_eq!(saved.is_ok(), there == SecondCopy::There, "{names}");
    }
    wait_for(&server, None).await;
}

/// The server is gone, with its disk. Every document that someone got is in the other machine.
#[tokio::test]
async fn nothing_is_lost_with_the_server() {
    let mut it = setup().await;
    let folder = it.server.folder().to_path_buf();
    let (wal, copy, data) = (folder.join("wal"), folder.join("copy"), folder.join("data"));
    it.issue().await;
    let receiver = Receiver::start(&it.server).await;
    let mut base = Command::new("pg_basebackup");
    base.args(["--checkpoint=fast", "--write-recovery-conf", "--no-sync"])
        .args(["--username", ADMIN, "--host"])
        .arg(&folder)
        .arg("--pgdata")
        .arg(&copy);
    assert!(base.status().unwrap().success());
    wait_for(&it.server, Some("other")).await;
    let access = Access::new(it.server.pool(APP).await, SessionLimits::default());
    let access = access.await.unwrap();
    // It's one of the names, whole, and as many as Postgres asks for.
    for (names, there) in [
        ("other", SecondCopy::There),
        ("\"other\", another", SecondCopy::There),
        ("ANY 1 (another, OTHER)", SecondCopy::There),
        ("*", SecondCopy::There),
        ("ANY 2 (other, other)", SecondCopy::Stopped),
        ("other2", SecondCopy::Stopped),
        ("\"other.machine\"", SecondCopy::Stopped),
        ("\"the other\"", SecondCopy::Stopped),
        ("\"an-other\"", SecondCopy::Stopped),
        ("ANY 2 (other, another)", SecondCopy::Stopped),
        ("2 (other, another)", SecondCopy::Stopped),
    ] {
        wait_for(&it.server, Some(names)).await;
        let now = access.second_copy().await.unwrap();
        assert_eq!(now, there, "{names}");
    }
    wait_for(&it.server, Some("other")).await;
    let cancelled = it.issue().await;
    it.company
        .cancel(&it.issuer, cancelled.id, "x")
        .await
        .unwrap();

    // The other machine stops for a while. Whoever was issuing gets the document when it comes back.
    let draft = it.company.draft(&mut it.app).await;
    drop(receiver);
    let start = Instant::now();
    while access.second_copy().await.unwrap() == SecondCopy::There {
        assert!(start.elapsed().as_secs() < 20, "nobody saw it stop");
        sleep(Duration::from_millis(50)).await;
    }
    let mut issuing = Box::pin(it.company.issue(&it.issuer, draft));
    let early = tokio::time::timeout(Duration::from_secs(2), &mut issuing).await;
    assert!(early.is_err(), "it didn't wait");
    let receiver = Receiver::start(&it.server).await;
    let issued = tokio::time::timeout(Duration::from_secs(20), issuing).await;
    assert_eq!(issued.unwrap().unwrap().number, 3);
    let last = it.issue().await;
    assert_eq!(last.number, 4);
    // Nothing else gets there after the last one.
    drop(receiver);

    it.server.stop();
    std::fs::remove_dir_all(&data).unwrap();
    std::fs::rename(&copy, &data).unwrap();
    for file in std::fs::read_dir(&wal).unwrap() {
        let file = file.unwrap().path();
        if file.extension().is_some_and(|it| it == "partial") {
            std::fs::rename(&file, file.with_extension("")).unwrap();
        }
    }
    // Whoever forgets the next step can't save anything, or the numbers of what is missing would be used again.
    it.server.restart();
    let mut admin = it.server.connect(ADMIN).await;
    let saves = "create table something ()";
    assert!(admin.execute(saves).await.is_err());
    admin.close().await.unwrap();
    it.server.stop();
    let restore = format!("\nrestore_command = 'cp \"{}/%f\" \"%p\"'\n", wal.display());
    let configuration = data.join("postgresql.auto.conf");
    let before = std::fs::read_to_string(&configuration).unwrap();
    std::fs::write(&configuration, before + &restore).unwrap();
    it.server.restart();

    // Before letting it save, they look at when the last thing was saved.
    let mut admin = it.server.connect(ADMIN).await;
    let there = "select coalesce(bool_or(number = 4 and pg_last_xact_replay_timestamp() >= saved_at), false)
        from documents";
    let start = Instant::now();
    loop {
        let there = sqlx::query_scalar(there).fetch_one(&mut admin).await;
        if there.unwrap_or(false) {
            break;
        }
        assert!(start.elapsed().as_secs() < 20, "the last one isn't there");
        sleep(Duration::from_millis(50)).await;
    }
    assert!(admin.execute(saves).await.is_err());
    admin.execute("select pg_promote()").await.unwrap();
    let mut owner = it.server.connect(OWNER).await;
    let kept = "select (select array_agg(number order by number) from documents),
        (select array_agg(document_id) from cancellations), (select signature from documents where number = 4)";
    let kept: (Vec<i64>, Vec<Uuid>, String) =
        sqlx::query_as(kept).fetch_one(&mut admin).await.unwrap();
    assert_eq!(
        kept,
        (vec![1, 2, 3, 4], vec![cancelled.id], last.signature.clone())
    );
    // The program can't tell that nothing was lost, so it starts other series (docs/servidor-http.md).
    assert!(!is_same_database(&mut owner).await.unwrap());
    let again = RestoredCopy {
        company: it.company.id,
        done_by: "Quem gere",
        administrator: &format!("chefe-{}", it.company.id),
        before: 0,
        looks_original: false,
    };
    use_restored_copy(&mut owner, again).await.unwrap().unwrap();
}
