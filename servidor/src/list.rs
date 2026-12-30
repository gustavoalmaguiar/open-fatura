// SPDX-License-Identifier: AGPL-3.0-or-later
//! Lists, one page at a time. Each page goes on from the last row of the one before, so it takes the
//! same time wherever it is, and nothing shows twice or gets lost if someone writes in the meantime.

use crate::access::{Session, begin_for};
use crate::issue::{IssueError, Issuer};
use crate::reading::is_paid;
use crate::writing::Actor;
use serde::{Deserialize, Serialize};
use sqlx::types::Json;
use sqlx::{AssertSqlSafe, Row};
use uuid::Uuid;

/// The year 10000, in microseconds since 1970. No draft is from after it, and Postgres can still turn
/// it into a time.
const LATEST: i64 = 253_402_300_800_000_000;

/// The most rows in a page.
pub(crate) const LONGEST_PAGE: u16 = 200;

/// Part of a list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Page<T> {
    pub items: Vec<T>,
    /// Where the next page starts. `None` in the last one. It's only to give back.
    pub next: Option<String>,
}

/// A draft in a list. It isn't checked, and neither is the invoice that a note corrects.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DraftSummary {
    pub id: Uuid,
    pub revision: i64,
    pub created_by: Option<Actor>,
    pub changed_by: Option<Actor>,
    /// Seconds since 1970 (UTC). `None` if nobody saved it since this is kept.
    pub changed_at: Option<i64>,
    pub series_id: Uuid,
    pub date: Option<String>,
    /// In a note, the one in the invoice. In others, `None` for a final consumer, or if nobody chose
    /// it yet.
    pub customer_name: Option<String>,
    /// As in the name. `None` also if the record has none, and `999999990` in a note to a final consumer.
    pub customer_nif: Option<String>,
    pub customer_missing: bool,
    /// The number of the invoice that a note corrects.
    pub corrects: Option<String>,
    pub lines: u32,
}

/// A document in a list. Nothing checks whether it's still as it was issued, so it isn't for printing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocumentSummary {
    pub id: Uuid,
    pub series_id: Uuid,
    /// `InvoiceType` in SAF-T, such as `FT`. Notes are here too, and are never shown as invoices. It's the one of
    /// the series, so a document whose number was changed doesn't hide the others.
    pub kind: String,
    /// Such as `FT A/1`.
    pub document_number: String,
    pub date: String,
    /// Seconds since 1970 (UTC). `None` if someone put there something that isn't a time.
    pub saved_at: Option<i64>,
    /// `None` for a final consumer.
    pub customer_id: Option<Uuid>,
    pub customer_name: String,
    pub customer_nif: String,
    pub net: String,
    pub vat: String,
    pub gross: String,
    pub is_cancelled: bool,
    /// The invoice that a note corrects.
    pub corrects: Option<DocumentReference>,
    /// Some credit note over it still counts, even if it's only for part of it.
    pub is_credited: bool,
    /// As in [`ShownDocument`](crate::ShownDocument).
    pub outstanding: Option<String>,
    pub to_return: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocumentReference {
    pub id: Uuid,
    /// Such as `FT A/1`.
    pub document_number: String,
}

/// Where a list of drafts goes on: the time of the last one, in microseconds since 1970, and its
/// identifier. It works even if someone deletes that draft.
fn draft_cursor(created_at: i64, id: Uuid) -> String {
    format!("{created_at}-{}", id.simple())
}

fn read_draft_cursor(cursor: &str) -> Result<(i64, Uuid), IssueError> {
    let read = || {
        let (created_at, id) = cursor.split_once('-')?;
        Some((created_at.parse().ok()?, id.parse().ok()?))
    };
    read()
        .filter(|(created_at, _)| (0..=LATEST).contains(created_at))
        .ok_or(IssueError::InvalidCursor)
}

impl Issuer {
    /// The drafts of a company, from the newest to the oldest. The order is the one in which they were
    /// created, which doesn't change when someone saves them. `after` is the [`Page::next`] of the
    /// page before.
    pub async fn list_drafts(
        &self,
        company: Uuid,
        session: &Session,
        after: Option<&str>,
        limit: u16,
    ) -> Result<Page<DraftSummary>, IssueError> {
        let after = after.map(read_draft_cursor).transpose()?;
        let (created_at, id) = after.unwrap_or((LATEST, Uuid::max()));
        let limit = limit.clamp(1, LONGEST_PAGE);
        let mut tx = begin_for(&self.pool, company, session).await?;
        let mut rows = sqlx::query(
            "select d.id, (extract(epoch from d.created_at) * 1000000)::bigint as created_at,
                 jsonb_build_object(
                     'id', d.id,
                     'revision', d.revision,
                     'created_by', case when d.created_by is not null then
                         jsonb_build_object('kind', d.created_by_kind, 'name', d.created_by) end,
                     'changed_by', case when d.changed_by is not null then
                         jsonb_build_object('kind', d.changed_by_kind, 'name', d.changed_by) end,
                     'changed_at', epoch(d.changed_at),
                     'series_id', d.series_id,
                     'date', d.date,
                     'customer_name', coalesce(i.customer_name, (
                         select c.name from customers c
                         where c.company_id = current_company() and c.id = d.customer_id
                     )),
                     'customer_nif', coalesce(i.customer_nif, (
                         select c.nif from customers c
                         where c.company_id = current_company() and c.id = d.customer_id
                     )),
                     'customer_missing', customer_is_missing(
                         d.customer_id, d.final_consumer, d.corrects_document_id
                     ),
                     'corrects', i.document_number,
                     'lines', (
                         select count(*) from draft_lines l
                         where l.company_id = current_company() and l.draft_id = d.id
                     )
                 ) as summary
             from drafts d
                 left join documents i
                     on i.company_id = current_company() and i.id = d.corrects_document_id
             where d.company_id = current_company()
                 and (d.created_at, d.id)
                     < (timestamptz 'epoch' + $1::bigint * interval '1 microsecond', $2)
             order by d.created_at desc, d.id desc limit $3",
        )
        .bind(created_at)
        .bind(id)
        // One more, to know if there is another page.
        .bind(i64::from(limit) + 1)
        .fetch_all(&mut *tx)
        .await?;
        let has_more = rows.len() > usize::from(limit);
        rows.truncate(limit.into());
        let next = match rows.last() {
            Some(last) if has_more => Some(draft_cursor(
                last.try_get("created_at")?,
                last.try_get("id")?,
            )),
            _ => None,
        };
        let items = rows.iter().map(|row| {
            let Json(summary) = row.try_get::<Json<DraftSummary>, _>("summary")?;
            Ok(summary)
        });
        Ok(Page {
            items: items.collect::<Result<_, sqlx::Error>>()?,
            next,
        })
    }

    /// The documents of a company, from the newest to the oldest, in the order they were saved. The
    /// cancelled ones too. With a customer, only the ones of that record. `after` is the
    /// [`Page::next`] of the page before.
    pub async fn list_documents(
        &self,
        company: Uuid,
        session: &Session,
        customer: Option<Uuid>,
        after: Option<&str>,
        limit: u16,
    ) -> Result<Page<DocumentSummary>, IssueError> {
        let limit = limit.clamp(1, LONGEST_PAGE);
        let mut tx = begin_for(&self.pool, company, session).await?;
        // Documents never go away, so the identifier of the last one is enough to go on from it. All
        // of this is read before, because a `coalesce` in the query would keep Postgres from using the
        // index.
        let (saved_at, series, number) = match after {
            None => ("infinity".to_string(), Uuid::max(), i64::MAX),
            Some(cursor) => sqlx::query_as(
                "select saved_at::text, series_id, number from documents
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
        // The types of the series are read once for the whole page.
        //
        // Safe, because both are written here. The query has no `exists` over other tables: Postgres can
        // answer one by reading all of their rows.
        let of_customer = match customer {
            Some(_) => "d.customer_id = $5",
            None => "$5::uuid is null",
        };
        let rows: Vec<Json<DocumentSummary>> = sqlx::query_scalar(AssertSqlSafe(format!(
            "with page as materialized (
                 select d.* from documents d
                 where d.company_id = current_company() and {of_customer}
                     and (d.saved_at, d.series_id, d.number) < ($1::text::timestamptz, $2, $3)
                 order by d.saved_at desc, d.series_id desc, d.number desc limit $4
             ),
             -- Several documents of the page can be of the same invoice, and what is owed of all of them comes together.
             -- Nothing for what was cancelled, because nobody pays it.
             owed as materialized (
                 select b.* from (
                     select distinct settled_with(d.id) as id from page d
                     where (
                         select c.document_id from cancellations c
                         where c.company_id = current_company() and c.document_id = d.id
                     ) is null
                 ) f cross join lateral balances_together(f.id) b
             )
             select jsonb_build_object(
                 'id', d.id,
                 'series_id', d.series_id,
                 'kind', coalesce(
                     (
                         select jsonb_object_agg(s.id, s.kind) from series s
                         where s.company_id = current_company()
                     ) ->> d.series_id::text,
                     split_part(d.document_number, ' ', 1)
                 ),
                 'document_number', d.document_number,
                 'date', d.date,
                 'saved_at', epoch(d.saved_at),
                 'customer_id', d.customer_id,
                 'customer_name', d.customer_name,
                 'customer_nif', d.customer_nif,
                 'net', d.net::text,
                 'vat', d.vat::text,
                 'gross', d.gross::text,
                 'is_cancelled', (
                     select c.document_id from cancellations c
                     where c.company_id = current_company() and c.document_id = d.id
                 ) is not null,
                 'corrects', (
                     select jsonb_build_object('id', l.corrects_document_id,
                         'document_number', l.corrects_document_number)
                     from document_lines l
                     where l.company_id = current_company() and l.document_id = d.id
                         and l.corrects_document_id is not null
                     limit 1
                 ),
                 'is_credited', (
                     select n.id from document_lines l
                         join documents n on n.company_id = current_company() and n.id = l.document_id
                     where l.company_id = current_company() and l.corrects_document_id = d.id
                         and is_credit_note(n.document_number)
                         and not exists (
                             select from cancellations c
                             where c.company_id = current_company() and c.document_id = n.id
                         )
                     limit 1
                 ) is not null,
                 'outstanding', owed.outstanding::text,
                 'to_return', owed.to_return::text
             )
             from page d left join owed on owed.document_id = d.id
             order by d.saved_at desc, d.series_id desc, d.number desc"
        )))
        .bind(saved_at)
        .bind(series)
        .bind(number)
        // One more, to know if there is another page.
        .bind(i64::from(limit) + 1)
        .bind(customer)
        .fetch_all(&mut *tx)
        .await?;
        let mut items: Vec<_> = rows.into_iter().map(|Json(row)| row).collect();
        for item in &mut items {
            if !is_paid(&item.kind, item.is_cancelled) {
                (item.outstanding, item.to_return) = (None, None);
            }
        }
        let has_more = items.len() > usize::from(limit);
        items.truncate(limit.into());
        let last = items.last().filter(|_| has_more);
        Ok(Page {
            next: last.map(|last| last.id.to_string()),
            items,
        })
    }
}
