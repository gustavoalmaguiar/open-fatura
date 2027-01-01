// SPDX-License-Identifier: Apache-2.0
use crate::dates::is_date;
use crate::{TaxRegion, VatCategory};
use rust_decimal::Decimal;

const REDUCED: VatCategory = VatCategory::Reduced;
const INTERMEDIATE: VatCategory = VatCategory::Intermediate;
const NORMAL: VatCategory = VatCategory::Normal;

/// Region, kind of rate, first day and percentage. Within a region and kind, the newest is last.
///
/// Sources:
/// - Mainland: Código do IVA, article 18(1), with the wording of Lei n.º 55-A/2010, published on
///   31 December 2010.
/// - Azores and Madeira: Ofício Circulado n.º 25045/2024, of 6 December. The regional parliaments
///   set these rates, so a regional budget can change them.
/// - All of them, for 2026: "Sistema Fiscal Português, Taxas aplicáveis 2026", a leaflet of the AT
///   (docs/fontes-da-lei.md). It says that the reduced rate of Madeira was 5% before 1 October 2024,
///   but not since when, so that one isn't here.
///
/// Checked on 30 December 2026, with the three budgets for 2027 (docs/fontes-da-lei.md). None of them changes a
/// percentage:
/// - Madeira: Decreto Legislativo Regional n.º 20/2026/M, published that day. No article is about VAT, and the one that
///   sets the 4% stays.
/// - Azores: as its parliament approved it on 26 November. To confirm when it's published.
/// - Mainland: Lei n.º 71-D/2026, published on 31 December and read on 1 January 2027. It moves some goods to another
///   rate, and foresees 0% for some food (docs/duvidas-at.md, 3.6).
#[rustfmt::skip]
const RATES: [(TaxRegion, VatCategory, &str, i64); 9] = [
    (TaxRegion::MAINLAND, REDUCED,      "2011-01-01", 6),
    (TaxRegion::MAINLAND, INTERMEDIATE, "2011-01-01", 13),
    (TaxRegion::MAINLAND, NORMAL,       "2011-01-01", 23),
    (TaxRegion::AZORES,   REDUCED,      "2021-07-01", 4),
    (TaxRegion::AZORES,   INTERMEDIATE, "2021-07-01", 9),
    (TaxRegion::AZORES,   NORMAL,       "2021-07-01", 16),
    (TaxRegion::MADEIRA,  REDUCED,      "2024-10-01", 4),
    (TaxRegion::MADEIRA,  INTERMEDIATE, "2012-04-01", 12),
    (TaxRegion::MADEIRA,  NORMAL,       "2012-04-01", 22),
];

/// The VAT rate on a day, as a percentage. `date` is `YYYY-MM-DD`.
///
/// `None` if the date isn't valid, if it's older than our sources, or for the rates of other
/// countries. Exempt and not subject lines have a zero rate.
pub fn vat_rate(region: TaxRegion, category: VatCategory, date: &str) -> Option<Decimal> {
    if !is_date(date) {
        return None;
    }
    if !category.is_taxed() {
        return Some(Decimal::ZERO);
    }
    RATES
        .iter()
        .rfind(|(r, c, since, _)| *r == region && *c == category && *since <= date)
        .map(|(.., percent)| Decimal::new(*percent, 0))
}

/// Every rate that [`vat_rate`] knows, for whoever has to show them: the region, the kind of rate, the
/// first day and the percentage. It applies until the next one of the same region and kind.
pub fn vat_rates() -> impl Iterator<Item = (TaxRegion, VatCategory, &'static str, Decimal)> {
    RATES.iter().map(|&(region, category, since, percent)| {
        (region, category, since, Decimal::new(percent, 0))
    })
}
