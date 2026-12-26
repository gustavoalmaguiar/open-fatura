// SPDX-License-Identifier: AGPL-3.0-or-later
use crate::document::{DocumentLine, DocumentTax, sha256};
use open_fatura_motor::saft::SaftError;
use open_fatura_motor::{ExemptionReason, Line, TaxRegion, VatCategory, parse_decimal};
use serde::{Deserialize, Serialize};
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
    /// The invoice that a credit or debit note corrects. `None` in an invoice.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub corrects: Option<DraftCorrection>,
    pub lines: Vec<DraftLine>,
}

/// The invoice of a note, and what other notes already took from it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DraftCorrection {
    pub id: Uuid,
    pub document_number: String,
    pub date: String,
    /// The last time that it, one of its notes or one of their cancellations was saved, in seconds
    /// since 1970 (UTC).
    pub last_saved_at: i64,
    /// Why it's being corrected. It goes in SAF-T.
    pub reason: Option<String>,
    pub cancelled: bool,
    pub taxes: Vec<DocumentTax>,
    /// The sum of the credit notes that still count.
    pub credited: Vec<DocumentTax>,
    /// The numbers of all the notes that still count. One that adds something doesn't show above.
    pub notes: Vec<String>,
}

/// The line of the invoice that a line of a note corrects.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CorrectedLine {
    pub line_number: u16,
    pub quantity: String,
    pub unit_price: String,
    pub discount_percent: String,
    pub exemption_mention: Option<String>,
    /// The units that came back, in the credit notes that still count.
    pub returned_quantity: String,
    /// What those notes took from the line, without VAT and not rounded.
    pub credited_net: String,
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
    /// Only in notes, and `None` until someone says it. A debit note never returns units.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub units_returned: Option<bool>,
    /// Only in notes. Then the product and the tax are the ones of this line.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub corrects: Option<CorrectedLine>,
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

    /// Reads a draft. `None` if it doesn't exist.
    pub(crate) async fn read(
        tx: &mut PgConnection,
        draft: Uuid,
    ) -> Result<Option<Self>, sqlx::Error> {
        let draft: Option<Json<Self>> = sqlx::query_scalar("select draft_json($1)")
            .bind(draft)
            .fetch_one(tx)
            .await?;
        Ok(draft.map(|Json(draft)| draft))
    }

    /// If this is a note, every line has to correct one of the invoice (Despacho n.º 8632/2014, 1.4),
    /// and it has to say why (Portaria n.º 302/2016, annex I, 4.1.4.19.10.2).
    pub(crate) fn check_corrections(&self) -> Result<(), SaftError> {
        let Some(invoice) = &self.corrects else {
            return Ok(());
        };
        if self.lines.iter().any(|line| line.corrects.is_none()) {
            return Err(SaftError::InvalidField("References"));
        }
        // SAF-T takes spaces, but they don't say why.
        if invoice.reason.as_deref().unwrap_or("").trim().is_empty() {
            return Err(SaftError::InvalidField("Reason"));
        }
        Ok(())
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
                let corrects = self.corrects.as_ref().zip(line.corrects.as_ref());
                let exemption_mention = match corrects {
                    // As it was printed in the invoice.
                    Some((_, original)) => original.exemption_mention.clone(),
                    None => exemption_code
                        .as_deref()
                        .and_then(ExemptionReason::from_code)
                        .map(|reason| reason.mention().to_string()),
                };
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
                    exemption_mention,
                    exemption_code,
                    // Also in notes, as in the demo file of the AT (1N 8/00001).
                    tax_point_date: line.tax_point_date.clone().unwrap_or(date.to_string()),
                    corrects_document_id: corrects.map(|(invoice, _)| invoice.id),
                    corrects_document_number: corrects
                        .map(|(invoice, _)| invoice.document_number.clone()),
                    corrects_line: corrects.map(|(_, original)| original.line_number),
                    correction_reason: corrects.and_then(|(invoice, _)| invoice.reason.clone()),
                    units_returned: corrects.map(|_| line.units_returned.unwrap_or(false)),
                })
            })
            .collect()
    }
}
