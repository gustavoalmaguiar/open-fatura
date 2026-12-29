// SPDX-License-Identifier: AGPL-3.0-or-later
//! What a credit note takes from an invoice at each rate (docs/duvidas-at.md, 7.1). The engine works it out, and the
//! database checks it with a calculation of its own. That the notes add up to the invoice is in
//! `motor/tests/crediting.rs`.
#![allow(clippy::unwrap_used)]

mod common;

use common::{Setup, setup};
use open_fatura_motor::{
    Credited, Decimal, LineTax, TaxRegion, VatCategory, parse_decimal, to_cents, total_after,
};

fn dec(text: &str) -> Decimal {
    parse_decimal(text).unwrap()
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
        // Close to what they should be, as after a cancellation, and sometimes in cents, as before.
        let vat = net * Decimal::from(percent) / Decimal::ONE_HUNDRED;
        let near = |it: Decimal, away: Decimal, in_cents: bool| {
            let it = if in_cents { to_cents(it) } else { it };
            (it + away - Decimal::new(2, 2)).max(Decimal::ZERO)
        };
        let in_cents = amount(2, 0).is_zero();
        let base = near(net, amount(40_000, 6), in_cents);
        let vat = near(vat, amount(40_000, 6), in_cents);
        let (base_left, vat_left) = (amount(90_000, 4), amount(30_000, 4));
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
        assert_eq!(so_far.part(note), Ok((dec(&base), dec(&vat))), "{asked:?}");
    }
}

/// Close to half a cent, where the last digit of a division decides, and far from it. A note where the two differ would
/// be refused.
#[tokio::test]
async fn the_database_and_the_engine_leave_the_same_total() {
    let mut it: Setup = setup().await;
    let mut dice = Dice(11);
    let mut asked: Vec<[Decimal; 5]> = Vec::new();
    let smallest = Decimal::new(1, 10);
    while asked.len() < 20_000 {
        let mut amount = |most, places| Decimal::new(i64::from(dice.below(most)), places);
        let places = [2, 4, 10][amount(3, 0).mantissa() as usize];
        let in_lines = amount(2_000_000_000, places) + smallest;
        // Any part of it, with every digit.
        let stays = in_lines * amount(1_000_001, 6);
        let stays = stays.round_dp(10);
        let vat_left = amount(400_000_000, places);
        // Several cents away, as after cancelling many notes.
        let away = amount(60, 2) - Decimal::new(30, 2);
        let total_left = to_cents(in_lines + vat_left + away).max(Decimal::ZERO);
        let vat = amount(400_000_000, places).min(vat_left);
        asked.push([total_left, in_lines, stays, vat_left, vat]);
        // The same, with a VAT that puts it on the edge between two cents, or next to it.
        let apart = total_left - in_lines - vat_left;
        let beyond = (apart.abs() - Decimal::new(5, 3)).max(Decimal::ZERO);
        let share = beyond * (stays / in_lines);
        let share = if apart > Decimal::ZERO { share } else { -share };
        let kept = stays + vat_left - vat + share;
        let to_edge = kept - (to_cents(kept) + Decimal::new(5, 3));
        for next in -2..=2 {
            let vat = (vat + to_edge).round_dp(10) + smallest * Decimal::from(next);
            if vat >= Decimal::ZERO && vat <= vat_left {
                asked.push([total_left, in_lines, stays, vat_left, vat]);
            }
        }
    }
    let text = |place: usize| {
        let texts = asked.iter().map(|it| it[place].to_string());
        texts.collect::<Vec<_>>()
    };
    let mut query = sqlx::query_scalar::<_, String>(
        "select total_after(a, b, c, d, e)::text
         from unnest($1::numeric[], $2::numeric[], $3::numeric[], $4::numeric[], $5::numeric[])
             with ordinality as a(a, b, c, d, e, place)
         order by a.place",
    );
    for place in 0..5 {
        query = query.bind(text(place));
    }
    let found = query.fetch_all(&mut it.app).await.unwrap();
    assert_eq!(found.len(), asked.len());
    let mut shared = 0;
    for ([total, lines, stays, vat_left, vat], found) in asked.into_iter().zip(found) {
        let kept = total_after(total, lines, stays, vat_left, vat);
        assert_eq!(
            kept,
            Ok(dec(&found)),
            "{total} {lines} {stays} {vat_left} {vat}"
        );
        shared += u32::from((total - lines - vat_left).abs() > Decimal::new(5, 3));
    }
    assert!(shared > 15_000, "{shared}");
}
