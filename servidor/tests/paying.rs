// SPDX-License-Identifier: AGPL-3.0-or-later
//! What was already received for a sale that is still a draft.
#![allow(clippy::unwrap_used)]

mod common;

use common::{APP, Company, Setup, setup};
use open_fatura_servidor::{
    CorrectionContent, CustomerChoice, DraftCheck, DraftContent, DraftError, DraftPayment,
    DraftWithholding, FieldProblem, IssueError, LineContent, Paid, SaveDraft, SavedDraft,
};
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
    // Nothing is wrong with what was paid. This version still doesn't issue them.
    assert_eq!(told(&checked.problems), [("unsupported_type", "series_id")]);
    let refused = it.try_issue(draft).await;
    assert!(
        matches!(refused, Err(IssueError::Invalid(_))),
        "{refused:?}"
    );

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
