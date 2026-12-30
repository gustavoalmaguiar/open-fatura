// SPDX-License-Identifier: AGPL-3.0-or-later
//! What the screens show about receipts, and what is still to be received. It changes nothing, except to stop
//! a company whose receipt was changed.

use crate::access::{Session, begin_for};
use crate::integrity::Problem;
use crate::issue::{IssueError, Issuer, refuse};
use crate::list::{DocumentReference, LONGEST_PAGE, Page};
use crate::receipt::{IssuedReceipt, StoredReceipt};
use open_fatura_motor::is_date;
use serde::{Deserialize, Serialize};
use sqlx::postgres::PgConnection;
use sqlx::types::Json;
use sqlx::{AssertSqlSafe, Row};
use uuid::Uuid;

/// A receipt as it was issued, and what whoever shows it has to say.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShownReceipt {
    pub issued: IssuedReceipt,
    pub totals: ReceiptTotals,
    pub training: bool,
    /// The original already left, as a PDF or by email, so the next one won't be the original.
    pub original_printed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReceiptTotals {
    /// What was settled: what was received, and what was withheld.
    pub total: String,
    pub received: String,
    pub withheld: String,
}

/// Which receipts to list. With the two, the ones that are both.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ReceiptFilter {
    pub customer: Option<Uuid>,
    /// Something that the receipt settles, such as an invoice.
    pub document: Option<Uuid>,
}

/// A receipt in a list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReceiptSummary {
    pub id: Uuid,
    pub series_id: Uuid,
    /// Such as `RG A/1`.
    pub document_number: String,
    pub date: String,
    /// Seconds since 1970 (UTC). `None` if someone put something that isn't a time in the database.
    pub saved_at: Option<i64>,
    /// `None` for a final consumer.
    pub customer_id: Option<Uuid>,
    pub customer_name: String,
    pub customer_nif: String,
    pub totals: ReceiptTotals,
    /// How much of it is of the document in the filter. A receipt can settle several.
    pub of_document: Option<String>,
    /// Whoever shows it has to say so.
    pub is_cancelled: bool,
}

/// Which documents to list. Never the two together: one is money to ask for, and the other is money to give
/// back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Owed {
    /// With something still to be received.
    Outstanding,
    /// With more in credit notes and receipts than their total.
    ToReturn,
}

/// An invoice or a debit note with something to receive or to give back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutstandingDocument {
    pub id: Uuid,
    /// `InvoiceType` in SAF-T, such as `FT`.
    pub kind: String,
    /// Such as `FT A/1`.
    pub document_number: String,
    pub date: String,
    /// `None` for a final consumer.
    pub customer_id: Option<Uuid>,
    pub customer_name: String,
    pub customer_nif: String,
    /// The invoice, in a debit note.
    pub corrects: Option<DocumentReference>,
    /// It's in the cash accounting scheme, whose receipts aren't supported yet.
    pub cash_vat: bool,
    pub total: String,
    /// What the credit notes took from it.
    pub credited: String,
    /// What the receipts settled.
    pub settled: String,
    /// What a receipt can still have. Never below zero.
    pub outstanding: String,
    /// What the credit notes and the receipts have above the total.
    pub to_return: String,
}

impl Issuer {
    /// A receipt that was issued, for anyone in the company. One that was changed isn't shown, and stops the
    /// company. The others can still be seen after that.
    pub async fn receipt(
        &self,
        company: Uuid,
        session: &Session,
        receipt: Uuid,
    ) -> Result<ShownReceipt, IssueError> {
        let mut tx = begin_for(&self.pool, company, session).await?;
        match self.show_receipt_in(&mut tx, receipt).await? {
            None => Err(IssueError::NotFound),
            Some(Ok(shown)) => Ok(shown),
            Some(Err(problem)) => Err(refuse(tx, company, problem).await?),
        }
    }

    /// The same, in a transaction that already started. `None` if it isn't there.
    pub(crate) async fn show_receipt_in(
        &self,
        tx: &mut PgConnection,
        receipt: Uuid,
    ) -> Result<Option<Result<ShownReceipt, Problem>>, IssueError> {
        let row = sqlx::query(
            "select issued_receipt_json(r.id) as issued,
                 (select training from series s
                  where s.company_id = current_company() and s.id = r.series_id) as training,
                 is_receipt_printed(r.id) as original_printed
             from receipts r where r.company_id = current_company() and r.id = $1",
        )
        .bind(receipt)
        .fetch_optional(&mut *tx)
        .await?;
        let Some(row) = row else {
            return Ok(None);
        };
        let Json(stored): Json<StoredReceipt> = row.try_get("issued")?;
        // As in a document, without its series it's shown as what every receipt is for now.
        let training: Option<bool> = row.try_get("training")?;
        let issued = match stored.check(&self.keys) {
            Ok(issued) => issued,
            Err(problem) => return Ok(Some(Err(problem))),
        };
        Ok(Some(Ok(ShownReceipt {
            totals: issued.receipt.totals(),
            issued,
            training: training.unwrap_or(true),
            original_printed: row.try_get("original_printed")?,
        })))
    }

    /// The receipts of a company, from the newest to the oldest, in the order they were saved. The cancelled
    /// ones too. `after` is the [`Page::next`] of the page before.
    pub async fn list_receipts(
        &self,
        company: Uuid,
        session: &Session,
        filter: ReceiptFilter,
        after: Option<&str>,
        limit: u16,
    ) -> Result<Page<ReceiptSummary>, IssueError> {
        let limit = limit.clamp(1, LONGEST_PAGE);
        let mut tx = begin_for(&self.pool, company, session).await?;
        // As in the list of documents: receipts never go away.
        let (saved_at, series, number) = match after {
            None => ("infinity".to_string(), Uuid::max(), i64::MAX),
            Some(cursor) => sqlx::query_as(
                "select saved_at::text, series_id, number from receipts
                 where company_id = current_company() and id = $1",
            )
            .bind(
                cursor
                    .parse::<Uuid>()
                    .map_err(|_| IssueError::InvalidCursor)?,
            )
            .fetch_optional(&mut *tx)
            .await?
            .ok_or(IssueError::InvalidCursor)?,
        };
        // Safe, because all of it is written here. Each filter by itself, so that the one of a document can use its index.
        let of_customer = match filter.customer {
            Some(_) => "r.customer_id = $5",
            None => "$5::uuid is null",
        };
        let of_document = match filter.document {
            Some(_) => {
                "r.id = any(array(
                     select l.receipt_id from receipt_lines l
                     where l.company_id = current_company() and l.document_id = $6
                 ))"
            }
            None => "$6::uuid is null",
        };
        let rows: Vec<Json<ReceiptSummary>> = sqlx::query_scalar(AssertSqlSafe(format!(
            "select jsonb_build_object(
                 'id', r.id,
                 'series_id', r.series_id,
                 'document_number', r.document_number,
                 'date', r.date,
                 'saved_at', epoch(r.saved_at),
                 'customer_id', r.customer_id,
                 'customer_name', r.customer_name,
                 'customer_nif', r.customer_nif,
                 'totals', jsonb_build_object(
                     'total', r.total::text,
                     'received', (
                         select coalesce(sum(p.amount), 0.00)::text from receipt_payments p
                         where p.company_id = current_company() and p.receipt_id = r.id
                     ),
                     'withheld', (
                         select coalesce(sum(w.amount), 0.00)::text from receipt_withholdings w
                         where w.company_id = current_company() and w.receipt_id = r.id
                     )
                 ),
                 'of_document', (
                     select l.amount::text from receipt_lines l
                     where l.company_id = current_company() and l.receipt_id = r.id
                         and l.document_id = $6
                 ),
                 'is_cancelled', (
                     select c.receipt_id from receipt_cancellations c
                     where c.company_id = current_company() and c.receipt_id = r.id
                 ) is not null
             )
             from receipts r
             where r.company_id = current_company() and {of_customer} and {of_document}
                 and (r.saved_at, r.series_id, r.number) < ($1::text::timestamptz, $2, $3)
             order by r.saved_at desc, r.series_id desc, r.number desc limit $4"
        )))
        .bind(saved_at)
        .bind(series)
        .bind(number)
        // One more, to know if there is another page.
        .bind(i64::from(limit) + 1)
        .bind(filter.customer)
        .bind(filter.document)
        .fetch_all(&mut *tx)
        .await?;
        let rows: Vec<_> = rows.into_iter().map(|Json(row)| row).collect();
        Ok(page(rows, limit, |last| last.id.to_string()))
    }

    /// What is still to be received, or to be given back, from the oldest: by date, and then by number. Only
    /// invoices and debit notes, which someone pays afterwards. What was received without a receipt still
    /// counts as missing.
    /// Without a customer, the ones of everybody, which is the only way to find the ones of final consumers.
    ///
    /// It looks at every document of the company, because any of them can still be owed.
    pub async fn list_outstanding(
        &self,
        company: Uuid,
        session: &Session,
        what: Owed,
        customer: Option<Uuid>,
        after: Option<&str>,
        limit: u16,
    ) -> Result<Page<OutstandingDocument>, IssueError> {
        let limit = limit.clamp(1, LONGEST_PAGE);
        // The place, and not the document, which may have been paid since then.
        let (date, number, id) = match after {
            None => ("-infinity", 0, Uuid::nil()),
            Some(cursor) => place(cursor).ok_or(IssueError::InvalidCursor)?,
        };
        let (field, sign) = match what {
            Owed::Outstanding => ("outstanding", ">"),
            Owed::ToReturn => ("to_return", "<"),
        };
        let mut tx = begin_for(&self.pool, company, session).await?;
        // `document_balance` for each document would take seconds in a large company. Without a correction of
        // the VAT, what is owed is only the total without the notes and the receipts, so that is enough to
        // choose. With one, all the documents that depend on each other come at once. Safe, because all of it is
        // written here.
        let rows: Vec<(Json<OutstandingDocument>, i64)> = sqlx::query_as(AssertSqlSafe(format!(
            "with notes as materialized (
                 select l.corrects_document_id as invoice, n.id, n.gross,
                     is_credit_note(n.document_number) as is_credit,
                     bool_or(l.charged_vat_percent is not null) as corrects_vat
                 from document_lines l
                     join documents n on n.company_id = current_company() and n.id = l.document_id
                 where l.company_id = current_company() and l.corrects_document_id is not null
                     and not exists (
                         select from cancellations c
                         where c.company_id = current_company() and c.document_id = n.id
                     )
                 group by 1, 2, 3, 4
             ),
             credits as (
                 select invoice as id, sum(gross) as amount from notes where is_credit group by 1
             ),
             receipts_of as (
                 select l.document_id as id, sum(l.amount) as amount from receipt_lines l
                 where l.company_id = current_company() and not exists (
                     select from receipt_cancellations c
                     where c.company_id = current_company() and c.receipt_id = l.receipt_id
                 )
                 group by 1
             ),
             -- An invoice and the debit notes that corrected its VAT depend on each other.
             together as materialized (
                 select b.* from (
                     select distinct invoice from notes where corrects_vat and not is_credit
                 ) n cross join lateral balances_together(n.invoice) b
             ),
             chosen as materialized (
                 select d.id, d.date, d.number from documents d
                     left join credits c on c.id = d.id
                     left join receipts_of r on r.id = d.id
                     left join together t on t.document_id = d.id
                 where d.company_id = current_company() and d.document_number ~ '^(FT|FR|ND) '
                     and ($5::uuid is null or d.customer_id = $5)
                     and (d.date, d.number, d.id) > ($1::text::date, $2, $3)
                     and not exists (
                         select from cancellations c
                         where c.company_id = current_company() and c.document_id = d.id
                     )
                     and case when t.document_id is not null
                         then t.{field} > 0
                         else d.gross {sign} coalesce(c.amount, 0) + coalesce(r.amount, 0)
                             -- It was paid when it was issued.
                             + case when d.document_number ~ '^FR ' then d.gross else 0 end
                     end
                 order by d.date, d.number, d.id limit $4
             )
             select jsonb_build_object(
                 'id', d.id,
                 -- Of the series, so a document whose number was changed doesn't hide the others.
                 'kind', coalesce(
                     (
                         select jsonb_object_agg(s.id, s.kind) from series s
                         where s.company_id = current_company()
                     ) ->> d.series_id::text,
                     split_part(d.document_number, ' ', 1)
                 ),
                 'document_number', d.document_number,
                 'date', d.date,
                 'customer_id', d.customer_id,
                 'customer_name', d.customer_name,
                 'customer_nif', d.customer_nif,
                 'corrects', (
                     select jsonb_build_object('id', l.corrects_document_id,
                         'document_number', l.corrects_document_number)
                     from document_lines l
                     where l.company_id = current_company() and l.document_id = d.id
                         and l.corrects_document_id is not null
                     limit 1
                 ),
                 'cash_vat', d.cash_vat,
                 'total', b.total::text,
                 'credited', b.credited::text,
                 'settled', b.settled::text,
                 'outstanding', b.outstanding::text,
                 'to_return', b.to_return::text
             ), c.number
             from chosen c
                 join documents d on d.company_id = current_company() and d.id = c.id
                 left join together t on t.document_id = c.id
                 cross join lateral (
                     select t.total, t.credited, t.settled, t.outstanding, t.to_return where t.document_id is not null
                     union all
                     select a.* from document_balance(case when t.document_id is null then c.id end) a
                 ) b
             order by c.date, c.number, c.id"
        )))
        .bind(date)
        .bind(number)
        .bind(id)
        .bind(i64::from(limit) + 1)
        .bind(customer)
        .fetch_all(&mut *tx)
        .await?;
        let Page { items, next } = page(rows, limit, |(Json(last), number)| {
            format!("{}.{number}.{}", last.date, last.id)
        });
        Ok(Page {
            items: items.into_iter().map(|(Json(row), _)| row).collect(),
            next,
        })
    }
}

/// `rows` has one more than the limit if there is another page.
fn page<T>(mut rows: Vec<T>, limit: u16, cursor: impl Fn(&T) -> String) -> Page<T> {
    let has_more = rows.len() > usize::from(limit);
    rows.truncate(limit.into());
    Page {
        next: rows.last().filter(|_| has_more).map(cursor),
        items: rows,
    }
}

/// The date, the number and the identifier of the last document of a page.
fn place(cursor: &str) -> Option<(&str, i64, Uuid)> {
    let mut parts = cursor.splitn(3, '.');
    // Postgres has no year 0.
    let date = parts
        .next()
        .filter(|it| is_date(it) && !it.starts_with("0000"))?;
    let number = parts.next()?.parse().ok()?;
    let id = parts.next()?.parse().ok()?;
    Some((date, number, id))
}
