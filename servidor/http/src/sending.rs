// SPDX-License-Identifier: AGPL-3.0-or-later
//! Documents and receipts by email.

use crate::answer::{Answer, Failure, busy};
use crate::asked::Asked;
use crate::company::read_revision;
use crate::documents::to_print;
use crate::people::Places;
use crate::records::USUAL_PAGE;
use crate::refusals::{cannot_email, refused};
use crate::serve::Limits;
use crate::services::Services;
use open_fatura_servidor::{
    EmailMark, EmailMistake, EmailNeeds, EmailOutcome, EmailState, EmailStep, Emails, IssueError,
    Issuer, Mailer, NextEmail, Page, Refusal, RefusedBecause, SendRequest, SentEmail, Settles,
    ToSend, WhichEmails, known_name,
};
use open_fatura_servidor_contract as contract;
use open_fatura_servidor_contract::Day;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use uuid::Uuid;

pub(crate) async fn get_document_emails(
    issuer: &Issuer,
    mailer: Option<&dyn Mailer>,
    asked: &Asked,
) -> Result<Answer, Failure> {
    let emails = issuer.document_emails(mailer, to_print(asked)?).await;
    let company = asked.company()?;
    Answer::json(&shown(emails.map_err(|error| refused(error, company))?))
}

pub(crate) async fn get_receipt_emails(
    issuer: &Issuer,
    mailer: Option<&dyn Mailer>,
    asked: &Asked,
) -> Result<Answer, Failure> {
    let emails = issuer.receipt_emails(mailer, to_print(asked)?).await;
    let company = asked.company()?;
    Answer::json(&shown(emails.map_err(|error| refused(error, company))?))
}

/// The places for the emails on their way, of each company and of all of them.
#[derive(Debug)]
pub(crate) struct Mailing {
    here: Places,
    all: Arc<Semaphore>,
}

impl Mailing {
    pub fn new(limits: &Limits) -> Self {
        Self {
            // Whoever sends can ask again, and nobody has to wait for the mail server of someone else.
            here: Places::new(limits.mailing_of_company, Duration::ZERO),
            all: Arc::new(Semaphore::new(limits.mailing)),
        }
    }

    async fn place(&self, company: Uuid) -> Result<[OwnedSemaphorePermit; 2], Failure> {
        let too_many = || busy().because("too many emails on their way");
        let here = self.here.one_for(&company.to_string()).await;
        let here = here.map_err(|_| too_many())?;
        let all = Arc::clone(&self.all).try_acquire_owned();
        Ok([here, all.map_err(|_| too_many())?])
    }
}

/// Whoever has the messages, and the places for them.
type Post<'a> = (Option<&'a dyn Mailer>, &'a Mailing);

pub(crate) async fn send_document(
    services: &Services,
    (mailer, mailing): Post<'_>,
    asked: &Asked,
) -> Result<Answer, Failure> {
    let (body, company) = (asked.body()?, asked.company()?);
    let request = to_send(asked, &body)?;
    let Services {
        issuer, printing, ..
    } = services;
    let seen = issuer.document_emails(mailer, to_print(asked)?).await;
    if let Some(answer) = asked_before(seen, &request, company)? {
        return Ok(answer);
    }
    let ready = issuer.prepare_document(printing, mailer, request);
    send(services, mailing, company, ready).await
}

pub(crate) async fn send_receipt(
    services: &Services,
    (mailer, mailing): Post<'_>,
    asked: &Asked,
) -> Result<Answer, Failure> {
    let (body, company) = (asked.body()?, asked.company()?);
    let request = to_send(asked, &body)?;
    let Services {
        issuer, printing, ..
    } = services;
    let seen = issuer.receipt_emails(mailer, to_print(asked)?).await;
    if let Some(answer) = asked_before(seen, &request, company)? {
        return Ok(answer);
    }
    let ready = issuer.prepare_receipt(printing, mailer, request);
    send(services, mailing, company, ready).await
}

/// What happened to the same request. It comes before any place: without one, whoever lost the answer would hear that
/// nothing was done.
fn asked_before(
    seen: Result<Emails, IssueError>,
    request: &SendRequest<'_>,
    company: Uuid,
) -> Result<Option<Answer>, Failure> {
    let seen = seen.map_err(|error| refused(error, company))?;
    if seen.sent.iter().any(|it| it.id == request.id) {
        return Answer::json(&shown(seen)).map(Some);
    }
    Ok(None)
}

/// It goes on, and is written down, even if whoever asked is gone (`work.rs`).
///
/// It keeps its place to save until the end. There are fewer places for emails than to save (`Limits::mailing_of_company`), so
/// someone can always issue while the mail server is stuck.
async fn send(
    services: &Services,
    mailing: &Mailing,
    company: Uuid,
    ready: impl Future<Output = Result<ToSend<'_>, IssueError>>,
) -> Result<Answer, Failure> {
    let _on_its_way = mailing.place(company).await?;
    let _place = services.keep_a_place().await?;
    let ready = async { ready.await.map_err(|error| refused(error, company)) };
    Answer::json(&shown(match services.save(false, ready).await? {
        ToSend::Done(emails) => *emails,
        ToSend::Ready(ready) => services.issuer.hand_over(*ready).await,
    }))
}

pub(crate) async fn mark_email_mistake(issuer: &Issuer, asked: &Asked) -> Result<Answer, Failure> {
    let company = asked.company()?;
    let marks = read_revision(asked)?;
    let marked = issuer.mark_email_mistake(company, asked.session()?, asked.id()?, marks);
    let marked = marked.await.map_err(|error| refused(error, company))?;
    Answer::json(&one(marked))
}

pub(crate) async fn take_back_email_mistake(
    issuer: &Issuer,
    asked: &Asked,
) -> Result<Answer, Failure> {
    let company = asked.company()?;
    let marks = read_revision(asked)?;
    let sent = issuer.take_back_email_mistake(company, asked.session()?, asked.id()?, marks);
    let sent = sent.await.map_err(|error| refused(error, company))?;
    Answer::json(&one(sent))
}

pub(crate) async fn erase_sent_address(issuer: &Issuer, asked: &Asked) -> Result<Answer, Failure> {
    let contract::EraseSentAddress { before_the_day } = asked.body()?;
    let company = asked.company()?;
    let erased = issuer.erase_sent_address(company, asked.session()?, asked.id()?, before_the_day);
    let erased = erased.await.map_err(|error| refused(error, company))?;
    Answer::json(&one(erased))
}

pub(crate) async fn list_emails(issuer: &Issuer, asked: &Asked) -> Result<Answer, Failure> {
    let contract::ListEmails {
        customer_id,
        after,
        limit,
    } = asked.query()?;
    let company = asked.company()?;
    let which = customer_id.map_or(WhichEmails::ToSettle, WhichEmails::OfCustomer);
    let limit = limit.unwrap_or(USUAL_PAGE).into();
    let page = issuer.list_emails(company, asked.session()?, which, after.as_deref(), limit);
    let Page { items, next } = page.await.map_err(|error| refused(error, company))?;
    let items = items.into_iter().map(|it| contract::ListedEmail {
        document_id: it.document,
        is_receipt: it.is_receipt,
        document_number: it.document_number,
        customer_id: it.customer_id,
        customer_name: known_name(it.customer_name),
        customer_nif: it.customer_nif,
        sent: one(it.sent),
        needs: it.needs.map(|it| match it {
            EmailNeeds::Customer => contract::EmailNeeds::Customer,
            EmailNeeds::Mistake => contract::EmailNeeds::Mistake,
        }),
        settled: it
            .settled
            .into_iter()
            .map(|it| contract::SettledEmail {
                what: match it.what {
                    Settles::CustomerHasIt => contract::Settles::CustomerHasIt,
                    Settles::MistakeHandled => contract::Settles::MistakeHandled,
                },
                user_code: it.user_code,
                at: it.at,
            })
            .collect(),
    });
    Answer::json(&contract::Page {
        items: items.collect(),
        next,
    })
}

pub(crate) async fn settle_email(issuer: &Issuer, asked: &Asked) -> Result<Answer, Failure> {
    let contract::SettleEmail { what } = asked.body()?;
    let what = match what {
        contract::Settles::CustomerHasIt => Settles::CustomerHasIt,
        contract::Settles::MistakeHandled => Settles::MistakeHandled,
    };
    let company = asked.company()?;
    let settled = issuer.settle_email(company, asked.session()?, asked.id()?, what);
    settled.await.map_err(|error| refused(error, company))?;
    Ok(Answer::nothing())
}

pub(crate) fn state(state: EmailState) -> contract::EmailState {
    let EmailState {
        step,
        at,
        needs_someone,
    } = state;
    contract::EmailState {
        step: match step {
            EmailStep::ToSend => contract::EmailStep::ToSend,
            EmailStep::Sending => contract::EmailStep::Sending,
            EmailStep::Accepted => contract::EmailStep::Accepted,
            EmailStep::Refused => contract::EmailStep::Refused,
            EmailStep::Unknown => contract::EmailStep::Unknown,
            EmailStep::Mistake => contract::EmailStep::Mistake,
        },
        at,
        needs_someone,
    }
}

fn to_send<'a>(
    asked: &'a Asked,
    body: &'a contract::SendByEmail,
) -> Result<SendRequest<'a>, Failure> {
    let contract::SendByEmail {
        id,
        fingerprint,
        address_confirmed,
    } = body;
    Ok(SendRequest {
        company: asked.company()?,
        session: asked.session()?,
        document: asked.id()?,
        id: *id,
        seen: fingerprint,
        address_confirmed: *address_confirmed,
    })
}

fn shown(emails: Emails) -> contract::DocumentEmails {
    let Emails {
        fingerprint,
        next,
        problems,
        sent,
        may_have_been_sent,
    } = emails;
    let next = next.map(|it| {
        let NextEmail {
            to,
            is_test,
            revision,
            is_new_address,
            is_original,
            from_name,
            from,
            reply_to,
            subject,
            text,
        } = it;
        contract::NextEmail {
            to,
            is_test,
            revision,
            is_new_address,
            is_original,
            from_name,
            from,
            reply_to,
            subject,
            text,
        }
    });
    contract::DocumentEmails {
        fingerprint,
        next,
        problems: cannot_email(&problems),
        sent: sent.into_iter().map(one).collect(),
        may_have_been_sent,
    }
}

fn one(sent: SentEmail) -> contract::SentEmail {
    let SentEmail {
        id,
        to,
        revision,
        user_code,
        at,
        is_original,
        outcome,
        refused,
        mistake,
        marks,
        erase_from,
        erased,
    } = sent;
    contract::SentEmail {
        id,
        to,
        revision,
        user_code,
        at,
        is_original,
        outcome: match outcome {
            EmailOutcome::Sending => contract::EmailOutcome::Sending,
            EmailOutcome::Accepted => contract::EmailOutcome::Accepted,
            EmailOutcome::Refused => contract::EmailOutcome::Refused,
            EmailOutcome::Unknown => contract::EmailOutcome::Unknown,
        },
        refused: refused.map(|Refusal { because, detail }| contract::EmailRefusal {
            because: match because {
                RefusedBecause::Address => contract::RefusedBecause::Address,
                RefusedBecause::Later => contract::RefusedBecause::Later,
                RefusedBecause::Message => contract::RefusedBecause::Message,
                RefusedBecause::Installation => contract::RefusedBecause::Installation,
            },
            detail,
        }),
        mistake: mistake
            .map(|EmailMistake { user_code, at }| contract::EmailMistake { user_code, at }),
        marks: marks
            .into_iter()
            .map(
                |EmailMark {
                     is_mistake,
                     user_code,
                     at,
                 }| contract::EmailMark {
                    is_mistake,
                    user_code,
                    at,
                },
            )
            .collect(),
        erase_from: Day(erase_from),
        erased: erased.map(|(user_code, at)| contract::ErasedAddress { user_code, at }),
    }
}
