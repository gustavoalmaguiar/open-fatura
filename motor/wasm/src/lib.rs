// SPDX-License-Identifier: Apache-2.0
//! Runs `open-fatura-motor` in a browser. Money goes in and out as text, because JavaScript
//! numbers are floating point.

use open_fatura_motor::{Decimal, Line, TaxRegion, VatCategory, totals};
use serde::{Deserialize, Serialize};
use wasm_bindgen::prelude::wasm_bindgen;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct LineInput {
    quantity: String,
    unit_price: String,
    discount_percent: String,
    /// `TaxCountryRegion` in SAF-T, such as `PT-AC`.
    tax_region: String,
    /// `TaxCode` in SAF-T, such as `NOR`.
    vat_code: String,
    vat_percent: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct TotalsOutput {
    taxes: Vec<TaxOutput>,
    net: String,
    vat: String,
    gross: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct TaxOutput {
    tax_region: &'static str,
    vat_code: &'static str,
    vat_percent: String,
    base: String,
    vat: String,
}

/// Takes the lines of a document as JSON and returns its totals as JSON.
/// In JavaScript, an error is thrown as a string.
#[wasm_bindgen(js_name = totals)]
pub fn totals_json(lines: &str) -> Result<String, String> {
    let lines: Vec<LineInput> = serde_json::from_str(lines).map_err(|e| e.to_string())?;
    let lines = lines
        .iter()
        .map(|line| {
            Ok(Line {
                quantity: decimal(&line.quantity)?,
                unit_price: decimal(&line.unit_price)?,
                discount_percent: decimal(&line.discount_percent)?,
                tax_region: TaxRegion::from_code(&line.tax_region)
                    .ok_or_else(|| format!("unknown tax region: {:?}", line.tax_region))?,
                vat_category: VatCategory::from_code(&line.vat_code)
                    .ok_or_else(|| format!("unknown VAT code: {:?}", line.vat_code))?,
                vat_percent: decimal(&line.vat_percent)?,
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    let totals = totals(&lines).map_err(|e| e.to_string())?;
    serde_json::to_string(&TotalsOutput {
        taxes: totals
            .taxes
            .iter()
            .map(|tax| TaxOutput {
                tax_region: tax.tax_region.code(),
                vat_code: tax.vat_category.code(),
                vat_percent: tax.vat_percent.to_string(),
                base: tax.base.to_string(),
                vat: tax.vat.to_string(),
            })
            .collect(),
        net: totals.net.to_string(),
        vat: totals.vat.to_string(),
        gross: totals.gross.to_string(),
    })
    .map_err(|e| e.to_string())
}

/// Accepts `12`, `-12` and `12.5` only. `from_str_exact` alone would also read `1_5` as 15.
fn decimal(text: &str) -> Result<Decimal, String> {
    let digits = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
    let unsigned = text.strip_prefix('-').unwrap_or(text);
    let plain = match unsigned.split_once('.') {
        Some((whole, fraction)) => digits(whole) && digits(fraction),
        None => digits(unsigned),
    };
    plain
        .then(|| Decimal::from_str_exact(text).ok())
        .flatten()
        .ok_or_else(|| format!("not a decimal number: {text:?}"))
}
