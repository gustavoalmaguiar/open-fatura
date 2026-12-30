// SPDX-License-Identifier: AGPL-3.0-or-later
//! What the screens ask about a receipt before issuing it. Every other test that issues one also asks first, and
//! compares the two answers (`Receipts::issue`).

use super::*;
use open_fatura_servidor::{ReceiptCheck, ReceiptCheckLine, ReceiptTotals};

impl Receipts {
    pub(super) async fn check(
        &self,
        id: Uuid,
        content: &ReceiptContent,
    ) -> Result<ReceiptCheck, ReceiptError> {
        let company = &self.it.company;
        let check = self
            .it
            .issuer
            .check_receipt(company.id, &company.ana, id, content);
        check.await
    }
}

#[tokio::test]
async fn asking_says_what_the_receipt_would_have() {
    let mut it = receipts().await;
    let invoice = it.it.issue().await;
    let content = ReceiptContent {
        payments: vec![it.payment("100"), it.payment("5.02")],
        ..withhold(it.content(&[(&invoice, TOTAL)]), "24.15")
    };
    let line = ReceiptCheckLine {
        document_id: invoice.id,
        settled: Some(TOTAL.into()),
        outstanding_after: Some("0.00".into()),
    };
    let expected = ReceiptCheck {
        fingerprint: it
            .check(Uuid::now_v7(), &content)
            .await
            .unwrap()
            .fingerprint,
        lines: vec![line],
        date: Some(it.today.clone()),
        problems: Vec::new(),
        to_confirm: Vec::new(),
        repeated: Vec::new(),
        withheld_and_waived: false,
        totals: Some(ReceiptTotals {
            total: TOTAL.into(),
            received: "105.02".into(),
            withheld: "24.15".into(),
        }),
    };
    // Whoever only reads can ask too.
    let reader = it.it.company.invite(&mut it.it.app, "rui", "reader").await;
    let company = it.it.company.clone();
    for session in [&company.ana, &reader] {
        let check = it
            .it
            .issuer
            .check_receipt(company.id, session, Uuid::now_v7(), &content);
        assert_eq!(check.await.unwrap(), expected);
    }
    // Nothing was saved, and no number was used.
    assert_eq!(it.count("receipts").await, 0);
    assert_eq!(it.count("audit_log where action like '%receipt%'").await, 0);
    let id = Uuid::now_v7();
    let issued = it.it.issuer.issue_as_seen(it.request(id, &content)).await;
    assert_eq!(issued.unwrap().receipt.document_number, "RG R/1");
    // Whatever it has, because there is nothing left to ask.
    for content in [&content, &it.content(&[(&invoice, "1")])] {
        let check = it.check(id, content).await;
        assert!(
            matches!(check, Err(ReceiptError::AlreadyIssued)),
            "{check:?}"
        );
    }
    // Nobody finds out anything about another company.
    let other = common::Company::another(&it.it.server, 1).await;
    let check = it
        .it
        .issuer
        .check_receipt(other.id, &other.ana, Uuid::now_v7(), &content);
    let codes: Vec<_> = check
        .await
        .unwrap()
        .problems
        .iter()
        .map(|it| (it.code, it.field))
        .collect();
    let expected = [
        (Code::NotFound, "series_id"),
        (Code::NotFound, "lines.document_id"),
    ];
    assert_eq!(codes, expected);
}

/// The screen asks while someone is still writing.
#[tokio::test]
async fn asking_too_early_says_what_is_missing() {
    let mut it = receipts().await;
    let invoice = it.it.issue().await;
    let right = it.content(&[(&invoice, "20")]);
    let whole = |total: &str, received: &str, withheld: &str| {
        Some(ReceiptTotals {
            total: total.into(),
            received: received.into(),
            withheld: withheld.into(),
        })
    };
    let cases = [
        (
            ReceiptContent {
                date: Some("2026-02-30".into()),
                ..right.clone()
            },
            None,
            whole("20.00", "20.00", "0.00"),
        ),
        // They can be added up, although they aren't the same.
        (
            ReceiptContent {
                payments: vec![it.payment("5")],
                ..right.clone()
            },
            Some(&it.today),
            whole("20.00", "5.00", "0.00"),
        ),
        (
            ReceiptContent {
                payments: vec![it.payment("")],
                ..right.clone()
            },
            Some(&it.today),
            None,
        ),
        (
            ReceiptContent {
                lines: vec![right.lines[0].clone(); 2001],
                ..right.clone()
            },
            None,
            None,
        ),
    ];
    for (content, date, totals) in cases {
        let check = it.check(Uuid::now_v7(), &content).await.unwrap();
        assert!(!check.problems.is_empty(), "{check:?}");
        assert_eq!((check.date.as_ref(), check.totals), (date, totals));
    }
}

/// Someone receives in instalments, and hasn't chosen the day of the second one yet.
#[tokio::test]
async fn a_payment_without_a_day_only_needs_a_day() {
    let mut it = receipts().await;
    let invoice = it.it.issue().await;
    it.receive(&invoice, "50").await;
    for date in ["", "2026-02-30"] {
        let mut content = it.content(&[(&invoice, "50")]);
        content.payments[0].date = date.into();
        let result = codes(it.issue(&content).await);
        assert_eq!(result, [(Code::Invalid, "payments.date", Some(1))]);
    }
}

/// The day doesn't depend on the series, which may not be there yet.
#[tokio::test]
async fn asking_without_a_series_still_says_the_day() {
    let mut it = receipts().await;
    let invoice = it.it.issue().await;
    it.issue(&it.content(&[(&invoice, "50")])).await.unwrap();
    for series_id in [Uuid::now_v7(), it.it.company.series[0]] {
        let content = ReceiptContent {
            series_id,
            date: None,
            ..it.content(&[(&invoice, "50")])
        };
        let check = it.check(Uuid::now_v7(), &content).await.unwrap();
        assert_eq!(
            (check.problems.len(), check.date.as_ref()),
            (1, Some(&it.today))
        );
        // And what is wrong with the other days, or that the same was already received.
        assert_eq!(check.to_confirm, [ReceiptWarning::RepeatedReceipt]);
        let mut tomorrow = content;
        tomorrow.payments[0].date = "2999-01-01".into();
        let check = it.check(Uuid::now_v7(), &tomorrow).await.unwrap();
        assert_eq!(check.problems.len(), 2, "{:?}", check.problems);
        assert_eq!(check.problems[1].code, Code::PaymentInFuture);
    }
}

/// Nobody fills in the rest only to find out at the end that nothing can be issued.
#[tokio::test]
async fn a_stopped_company_says_it_even_without_a_series() {
    let mut it = receipts().await;
    let (changed, invoice) = (it.it.issue().await, it.it.issue().await);
    it.tamper(&format!(
        "update documents set customer_name = 'Outro' where id = '{}'",
        changed.id
    ))
    .await;
    assert!(!it.verify().await.is_empty());
    let right = it.content(&[(&invoice, "20")]);
    for series_id in [right.series_id, Uuid::now_v7(), it.it.company.series[0]] {
        let content = ReceiptContent {
            series_id,
            ..right.clone()
        };
        let result = it.issue(&content).await;
        assert!(
            matches!(result, Err(ReceiptError::Other(IssueError::Stopped))),
            "{result:?}"
        );
    }
}

/// An invoice from before the rules of today has something that a receipt can't have. Someone has to know it, and
/// it isn't a failure of the program.
#[tokio::test]
async fn a_customer_that_is_refused_today_is_a_problem() {
    let mut it = receipts().await;
    let (first, mut old) = (it.it.issue().await, it.it.issue().await);
    // The QR code uses it to separate its fields.
    old.customer_nif = "12*34".into();
    it.tamper(&format!(
        "update documents set customer_nif = '12*34' where id = '{}'",
        old.id
    ))
    .await;
    it.it.replace(&mut old).await;
    // The customer comes from the last one, so that is the one to look at.
    let result = codes(it.issue(&it.content(&[(&first, "1"), (&old, "1")])).await);
    assert_eq!(result, [(Code::Refused, "lines.document_id", Some(2))]);
}

/// The screen shows it before anyone writes anything.
#[tokio::test]
async fn asking_also_says_that_this_version_does_not_issue() {
    let mut it = receipts().await;
    let invoice = it.it.issue().await;
    let content = it.content(&[(&invoice, "20")]);
    let full = common::producer();
    for nobody in [
        Producer {
            name: String::new(),
            ..full.clone()
        },
        // The QR code can't have it, but that isn't what someone has to know.
        Producer {
            nif: String::new(),
            ..full.clone()
        },
    ] {
        let keys = Keys::from([(1, it.it.signing.key())]);
        let pool = it.it.server.pool(APP).await;
        let issuer = Issuer::new(pool, keys, it.it.signing.program(), nobody);
        let issuer = issuer.await.unwrap();
        let company = &it.it.company;
        let check = issuer.check_receipt(company.id, &company.ana, Uuid::now_v7(), &content);
        let problems = check.await.unwrap().problems;
        let codes: Vec<_> = problems.iter().map(|it| (it.code, it.field)).collect();
        assert_eq!(codes, [(Code::NoProducer, "")]);
    }
}

/// Half of the answer from before a receipt and half from after would look like a change in the database.
#[tokio::test(flavor = "multi_thread")]
async fn asking_while_someone_issues_never_stops_the_company() {
    let mut it = receipts().await;
    let invoice = it.it.issue().await;
    let content = it.content(&[(&invoice, "0.01")]);
    let issuing = tokio::spawn({
        let (issuer, company) = (Arc::clone(&it.it.issuer), it.it.company.clone());
        let content = content.clone();
        async move {
            for _ in 0..60 {
                let request = ReceiptRequest {
                    company: company.id,
                    session: &company.ana,
                    receipt: Uuid::now_v7(),
                    content: &content,
                    seen: None,
                    confirmed: &[ReceiptWarning::RepeatedReceipt],
                };
                issuer.issue_as_seen(request).await.unwrap();
            }
        }
    });
    let mut asked = 0;
    while !issuing.is_finished() {
        let check = it.check(Uuid::now_v7(), &content).await.unwrap();
        assert_eq!(check.problems, []);
        asked += 1;
    }
    issuing.await.unwrap();
    assert!(asked > 10, "{asked}");
    assert!(!it.it.is_stopped().await);
}

/// Midnight can come between seeing it and pressing the button. Nobody issues a receipt with a day that they
/// didn't see.
#[tokio::test]
async fn issuing_needs_the_day_that_someone_saw() {
    let mut it = receipts().await;
    let invoice = it.it.issue().await;
    let mut content = ReceiptContent {
        date: None,
        ..it.content(&[(&invoice, "20")])
    };
    let id = Uuid::now_v7();
    let check = it.check(id, &content).await.unwrap();
    assert_eq!(check.problems, []);
    let result = it.it.issuer.issue_as_seen(it.request(id, &content)).await;
    assert_eq!(codes(result), [(Code::Required, "date", None)]);
    assert_eq!(it.count("receipts").await, 0);
    content.date = check.date;
    let issued = it.it.issuer.issue_as_seen(it.request(id, &content)).await;
    let issued = issued.unwrap();
    // Once there is one, asking again without the day still gives it.
    content.date = None;
    let again = it.it.issuer.issue_as_seen(it.request(id, &content)).await;
    assert_eq!(again.unwrap(), issued);
}
