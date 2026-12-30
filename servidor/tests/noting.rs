// SPDX-License-Identifier: AGPL-3.0-or-later
//! Notes as someone chooses them, and what is left to correct in an invoice.
#![allow(clippy::unwrap_used)]

mod common;

use common::{OWNER, Setup, setup};
use open_fatura_servidor::{
    Correctable, Document, DraftCheck, DraftError, IssueError, NoteChange, NoteContent,
    NoteCorrection, NoteLine, NoteVatLine, SaveNote, SavedDraft,
};
use sqlx::{AssertSqlSafe, Executor};
use std::time::{Duration, Instant};
use uuid::Uuid;

struct Notes {
    it: Setup,
    credit: Uuid,
    debit: Uuid,
    invoice: Uuid,
}

/// An invoice with these quantities, prices, discounts and rates.
async fn notes(lines: &[(&str, &str, &str, &str, &str)]) -> Notes {
    let mut it = setup().await;
    let credit = it.company.add_series(&mut it.app, "NC", "N").await;
    let debit = it.company.add_series(&mut it.app, "ND", "D").await;
    let draft = it.company.draft(&mut it.app).await;
    let (id, product) = (it.company.id, it.company.product);
    let mut sql = format!("delete from draft_lines where draft_id = '{draft}';");
    for (number, (quantity, price, discount, category, percent)) in (1..).zip(lines) {
        sql += &format!(
            "insert into draft_lines (company_id, draft_id, line_number, product_id, quantity,
                     unit_price, discount_percent, vat_category, vat_percent)
                 values ('{id}', '{draft}', {number}, '{product}', {quantity}, {price}, {discount},
                     '{category}', {percent});"
        );
    }
    it.company.run(&mut it.app, &sql).await.unwrap();
    let invoice = it.try_issue(draft).await.unwrap().id;
    Notes {
        it,
        credit,
        debit,
        invoice,
    }
}

fn refused(result: Result<SavedDraft, DraftError>) -> Vec<(&'static str, &'static str)> {
    let Err(DraftError::Invalid(problems)) = result else {
        panic!("{result:?}");
    };
    let told = problems
        .into_iter()
        .map(|it| (it.code.code(), it.field.unwrap()));
    told.collect()
}

impl Notes {
    async fn left(&self) -> Correctable {
        let company = &self.it.company;
        let found = self
            .it
            .issuer
            .correctable(company.id, &company.ana, self.invoice);
        found.await.unwrap()
    }

    async fn save(
        &self,
        series: Uuid,
        draft: Uuid,
        correction: NoteCorrection,
    ) -> Result<SavedDraft, DraftError> {
        let content = NoteContent {
            series_id: series,
            date: None,
            invoice_id: self.invoice,
            reason: Some("Engano".into()),
            correction,
        };
        let request = SaveNote {
            company: self.it.company.id,
            session: &self.it.company.ana,
            draft,
            revision: None,
            content: &content,
        };
        self.it.issuer.save_note(request).await
    }

    async fn check(&self, draft: Uuid) -> DraftCheck {
        let company = &self.it.company;
        let checked = self.it.issuer.check_draft(company.id, &company.ana, draft);
        checked.await.unwrap()
    }

    /// Saves it, sees that it reads as it was written, and issues it.
    async fn correct(&self, series: Uuid, correction: NoteCorrection) -> Document {
        let draft = Uuid::now_v7();
        self.save(series, draft, correction.clone()).await.unwrap();
        let checked = self.check(draft).await;
        assert_eq!(checked.problems, [], "{correction:?}");
        assert_eq!(checked.draft.correction, Some(correction));
        let document = self.it.try_issue(draft).await.unwrap();
        assert_eq!(checked.lines, document.line_amounts());
        let totals = checked.totals.unwrap();
        assert_eq!(totals.lines_add_up, document.lines_add_up());
        assert_eq!(totals.settled, document.settled());
        let after = self.it.invoice_as_read(self.invoice).await;
        assert_eq!(checked.invoice_after, Some(after));
        document
    }

    async fn everything(&self) -> Document {
        self.correct(self.credit, ALL).await
    }

    async fn is_over(&self) {
        let left = self.left().await;
        assert!(left.is_credited());
        assert_eq!(left.left, []);
    }
}

const ALL: NoteCorrection = NoteCorrection::Everything {
    units_returned: Some(true),
};

fn change(line_number: u16, units: &str, change: NoteChange) -> NoteCorrection {
    NoteCorrection::Lines(vec![NoteLine {
        line_number,
        change,
        units: Some(units.into()),
        description: None,
        tax_point_date: None,
    }])
}

fn returned(line_number: u16, units: &str) -> NoteCorrection {
    change(
        line_number,
        units,
        NoteChange::Returned { unit_value: None },
    )
}

fn less(line_number: u16, units: &str, by: &str) -> NoteCorrection {
    let by = Some(by.into());
    change(line_number, units, NoteChange::Less { by })
}

/// The units, the value and the price that are left in each line.
fn lines(left: &Correctable) -> Vec<[Option<String>; 3]> {
    let lines = left.lines.iter();
    lines
        .map(|it| [it.units_left(), it.value_left(), it.unit_price_now()])
        .collect()
}

fn is(units: &str, value: &str, price: Option<&str>) -> [Option<String>; 3] {
    [
        Some(units.into()),
        Some(value.into()),
        price.map(Into::into),
    ]
}

/// Several rates, a discount and prices with three decimal places. Whatever came before, it's issued.
#[tokio::test]
async fn a_note_for_everything_is_always_issued() {
    let sold = [
        ("3", "0.333", "0", "NOR", "23"),
        ("7", "1.005", "10", "RED", "6"),
        ("2.5", "19.905", "33.33", "NOR", "23"),
    ];
    let it = notes(&sold).await;
    assert_eq!(it.everything().await.lines.len(), 3);
    it.is_over().await;

    let it = notes(&sold).await;
    it.correct(it.credit, returned(1, "1")).await;
    it.correct(it.credit, less(2, "4", "0.25")).await;
    it.correct(it.credit, less(3, "2.5", "1")).await;
    let vat = NoteVatLine {
        line_number: 3,
        vat_category: Some("INT".into()),
        vat_percent: Some("13".into()),
        exemption_code: None,
        description: None,
        tax_point_date: None,
    };
    let vat = NoteCorrection::Vat {
        lines: vec![vat],
        price_without_vat: false,
    };
    it.correct(it.credit, vat).await;
    assert_eq!(it.left().await.lines[2].vat_percent, "13");
    // It takes the cents that the four notes before it rounded away.
    it.everything().await;
    it.is_over().await;
}

/// docs/duvidas-at.md, 7.1.
#[tokio::test]
async fn a_note_for_everything_takes_the_cents_of_the_others() {
    let it = notes(&[("3", "10.01", "0", "NOR", "23")]).await;
    for _ in 0..2 {
        it.correct(it.credit, returned(1, "1")).await;
    }
    let last = it.everything().await;
    assert_eq!([&last.net, &last.vat], ["10.01", "2.3023"]);
    it.is_over().await;
}

/// A note never corrects another one, so whoever takes everything still has these to settle
/// (docs/duvidas-at.md, 7.3).
#[tokio::test]
async fn whoever_takes_everything_knows_which_debit_notes_stay() {
    let it = notes(&[("4", "10", "0", "RED", "6")]).await;
    let more = |by: &str| {
        let by = Some(by.into());
        change(1, "4", NoteChange::More { by })
    };
    let vat = NoteVatLine {
        line_number: 1,
        vat_category: Some("NOR".into()),
        vat_percent: Some("23".into()),
        exemption_code: None,
        description: None,
        tax_point_date: None,
    };
    let vat = NoteCorrection::Vat {
        lines: vec![vat],
        price_without_vat: false,
    };
    // This one changes what is left, and the note takes it.
    it.correct(it.debit, vat).await;
    let warned = async || {
        let draft = Uuid::now_v7();
        it.save(it.credit, draft, ALL).await.unwrap();
        let warnings = it.check(draft).await.warnings.into_iter();
        let told = warnings.map(|it| (it.code.code(), it.value.unwrap()));
        told.collect::<Vec<_>>()
    };
    assert_eq!(warned().await, []);
    it.correct(it.debit, more("1")).await;
    it.correct(it.debit, more("0.5")).await;
    let expected = ("debit_notes_stay", "ND D/2, ND D/3".to_string());
    assert_eq!(warned().await, [expected]);
}

/// Each correction of VAT rounds its own total, and the next note has it all in its base (docs/duvidas-at.md, 7.1).
/// Whoever writes it is told from two cents, and nothing stops them.
#[tokio::test]
async fn whoever_writes_a_note_knows_that_its_base_is_some_cents_away() {
    for (lines, expected) in [(4, None), (5, Some("0.02")), (12, Some("0.05"))] {
        let it = notes(&vec![("1", "2.35", "0", "NOR", "23"); lines]).await;
        for line_number in (1..).take(lines) {
            let line = NoteVatLine {
                line_number,
                vat_category: Some("INT".into()),
                vat_percent: Some("13".into()),
                exemption_code: None,
                description: None,
                tax_point_date: None,
            };
            let correction = NoteCorrection::Vat {
                lines: vec![line],
                price_without_vat: false,
            };
            it.correct(it.credit, correction).await;
        }
        let warned = async |correction| {
            let draft = Uuid::now_v7();
            it.save(it.credit, draft, correction).await.unwrap();
            let checked = it.check(draft).await;
            assert_eq!(checked.problems, []);
            assert_eq!(checked.to_confirm, []);
            let told = checked.warnings.into_iter();
            told.map(|it| (it.code.code(), it.value))
                .collect::<Vec<_>>()
        };
        let told = expected.map(|it| ("base_moves", Some(it.to_string())));
        assert_eq!(warned(ALL).await, Vec::from_iter(told), "{lines}");
        assert_eq!(warned(returned(1, "1")).await, [], "{lines}");
        it.everything().await;
        it.is_over().await;
    }
}

/// The rest of 60 units of 0.4 cents, in a note without a base. One cent is left of the total, for 2.852 of VAT
/// (docs/duvidas-at.md, 7.1).
#[tokio::test]
async fn whoever_writes_a_note_knows_that_some_vat_does_not_fit() {
    let it = notes(&[("60", "0.004", "0", "NOR", "23")]).await;
    let mut issued = Vec::new();
    for _ in 0..59 {
        issued.push(it.correct(it.credit, returned(1, "1")).await);
    }
    issued.push(it.everything().await);
    for note in common::worth_nothing_and_one_more(&issued) {
        let cancelled = it.it.company.cancel(&it.it.issuer, note, "Engano");
        cancelled.await.unwrap();
    }
    let draft = Uuid::now_v7();
    it.save(it.credit, draft, ALL).await.unwrap();
    let checked = it.check(draft).await;
    assert_eq!(checked.problems, []);
    let told = checked.warnings.into_iter();
    let told: Vec<_> = told.map(|it| (it.code.code(), it.value.unwrap())).collect();
    let expected = [("base_moves", "0.12"), ("vat_does_not_fit", "0.01")];
    assert_eq!(told, expected.map(|it| (it.0, it.1.to_string())));
    let last = it.everything().await;
    let amounts = [&*last.net, &*last.vat, &*last.gross];
    assert_eq!(amounts, ["0.00", "0.0149999999", "0.01"]);
    it.is_over().await;
}

#[tokio::test]
async fn each_line_of_a_note_says_its_amount() {
    let it = notes(&[
        ("3", "0.335", "0", "NOR", "23"),
        ("1", "10", "50", "NOR", "23"),
    ])
    .await;
    let note = it.correct(it.credit, returned(1, "1")).await;
    let amounts = note.line_amounts();
    assert_eq!(amounts.len(), 1);
    assert_eq!(amounts[0].net.as_deref(), Some("0.34"));
    assert_eq!(amounts[0].corrected_vat, None);
    let note = it.correct(it.credit, less(2, "1", "2")).await;
    assert_eq!(note.line_amounts()[0].net.as_deref(), Some("2.00"));
}

/// The price doesn't change, so there is no other amount. In a cheap line it can be zero (docs/duvidas-at.md,
/// 7.17), which isn't the same as a line with something wrong.
#[tokio::test]
async fn each_line_of_a_note_of_vat_says_what_it_corrects() {
    let it = notes(&[("1", "0.02", "0", "NOR", "23"); 10]).await;
    let lines = (1..=10).map(|line_number| NoteVatLine {
        line_number,
        vat_category: Some("RED".into()),
        vat_percent: Some("6".into()),
        exemption_code: None,
        description: None,
        tax_point_date: None,
    });
    let correction = NoteCorrection::Vat {
        lines: lines.collect(),
        price_without_vat: false,
    };
    let note = it.correct(it.credit, correction).await;
    let amounts = note.line_amounts();
    assert!(amounts.iter().all(|it| it.net.is_none()));
    let shown: Vec<_> = amounts
        .iter()
        .map(|it| it.corrected_vat.as_deref().unwrap())
        .collect();
    // From 0.0046 to 0.0012 in each one, and from 0.046 to 0.012 in all.
    assert_eq!(shown, ["0.00"; 10]);
    let line = &note.lines[0];
    let each = [&line.charged_vat, &line.due_vat].map(|it| it.as_deref().unwrap());
    assert_eq!(each, ["0.0046", "0.0012"]);
    let totals = [&*note.net, &*note.vat, &*note.gross];
    assert_eq!(totals, ["0.00", "0.034", "0.03"]);
    // Ten lines that show nothing, and three cents in all.
    assert!(!note.lines_add_up());
}

/// The same as the database, or a note that it takes would never be written.
#[tokio::test]
async fn an_invoice_worth_less_than_a_cent_can_be_credited() {
    for sold in [
        ("1", "0.004", "0", "NOR", "23"),
        ("2", "10", "100", "NOR", "23"),
    ] {
        let it = notes(&[sold]).await;
        assert!(!it.left().await.is_credited());
        it.everything().await;
        it.is_over().await;
        let result = it.save(it.credit, Uuid::now_v7(), ALL).await;
        assert_eq!(
            refused(result),
            [("already_credited", "corrects.invoice_id")]
        );
    }
}

/// A price that never ends, over many units (the last one alone would cost more than in the invoice).
/// The database multiplies without losing a digit, not even the zeros of a discount of 0.00, and the engine only has
/// room for 28.
#[tokio::test]
async fn whatever_is_issued_can_be_credited() {
    for (line, returned, less) in [
        // The three amounts have as many digits as they can together.
        (("2.3333333333333335", "8.130081301"), "1", "0.1"),
        (
            ("12.333333333333333", "6.123456789"),
            "0.333333333",
            "1.1234567891",
        ),
        (("0.3333333333333333333333333", "1"), "0.1", "0.123456789"),
        (("1", "0.3333333333333333333333333"), "0.5", "0.1"),
        // The largest total that the QR code takes.
        (("1", "8130081300812.99"), "0.123456789", "0.0999999999"),
        (("8130081300812.99", "1"), "0.12", "0.0999999999"),
    ] {
        let (quantity, price) = line;
        let it = notes(&[(quantity, price, "0.00", "NOR", "23.00")]).await;
        it.correct(
            it.credit,
            change(1, returned, NoteChange::Returned { unit_value: None }),
        )
        .await;
        let by = Some(less.into());
        it.correct(it.credit, change(1, "0.2", NoteChange::Less { by }))
            .await;
        it.everything().await;
        it.is_over().await;
    }
}

/// After these units, the value of the ones that are left has more digits than the engine takes. The invoice looked
/// credited, with most of it still to credit.
#[tokio::test]
async fn an_invoice_with_value_left_is_never_over() {
    let it = notes(&[("6.1", "67917.951", "33.3333", "INT", "13")]).await;
    for (units, value) in [
        // The first ones for what they cost.
        ("2.033333333", None),
        ("2.0333333333333333", Some("15092.886")),
    ] {
        let unit_value = value.map(str::to_string);
        let returned = NoteChange::Returned { unit_value };
        it.correct(it.credit, change(1, units, returned)).await;
    }
    let left = it.left().await;
    assert_eq!(left.left[0].base, "153444.3354816487");
    assert!(!left.is_credited());
    it.everything().await;
    it.is_over().await;
}

#[tokio::test]
async fn a_long_line_can_be_credited_in_full() {
    let it = notes(&[("12395", "0.271", "0", "NOR", "23")]).await;
    it.correct(it.credit, less(1, "12", "0.095")).await;
    it.everything().await;
}

/// Makes the first one that calls this function stop right after it, until whoever has the second lock lets go. The first
/// lock says that someone already did, and stays with their connection. Whoever only reads can't write that anywhere.
fn holds_the_first(function: &str, (parameter, returns): (&str, &str)) -> String {
    format!(
        "alter function {function}({parameter}) rename to {function}_now;
         create function {function}(p_what {parameter}) returns {returns} language plpgsql volatile as $$
         declare
             answer text := {function}_now(p_what)::text;
         begin
             if not exists (select from pg_locks where locktype = 'advisory' and objid = 1) then
                 perform pg_advisory_lock(1);
                 perform pg_advisory_xact_lock(2);
             end if;
             return{};
         end $$",
        if returns == "void" { "" } else { " answer::jsonb" }
    )
}

/// Someone else issues another note of the same invoice in the middle of the check. All that it says is from one moment, or
/// it would refuse what was right, or take from the invoice twice what the other one took.
#[tokio::test(flavor = "multi_thread")]
async fn a_check_while_another_note_goes_out_is_from_before_it() {
    // After the first thing that it reads of the draft, and after the last thing that it checks. In the second one, only
    // what the invoice would have is still missing.
    for (function, types) in [
        ("shown_draft_json", ("uuid", "jsonb")),
        ("check_correction", ("jsonb", "void")),
    ] {
        let mut it = notes(&[("4", "10", "0", "NOR", "23")]).await;
        // In another series, so nobody waits for it.
        let other = it.it.company.add_series(&mut it.it.app, "NC", "O").await;
        let (one, all) = (Uuid::now_v7(), Uuid::now_v7());
        it.save(other, one, returned(1, "1")).await.unwrap();
        it.save(it.credit, all, ALL).await.unwrap();
        let mut owner = it.it.server.connect(OWNER).await;
        let change = holds_the_first(function, types);
        owner.execute(AssertSqlSafe(change)).await.unwrap();
        owner.execute("select pg_advisory_lock(2)").await.unwrap();

        let checking = tokio::spawn({
            let (issuer, company) = (it.it.issuer.clone(), it.it.company.clone());
            async move { issuer.check_draft(company.id, &company.ana, all).await }
        });
        let waits = "select count(*) from pg_locks
            where locktype = 'advisory' and objid = 2 and not granted";
        let start = Instant::now();
        while it.it.company.get::<i64>(&mut it.it.app, waits).await == 0 {
            assert!(!checking.is_finished(), "{function}: it never stopped");
            assert!(start.elapsed().as_secs() < 8, "{function}: it never came");
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        it.it.try_issue(one).await.unwrap();
        owner.execute("select pg_advisory_unlock(2)").await.unwrap();

        let checked = checking.await.unwrap().unwrap();
        assert_eq!(checked.problems, [], "{function}");
        assert_eq!(checked.totals.unwrap().gross, "49.20", "{function}");
        let after = checked.invoice_after.unwrap();
        let amounts = (&*after.total, &*after.outstanding, &*after.to_return);
        assert_eq!(amounts, ("0.00", "0.00", "0.00"), "{function}");
        // Whoever asks now hears of the other one.
        let now = it.check(all).await;
        assert_eq!(now.problems[0].code.code(), "too_much_quantity");
        assert!(!it.it.is_stopped().await);
    }
}

/// A note is cancelled, and never corrected.
#[tokio::test]
async fn a_note_over_a_note_is_never_saved() {
    let it = notes(&[("4", "10", "0", "NOR", "23")]).await;
    let note = it.correct(it.credit, returned(1, "1")).await;
    let it = Notes {
        invoice: note.id,
        ..it
    };
    for correction in [ALL, returned(1, "1")] {
        let draft = Uuid::now_v7();
        let result = it.save(it.credit, draft, correction).await;
        assert_eq!(refused(result), [("not_an_invoice", "corrects.invoice_id")]);
        let open = it
            .it
            .issuer
            .open_draft(it.it.company.id, &it.it.company.ana, draft);
        assert!(matches!(
            open.await,
            Err(DraftError::Other(IssueError::NotFound))
        ));
    }
}

/// What the screen shows before someone chooses.
#[tokio::test]
async fn says_what_is_left_of_an_invoice() {
    let it = notes(&[("4", "10", "10", "NOR", "23"), ("1", "5", "0", "RED", "6")]).await;
    let second = is("1", "5", Some("5"));
    assert_eq!(
        lines(&it.left().await),
        [is("4", "36", Some("9")), second.clone()]
    );
    let first = it.correct(it.credit, returned(1, "1")).await;
    assert_eq!(
        lines(&it.left().await),
        [is("3", "27", Some("9")), second.clone()]
    );
    it.correct(it.credit, less(1, "3", "2")).await;
    assert_eq!(
        lines(&it.left().await),
        [is("3", "21", Some("7")), second.clone()]
    );
    let more = NoteChange::More {
        by: Some("1.5".into()),
    };
    it.correct(it.debit, change(1, "3", more)).await;
    // What a debit note added can't be credited, but it's in the price.
    let left = it.left().await;
    assert_eq!(lines(&left), [is("3", "21", Some("8.5")), second.clone()]);
    let numbers = left.notes.iter().map(|it| &*it.document_number);
    assert_eq!(numbers.collect::<Vec<_>>(), ["NC N/1", "NC N/2", "ND D/1"]);
    // One that was cancelled doesn't count.
    let company = &it.it.company;
    company
        .cancel(&it.it.issuer, first.id, "Engano")
        .await
        .unwrap();
    assert_eq!(
        lines(&it.left().await),
        [is("4", "30", Some("8.625")), second]
    );

    let credited = it.it.issuer.correctable(company.id, &company.ana, first.id);
    assert!(matches!(credited.await, Err(IssueError::NotFound)));
}

/// They can have the same second, and whoever started to write first can be the last to issue.
#[tokio::test]
async fn notes_count_in_the_order_of_their_numbers() {
    // More than one time, because a second can end between the two.
    for _ in 0..3 {
        let it = notes(&[("4", "10", "0", "NOR", "23")]).await;
        let (last, first) = (Uuid::now_v7(), Uuid::now_v7());
        let cheaper = less(1, "4", "1");
        let back = change(
            1,
            "1",
            NoteChange::Returned {
                unit_value: Some("9".into()),
            },
        );
        it.save(it.credit, last, back).await.unwrap();
        it.save(it.credit, first, cheaper).await.unwrap();
        it.it.try_issue(first).await.unwrap();
        it.it.try_issue(last).await.unwrap();
        assert_eq!(lines(&it.left().await), [is("3", "27", Some("9"))]);
    }
}

/// What is left comes from the invoice and its notes, so nobody decides over one that was changed. Something
/// that isn't a number any more says the same as another number.
#[tokio::test]
async fn a_changed_invoice_shows_nothing_that_is_left() {
    let changes = [
        "net = net + 1, gross = gross + 1",
        "taxes = jsonb_set(taxes, '{0,base}', '\"x\"')",
    ];
    for change in changes {
        for saves in [false, true] {
            let it = notes(&[("4", "10", "0", "NOR", "23")]).await;
            it.correct(it.credit, returned(1, "1")).await;
            let change = format!("update documents set {change} where document_number = 'NC N/1'");
            it.it.tamper(&change).await;
            let company = &it.it.company;
            let error = if saves {
                let result = it.save(it.credit, Uuid::now_v7(), ALL).await;
                match result {
                    Err(DraftError::Other(error)) => error,
                    other => panic!("{other:?}"),
                }
            } else {
                let found = it
                    .it
                    .issuer
                    .correctable(company.id, &company.ana, it.invoice);
                found.await.unwrap_err()
            };
            assert!(matches!(error, IssueError::Stopped), "{error:?}");
            assert!(it.it.is_stopped().await);
        }
    }
}
