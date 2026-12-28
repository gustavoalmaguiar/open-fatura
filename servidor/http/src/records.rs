// SPDX-License-Identifier: AGPL-3.0-or-later
//! The records of customers and products.

use crate::answer::{Answer, Failure};
use crate::asked::{Asked, Revision};
use crate::documents::named;
use crate::refusals::{fields, refused, refused_record};
use axum::http::StatusCode;
use open_fatura_servidor::{
    CustomerContent, Issuer, Page, ProductContent, SavedCustomer, SavedProduct,
};
use open_fatura_servidor_contract as contract;
use open_fatura_servidor_contract::{Code, Search};

/// How many come in a page, if nobody says it.
pub(crate) const USUAL_PAGE: u8 = 50;

pub(crate) async fn list_customers(issuer: &Issuer, asked: &Asked) -> Result<Answer, Failure> {
    let Search { q, after, limit } = asked.query()?;
    let (company, session) = (asked.company()?, asked.session()?);
    let limit = limit.unwrap_or(USUAL_PAGE).into();
    let (search, after) = (q.as_deref(), after.as_deref());
    let page = issuer
        .list_customers(company, session, search, after, limit)
        .await;
    let Page { items, next } = page.map_err(|error| refused(error, company))?;
    let items = items.into_iter().map(customer).collect();
    Answer::json(&contract::Page { items, next })
}

pub(crate) async fn get_customer(issuer: &Issuer, asked: &Asked) -> Result<Answer, Failure> {
    let company = asked.company()?;
    let saved = issuer.customer(company, asked.session()?, asked.id()?);
    let saved = saved.await.map_err(|error| refused(error, company))?;
    Answer::json(&saved_customer(saved))
}

/// Creates or changes. Nobody saves over what someone else changed, even when both thought that they were
/// creating it.
pub(crate) async fn save_customer(issuer: &Issuer, asked: &Asked) -> Result<Answer, Failure> {
    let contract::SaveCustomer {
        code,
        nif,
        name,
        address,
        city,
        postal_code,
        country,
        is_taxable_person,
    } = asked.body()?;
    let content = &CustomerContent {
        code,
        nif,
        name,
        address,
        city,
        postal_code,
        country,
        // `None` would leave it as it is, and then nobody could say that they don't know.
        is_taxable_person: Some(is_taxable_person),
    };
    let (company, session, id) = (asked.company()?, asked.session()?, asked.id()?);
    let (saved, status) = match asked.revision.ok_or(Code::PreconditionRequired)? {
        // Also when it's asked again, or whoever lost the first answer would get another one.
        Revision::New => {
            let saved = issuer.create_customer(company, session, id, content);
            (saved.await, StatusCode::CREATED)
        }
        Revision::Read(revision) => {
            let saved = issuer.change_customer(company, session, id, revision, content);
            (saved.await, StatusCode::OK)
        }
    };
    let saved = saved.map_err(|error| refused_record(error, company))?;
    Answer::json_with(status, &saved_customer(saved))
}

fn customer(saved: SavedCustomer) -> contract::Customer {
    let CustomerContent {
        code,
        nif,
        name,
        address,
        city,
        postal_code,
        country,
        is_taxable_person,
    } = saved.content;
    contract::Customer {
        id: saved.id,
        // A saved one always has it.
        code: code.unwrap_or_default(),
        nif,
        name,
        address,
        city,
        postal_code,
        country,
        is_taxable_person: is_taxable_person.flatten(),
    }
}

fn saved_customer(mut saved: SavedCustomer) -> contract::SavedCustomer {
    contract::SavedCustomer {
        revision: saved.revision,
        has_documents: saved.has_documents,
        warnings: fields(std::mem::take(&mut saved.warnings)),
        customer: customer(saved),
    }
}

pub(crate) async fn list_products(issuer: &Issuer, asked: &Asked) -> Result<Answer, Failure> {
    let Search { q, after, limit } = asked.query()?;
    let (company, session) = (asked.company()?, asked.session()?);
    let limit = limit.unwrap_or(USUAL_PAGE).into();
    let (search, after) = (q.as_deref(), after.as_deref());
    let page = issuer
        .list_products(company, session, search, after, limit)
        .await;
    let Page { items, next } = page.map_err(|error| refused(error, company))?;
    let items = items.into_iter().map(product);
    let items = items.collect::<Result<_, _>>()?;
    Answer::json(&contract::Page { items, next })
}

pub(crate) async fn get_product(issuer: &Issuer, asked: &Asked) -> Result<Answer, Failure> {
    let company = asked.company()?;
    let saved = issuer.product(company, asked.session()?, asked.id()?);
    let saved = saved.await.map_err(|error| refused(error, company))?;
    Answer::json(&saved_product(saved)?)
}

/// As in [`save_customer`].
pub(crate) async fn save_product(issuer: &Issuer, asked: &Asked) -> Result<Answer, Failure> {
    let contract::SaveProduct {
        code,
        kind,
        description,
        unit,
    } = asked.body()?;
    let content = &ProductContent {
        code,
        kind: name_of(&kind)?,
        description,
        unit,
    };
    let (company, session, id) = (asked.company()?, asked.session()?, asked.id()?);
    let (saved, status) = match asked.revision.ok_or(Code::PreconditionRequired)? {
        Revision::New => {
            let saved = issuer.create_product(company, session, id, content);
            (saved.await, StatusCode::CREATED)
        }
        Revision::Read(revision) => {
            let saved = issuer.change_product(company, session, id, revision, content);
            (saved.await, StatusCode::OK)
        }
    };
    let saved = saved.map_err(|error| refused_record(error, company))?;
    Answer::json_with(status, &saved_product(saved)?)
}

/// The other way around of [`named`].
pub(crate) fn name_of(value: &impl serde::Serialize) -> Result<String, Failure> {
    match serde_json::to_value(value) {
        Ok(serde_json::Value::String(name)) => Ok(name),
        _ => Err(Failure::internal("a name that isn't a text")),
    }
}

fn product(saved: SavedProduct) -> Result<contract::Product, Failure> {
    let ProductContent {
        code,
        kind,
        description,
        unit,
    } = saved.content;
    Ok(contract::Product {
        id: saved.id,
        code: code.unwrap_or_default(),
        kind: named(&kind)?,
        description,
        unit,
    })
}

fn saved_product(saved: SavedProduct) -> Result<contract::SavedProduct, Failure> {
    Ok(contract::SavedProduct {
        revision: saved.revision,
        has_documents: saved.has_documents,
        product: product(saved)?,
    })
}
