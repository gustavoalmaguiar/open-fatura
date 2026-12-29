// SPDX-License-Identifier: Apache-2.0
//! Credit notes for parts of an invoice, whose totals have to add up to the ones of the invoice.
#![allow(clippy::unwrap_used)]

use open_fatura_motor::{
    Credited, Decimal, Left, Line, LineTax, TaxRegion, TaxSummary, Totals, VatCategory,
    credit_note_totals, line_net, parse_decimal, shortened, to_cents, totals,
};

fn dec(text: &str) -> Decimal {
    parse_decimal(text).unwrap()
}

fn sale(units: u32, price: &str, discount: u32, rate: u32) -> Line {
    let vat_category = match rate {
        0 => VatCategory::Exempt,
        6 => VatCategory::Reduced,
        13 => VatCategory::Intermediate,
        23 => VatCategory::Normal,
        _ => unreachable!("no other rate is used here"),
    };
    Line {
        quantity: units.into(),
        unit_price: dec(price),
        discount_percent: discount.into(),
        tax_region: TaxRegion::MAINLAND,
        vat_category,
        vat_percent: rate.into(),
    }
}

fn tax_of(line: &Line) -> LineTax {
    LineTax {
        tax_region: line.tax_region,
        vat_category: line.vat_category,
        vat_percent: line.vat_percent,
    }
}

fn is_at(tax: &TaxSummary, line: LineTax) -> bool {
    (tax.vat_category, tax.vat_percent) == (line.vat_category, line.vat_percent)
}

/// An invoice, and the notes that still count, each one with its units of each line.
struct Invoice {
    lines: Vec<Line>,
    totals: Totals,
    notes: Vec<(Vec<u32>, Totals)>,
}

impl Invoice {
    fn new(lines: Vec<Line>) -> Self {
        let totals = totals(&lines).unwrap();
        Self {
            lines,
            totals,
            notes: Vec::new(),
        }
    }

    fn units_left(&self, place: usize) -> u32 {
        let credited: u32 = self.notes.iter().map(|it| it.0[place]).sum();
        u32::try_from(self.lines[place].quantity).unwrap() - credited
    }

    fn part(&self, units: &[u32]) -> Vec<Line> {
        let with_units = self.lines.iter().zip(units).filter(|it| *it.1 > 0);
        let part = |(line, units): (&Line, &u32)| Line {
            quantity: (*units).into(),
            ..line.clone()
        };
        with_units.map(part).collect()
    }

    fn credited(&self, tax: LineTax) -> [Decimal; 2] {
        let of_this = self.notes.iter().flat_map(|it| &it.1.taxes);
        let of_this = of_this.filter(|it| is_at(it, tax));
        of_this.fold([Decimal::ZERO; 2], |[base, vat], it| {
            [base + it.base, vat + it.vat]
        })
    }

    fn left(&self) -> Left {
        let net = |units: &dyn Fn(usize) -> u32, tax| -> Decimal {
            let units: Vec<_> = (0..self.lines.len()).map(units).collect();
            let part = self.part(&units);
            let nets = part.iter().filter(|it| tax_of(it) == tax);
            nets.map(|it| shortened(line_net(it).unwrap())).sum()
        };
        let taxes = self.totals.taxes.iter().map(|summary| {
            let tax = LineTax {
                tax_region: summary.tax_region,
                vat_category: summary.vat_category,
                vat_percent: summary.vat_percent,
            };
            let [base, vat] = self.credited(tax);
            Credited {
                tax,
                net: net(&|it| self.notes.iter().map(|note| note.0[it]).sum(), tax),
                base,
                vat,
                net_left: net(&|it| self.units_left(it), tax),
                base_left: (summary.base - base).max(Decimal::ZERO),
                vat_left: summary.vat - vat,
            }
        });
        let gross: Decimal = self.notes.iter().map(|it| it.1.gross).sum();
        Left {
            taxes: taxes.collect(),
            gross: self.totals.gross - gross,
        }
    }

    fn credit(&mut self, units: &[u32]) -> &Totals {
        let note = credit_note_totals(&self.part(units), &self.left()).unwrap();
        self.notes.push((units.to_vec(), note));
        &self.notes.last().unwrap().1
    }

    fn sums(&self) -> [Decimal; 3] {
        let notes = self.notes.iter().map(|it| &it.1);
        notes.fold([Decimal::ZERO; 3], |[net, vat, gross], it| {
            [net + it.net, vat + it.vat, gross + it.gross]
        })
    }
}

fn shown(totals: &Totals) -> [String; 3] {
    [totals.net, totals.vat, totals.gross].map(|it| it.to_string())
}

#[test]
fn three_notes_for_a_third_give_back_the_invoice() {
    let mut invoice = Invoice::new(vec![sale(3, "10.01", 0, 23)]);
    assert_eq!(shown(&invoice.totals), ["30.03", "6.9069", "36.94"]);
    for expected in [
        ["10.0127", "2.3023", "12.32"],
        ["10.0073", "2.3023", "12.31"],
        ["10.01", "2.3023", "12.31"],
    ] {
        assert_eq!(shown(invoice.credit(&[1])), expected);
    }
    assert_eq!(
        invoice.sums(),
        ["30.03", "6.9069", "36.94"].map(dec),
        "nothing is left"
    );
}

/// Each one alone would round to 0.34, and give back a cent more than was paid.
#[test]
fn two_rates_never_give_back_more_than_the_total() {
    let half = sale(1, "0.335", 0, 0);
    let mut other = half.clone();
    other.vat_category = VatCategory::NotSubject;
    let mut invoice = Invoice::new(vec![half, other]);
    assert_eq!(shown(&invoice.totals), ["0.67", "0.00", "0.67"]);
    let gross = [[1, 0], [0, 1]].map(|units| invoice.credit(&units).gross);
    assert_eq!(gross.iter().sum::<Decimal>(), dec("0.67"));
    let [net, _, _] = invoice.sums();
    assert!((net - dec("0.67")).abs() < dec("0.005"), "{net}");
    // One note for both has no such problem.
    let mut invoice = Invoice::new(invoice.lines);
    assert_eq!(shown(invoice.credit(&[1, 1])), ["0.67", "0.00", "0.67"]);
}

/// Always the same numbers, so that a failure can be seen again.
struct Dice(u64);

impl Dice {
    fn up_to(&mut self, most: u32) -> u32 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        u32::try_from((self.0 >> 33) % u64::from(most + 1)).unwrap()
    }
}

/// The measures behind docs/duvidas-at.md, 7.1.
#[test]
fn parts_of_an_invoice_add_up_to_it() {
    let mut dice = Dice(7);
    let (mut ended_away, mut furthest) = (0, Decimal::ZERO);
    const INVOICES: u32 = 4000;
    for number in 0..INVOICES {
        let rates = [[23, 23, 23], [23, 6, 23], [23, 13, 6], [23, 0, 6]][dice.up_to(3) as usize];
        let places = [2, 2, 4][dice.up_to(2) as usize];
        let lines = (0..=dice.up_to(4)).map(|it| {
            let price = Decimal::new(i64::from(1 + dice.up_to(199_999)), places);
            let discount = [0, 0, 10, 25][dice.up_to(3) as usize];
            let rate = rates[it as usize % 3];
            sale(1 + dice.up_to(5), &price.to_string(), discount, rate)
        });
        let mut invoice = Invoice::new(lines.collect());
        let cancels = number % 4 == 3;
        let mut cancelled = false;
        for turn in 0.. {
            let count = invoice.lines.len();
            let left: Vec<_> = (0..count).map(|it| invoice.units_left(it)).collect();
            if left.iter().all(|it| *it == 0) {
                break;
            }
            let units: Vec<_> = left.iter().map(|it| dice.up_to(*it)).collect();
            if units.iter().all(|it| *it == 0) {
                continue;
            }
            let note = invoice.credit(&units).clone();
            let what = format!("invoice {number}, turn {turn}: {note:?}");
            // Each document adds up by itself.
            assert_eq!(to_cents(note.net + note.vat), note.gross, "{what}");
            let sums = note
                .taxes
                .iter()
                .fold([Decimal::ZERO; 2], |[base, vat], it| {
                    assert!(
                        it.base >= Decimal::ZERO && it.vat >= Decimal::ZERO,
                        "{what}"
                    );
                    assert!(it.base.scale() <= 10 && it.vat.scale() <= 10, "{what}");
                    [base + it.base, vat + it.vat]
                });
            assert_eq!(sums, [note.net, note.vat], "{what}");
            // Neither the total nor the VAT is ever more than the invoice has.
            let [_, vat, gross] = invoice.sums();
            assert!(
                gross <= invoice.totals.gross && vat <= invoice.totals.vat,
                "{what}"
            );
            // And the base only moves by about a cent.
            let lines: Decimal = invoice
                .part(&units)
                .iter()
                .map(|it| line_net(it).unwrap())
                .sum();
            assert!((lines - note.net).abs() < dec("0.02"), "{what}");
            if cancels && turn < 8 && dice.up_to(2) == 0 {
                let place = dice.up_to(u32::try_from(invoice.notes.len()).unwrap() - 1);
                invoice.notes.remove(place as usize);
                cancelled = true;
            }
        }
        let what = format!("invoice {number}: {:?}", invoice.totals);
        let [net, vat, gross] = invoice.sums();
        assert_eq!(
            [vat, gross],
            [invoice.totals.vat, invoice.totals.gross],
            "{what}"
        );
        let away = (net - invoice.totals.net).abs();
        if invoice.totals.taxes.len() == 1 && !cancelled {
            assert!(away.is_zero(), "{what}: {away}");
        }
        ended_away += u32::from(!away.is_zero());
        furthest = furthest.max(away);
    }
    assert!(furthest < dec("0.015"), "{furthest}");
    assert!(ended_away * 10 < INVOICES, "{ended_away} of {INVOICES}");
    println!("{ended_away} of {INVOICES} end with another base, by {furthest} at most");
}

/// The rate that ends here has no other note to give back what this one leaves, so only the other one moves.
#[test]
fn a_rate_that_ends_keeps_its_base() {
    let mut it = Invoice::new(vec![sale(1, "11.03", 0, 23), sale(3, "10.02", 0, 13)]);
    assert_eq!(shown(&it.totals), ["41.09", "6.4447", "47.53"]);
    let note = it.credit(&[1, 1]);
    assert_eq!(shown(note), ["21.0454999999", "3.8395", "24.88"]);
    let bases = [
        (VatCategory::Normal, "11.03"),
        (VatCategory::Intermediate, "10.0154999999"),
    ];
    for (category, base) in bases {
        let tax = note.taxes.iter().find(|it| it.vat_category == category);
        assert_eq!(tax.unwrap().base, dec(base));
    }
}

/// After cancelling a note, less can be left of the total than what the lines round to.
#[test]
fn a_note_is_never_more_than_what_is_left_of_the_total() {
    let line = sale(1, "0.016", 0, 0);
    let left = Left {
        taxes: vec![Credited {
            tax: tax_of(&line),
            net: Decimal::ZERO,
            base: Decimal::ZERO,
            vat: Decimal::ZERO,
            net_left: dec("0.02"),
            base_left: dec("0.02"),
            vat_left: Decimal::ZERO,
        }],
        gross: dec("0.01"),
    };
    let note = credit_note_totals(&[line], &left).unwrap();
    assert_eq!(note.gross, dec("0.01"));
}

/// Units that come back for nothing, after a note that already took their share. No document has a negative value, not
/// even a zero with a sign (Despacho n.º 8632/2014, 2.2.6).
#[test]
fn a_note_worth_nothing_has_plain_zeros() {
    let mut it = Invoice::new(vec![sale(3, "10", 0, 23)]);
    it.credit(&[1]);
    let free = [sale(1, "0", 0, 23)];
    let note = credit_note_totals(&free, &it.left()).unwrap();
    assert_eq!(shown(&note), ["0.00", "0.00", "0.00"]);
    assert_eq!(note.taxes[0].base.to_string(), "0.00");
}

/// The notes that are left after cancelling the ones that rounded up have five cents less than their exact amounts.
/// Each note after that takes a part of it, and the last one doesn't have it all.
#[test]
fn the_cents_of_the_cancelled_notes_are_shared() {
    let mut it = Invoice::new(vec![sale(24, "2.35", 0, 13)]);
    for _ in 0..24 {
        it.credit(&[1]);
    }
    let rounded_up = |note: &Totals| note.gross > note.net + note.vat;
    it.notes.retain(|it| !rounded_up(&it.1));
    let cancelled = 24 - it.notes.len();
    let left = it.left();
    let exact: Decimal = left.taxes.iter().map(|it| it.base_left + it.vat_left).sum();
    assert!((left.gross - exact).abs() > dec("0.05"));
    // Two at a time, which round the other way.
    let mut missing = u32::try_from(cancelled).unwrap();
    while missing > 0 {
        let units = missing.min(2);
        let note = it.credit(&[units]);
        let away = (note.net - dec("2.35") * Decimal::from(units)).abs();
        assert!(away < dec("0.02"), "{away}");
        missing -= units;
    }
    let [_, vat, gross] = it.sums();
    assert_eq!([vat, gross], [it.totals.vat, it.totals.gross]);
}

/// All the units whose notes rounded one way come back in one note, and a small one is still out. It only has its own
/// share of the cents that are missing, which are more than what it's worth.
#[test]
fn a_small_unit_comes_back_after_a_big_note() {
    for up in [true, false] {
        let mut it = Invoice::new(vec![sale(14, "2.35", 0, 13), sale(1, "0.02", 0, 13)]);
        for _ in 0..14 {
            it.credit(&[1, 0]);
        }
        let exact = dec("2.35") + dec("0.3055");
        it.notes.retain(|it| (it.1.gross > exact) != up);
        let cancelled = 14 - u32::try_from(it.notes.len()).unwrap();
        it.credit(&[cancelled, 0]);
        let last = it.credit(&[0, 1]);
        assert_eq!(last.vat, dec("0.0026"));
        assert!((last.net - dec("0.02")).abs() < dec("0.01"), "{}", last.net);
        let [_, vat, gross] = it.sums();
        assert_eq!([vat, gross], [it.totals.vat, it.totals.gross]);
    }
}
