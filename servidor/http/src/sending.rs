// SPDX-License-Identifier: AGPL-3.0-or-later
//! Documents and receipts by email.

use crate::answer::{Answer, Failure};
use crate::asked::Asked;
use crate::documents::to_print;
use crate::refusals::{cannot_email, refused};
use open_fatura_servidor::{
    EmailMistake, EmailOutcome, Emails, Issuer, Mailer, NextEmail, PrintingProgram, Refusal,
    RefusedBecause, SendRequest, SentEmail,
};
use open_fatura_servidor_contract as contract;
use open_fatura_servidor_contract::Day;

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

/// It goes on, and is written down, even if whoever asked is gone (`work.rs`).
pub(crate) async fn send_document(
    issuer: &Issuer,
    program: &PrintingProgram,
    mailer: Option<&dyn Mailer>,
    asked: &Asked,
) -> Result<Answer, Failure> {
    let body = asked.body()?;
    let sent = issuer.send_document(program, mailer, to_send(asked, &body)?);
    let company = asked.company()?;
    Answer::json(&shown(sent.await.map_err(|error| refused(error, company))?))
}

pub(crate) async fn send_receipt(
    issuer: &Issuer,
    program: &PrintingProgram,
    mailer: Option<&dyn Mailer>,
    asked: &Asked,
) -> Result<Answer, Failure> {
    let body = asked.body()?;
    let sent = issuer.send_receipt(program, mailer, to_send(asked, &body)?);
    let company = asked.company()?;
    Answer::json(&shown(sent.await.map_err(|error| refused(error, company))?))
}

pub(crate) async fn mark_email_mistake(issuer: &Issuer, asked: &Asked) -> Result<Answer, Failure> {
    let company = asked.company()?;
    let marked = issuer.mark_email_mistake(company, asked.session()?, asked.id()?);
    let marked = marked.await.map_err(|error| refused(error, company))?;
    Answer::json(&one(marked))
}

pub(crate) async fn erase_sent_address(issuer: &Issuer, asked: &Asked) -> Result<Answer, Failure> {
    let contract::EraseSentAddress { before_the_day } = asked.body()?;
    let company = asked.company()?;
    let erased = issuer.erase_sent_address(company, asked.session()?, asked.id()?, before_the_day);
    let erased = erased.await.map_err(|error| refused(error, company))?;
    Answer::json(&one(erased))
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
        mistake: mistake.map(|it| {
            let EmailMistake {
                user_code,
                at,
                erase_from,
                erased,
            } = it;
            contract::EmailMistake {
                user_code,
                at,
                erase_from: Day(erase_from),
                erased: erased.map(|(user_code, at)| contract::ErasedAddress { user_code, at }),
            }
        }),
    }
}
