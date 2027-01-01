// SPDX-License-Identifier: AGPL-3.0-or-later
//! What whoever runs the installation does with a command, and never with a screen: whoever opened it first
//! would keep the company. Everything here connects with the account `open_fatura_owner`.

use crate::access::{
    AccessError, Code, CompanyDetails, CompanyPeople, create_company_of, list_companies,
};
use crate::issue::is_surely_newer;
use crate::letters::is_blank;
use crate::mode::CERTIFICATE;
use crate::particulars::{COMPANY_KINDS, check_text};
use crate::problem::{FieldProblem, ProblemCode, text_in, text_problem};
use crate::receipt::RECEIPT;
use crate::restored::read_alone;
use open_fatura_motor::saft::InvoiceType;
use open_fatura_motor::{is_likely_nif, is_series_identifier};
use sqlx::postgres::PgConnection;
use sqlx::{Connection, Postgres, Transaction};
use uuid::Uuid;

/// The ones of the tables, which are the ones of Portugal.
const TIME_ZONES: [&str; 3] = ["Europe/Lisbon", "Atlantic/Madeira", "Atlantic/Azores"];

/// Everything that is wrong in a company before it's created, in the order of the questions. The tables
/// refuse less than this: a company without a city could never export SAF-T (Portaria n.º 302/2016, annex I,
/// 1), and one with a letter that the PDF doesn't have could never issue.
///
/// The fields have the names of [`CompanyDetails`], and `nif`.
pub fn check_company(nif: &str, details: CompanyDetails<'_>) -> Vec<FieldProblem> {
    let mut problems = Vec::new();
    let is_nif =
        nif.len() == 9 && nif.bytes().all(|byte| byte.is_ascii_digit()) && !nif.starts_with('0');
    if !is_nif {
        problems.push(match text_problem(nif, 1, usize::MAX) {
            Some(code) => FieldProblem::new(code, "nif"),
            None => FieldProblem::new(ProblemCode::Invalid, "nif"),
        });
    }
    problems.extend(check_details(details));
    problems
}

/// The kind of company, which only its administrators change later. The field has the name of the one in
/// [`Particulars`](crate::Particulars).
pub fn check_kind(kind: &str) -> Option<FieldProblem> {
    let code = match kind {
        "" => ProblemCode::Required,
        kind if COMPANY_KINDS.contains(&kind) => return None,
        _ => ProblemCode::Invalid,
    };
    Some(FieldProblem::new(code, "kind"))
}

/// The part of a company that can change later.
pub(crate) fn check_details(details: CompanyDetails<'_>) -> Vec<FieldProblem> {
    let mut problems = Vec::new();
    for (field, text, longest) in [
        ("name", details.name, 100),
        ("address", details.address, 210),
        ("city", details.city, 50),
        // In the address of a customer it can be longer.
        ("postal_code", details.postal_code, 8),
    ] {
        check_text(&mut problems, field, text, longest);
    }
    if !TIME_ZONES.contains(&details.time_zone) {
        problems.push(FieldProblem::new(ProblemCode::Invalid, "time_zone"));
    }
    problems
}

/// Whether the last digit is the one that the NIF should have. It's only a warning, because we found no
/// official text with the sum (docs/duvidas-at.md, 6.13). But a NIF never changes, so ask again.
pub fn is_likely_company(nif: &str) -> bool {
    is_likely_nif(nif)
}

/// The same for someone who is invited, whatever they are going to do. The fields have the names of
/// [`Invitation`](crate::Invitation).
pub fn check_administrator(user_code: &str, name: &str) -> Vec<FieldProblem> {
    let is_code = |byte: u8| byte.is_ascii_alphanumeric() || b"._@-".contains(&byte);
    let code = match user_code {
        "" => Some(ProblemCode::Required),
        // The number of characters that `SourceID` takes in SAF-T.
        code if code.len() <= 30 && code.bytes().all(is_code) => None,
        _ => Some(ProblemCode::InvalidUserCode),
    };
    let code = code.map(|code| FieldProblem::new(code, "user_code"));
    code.into_iter().chain(check_name(name)).collect()
}

/// The name of a person. No document has it, so it can have letters that the PDF doesn't, and how long it can be is
/// our choice.
pub(crate) fn check_name(name: &str) -> Option<FieldProblem> {
    let missing = is_blank(name).then(|| FieldProblem::new(ProblemCode::Required, "name"));
    missing.or_else(|| text_in("name", name, 1, 100))
}

/// Whoever waits for another one has to see what that one did. In an installation where Postgres starts
/// transactions in another way, it would only see what was there before.
async fn begin(owner: &mut PgConnection) -> Result<Transaction<'_, Postgres>, sqlx::Error> {
    owner
        .begin_with("begin isolation level read committed")
        .await
}

/// What [`create_company_once`] did.
#[derive(Debug)]
pub enum Created {
    New(Uuid, Code),
    /// The one that the database already has, maybe with another NIF. Nothing changed.
    AlreadyThere(CompanyPeople),
}

/// The same as [`create_company`](crate::create_company) with a kind of company, for someone who may be asking again
/// because the first answer got lost. Also when both ask at the same time.
pub async fn create_company_once(
    owner: &mut PgConnection,
    nif: &str,
    details: CompanyDetails<'_>,
    kind: &str,
    user_code: &str,
    name: &str,
) -> Result<Created, AccessError> {
    if let Some(problem) = check_kind(kind) {
        return Err(AccessError::Fields(vec![problem]));
    }
    let mut tx = begin(owner).await?;
    // Until the end of the transaction. No other thing here uses this kind of lock.
    sqlx::query("select pg_advisory_xact_lock(hashtext('open-fatura create-company'))")
        .execute(&mut *tx)
        .await?;
    if let Some(company) = list_companies(&mut tx).await?.pop() {
        tx.rollback().await?;
        return Ok(Created::AlreadyThere(company));
    }
    let (company, code) =
        create_company_of(&mut tx, nif, details, Some(kind), user_code, name).await?;
    tx.commit().await?;
    Ok(Created::New(company, code))
}

/// Why a company is stopped. It has no personal data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    pub id: Uuid,
    /// The local time of the company, such as `2026-12-28 10:30`.
    pub found_at: String,
    pub problem: String,
}

/// What keeps a company from issuing. Empty if it isn't stopped.
pub async fn open_failures(
    owner: &mut PgConnection,
    company: Uuid,
) -> Result<Vec<Failure>, AccessError> {
    let failures = read_alone(owner, company, async |tx| {
        sqlx::query_as::<_, (Uuid, String, String)>(
            "select f.id, to_char(f.found_at at time zone c.time_zone, 'YYYY-MM-DD HH24:MI'), f.problem
             from integrity_failures f join companies c on c.id = f.company_id
             where f.company_id = current_company() and f.closed_at is null
             order by f.found_at, f.id",
        )
        .fetch_all(tx)
        .await
    });
    let failures = failures.await?.into_iter();
    Ok(failures
        .map(|(id, found_at, problem)| Failure {
            id,
            found_at,
            problem,
        })
        .collect())
}

/// How many documents and receipts a company has.
pub async fn count_issued(
    owner: &mut PgConnection,
    company: Uuid,
) -> Result<(i64, i64), AccessError> {
    let issued = read_alone(owner, company, async |tx| {
        sqlx::query_as(
            "select (select count(*) from documents where company_id = current_company()),
                 (select count(*) from receipts where company_id = current_company())",
        )
        .fetch_one(tx)
        .await
    });
    Ok(issued.await?)
}

/// The types that can be issued for now.
pub const SERIES_KINDS: [&str; 5] = ["FT", "FR", "NC", "ND", RECEIPT];

/// How the validation code starts when the AT gave none. Nobody can write one like this, or it would look like
/// one that the program made, and could take the place of the next one. The function `add_series` of the database writes it.
const FOR_TRAINING: &str = "FORMACAO";

/// A series to be created. Every series is for training until the AT certifies the program (Despacho n.º
/// 8632/2014, 1.5), and the tables refuse any other.
#[derive(Debug, Clone, Copy)]
pub struct NewSeries<'a> {
    /// `InvoiceType` in SAF-T, or `RG` for receipts.
    pub kind: &'a str,
    pub code: &'a str,
    /// What the AT gave when the series was communicated, for the ATCUD. Without it, the series gets one
    /// that says that it's for training, so that nobody takes it for one of the AT (docs/duvidas-at.md, 6.2).
    pub validation_code: Option<&'a str>,
    /// Cash accounting scheme for VAT.
    pub cash_vat: bool,
    /// Only for documents that a copy lost, with dates in this year (Despacho n.º 8632/2014, 2.5.2).
    pub recovers_year: Option<i16>,
}

/// Everything that is wrong in a series before it's created. The fields have the names of [`NewSeries`].
pub fn check_series(series: NewSeries<'_>) -> Vec<FieldProblem> {
    let mut problems = Vec::new();
    if !SERIES_KINDS.contains(&series.kind) {
        problems.push(FieldProblem::new(ProblemCode::Invalid, "kind"));
    }
    if series.code.is_empty() {
        problems.push(FieldProblem::new(ProblemCode::Required, "code"));
    } else if !is_series_identifier(series.code) {
        // The person has to know what to change. The identifier itself is still the one that decides.
        let start = series.code.get(..2).unwrap_or_default();
        let why = if start.eq_ignore_ascii_case("AT") {
            ProblemCode::SeriesCodeOfTheAt
        } else if series.code.chars().count() > 35 {
            ProblemCode::TooLong
        } else {
            ProblemCode::SeriesCodeCharacters
        };
        problems.push(FieldProblem::new(why, "code"));
    }
    if let Some(given) = series.validation_code {
        // The most that the tables take, or the QR code would have no room for the ATCUD.
        let is_right = (8..=50).contains(&given.len())
            && given.bytes().all(|byte| byte.is_ascii_alphanumeric())
            && !given.to_ascii_uppercase().starts_with(FOR_TRAINING);
        if !is_right {
            problems.push(FieldProblem::new(ProblemCode::Invalid, "validation_code"));
        }
    }
    // The tables refuse it too. A receipt in that scheme is of another type, and has the VAT apart.
    if series.kind == RECEIPT && series.cash_vat {
        problems.push(FieldProblem::new(ProblemCode::Invalid, "cash_vat"));
    }
    // Notes and receipts aren't supported yet.
    if series.recovers_year.is_some() && series.kind != InvoiceType::Invoice.code() {
        problems.push(FieldProblem::new(ProblemCode::Invalid, "recovers_year"));
    }
    problems
}

/// Why a series wasn't created.
#[derive(Debug)]
pub enum SeriesError {
    /// The company already has one of this type with this code, open or closed. A code is never repeated
    /// (Despacho n.º 8632/2014, 1.8).
    CodeTaken,
    /// Another series of the company has it.
    ValidationCodeTaken,
    /// A newer version of the program updated the tables after this one looked at them.
    NewerDatabase,
    Database(sqlx::Error),
}

impl From<sqlx::Error> for SeriesError {
    fn from(error: sqlx::Error) -> Self {
        let rule = error.as_database_error().and_then(|it| it.constraint());
        match rule {
            // A recovered document is of a series that the copy lost, and it counts as if it was here.
            Some("series_code" | "series_was_lost") => Self::CodeTaken,
            Some("series_company_id_validation_code_key" | "validation_code_was_lost") => {
                Self::ValidationCodeTaken
            }
            _ => Self::Database(error),
        }
    }
}

/// Creates a series for training, and leaves it in the log of the company.
pub async fn create_series(
    owner: &mut PgConnection,
    company: Uuid,
    series: NewSeries<'_>,
) -> Result<Uuid, SeriesError> {
    let mut tx = begin(owner).await?;
    sqlx::query("select set_config('open_fatura.company_id', $1, true)")
        .bind(company.to_string())
        .execute(&mut *tx)
        .await?;
    // Two at the same time would count the same number.
    sqlx::query("select from companies where id = current_company() for no key update")
        .execute(&mut *tx)
        .await?;
    // The tables may have been updated while this waited.
    if is_surely_newer(&mut tx).await? {
        return Err(SeriesError::NewerDatabase);
    }
    // First, because whoever asks again sends the same validation code too. The index would only say one of
    // the two.
    let is_taken: bool = sqlx::query_scalar(
        "select exists (
             select from series
             where company_id = current_company() and kind = $1 and lower(code) = lower($2)
         )",
    )
    .bind(series.kind)
    .bind(series.code)
    .fetch_one(&mut *tx)
    .await?;
    if is_taken {
        tx.rollback().await?;
        return Err(SeriesError::CodeTaken);
    }
    let id = Uuid::now_v7();
    sqlx::query("select add_series($1, null, $2, $3, $4, $5, $6, $7)")
        .bind(id)
        .bind(series.kind)
        .bind(series.code)
        .bind(series.validation_code)
        .bind(series.cash_vat)
        .bind(series.recovers_year)
        .bind(i32::from(CERTIFICATE))
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(id)
}
