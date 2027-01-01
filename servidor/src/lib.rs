// SPDX-License-Identifier: AGPL-3.0-or-later
//! The database of the application. The rules that can never fail are in the database itself, so
//! that a mistake in the application can't get around them.

mod access;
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
mod replace;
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
    Check, ClosedFailure, Description, Finding, KeyState, NamedDocument, OpenFailure, Restoration,
    Said, SeriesState, SignatureState, last_migration,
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
    check_kind, check_series, create_company_once, create_series, is_likely_company, open_failures,
};
pub use integrity::{CheckError, Checked, Checker, Keys, WrongKey, has_signed, registered_keys};
pub use issue::{CorrectionError, IssueError, IssueRequest, Issuer, Producer};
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
pub use replace::{
    CustomerOnPaper, EarlierNote, IssueReplacement, NewNote, ReplacementCheck, ReplacementContent,
    ReplacementError, ReplacementLine, ReplacementNote, ReplacementWarning, ReturnedUnits,
    ShownReplacement,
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

use sqlx::migrate::{MigrateError, Migration, MigrationType, Migrator};
use sqlx::{PgConnection, SqlSafeStr};

/// Never change a migration that is already in `main`. Add another one.
const MIGRATIONS: [(i64, &str, &str); 50] = [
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
];

/// Something that only the last migration makes: a function with its arguments, or the name of a rule of `series`. Whoever adds
/// a migration changes this too, and `only_the_last_migration_makes_the_tables_ready` in `tests/migrating.rs` fails until then.
const LAST_MADE: &str = "create_series(uuid, text, text, boolean, integer)";

/// Whether [`migrate`] already ran with this version. Any account can ask, because the ones that the
/// application uses can't read which migrations ran.
pub async fn is_migrated(connection: &mut PgConnection) -> Result<bool, sqlx::Error> {
    is_made(connection, LAST_MADE).await
}

/// Whether the tables have this function, or this rule of `series`. Only for [`is_migrated`] and its tests.
#[doc(hidden)]
pub async fn is_made(connection: &mut PgConnection, name: &str) -> Result<bool, sqlx::Error> {
    let is_made = "select to_regprocedure($1) is not null
        or exists (
            select from pg_constraint
            where conname = $1 and conrelid = to_regclass('series') and convalidated
        )";
    sqlx::query_scalar(is_made)
        .bind(name)
        .fetch_one(connection)
        .await
}

pub(crate) fn last_known_migration() -> i64 {
    MIGRATIONS.last().map_or(0, |(version, _, _)| *version)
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
    similar::add_extension(connection).await;
    Ok(())
}
