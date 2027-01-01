// SPDX-License-Identifier: AGPL-3.0-or-later
//! Lists what was sent by email, and settles an email without sending another.

use crate::access::{Session, begin_for};
use crate::issue::{IssueError, Issuer};
use crate::list::{LONGEST_PAGE, Page};
use crate::sending::{JSON, SentEmail, one_sent};
use serde::{Deserialize, Serialize};
use sqlx::AssertSqlSafe;
use sqlx::types::Json;
use std::collections::HashMap;
use uuid::Uuid;

/// The last email of a document or of a receipt.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EmailState {
    pub step: EmailStep,
    /// Seconds since 1970 (UTC). `None` if nobody tried.
    pub at: Option<i64>,
    /// This email has [`EmailNeeds`].
    pub needs_someone: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EmailStep {
    /// There is no email yet, and the original can go.
    ToSend,
    Sending,
    Accepted,
    Refused,
    Unknown,
    /// It's marked as one, whatever its outcome.
    Mistake,
}

/// Something that was sent, in a list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListedEmail {
    /// Or the receipt.
    pub document: Uuid,
    pub is_receipt: bool,
    /// Such as `FT A/1`.
    pub document_number: String,
    pub customer_id: Uuid,
    /// As it is in the document: see [`crate::known_name`].
    pub customer_name: String,
    pub customer_nif: String,
    pub sent: SentEmail,
    /// `None` if there is nothing to settle.
    pub needs: Option<EmailNeeds>,
    /// The first one first.
    pub settled: Vec<SettledEmail>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EmailNeeds {
    /// The last email of its document was refused, is unknown, or is a mistake that is already settled and
    /// the customer doesn't have the document yet.
    Customer,
    /// It's marked as a mistake, and that mark isn't settled. Another email doesn't change it.
    Mistake,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Settles {
    /// For an email that was refused, is unknown, or is a mistake that is already settled.
    CustomerHasIt,
    /// For one that is marked. Only an administrator can.
    MistakeHandled,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SettledEmail {
    pub what: Settles,
    pub user_code: String,
    /// Seconds since 1970 (UTC).
    pub at: i64,
}

/// Which emails to list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WhichEmails {
    /// The ones with [`EmailNeeds`].
    ToSettle,
    OfCustomer(Uuid),
}

/// Whether a later one of the same document exists, for an email that is `e`. Never an `exists`: Postgres can answer one by
/// reading all of the rows.
const HAS_ANOTHER: &str = "(case when e.document_id is not null then (
        select n.id from sent_emails n where n.company_id = current_company() and n.document_id = e.document_id
            and (n.at, n.id) > (e.at, e.id) limit 1
    ) else (
        select n.id from sent_emails n where n.company_id = current_company() and n.receipt_id = e.receipt_id
            and (n.at, n.id) > (e.at, e.id) limit 1
    ) end) is not null";

const IS_CANCELLED: &str = "(case when e.document_id is not null then (
        select c.document_id from cancellations c
        where c.company_id = current_company() and c.document_id = e.document_id
    ) else (
        select c.receipt_id from receipt_cancellations c
        where c.company_id = current_company() and c.receipt_id = e.receipt_id
    ) end) is not null";

/// Whether another email of the same document, for an email that is `e`, was accepted and isn't a mistake.
const WAS_ACCEPTED: &str = "(case when e.document_id is not null then (
        select o.id from sent_emails o where o.company_id = current_company() and o.document_id = e.document_id
            and o.outcome = 'accepted' and o.mistake_at is null limit 1
    ) else (
        select o.id from sent_emails o where o.company_id = current_company() and o.receipt_id = e.receipt_id
            and o.outcome = 'accepted' and o.mistake_at is null limit 1
    ) end) is not null";

/// Whether someone took the original of its document on paper. `is_document_printed` also says it of every document from
/// before a copy was put back (`restored.rs`), and nobody gave those to anyone.
const IS_ON_PAPER: &str = "(case when e.document_id is not null then (
        select a.document_id from audit_log a where a.company_id = current_company() and a.document_id = e.document_id
            and a.action = 'printed the original' and a.details -> 'from_a_copy' is null
    ) else (
        select a.document_id from audit_log a where a.company_id = current_company() and a.document_id = e.receipt_id
            and a.action = 'printed the original receipt' and a.details -> 'from_a_copy' is null
    ) end) is not null";

/// [`EmailNeeds`], for an email that is `e`. One that is a mistake went to someone else, so once that is settled it's as if it
/// had failed, unless the customer already has the document, and what was said before the mark doesn't count. The paper also
/// counts after an original was refused. It doesn't after a second copy, because the log doesn't have those.
fn needs() -> String {
    format!(
        "case
             when e.mistake_at is not null and (
                 select s.marks from settled_emails s where s.company_id = current_company() and s.email_id = e.id
                     and s.what = 'mistake_handled' and s.marks = e.marks
             ) is null then 'mistake'
             when e.mistake_at is null and e.outcome = 'accepted' or waits_for_an_answer(e.outcome, e.at) then null
             when {HAS_ANOTHER} or {IS_CANCELLED} then null
             when (
                 select s.marks from settled_emails s where s.company_id = current_company() and s.email_id = e.id
                     and s.what = 'customer_has_it' and (e.mistake_at is null or s.marks = e.marks) limit 1
             ) is not null then null
             when e.mistake_at is not null and {WAS_ACCEPTED} then null
             when (e.mistake_at is not null or e.outcome = 'refused' and e.is_original) and {IS_ON_PAPER} then null
             else 'customer'
         end"
    )
}

impl Issuer {
    /// The last email of each of these documents. The cancelled ones aren't in the answer, nor the ones without an email that
    /// can't go either. `can_send` is whether there is a mail server.
    pub async fn document_email_states(
        &self,
        company: Uuid,
        session: &Session,
        documents: &[Uuid],
        can_send: bool,
    ) -> Result<HashMap<Uuid, EmailState>, IssueError> {
        let of = (
            "documents",
            "document_id",
            "is_document_printed",
            "is_document_about_a_recovered_one",
        );
        self.email_states(company, session, documents, can_send, of)
            .await
    }

    /// The same for receipts.
    pub async fn receipt_email_states(
        &self,
        company: Uuid,
        session: &Session,
        receipts: &[Uuid],
        can_send: bool,
    ) -> Result<HashMap<Uuid, EmailState>, IssueError> {
        let of = (
            "receipts",
            "receipt_id",
            "is_receipt_printed",
            "is_receipt_about_a_recovered_one",
        );
        self.email_states(company, session, receipts, can_send, of)
            .await
    }

    /// What counts is when the customer accepted, and not when their address changed. `restoration` keeps documents from before a copy of the database was put back out of [`EmailStep::ToSend`], because
    /// that copy may not have the email that went.
    async fn email_states(
        &self,
        company: Uuid,
        session: &Session,
        ids: &[Uuid],
        can_send: bool,
        (table, of, is_printed, is_recovered): (&str, &str, &str, &str),
    ) -> Result<HashMap<Uuid, EmailState>, IssueError> {
        let mut tx = begin_for(&self.pool, company, session).await?;
        let cancelled = match of {
            "document_id" => "cancellations",
            _ => "receipt_cancellations",
        };
        let needs = needs();
        // Safe, because all of it is written here.
        let states = AssertSqlSafe(format!(
            "select d.id, coalesce((
                 select jsonb_build_object(
                     'step', case when e.mistake_at is not null then 'mistake'
                         else coalesce(e.outcome, case when waits_for_an_answer(e.outcome, e.at)
                             then 'sending' else 'unknown' end) end,
                     'at', epoch(e.at),
                     'needs_someone', ({needs}) is not null
                 )
                 from sent_emails e where e.company_id = current_company() and e.{of} = d.id
                 order by e.at desc, e.id desc limit 1
             ), case when $2 and not {is_printed}(d.id) and not {is_recovered}(d.id)
                 and coalesce((
                     select date_trunc('second', min(c.at)) <= d.saved_at from customer_emails c
                     where c.company_id = current_company() and c.customer_id = d.customer_id and c.revision > coalesce((
                         select max(n.revision) from customer_emails n
                         where n.company_id = current_company() and n.customer_id = d.customer_id
                             and (n.answer is null or n.answer not in ('word', 'writing', 'contract')
                                 or n.restoration < last_restoration())
                     ), 0)
                 ), false)
                 then jsonb_build_object('step', 'to_send', 'at', null, 'needs_someone', false) end)
             from {table} d
             where d.company_id = current_company() and d.id = any($1) and (
                 select c.{of} from {cancelled} c where c.company_id = current_company() and c.{of} = d.id
             ) is null"
        ));
        let states: Vec<(Uuid, Option<Json<EmailState>>)> = sqlx::query_as(states)
            .bind(ids)
            .bind(can_send)
            .fetch_all(&mut *tx)
            .await?;
        let states = states.into_iter();
        Ok(states
            .filter_map(|(id, state)| Some((id, state?.0)))
            .collect())
    }

    /// From the newest to the oldest. `after` is the [`Page::next`] of the page before.
    pub async fn list_emails(
        &self,
        company: Uuid,
        session: &Session,
        which: WhichEmails,
        after: Option<&str>,
        limit: u16,
    ) -> Result<Page<ListedEmail>, IssueError> {
        let limit = limit.clamp(1, LONGEST_PAGE);
        let mut tx = begin_for(&self.pool, company, session).await?;
        // They never go away, so the last one is enough to go on from it.
        let (at, id) = match after {
            None => ("infinity".to_string(), Uuid::max()),
            Some(cursor) => sqlx::query_as(
                "select at::text, id from sent_emails where company_id = current_company() and id = $1",
            )
            .bind(cursor.parse::<Uuid>().map_err(|_| IssueError::InvalidCursor)?)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or(IssueError::InvalidCursor)?,
        };
        let needs = needs();
        let (chosen, customer) = match which {
            // The first condition is the one of the index `sent_emails_to_settle`.
            WhichEmails::ToSettle => (
                format!(
                    "(e.outcome is distinct from 'accepted' or e.mistake_at is not null)
                     and $4::uuid is null and ({needs}) is not null"
                ),
                None,
            ),
            WhichEmails::OfCustomer(customer) => ("e.customer_id = $4".into(), Some(customer)),
        };
        // Safe, because all of it is written here.
        let emails = AssertSqlSafe(format!(
            "with page as materialized (
                 select e.* from sent_emails e where e.company_id = current_company() and {chosen}
                     and (e.at, e.id) < ($1::text::timestamptz, $2)
                 order by e.at desc, e.id desc limit $3
             )
             select jsonb_build_object(
                 'document', coalesce(e.document_id, e.receipt_id),
                 'is_receipt', e.receipt_id is not null,
                 'document_number', coalesce(d.document_number, r.document_number),
                 'customer_id', e.customer_id,
                 'customer_name', coalesce(d.customer_name, r.customer_name),
                 'customer_nif', coalesce(d.customer_nif, r.customer_nif),
                 'sent', (select {JSON} from sent_emails e where e.company_id = current_company() and e.id = p.id),
                 'needs', {needs},
                 'settled', (
                     select coalesce(jsonb_agg(jsonb_build_object(
                         'what', s.what, 'user_code', s.user_code, 'at', epoch(s.at)) order by s.at, s.what), '[]')
                     from settled_emails s where s.company_id = current_company() and s.email_id = e.id
                 )
             )
             from page p join sent_emails e on e.company_id = current_company() and e.id = p.id
                 left join documents d on d.company_id = current_company() and d.id = e.document_id
                 left join receipts r on r.company_id = current_company() and r.id = e.receipt_id
             order by e.at desc, e.id desc"
        ));
        let rows: Vec<Json<ListedEmail>> = sqlx::query_scalar(emails)
            .bind(at)
            .bind(id)
            // One more, to know if there is another page.
            .bind(i64::from(limit) + 1)
            .bind(customer)
            .fetch_all(&mut *tx)
            .await?;
        let mut items: Vec<_> = rows.into_iter().map(|Json(it)| it).collect();
        let has_more = items.len() > usize::from(limit);
        items.truncate(limit.into());
        let last = items.last().filter(|_| has_more);
        Ok(Page {
            next: last.map(|it| it.sent.id.to_string()),
            items,
        })
    }

    /// Asking twice changes nothing.
    pub async fn settle_email(
        &self,
        company: Uuid,
        session: &Session,
        id: Uuid,
        what: Settles,
    ) -> Result<(), IssueError> {
        let mut tx = begin_for(&self.pool, company, session).await?;
        if one_sent(&mut tx, id).await?.is_none() {
            return Err(IssueError::NotFound);
        }
        // `follow_the_rules_of_settling` and the policies refuse whoever can't.
        let settled = sqlx::query(
            "insert into settled_emails (company_id, email_id, what)
             values (current_company(), $1, $2::jsonb #>> '{}') on conflict do nothing",
        )
        .bind(id)
        .bind(Json(what))
        .execute(&mut *tx)
        .await;
        if let Err(error) = settled {
            let rule = error.as_database_error().and_then(|it| it.constraint());
            return Err(match rule {
                Some("nothing_to_settle") => IssueError::NothingToSettle,
                _ => error.into(),
            });
        }
        tx.commit().await?;
        Ok(())
    }
}
