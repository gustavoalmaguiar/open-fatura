// SPDX-License-Identifier: Apache-2.0
//! VAT rates and exemption reasons, against the texts cited in `src/rates.rs` and
//! `src/exemption.rs`.
#![allow(clippy::unwrap_used)]

use open_fatura_motor::{Buyer, ExemptionReason, TaxRegion, VatCategory, vat_rate, vat_rates};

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

#[test]
fn a_reverse_charge_depends_on_the_customer() {
    for reason in ExemptionReason::all() {
        let depends = reason.depends_on_customer();
        if reason.mention() == "IVA - autoliquidação" {
            assert!(depends, "{}", reason.code());
        } else {
            let about_the_sale = ["M05", "M16", "M44", "M46"].contains(&reason.code());
            assert_eq!(depends, about_the_sale, "{}", reason.code());
        }
    }
}

/// Nobody else can pay it (Código do IVA, article 2(1)).
#[test]
fn a_reverse_charge_is_only_for_a_taxable_person() {
    let asks = |code: &str| ExemptionReason::from_code(code).unwrap().buyer();
    for reason in ExemptionReason::all() {
        let is_reversed = reason.mention() == "IVA - autoliquidação";
        let is_for_them = matches!(
            reason.buyer(),
            Some(Buyer::TaxablePerson | Buyer::TaxablePersonAnywhere)
        );
        assert_eq!(is_for_them, is_reversed, "{}", reason.code());
        // What asks something of who buys is never about the product alone.
        assert!(
            reason.buyer().is_none() || reason.depends_on_customer(),
            "{}",
            reason.code()
        );
    }
    assert_eq!(asks("M31"), Some(Buyer::TaxablePerson));
    assert_eq!(asks("M40"), Some(Buyer::TaxablePersonAnywhere));
    assert_eq!(asks("M16"), Some(Buyer::WithNif));
    assert_eq!(asks("M46"), Some(Buyer::WithAddress));
    for code in ["M05", "M07", "M10", "M44", "M99"] {
        assert_eq!(asks(code), None, "{code}");
    }
}

#[test]
fn the_saft_text_fits_the_official_schema() {
    for reason in ExemptionReason::all() {
        let length = reason.saft_text().chars().count();
        assert!((6..=60).contains(&length), "{}: {length}", reason.code());
    }
    // It's the mention, unless that is too long.
    let small_business = ExemptionReason::from_code("M10").unwrap();
    assert_eq!(small_business.saft_text(), small_business.mention());
    let antiques = ExemptionReason::from_code("M15").unwrap();
    assert_eq!(antiques.saft_text(), antiques.law());
}

#[test]
fn some_reasons_only_apply_on_certain_dates() {
    let on = |code: &str, date: &str| ExemptionReason::from_code(code).unwrap().is_valid_on(date);
    // The food basket of Lei n.º 17/2023.
    assert!(!on("M26", "2023-04-17"));
    assert!(on("M26", "2023-04-18"));
    assert!(on("M26", "2024-01-04"));
    assert!(!on("M26", "2024-01-05"));
    // Housing works, from Decreto-Lei n.º 97/2026.
    assert!(!on("M35", "2026-06-30"));
    assert!(on("M35", "2026-07-01"));
    assert!(on("M10", "2026-12-26"));
    assert!(!on("M10", "26-12-2026"));
}

#[test]
fn whoever_shows_the_rates_shows_the_ones_that_apply() {
    assert_eq!(vat_rates().count(), 9);
    for (region, category, since, percent) in vat_rates() {
        assert!(category.is_taxed());
        assert_eq!(vat_rate(region, category, since), Some(percent));
    }
}

#[test]
fn the_period_of_a_reason_is_when_it_can_be_used() {
    let with_period: Vec<_> = ExemptionReason::all()
        .filter_map(|it| Some((it.code(), it.period()?)))
        .collect();
    let food = ("M26", ("2023-04-18", "2024-01-04"));
    let new_item = ("M35", ("2026-07-01", "9999-12-31"));
    assert_eq!(with_period, [food, new_item]);
    for (code, (first, last)) in with_period {
        let reason = ExemptionReason::from_code(code).unwrap();
        assert!(reason.is_valid_on(first) && reason.is_valid_on(last));
        assert!(!reason.is_valid_on("2023-04-17"));
    }
}
