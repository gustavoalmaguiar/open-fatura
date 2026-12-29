// SPDX-License-Identifier: Apache-2.0
//! Expected values were worked out by hand from the rules cited in `src/totals.rs`.
#![allow(clippy::unwrap_used)]

use open_fatura_motor::{
    AnyLine, Decimal, Line, LineTax, TaxRegion, TaxSummary, TotalsError, VatCategory, VatOnlyLine,
    line_net, to_cents, totals,
};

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

fn tax(tax_region: TaxRegion, vat_category: VatCategory, vat_percent: &str) -> LineTax {
    LineTax {
        tax_region,
        vat_category,
        vat_percent: dec(vat_percent),
    }
}

fn mainland(vat_category: VatCategory, vat_percent: &str) -> LineTax {
    tax(TaxRegion::MAINLAND, vat_category, vat_percent)
}

/// Corrects one unit charged at 23% that should be at 6%.
fn from_23_to_6(vat: &str) -> VatOnlyLine {
    VatOnlyLine {
        quantity: Decimal::ONE,
        charged: mainland(VatCategory::Normal, "23"),
        due: mainland(VatCategory::Reduced, "6"),
        vat: dec(vat),
    }
}

#[test]
fn a_vat_only_line_has_tax_and_no_amount() {
    // Ofício-Circulado n.º 25131/2026, example 9: the note is only for the difference in VAT.
    let t = totals([&from_23_to_6("170")]).unwrap();
    assert_eq!(
        [t.net, t.vat, t.gross].map(|it| it.to_string()),
        ["0.00", "170.00", "170.00"]
    );
    // Under the rate that should have been charged (AT, frequently asked question 2958).
    let expected = TaxSummary {
        tax_region: TaxRegion::MAINLAND,
        vat_category: VatCategory::Reduced,
        vat_percent: dec("6"),
        base: dec("0"),
        vat: dec("170"),
    };
    assert_eq!(t.taxes, [expected]);
}

#[test]
fn the_vat_goes_under_the_rate_due_unless_there_is_none() {
    let normal = mainland(VatCategory::Normal, "23");
    let reduced = mainland(VatCategory::Reduced, "6");
    let exempt = mainland(VatCategory::Exempt, "0");
    for (charged, due, filed) in [
        (normal, reduced, reduced),
        (reduced, normal, normal),
        (exempt, normal, normal),
        // Nothing times 0% gives the VAT to return, so it goes under the rate that was charged.
        (normal, exempt, normal),
    ] {
        let line = VatOnlyLine {
            charged,
            due,
            ..from_23_to_6("1")
        };
        let t = totals([&line]).unwrap();
        let summary = &t.taxes[0];
        let ours = tax(
            summary.tax_region,
            summary.vat_category,
            &summary.vat_percent.to_string(),
        );
        assert_eq!(ours, filed, "{charged:?} -> {due:?}");
    }
}

#[test]
fn vat_only_lines_add_to_the_other_lines_of_their_rate() {
    // 0.195 x 6% = 0.0117. The base isn't rounded before the VAT, and the correction doesn't
    // change that.
    let sale = line("1", "0.195", "0", "6");
    let correction = from_23_to_6("1.23");
    let t = totals([AnyLine::Sale(&sale), AnyLine::VatOnly(&correction)]).unwrap();
    assert_eq!(t.taxes.len(), 1);
    assert_eq!(t.taxes[0].base, dec("0.20"));
    assert_eq!(t.taxes[0].vat, dec("1.24"));
    assert_eq!(t.gross, dec("1.44"));
}

#[test]
fn a_vat_only_line_has_to_change_the_rate() {
    for percent in ["23", "23.0"] {
        let line = VatOnlyLine {
            due: mainland(VatCategory::Normal, percent),
            ..from_23_to_6("1")
        };
        assert_eq!(totals([&line]), Err(TotalsError::SameVatRate));
    }
}

#[test]
fn a_vat_only_line_stays_in_its_region() {
    // 1000 euros at 23% in the mainland that should be at 16% in the Azores. A note of 70 euros
    // would leave 230 euros in the mainland, where nothing is due, and take 70 from the Azores,
    // where 160 are.
    let normal = mainland(VatCategory::Normal, "23");
    let azores = |category, percent| tax(TaxRegion::AZORES, category, percent);
    let azores_normal = azores(VatCategory::Normal, "16");
    let azores_reduced = azores(VatCategory::Reduced, "4");
    let madeira = tax(TaxRegion::MADEIRA, VatCategory::Reduced, "4");
    let spain = tax(
        TaxRegion::from_code("ES").unwrap(),
        VatCategory::Normal,
        "21",
    );
    let exempt = mainland(VatCategory::Exempt, "0");
    let not_subject = LineTax {
        vat_category: VatCategory::NotSubject,
        ..tax(spain.tax_region, VatCategory::Exempt, "0")
    };
    let error = Err(TotalsError::DifferentRegions);
    for (charged, due, accepted) in [
        (normal, azores_normal, false),
        (normal, spain, false),
        // The same percentage, but it's due somewhere else.
        (azores_reduced, madeira, false),
        (azores_normal, azores_reduced, true),
        // The note has all the tax, and not a difference. It goes where the tax was, or is due
        // (Ofício-Circulado n.º 25131/2026, points 23 and 25).
        (exempt, azores_normal, true),
        (normal, not_subject, true),
    ] {
        let line = VatOnlyLine {
            charged,
            due,
            ..from_23_to_6("1")
        };
        let result = totals([&line]);
        assert_eq!(result.is_ok(), accepted, "{charged:?} -> {due:?}");
        assert!(accepted || result == error);
    }
}

#[test]
fn a_vat_only_line_has_whole_cents_to_correct() {
    for vat in ["-1", "0.005", "170.001"] {
        assert_eq!(
            totals([&from_23_to_6(vat)]),
            Err(TotalsError::InvalidVatCorrection),
            "{vat}"
        );
    }
    for vat in ["0.01", "170.000"] {
        assert!(totals([&from_23_to_6(vat)]).is_ok(), "{vat}");
    }
}

#[test]
fn a_vat_only_line_says_how_many_units_it_corrects() {
    for quantity in ["0", "-1"] {
        let line = VatOnlyLine {
            quantity: dec(quantity),
            ..from_23_to_6("1")
        };
        assert_eq!(totals([&line]), Err(TotalsError::InvalidVatCorrection));
    }
    let half = VatOnlyLine {
        quantity: dec("0.5"),
        ..from_23_to_6("1")
    };
    assert!(totals([&half]).is_ok());
}

#[test]
fn both_rates_of_a_vat_only_line_have_to_be_possible() {
    let good = from_23_to_6("1");
    for (bad, error) in [
        (
            mainland(VatCategory::Exempt, "23"),
            TotalsError::VatDoesNotMatchCategory,
        ),
        (
            mainland(VatCategory::Normal, "0"),
            TotalsError::VatDoesNotMatchCategory,
        ),
        (
            mainland(VatCategory::Normal, "100.01"),
            TotalsError::VatOutOfRange,
        ),
    ] {
        for line in [
            VatOnlyLine {
                charged: bad,
                ..good
            },
            VatOnlyLine { due: bad, ..good },
        ] {
            assert_eq!(totals([&line]), Err(error), "{line:?}");
        }
    }
}

#[test]
fn refuses_a_unit_base_that_does_not_give_the_vat_back() {
    // The base of each unit would have more decimal places than a Decimal can hold.
    let line = VatOnlyLine {
        quantity: dec("1000000000000000000000000000"),
        ..from_23_to_6("0.01")
    };
    assert_eq!(totals([&line]), Err(TotalsError::TooPrecise));
}

#[test]
fn a_line_can_change_its_rate_without_moving_a_cent() {
    // Ten lines of 1.10 euros at 22% that should be at 23% are 11 cents short, and not all of them
    // get one. The rate of all of them was wrong (Ofício-Circulado n.º 25131/2026, point 25).
    let line = |vat| VatOnlyLine {
        charged: mainland(VatCategory::Normal, "22"),
        due: mainland(VatCategory::Normal, "23"),
        ..from_23_to_6(vat)
    };
    let lines = [line("0.01"), line("0"), line("0.02")];
    let t = totals(&lines).unwrap();
    assert_eq!([t.net, t.vat], [dec("0.00"), dec("0.03")]);
    // But all together they have to change something.
    for lines in [&[line("0")][..], &[line("0"), line("0.00")]] {
        assert_eq!(totals(lines), Err(TotalsError::InvalidVatCorrection));
    }
    // Also next to a sale, which hides that the total is zero.
    let sale = crate::line("1", "100", "0", "6");
    let nothing = line("0");
    let lines = [AnyLine::VatOnly(&nothing), AnyLine::Sale(&sale)];
    assert_eq!(totals(lines), Err(TotalsError::InvalidVatCorrection));
}

#[test]
fn a_correction_of_minus_zero_is_zero() {
    // What `before - after` negated gives when both are the same. Documents have no negative values
    // (Despacho n.º 8632/2014, 2.2.6), and this one would print "-0.00".
    let nothing = VatOnlyLine {
        due: mainland(VatCategory::Intermediate, "13"),
        vat: -dec("0.00"),
        ..from_23_to_6("1")
    };
    assert!(nothing.vat.is_sign_negative());
    let t = totals([&from_23_to_6("0.02"), &nothing]).unwrap();
    let shown: Vec<_> = t.taxes.iter().map(|tax| tax.vat.to_string()).collect();
    assert_eq!(shown, ["0.02", "0.00"]);
}

#[test]
fn the_cents_of_a_correction_can_be_shared_without_negative_lines() {
    // Lines at 22% that should be at 23%. One at a time, the VAT of ten lines of 0.10 euros goes
    // 0.22, 0.22, 0.23, 0.22, and the third one would take a cent back. In fifteen of 0.07 euros
    // it's the last one, and there is no other to make up for it.
    for (count, price, drop, expected) in [(10, "0.10", 3, "0.01"), (15, "0.07", 15, "0.01")] {
        let sale = |percent| crate::line("1", price, "0", percent);
        let vat = |changed: usize| {
            let lines: Vec<_> = (0..count)
                .map(|line| sale(if line < changed { "23" } else { "22" }))
                .collect();
            totals(&lines).unwrap().vat
        };
        assert!(vat(drop) < vat(drop - 1), "{price}");
        // The highest so far, but never more than the end.
        let (mut lines, mut highest) = (Vec::new(), vat(0));
        for changed in 1..=count {
            let next = highest.max(vat(changed).min(vat(count)));
            lines.push(VatOnlyLine {
                charged: mainland(VatCategory::Normal, "22"),
                due: mainland(VatCategory::Normal, "23"),
                ..from_23_to_6(&(next - highest).to_string())
            });
            highest = next;
        }
        assert_eq!(totals(&lines).unwrap().vat, dec(expected), "{price}");
    }
}

/// The VAT of each one has more digits than there are, and the one of both doesn't.
#[test]
fn what_a_line_costs_does_not_depend_on_its_vat() {
    let first = line("1", "0.555555555555555555555555556", "0", "23");
    let second = line("1", "0.444444444444444444444444444", "0", "23");
    assert_eq!(totals([&first]), Err(TotalsError::TooPrecise));
    assert_eq!(to_cents(line_net(&first).unwrap()).to_string(), "0.56");
    assert_eq!(to_cents(line_net(&second).unwrap()).to_string(), "0.44");
    assert_eq!(totals([&first, &second]).unwrap().net.to_string(), "1.00");
}

/// The lines with as many digits as there are. A version that no longer works out one of these can't write the SAF-T
/// file of whoever issued it. Lines can be added here, but never taken out. The nets come from another program, with
/// fractions.
#[test]
fn what_was_issued_can_always_be_worked_out_again() {
    for (quantity, price, discount, net) in [
        // Only by multiplying first by the percentage, as before.
        (
            "0.22874199719693",
            "3.378620983206",
            "99.5",
            "0.0038641625573499786630237879",
        ),
        (
            "1.53644626894",
            "0.190903109108452",
            "87.5",
            "0.03666404621484085065238511",
        ),
        (
            "0.2408054667708926",
            "2.5119290263",
            "0.5",
            "0.6018618104651576276303760031",
        ),
        (
            "0.4626030724058756",
            "0.1946802754",
            "99.5",
            "0.0004502984676843100119307012",
        ),
        (
            "0.305150358377122",
            "0.39283741429",
            "0.5",
            "0.1192751053657627699360140131",
        ),
        // Only by turning the percentage into a factor first.
        (
            "12.19200127907286",
            "8.50814189799",
            "20",
            "82.98502152226197659831804112",
        ),
        (
            "3.758970373533",
            "8.22419790311132",
            "0",
            "30.91451626386767388328069356",
        ),
        (
            "12.8838355240797571",
            "2.5310171364",
            "50",
            "16.30460424700247003022478422",
        ),
        (
            "12.8252138362934648",
            "8.515346128",
            "0",
            "109.2111349816535813563842944",
        ),
        // In both ways.
        (
            "3.97172755435063",
            "8.02276503845",
            "0",
            "31.8642369652927565567317235",
        ),
        (
            "12.204999989405725",
            "2.171373719",
            "0.5",
            "26.369108136303915344675568625",
        ),
        (
            "12.17724038246",
            "0.3680809792434",
            "50",
            "2.241105282229075768715382",
        ),
        (
            "1.55378198834",
            "2.50831030591516",
            "87.5",
            "0.4871709218123213710186543",
        ),
    ] {
        let line = line(quantity, price, discount, "0");
        assert_eq!(line_net(&line), Ok(dec(net)), "{quantity} x {price}");
        assert_eq!(totals(&[line]).unwrap().net, to_cents(dec(net)));
    }
}
