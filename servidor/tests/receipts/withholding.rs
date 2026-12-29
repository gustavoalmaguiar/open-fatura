// SPDX-License-Identifier: AGPL-3.0-or-later
//! What the customer withheld of each document, and what is outstanding for whoever is writing a receipt.

use super::*;

/// What each line settles and what would still be outstanding.
async fn lines(it: &Receipts, content: &ReceiptContent) -> Vec<(Option<String>, Option<String>)> {
    let check = it.check(Uuid::now_v7(), content).await.unwrap();
    let lines = check.lines.into_iter();
    lines.map(|it| (it.settled, it.outstanding_after)).collect()
}

fn amounts(lines: &[(&str, &str)]) -> Vec<(Option<String>, Option<String>)> {
    let known = |text: &str| (!text.is_empty()).then(|| text.to_string());
    lines.iter().map(|it| (known(it.0), known(it.1))).collect()
}

/// The customer pays two invoices at once, and withholds tax of each one.
#[tokio::test]
async fn each_document_has_what_was_withheld_of_it() {
    let mut it = receipts().await;
    let (first, second) = (it.it.issue().await, it.it.issue().await);
    let mut content = it.content(&[(&first, "105.02"), (&second, "50")]);
    content.withholdings = vec![
        withheld(first.id, "24.15"),
        withheld(second.id, "10.00"),
        ReceiptWithholding {
            description: "Outra lei".into(),
            ..withheld(second.id, "1.5")
        },
    ];
    let expected = amounts(&[("129.17", "0.00"), ("61.50", "67.67")]);
    assert_eq!(lines(&it, &content).await, expected);
    let receipt = it.issue(&content).await.unwrap().receipt;
    assert_eq!(receipt.total, "190.67");
    assert_eq!(receipt.withholdings[2].amount, "1.50");
    assert_eq!(it.balance(&first).await, "0.00 129.17 0.00 0.00");
    assert_eq!(it.balance(&second).await, "0.00 61.50 67.67 0.00");
    assert_eq!(it.verify().await, Vec::<String>::new());

    // The two together can't be more than there is, although each one fits.
    let third = it.it.issue().await;
    let mut content = it.content(&[(&second, "60"), (&third, "0")]);
    content.withholdings = vec![withheld(second.id, "7.68")];
    let expected = amounts(&[("67.68", ""), ("", "")]);
    assert_eq!(lines(&it, &content).await, expected);
    let problems = invalid(it.issue(&content).await);
    let problems: Vec<_> = problems
        .iter()
        .map(|it| (it.code, it.field, it.line, it.value.as_deref()))
        .collect();
    let expected = [
        (
            Code::MoreThanOutstanding,
            "lines.received",
            Some(1),
            Some("67.67"),
        ),
        (Code::Zero, "lines.received", Some(2), None),
    ];
    assert_eq!(problems, expected);
}

/// With this fingerprint, whatever there is now.
fn seeing<'a>(it: &'a Receipts, seen: &'a str, content: &'a ReceiptContent) -> ReceiptRequest<'a> {
    ReceiptRequest {
        seen: Some(seen),
        ..it.request(Uuid::now_v7(), content)
    }
}

/// Two people write down the same money, one all of it and the other a part. Both fit in what was outstanding.
#[tokio::test]
async fn nobody_receives_over_what_they_did_not_see() {
    let mut it = receipts().await;
    let invoice = it.it.issue().await;
    let content = it.content(&[(&invoice, "20")]);
    let seen = it
        .check(Uuid::now_v7(), &content)
        .await
        .unwrap()
        .fingerprint;
    let first = it.receive(&invoice, "30").await;
    // Even if there is something else wrong with it, because that may be the change.
    let too_much = it.content(&[(&invoice, TOTAL)]);
    for content in [&content, &too_much] {
        let result = it
            .it
            .issuer
            .issue_receipt(seeing(&it, &seen, content))
            .await;
        assert!(matches!(result, Err(ReceiptError::Changed)), "{result:?}");
    }
    assert_eq!(it.count("receipts").await, 1);

    // Another one just like it in the place of one that was cancelled leaves the same outstanding.
    let seen = it
        .check(Uuid::now_v7(), &content)
        .await
        .unwrap()
        .fingerprint;
    tokio::time::sleep(std::time::Duration::from_millis(1100)).await;
    it.cancel(&first).await.unwrap();
    it.receive(&invoice, "30").await;
    let result = it
        .it
        .issuer
        .issue_receipt(seeing(&it, &seen, &content))
        .await;
    assert!(matches!(result, Err(ReceiptError::Changed)), "{result:?}");

    // What was written doesn't change it, and nothing else in the company does.
    let other = it.it.issue().await;
    it.receive(&other, "1").await;
    let seen = it
        .check(Uuid::now_v7(), &too_much)
        .await
        .unwrap()
        .fingerprint;
    let request = seeing(&it, &seen, &content);
    let issued = it.it.issuer.issue_receipt(request).await.unwrap();
    // Asking again gives the same one, although it was this one that changed what is outstanding.
    for seen in [Some(&*seen), Some("x"), None] {
        let again = ReceiptRequest { seen, ..request };
        assert_eq!(it.it.issuer.issue_receipt(again).await.unwrap(), issued);
    }
}

/// The screen only has the amount of each document, and shows the rest.
#[tokio::test]
async fn the_only_payment_has_all_that_was_received() {
    let mut it = receipts().await;
    let (first, second) = (it.it.issue().await, it.it.issue().await);
    let mut content = withhold(it.content(&[(&first, "30"), (&second, "7.5")]), "10");
    content.payments[0].amount = None;
    let id = Uuid::now_v7();
    let check = it.check(id, &content).await.unwrap();
    assert_eq!(check.problems, []);
    let received = check.totals.unwrap().received;
    assert_eq!(received, "27.50");
    // Nobody issues what they didn't see.
    let request = ReceiptRequest {
        seen: Some(&check.fingerprint),
        ..it.request(id, &content)
    };
    let result = codes(it.it.issuer.issue_receipt(request).await);
    assert_eq!(result, [(Code::Required, "payments.amount", Some(1))]);
    let mut right = content.clone();
    right.payments[0].amount = Some(received);
    let request = ReceiptRequest {
        content: &right,
        ..request
    };
    let without = ReceiptRequest {
        seen: None,
        ..request
    };
    let result = codes(it.it.issuer.issue_receipt(without).await);
    assert_eq!(result, [(Code::Required, "seen", None)]);
    let issued = it.it.issuer.issue_receipt(request).await.unwrap().receipt;
    assert_eq!(issued.payments[0].amount, "27.50");

    // With two, nobody knows how much is of each one. With nothing received, there is no payment.
    let mut two = content.clone();
    two.payments.push(it.payment("1"));
    let mut nothing = withhold(it.content(&[(&first, "5")]), "5");
    nothing.payments[0].amount = None;
    for (content, code) in [(&two, Code::Required), (&nothing, Code::Zero)] {
        let check = it.check(Uuid::now_v7(), content).await.unwrap();
        let problems: Vec<_> = check
            .problems
            .iter()
            .map(|it| (it.code, it.field))
            .collect();
        assert_eq!(problems, [(code, "payments.amount")]);
    }
}

/// With a withholding and without it, it can be the same money.
#[tokio::test]
async fn the_same_money_is_compared_without_the_tax() {
    let mut it = receipts().await;
    let invoice = it.it.issue().await;
    it.issue(&it.content(&[(&invoice, "10")])).await.unwrap();
    let mut content = it.content(&[(&invoice, "10")]);
    content.withholdings = vec![withheld(invoice.id, "2")];
    let result = it.issue(&content).await;
    let Err(ReceiptError::NeedsConfirmation { repeated, .. }) = result else {
        panic!("{result:?}");
    };
    assert_eq!(repeated, [1]);
    // The same is settled, and it isn't the same money.
    let content = ReceiptContent {
        payments: vec![it.payment("8")],
        ..withhold(it.content(&[(&invoice, "10")]), "2")
    };
    it.issue(&content).await.unwrap();
}

/// For whatever saves a receipt without going through the application.
#[tokio::test]
async fn the_database_knows_what_was_withheld_of_each_document() {
    let mut it = receipts().await;
    let (first, second) = (it.it.issue().await, it.it.issue().await);
    let mut content = it.content(&[(&first, "5"), (&second, "20")]);
    content.withholdings = vec![withheld(first.id, "5")];
    it.issue(&content).await.unwrap();
    let company = it.it.company.clone();
    let key = it.it.signing.key_text();
    // The sums are always right.
    let issue = |amounts: [&str; 2], document: &str| {
        let line = |id: Uuid, number: &str, amount: &str| {
            format!(
                "jsonb_build_object('document_id', '{id}', 'document_number', '{number}',
                     'document_date', '{}', 'amount', '{amount}')",
                first.date
            )
        };
        let lines = [
            line(first.id, "FT A/1", amounts[0]),
            line(second.id, "FT A/2", amounts[1]),
        ];
        format!(
            "select issue_receipt(receipt_json(r) || jsonb_build_object('id', uuidv7(), 'number', 2,
                 'document_number', 'RG R/2', 'atcud', 'RGR000000-2',
                 'saved_at', floor(extract(epoch from clock_timestamp()))::bigint,
                 'lines', jsonb_build_array({}),
                 'withholdings', jsonb_build_array(jsonb_build_object('document_id', {document}::uuid,
                     'kind', 'IRS', 'description', 'x', 'amount', '5.00'))), '{key}')
             from receipts r",
            lines.join(", ")
        )
    };
    let of_first = format!("'{}'", first.id);
    for (sql, reason) in [
        (
            issue(["4.99", "25.01"], &of_first),
            "more was withheld of a document",
        ),
        (
            issue(["10.00", "20.00"], "uuidv7()"),
            "receipt_withholdings",
        ),
        (issue(["10.00", "20.00"], "null"), "null value"),
    ] {
        let error = company.run(&mut it.it.app, &sql).await.unwrap_err();
        let why = message(error);
        assert!(why.contains(reason), "{why}");
    }
    let right = issue(["10.00", "20.00"], &of_first);
    company.run(&mut it.it.app, &right).await.unwrap();
}
