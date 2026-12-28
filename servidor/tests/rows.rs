// SPDX-License-Identifier: AGPL-3.0-or-later
//! Whole documents are read one at a time, so the memory is the one of the longest, and not of all together.
//!
//! Here, Postgres makes the first one and fails in the second. Whoever looks at the first one before asking
//! for the next notices what is wrong with it. Whoever reads them all before that only gets the error.
#![allow(clippy::unwrap_used)]

mod common;

use common::{ADMIN, Setup, checker, issuer, setup};
use open_fatura_servidor::{
    Document, ExportRequest, IssueError, Period, ReceiptContent, ReceiptContentLine, ReceiptError,
    ReceiptPayment, ReceiptRequest, ReceiptWarning,
};
use sqlx::{AssertSqlSafe, Error, Executor};
use uuid::Uuid;

/// What the application can't even read as a document.
const NOTHING: &str = "'\"nothing\"'";

/// From here on, `function` only works once in each transaction, and gives `first`. That's only for the
/// queries that have this text. The connections that are already open may not notice.
async fn only_one(it: &Setup, function: &str, argument: &str, first: &str, query: &str) {
    let mut admin = it.server.connect(ADMIN).await;
    let change = format!(
        "alter function {function}({argument}) rename to whole;
         create function {function}(it {argument}) returns jsonb language plpgsql stable as $$
         begin
             if strpos(current_query(), '{query}') = 0 then
                 return whole(it);
             end if;
             if current_setting('test.made', true) = 'yes' then
                 raise exception 'only one at a time';
             end if;
             perform set_config('test.made', 'yes', true);
             return {first};
         end $$;
         -- Without the indexes, it has to put the rows in order by itself, as it may do in a large company.
         alter database open_fatura set enable_indexscan = off;
         alter database open_fatura set enable_bitmapscan = off"
    );
    admin.execute(AssertSqlSafe(change)).await.unwrap();
}

fn is_nothing(error: &IssueError) -> bool {
    matches!(error, IssueError::Database(Error::ColumnDecode { .. }))
}

#[tokio::test]
async fn the_check_looks_at_each_document_before_the_next() {
    let mut it = setup().await;
    it.issue().await;
    it.issue().await;
    let changed = "whole(it) || '{\"customer_name\": \"Outro\"}'";
    only_one(&it, "document_json", "documents", changed, "order by").await;
    let checker = checker(&it.server, it.signing.key()).await;
    let result = checker.verify(it.company.id).await;
    assert!(
        matches!(result, Err(IssueError::Database(Error::Database(_)))),
        "{result:?}"
    );
    let found = "select coalesce(min(problem), 'nothing') from integrity_failures";
    let found: String = it.company.get(&mut it.app, found).await;
    assert_eq!(found, "FT A/1: the content isn't the one that was issued");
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
    let result = checker.producers().await;
    assert!(matches!(result, Err(Error::Database(_))), "{result:?}");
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
        "document_json",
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
        date: None,
        lines: vec![ReceiptContentLine {
            document_id: invoice.id,
            amount: amount.into(),
        }],
        payments: vec![ReceiptPayment {
            mechanism: "TB".into(),
            amount: amount.into(),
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
        confirmed: &[ReceiptWarning::ClockBehind],
    }
}

#[tokio::test]
async fn receipts_are_looked_at_one_by_one() {
    let mut it = setup().await;
    let series = it.company.add_series(&mut it.app, "RG", "R").await;
    let invoice = it.issue().await;
    for amount in ["1", "2"] {
        let content = part(series, &invoice, amount);
        it.issuer
            .issue_receipt(request(&it, &content))
            .await
            .unwrap();
    }
    // The ones of the same invoice, before another one.
    only_one(&it, "issued_receipt_json", "uuid", NOTHING, "rec").await;
    let issuer = issuer(&it.server, it.signing.key(), it.signing.program()).await;
    let content = part(series, &invoice, "3");
    let result = issuer.issue_receipt(request(&it, &content)).await;
    assert!(
        matches!(&result, Err(ReceiptError::Other(error)) if is_nothing(error)),
        "{result:?}"
    );
    // The ones of a series, in the check.
    let checker = checker(&it.server, it.signing.key()).await;
    let error = checker.verify(it.company.id).await.unwrap_err();
    assert!(is_nothing(&error), "{error:?}");
}
