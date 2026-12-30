// SPDX-License-Identifier: AGPL-3.0-or-later
//! A stopped company issues again only with a report that whoever makes the program signed, about it as it is now, and
//! with every document right (Decreto-Lei n.º 28/2019, article 11(2)(c)).
#![allow(clippy::unwrap_used)]

mod common;

use common::{ADMIN, APP, CHECKS, OWNER, Setup, Signing, producer, setup};
use open_fatura_servidor::{
    Checker, IssueError, Issuer, Keys, NewSeries, ProvedStatement, ReopenError, Reopened,
    ReportKeys, SignedStatement, StatementError, create_series, last_migration, reopen,
};
use open_fatura_testes::ReportSigner;
use serde_json::{Value, json};
use sqlx::{AssertSqlSafe, Executor};
use std::collections::BTreeMap;
use std::sync::{Arc, LazyLock};
use std::time::Duration;
use tokio::time::sleep;
use uuid::Uuid;

const NIF: &str = "599999993";
const WHY: &str = "FT A/1: the content isn't the one that was issued";
const WHO: &str = "Quem instala";

/// Making one takes a while.
static SIGNER: LazyLock<ReportSigner> = LazyLock::new(|| ReportSigner::new().unwrap());
static OTHER: LazyLock<ReportSigner> = LazyLock::new(|| ReportSigner::new().unwrap());

fn keys(of: &[&ReportSigner]) -> ReportKeys {
    let pems: Vec<_> = of.iter().map(|it| it.public_key().unwrap()).collect();
    let pems: Vec<_> = pems.iter().map(String::as_str).collect();
    ReportKeys::made_up(&pems).unwrap()
}

async fn stop(it: &Setup, problem: &str) -> Uuid {
    let mut admin = it.server.connect(ADMIN).await;
    sqlx::query_scalar(
        "insert into integrity_failures (company_id, problem) values ($1, $2) returning id",
    )
    .bind(it.company.id)
    .bind(problem)
    .fetch_one(&mut admin)
    .await
    .unwrap()
}

/// What whoever makes the program writes, from the description that they got.
async fn statement(it: &Setup) -> Value {
    let tables = last_migration(&mut it.server.connect(OWNER).await).await;
    let described = it
        .checker
        .describe(it.company.id, NIF, tables.unwrap())
        .await;
    let described = serde_json::to_value(described.unwrap().unwrap()).unwrap();
    let all = |name: &str| described[name].as_array().unwrap().clone();
    let series = all("series").into_iter().map(|it| {
        json!({"id": it["id"], "last_number": it["last_number"], "last_signature": it["last_signature"]})
    });
    json!({
        "format": 1,
        "company": described["company"],
        "nif": described["nif"],
        "failures": all("open").iter().map(|it| it["id"].clone()).collect::<Vec<_>>(),
        "series": series.collect::<Vec<_>>(),
        "restorations": 0,
        "program": described["program"],
        "cause": "mistake_of_the_program",
        "sent_as": "1-2026",
        "report_hash": "0".repeat(64),
    })
}

fn signed(statement: &Value) -> ProvedStatement {
    let text = statement.to_string();
    let signature = SIGNER.sign(&text).unwrap();
    let signed = SignedStatement { text, signature };
    signed.prove(&keys(&[&SIGNER])).unwrap()
}

/// Longer than any of the tests.
const TAKES: Duration = Duration::from_secs(60);

async fn try_with(
    it: &Setup,
    checker: &Checker,
    statement: &Value,
    takes: Duration,
) -> Result<Reopened, ReopenError> {
    let mut owner = it.server.connect(OWNER).await;
    reopen(
        &mut owner,
        checker,
        &signed(statement),
        (it.company.id, NIF),
        WHO,
        takes,
    )
    .await
}

async fn reopened(it: &Setup, statement: &Value) -> Result<Reopened, ReopenError> {
    try_with(it, &it.checker, statement, TAKES).await
}

/// The rows of what it could change.
async fn rows(it: &Setup) -> BTreeMap<&'static str, String> {
    let mut admin = it.server.connect(ADMIN).await;
    let mut all = BTreeMap::new();
    for table in [
        "failure_reports",
        "integrity_failures",
        "series",
        "audit_log",
    ] {
        let sql = format!(
            "select coalesce(string_agg(t::text, ',' order by t::text), '') from {table} t"
        );
        let rows = sqlx::query_scalar(AssertSqlSafe(sql));
        all.insert(table, rows.fetch_one(&mut admin).await.unwrap());
    }
    all
}

#[tokio::test]
async fn a_report_lets_the_company_go_on_in_new_series() {
    let mut it = setup().await;
    it.issue().await;
    it.issue().await;
    let failure = stop(&it, WHY).await;
    let draft = it.company.draft_in(&mut it.app, 0).await;
    let refused = it.try_issue(draft).await;
    assert!(matches!(refused, Err(IssueError::Stopped)), "{refused:?}");
    let report = statement(&it).await;
    let Reopened::Open(closed) = reopened(&it, &report).await.unwrap() else {
        panic!("it was stopped")
    };
    let closed: Vec<_> = closed
        .iter()
        .map(|it| (&*it.code, it.last_number))
        .collect();
    assert_eq!(closed, [("A", 2), ("B", 0)]);

    let mut admin = it.server.connect(ADMIN).await;
    type Row = (bool, String, String, String, Vec<u8>, bool);
    let kept: Row = sqlx::query_as(
        "select f.closed_at is not null, f.report, f.closed_by, r.statement, r.signature, f.id = any(r.failures)
         from integrity_failures f join failure_reports r on r.id = f.closing_report where f.id = $1",
    )
    .bind(failure)
    .fetch_one(&mut admin)
    .await
    .unwrap();
    assert!(kept.0 && kept.5);
    assert!(kept.1.contains("1-2026") && kept.1.contains(&"0".repeat(64)));
    assert_eq!((&*kept.2, &kept.3), (WHO, &report.to_string()));
    // Whoever has the public key can prove it again from what is there.
    let again = SignedStatement {
        text: kept.3,
        signature: kept.4,
    };
    assert!(again.prove(&keys(&[&SIGNER])).is_ok());

    let refused = it.try_issue(draft).await;
    assert!(refused.is_err() && !matches!(refused, Err(IssueError::Stopped)));
    let new = NewSeries {
        kind: "FT",
        code: "C",
        validation_code: None,
        cash_vat: false,
        recovers_year: None,
    };
    let mut owner = it.server.connect(OWNER).await;
    let new = create_series(&mut owner, it.company.id, new).await.unwrap();
    it.company.series.push(new);
    let last = it.company.series.len() - 1;
    assert_eq!(it.issue_in(last).await.number, 1);
    assert!(it.checker.verify(it.company.id).await.unwrap().is_empty());

    // Whoever lost the answer asks again.
    let before = rows(&it).await;
    assert_eq!(
        reopened(&it, &report).await.unwrap(),
        Reopened::AlreadyThere
    );
    assert_eq!(rows(&it).await, before);
    // The AT may want to know more. Nothing else changes.
    let mut more = report.clone();
    more["sent_as"] = "2-2026".into();
    assert_eq!(reopened(&it, &more).await.unwrap(), Reopened::Added);
    let mut after = rows(&it).await;
    assert_ne!(after["failure_reports"], before["failure_reports"]);
    after.insert("failure_reports", before["failure_reports"].clone());
    assert_eq!(after, before);
    // None of them is about what comes next.
    stop(&it, WHY).await;
    for old in [&report, &more] {
        let refused = reopened(&it, old).await;
        assert!(matches!(refused, Err(ReopenError::OtherFailures)));
    }
}

/// Each one is signed, and nothing changes.
#[tokio::test]
async fn a_report_is_about_the_company_as_it_is() {
    let mut it = setup().await;
    it.issue().await;
    stop(&it, WHY).await;
    stop(&it, "FT A/1: it is there twice").await;
    let right = statement(&it).await;
    let before = rows(&it).await;
    type Expected = fn(&ReopenError) -> bool;
    let company: Expected = |it| matches!(it, ReopenError::AnotherCompany);
    let failures: Expected = |it| matches!(it, ReopenError::OtherFailures);
    let state: Expected = |it| matches!(it, ReopenError::OtherState);
    let other = Uuid::now_v7().to_string();
    let with = |place: &str, value: Value| {
        let mut statement = right.clone();
        *statement.pointer_mut(place).unwrap() = value;
        statement
    };
    let one = json!([right["failures"][0]]);
    let more = json!([right["failures"][0], right["failures"][1], other]);
    for (wrong, expected) in [
        (with("/company", json!(other)), company),
        (with("/nif", json!("500000000")), company),
        (with("/failures", one), failures),
        (with("/failures", more), failures),
        (with("/failures", json!([other])), failures),
        (with("/series/0/last_number", json!(2)), state),
        (with("/series/0/last_signature", Value::Null), state),
        (with("/series/1/id", json!(other)), state),
        (with("/series", json!([right["series"][0]])), state),
        (with("/restorations", json!(1)), state),
    ] {
        let refused = reopened(&it, &wrong).await.unwrap_err();
        assert!(expected(&refused), "{refused:?} with {wrong}");
        assert_eq!(rows(&it).await, before);
    }
    assert!(reopened(&it, &right).await.is_ok());
}

/// Nobody hides a difference behind a report.
#[tokio::test]
async fn a_difference_keeps_the_company_stopped() {
    let mut it = setup().await;
    it.issue().await;
    stop(&it, WHY).await;
    let report = statement(&it).await;
    let before = rows(&it).await;
    let none = Checker::new(it.server.pool(CHECKS).await, Keys::new()).await;
    let refused = try_with(&it, &none.unwrap(), &report, TAKES).await;
    let Err(ReopenError::NotChecked(versions)) = refused else {
        panic!("{refused:?}")
    };
    assert_eq!(versions, [1]);
    let mut admin = it.server.connect(ADMIN).await;
    let hidden = "revoke select on cancellations from open_fatura_checks";
    admin.execute(hidden).await.unwrap();
    let refused = reopened(&it, &report).await;
    assert!(matches!(refused, Err(ReopenError::NotChecked(_))));
    let back = "grant select on cancellations to open_fatura_checks";
    admin.execute(back).await.unwrap();
    it.tamper("update documents set customer_name = 'Outro'")
        .await;
    let refused = reopened(&it, &report).await;
    let Err(ReopenError::StillWrong(problems)) = refused else {
        panic!("{refused:?}")
    };
    // This series was made without the command, so nobody knows its name.
    assert_eq!(problems.len(), 1);
    assert_eq!(rows(&it).await, before);
}

/// The last document is right with the new key, and nothing says whether the first one is.
#[tokio::test]
async fn an_old_key_that_is_missing_keeps_the_company_stopped() {
    let mut it = setup().await;
    it.issue().await;
    let new = Signing::with_version(&it.server, 2);
    let both = Keys::from([(1, it.signing.key()), (2, new.key())]);
    let issuer = Issuer::new(
        it.server.pool(APP).await,
        both.clone(),
        new.program(),
        producer(),
    );
    let draft = it.company.draft(&mut it.app).await;
    let issuer = issuer.await.unwrap();
    it.company.issue(&issuer, draft).await.unwrap();
    let checker = Checker::new(it.server.pool(CHECKS).await, both).await;
    it.checker = Arc::new(checker.unwrap());
    stop(&it, WHY).await;
    let report = statement(&it).await;
    let only_new = Keys::from([(2, new.key())]);
    let forgot = Checker::new(it.server.pool(CHECKS).await, only_new).await;
    let refused = try_with(&it, &forgot.unwrap(), &report, TAKES).await;
    let Err(ReopenError::NotChecked(versions)) = refused else {
        panic!("{refused:?}")
    };
    assert_eq!(versions, [1]);
    assert!(reopened(&it, &report).await.is_ok());
}

#[tokio::test]
async fn only_the_database_in_use_and_of_this_version_opens() {
    let mut it = setup().await;
    it.issue().await;
    stop(&it, WHY).await;
    let report = statement(&it).await;
    let before = rows(&it).await;
    let mut admin = it.server.connect(ADMIN).await;
    let newer =
        "insert into _sqlx_migrations (version, description, success, checksum, execution_time)
        values (9000, 'newer', true, '', 0)";
    admin.execute(newer).await.unwrap();
    let refused = reopened(&it, &report).await;
    assert!(matches!(refused, Err(ReopenError::OtherTables)));
    let back = "delete from _sqlx_migrations where version = 9000";
    admin.execute(back).await.unwrap();
    // Writing the row again is what putting back a copy does.
    let copy = "update this_database set timeline = timeline";
    admin.execute(copy).await.unwrap();
    let refused = reopened(&it, &report).await;
    assert!(matches!(refused, Err(ReopenError::IsACopy)));
    assert_eq!(rows(&it).await, before);
}

/// What the check finds meanwhile isn't in the report, so the company is still stopped.
#[tokio::test]
async fn what_is_found_meanwhile_stays_open() {
    let mut it = setup().await;
    it.issue().await;
    stop(&it, WHY).await;
    let report = statement(&it).await;
    let mut checks = it.server.connect(CHECKS).await;
    let found = format!(
        "begin; set local open_fatura.company_id = '{0}';
         insert into integrity_failures (company_id, problem) values ('{0}', 'FT A/1: it is there twice')",
        it.company.id
    );
    checks
        .execute(sqlx::raw_sql(AssertSqlSafe(found)))
        .await
        .unwrap();
    let done = reopened(&it, &report).await.unwrap();
    assert!(matches!(done, Reopened::Open(_)));
    checks.execute("commit").await.unwrap();
    let draft = it.company.draft_in(&mut it.app, 0).await;
    let refused = it.try_issue(draft).await;
    assert!(matches!(refused, Err(IssueError::Stopped)), "{refused:?}");
}

/// The series of the company, for whoever has to wait for them.
const SERIES: &str = "select from series order by id for update nowait";

/// Whoever had a series before the report changes a document and lets go of it. The check starts after that, so it sees the
/// company as it is from there on, and not as it was when the command started.
#[tokio::test]
async fn the_check_sees_the_company_as_it_is_when_nobody_can_issue() {
    for (change, is_wrong) in [
        ("update documents set customer_name = 'Outro'", true),
        // Then the series aren't the ones of the report, and Postgres says that someone changed them.
        (
            "update series set closed_at = now() where code = 'B'",
            false,
        ),
    ] {
        let mut it = setup().await;
        it.issue().await;
        stop(&it, WHY).await;
        let report = statement(&it).await;
        let mut other = it.server.connect(ADMIN).await;
        let hold =
            "set session_replication_role = replica; begin; select from series for no key update";
        other.execute(sqlx::raw_sql(hold)).await.unwrap();
        let changing = async {
            // It's waiting for the series by now.
            let mut admin = it.server.connect(ADMIN).await;
            let waits = "select exists (select from pg_stat_activity
                where usename = 'open_fatura_owner' and wait_event_type = 'Lock')";
            while !sqlx::query_scalar::<_, bool>(waits)
                .fetch_one(&mut admin)
                .await
                .unwrap()
            {
                sleep(Duration::from_millis(5)).await;
            }
            other.execute(change).await.unwrap();
            other.execute("commit").await.unwrap();
        };
        let (refused, ()) = tokio::join!(reopened(&it, &report), changing);
        match refused {
            Err(ReopenError::StillWrong(problems)) => assert!(is_wrong, "{problems:?}"),
            Err(ReopenError::Database(why)) => {
                let code = why.as_database_error().and_then(|it| it.code());
                assert_eq!((code.as_deref(), is_wrong), (Some("40001"), false));
            }
            other => panic!("{other:?}"),
        }
        let mut admin = it.server.connect(ADMIN).await;
        let open = "select count(*) from integrity_failures where closed_at is null";
        let open: i64 = sqlx::query_scalar(open)
            .fetch_one(&mut admin)
            .await
            .unwrap();
        assert_eq!(open, 1);
    }
}

/// While the documents are checked nobody issues and nobody changes them, and whoever reads them or writes a draft doesn't
/// notice. If the connection of the check ends, the company is let go of, and is as it was.
#[tokio::test]
async fn a_company_is_held_until_its_check_ends() {
    let mut it = setup().await;
    it.issue().await;
    stop(&it, WHY).await;
    let report = statement(&it).await;
    let before = rows(&it).await;
    // The check waits for this one, for as long as all of the below takes.
    let mut other = it.server.connect(ADMIN).await;
    other.execute(sqlx::raw_sql(HOLD)).await.unwrap();
    let mut app = it.server.connect(APP).await;
    let company = it.company.clone();
    let meanwhile = async {
        let mut admin = it.server.connect(ADMIN).await;
        let waits = "select pid from pg_stat_activity
            where usename = 'open_fatura_checks' and wait_event_type = 'Lock'";
        let pid: i32 = loop {
            let pid = sqlx::query_scalar(waits).fetch_optional(&mut admin).await;
            if let Some(pid) = pid.unwrap() {
                break pid;
            }
            sleep(Duration::from_millis(5)).await;
        };
        let held = admin.execute(SERIES).await.unwrap_err();
        let code = held.as_database_error().and_then(|it| it.code());
        assert_eq!(code.as_deref(), Some("55P03"));
        // Whatever the account and the triggers.
        admin.execute("set lock_timeout = '50ms'").await.unwrap();
        let tables = "select relname::text from pg_class where relkind = 'r' and (relname ~ '^(document|receipt)'
            or relname = 'cancellations') order by 1";
        let tables: Vec<String> = sqlx::query_scalar(tables)
            .fetch_all(&mut admin)
            .await
            .unwrap();
        assert_eq!(tables.len(), 12, "{tables:?}");
        for table in tables {
            let read = format!("select count(*) from {table}");
            admin.execute(AssertSqlSafe(read)).await.unwrap();
            for change in [
                format!("update {table} set company_id = company_id"),
                format!("insert into {table} select * from {table}"),
                format!("delete from {table}"),
            ] {
                let held = admin.execute(AssertSqlSafe(change)).await.unwrap_err();
                let code = held.as_database_error().and_then(|it| it.code());
                assert_eq!(code.as_deref(), Some("55P03"), "{table}");
            }
        }
        company.draft_in(&mut app, 0).await;
        // It's the same check, so the draft didn't wait for its end.
        let still: Option<i32> = sqlx::query_scalar(waits)
            .fetch_optional(&mut admin)
            .await
            .unwrap();
        assert_eq!(still, Some(pid));
        let kill = "select pg_terminate_backend($1)";
        sqlx::query(kill)
            .bind(pid)
            .execute(&mut admin)
            .await
            .unwrap();
    };
    let (refused, ()) = tokio::join!(
        try_with(&it, &it.checker, &report, Duration::from_secs(600)),
        meanwhile
    );
    assert!(
        matches!(refused, Err(ReopenError::Database(_))),
        "{refused:?}"
    );
    is_let_go(&it).await;
    other.execute("rollback").await.unwrap();
    assert_eq!(rows(&it).await, before);
    assert!(matches!(
        reopened(&it, &report).await,
        Ok(Reopened::Open(_))
    ));
}

/// The check could never end, so only the limit can end it, however long the rest takes.
#[tokio::test]
async fn a_check_that_does_not_end_lets_go_of_the_company() {
    let mut it = setup().await;
    it.issue().await;
    stop(&it, WHY).await;
    let report = statement(&it).await;
    let before = rows(&it).await;
    let mut other = it.server.connect(ADMIN).await;
    other.execute(sqlx::raw_sql(HOLD)).await.unwrap();
    let refused = try_with(&it, &it.checker, &report, Duration::from_millis(500)).await;
    assert!(matches!(refused, Err(ReopenError::TooSlow)), "{refused:?}");
    is_let_go(&it).await;
    other.execute("rollback").await.unwrap();
    assert_eq!(rows(&it).await, before);
    assert!(matches!(
        reopened(&it, &report).await,
        Ok(Reopened::Open(_))
    ));
}

/// The check reads this table, and nothing else here does.
const HOLD: &str = "begin; lock table signing_keys in access exclusive mode";

/// At once, and not when the connection is used again.
async fn is_let_go(it: &Setup) {
    let mut admin = it.server.connect(ADMIN).await;
    admin.execute(SERIES).await.unwrap();
}

#[tokio::test]
async fn two_at_the_same_time_open_it_once() {
    let mut it = setup().await;
    it.issue().await;
    stop(&it, WHY).await;
    let report = statement(&it).await;
    let (one, other) = tokio::join!(reopened(&it, &report), reopened(&it, &report));
    let opened = [&one, &other];
    let opened = opened
        .iter()
        .filter(|it| matches!(it, Ok(Reopened::Open(_))));
    assert_eq!(opened.count(), 1, "{one:?} {other:?}");
    assert_eq!(
        reopened(&it, &report).await.unwrap(),
        Reopened::AlreadyThere
    );
    let mut admin = it.server.connect(ADMIN).await;
    let reports: i64 = sqlx::query_scalar("select count(*) from failure_reports")
        .fetch_one(&mut admin)
        .await
        .unwrap();
    assert_eq!(reports, 1);
}

/// The application can't do it, whatever it's given.
#[tokio::test]
async fn only_the_owner_of_the_tables_opens_it() {
    let mut it = setup().await;
    it.issue().await;
    stop(&it, WHY).await;
    let report = signed(&statement(&it).await);
    let before = rows(&it).await;
    for account in [APP, CHECKS] {
        let mut other = it.server.connect(account).await;
        let company = (it.company.id, NIF);
        let refused = reopen(&mut other, &it.checker, &report, company, WHO, TAKES).await;
        assert!(matches!(refused, Err(ReopenError::Database(_))));
    }
    assert_eq!(rows(&it).await, before);
}

#[test]
fn only_the_right_keys_sign_a_report() {
    let right = json!({
        "format": 1, "company": Uuid::now_v7(), "nif": NIF, "failures": [Uuid::now_v7()], "series": [],
        "restorations": 0, "program": "0.0.0", "cause": "changed_and_put_back", "sent_as": "1",
        "report_hash": "a".repeat(64),
    });
    let prove = |text: String, signature: Vec<u8>, keys: &ReportKeys| {
        let proved = SignedStatement { text, signature }.prove(keys);
        proved.map(|it| it.statement.cause)
    };
    let text = right.to_string();
    let signature = SIGNER.sign(&text).unwrap();
    let both = keys(&[&OTHER, &SIGNER]);
    assert!(prove(text.clone(), signature.clone(), &both).is_ok());
    for (text, signature, keys) in [
        (text.clone(), signature.clone(), ReportKeys::default()),
        (text.clone(), signature.clone(), keys(&[&OTHER])),
        (format!("{text} "), signature.clone(), both.clone()),
        (text.clone(), signature[1..].to_vec(), both.clone()),
        (text.clone(), Vec::new(), both.clone()),
    ] {
        assert_eq!(
            prove(text, signature, &keys),
            Err(StatementError::NotSigned)
        );
    }
    // Signed, and still not one that this version knows.
    for (field, value) in [
        ("format", json!(2)),
        ("cause", json!("other")),
        ("failures", json!([])),
        ("sent_as", json!(" ")),
        ("report_hash", json!("A".repeat(64))),
        ("more", json!(1)),
    ] {
        let mut wrong = right.clone();
        wrong[field] = value;
        let text = wrong.to_string();
        let signature = SIGNER.sign(&text).unwrap();
        assert_eq!(
            prove(text, signature, &both),
            Err(StatementError::NotReadable),
            "{field}"
        );
    }
}

/// A version for others only has real keys, and the ones of the documents never sign a report.
#[test]
fn the_keys_for_tests_are_never_the_ones_of_the_program() {
    let made_up = SIGNER.public_key().unwrap();
    assert!(ReportKeys::new(&[&made_up]).is_err());
    assert!(ReportKeys::new(&[]).unwrap().is_empty());
    let signer = open_fatura_testes::Signer::new(1).unwrap();
    let of_documents = signer.public_key().unwrap();
    assert!(ReportKeys::made_up(&[&of_documents]).is_err());
    assert!(ReportKeys::new(&[&of_documents]).is_err());
}
