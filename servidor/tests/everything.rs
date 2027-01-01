// SPDX-License-Identifier: AGPL-3.0-or-later
//! The check of a company reads everything that is there, and not only what should be. These are rows that the
//! tables refuse, so each test takes those rules away first.
#![allow(clippy::unwrap_used)]

mod common;

use common::{ADMIN, Company, IssueAsSeen, OWNER, Server, Setup, Signing, checker, setup};
use open_fatura_servidor::{
    CancelReceiptRequest, CheckError, Document, IssueError, NewSeries, ReceiptContent,
    ReceiptContentLine, ReceiptContentPayment, ReceiptRequest, ReceiptWarning, create_series,
};
use sqlx::{AssertSqlSafe, Executor, PgConnection};
use std::sync::Arc;
use uuid::Uuid;

/// The rows that a test adds, to take them away before the next ones.
const EXTRA: &str = "00000000-0000-0000-0000-0000000000ff";
const NOWHERE: &str = "00000000-0000-0000-0000-0000000000aa";
const NOBODY: &str = "00000000-0000-0000-0000-000000000000";

/// Everything that a company issues, what says that it did, and what its customers agreed to. Nothing in them ever goes
/// away.
const TABLES: [&str; 20] = [
    "audit_log",
    "cancellations",
    "customer_emails",
    "document_lines",
    "document_payments",
    "document_sheets",
    "document_withholdings",
    "documents",
    "failure_reports",
    "integrity_failures",
    "receipt_cancellations",
    "receipt_lines",
    "receipt_payments",
    "receipt_sheets",
    "receipt_withholdings",
    "receipts",
    "restorations",
    "sent_emails",
    "series",
    "series_before_sheets",
];

/// Then nothing says that it's from before the sheets.
fn has_no_place(with: &str) -> bool {
    [r#""series_id": null"#, r#""number": null"#]
        .iter()
        .any(|it| with.contains(it))
}

/// Someone with full access to the server, in tables without their rules.
async fn without_rules(it: &Setup) -> PgConnection {
    let mut admin = it.server.connect(ADMIN).await;
    let tables = TABLES.join("', '");
    let sql = format!(
        "set session_replication_role = replica;
        do $$ declare it record; begin
            for it in select conrelid::regclass as name, conname from pg_constraint
                where conrelid::regclass::text in ('{tables}') and contype in ('u', 'c', 'f', 'p', 'n')
                order by contype = 'n', contype = 'p'
            loop
                execute format('alter table %s drop constraint if exists %I cascade', it.name, it.conname);
            end loop;
            for it in select indexrelid::regclass as name from pg_index
                where indrelid::regclass::text in ('{tables}') and indisunique
            loop
                execute format('drop index %s', it.name);
            end loop;
        end $$"
    );
    admin.execute(AssertSqlSafe(sql)).await.unwrap();
    admin
}

/// As if every document could be from before they had sheets. The ones without it are something else to find.
async fn need_no_sheets(it: &Setup, admin: &mut PgConnection) {
    let company = it.company.id;
    let sql = format!(
        "insert into series_before_sheets
         select '{company}', id, 1000 from (select id from series union select '{NOWHERE}') as series"
    );
    admin.execute(AssertSqlSafe(sql)).await.unwrap();
}

/// Keeps everything as it is now, for [`restore`].
async fn keep(admin: &mut PgConnection) {
    for table in TABLES {
        let sql = format!("create table kept_{table} as select * from {table}");
        admin.execute(AssertSqlSafe(sql)).await.unwrap();
    }
}

async fn restore(admin: &mut PgConnection) {
    for table in TABLES {
        let columns =
            "select string_agg(quote_ident(column_name), ', ') from information_schema.columns
            where table_schema = 'public' and table_name = $1 and is_generated = 'NEVER'";
        let columns: String = sqlx::query_scalar(columns)
            .bind(table)
            .fetch_one(&mut *admin)
            .await
            .unwrap();
        let sql = format!(
            "delete from {table}; insert into {table} ({columns}) select {columns} from kept_{table}"
        );
        admin.execute(AssertSqlSafe(sql)).await.unwrap();
    }
}

/// What the check finds after this change. The company stops for each reason.
async fn found_after(it: &Setup, admin: &mut PgConnection, change: &str) -> Vec<String> {
    let change = AssertSqlSafe(change.to_string());
    admin.execute(change).await.unwrap();
    let problems = it.checker.verify(it.company.id).await.unwrap();
    let stopped = format!(
        "select problem from integrity_failures where company_id = '{}' order by id",
        it.company.id
    );
    let stopped: Vec<String> = sqlx::query_scalar(AssertSqlSafe(stopped))
        .fetch_all(&mut *admin)
        .await
        .unwrap();
    assert_eq!(stopped, problems);
    // Whoever makes the program reads the same, whatever is in the tables. These series weren't made by the command, that
    // also writes in the log how each one was created.
    let logged = format!(
        "insert into audit_log (company_id, action, details)
         select '{id}', 'created a series',
             jsonb_build_object('series_id', s.id, 'kind', coalesce(s.kind, 'FT'), 'code', s.code)
         from series s where s.company_id = '{id}'
         returning id::text",
        id = it.company.id
    );
    let logged: Vec<String> = sqlx::query_scalar(AssertSqlSafe(logged))
        .fetch_all(&mut *admin)
        .await
        .unwrap();
    let described = it.checker.describe(it.company.id, "599999993", 40).await;
    let told = described
        .unwrap()
        .map_or(Vec::new(), |it| it.check.problems);
    // One without a kind isn't as in that log, which wasn't there for the check.
    let is_of_that_log = |it: &Option<String>| {
        let text = it
            .as_ref()
            .filter(|it| it.ends_with(" isn't as it was created"));
        text.is_some_and(|it| !problems.contains(it))
    };
    let told = told.into_iter().map(|it| it.said.text);
    let told: Vec<_> = told.filter(|it| !is_of_that_log(it)).collect();
    let expected: Vec<_> = problems.iter().cloned().map(Some).collect();
    assert_eq!(told, expected, "{problems:?}");
    sqlx::query("delete from audit_log where id::text = any($1)")
        .bind(logged)
        .execute(&mut *admin)
        .await
        .unwrap();
    problems
}

/// Adds rows, or changes them, and the check has to find this and stop the company. Then `undo` and all is well.
async fn finds(it: &Setup, admin: &mut PgConnection, change: &str, undo: &str, expected: &[&str]) {
    let problems = found_after(it, admin, change).await;
    assert_eq!(problems, expected);
    let undo = format!(
        "delete from documents where id = '{EXTRA}';
         delete from document_lines where document_id = '{EXTRA}' or document_id is null;
         delete from document_payments where document_id = '{EXTRA}' or document_id is null;
         delete from document_withholdings where document_id = '{EXTRA}';
         delete from receipts where id = '{EXTRA}';
         delete from receipt_payments where receipt_id = '{EXTRA}';
         delete from audit_log where id = '{EXTRA}';
         delete from integrity_failures;
         {undo}"
    );
    admin.execute(AssertSqlSafe(undo)).await.unwrap();
    let left = it.checker.verify(it.company.id).await.unwrap();
    assert_eq!(left, Vec::<String>::new(), "after {expected:?}");
}

/// A copy of the first row of this table, with other values.
fn copy(table: &str, first: &str, with: &str) -> String {
    format!(
        "insert into {table} select (jsonb_populate_record(one, '{{{with}}}')).*
         from {table} one where {first} limit 1"
    )
}

/// A company with three invoices in the first series, the second one cancelled, and none in the second.
async fn invoices() -> (Setup, Document) {
    let mut it = setup().await;
    let first = it.issue().await;
    let second = it.issue().await.id;
    it.company.cancel(&it.issuer, second, "x").await.unwrap();
    it.issue().await;
    (it, first)
}

#[tokio::test]
async fn no_document_is_left_out_of_the_check() {
    let (it, _) = invoices().await;
    let theirs = Company::another(&it.server, 1).await.series[0];
    let empty = it.company.series[1];
    let mut admin = without_rules(&it).await;
    need_no_sheets(&it, &mut admin).await;
    let four = "the series FT A is at 3, but it has 4 documents";
    let one = "the series FT B is at 0, but it has 1 documents";
    let nowhere = "documents without a series: 1";
    let again = "FT A/1: the content isn't the one that was issued";
    for (with, expected) in [
        (r#""number": 0"#, four),
        (r#""number": -5"#, four),
        (r#""number": null"#, four),
        (r#""number": 1"#, again),
        (r#""number": 3"#, again),
        (
            r#""number": 4"#,
            "the series FT A is at 3, but its last document is 4",
        ),
        (&format!(r#""series_id": "{empty}", "number": 0"#), one),
        (&format!(r#""series_id": "{empty}", "number": null"#), one),
        (&format!(r#""series_id": "{NOWHERE}""#), nowhere),
        (&format!(r#""series_id": "{theirs}""#), nowhere),
        (r#""series_id": null"#, nowhere),
    ] {
        let with = format!(r#""id": "{EXTRA}", "sheet_hash": null, {with}"#);
        let add = copy("documents", "number = 1", &with);
        let mut all = vec![expected];
        if has_no_place(&with) {
            all.push("FT A/1: its sheet isn't the one that was issued");
        }
        finds(&it, &mut admin, &add, "", &all).await;
    }
}

#[tokio::test]
async fn no_line_is_left_out_of_the_check() {
    let (it, first) = invoices().await;
    let mut admin = without_rules(&it).await;
    let of_first = format!("document_id = '{}'", first.id);
    for (document, gone) in [(format!("\"{EXTRA}\""), EXTRA), ("null".into(), NOBODY)] {
        let with = format!(r#""document_id": {document}"#);
        let add = copy("document_lines", &of_first, &with);
        let expected = format!("the document {gone} is gone, but not its lines");
        finds(&it, &mut admin, &add, "", &[&expected]).await;
    }
    // One more, and none at all.
    let changed = "FT A/1: the content isn't the one that was issued";
    let more = copy("document_lines", &of_first, r#""line_number": 100"#);
    let undo = "delete from document_lines where line_number = 100";
    finds(&it, &mut admin, &more, undo, &[changed]).await;
    let none = format!(
        "create table aside as select * from document_lines where {of_first};
         delete from document_lines where {of_first}"
    );
    let undo = "insert into document_lines select * from aside";
    finds(&it, &mut admin, &none, undo, &[changed]).await;
}

/// The reason says what it is and where, for whoever has to look for it.
#[tokio::test]
async fn what_can_only_be_there_once_is_found_if_it_is_there_twice() {
    let (it, last) = receipts().await;
    let cancel = CancelReceiptRequest {
        company: it.company.id,
        session: &it.company.chefe,
        receipt: last,
        reason: "x",
        original_printed: false,
        original_recovered: false,
        confirmed: &[],
    };
    it.issuer.cancel_receipt(cancel).await.unwrap();
    let mut admin = without_rules(&it).await;
    let in_cancellations = "the cancellations: can't be read to the end (21000)";
    let in_receipts = "the series RG R: can't be read to the end (21000)";
    for (action, expected) in [
        (
            "issued a document",
            &["FT A/1: the log has twice that somebody issued a document"][..],
        ),
        (
            "cancelled a document",
            &[
                in_cancellations,
                "FT A/2: the log has twice that somebody cancelled a document",
            ],
        ),
        (
            "issued a receipt",
            &[
                "RG R/1: the log has twice that somebody issued a receipt",
                in_receipts,
            ],
        ),
        (
            "cancelled a receipt",
            &[
                "RG R/2: the log has twice that somebody cancelled a receipt",
                in_receipts,
            ],
        ),
    ] {
        let add = format!(
            "insert into audit_log (company_id, id, user_code, action, details)
                 select company_id, '{EXTRA}', user_code, action, details from audit_log
                 where action = '{action}' order by at limit 1"
        );
        finds(&it, &mut admin, &add, "", expected).await;
    }
    let twice = "it is there twice";
    for (table, first, expected) in [
        (
            "cancellations",
            "true",
            &["FT A/2: its cancellation is there twice"][..],
        ),
        (
            "receipt_cancellations",
            "true",
            &["RG R/2: its cancellation is there twice", in_receipts],
        ),
        (
            "receipts",
            "number = 1",
            &[&format!("RG R/1: {twice}"), in_receipts],
        ),
        (
            "documents",
            "number = 3",
            &["FT A/3: expected number 4", &format!("FT A/3: {twice}")],
        ),
        (
            "series",
            "code = 'B'",
            &[&format!("the series FT B: {twice}")],
        ),
    ] {
        // Nothing tells one from the other, except the place.
        let add = format!("insert into {table} select * from {table} where {first}");
        let undo = format!("delete from {table} where ctid = (select max(ctid) from {table})");
        finds(&it, &mut admin, &add, &undo, expected).await;
    }
}

/// The same, with two receipts for the first invoice.
async fn receipts() -> (Setup, Uuid) {
    let (mut it, invoice) = invoices().await;
    let series = it.company.add_series(&mut it.app, "RG", "R").await;
    let mut last = None;
    for amount in ["1", "2"] {
        let content = ReceiptContent {
            series_id: series,
            date: Some(invoice.date.clone()),
            lines: vec![ReceiptContentLine {
                document_id: invoice.id,
                received: amount.into(),
            }],
            payments: vec![ReceiptContentPayment {
                mechanism: "TB".into(),
                amount: Some(amount.into()),
                date: invoice.date.clone(),
            }],
            withholdings: Vec::new(),
            waives_withholding: false,
        };
        let request = ReceiptRequest {
            company: it.company.id,
            session: &it.company.ana,
            receipt: Uuid::now_v7(),
            content: &content,
            seen: None,
            confirmed: &[ReceiptWarning::ClockBehind],
        };
        let issued = it.issuer.issue_as_seen(request).await.unwrap();
        last = Some(issued.receipt.id);
    }
    (it, last.unwrap())
}

#[tokio::test]
async fn no_receipt_is_left_out_of_the_check() {
    let (it, _) = receipts().await;
    let mut admin = without_rules(&it).await;
    need_no_sheets(&it, &mut admin).await;
    let three = "the series RG R is at 2, but it has 3 receipts";
    let nowhere = "receipts that are gone, or without a series: 1";
    let again = "RG R/1: the receipt isn't the one that was issued";
    for (with, expected) in [
        // It's the one before the first, which wasn't signed with any.
        (
            r#""number": 0"#,
            "RG R/1: the signature doesn't match the document",
        ),
        (r#""number": -5"#, three),
        (r#""number": null"#, three),
        (r#""number": 1"#, again),
        (r#""number": 2"#, again),
        (
            r#""number": 3"#,
            "the series RG R is at 2, but its last receipt is 3",
        ),
        (&format!(r#""series_id": "{NOWHERE}""#), nowhere),
        (r#""series_id": null"#, nowhere),
    ] {
        let with = format!(r#""id": "{EXTRA}", "sheet_hash": null, {with}"#);
        let add = copy("receipts", "number = 1", &with);
        let mut all = vec![expected];
        if has_no_place(&with) {
            all.insert(0, "RG R/1: its sheet isn't the one that was issued");
        }
        finds(&it, &mut admin, &add, "", &all).await;
    }
    let with = format!(r#""receipt_id": "{EXTRA}""#);
    let add = copy("receipt_payments", "true", &with);
    finds(&it, &mut admin, &add, "", &[nowhere]).await;
    // Far from the first one.
    let far = "update receipts set number = 1001 where number = 2;
        update series set last_number = 1001 where kind = 'RG'";
    let undo = "update receipts set number = 2 where number = 1001;
        update series set last_number = 2 where kind = 'RG'";
    let expected = "the series RG R has receipts missing after 1";
    finds(&it, &mut admin, far, undo, &[expected]).await;
}

/// A document that is gone is still in the log, even if nothing else has it.
#[tokio::test]
async fn the_log_knows_about_what_is_gone() {
    let (mut it, _) = receipts().await;
    let only = it.issue_in(1).await;
    let mut owner = it.server.connect(OWNER).await;
    let new = NewSeries {
        kind: "FT",
        code: "2026",
        validation_code: None,
        cash_vat: false,
        recovers_year: None,
    };
    create_series(&mut owner, it.company.id, new).await.unwrap();
    let mut admin = without_rules(&it).await;
    keep(&mut admin).await;
    let last = "select id from kept_documents where document_number = 'FT A/3'";
    let last: Uuid = sqlx::query_scalar(last)
        .fetch_one(&mut admin)
        .await
        .unwrap();
    let gone = |id| {
        format!(
            "delete from documents where id = '{id}'; delete from document_lines where document_id = '{id}';
             delete from document_sheets where document_id = '{id}'"
        )
    };
    let was_issued = |id| format!("the document {id} was issued, and is gone. In all: 1");
    let b = "where kind = 'FT' and code = 'B'";
    let as_created = "the series FT 2026 isn't as it was created".to_string();
    let mut cases = vec![
        (
            format!(
                "{}; update series set last_number = 2, last_saved_at = (
                     select saved_at from documents where document_number = 'FT A/2'
                 ) where code = 'A'",
                gone(last)
            ),
            was_issued(last),
        ),
        (
            format!(
                "{}; update series set last_number = 0, last_saved_at = null {b}",
                gone(only.id)
            ),
            was_issued(only.id),
        ),
        (
            format!("{}; delete from series {b}", gone(only.id)),
            was_issued(only.id),
        ),
        (
            "update audit_log set details = '{}' where action = 'issued a document'".into(),
            "the document ? was issued, and is gone. In all: 4".into(),
        ),
        (
            "delete from series where code = '2026'".into(),
            as_created.clone(),
        ),
        (
            // Whoever put back a copy closed it, and nothing else goes there.
            "update series set closed_at = '2020-01-01' where code = 'B'".into(),
            "the document FT B/1 was issued after its series was closed".into(),
        ),
    ];
    for change in [
        "code = '2027'",
        "kind = 'ND'",
        "training = false",
        "cash_vat = true",
        "validation_code = 'FORMACAOFT9'",
        "certificate = 1",
    ] {
        let change = format!("update series set {change} where code = '2026'");
        cases.push((change, as_created.clone()));
    }
    for (change, expected) in cases {
        assert_eq!(
            found_after(&it, &mut admin, &change).await,
            [expected],
            "{change}"
        );
        restore(&mut admin).await;
    }
    // The log of an older series doesn't say that there was no certificate.
    let older =
        "update audit_log set details = details - 'certificate' where action = 'created a series'";
    let found = found_after(&it, &mut admin, older).await;
    assert_eq!(found, Vec::<String>::new());
    let change = "update series set certificate = 1 where code = '2026'";
    let found = found_after(&it, &mut admin, change).await;
    assert_eq!(found, [as_created]);
    restore(&mut admin).await;
    assert!(it.checker.verify(it.company.id).await.unwrap().is_empty());
}

/// They aren't in the signature, but they are in each document.
#[tokio::test]
async fn a_series_has_the_same_code_and_scheme_as_its_documents() {
    let (it, _) = receipts().await;
    let mut admin = without_rules(&it).await;
    keep(&mut admin).await;
    let documents = "3 documents of the series FT A don't have its code from the AT, its scheme for VAT, or what it \
        recovers";
    let receipts = "2 receipts of the series RG R don't have its code from the AT";
    for (series, change, expected) in [
        ("FT", "validation_code = 'FTA999999'", documents),
        ("FT", "validation_code = null", documents),
        ("FT", "cash_vat = true", documents),
        ("RG", "validation_code = 'RGR999999'", receipts),
        ("RG", "validation_code = null", receipts),
    ] {
        let change =
            format!("update series set {change} where kind = '{series}' and code in ('A', 'R')");
        assert_eq!(
            found_after(&it, &mut admin, &change).await,
            [expected],
            "{change}"
        );
        restore(&mut admin).await;
    }
}

/// It's one more reason to stop the company, and the rest is checked all the same.
#[tokio::test]
async fn what_cannot_be_read_does_not_hide_the_rest() {
    let (mut it, _) = receipts().await;
    it.issue_in(1).await;
    let mut admin = without_rules(&it).await;
    keep(&mut admin).await;
    let receipt = "RG R/2: the receipt isn't the one that was issued";
    let document = "FT B/1: the content isn't the one that was issued";
    let changed = "update receipts set customer_name = 'Outro' where number = 2;
        update documents set customer_name = 'Outro' where document_number = 'FT B/1'";
    let made_up = |with: &str| copy("series", "code = 'A'", with);
    let null = |series: &str, column: &str| {
        format!("update series set {column} = null where code = '{series}'")
    };
    for (change, expected) in [
        (
            made_up(
                r#""id": "00000000-0000-0000-0000-000000000001", "code": null, "last_number": 0"#,
            ),
            &[
                "the series FT ?: can't be read to the end (code)",
                document,
                receipt,
            ][..],
        ),
        (
            null("A", "kind"),
            &[
                "the series ? A: can't be read to the end (kind)",
                document,
                receipt,
            ],
        ),
        (
            null("A", "last_number"),
            &[
                "the series FT A: can't be read to the end (last_number)",
                document,
                receipt,
            ],
        ),
        (
            null("R", "last_number"),
            &[
                document,
                "the series RG R: can't be read to the end (last_number)",
            ],
        ),
        (
            null("R", "code"),
            &[document, "the series RG ?: can't be read to the end (code)"],
        ),
        (
            "update cancellations set saved_at = 'infinity'".into(),
            &[document, receipt],
        ),
        (
            "insert into audit_log (company_id, user_code, action, details)
                 select company_id, user_code, action, details from audit_log
                 where action = 'cancelled a document'"
                .into(),
            &[
                document,
                "the cancellations: can't be read to the end (21000)",
                receipt,
            ],
        ),
    ] {
        let problems = found_after(&it, &mut admin, &format!("{change}; {changed}")).await;
        for expected in expected {
            assert!(
                problems.iter().any(|it| it == expected),
                "{change}: {expected} in {problems:?}"
            );
        }
        let draft = it.company.draft_in(&mut it.app, 0).await;
        let issued = it.try_issue(draft).await;
        assert!(issued.is_err(), "{change}: {issued:?}");
        restore(&mut admin).await;
    }
}

/// Only what is in the tables stops a company. If the connection ends or the machine is full, the check is an
/// error, and whoever looks at the log knows that it has to run again.
#[tokio::test]
async fn an_error_of_the_machine_never_stops_a_company() {
    let (it, _) = invoices().await;
    let mut admin = it.server.connect(ADMIN).await;
    for (code, stops) in [
        ("21000", true),
        ("22P02", true),
        ("22003", true),
        ("54000", true),
        ("XX001", true),
        ("XX002", true),
        ("08006", false),
        ("40001", false),
        ("42501", false),
        ("42883", false),
        ("53200", false),
        ("54001", false),
        ("55P03", false),
        ("57014", false),
        ("58030", false),
        ("XX000", false),
    ] {
        let broken = format!(
            "create or replace function document_read(d documents) returns table (document jsonb) language plpgsql stable as $$
             begin raise exception 'Cliente' using errcode = '{code}'; end $$"
        );
        admin.execute(AssertSqlSafe(broken)).await.unwrap();
        let result = it.checker.verify(it.company.id).await;
        let saved = "with it as (delete from integrity_failures returning problem)
            select coalesce(array_agg(problem), '{}') from it";
        let set = "set session_replication_role = replica";
        admin.execute(set).await.unwrap();
        let saved: Vec<String> = sqlx::query_scalar(saved)
            .fetch_one(&mut admin)
            .await
            .unwrap();
        if stops {
            let expected = format!("the series FT A: can't be read to the end ({code})");
            assert_eq!(result.unwrap(), saved);
            assert_eq!(saved, [expected]);
        } else {
            assert!(result.is_err(), "{code}: {result:?}");
            assert_eq!(saved, Vec::<String>::new(), "{code}");
        }
    }
}

/// They are in the tables as everything else.
#[tokio::test]
async fn a_registered_key_that_cannot_be_read_hides_nothing() {
    let (mut it, _) = invoices().await;
    // The next one in the series would show it too.
    let only = it.issue_in(1).await;
    let mut unknown = Document {
        key_version: 9,
        signature: "A".repeat(172),
        ..only
    };
    it.replace(&mut unknown).await;
    let mut admin = it.server.connect(ADMIN).await;
    let empty = "set session_replication_role = replica;
        alter table signing_keys drop constraint signing_keys_pkey, drop constraint signing_keys_version_check,
            alter column version drop not null;
        insert into signing_keys (version, public_key) values (null, 'x'), (-1, 'x')";
    let nothing = "FT B/1: its key never signed anything";
    assert_eq!(found_after(&it, &mut admin, empty).await, [nothing]);
    assert!(it.checker.wrong_keys().await.unwrap().is_empty());
    let damaged = "delete from integrity_failures;
        alter table signing_keys rename to kept;
        create function broken() returns integer language plpgsql as $$
            begin raise exception 'broken' using errcode = 'data_corrupted'; end $$;
        create view signing_keys as select broken() as version;
        grant select on signing_keys to open_fatura_checks";
    admin.execute(damaged).await.unwrap();
    let result = it.checker.verify(it.company.id).await;
    assert!(
        matches!(result, Err(IssueError::UnknownKey(9))),
        "{result:?}"
    );
    let expected = "the registered keys: can't be read to the end (XX001)";
    let stopped = "select problem from integrity_failures";
    let stopped: Vec<String> = sqlx::query_scalar(stopped)
        .fetch_all(&mut admin)
        .await
        .unwrap();
    assert_eq!(stopped, [expected]);
}

/// Each company has a database of its own.
#[tokio::test]
async fn nothing_in_the_database_is_of_another_company() {
    let (mut it, _) = receipts().await;
    let mut admin = without_rules(&it).await;
    // Whoever adds one of these has to add it to the function too.
    let tables = "select array_agg(distinct c.relname::text order by c.relname::text)
        from pg_trigger t join pg_class c on c.oid = t.tgrelid
            join pg_attribute a on a.attrelid = c.oid and a.attname = 'company_id'
        where t.tgname in ('never_changes', 'never_goes_away')
            and c.relname not in ('memberships', 'deleted_drafts')";
    let tables: Vec<String> = sqlx::query_scalar(tables)
        .fetch_one(&mut admin)
        .await
        .unwrap();
    assert_eq!(tables, TABLES);
    keep(&mut admin).await;
    for table in TABLES {
        let change = format!("insert into {table} (company_id) values ('{NOWHERE}'), (null)");
        let expected = format!("{table}: 2 rows aren't of this company");
        assert_eq!(found_after(&it, &mut admin, &change).await, [expected]);
        restore(&mut admin).await;
    }
    // Without the company, there is nothing to stop, but nobody issues either.
    let draft = it.company.draft_in(&mut it.app, 0).await;
    admin
        .execute("create table kept as select * from companies; delete from companies")
        .await
        .unwrap();
    let checked = it.checker.verify_all().await;
    assert!(matches!(checked, Err(CheckError::NoCompany)), "{checked:?}");
    let issued = it.try_issue(draft).await;
    assert!(issued.is_err(), "{issued:?}");
    // The same if it has no identifier.
    let empty = "alter table companies drop constraint companies_pkey cascade, alter column id drop not null;
        insert into companies select (jsonb_populate_record(one, '{\"id\": null}')).* from kept one";
    admin.execute(empty).await.unwrap();
    let checked = it.checker.verify_all().await;
    assert!(matches!(checked, Err(CheckError::NoCompany)), "{checked:?}");
    // With another identifier, it isn't the company that issued.
    let other = format!(
        "delete from companies; update kept set id = '{NOWHERE}'; insert into companies select * from kept"
    );
    admin.execute(AssertSqlSafe(other)).await.unwrap();
    let checked = it.checker.verify_all().await.unwrap();
    assert_eq!(checked.len(), 1);
    let problems = checked[0].result.as_ref().unwrap();
    assert!(
        problems.contains(&"documents: 3 rows aren't of this company".into()),
        "{problems:?}"
    );
}

/// Also the ones that nobody prints, and what was left of a document that is gone, which has the customer.
#[tokio::test]
async fn finds_a_sheet_that_is_not_the_one_of_its_document() {
    let (it, _) = receipts().await;
    let mut admin = without_rules(&it).await;
    keep(&mut admin).await;
    let (invoice, receipt) = ("FT A/3", "RG R/2");
    let gone = format!("the document {EXTRA}");
    let of_invoice = "document_id = (select id from documents where number = 3)";
    let of_receipt = "receipt_id = (select id from receipts where number = 2)";
    for (table, of, name) in [
        ("document_sheets", of_invoice, invoice),
        ("receipt_sheets", of_receipt, receipt),
    ] {
        let column = of.split(' ').next().unwrap();
        for (change, name) in [
            (
                format!("update {table} set sheet = sheet || ' ' where {of}"),
                name,
            ),
            (format!("update {table} set sheet = null where {of}"), name),
            (format!("delete from {table} where {of}"), name),
            (
                copy(table, "true", &format!(r#""{column}": "{EXTRA}""#)),
                &*gone,
            ),
        ] {
            let expected = format!("{name}: its sheet isn't the one that was issued");
            let found = found_after(&it, &mut admin, &change).await;
            assert_eq!(found, [expected], "{change}");
            restore(&mut admin).await;
        }
    }
    assert!(it.checker.verify(it.company.id).await.unwrap().is_empty());
}

/// Whoever can write in the tables can also work out the hashes again, but the signature covers the number, the date and the
/// total. And a document can't look like one from before the sheets, unless it is.
#[tokio::test]
async fn a_sheet_says_what_its_document_says() {
    let (it, _) = receipts().await;
    let mut admin = without_rules(&it).await;
    keep(&mut admin).await;
    for (one, series, name) in [("document", "FT", "FT A/3"), ("receipt", "RG", "RG R/2")] {
        let id = format!("(select id from {one}s where document_number = '{name}')");
        let another = format!("{name}: its sheet isn't the one that was issued");
        let total = format!(
            "update {one}_sheets set sheet = replace(sheet, '[\"Total\",\"', '[\"Total\",\"9') where {one}_id = {id};
             update {one}s set sheet_hash = sheet_hash_of((select sheet from {one}_sheets where {one}_id = {id}))
                 where id = {id}"
        );
        let gone = format!(
            "delete from {one}_sheets where {one}_id = {id};
             update {one}s set sheet_hash = null where id = {id}"
        );
        // The last number that had none.
        let before = |last: u8| {
            format!(
                "{gone}; insert into series_before_sheets
                     select company_id, id, {last} from series where kind = '{series}' and code in ('A', 'R')"
            )
        };
        for (change, is_found) in [
            (total, true),
            (gone.clone(), true),
            (before(1), true),
            (before(3), false),
        ] {
            admin
                .execute(sqlx::raw_sql(AssertSqlSafe(change.clone())))
                .await
                .unwrap();
            it.hash_again(&mut admin, one, name).await;
            let found = found_after(&it, &mut admin, "select").await;
            let expected: &[&str] = if is_found { &[&another] } else { &[] };
            assert_eq!(found, expected, "{change}");
            restore(&mut admin).await;
        }
    }
}

/// The tables are there before the company, and that is no reason to complain.
#[tokio::test]
async fn an_empty_database_has_nothing_to_check() {
    let server = Server::new().await;
    let signing = Signing::start(&server);
    let checker = common::checker(&server, signing.key()).await;
    assert!(checker.verify_all().await.unwrap().is_empty());
}

/// Whoever reaches the tables can also leave how an invoice-receipt was paid without the document.
#[tokio::test]
async fn finds_payments_without_a_document() {
    let mut it = setup().await;
    let series = it.company.add_series(&mut it.app, "FR", "R").await;
    let draft = it.company.draft(&mut it.app).await;
    let paid = format!(
        "update drafts set series_id = '{series}', date = '2026-12-01';
         update draft_lines set tax_point_date = null;
         insert into draft_payments select company_id, id, 1, 'NU', 100 from drafts;
         insert into draft_withholdings select company_id, id, 1, 'IRS', 'Lei', 29.17 from drafts"
    );
    it.company.run(&mut it.app, &paid).await.unwrap();
    it.try_issue(draft).await.unwrap();
    let mut admin = without_rules(&it).await;
    for (table, id) in [
        ("document_payments", Some(EXTRA)),
        ("document_withholdings", Some(EXTRA)),
        ("document_payments", None),
    ] {
        let with = match id {
            Some(id) => format!(r#""document_id": "{id}""#),
            None => r#""document_id": null"#.to_string(),
        };
        let id = id.unwrap_or(NOBODY);
        let expected = format!("the document {id} is gone, but not how it was paid");
        let add = copy(table, "true", &with);
        finds(&it, &mut admin, &add, "", &[&expected]).await;
    }
}

/// The pages themselves, in the disk, and every table that the account of the checks reads, also the next ones that someone
/// adds. Whatever is lost, it never looks complete.
#[tokio::test]
async fn a_lost_page_of_any_table_is_told() {
    let (mut it, _) = receipts().await;
    let stopped = "insert into integrity_failures (company_id, problem)
            select id, 'FT A/1: the content isn''t the one that was issued' from companies;
        insert into audit_log (company_id, action, details)
            select company_id, 'created a series', jsonb_build_object('series_id', id, 'kind', kind, 'code', code)
            from series";
    let mut admin = it.server.connect(ADMIN).await;
    admin.execute(stopped).await.unwrap();
    let describe = async |it: &Setup| it.checker.describe(it.company.id, "599999993", 40).await;
    let whole = describe(&it).await.unwrap().unwrap();
    assert!(whole.check.is_whole && whole.unread.is_empty(), "{whole:?}");
    let tables: Vec<(String, String)> = {
        let tables = "select c.relname::text, pg_relation_filepath(c.oid) from pg_class c
            where c.relnamespace = 'public'::regnamespace and c.relkind = 'r' and exists (
                select from pg_attribute a where a.attrelid = c.oid and a.attnum > 0 and not a.attisdropped
                    and has_column_privilege('open_fatura_checks', c.oid, a.attnum, 'select')
            ) order by 1";
        sqlx::query_as(tables).fetch_all(&mut admin).await.unwrap()
    };
    // Each table was read, or the file says that it wasn't.
    let every = "select relname::text from pg_class
        where relnamespace = 'public'::regnamespace and relkind = 'r' order by 1";
    let mut others: Vec<String> = sqlx::query_scalar(every)
        .fetch_all(&mut admin)
        .await
        .unwrap();
    others.retain(|it| !tables.iter().any(|(table, _)| table == it));
    assert!(others.contains(&"customers".to_string()), "{others:?}");
    let not_seen = Vec::from_iter(whole.not_seen);
    assert_eq!(not_seen, others);
    for known in [
        "document_lines",
        "document_sheets",
        "receipt_lines",
        "receipts",
    ] {
        assert!(tables.iter().any(|it| it.0 == known), "{known}");
    }
    for (table, file) in tables {
        it.checker.close().await;
        it.server.stop();
        let file = it.server.folder().join("data").join(file);
        let before = std::fs::read(&file).unwrap();
        // One that is empty also gets a page.
        let lost = vec![7; before.len().max(8192)];
        std::fs::write(&file, lost).unwrap();
        it.server.restart();
        it.checker = Arc::new(checker(&it.server, it.signing.key()).await);
        let described = describe(&it).await;
        match described {
            // Then nobody can know if it's stopped, and nothing is written.
            Err(_) => assert_eq!(table, "integrity_failures"),
            Ok(described) => {
                let described = described.unwrap();
                assert!(
                    described.unread.contains(&table),
                    "{table}: {:?}",
                    described.unread
                );
                assert!(!described.check.is_whole, "{table}");
                // Without the log, nobody knows the name of a series, so it isn't told.
                let mut problems = described.check.problems.iter();
                assert!(
                    problems.all(|it| it.said.text.is_some() || table == "audit_log"),
                    "{table}: {:?}",
                    described.check
                );
            }
        }
        it.checker.close().await;
        it.server.stop();
        std::fs::write(&file, before).unwrap();
        it.server.restart();
        it.checker = Arc::new(checker(&it.server, it.signing.key()).await);
    }
    assert_eq!(describe(&it).await.unwrap().unwrap().check, whole.check);
}
