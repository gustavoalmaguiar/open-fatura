// SPDX-License-Identifier: AGPL-3.0-or-later
//! The cents that credit notes round away, and the next one takes (docs/duvidas-at.md, 7.1). The engine works them
//! out, and the database checks them with a calculation of its own.
#![allow(clippy::unwrap_used)]

mod common;

use common::{Setup, setup};
use open_fatura_motor::{
    Credited, Decimal, LineTax, TaxRegion, VatCategory, parse_decimal, to_cents,
};
use serde::Deserialize;
use std::collections::BTreeMap;

/// An invoice, and notes and cancellations over it. The first ones were worked out by another program. In the others,
/// without a floor, some note would be below zero and the ones after it would add up to more than the invoice.
#[derive(Deserialize)]
struct Case {
    /// Units, price and rate.
    lines: Vec<[String; 3]>,
    steps: Vec<Step>,
    /// The base and the VAT of each rate.
    invoice: BTreeMap<String, [String; 2]>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Step {
    /// Its place, from 1, among the notes.
    Cancel { cancel: usize },
    /// How many units of each line come back, and what the note has at each rate.
    Note {
        units: Vec<u32>,
        taxes: BTreeMap<String, [String; 2]>,
    },
}

type Taxes = BTreeMap<String, [Decimal; 2]>;

fn dec(text: &str) -> Decimal {
    parse_decimal(text).unwrap()
}

/// Without rounding, what these units cost at a rate.
fn net_of(lines: &[[String; 3]], units: &[u32], rate: &str) -> Decimal {
    let lines = lines.iter().zip(units).filter(|(line, _)| line[2] == rate);
    lines
        .map(|(line, units)| dec(&line[1]) * Decimal::from(*units))
        .sum()
}

fn rounded(net: Decimal, rate: &str) -> [Decimal; 2] {
    [net, net * dec(rate) / Decimal::ONE_HUNDRED].map(to_cents)
}

/// Whoever credits an invoice, with the notes that count. `None` is a cancelled one.
struct Credits {
    lines: Vec<[String; 3]>,
    sold: Vec<u32>,
    notes: Vec<Option<(Vec<u32>, Taxes)>>,
}

impl Credits {
    fn of(lines: Vec<[String; 3]>) -> Self {
        let sold = lines.iter().map(|line| line[0].parse().unwrap()).collect();
        Self {
            lines,
            sold,
            notes: Vec::new(),
        }
    }

    fn returned(&self) -> Vec<u32> {
        let mut all = vec![0; self.sold.len()];
        for (units, _) in self.notes.iter().flatten() {
            all.iter_mut().zip(units).for_each(|(all, it)| *all += it);
        }
        all
    }

    /// What the notes that count add up to at a rate.
    fn taken(&self, rate: &str) -> [Decimal; 2] {
        let taxes = self
            .notes
            .iter()
            .flatten()
            .filter_map(|(_, taxes)| taxes.get(rate));
        taxes.fold([Decimal::ZERO; 2], |sum, it| {
            [sum[0] + it[0], sum[1] + it[1]]
        })
    }

    fn note(&mut self, units: &[u32]) -> Taxes {
        let returned = self.returned();
        let mut taxes = Taxes::new();
        for rate in self.rates() {
            let is_there = self
                .lines
                .iter()
                .zip(units)
                .any(|(line, units)| line[2] == rate && *units > 0);
            if !is_there {
                continue;
            }
            let all = net_of(&self.lines, &self.sold, &rate);
            let net = net_of(&self.lines, &returned, &rate);
            let ([base, vat], invoice) = (self.taken(&rate), rounded(all, &rate));
            let so_far = Credited {
                tax: LineTax {
                    tax_region: TaxRegion::MAINLAND,
                    vat_category: VatCategory::Normal,
                    vat_percent: dec(&rate),
                },
                net,
                base,
                vat,
                net_left: all - net,
                base_left: invoice[0] - base,
                vat_left: invoice[1] - vat,
            };
            let (base, vat) = so_far.settle(net_of(&self.lines, units, &rate)).unwrap();
            taxes.insert(rate, [base, vat]);
        }
        self.notes.push(Some((units.to_vec(), taxes.clone())));
        taxes
    }

    fn rates(&self) -> Vec<String> {
        let mut rates: Vec<_> = self.lines.iter().map(|line| line[2].clone()).collect();
        rates.sort();
        rates.dedup();
        rates
    }

    /// Never below zero, never above the invoice, and nothing left after the last unit came back in the last
    /// note. If a note was cancelled after it, some cents can stay until the next one.
    fn check(&self, was_a_note: bool, what: &str) {
        for rate in self.rates() {
            let invoice = rounded(net_of(&self.lines, &self.sold, &rate), &rate);
            let taken = self.taken(&rate);
            assert!(taken[0] <= invoice[0] && taken[1] <= invoice[1], "{what}");
            if was_a_note && self.returned() == self.sold {
                assert_eq!(taken, invoice, "{what}");
            }
        }
        let mut amounts = self
            .notes
            .iter()
            .flatten()
            .flat_map(|(_, taxes)| taxes.values().flatten());
        // Not even the sign of a zero.
        assert!(amounts.all(|it| !it.is_sign_negative()), "{what}");
    }
}

#[test]
fn each_note_has_what_it_should() {
    let cases: Vec<Case> = serde_json::from_str(include_str!("settling.json")).unwrap();
    assert_eq!(cases.len(), 39);
    for (number, case) in cases.into_iter().enumerate() {
        let mut credits = Credits::of(case.lines);
        for step in case.steps {
            let what = format!("case {number}, note {}", credits.notes.len() + 1);
            match step {
                Step::Cancel { cancel } => {
                    credits.notes[cancel - 1] = None;
                    credits.check(false, &what);
                }
                Step::Note { units, taxes } => {
                    let taxes: Taxes = taxes
                        .into_iter()
                        .map(|(rate, amounts)| (rate, amounts.map(|it| dec(&it))))
                        .collect();
                    assert_eq!(credits.note(&units), taxes, "{what}");
                    credits.check(true, &what);
                }
            }
        }
        for (rate, amounts) in case.invoice {
            let whole = net_of(&credits.lines, &credits.sold, &rate);
            assert_eq!(rounded(whole, &rate), amounts.map(|it| dec(&it)));
        }
    }
}

/// Numbers that change in every step, and always the same ones.
struct Dice(u64);

impl Dice {
    fn below(&mut self, most: u32) -> u32 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        u32::try_from(self.0 >> 33).unwrap() % most
    }
}

/// Most of the prices are of less than a cent, which is where the rounding goes wrong.
#[test]
fn whatever_the_order_the_notes_never_pass_the_invoice() {
    let mut dice = Dice(28);
    let (mut closed, mut cancelled) = (0, 0);
    for number in 0..8000 {
        let lines = (0..=dice.below(3)).map(|_| {
            let most = [30, 30, 30, 9999][dice.below(4) as usize];
            let price = Decimal::new(i64::from(1 + dice.below(most)), 3).to_string();
            let rate = ["0", "4", "6", "13", "22", "23"][dice.below(6) as usize];
            [(2 + dice.below(6)).to_string(), price, rate.to_string()]
        });
        let mut credits = Credits::of(lines.collect());
        for _ in 0..9 {
            let left: Vec<_> = credits
                .sold
                .iter()
                .zip(credits.returned())
                .map(|(sold, returned)| sold - returned)
                .collect();
            let active: Vec<_> = (0..credits.notes.len())
                .filter(|it| credits.notes[*it].is_some())
                .collect();
            let is_note = active.is_empty() || dice.below(3) > 0;
            if is_note {
                let units: Vec<_> = left.iter().map(|it| dice.below(it + 1)).collect();
                if units.iter().all(|it| *it == 0) {
                    continue;
                }
                credits.note(&units);
                closed += u32::from(credits.returned() == credits.sold);
            } else {
                let most = u32::try_from(active.len()).unwrap();
                credits.notes[active[dice.below(most) as usize]] = None;
                cancelled += 1;
            }
            credits.check(is_note, &format!("{number}: {:?}", credits.lines));
        }
    }
    assert!(closed > 500 && cancelled > 5000, "{closed} {cancelled}");
}

/// The rule is in two languages, and a note where they differ would never be issued.
#[tokio::test]
async fn the_database_and_the_engine_settle_the_same() {
    let mut it: Setup = setup().await;
    let mut dice = Dice(7);
    let mut asked: Vec<[Decimal; 8]> = Vec::new();
    for _ in 0..20_000 {
        let mut amount = |most, places| Decimal::new(i64::from(dice.below(most)), places);
        let (net, net_left) = (amount(90_000, 4), amount(90_000, 4));
        let percent = [0, 4, 6, 13, 22, 23][amount(6, 0).mantissa() as usize];
        let note = match amount(4, 0).mantissa() {
            0 => net_left,
            1 => (net_left - amount(30, 7)).max(Decimal::ZERO),
            _ => amount(90_000, 4),
        };
        // Close to what they should be, as after a cancellation.
        let vat = net * Decimal::from(percent) / Decimal::ONE_HUNDRED;
        let near = |it: Decimal, cents: Decimal| {
            (to_cents(it) + cents - Decimal::new(2, 2)).max(Decimal::ZERO)
        };
        let (base, vat) = (near(net, amount(5, 2)), near(vat, amount(5, 2)));
        let (base_left, vat_left) = (amount(900, 2), amount(300, 2));
        asked.push([
            net,
            base,
            vat,
            net_left,
            base_left,
            vat_left,
            percent.into(),
            note,
        ]);
    }
    // More digits than the ones that both keep. The first would be zero without rounding twice, and the others
    // wouldn't fit in the engine.
    for (net, left, note) in [
        ("0", "5", "0.0049999999996"),
        ("8130081300812.99", "5", "0.1234567890123456789012345"),
        ("0", "8130081300812.99", "0.1234567890123456789012345"),
    ] {
        let percent = Decimal::from(23);
        let vat = to_cents(dec(net) * percent / Decimal::ONE_HUNDRED);
        let (base_left, vat_left) = (to_cents(dec(left)), Decimal::ONE);
        let net_left = dec(left);
        asked.push([
            dec(net),
            to_cents(dec(net)),
            vat,
            net_left,
            base_left,
            vat_left,
            percent,
            dec(note),
        ]);
    }
    let text = |place: usize| {
        asked
            .iter()
            .map(|it| it[place].to_string())
            .collect::<Vec<_>>()
    };
    let mut query = sqlx::query_as::<_, (String, String)>(
        "select s.base::text, s.vat::text
         from unnest($1::numeric[], $2::numeric[], $3::numeric[], $4::numeric[], $5::numeric[],
                 $6::numeric[], $7::numeric[], $8::numeric[])
                 with ordinality as a(a, b, c, d, e, f, g, h, place)
             cross join lateral settle(a, b, c, d, e, f, g, h) s
         order by a.place",
    );
    for place in 0..8 {
        query = query.bind(text(place));
    }
    let found = query.fetch_all(&mut it.app).await.unwrap();
    assert_eq!(found.len(), asked.len());
    for (asked, (base, vat)) in asked.iter().zip(found) {
        let [
            net,
            base_before,
            vat_before,
            net_left,
            base_left,
            vat_left,
            vat_percent,
            note,
        ] = *asked;
        let so_far = Credited {
            tax: LineTax {
                tax_region: TaxRegion::MAINLAND,
                vat_category: VatCategory::Normal,
                vat_percent,
            },
            net,
            base: base_before,
            vat: vat_before,
            net_left,
            base_left,
            vat_left,
        };
        assert_eq!(
            so_far.settle(note),
            Ok((dec(&base), dec(&vat))),
            "{asked:?}"
        );
    }
}
