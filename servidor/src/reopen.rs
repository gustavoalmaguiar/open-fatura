// SPDX-License-Identifier: AGPL-3.0-or-later
//! A stopped company issues again, with the report that whoever makes the program signed (Decreto-Lei n.º 28/2019, article
//! 11(2)(c)). Its series are closed, and it goes on in new ones, as after any error of the program (Despacho n.º 8632/2014,
//! 2.5.1). That point speaks of a copy that was put back, and using it here is the stricter reading.
//!
//! Connects with the account `open_fatura_owner`, and the documents are checked by the one that always does it, while this
//! one keeps anyone from issuing.

use crate::describe::{Description, KeyState, SignatureState};
use crate::integrity::Checker;
use crate::report::{ProvedStatement, StatedSeries, Statement};
use crate::restored::{IN_USE, SeriesInUse, in_use, is_same_database, set_company};
use sqlx::types::Json;
use sqlx::{AssertSqlSafe, Connection, PgConnection};
use std::collections::BTreeSet;
use std::time::Duration;
use tokio::time::timeout;
use uuid::Uuid;

/// What documents and receipts have.
const CHECKED: [&str; 12] = [
    "documents",
    "document_lines",
    "document_payments",
    "document_withholdings",
    "document_sheets",
    "cancellations",
    "receipts",
    "receipt_lines",
    "receipt_payments",
    "receipt_withholdings",
    "receipt_sheets",
    "receipt_cancellations",
];

#[derive(Debug, PartialEq, Eq)]
pub enum Reopened {
    /// It can issue again, in new series, unless the check found something else meanwhile. These were in use, and are
    /// closed.
    Open(Vec<SeriesInUse>),
    /// This report was already here, and nothing changed.
    AlreadyThere,
    /// The failures were already closed, so this is one more report about them, and nothing else changed.
    Added,
}

/// Then nothing changed.
#[derive(Debug)]
pub enum ReopenError {
    Database(sqlx::Error),
    AnotherCompany,
    /// The report isn't about every failure that is open, and about nothing else.
    OtherFailures,
    /// Something happened after the description that the report is about.
    OtherState,
    /// It's a copy that was put back and isn't in use yet.
    IsACopy,
    /// The tables are of another version of the program.
    OtherTables,
    /// There is still something wrong. These are the first ones.
    StillWrong(Vec<String>),
    /// Checking it took longer than it can.
    TooSlow,
    /// Something couldn't be checked: a part of the database, or whatever needs the keys of these versions.
    NotChecked(Vec<u32>),
}

impl From<sqlx::Error> for ReopenError {
    fn from(error: sqlx::Error) -> Self {
        Self::Database(error)
    }
}

/// All of it happens, or nothing does. `done_by` is whoever brings the report, as they want to be known.
///
/// Nobody issues in the company while its documents are checked. If that `takes` longer, or its connection ends, the company
/// is let go of and stays as it was.
pub async fn reopen(
    owner: &mut PgConnection,
    checker: &Checker,
    proved: &ProvedStatement,
    (company, nif): (Uuid, &str),
    done_by: &str,
    takes: Duration,
) -> Result<Reopened, ReopenError> {
    let statement = &proved.statement;
    if statement.company != company || statement.nif != nif {
        return Err(ReopenError::AnotherCompany);
    }
    let tables = crate::last_migration(owner).await?;
    if tables != crate::last_known_migration() {
        return Err(ReopenError::OtherTables);
    }
    let mut tx = owner
        .begin_with("begin isolation level repeatable read; set local lock_timeout = '10s'")
        .await?;
    let done = in_one(&mut tx, checker, proved, tables, done_by, takes).await;
    match done {
        Ok(Reopened::Open(_) | Reopened::Added) => tx.commit().await?,
        // Now, and not when someone uses this connection again.
        Ok(Reopened::AlreadyThere) => tx.rollback().await?,
        // Without the connection there is nothing left to undo, and the reason is the first one.
        Err(_) => drop(tx.rollback().await),
    }
    done
}

/// Everything in one transaction, which the caller ends.
async fn in_one(
    tx: &mut PgConnection,
    checker: &Checker,
    proved: &ProvedStatement,
    tables: i64,
    done_by: &str,
    takes: Duration,
) -> Result<Reopened, ReopenError> {
    let statement = &proved.statement;
    set_company(&mut *tx, statement.company).await?;
    // Two at the same time, and whoever is issuing. What they saved meanwhile is an error, and nothing is lost by asking
    // again. Checking everything can take minutes, so whoever writes drafts doesn't wait.
    for lock in [
        "select from companies where id = current_company() for no key update",
        "select from series where company_id = current_company() order by id for no key update",
        "select from integrity_failures where company_id = current_company() order by id for no key update",
    ] {
        sqlx::query(lock).execute(&mut *tx).await?;
    }
    // Neither does anyone change what is being checked. Each company has its own database, and reading goes on.
    let documents = format!("lock table {} in share mode", CHECKED.join(", "));
    sqlx::query(AssertSqlSafe(documents))
        .execute(&mut *tx)
        .await?;
    let is_here = "select exists (
        select from failure_reports where company_id = current_company() and signature = $1
    )";
    let is_here: bool = sqlx::query_scalar(is_here)
        .bind(&proved.signed.signature)
        .fetch_one(&mut *tx)
        .await?;
    let failures =
        "select id, closed_at is null from integrity_failures where company_id = current_company()";
    let failures: Vec<(Uuid, bool)> = sqlx::query_as(failures).fetch_all(&mut *tx).await?;
    let open: BTreeSet<_> = failures.iter().filter(|it| it.1).map(|it| it.0).collect();
    let all: BTreeSet<_> = failures.iter().map(|it| it.0).collect();
    let named: BTreeSet<_> = statement.failures.iter().copied().collect();
    if is_here {
        // It can have stopped again after that.
        return match open.is_empty() {
            true => Ok(Reopened::AlreadyThere),
            false => Err(ReopenError::OtherFailures),
        };
    }
    if !named.is_empty() && named.is_subset(&all) && named.is_disjoint(&open) {
        add(&mut *tx, proved, done_by).await?;
        return Ok(Reopened::Added);
    }
    if named != open {
        return Err(ReopenError::OtherFailures);
    }
    if !is_same_database(&mut *tx).await? {
        return Err(ReopenError::IsACopy);
    }
    // Nothing is issued from here on, so whatever this sees is what the company has until the end.
    let described = checker.describe(statement.company, &statement.nif, tables);
    let described = timeout(takes, described).await;
    let described = described.map_err(|_| ReopenError::TooSlow)??;
    let described = described.ok_or(ReopenError::OtherFailures)?;
    let still_open: BTreeSet<_> = described.open.iter().map(|it| it.id).collect();
    if still_open != open {
        return Err(ReopenError::OtherFailures);
    }
    check(&described, statement)?;

    let report = add(&mut *tx, proved, done_by).await?;
    let text = format!(
        "Relato técnico enviado à AT com o número {}. SHA-256: {}",
        statement.sent_as.trim(),
        statement.report_hash
    );
    sqlx::query(
        "update integrity_failures set closed_at = now(), report = $1, closed_by = $2, closing_report = $3
         where company_id = current_company() and id = any($4)",
    )
    .bind(text)
    .bind(done_by)
    .bind(report)
    .bind(&statement.failures)
    .execute(&mut *tx)
    .await?;
    let closed = sqlx::query(IN_USE).fetch_all(&mut *tx).await?;
    let closed: Vec<_> = closed.iter().map(in_use).collect();
    sqlx::query(
        "update series set closed_at = now() where company_id = current_company() and closed_at is null",
    )
    .execute(&mut *tx)
    .await?;
    let series: Vec<_> = closed
        .iter()
        .map(|it| serde_json::json!({ "kind": it.kind, "code": it.code, "last_number": it.last_number }))
        .collect();
    sqlx::query(
        "insert into audit_log (company_id, action, details) values (
             current_company(), 'reopened the company',
             jsonb_build_object('report', $1, 'done_by', $2, 'series', $3)
         )",
    )
    .bind(report)
    .bind(done_by)
    .bind(Json(&series))
    .execute(&mut *tx)
    .await?;
    Ok(Reopened::Open(closed))
}

async fn add(
    tx: &mut PgConnection,
    proved: &ProvedStatement,
    done_by: &str,
) -> Result<Uuid, sqlx::Error> {
    sqlx::query_scalar(
        "insert into failure_reports (company_id, done_by, failures, statement, signature, key_hash)
         values (current_company(), $1, $2, $3, $4, $5) returning id",
    )
    .bind(done_by)
    .bind(&proved.statement.failures)
    .bind(&proved.signed.text)
    .bind(&proved.signed.signature)
    .bind(&proved.key_hash)
    .fetch_one(tx)
    .await
}

/// Whether the whole company is right, and as the report says that it was.
fn check(now: &Description, stated: &Statement) -> Result<(), ReopenError> {
    if !now.check.problems.is_empty() {
        let told = now.check.problems.iter();
        let told = told.map(|it| it.said.text.clone().unwrap_or_default());
        return Err(ReopenError::StillWrong(told.collect()));
    }
    let without: BTreeSet<_> = now
        .keys
        .iter()
        .filter(|it| matches!(it.1, KeyState::Missing | KeyState::Another))
        .map(|it| *it.0)
        .chain(now.check.without_keys.iter().copied())
        .collect();
    let signatures = now.series.iter().filter_map(|it| it.last_signature_state);
    let are_right = { signatures }.all(|it| it == SignatureState::Right);
    if !without.is_empty() || !now.check.is_whole || !now.unread.is_empty() || !are_right {
        return Err(ReopenError::NotChecked(without.into_iter().collect()));
    }
    let series = now.series.iter().map(|it| {
        Some(StatedSeries {
            id: it.id?,
            last_number: it.last_number?,
            last_signature: it.last_signature.clone(),
        })
    });
    let series: Option<BTreeSet<_>> = series.collect();
    let is_the_same = series.is_some_and(|it| {
        it.len() == stated.series.len() && it == stated.series.iter().cloned().collect()
    });
    let restorations = now.restorations.iter().map(|it| it.number).max();
    let restorations = restorations.unwrap_or(Some(0));
    match is_the_same && restorations == Some(stated.restorations) {
        true => Ok(()),
        false => Err(ReopenError::OtherState),
    }
}
