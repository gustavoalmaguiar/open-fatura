// SPDX-License-Identifier: AGPL-3.0-or-later
//! The database of the application. The rules that can never fail are in the database itself, so
//! that a mistake in the application can't get around them.

mod access;
mod buyer;
mod cancel;
mod check;
mod company_lines;
mod describe;
mod document;
mod draft;
mod emails;
mod installing;
mod integrity;
mod issue;
mod letters;
mod list;
mod mode;
mod new_series;
mod note;
mod paid;
mod particulars;
mod print;
mod problem;
mod proposal;
mod reading;
mod receipt;
mod received;
mod records;
mod recover;
mod reopen;
mod replace;
mod report;
mod restored;
mod rows;
mod saft;
mod sending;
mod sheet;
mod signer;
mod similar;
mod warning;
mod writing;

pub use access::{
    AboutSession, Access, AccessError, Code, CodeUse, Colleague, CompanyDetails, CompanyPeople,
    Invitation, Membership, NewCode, Passwords, PendingInvitation, Person, Role, SecondCopy,
    Session, SessionLimits, SignedIn, Staff, check_choices, create_company, expire_password,
    invite_administrator, list_companies, reset_access, second_copy,
};
pub use cancel::{CancelRequest, Cancellation, check_reason};
pub use check::{DraftCheck, DraftTotals};
pub use company_lines::CompanyLines;
pub use describe::{
    Check, ClosedFailure, Description, Finding, KeyState, NamedDocument, OpenFailure, OtherTables,
    Restoration, Said, SeriesState, SignatureState, last_migration, without_names,
};
pub use document::{
    Document, DocumentLine, DocumentTax, DocumentWithholding, Issued, LineAmounts, Settled,
};
pub use draft::{
    CorrectedLine, Draft, DraftCorrection, DraftCustomer, DraftLine, DraftProduct, Replaced,
    VatCorrection,
};
pub use emails::{
    CannotSend, CustomerEmail, EmailAnswer, EmailChange, EmailContent, ErasedBecause, Erasure,
    is_address,
};
pub use installing::{
    Created, Failure, NewSeries, SERIES_KINDS, SeriesError, check_administrator, check_company,
    check_kind, check_series, count_issued, create_company_once, create_series, is_likely_company,
    open_failures,
};
pub use integrity::{CheckError, Checked, Checker, Keys, WrongKey, has_signed, registered_keys};
pub use issue::{CorrectionError, IssueError, IssueRequest, Issuer, Producer, gets_around};
pub use letters::is_hidden;
pub use list::{DocumentReference, DocumentSummary, DraftSummary, Page};
pub use new_series::{AsksIfUsed, SeriesToCreate, WantedSeries};
pub use note::{
    Correctable, CorrectableLine, LineChange, NoteChange, NoteContent, NoteCorrection, NoteLine,
    NoteVatLine, SaveNote,
};
pub use paid::{DraftPayment, DraftWithholding, Paid};
pub use particulars::{COMPANY_KINDS, Equity, Origin, Particulars, Registration, is_odd_kind};
pub use print::{PrintError, PrintRequest, Printed, PrintingError, PrintingProgram};
pub use problem::{FieldProblem, ProblemCode};
pub use proposal::{
    LastSale, LineProposal, ProposalRequest, ProposalSource, ProposedPrice, ProposedVat, UsualTerms,
};
pub use reading::{CompanyCard, InvoiceAfter, OpenSeries, ShownDocument};
pub use receipt::{
    CancelReceiptRequest, IssuedReceipt, Receipt, ReceiptCancellation, ReceiptCheck,
    ReceiptCheckLine, ReceiptContent, ReceiptContentLine, ReceiptContentPayment, ReceiptError,
    ReceiptLine, ReceiptPayment, ReceiptProblem, ReceiptProblemCode, ReceiptRequest,
    ReceiptWarning, ReceiptWithholding,
};
pub use received::{
    OutstandingDocument, Owed, ReceiptFilter, ReceiptSummary, ReceiptTotals, ShownReceipt,
};
pub use records::{
    CustomerContent, Found, ProductContent, RecordError, SavedCustomer, SavedProduct, known_name,
};
pub use recover::{Original, OriginalError, RecoverRequest};
pub use reopen::{ReopenError, Reopened, reopen};
pub use replace::{
    CustomerOnPaper, EarlierNote, IssueReplacement, NewNote, ReplacementCheck, ReplacementContent,
    ReplacementError, ReplacementLine, ReplacementNote, ReplacementWarning, ReturnedUnits,
    ShownReplacement,
};
pub use report::{
    Cause, NotAReportKey, ProvedStatement, ReportKeys, STATEMENT_FORMAT, SignedStatement,
    StatedSeries, Statement, StatementError,
};
pub use restored::{
    Restored, RestoredCopy, SeriesInUse, is_same_database, knows_itself, migrate_copy,
    restorations, series_in_use, use_restored_copy,
};
pub use saft::{Export, ExportRequest, Period};
pub use sending::{
    EmailMistake, EmailOutcome, EmailProblem, Emails, Handed, Mailer, Message, NextEmail,
    ReadyEmail, Refusal, RefusedBecause, SendRequest, SentEmail, ToSend, file_name,
};
pub use signer::{SignerError, SigningProgram};
pub use similar::finds_mistakes;
pub use warning::DocumentWarning;
pub use writing::{
    Actor, CorrectionContent, CustomerChoice, DraftContent, DraftError, LineContent, OpenDraft,
    SaveDraft, SavedDraft,
};

use sqlx::migrate::{Migrate, MigrateError, Migration, MigrationType, Migrator};
use sqlx::{AssertSqlSafe, PgConnection, SqlSafeStr};

/// Never change a migration that is already in `main`. Add another one.
const MIGRATIONS: [(i64, &str, &str); 51] = [
    (1, "tables", include_str!("../migrations/0001_tables.sql")),
    (2, "issue", include_str!("../migrations/0002_issue.sql")),
    (3, "cancel", include_str!("../migrations/0003_cancel.sql")),
    (4, "correct", include_str!("../migrations/0004_correct.sql")),
    (5, "vat", include_str!("../migrations/0005_vat.sql")),
    (6, "print", include_str!("../migrations/0006_print.sql")),
    (7, "access", include_str!("../migrations/0007_access.sql")),
    (
        8,
        "people issue",
        include_str!("../migrations/0008_people_issue.sql"),
    ),
    (9, "choices", include_str!("../migrations/0009_choices.sql")),
    (10, "nif", include_str!("../migrations/0010_nif.sql")),
    (11, "drafts", include_str!("../migrations/0011_drafts.sql")),
    (12, "keys", include_str!("../migrations/0012_keys.sql")),
    (
        13,
        "receipts",
        include_str!("../migrations/0013_receipts.sql"),
    ),
    (
        14,
        "record revisions",
        include_str!("../migrations/0014_record_revisions.sql"),
    ),
    (15, "people", include_str!("../migrations/0015_people.sql")),
    (
        16,
        "one company",
        include_str!("../migrations/0016_one_company.sql"),
    ),
    (
        17,
        "signed receipts",
        include_str!("../migrations/0017_signed_receipts.sql"),
    ),
    (
        18,
        "vat rate warning",
        include_str!("../migrations/0018_vat_rate_warning.sql"),
    ),
    (
        19,
        "which company",
        include_str!("../migrations/0019_which_company.sql"),
    ),
    (
        20,
        "usual terms",
        include_str!("../migrations/0020_usual_terms.sql"),
    ),
    (
        21,
        "receipt originals",
        include_str!("../migrations/0021_receipt_originals.sql"),
    ),
    (
        22,
        "other companies",
        include_str!("../migrations/0022_other_companies.sql"),
    ),
    (23, "search", include_str!("../migrations/0023_search.sql")),
    (
        24,
        "cancelled original",
        include_str!("../migrations/0024_cancelled_original.sql"),
    ),
    (
        25,
        "settle notes",
        include_str!("../migrations/0025_settle_notes.sql"),
    ),
    (
        26,
        "restored copies",
        include_str!("../migrations/0026_restored_copies.sql"),
    ),
    (
        27,
        "ask once",
        include_str!("../migrations/0027_ask_once.sql"),
    ),
    (
        28,
        "withheld lines",
        include_str!("../migrations/0028_withheld_lines.sql"),
    ),
    (
        29,
        "decimal places",
        include_str!("../migrations/0029_decimal_places.sql"),
    ),
    (
        30,
        "replace",
        include_str!("../migrations/0030_replace.sql"),
    ),
    (
        31,
        "recovered documents",
        include_str!("../migrations/0031_recovered_documents.sql"),
    ),
    (
        32,
        "certificate",
        include_str!("../migrations/0032_certificate.sql"),
    ),
    (
        33,
        "draft payments",
        include_str!("../migrations/0033_draft_payments.sql"),
    ),
    (
        34,
        "invoice receipts",
        include_str!("../migrations/0034_invoice_receipts.sql"),
    ),
    (
        35,
        "balances",
        include_str!("../migrations/0035_balances.sql"),
    ),
    (36, "cash", include_str!("../migrations/0036_cash.sql")),
    (
        37,
        "fast notes",
        include_str!("../migrations/0037_fast_notes.sql"),
    ),
    (
        38,
        "nameless",
        include_str!("../migrations/0038_nameless.sql"),
    ),
    (
        39,
        "customer emails",
        include_str!("../migrations/0039_customer_emails.sql"),
    ),
    (40, "sheets", include_str!("../migrations/0040_sheets.sql")),
    (
        41,
        "company email",
        include_str!("../migrations/0041_company_email.sql"),
    ),
    (
        42,
        "closed failures",
        include_str!("../migrations/0042_closed_failures.sql"),
    ),
    (
        43,
        "read documents",
        include_str!("../migrations/0043_read_documents.sql"),
    ),
    (
        44,
        "particulars",
        include_str!("../migrations/0044_particulars.sql"),
    ),
    (
        45,
        "review rates",
        include_str!("../migrations/0045_review_rates.sql"),
    ),
    (
        46,
        "originals",
        include_str!("../migrations/0046_originals.sql"),
    ),
    (
        47,
        "sent emails",
        include_str!("../migrations/0047_sent_emails.sql"),
    ),
    (
        48,
        "failure reports",
        include_str!("../migrations/0048_failure_reports.sql"),
    ),
    (
        50,
        "real series",
        include_str!("../migrations/0050_real_series.sql"),
    ),
    (
        51,
        "create series",
        include_str!("../migrations/0051_create_series.sql"),
    ),
    (
        52,
        "tables version",
        include_str!("../migrations/0052_tables_version.sql"),
    ),
];

/// Which migration the tables are of, as the last one that ran left it written in `tables_version`. `None` in the ones from
/// before there was one. Whoever adds a migration makes that function again there, with its number, and
/// `the_tables_say_which_migration_they_are_of` in `tests/migrating.rs` fails until then.
async fn tables_version(connection: &mut PgConnection) -> Result<Option<i64>, sqlx::Error> {
    let there_is = "select to_regprocedure('tables_version()') is not null";
    if !sqlx::query_scalar(there_is)
        .fetch_one(&mut *connection)
        .await?
    {
        return Ok(None);
    }
    sqlx::query_scalar("select tables_version()")
        .fetch_one(connection)
        .await
}

/// The tables that this program makes, by name. Whoever looks after a database can have others there.
pub(crate) fn own_tables() -> impl Iterator<Item = &'static str> {
    let made = MIGRATIONS.into_iter().flat_map(|(_, _, sql)| sql.lines());
    let made = made.filter_map(|line| line.strip_prefix("create table ")?.split(' ').next());
    // The one of `migrate`.
    made.chain(["_sqlx_migrations"])
}

pub(crate) const fn last_known_migration() -> i64 {
    MIGRATIONS[MIGRATIONS.len() - 1].0
}

/// Whether [`migrate`] already ran with this version, or with a newer one. Any account can ask, because the ones that the
/// application uses can't read which migrations ran.
pub async fn is_migrated(connection: &mut PgConnection) -> Result<bool, sqlx::Error> {
    let version = tables_version(connection).await?;
    Ok(version.is_some_and(|it| it >= last_known_migration()))
}

/// Whether a newer version of the program already ran [`migrate`]. This one would take what that one wrote for something
/// that was changed. Any account that the application uses can ask.
pub async fn is_newer(connection: &mut PgConnection) -> Result<bool, sqlx::Error> {
    let version = tables_version(connection).await?;
    Ok(version.is_some_and(|it| it > last_known_migration()))
}

/// Creates or updates the tables. Connect with the account `open_fatura_owner`. The accounts come
/// from `setup.sql`. Running it again adds what this Postgres didn't have the first time, as [`finds_mistakes`]
/// says.
pub async fn migrate(connection: &mut PgConnection) -> Result<(), MigrateError> {
    let migrations = MIGRATIONS.map(|(version, name, sql)| {
        let sql = sql.into_sql_str();
        Migration::new(version, name.into(), MigrationType::Simple, sql, false)
    });
    Migrator::with_migrations(migrations.into())
        .run(&mut *connection)
        .await?;
    // The same lock as the migrations. Without it, one of a newer version that runs meanwhile fails when it writes its number.
    // Whoever does all of it in one transaction keeps the others out in another way: this lock ends before they commit.
    connection.lock().await?;
    let written = write_version(connection).await;
    let unlocked = connection.unlock().await;
    // First, because after it fails inside of a transaction nothing else works, and that would be what is said.
    written?;
    unlocked?;
    similar::add_extension(connection).await;
    Ok(())
}

/// Each migration writes its number, and one that was added later can have a lower one than what already ran.
async fn write_version(connection: &mut PgConnection) -> Result<(), MigrateError> {
    let last = last_known_migration();
    let version = tables_version(connection).await;
    let version = version.map_err(MigrateError::Execute)?;
    if version.is_none_or(|it| it < last) {
        let write = format!(
            "create or replace function tables_version() returns bigint
                language sql immutable as 'select {last}::bigint'"
        );
        let written = sqlx::query(AssertSqlSafe(write)).execute(&mut *connection);
        written.await.map_err(MigrateError::Execute)?;
    }
    Ok(())
}
