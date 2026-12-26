// SPDX-License-Identifier: AGPL-3.0-or-later
use crate::document::{DocumentLine, sha256};
use crate::issue::IssueError;
use open_fatura_motor::saft::SaftError;
use open_fatura_motor::{ExemptionReason, Line, TaxRegion, VatCategory, parse_decimal};
use serde::{Deserialize, Serialize};
use sqlx::Row;
use sqlx::postgres::PgConnection;
use sqlx::types::Json;
use uuid::Uuid;

/// A draft, with everything that would go from the company, the customer and the products to the
/// document. Amounts are text, so that they stay exact.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Draft {
    pub series_id: Uuid,
    /// `None` for the day in which it's issued.
    pub date: Option<String>,
    pub cash_vat: bool,
    /// `None` for a final consumer.
    pub customer: Option<DraftCustomer>,
    pub lines: Vec<DraftLine>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DraftCustomer {
    pub id: Uuid,
    pub code: String,
    pub nif: Option<String>,
    pub name: String,
    pub address: String,
    pub city: String,
    pub postal_code: String,
    pub country: String,
}

/// Someone may still be writing it, so most of it can be missing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DraftLine {
    pub product: Option<DraftProduct>,
    /// `None` for the description of the product.
    pub description: Option<String>,
    pub quantity: Option<String>,
    pub unit_price: Option<String>,
    pub discount_percent: String,
    pub tax_region: String,
    pub vat_category: Option<String>,
    pub vat_percent: Option<String>,
    pub exemption_code: Option<String>,
    /// `None` for the date of the document.
    pub tax_point_date: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DraftProduct {
    pub id: Uuid,
    pub code: String,
    pub kind: String,
    pub description: String,
    pub unit: String,
}

impl Draft {
    /// Changes if anything above does. Whoever issues sends the one of the draft they saw, so that
    /// nobody issues something else that was saved in the meantime.
    pub fn fingerprint(&self) -> String {
        sha256(self)
    }

    /// Reads a draft for a user of the company. `None` if it doesn't exist.
    ///
    /// With `lock`, nobody else can change it or issue it until the end of the transaction.
    pub(crate) async fn read(
        tx: &mut PgConnection,
        user: Uuid,
        draft: Uuid,
        lock: bool,
    ) -> Result<Option<Self>, IssueError> {
        let row = sqlx::query(if lock {
            "select active_code($1) is not null as is_user, lock_draft($2) as draft"
        } else {
            "select active_code($1) is not null as is_user, draft_json($2) as draft"
        })
        .bind(user)
        .bind(draft)
        .fetch_one(tx)
        .await?;
        if !row.try_get::<bool, _>("is_user")? {
            return Err(IssueError::UnknownUser);
        }
        let draft: Option<Json<Self>> = row.try_get("draft")?;
        Ok(draft.map(|Json(draft)| draft))
    }

    /// The lines for the engine, or the SAF-T name of what is missing or isn't valid.
    pub(crate) fn motor_lines(&self) -> Result<Vec<Line>, SaftError> {
        let decimal = |value: Option<&str>, field| {
            value
                .and_then(parse_decimal)
                .ok_or(SaftError::InvalidField(field))
        };
        self.lines
            .iter()
            .map(|line| {
                Ok(Line {
                    quantity: decimal(line.quantity.as_deref(), "Quantity")?,
                    unit_price: decimal(line.unit_price.as_deref(), "UnitPrice")?,
                    discount_percent: decimal(Some(&line.discount_percent), "SettlementAmount")?,
                    tax_region: TaxRegion::from_code(&line.tax_region)
                        .ok_or(SaftError::InvalidField("TaxCountryRegion"))?,
                    vat_category: line
                        .vat_category
                        .as_deref()
                        .and_then(VatCategory::from_code)
                        .ok_or(SaftError::InvalidField("TaxCode"))?,
                    vat_percent: decimal(line.vat_percent.as_deref(), "TaxPercentage")?,
                })
            })
            .collect()
    }

    /// The lines of a document with this date.
    pub(crate) fn document_lines(&self, date: &str) -> Result<Vec<DocumentLine>, SaftError> {
        (1..)
            .zip(&self.lines)
            .map(|(line_number, line)| {
                let required = |value: &Option<String>, field| {
                    value.clone().ok_or(SaftError::InvalidField(field))
                };
                let product = line.product.as_ref();
                let product = product.ok_or(SaftError::InvalidField("ProductCode"))?;
                let description = line.description.as_ref().unwrap_or(&product.description);
                let exemption_code = line.exemption_code.clone();
                let exemption = exemption_code
                    .as_deref()
                    .and_then(ExemptionReason::from_code);
                Ok(DocumentLine {
                    line_number,
                    product_id: product.id,
                    product_code: product.code.clone(),
                    product_kind: product.kind.clone(),
                    product_description: product.description.clone(),
                    description: description.clone(),
                    unit: product.unit.clone(),
                    quantity: required(&line.quantity, "Quantity")?,
                    unit_price: required(&line.unit_price, "UnitPrice")?,
                    discount_percent: line.discount_percent.clone(),
                    tax_region: line.tax_region.clone(),
                    vat_category: required(&line.vat_category, "TaxCode")?,
                    vat_percent: required(&line.vat_percent, "TaxPercentage")?,
                    exemption_mention: exemption.map(|reason| reason.mention().to_string()),
                    exemption_code,
                    tax_point_date: line.tax_point_date.clone().unwrap_or(date.to_string()),
                })
            })
            .collect()
    }
}
