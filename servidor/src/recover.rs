// SPDX-License-Identifier: AGPL-3.0-or-later
//! Documents that a copy lost, and that come back from their duplicates (Despacho n.º 8632/2014, 2.5). Each one is a new
//! document, in a series only for them, that says which one it was.

use crate::document::{Document, DocumentTax, Issued};
use crate::draft::Draft;
use crate::issue::{IssueError, IssueRequest, Issuer, Series};
use crate::problem::{FieldProblem, ProblemCode};
use crate::replace::TWO_CENTS;
use open_fatura_motor::{Decimal, DocumentNumber, TaxSummary, Totals, parse_decimal, to_cents};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::Row;
use sqlx::postgres::{PgConnection, PgRow};
use sqlx::types::Json;
use std::{error, fmt};
use uuid::Uuid;

/// What the duplicate says. Each field is as whoever has it in their hands wrote it (2.5.6), so that a mistake in the
/// draft doesn't go in a document that can't change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Original {
    /// Of who issued it.
    pub issuer_nif: String,
    /// `999999990` if it's for a final consumer.
    pub customer_nif: String,
    /// Such as `FT A/6`.
    pub number: String,
    pub atcud: String,
    /// It says that it's in the cash accounting scheme for VAT.
    pub cash_vat: bool,
    /// The sum of the VAT.
    pub vat: String,
    pub gross: String,
    /// The person knows that the copy doesn't have its series, because it was created after the copy was made.
    pub is_of_a_new_series: bool,
    /// The base and the VAT of each rate, when the lines add up to something else. The duplicate is what counts, also if
    /// it has a mistake (3.3.2). An older version of the program also rounded in another way. That only explains some
    /// cents: with more, it's the draft that isn't like the duplicate.
    pub taxes: Option<Vec<DocumentTax>>,
}

/// What to recover, and who asks for it. The draft has the date and everything else that the duplicate says.
#[derive(Debug, Clone, Copy)]
pub struct RecoverRequest<'a> {
    pub issue: IssueRequest<'a>,
    pub original: &'a Original,
}

/// Why a document can't take the place of this one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OriginalError {
    /// The series only takes recovered documents, and the draft says nothing about the original.
    Missing,
    /// The series isn't for recovered documents.
    OtherSeries,
    /// Nothing was lost, because no copy was put back.
    NothingLost,
    /// Another company issued it.
    OtherIssuer,
    /// The draft is for someone with another NIF.
    OtherCustomer,
    /// Its series was in the cash accounting scheme for VAT and this one isn't, or the other way around.
    OtherVatScheme,
    InvalidNumber,
    /// The new one has to be of the same type (2.5.3).
    OtherType,
    /// It isn't the one of this number, or of this series.
    WrongAtcud,
    /// The series recovers the documents of this other year.
    OtherYear(i16),
    /// The copy has this number, so nobody lost it.
    NotLost,
    /// The copy has the series of this ATCUD, and writes the number like this.
    WrittenAs(String),
    /// Nothing was lost of that series, because it wasn't open when the copy was put back.
    OpenSeries,
    /// It took the place of another one. That is the one to recover again.
    WasRecoveredToo,
    /// The draft doesn't say which one it had.
    NoDate,
    /// The copy has a document of that series from this day, so a later one can't have a date before it. Our reading.
    DateBefore(String),
    /// The copy doesn't have that series. Someone has to say that it's right.
    UnknownSeries,
    /// The draft adds up to this instead. If it's as in the duplicate, someone has to write down its rates.
    OtherTotal {
        vat: String,
        gross: String,
    },
    /// These aren't the rates of the lines, each of them once.
    OtherRates,
    /// The rates don't add up to the total. Paper shows each amount in cents, so they may not add up there either, but
    /// then the lines say the same and nobody has to write the rates down. The lines are what has a mistake.
    DoesNotAddUp,
    /// One of the amounts isn't written as on paper, with two decimal places at the most.
    InvalidAmount,
    /// This document counts, and already took its place (3.2.2).
    AlreadyRecovered(String),
    /// This recovered document has the same series with another code in the ATCUD, or the same code with another series.
    /// One of them is wrong.
    OtherCode(String),
    /// The draft was already issued, as this document, and not to take the place of this one.
    AlreadyIssued(String),
    /// The program can't draw a recovered document yet, nor what refers to one.
    CannotPrint,
}

impl fmt::Display for OriginalError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing => f.write_str("the series only takes recovered documents"),
            Self::OtherSeries => f.write_str("the series isn't for recovered documents"),
            Self::NothingLost => f.write_str("no copy was put back, so nothing was lost"),
            Self::OtherIssuer => f.write_str("another company issued the original"),
            Self::OtherCustomer => f.write_str("the original is for someone else"),
            Self::OtherVatScheme => f.write_str("the original is in another scheme for VAT"),
            Self::InvalidNumber => f.write_str("the number of the original isn't valid"),
            Self::OtherType => f.write_str("the original is of another type"),
            Self::WrongAtcud => f.write_str("the ATCUD isn't the one of the original"),
            Self::OtherYear(year) => write!(f, "the series recovers documents of {year}"),
            Self::NotLost => f.write_str("the copy has the original"),
            Self::WrittenAs(name) => write!(f, "the original is written {name}"),
            Self::OpenSeries => f.write_str("the series of the original lost nothing"),
            Self::WasRecoveredToo => f.write_str("the original took the place of another one"),
            Self::NoDate => f.write_str("the draft doesn't have the date of the original"),
            Self::DateBefore(date) => write!(f, "the original can't be from before {date}"),
            Self::UnknownSeries => f.write_str("the copy doesn't know the series of the original"),
            Self::OtherTotal { vat, gross } => {
                write!(f, "the draft adds up to {gross}, with {vat} of VAT")
            }
            Self::OtherRates => f.write_str("the rates aren't the ones of the lines"),
            Self::DoesNotAddUp => f.write_str("the rates don't add up to the total"),
            Self::InvalidAmount => f.write_str("an amount of the original isn't valid"),
            Self::AlreadyRecovered(by) => write!(f, "{by} already took the place of the original"),
            Self::OtherCode(by) => {
                write!(f, "{by} says something else of the series of the original")
            }
            Self::AlreadyIssued(number) => write!(f, "the draft was already issued as {number}"),
            Self::CannotPrint => f.write_str("recovered documents can't be printed yet"),
        }
    }
}

impl error::Error for OriginalError {}

impl Original {
    /// Whether this document can take its place, and what else someone has to confirm. The database checks most of it
    /// again when it's saved, but by then it's already signed.
    ///
    /// Gives whether the copy knows its series.
    pub(crate) async fn check(
        &self,
        tx: &mut PgConnection,
        series: &Series,
        draft: &Draft,
        document: &Document,
        warnings: &mut Vec<FieldProblem>,
    ) -> Result<bool, IssueError> {
        let refuse = |why| Err(IssueError::Original(why));
        let Some(year) = series.recovers_year else {
            return refuse(OriginalError::OtherSeries);
        };
        let is_admin = "select (current_session()).role = 'admin'";
        if !sqlx::query_scalar(is_admin).fetch_one(&mut *tx).await? {
            return Err(IssueError::NotAllowed);
        }
        let Ok(number) = DocumentNumber::parse(&self.number) else {
            return refuse(OriginalError::InvalidNumber);
        };
        // Ours never start with a zero, and `FT A/06` would be another one for the database.
        let sequence = match number.sequence.parse::<i64>() {
            Ok(it) if it > 0 && it.to_string() == number.sequence => it,
            _ => return refuse(OriginalError::InvalidNumber),
        };
        if number.kind != series.kind {
            return refuse(OriginalError::OtherType);
        }
        // During training, it's the producer of the program and not the company (1.5).
        if self.issuer_nif != document.issuer_nif {
            return refuse(OriginalError::OtherIssuer);
        }
        if self.customer_nif != document.customer_nif {
            return refuse(OriginalError::OtherCustomer);
        }
        if self.cash_vat != document.cash_vat {
            return refuse(OriginalError::OtherVatScheme);
        }
        let code = match self.atcud.rsplit_once('-') {
            Some((code, _)) if number.matches_atcud(&self.atcud) && is_validation_code(code) => {
                code
            }
            _ => return refuse(OriginalError::WrongAtcud),
        };
        // It would be the one of today.
        if draft.date.is_none() {
            return refuse(OriginalError::NoDate);
        }
        let date = document.date.as_str();
        if date.get(..4) != Some(&year.to_string()) {
            return refuse(OriginalError::OtherYear(year));
        }
        sqlx::query("select lock_recovered(current_company())")
            .execute(&mut *tx)
            .await?;
        let last_put_back: Option<String> = sqlx::query_scalar(
            "select to_char(max(r.at) at time zone c.time_zone, 'YYYY-MM-DD')
             from companies c left join restorations r on r.company_id = current_company()
             where c.id = current_company() group by c.time_zone",
        )
        .fetch_one(&mut *tx)
        .await?;
        let Some(last_put_back) = last_put_back else {
            return refuse(OriginalError::NothingLost);
        };
        let known = Known::read(tx, &number, code).await?;
        let is_known = known.is_some();
        let put_back = match known {
            None if !self.is_of_a_new_series => return refuse(OriginalError::UnknownSeries),
            None => last_put_back,
            Some(known) => known
                .check(&number, sequence, code, document)
                .map_err(IssueError::Original)?,
        };
        // Whoever issued it may have confirmed a date ahead (3.4.2), and the copy was put back before that day.
        let is_ahead = |it: &FieldProblem| it.code == ProblemCode::FutureDate;
        if date > put_back.as_str() && !warnings.iter().any(is_ahead) {
            warnings.push(FieldProblem::new(ProblemCode::FutureDate, "date"));
        }
        self.check_others(tx, &number, code).await?;
        Ok(is_known)
    }

    /// Whether the documents that were already recovered leave a place for this one.
    async fn check_others(
        &self,
        tx: &mut PgConnection,
        number: &DocumentNumber<'_>,
        code: &str,
    ) -> Result<(), IssueError> {
        let other: Option<(String, bool)> = sqlx::query_as(
            "select document_number, is_the_same from (
                 select d.document_number, d.number, lower(d.recovers_number) = lower($1)
                         or lower(d.recovers_atcud) = lower($2) as is_the_same,
                     (split_part(d.recovers_number, '/', 1) = $3)
                         <> (split_part(d.recovers_atcud, '-', 1) = $4) as says_something_else
                 from recovered_already() d
             ) d
             where is_the_same or says_something_else
             order by is_the_same desc, number limit 1",
        )
        .bind(&self.number)
        .bind(&self.atcud)
        .bind(format!("{} {}", number.kind, number.series))
        .bind(code)
        .fetch_optional(tx)
        .await?;
        let why = match other {
            None => return Ok(()),
            Some((by, true)) => OriginalError::AlreadyRecovered(by),
            Some((by, false)) => OriginalError::OtherCode(by),
        };
        Err(IssueError::Original(why))
    }
}

/// The series of the original, if the copy has it.
struct Known {
    kind: String,
    code: String,
    validation_code: String,
    last_number: i64,
    cash_vat: bool,
    is_for_recovered: bool,
    /// The day in which a copy was put back and closed it, in the time of the company.
    put_back: Option<String>,
    last_date: Option<String>,
}

impl Known {
    /// By its name, or by the code that it has in the ATCUD.
    async fn read(
        tx: &mut PgConnection,
        number: &DocumentNumber<'_>,
        validation_code: &str,
    ) -> Result<Option<Self>, sqlx::Error> {
        let row = sqlx::query(
            "select s.kind, s.code, s.validation_code, s.last_number, s.cash_vat,
                 s.recovers is not null as is_for_recovered,
                 (
                     select to_char(min(r.at) at time zone c.time_zone, 'YYYY-MM-DD') from restorations r
                     where r.company_id = current_company() and r.series @> jsonb_build_array(
                         jsonb_build_object('kind', s.kind, 'code', s.code)
                     )
                 ) as put_back,
                 (
                     select to_char(max(d.date), 'YYYY-MM-DD') from documents d
                     where d.company_id = current_company() and d.series_id = s.id
                 ) as last_date
             from series s join companies c on c.id = s.company_id
             where s.company_id = current_company() and (
                 (s.kind = $1 and lower(s.code) = lower($2)) or lower(s.validation_code) = lower($3)
             )
             order by (s.kind = $1 and lower(s.code) = lower($2)) desc limit 1",
        )
        .bind(number.kind)
        .bind(number.series)
        .bind(validation_code)
        .fetch_optional(tx)
        .await?;
        let read = |row: PgRow| {
            Ok(Self {
                kind: row.try_get("kind")?,
                code: row.try_get("code")?,
                validation_code: row.try_get("validation_code")?,
                last_number: row.try_get("last_number")?,
                cash_vat: row.try_get("cash_vat")?,
                is_for_recovered: row.try_get("is_for_recovered")?,
                put_back: row.try_get("put_back")?,
                last_date: row.try_get("last_date")?,
            })
        };
        row.map(read).transpose()
    }

    /// Gives the day in which it was closed, if the copy lost this number of it.
    fn check(
        self,
        number: &DocumentNumber<'_>,
        sequence: i64,
        validation_code: &str,
        document: &Document,
    ) -> Result<String, OriginalError> {
        if self.kind != number.kind {
            return Err(OriginalError::WrongAtcud);
        }
        if self.is_for_recovered {
            return Err(OriginalError::WasRecoveredToo);
        }
        // Before the ATCUD, because someone may have created another one with the code of the one that was lost.
        let Some(put_back) = self.put_back else {
            return Err(OriginalError::OpenSeries);
        };
        // What refers to it says this number, so it has to be as the customer has it.
        if self.code != number.series {
            let name = format!("{} {}/{sequence}", self.kind, self.code);
            return Err(OriginalError::WrittenAs(name));
        }
        if self.validation_code != validation_code {
            return Err(OriginalError::WrongAtcud);
        }
        if sequence <= self.last_number {
            return Err(OriginalError::NotLost);
        }
        if self.cash_vat != document.cash_vat {
            return Err(OriginalError::OtherVatScheme);
        }
        match self.last_date {
            Some(last) if document.date < last => Err(OriginalError::DateBefore(last)),
            _ => Ok(put_back),
        }
    }
}

/// As the tables take it.
fn is_validation_code(code: &str) -> bool {
    (8..=50).contains(&code.len()) && code.bytes().all(|byte| byte.is_ascii_alphanumeric())
}

impl Original {
    /// The totals that the new document has, from the ones that its lines add up to.
    pub(crate) fn totals(&self, worked_out: &Totals) -> Result<Totals, OriginalError> {
        let gross = Some(cents(&self.gross)?);
        let vat_of_all = Some(cents(&self.vat)?);
        let other_total = || OriginalError::OtherTotal {
            vat: to_cents(worked_out.vat).to_string(),
            gross: worked_out.gross.to_string(),
        };
        let shown = to_cents(worked_out.vat);
        let adds_up_to_it = gross == Some(worked_out.gross) && vat_of_all == Some(shown);
        let Some(taxes) = &self.taxes else {
            return if adds_up_to_it {
                Ok(worked_out.clone())
            } else {
                Err(other_total())
            };
        };
        // Each rate of the lines, once.
        let mut found = Vec::with_capacity(taxes.len());
        for tax in &worked_out.taxes {
            let of_this = |it: &&DocumentTax| {
                it.tax_region == tax.tax_region.code()
                    && it.vat_category == tax.vat_category.code()
                    && parse_decimal(&it.vat_percent) == Some(tax.vat_percent)
            };
            let mut all = taxes.iter().filter(of_this);
            let (Some(one), None) = (all.next(), all.next()) else {
                return Err(OriginalError::OtherRates);
            };
            let (base, vat) = (cents(&one.base)?, cents(&one.vat)?);
            // More than rounding explains, such as a line that nobody copied.
            let apart = (base - tax.base).abs().max((vat - tax.vat).abs());
            if apart > TWO_CENTS {
                return Err(other_total());
            }
            found.push(TaxSummary { base, vat, ..*tax });
        }
        if found.len() != taxes.len() {
            return Err(OriginalError::OtherRates);
        }
        // Paper only shows cents. If it's the same up to there, the lines say the rest.
        let is_the_same = |(paper, exact): (&TaxSummary, &TaxSummary)| {
            (paper.base, paper.vat) == (to_cents(exact.base), to_cents(exact.vat))
        };
        if adds_up_to_it && found.iter().zip(&worked_out.taxes).all(is_the_same) {
            return Ok(worked_out.clone());
        }
        let net: Decimal = found.iter().map(|it| it.base).sum();
        let vat: Decimal = found.iter().map(|it| it.vat).sum();
        if gross != Some(net + vat) || vat_of_all != Some(vat) {
            return Err(OriginalError::DoesNotAddUp);
        }
        Ok(Totals {
            taxes: found,
            net,
            vat,
            gross: net + vat,
        })
    }
}

/// An amount as paper shows it. The tables want both decimal places, also if they are zeros.
fn cents(text: &str) -> Result<Decimal, OriginalError> {
    let amount = parse_decimal(text).filter(|it| it.scale() <= 2 && !it.is_sign_negative());
    let mut amount = amount.ok_or(OriginalError::InvalidAmount)?;
    amount.rescale(2);
    Ok(amount)
}

/// Leaves in the log what someone said of the original that this program can't check: that its series is new, and that its
/// totals aren't the ones that the lines add up to.
pub(crate) async fn log_original(
    tx: &mut PgConnection,
    original: &Original,
    document: &Document,
    is_known: bool,
    [worked_out, totals]: [&Totals; 2],
) -> Result<(), sqlx::Error> {
    let about = json!({
        "document_id": document.id, "number": original.number, "atcud": original.atcud,
    });
    if !is_known {
        let action = "confirmed a series that the copy doesn't know";
        log(tx, document, action, &about).await?;
    }
    if totals != worked_out {
        let of = json!({
            "gross": document.gross, "taxes": document.taxes, "worked_out": {
                "gross": worked_out.gross.to_string(), "taxes": DocumentTax::all(worked_out),
            },
        });
        let mut about = about;
        if let (Some(about), serde_json::Value::Object(of)) = (about.as_object_mut(), of) {
            about.extend(of);
        }
        log(tx, document, "confirmed the totals of a duplicate", &about).await?;
    }
    Ok(())
}

async fn log(
    tx: &mut PgConnection,
    document: &Document,
    action: &str,
    details: &serde_json::Value,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "insert into audit_log (company_id, user_code, action, details)
         values (current_company(), $1, $2, $3)",
    )
    .bind(&document.user_code)
    .bind(action)
    .bind(Json(details))
    .execute(tx)
    .await?;
    Ok(())
}

impl Issuer {
    /// Turns a draft into a document that takes the place of one that was lost. If it already did, gives that document.
    /// Only for administrators.
    pub async fn recover(&self, request: RecoverRequest<'_>) -> Result<Issued, IssueError> {
        let original = request.original;
        let shown = self.issue_or_recover(request.issue, Some(original)).await?;
        let issued = shown.issued;
        let document = &issued.document;
        // Someone may have issued the draft before.
        if document.recovers_number.as_ref() != Some(&original.number) {
            let number = document.document_number.clone();
            return Err(IssueError::Original(OriginalError::AlreadyIssued(number)));
        }
        Ok(issued)
    }
}

/// Whether one of these was recovered. Then whatever has its number has no sheet yet (`is_document_about_a_recovered_one`).
pub(crate) async fn has_recovered(
    tx: &mut PgConnection,
    documents: &[Uuid],
) -> Result<bool, sqlx::Error> {
    if documents.is_empty() {
        return Ok(false);
    }
    sqlx::query_scalar(
        "select exists (
             select from documents
             where company_id = current_company() and id = any($1) and recovers_number is not null
         )",
    )
    .bind(documents)
    .fetch_one(tx)
    .await
}
