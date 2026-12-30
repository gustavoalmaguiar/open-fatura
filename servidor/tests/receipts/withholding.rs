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
    it.receive(&invoice, "30").await;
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

/// The outstanding is the same, and so is the last time that something was saved, if the clock was ahead and then it was
/// corrected.
#[tokio::test]
async fn one_just_like_a_cancelled_one_is_another_one() {
    let mut it = receipts().await;
    let invoice = it.it.issue().await;
    let content = it.content(&[(&invoice, "20")]);
    let company = it.it.company.clone();
    let mut old = it.receive(&invoice, "30").await;
    let credit = it.credit(&invoice, "1").await.unwrap();
    // The last one that was saved is this one, before and after.
    let other = it.receive(&invoice, "1").await;
    let mut last = Receipt {
        saved_at: other.saved_at + 7200,
        ..other
    };
    it.forge(&mut last).await;
    old.saved_at += 3600;
    it.forge(&mut old).await;
    let time = format!(
        "select last_settled_at(id) || ' ' || last_saved_at(id) from documents where id = '{}'",
        invoice.id
    );
    let what_is_seen = async |it: &Receipts| {
        let check = it.check(Uuid::now_v7(), &content).await.unwrap();
        check.fingerprint
    };

    let seen = what_is_seen(&it).await;
    let before: String = company.get(&mut it.it.app, &time).await;
    let balance = it.balance(&invoice).await;
    let request = CancelReceiptRequest {
        confirmed: &[Warning::ClockBehind],
        ..it.cancel_request(old.id, &company.chefe)
    };
    it.it.issuer.cancel_receipt(request).await.unwrap();
    it.receive(&invoice, "30").await;
    assert_eq!(it.balance(&invoice).await, balance);
    let after: String = company.get(&mut it.it.app, &time).await;
    assert_eq!(after, before);
    let changed = it.it.issuer.issue_receipt(seeing(&it, &seen, &content));
    let changed = changed.await;
    assert!(matches!(changed, Err(ReceiptError::Changed)), "{changed:?}");

    // The same with a credit note.
    let seen = what_is_seen(&it).await;
    company
        .cancel(&it.it.issuer, credit.id, "Engano")
        .await
        .unwrap();
    it.credit(&invoice, "1").await.unwrap();
    assert_eq!(it.balance(&invoice).await, balance);
    assert_ne!(what_is_seen(&it).await, seen);
    // Nothing else changed.
    assert_eq!(what_is_seen(&it).await, what_is_seen(&it).await);

    // Whoever saw the invoice before it was cancelled is told that it changed.
    let gone = it.it.issue().await;
    let content = it.content(&[(&gone, "1")]);
    let seen = it.check(Uuid::now_v7(), &content).await.unwrap();
    company
        .cancel(&it.it.issuer, gone.id, "Engano")
        .await
        .unwrap();
    let request = seeing(&it, &seen.fingerprint, &content);
    let changed = it.it.issuer.issue_receipt(request).await;
    assert!(matches!(changed, Err(ReceiptError::Changed)), "{changed:?}");
}

/// Only the ones with tax can't have it. Whoever tried the program without it goes on.
#[tokio::test]
async fn receipts_without_tax_go_through_the_update() {
    let mut it = receipts().await;
    let invoice = it.it.issue().await;
    let old = it.receive(&invoice, "30").await;
    // As it was before that migration.
    let mut admin = it.it.server.connect(ADMIN).await;
    let before = "delete from _sqlx_migrations where description = 'withheld lines';
        alter table receipt_withholdings drop column document_id cascade;
        drop function check_withheld_lines cascade";
    admin.execute(before).await.unwrap();
    let mut owner = it.it.server.connect(OWNER).await;
    open_fatura_servidor::migrate(&mut owner).await.unwrap();
    assert_eq!(it.verify().await, Vec::<String>::new());
    let (company, ana) = (it.it.company.id, it.it.company.ana.clone());
    let kept = it.it.issuer.receipt(company, &ana, old.id).await.unwrap();
    assert_eq!(kept.issued.receipt, old);
    // And the next one can have tax.
    let content = withhold(it.content(&[(&invoice, "10")]), "2.50");
    let content = ReceiptContent {
        payments: vec![it.payment("7.50")],
        ..content
    };
    it.issue(&content).await.unwrap();
    assert_eq!(it.verify().await, Vec::<String>::new());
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

/// The signature only covers the total, and whoever writes in every table can also write the hash.
#[tokio::test]
async fn what_was_withheld_of_a_document_fits_in_its_line() {
    let mut it = receipts().await;
    let (first, second) = (it.it.issue().await, it.it.issue().await);
    let mut content = it.content(&[(&first, "4"), (&second, "5")]);
    content.withholdings = vec![withheld(first.id, "6"), withheld(second.id, "5")];
    let right = it.issue(&content).await.unwrap().receipt;
    // Both lines settle 10, and the whole receipt still adds up.
    for document in [first.id, Uuid::now_v7()] {
        let mut receipt = right.clone();
        receipt.withholdings[1].document_id = document;
        it.tamper(&format!(
            "update receipt_withholdings set document_id = '{document}' where line_number = 2"
        ))
        .await;
        it.forge(&mut receipt).await;
        assert_eq!(it.verify().await, ["RG R/1: it doesn't add up"]);
    }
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
            "select issue_receipt_with_sheet(receipt_json(r) || jsonb_build_object('id', uuidv7(), 'number', 2,
                 'document_number', 'RG R/2', 'atcud', 'RGR000000-2',
                 'saved_at', floor(extract(epoch from clock_timestamp()))::bigint,
                 'lines', jsonb_build_array({}),
                 'withholdings', jsonb_build_array(jsonb_build_object('document_id', {document}::uuid,
                     'kind', 'IRS', 'description', 'x', 'amount', '5.00'))), '{key}',
                 (select sheet from receipt_sheets where receipt_id = r.id))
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

/// SAF-T takes the code of the item and nothing else (Portaria n.º 302/2016, annex I, 4.4.4.16.2). The receipts that
/// already have another text stay as they are, because an issued one never changes.
#[tokio::test]
async fn stamp_duty_has_the_code_of_its_item() {
    let mut it = receipts().await;
    let invoice = it.it.issue().await;
    let duty = |it: &Receipts, received: &str, text: &str| ReceiptContent {
        withholdings: vec![ReceiptWithholding {
            kind: "IS".into(),
            description: text.into(),
            ..withheld(invoice.id, "2")
        }],
        ..it.content(&[(&invoice, received)])
    };
    let refused = codes(it.issue(&duty(&it, "10", "Verba 22.2")).await);
    let expected = [(Code::NotAnItem, "withholdings.description", Some(1))];
    assert_eq!(refused, expected);
    // The same text is right for the other taxes.
    let mut other = duty(&it, "10", "Verba 22.2");
    other.withholdings[0].kind = "IRC".into();
    it.issue(&other).await.unwrap();

    let id = Uuid::now_v7();
    let right = duty(&it, "11", "22.2");
    let request = it.request(id, &right);
    let mut old = it.it.issuer.issue_as_seen(request).await.unwrap().receipt;
    assert_eq!(old.withholdings[0].description, "22.2");
    // As one from before this rule.
    let text = "Código do Imposto do Selo";
    old.withholdings[0].description = text.into();
    it.tamper(&format!(
        "update receipt_withholdings set description = '{text}' where receipt_id = '{id}'"
    ))
    .await;
    it.forge(&mut old).await;
    assert_eq!(it.verify().await, Vec::<String>::new());
    let (company, ana) = (it.it.company.id, it.it.company.ana.clone());
    let shown = it.it.issuer.receipt(company, &ana, id).await.unwrap();
    assert_eq!(shown.issued.receipt, old);
    // Asking for it again gives it, and the next one goes on from there.
    let same = duty(&it, "11", text);
    let again = it.it.issuer.issue_as_seen(it.request(id, &same)).await;
    assert_eq!(again.unwrap().receipt, old);
    it.issue(&duty(&it, "12", "22.1.5")).await.unwrap();
    let path = it.it.server.folder().join("saft.xml");
    let request = ExportRequest {
        company,
        session: &it.it.company.chefe,
        period: Period::Year(it.today[..4].parse().unwrap()),
        path: &path,
    };
    it.it.issuer.export_saft(request).await.unwrap();
    let file = std::fs::read(&path).unwrap();
    // It's in Windows-1252, where this letter is one byte.
    let text = text.as_bytes().iter().filter(|it| it.is_ascii());
    let text: Vec<_> = text.copied().collect();
    let file: Vec<_> = file.into_iter().filter(u8::is_ascii).collect();
    assert!(file.windows(text.len()).any(|it| it == text));
}
