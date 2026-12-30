// SPDX-License-Identifier: AGPL-3.0-or-later
//! The price and the VAT that a product has now. Whoever sells doesn't have to fill in a record, so what it doesn't say
//! comes from the last sale, to any customer. What a line proposes is another question, because it's for one customer: see
//! [`crate::proposal`].

use crate::proposal::{ProposalSource, customer_reasons};
use crate::records::SavedProduct;
use serde::Serialize;
use sqlx::postgres::PgConnection;
use std::collections::{HashMap, HashSet};
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CurrentPrice {
    /// Without VAT, and before the discount.
    pub unit_price: String,
    pub source: ProposalSource,
    /// The date of the invoice, as `YYYY-MM-DD`. `None` if it's the record.
    pub sold_on: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CurrentVat {
    pub vat_category: String,
    pub source: ProposalSource,
    /// As in a price. The two can be from different sales.
    pub sold_on: Option<String>,
}

fn source(sold_on: Option<&String>) -> ProposalSource {
    sold_on.map_or(ProposalSource::Record, |_| ProposalSource::LastSale)
}

pub(crate) async fn fill_terms(
    tx: &mut PgConnection,
    products: &mut [SavedProduct],
) -> Result<(), sqlx::Error> {
    if products.is_empty() {
        return Ok(());
    }
    let ids: Vec<_> = products.iter().map(|it| it.id).collect();
    let prices: Vec<(Uuid, Option<String>, Option<String>)> = sqlx::query_as(
        "select product_id, trim_scale(unit_price)::text, sold_on::text from price_of_products($1)",
    )
    .bind(&ids)
    .fetch_all(&mut *tx)
    .await?;
    let vat: Vec<(Uuid, Option<String>, Option<String>)> = sqlx::query_as(
        "select product_id, vat_category, sold_on::text from vat_of_products($1, $2)",
    )
    .bind(&ids)
    .bind(customer_reasons())
    .fetch_all(tx)
    .await?;
    let mut prices: HashMap<_, _> = prices.into_iter().map(|it| (it.0, it)).collect();
    let mut vat: HashMap<_, _> = vat.into_iter().map(|it| (it.0, it)).collect();
    for product in products {
        product.price = prices.remove(&product.id).and_then(|(_, price, sold_on)| {
            Some(CurrentPrice {
                unit_price: price?,
                source: source(sold_on.as_ref()),
                sold_on,
            })
        });
        product.vat = vat.remove(&product.id).and_then(|(_, category, sold_on)| {
            Some(CurrentVat {
                vat_category: category?,
                source: source(sold_on.as_ref()),
                sold_on,
            })
        });
    }
    Ok(())
}

/// With more products than these, it takes no longer to ask for the VAT of all of them. Asking for each of 18 thousand by
/// its identifier took ten times as long.
const MANY: usize = 500;

/// What to ask of [`vat_of_products`](../migrations/0112_product_terms.sql): only these ones, unless they are many.
fn asked(ids: &[Uuid]) -> Option<&[Uuid]> {
    (ids.len() <= MANY).then_some(ids)
}

/// Which of these products have this VAT now, in the same order. `None` is for the ones that nobody knows.
pub(crate) async fn products_with(
    tx: &mut PgConnection,
    mut ids: Vec<Uuid>,
    vat: Option<&str>,
) -> Result<Vec<Uuid>, sqlx::Error> {
    let have: Vec<Uuid> = sqlx::query_scalar(
        "select product_id from vat_of_products($1, $2) where vat_category is not distinct from $3",
    )
    .bind(asked(&ids))
    .bind(customer_reasons())
    .bind(vat)
    .fetch_all(tx)
    .await?;
    let have: HashSet<_> = have.into_iter().collect();
    ids.retain(|id| have.contains(id));
    Ok(ids)
}

/// How many of these products have each VAT, or of all the ones of the company.
pub(crate) async fn count_vat(
    tx: &mut PgConnection,
    ids: Option<Vec<Uuid>>,
) -> Result<Vec<(Option<String>, i64)>, sqlx::Error> {
    sqlx::query_as(
        "select vat_category, count(*) from vat_of_products($1, $2)
         where $3::uuid[] is null or product_id in (select unnest($3)) group by vat_category",
    )
    .bind(ids.as_deref().and_then(asked))
    .bind(customer_reasons())
    .bind(&ids)
    .fetch_all(tx)
    .await
}
