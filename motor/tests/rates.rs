// SPDX-License-Identifier: Apache-2.0
//! VAT rates and exemption reasons, against the texts cited in `src/rates.rs` and
//! `src/exemption.rs`.
#![allow(clippy::unwrap_used)]

use open_fatura_motor::{ExemptionReason, TaxRegion, VatCategory, vat_rate};

const MAINLAND: TaxRegion = TaxRegion::MAINLAND;
const AZORES: TaxRegion = TaxRegion::AZORES;
const MADEIRA: TaxRegion = TaxRegion::MADEIRA;

/// The reduced, intermediate and normal rates on a day.
fn rates(region: TaxRegion, date: &str) -> [Option<String>; 3] {
    [
        VatCategory::Reduced,
        VatCategory::Intermediate,
        VatCategory::Normal,
    ]
    .map(|category| vat_rate(region, category, date).map(|rate| rate.to_string()))
}

fn known(rates: [&str; 3]) -> [Option<String>; 3] {
    rates.map(|rate| Some(rate.to_string()))
}

#[test]
fn has_the_rates_in_force() {
    let today = "2026-12-26";
    assert_eq!(rates(MAINLAND, today), known(["6", "13", "23"]));
    assert_eq!(rates(AZORES, today), known(["4", "9", "16"]));
    assert_eq!(rates(MADEIRA, today), known(["4", "12", "22"]));
}

#[test]
fn a_rate_starts_on_its_first_day() {
    // Madeira's reduced rate went down to 4% on 1 October 2024.
    assert_eq!(rates(MADEIRA, "2024-10-01"), known(["4", "12", "22"]));
    let before = [None, Some("12".to_string()), Some("22".to_string())];
    assert_eq!(rates(MADEIRA, "2024-09-30"), before);
    assert_eq!(rates(AZORES, "2021-07-01"), known(["4", "9", "16"]));
}

#[test]
fn does_not_guess_rates_older_than_its_sources() {
    assert_eq!(rates(MAINLAND, "2010-12-31"), [None, None, None]);
    assert_eq!(rates(AZORES, "2021-06-30"), [None, None, None]);
    assert_eq!(rates(MADEIRA, "2012-03-31"), [None, None, None]);
}

#[test]
fn does_not_know_the_rates_of_other_countries() {
    let france = TaxRegion::from_code("FR").unwrap();
    assert_eq!(rates(france, "2026-12-26"), [None, None, None]);
}

#[test]
fn lines_without_vat_have_a_zero_rate_anywhere() {
    let france = TaxRegion::from_code("FR").unwrap();
    for region in [MAINLAND, france] {
        for category in [VatCategory::Exempt, VatCategory::NotSubject] {
            let rate = vat_rate(region, category, "2026-12-26").unwrap();
            assert!(rate.is_zero(), "{region} {category:?}");
        }
    }
}

#[test]
fn refuses_dates_in_any_other_format() {
    for date in ["", "2026", "26-12-2026", "2026-02-30"] {
        assert_eq!(
            vat_rate(MAINLAND, VatCategory::Normal, date),
            None,
            "{date}"
        );
        assert_eq!(
            vat_rate(MAINLAND, VatCategory::Exempt, date),
            None,
            "{date}"
        );
    }
}

#[test]
fn has_every_exemption_reason_once() {
    let codes: Vec<_> = ExemptionReason::all().map(ExemptionReason::code).collect();
    assert_eq!(codes.len(), 33);
    // In order, so there are no repeated ones.
    assert!(codes.is_sorted_by(|a, b| a < b), "{codes:?}");
    for code in codes {
        let number = code.strip_prefix('M').unwrap();
        assert!(number.len() == 2 && number.parse::<u8>().is_ok(), "{code}");
        assert_eq!(ExemptionReason::from_code(code).unwrap().code(), code);
    }
}

#[test]
fn finds_a_reason_by_its_code() {
    let small_business = ExemptionReason::from_code("M10").unwrap();
    assert_eq!(small_business.mention(), "IVA – regime de isenção");
    assert_eq!(small_business.law(), "Artigo 53.º n.º 1 do CIVA");
    for code in ["", "M03", "m10", "M100"] {
        assert_eq!(ExemptionReason::from_code(code), None, "{code}");
    }
}
