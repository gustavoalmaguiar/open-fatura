// SPDX-License-Identifier: AGPL-3.0-or-later
//! Where a customer receives documents by email.

use crate::answer::{Answer, Failure};
use crate::asked::{Asked, Revision};
use crate::records::USUAL_PAGE;
use crate::refusals::{refused, refused_record};
use axum::http::StatusCode;
use open_fatura_servidor::{
    CustomerEmail, EmailAnswer, EmailChange, EmailContent, ErasedBecause, Erasure, Issuer, Page,
};
use open_fatura_servidor_contract as contract;
use open_fatura_servidor_contract::Code;

pub(crate) async fn get_customer_email(issuer: &Issuer, asked: &Asked) -> Result<Answer, Failure> {
    let company = asked.company()?;
    let saved = issuer.customer_email(company, asked.session()?, asked.id()?);
    let saved = saved.await.map_err(|error| refused(error, company))?;
    Answer::json(&customer_email(saved))
}

/// As in `save_customer`.
pub(crate) async fn save_customer_email(issuer: &Issuer, asked: &Asked) -> Result<Answer, Failure> {
    let contract::SaveCustomerEmail { email, answer } = asked.body()?;
    let content = EmailContent {
        email,
        answer: answer.map(|it| match it {
            contract::EmailAnswer::NotAsked => EmailAnswer::NotAsked,
            contract::EmailAnswer::Refused => EmailAnswer::Refused,
            contract::EmailAnswer::Word => EmailAnswer::Word,
            contract::EmailAnswer::Writing => EmailAnswer::Writing,
            contract::EmailAnswer::Contract => EmailAnswer::Contract,
        }),
    };
    let (company, session, id) = (asked.company()?, asked.session()?, asked.id()?);
    let (revision, status) = match asked.revision.ok_or(Code::PreconditionRequired)? {
        Revision::New => (None, StatusCode::CREATED),
        Revision::Read(revision) => (Some(revision), StatusCode::OK),
    };
    let saved = issuer.save_customer_email(company, session, id, revision, &content);
    let saved = saved
        .await
        .map_err(|error| refused_record(error, company))?;
    Answer::json_with(status, &customer_email(saved))
}

pub(crate) async fn erase_customer_email(
    issuer: &Issuer,
    asked: &Asked,
) -> Result<Answer, Failure> {
    let contract::EraseCustomerEmail { revision, because } = asked.body()?;
    let because = match because {
        contract::ErasedBecause::NeverAccepted => ErasedBecause::NeverAccepted,
        contract::ErasedBecause::WrongPerson => ErasedBecause::WrongPerson,
    };
    let (company, session, id) = (asked.company()?, asked.session()?, asked.id()?);
    let erased = issuer.erase_customer_email(company, session, id, revision, because);
    erased
        .await
        .map_err(|error| refused_record(error, company))?;
    Ok(Answer::nothing())
}

pub(crate) async fn list_customer_emails(
    issuer: &Issuer,
    asked: &Asked,
) -> Result<Answer, Failure> {
    let contract::List { after, limit } = asked.query()?;
    let (company, session, id) = (asked.company()?, asked.session()?, asked.id()?);
    let limit = limit.unwrap_or(USUAL_PAGE).into();
    let page = issuer
        .customer_email_changes(company, session, id, after.as_deref(), limit)
        .await;
    let Page { items, next } = page.map_err(|error| refused(error, company))?;
    let items = items.into_iter().map(|it| {
        let EmailChange {
            revision,
            user_code,
            at,
            content: EmailContent { email, answer },
            erased,
        } = it;
        contract::CustomerEmailChange {
            revision,
            email,
            answer: answer.map(said),
            user_code,
            at,
            erased: erased.map(erasure),
        }
    });
    Answer::json(&contract::Page {
        items: items.collect(),
        next,
    })
}

fn customer_email(saved: CustomerEmail) -> contract::CustomerEmail {
    let CustomerEmail {
        last,
        is_from_a_copy,
    } = saved;
    let answer = last.as_ref().and_then(|it| it.content.answer);
    contract::CustomerEmail {
        revision: last.as_ref().map(|it| it.revision),
        answer: last
            .as_ref()
            .zip(answer)
            .map(|(it, answer)| contract::CustomerAnswer {
                said: said(answer),
                user_code: it.user_code.clone(),
                at: it.at,
            }),
        email: last.and_then(|it| it.content.email),
        is_from_a_copy,
    }
}

fn said(it: EmailAnswer) -> contract::EmailAnswer {
    match it {
        EmailAnswer::NotAsked => contract::EmailAnswer::NotAsked,
        EmailAnswer::Refused => contract::EmailAnswer::Refused,
        EmailAnswer::Word => contract::EmailAnswer::Word,
        EmailAnswer::Writing => contract::EmailAnswer::Writing,
        EmailAnswer::Contract => contract::EmailAnswer::Contract,
    }
}

fn erasure(it: Erasure) -> contract::ErasedEmail {
    contract::ErasedEmail {
        because: match it.because {
            ErasedBecause::NeverAccepted => contract::ErasedBecause::NeverAccepted,
            ErasedBecause::WrongPerson => contract::ErasedBecause::WrongPerson,
        },
        user_code: it.user_code,
        at: it.at,
    }
}
