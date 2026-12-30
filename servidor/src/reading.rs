// SPDX-License-Identifier: AGPL-3.0-or-later
//! What the screens show and nothing else here needed: the company, its open series, and a document that
//! was already issued. It changes nothing, except to stop a company whose document was changed.

use crate::access::{Access, AccessError, Role, Session, begin_for};
use crate::company_lines::CompanyLines;
use crate::document::Issued;
use crate::integrity::{Problem, Stored};
use crate::issue::{IssueError, Issuer, refuse};
use crate::list::DocumentReference;
use crate::particulars::Particulars;
use open_fatura_motor::{Decimal, parse_decimal, to_cents};
use sqlx::postgres::PgConnection;
use sqlx::types::Json;
use sqlx::{AssertSqlSafe, Row};
use uuid::Uuid;

/// A company, for someone who works there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompanyCard {
    /// To say when changing it, in [`Access::change_company`].
    pub revision: i64,
    pub nif: String,
    pub name: String,
    pub address: String,
    pub city: String,
    pub postal_code: String,
    /// Where the customers answer. `None` while nobody wrote it.
    pub email: Option<String>,
    /// Whoever changed it last, or took it away, and when, in seconds since 1970 (UTC). `None` if nobody ever did.
    pub email_changed: Option<(String, i64)>,
    /// It came with a copy of the database that was put back, and no administrator said since then that it's still right.
    pub email_is_from_a_copy: bool,
    /// Such as `Europe/Lisbon`.
    pub time_zone: String,
    pub particulars: Particulars,
    /// The same, in the words of the paper.
    pub lines: CompanyLines,
    /// The answer about the equity is of the balance of another year.
    pub equity_due: bool,
    /// Some open series is in the cash accounting scheme. The company itself can't be, because it also has
    /// operations outside of it (0002_issue.sql).
    pub cash_vat: bool,
    /// Of whoever is asking.
    pub role: Role,
    /// Nothing can be issued, because a document was changed.
    pub stopped: bool,
    /// Every series is for training, and so is every document. A company without series isn't ready for
    /// anything else either.
    pub training: bool,
    /// The year whose VAT rates nobody looked at yet, for [`Access::review_rates`]. Always `None` for whoever only issues.
    pub rates_to_review: Option<i32>,
}

/// A series that isn't closed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenSeries {
    pub id: Uuid,
    /// `InvoiceType` in SAF-T, such as `FT`.
    pub kind: String,
    pub code: String,
    pub cash_vat: bool,
    pub training: bool,
}

/// A document as it was issued, and what whoever shows it has to say.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShownDocument {
    pub issued: Issued,
    pub training: bool,
    /// Someone already asked for the PDF, so the next one won't be the original.
    pub original_printed: bool,
    /// What a receipt can still have. `None`, like the next one, in credit notes and in what was cancelled:
    /// nobody pays those.
    pub outstanding: Option<String>,
    /// What the credit notes and the receipts have above the total.
    pub to_return: Option<String>,
    /// Of what settled it, the tax that the customer withheld. `None` if they withheld nothing, and also where there is
    /// no `to_return`.
    pub withheld: Option<String>,
    /// What is outstanding in all the debit notes of an invoice, which are received by themselves. `None` in a note, and in
    /// what was cancelled.
    pub outstanding_in_debit_notes: Option<String>,
    /// The invoice that is in the place of this one, if it still counts.
    pub replaced_by: Option<DocumentReference>,
}

/// What is owed of the document `d`, and what there is to give back. The credit notes and the receipts that still count are
/// already in it. Nothing for what was cancelled, because nobody pays it. As a `where`, Postgres would only look at that
/// after reading the notes.
///
/// Also what is outstanding in the debit notes of an invoice: of the ones that corrected its VAT, and of the ones that
/// charge more. `total` is what the invoice is worth with all of its notes.
///
/// `document_balance` reads all of the notes, so it's only asked once. What it leaves in the debit notes that corrected the
/// VAT is what stays of all of them together, without what is of the invoice.
const OWED: &str = "
    select b.outstanding, b.to_return, d.gross + n.debited - n.credited as total,
        d.gross + n.of_vat - n.credited - b.settled - b.outstanding + b.to_return as of_vat, n.of_prices
    from document_balance(case when (
            select c.document_id from cancellations c
            where c.company_id = current_company() and c.document_id = d.id
        ) is null then d.id end) b
        cross join lateral (
            select coalesce(sum(n.gross) filter (where c.is_credit), 0.00) as credited,
                coalesce(sum(n.gross) filter (where not c.is_credit), 0.00) as debited,
                coalesce(sum(n.gross - r.received) filter (where c.is_vat), 0.00) as of_vat,
                coalesce(sum(n.gross - r.received) filter (where not c.is_credit and not c.is_vat), 0.00)
                    as of_prices
            from active_notes(d.id) n
                cross join lateral (
                    select is_credit_note(n.document_number) as is_credit,
                        not is_credit_note(n.document_number)
                            and not only_adds_value(n.id, n.document_number) as is_vat
                ) c
                cross join lateral (
                    select coalesce(sum(l.amount), 0.00) as received from active_receipt_lines(n.id) l
                ) r
        ) n";

/// What the customer withheld of the document `d`, or null. In the receipts that count, only what each one says that is of
/// this document. An invoice-receipt says it itself.
const WITHHELD: &str = "(
    select sum(kept.amount)::text from (
        select w.amount from active_receipt_lines(d.id) l
            join receipt_withholdings w on w.company_id = current_company() and w.receipt_id = l.receipt_id
                and w.document_id = d.id
        union all
        select w.amount from document_withholdings w
        where w.company_id = current_company() and w.document_id = d.id
    ) kept
)";

/// What an invoice would have after a note that isn't issued yet. All of it can be read afterwards: the total is the one
/// of the invoice and of its notes together, and the others are what [`Issuer::document`] says of each document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvoiceAfter {
    pub total: String,
    /// Of the invoice, like the next two.
    pub outstanding: String,
    pub to_return: String,
    pub withheld: Option<String>,
    /// Each debit note is received by itself, and this is of all of them.
    pub outstanding_in_debit_notes: String,
}

impl InvoiceAfter {
    /// After a note with this total, of an invoice that still counts.
    pub(crate) async fn read(
        tx: &mut PgConnection,
        invoice: Uuid,
        is_credit: bool,
        gross: Decimal,
    ) -> Result<Self, sqlx::Error> {
        // Safe, because the text is always written in the code.
        let (amounts, withheld): (Vec<String>, _) = sqlx::query_as(AssertSqlSafe(format!(
            "select array[owed.total, owed.outstanding, owed.to_return, owed.of_vat, owed.of_prices]::text[],
                 {WITHHELD}
             from documents d cross join lateral ({OWED}) as owed
             where d.company_id = current_company() and d.id = $1"
        )))
        .bind(invoice)
        .fetch_one(tx)
        .await?;
        let amounts: Option<Vec<_>> = amounts.iter().map(|it| parse_decimal(it)).collect();
        let amounts = amounts.and_then(|it| <[_; 5]>::try_from(it).ok());
        let [total, outstanding, to_return, of_vat, of_prices] =
            amounts.ok_or_else(|| sqlx::Error::Decode("not an amount".into()))?;
        let [total, outstanding, to_return, debits] = if is_credit {
            // It takes the same as in `document_balance`, where every correction of VAT came before it: first what is
            // outstanding in those, and then in the invoice. The rest is to give back.
            let from_vat = gross.min(of_vat);
            let from_invoice = (gross - from_vat).min(outstanding);
            [
                total - gross,
                outstanding - from_invoice,
                to_return + gross - from_vat - from_invoice,
                of_vat - from_vat + of_prices,
            ]
        } else {
            // It's owed by itself, and changes nothing in the invoice.
            [
                total + gross,
                outstanding,
                to_return,
                of_vat + of_prices + gross,
            ]
        }
        .map(|it| to_cents(it).to_string());
        Ok(Self {
            total,
            outstanding,
            to_return,
            withheld,
            outstanding_in_debit_notes: debits,
        })
    }
}

/// Whether someone pays a document. Nobody pays a credit note, or what was cancelled.
pub(crate) fn is_paid(kind: &str, is_cancelled: bool) -> bool {
    kind != "NC" && !is_cancelled
}

impl Access {
    pub async fn company(
        &self,
        company: Uuid,
        session: &Session,
    ) -> Result<CompanyCard, AccessError> {
        let mut tx = begin_for(&self.pool, company, session).await?;
        let row = sqlx::query(
            "select revision, nif, name, address, city, postal_code, email, time_zone,
                 company_kind, registry, capital::text, paid_in::text, has_low_equity, equity::text, in_liquidation,
                 origin_kind, origin_seat, origin_registry, origin_number, registrations,
                 coalesce(is_equity_due(equity_told_on, (now() at time zone time_zone)::date), false) as equity_due,
                 (current_session()).role,
                 exists (
                     select from series
                     where company_id = current_company() and closed_at is null and cash_vat
                 ) as cash_vat,
                 exists (
                     select from integrity_failures
                     where company_id = current_company() and closed_at is null
                 ) as stopped,
                 not exists (
                     select from series where company_id = current_company() and not training
                 ) as training,
                 (
                     select jsonb_build_array(a.user_code, epoch(a.at)) from audit_log a
                     where a.company_id = current_company() and a.action = 'changed the email of the company'
                     order by a.at desc, a.id desc limit 1
                 ) as email_changed,
                 company_email_is_from_a_copy() as email_is_from_a_copy,
                 -- Whoever only issues can't correct the records, and it would only be in their way.
                 case when (current_session()).role in ('admin', 'reader')
                     then vat_rates_to_review(statement_timestamp()) end as rates_to_review
             from companies where id = current_company()",
        )
        .fetch_one(&mut *tx)
        .await?;
        let nif: String = row.try_get("nif")?;
        let particulars = Particulars::of_row(&row)?;
        Ok(CompanyCard {
            revision: row.try_get("revision")?,
            lines: CompanyLines::new(&nif, &particulars),
            nif,
            name: row.try_get("name")?,
            address: row.try_get("address")?,
            city: row.try_get("city")?,
            postal_code: row.try_get("postal_code")?,
            email: row.try_get("email")?,
            email_changed: row
                .try_get::<Option<Json<(String, i64)>>, _>("email_changed")?
                .map(|Json(it)| it),
            email_is_from_a_copy: row.try_get("email_is_from_a_copy")?,
            time_zone: row.try_get("time_zone")?,
            particulars,
            equity_due: row.try_get("equity_due")?,
            cash_vat: row.try_get("cash_vat")?,
            role: Role::from_name(row.try_get("role")?)?,
            stopped: row.try_get("stopped")?,
            training: row.try_get("training")?,
            rates_to_review: row.try_get("rates_to_review")?,
        })
    }

    /// The series where something can still be issued.
    pub async fn open_series(
        &self,
        company: Uuid,
        session: &Session,
    ) -> Result<Vec<OpenSeries>, AccessError> {
        let mut tx = begin_for(&self.pool, company, session).await?;
        let rows = sqlx::query(
            "select id, kind, code, cash_vat, training from series
             where company_id = current_company() and closed_at is null order by kind, code, id",
        )
        .fetch_all(&mut *tx)
        .await?;
        let series = rows.iter().map(|row| {
            Ok(OpenSeries {
                id: row.try_get("id")?,
                kind: row.try_get("kind")?,
                code: row.try_get("code")?,
                cash_vat: row.try_get("cash_vat")?,
                training: row.try_get("training")?,
            })
        });
        series.collect()
    }
}

impl Issuer {
    /// A document that was issued, for anyone in the company. One that was changed isn't shown, and stops
    /// the company. The others can still be seen after that.
    pub async fn document(
        &self,
        company: Uuid,
        session: &Session,
        document: Uuid,
    ) -> Result<ShownDocument, IssueError> {
        let mut tx = begin_for(&self.pool, company, session).await?;
        match self.show_in(&mut tx, document).await? {
            None => Err(IssueError::NotFound),
            Some(Ok(shown)) => Ok(shown),
            Some(Err(problem)) => Err(refuse(tx, company, problem).await?),
        }
    }

    /// The same, in a transaction that already started. `None` if it isn't there.
    pub(crate) async fn show_in(
        &self,
        tx: &mut PgConnection,
        document: Uuid,
    ) -> Result<Option<Result<ShownDocument, Problem>>, IssueError> {
        // Safe, because the text is always written in the code.
        let row = sqlx::query(AssertSqlSafe(format!(
            "select issued_json(d.id) as issued,
                 (select training from series s
                  where s.company_id = current_company() and s.id = d.series_id) as training,
                 exists (
                     select from audit_log where company_id = current_company()
                         and document_id = d.id and action = 'printed the original'
                 ) as original_printed,
                 owed.outstanding::text as outstanding, owed.to_return::text as to_return,
                 (owed.of_vat + owed.of_prices)::text as in_debit_notes, {WITHHELD} as withheld,
                 r.id as new_id, r.document_number as new_number
             from documents d left join lateral ({OWED}) as owed on true
                 left join lateral active_replacement(d.id) r on true
             where d.company_id = current_company() and d.id = $1"
        )))
        .bind(document)
        .fetch_optional(&mut *tx)
        .await?;
        let Some(row) = row else {
            return Ok(None);
        };
        let Json(stored): Json<Stored> = row.try_get("issued")?;
        // Without its series, which nobody can delete, it's shown as what every document is for now.
        let training: Option<bool> = row.try_get("training")?;
        let issued = match stored.check(&self.keys) {
            Ok(issued) => issued,
            Err(problem) => return Ok(Some(Err(problem))),
        };
        let is_cancelled = issued.cancellation.is_some();
        let number = &issued.document.document_number;
        let kind = number.split(' ').next().unwrap_or_default();
        let is_paid = is_paid(kind, is_cancelled);
        let new_id: Option<Uuid> = row.try_get("new_id")?;
        let new_number: Option<String> = row.try_get("new_number")?;
        let replaced_by = new_id.zip(new_number);
        let amount = |name| is_paid.then(|| row.try_get(name)).transpose();
        let withheld: Option<String> = row.try_get("withheld")?;
        Ok(Some(Ok(ShownDocument {
            training: training.unwrap_or(true),
            original_printed: row.try_get("original_printed")?,
            outstanding: amount("outstanding")?,
            to_return: amount("to_return")?,
            withheld: withheld.filter(|_| is_paid),
            outstanding_in_debit_notes: if kind == "ND" {
                None
            } else {
                amount("in_debit_notes")?
            },
            replaced_by: replaced_by.map(|(id, document_number)| DocumentReference {
                id,
                document_number,
            }),
            issued,
        })))
    }
}
