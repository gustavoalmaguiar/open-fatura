// SPDX-License-Identifier: Apache-2.0
//! Expected values were worked out by hand from the rules cited in `src/totals.rs`.
#![allow(clippy::unwrap_used)]

use open_fatura_motor::{Decimal, Line, TotalsError, totals};

fn dec(value: &str) -> Decimal {
    Decimal::from_str_exact(value).unwrap()
}

fn line(quantity: &str, unit_price: &str, discount_percent: &str, vat_percent: &str) -> Line {
    Line {
        quantity: dec(quantity),
        unit_price: dec(unit_price),
        discount_percent: dec(discount_percent),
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
        .by_rate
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
    assert_eq!(t.by_rate.len(), 1);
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
