// SPDX-License-Identifier: AGPL-3.0-or-later
//! Whole documents are read one at a time, so the memory is the one of the longest, and not of all together.
//!
//! Here, Postgres makes the first one and fails in the second. Whoever looks at the first one before asking
//! for the next notices what is wrong with it. Whoever reads them all before that only gets the error.
#![allow(clippy::unwrap_used)]

mod common;

use common::{ADMIN, IssueAsSeen, Setup, checker, issuer, setup};
use open_fatura_servidor::{
    Document, ExportRequest, IssueError, Period, Receipt, ReceiptContent, ReceiptContentLine,
    ReceiptContentPayment, ReceiptError, ReceiptRequest, ReceiptWarning, ReceiptWithholding,
};
use open_fatura_servidor_protocol::signing::SignRequest;
use sha2::{Digest, Sha256};
use sqlx::{AssertSqlSafe, Error, Executor};
use uuid::Uuid;

/// What Postgres says when it's asked for the second one.
const SECOND: &str = "only one at a time";
/// What the application can't even read as a document.
const NOTHING: &str = "'\"nothing\"'";

/// From here on, `function` only works once in each transaction, and gives `first`. That's only for the
/// queries that have this text. The connections that are already open may not notice.
async fn only_one(it: &Setup, function: &str, argument: &str, first: &str, query: &str) {
    let mut admin = it.server.connect(ADMIN).await;
    // The one that gives a row and not a value. In a query, it looks the same.
    let returns = match function {
        "document_read" => "table (document jsonb)",
        _ => "jsonb",
    };
    let gives = |what: &str| match function {
        "document_read" => format!("document := {what}; return next; return"),
        _ => format!("return {what}"),
    };
    let (whole, first) = (gives("whole(it)"), gives(first));
    let change = format!(
        "alter function {function}({argument}) rename to whole_one;
         create function whole(it {argument}) returns jsonb language sql stable
             return (select t.* from whole_one(it) t);
         create function {function}(it {argument}) returns {returns} language plpgsql stable as $$
         begin
             if strpos(current_query(), '{query}') = 0 then
                 {whole};
             end if;
             if current_setting('test.made', true) = 'yes' then
                 raise exception '{SECOND}';
             end if;
             perform set_config('test.made', 'yes', true);
             {first};
         end $$;
         -- Without the indexes, it has to put the rows in order by itself, as it may do in a large company.
         alter database open_fatura set enable_indexscan = off;
         alter database open_fatura set enable_bitmapscan = off"
    );
    admin.execute(AssertSqlSafe(change)).await.unwrap();
}

/// Any other error could come before the first one, and then nothing would be known about it.
fn assert_second(error: &Error) {
    let said = error.as_database_error().map(|error| error.message());
    assert_eq!(said, Some(SECOND), "{error:?}");
}

fn is_nothing(error: &IssueError) -> bool {
    matches!(error, IssueError::Database(Error::ColumnDecode { .. }))
}

/// What stopped the company, in a check that then fails with the second one.
async fn found_before_the_error(it: &mut Setup) -> String {
    let checker = checker(&it.server, it.signing.key()).await;
    match checker.verify(it.company.id).await {
        Err(IssueError::Database(error)) => assert_second(&error),
        other => panic!("{other:?}"),
    }
    let found = "select coalesce(min(problem), 'nothing') from integrity_failures";
    it.company.get(&mut it.app, found).await
}

#[tokio::test]
async fn the_check_looks_at_each_document_before_the_next() {
    let mut it = setup().await;
    it.issue().await;
    it.issue().await;
    let changed = "whole(it) || '{\"customer_name\": \"Outro\"}'";
    only_one(&it, "document_read", "documents", changed, "order by").await;
    let expected = "FT A/1: the content isn't the one that was issued";
    assert_eq!(found_before_the_error(&mut it).await, expected);
}

/// Starting the queries of a document again for each one took most of the time of a check and of a file. In the plan of the
/// whole query, they are its own, and not of a function that nobody sees inside.
#[tokio::test]
async fn the_queries_of_a_document_are_planned_once_for_many() {
    let mut it = setup().await;
    let explain = |read: &str| format!("explain (format json) select {read} from documents d");
    let mut plans = Vec::new();
    for read in [
        "(select document from document_read(d))",
        "document_json(d)",
    ] {
        let plan: serde_json::Value = it.company.get(&mut it.app, &explain(read)).await;
        plans.push(plan.to_string());
    }
    for table in [
        "document_lines",
        "document_payments",
        "document_withholdings",
    ] {
        let is_there: Vec<_> = plans.iter().map(|it| it.contains(table)).collect();
        assert_eq!(is_there, [true, false], "{table}: {plans:?}");
    }
}

/// The first document proves which key is the right one, even if the next one can't be read.
#[tokio::test]
async fn the_start_looks_at_each_document_before_the_next() {
    let mut it = setup().await;
    let mut first = it.issue().await;
    it.issue_in(1).await;
    only_one(
        &it,
        "document_json",
        "documents",
        "whole(it)",
        "documents p",
    )
    .await;
    let checker = checker(&it.server, it.signing.key()).await;
    assert_second(&checker.producers().await.unwrap_err());
    first.signature = "A".repeat(172);
    it.replace(&mut first).await;
    // Without that proof, it could also be the key.
    let problems = checker.verify(it.company.id).await.unwrap();
    assert_eq!(
        problems,
        ["FT A/1: the signature doesn't match the document"]
    );
}

#[tokio::test]
async fn the_file_has_each_document_before_the_next() {
    let mut it = setup().await;
    let year = it.issue().await.date[..4].parse().unwrap();
    it.issue().await;
    only_one(
        &it,
        "document_read",
        "documents",
        NOTHING,
        "as cancellation",
    )
    .await;
    let issuer = issuer(&it.server, it.signing.key(), it.signing.program()).await;
    let request = ExportRequest {
        company: it.company.id,
        session: &it.company.chefe,
        period: Period::Year(year),
        path: &it.server.folder().join("saft.xml"),
    };
    let error = issuer.export_saft(request).await.unwrap_err();
    assert!(is_nothing(&error), "{error:?}");
}

#[tokio::test]
async fn a_note_looks_at_each_document_before_the_next() {
    let mut it = setup().await;
    let notes = it.company.add_series(&mut it.app, "NC", "N").await;
    let invoice = it.issue().await.id;
    let line = [(1, "0.50", "10.01")];
    let note = it.company.note(&mut it.app, notes, invoice, &line).await;
    it.try_issue(note).await.unwrap();
    let next = it.company.note(&mut it.app, notes, invoice, &line).await;
    only_one(&it, "issued_json", "uuid", NOTHING, "as related").await;
    let issuer = issuer(&it.server, it.signing.key(), it.signing.program()).await;
    let result = issuer.draft(it.company.id, &it.company.ana, next).await;
    let error = result.unwrap_err();
    assert!(is_nothing(&error), "{error:?}");
}

/// A receipt for part of an invoice.
fn part(series: Uuid, invoice: &Document, amount: &str) -> ReceiptContent {
    ReceiptContent {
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
    }
}

fn request<'a>(it: &'a Setup, content: &'a ReceiptContent) -> ReceiptRequest<'a> {
    ReceiptRequest {
        company: it.company.id,
        session: &it.company.ana,
        receipt: Uuid::now_v7(),
        content,
        seen: None,
        confirmed: &[ReceiptWarning::ClockBehind],
    }
}

/// The hash of a document has each of its numbers as text. Whoever adds a column with one, and doesn't say it in what reads
/// them, gets a number in its place: the hash of what is there changes, and no document can be checked any more. Nothing
/// else says so until then, so this looks at every column that there is.
#[tokio::test]
async fn every_number_is_read_as_text() {
    let mut it = setup().await;
    let paid = it.company.add_series(&mut it.app, "FR", "P").await;
    let draft = it.company.draft(&mut it.app).await;
    let all_of_it = format!(
        "update drafts set series_id = '{paid}', date = '2026-12-01';
         update draft_lines set tax_point_date = null;
         insert into draft_payments select company_id, id, 1, 'NU', 100 from drafts;
         insert into draft_withholdings select company_id, id, 1, 'IRS', 'Lei', 29.17 from drafts"
    );
    it.company.run(&mut it.app, &all_of_it).await.unwrap();
    let sale = it.try_issue(draft).await.unwrap();
    let series = it.company.add_series(&mut it.app, "RG", "R").await;
    let invoice = it.issue().await;
    let mut content = part(series, &invoice, "8");
    content.withholdings.push(ReceiptWithholding {
        document_id: invoice.id,
        kind: "IRS".into(),
        description: "Lei".into(),
        amount: "2".into(),
    });
    let receipt = it.issuer.issue_as_seen(request(&it, &content)).await;
    let receipt = receipt.unwrap().receipt;

    let documents = [
        ("documents", None),
        ("document_lines", Some("lines")),
        ("document_payments", Some("payments")),
        ("document_withholdings", Some("withholdings")),
    ];
    let receipts = [
        ("receipts", None),
        ("receipt_lines", Some("lines")),
        ("receipt_payments", Some("payments")),
        ("receipt_withholdings", Some("withholdings")),
    ];
    // Everything else that has something of a document or of a receipt, and why its numbers don't matter here. A new
    // table fails until someone says which of the two it is.
    let not_in_the_hash = [
        ("audit_log", "what happened, and not what the document says"),
        ("drafts", "goes away when the document is issued"),
        ("draft_lines", "goes away when the document is issued"),
        ("cancellations", "has a hash of its own"),
        ("receipt_cancellations", "has a hash of its own"),
        ("document_sheets", "is text, and the document has its hash"),
        ("receipt_sheets", "is text, and the receipt has its hash"),
        (
            "sent_emails",
            "happens after it was issued, which stays as it was",
        ),
        (
            "settled_emails",
            "is about an email, and the document stays as it was",
        ),
    ];
    let mut admin = it.server.connect(ADMIN).await;
    // Also what only has something of one of their lines.
    let tables = documents.iter().chain(&receipts).map(|it| it.0);
    let tables = tables.collect::<Vec<_>>().join(",");
    let linked = format!(
        "select coalesce(array_agg(distinct it::text), '{{}}') from (
             select conrelid::regclass as it from pg_constraint
             where contype = 'f' and confrelid = any('{{{tables}}}'::regclass[])
             union all select attrelid::regclass from pg_attribute join pg_class c on c.oid = attrelid
             where c.relkind in ('r', 'p') and c.relnamespace = 'public'::regnamespace
                 and attname in ('document_id', 'receipt_id')
         ) as all_of_them"
    );
    let linked: Vec<String> = it.company.get(&mut admin, &linked).await;
    let known = documents.iter().chain(&receipts).map(|it| it.0);
    let known: Vec<_> = known.chain(not_in_the_hash.map(|it| it.0)).collect();
    let unknown: Vec<_> = linked
        .iter()
        .filter(|it| !known.contains(&&***it))
        .collect();
    assert!(unknown.is_empty(), "is it in the hash? {unknown:?}");
    let one = "(select document from document_read(one)) from documents one";
    let without_rules = "set session_replication_role = replica";
    admin.execute(without_rules).await.unwrap();
    for (tables, read, id) in [
        (documents, one, sale.id),
        (receipts, "receipt_json(one) from receipts one", receipt.id),
    ] {
        let mut numbers = Vec::new();
        for (table, place) in tables {
            let columns = format!(
                "select coalesce(array_agg(attname::text), '{{}}') from pg_attribute
                 where attrelid = '{table}'::regclass and atttypid = 'numeric'::regtype and not attisdropped"
            );
            let columns: Vec<String> = it.company.get(&mut admin, &columns).await;
            assert!(!columns.is_empty(), "{table}");
            // These can't be written as text by one column, or have no exact value.
            let others = format!(
                "select coalesce(string_agg(attname, ', '), '') from pg_attribute
                 where attrelid = '{table}'::regclass and attnum > 0 and not attisdropped
                     and atttypid in ('numeric[]'::regtype, 'real'::regtype, 'double precision'::regtype,
                         'real[]'::regtype, 'double precision[]'::regtype, 'money'::regtype)"
            );
            let others: String = it.company.get(&mut admin, &others).await;
            assert_eq!(
                others, "",
                "{table}: keep each number in a column of its own"
            );
            // Any value will do, also where only a note or another kind of document has one.
            let filled = columns.iter().map(|it| format!("{it} = 1234.50"));
            let fill = format!(
                "do $$ declare rule text; begin
                    for rule in select conname from pg_constraint
                        where conrelid = '{table}'::regclass and contype = 'c'
                    loop
                        execute format('alter table {table} drop constraint %I', rule);
                    end loop;
                end $$;
                update {table} set {}",
                filled.collect::<Vec<_>>().join(", ")
            );
            admin
                .execute(sqlx::raw_sql(AssertSqlSafe(fill)))
                .await
                .unwrap();
            numbers.extend(columns.into_iter().map(|column| (table, place, column)));
        }
        let read = format!("select {read} where one.id = '{id}'");
        let read: serde_json::Value = it.company.get(&mut admin, &read).await;
        for (table, place, column) in numbers {
            let row = place.map_or(&read, |place| &read[place][0]);
            assert_eq!(row[&column], "1234.50", "{table}.{column} isn't text");
        }
    }
}

/// A company with an invoice, a series of receipts and two receipts for that invoice.
async fn receipts() -> (Setup, Uuid, Document) {
    let mut it = setup().await;
    let series = it.company.add_series(&mut it.app, "RG", "R").await;
    let invoice = it.issue().await;
    for amount in ["1", "2"] {
        let content = part(series, &invoice, amount);
        let request = request(&it, &content);
        it.issuer.issue_as_seen(request).await.unwrap();
    }
    (it, series, invoice)
}

#[tokio::test]
async fn a_receipt_looks_at_each_receipt_of_the_invoice_before_the_next() {
    let (it, series, invoice) = receipts().await;
    only_one(&it, "issued_receipt_json", "uuid", NOTHING, "as related").await;
    let issuer = issuer(&it.server, it.signing.key(), it.signing.program()).await;
    let content = part(series, &invoice, "3");
    let result = issuer.issue_as_seen(request(&it, &content)).await;
    assert!(
        matches!(&result, Err(ReceiptError::Other(error)) if is_nothing(error)),
        "{result:?}"
    );
}

/// It has to be one that can be read: the driver refuses one that can't as soon as it arrives.
#[tokio::test]
async fn the_file_has_each_receipt_before_the_next() {
    let (it, _, invoice) = receipts().await;
    only_one(&it, "receipt_json", "receipts", NOTHING, "as cancellation").await;
    let issuer = issuer(&it.server, it.signing.key(), it.signing.program()).await;
    let request = ExportRequest {
        company: it.company.id,
        session: &it.company.chefe,
        period: Period::Year(invoice.date[..4].parse().unwrap()),
        path: &it.server.folder().join("saft.xml"),
    };
    let error = issuer.export_saft(request).await.unwrap_err();
    assert!(is_nothing(&error), "{error:?}");
}

#[tokio::test]
async fn the_check_looks_at_each_receipt_before_the_next() {
    let (mut it, ..) = receipts().await;
    let changed = "jsonb_set(whole(it), '{receipt,customer_name}', '\"Outro\"')";
    only_one(
        &it,
        "issued_receipt_json",
        "uuid",
        changed,
        "order by r.number",
    )
    .await;
    let expected = "RG R/1: the receipt isn't the one that was issued";
    assert_eq!(found_before_the_error(&mut it).await, expected);
}

/// Saves a receipt as a copy of another one, with its own hash, also in the log.
fn copy_of(original: Uuid, copy: &mut Receipt) -> String {
    copy.content_hash = String::new();
    let hash = Sha256::digest(serde_json::to_vec(copy).unwrap());
    copy.content_hash = hash.iter().map(|byte| format!("{byte:02x}")).collect();
    let Receipt {
        id,
        number,
        document_number,
        atcud,
        signature,
        content_hash,
        ..
    } = copy;
    format!(
        "insert into receipts select (jsonb_populate_record(r, jsonb_build_object(
                 'id', '{id}', 'number', {number}, 'document_number', '{document_number}',
                 'atcud', '{atcud}', 'signature', '{signature}', 'sheet_hash', null,
                 'content_hash', '\\x{content_hash}'
             ))).* from receipts r where id = '{original}';
         insert into receipt_lines select (jsonb_populate_record(l, jsonb_build_object(
                 'receipt_id', '{id}'
             ))).* from receipt_lines l where receipt_id = '{original}';
         insert into receipt_payments select (jsonb_populate_record(p, jsonb_build_object(
                 'receipt_id', '{id}'
             ))).* from receipt_payments p where receipt_id = '{original}';
         insert into audit_log (company_id, at, user_code, action, details)
             select company_id, at, user_code, action, details || jsonb_build_object(
                 'document_id', '{id}', 'content_hash', '{content_hash}'
             ) from audit_log where document_id = '{original}' and action = 'issued a receipt';"
    )
}

/// At the start, in the middle and at the end of what a query reads, which is a thousand numbers. Both have
/// the right hash, so only the order of the numbers shows it.
#[tokio::test]
async fn a_receipt_with_the_number_of_another_is_noticed() {
    let mut it = setup().await;
    let series = it.company.add_series(&mut it.app, "RG", "R").await;
    let invoice = it.issue().await;
    let content = part(series, &invoice, "0.01");
    let first = it.issuer.issue_as_seen(request(&it, &content)).await;
    let first = first.unwrap().receipt;
    // Each one is signed with the one before it.
    let signer = it.signing.signer();
    let mut signatures = vec![first.signature.clone()];
    for number in 2..=1002 {
        let request = SignRequest {
            date: first.date.clone(),
            system_entry_date: first.system_entry_date.clone(),
            number: format!("RG R/{number}"),
            gross: first.total.clone(),
            previous_signature: signatures.last().cloned(),
        };
        signatures.push(signer.sign(&request).unwrap());
    }
    let with = |number: u64| Receipt {
        id: Uuid::now_v7(),
        number,
        document_number: format!("RG R/{number}"),
        atcud: first.atcud.replace("-1", &format!("-{number}")),
        signature: signatures[usize::try_from(number).unwrap() - 1].clone(),
        // The check of the sheets isn't what this is about.
        sheet_hash: None,
        ..first.clone()
    };
    let mut others = String::from("set session_replication_role = replica;");
    for number in 2..=1002 {
        others += &copy_of(first.id, &mut with(number));
    }
    others += "update series set last_number = 1002 where kind = 'RG';
        insert into series_before_sheets select company_id, id, last_number from series where kind = 'RG';
        alter table receipts drop constraint receipts_company_id_series_id_number_key";
    let mut admin = it.server.connect(ADMIN).await;
    admin.execute(AssertSqlSafe(others)).await.unwrap();
    let checker = &it.checker;
    let company = it.company.id;
    assert!(checker.verify(company).await.unwrap().is_empty());
    for number in [1, 500, 1000, 1001, 1002] {
        let mut copy = with(number);
        let add = copy_of(first.id, &mut copy);
        admin.execute(AssertSqlSafe(add)).await.unwrap();
        let next = number + 1;
        let twice = format!("RG R/{next} should be there, but it's RG R/{number}");
        assert_eq!(checker.verify(company).await.unwrap(), [twice]);
        let id = copy.id;
        let take_away = format!(
            "delete from receipt_lines where receipt_id = '{id}';
             delete from receipt_payments where receipt_id = '{id}';
             delete from receipts where id = '{id}';
             delete from audit_log where document_id = '{id}'"
        );
        admin.execute(AssertSqlSafe(take_away)).await.unwrap();
    }
    assert!(checker.verify(company).await.unwrap().is_empty());

    let reopen = "delete from integrity_failures";
    admin.execute(reopen).await.unwrap();
    // The file has them all too, although a query only reads a thousand numbers.
    let request = ExportRequest {
        company,
        session: &it.company.chefe,
        period: Period::Year(invoice.date[..4].parse().unwrap()),
        path: &it.server.folder().join("saft.xml"),
    };
    let export = it.issuer.export_saft(request).await.unwrap();
    assert_eq!((export.documents, export.receipts), (1, 1002));
}
