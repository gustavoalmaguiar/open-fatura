// SPDX-License-Identifier: Apache-2.0
//! Expected values were worked out by hand from the rules cited in `src/totals.rs`.
#![allow(clippy::unwrap_used)]

use open_fatura_motor::{Decimal, Line, TaxRegion, TaxSummary, TotalsError, VatCategory, totals};

fn dec(value: &str) -> Decimal {
    Decimal::from_str_exact(value).unwrap()
}

/// A line taxed in mainland Portugal. A rate of 0 means exempt.
fn line(quantity: &str, unit_price: &str, discount_percent: &str, vat_percent: &str) -> Line {
    let vat_category = match vat_percent {
        "0" => VatCategory::Exempt,
        "6" => VatCategory::Reduced,
        _ => VatCategory::Normal,
    };
    Line {
        quantity: dec(quantity),
        unit_price: dec(unit_price),
        discount_percent: dec(discount_percent),
        tax_region: TaxRegion::MAINLAND,
        vat_category,
        vat_percent: dec(vat_percent),
    }
}

/// Returns `[net, vat, gross]` as they would be printed.
fn amounts(lines: &[Line]) -> [String; 3] {
    let t = totals(lines).unwrap();
    [t.net.to_string(), t.vat.to_string(), t.gross.to_string()]
}

#[test]
fn adds_vat_to_the_net_amount() {
    assert_eq!(
        amounts(&[line("2", "10", "0", "23")]),
        ["20.00", "4.60", "24.60"]
    );
}

#[test]
fn an_empty_draft_totals_zero() {
    assert_eq!(amounts(&[]), ["0.00", "0.00", "0.00"]);
}

#[test]
fn lines_are_not_rounded_before_they_are_added() {
    // 3 x 0.335 = 1.005. Rounding each line first would give 1.02.
    let lines = vec![line("1", "0.335", "0", "23"); 3];
    assert_eq!(amounts(&lines), ["1.01", "0.23", "1.24"]);
}

#[test]
fn vat_is_worked_out_on_the_unrounded_base() {
    // 0.195 x 23% = 0.04485. Using the rounded base (0.20) would give 0.05.
    assert_eq!(
        amounts(&[line("1", "0.195", "0", "23")]),
        ["0.20", "0.04", "0.24"]
    );
}

#[test]
fn the_discount_reduces_the_vat_base() {
    // 100 - 12.5% = 87.50 and 87.50 x 23% = 20.125.
    assert_eq!(
        amounts(&[line("1", "100", "12.5", "23")]),
        ["87.50", "20.13", "107.63"]
    );
}

#[test]
fn the_summary_by_rate_adds_up_to_the_totals() {
    let lines = [line("1", "0.335", "0", "23"), line("1", "0.335", "0", "6")];
    let t = totals(&lines).unwrap();
    let summary: Vec<_> = t
        .taxes
        .iter()
        .map(|r| {
            [
                r.vat_percent.to_string(),
                r.base.to_string(),
                r.vat.to_string(),
            ]
        })
        .collect();
    assert_eq!(summary, [["6", "0.34", "0.02"], ["23", "0.34", "0.08"]]);
    assert_eq!(amounts(&lines), ["0.68", "0.10", "0.78"]);
}

#[test]
fn the_same_rate_written_differently_is_one_rate() {
    let t = totals(&[line("1", "1", "0", "23"), line("1", "1", "0", "23.00")]).unwrap();
    assert_eq!(t.taxes.len(), 1);
}

#[test]
fn half_a_cent_rounds_up() {
    assert_eq!(amounts(&[line("1", "10.145", "0", "0")])[0], "10.15");
}

#[test]
fn rounding_happens_once_and_not_digit_by_digit() {
    assert_eq!(amounts(&[line("1", "10.1446", "0", "0")])[0], "10.14");
}

#[test]
fn accepts_discounts_from_0_to_100_percent_only() {
    assert_eq!(
        amounts(&[line("1", "10", "100", "23")]),
        ["0.00", "0.00", "0.00"]
    );
    for discount in ["-0.01", "100.01"] {
        assert_eq!(
            totals(&[line("1", "10", discount, "23")]),
            Err(TotalsError::DiscountOutOfRange)
        );
    }
}

#[test]
fn rejects_negative_quantities_and_prices() {
    for bad in [line("-1", "10", "0", "23"), line("1", "-10", "0", "23")] {
        assert_eq!(totals(&[bad]), Err(TotalsError::NegativeValue));
    }
}

#[test]
fn rejects_impossible_vat_rates() {
    for vat in ["-1", "100.01"] {
        assert_eq!(
            totals(&[line("1", "10", "0", vat)]),
            Err(TotalsError::VatOutOfRange)
        );
    }
}

#[test]
fn fails_instead_of_losing_digits() {
    // The product needs 30 digits and a Decimal holds 28.
    let lines = [line("123456789.123457", "123456789.123457", "0", "23")];
    assert_eq!(totals(&lines), Err(TotalsError::TooPrecise));
}

#[test]
fn fails_instead_of_losing_digits_when_adding() {
    let lines = [
        line("1", "79228162514264337593543950335", "0", "0"),
        line("1", "0.1", "0", "0"),
    ];
    assert_eq!(totals(&lines), Err(TotalsError::TooPrecise));
}

/// The summary as `[region, code, rate, base, vat]`.
fn taxes(lines: &[Line]) -> Vec<[String; 5]> {
    let row = |t: &TaxSummary| {
        [
            t.tax_region.to_string(),
            t.vat_category.code().to_string(),
            t.vat_percent.to_string(),
            t.base.to_string(),
            t.vat.to_string(),
        ]
    };
    totals(lines).unwrap().taxes.iter().map(row).collect()
}

#[test]
fn each_region_has_its_own_summary() {
    // 4% is the reduced rate in both the Azores and Madeira.
    let four = Line {
        vat_category: VatCategory::Reduced,
        ..line("1", "100", "0", "4")
    };
    let lines = [
        Line {
            tax_region: TaxRegion::MADEIRA,
            ..four.clone()
        },
        Line {
            tax_region: TaxRegion::AZORES,
            ..four
        },
        line("1", "10", "0", "23"),
    ];
    assert_eq!(
        taxes(&lines),
        [
            ["PT", "NOR", "23", "10.00", "2.30"],
            ["PT-AC", "RED", "4", "100.00", "4.00"],
            ["PT-MA", "RED", "4", "100.00", "4.00"],
        ]
    );
}

#[test]
fn foreign_vat_goes_under_the_country() {
    let france = TaxRegion::from_code("FR").unwrap();
    let line = Line {
        tax_region: france,
        ..line("1", "100", "0", "20")
    };
    assert_eq!(taxes(&[line]), [["FR", "NOR", "20", "100.00", "20.00"]]);
}

#[test]
fn exempt_and_not_subject_are_kept_apart() {
    let exempt = line("1", "10", "0", "0");
    let not_subject = Line {
        vat_category: VatCategory::NotSubject,
        ..exempt.clone()
    };
    assert_eq!(
        taxes(&[not_subject, exempt]),
        [
            ["PT", "ISE", "0", "10.00", "0.00"],
            ["PT", "NS", "0", "10.00", "0.00"]
        ]
    );
}

#[test]
fn exempt_and_not_subject_have_a_zero_rate_and_the_others_do_not() {
    for vat_category in [VatCategory::Exempt, VatCategory::NotSubject] {
        let line = Line {
            vat_category,
            ..line("1", "10", "0", "23")
        };
        assert_eq!(
            totals(&[line]),
            Err(TotalsError::VatDoesNotMatchCategory),
            "{vat_category:?}"
        );
    }
    for vat_category in [
        VatCategory::Reduced,
        VatCategory::Intermediate,
        VatCategory::Normal,
    ] {
        let line = Line {
            vat_category,
            ..line("1", "10", "0", "0")
        };
        assert_eq!(
            totals(&[line]),
            Err(TotalsError::VatDoesNotMatchCategory),
            "{vat_category:?}"
        );
    }
}

#[test]
fn reads_and_writes_the_saft_codes() {
    for code in ["PT", "PT-AC", "PT-MA", "FR", "XK"] {
        assert_eq!(TaxRegion::from_code(code).unwrap().to_string(), code);
    }
    for code in ["", "P", "pt", "PRT", "XX", "UK", "PT-XX"] {
        assert_eq!(TaxRegion::from_code(code), None, "{code}");
    }
    for code in ["ISE", "RED", "INT", "NOR", "NS"] {
        assert_eq!(VatCategory::from_code(code).unwrap().code(), code);
    }
    for code in ["", "nor", "OUT"] {
        assert_eq!(VatCategory::from_code(code), None, "{code}");
    }
}

#[test]
fn each_group_is_rounded_on_its_own() {
    // The exact sum is 0.670. Each group rounds to 0.34, and the total has to match the summary.
    let exempt = line("1", "0.335", "0", "0");
    let not_subject = Line {
        vat_category: VatCategory::NotSubject,
        ..exempt.clone()
    };
    assert_eq!(amounts(&[exempt, not_subject]), ["0.68", "0.00", "0.68"]);
}
