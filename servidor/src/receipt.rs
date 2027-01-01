// SPDX-License-Identifier: AGPL-3.0-or-later
//! Receipts (`RG`): what was received for invoices and debit notes, and what the customer withheld.
//!
//! They are signed as invoices are, each one with the one before it in the series. Despacho n.º 8632/2014, 1.1,
//! leaves them out, but the AT answered that the rules are the same (docs/duvidas-at.md, 5.6). The hash of the
//! content, which is also in the log, finds what the signature doesn't cover.

use crate::access::{Session, begin_for, set_session};
use crate::cancel::{check_in_saft, check_original};
use crate::document::{Document, kind_of, sha256};
use crate::integrity::{
    self, Keys, Problem, name_of, of_series, snapshot, unless_changed, wrong_sheet,
};
use crate::issue::{
    FINAL_CONSUMER_NIF, IssueError, Issuer, LARGE_SALE_IN_CASH, Series, confirm, just_saved,
    log_confirmed, refuse, refuse_newer, refuse_to_save,
};
use crate::letters::{is_blank, missing_from_font};
use crate::mode::Mode;
use crate::paid::{has_cash, is_too_large_for_cash, withholds_income};
use crate::print::new_receipt_sheet;
use crate::problem::FieldProblem;
use crate::received::{ReceiptTotals, ShownReceipt};
use crate::recover::has_recovered;
use crate::rows::Rows;
use crate::saft::decimal;
use crate::sheet::{Facts, KeptSheet};
use crate::warning::DocumentWarning;
use crate::writing::begin_to_issue;
use open_fatura_motor::saft::{self, InvoiceStatus, InvoiceType, SaftError, StatusChange};
use open_fatura_motor::{
    Amounts, Decimal, DocumentNumber, LastDocument, NumberingError, QrError, QrFields,
    SignedFields, Warning, is_date, parse_decimal,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::Row;
use sqlx::postgres::{PgConnection, PgRow};
use sqlx::types::Json;
use std::collections::{BTreeSet, HashSet};
use std::{error, fmt};
use uuid::Uuid;

/// `PaymentType` in SAF-T for receipts outside the cash accounting scheme.
pub(crate) const RECEIPT: &str = "RG";
/// `PaymentMechanism` (Portaria n.º 302/2016, annex I, 4.4.4.10.1).
pub(crate) const MECHANISMS: [&str; 14] = [
    "CC", "CD", "CH", "CI", "CO", "CS", "DE", "LC", "MB", "NU", "OU", "PR", "TB", "TR",
];
/// `WithholdingTaxType` (4.4.4.16.1).
pub(crate) const WITHHOLDINGS: [&str; 3] = ["IRS", "IRC", STAMP_DUTY];

const STAMP_DUTY: &str = "IS";
/// As in the documents (docs/base-de-dados.md).
pub(crate) const LONGEST: usize = 2000;
/// How many receipts each query reads. Only one is in memory at a time.
const PAGE: i64 = 1000;

/// What someone writes in a receipt. There are no drafts of receipts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReceiptContent {
    pub series_id: Uuid,
    /// `None` for today, but only to ask. Issuing needs the one that [`ReceiptCheck`] showed.
    pub date: Option<String>,
    pub lines: Vec<ReceiptContentLine>,
    /// Empty if it's only for what was withheld (docs/duvidas-at.md, 5.14).
    pub payments: Vec<ReceiptContentPayment>,
    pub withholdings: Vec<ReceiptWithholding>,
    /// Whether it says that there was no withholding, as whoever makes use of the waiver has to do (Código
    /// do IRS, article 101-B(2)).
    pub waives_withholding: bool,
}

/// What came in for an invoice or a debit note, with the VAT. What was withheld is apart.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReceiptContentLine {
    pub document_id: Uuid,
    pub received: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReceiptContentPayment {
    /// The SAF-T code, such as `TB` for a bank transfer.
    pub mechanism: String,
    /// `None` for all that was received, but only to ask, and only if it's the only payment.
    pub amount: Option<String>,
    pub date: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReceiptPayment {
    /// The SAF-T code, such as `TB` for a bank transfer.
    pub mechanism: String,
    pub amount: String,
    pub date: String,
}

/// Tax that the customer kept, to hand it over to the state. It's withheld when the customer pays, and not
/// when the invoice is issued (Código do IRS, article 101(8)).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReceiptWithholding {
    /// One of the lines.
    pub document_id: Uuid,
    /// `IRS`, `IRC` or `IS`.
    pub kind: String,
    /// The law it's based on.
    pub description: String,
    pub amount: String,
}

/// A receipt as it was issued. The names are the ones in the database, and amounts are text, so that they
/// stay exact.
///
/// The content hash depends on the names, the order and the format of these fields. Never change them. A
/// new field has to be left out of the JSON in the receipts that don't have it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Receipt {
    pub company_id: Uuid,
    /// The one that whoever asked for it chose.
    pub id: Uuid,
    pub series_id: Uuid,
    pub number: u64,
    /// Such as `RG A/1`.
    pub document_number: String,
    pub atcud: String,
    pub date: String,
    /// Local time.
    pub system_entry_date: String,
    /// Seconds since 1970 (UTC).
    pub saved_at: i64,
    pub user_code: String,
    /// What the header shows. In training series it's who makes the program.
    pub issuer_nif: String,
    pub issuer_name: String,
    pub issuer_address: String,
    pub issuer_city: String,
    pub issuer_postal_code: String,
    /// `None` for a final consumer.
    pub customer_id: Option<Uuid>,
    pub customer_code: String,
    pub customer_nif: String,
    pub customer_name: String,
    pub customer_address: String,
    pub customer_city: String,
    pub customer_postal_code: String,
    pub customer_country: String,
    pub waives_withholding: bool,
    /// The sum of the lines, which is also the one of the payments and of the withholdings.
    pub total: String,
    pub lines: Vec<ReceiptLine>,
    pub payments: Vec<ReceiptPayment>,
    pub withholdings: Vec<ReceiptWithholding>,
    /// Four of its characters are printed. SAF-T has no place for it yet.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub signature: String,
    #[serde(skip_serializing_if = "is_zero")]
    pub key_version: u32,
    /// As in [`Document`](crate::Document).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sheet_hash: Option<String>,
    /// SHA-256 of everything above, in hexadecimal.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub content_hash: String,
}

#[allow(clippy::trivially_copy_pass_by_ref)]
fn is_zero(version: &u32) -> bool {
    *version == 0
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReceiptLine {
    pub document_id: Uuid,
    /// As it was printed, such as `FT A/1`.
    pub document_number: String,
    pub document_date: String,
    /// What was received and what was withheld.
    pub amount: String,
}

/// Why a receipt doesn't count any more. The hash is as in [`Receipt`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReceiptCancellation {
    pub company_id: Uuid,
    pub receipt_id: Uuid,
    /// Whoever cancelled it.
    pub user_code: String,
    /// Local time.
    pub system_entry_date: String,
    /// Seconds since 1970 (UTC).
    pub saved_at: i64,
    pub reason: String,
    /// SHA-256 of everything above, in hexadecimal.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub content_hash: String,
}

/// A receipt, and whether it still counts. Whoever shows or prints a cancelled one has to say that it's
/// cancelled (AT, frequently asked question 2764).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IssuedReceipt {
    pub receipt: Receipt,
    pub cancellation: Option<ReceiptCancellation>,
}

/// What to issue, and who asks for it.
#[derive(Debug, Clone, Copy)]
pub struct ReceiptRequest<'a> {
    pub company: Uuid,
    /// Of whoever issues it. The receipt gets their code.
    pub session: &'a Session,
    /// It's always the same for what was received once, so that asking twice doesn't give two receipts.
    pub receipt: Uuid,
    pub content: &'a ReceiptContent,
    /// [`ReceiptCheck::fingerprint`] of what they saw.
    pub seen: Option<&'a str>,
    /// The warnings that the user saw and accepted.
    pub confirmed: &'a [ReceiptWarning],
}

/// What is allowed, but may be a mistake.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReceiptWarning {
    /// The date is after today, and the series can't go back (Despacho n.º 8632/2014, 3.4.2).
    FutureDate,
    /// The clock is behind the last document (3.4.3).
    ClockBehind,
    /// Another receipt that still counts received the same for the same document, on the same day. Our choice.
    RepeatedReceipt,
    /// Cash in a sale of 3000 euros or more (Lei Geral Tributária, article 63-E).
    LargeSaleInCash,
}

/// Something that keeps a receipt from being issued.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReceiptProblem {
    pub code: ReceiptProblemCode,
    /// Such as `date` or `payments.amount`.
    pub field: &'static str,
    /// Which one of the list, from 1.
    pub line: Option<u16>,
    /// What was received in the lines in `DoesNotAddUp`, what is outstanding in `MoreThanOutstanding`, the first day
    /// possible in `DateBeforeLast` and `BeforeDocument`, and the characters in `CannotPrint`.
    pub value: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReceiptProblemCode {
    Required,
    Invalid,
    TooPrecise,
    TooLong,
    TooManyLines,
    CannotPrint,
    /// The company has no such document.
    NotFound,
    Zero,
    /// What is given back isn't a receipt.
    Negative,
    /// SAF-T files start in 2000.
    DateTooOld,
    /// Such as the end of a line, when it's pasted.
    InvalidCharacters,
    DoesNotAddUp,
    /// Something was withheld of a document that isn't in the lines.
    NotInReceipt,
    /// In stamp duty, SAF-T only takes the code of the item (Portaria n.º 302/2016, annex I, 4.4.4.16.2).
    NotAnItem,
    RepeatedDocument,
    /// Only invoices and debit notes.
    NotReceivable,
    /// An invoice-receipt was paid when it was issued. A receipt would be for the same money again.
    PaidWhenIssued,
    DocumentCancelled,
    OtherCustomer,
    /// The receipt would have to separate the VAT (Decreto-Lei n.º 71/2013, annex, article 6(3)).
    CashVat,
    /// Nobody knows if two final consumers are the same person.
    OneDocumentEach,
    NothingOutstanding,
    MoreThanOutstanding,
    PaymentAfterReceipt,
    /// A receipt is of what was already received, also when it has a date in the future.
    PaymentInFuture,
    BeforeDocument,
    DateBeforeLast,
    SeriesClosed,
    SeriesFull,
    /// It isn't a series of receipts.
    WrongSeries,
    /// The QR code can't have the customer of this invoice. An old one can have something that is refused today.
    Refused,
    /// This version of the program doesn't say who makes it. It isn't about any field, so that one is empty.
    NoProducer,
}

/// Why a receipt wasn't issued. No number was used.
#[derive(Debug)]
pub enum ReceiptError {
    /// There is already another one with this identifier, and it has something else.
    AlreadyIssued,
    /// What was outstanding isn't what someone saw. Two people may be writing down the same money.
    Changed,
    /// All that is wrong.
    Invalid(Vec<ReceiptProblem>),
    /// Someone has to confirm all of these. Ask again with them in `confirmed`.
    NeedsConfirmation {
        warnings: Vec<ReceiptWarning>,
        /// The lines of `RepeatedReceipt`, from 1.
        repeated: Vec<u16>,
    },
    Other(IssueError),
}

impl fmt::Display for ReceiptError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::AlreadyIssued => f.write_str("there is another receipt with this identifier"),
            Self::Changed => f.write_str("what is outstanding changed"),
            Self::Invalid(_) => f.write_str("the receipt has something wrong"),
            Self::NeedsConfirmation { .. } => f.write_str("the receipt needs confirmation"),
            Self::Other(error) => error.fmt(f),
        }
    }
}

impl error::Error for ReceiptError {}

impl<T: Into<IssueError>> From<T> for ReceiptError {
    fn from(error: T) -> Self {
        Self::Other(error.into())
    }
}

/// Which receipt to cancel, and who asks for it. The same as
/// [`CancelRequest`](crate::CancelRequest).
#[derive(Debug, Clone, Copy)]
pub struct CancelReceiptRequest<'a> {
    pub company: Uuid,
    /// Of an administrator of the company.
    pub session: &'a Session,
    pub receipt: Uuid,
    /// Up to 50 characters. It goes in SAF-T.
    pub reason: &'a str,
    /// Whether the user saw that someone already had the original, or says so.
    pub original_printed: bool,
    /// The user says that the original never got to the customer, or came back (docs/duvidas-at.md, 5.13). Only
    /// if there is one.
    pub original_recovered: bool,
    /// The warnings that the user saw and accepted.
    pub confirmed: &'a [DocumentWarning],
}

impl Receipt {
    pub(crate) fn totals(&self) -> ReceiptTotals {
        // It was checked when it was issued, and after reading it.
        let text = |sum: Option<Decimal>| euros(sum.unwrap_or_default());
        ReceiptTotals {
            total: self.total.clone(),
            received: text(sum(self.payments.iter().map(|it| &it.amount))),
            withheld: text(sum(self.withholdings.iter().map(|it| &it.amount))),
        }
    }

    pub(crate) fn hash(&self) -> String {
        let content = Self {
            content_hash: String::new(),
            ..self.clone()
        };
        sha256(&content)
    }

    /// The same fields as in an invoice. The total also has what was withheld, as `GrossTotal` does (Portaria
    /// n.º 302/2016, annex I, 4.4.4.15.3). `previous` is the signature of the one before it in the series.
    pub(crate) fn signed<'a>(&'a self, previous: Option<&'a str>) -> Option<SignedFields<'a>> {
        Some(SignedFields {
            date: &self.date,
            system_entry_date: &self.system_entry_date,
            number: &self.document_number,
            gross: parse_decimal(&self.total)?,
            previous_signature: previous,
        })
    }

    fn check_signature(&self, keys: &Keys, previous: Option<&str>) -> Result<(), Problem> {
        let name = &self.document_number;
        let fields = self.signed(previous);
        keys.check(name, self.key_version, fields, &self.signature)
    }
}

impl ReceiptCancellation {
    pub(crate) fn hash(&self) -> String {
        let content = Self {
            content_hash: String::new(),
            ..self.clone()
        };
        sha256(&content)
    }
}

/// A receipt as `issued_receipt_json` gives it.
#[derive(Deserialize)]
pub(crate) struct StoredReceipt {
    receipt: Value,
    previous_signature: Option<String>,
    logged: Option<String>,
    cancellation: Option<Value>,
    logged_cancellation: Option<String>,
}

impl StoredReceipt {
    /// Whether the receipt and its cancellation are as they were issued.
    pub(crate) fn check(self, keys: &Keys) -> Result<IssuedReceipt, Problem> {
        let (issued, previous) = self.read()?;
        issued.receipt.check_signature(keys, previous.as_deref())?;
        Ok(issued)
    }

    /// The same without the signature, which needs a key that may not be here, and with the signature of the
    /// receipt before this one. One that was changed may not even have the shape of a receipt.
    fn read(self) -> Result<(IssuedReceipt, Option<String>), Problem> {
        let name = self.receipt["document_number"].as_str().unwrap_or_default();
        let changed = |why: &str| Problem::Changed(format!("{name}: {why}"));
        let receipt = Receipt::deserialize(&self.receipt)
            .ok()
            .filter(|it| {
                it.hash() == it.content_hash && self.logged.as_ref() == Some(&it.content_hash)
            })
            .ok_or_else(|| changed("the receipt isn't the one that was issued"))?;
        let cancellation = match (self.cancellation, self.logged_cancellation) {
            (None, None) => None,
            (None, Some(_)) => return Err(changed("the cancellation is gone")),
            (Some(cancellation), logged) => Some(
                ReceiptCancellation::deserialize(cancellation)
                    .ok()
                    .filter(|it| {
                        it.hash() == it.content_hash && logged.as_ref() == Some(&it.content_hash)
                    })
                    .ok_or_else(|| changed("the cancellation isn't the one that was saved"))?,
            ),
        };
        let issued = IssuedReceipt {
            receipt,
            cancellation,
        };
        Ok((issued, self.previous_signature))
    }
}

/// Whether the receipts that settle something of these documents, or of the same debts, are intact. What is
/// outstanding comes from them.
pub(crate) async fn check_receipts_of(
    keys: &Keys,
    tx: &mut PgConnection,
    documents: &[Uuid],
) -> Result<Result<(), Problem>, sqlx::Error> {
    let mut result = Ok(());
    let receipts = sqlx::query(
        "select receipt_id, issued_receipt_json(receipt_id) as stored from (
             select distinct l.receipt_id from receipt_lines l
             where l.company_id = current_company() and l.document_id = any(array(
                 select d.id from unnest($1::uuid[]) as given(id), settled_together(given.id) d
             ))
         ) as related",
    )
    .bind(documents)
    .fetch(tx);
    let mut receipts = Rows::new(receipts);
    while let Some(row) = receipts.next().await? {
        let stored: Option<Json<StoredReceipt>> = row.try_get("stored")?;
        let checked = match stored {
            Some(Json(stored)) => stored.check(keys).map(drop),
            None => {
                let id: Uuid = row.try_get("receipt_id")?;
                Err(Problem::Changed(format!("the receipt {id} is gone")))
            }
        };
        match checked {
            Ok(()) => {}
            // Something that was changed matters more, and may come later.
            Err(Problem::UnknownKey(_)) => result = checked,
            Err(Problem::Changed(_)) => return Ok(checked),
        }
    }
    Ok(result)
}

/// Adds what was changed in the receipts of the company: the first problem of each series, and of the rest.
/// Each one is there as soon as it's found, because the next query can fail.
pub(crate) async fn changed_receipts(
    keys: &Keys,
    tx: &mut PgConnection,
    found: &mut integrity::Found,
) -> Result<(), sqlx::Error> {
    let read = check_series(keys, tx, found).await;
    found.go_on(tx, "the series of receipts", read).await?;
    // What the sequence of a series doesn't show. The notes don't count, or giving something back after it
    // was paid would stop the company.
    for (what, sql) in [
        (
            "receipts that are gone, or without a series",
            "select count(*) from (
                 select receipt_id as id from receipt_lines where company_id = current_company()
                 union
                 select receipt_id from receipt_payments where company_id = current_company()
                 union
                 select receipt_id from receipt_withholdings where company_id = current_company()
                 union
                 select receipt_id from receipt_cancellations where company_id = current_company()
                 union
                 select document_id from audit_log
                 where company_id = current_company()
                     and action in ('issued a receipt', 'cancelled a receipt')
                 union
                 select id from receipts where company_id = current_company()
             ) known
             where not exists (
                 select from receipts r
                     join series s on s.company_id = current_company() and s.id = r.series_id
                 where r.company_id = current_company() and r.id = known.id and s.kind = 'RG'
             )",
        ),
        (
            "documents that receipts settle and that are gone, or have more than their total",
            "select count(*) from (
                 select l.document_id, sum(l.amount) as settled from receipt_lines l
                 where l.company_id = current_company() and not exists (
                     select from receipt_cancellations c
                     where c.company_id = current_company() and c.receipt_id = l.receipt_id
                 )
                 group by l.document_id
             ) settled
             where not exists (
                 select from documents d
                 where d.company_id = current_company() and d.id = settled.document_id
                     and d.gross >= settled.settled
             )",
        ),
    ] {
        let count = sqlx::query_scalar(sql).fetch_one(&mut *tx).await;
        let looked = count.map(|count: i64| (count > 0).then(|| format!("{what}: {count}")));
        found.add(tx, what, looked).await?;
    }
    Ok(())
}

/// Goes through every receipt of every series.
async fn check_series(
    keys: &Keys,
    tx: &mut PgConnection,
    found: &mut integrity::Found,
) -> Result<(), sqlx::Error> {
    // The code of the AT isn't signed, but every receipt has it.
    let series = sqlx::query(
        "select s.id, s.kind, s.code, s.training, s.certificate, s.last_number, r.last_receipt, r.receipts, r.of_another,
             s.last_saved_at is not distinct from r.last_saved_at as same_time
         from series s cross join lateral (
             select coalesce(max(number), 0) as last_receipt, count(*) as receipts,
                 max(saved_at) filter (where number = s.last_number) as last_saved_at,
                 count(*) filter (
                     where atcud is distinct from s.validation_code || '-' || number
                 ) as of_another
             from receipts where company_id = current_company() and series_id = s.id
         ) r
         where s.company_id = current_company() and s.kind = 'RG'
         order by s.id",
    )
    .fetch_all(&mut *tx)
    .await?;
    for series in &series {
        let name = name_of(series);
        let looked = changed_receipt(keys, tx, found, series).await;
        found.add(tx, &name, looked).await?;
    }
    Ok(())
}

/// The first receipt of a series that was changed, or that is missing.
async fn changed_receipt(
    keys: &Keys,
    tx: &mut PgConnection,
    found: &mut integrity::Found,
    series: &PgRow,
) -> Result<Option<String>, sqlx::Error> {
    let id: Uuid = series.try_get("id")?;
    let code: &str = series.try_get("code")?;
    let last_number: i64 = series.try_get("last_number")?;
    let last_receipt: i64 = series.try_get("last_receipt")?;
    // Also finds the ones missing from the end, and the ones that nobody counted.
    if last_receipt != last_number {
        return Ok(Some(format!(
            "the series {RECEIPT} {code} is at {last_number}, but its last receipt is {last_receipt}"
        )));
    }
    let of = of_series(series)?;
    let (mut after, mut unknown) = (0, BTreeSet::new());
    while after < last_number {
        let page = sqlx::query_as(
            "select issued_receipt_json(r.id), s.sheet from receipts r
                 left join receipt_sheets s
                     on s.company_id = current_company() and s.receipt_id = r.id
             where r.company_id = current_company() and r.series_id = $1
                 and r.number > $2 and r.number <= $2 + $3
             order by r.number limit all",
        )
        .bind(id)
        .bind(after)
        .bind(PAGE)
        .fetch(&mut *tx);
        let mut page = Rows::new(page);
        let mut number = after;
        while let Some((Json(stored), sheet)) = page.next().await? {
            let (stored, sheet): (StoredReceipt, Option<String>) = (stored, sheet);
            number += 1;
            let (receipt, previous) = match stored.read() {
                Ok((issued, previous)) => (issued.receipt, previous),
                Err(Problem::Changed(what)) => return Ok(Some(what)),
                Err(Problem::UnknownKey(_)) => continue,
            };
            let expected = format!("{RECEIPT} {code}/{number}");
            if receipt.document_number != expected {
                let found = receipt.document_number;
                return Ok(Some(format!(
                    "{expected} should be there, but it's {found}"
                )));
            }
            if !receipt.adds_up() {
                return Ok(Some(format!("{expected}: it doesn't add up")));
            }
            // The last thing, because without the key the rest can still show that something was changed.
            match receipt.check_signature(keys, previous.as_deref()) {
                Ok(()) => {
                    let facts = Facts::of_receipt(&receipt, of);
                    if let Some(why) = wrong_sheet(&expected, sheet, &facts) {
                        return Ok(Some(why));
                    }
                }
                Err(Problem::Changed(what)) => return Ok(Some(what)),
                Err(Problem::UnknownKey(version)) => {
                    if unknown.insert(version) {
                        found.unknown_keys.push((version, expected));
                    }
                }
            }
        }
        after += PAGE;
        if number < after.min(last_number) {
            return Ok(Some(format!(
                "the series {RECEIPT} {code} has receipts missing after {number}"
            )));
        }
    }
    // As many as the last number, so the series has nothing besides the ones that were read.
    let receipts: i64 = series.try_get("receipts")?;
    if receipts != last_number {
        return Ok(Some(format!(
            "the series {RECEIPT} {code} is at {last_number}, but it has {receipts} receipts"
        )));
    }
    let of_another: i64 = series.try_get("of_another")?;
    if of_another > 0 {
        return Ok(Some(format!(
            "{of_another} receipts of the series {RECEIPT} {code} don't have its code from the AT"
        )));
    }
    // Whoever issues next compares the clock with this time.
    let same_time: bool = series.try_get("same_time")?;
    Ok((!same_time)
        .then(|| format!("the series {RECEIPT} {code} doesn't have the time of its last receipt")))
}

impl Receipt {
    fn adds_up(&self) -> bool {
        let lines = sum(self.lines.iter().map(|it| &it.amount));
        let payments = self.payments.iter().map(|it| &it.amount);
        let settled = sum(payments.chain(self.withholdings.iter().map(|it| &it.amount)));
        // `None` if one of them is more than its line, or of none.
        let received = self.lines.iter().map(|it| self.received(it));
        lines.is_some()
            && lines == settled
            && lines == parse_decimal(&self.total)
            && received.into_iter().all(|it| it.is_some())
            && self.withholdings.iter().all(|it| {
                self.lines
                    .iter()
                    .any(|line| line.document_id == it.document_id)
            })
    }

    /// What came in for the document of a line, without what was withheld.
    fn received(&self, line: &ReceiptLine) -> Option<Decimal> {
        let received = parse_decimal(&line.amount)?
            .checked_sub(withheld_of(&self.withholdings, line.document_id)?)?;
        (received >= Decimal::ZERO).then_some(received)
    }

    /// Whether this is what was asked for. Without a date, it's the one that the receipt has, even on
    /// another day.
    fn is_from(&self, content: &ReceiptContent) -> bool {
        let same = |one: &str, other: &str| {
            parse_decimal(one).is_some_and(|one| Some(one) == parse_decimal(other))
        };
        self.series_id == content.series_id
            && content.date.as_ref().is_none_or(|date| *date == self.date)
            && self.waives_withholding == content.waives_withholding
            && self.lines.len() == content.lines.len()
            && self.payments.len() == content.payments.len()
            && self.withholdings.len() == content.withholdings.len()
            && self.lines.iter().zip(&content.lines).all(|(one, other)| {
                one.document_id == other.document_id
                    && self
                        .received(one)
                        .is_some_and(|it| Some(it) == parse_decimal(&other.received))
            })
            && self
                .payments
                .iter()
                .zip(&content.payments)
                .all(|(one, other)| {
                    one.mechanism == other.mechanism
                        && one.date == other.date
                        && other
                            .amount
                            .as_ref()
                            .is_none_or(|other| same(&one.amount, other))
                })
            && self
                .withholdings
                .iter()
                .zip(&content.withholdings)
                .all(|(one, other)| {
                    one.document_id == other.document_id
                        && one.kind == other.kind
                        && one.description == other.description
                        && same(&one.amount, &other.amount)
                })
    }

    /// The customer, as SAF-T takes it.
    pub(crate) fn customer(&self) -> saft::Customer<'_> {
        saft::Customer {
            id: &self.customer_code,
            tax_id: &self.customer_nif,
            name: &self.customer_name,
            address: saft::Address {
                detail: &self.customer_address,
                city: &self.customer_city,
                postal_code: &self.customer_postal_code,
                country: &self.customer_country,
            },
            // It isn't in any document. The file gets it from the record.
            email: None,
            self_billing: false,
        }
    }

    /// Gives `then` the receipt as SAF-T has it. It borrows from too many places to be returned.
    pub(crate) fn with_saft<T>(
        &self,
        cancellation: Option<&ReceiptCancellation>,
        then: impl FnOnce(&saft::Receipt<'_>) -> Result<T, SaftError>,
    ) -> Result<T, SaftError> {
        let mut lines = Vec::with_capacity(self.lines.len());
        for line in &self.lines {
            let kind = kind_of(&line.document_number);
            lines.push(saft::ReceiptLine {
                document: &line.document_number,
                document_kind: Some(kind.ok_or(SaftError::InvalidField("OriginatingON"))?),
                document_date: &line.document_date,
                amount: decimal(&line.amount, "CreditAmount")?,
            });
        }
        let payments = payments_in_saft(&self.payments)?;
        let withholdings = self.withholdings_in_saft()?;
        then(&saft::Receipt {
            number: &self.document_number,
            atcud: &self.atcud,
            // As in the invoices (AT, frequently asked question 2763).
            status: match cancellation {
                None => StatusChange {
                    status: InvoiceStatus::Normal,
                    date: &self.system_entry_date,
                    reason: None,
                    user: &self.user_code,
                },
                Some(cancellation) => StatusChange {
                    status: InvoiceStatus::Cancelled,
                    date: &cancellation.system_entry_date,
                    reason: Some(&cancellation.reason),
                    user: &cancellation.user_code,
                },
            },
            date: &self.date,
            user: &self.user_code,
            system_entry_date: &self.system_entry_date,
            customer_id: &self.customer_code,
            separate_vat: false,
            lines: &lines,
            payments: &payments,
            withholdings: &withholdings,
        })
    }

    /// SAF-T only has the tax, the law and the amount (Portaria n.º 302/2016, annex I, 4.4.4.16), and not which
    /// document each one is of. So there is one for each law.
    fn withholdings_in_saft(&self) -> Result<Vec<saft::Withholding<'_>>, SaftError> {
        let all = self.withholdings.iter();
        withholdings_in_saft(all.map(|it| (&*it.kind, &*it.description, &*it.amount)))
    }

    /// Whether SAF-T and the QR code can have it. Afterwards it can't be corrected.
    fn check(&self, mode: Mode) -> Result<(), IssueError> {
        self.with_saft(None, |receipt| receipt.check())?;
        self.qr_message(mode).map(drop)
    }

    /// The text inside its QR code. Before it's signed, it only says whether it can have one.
    pub(crate) fn qr_message(&self, mode: Mode) -> Result<String, IssueError> {
        let withheld = self.withholdings.iter().map(|it| &it.amount);
        QrFields {
            issuer_nif: &self.issuer_nif,
            customer_tax_id: &self.customer_nif,
            customer_country: &self.customer_country,
            // Any signature fits, so this doesn't need the one that comes later.
            document_type: RECEIPT,
            status: InvoiceStatus::Normal.code(),
            date: &self.date,
            number: &self.document_number,
            atcud: &self.atcud,
            amounts: Amounts::WithoutVat(decimal(&self.total, "GrossTotal")?),
            stamp_duty: Decimal::ZERO,
            withheld: sum(withheld).ok_or(SaftError::InvalidField("WithholdingTaxAmount"))?,
            signature: (!self.signature.is_empty()).then_some(&*self.signature),
            certificate: mode.certificate(),
            other: None,
        }
        .message()
        .map_err(IssueError::Qr)
    }
}

impl Document {
    pub(crate) fn withholdings_in_saft(&self) -> Result<Vec<saft::Withholding<'_>>, SaftError> {
        let all = self.withholdings.iter();
        withholdings_in_saft(all.map(|it| (&*it.kind, &*it.description, &*it.amount)))
    }
}

/// One for each law, from the kind, the law and the amount of each.
fn withholdings_in_saft<'a>(
    withholdings: impl Iterator<Item = (&'a str, &'a str, &'a str)>,
) -> Result<Vec<saft::Withholding<'a>>, SaftError> {
    const FIELD: &str = "WithholdingTaxAmount";
    let mut all: Vec<saft::Withholding<'_>> = Vec::new();
    for (kind, description, amount) in withholdings {
        let amount = decimal(amount, FIELD)?;
        let mut others = all.iter_mut();
        match others.find(|it| (it.kind, it.description) == (kind, description)) {
            Some(same) => {
                let sum = same.amount.checked_add(amount);
                same.amount = sum.ok_or(SaftError::InvalidField(FIELD))?;
            }
            None => all.push(saft::Withholding {
                kind,
                description,
                amount,
            }),
        }
    }
    Ok(all)
}

/// The payments, as SAF-T takes them.
pub(crate) fn payments_in_saft(
    payments: &[ReceiptPayment],
) -> Result<Vec<saft::Payment<'_>>, SaftError> {
    let mut all = Vec::with_capacity(payments.len());
    for it in payments {
        all.push(saft::Payment {
            mechanism: &it.mechanism,
            amount: decimal(&it.amount, "PaymentAmount")?,
            date: &it.date,
        });
    }
    Ok(all)
}

/// What was withheld of one document. `None` if one of the amounts isn't a number.
fn withheld_of(withholdings: &[ReceiptWithholding], document: Uuid) -> Option<Decimal> {
    let of_this = withholdings.iter().filter(|it| it.document_id == document);
    sum(of_this.map(|it| &it.amount))
}

/// `None` if one of them isn't a number, or if it's too much for one.
pub(crate) fn sum<'a>(amounts: impl Iterator<Item = &'a String>) -> Option<Decimal> {
    amounts
        .into_iter()
        .try_fold(Decimal::ZERO, |sum, it| sum.checked_add(parse_decimal(it)?))
}

/// An amount in euros and cents, always written in the same way.
pub(crate) fn cents(text: &str) -> Result<Decimal, ReceiptProblemCode> {
    match cents_or_none(text) {
        Ok(amount) if amount.is_zero() => Err(ReceiptProblemCode::Zero),
        result => result,
    }
}

/// The same, or zero.
fn cents_or_none(text: &str) -> Result<Decimal, ReceiptProblemCode> {
    let amount = parse_decimal(text).ok_or(ReceiptProblemCode::Invalid)?;
    if amount < Decimal::ZERO {
        return Err(ReceiptProblemCode::Negative);
    }
    let mut amount = amount.normalize();
    if amount.scale() > 2 {
        return Err(ReceiptProblemCode::TooPrecise);
    }
    amount.rescale(2);
    // One that is too large has no room for them.
    if amount.scale() == 2 {
        Ok(amount)
    } else {
        Err(ReceiptProblemCode::Invalid)
    }
}

/// Whether it's written as the items of the table of stamp duty, such as `22.2`. It doesn't say if there is one, because
/// the table changes. The longest ones have three parts, as `17.3.4`. It takes four, because there was one until 2010.
pub(crate) fn is_item(text: &str) -> bool {
    let is_part = |part: &str| {
        (1..=2).contains(&part.len())
            && !part.starts_with('0')
            && part.bytes().all(|byte| byte.is_ascii_digit())
    };
    text.split('.').count() <= 4 && text.split('.').all(is_part)
}

/// What is wrong with the law that something was withheld by, and what has to be mentioned.
pub(crate) fn wrong_law(kind: &str, text: &str) -> Option<(ReceiptProblemCode, Option<String>)> {
    use ReceiptProblemCode as Code;
    let missing = missing_from_font(text);
    if text.is_empty() || is_blank(text) {
        Some((Code::Required, None))
    } else if text.chars().any(char::is_control) {
        Some((Code::InvalidCharacters, None))
    } else if !missing.is_empty() {
        Some((Code::CannotPrint, Some(missing)))
    } else if text.chars().count() > 60 {
        Some((Code::TooLong, None))
    } else if kind == STAMP_DUTY && !is_item(text) {
        Some((Code::NotAnItem, None))
    } else {
        None
    }
}

/// What is wrong with a date, by itself.
pub(crate) fn wrong_date(text: &str) -> Option<ReceiptProblemCode> {
    if !is_date(text) {
        Some(ReceiptProblemCode::Invalid)
    } else if text < "2000-01-01" {
        Some(ReceiptProblemCode::DateTooOld)
    } else {
        None
    }
}

/// A document that a receipt settles, as it is after locking it.
#[derive(Deserialize)]
struct Settled {
    id: Uuid,
    number: i64,
    document_number: String,
    date: String,
    cash_vat: bool,
    /// When it was issued or, in a debit note, when its invoice was. A note only repeats the customer of the
    /// invoice.
    issued_at: Option<i64>,
    /// When something that it depends on was last saved, such as a note of its invoice or a receipt.
    saved_at: Option<i64>,
    customer_id: Option<Uuid>,
    customer_code: String,
    customer_nif: String,
    customer_name: String,
    customer_address: String,
    customer_city: String,
    customer_postal_code: String,
    customer_country: String,
    is_cancelled: bool,
    /// The receipts and the notes that count for what is outstanding.
    counted: Vec<Uuid>,
    outstanding: String,
}

impl Settled {
    async fn read(tx: &mut PgConnection, documents: &[Uuid]) -> Result<Vec<Self>, sqlx::Error> {
        let found: Vec<Json<Self>> = sqlx::query_scalar(
            "select to_jsonb(d) || jsonb_build_object(
                 'issued_at', (
                     select epoch(i.saved_at) from documents i
                     where i.company_id = current_company() and i.id = (select invoice_of(d.id))
                 ),
                 'saved_at', greatest(last_saved_at(invoice_of(d.id)), (
                     select max(last_settled_at(s.id)) from settled_together(d.id) s
                 )),
                 'is_cancelled', exists (
                     select from cancellations c
                     where c.company_id = current_company() and c.document_id = d.id
                 ),
                 -- With the invoice apart, or Postgres would read every document of the company.
                 'counted', array(
                     select l.receipt_id from settled_together(d.id) s, active_receipt_lines(s.id) l
                     union
                     select n.id from active_notes((select invoice_of(d.id))) n
                     order by 1
                 ),
                 'outstanding', b.outstanding::text
             )
             from documents d, document_balance(d.id) b
             where d.company_id = current_company() and d.id = any($1)",
        )
        .bind(documents)
        .fetch_all(tx)
        .await?;
        Ok(found.into_iter().map(|Json(it)| it).collect())
    }

    /// Only the kinds that someone pays afterwards.
    fn kind(&self) -> Option<InvoiceType> {
        [InvoiceType::Invoice, InvoiceType::DebitNote]
            .into_iter()
            .find(|kind| {
                self.document_number
                    .starts_with(&format!("{} ", kind.code()))
            })
    }
}

/// What was outstanding in each document of a receipt, and what counted for it, one by one. If something was cancelled
/// and another one just like it took its place, the amounts are the same, and the time can be too if the clock was ahead.
fn fingerprint(content: &ReceiptContent, documents: &[Settled]) -> String {
    let seen = |line: &ReceiptContentLine| {
        let document = documents.iter().find(|it| it.id == line.document_id);
        (
            line.document_id,
            document.map(|it| (&*it.outstanding, it.is_cancelled, &it.counted)),
        )
    };
    sha256(&content.lines.iter().map(seen).collect::<Vec<_>>())
}

/// What a line settles, as far as it's known.
#[derive(Default)]
struct Line {
    received: Option<Decimal>,
    settled: Option<Decimal>,
    /// After this receipt.
    outstanding: Option<Decimal>,
}

/// What was received and what was withheld, only the amounts that are right.
struct Money {
    payments: Vec<Decimal>,
    withheld: Vec<Decimal>,
}

/// What was found so far.
#[derive(Default)]
struct Found(Vec<ReceiptProblem>);

impl Found {
    fn add(&mut self, code: ReceiptProblemCode, field: &'static str, line: Option<u16>) {
        self.with(code, field, line, None);
    }

    fn with(
        &mut self,
        code: ReceiptProblemCode,
        field: &'static str,
        line: Option<u16>,
        value: Option<String>,
    ) {
        self.0.push(ReceiptProblem {
            code,
            field,
            line,
            value,
        });
    }

    /// The amount of a line, if it's right.
    fn amount(&mut self, text: &str, field: &'static str, line: u16) -> Option<Decimal> {
        cents(text)
            .map_err(|code| self.add(code, field, Some(line)))
            .ok()
    }

    /// What each line settles. `date` is the one of the receipt, if it has one that exists.
    fn lines(
        &mut self,
        content: &ReceiptContent,
        documents: &[Settled],
        date: Option<&str>,
    ) -> Vec<Line> {
        use ReceiptProblemCode as Code;
        if content.lines.is_empty() {
            self.add(Code::Required, "lines", None);
        }
        let mut lines = Vec::with_capacity(content.lines.len());
        let mut seen = HashSet::new();
        let mut first: Option<&Settled> = None;
        for (number, line) in (1..).zip(&content.lines) {
            let document = documents.iter().find(|it| it.id == line.document_id);
            let field = "lines.document_id";
            let mut outstanding = None;
            if !seen.insert(line.document_id) {
                self.add(Code::RepeatedDocument, field, Some(number));
            } else if let Some(document) = document {
                let of_other = first.is_some_and(|it| it.customer_id != document.customer_id);
                let code = if document.document_number.starts_with("FR ") {
                    Some(Code::PaidWhenIssued)
                } else if document.kind().is_none() {
                    Some(Code::NotReceivable)
                } else if document.is_cancelled {
                    Some(Code::DocumentCancelled)
                } else if document.cash_vat {
                    Some(Code::CashVat)
                } else if of_other {
                    Some(Code::OtherCustomer)
                } else if first.is_some() && document.customer_id.is_none() {
                    Some(Code::OneDocumentEach)
                } else {
                    let left = parse_decimal(&document.outstanding).unwrap_or_default();
                    outstanding = Some(left).filter(|left| !left.is_zero());
                    outstanding.is_none().then_some(Code::NothingOutstanding)
                };
                if let Some(code) = code {
                    self.add(code, field, Some(number));
                }
                if document.kind().is_some() {
                    first = first.or(Some(document));
                }
                if date.is_some_and(|date| date < &*document.date) {
                    let value = Some(document.date.clone());
                    self.with(Code::BeforeDocument, field, Some(number), value);
                }
            } else {
                self.add(Code::NotFound, field, Some(number));
            }
            let field = "lines.received";
            let received = cents_or_none(&line.received);
            let received = received.map_err(|code| self.add(code, field, Some(number)));
            let received = received.ok();
            // If one of these is wrong, it's told next to it.
            let of_this = content.withholdings.iter();
            let mut of_this = of_this.filter(|it| it.document_id == line.document_id);
            let withheld = of_this.try_fold(Decimal::ZERO, |sum, it| {
                sum.checked_add(cents(&it.amount).ok()?)
            });
            let settled = received.zip(withheld);
            let settled = settled.and_then(|(received, withheld)| received.checked_add(withheld));
            if settled.is_some_and(|it| it.is_zero()) {
                self.add(Code::Zero, field, Some(number));
            }
            let settled = settled.filter(|it| !it.is_zero());
            let left = outstanding
                .zip(settled)
                .map(|(before, settled): (Decimal, Decimal)| before - settled);
            if left.is_some_and(|left| left < Decimal::ZERO) {
                let value = outstanding.map(|it| it.to_string());
                self.with(Code::MoreThanOutstanding, field, Some(number), value);
            }
            lines.push(Line {
                received,
                settled,
                outstanding: left.filter(|left| *left >= Decimal::ZERO),
            });
        }
        lines
    }

    /// What was received and what was withheld. `received` is what the lines add up to, if they are right.
    fn money(
        &mut self,
        content: &ReceiptContent,
        received: Option<Decimal>,
        date: Option<&str>,
        today: &str,
    ) -> Money {
        use ReceiptProblemCode as Code;
        let (mut payments, mut withheld_amounts) = (Vec::new(), Vec::new());
        for (number, payment) in (1..).zip(&content.payments) {
            if !MECHANISMS.contains(&&*payment.mechanism) {
                self.add(Code::Invalid, "payments.mechanism", Some(number));
            }
            let field = "payments.amount";
            payments.extend(match (&payment.amount, received) {
                (Some(amount), _) => self.amount(amount, field, number),
                // Nobody knows how much is of each one.
                (None, _) if content.payments.len() > 1 => {
                    self.add(Code::Required, field, Some(number));
                    None
                }
                (None, Some(received)) if received.is_zero() => {
                    self.add(Code::Zero, field, Some(number));
                    None
                }
                (None, received) => received,
            });
            if let Some(code) = wrong_date(&payment.date) {
                self.add(code, "payments.date", Some(number));
            } else if &*payment.date > today {
                self.add(Code::PaymentInFuture, "payments.date", Some(number));
            } else if date.is_some_and(|date| &*payment.date > date) {
                self.add(Code::PaymentAfterReceipt, "payments.date", Some(number));
            }
        }
        for (number, withheld) in (1..).zip(&content.withholdings) {
            let mut lines = content.lines.iter();
            if !lines.any(|it| it.document_id == withheld.document_id) {
                self.add(Code::NotInReceipt, "withholdings.document_id", Some(number));
            }
            if !WITHHOLDINGS.contains(&&*withheld.kind) {
                self.add(Code::Invalid, "withholdings.kind", Some(number));
            }
            if let Some((code, value)) = wrong_law(&withheld.kind, &withheld.description) {
                self.with(code, "withholdings.description", Some(number), value);
            }
            withheld_amounts.extend(self.amount(&withheld.amount, "withholdings.amount", number));
        }
        Money {
            payments,
            withheld: withheld_amounts,
        }
    }
}

async fn series_kind(tx: &mut PgConnection, series: Uuid) -> Result<Option<String>, sqlx::Error> {
    let kind = "select kind from series where company_id = current_company() and id = $1";
    let kind = sqlx::query_scalar(kind).bind(series);
    kind.fetch_optional(tx).await
}

/// Always with cents.
fn euros(mut amount: Decimal) -> String {
    amount.rescale(2);
    amount.to_string()
}

fn total(amounts: &[Decimal]) -> Option<Decimal> {
    let mut amounts = amounts.iter();
    amounts.try_fold(Decimal::ZERO, |sum, it| sum.checked_add(*it))
}

/// What a receipt would have, and everything that keeps it from being issued.
pub(crate) struct Review {
    fingerprint: String,
    /// What each line settles, and what would still be outstanding.
    lines: Vec<Line>,
    /// `None` while the one that was asked for isn't a date.
    date: Option<String>,
    /// `None` while they can't be added up.
    totals: Option<ReceiptTotals>,
    problems: Vec<ReceiptProblem>,
    clock: Vec<Warning>,
    /// The lines, from 1, that another receipt already has.
    repeated: Vec<u16>,
    /// Whether a part is in cash, and one of the sales is too large for that.
    is_large_in_cash: bool,
    /// Of the last receipt in the series.
    previous_signature: Option<String>,
    /// Without its signature and its hashes, and what the documents of its series are. `None` if there are problems.
    receipt: Option<(Receipt, Mode)>,
}

impl Review {
    /// The ones that someone has to confirm.
    fn warnings(&self) -> Vec<ReceiptWarning> {
        let clock = self.clock.iter().map(|warning| match warning {
            Warning::FutureDate => ReceiptWarning::FutureDate,
            Warning::ClockBehind => ReceiptWarning::ClockBehind,
        });
        let repeated = (!self.repeated.is_empty()).then_some(ReceiptWarning::RepeatedReceipt);
        let large = self
            .is_large_in_cash
            .then_some(ReceiptWarning::LargeSaleInCash);
        clock.chain(repeated).chain(large).collect()
    }
}

impl ReceiptContent {
    /// Whether each payment has a day that exists.
    fn has_days(&self) -> bool {
        self.payments
            .iter()
            .all(|it| wrong_date(&it.date).is_none())
    }

    fn too_long(&self) -> Option<ReceiptProblem> {
        let sizes = [
            self.lines.len(),
            self.payments.len(),
            self.withholdings.len(),
        ];
        let is_too_long = sizes.into_iter().any(|it| it > LONGEST);
        is_too_long.then_some(ReceiptProblem {
            code: ReceiptProblemCode::TooManyLines,
            field: "lines",
            line: None,
            value: None,
        })
    }
}

/// What would happen if a receipt was issued now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReceiptCheck {
    /// Of what was outstanding in each document, for [`ReceiptRequest::seen`].
    pub fingerprint: String,
    /// The date that it would have. `None` while the one that was asked for isn't valid.
    pub date: Option<String>,
    /// Everything that keeps it from being issued. If it's empty, issuing only needs what is in `to_confirm`.
    pub problems: Vec<ReceiptProblem>,
    pub to_confirm: Vec<ReceiptWarning>,
    /// The lines of `RepeatedReceipt`, from 1.
    pub repeated: Vec<u16>,
    /// It has income tax withheld, and the words that waive it. Nobody has to confirm it: a part can be the
    /// reimbursement of expenses (Código do IRS, article 101-B(1)(b)).
    pub withheld_and_waived: bool,
    /// The ones that were asked for, in the same order.
    pub lines: Vec<ReceiptCheckLine>,
    /// `None` while they can't be calculated.
    pub totals: Option<ReceiptTotals>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReceiptCheckLine {
    pub document_id: Uuid,
    /// What was received and what was withheld. `None` while it can't be calculated.
    pub settled: Option<String>,
    /// What would still be outstanding. `None` also if it's more than there is.
    pub outstanding_after: Option<String>,
}

impl Issuer {
    /// What is wrong with a receipt, and what someone has to confirm. Nothing is saved and nobody waits for it.
    /// Anyone in the company can ask, also whoever only reads.
    ///
    /// Issuing goes through the same `examine`, so what passes here is issued, unless something
    /// changes in between. A receipt with this identifier that was already issued is
    /// [`AlreadyIssued`](ReceiptError::AlreadyIssued), whatever it has.
    pub async fn check_receipt(
        &self,
        company: Uuid,
        session: &Session,
        receipt: Uuid,
        content: &ReceiptContent,
    ) -> Result<ReceiptCheck, ReceiptError> {
        // All of it from the same moment. Someone can issue another receipt in the meantime, and one half from
        // before and the other from after would look like a change, and stop the company.
        let mut tx = snapshot(&self.pool, company).await?;
        set_session(&mut tx, session).await?;
        if let Some(problem) = content.too_long() {
            return Ok(ReceiptCheck {
                fingerprint: String::new(),
                date: None,
                problems: vec![problem],
                to_confirm: Vec::new(),
                repeated: Vec::new(),
                withheld_and_waived: false,
                lines: Vec::new(),
                totals: None,
            });
        }
        let is_issued = "select exists (
            select from receipts where company_id = current_company() and id = $1
        )";
        if sqlx::query_scalar(is_issued)
            .bind(receipt)
            .fetch_one(&mut *tx)
            .await?
        {
            return Err(ReceiptError::AlreadyIssued);
        }
        let kind = series_kind(&mut tx, content.series_id).await?;
        let series = match kind.as_deref() {
            Some(RECEIPT) => Some(Series::read(&mut tx, content.series_id).await?),
            _ => None,
        };
        let review = self.examine(&mut tx, company, receipt, content, series, kind.is_some());
        let review = match review.await? {
            Ok(review) => review,
            Err(problem) => {
                // The other one can't save anything.
                drop(tx);
                let tx = begin_for(&self.pool, company, session).await?;
                return Err(refuse_to_save(tx, company, problem).await?.into());
            }
        };
        let line = |(asked, line): (&ReceiptContentLine, &Line)| ReceiptCheckLine {
            document_id: asked.document_id,
            settled: line.settled.map(euros),
            outstanding_after: line.outstanding.map(euros),
        };
        let withheld = content.withholdings.iter().map(|it| &*it.kind);
        Ok(ReceiptCheck {
            withheld_and_waived: content.waives_withholding && withholds_income(withheld),
            lines: content.lines.iter().zip(&review.lines).map(line).collect(),
            fingerprint: review.fingerprint.clone(),
            to_confirm: review.warnings(),
            date: review.date,
            problems: review.problems,
            repeated: review.repeated,
            totals: review.totals,
        })
    }

    /// Everything about a receipt that isn't issued yet. `series` is `None` if it isn't one of receipts, and
    /// `exists` says whether there is one at all. The outer error is of whoever asks, and the inner one is
    /// something that was changed.
    async fn examine(
        &self,
        tx: &mut PgConnection,
        company: Uuid,
        id: Uuid,
        content: &ReceiptContent,
        series: Option<Series>,
        exists: bool,
    ) -> Result<Result<Review, Problem>, ReceiptError> {
        let documents: Vec<Uuid> = content.lines.iter().map(|it| it.document_id).collect();
        if series.is_some() {
            Mode::check_related(tx, content.series_id, &documents).await?;
        }
        // What is outstanding comes from all of these. What is left of a debit note also depends on the other
        // notes of its invoice.
        let invoices: Vec<Uuid> = sqlx::query_scalar(
            "select distinct invoice_of(id) from documents
             where company_id = current_company() and id = any($1)",
        )
        .bind(&documents)
        .fetch_all(&mut *tx)
        .await?;
        let mut doubt = None;
        for invoice in invoices {
            let checked = self.check_related(tx, invoice).await?;
            if let Err(changed) = unless_changed(&mut doubt, checked) {
                return Ok(Err(changed));
            }
        }
        let checked = check_receipts_of(&self.keys, tx, &documents).await?;
        if let Err(changed) = unless_changed(&mut doubt, checked) {
            return Ok(Err(changed));
        }
        let mut last = None;
        if let Some(series) = series.as_ref().filter(|it| !it.stopped) {
            let checked = last_receipt(&self.keys, tx, series, content.series_id).await?;
            let checked = checked.map(|receipt| last = receipt);
            if let Err(changed) = unless_changed(&mut doubt, checked) {
                return Ok(Err(changed));
            }
        }
        if let Some(problem) = doubt {
            return Ok(Err(problem));
        }
        let settled = Settled::read(tx, &documents).await?;

        use ReceiptProblemCode as Code;
        let mut found = Found::default();
        // Before the rest, because the QR code can't have a blank one. Issuing never gets here like this.
        if !self.producer.is_known() {
            found.add(Code::NoProducer, "", None);
        }
        // Whoever hasn't chosen a series still sees what is wrong with the days, and that nobody can issue.
        let (today, stopped) = match &series {
            Some(series) => (series.today().to_string(), series.stopped),
            None => {
                let query =
                    "select (statement_timestamp() at time zone time_zone)::date::text, exists (
                        select from integrity_failures
                        where company_id = current_company() and closed_at is null
                    )
                    from companies where id = current_company()";
                sqlx::query_as(query).fetch_one(&mut *tx).await?
            }
        };
        if stopped {
            return Err(IssueError::Stopped.into());
        }
        match &series {
            None if !exists => found.add(Code::NotFound, "series_id", None),
            None => found.add(Code::WrongSeries, "series_id", None),
            Some(series) if series.closed => found.add(Code::SeriesClosed, "series_id", None),
            Some(_) => {}
        }
        let written = content.date.as_deref();
        let date = match (written, written.and_then(wrong_date)) {
            (_, Some(code)) => {
                found.add(code, "date", None);
                None
            }
            (Some(date), None) => Some(date),
            (None, None) => Some(today.as_str()),
        };
        let mut next = None;
        if let (Some(series), Some(date)) = (&series, date) {
            // The last document of the company can be older than these, if someone confirmed a clock that
            // was behind.
            let related = settled.iter().filter_map(|it| it.saved_at).max();
            let last = last.as_ref().map(|last| LastDocument {
                sequence: last.number,
                date: &last.date,
                saved_at: last.saved_at,
            });
            match series.number_after(last, Some(date), related) {
                Ok(number) => next = Some((series, date, number)),
                Err(NumberingError::DateBeforeLast) => {
                    let value = last.map(|last| last.date.to_string());
                    found.with(Code::DateBeforeLast, "date", None, value);
                }
                // The last one is only for recovered documents.
                Err(NumberingError::InvalidDate | NumberingError::ClockBehindLast) => {
                    found.add(Code::Invalid, "date", None);
                }
                Err(NumberingError::SeriesFull) => found.add(Code::SeriesFull, "series_id", None),
            }
        }
        let lines = found.lines(content, &settled, date);
        let received: Option<Vec<_>> = lines.iter().map(|it| it.received).collect();
        let received = received.and_then(|it| total(&it));
        let money = found.money(content, received, date, &today);
        let amounts: Option<Vec<_>> = lines.iter().map(|it| it.settled).collect();
        let amounts = amounts.unwrap_or_default();
        let sum = total(&amounts);
        let is_complete = amounts.len() == content.lines.len()
            && money.payments.len() == content.payments.len()
            && money.withheld.len() == content.withholdings.len();
        let paid = total(&money.payments);
        if is_complete && !lines.is_empty() && (sum.is_none() || paid.is_none() || paid != received)
        {
            let value = received.map(euros);
            found.with(Code::DoesNotAddUp, "payments", None, value);
        }
        let totals = match (sum, paid, total(&money.withheld)) {
            (Some(sum), Some(received), Some(withheld)) if is_complete => Some(ReceiptTotals {
                total: euros(sum),
                received: euros(received),
                withheld: euros(withheld),
            }),
            _ => None,
        };
        // Each sale by itself. Nobody knows which one the cash was for, so any of them is enough.
        let mut is_large_in_cash = false;
        if has_cash(content.payments.iter().map(|it| &*it.mechanism)) {
            let largest = "select max(sale_total(invoice))::text
                 from (select distinct invoice_of(id) as invoice from unnest($1) as id) as sales";
            let largest = sqlx::query_scalar(largest).bind(&documents);
            let largest: Option<String> = largest.fetch_one(&mut *tx).await?;
            let largest = largest.and_then(|it| parse_decimal(&it));
            is_large_in_cash = largest.is_some_and(is_too_large_for_cash);
        }
        let mut review = Review {
            is_large_in_cash,
            fingerprint: fingerprint(content, &settled),
            previous_signature: last.map(|last| last.signature),
            date: date.map(str::to_string),
            totals,
            clock: next
                .as_ref()
                .map(|(_, _, next)| next.warnings.clone())
                .unwrap_or_default(),
            repeated: match date {
                // Postgres only takes days that exist, and someone may not have chosen one yet.
                Some(date) if is_complete && content.has_days() => {
                    repeated_lines(tx, content, &lines, date).await?
                }
                _ => Vec::new(),
            },
            lines,
            problems: found.0,
            receipt: None,
        };
        // The last two are never missing if nothing is wrong.
        let (Some((series, date, next)), Some(total), true) =
            (next, sum, review.problems.is_empty())
        else {
            return Ok(Ok(review));
        };

        let sequence = next.sequence.to_string();
        let number = DocumentNumber {
            kind: RECEIPT,
            series: &series.code,
            sequence: &sequence,
        };
        let atcud = number
            .atcud(&series.validation_code)
            .map_err(|_| SaftError::InvalidField("ATCUD"))?;
        let documents: Vec<&Settled> = content
            .lines
            .iter()
            .filter_map(|line| settled.iter().find(|it| it.id == line.document_id))
            .collect();
        // The customer as the last of these invoices to be issued has it, whatever its date. The clock can go
        // back, but a NIF is only ever added, so one that has it is always later. Only the QR code can refuse
        // it: the money came in, whatever an old invoice has.
        let customer = (1..).zip(&documents).max_by_key(|(_, it)| {
            (
                it.customer_nif != FINAL_CONSUMER_NIF,
                it.issued_at,
                &it.date,
                it.number,
            )
        });
        let (customer_line, customer) = customer.ok_or(IssueError::NotFound)?;
        let producer = series.mode.issuer(&self.producer);
        let receipt = Receipt {
            company_id: company,
            id,
            series_id: content.series_id,
            number: next.sequence,
            document_number: number.to_string(),
            atcud,
            date: date.to_string(),
            system_entry_date: series.local_time.clone(),
            saved_at: series.now,
            user_code: series.user_code.clone().ok_or(IssueError::UnknownUser)?,
            issuer_nif: producer.nif.clone(),
            issuer_name: producer.name.clone(),
            issuer_address: producer.address.clone(),
            issuer_city: producer.city.clone(),
            issuer_postal_code: producer.postal_code.clone(),
            customer_id: customer.customer_id,
            customer_code: customer.customer_code.clone(),
            customer_nif: customer.customer_nif.clone(),
            customer_name: customer.customer_name.clone(),
            customer_address: customer.customer_address.clone(),
            customer_city: customer.customer_city.clone(),
            customer_postal_code: customer.customer_postal_code.clone(),
            customer_country: customer.customer_country.clone(),
            waives_withholding: content.waives_withholding,
            total: total.to_string(),
            lines: documents
                .iter()
                .zip(&amounts)
                .map(|(document, amount)| ReceiptLine {
                    document_id: document.id,
                    document_number: document.document_number.clone(),
                    document_date: document.date.clone(),
                    amount: amount.to_string(),
                })
                .collect(),
            payments: content
                .payments
                .iter()
                .zip(&money.payments)
                .map(|(payment, amount)| ReceiptPayment {
                    mechanism: payment.mechanism.clone(),
                    amount: euros(*amount),
                    date: payment.date.clone(),
                })
                .collect(),
            withholdings: content
                .withholdings
                .iter()
                .zip(&money.withheld)
                .map(|(withheld, amount)| ReceiptWithholding {
                    amount: amount.to_string(),
                    ..withheld.clone()
                })
                .collect(),
            // Whoever only asks doesn't sign anything.
            signature: String::new(),
            key_version: 0,
            sheet_hash: None,
            content_hash: String::new(),
        };
        match receipt.check(series.mode) {
            Ok(()) => review.receipt = Some((receipt, series.mode)),
            // The NIF and the country of the customer. Nobody can write the rest, so there it's a failure of the
            // program, and it goes to the log.
            Err(IssueError::Qr(QrError::InvalidField("B" | "C"))) => {
                review.problems.push(ReceiptProblem {
                    code: Code::Refused,
                    field: "lines.document_id",
                    line: Some(customer_line),
                    value: None,
                })
            }
            Err(error) => return Err(error.into()),
        }
        Ok(Ok(review))
    }

    /// Issues a receipt. If there is already one with this identifier and the same content, gives that one.
    ///
    /// The number, the time and the saving are in the same transaction, with the documents and the series
    /// locked. If anything fails, nothing is saved and the number isn't used.
    pub async fn issue_receipt(
        &self,
        request: ReceiptRequest<'_>,
    ) -> Result<IssuedReceipt, ReceiptError> {
        let shown = self.issue_receipt_to_show(request).await;
        shown.map(|it| it.issued)
    }

    /// The same, with all that whoever asked has to see, as in [`Self::issue_to_show`].
    pub async fn issue_receipt_to_show(
        &self,
        request: ReceiptRequest<'_>,
    ) -> Result<ShownReceipt, ReceiptError> {
        let ReceiptRequest {
            company,
            session,
            receipt: id,
            content,
            seen,
            confirmed,
        } = request;
        let (mut tx, _) = begin_to_issue(&self.pool, company, session).await?;
        if let Some(problem) = content.too_long() {
            return Err(ReceiptError::Invalid(vec![problem]));
        }

        let documents: Vec<Uuid> = content.lines.iter().map(|it| it.document_id).collect();
        sqlx::query("select hold_settled($1)")
            .bind(&documents)
            .execute(&mut *tx)
            .await?;
        let kind = series_kind(&mut tx, content.series_id).await?;
        let series = match kind.as_deref() {
            Some(RECEIPT) => Some(Series::lock(&mut tx, content.series_id).await?),
            _ => None,
        };
        // The tables may have been updated while this waited.
        refuse_newer(&mut tx).await?;
        // Only now, because the same request may have been issued while this one waited.
        if let Some(shown) = self.show_receipt_in(&mut tx, id).await? {
            return match shown {
                Ok(shown) if shown.issued.receipt.is_from(content) => Ok(shown),
                Ok(_) => Err(ReceiptError::AlreadyIssued),
                Err(problem) => Err(refuse(tx, company, problem).await?.into()),
            };
        }

        if !self.producer.is_known() {
            return Err(IssueError::NoProducer.into());
        }

        let review = self.examine(&mut tx, company, id, content, series, kind.is_some());
        let mut review = match review.await? {
            Ok(review) => review,
            Err(problem) => return Err(refuse_to_save(tx, company, problem).await?.into()),
        };
        // Before what is wrong with it, because that may be the change.
        if seen.is_some_and(|seen| seen != review.fingerprint) {
            return Err(ReceiptError::Changed);
        }
        // Midnight may have come since someone saw it, and it would have a day that nobody saw. The same for the rest:
        // nobody issues what they didn't see.
        let without_amount = |it: &ReceiptContentPayment| it.amount.is_none();
        let missing = [
            (content.date.is_none(), "date", None),
            (seen.is_none(), "seen", None),
            // With more than one, it was already told.
            (
                matches!(&*content.payments, [it] if without_amount(it)),
                "payments.amount",
                Some(1),
            ),
        ];
        for (_, field, line) in missing.into_iter().filter(|(is_missing, ..)| *is_missing) {
            review.receipt = None;
            review.problems.push(ReceiptProblem {
                code: ReceiptProblemCode::Required,
                field,
                line,
                value: None,
            });
        }
        self.save_receipt(&mut tx, review, confirmed).await?;
        let shown = self.show_receipt_in(&mut tx, id).await?;
        let shown = just_saved(&mut tx, shown).await?;
        tx.commit().await?;
        Ok(shown)
    }

    /// Signs and saves a receipt that was already examined, in a transaction that someone else ends.
    ///
    /// Whoever calls it did the rest in this same transaction: held the documents and then the series, examined it only
    /// after that, and compared what someone saw. Afterwards it reads what was saved, with [`just_saved`]. After an error,
    /// the whole transaction goes: a savepoint doesn't work, because the lines have to be from the same (sub)transaction as
    /// the receipt.
    pub(crate) async fn save_receipt(
        &self,
        tx: &mut PgConnection,
        review: Review,
        confirmed: &[ReceiptWarning],
    ) -> Result<(), ReceiptError> {
        let warnings = review.warnings();
        // Never missing if nothing is wrong.
        let Some((mut receipt, mode)) = review.receipt else {
            return Err(ReceiptError::Invalid(review.problems));
        };
        let (company, id) = (receipt.company_id, receipt.id);
        let missing: Vec<_> = warnings
            .iter()
            .copied()
            .filter(|it| !confirmed.contains(it))
            .collect();
        if !missing.is_empty() {
            return Err(ReceiptError::NeedsConfirmation {
                warnings: missing,
                repeated: review.repeated,
            });
        }

        let fields = receipt.signed(review.previous_signature.as_deref());
        let fields = fields.ok_or(SaftError::InvalidField("GrossTotal"))?;
        let (signature, version, key) = self.sign(&fields).await?;
        receipt.signature = signature;
        receipt.key_version = version;
        let settled: Vec<_> = receipt.lines.iter().map(|it| it.document_id).collect();
        let sheet = match has_recovered(tx, &settled).await? {
            true => None,
            false => Some(KeptSheet::new(
                new_receipt_sheet(&receipt, mode)?,
                &Facts::of_receipt(&receipt, mode),
            )?),
        };
        receipt.sheet_hash = sheet.as_ref().map(|it| it.hash.clone());
        receipt.content_hash = receipt.hash();
        let saved = sqlx::query("select issue_receipt_with_sheet($1, $2, $3)")
            .bind(Json(&receipt))
            .bind(key)
            .bind(sheet.map(|it| it.text))
            .execute(&mut *tx)
            .await;
        // Another request with this identifier, but with other documents and another series, didn't have to
        // wait for this one until now.
        let rule = |error: &sqlx::Error| {
            error
                .as_database_error()
                .and_then(|error| error.constraint())
                .map(str::to_string)
        };
        match saved {
            Err(error) if rule(&error).as_deref() == Some("receipts_pkey") => {
                return Err(ReceiptError::AlreadyIssued);
            }
            saved => saved?,
        };
        let user_code = &receipt.user_code;
        let clock: Vec<_> = review.clock.into_iter().map(FieldProblem::from).collect();
        log_confirmed(tx, company, user_code, id, &clock).await?;
        let asked = [
            (
                ReceiptWarning::RepeatedReceipt,
                "confirmed a repeated receipt",
            ),
            (ReceiptWarning::LargeSaleInCash, LARGE_SALE_IN_CASH),
        ];
        for (_, action) in asked.iter().filter(|(it, _)| warnings.contains(it)) {
            sqlx::query(
                "insert into audit_log (company_id, user_code, action, details)
                 values ($1, $2, $3, jsonb_build_object('document_id', $4))",
            )
            .bind(company)
            .bind(user_code)
            .bind(action)
            .bind(id)
            .execute(&mut *tx)
            .await?;
        }
        Ok(())
    }

    /// Cancels a receipt, and what it settled is outstanding again. If it already is, gives the
    /// cancellation that exists, as [`Self::cancel`] does.
    pub async fn cancel_receipt(
        &self,
        request: CancelReceiptRequest<'_>,
    ) -> Result<ReceiptCancellation, IssueError> {
        let company = request.company;
        let mut tx = begin_for(&self.pool, company, request.session).await?;
        match self.cancel_receipt_in(&mut tx, request).await? {
            Ok(cancellation) => {
                tx.commit().await?;
                Ok(cancellation)
            }
            Err(problem) => Err(refuse_to_save(tx, company, problem).await?),
        }
    }

    /// The same, in a transaction of the same company that someone else ends, by whoever is signed in there. `session` isn't
    /// used.
    ///
    /// It holds the documents of the receipt, so whoever needs a series only locks it afterwards. If it was already
    /// cancelled, it gives that cancellation, whatever its reason. If the receipt was changed, or its key isn't here, that is
    /// what it gives, and this call did nothing. [`refuse_to_save`] saves the transaction, so whoever already did something
    /// else in it has to undo it all before, and refuse in a new one.
    pub(crate) async fn cancel_receipt_in(
        &self,
        tx: &mut PgConnection,
        request: CancelReceiptRequest<'_>,
    ) -> Result<Result<ReceiptCancellation, Problem>, IssueError> {
        let CancelReceiptRequest {
            company, receipt, ..
        } = request;
        // Whoever is receiving from one of its documents, or cancelling it, has already read the clock.
        sqlx::query(
            "select hold_settled(array(
                 select document_id from receipt_lines
                 where company_id = current_company() and receipt_id = $1
             ))",
        )
        .bind(receipt)
        .execute(&mut *tx)
        .await?;
        let row = sqlx::query("select * from lock_receipt($1)")
            .bind(receipt)
            .fetch_one(&mut *tx)
            .await?;
        // The tables may have been updated while this waited.
        refuse_newer(tx).await?;
        let user_code: String = row.try_get("user_code")?;
        if !row.try_get::<bool, _>("is_admin")? {
            return Err(IssueError::NotAllowed);
        }
        let stored: Option<Json<StoredReceipt>> = row.try_get("issued")?;
        let Json(stored) = stored.ok_or(IssueError::NotFound)?;
        let issued = match stored.check(&self.keys) {
            Ok(issued) => issued,
            Err(problem) => return Ok(Err(problem)),
        };
        if let Some(cancellation) = issued.cancellation {
            return Ok(Ok(cancellation));
        }
        if row.try_get("stopped")? {
            return Err(IssueError::Stopped);
        }
        if sqlx::query_scalar("select is_receipt_being_sent($1)")
            .bind(receipt)
            .fetch_one(&mut *tx)
            .await?
        {
            return Err(IssueError::BeingSent);
        }
        let was_printed = sqlx::query_scalar("select is_receipt_printed($1)")
            .bind(receipt)
            .fetch_one(&mut *tx)
            .await?;
        let (seen, recovered) = (request.original_printed, request.original_recovered);
        let is_back = check_original(was_printed, seen, recovered)?;
        // Otherwise it could be cancelled before it was issued.
        let now: i64 = row.try_get("now")?;
        let company_saved_at: Option<i64> = row.try_get("company_saved_at")?;
        let behind = company_saved_at.max(Some(issued.receipt.saved_at)) > Some(now);
        let warnings = behind.then(|| Warning::ClockBehind.into());
        let warnings = warnings.as_slice();
        let mut cancellation = ReceiptCancellation {
            company_id: company,
            receipt_id: receipt,
            user_code,
            system_entry_date: row.try_get("local_time")?,
            saved_at: now,
            reason: request.reason.to_string(),
            content_hash: String::new(),
        };
        // First what someone has to correct, as in a document.
        check_in_saft(
            &cancellation.system_entry_date,
            &cancellation.reason,
            &cancellation.user_code,
        )?;
        confirm(warnings, request.confirmed)?;
        cancellation.content_hash = cancellation.hash();
        sqlx::query(
            "select cancel_receipt($1 || jsonb_build_object('original_is_back', $2::boolean))",
        )
        .bind(Json(&cancellation))
        .bind(is_back)
        .execute(&mut *tx)
        .await?;
        let user_code = &cancellation.user_code;
        log_confirmed(tx, company, user_code, receipt, warnings).await?;
        Ok(Ok(cancellation))
    }
}

/// The last receipt of a locked series, if it's the one the series says and is as it was issued.
async fn last_receipt(
    keys: &Keys,
    tx: &mut PgConnection,
    series: &Series,
    id: Uuid,
) -> Result<Result<Option<Receipt>, Problem>, sqlx::Error> {
    let stored: Option<Json<StoredReceipt>> = sqlx::query_scalar(
        "select issued_receipt_json(id) from receipts
         where company_id = current_company() and series_id = $1
         order by number desc limit 1",
    )
    .bind(id)
    .fetch_optional(tx)
    .await?;
    let last = match stored.map(|Json(stored)| stored.read()).transpose() {
        Ok(last) => last.map(|(issued, previous)| (issued.receipt, previous)),
        Err(problem) => return Ok(Err(problem)),
    };
    let number = last
        .as_ref()
        .map_or("none", |(last, _)| &last.document_number);
    let expected = match series.last_number {
        0 => "none".to_string(),
        last => format!("{RECEIPT} {}/{last}", series.code),
    };
    if number != expected {
        return Ok(Err(Problem::Changed(format!(
            "the last receipt should be {expected}, but it's {number}"
        ))));
    }
    let Some((last, previous)) = last else {
        return Ok(Ok(None));
    };
    let checked = last.check_signature(keys, previous.as_deref());
    Ok(checked.map(|()| Some(last)))
}

/// The lines, from 1, whose document already has another receipt that still counts, which received the same and has the
/// same day in some payment. With and without a withholding, it can be the same money. If nothing was received, what
/// was withheld is compared, and the day of the receipt.
async fn repeated_lines(
    tx: &mut PgConnection,
    content: &ReceiptContent,
    lines: &[Line],
    date: &str,
) -> Result<Vec<u16>, sqlx::Error> {
    let documents: Vec<Uuid> = content.lines.iter().map(|it| it.document_id).collect();
    let texts = |it: fn(&Line) -> Option<Decimal>| -> Vec<Option<String>> {
        lines.iter().map(|line| it(line).map(euros)).collect()
    };
    let days: Vec<&str> = content.payments.iter().map(|it| &*it.date).collect();
    let lines: Vec<i64> = sqlx::query_scalar(
        "select line.place from unnest($1::uuid[], $2::text[], $3::text[])
             with ordinality as line(document_id, received, settled, place)
         where exists (
             select from active_receipt_lines(line.document_id) l
                 join receipts r on r.company_id = current_company() and r.id = l.receipt_id
                 cross join lateral (
                     select l.amount - coalesce(sum(w.amount), 0) as received from receipt_withholdings w
                     where w.company_id = current_company() and w.receipt_id = l.receipt_id
                         and w.document_id = l.document_id
                 ) o
             where o.received = line.received::numeric and case
                 when o.received = 0 then l.amount = line.settled::numeric and r.date = $5::date
                 else exists (
                     select from receipt_payments p
                     where p.company_id = current_company() and p.receipt_id = r.id
                         and p.date = any($4::text[]::date[])
                 )
             end
         )
         order by line.place",
    )
    .bind(documents)
    .bind(texts(|it| it.received))
    .bind(texts(|it| it.settled))
    .bind(days)
    .bind(date)
    .fetch_all(tx)
    .await?;
    Ok(lines
        .into_iter()
        .filter_map(|it| it.try_into().ok())
        .collect())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    /// Of the table on 29 December 2026, with the ones that were revoked, such as `15.4.1.1`.
    #[test]
    fn an_item_is_only_its_code() {
        for item in ["1", "2", "30", "1.1", "11.2.1", "15.4.1.1", "22.2", "17.10"] {
            assert!(is_item(item), "{item}");
        }
        for other in [
            "",
            " ",
            "22.2 ",
            "Verba 22.2",
            "22,2",
            "22.",
            ".2",
            "22..2",
            "0.2",
            "22.02",
            "022.2",
            "22.2.a",
            "222",
            "1.2.3.4.5",
            "٢٢",
            "-1",
            "22.2/22.1",
            "22.2\u{a0}",
        ] {
            assert!(!is_item(other), "{other}");
        }
    }

    /// If one of these fails, no receipt saved before the change matches its hash any more, and every
    /// company stops. Fix the code, not the test.
    #[test]
    fn the_hashes_never_change() {
        let receipt = Receipt {
            company_id: Uuid::from_u128(4),
            id: Uuid::from_u128(1),
            series_id: Uuid::from_u128(2),
            number: 7,
            document_number: "RG A/7".into(),
            atcud: "AAAAAAAA-7".into(),
            date: "2026-03-10".into(),
            system_entry_date: "2026-03-10T15:01:00".into(),
            saved_at: 1_773_154_860,
            user_code: "ana".into(),
            issuer_nif: "599999993".into(),
            issuer_name: "Produtor".into(),
            issuer_address: "Rua".into(),
            issuer_city: "Braga".into(),
            issuer_postal_code: "4700-001".into(),
            customer_id: None,
            customer_code: "Consumidor final".into(),
            customer_nif: "999999990".into(),
            customer_name: "Consumidor final".into(),
            customer_address: "Desconhecido".into(),
            customer_city: "Desconhecido".into(),
            customer_postal_code: "Desconhecido".into(),
            customer_country: "Desconhecido".into(),
            waives_withholding: false,
            total: "12.30".into(),
            lines: vec![ReceiptLine {
                document_id: Uuid::from_u128(3),
                document_number: "FT A/1".into(),
                document_date: "2026-03-09".into(),
                amount: "12.30".into(),
            }],
            payments: vec![ReceiptPayment {
                mechanism: "TB".into(),
                amount: "10.00".into(),
                date: "2026-03-10".into(),
            }],
            withholdings: vec![ReceiptWithholding {
                document_id: Uuid::from_u128(3),
                kind: "IRS".into(),
                description: "Artigo 101.º".into(),
                amount: "2.30".into(),
            }],
            sheet_hash: None,
            content_hash: "isn't part of itself".into(),
            // Before it's signed.
            signature: String::new(),
            key_version: 0,
        };
        assert_eq!(
            receipt.hash(),
            "302dd8ac37bbe48e8e2fb02e2b3658ed15ba37298e0d63ea97fb0e26c859aee2"
        );
        // These are from before the withholdings said which document they are of.
        let without = Receipt {
            payments: vec![ReceiptPayment {
                amount: "12.30".into(),
                ..receipt.payments[0].clone()
            }],
            withholdings: Vec::new(),
            ..receipt.clone()
        };
        assert_eq!(
            without.hash(),
            "bc793e90b32bccee903b73886e8c89fdb6e34ddce685cd0945b7ea5541cfdc54"
        );
        let signed = Receipt {
            signature: "a".repeat(172),
            key_version: 7,
            ..without
        };
        assert_eq!(
            signed.hash(),
            "e5f8319542050884d944de553bc94e95cda0d03f4f165175826a2143a0d55d68"
        );
        let signed = Receipt {
            signature: "a".repeat(172),
            key_version: 7,
            ..receipt
        };
        assert_eq!(
            signed.hash(),
            "13f722ed8b75c7a17541ab9252daddfc22e8577f3193c6cc21cf0393be7c5593"
        );
        let cancellation = ReceiptCancellation {
            company_id: Uuid::from_u128(4),
            receipt_id: Uuid::from_u128(1),
            user_code: "chefe".into(),
            system_entry_date: "2026-03-10T15:01:00".into(),
            saved_at: 1_773_154_860,
            reason: "Não é este \"cliente\"".into(),
            content_hash: "isn't part of itself".into(),
        };
        assert_eq!(
            cancellation.hash(),
            "f19ad0d5da928a3fd3e47bdde6f4df534e34bdd2a92e8c3496516ccd3847a23f"
        );
    }
}
