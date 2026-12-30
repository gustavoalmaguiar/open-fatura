// SPDX-License-Identifier: AGPL-3.0-or-later
//! What was already received for a sale that is still a draft.
#![allow(clippy::unwrap_used)]

mod common;

use common::{ADMIN, APP, Company, IssueAsSeen, Setup, producer, setup};
use open_fatura_servidor::{
    CorrectionContent, CustomerChoice, Document, DocumentWarning, DraftCheck, DraftContent,
    DraftError, DraftPayment, DraftWithholding, FieldProblem, IssueError, Issuer, Keys,
    LineContent, Owed, Paid, ReceiptContent, ReceiptContentLine, ReceiptContentPayment,
    ReceiptProblemCode, SaveDraft, SavedDraft, ShownDocument,
};
use sqlx::{AssertSqlSafe, Connection, Executor};
use uuid::Uuid;

fn text(value: &str) -> Option<String> {
    Some(value.to_string())
}

/// One line of 100 euros, with 23 of VAT.
fn content(company: &Company, series: Uuid, paid: Paid) -> DraftContent {
    DraftContent {
        series_id: series,
        date: None,
        customer: CustomerChoice::Record(company.customer),
        corrects: None,
        lines: vec![LineContent {
            product_id: Some(company.product),
            quantity: text("1"),
            unit_price: text("100"),
            discount_percent: text("0"),
            tax_region: text("PT"),
            vat_category: text("NOR"),
            vat_percent: text("23"),
            ..LineContent::default()
        }],
        paid,
    }
}

fn payment(mechanism: &str, amount: Option<&str>) -> DraftPayment {
    DraftPayment {
        mechanism: text(mechanism),
        amount: amount.map(Into::into),
        date: None,
    }
}

/// 60 by card, 40 in cash and 23 that the customer kept.
fn all_of_it() -> Paid {
    Paid {
        payments: vec![payment("CD", Some("60")), payment("NU", Some("40"))],
        withholdings: vec![DraftWithholding {
            kind: text("IRS"),
            description: text("Artigo 101.º, n.º 1, alínea b), do Código do IRS"),
            amount: text("23"),
        }],
        waives_withholding: true,
    }
}

async fn save(
    it: &Setup,
    draft: Uuid,
    revision: Option<i64>,
    content: &DraftContent,
) -> Result<SavedDraft, DraftError> {
    let request = SaveDraft {
        company: it.company.id,
        session: &it.company.ana,
        draft,
        revision,
        content,
    };
    it.issuer.save_draft(request).await
}

async fn check(it: &Setup, draft: Uuid) -> DraftCheck {
    let (company, session) = (it.company.id, &it.company.ana);
    it.issuer
        .check_draft(company, session, draft)
        .await
        .unwrap()
}

fn told(problems: &[FieldProblem]) -> Vec<(&'static str, &'static str)> {
    let told = |it: &FieldProblem| (it.code.code(), it.field.unwrap_or_default());
    problems.iter().map(told).collect()
}

#[tokio::test]
async fn a_draft_keeps_what_was_received() {
    let mut it = setup().await;
    let (draft, series) = (Uuid::now_v7(), it.company.series[0]);
    let plain = content(&it.company, series, Paid::default());
    save(&it, draft, None, &plain).await.unwrap();
    let without = check(&it, draft).await.draft.shown;
    let as_json = serde_json::to_value(&without).unwrap();
    // Drafts from before this have the same fingerprint.
    assert!(as_json.get("paid").is_none(), "{as_json}");

    let paid = content(&it.company, series, all_of_it());
    let saved = save(&it, draft, Some(1), &paid).await.unwrap();
    assert_eq!(saved.content, paid);
    let shown = check(&it, draft).await.draft.shown;
    assert_eq!(shown.paid, all_of_it());
    assert_ne!(shown.fingerprint(), without.fingerprint());
    // The same person asks again, because the answer got lost.
    assert_eq!(save(&it, draft, Some(1), &paid).await.unwrap(), saved);

    // Everything in it can change what someone saw.
    let mut seen = vec![without.fingerprint(), shown.fingerprint()];
    let mut revision = 2;
    for change in [
        |paid: &mut Paid| paid.waives_withholding = false,
        |paid: &mut Paid| paid.payments[0].mechanism = text("CC"),
        |paid: &mut Paid| paid.payments[0].amount = None,
        |paid: &mut Paid| paid.payments[1].date = text("2026-12-01"),
        |paid: &mut Paid| paid.payments.reverse(),
        |paid: &mut Paid| paid.withholdings[0].kind = text("IRC"),
        |paid: &mut Paid| paid.withholdings[0].description = text("outra"),
        |paid: &mut Paid| paid.withholdings[0].amount = text("1.5"),
        |paid: &mut Paid| paid.withholdings.clear(),
        // Someone is still writing.
        |paid: &mut Paid| paid.payments.push(DraftPayment::default()),
    ] {
        let mut other = paid.clone();
        change(&mut other.paid);
        let saved = save(&it, draft, Some(revision), &other).await.unwrap();
        revision = saved.revision;
        assert_eq!(saved.content, other);
        let fingerprint = check(&it, draft).await.draft.shown.fingerprint();
        assert!(!seen.contains(&fingerprint), "{:?}", other.paid);
        seen.push(fingerprint);
    }

    let count = "select (select count(*) from draft_payments) +
        (select count(*) from draft_withholdings)";
    assert_eq!(it.company.get::<i64>(&mut it.app, count).await, 4);
    let session = &it.company.ana;
    let delete = it
        .issuer
        .delete_draft(it.company.id, session, draft, revision);
    delete.await.unwrap();
    assert_eq!(it.company.get::<i64>(&mut it.app, count).await, 0);
}

#[tokio::test]
async fn what_the_database_cannot_keep_is_told() {
    let it = setup().await;
    let wrong = Paid {
        payments: vec![
            payment("N\0", Some("abc")),
            DraftPayment {
                date: text("2026-02-30"),
                ..payment("NU", Some("007.10"))
            },
        ],
        withholdings: vec![DraftWithholding {
            kind: text("\0"),
            description: text("\0"),
            amount: text("NaN"),
        }],
        waives_withholding: false,
    };
    let series = it.company.series[0];
    let result = save(
        &it,
        Uuid::now_v7(),
        None,
        &content(&it.company, series, wrong),
    )
    .await;
    let Err(DraftError::Invalid(problems)) = result else {
        panic!("{result:?}");
    };
    let fields: Vec<_> = told(&problems)
        .into_iter()
        .map(|(_, field)| field)
        .collect();
    assert_eq!(
        fields,
        [
            "payments.mechanism",
            "payments.amount",
            "payments.date",
            "withholdings.kind",
            "withholdings.description",
            "withholdings.amount"
        ]
    );
    let too_many = Paid {
        payments: vec![DraftPayment::default(); 2001],
        withholdings: vec![DraftWithholding::default(); 2001],
        waives_withholding: false,
    };
    let result = save(
        &it,
        Uuid::now_v7(),
        None,
        &content(&it.company, series, too_many),
    )
    .await;
    let Err(DraftError::Invalid(problems)) = result else {
        panic!("{result:?}");
    };
    let expected = ["payments", "withholdings"].map(|field| ("too_many_lines", field));
    assert_eq!(told(&problems), expected);
}

/// Whoever says at the end that everything was paid only changes the series.
#[tokio::test]
async fn a_draft_moves_between_an_invoice_and_an_invoice_receipt() {
    let mut it = setup().await;
    let receipts = it.company.add_series(&mut it.app, "FR", "R").await;
    let (draft, invoices) = (Uuid::now_v7(), it.company.series[0]);
    let mut content = content(&it.company, receipts, all_of_it());
    save(&it, draft, None, &content).await.unwrap();
    let checked = check(&it, draft).await;
    assert_eq!(checked.totals.unwrap().gross, "123.00");
    assert_eq!(told(&checked.problems), []);

    // It was only a part, so it's an invoice after all.
    content.paid.payments.pop();
    save(&it, draft, Some(1), &content).await.unwrap();
    let checked = check(&it, draft).await;
    assert!(told(&checked.problems).contains(&("paid_too_little", "payments")));
    content.series_id = invoices;
    let saved = save(&it, draft, Some(2), &content).await.unwrap();
    assert_eq!(saved.content.paid, content.paid);

    // Nobody loses it without noticing.
    let only = [("only_in_invoice_receipts", "payments")];
    assert_eq!(told(&check(&it, draft).await.problems), only);
    let refused = it.try_issue(draft).await;
    assert!(
        matches!(refused, Err(IssueError::Invalid(_))),
        "{refused:?}"
    );
    content.paid = Paid::default();
    save(&it, draft, Some(3), &content).await.unwrap();
    assert_eq!(check(&it, draft).await.problems, []);
    assert_eq!(it.try_issue(draft).await.unwrap().document_number, "FT A/1");
}

#[tokio::test]
async fn a_note_never_says_that_it_was_paid() {
    let mut it = setup().await;
    let invoice = it.issue().await;
    let notes = it.company.add_series(&mut it.app, "NC", "N").await;
    let note = |paid| DraftContent {
        customer: CustomerChoice::Missing,
        corrects: Some(CorrectionContent {
            invoice_id: invoice.id,
            reason: text("Devolução"),
            price_without_vat: false,
        }),
        lines: vec![LineContent {
            corrects_line: Some(1),
            units_returned: Some(true),
            quantity: text("1"),
            unit_price: text("1"),
            ..LineContent::default()
        }],
        ..content(&it.company, notes, paid)
    };
    let result = save(&it, Uuid::now_v7(), None, &note(all_of_it())).await;
    let Err(DraftError::Invalid(problems)) = result else {
        panic!("{result:?}");
    };
    let only = [("only_in_invoice_receipts", "payments")];
    assert_eq!(told(&problems), only);
    let right = note(Paid::default());
    save(&it, Uuid::now_v7(), None, &right).await.unwrap();
}

/// In the database too, whatever the application does.
#[tokio::test]
async fn nobody_else_sees_or_writes_it() {
    let mut it = setup().await;
    let (draft, series) = (Uuid::now_v7(), it.company.series[0]);
    let content = content(&it.company, series, all_of_it());
    save(&it, draft, None, &content).await.unwrap();

    let reader = it.company.invite(&mut it.app, "leitor", "reader").await;
    let other = Company::another(&it.server, 1).await;
    let mut app = it.server.connect(APP).await;
    for table in ["draft_payments", "draft_withholdings"] {
        let count = format!("select count(*) from {table}");
        assert!(it.company.get::<i64>(&mut it.app, &count).await > 0);
        assert_eq!(other.get::<i64>(&mut app, &count).await, 0, "{table}");
        for change in [
            format!("update {table} set amount = 1"),
            format!("delete from {table}"),
        ] {
            let done = it.company.run_as(&reader, &mut app, &change).await;
            assert!(!matches!(done, Ok(1..)), "{change}");
            assert_eq!(other.run(&mut app, &change).await.unwrap(), 0, "{change}");
        }
        let add = format!(
            "insert into {table} (company_id, draft_id, line_number)
                 values ('{}', '{draft}', 9)",
            it.company.id
        );
        assert!(it.company.run_as(&reader, &mut app, &add).await.is_err());
        assert!(other.run(&mut app, &add).await.is_err());
    }
}

/// Issues what a draft of a sale has, confirming what it says that has to be.
async fn issued(it: &Setup, series: Uuid, paid: Paid) -> Document {
    let draft = Uuid::now_v7();
    let content = content(&it.company, series, paid);
    save(it, draft, None, &content).await.unwrap();
    let checked = check(it, draft).await;
    assert_eq!(told(&checked.problems), []);
    let document = it.try_issue_confirming(draft, &checked.to_confirm).await;
    document.unwrap()
}

async fn shown(it: &Setup, id: Uuid) -> ShownDocument {
    let (company, session) = (it.company.id, &it.company.ana);
    it.issuer.document(company, session, id).await.unwrap()
}

/// What is outstanding, and what there is to give back.
async fn owed(it: &Setup, id: Uuid) -> (String, String) {
    let shown = shown(it, id).await;
    (shown.outstanding.unwrap(), shown.to_return.unwrap())
}

async fn listed(it: &Setup, what: Owed) -> Vec<String> {
    let (company, session) = (it.company.id, &it.company.ana);
    let page = it
        .issuer
        .list_outstanding(company, session, what, None, None, 50);
    let items = page.await.unwrap().items;
    items.into_iter().map(|it| it.document_number).collect()
}

fn all_at_once() -> Paid {
    Paid {
        payments: vec![payment("MB", None)],
        ..Paid::default()
    }
}

/// Changes anything, without the protections.
async fn by_hand(it: &Setup, sql: &str) {
    let mut admin = it.server.connect(ADMIN).await;
    let set = "set session_replication_role = replica; set role open_fatura_owner";
    admin.execute(set).await.unwrap();
    it.company.run(&mut admin, sql).await.unwrap();
}

async fn assert_verified(it: &Setup) {
    let verified = it.checker.verify(it.company.id).await.unwrap();
    assert_eq!(verified, Vec::<String>::new());
    common::read_as_before(&it.server).await;
}

#[tokio::test]
async fn an_invoice_receipt_is_paid_when_it_is_issued() {
    let mut it = setup().await;
    let series = it.company.add_series(&mut it.app, "FR", "R").await;
    let first = issued(&it, series, all_of_it()).await;
    assert_eq!(
        (&*first.document_number, &*first.gross),
        ("FR R/1", "123.00")
    );
    let paid = first.payments.iter();
    let paid: Vec<_> = paid
        .map(|it| (&*it.mechanism, &*it.amount, &*it.date))
        .collect();
    let day = &*first.date;
    assert_eq!(paid, [("CD", "60.00", day), ("NU", "40.00", day)]);
    let kept = &first.withholdings[0];
    assert_eq!((&*kept.kind, &*kept.amount), ("IRS", "23.00"));
    assert_eq!(first.waives_withholding, Some(true));

    // Nobody said how much or when, and the document does.
    let second = issued(&it, series, all_at_once()).await;
    let paid = &second.payments[0];
    assert_eq!((&paid.amount, &paid.date), (&second.gross, &second.date));
    assert_eq!(
        (second.waives_withholding, second.withholdings.len()),
        (None, 0)
    );

    // Asking again gives the same one, as it's kept.
    assert_eq!(it.try_issue(second.id).await.unwrap(), second);
    for document in [&first, &second] {
        assert_eq!(shown(&it, document.id).await.issued.document, *document);
        assert_eq!(owed(&it, document.id).await, ("0.00".into(), "0.00".into()));
    }
    assert_eq!(listed(&it, Owed::Outstanding).await, Vec::<String>::new());
    assert_eq!(listed(&it, Owed::ToReturn).await, Vec::<String>::new());
    assert_verified(&it).await;
}

/// The customer already paid, so what a note takes is to give back, and what it adds is still owed.
#[tokio::test]
async fn the_notes_over_an_invoice_receipt() {
    let mut it = setup().await;
    let series = it.company.add_series(&mut it.app, "FR", "R").await;
    let credits = it.company.add_series(&mut it.app, "NC", "N").await;
    let debits = it.company.add_series(&mut it.app, "ND", "D").await;
    let receipts = it.company.add_series(&mut it.app, "RG", "P").await;
    let sale = issued(&it, series, all_of_it()).await;
    let half = it
        .company
        .note(&mut it.app, credits, sale.id, &[(1, "0.5", "100")])
        .await;
    it.try_issue(half).await.unwrap();
    assert_eq!(owed(&it, sale.id).await, ("0.00".into(), "61.50".into()));
    assert_eq!(listed(&it, Owed::ToReturn).await, ["FR R/1"]);
    let debits_left = shown(&it, sale.id).await.outstanding_in_debit_notes;
    assert_eq!(debits_left.as_deref(), Some("0.00"));
    // What the customer kept is still in it, and whoever sold never received that.
    assert_eq!(shown(&it, sale.id).await.withheld.as_deref(), Some("23.00"));

    let more = it
        .company
        .note(&mut it.app, debits, sale.id, &[(1, "0.5", "20")])
        .await;
    let more = it.try_issue(more).await.unwrap();
    assert_eq!(owed(&it, more.id).await.0, "12.30");
    assert_eq!(owed(&it, sale.id).await.0, "0.00");
    assert_eq!(listed(&it, Owed::Outstanding).await, ["ND D/1"]);

    // The one of the note, and never the invoice-receipt again.
    let (company, session) = (it.company.id, &it.company.ana);
    for (document, amount, expected) in [
        (&sale, "10.00", vec![ReceiptProblemCode::PaidWhenIssued]),
        (&more, "12.30", vec![]),
    ] {
        let content = received(receipts, document, amount);
        let checked = it
            .issuer
            .check_receipt(company, session, Uuid::now_v7(), &content);
        let problems = checked.await.unwrap().problems;
        let codes: Vec<_> = problems.iter().map(|it| it.code).collect();
        assert_eq!(codes, expected);
    }
    assert_verified(&it).await;
}

/// It was paid with the rate that was wrong, so the rest of the VAT is still owed.
#[tokio::test]
async fn whoever_writes_a_note_knows_what_an_invoice_receipt_has_after_it() {
    let mut it = setup().await;
    let series = it.company.add_series(&mut it.app, "FR", "R").await;
    let credits = it.company.add_series(&mut it.app, "NC", "N").await;
    let debits = it.company.add_series(&mut it.app, "ND", "D").await;
    let mut content = content(&it.company, series, all_at_once());
    content.paid.withholdings = all_of_it().withholdings;
    content.paid.withholdings[0].amount = text("13");
    for line in &mut content.lines {
        (line.vat_category, line.vat_percent) = (text("INT"), text("13"));
    }
    let draft = Uuid::now_v7();
    save(&it, draft, None, &content).await.unwrap();
    let sale = it.try_issue(draft).await.unwrap();
    assert_eq!(sale.gross, "113.00");

    let (company, vat) = (it.company.id, Uuid::now_v7());
    let of_vat = format!(
        "insert into drafts (company_id, id, series_id, corrects_document_id, correction_reason)
             values ('{company}', '{vat}', '{debits}', '{}', 'Taxa errada');
         insert into draft_lines (company_id, draft_id, line_number, corrects_line, corrects_vat,
                 vat_category, vat_percent)
             values ('{company}', '{vat}', 1, 1, true, 'NOR', 23)",
        sale.id
    );
    it.company.run(&mut it.app, &of_vat).await.unwrap();
    let mut found = Vec::new();
    for step in 0..4 {
        let line = match step {
            0 => None,
            1 => Some((credits, (1, "0.5", "100"))),
            2 => Some((debits, (1, "0.5", "20"))),
            _ => Some((credits, (1, "0.5", "100"))),
        };
        let note = match line {
            None => vat,
            Some((series, line)) => {
                let app = &mut it.app;
                it.company.note(app, series, sale.id, &[line]).await
            }
        };
        let after = check(&it, note).await.invoice_after.unwrap();
        it.try_issue(note).await.unwrap();
        assert_eq!(after, it.invoice_as_read(sale.id).await, "{step}");
        assert_eq!(after.withheld.as_deref(), Some("13.00"), "{step}");
        found.push([
            after.outstanding,
            after.to_return,
            after.outstanding_in_debit_notes,
        ]);
    }
    let expected = [
        ["0.00", "0.00", "10.00"],
        // First what is owed, and only the rest is to give back.
        ["0.00", "51.50", "0.00"],
        ["0.00", "51.50", "12.30"],
        ["0.00", "113.00", "12.30"],
    ];
    assert_eq!(found, expected.map(|it| it.map(String::from)));
    assert_verified(&it).await;
}

/// Whoever writes in the tables without the application still can't make one that wasn't paid.
#[tokio::test]
async fn the_database_only_takes_what_was_paid_in_full() {
    let mut it = setup().await;
    let series = it.company.add_series(&mut it.app, "FR", "R").await;
    let invoice = issued(&it, it.company.series[0], Paid::default()).await;
    let sale = issued(&it, series, all_of_it()).await;
    let kept = "'IRS', 'Lei'";
    let paid = |change: &str| -> String { change.replace("{sale}", &sale.id.to_string()) };
    for (change, expected) in [
        ("update document_payments set amount = 1", "never change"),
        ("delete from document_payments", "never change"),
        ("delete from document_withholdings", "never change"),
        ("truncate document_payments", "never change"),
        (
            "insert into document_payments values
                 (current_company(), '{sale}', 9, 'NU', 1.00, '2026-12-01')",
            "don't take new payments",
        ),
    ] {
        let mut owner = it.server.connect(common::OWNER).await;
        let result = it.company.run(&mut owner, &paid(change)).await;
        let error = common::message(result.unwrap_err());
        assert!(error.contains(expected), "{change}: {error}");
    }
    let withheld = format!(
        "insert into document_withholdings values
             (current_company(), '{}', 1, {kept}, 1.00)",
        invoice.id
    );
    let mut owner = it.server.connect(common::OWNER).await;
    assert!(it.company.run(&mut owner, &withheld).await.is_err());

    // The next one, with something wrong in how it was paid.
    let draft = Uuid::now_v7();
    let waiting = content(&it.company, series, all_of_it());
    save(&it, draft, None, &waiting).await.unwrap();
    let next = Document {
        id: draft,
        number: 2,
        document_number: "FR R/2".into(),
        atcud: sale.atcud.replace("-1", "-2"),
        ..sale.clone()
    };
    let copy = |change: fn(&mut Document)| {
        let mut other = next.clone();
        change(&mut other);
        other
    };
    let of_an_invoice = Document {
        series_id: it.company.series[0],
        document_number: "FT A/2".into(),
        atcud: invoice.atcud.replace("-1", "-2"),
        ..next.clone()
    };
    for (other, expected) in [
        (copy(|it| it.payments.clear()), "paid in full"),
        (
            copy(|it| it.payments[0].amount = "59.99".into()),
            "paid in full",
        ),
        (copy(|it| it.withholdings.clear()), "paid in full"),
        (
            copy(|it| it.payments[0].date = "2026-01-01".into()),
            "same day",
        ),
        (
            copy(|it| it.lines[0].tax_point_date = "2026-01-01".into()),
            "same day",
        ),
        (of_an_invoice.clone(), "only an invoice-receipt"),
        // On the same day as the sale, but after the document.
        (
            copy(|it| {
                let later = || "2999-01-01".to_string();
                it.payments.iter_mut().for_each(|it| it.date = later());
                it.lines
                    .iter_mut()
                    .for_each(|it| it.tax_point_date = later());
            }),
            "same day",
        ),
    ] {
        let error = it.save(&other, 0).await.unwrap_err();
        assert!(error.contains(expected), "{expected}: {error}");
    }
    // At the end, the transaction says that it's of another company, which can't see what was withheld in this one.
    let hidden = Document {
        payments: Vec::new(),
        waives_withholding: None,
        ..of_an_invoice
    };
    let save = common::saving(&hidden, 0, &it.signing);
    let other = "select set_config('open_fatura.company_id', uuidv7()::text, true)";
    // The sheet is hidden too. Each check has to refuse it without the other one.
    let mut admin = it.server.connect(common::ADMIN).await;
    for (off, expected) in [
        ("has_its_sheet", "another company"),
        ("says_how_it_was_paid", "a document needs its sheet"),
    ] {
        let turn = |how: &str| AssertSqlSafe(format!("alter table documents {how} trigger {off}"));
        admin.execute(turn("disable")).await.unwrap();
        let error = it
            .company
            .run(&mut it.app, &format!("{save}; {other}"))
            .await;
        let error = common::message(error.unwrap_err());
        assert!(error.contains(expected), "{error}");
        admin.execute(turn("enable")).await.unwrap();
    }
    // The series and the document say the same, and it still can't be.
    let scheme = |cash: bool| format!("update series set cash_vat = {cash} where kind = 'FR'");
    by_hand(&it, &scheme(true)).await;
    let error = it.save(&copy(|it| it.cash_vat = true), 0).await;
    let error = error.unwrap_err();
    assert!(error.contains("cash VAT"), "{error}");
    by_hand(&it, &scheme(false)).await;
    // And the right one goes in.
    it.save(&next, 0).await.unwrap();
}

#[tokio::test]
async fn a_changed_payment_stops_the_company() {
    let mut it = setup().await;
    let series = it.company.add_series(&mut it.app, "FR", "R").await;
    let invoice = issued(&it, it.company.series[0], Paid::default()).await;
    let sale = issued(&it, series, all_of_it()).await;
    assert_verified(&it).await;
    for change in [
        "update document_payments set mechanism = 'CC' where mechanism = 'CD'".to_string(),
        "update document_withholdings set kind = 'IRC'".to_string(),
        "update documents set waives_withholding = null".to_string(),
        "delete from document_payments".to_string(),
        // In an invoice that had none.
        format!(
            "insert into document_payments values
                 ('{}', '{}', 1, 'NU', 1.00, '{}')",
            it.company.id, invoice.id, invoice.date
        ),
    ] {
        let keep = "create table before_p as table document_payments;
            create table before_w as table document_withholdings";
        by_hand(&it, keep).await;
        by_hand(&it, &change).await;
        let found = it.checker.verify(it.company.id).await.unwrap();
        assert!(!found.is_empty(), "{change}");
        by_hand(
            &it,
            "delete from document_payments; insert into document_payments table before_p;
             delete from document_withholdings; insert into document_withholdings table before_w;
             drop table before_p, before_w;
             update documents set waives_withholding = true where document_number = 'FR R/1'",
        )
        .await;
        assert_verified(&it).await;
    }
    drop(sale);
}

/// It's allowed, but someone has to say yes, and that stays in the log.
#[tokio::test]
async fn cash_in_a_large_sale_is_confirmed_and_logged() {
    let mut it = setup().await;
    let series = it.company.add_series(&mut it.app, "FR", "R").await;
    let in_cash = Paid {
        payments: vec![payment("NU", None)],
        ..Paid::default()
    };
    let draft = Uuid::now_v7();
    let mut sale = content(&it.company, series, in_cash);
    // 3000.01, and then 2999.99.
    sale.lines[0].unit_price = text("2439.03");
    save(&it, draft, None, &sale).await.unwrap();
    let checked = check(&it, draft).await;
    assert_eq!(checked.to_confirm, [DocumentWarning::LargeSaleInCash]);
    let refused = it.try_issue(draft).await;
    assert!(
        matches!(refused, Err(IssueError::NeedsConfirmation { .. })),
        "{refused:?}"
    );
    let issued = it.try_issue_confirming(draft, &checked.to_confirm).await;
    assert_eq!(issued.unwrap().gross, "3000.01");
    let logged = "select count(*) from audit_log where action = 'confirmed cash in a large sale'";
    assert_eq!(it.company.get::<i64>(&mut it.app, logged).await, 1);
    let below = Uuid::now_v7();
    sale.lines[0].unit_price = text("2439.02");
    save(&it, below, None, &sale).await.unwrap();
    assert_eq!(check(&it, below).await.to_confirm, []);
    assert_eq!(it.try_issue(below).await.unwrap().gross, "2999.99");
    assert_verified(&it).await;
}

/// The two mistakes that cost the most: the money of an invoice that already existed, and the same money twice.
#[tokio::test]
async fn asks_before_writing_the_same_money_again() {
    let mut it = setup().await;
    let series = it.company.add_series(&mut it.app, "FR", "R").await;
    let invoice = issued(&it, it.company.series[0], Paid::default()).await;
    let (first, again) = (Uuid::now_v7(), Uuid::now_v7());
    let sale = content(&it.company, series, all_at_once());
    save(&it, first, None, &sale).await.unwrap();
    let checked = check(&it, first).await;
    assert_eq!(checked.to_confirm, [DocumentWarning::MayPayInvoice]);
    let which = &checked.warnings[0];
    assert_eq!(which.value.as_deref(), Some(&*invoice.document_number));
    let refused = it.try_issue(first).await;
    assert!(
        matches!(refused, Err(IssueError::NeedsConfirmation { .. })),
        "{refused:?}"
    );
    let issued_first = it
        .try_issue_confirming(first, &checked.to_confirm)
        .await
        .unwrap();

    save(&it, again, None, &sale).await.unwrap();
    let checked = check(&it, again).await;
    let both = [
        DocumentWarning::MayPayInvoice,
        DocumentWarning::RepeatedPayment,
    ];
    assert_eq!(checked.to_confirm, both);
    let time = &issued_first.system_entry_date[11..16];
    let expected = format!("{} {time}", issued_first.document_number);
    assert_eq!(checked.warnings[1].value.as_deref(), Some(&*expected));

    // Another amount, and somebody that nobody identified, aren't the same money.
    let mut other = sale.clone();
    other.lines[0].unit_price = text("90");
    save(&it, again, Some(1), &other).await.unwrap();
    assert_eq!(check(&it, again).await.to_confirm, []);
    other = sale.clone();
    other.customer = CustomerChoice::FinalConsumer;
    save(&it, again, Some(2), &other).await.unwrap();
    assert_eq!(check(&it, again).await.to_confirm, []);

    // What was cancelled doesn't count.
    save(&it, again, Some(3), &sale).await.unwrap();
    for document in [issued_first.id, invoice.id] {
        it.company
            .cancel(&it.issuer, document, "Engano")
            .await
            .unwrap();
    }
    assert_eq!(check(&it, again).await.to_confirm, []);
}

/// It was due on the day in which it was paid.
#[tokio::test]
async fn someone_confirms_one_that_is_late() {
    let mut it = setup().await;
    let series = it.company.add_series(&mut it.app, "FR", "R").await;
    let mut sale = content(&it.company, series, all_at_once());
    sale.lines[0].tax_point_date = text("2026-12-01");
    sale.paid.payments[0].date = text("2026-12-01");
    let draft = Uuid::now_v7();
    save(&it, draft, None, &sale).await.unwrap();
    let checked = check(&it, draft).await;
    assert_eq!(checked.to_confirm, [DocumentWarning::PaidEarlier]);
    let refused = it.try_issue(draft).await;
    assert!(
        matches!(refused, Err(IssueError::NeedsConfirmation { .. })),
        "{refused:?}"
    );
    let document = it
        .try_issue_confirming(draft, &checked.to_confirm)
        .await
        .unwrap();
    assert_eq!(document.payments[0].date, "2026-12-01");
    let log = "select count(*) from audit_log
        where action = 'confirmed an invoice-receipt after the day of the payment'";
    assert_eq!(it.company.get::<i64>(&mut it.app, log).await, 1);
}

/// The total is signed. Whoever changes how it was paid can work out the hash again, and the sums still find it.
#[tokio::test]
async fn a_new_hash_does_not_hide_what_was_changed() {
    let mut it = setup().await;
    let series = it.company.add_series(&mut it.app, "FR", "R").await;
    let invoice = issued(&it, it.company.series[0], Paid::default()).await;
    let sale = issued(&it, series, all_of_it()).await;
    let hash = |document: &Document, change: &dyn Fn(&mut Document)| {
        let mut other = document.clone();
        change(&mut other);
        common::document_hash(&other)
    };
    let less = hash(&sale, &|it| it.payments[0].amount = "50.00".into());
    let paid = hash(&invoice, &|it| it.payments.clone_from(&sale.payments));
    let nothing = "what was paid isn't its total";
    for (change, hash, document) in [
        (
            "update document_payments set amount = 50.00 where mechanism = 'CD'".to_string(),
            less,
            &sale,
        ),
        (
            format!(
                "insert into document_payments select company_id, '{}', line_number, mechanism, amount, date
                 from document_payments where document_id = '{}'",
                invoice.id, sale.id
            ),
            paid,
            &invoice,
        ),
    ] {
        by_hand(&it, "create table before_p as table document_payments").await;
        let (id, before) = (document.id, &document.content_hash);
        let set = |hash: &str| {
            format!("update documents set content_hash = '\\x{hash}' where id = '{id}'")
        };
        by_hand(&it, &format!("{change}; {}", set(&hash))).await;
        let found = it.checker.verify(it.company.id).await.unwrap();
        assert_eq!(found, [format!("{}: {nothing}", document.document_number)]);
        let undo = "delete from document_payments; insert into document_payments table before_p;
            drop table before_p";
        by_hand(&it, &format!("{undo}; {}", set(before))).await;
        assert_verified(&it).await;
    }
}

/// Three thirds of it are all of it, to the cent.
#[tokio::test]
async fn three_thirds_to_give_back_are_all_that_was_paid() {
    let mut it = setup().await;
    let series = it.company.add_series(&mut it.app, "FR", "R").await;
    let credits = it.company.add_series(&mut it.app, "NC", "N").await;
    let sale = issued(&it, series, all_of_it()).await;
    let mut returned = Vec::new();
    for quantity in ["0.33", "0.33", "0.34"] {
        let line = [(1, quantity, "100")];
        let note = it.company.note(&mut it.app, credits, sale.id, &line).await;
        it.try_issue(note).await.unwrap();
        returned.push(owed(&it, sale.id).await);
    }
    let expected = ["40.59", "81.18", "123.00"];
    assert_eq!(
        returned,
        expected.map(|it| ("0.00".to_string(), it.to_string()))
    );
    assert_verified(&it).await;
}

/// Everybody asks at the same time, and also after it was issued.
#[tokio::test]
async fn issuing_at_the_same_time_gives_one_document() {
    let mut it = setup().await;
    let series = it.company.add_series(&mut it.app, "FR", "R").await;
    let draft = Uuid::now_v7();
    let content = content(&it.company, series, all_of_it());
    save(&it, draft, None, &content).await.unwrap();
    let (a, b, c) = tokio::join!(
        it.try_issue(draft),
        it.try_issue(draft),
        it.try_issue(draft)
    );
    let first = a.unwrap();
    assert_eq!(first.document_number, "FR R/1");
    assert_eq!([b.unwrap(), c.unwrap()], [first.clone(), first]);
    let payments = "select count(*) from document_payments";
    assert_eq!(it.company.get::<i64>(&mut it.app, payments).await, 2);
    let drafts = "select count(*) from draft_payments";
    assert_eq!(it.company.get::<i64>(&mut it.app, drafts).await, 0);
}

/// It may be the payment of an invoice, already in a receipt.
#[tokio::test]
async fn asks_if_the_money_is_already_in_a_receipt() {
    let mut it = setup().await;
    let series = it.company.add_series(&mut it.app, "FR", "R").await;
    let receipts = it.company.add_series(&mut it.app, "RG", "P").await;
    let invoice = issued(&it, it.company.series[0], Paid::default()).await;
    let content_of = received(receipts, &invoice, "123.00");
    let receipt = receive(&it, &content_of).await;
    let draft = Uuid::now_v7();
    let sale = content(&it.company, series, all_at_once());
    save(&it, draft, None, &sale).await.unwrap();
    let checked = check(&it, draft).await;
    assert_eq!(checked.to_confirm, [DocumentWarning::RepeatedPayment]);
    let which = checked.warnings[0].value.as_deref().unwrap();
    assert!(which.starts_with("RG P/1 "), "{which}");

    // A part of it is other money, and what was cancelled doesn't count.
    let mut other = sale.clone();
    other.paid.withholdings = all_of_it().withholdings;
    save(&it, draft, Some(1), &other).await.unwrap();
    assert_eq!(check(&it, draft).await.to_confirm, []);
    save(&it, draft, Some(2), &sale).await.unwrap();
    let request = open_fatura_servidor::CancelReceiptRequest {
        company: it.company.id,
        session: &it.company.chefe,
        receipt,
        reason: "Engano",
        original_printed: false,
        original_recovered: false,
        confirmed: &[],
    };
    it.issuer.cancel_receipt(request).await.unwrap();
    // Now the invoice is owed again.
    assert_eq!(
        check(&it, draft).await.to_confirm,
        [DocumentWarning::MayPayInvoice]
    );
}

/// Another day is other money.
#[tokio::test]
async fn the_same_amount_on_another_day_is_not_the_same_money() {
    let mut it = setup().await;
    let series = it.company.add_series(&mut it.app, "FR", "R").await;
    let on = |day: &str| {
        let mut sale = content(&it.company, series, all_at_once());
        sale.date = text(day);
        sale
    };
    for (day, expected) in [
        ("2026-12-01", vec![]),
        ("2026-12-02", vec![]),
        ("2026-12-02", vec![DocumentWarning::RepeatedPayment]),
    ] {
        let draft = Uuid::now_v7();
        save(&it, draft, None, &on(day)).await.unwrap();
        let checked = check(&it, draft).await;
        assert_eq!(checked.to_confirm, expected, "{day}");
        let document = it.try_issue_confirming(draft, &checked.to_confirm).await;
        document.unwrap();
    }
}

/// A receipt of this much of a document, on its day.
fn received(series: Uuid, document: &Document, amount: &str) -> ReceiptContent {
    ReceiptContent {
        series_id: series,
        date: Some(document.date.clone()),
        lines: vec![ReceiptContentLine {
            document_id: document.id,
            received: amount.into(),
        }],
        payments: vec![ReceiptContentPayment {
            mechanism: "TB".into(),
            amount: Some(amount.into()),
            date: document.date.clone(),
        }],
        withholdings: Vec::new(),
        waives_withholding: false,
    }
}

async fn receive(it: &Setup, content: &ReceiptContent) -> Uuid {
    let request = open_fatura_servidor::ReceiptRequest {
        company: it.company.id,
        session: &it.company.ana,
        receipt: Uuid::now_v7(),
        content,
        seen: None,
        confirmed: &[],
    };
    it.issuer.issue_as_seen(request).await.unwrap().receipt.id
}

/// Nobody else issues in the series meanwhile, however many documents and receipts the customer has.
#[tokio::test]
async fn looks_for_the_same_money_only_in_the_last_ones() {
    let mut it = setup().await;
    let series = it.company.add_series(&mut it.app, "FR", "R").await;
    let receipts = it.company.add_series(&mut it.app, "RG", "P").await;
    let invoice = issued(&it, it.company.series[0], Paid::default()).await;
    receive(&it, &received(receipts, &invoice, "1.00")).await;
    // They cost more than the sale, so each one could still owe the same amount.
    for (table, id, more) in [
        (
            "documents",
            "id",
            ", 'net', 800.00, 'vat', 199.00, 'gross', 999.00, 'number', n + 10, 'series_id', uuidv7()",
        ),
        (
            "receipts",
            "id",
            ", 'number', n + 10, 'series_id', uuidv7()",
        ),
        ("receipt_payments", "receipt_id", ""),
    ] {
        let copies = format!(
            "insert into {table} select copy.* from (select * from {table} limit 1) one,
                 generate_series(1, 5000) n, jsonb_populate_record(null::{table},
                     to_jsonb(one) || jsonb_build_object('{id}', lpad(to_hex(n), 32, '0') {more})) copy"
        );
        by_hand(&it, &copies).await;
    }
    let mut admin = it.server.connect(ADMIN).await;
    admin.execute("vacuum analyze").await.unwrap();
    admin.close().await.unwrap();

    let draft = Uuid::now_v7();
    let sale = content(&it.company, series, all_at_once());
    save(&it, draft, None, &sale).await.unwrap();
    let pool = it.server.pool_of(APP, 1).await;
    let keys = Keys::from([(1, it.signing.key())]);
    let issuer = Issuer::new(pool.clone(), keys, it.signing.program(), producer());
    let issuer = issuer.await.unwrap();
    let before = it.rows_read_by(&pool).await;
    let checked = issuer
        .check_draft(it.company.id, &it.company.ana, draft)
        .await;
    assert_eq!(checked.unwrap().to_confirm, []);
    let rows = it.rows_read_by(&pool).await - before;
    assert!((400..3000).contains(&rows), "{rows} rows");
}
