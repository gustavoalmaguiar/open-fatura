// SPDX-License-Identifier: AGPL-3.0-or-later
//! Notes as someone chooses them, and what is left to correct in an invoice.
#![allow(clippy::unwrap_used)]

mod common;

use common::{Setup, setup};
use open_fatura_servidor::{
    Correctable, Document, DraftCheck, DraftError, IssueError, NoteChange, NoteContent,
    NoteCorrection, NoteLine, NoteVatLine, SaveNote, SavedDraft,
};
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

    /// Saves it, sees that it reads as it was written, and issues it. Gives how much it leaves behind.
    async fn correct(
        &self,
        series: Uuid,
        correction: NoteCorrection,
    ) -> (Document, Option<String>) {
        let draft = Uuid::now_v7();
        self.save(series, draft, correction.clone()).await.unwrap();
        let checked = self.check(draft).await;
        assert_eq!(checked.problems, [], "{correction:?}");
        assert_eq!(checked.draft.correction, Some(correction));
        let mut warnings = checked.warnings.into_iter();
        let cents = warnings
            .find(|it| ["leaves_cents", "cents_for_another_note"].contains(&it.code.code()));
        let document = self.it.try_issue(draft).await.unwrap();
        assert_eq!(checked.lines, document.line_amounts().unwrap());
        let adds_up = checked.totals.unwrap().lines_add_up;
        assert_eq!(adds_up, document.lines_add_up().unwrap());
        (document, cents.map(|it| it.value.unwrap()))
    }

    async fn everything(&self) -> (Document, Option<String>) {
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
    let (document, cents) = it.everything().await;
    assert_eq!((document.lines.len(), cents), (3, None));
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
    // The rounding of the four notes before it doesn't let this one take the last cent, and it says so.
    assert_eq!(it.everything().await.1.as_deref(), Some("0.01"));
    let left = it.left().await;
    assert!(!left.is_credited());
    let stays = left.left.iter().map(|tax| (&*tax.base, &*tax.vat));
    assert_eq!(stays.collect::<Vec<_>>(), [("0.01", "0.00")]);
    // No other note takes it: there is no price left to lower by that much.
    let result = it.save(it.credit, Uuid::now_v7(), ALL).await;
    assert_eq!(refused(result), [("changes_nothing", "lines")]);
}

/// docs/duvidas-at.md, 7.1.
#[tokio::test]
async fn whoever_takes_everything_knows_which_cents_stay() {
    let it = notes(&[("3", "0.333", "0", "NOR", "23")]).await;
    let mut before = Vec::new();
    for _ in 0..2 {
        before.push(it.correct(it.credit, returned(1, "1")).await.0);
    }
    let (last, cents) = it.everything().await;
    assert_eq!(cents.as_deref(), Some("0.01"));
    before.push(last);
    let left = it.left().await;
    assert_eq!(left.left.len(), 1);
    assert_eq!((&*left.left[0].base, &*left.left[0].vat), ("0.01", "0.00"));
    // One note for everything, without the others, leaves nothing.
    for note in before.iter().rev() {
        let cancelled = it.it.company.cancel(&it.it.issuer, note.id, "Engano");
        cancelled.await.unwrap();
    }
    assert_eq!(it.everything().await.1, None);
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

/// The same as the database, or a note that it takes would never be written.
#[tokio::test]
async fn each_line_of_a_note_says_its_amount() {
    let it = notes(&[
        ("3", "0.335", "0", "NOR", "23"),
        ("1", "10", "50", "NOR", "23"),
    ])
    .await;
    let (note, _) = it.correct(it.credit, returned(1, "1")).await;
    let amounts = note.line_amounts().unwrap();
    assert_eq!(amounts.len(), 1);
    assert_eq!(amounts[0].net.as_deref(), Some("0.34"));
    assert_eq!(amounts[0].corrected_vat, None);
    let (note, _) = it.correct(it.credit, less(2, "1", "2")).await;
    assert_eq!(note.line_amounts().unwrap()[0].net.as_deref(), Some("2.00"));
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
    let (note, _) = it.correct(it.credit, correction).await;
    let amounts = note.line_amounts().unwrap();
    assert!(amounts.iter().all(|it| it.net.is_none()));
    let mut corrected: Vec<_> = amounts
        .iter()
        .map(|it| it.corrected_vat.as_deref().unwrap())
        .collect();
    corrected.sort_unstable();
    // From 0.05 to 0.01.
    assert_eq!(corrected[..6], ["0.00"; 6]);
    assert_eq!(corrected[6..], ["0.01"; 4]);
    assert_eq!((note.net.as_str(), note.vat.as_str()), ("0.00", "0.04"));
    assert!(note.lines_add_up().unwrap());
}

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
#[tokio::test]
async fn a_long_line_can_be_credited_in_full() {
    let it = notes(&[("12395", "0.271", "0", "NOR", "23")]).await;
    it.correct(it.credit, less(1, "12", "0.095")).await;
    it.everything().await;
}

/// A note is cancelled, and never corrected.
#[tokio::test]
async fn a_note_over_a_note_is_never_saved() {
    let it = notes(&[("4", "10", "0", "NOR", "23")]).await;
    let (note, _) = it.correct(it.credit, returned(1, "1")).await;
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
    let (first, _) = it.correct(it.credit, returned(1, "1")).await;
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
