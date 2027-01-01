// SPDX-License-Identifier: AGPL-3.0-or-later
use crate::access::{Session, begin_for};
use crate::document::sha256;
use crate::integrity::{Stored, unless_changed};
use crate::issue::{IssueError, Issuer, confirm, log_confirmed, refuse, refuse_newer};
use crate::problem::{FieldProblem, ProblemCode, text_in};
use crate::receipt::check_receipts_of;
use crate::warning::DocumentWarning;
use open_fatura_motor::saft::{
    Invoice, InvoiceLine, InvoiceStatus, InvoiceType, SaftError, StatusChange,
};
use open_fatura_motor::{Decimal, Line, TaxRegion, VatCategory, Warning, totals};
use serde::{Deserialize, Serialize};
use sqlx::Row;
use sqlx::types::Json;
use std::slice;
use uuid::Uuid;

/// Why a document doesn't count any more. The names are the ones in the database.
///
/// The content hash depends on the names, the order and the format of these fields. Never change
/// them. A new field has to be left out of the JSON in the cancellations that don't have it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cancellation {
    pub company_id: Uuid,
    pub document_id: Uuid,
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

/// What to cancel, and who asks for it.
#[derive(Debug, Clone, Copy)]
pub struct CancelRequest<'a> {
    pub company: Uuid,
    /// Of an administrator of the company.
    pub session: &'a Session,
    pub document: Uuid,
    /// Up to 50 characters. It goes in SAF-T.
    pub reason: &'a str,
    /// Whether the user saw that someone already had the original, or says so.
    pub original_printed: bool,
    /// The user says that the original never got to the customer, or came back. Only if there is one.
    pub original_recovered: bool,
    /// The warnings that the user saw and accepted.
    pub confirmed: &'a [DocumentWarning],
}

impl Cancellation {
    /// The same as [`Document::hash`](crate::Document::hash), so that a change made directly in the
    /// database shows.
    pub(crate) fn hash(&self) -> String {
        let content = Self {
            content_hash: String::new(),
            ..self.clone()
        };
        sha256(&content)
    }
}

/// Why SAF-T can't have this reason, if it can't. [`Issuer::cancel`] refuses the same, without saying why.
pub fn check_reason(reason: &str) -> Option<FieldProblem> {
    let blank = reason.trim().is_empty();
    let blank = blank.then(|| FieldProblem::new(ProblemCode::Required, "reason"));
    // Portaria n.º 302/2016, annex I, 4.1.4.3.3.
    blank.or_else(|| text_in("reason", reason, 1, 50))
}

impl Issuer {
    /// Cancels a document. If it already is, gives the cancellation that exists, whatever its
    /// reason and whoever asked for it.
    ///
    /// The document stays as it was, and its number isn't used again. A document that was changed
    /// isn't cancelled, and stops the company.
    pub async fn cancel(&self, request: CancelRequest<'_>) -> Result<Cancellation, IssueError> {
        let CancelRequest {
            company, document, ..
        } = request;
        let mut tx = begin_for(&self.pool, company, request.session).await?;
        // Cancelling a note changes what's left of its invoice, so it waits for whoever is correcting
        // or cancelling that one. The invoice always comes first.
        sqlx::query(
            "select hold_document(l.corrects_document_id) from (
                 select distinct corrects_document_id from document_lines
                 where company_id = current_company() and document_id = $1
                     and corrects_document_id is not null
             ) l",
        )
        .bind(document)
        .execute(&mut *tx)
        .await?;
        let row = sqlx::query("select * from lock_document($1)")
            .bind(document)
            .fetch_one(&mut *tx)
            .await?;
        // The tables may have been updated while this waited.
        refuse_newer(&mut tx).await?;
        let user_code: String = row.try_get("user_code")?;
        if !row.try_get::<bool, _>("is_admin")? {
            return Err(IssueError::NotAllowed);
        }
        let stored: Option<Json<Stored>> = row.try_get("issued")?;
        let Json(stored) = stored.ok_or(IssueError::NotFound)?;
        let issued = match stored.check(&self.keys) {
            Ok(issued) => issued,
            Err(problem) => return Err(refuse(tx, company, problem).await?),
        };
        if let Some(cancellation) = issued.cancellation {
            return Ok(cancellation);
        }
        if row.try_get("stopped")? {
            return Err(IssueError::Stopped);
        }
        // A note that was changed, or a cancellation made up for it, would let the invoice go.
        // Whether a note can go also depends on what the other notes of its invoice say.
        let mut lines = issued.document.lines.iter();
        let invoice = lines.find_map(|it| it.corrects_document_id);
        let mut doubt = None;
        for related in [Some(document), invoice].into_iter().flatten() {
            let checked = self.check_related(&mut tx, related).await?;
            if let Err(changed) = unless_changed(&mut doubt, checked) {
                return Err(refuse(tx, company, changed).await?);
            }
        }
        // The same for a receipt that was changed.
        let checked = check_receipts_of(&self.keys, &mut tx, &[document]).await?;
        if let Err(problem) = unless_changed(&mut doubt, checked).and(doubt.map_or(Ok(()), Err)) {
            return Err(refuse(tx, company, problem).await?);
        }
        let corrected = "select exists (select from active_notes($1))";
        if sqlx::query_scalar(corrected)
            .bind(document)
            .fetch_one(&mut *tx)
            .await?
        {
            return Err(IssueError::HasCorrections);
        }
        if sqlx::query_scalar("select exists (select from active_receipt_lines($1))")
            .bind(document)
            .fetch_one(&mut *tx)
            .await?
        {
            return Err(IssueError::HasReceipts);
        }
        // The new invoice counts with all the notes of the wrong one, and not only with the last.
        let replacement: Option<String> =
            sqlx::query_scalar("select document_number from active_replacement($1)")
                .bind(invoice)
                .fetch_optional(&mut *tx)
                .await?;
        if let Some(number) = replacement {
            return Err(IssueError::HasReplacement(number));
        }
        if invoice.is_some()
            && sqlx::query_scalar("select has_later_notes($1)")
                .bind(document)
                .fetch_one(&mut *tx)
                .await?
        {
            return Err(IssueError::HasLaterNotes);
        }
        // Until the mail server answers, nobody can say who has the original.
        if sqlx::query_scalar("select is_document_being_sent($1)")
            .bind(document)
            .fetch_one(&mut *tx)
            .await?
        {
            return Err(IssueError::BeingSent);
        }
        let was_printed = sqlx::query_scalar("select is_document_printed($1)")
            .bind(document)
            .fetch_one(&mut *tx)
            .await?;
        let (seen, recovered) = (request.original_printed, request.original_recovered);
        let is_back = check_original(was_printed, seen, recovered)?;
        let now: i64 = row.try_get("now")?;
        // The law only asks this for new documents (Despacho n.º 8632/2014, 3.4.3), but otherwise a
        // document could be cancelled before it was issued, or before the notes that had to go first
        // (3.3.8), which are the ones of the same invoice, or before its receipts. The last one of the company can be older than those, if someone confirmed a clock
        // that was behind. It's compared in UTC, so the local times in SAF-T can still look out of
        // order (docs/duvidas-at.md, 4.7).
        let company_saved_at: Option<i64> = row.try_get("company_saved_at")?;
        let last_saved_at: Option<i64> =
            sqlx::query_scalar("select greatest(last_saved_at($1), last_settled_at($2))")
                .bind(invoice.unwrap_or(document))
                .bind(document)
                .fetch_one(&mut *tx)
                .await?;
        let behind = company_saved_at.max(last_saved_at) > Some(now);
        let warnings = behind.then(|| Warning::ClockBehind.into());
        let warnings = warnings.as_slice();
        let mut cancellation = Cancellation {
            company_id: company,
            document_id: document,
            user_code,
            system_entry_date: row.try_get("local_time")?,
            saved_at: now,
            reason: request.reason.to_string(),
            content_hash: String::new(),
        };
        // First what someone has to correct, or they would confirm it and then be refused.
        check_in_saft(
            &cancellation.system_entry_date,
            &cancellation.reason,
            &cancellation.user_code,
        )?;
        confirm(warnings, request.confirmed)?;
        cancellation.content_hash = cancellation.hash();
        sqlx::query(
            "select cancel_document($1 || jsonb_build_object('original_is_back', $2::boolean))",
        )
        .bind(Json(&cancellation))
        .bind(is_back)
        .execute(&mut *tx)
        .await?;
        let user_code = &cancellation.user_code;
        log_confirmed(&mut tx, company, user_code, document, warnings).await?;
        tx.commit().await?;
        Ok(cancellation)
    }
}

/// Whether the customer may have the original of a document or of a receipt, which is already locked: whoever asks
/// for the PDF waits. Someone who saw that nobody had it wasn't asked where it is, so what they say about that
/// doesn't count. But a backup from before that PDF doesn't know that it left, and the person may.
///
/// Gives whether they said that it's back.
pub(crate) fn check_original(
    was_printed: bool,
    seen: bool,
    recovered: bool,
) -> Result<bool, IssueError> {
    match (was_printed, seen) {
        (true, false) => Err(IssueError::OriginalWasPrinted),
        (_, true) if !recovered => Err(IssueError::OriginalNotRecovered),
        (_, seen) => Ok(seen),
    }
}

/// Whether SAF-T can have this cancellation, which can't be corrected.
///
/// It goes in an invoice made up for this. The real one was checked when it was issued, and the
/// lists of the engine may have changed since then. That can't keep it from being cancelled.
pub(crate) fn check_in_saft(
    system_entry_date: &str,
    reason: &str,
    user_code: &str,
) -> Result<(), SaftError> {
    // SAF-T takes spaces, but they don't say why (Portaria n.º 302/2016, annex I, 4.1.4.3.3).
    if reason.trim().is_empty() {
        return Err(SaftError::InvalidField("Reason"));
    }
    let date = "2000-01-01";
    let line = Line {
        quantity: Decimal::ONE,
        unit_price: Decimal::ONE,
        discount_percent: Decimal::ZERO,
        tax_region: TaxRegion::MAINLAND,
        vat_category: VatCategory::Normal,
        vat_percent: Decimal::ONE,
    };
    Invoice {
        number: "FT A/1",
        atcud: "A-1",
        status: StatusChange {
            status: InvoiceStatus::Cancelled,
            date: system_entry_date,
            reason: Some(reason),
            user: user_code,
        },
        signature: None,
        date,
        kind: InvoiceType::Invoice,
        recovers: None,
        cash_vat: false,
        user: "A",
        system_entry_date: "2000-01-01T00:00:00",
        customer_id: "A",
        lines: &[InvoiceLine {
            line: (&line).into(),
            product_code: "A",
            product_description: "AA",
            description: "A",
            unit: "A",
            tax_point_date: date,
            references: &[],
            exemption: None,
        }],
        totals: &totals(slice::from_ref(&line))?,
        payments: &[],
        withholdings: &[],
    }
    .check()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// If this fails, no cancellation saved before the change matches its hash any more, and every
    /// company stops. Fix the code, not the test.
    #[test]
    fn the_hash_of_a_cancellation_never_changes() {
        let cancellation = Cancellation {
            company_id: Uuid::from_u128(4),
            document_id: Uuid::from_u128(1),
            user_code: "chefe".into(),
            system_entry_date: "2026-03-10T15:01:00".into(),
            saved_at: 1_773_154_860,
            reason: "Não é este \"cliente\"".into(),
            content_hash: "isn't part of itself".into(),
        };
        assert_eq!(
            cancellation.hash(),
            "39e6a909642e411ff669f1b3ea103122b1502497e497ca6219b11b40d0888202"
        );
    }
}
