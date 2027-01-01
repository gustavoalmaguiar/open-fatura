// SPDX-License-Identifier: AGPL-3.0-or-later
//! Credit and debit notes. The law is Despacho n.º 8632/2014, unless it says otherwise.
#![allow(clippy::unwrap_used)]

mod common;

use common::{
    ADMIN, APP, Company, OWNER, Setup, Signing, assert_intact, cancellation_hash, message,
    producer, setup,
};
use open_fatura_motor::saft::SaftError;
use open_fatura_motor::{Decimal, parse_decimal};
use open_fatura_servidor::{
    CancelRequest, Cancellation, CorrectionError, Document, DocumentWarning as Warning, IssueError,
    Issuer, Keys, NoteContent, NoteCorrection, SaveNote,
};
use sqlx::Executor;
use std::sync::Arc;
use std::time::Duration;
use tokio::task::JoinSet;
use tokio::time::sleep;
use uuid::Uuid;

/// Line 1 of the invoice has 1.50 at 10.01, and line 2 has 2 at 50 with a discount of 10%.
const EVERYTHING: [(u16, &str, &str); 2] = [(1, "1.50", "10.01"), (2, "2", "45")];

struct Notes {
    it: Setup,
    credit: Uuid,
    debit: Uuid,
    invoice: Document,
}

/// A company with an invoice, a series of credit notes and another one of debit notes.
async fn notes() -> Notes {
    let mut it = setup().await;
    let credit = it.company.add_series(&mut it.app, "NC", "N").await;
    let debit = it.company.add_series(&mut it.app, "ND", "D").await;
    let invoice = it.issue().await;
    Notes {
        it,
        credit,
        debit,
        invoice,
    }
}

impl Notes {
    async fn credit(&mut self, lines: &[(u16, &str, &str)]) -> Result<Document, IssueError> {
        self.issue(self.credit, lines).await
    }

    async fn debit(&mut self, lines: &[(u16, &str, &str)]) -> Result<Document, IssueError> {
        self.issue(self.debit, lines).await
    }

    /// A credit note that lowers the price of units that the customer keeps.
    async fn discount(&mut self, lines: &[(u16, &str, &str)]) -> Result<Document, IssueError> {
        let draft = self.draft(self.credit, lines).await;
        self.run(&format!(
            "update draft_lines set units_returned = false where draft_id = '{draft}'"
        ))
        .await;
        self.it.try_issue(draft).await
    }

    async fn issue(
        &mut self,
        series: Uuid,
        lines: &[(u16, &str, &str)],
    ) -> Result<Document, IssueError> {
        let draft = self.draft(series, lines).await;
        self.it.try_issue(draft).await
    }

    async fn draft(&mut self, series: Uuid, lines: &[(u16, &str, &str)]) -> Uuid {
        let it = &mut self.it;
        it.company
            .note(&mut it.app, series, self.invoice.id, lines)
            .await
    }

    /// A note that corrects only the VAT. Each line has the line of the invoice, and the category,
    /// the rate and the reason it should have had.
    async fn vat_draft(&mut self, series: Uuid, lines: &[(u16, &str, &str, &str)]) -> Uuid {
        let (id, draft) = (self.it.company.id, Uuid::now_v7());
        let mut sql = format!(
            "insert into drafts (company_id, id, series_id, corrects_document_id, correction_reason)
                 values ('{id}', '{draft}', '{series}', '{}', 'Taxa errada');",
            self.invoice.id
        );
        for (number, (line, category, percent, reason)) in (1..).zip(lines) {
            sql += &format!(
                "insert into draft_lines (company_id, draft_id, line_number, corrects_line,
                         corrects_vat, vat_category, vat_percent, exemption_code)
                     values ('{id}', '{draft}', {number}, {line}, true, '{category}', {percent},
                         nullif('{reason}', ''));"
            );
        }
        self.run(&sql).await;
        draft
    }

    async fn correct_vat(
        &mut self,
        series: Uuid,
        lines: &[(u16, &str, &str, &str)],
    ) -> Result<Document, IssueError> {
        let draft = self.vat_draft(series, lines).await;
        self.issue_at_any_rate(draft).await
    }

    /// Some of these have a rate that isn't the one of the law, to see what the rounding does.
    async fn issue_at_any_rate(&self, draft: Uuid) -> Result<Document, IssueError> {
        let confirmed = [Warning::UnusualVatRate];
        self.it.try_issue_confirming(draft, &confirmed).await
    }

    /// An invoice with these quantities, prices and rates. The first line is always there.
    async fn invoice_of(&mut self, lines: &[(&str, &str, &str, &str)]) {
        let draft = self.it.company.draft(&mut self.it.app).await;
        self.run(&format!(
            "delete from draft_lines where draft_id = '{draft}'"
        ))
        .await;
        for (number, (quantity, price, category, percent)) in (1..).zip(lines) {
            let reason = if *percent == "0" { "'M07'" } else { "null" };
            self.run(&format!(
                "insert into draft_lines (company_id, draft_id, line_number, product_id, quantity,
                         unit_price, vat_category, vat_percent, exemption_code)
                     values ('{}', '{draft}', {number}, '{}', {quantity}, {price}, '{category}',
                         {percent}, {reason})",
                self.it.company.id, self.it.company.product
            ))
            .await;
        }
        self.invoice = self.issue_at_any_rate(draft).await.unwrap();
    }

    /// What is left of the invoice at each rate: the percentage, the base and the VAT.
    async fn left(&mut self) -> Vec<String> {
        let sql = format!(
            "select array(
                 select vat_percent || ': ' || base || ' + ' || vat
                 from remaining_taxes('{0}', null)
                 where (base, vat) <> (0, 0) and not is_credited_in_full('{0}', null)
                 order by vat_percent
             )",
            self.invoice.id
        );
        self.it.company.get(&mut self.it.app, &sql).await
    }

    /// A credit note for everything that is left, if there is something.
    async fn credit_the_rest(&mut self) -> Option<Document> {
        let company = &self.it.company;
        let correctable = self
            .it
            .issuer
            .correctable(company.id, &company.ana, self.invoice.id);
        if correctable.await.unwrap().is_credited() {
            return None;
        }
        let note = NoteContent {
            series_id: self.credit,
            date: None,
            invoice_id: self.invoice.id,
            reason: Some("Engano".into()),
            correction: NoteCorrection::Everything {
                units_returned: Some(true),
            },
        };
        let draft = Uuid::now_v7();
        let save = SaveNote {
            company: company.id,
            session: &company.ana,
            draft,
            revision: None,
            content: &note,
        };
        self.it.issuer.save_note(save).await.unwrap();
        Some(self.it.try_issue(draft).await.unwrap())
    }

    async fn run(&mut self, sql: &str) {
        self.it.company.run(&mut self.it.app, sql).await.unwrap();
    }

    async fn verify(&self) -> Vec<String> {
        self.it.checker.verify(self.it.company.id).await.unwrap()
    }

    async fn cancel(&self, document: Uuid) -> Result<(), IssueError> {
        let result = self.it.company.cancel(&self.it.issuer, document, "Engano");
        result.await.map(drop)
    }

    /// As if the clock had been an hour ahead, and then it was corrected.
    async fn cancel_an_hour_ahead(&mut self, document: Uuid) {
        let (company, issuer) = (&self.it.company, &self.it.issuer);
        let cancellation = company.cancel(issuer, document, "Engano").await.unwrap();
        let mut ahead = Cancellation {
            saved_at: cancellation.saved_at + 3600,
            ..cancellation
        };
        ahead.content_hash = cancellation_hash(&ahead);
        let hash = &ahead.content_hash;
        for table in [
            format!(
                "cancellations set saved_at = to_timestamp({}), content_hash = '\\x{hash}'
                    where document_id = '{document}'",
                ahead.saved_at
            ),
            format!(
                "audit_log set details = details || '{{\"content_hash\": \"{hash}\"}}'
                    where document_id = '{document}' and action = 'cancelled a document'"
            ),
        ] {
            self.it.tamper(&format!("update {table}")).await;
        }
    }
}

/// Whether a note was refused for this reason.
fn refused(result: &Result<Document, IssueError>, reason: CorrectionError) -> bool {
    matches!(result, Err(IssueError::CannotCorrect(why)) if *why == reason)
}

fn invalid(result: &Result<Document, IssueError>, field: &str) -> bool {
    matches!(result, Err(IssueError::Invalid(SaftError::InvalidField(it))) if *it == field)
}

/// Portaria n.º 302/2016, annex I, 4.1.4.19.10.
#[tokio::test]
async fn credits_an_invoice() {
    let mut it = notes().await;
    let note = it.credit(&EVERYTHING).await.unwrap();
    assert_eq!(note.document_number, "NC N/1");
    assert_eq!(note.atcud, "NCN000000-1");
    // Positive amounts (2.2.6), and the same as the ones of the invoice.
    let totals = [&note.net, &note.vat, &note.gross];
    assert_eq!(totals, ["105.015", "24.15345", "129.17"]);
    assert!(note.taxes == it.invoice.taxes);
    for (line, original) in note.lines.iter().zip(&it.invoice.lines) {
        assert_eq!(line.corrects_document_id, Some(it.invoice.id));
        assert_eq!(line.corrects_document_number.as_deref(), Some("FT A/1"));
        assert_eq!(line.corrects_line, Some(original.line_number));
        assert_eq!(line.correction_reason.as_deref(), Some("Devolução"));
        assert_eq!(line.units_returned, Some(true));
        assert_eq!(line.description, original.description);
        assert_eq!(line.unit, original.unit);
        assert_eq!(line.product_id, original.product_id);
    }
    assert!(note.customer_id == it.invoice.customer_id);
    // As it comes from the database.
    assert!(it.it.try_issue(note.id).await.unwrap() == note);
    // The invoice stays as it was.
    assert!(it.it.try_issue(it.invoice.id).await.unwrap() == it.invoice);
    assert_eq!(it.verify().await, Vec::<String>::new());
    assert_intact(&it.it.server, &it.it.signing, 2).await;
}

#[tokio::test]
async fn debits_an_invoice() {
    let mut it = notes().await;
    // The hours cost 12.01 and not 10.01.
    let note = it.debit(&[(1, "1.50", "2")]).await.unwrap();
    assert_eq!(note.document_number, "ND D/1");
    assert_eq!(
        [&note.net, &note.vat, &note.gross],
        ["3.00", "0.69", "3.69"]
    );
    assert_eq!(note.lines[0].units_returned, Some(false));
    // There is no limit to how much was missing, but there is to what was sold (3.3.9).
    assert!(it.debit(&[(2, "2", "1000")]).await.is_ok());
    assert!(it.debit(&[(2, "2", "1000")]).await.is_ok());
    let more = it.debit(&[(2, "2.01", "1")]).await;
    assert!(refused(&more, CorrectionError::TooMuchQuantity));
    // After a discount in all the units, the price can still turn out to be too low. But what the
    // customer gave back isn't in the invoice any more.
    it.discount(&[(2, "2", "1")]).await.unwrap();
    assert!(it.debit(&[(2, "2", "3")]).await.is_ok());
    let returned = it.credit(&[(2, "1.5", "40")]).await.unwrap();
    let again = it.debit(&[(2, "0.6", "50")]).await;
    assert!(refused(&again, CorrectionError::TooMuchQuantity));
    assert!(it.debit(&[(2, "0.5", "50")]).await.is_ok());
    it.cancel(returned.id).await.unwrap();
    assert!(it.debit(&[(2, "0.6", "50")]).await.is_ok());
    // What a debit note adds can't be credited (docs/duvidas-at.md, 7.3).
    let result = it.credit(&[(1, "1.50", "10.02")]).await;
    assert!(refused(&result, CorrectionError::PriceTooHigh));
    assert_eq!(it.verify().await, Vec::<String>::new());
}

/// 3.2.7: both the quantities and the amounts count.
#[tokio::test]
async fn never_credits_more_than_the_invoice_has() {
    let mut it = notes().await;
    for (lines, reason) in [
        (
            &[(1, "1.51", "10.01")][..],
            CorrectionError::TooMuchQuantity,
        ),
        (&[(1, "1.50", "10.02")], CorrectionError::PriceTooHigh),
        (&[(2, "2", "50")], CorrectionError::PriceTooHigh),
        // Two lines for the same one.
        (
            &[(1, "1", "10.01"), (1, "0.51", "10.01")],
            CorrectionError::TooMuchQuantity,
        ),
        // The other line has room for it.
        (&[(1, "2", "10.01")], CorrectionError::TooMuchQuantity),
        // Nothing would change.
        (&[(1, "0", "10.01")], CorrectionError::NoQuantity),
        (
            &[(1, "1", "10.01"), (2, "0", "45")],
            CorrectionError::NoQuantity,
        ),
    ] {
        let result = it.credit(lines).await;
        assert!(refused(&result, reason), "{lines:?}: {:?}", result.err());
    }
    // None of them used a number.
    let half = it.credit(&[(1, "0.75", "10.01")]).await.unwrap();
    assert_eq!(half.number, 1);
    let result = it.credit(&[(1, "0.76", "10.01")]).await;
    assert!(refused(&result, CorrectionError::TooMuchQuantity));
    // At a lower price, and with the discount of the invoice instead of its price.
    it.credit(&[(1, "0.75", "3")]).await.unwrap();
    let draft = it.draft(it.credit, &[(2, "2", "50")]).await;
    it.run("update draft_lines set discount_percent = 10").await;
    it.it.try_issue(draft).await.unwrap();
    // 3.3.7: nothing is left.
    for line in 1..=2 {
        let result = it.credit(&[(line, "0.0000001", "0")]).await;
        assert!(refused(&result, CorrectionError::TooMuchQuantity));
    }
    assert_eq!(it.verify().await, Vec::<String>::new());
}

/// Código do IVA, article 78(2): goods can come back, and prices can go down. AT, Ofício-Circulado n.º
/// 25131/2026, point 2: a note says what it changes in the invoice.
#[tokio::test]
async fn a_discount_does_not_return_the_units() {
    let mut it = notes().await;
    let draft = it.it.company.draft(&mut it.it.app).await;
    it.run("delete from draft_lines where line_number = 3; update draft_lines set quantity = 10, unit_price = 100")
        .await;
    it.invoice = it.it.try_issue(draft).await.unwrap();
    // 5 in each unit, twice, and then some come back at the price that was left.
    for _ in 0..2 {
        let note = it.discount(&[(1, "10", "5")]).await.unwrap();
        assert_eq!(note.lines[0].units_returned, Some(false));
        assert_eq!(note.net, "50.00");
    }
    it.credit(&[(1, "4", "90")]).await.unwrap();
    // Only 6 are still with the customer, but 10 were sold.
    let result = it.credit(&[(1, "7", "1")]).await;
    assert!(refused(&result, CorrectionError::TooMuchQuantity));
    let result = it.discount(&[(1, "11", "1")]).await;
    assert!(refused(&result, CorrectionError::TooMuchQuantity));
    // 540 are left, and not 600.
    let result = it.credit(&[(1, "6", "90.01")]).await;
    assert!(refused(&result, CorrectionError::TooMuchValue));
    let result = it.discount(&[(1, "6", "90.01")]).await;
    assert!(refused(&result, CorrectionError::TooMuchValue));
    it.credit(&[(1, "6", "90")]).await.unwrap();
    let result = it.discount(&[(1, "1", "0.01")]).await;
    assert!(refused(&result, CorrectionError::AlreadyCredited));
    // Nothing is left to debit either.
    let result = it.debit(&[(1, "1", "1")]).await;
    assert!(refused(&result, CorrectionError::TooMuchQuantity));
    assert_eq!(it.verify().await, Vec::<String>::new());
}

/// Despacho n.º 8632/2014, 3.3.7: no credit notes over an invoice that was already credited in full.
/// One that doesn't take anything from it could go on forever.
#[tokio::test]
async fn a_note_changes_something() {
    let mut it = notes().await;
    let all = [(1, "1.50", "10.01"), (2, "2", "45")];
    let nothing = it.discount(&[(1, "1", "1"), (2, "1", "0")]).await;
    assert!(refused(&nothing, CorrectionError::ChangesNothing));
    let nothing = it.debit(&[(1, "1", "0")]).await;
    assert!(refused(&nothing, CorrectionError::ChangesNothing));
    // Nor when it's only lost in the rounding.
    let nothing = it.debit(&[(1, "1", "0.004")]).await;
    assert!(refused(&nothing, CorrectionError::ChangesNothing));
    let nothing = it.discount(&[(1, "1", "0.002")]).await;
    assert!(refused(&nothing, CorrectionError::ChangesNothing));
    assert_eq!(it.debit(&[(1, "1", "0.0041")]).await.unwrap().gross, "0.01");
    it.discount(&all).await.unwrap();
    for price in ["0", "0.01"] {
        let result = it.discount(&[(1, "1", price)]).await;
        assert!(refused(&result, CorrectionError::AlreadyCredited));
    }
    // Not even if the units come back.
    let result = it.credit(&[(1, "1.50", "0")]).await;
    assert!(refused(&result, CorrectionError::AlreadyCredited));
    // Nor when the rounding of each note hides that nothing is left. When something is, even if its total is over, the
    // units can still come back.
    for (price, discounts, base, is_over) in [
        ("1.3328", &["0.6664", "0.6664"][..], "13.328", true),
        ("0.10004", &["0.10"], "1.0004", false),
    ] {
        let draft = it.it.company.draft(&mut it.it.app).await;
        it.run(&format!(
            "delete from draft_lines where line_number = 3;
             update draft_lines set quantity = 10, unit_price = {price}"
        ))
        .await;
        it.invoice = it.it.try_issue(draft).await.unwrap();
        assert_eq!(it.invoice.net, base);
        for discount in discounts {
            it.discount(&[(1, "10", discount)]).await.unwrap();
        }
        let result = it.credit(&[(1, "10", "0")]).await;
        let is_refused = refused(&result, CorrectionError::AlreadyCredited);
        assert_eq!(is_refused, is_over, "{base}");
        assert!(is_over || result.is_ok(), "{base}: {result:?}");
    }
    // While there is value left, they can.
    it.invoice = it.it.issue().await;
    it.discount(&[(1, "1.50", "10.01"), (2, "2", "44.99")])
        .await
        .unwrap();
    let returned = it.credit(&[(1, "1.50", "0"), (2, "2", "0")]).await.unwrap();
    assert_eq!(returned.gross, "0.00");
    let again = it.credit(&[(1, "0.01", "0")]).await;
    assert!(refused(&again, CorrectionError::TooMuchQuantity));
    // In a free invoice there never was any, so only the units count.
    let draft = it.it.company.draft(&mut it.it.app).await;
    it.run("update draft_lines set discount_percent = 100")
        .await;
    it.invoice = it.it.try_issue(draft).await.unwrap();
    for _ in 0..2 {
        it.credit(&[(2, "1", "0")]).await.unwrap();
    }
    let again = it.credit(&[(2, "1", "0")]).await;
    assert!(refused(&again, CorrectionError::TooMuchQuantity));
}

/// The units came back for less than they cost, by mistake or by agreement, and the rest is given back
/// later.
#[tokio::test]
async fn what_a_return_left_can_still_be_credited() {
    let mut it = notes().await;
    it.credit(&[(1, "1.50", "8")]).await.unwrap();
    let result = it.discount(&[(1, "1.50", "2.02")]).await;
    assert!(refused(&result, CorrectionError::TooMuchValue));
    it.discount(&[(1, "1.50", "2.01")]).await.unwrap();
    // A debit note can't, because nobody has them any more.
    let result = it.debit(&[(1, "0.01", "1")]).await;
    assert!(refused(&result, CorrectionError::TooMuchQuantity));

    // Also in a single note.
    it.invoice = it.it.issue().await;
    let draft = it
        .draft(it.credit, &[(1, "1.50", "8"), (1, "1.50", "2.01")])
        .await;
    let mixed = "update draft_lines set units_returned = false where line_number = 2";
    it.run(mixed).await;
    assert_eq!(it.it.try_issue(draft).await.unwrap().net, "15.015");
}

/// Nothing follows the discount of each unit, but the line never gives back more than it cost.
#[tokio::test]
async fn returns_at_the_old_price_stop_at_the_value_of_the_line() {
    let mut it = notes().await;
    let draft = it.it.company.draft(&mut it.it.app).await;
    it.run("update draft_lines set quantity = 10, unit_price = 100, discount_percent = 0")
        .await;
    it.invoice = it.it.try_issue(draft).await.unwrap();
    assert_eq!(it.invoice.net, "2000.00");
    it.discount(&[(1, "10", "5")]).await.unwrap();
    it.credit(&[(1, "1", "100")]).await.unwrap();
    // The other line still has 1000 at the same VAT rate, but doesn't pay for this one.
    let result = it.credit(&[(1, "9", "95")]).await;
    assert!(refused(&result, CorrectionError::TooMuchValue));
    it.credit(&[(1, "9", "94.44")]).await.unwrap();
}

#[tokio::test]
async fn a_credit_note_says_if_the_units_came_back() {
    let mut it = notes().await;
    let draft = it.draft(it.credit, &EVERYTHING).await;
    it.run("update draft_lines set units_returned = null where line_number = 2")
        .await;
    let result = it.it.try_issue(draft).await;
    assert!(refused(&result, CorrectionError::ReturnOrDiscount));
    // A debit note never brings anything back.
    let draft = it.draft(it.debit, &[(1, "1", "1")]).await;
    it.run("update draft_lines set units_returned = true").await;
    let result = it.it.try_issue(draft).await;
    assert!(refused(&result, CorrectionError::ReturnOrDiscount));
    it.run("update draft_lines set units_returned = false")
        .await;
    assert!(it.it.try_issue(draft).await.is_ok());
}

/// The lines are added without rounding. The last note takes the cents that the others rounded away, with the
/// price of the invoice in all of them (docs/duvidas-at.md, 3.1 to 3.3 and 7.1).
#[tokio::test]
async fn one_unit_at_a_time_leaves_nothing() {
    let mut it = notes().await;
    for (quantity, price, whole, notes) in [
        (
            "3",
            "0.335",
            ["1.005", "0.23115", "1.24"],
            vec!["0.42", "0.41", "0.41"],
        ),
        ("10", "1.33", ["13.30", "3.059", "16.36"], {
            let mut notes = vec!["1.64"; 10];
            for place in [1, 3, 6, 8] {
                notes[place] = "1.63";
            }
            notes
        }),
    ] {
        it.invoice_of(&[(quantity, price, "NOR", "23")]).await;
        let sold = [&it.invoice.net, &it.invoice.vat, &it.invoice.gross];
        assert_eq!(sold, whole);
        let mut found = Vec::new();
        for _ in 0..notes.len() {
            let note = it.credit(&[(1, "1", price)]).await.unwrap();
            found.push(note.gross);
        }
        assert_eq!(found, notes, "{quantity} x {price}");
        assert_eq!(it.left().await, Vec::<String>::new());
        let more = it.credit(&[(1, "1", price)]).await;
        assert!(refused(&more, CorrectionError::AlreadyCredited));
    }
    // In one go, there is nothing to round twice.
    it.invoice_of(&[("3", "0.335", "NOR", "23")]).await;
    let all = it.credit(&[(1, "3", "0.335")]).await.unwrap();
    assert_eq!(all.gross, it.invoice.gross);
}

/// With prices of less than a cent, the base can end before the VAT does. Whoever gives everything back still gets
/// all of it.
#[tokio::test]
async fn the_last_units_take_the_last_cent_of_vat() {
    let mut it = notes().await;
    let all = [(1, "1", "0.008")];
    for is_return in [true, false] {
        it.invoice_of(&[("3", "0.008", "NOR", "23")]).await;
        assert_eq!([&it.invoice.net, &it.invoice.vat], ["0.024", "0.00552"]);
        let first = it.credit(&[(1, "2", "0.008")]).await.unwrap();
        assert_eq!([&first.net, &first.vat], ["0.016", "0.00368"]);
        assert_eq!(it.left().await, ["23: 0.008 + 0.00184"]);
        let last = match is_return {
            true => it.credit(&all).await.unwrap(),
            false => it.credit_the_rest().await.unwrap(),
        };
        assert_eq!([&last.net, &last.vat], ["0.008", "0.00184"]);
        assert_eq!(it.left().await, Vec::<String>::new());
        let more = it.credit(&all).await;
        assert!(refused(&more, CorrectionError::AlreadyCredited));
        assert!(it.credit_the_rest().await.is_none());
    }
    assert_eq!(it.verify().await, Vec::<String>::new());
}

/// The last units take what is left of the total, or nobody could credit that cent any more.
#[tokio::test]
async fn the_database_wants_the_last_cent_of_the_total() {
    let mut it = notes().await;
    it.invoice_of(&[("3", "10.01", "NOR", "23")]).await;
    let mut last = None;
    for _ in 0..3 {
        last = Some(it.credit(&[(1, "1", "10.01")]).await.unwrap());
    }
    let last = last.unwrap();
    assert_eq!(
        [&*last.net, &*last.vat, &*last.gross],
        ["10.01", "2.3023", "12.31"]
    );
    // The same note, as if it was being issued now.
    let again = |base: &str, gross: &str| {
        format!(
            "select check_correction(document_json(d) || jsonb_build_object(
                 'net', '{base}', 'gross', '{gross}',
                 'taxes', jsonb_build_array(d.taxes -> 0 || '{{\"base\": \"{base}\"}}')
             )) from documents d where d.id = '{}'",
            last.id
        )
    };
    it.run(&again("10.01", "12.31")).await;
    for (base, gross, reason) in [
        (
            "10.00",
            "12.30",
            "doesn't take what the ones before it left",
        ),
        // The base is close enough, but not the total.
        ("10.025", "12.33", "the total is more than what's left"),
    ] {
        let other = again(base, gross);
        let result = it.it.company.run(&mut it.it.app, &other).await;
        let error = message(result.unwrap_err());
        assert!(error.contains(reason), "{error}");
    }
}

/// 0.02 euros have 0.0046 of VAT at 23%, and 0.0012 at 6%. A note of 0.0034 would be worth nothing.
#[tokio::test]
async fn a_correction_of_less_than_a_cent_is_not_issued() {
    let mut it = notes().await;
    it.invoice_of(&[("1", "0.02", "NOR", "23"), ("1", "10", "NOR", "23")])
        .await;
    let draft = it.vat_draft(it.credit, &[TO_REDUCED]).await;
    let company = &it.it.company;
    let checked = it
        .it
        .issuer
        .check_draft(company.id, &company.ana, draft)
        .await;
    let problems = checked.unwrap().problems;
    assert!(!problems.is_empty(), "nobody is told before issuing");
    let result = it.issue_at_any_rate(draft).await;
    assert!(
        refused(&result, CorrectionError::ChangesNothing),
        "{result:?}"
    );
    // Together with another one, it's worth something.
    it.correct_vat(it.credit, &[TO_REDUCED, (2, "RED", "6", "")])
        .await
        .unwrap();
}

/// Whether the invoice was credited in full, as the screens and the database see it. They have to agree, and then no
/// other note goes in (Despacho n.º 8632/2014, 3.3.7).
async fn is_over(it: &mut Notes) -> bool {
    let company = &it.it.company;
    let left = it
        .it
        .issuer
        .correctable(company.id, &company.ana, it.invoice.id);
    let shown = left.await.unwrap().is_credited();
    let sql = format!("select is_credited_in_full('{}', null)", it.invoice.id);
    let database: bool = it.it.company.get(&mut it.it.app, &sql).await;
    assert_eq!(shown, database, "{:?}", it.invoice.lines);
    if shown {
        assert_eq!(it.left().await, Vec::<String>::new());
    }
    shown
}

/// The base of the notes can end a little away from the one of the invoice (docs/duvidas-at.md, 7.1). That never keeps
/// an invoice open, nor closes one that still has something.
#[tokio::test]
async fn an_invoice_is_over_when_nothing_can_come_back() {
    let mut it = notes().await;
    // Each one alone rounds to 0.34, and together they are 0.67.
    it.invoice_of(&[("1", "0.335", "ISE", "0"), ("1", "0.335", "RED", "6")])
        .await;
    it.credit(&[(1, "1", "0.335")]).await.unwrap();
    assert!(!is_over(&mut it).await);
    it.credit(&[(2, "1", "0.335")]).await.unwrap();
    assert!(is_over(&mut it).await);

    // Something for free in an invoice that isn't. Its unit comes back once, and only while the rest is open.
    let gift = [("1", "10", "NOR", "23"), ("1", "0", "NOR", "23")];
    it.invoice_of(&gift).await;
    assert_eq!(it.credit(&[(2, "1", "0")]).await.unwrap().gross, "0.00");
    let again = it.credit(&[(2, "1", "0")]).await;
    assert!(refused(&again, CorrectionError::TooMuchQuantity));
    assert!(!is_over(&mut it).await);
    it.credit(&[(1, "1", "10")]).await.unwrap();
    assert!(is_over(&mut it).await);
    it.invoice_of(&gift).await;
    it.credit(&[(1, "1", "10")]).await.unwrap();
    assert!(is_over(&mut it).await);
    let gift = it.credit(&[(2, "1", "0")]).await;
    assert!(refused(&gift, CorrectionError::AlreadyCredited));

    // The price was too high, and the units stay. Then they come back for the rest.
    it.invoice_of(&[("3", "10.01", "NOR", "23")]).await;
    it.discount(&[(1, "3", "3.337")]).await.unwrap();
    assert!(!is_over(&mut it).await);
    it.credit(&[(1, "2", "6.673")]).await.unwrap();
    assert!(!is_over(&mut it).await);
    it.credit(&[(1, "1", "6.673")]).await.unwrap();
    assert!(is_over(&mut it).await);

    // Only the VAT was wrong, which takes nothing from the lines.
    it.invoice_of(&[("3", "10.01", "NOR", "23")]).await;
    it.credit(&[(1, "1", "10.01")]).await.unwrap();
    it.correct_vat(it.credit, &[TO_REDUCED]).await.unwrap();
    assert!(!is_over(&mut it).await);
    it.credit(&[(1, "2", "10.01")]).await.unwrap();
    assert!(is_over(&mut it).await);

    // A note in the middle is cancelled, and its unit is open again.
    it.invoice_of(&[("3", "10.01", "NOR", "23")]).await;
    it.credit(&[(1, "1", "10.01")]).await.unwrap();
    let middle = it.credit(&[(1, "1", "10.01")]).await.unwrap();
    it.credit(&[(1, "1", "10.01")]).await.unwrap();
    assert!(is_over(&mut it).await);
    it.cancel(middle.id).await.unwrap();
    assert!(!is_over(&mut it).await);
    it.credit(&[(1, "1", "10.01")]).await.unwrap();
    assert!(is_over(&mut it).await);
    assert_eq!(it.verify().await, Vec::<String>::new());
}

/// The total and the VAT of the notes that count are the ones of the invoice, and nothing else can be credited.
async fn ends_like_its_invoice(it: &mut Notes, what: &str) {
    assert!(is_over(it).await, "{what}");
    let sql = format!(
        "select array[gross_left('{0}', null)::text,
             (select trim_scale(sum(vat))::text from remaining_taxes('{0}', null))]",
        it.invoice.id
    );
    let left: Vec<String> = it.it.company.get(&mut it.it.app, &sql).await;
    assert_eq!(left, ["0.00", "0"], "{what}");
}

/// Each note that corrects only the VAT rounds its own total. One for each line could leave more cents than the next
/// note can have, and nobody could credit the rest.
#[tokio::test]
async fn corrections_one_by_one_never_trap_the_invoice() {
    let mut it = notes().await;
    let named = |rate: u32| match rate {
        23 => ("NOR", "23"),
        13 => ("INT", "13"),
        _ => ("RED", "6"),
    };
    // The price, the rate it had, the one it should have had, how many lines, and whether they come back one by one.
    let cases: [(&str, u32, u32, &[u16], bool); 10] = [
        ("0.55", 23, 6, &[2, 3, 4, 5, 6, 8, 12], false),
        ("1.33", 23, 6, &[2, 3, 4, 5, 6, 8, 12], false),
        ("2.20", 23, 6, &[2, 3, 4, 5, 6, 8, 12], false),
        ("2.35", 23, 13, &[2, 3, 4, 5, 6, 8, 12], false),
        ("0.55", 6, 23, &[2, 3, 4, 5, 6, 8, 12], false),
        ("0.55", 23, 6, &[6, 10], true),
        ("1.33", 23, 6, &[10], true),
        ("2.20", 23, 6, &[8], true),
        ("1.19", 23, 6, &[12], false),
        ("1.19", 6, 23, &[12], true),
    ];
    for (price, charged, due, sizes, one_by_one) in cases {
        for &lines in sizes {
            let what = format!("{lines} x {price}, {charged}% to {due}%");
            let (charged, due) = (named(charged), named(due));
            let sold = vec![("1", price, charged.0, charged.1); lines.into()];
            it.invoice_of(&sold).await;
            let series = if due.0 == "NOR" { it.debit } else { it.credit };
            for line in 1..=lines {
                let note = it.correct_vat(series, &[(line, due.0, due.1, "")]).await;
                assert!(note.is_ok(), "{what}: {:?}", note.err());
            }
            // The VAT is always exact.
            let sql = format!(
                "select vat = round({lines} * {price} * {0} * 0.01, 10)
                 from remaining_taxes('{1}', null) where vat_percent = {0}",
                due.1, it.invoice.id
            );
            assert!(
                it.it.company.get::<bool>(&mut it.it.app, &sql).await,
                "{what}"
            );
            let all: Vec<_> = (1..=lines).map(|line| (line, "1", price)).collect();
            for part in all.chunks(if one_by_one { 1 } else { all.len() }) {
                let note = it.credit(part).await;
                assert!(note.is_ok(), "{what}: {:?}", note.err());
                // One note has the cents of all the corrections in its base, and several share them.
                let dec = |text: &str| open_fatura_motor::parse_decimal(text).unwrap();
                let units = open_fatura_motor::Decimal::from(part.len());
                let away = (dec(&note.unwrap().net) - dec(price) * units).abs();
                let most = if one_by_one {
                    dec("0.01")
                } else {
                    dec("0.005") * dec(&lines.to_string())
                };
                assert!(away <= most, "{what}: {away}");
            }
            ends_like_its_invoice(&mut it, &what).await;
        }
    }
    assert_eq!(it.verify().await, Vec::<String>::new());
}

/// When only the notes that rounded one way are cancelled, the ones that stay are several cents away from their exact
/// amounts together. One note still ends the invoice, and so do several, which share what is missing.
#[tokio::test]
async fn cancelling_what_rounded_one_way_never_traps_the_invoice() {
    let mut it = notes().await;
    let mut furthest = 0;
    for (price, percent, category, up, one_by_one) in [
        ("2.35", "13", "INT", true, false),
        ("2.35", "13", "INT", false, false),
        ("0.333", "23", "NOR", true, true),
        ("0.333", "23", "NOR", false, false),
        ("1.007", "6", "RED", true, false),
        ("1.007", "6", "RED", false, true),
    ] {
        let what = format!("{price} at {percent}%, {up}");
        it.invoice_of(&[("24", price, category, percent)]).await;
        let mut notes = Vec::new();
        for _ in 0..24 {
            notes.push(it.credit(&[(1, "1", price)]).await.unwrap());
        }
        let dec = |text: &str| open_fatura_motor::parse_decimal(text).unwrap();
        let mut gone = 0;
        for note in notes {
            let exact = dec(&note.net) + dec(&note.vat);
            if exact != dec(&note.gross) && (dec(&note.gross) > exact) == up {
                it.cancel(note.id).await.unwrap();
                gone += 1;
            }
        }
        let sql = format!(
            "select round(abs(sum(base + vat) - gross_left('{0}', null)) * 100)::bigint
             from remaining_taxes('{0}', null)",
            it.invoice.id
        );
        furthest = furthest.max(it.it.company.get::<i64>(&mut it.it.app, &sql).await);
        if gone == 0 {
            continue;
        }
        let units = gone.to_string();
        let parts: Vec<&str> = if one_by_one {
            vec!["1"; gone]
        } else {
            vec![&units]
        };
        for units in parts {
            let note = it.credit(&[(1, units, price)]).await;
            assert!(note.is_ok(), "{what}: {:?}", note.err());
        }
        ends_like_its_invoice(&mut it, &what).await;
    }
    // Otherwise this wouldn't prove anything.
    assert!(furthest > 2, "{furthest}");
    assert_eq!(it.verify().await, Vec::<String>::new());
}

/// Many units come back one by one, and only the notes that rounded one way are cancelled. Then those units come back in
/// one note, and a small one is still out. It used to be too small for all the cents that were missing, or the total was
/// over before it.
#[tokio::test]
async fn the_smallest_unit_can_still_come_back_after_a_big_note() {
    let mut it = notes().await;
    let dec = |text: &str| open_fatura_motor::parse_decimal(text).unwrap();
    for (units, price, small, percent, category, cancelled) in
        [("14", "2.35", "0.02", "13", "INT", [8, 6])]
    {
        for (up, cancelled) in [true, false].into_iter().zip(cancelled) {
            let what = format!("{units} x {price}, {up}");
            it.invoice_of(&[
                (units, price, category, percent),
                ("1", small, category, percent),
            ])
            .await;
            let mut away = Vec::new();
            for _ in 0..units.parse::<u32>().unwrap() {
                let note = it.credit(&[(1, "1", price)]).await.unwrap();
                let exact = dec(price) + dec(&note.vat);
                if dec(&note.gross) != exact && (dec(&note.gross) > exact) == up {
                    away.push(note.id);
                }
            }
            assert_eq!(away.len(), cancelled, "{what}");
            for note in away {
                it.cancel(note).await.unwrap();
            }
            it.credit(&[(1, &cancelled.to_string(), price)])
                .await
                .unwrap();
            assert!(!is_over(&mut it).await, "{what}");
            let last = it.credit(&[(2, "1", small)]).await.unwrap();
            // Its own share of the cents, and not all of them.
            let moved = (dec(&last.net) - dec(small)).abs();
            assert!(moved < dec("0.01"), "{what}: {moved}");
            ends_like_its_invoice(&mut it, &what).await;
        }
    }
    assert_eq!(it.verify().await, Vec::<String>::new());
}

/// Returns, lower prices, corrections of VAT and cancellations, in any order. One note always ends the invoice.
#[tokio::test]
async fn whatever_came_before_one_note_ends_the_invoice() {
    let mut it = notes().await;
    let mut state = 15_122_026_u64;
    let mut random = |limit: usize| {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1);
        usize::try_from(state >> 33).unwrap() % limit
    };
    let rates = [
        ("NOR", "23", ""),
        ("INT", "13", ""),
        ("RED", "6", ""),
        ("ISE", "0", "M07"),
    ];
    let (mut corrected, mut cancelled) = (0, 0);
    for _ in 0..12 {
        let count = 2 + random(4);
        let lines: Vec<_> = (0..count)
            .map(|_| {
                (
                    format!("{}.{:03}", random(9), 1 + random(999)),
                    rates[random(4)],
                )
            })
            .collect();
        let sold: Vec<_> = lines
            .iter()
            .map(|it| ("3", &*it.0, it.1.0, it.1.1))
            .collect();
        it.invoice_of(&sold).await;
        let mut notes: Vec<Uuid> = Vec::new();
        for _ in 0..12 {
            let line = u16::try_from(random(count)).unwrap() + 1;
            let price = &*lines[usize::from(line) - 1].0;
            let result = match random(8) {
                0..=2 => it.credit(&[(line, "1", price)]).await,
                3 => it.discount(&[(line, "1", "0.017")]).await,
                4 if !notes.is_empty() => {
                    let place = random(notes.len());
                    match it.cancel(notes[place]).await {
                        Ok(()) => {
                            notes.remove(place);
                            cancelled += 1;
                        }
                        Err(IssueError::HasLaterNotes) => {}
                        Err(error) => panic!("{error}"),
                    }
                    continue;
                }
                _ => {
                    let (category, percent, reason) = rates[random(4)];
                    let due = [(line, category, percent, reason)];
                    let mut result = it.correct_vat(it.credit, &due).await;
                    if refused(&result, CorrectionError::OtherKindOfNote) {
                        result = it.correct_vat(it.debit, &due).await;
                    }
                    corrected += i32::from(result.is_ok());
                    result
                }
            };
            match result {
                Ok(note) => notes.push(note.id),
                Err(IssueError::CannotCorrect(_)) => {}
                Err(error) => panic!("{sold:?}: {error}"),
            }
        }
        it.credit_the_rest().await;
        ends_like_its_invoice(&mut it, &format!("{sold:?}")).await;
    }
    assert!(corrected > 25 && cancelled >= 5, "{corrected} {cancelled}");
    assert_eq!(it.verify().await, Vec::<String>::new());
}

/// What the screens show as left is what the units that didn't come back cost, line by line. A rate whose lines have
/// nothing isn't there, even if its base ended a little away. Returns how many of those there were.
async fn only_what_the_lines_have(it: &mut Notes, notes: &[Uuid]) -> i32 {
    let company = &it.it.company;
    let left = it
        .it
        .issuer
        .correctable(company.id, &company.ana, it.invoice.id);
    let left = left.await.unwrap();
    let mut open = Vec::new();
    for (line, sold) in left.lines.iter().zip(&it.invoice.lines) {
        // Every note here has one unit, for its price.
        let mut units = 2;
        for note in notes {
            let sql = format!(
                "select count(*) from document_lines where document_id = '{note}' and corrects_line = {}",
                sold.line_number
            );
            units -= it.it.company.get::<i64>(&mut it.it.app, &sql).await;
        }
        let price = open_fatura_motor::parse_decimal(&sold.unit_price).unwrap();
        let shown = line.value_left().unwrap();
        let shown = open_fatura_motor::parse_decimal(&shown).unwrap();
        assert_eq!(
            shown,
            price * open_fatura_motor::Decimal::from(units),
            "{sold:?}"
        );
        if units > 0 {
            open.push((sold.vat_category.clone(), sold.vat_percent.clone()));
        }
    }
    let rates = left
        .left
        .iter()
        .map(|it| (it.vat_category.clone(), it.vat_percent.clone()));
    let rates: Vec<_> = rates.collect();
    if left.is_credited() {
        assert_eq!(rates, []);
        return 0;
    }
    open.sort_unstable();
    open.dedup();
    let mut shown = rates.clone();
    shown.sort_unstable();
    assert_eq!(shown, open);
    assert!(
        left.left.iter().all(|it| !it.base.starts_with('-')),
        "{:?}",
        left.left
    );
    let raw = it.left().await.len();
    i32::try_from(raw - rates.len()).unwrap()
}

/// Several rates, prices of less than a cent, and notes cancelled along the way, which is where the bases end further
/// away. Whatever happens, one note takes what is left, and the total and the VAT are the ones of the invoice.
#[tokio::test]
async fn the_worst_invoices_still_end() {
    let mut it = notes().await;
    let mut state = 29_122_026_u64;
    let mut random = |limit: usize| {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1);
        usize::try_from(state >> 33).unwrap() % limit
    };
    let rates = [("NOR", "23"), ("INT", "13"), ("RED", "6"), ("ISE", "0")];
    let (mut away, mut hidden) = (0, 0);
    for number in 0..14 {
        let lines: Vec<_> = (0..3)
            .map(|_| {
                let price = match number % 2 {
                    0 => format!("0.{:04}", 1 + random(300)),
                    _ => format!("{}.{:03}", random(40), 1 + random(999)),
                };
                (price, rates[random(4)])
            })
            .collect();
        let sold: Vec<_> = lines
            .iter()
            .map(|(price, (category, percent))| ("2", &**price, *category, *percent))
            .collect();
        // With two units, some rates end before the last note, and what they moved stays.
        it.invoice_of(&sold).await;
        let mut notes: Vec<Uuid> = Vec::new();
        for _ in 0..9 {
            if notes.len() > 1 && random(3) == 0 {
                it.cancel(notes.remove(random(notes.len()))).await.unwrap();
                continue;
            }
            let line = random(3);
            let unit = [(u16::try_from(line).unwrap() + 1, "1", &*lines[line].0)];
            match it.credit(&unit).await {
                Ok(note) => notes.push(note.id),
                Err(IssueError::CannotCorrect(_)) => {}
                Err(error) => panic!("{error}"),
            }
            hidden += only_what_the_lines_have(&mut it, &notes).await;
        }
        if let Some(last) = it.credit_the_rest().await {
            notes.push(last.id);
        }
        assert!(is_over(&mut it).await, "{sold:?}");
        let sql = format!(
            "select array[
                 gross_left('{0}', null)::text,
                 (select trim_scale(sum(vat))::text from remaining_taxes('{0}', null)),
                 (select (abs(sum(base)) < 0.02)::text from remaining_taxes('{0}', null)),
                 (select (sum(base) <> 0)::text from remaining_taxes('{0}', null))
             ]",
            it.invoice.id
        );
        let left: Vec<String> = it.it.company.get(&mut it.it.app, &sql).await;
        assert_eq!(left[..3], ["0.00", "0", "true"], "{sold:?}");
        away += i32::from(left[3] == "true");
    }
    // Otherwise this wouldn't prove anything.
    assert!(away > 0 && hidden > 0, "{away} {hidden}");
    assert_eq!(it.verify().await, Vec::<String>::new());
}

/// The notes that are already out don't change. The next one takes what the cancelled one leaves, and until then
/// the sum can be a cent away, but never above the invoice (docs/duvidas-at.md, 7.1).
#[tokio::test]
async fn the_next_note_settles_what_a_cancelled_one_left() {
    let mut it = notes().await;
    it.invoice_of(&[("3", "0.333", "NOR", "23")]).await;
    let unit = [(1, "1", "0.333")];
    let mut notes = Vec::new();
    for _ in 0..2 {
        let note = it.credit(&unit).await.unwrap();
        assert_eq!([&note.net, &note.vat], ["0.333", "0.07659"]);
        notes.push(note);
        // A debit note adds to the invoice, and takes nothing.
        let more = it.debit(&unit).await.unwrap();
        assert_eq!([&more.net, &more.vat], ["0.333", "0.07659"]);
    }
    it.cancel(notes[0].id).await.unwrap();
    assert_eq!(it.left().await, ["23: 0.666 + 0.15318"]);
    let note = it.credit(&unit).await.unwrap();
    assert_eq!([&note.net, &note.vat], ["0.333", "0.07659"]);
    let last = it.credit(&unit).await.unwrap();
    assert_eq!([&last.net, &last.vat], ["0.333", "0.07659"]);
    assert_eq!(it.left().await, Vec::<String>::new());
    assert_eq!(it.verify().await, Vec::<String>::new());
}

/// No document has negative values (2.2.6). A note where the cents would go below zero has zero, and the next one
/// takes them. Units that come back count even so, but a discount that takes nothing isn't a note.
#[tokio::test]
async fn no_note_goes_below_zero() {
    let mut it = notes().await;
    // Without the other line, nothing would be left after the first cent (docs/duvidas-at.md, 7.7).
    it.invoice_of(&[("4", "0.002", "RED", "6"), ("1", "10", "NOR", "23")])
        .await;
    let mut notes = Vec::new();
    let mut give = async |it: &mut Notes, units: &str| {
        let note = it.credit(&[(1, units, "0.002")]).await.unwrap();
        let amounts = [note.net.clone(), note.vat.clone()];
        notes.push(note.id);
        (note.id, amounts)
    };
    let (first, amounts) = give(&mut it, "2").await;
    // Two units are 0.004, but the invoice goes from 12.31 to 12.30.
    assert_eq!(amounts, ["0.00476", "0.00024"]);
    assert_eq!(give(&mut it, "1").await.1, ["0.00124", "0.00012"]);
    it.cancel(first).await.unwrap();
    // The one that stays has less than its unit, so this one has more.
    assert_eq!(give(&mut it, "1").await.1, ["0.00488", "0.00012"]);
    let nothing = it.discount(&[(1, "2", "0.0001")]).await;
    assert!(refused(&nothing, CorrectionError::ChangesNothing));
    assert_eq!(give(&mut it, "2").await.1, ["0.00188", "0.00024"]);
    assert_eq!(it.left().await, ["23: 10.00 + 2.30"]);
    assert_eq!(it.verify().await, Vec::<String>::new());
}

/// The amounts come from the engine, and a document with others is never saved.
#[tokio::test]
async fn the_database_refuses_a_note_with_other_cents() {
    let mut it = notes().await;
    it.invoice_of(&[("3", "10.01", "NOR", "23")]).await;
    let unit = [(1, "1", "10.01")];
    let note = it.credit(&unit).await.unwrap();
    // 24.62 is left of the total, and only two more units.
    let again = |base: &str, vat: &str, gross: &str| {
        format!(
            "select check_correction(document_json(d) || jsonb_build_object(
                 'id', uuidv7(), 'net', '{base}', 'vat', '{vat}', 'gross', '{gross}', 'taxes', jsonb_build_array(
                     d.taxes -> 0 || '{{\"base\": \"{base}\", \"vat\": \"{vat}\"}}'
                 )
             )) from documents d where d.id = '{}'",
            note.id
        )
    };
    it.run(&again("10.0073", "2.3023", "12.31")).await;
    for (base, vat, gross) in [
        ("10.0073", "2.3024", "12.31"),
        ("10.0073", "2.3022", "12.31"),
        // The total is right, but not the least that the base moves.
        ("10.0074", "2.3023", "12.31"),
        ("10.0405", "2.3023", "12.34"),
        ("9.9895", "2.3023", "12.29"),
    ] {
        let again = again(base, vat, gross);
        let result = it.it.company.run(&mut it.it.app, &again).await;
        let error = message(result.unwrap_err());
        assert!(
            error.contains("doesn't take what the ones before it left"),
            "{error}"
        );
    }
}

/// Each VAT rate has its own limit.
#[tokio::test]
async fn corrects_invoices_with_several_rates() {
    let mut it = notes().await;
    let draft = it.it.company.draft(&mut it.it.app).await;
    it.run(
        "update draft_lines set vat_category = 'RED', vat_percent = 6.0 where line_number = 1;
         update draft_lines set vat_category = 'ISE', vat_percent = 0, exemption_code = 'M07'
             where line_number = 3",
    )
    .await;
    it.invoice = it.it.try_issue(draft).await.unwrap();
    it.credit(&[(1, "1", "10.01")]).await.unwrap();
    let rest = it
        .credit(&[(1, "0.5", "10.01"), (2, "2", "45")])
        .await
        .unwrap();
    assert_eq!(rest.taxes.len(), 2);
    assert_eq!(rest.lines[0].vat_percent, "6.0");
    let mention = rest.lines[1].exemption_mention.as_deref();
    assert_eq!(mention, Some("Isento artigo 9.º do CIVA"));
}

/// Portaria n.º 302/2016, annex I, 4.1.4.19.10.1, and 3.3.7.
#[tokio::test]
async fn only_corrects_invoices_that_count() {
    let mut it = notes().await;
    let note = it.credit(&[(1, "1", "10.01")]).await.unwrap();
    let invoice = it.invoice.clone();
    // Another note can't be corrected.
    it.invoice = note.clone();
    for series in [it.credit, it.debit] {
        let result = it.issue(series, &[(1, "1", "1")]).await;
        assert!(refused(&result, CorrectionError::NotAnInvoice));
    }
    // An invoice that was cancelled.
    it.invoice = it.it.issue().await;
    let cancelled = it.invoice.id;
    it.cancel(cancelled).await.unwrap();
    for series in [it.credit, it.debit] {
        let result = it.issue(series, &[(1, "1", "1")]).await;
        assert!(refused(&result, CorrectionError::Cancelled));
    }
    // One of another company, or none at all.
    let other = Company::another(&it.it.server, 1).await;
    let theirs = other.draft(&mut it.it.app).await;
    other.issue(&it.it.issuer, theirs).await.unwrap();
    for target in [theirs, Uuid::now_v7()] {
        let sql = format!(
            "insert into drafts (company_id, series_id, corrects_document_id)
                 values ('{}', '{}', '{target}')",
            it.it.company.id, it.credit
        );
        let result = it.it.company.run(&mut it.it.app, &sql).await;
        assert!(message(result.unwrap_err()).contains("foreign key"));
    }
    it.invoice = invoice;
    assert!(it.credit(&[(1, "0.5", "10.01")]).await.is_ok());
}

/// 1.4 and 3.3.9: a note needs an invoice in every line, and an invoice can't have any.
#[tokio::test]
async fn notes_and_invoices_do_not_mix() {
    let mut it = notes().await;
    // A sale in a series of notes.
    let sale = it.it.company.draft(&mut it.it.app).await;
    let change = format!("update drafts set series_id = '{}'", it.credit);
    it.run(&change).await;
    assert!(invalid(&it.it.try_issue(sale).await, "References"));
    // One line that doesn't correct anything, and one that corrects a line that doesn't exist.
    for change in ["corrects_line = null", "corrects_line = 9"] {
        let draft = it.draft(it.credit, &EVERYTHING).await;
        let change = format!(
            "update draft_lines set {change} where draft_id = '{draft}' and line_number = 2"
        );
        it.run(&change).await;
        assert!(invalid(&it.it.try_issue(draft).await, "References"));
    }
    // A return in a series of invoices.
    let draft = it.draft(it.it.company.series[0], &EVERYTHING).await;
    assert!(invalid(&it.it.try_issue(draft).await, "References"));
    // The product and the customer come from the invoice, so there is nothing to choose.
    let draft = it.draft(it.credit, &EVERYTHING).await;
    for change in [
        "update drafts set customer_id = (select id from customers) where corrects_document_id is not null",
        "update draft_lines set product_id = (select id from products) where corrects_line is not null",
        "update draft_lines set vat_percent = 6 where corrects_line is not null",
    ] {
        let result = it.it.company.run(&mut it.it.app, change).await;
        assert!(
            message(result.unwrap_err()).contains("from_the_invoice"),
            "{change}"
        );
    }
    assert!(it.it.try_issue(draft).await.is_ok());
}

/// Portaria n.º 302/2016, annex I, 4.1.4.19.10.2.
#[tokio::test]
async fn a_note_says_why() {
    let mut it = notes().await;
    let draft = it.draft(it.credit, &EVERYTHING).await;
    let too_long = "é".repeat(51);
    for reason in ["null", "''", "' '", "e'a\\u0001'", &format!("'{too_long}'")] {
        let change = format!("update drafts set correction_reason = {reason} where id = '{draft}'");
        it.run(&change).await;
        assert!(invalid(&it.it.try_issue(draft).await, "Reason"), "{reason}");
    }
    let longest = "é".repeat(50);
    let change = format!("update drafts set correction_reason = '{longest}' where id = '{draft}'");
    it.run(&change).await;
    let note = it.it.try_issue(draft).await.unwrap();
    assert_eq!(note.lines[1].correction_reason, Some(longest));
}

/// 3.3.3 to 3.3.5: what's in the records can change after the invoice. A note is about the invoice.
#[tokio::test]
async fn a_note_has_what_the_invoice_had() {
    let mut it = notes().await;
    it.run(
        "insert into customers (company_id, code, name, address, city, postal_code, country)
                select id, 'C2', 'Sem NIF', 'Rua Um', 'Porto', '4000-001', 'PT' from companies",
    )
    .await;
    let draft = it.it.company.draft(&mut it.it.app).await;
    it.run(
        "update drafts set customer_id = (select id from customers where code = 'C2');
         update draft_lines set tax_point_date = '2026-01-02';
         update draft_lines set vat_category = 'ISE', vat_percent = 0, exemption_code = 'M07'
             where line_number = 3",
    )
    .await;
    it.invoice = it.it.try_issue(draft).await.unwrap();
    it.run(
        "update customers set nif = '599999993', name = 'Outro', address = 'Rua Dois', city = 'Faro',
             postal_code = '8000-001', country = 'ES' where code = 'C2';
         update products set unit = 'dia', kind = 'P'",
    )
    .await;
    let note = it.credit(&EVERYTHING).await.unwrap();
    let expected = Document {
        company_id: note.company_id,
        id: note.id,
        series_id: note.series_id,
        document_number: note.document_number.clone(),
        atcud: note.atcud.clone(),
        number: note.number,
        date: note.date.clone(),
        system_entry_date: note.system_entry_date.clone(),
        saved_at: note.saved_at,
        signature: note.signature.clone(),
        sheet_hash: note.sheet_hash.clone(),
        content_hash: note.content_hash.clone(),
        lines: note.lines.clone(),
        ..it.invoice.clone()
    };
    assert!(note == expected);
    for (line, original) in note.lines.iter().zip(&it.invoice.lines) {
        assert_eq!(line.unit, original.unit);
        assert_eq!(line.product_kind, original.product_kind);
        assert_eq!(line.exemption_mention, original.exemption_mention);
        assert_eq!(line.vat_percent, original.vat_percent);
        // Except the date. In the demo file of the AT, the note 1N 8/00001 has its own, and not the
        // one of the invoice 1T 1/6.
        assert_eq!(original.tax_point_date, "2026-01-02");
        assert_eq!(line.tax_point_date, note.date);
    }
    assert_eq!(it.verify().await, Vec::<String>::new());
}

/// M26 was only valid until the start of 2024. The invoice keeps its reason, and so does the note.
#[tokio::test]
async fn corrects_an_invoice_whose_exemption_has_ended() {
    let mut it = notes().await;
    let draft = it.it.company.draft(&mut it.it.app).await;
    it.run(
        "update drafts set series_id = (select id from series where code = 'B'), date = '2023-06-01';
         update draft_lines set vat_category = 'ISE', vat_percent = 0, exemption_code = 'M26'",
    )
    .await;
    it.invoice = it.it.try_issue(draft).await.unwrap();
    let note = it.credit(&EVERYTHING).await.unwrap();
    assert_eq!(note.lines[0].exemption_code.as_deref(), Some("M26"));
}

#[tokio::test]
async fn invoices_a_final_consumer_and_credits_it() {
    let mut it = notes().await;
    let draft = it.it.company.draft(&mut it.it.app).await;
    it.run("update drafts set customer_id = null, final_consumer = true")
        .await;
    it.invoice = it.it.try_issue(draft).await.unwrap();
    let note = it.credit(&EVERYTHING).await.unwrap();
    assert_eq!(note.customer_id, None);
    assert_eq!(note.customer_name, "Consumidor final");
}

/// AT, frequently asked question 2769: notes also have a series for the cash accounting scheme.
#[tokio::test]
async fn a_note_is_under_the_vat_scheme_of_its_invoice() {
    let mut it = notes().await;
    let cash = "insert into series (company_id, kind, code, validation_code, cash_vat)
        select id, kind, 'CAIXA', 'CAIXA00' || kind, true
        from companies, unnest(array['FT', 'NC']) as kind";
    it.it.company.by_owner(cash).await.unwrap();
    let cash = "select id from series where cash_vat and kind = 'NC'";
    let cash = it.it.company.get::<Uuid>(&mut it.it.app, cash).await;
    let result = it.issue(cash, &EVERYTHING).await;
    assert!(refused(&result, CorrectionError::OtherVatScheme));
    let draft = it.it.company.draft(&mut it.it.app).await;
    it.run(
        "update drafts set series_id = (select id from series where cash_vat and kind = 'FT')
            where corrects_document_id is null",
    )
    .await;
    it.invoice = it.it.try_issue(draft).await.unwrap();
    let result = it.credit(&EVERYTHING).await;
    assert!(refused(&result, CorrectionError::OtherVatScheme));
    assert!(it.issue(cash, &EVERYTHING).await.unwrap().cash_vat);
}

/// Código do IVA, article 78(1): an invoice is corrected after it was issued.
#[tokio::test]
async fn a_note_is_not_older_than_its_invoice() {
    let mut it = notes().await;
    let draft = it.draft(it.credit, &EVERYTHING).await;
    it.run("update drafts set date = '2020-01-01' where corrects_document_id is not null")
        .await;
    let result = it.it.try_issue(draft).await;
    assert!(refused(&result, CorrectionError::BeforeInvoice));
    it.run("update drafts set date = null").await;
    assert!(it.it.try_issue(draft).await.is_ok());
}

/// Someone credits or cancels the invoice after the draft is on the screen.
#[tokio::test]
async fn never_issues_a_note_over_something_that_was_not_seen() {
    let mut it = notes().await;
    let Company { id, ana, .. } = it.it.company.clone();
    let draft = it.draft(it.credit, &[(1, "1", "10.01")]).await;
    let issuer = Arc::clone(&it.it.issuer);
    let seen = async || issuer.draft(id, &ana, draft).await.unwrap().fingerprint();
    let company = it.it.company.clone();
    let issue = async |seen: &str| issuer.issue(company.request(draft, seen)).await;

    let before = seen().await;
    let other = it.credit(&[(2, "1", "45")]).await.unwrap();
    let result = issue(&before).await;
    assert!(matches!(result, Err(IssueError::DraftChanged)));
    let before = seen().await;
    it.cancel(other.id).await.unwrap();
    let result = issue(&before).await;
    assert!(matches!(result, Err(IssueError::DraftChanged)));
    // A debit note takes nothing from the invoice, but two people could add the same amount.
    let before = seen().await;
    let debit = it.debit(&[(1, "1", "5")]).await.unwrap();
    let result = issue(&before).await;
    assert!(matches!(result, Err(IssueError::DraftChanged)));
    let before = seen().await;
    it.cancel(debit.id).await.unwrap();
    let result = issue(&before).await;
    assert!(matches!(result, Err(IssueError::DraftChanged)));
    let before = seen().await;
    it.cancel(it.invoice.id).await.unwrap();
    let result = issue(&before).await;
    assert!(matches!(result, Err(IssueError::DraftChanged)));
    let result = issue(&seen().await).await;
    assert!(matches!(
        result,
        Err(IssueError::CannotCorrect(CorrectionError::Cancelled))
    ));
}

/// What the screen needs to say how much is left.
#[tokio::test]
async fn a_draft_shows_what_was_already_credited() {
    let mut it = notes().await;
    it.credit(&[(1, "1", "10.01")]).await.unwrap();
    let cancelled = it.credit(&[(1, "0.5", "10.01")]).await.unwrap();
    it.cancel(cancelled.id).await.unwrap();
    it.discount(&[(1, "0.5", "1")]).await.unwrap();
    it.debit(&[(1, "0.5", "5")]).await.unwrap();
    let draft = it.draft(it.credit, &EVERYTHING).await;
    let Company { id, ana, .. } = it.it.company.clone();
    let draft = it.it.issuer.draft(id, &ana, draft).await.unwrap();
    let corrects = draft.corrects.as_ref().unwrap();
    assert_eq!(corrects.document_number, "FT A/1");
    assert!(corrects.taxes == it.invoice.taxes);
    assert_eq!(corrects.credited[0].base, "10.51");
    assert_eq!(corrects.notes, ["NC N/1", "NC N/3", "ND D/1"]);
    let line = draft.lines[0].corrects.as_ref().unwrap();
    assert_eq!(line.quantity, "1.50");
    assert_eq!(line.returned_quantity, "1");
    assert_eq!(
        parse_decimal(&line.credited_net),
        Some(Decimal::new(1051, 2))
    );
}

/// 3.3.8.
#[tokio::test]
async fn an_invoice_is_cancelled_only_after_its_notes() {
    let mut it = notes().await;
    let debit = it.debit(&[(1, "1", "1")]).await.unwrap();
    let credit = it.credit(&EVERYTHING).await.unwrap();
    for note in [credit.id, debit.id] {
        let result = it.cancel(it.invoice.id).await;
        assert!(matches!(result, Err(IssueError::HasCorrections)));
        it.cancel(note).await.unwrap();
    }
    // Everything can be credited again, and with that it can't be cancelled.
    let again = it.credit(&EVERYTHING).await.unwrap();
    assert_eq!(again.document_number, "NC N/2");
    let result = it.cancel(it.invoice.id).await;
    assert!(matches!(result, Err(IssueError::HasCorrections)));
    it.cancel(again.id).await.unwrap();
    it.cancel(it.invoice.id).await.unwrap();
    assert_eq!(it.verify().await, Vec::<String>::new());
}

/// Decreto-Lei n.º 28/2019, article 11(2)(c). What's left to credit comes from all of these.
#[tokio::test]
async fn changed_documents_are_not_corrected() {
    let mut it = notes().await;
    for change in [
        "update documents set customer_name = 'Outro' where document_number = 'FT A/1'",
        "update document_lines set quantity = 100 where line_number = 1 and corrects_line is null",
        // Another note, which would leave more to credit.
        "update document_lines set quantity = 0.01 where corrects_line is not null",
        "update document_lines set corrects_line = 2 where corrects_line is not null",
        // These don't even have the shape of a document any more.
        "update documents set taxes = '[{}]' where document_number = 'FT A/1'",
        "update documents set taxes = '[{\"base\": \"x\"}]' where document_number = 'NC N/1'",
    ] {
        it.it.company = Company::another(&it.it.server, 2).await;
        it.credit = it.it.company.add_series(&mut it.it.app, "NC", "N").await;
        it.invoice = it.it.issue().await;
        it.credit(&[(1, "0.5", "10.01")]).await.unwrap();
        // So that the changed note isn't the last one of the series.
        let other = it.it.company.add_series(&mut it.it.app, "NC", "O").await;
        it.it.tamper(change).await;
        let result = it.issue(other, &[(1, "0.5", "10.01")]).await;
        assert!(matches!(result, Err(IssueError::Stopped)), "{change}");
        assert!(it.it.is_stopped().await);
        assert_eq!(it.verify().await.len(), 1, "{change}");
    }
}

/// Without the triggers, a document can go away and leave behind what depends on it.
#[tokio::test]
async fn a_missing_document_stops_the_company() {
    let mut it = notes().await;
    for gone in ["FT A/1", "NC N/1"] {
        it.it.company = Company::another(&it.it.server, 2).await;
        it.credit = it.it.company.add_series(&mut it.it.app, "NC", "N").await;
        it.invoice = it.it.issue().await;
        it.credit(&[(1, "0.5", "10.01")]).await.unwrap();
        let other = it.it.company.add_series(&mut it.it.app, "NC", "O").await;
        let draft = it.draft(other, &[(1, "0.5", "10.01")]).await;
        let delete = format!("delete from documents where document_number = '{gone}'");
        it.it.tamper(&delete).await;
        let result = it.it.try_issue(draft).await;
        assert!(matches!(result, Err(IssueError::Stopped)), "{gone}");
        assert!(it.it.is_stopped().await, "{gone}");
    }
}

/// If the last documents of a series go away with everything that is theirs, their series looks
/// complete. What the others say about them stays.
#[tokio::test]
async fn a_note_shows_that_its_invoice_is_gone() {
    let mut it = notes().await;
    let first = it.invoice.clone();
    it.invoice = it.it.issue().await;
    it.credit(&[(1, "0.5", "10.01")]).await.unwrap();
    assert_eq!(it.verify().await, Vec::<String>::new());
    let back = format!(
        "with l as (delete from document_lines where document_id = '{0}'),
         s as (delete from document_sheets where document_id = '{0}'),
         d as (delete from documents where id = '{0}')
         update series set last_number = 1, last_saved_at = to_timestamp({1}) where code = 'A'",
        it.invoice.id, first.saved_at
    );
    it.it.tamper(&back).await;
    let gone = "the invoice FT A/2, which NC N/1 corrects, is gone";
    let was_issued = |id| format!("the document {id} was issued, and is gone. In all: 1");
    let expected = [gone.into(), was_issued(it.invoice.id)];
    assert_eq!(it.verify().await, expected);
    assert!(it.it.is_stopped().await);

    // Or only its lines stay.
    for code in ["A", "N"] {
        let mut it = notes().await;
        if code == "N" {
            it.invoice = it.credit(&[(1, "0.5", "10.01")]).await.unwrap();
        }
        let gone = it.invoice.id;
        let back = format!(
            "with s as (delete from document_sheets where document_id = '{gone}'),
             d as (delete from documents where id = '{gone}')
             update series set last_number = 0, last_saved_at = null where code = '{code}'"
        );
        it.it.tamper(&back).await;
        let lines = format!("the document {gone} is gone, but not its lines");
        assert_eq!(it.verify().await, [lines, was_issued(gone)], "{code}");
    }
}

/// A key that isn't in the configuration is a mistake to fix there. It doesn't hide a change.
#[tokio::test]
async fn an_unknown_key_does_not_hide_a_changed_note() {
    let mut it = notes().await;
    let (old, new) = (it.it.signing.key(), Signing::with_version(&it.it.server, 2));
    let mut notes = Vec::new();
    // In the middle, so that a note without its key comes first, whichever way they are read.
    for program in [new.program(), it.it.signing.program(), new.program()] {
        let both = Keys::from([(1, old.clone()), (2, new.key())]);
        let pool = it.it.server.pool(APP).await;
        it.it.issuer = Arc::new(Issuer::new(pool, both, program, producer()).await.unwrap());
        notes.push(it.credit(&[(1, "0.5", "10.01")]).await.unwrap());
    }
    // The signature of a key that isn't here. One of a key that is here would be a change.
    let pool = it.it.server.pool(APP).await;
    let only_old = Keys::from([(1, old)]);
    let issuer = Issuer::new(pool, only_old, it.it.signing.program(), producer()).await;
    it.it.issuer = Arc::new(issuer.unwrap());
    let result = it.cancel(it.invoice.id).await;
    assert!(
        matches!(result, Err(IssueError::UnknownKey(2))),
        "{result:?}"
    );
    let changed = notes[1].id;
    it.it
        .tamper(&format!(
            "update documents set customer_name = 'Outro' where id = '{changed}'"
        ))
        .await;
    let result = it.cancel(it.invoice.id).await;
    assert!(matches!(result, Err(IssueError::Stopped)), "{result:?}");
}

/// Despacho n.º 8632/2014, 3.4.3. Once someone confirms a clock that is behind, the last document of
/// the company can be older than others.
#[tokio::test]
async fn a_note_is_not_issued_before_its_invoice() {
    let mut it = notes().await;
    let first = it.invoice.clone();
    it.invoice = it.it.issue().await;
    // As if the clock had been an hour ahead for the first one, and then it was corrected.
    it.it
        .tamper("update documents set saved_at = saved_at + interval '1 hour' where number = 1")
        .await;
    let mut ahead = Document {
        saved_at: first.saved_at + 3600,
        ..first
    };
    it.it.replace(&mut ahead).await;
    it.credit(&[(1, "0.5", "10.01")]).await.unwrap();
    it.invoice = ahead;
    let draft = it.draft(it.credit, &[(1, "0.5", "10.01")]).await;
    let result = it.it.try_issue(draft).await;
    assert!(matches!(
        result,
        Err(IssueError::NeedsConfirmation { warnings, .. }) if warnings == [Warning::ClockBehind]
    ));
    let confirmed = [Warning::ClockBehind];
    let note = it.it.try_issue_confirming(draft, &confirmed).await.unwrap();
    assert_eq!(note.document_number, "NC N/2");
}

/// Despacho n.º 8632/2014, 3.3.8. Otherwise SAF-T could say that an invoice was cancelled while its
/// note still counted.
#[tokio::test]
async fn nothing_comes_before_the_cancellation_of_a_note() {
    let mut it = notes().await;
    let note = it.credit(&EVERYTHING).await.unwrap();
    it.cancel_an_hour_ahead(note.id).await;
    let result = it.cancel(it.invoice.id).await;
    let behind = [Warning::ClockBehind];
    assert!(matches!(
        result,
        Err(IssueError::NeedsConfirmation { warnings, .. }) if warnings == behind
    ));
    let draft = it.draft(it.credit, &EVERYTHING).await;
    let result = it.it.try_issue(draft).await;
    assert!(matches!(
        result,
        Err(IssueError::NeedsConfirmation { warnings, .. }) if warnings == behind
    ));
    let request = CancelRequest {
        confirmed: &behind,
        ..it.it.company.cancel_request(it.invoice.id, "Engano")
    };
    it.it.issuer.cancel(request).await.unwrap();
    assert_eq!(it.verify().await, Vec::<String>::new());
}

/// The notes say whether an invoice can be cancelled, and that can't be undone.
#[tokio::test]
async fn an_invoice_with_changed_notes_is_not_cancelled() {
    let mut it = notes().await;
    let forged = "insert into cancellations
        select company_id, id, 'chefe', system_entry_date, saved_at, 'Engano', sha256('')
        from documents where document_number = 'NC N/1'";
    for change in [
        forged,
        "update document_lines set quantity = 0.01 where corrects_line is not null",
    ] {
        it.it.company = Company::another(&it.it.server, 2).await;
        it.credit = it.it.company.add_series(&mut it.it.app, "NC", "N").await;
        it.invoice = it.it.issue().await;
        it.credit(&[(1, "0.5", "10.01")]).await.unwrap();
        it.it.tamper(change).await;
        let result = it.cancel(it.invoice.id).await;
        assert!(matches!(result, Err(IssueError::Stopped)), "{change}");
        assert!(it.it.is_stopped().await);
    }
}

/// Everything there is to know about a note is in its hash.
#[tokio::test]
async fn a_changed_note_stops_the_company() {
    let mut it = notes().await;
    let first = it.invoice.clone();
    let second = it.it.issue().await;
    for change in [
        "corrects_document_number = 'FT A/2'".to_string(),
        format!("corrects_document_id = '{}'", second.id),
        "correction_reason = 'Outro'".to_string(),
        "corrects_line = 2".to_string(),
        "units_returned = false".to_string(),
        "corrects_document_id = null, corrects_document_number = null, corrects_line = null,
             correction_reason = null, units_returned = null"
            .to_string(),
    ] {
        it.invoice = first.clone();
        let note = it.credit(&[(1, "0.1", "10.01")]).await.unwrap();
        let undo = format!(
            "update document_lines set corrects_document_id = '{}', corrects_document_number = 'FT A/1',
                 correction_reason = 'Devolução', corrects_line = 1, units_returned = true
             where document_id = '{}'",
            first.id, note.id
        );
        it.it
            .tamper(&format!(
                "update document_lines set {change} where document_id = '{}'",
                note.id
            ))
            .await;
        let problems = it.verify().await;
        let name = note.document_number;
        let expected = format!("{name}: the content isn't the one that was issued");
        assert_eq!(problems, [expected], "{change}");
        assert!(it.it.is_stopped().await);
        it.it.tamper(&undo).await;
        let mut owner = it.it.server.connect(OWNER).await;
        let close = "update integrity_failures set closed_at = now(), report = 'Relatório' where closed_at is null";
        it.it.company.run(&mut owner, close).await.unwrap();
        assert_eq!(it.verify().await, Vec::<String>::new());
    }
}

/// What the application would get if it called the function by itself, and the owner of the tables
/// if they wrote it directly.
#[tokio::test]
async fn the_database_refuses_notes_out_of_place() {
    let mut it = notes().await;
    let other_invoice = it.it.issue().await;
    let note = it.credit(&[(1, "0.5", "10.01")]).await.unwrap();
    let draft = it.draft(it.credit, &[(1, "0.5", "10.01")]).await;
    let next = Document {
        id: draft,
        number: 2,
        document_number: "NC N/2".into(),
        atcud: "NCN000000-2".into(),
        ..note.clone()
    };
    let with = |change: &dyn Fn(&mut Document)| {
        let mut note = next.clone();
        change(&mut note);
        note
    };
    let cases = [
        (
            with(&|it| it.lines[0].quantity = "1.01".into()),
            "more than what's left of the invoice",
        ),
        (
            with(&|it| it.lines[0].quantity = "0".into()),
            "needs a quantity",
        ),
        (
            with(&|it| it.lines[0].unit_price = "10.02".into()),
            "the price is higher than in the invoice",
        ),
        (
            with(&|it| {
                it.taxes[0].base = "100.05".into();
                it.net = "100.05".into();
                it.gross = "101.20".into();
            }),
            "doesn't take what the ones before it left",
        ),
        (
            with(&|it| {
                it.taxes[0].vat = "24.00".into();
                it.vat = "24.00".into();
                it.gross = "29.01".into();
            }),
            "the total is more than what's left of the invoice",
        ),
        (
            with(&|it| it.taxes[0].vat_percent = "6".into()),
            "the total is more than what's left of the invoice",
        ),
        // The totals are what is signed, so the VAT rates have to add up to them.
        (
            with(&|it| it.taxes = Vec::new()),
            "the VAT rates don't add up to the total",
        ),
        (
            with(&|it| it.taxes[0].vat = "0.01".into()),
            "the VAT rates don't add up to the total",
        ),
        (
            with(&|it| it.date = "2020-01-01".into()),
            "older than its invoice",
        ),
        (
            with(&|it| it.customer_nif = "999999990".into()),
            "isn't the one in the invoice",
        ),
        (
            with(&|it| it.customer_address = "Outra".into()),
            "isn't the one in the invoice",
        ),
        (
            with(&|it| it.lines[0].vat_percent = "6".into()),
            "isn't the one in the invoice",
        ),
        (
            with(&|it| it.lines[0].unit = "dia".into()),
            "isn't the one in the invoice",
        ),
        (
            with(&|it| it.lines[0].corrects_document_number = Some("FT A/9".into())),
            "isn't the one in the invoice",
        ),
        (
            with(&|it| {
                let mut line = it.lines[0].clone();
                line.line_number = 2;
                line.corrects_document_id = Some(other_invoice.id);
                line.corrects_document_number = Some("FT A/2".into());
                it.lines.push(line);
            }),
            "one invoice",
        ),
        (
            with(&|it| {
                let line = &mut it.lines[0];
                line.corrects_document_id = None;
                line.corrects_document_number = None;
                line.corrects_line = None;
                line.correction_reason = None;
                line.units_returned = None;
            }),
            "every line",
        ),
        (
            with(&|it| it.lines[0].correction_reason = Some(" ".into())),
            "corrections_say_why",
        ),
        (
            with(&|it| it.lines[0].correction_reason = None),
            "corrections_are_complete",
        ),
        (
            with(&|it| it.lines[0].units_returned = None),
            "corrections_are_complete",
        ),
        (
            with(&|it| it.lines[0].corrects_line = Some(9)),
            "foreign key",
        ),
    ];
    let mut owner = it.it.server.connect(OWNER).await;
    for (document, reason) in cases {
        let saved = it.it.save(&document, 0).await;
        let refused = matches!(&saved, Err(why) if why.contains(reason));
        assert!(refused, "expected {reason}, got {saved:?}");
        let sql = common::saving(&document, 0, &it.it.signing);
        let error = it.it.company.run(&mut owner, &sql).await.unwrap_err();
        assert!(message(error).contains(reason), "{reason}");
    }
    // A sale that says it corrects something.
    let sale = Document {
        series_id: it.it.company.series[0],
        number: 3,
        document_number: "FT A/3".into(),
        atcud: "AAAAAAAA-3".into(),
        ..next.clone()
    };
    let error = it.it.save(&sale, 0).await.unwrap_err();
    assert!(error.contains("doesn't correct"), "{error}");
    // A cancelled invoice, even if the application didn't notice.
    it.cancel(note.id).await.unwrap();
    it.cancel(it.invoice.id).await.unwrap();
    let error = it.it.save(&next, 0).await.unwrap_err();
    assert!(error.contains("cancelled"), "{error}");
    it.invoice = other_invoice.clone();
    let good = with(&|note| {
        note.lines[0].corrects_document_id = Some(other_invoice.id);
        note.lines[0].corrects_document_number = Some("FT A/2".into());
    });
    it.it.save(&good, 0).await.unwrap();
    // And an invoice with a note, whatever the account.
    let cancel = format!(
        "insert into cancellations select company_id, '{}', user_code, system_entry_date, saved_at,
             reason, content_hash from cancellations limit 1",
        other_invoice.id
    );
    let error = it
        .it
        .company
        .run_as(&it.it.company.chefe, &mut owner, &cancel)
        .await
        .unwrap_err();
    assert_eq!(message(error), "the document has notes that still count");
}

/// Issues or gives up, but never leaves because someone else was faster.
async fn insist(issuer: &Issuer, company: &Company, draft: Uuid) -> Result<Document, IssueError> {
    loop {
        match company.issue(issuer, draft).await {
            Err(IssueError::DraftChanged | IssueError::Busy) => {
                sleep(Duration::from_millis(2)).await;
            }
            result => return result,
        }
    }
}

/// How much of the first line of an invoice is credited, and whether it was cancelled.
async fn credited(it: &mut Notes) -> (Decimal, bool) {
    let sql = format!(
        "select (select coalesce(sum(l.quantity), 0)::text from document_lines l
             where l.corrects_document_id = '{0}' and l.document_id not in
                 (select document_id from cancellations))
             || ' ' || exists (select from cancellations where document_id = '{0}')",
        it.invoice.id
    );
    let answer: String = it.it.company.get(&mut it.it.app, &sql).await;
    let (quantity, cancelled) = answer.split_once(' ').unwrap();
    (parse_decimal(quantity).unwrap(), cancelled == "true")
}

/// Many notes over the same invoice, in several series, which don't wait for each other.
#[tokio::test(flavor = "multi_thread")]
async fn many_notes_at_once_never_pass_the_invoice() {
    let mut it = notes().await;
    let mut series = vec![it.credit];
    for code in ["P", "Q", "R"] {
        let id = it.it.company.add_series(&mut it.it.app, "NC", code).await;
        series.push(id);
    }
    let mut tasks = JoinSet::new();
    // Only 15 of these fit in 1.50.
    for number in 0..40 {
        let draft = it.draft(series[number % 4], &[(1, "0.1", "10.01")]).await;
        let (issuer, company) = (Arc::clone(&it.it.issuer), it.it.company.clone());
        tasks.spawn(async move { insist(&issuer, &company, draft).await });
    }
    let results = tasks.join_all().await;
    let done = results.iter().filter(|result| result.is_ok()).count();
    assert_eq!(done, 15);
    for result in results.iter().filter(|result| result.is_err()) {
        assert!(
            refused(result, CorrectionError::TooMuchQuantity),
            "{:?}",
            result.as_ref().err()
        );
    }
    assert_eq!(credited(&mut it).await, (Decimal::new(15, 1), false));
    // 1.001 each, and 15.015 together. Each one counted with the ones that were there when it got the invoice.
    assert_eq!(it.left().await, ["23: 90.00 + 20.70"]);
    assert_eq!(it.verify().await, Vec::<String>::new());
    assert_intact(&it.it.server, &it.it.signing, 16).await;
}

/// Some credit an invoice while others cancel the notes and the invoice.
#[tokio::test(flavor = "multi_thread")]
async fn notes_and_cancellations_at_once_never_disagree() {
    let mut it = notes().await;
    let other = it.it.company.add_series(&mut it.it.app, "NC", "P").await;
    let mut issued = 1;
    // The first round cancels before any note, and the last one after all of them. In the others,
    // whoever gets there first wins.
    for round in 0..12 {
        it.invoice = it.it.issue().await;
        issued += 1;
        let invoice = it.invoice.id;
        if round == 0 {
            it.cancel(invoice).await.unwrap();
        }
        let mut tasks = JoinSet::new();
        for number in 0..4 {
            let series = if number % 2 == 0 { it.credit } else { other };
            let draft = it.draft(series, &[(1, "0.75", "10.01")]).await;
            let (issuer, company) = (Arc::clone(&it.it.issuer), it.it.company.clone());
            tasks.spawn(async move {
                let result = insist(&issuer, &company, draft).await;
                let Ok(note) = result else {
                    assert!(matches!(result, Err(IssueError::CannotCorrect(_))));
                    return 0;
                };
                if number == 0 {
                    company.cancel(&issuer, note.id, "Engano").await.unwrap();
                }
                1
            });
        }
        if round < 11 {
            let (issuer, company) = (Arc::clone(&it.it.issuer), it.it.company.clone());
            tasks.spawn(async move {
                sleep(Duration::from_millis(round * 3)).await;
                match company.cancel(&issuer, invoice, "Engano").await {
                    Ok(_) | Err(IssueError::HasCorrections) => 0,
                    Err(error) => panic!("{error}"),
                }
            });
        }
        issued += tasks.join_all().await.iter().sum::<i64>();
        let (quantity, is_cancelled) = credited(&mut it).await;
        assert!(quantity <= Decimal::new(15, 1));
        assert!(!is_cancelled || quantity.is_zero(), "{quantity}");
        match round {
            0 => assert!(is_cancelled),
            11 => {
                let result = it.cancel(invoice).await;
                assert!(matches!(result, Err(IssueError::HasCorrections)));
            }
            _ => {}
        }
    }
    assert_eq!(it.verify().await, Vec::<String>::new());
    assert_intact(&it.it.server, &it.it.signing, issued).await;
}

/// Each note reads its invoice and the other notes of that invoice, and nothing else.
#[tokio::test]
async fn a_company_never_corrects_the_invoice_of_another() {
    let mut it = notes().await;
    let note = it.credit(&[(1, "0.5", "10.01")]).await.unwrap();
    let mut app = it.it.server.connect(APP).await;
    let other = Company::another(&it.it.server, 1).await;
    let series = other.add_series(&mut app, "NC", "N").await;
    let mine = other.draft(&mut app).await;
    let forged = Document {
        company_id: other.id,
        id: mine,
        series_id: series,
        ..note
    };
    let error = other
        .run(&mut app, &common::saving(&forged, 0, &it.it.signing))
        .await;
    assert!(message(error.unwrap_err()).contains("foreign key"));
}

const TO_REDUCED: (u16, &str, &str, &str) = (1, "RED", "6", "");
const TO_NORMAL: (u16, &str, &str, &str) = (1, "NOR", "23", "");
const TO_REVERSE_CHARGE: (u16, &str, &str, &str) = (1, "ISE", "0", "M31");

/// Ofício-Circulado n.º 25131/2026, points 23 and 25, and examples 8 to 11.
#[tokio::test]
async fn corrects_only_the_vat() {
    let mut it = notes().await;
    let (credit, debit) = (it.credit, it.debit);
    for (charged, series, due, vat, left) in [
        (
            ("NOR", "23"),
            credit,
            TO_REDUCED,
            "170.00",
            "6: 1000.00 + 60.00",
        ),
        (
            ("RED", "6"),
            debit,
            TO_NORMAL,
            "170.00",
            "23: 1000.00 + 230.00",
        ),
        (
            ("ISE", "0"),
            debit,
            TO_NORMAL,
            "230.00",
            "23: 1000.00 + 230.00",
        ),
        (
            ("NOR", "23"),
            credit,
            TO_REVERSE_CHARGE,
            "230.00",
            "0: 1000.00 + 0.00",
        ),
    ] {
        it.invoice_of(&[("10", "100", charged.0, charged.1)]).await;
        let note = it.correct_vat(series, &[due]).await.unwrap();
        assert_eq!([&note.net, &note.vat, &note.gross], ["0.00", vat, vat]);
        let line = &note.lines[0];
        // What changes in the invoice (Código do IVA, article 36(6)): both rates and both amounts.
        assert_eq!(line.charged_vat_category.as_deref(), Some(charged.0));
        assert_eq!(line.charged_vat_percent.as_deref(), Some(charged.1));
        assert_eq!([&line.vat_category, &line.vat_percent], [due.1, due.2]);
        assert_eq!(line.vat_base.as_deref(), Some("1000.00"));
        assert_eq!(line.exemption_code.as_deref().unwrap_or(""), due.3);
        assert_eq!([&line.quantity, &line.unit_price], ["10", "0"]);
        assert_eq!(line.units_returned, Some(false));
        assert_eq!(it.left().await, [left]);
        // As it comes from the database.
        assert!(it.it.try_issue(note.id).await.unwrap() == note);
    }
    // Example 8: the document has to say why there is no VAT.
    let reverse = it.it.company.get::<String>(
        &mut it.it.app,
        "select exemption_mention from document_lines where exemption_code = 'M31'",
    );
    assert_eq!(reverse.await, "IVA - autoliquidação");
    assert_eq!(it.verify().await, Vec::<String>::new());
}

/// The invoice still says 23%, but only 60 euros of VAT are left in it.
#[tokio::test]
async fn returns_after_a_correction_go_at_the_right_rate() {
    let mut it = notes().await;
    it.invoice_of(&[("10", "100", "NOR", "23")]).await;
    it.correct_vat(it.credit, &[TO_REDUCED]).await.unwrap();
    let half = it.credit(&[(1, "5", "100")]).await.unwrap();
    assert_eq!([&half.net, &half.vat], ["500.00", "30.00"]);
    assert_eq!(half.lines[0].vat_percent, "6");
    assert_eq!(it.left().await, ["6: 500.00 + 30.00"]);
    it.credit(&[(1, "5", "100")]).await.unwrap();
    assert_eq!(it.left().await, Vec::<String>::new());
    let result = it.discount(&[(1, "1", "1")]).await;
    assert!(refused(&result, CorrectionError::AlreadyCredited));

    // The other way around, only what the customer kept is corrected.
    it.invoice_of(&[("10", "100", "NOR", "23")]).await;
    let half = it.credit(&[(1, "5", "100")]).await.unwrap();
    assert_eq!(half.vat, "115.00");
    let note = it.correct_vat(it.credit, &[TO_REDUCED]).await.unwrap();
    assert_eq!([&note.lines[0].quantity, &note.vat], ["5", "85.00"]);
    assert_eq!(it.left().await, ["6: 500.00 + 30.00"]);
    it.credit(&[(1, "5", "100")]).await.unwrap();
    assert_eq!(it.left().await, Vec::<String>::new());

    // To exempt, the return also has the new reason.
    it.invoice_of(&[("10", "100", "NOR", "23")]).await;
    it.correct_vat(it.credit, &[TO_REVERSE_CHARGE])
        .await
        .unwrap();
    let returned = it.credit(&[(1, "10", "100")]).await.unwrap();
    assert_eq!([&returned.net, &returned.vat], ["1000.00", "0.00"]);
    let line = &returned.lines[0];
    assert_eq!(line.exemption_code.as_deref(), Some("M31"));
    let mention = line.exemption_mention.as_deref();
    assert_eq!(mention, Some("IVA - autoliquidação"));
    assert_eq!(it.verify().await, Vec::<String>::new());
}

/// What was missing in the price also goes at the right rate.
#[tokio::test]
async fn a_debit_note_after_a_correction_has_the_right_rate() {
    let mut it = notes().await;
    it.invoice_of(&[("10", "100", "NOR", "23")]).await;
    it.correct_vat(it.credit, &[TO_REDUCED]).await.unwrap();
    let more = it.debit(&[(1, "10", "10")]).await.unwrap();
    assert_eq!([&more.net, &more.vat], ["100.00", "6.00"]);
    // Its rate would stay wrong, and a note can't correct another (docs/duvidas-at.md, 7.3).
    let result = it.correct_vat(it.debit, &[TO_NORMAL]).await;
    assert!(refused(&result, CorrectionError::DebitedBefore));
    it.cancel(more.id).await.unwrap();
    it.correct_vat(it.debit, &[TO_NORMAL]).await.unwrap();
    assert_eq!(it.left().await, ["23: 1000.00 + 230.00"]);
}

#[tokio::test]
async fn the_same_line_can_be_corrected_twice() {
    let mut it = notes().await;
    it.invoice_of(&[("10", "100", "NOR", "23")]).await;
    it.correct_vat(it.credit, &[TO_REDUCED]).await.unwrap();
    let second = it.correct_vat(it.debit, &[(1, "INT", "13", "")]).await;
    let second = second.unwrap();
    assert_eq!(second.vat, "70.00");
    assert_eq!(second.lines[0].charged_vat_percent.as_deref(), Some("6"));
    assert_eq!(second.lines[0].corrects_after, Some(vec!["NC N/1".into()]));
    // Back to where it was, which leaves two corrections that end in different rates.
    it.correct_vat(it.debit, &[TO_NORMAL]).await.unwrap();
    assert_eq!(it.left().await, ["23: 1000.00 + 230.00"]);
    let back = it.credit(&[(1, "10", "100")]).await.unwrap();
    assert!(back.taxes == it.invoice.taxes);
    assert_eq!(it.verify().await, Vec::<String>::new());
}

/// Two lines at 23%, and only one should be at 6%.
#[tokio::test]
async fn corrects_one_of_the_lines_of_a_rate() {
    let mut it = notes().await;
    let lines = [("3", "0.335", "NOR", "23"), ("1", "10.15", "NOR", "23")];
    it.invoice_of(&lines).await;
    // 11.155 x 23% = 2.56565.
    assert_eq!([&it.invoice.net, &it.invoice.vat], ["11.155", "2.56565"]);
    it.correct_vat(it.credit, &[(2, "RED", "6", "")])
        .await
        .unwrap();
    // 10.15 x 6% = 0.609, and 1.005 x 23% = 0.23115 is what the other one needs.
    assert_eq!(it.left().await, ["6: 10.15 + 0.609", "23: 1.005 + 0.23115"]);
    // The last one at 23% takes everything that is left there.
    it.correct_vat(it.credit, &[TO_REDUCED]).await.unwrap();
    assert_eq!(it.left().await, ["6: 11.155 + 0.6693"]);
    // Each line can still come back whole.
    it.credit(&[(1, "3", "0.335")]).await.unwrap();
    it.credit(&[(2, "1", "10.15")]).await.unwrap();
    assert_eq!(it.left().await, Vec::<String>::new());

    // In a single note it's the same.
    it.invoice_of(&lines).await;
    let both = [(2, "RED", "6", ""), TO_REDUCED];
    let note = it.correct_vat(it.credit, &both).await.unwrap();
    assert_eq!(note.vat, "1.89635");
    assert_eq!(it.left().await, ["6: 11.155 + 0.6693"]);
}

/// Half a cent in each rate can't leave a cent that no return fits in.
#[tokio::test]
async fn what_was_corrected_can_always_come_back_whole() {
    let mut it = notes().await;
    for price in ["10.15", "0.335", "1.005", "33.333", "0.09", "7.777"] {
        it.invoice_of(&[("1", price, "NOR", "23")]).await;
        it.correct_vat(it.credit, &[TO_REDUCED]).await.unwrap();
        let back = it.credit(&[(1, "1", price)]).await;
        assert!(back.is_ok(), "{price}: {:?}", back.err());
        assert_eq!(it.left().await, Vec::<String>::new(), "{price}");
    }
}

/// The engine rounds the VAT of a return once for each rate, and not line by line.
#[tokio::test]
async fn several_lines_can_come_back_together_after_a_correction() {
    let mut it = notes().await;
    let (first, second) = (TO_REDUCED, (2, "RED", "6", ""));
    let everything = [(1, "1", "1.24"), (2, "1", "1.24")];
    for other in ["NOR", "RED"] {
        let percent = if other == "NOR" { "23" } else { "6" };
        let lines = [("1", "1.24", "NOR", "23"), ("1", "1.24", other, percent)];
        // Both are corrected, in one note or in two, or the other one stays as it was.
        let mut ways = vec![vec![vec![first]]];
        if other == "NOR" {
            ways.push(vec![vec![first, second]]);
            ways.push(vec![vec![first], vec![second]]);
        }
        for way in ways {
            for together in [true, false] {
                it.invoice_of(&lines).await;
                for note in &way {
                    it.correct_vat(it.credit, note).await.unwrap();
                }
                if together {
                    it.credit(&everything).await.unwrap();
                } else {
                    // The one that wasn't corrected first.
                    let last = it.credit(&everything[1..]).await;
                    assert!(last.is_ok(), "{other} {way:?}: {:?}", last.err());
                }
            }
        }
    }
    // 2.48 x 6% = 0.1488.
    it.invoice_of(&[("1", "1.24", "NOR", "23"), ("1", "1.24", "NOR", "23")])
        .await;
    it.correct_vat(it.credit, &[first, second]).await.unwrap();
    assert_eq!(it.left().await, ["6: 2.48 + 0.1488"]);
}

/// With prices in cents, what is left at each rate is what a single note takes to give everything back.
/// The numbers come from a fixed sequence, so a failure happens again.
#[tokio::test]
async fn whatever_was_corrected_the_rest_fits_in_one_note() {
    let mut it = notes().await;
    let mut state = 27_122_026_u64;
    let mut random = |limit: usize| {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1);
        usize::try_from(state >> 33).unwrap() % limit
    };
    let rates = [("NOR", "23"), ("INT", "13"), ("RED", "6")];
    let mut corrected = 0;
    for _ in 0..30 {
        let prices: Vec<_> = (0..2 + random(4))
            .map(|_| format!("{}.{:02}", random(9), 30 + random(70)))
            .collect();
        let lines: Vec<_> = prices
            .iter()
            .map(|price| {
                let (category, percent) = rates[random(3)];
                ("1", price.as_str(), category, percent)
            })
            .collect();
        it.invoice_of(&lines).await;
        for _ in 0..4 {
            // Several lines to any rates, in an order that isn't the one of the invoice.
            let mut wanted = Vec::new();
            for line in (1..=u16::try_from(lines.len()).unwrap()).rev() {
                if random(2) == 0 {
                    let (category, percent) = rates[random(3)];
                    wanted.push((line, category, percent, ""));
                }
            }
            for series in [it.credit, it.debit] {
                let result = it.correct_vat(series, &wanted).await;
                corrected += i32::from(result.is_ok());
            }
            wanted.truncate(1);
            for series in [it.credit, it.debit] {
                let result = it.correct_vat(series, &wanted).await;
                corrected += i32::from(result.is_ok());
            }
        }
        let everything: Vec<_> = (1..)
            .zip(&prices)
            .map(|(line, it)| (line, "1", &**it))
            .collect();
        if random(2) == 0 {
            let one = random(prices.len());
            let result = it.credit(&everything[one..=one]).await;
            assert!(result.is_ok(), "{lines:?} {one}: {:?}", result.err());
        } else {
            let result = it.credit(&everything).await;
            assert!(result.is_ok(), "{lines:?}: {:?}", result.err());
            assert_eq!(it.left().await, Vec::<String>::new());
        }
    }
    assert!(corrected > 40, "{corrected}");
}

/// Each line rounds its VAT, and the last one can't be left with all the difference.
#[tokio::test]
async fn corrects_an_invoice_with_many_cheap_lines() {
    let mut it = notes().await;
    for (price, charged, series, due, left) in [
        (
            "0.33",
            ("NOR", "23"),
            it.credit,
            ("RED", "6"),
            "6: 6.60 + 0.396",
        ),
        (
            "0.24",
            ("RED", "6"),
            it.debit,
            ("NOR", "23"),
            "23: 4.80 + 1.104",
        ),
    ] {
        it.invoice_of(&[("1", price, charged.0, charged.1); 20])
            .await;
        let lines: Vec<_> = (1..=20).map(|line| (line, due.0, due.1, "")).collect();
        let note = it.correct_vat(series, &lines).await;
        assert!(note.is_ok(), "{price}: {:?}", note.err());
        assert_eq!(it.left().await, [left]);
        let lines: Vec<_> = (1..=20).map(|line| (line, "1", price)).collect();
        it.credit(&lines).await.unwrap();
        assert_eq!(it.left().await, Vec::<String>::new());
    }
}

/// The correction doesn't take the cents of the line that stays.
#[tokio::test]
async fn a_correction_leaves_what_the_other_lines_need() {
    let mut it = notes().await;
    let lines = [("10", "1.33", "NOR", "23"), ("1", "10.80", "NOR", "23")];
    for (returned, corrected, back, left) in [
        // The first note took 0.0009 less than its unit, for the total.
        (1, 1, (2, "1", "10.80"), "23: 10.8009000001 + 2.484"),
        (9, 2, (1, "1", "1.33"), "23: 1.33 + 0.3059"),
    ] {
        it.invoice_of(&lines).await;
        for _ in 0..returned {
            it.credit(&[(1, "1", "1.33")]).await.unwrap();
        }
        let due = [(corrected, "RED", "6", "")];
        it.correct_vat(it.credit, &due).await.unwrap();
        assert_eq!(it.left().await[1], left);
        let result = it.credit(&[back]).await;
        assert!(result.is_ok(), "{returned}: {:?}", result.err());
    }
}

/// The last line of the rate takes everything that is left. By itself, 1.32 would have 0.30 of VAT.
#[tokio::test]
async fn a_correction_leaves_no_cents_at_the_old_rate() {
    let mut it = notes().await;
    it.invoice_of(&[("10", "1.32", "NOR", "23")]).await;
    for _ in 0..9 {
        it.credit(&[(1, "1", "1.32")]).await.unwrap();
    }
    assert_eq!(it.left().await, ["23: 1.3186 + 0.3036"]);
    let note = it.correct_vat(it.credit, &[TO_REDUCED]).await.unwrap();
    assert_eq!(note.vat, "0.2244");
    assert_eq!(it.left().await, ["6: 1.3186 + 0.0792"]);
}

/// An invoice from before the ten decimal places has its VAT in cents, and its lines share them: no line takes the VAT
/// of the ones that stay, none goes the other way, and together they correct what the whole invoice needs.
#[tokio::test]
async fn the_lines_of_an_older_invoice_share_its_cents_of_vat() {
    let mut it = notes().await;
    let mut admin = it.it.server.connect(ADMIN).await;
    let without_triggers = "set session_replication_role = replica;
        alter table documents drop constraint documents_are_exact";
    admin.execute(without_triggers).await.unwrap();
    let cases = [
        // 1.52 at 22% are 0.3344. The other line needs its 0.22, and only 0.11 are left for this one.
        ("22", ["0.52", "1"], "0.33", "13", 1, "0.11 to 0.0676"),
        // The first one had nothing, so nothing goes up in a note that gives VAT back. 1.01 at 22% are 0.2222.
        (
            "23",
            ["0.01", "1"],
            "0.23",
            "22",
            2,
            "0.00 to 0.00, 0.23 to 0.2222",
        ),
        // 2.88 at 4% are 0.1152. The first one could only go down to what it had, and the second one makes up for it.
        (
            "6",
            ["0.08", "2.80"],
            "0.17",
            "4",
            2,
            "0.002 to 0.002, 0.168 to 0.1132",
        ),
        // 2.57 at 23% are 0.5911. Here it's the second one that can't, and the first one that makes up for it.
        (
            "22",
            ["2.50", "0.07"],
            "0.57",
            "23",
            2,
            "0.55 to 0.5711, 0.02 to 0.02",
        ),
    ];
    let company = it.it.company.clone();
    // All of them first, because nothing else is issued after someone changes one.
    let mut invoices = Vec::new();
    for (charged, prices, ..) in cases {
        it.invoice_of(&prices.map(|price| ("1", price, "NOR", charged)))
            .await;
        invoices.push(it.invoice.id);
    }
    for ((charged, prices, vat, due, corrected, expected), invoice) in
        cases.into_iter().zip(invoices)
    {
        let older = format!(
            "update documents set vat = {vat}, gross = net + {vat}, exact_amounts = null,
                 taxes = jsonb_build_array(taxes -> 0 || '{{\"vat\": \"{vat}\"}}')
             where id = '{invoice}'"
        );
        assert_eq!(company.run(&mut admin, &older).await.unwrap(), 1);
        let lines: Vec<_> = (1..=corrected)
            .map(|line| {
                format!(r#"{{"line": {line}, "vat_category": "NOR", "vat_percent": {due}}}"#)
            })
            .collect();
        let shared = format!(
            "select string_agg(charged_vat || ' to ' || due_vat, ', ' order by line)
             from (
                 select line, as_money(charged_vat) as charged_vat, as_money(due_vat) as due_vat
                 from vat_to_correct('{invoice}', null, '[{}]')
             ) v",
            lines.join(",")
        );
        let shared: String = company.get(&mut it.it.app, &shared).await;
        assert_eq!(shared, expected, "{prices:?} from {charged}% to {due}%");
    }
}

/// And its base. 0.334 and 1 were 1.33, and the line that stays needs its 1.00.
#[tokio::test]
async fn the_lines_of_an_older_invoice_share_its_base() {
    let mut it = notes().await;
    let mut admin = it.it.server.connect(ADMIN).await;
    let without_triggers = "set session_replication_role = replica;
        alter table documents drop constraint documents_are_exact";
    admin.execute(without_triggers).await.unwrap();
    it.invoice_of(&["0.334", "1"].map(|price| ("1", price, "NOR", "23")))
        .await;
    let (company, invoice) = (it.it.company.clone(), it.invoice.id);
    let older = format!(
        "update documents set net = 1.33, vat = 0.31, gross = 1.64, exact_amounts = null,
             taxes = jsonb_build_array(taxes -> 0 || '{{\"base\": \"1.33\", \"vat\": \"0.31\"}}')
         where id = '{invoice}'"
    );
    assert_eq!(company.run(&mut admin, &older).await.unwrap(), 1);
    let base = format!(
        "select as_money(vat_base)::text
         from vat_to_correct('{invoice}', null, '[{{\"line\": 1, \"vat_category\": \"RED\", \"vat_percent\": 6}}]')"
    );
    let base: String = company.get(&mut it.it.app, &base).await;
    assert_eq!(base, "0.33");
}

/// Ofício-Circulado n.º 25131/2026, point 25. Together they are 11 cents short, but the rounding leaves
/// one of the lines without any.
#[tokio::test]
async fn corrects_lines_that_do_not_change_a_cent() {
    let mut it = notes().await;
    let all: Vec<_> = (1..=10).map(|line| (line, "NOR", "23", "")).collect();
    let everything: Vec<_> = (1..=10).map(|line| (line, "1", "1.10")).collect();
    it.invoice_of(&[("1", "1.10", "NOR", "22"); 10]).await;
    assert_eq!(it.invoice.vat, "2.42");
    let note = it.correct_vat(it.debit, &all).await.unwrap();
    assert_eq!(note.vat, "0.11");
    // 0.011 in each one.
    let of = |it: &open_fatura_servidor::DocumentLine| (it.charged_vat.clone(), it.due_vat.clone());
    let each = (Some("0.242".into()), Some("0.253".into()));
    assert!(note.lines.iter().all(|line| of(line) == each));
    assert_eq!(it.left().await, ["23: 11.00 + 2.53"]);
    it.credit(&everything).await.unwrap();
    assert_eq!(it.left().await, Vec::<String>::new());
    // Some at a time, and the other way around.
    it.invoice_of(&[("1", "1.10", "NOR", "23"); 10]).await;
    let all: Vec<_> = (1..=10).map(|line| (line, "NOR", "22", "")).collect();
    for part in all.chunks(5) {
        it.correct_vat(it.credit, part).await.unwrap();
    }
    assert_eq!(it.left().await, ["22: 11.00 + 2.42"]);
    // Half a cent in each.
    it.invoice_of(&[("1", "0.50", "NOR", "23"); 10]).await;
    let note = it.correct_vat(it.credit, &all).await.unwrap();
    assert_eq!(note.vat, "0.05");
    assert_eq!(it.left().await, ["22: 5.00 + 1.10"]);
    // Fifteen of 0.07 euros go from 0.231 to 0.2415 of VAT, or the other way around.
    for (charged, series, due, left) in [
        ("22", it.debit, "23", "23: 1.05 + 0.2415"),
        ("23", it.credit, "22", "22: 1.05 + 0.231"),
    ] {
        it.invoice_of(&[("1", "0.07", "NOR", charged); 15]).await;
        let all: Vec<_> = (1..=15).map(|line| (line, "NOR", due, "")).collect();
        let note = it.correct_vat(series, &all).await.unwrap();
        assert_eq!(note.vat, "0.0105", "{charged}");
        assert_eq!(note.gross, "0.01", "{charged}");
        assert_eq!(it.left().await, [left]);
        let everything: Vec<_> = (1..=15).map(|line| (line, "1", "0.07")).collect();
        it.credit(&everything).await.unwrap();
        assert_eq!(it.left().await, Vec::<String>::new());
    }
    // Each line takes the difference that it makes in its rate, to the last of the ten decimal places. By itself, each
    // of these has 0.0600000000 of VAT, and together they have one more.
    let long = ("1", "1.0000000008", "NOR", "23");
    for together in [2, 1] {
        it.invoice_of(&[long; 2]).await;
        for part in [TO_REDUCED, (2, "RED", "6", "")].chunks(together) {
            it.correct_vat(it.credit, part).await.unwrap();
        }
        assert_eq!(it.left().await, ["6: 2.0000000016 + 0.1200000001"]);
    }
    // But one where nothing is left isn't corrected with the others.
    it.invoice_of(&[("1", "10", "NOR", "23"); 2]).await;
    it.credit(&[(2, "1", "10")]).await.unwrap();
    let both = [TO_REDUCED, (2, "RED", "6", "")];
    let result = it.correct_vat(it.credit, &both).await;
    assert!(refused(&result, CorrectionError::ChangesNothing));
}

/// Less than a cent is still something to correct, next to other lines.
#[tokio::test]
async fn corrects_lines_worth_less_than_a_cent() {
    let mut it = notes().await;
    it.invoice_of(&[("1", "100", "NOR", "23"), ("1", "0.004", "NOR", "23")])
        .await;
    let both = [TO_REDUCED, (2, "RED", "6", "")];
    let note = it.correct_vat(it.credit, &both).await.unwrap();
    assert_eq!(note.vat, "17.00068");
    assert_eq!(it.left().await, ["6: 100.004 + 6.00024"]);
    // 0.40 euros, with 0.092 of VAT that should be 0.024.
    it.invoice_of(&[("1", "0.004", "NOR", "23"); 100]).await;
    let all: Vec<_> = (1..=100).map(|line| (line, "RED", "6", "")).collect();
    let note = it.correct_vat(it.credit, &all).await.unwrap();
    assert_eq!(note.vat, "0.068");
    assert_eq!(it.left().await, ["6: 0.40 + 0.024"]);
}

/// One line goes into the rate that another leaves, in any order.
#[tokio::test]
async fn lines_can_take_the_place_of_others() {
    let mut it = notes().await;
    let (into, out) = ((1, "INT", "13", ""), (2, "RED", "6", ""));
    for order in [[into, out], [out, into]] {
        it.invoice_of(&[("1", "10.80", "NOR", "23"), ("1", "10.80", "INT", "13")])
            .await;
        let note = it.correct_vat(it.credit, &order).await.unwrap();
        // 10.80 at 23%, 13% and 6% are 2.484, 1.404 and 0.648.
        assert_eq!(note.vat, "1.836");
        assert_eq!(it.left().await, ["6: 10.80 + 0.648", "13: 10.80 + 1.404"]);
    }
    // What comes in doesn't change what goes out. 0.57 at 13% and 0.02 at 23% are 0.0741 and 0.0046.
    let (into, out) = ((1, "INT", "13", ""), (2, "NOR", "23", ""));
    for order in [[into, out], [out, into]] {
        it.invoice_of(&[("1", "0.57", "RED", "6"), ("1", "0.02", "INT", "13")])
            .await;
        assert_eq!(it.invoice.vat, "0.0368");
        let note = it.correct_vat(it.debit, &order).await.unwrap();
        assert_eq!(note.vat, "0.0419");
        assert_eq!(it.left().await, ["13: 0.57 + 0.0741", "23: 0.02 + 0.0046"]);
    }
}

/// The rate depends on the order of the notes, so their dates can't say otherwise. If not, a return
/// of January could use a correction of February.
#[tokio::test]
async fn notes_around_a_correction_have_their_dates_in_order() {
    let mut it = notes().await;
    let january = "update drafts set date = '2026-01-10'";
    // The first series already has an invoice of today.
    let draft = it.it.company.draft_in(&mut it.it.app, 1).await;
    it.run(january).await;
    it.invoice = it.it.try_issue(draft).await.unwrap();
    let first = it.draft(it.credit, &[(1, "0.5", "10.01")]).await;
    it.run("update drafts set date = '2026-01-20'").await;
    it.it.try_issue(first).await.unwrap();
    // It counts with the return, which is of the 20th.
    let debit = it.debit;
    let other = it.it.company.add_series(&mut it.it.app, "NC", "O").await;
    let correction = it.vat_draft(other, &[TO_REDUCED]).await;
    it.run("update drafts set date = '2026-01-19'").await;
    let result = it.it.try_issue(correction).await;
    assert!(refused(&result, CorrectionError::BeforeOtherNotes));
    it.run("update drafts set date = '2026-02-02'").await;
    it.it.try_issue(correction).await.unwrap();
    // The series of the first one still takes January, and the one of debit notes has none.
    for series in [it.credit, debit] {
        let late = it.draft(series, &[(1, "0.5", "1")]).await;
        it.run("update drafts set date = '2026-01-31'").await;
        let result = it.it.try_issue(late).await;
        assert!(refused(&result, CorrectionError::BeforeOtherNotes));
        it.run("update drafts set date = '2026-02-02'").await;
        it.it.try_issue(late).await.unwrap();
    }
}

/// Whoever chose a line that isn't there has to be able to see the draft and fix it.
#[tokio::test]
async fn a_correction_of_a_line_that_does_not_exist_can_be_fixed() {
    let mut it = notes().await;
    let Company { id, ana, .. } = it.it.company.clone();
    let draft = it.vat_draft(it.credit, &[(9, "RED", "6", "")]).await;
    let seen = it.it.issuer.draft(id, &ana, draft).await.unwrap();
    assert!(seen.lines[0].vat_correction.is_none());
    assert!(invalid(&it.it.try_issue(draft).await, "References"));
    it.run("update draft_lines set corrects_line = 1").await;
    assert!(it.it.try_issue(draft).await.is_ok());
    // Nor without an invoice.
    let draft = it.vat_draft(it.credit, &[TO_REDUCED]).await;
    it.run("update drafts set corrects_document_id = null")
        .await;
    assert!(it.it.issuer.draft(id, &ana, draft).await.is_ok());
    let result = it.it.try_issue(draft).await;
    assert!(matches!(result, Err(IssueError::Invalid(_))));
}

/// Nine units came back one by one, and together they have the VAT of one note (docs/duvidas-at.md, 7.1).
#[tokio::test]
async fn a_correction_leaves_the_right_vat_after_the_rounding_of_returns() {
    let mut it = notes().await;
    it.invoice_of(&[("10", "1.33", "NOR", "23")]).await;
    for _ in 0..9 {
        it.credit(&[(1, "1", "1.33")]).await.unwrap();
    }
    assert_eq!(it.left().await, ["23: 1.3309000001 + 0.3059"]);
    let note = it.correct_vat(it.credit, &[TO_REDUCED]).await.unwrap();
    assert_eq!(note.vat, "0.2261");
    assert_eq!(it.left().await, ["6: 1.3309000001 + 0.0798"]);
    it.credit(&[(1, "1", "1.33")]).await.unwrap();
    assert_eq!(it.left().await, Vec::<String>::new());
}

/// The units came back for less than they cost, and what's left has the wrong rate.
#[tokio::test]
async fn corrects_value_that_was_left_without_units() {
    let mut it = notes().await;
    it.invoice_of(&[("10", "100", "RED", "6")]).await;
    it.credit(&[(1, "10", "90")]).await.unwrap();
    let note = it.correct_vat(it.debit, &[TO_NORMAL]).await.unwrap();
    assert_eq!([&note.lines[0].quantity, &note.vat], ["10", "17.00"]);
    assert_eq!(it.left().await, ["23: 100.00 + 23.00"]);
}

#[tokio::test]
async fn a_correction_of_vat_changes_the_rate() {
    let mut it = notes().await;
    let (credit, debit) = (it.credit, it.debit);
    it.invoice_of(&[("10", "100", "NOR", "23"), ("1", "50", "NOR", "23")])
        .await;
    for (series, lines, reason) in [
        (credit, &[TO_NORMAL][..], CorrectionError::SameRate),
        // Too much VAT is given back, and too little is charged.
        (debit, &[TO_REDUCED], CorrectionError::OtherKindOfNote),
        (
            credit,
            &[TO_REDUCED, (2, "NOR", "24", "")],
            CorrectionError::OtherKindOfNote,
        ),
        // One line twice.
        (
            credit,
            &[TO_REDUCED, (1, "INT", "13", "")],
            CorrectionError::OnlyVat,
        ),
    ] {
        let result = it.correct_vat(series, lines).await;
        assert!(refused(&result, reason), "{lines:?}: {:?}", result.err());
    }
    // A return next to it.
    let draft = it.vat_draft(credit, &[TO_REDUCED]).await;
    it.run(&format!(
        "insert into draft_lines (company_id, draft_id, line_number, corrects_line, quantity,
                 unit_price, units_returned)
             select company_id, id, 2, 2, 1, 50, true from drafts where id = '{draft}'"
    ))
    .await;
    let result = it.it.try_issue(draft).await;
    assert!(refused(&result, CorrectionError::OnlyVat));
    // Without a rate, or without the reason there is no VAT (3.2.6).
    for (change, field) in [
        ("vat_category = null", "TaxCode"),
        ("vat_percent = null", "TaxPercentage"),
        ("vat_category = 'ISE', vat_percent = 0", "TaxExemptionCode"),
        // M26 had ended when the invoice was issued.
        (
            "vat_category = 'ISE', vat_percent = 0, exemption_code = 'M26'",
            "TaxExemptionCode",
        ),
    ] {
        let draft = it.vat_draft(credit, &[TO_REDUCED]).await;
        it.run(&format!(
            "update draft_lines set {change} where draft_id = '{draft}'"
        ))
        .await;
        let result = it.it.try_issue(draft).await;
        assert!(invalid(&result, field), "{change}: {:?}", result.err());
    }
    // Nothing is left, or so little that the VAT is the same.
    it.credit(&[(2, "1", "50")]).await.unwrap();
    let result = it.correct_vat(credit, &[(2, "RED", "6", "")]).await;
    assert!(refused(&result, CorrectionError::ChangesNothing));
    it.invoice_of(&[("1", "0.01", "NOR", "23")]).await;
    let result = it.correct_vat(credit, &[TO_REDUCED]).await;
    assert!(refused(&result, CorrectionError::ChangesNothing));
    it.cancel(it.invoice.id).await.unwrap();
    it.invoice_of(&[("10", "100", "NOR", "23")]).await;
    it.cancel(it.invoice.id).await.unwrap();
    let result = it.correct_vat(credit, &[TO_REDUCED]).await;
    assert!(refused(&result, CorrectionError::Cancelled));
}

/// Ofício-Circulado n.º 25131/2026, points 59 to 61: a final consumer already paid the VAT that is
/// missing, unless the price was agreed or announced without it.
#[tokio::test]
async fn a_final_consumer_is_not_charged_vat_that_was_in_the_price() {
    let mut it = notes().await;
    let draft = it.it.company.draft(&mut it.it.app).await;
    it.run(
        "update drafts set customer_id = null, final_consumer = true;
         update draft_lines set vat_category = 'RED', vat_percent = 6",
    )
    .await;
    it.invoice = it.it.try_issue(draft).await.unwrap();
    let draft = it.vat_draft(it.debit, &[TO_NORMAL]).await;
    let result = it.it.try_issue(draft).await;
    assert!(refused(&result, CorrectionError::VatInPrice));
    it.run("update drafts set price_without_vat = true").await;
    assert!(it.it.try_issue(draft).await.is_ok());
    let log = "select count(*) from audit_log
        where action = 'confirmed that the price had no VAT' and user_code = 'ana'";
    assert_eq!(it.it.company.get::<i64>(&mut it.it.app, log).await, 1);
    // Giving it back needs no such thing, and neither does a customer with a NIF.
    it.correct_vat(it.credit, &[TO_REDUCED]).await.unwrap();
    it.invoice_of(&[("1", "100", "RED", "6")]).await;
    it.correct_vat(it.debit, &[TO_NORMAL]).await.unwrap();
    assert_eq!(it.it.company.get::<i64>(&mut it.it.app, log).await, 1);
}

/// 3.3.8, for notes that depend on each other: what was issued after a correction counts with it, and
/// it counts with what came before.
#[tokio::test]
async fn notes_around_a_correction_are_cancelled_from_the_last() {
    let mut it = notes().await;
    it.invoice_of(&[("10", "100", "NOR", "23")]).await;
    let mut all = vec![it.credit(&[(1, "2", "100")]).await.unwrap().id];
    let corrected = it.correct_vat(it.credit, &[TO_REDUCED]).await.unwrap();
    all.push(corrected.id);
    all.push(it.credit(&[(1, "3", "100")]).await.unwrap().id);
    all.push(it.correct_vat(it.debit, &[TO_NORMAL]).await.unwrap().id);
    while let Some(last) = all.pop() {
        for earlier in &all {
            let result = it.cancel(*earlier).await;
            assert!(matches!(result, Err(IssueError::HasLaterNotes)));
        }
        it.cancel(last).await.unwrap();
    }
    assert_eq!(it.left().await, ["23: 1000.00 + 230.00"]);
    // Without corrections, the order doesn't matter.
    let first = it.credit(&[(1, "2", "100")]).await.unwrap().id;
    it.credit(&[(1, "3", "100")]).await.unwrap();
    it.cancel(first).await.unwrap();
    assert_eq!(it.verify().await, Vec::<String>::new());
}

/// The debit note was a mistake, and cancelling it is the only way to undo it.
#[tokio::test]
async fn a_debit_note_on_another_line_can_be_cancelled() {
    let mut it = notes().await;
    for debit_first in [true, false] {
        it.invoice_of(&[("10", "100", "NOR", "23"), ("1", "50", "NOR", "23")])
            .await;
        let mut debit = None;
        if debit_first {
            debit = Some(it.debit(&[(2, "1", "10")]).await.unwrap().id);
        }
        let corrected = it.correct_vat(it.credit, &[TO_REDUCED]).await.unwrap().id;
        if !debit_first {
            debit = Some(it.debit(&[(2, "1", "10")]).await.unwrap().id);
            // The correction doesn't have to wait for it either.
            it.cancel(corrected).await.unwrap();
        }
        it.cancel(debit.unwrap()).await.unwrap();
        // This one has the rate of the correction.
        let corrected = it
            .correct_vat(it.credit, &[(2, "RED", "6", "")])
            .await
            .unwrap()
            .id;
        let debit = it.debit(&[(2, "1", "10")]).await.unwrap().id;
        let result = it.cancel(corrected).await;
        assert!(matches!(result, Err(IssueError::HasLaterNotes)));
        it.cancel(debit).await.unwrap();
        it.cancel(corrected).await.unwrap();
    }
    assert_eq!(it.verify().await, Vec::<String>::new());
}

/// Despacho n.º 8632/2014, 3.3.8. The correction counted with the return, so it goes first.
#[tokio::test]
async fn nothing_comes_before_the_cancellation_of_a_later_note() {
    let mut it = notes().await;
    let returned = it.credit(&[(1, "1", "10.01")]).await.unwrap().id;
    let corrected = it.correct_vat(it.credit, &[TO_REDUCED]).await.unwrap().id;
    it.cancel_an_hour_ahead(corrected).await;
    let result = it.cancel(returned).await;
    let behind = [Warning::ClockBehind];
    assert!(matches!(
        result,
        Err(IssueError::NeedsConfirmation { warnings, .. }) if warnings == behind
    ));
    let request = CancelRequest {
        confirmed: &behind,
        ..it.it.company.cancel_request(returned, "Engano")
    };
    it.it.issuer.cancel(request).await.unwrap();
    assert_eq!(it.verify().await, Vec::<String>::new());
}

/// Whoever issues has seen the two rates, the amounts and the notes there were.
#[tokio::test]
async fn a_draft_shows_the_vat_it_would_correct() {
    let mut it = notes().await;
    let Company { id, ana, .. } = it.it.company.clone();
    it.invoice_of(&[("10", "100", "NOR", "23")]).await;
    let draft = it.vat_draft(it.credit, &[TO_REDUCED]).await;
    let issuer = Arc::clone(&it.it.issuer);
    let seen = issuer.draft(id, &ana, draft).await.unwrap();
    let vat = seen.lines[0].vat_correction.as_ref().unwrap();
    assert_eq!([&vat.charged_vat, &vat.due_vat], ["230.00", "60.00"]);
    it.credit(&[(1, "5", "100")]).await.unwrap();
    let old = seen.fingerprint();
    let result = issuer.issue(it.it.company.request(draft, &old)).await;
    assert!(matches!(result, Err(IssueError::DraftChanged)));
    let seen = issuer.draft(id, &ana, draft).await.unwrap();
    let vat = seen.lines[0].vat_correction.as_ref().unwrap();
    assert_eq!([&vat.charged_vat, &vat.due_vat], ["115.00", "30.00"]);
    it.it.try_issue(draft).await.unwrap();
    // The next one sees what is left, and the rate it has now.
    let next = it.draft(it.credit, &[(1, "1", "100")]).await;
    let seen = issuer.draft(id, &ana, next).await.unwrap();
    let left = &seen.corrects.as_ref().unwrap().left;
    assert_eq!(left.len(), 1);
    let left = [&left[0].vat_percent, &left[0].base, &left[0].vat];
    assert_eq!(left, ["6", "500.00", "30.00"]);
    assert_eq!(seen.lines[0].vat_percent.as_deref(), Some("6"));
}

/// What the application would get if it called the function by itself, and the owner of the tables if
/// they wrote it directly.
#[tokio::test]
async fn the_database_refuses_corrections_of_vat_out_of_place() {
    let mut it = notes().await;
    it.invoice_of(&[("10", "100", "NOR", "23"), ("1", "50", "NOR", "23")])
        .await;
    it.credit(&[(1, "5", "100")]).await.unwrap();
    let both = [TO_REDUCED, (2, "RED", "6", "")];
    let first = it.correct_vat(it.credit, &both).await.unwrap();
    it.cancel(first.id).await.unwrap();
    let draft = it.vat_draft(it.credit, &both).await;
    let next = Document {
        id: draft,
        number: 3,
        document_number: "NC N/3".into(),
        atcud: "NCN000000-3".into(),
        ..first
    };
    let with = |change: &dyn Fn(&mut Document)| {
        let mut note = next.clone();
        change(&mut note);
        note
    };
    // The total is right in all of them.
    let amounts = "isn't the one that is left to correct";
    let cases = [
        (
            with(&|it| {
                it.lines[0].charged_vat = Some("116.00".into());
                it.lines[0].due_vat = Some("31.00".into());
            }),
            amounts,
        ),
        (
            with(&|it| it.lines[0].vat_base = Some("501.00".into())),
            amounts,
        ),
        (with(&|it| it.lines[0].quantity = "10".into()), amounts),
        (
            with(&|it| it.lines[0].charged_vat_percent = Some("22".into())),
            amounts,
        ),
        (
            with(&|it| it.lines[0].charged_vat_category = Some("INT".into())),
            amounts,
        ),
        (
            with(&|it| {
                for amount in [&mut it.taxes[0].vat, &mut it.vat, &mut it.gross] {
                    *amount = "90.00".into();
                }
            }),
            amounts,
        ),
        (
            with(&|it| {
                it.taxes[0].base = "1.00".into();
                it.net = "1.00".into();
                it.gross = "94.50".into();
            }),
            amounts,
        ),
        (
            with(&|it| it.lines[0].corrects_after = Some(Vec::new())),
            "which ones came before",
        ),
        // The one that was cancelled.
        (
            with(&|it| it.lines[1].corrects_after = Some(vec!["NC N/1".into(), "NC N/2".into()])),
            "which ones came before",
        ),
        (
            with(&|it| it.lines[0].corrects_after = None),
            "vat_corrections_are_complete",
        ),
        (
            with(&|it| it.lines[1].corrects_line = Some(1)),
            "each line once",
        ),
        (
            with(&|it| {
                let line = &mut it.lines[1];
                line.vat_category = "NOR".into();
                line.vat_percent = "23".into();
                line.charged_vat_category = None;
                line.charged_vat_percent = None;
                line.vat_base = None;
                line.charged_vat = None;
                line.due_vat = None;
                line.corrects_after = None;
            }),
            "nothing else",
        ),
        (
            with(&|it| it.lines[0].vat_percent = "23".into()),
            "already has",
        ),
        (
            with(&|it| it.lines[0].vat_percent = "24".into()),
            "too much VAT goes in a credit note",
        ),
        (
            with(&|it| {
                for line in &mut it.lines {
                    line.due_vat = line.charged_vat.clone();
                }
            }),
            "doesn't change anything",
        ),
        (
            with(&|it| it.lines[0].tax_region = "PT-AC".into()),
            "isn't the one in the invoice",
        ),
        (
            with(&|it| it.lines[0].unit_price = "1".into()),
            "vat_corrections_have_no_price",
        ),
        (
            with(&|it| it.lines[0].units_returned = Some(true)),
            "vat_corrections_have_no_price",
        ),
        (
            with(&|it| it.lines[0].vat_base = None),
            "vat_corrections_are_complete",
        ),
    ];
    let mut owner = it.it.server.connect(OWNER).await;
    for (document, reason) in cases {
        let saved = it.it.save(&document, 0).await;
        let refused = matches!(&saved, Err(why) if why.contains(reason));
        assert!(refused, "expected {reason}, got {saved:?}");
        let sql = common::saving(&document, 0, &it.it.signing);
        let error = it.it.company.run(&mut owner, &sql).await.unwrap_err();
        assert!(message(error).contains(reason), "{reason}");
    }
    // An invoice can't have one of these lines, and a draft of one has no amounts.
    for (change, reason) in [
        (
            "insert into draft_lines (company_id, draft_id, line_number, corrects_vat)
                 select company_id, id, 9, true from drafts limit 1",
            "vat_corrections_have_no_amounts",
        ),
        (
            "update draft_lines set unit_price = 1 where corrects_vat",
            "vat_corrections_have_no_amounts",
        ),
        (
            "update draft_lines set product_id = (select id from products) where corrects_vat",
            "product_comes_from_the_invoice",
        ),
    ] {
        let result = it.it.company.run(&mut it.it.app, change).await;
        assert!(message(result.unwrap_err()).contains(reason), "{change}");
    }
    it.it.save(&next, 0).await.unwrap();
    // The order of the cancellations too, whatever the account.
    let earlier: Uuid = it
        .it
        .company
        .get(
            &mut it.it.app,
            "select id from documents where document_number = 'NC N/1'",
        )
        .await;
    let cancel = format!(
        "insert into cancellations select company_id, '{earlier}', user_code, system_entry_date,
             saved_at, reason, content_hash from cancellations limit 1"
    );
    let error = it
        .it
        .company
        .run_as(&it.it.company.chefe, &mut owner, &cancel)
        .await
        .unwrap_err();
    let expected = "there are later notes that depend on this one";
    assert_eq!(message(error), expected);
}

/// Everything there is to know about a correction is in its hash, and so is what the others need from
/// it.
#[tokio::test]
async fn a_changed_correction_of_vat_stops_the_company() {
    let mut it = notes().await;
    for change in [
        "charged_vat_category = 'INT'",
        "charged_vat_percent = 13",
        "vat_base = 1",
        "charged_vat = 1",
        "due_vat = 1",
        "corrects_after = '{}'",
        "charged_vat_category = null, charged_vat_percent = null, vat_base = null,
             charged_vat = null, due_vat = null, corrects_after = null",
    ] {
        it.it.company = Company::another(&it.it.server, 2).await;
        it.credit = it.it.company.add_series(&mut it.it.app, "NC", "N").await;
        it.invoice_of(&[("10", "100", "NOR", "23")]).await;
        let earlier = it.credit(&[(1, "1", "100")]).await.unwrap();
        it.correct_vat(it.credit, &[TO_REDUCED]).await.unwrap();
        // With an empty list, this one would look as if nothing depended on it.
        it.it
            .tamper(&format!(
                "update document_lines set {change} where charged_vat_percent is not null"
            ))
            .await;
        let result = it.cancel(earlier.id).await;
        assert!(matches!(result, Err(IssueError::Stopped)), "{change}");
        assert!(it.it.is_stopped().await);
        let problem = "NC N/2: the content isn't the one that was issued";
        assert_eq!(it.verify().await, [problem], "{change}");
    }
}

/// What was charged and given back, according to the documents and not to the functions that the
/// database uses. The debit notes that change the price don't count (docs/duvidas-at.md, 7.3).
async fn balance(it: &mut Notes) -> String {
    let sql = format!(
        "select trim_scale(sum(net))::text || ' + ' || trim_scale(sum(vat))::text from (
             select net, vat from documents where id = '{0}'
             union all
             select case when n.document_number like 'NC %' then -n.net else n.net end,
                 case when n.document_number like 'NC %' then -n.vat else n.vat end
             from documents n
             where n.id not in (select document_id from cancellations) and exists (
                 select from document_lines l
                 where l.document_id = n.id and l.corrects_document_id = '{0}'
                     and (n.document_number like 'NC %' or l.charged_vat_percent is not null)
             )
         ) t",
        it.invoice.id
    );
    it.it.company.get(&mut it.it.app, &sql).await
}

/// Whether `credited_so_far`, which reads the rates of all the lines at once, has the ones that `current_tax`
/// gives for each line, and leaves the same as `remaining_taxes`.
async fn same_rates(it: &mut Notes) -> bool {
    let sql = format!(
        "select not exists (
             (select o.tax_region, t.vat_category, trim_scale(t.vat_percent)
              from document_lines o cross join lateral current_tax('{0}', o.line_number, null) t
              where o.document_id = '{0}')
             except select tax_region, vat_category, vat_percent from credited_so_far('{0}', null)
         ) and (select count(*) from credited_so_far('{0}', null)) = (
             select count(distinct (o.tax_region, t.vat_category, trim_scale(t.vat_percent)))
             from document_lines o cross join lateral current_tax('{0}', o.line_number, null) t
             where o.document_id = '{0}'
         ) and not exists (
             select from credited_so_far('{0}', null) c
                 left join remaining_taxes('{0}', null) r
                     using (tax_region, vat_category, vat_percent)
             where (c.base_left, c.vat_left) is distinct from (r.base, r.vat)
         )",
        it.invoice.id
    );
    it.it.company.get(&mut it.it.app, &sql).await
}

/// The same as [`balance`], from what later notes can use. Also whether any of it is negative. A base can be, by
/// about a cent, because each note moves its own for the total (docs/duvidas-at.md, 7.1).
async fn balance_left(it: &mut Notes) -> (String, bool) {
    let sql = format!(
        "select trim_scale(sum(base))::text || ' + ' || trim_scale(sum(vat))::text || ' '
             || bool_or(base < -0.02 or vat < 0)
         from remaining_taxes('{}', null)",
        it.invoice.id
    );
    let answer: String = it.it.company.get(&mut it.it.app, &sql).await;
    let (total, negative) = answer.rsplit_once(' ').unwrap();
    (total.to_string(), negative == "true")
}

/// Returns, discounts, corrections and cancellations in any order. The numbers come from a fixed
/// sequence, so a failure happens again.
#[tokio::test]
async fn whatever_the_order_nothing_is_lost() {
    let mut it = notes().await;
    let mut state = 20_261_227_u64;
    let mut random = |limit: usize| {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1);
        usize::try_from(state >> 33).unwrap() % limit
    };
    let rates = [
        ("NOR", "23", ""),
        ("INT", "13", ""),
        ("RED", "6", ""),
        ("ISE", "0", "M07"),
    ];
    let (mut issued, mut corrected) = (0, 0);
    for _ in 0..6 {
        let mut lines = Vec::new();
        for _ in 0..3 {
            let (category, percent, _) = rates[random(4)];
            let price = format!("{}.{:03}", random(40), random(1000));
            lines.push((["1", "3", "10"][random(3)], price, category, percent));
        }
        let lines: Vec<_> = lines.iter().map(|it| (it.0, &*it.1, it.2, it.3)).collect();
        it.invoice_of(&lines).await;
        let mut notes: Vec<Uuid> = Vec::new();
        for step in 0..22 {
            let line = u16::try_from(random(3) + 1).unwrap();
            let price = lines[usize::from(line) - 1].1;
            let quantity = ["1", "0.5", "2"][random(3)];
            let result = match random(7) {
                0 | 1 => it.credit(&[(line, quantity, price)]).await,
                // It adds to the line, and takes nothing.
                6 => it.debit(&[(line, quantity, "0.013")]).await,
                2 => it.discount(&[(line, quantity, "0.017")]).await,
                3 if !notes.is_empty() => {
                    let note = notes[random(notes.len())];
                    match it.cancel(note).await {
                        Ok(()) => notes.retain(|it| *it != note),
                        Err(IssueError::HasLaterNotes) => {}
                        Err(error) => panic!("{error}"),
                    }
                    continue;
                }
                _ => {
                    let (category, percent, reason) = rates[random(4)];
                    let due = [(line, category, percent, reason)];
                    let mut result = it.correct_vat(it.credit, &due).await;
                    if refused(&result, CorrectionError::OtherKindOfNote) {
                        result = it.correct_vat(it.debit, &due).await;
                    }
                    corrected += i32::from(result.is_ok());
                    result
                }
            };
            match result {
                Ok(note) => {
                    issued += 1;
                    notes.push(note.id);
                }
                Err(IssueError::CannotCorrect(_)) => {}
                Err(error) => panic!("{error}"),
            }
            assert!(same_rates(&mut it).await, "step {step}");
            let (left, negative) = balance_left(&mut it).await;
            assert!(!negative, "step {step}: {left}");
            assert_eq!(left, balance(&mut it).await, "step {step}");
        }
        // Whatever came before, what is left goes in one note.
        if let Some(last) = it.credit_the_rest().await {
            assert_eq!(it.left().await, Vec::<String>::new());
            notes.push(last.id);
        }
        // Without the notes, from the last to the first, the invoice is whole again.
        while let Some(last) = notes.pop() {
            it.cancel(last).await.unwrap();
        }
        let [net, vat] = [&it.invoice.net, &it.invoice.vat].map(|it| {
            let amount = open_fatura_motor::parse_decimal(it).unwrap();
            amount.normalize()
        });
        let whole = format!("{net} + {vat}");
        assert_eq!(balance_left(&mut it).await.0, whole);
    }
    assert!(issued > 40 && corrected > 15, "{issued} {corrected}");
    assert_eq!(it.verify().await, Vec::<String>::new());
}

/// Several people correct the same line, return units and cancel, all at once.
#[tokio::test(flavor = "multi_thread")]
async fn corrections_of_vat_at_once_never_pass_the_invoice() {
    let mut it = notes().await;
    let other = it.it.company.add_series(&mut it.it.app, "NC", "P").await;
    for _ in 0..4 {
        it.invoice_of(&[("10", "100", "NOR", "23")]).await;
        let mut tasks = JoinSet::new();
        for number in 0..12 {
            let series = if number % 2 == 0 { it.credit } else { other };
            let draft = match number % 3 {
                0 => it.vat_draft(series, &[TO_REDUCED]).await,
                _ => it.draft(series, &[(1, "2", "100")]).await,
            };
            let (issuer, company) = (Arc::clone(&it.it.issuer), it.it.company.clone());
            tasks.spawn(async move {
                let note = insist(&issuer, &company, draft).await;
                if number == 1 {
                    let cancelled = match &note {
                        Ok(note) => company.cancel(&issuer, note.id, "Engano").await,
                        Err(_) => return note,
                    };
                    let refused = matches!(cancelled, Err(IssueError::HasLaterNotes));
                    assert!(refused || cancelled.is_ok(), "{:?}", cancelled.err());
                }
                note
            });
        }
        let results = tasks.join_all().await;
        for result in &results {
            assert!(
                matches!(result, Ok(_) | Err(IssueError::CannotCorrect(_))),
                "{:?}",
                result.as_ref().err()
            );
        }
        let is_correction = |it: &&Document| it.lines[0].charged_vat.is_some();
        let done = results.iter().filter_map(|it| it.as_ref().ok());
        assert!(done.filter(is_correction).count() <= 1);
        let (left, negative) = balance_left(&mut it).await;
        assert!(!negative, "{left}");
        assert_eq!(left, balance(&mut it).await);
    }
    assert_eq!(it.verify().await, Vec::<String>::new());
}
