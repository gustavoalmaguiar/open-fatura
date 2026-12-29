// SPDX-License-Identifier: AGPL-3.0-or-later
//! The records of customers and products.

use crate::answer::{Answer, Failure};
use crate::asked::{Asked, Revision};
use crate::documents::named;
use crate::refusals::{fields, refused, refused_record};
use axum::http::StatusCode;
use open_fatura_servidor::{
    CustomerContent, Found, Issuer, ProductContent, SavedCustomer, SavedProduct, UsualTerms,
};
use open_fatura_servidor_contract as contract;
use open_fatura_servidor_contract::{Code, Decimal, Search};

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
    let Found {
        items,
        next,
        approximate,
    } = page.map_err(|error| refused(error, company))?;
    Answer::json(&contract::Found {
        items: items.into_iter().map(customer).collect(),
        next,
        approximate,
    })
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
    let Found {
        items,
        next,
        approximate,
    } = page.map_err(|error| refused(error, company))?;
    let items = items.into_iter().map(listed_product);
    Answer::json(&contract::Found {
        items: items.collect::<Result<_, _>>()?,
        next,
        approximate,
    })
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
        usual,
    } = asked.body()?;
    let usual = usual.map(|it| {
        Ok::<_, Failure>(UsualTerms {
            unit_price: it.unit_price.map(|it| it.0),
            vat_category: it.vat_category.as_ref().map(name_of).transpose()?,
            exemption_code: it.exemption_code,
        })
    });
    let content = &ProductContent {
        code,
        kind: name_of(&kind)?,
        description,
        unit,
        usual: usual.transpose()?,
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

fn listed_product(saved: SavedProduct) -> Result<contract::ListedProduct, Failure> {
    let ProductContent {
        code,
        kind,
        description,
        unit,
        usual,
    } = saved.content;
    Ok(contract::ListedProduct {
        id: saved.id,
        code: code.unwrap_or_default(),
        kind: named(&kind)?,
        description,
        unit,
        usual: usual_terms(usual.unwrap_or_default())?,
    })
}

fn saved_product(saved: SavedProduct) -> Result<contract::SavedProduct, Failure> {
    let (revision, has_documents) = (saved.revision, saved.has_documents);
    let dropped_price = saved.dropped_price.clone().map(Decimal);
    let contract::ListedProduct {
        id,
        code,
        kind,
        description,
        unit,
        usual,
    } = listed_product(saved)?;
    Ok(contract::SavedProduct {
        product: contract::Product {
            id,
            code,
            kind,
            description,
            unit,
        },
        revision,
        has_documents,
        usual,
        dropped_price,
    })
}

pub(crate) fn usual_terms(usual: UsualTerms) -> Result<contract::UsualTerms, Failure> {
    Ok(contract::UsualTerms {
        unit_price: usual.unit_price.map(Decimal),
        vat_category: usual.vat_category.as_deref().map(named).transpose()?,
        exemption_code: usual.exemption_code,
    })
}
