// SPDX-License-Identifier: AGPL-3.0-or-later
//! Where a customer receives documents by email, and whether they accepted it. It's never in a document, in a list or in
//! the logs. SAF-T has the address (docs/base-de-dados.md).

use crate::access::{Session, begin_for};
use crate::issue::{IssueError, Issuer};
use crate::list::{LONGEST_PAGE, Page};
use crate::problem::{FieldProblem, ProblemCode};
use crate::records::RecordError;
use crate::writing::{begin_to_write, finish_writing};
use serde::{Deserialize, Serialize};
use sqlx::postgres::PgConnection;
use sqlx::types::Json;
use uuid::Uuid;

/// What a customer said about receiving documents by email. The law doesn't say in which way they accept.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EmailAnswer {
    /// Nobody asked yet. It isn't a no.
    NotAsked,
    /// They don't want it, or took back what they had said.
    Refused,
    /// They said yes.
    Word,
    /// They wrote it, in an email or a message.
    Writing,
    Contract,
}

/// Why an address can go away from the history.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErasedBecause {
    /// It proves nothing.
    NeverAccepted,
    /// It was someone else's, whatever was written about it.
    WrongPerson,
}

/// What someone writes. The two always go together, so nobody can change the address and leave the acceptance of the other.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EmailContent {
    pub email: Option<String>,
    /// Always with an address, and never without one.
    pub answer: Option<EmailAnswer>,
}

/// Who erased an address, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Erasure {
    pub because: ErasedBecause,
    pub user_code: String,
    /// Seconds since 1970 (UTC).
    pub at: i64,
}

/// What someone saved once. Only its address can go away.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EmailChange {
    pub revision: i64,
    /// The code of whoever saved it.
    pub user_code: String,
    /// Seconds since 1970 (UTC).
    pub at: i64,
    pub content: EmailContent,
    /// The address was there, and someone erased it.
    pub erased: Option<Erasure>,
}

/// What counts now.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CustomerEmail {
    /// `None` while nobody ever wrote one.
    pub last: Option<EmailChange>,
    /// It came with a copy of the database that was put back, and someone may have changed it, or the customer may have
    /// taken it back, after the copy was made.
    pub is_from_a_copy: bool,
}

/// Why a document can't go by email. Each one is another thing to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CannotSend {
    NoEmail,
    /// Someone has to ask the customer (Decreto-Lei n.º 28/2019, article 12(1)).
    NotAsked,
    /// They get it in another way.
    Refused,
    /// Someone has to say that it's still right.
    FromACopy,
}

/// How a row is read, from a table that is `e`.
const JSON: &str =
    "jsonb_build_object('revision', e.revision, 'user_code', e.user_code, 'at', epoch(e.at),
    'content', jsonb_build_object('email', e.email, 'answer', e.answer),
    'erased', case when e.erased_at is not null then jsonb_build_object(
        'because', e.erased_because, 'user_code', e.erased_by, 'at', epoch(e.erased_at)) end)";

/// The longest address, with the `@` (RFC 5321, 4.5.3.1.3, without the brackets around it).
const LONGEST: usize = 254;

/// Whether this is a single address, as most servers take them (RFC 5321, 4.1.2). There is no name around it, nor anything
/// between quotes. Whether someone reads it, only a message can tell.
pub fn is_address(text: &str) -> bool {
    let Some((local, domain)) = text.rsplit_once('@') else {
        return false;
    };
    let is_atom = |atom: &str| {
        let right = |it: u8| it.is_ascii_alphanumeric() || b"!#$%&'*+-/=?^_`{|}~".contains(&it);
        !atom.is_empty() && atom.bytes().all(right)
    };
    let is_label = |label: &str| {
        let right = |it: u8| it.is_ascii_alphanumeric() || it == b'-';
        (1..=63).contains(&label.len())
            && label.bytes().all(right)
            && !label.starts_with('-')
            && !label.ends_with('-')
    };
    let labels: Vec<_> = domain.split('.').collect();
    text.len() <= LONGEST
        && local.len() <= 64
        && local.split('.').all(is_atom)
        // It's right, but a program that gets it in its command line would take it for an option.
        && !local.starts_with('-')
        && labels.len() > 1
        && labels.iter().all(|it| is_label(it))
        // Nobody has a number for a last name. It would be the address of a machine.
        && labels.last().is_some_and(|it| !it.bytes().all(|it| it.is_ascii_digit()))
}

impl EmailContent {
    fn problems(&self) -> Vec<FieldProblem> {
        let problem = match (&self.email, self.answer) {
            (Some(email), _) if !is_address(email) => (ProblemCode::InvalidEmail, "email"),
            (Some(_), None) => (ProblemCode::Required, "answer"),
            (None, Some(_)) => (ProblemCode::Required, "email"),
            _ => return Vec::new(),
        };
        vec![FieldProblem::new(problem.0, problem.1)]
    }
}

impl CustomerEmail {
    /// Where a document can go, and the revision that says so.
    pub fn to_send(&self) -> Result<(&str, i64), CannotSend> {
        let last = self.last.as_ref();
        let (email, last) = last
            .and_then(|it| Some((it.content.email.as_deref()?, it)))
            .ok_or(CannotSend::NoEmail)?;
        // Before the answer, because that one may not be right either.
        if self.is_from_a_copy {
            return Err(CannotSend::FromACopy);
        }
        match last.content.answer {
            None | Some(EmailAnswer::NotAsked) => Err(CannotSend::NotAsked),
            Some(EmailAnswer::Refused) => Err(CannotSend::Refused),
            Some(EmailAnswer::Word | EmailAnswer::Writing | EmailAnswer::Contract) => {
                Ok((email, last.revision))
            }
        }
    }

    /// The same as [`Self::read`], and nobody changes it until the end of the transaction.
    pub(crate) async fn lock(
        tx: &mut PgConnection,
        customer: Uuid,
    ) -> Result<Option<Self>, sqlx::Error> {
        // The next statement sees what someone saved while this one waited.
        sqlx::query(
            "select from customers where company_id = current_company() and id = $1
             for no key update",
        )
        .bind(customer)
        .execute(&mut *tx)
        .await?;
        Self::read(tx, customer).await
    }

    /// `None` if there is no such customer.
    pub(crate) async fn read(
        tx: &mut PgConnection,
        customer: Uuid,
    ) -> Result<Option<Self>, sqlx::Error> {
        let read = sqlx::AssertSqlSafe(format!(
            "select e.change, coalesce(e.restoration < last_restoration(), false)
             from customers c left join lateral (
                 select {JSON} as change, e.restoration from customer_emails e
                 where e.company_id = current_company() and e.customer_id = c.id
                 order by e.revision desc limit 1
             ) e on true
             where c.company_id = current_company() and c.id = $1"
        ));
        let found: Option<(Option<Json<EmailChange>>, bool)> = sqlx::query_as(read)
            .bind(customer)
            .fetch_optional(tx)
            .await?;
        Ok(found.map(|(last, is_from_a_copy)| Self {
            last: last.map(|Json(it)| it),
            is_from_a_copy,
        }))
    }
}

impl Issuer {
    pub async fn customer_email(
        &self,
        company: Uuid,
        session: &Session,
        customer: Uuid,
    ) -> Result<CustomerEmail, IssueError> {
        let mut tx = begin_for(&self.pool, company, session).await?;
        let found = CustomerEmail::read(&mut tx, customer).await?;
        found.ok_or(IssueError::NotFound)
    }

    /// Saves it, if what is there is still what someone read: `revision` is `None` if there was nothing. As with a record,
    /// asking twice for the same change is a success. Saving what is already there changes nothing, unless it came from a
    /// copy: then someone says that it's still right.
    pub async fn save_customer_email(
        &self,
        company: Uuid,
        session: &Session,
        customer: Uuid,
        revision: Option<i64>,
        content: &EmailContent,
    ) -> Result<CustomerEmail, RecordError<CustomerEmail>> {
        let (mut tx, _) = begin_to_write(&self.pool, company, session).await?;
        let saved = CustomerEmail::lock(&mut tx, customer).await?;
        let saved = saved.ok_or(RecordError::Other(IssueError::NotFound))?;
        let last = saved.last.as_ref();
        let is_same = last.is_some_and(|it| it.content == *content);
        let now = last.map(|it| it.revision);
        if now != revision {
            // Maybe with this same request. If someone else saved the same, nothing is lost either.
            return if revision < now && is_same && !saved.is_from_a_copy {
                Ok(saved)
            } else {
                Err(RecordError::Changed(Box::new(saved)))
            };
        }
        if is_same && !saved.is_from_a_copy {
            return Ok(saved);
        }
        let problems = content.problems();
        if !problems.is_empty() {
            return Err(RecordError::Invalid(problems));
        }
        sqlx::query(
            "insert into customer_emails (company_id, customer_id, revision, email, answer)
             select current_company(), $1, $2, c.email, c.answer
             from jsonb_to_record($3) as c(email text, answer text)",
        )
        .bind(customer)
        .bind(now.unwrap_or(0) + 1)
        .bind(Json(content))
        .execute(&mut *tx)
        .await?;
        let saved = CustomerEmail::read(&mut tx, customer).await?;
        let saved = saved.ok_or(RecordError::Other(IssueError::NotFound))?;
        finish_writing(tx).await?;
        Ok(saved)
    }

    /// Takes the address of a change out of the history, and out of every other change of this customer that has it. Who,
    /// when and what the customer said stay. Not the address that counts now, nor one that the customer accepted, unless
    /// it was someone else's. Asking twice is a success.
    pub async fn erase_customer_email(
        &self,
        company: Uuid,
        session: &Session,
        customer: Uuid,
        revision: i64,
        because: ErasedBecause,
    ) -> Result<(), RecordError<CustomerEmail>> {
        let (mut tx, _) = begin_to_write(&self.pool, company, session).await?;
        let missing = || RecordError::Other(IssueError::NotFound);
        CustomerEmail::lock(&mut tx, customer)
            .await?
            .ok_or_else(missing)?;
        let email: Option<Option<String>> = sqlx::query_scalar(
            "select email from customer_emails
             where company_id = current_company() and customer_id = $1 and revision = $2",
        )
        .bind(customer)
        .bind(revision)
        .fetch_optional(&mut *tx)
        .await?;
        // There may be nothing to erase, or someone already did it.
        let Some(email) = email.ok_or_else(missing)? else {
            return Ok(());
        };
        sqlx::query(
            "update customer_emails set email = null, erased_because = $3::jsonb #>> '{}'
             where company_id = current_company() and customer_id = $1 and lower(email) = lower($2)",
        )
        .bind(customer)
        .bind(email)
        .bind(Json(because))
        .execute(&mut *tx)
        .await?;
        Ok(finish_writing(tx).await?)
    }

    /// All that was ever saved, the last one first. `after` is the [`Page::next`] of the page before.
    pub async fn customer_email_changes(
        &self,
        company: Uuid,
        session: &Session,
        customer: Uuid,
        after: Option<&str>,
        limit: u16,
    ) -> Result<Page<EmailChange>, IssueError> {
        let after = after.map(str::parse::<i64>).transpose();
        let after = after.map_err(|_| IssueError::InvalidCursor)?;
        let limit = usize::from(limit.clamp(1, LONGEST_PAGE));
        let mut tx = begin_for(&self.pool, company, session).await?;
        CustomerEmail::read(&mut tx, customer)
            .await?
            .ok_or(IssueError::NotFound)?;
        let list = sqlx::AssertSqlSafe(format!(
            "select {JSON} from customer_emails e
             where e.company_id = current_company() and e.customer_id = $1
                 and ($2::bigint is null or e.revision < $2)
             order by e.revision desc limit $3"
        ));
        let rows: Vec<Json<EmailChange>> = sqlx::query_scalar(list)
            .bind(customer)
            .bind(after)
            // One more, to know if there is another page.
            .bind(i64::try_from(limit).unwrap_or(i64::MAX) + 1)
            .fetch_all(&mut *tx)
            .await?;
        let mut items: Vec<_> = rows.into_iter().map(|Json(it)| it).collect();
        let has_more = items.len() > limit;
        items.truncate(limit);
        let last = items.last().filter(|_| has_more);
        Ok(Page {
            next: last.map(|it| it.revision.to_string()),
            items,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_only_one_address() {
        let longest = format!(
            "a@{}.pt",
            [
                "b".repeat(63),
                "c".repeat(63),
                "d".repeat(63),
                "e".repeat(57)
            ]
            .join(".")
        );
        assert_eq!(longest.len(), 254);
        for right in [
            "nome@exemplo.pt",
            "nome.apelido+faturas@sub.exemplo.pt",
            "o'neil@exemplo.pt",
            "a@b.c",
            "1@2.pt",
            "a-b-@exemplo.pt",
            "x@xn--caf-dma.example",
            &format!("{}@exemplo.pt", "a".repeat(64)),
            &longest,
        ] {
            assert!(is_address(right), "{right}");
        }
        for wrong in [
            "",
            "@",
            "nome",
            "nome@",
            "@exemplo.pt",
            "nome@exemplo",
            "nome@exemplo.pt ",
            " nome@exemplo.pt",
            "no me@exemplo.pt",
            // More than one, or something else in the message.
            "a@exemplo.pt,b@exemplo.pt",
            "a@exemplo.pt;b@exemplo.pt",
            "a@exemplo.pt b@exemplo.pt",
            "a@b@exemplo.pt",
            "a@exemplo.pt\nBcc: b@exemplo.pt",
            "a@exemplo.pt\r\nBcc: b@exemplo.pt",
            "a@exemplo.pt\n",
            "a\0@exemplo.pt",
            "Nome <a@exemplo.pt>",
            "<a@exemplo.pt>",
            "\"a b\"@exemplo.pt",
            "a(b)@exemplo.pt",
            "mailto:a@exemplo.pt",
            // Not every server takes them.
            "joão@exemplo.pt",
            "nome@exémplo.pt",
            "nome\u{200b}@exemplo.pt",
            ".a@exemplo.pt",
            "a.@exemplo.pt",
            "a..b@exemplo.pt",
            "-oQ@exemplo.pt",
            "-@exemplo.pt",
            "a@.pt",
            "a@exemplo..pt",
            "a@exemplo.pt.",
            "a@-exemplo.pt",
            "a@exemplo-.pt",
            "a@exem_plo.pt",
            "a@127.0.0.1",
            "a@[127.0.0.1]",
            &format!("{}@exemplo.pt", "a".repeat(65)),
            &format!("a@{}.pt", "b".repeat(64)),
            &format!("a{longest}"),
        ] {
            assert!(!is_address(wrong), "{wrong:?}");
        }
    }
}
