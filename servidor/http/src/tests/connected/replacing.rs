// SPDX-License-Identifier: AGPL-3.0-or-later
//! An invoice in the place of another. The rules are tested in `servidor/tests/replacing.rs`.

use super::drafting::*;
use super::*;
use open_fatura_servidor_contract::FieldCode;

/// Everything that a person does when an invoice went out without the NIF of the customer, who kept it.
#[tokio::test]
async fn an_invoice_takes_the_place_of_a_wrong_one() {
    let server = Connected::usual().await;
    let mut app = server.place.postgres.connect(APP).await;
    let credit = server.company.add_series(&mut app, "NC", "N").await;
    let mut ana = Browser::with(&server, &server.company.ana);
    let (wrong, mut body) = (Uuid::now_v7(), sale(&server.company));
    body["customer"] = json!("final_consumer");
    assert_eq!(ana.save(wrong, None, &body).await.status, 201);
    let seen = ana.seen(wrong).await;
    let got = ana.issue(wrong, &seen).await;
    let old = got.answers(Request::IssueDraft);
    assert_eq!([&old["replaces"], &old["replaced_by"]], [&Value::Null; 2]);

    let (new, note) = (Uuid::now_v7(), Uuid::now_v7());
    let mut content = json!({
        "invoice_id": wrong,
        "series_id": server.company.series[0],
        "customer": "missing",
        "note": {"new": {"id": note, "series_id": credit, "reason": ""}},
        "undone_notes": [],
    });
    let got = ana
        .ask_about(Request::CheckReplacement, new, content.clone())
        .await;
    let check = got.answers(Request::CheckReplacement);
    let expected = [("required", "/note/new/reason"), ("required", "/customer")];
    assert_eq!(told(&check["problems"]), expected);
    let issue = |content: &Value, check: &Value| json!({"content": content, "fingerprint": check["fingerprint"], "confirmed": []});
    let got = ana
        .ask_about(Request::IssueReplacement, new, issue(&content, &check))
        .await;
    let problem = got.refuses(Request::IssueReplacement, Code::InvalidReplacement);
    assert_eq!(told(&json!(problem.errors)), expected);

    content["customer"] = json!({"record": server.company.customer});
    content["note"]["new"]["reason"] = json!("Faltava o NIF do cliente");
    let got = ana
        .ask_about(Request::CheckReplacement, new, content.clone())
        .await;
    let check = got.answers(Request::CheckReplacement);
    assert_eq!([&check["problems"], &check["to_confirm"]], [&json!([]); 2]);
    assert_eq!([&check["note"], &check["invoice"]], [&old["totals"]; 2]);
    assert_eq!(
        check["lines"].as_array().unwrap().len(),
        old["lines"].as_array().unwrap().len()
    );
    // Nothing was issued, and no draft was left.
    assert_eq!(ana.numbers().await, ["FT A/1"]);
    assert_eq!(
        ana.gets(Request::ListDrafts, Uuid::nil()).await["items"],
        json!([])
    );

    // The answer gets lost, and the screen sends it again.
    let asking = ana.asking(Request::IssueReplacement, new, &issue(&content, &check));
    lose(&server, &asking).await;
    let got = server.send(&asking).await;
    let issued = got.answers(Request::IssueReplacement);
    assert_eq!(got.status, 200);
    assert_eq!(ana.numbers().await.len(), 3);
    assert_eq!(issued["note"]["document_number"], "NC N/1");
    assert_eq!(issued["note"]["corrects"]["id"], json!(wrong));
    let invoice = &issued["invoice"];
    let replaced = json!({"id": wrong, "document_number": "FT A/1", "date": old["date"]});
    assert_eq!(invoice["replaces"], replaced);
    assert_eq!(invoice["customer"]["id"], json!(server.company.customer));
    assert_eq!(
        [&invoice["totals"], &issued["note"]["totals"]],
        [&old["totals"]; 2]
    );
    let old = ana.gets(Request::GetDocument, wrong).await;
    let by = json!({"id": new, "document_number": "FT A/2"});
    assert_eq!(old["replaced_by"], by);

    // The same invoice, with other identifiers.
    let mut other = content.clone();
    other["note"]["new"]["id"] = json!(Uuid::now_v7());
    let body = issue(&other, &check);
    let got = ana
        .ask_about(Request::IssueReplacement, Uuid::now_v7(), body)
        .await;
    got.refuses(Request::IssueReplacement, Code::AlreadyReplaced);
    let got = ana.ask_about(Request::CheckReplacement, new, content).await;
    got.refuses(Request::CheckReplacement, Code::AlreadyReplaced);

    // The note stays while the new invoice counts, and that comes before asking for the original.
    let mut chefe = Browser::with(&server, &server.company.chefe);
    let cancel = json!({
        "reason": "Engano", "original_printed": true, "original_recovered": false, "confirmed": [],
    });
    let got = chefe.ask_about(Request::CancelDocument, note, cancel).await;
    let problem = got.refuses(Request::CancelDocument, Code::InvalidFields);
    assert_eq!(problem.errors[0].code, FieldCode::HasReplacement);
    assert_eq!(problem.errors[0].value.as_deref(), Some("FT A/2"));

    // Whoever keeps the books finds it in SAF-T.
    let date = old["date"].as_str().unwrap();
    let (year, month): (u16, u8) = (date[..4].parse().unwrap(), date[5..7].parse().unwrap());
    let period = json!({"year": year, "month": month});
    let ask = chefe.asking(Request::ExportSaft, Uuid::nil(), &period);
    let file = server.send(&ask).await;
    assert_eq!(file.status, 200);
    let file = String::from_utf8_lossy(&file.body);
    let (_, invoice) = file.split_once("<InvoiceNo>FT A/2</InvoiceNo>").unwrap();
    assert!(invoice.contains("<OriginatingON>FT A/1</OriginatingON>"));
    assert_eq!(
        file.matches("<OriginatingON>").count(),
        old["lines"].as_array().unwrap().len()
    );
}

/// Whoever has to say if a note was real sees what it was, and their answer changes the sale.
#[tokio::test]
async fn someone_says_what_each_note_was_for() {
    let server = Connected::usual().await;
    let mut app = server.place.postgres.connect(APP).await;
    let credit = server.company.add_series(&mut app, "NC", "N").await;
    let mut ana = Browser::with(&server, &server.company.ana);
    let wrong = correcting::four_units(&mut ana).await;
    let body = note(credit, wrong, &correcting::returned("1"));
    let first = correcting::correct(&mut ana, &body).await;
    let shown = ana.gets(Request::GetDocument, first).await;
    let old = ana.gets(Request::GetDocument, wrong).await;
    let mut content = json!({
        "invoice_id": wrong, "series_id": server.company.series[0], "customer": "final_consumer",
        "note": {"new": {"id": Uuid::now_v7(), "series_id": credit, "reason": "Cliente errado"}},
        "undone_notes": [],
    });
    let mut checks = Vec::new();
    for undone in [json!([]), json!([first])] {
        content["undone_notes"] = undone;
        let ask = ana.ask_about(Request::CheckReplacement, Uuid::now_v7(), content.clone());
        checks.push(ask.await.answers(Request::CheckReplacement));
    }
    let [real, undone] = &checks[..] else {
        panic!()
    };
    for check in [real, undone] {
        let expected = json!([{
            "id": first, "document_number": "NC N/1", "date": shown["date"],
            "gross": shown["totals"]["gross"], "reason": body["reason"],
            "returned": [{"description": shown["lines"][0]["description"], "unit": "h", "quantity": "1"}],
        }]);
        assert_eq!(check["earlier_notes"], expected);
        assert_eq!(check["problems"], json!([]));
    }
    assert_eq!(real["to_confirm"], json!(["less_than_invoice"]));
    assert_eq!(undone["to_confirm"], json!(["units_not_returned"]));
    assert_eq!(real["lines"][0]["quantity"], "3");
    assert_eq!(undone["invoice"]["gross"], old["totals"]["gross"]);
}

/// The server prepares the two documents to check them, and whoever only reads can't.
#[tokio::test]
async fn whoever_only_reads_does_not_replace_invoices() {
    let server = Connected::usual().await;
    let wrong = issue_one(&server).await;
    let mut app = server.place.postgres.connect(APP).await;
    let reader = server.company.invite(&mut app, "leitor", "reader").await;
    let mut reader = Browser::with(&server, &reader);
    let content = json!({
        "invoice_id": wrong, "series_id": server.company.series[0], "customer": "final_consumer",
        "note": {"issued": wrong}, "undone_notes": [],
    });
    let issue = json!({"content": content, "fingerprint": "", "confirmed": []});
    for (request, body) in [
        (Request::CheckReplacement, content),
        (Request::IssueReplacement, issue),
    ] {
        let got = reader.ask_about(request, Uuid::now_v7(), body).await;
        got.refuses(request, Code::NotAllowed);
    }
}
