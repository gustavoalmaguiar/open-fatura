// SPDX-License-Identifier: Apache-2.0
use crate::{TaxRegion, VatCategory};
use rust_decimal::{Decimal, RoundingStrategy};
use std::collections::BTreeMap;
use std::fmt;

/// 1/100, to turn a percentage into a factor.
const PERCENT: Decimal = Decimal::from_parts(1, 0, 0, false, 2);

/// One line of a document. The unit price doesn't include VAT.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub quantity: Decimal,
    pub unit_price: Decimal,
    pub discount_percent: Decimal,
    pub tax_region: TaxRegion,
    pub vat_category: VatCategory,
    /// Zero if the category isn't taxed, more than zero if it is.
    pub vat_percent: Decimal,
}

/// What a document charges in one region at one VAT rate, rounded to cents.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaxSummary {
    pub tax_region: TaxRegion,
    pub vat_category: VatCategory,
    pub vat_percent: Decimal,
    pub base: Decimal,
    pub vat: Decimal,
}

/// The totals of a document, rounded to cents. `taxes` is in order of region, category and rate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Totals {
    pub taxes: Vec<TaxSummary>,
    pub net: Decimal,
    pub vat: Decimal,
    pub gross: Decimal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TotalsError {
    NegativeValue,
    DiscountOutOfRange,
    VatOutOfRange,
    /// A taxed line with a zero rate, or an exempt one with a rate.
    VatDoesNotMatchCategory,
    /// The exact result has more digits than a `Decimal` can hold.
    TooPrecise,
}

impl fmt::Display for TotalsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NegativeValue => "quantity and unit price can't be negative",
            Self::DiscountOutOfRange => "the discount must be between 0 and 100%",
            Self::VatOutOfRange => "the VAT rate must be between 0 and 100%",
            Self::VatDoesNotMatchCategory => {
                "exempt and not subject lines have a zero VAT rate, and the others don't"
            }
            Self::TooPrecise => "the values have too many digits to be calculated exactly",
        })
    }
}

impl std::error::Error for TotalsError {}

/// Adds up the lines of a document.
///
/// Law: Despacho n.º 8632/2014, unless it says otherwise.
/// - 3.2.3: calculations use more than two decimal places. Nothing is rounded until each
///   group of lines with the same region, category and rate has been added up, and VAT is worked
///   out on the unrounded base.
/// - 2.6.7: the total with taxes is rounded to two decimal places.
/// - 3.2.8: discounts are between 0 and 100%.
/// - 2.2.6: documents don't print negative values. The exceptions it allows (cancelling an entry
///   in the same document, and estimates in continuous services) aren't supported yet.
/// - Portaria n.º 302/2016, annex I, 4.1.4.19.15.4: the rate is zero if the line is exempt or not
///   subject to VAT.
///
/// Open questions. The law doesn't answer them, and the AT demo file gives the same totals
/// either way:
/// - What to do with half a cent. We round it up, once. An AT FAQ from 2010 (Q41) also rounds it
///   up, but digit by digit, so 10.1446 becomes 10.15 instead of 10.14. We only found that FAQ on
///   a third-party site.
/// - Whether to round each group or only the document. We round each group, so that the summary in
///   the QR code and in SAF-T adds up to the totals. The total can differ by a cent from rounding
///   once, even without VAT: 0.335 exempt and 0.335 not subject add up to 0.68.
pub fn totals(lines: &[Line]) -> Result<Totals, TotalsError> {
    let mut bases = BTreeMap::<(TaxRegion, VatCategory, Decimal), Decimal>::new();
    for line in lines {
        let net = line_amounts(line)?.net;
        let tax = (
            line.tax_region,
            line.vat_category,
            line.vat_percent.normalize(),
        );
        let base = bases.entry(tax).or_default();
        *base = add(*base, net)?;
    }

    let mut taxes = Vec::with_capacity(bases.len());
    let (mut net, mut vat) = (Decimal::ZERO, Decimal::ZERO);
    for ((tax_region, vat_category, vat_percent), base) in bases {
        let tax = TaxSummary {
            tax_region,
            vat_category,
            vat_percent,
            base: to_cents(base),
            vat: to_cents(percent_of(base, vat_percent)?),
        };
        net = add(net, tax.base)?;
        vat = add(vat, tax.vat)?;
        taxes.push(tax);
    }

    Ok(Totals {
        taxes,
        net: to_cents(net),
        vat: to_cents(vat),
        gross: to_cents(add(net, vat)?),
    })
}

/// The amounts of a line without VAT, not rounded. SAF-T needs all three, so a line that can't
/// give one of them exactly can't be issued either.
pub(crate) struct LineAmounts {
    pub net: Decimal,
    /// The unit price after the discount.
    pub unit_price: Decimal,
    /// What the discount takes from the whole line.
    pub discount: Decimal,
}

pub(crate) fn line_amounts(line: &Line) -> Result<LineAmounts, TotalsError> {
    let percentages = Decimal::ZERO..=Decimal::ONE_HUNDRED;
    if line.quantity < Decimal::ZERO || line.unit_price < Decimal::ZERO {
        return Err(TotalsError::NegativeValue);
    }
    if !percentages.contains(&line.discount_percent) {
        return Err(TotalsError::DiscountOutOfRange);
    }
    if !percentages.contains(&line.vat_percent) {
        return Err(TotalsError::VatOutOfRange);
    }
    if line.vat_category.is_taxed() == line.vat_percent.is_zero() {
        return Err(TotalsError::VatDoesNotMatchCategory);
    }
    let paid = Decimal::ONE_HUNDRED - line.discount_percent;
    let full = multiply(line.quantity, line.unit_price)?;
    Ok(LineAmounts {
        net: percent_of(full, paid)?,
        unit_price: percent_of(line.unit_price, paid)?,
        discount: percent_of(full, line.discount_percent)?,
    })
}

fn percent_of(value: Decimal, percent: Decimal) -> Result<Decimal, TotalsError> {
    multiply(multiply(value, percent)?, PERCENT)
}

fn to_cents(value: Decimal) -> Decimal {
    let mut cents = value.round_dp_with_strategy(2, RoundingStrategy::MidpointAwayFromZero);
    cents.rescale(2);
    cents
}

/// Multiplies without losing digits. `Decimal` rounds silently when the result doesn't fit, and
/// the only sign of it is a scale smaller than the sum of the two.
fn multiply(a: Decimal, b: Decimal) -> Result<Decimal, TotalsError> {
    let (a, b) = (a.normalize(), b.normalize());
    let product = a.checked_mul(b).ok_or(TotalsError::TooPrecise)?;
    if product.scale() == a.scale() + b.scale() || a.is_zero() || b.is_zero() {
        Ok(product)
    } else {
        Err(TotalsError::TooPrecise)
    }
}

/// Adds two non-negative values without losing digits, for the same reason as [`multiply`].
fn add(a: Decimal, b: Decimal) -> Result<Decimal, TotalsError> {
    let sum = a.checked_add(b).ok_or(TotalsError::TooPrecise)?;
    if sum.checked_sub(a) == Some(b) && sum.checked_sub(b) == Some(a) {
        Ok(sum)
    } else {
        Err(TotalsError::TooPrecise)
    }
}
