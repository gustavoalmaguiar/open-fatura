// SPDX-License-Identifier: AGPL-3.0-or-later
//! Where a customer receives documents by email.

use crate::answer::{Answer, Failure};
use crate::asked::{Asked, Revision};
use crate::records::USUAL_PAGE;
use crate::refusals::{refused, refused_record};
use axum::http::StatusCode;
use open_fatura_servidor::{AcceptedBy, CustomerEmail, EmailChange, EmailContent, Issuer, Page};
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
    let contract::SaveCustomerEmail { email, accepted_by } = asked.body()?;
    let content = EmailContent {
        email,
        accepted_by: accepted_by.map(|it| match it {
            contract::AcceptedBy::Word => AcceptedBy::Word,
            contract::AcceptedBy::Writing => AcceptedBy::Writing,
            contract::AcceptedBy::Contract => AcceptedBy::Contract,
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
            content: EmailContent { email, accepted_by },
        } = it;
        contract::CustomerEmailChange {
            revision,
            email,
            accepted_by: accepted_by.map(way),
            user_code,
            at,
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
    let accepted_by = last.as_ref().and_then(|it| it.content.accepted_by);
    contract::CustomerEmail {
        revision: last.as_ref().map(|it| it.revision),
        acceptance: last
            .as_ref()
            .zip(accepted_by)
            .map(|(it, by)| contract::EmailAcceptance {
                by: way(by),
                user_code: it.user_code.clone(),
                at: it.at,
            }),
        email: last.and_then(|it| it.content.email),
        is_from_a_copy,
    }
}

fn way(it: AcceptedBy) -> contract::AcceptedBy {
    match it {
        AcceptedBy::Word => contract::AcceptedBy::Word,
        AcceptedBy::Writing => contract::AcceptedBy::Writing,
        AcceptedBy::Contract => contract::AcceptedBy::Contract,
    }
}
