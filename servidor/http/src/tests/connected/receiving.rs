// SPDX-License-Identifier: AGPL-3.0-or-later
//! Receipts, and what is still to be received. The cases are in docs/servidor-http.md.

use super::drafting::{alone, everything, know_key, sale, told};
use super::*;

/// The invoices are of 129.17.
pub(super) struct Receiving<'a> {
    pub it: Issuing<'a>,
    series: Uuid,
    today: String,
}

impl<'a> Receiving<'a> {
    pub async fn new(server: &'a Connected) -> Self {
        let mut it = Issuing::new(server).await;
        let series = server.company.add_series(&mut it.app, "RG", "R").await;
        let today = "select (statement_timestamp() at time zone 'Europe/Lisbon')::date::text";
        let today = server.company.get(&mut it.app, today).await;
        Self { it, series, today }
    }

    /// What the screen sends, all by bank transfer today.
    pub fn body(&self, lines: &[(Uuid, &str)], received: &str) -> Value {
        let lines: Vec<_> = lines
            .iter()
            .map(|(id, amount)| json!({"document_id": id, "received": amount}))
            .collect();
        json!({
            "series_id": self.series, "date": self.today, "lines": lines,
            "payments": [{"mechanism": "TB", "amount": received, "date": self.today}],
            "withholdings": [], "waives_withholding": false, "seen": null, "confirmed": [],
        })
    }
}

/// What someone wrote, with the fingerprint of what they saw.
async fn as_seen(browser: &mut Browser<'_>, id: Uuid, mut body: Value) -> Value {
    let got = browser
        .ask_about(Request::CheckReceipt, id, body.clone())
        .await;
    let answer = got.answers(Request::CheckReceipt);
    // Without an answer, there is nothing to issue either.
    body["seen"] = answer.get("fingerprint").cloned().unwrap_or(json!("x"));
    body
}

/// Asks before issuing, as the screen does.
pub(super) async fn issue(browser: &mut Browser<'_>, id: Uuid, body: Value) -> Got {
    let body = as_seen(browser, id, body).await;
    browser.ask_about(Request::IssueReceipt, id, body).await
}

/// The items of a list, with this search.
async fn listed(browser: &Browser<'_>, request: Request, search: &str) -> Value {
    let asking = browser
        .asking(request, Uuid::nil(), &Value::Null)
        .query(search);
    let got = browser.server.send(&asking).await.answers(request);
    got["items"].clone()
}

fn errors(problem: &Problem) -> Value {
    json!(problem.errors)
}

/// Someone who asked for their NIF in the invoice and said nothing else. Every place that says who it is has the NIF, and
/// none has the word that goes to SAF-T.
#[tokio::test]
async fn whoever_has_no_name_is_shown_by_the_nif() {
    let server = Connected::usual().await;
    let mut it = Receiving::new(&server).await;
    let credit = server.company.add_series(&mut it.it.app, "NC", "N").await;
    let mut ana = Browser::with(&server, &server.company.ana);
    let (save, id) = (Request::SaveCustomer, Uuid::now_v7());
    let mut person = json!({
        "code": null, "nif": PERSON_NIF, "name": null, "address": null, "city": null, "postal_code": null,
        "country": null, "is_taxable_person": true,
    });
    // While nobody says which one it is, there are two ways out.
    for (answer, code) in [
        (json!(true), "required"),
        (Value::Null, "name_unless_private"),
    ] {
        person["is_taxable_person"] = answer;
        let problem = ana.save_as(save, id, None, &person).await;
        let problem = problem.refuses(save, Code::InvalidFields);
        assert_eq!(told(&errors(&problem)), [(code, "/name")]);
    }
    person["is_taxable_person"] = json!(false);
    let got = ana.save_as(save, id, None, &person).await;
    let saved = got.answers(save);
    assert_eq!(got.status, 201);
    assert_eq!(
        told(&saved["warnings"]),
        [("customer_without_name", "/name")]
    );
    let search = format!("q={PERSON_NIF}");
    let found = listed(&ana, Request::ListCustomers, &search).await;
    assert_eq!(found, json!([saved["customer"]]));

    let shows = |place: &str, name: &Value, nif: &Value| {
        assert_eq!((name, nif), (&Value::Null, &json!(PERSON_NIF)), "{place}");
    };
    let in_list = |place: &str, items: &Value| {
        shows(place, &items[0]["customer_name"], &items[0]["customer_nif"]);
    };
    let in_page = |place: &str, page: &Value| {
        shows(place, &page["customer"]["name"], &page["customer"]["nif"]);
    };
    in_page("record", &saved);
    let (invoice, mut body) = (Uuid::now_v7(), sale(&server.company));
    body["customer"] = json!({"record": id});
    assert_eq!(ana.save(invoice, None, &body).await.status, 201);
    in_page("draft", &ana.gets(Request::GetDraft, invoice).await);
    in_list(
        "drafts",
        &listed(&ana, Request::ListDrafts, "limit=5").await,
    );
    let check = ana.gets(Request::CheckDraft, invoice).await;
    let warned = [("customer_without_name", "/customer/name")];
    assert_eq!(told(&check["warnings"]), warned);
    assert_eq!([&check["problems"], &check["to_confirm"]], [&json!([]); 2]);
    let seen = ana.seen(invoice).await;
    in_page(
        "issued",
        &ana.issue(invoice, &seen).await.answers(Request::IssueDraft),
    );
    in_page("document", &ana.gets(Request::GetDocument, invoice).await);
    in_list(
        "documents",
        &listed(&ana, Request::ListDocuments, "limit=5").await,
    );
    in_list(
        "outstanding",
        &listed(&ana, Request::ListOutstanding, "limit=5").await,
    );

    let receipt = Uuid::now_v7();
    let got = issue(&mut ana, receipt, it.body(&[(invoice, "4.60")], "4.60")).await;
    in_page("receipt", &got.answers(Request::IssueReceipt));
    in_list(
        "receipts",
        &listed(&ana, Request::ListReceipts, "limit=5").await,
    );
    let body = everything(credit, invoice);
    let note = Uuid::now_v7();
    let got = ana.save_as(Request::SaveNote, note, None, &body).await;
    assert_eq!(got.status, 201);
    in_page("note", &ana.gets(Request::GetDraft, note).await);
    in_list(
        "draft of a note",
        &listed(&ana, Request::ListDrafts, "limit=5").await,
    );
}

/// Everything that someone does with a receipt, until it's cancelled.
#[tokio::test]
async fn an_invoice_is_received_in_two_receipts() {
    let server = Connected::usual().await;
    let mut it = Receiving::new(&server).await;
    let invoice = it.it.issue().await;
    let mut ana = Browser::with(&server, &server.company.ana);
    let mut chefe = Browser::with(&server, &server.company.chefe);

    // The customer kept a part.
    let first = Uuid::now_v7();
    let mut body = it.body(&[(invoice.id, "75.00")], "75.00");
    body["withholdings"] = json!([{
        "document_id": invoice.id, "kind": "IRS", "description": "Artigo 101.º do CIRS", "amount": "25",
    }]);
    let got = ana
        .ask_about(Request::CheckReceipt, first, body.clone())
        .await;
    let check = got.answers(Request::CheckReceipt);
    let sums = json!({"total": "100.00", "received": "75.00", "withheld": "25.00"});
    let expected = json!({
        "date": it.today, "problems": [], "warnings": [], "to_confirm": [], "totals": sums,
        "lines": [{"document_id": invoice.id, "settled": "100.00", "outstanding_after": "29.17"}],
        "fingerprint": check["fingerprint"],
    });
    assert_eq!((got.status, check), (200, expected));

    let got = issue(&mut ana, first, body.clone()).await;
    let issued = got.answers(Request::IssueReceipt);
    assert_eq!((got.status, &issued["id"]), (200, &json!(first)));
    assert_eq!(issued["document_number"], json!("RG R/1"));
    assert_eq!(issued["totals"], sums);
    assert_eq!(issued["lines"][0]["kind"], json!("FT"));
    assert_eq!(issued["customer"]["nif"], json!(invoice.customer_nif));
    assert_eq!(issued["withholdings"][0]["amount"], json!("25.00"));
    assert_eq!(issued["withholdings"][0]["document_id"], json!(invoice.id));
    assert_eq!(issued["cancellation"], Value::Null);
    // The answer got lost, and asking again gives the same one.
    let again = issue(&mut ana, first, body).await;
    assert_eq!(again.answers(Request::IssueReceipt), issued);
    let shown = ana.ask_about(Request::GetReceipt, first, Value::Null).await;
    assert_eq!(shown.answers(Request::GetReceipt), issued);

    let owes = listed(&ana, Request::ListOutstanding, "limit=5").await;
    assert_eq!(owes[0]["id"], json!(invoice.id));
    assert_eq!(
        (&owes[0]["settled"], &owes[0]["outstanding"]),
        (&json!("100.00"), &json!("29.17"))
    );
    assert_eq!(owes[0]["corrects"], Value::Null);

    // The rest, together with another invoice.
    let other = it.it.issue().await;
    let second = Uuid::now_v7();
    let body = it.body(&[(invoice.id, "29.17"), (other.id, "0.83")], "30.00");
    let got = issue(&mut ana, second, body).await;
    assert_eq!(got.status, 200);
    assert_eq!(owed(&mut ana, invoice.id).await, json!(["0.00", "0.00"]));
    let of_invoice = format!("document_id={}", invoice.id);
    let receipts = listed(&ana, Request::ListReceipts, &of_invoice).await;
    let parts: Vec<_> = receipts
        .as_array()
        .unwrap()
        .iter()
        .map(|it| {
            (
                &it["document_number"],
                &it["totals"]["total"],
                &it["of_document"],
            )
        })
        .collect();
    let (r1, r2, all, part, hundred) = (
        json!("RG R/1"),
        json!("RG R/2"),
        json!("30.00"),
        json!("29.17"),
        json!("100.00"),
    );
    assert_eq!(parts, [(&r2, &all, &part), (&r1, &hundred, &hundred)]);
    let every = listed(&ana, Request::ListReceipts, "limit=1").await;
    assert_eq!(
        (every.as_array().unwrap().len(), &every[0]["of_document"]),
        (1, &Value::Null)
    );

    // The invoice can't go before its receipts, and only an administrator cancels them.
    let cancel = json!({"reason": "Valor errado", "original_printed": false, "original_recovered": false, "confirmed": []});
    let got = ana
        .ask_about(Request::CancelReceipt, first, cancel.clone())
        .await;
    got.refuses(Request::CancelReceipt, Code::NotAllowed);
    let got = chefe
        .ask_about(Request::CancelReceipt, first, cancel.clone())
        .await;
    let cancelled = got.answers(Request::CancelReceipt);
    assert_eq!(
        (&cancelled["reason"], &cancelled["user_code"]),
        (&json!("Valor errado"), &json!("chefe"))
    );
    let again = chefe.ask_about(Request::CancelReceipt, first, cancel).await;
    assert_eq!(again.answers(Request::CancelReceipt), cancelled);
    let shown = ana.ask_about(Request::GetReceipt, first, Value::Null).await;
    assert_eq!(
        shown.answers(Request::GetReceipt)["cancellation"],
        cancelled
    );
    assert_eq!(owed(&mut ana, invoice.id).await, json!(["100.00", "0.00"]));
}

/// What is to be given back is never in the list of what is owed. Whatever is there says where it comes from.
#[tokio::test]
async fn the_two_lists_of_what_is_owed() {
    let server = Connected::usual().await;
    let mut it = Receiving::new(&server).await;
    let company = &server.company;
    let ana = Browser::with(&server, &company.ana);
    let (paid, open) = (it.it.issue().await, it.it.issue().await);
    let body = it.body(&[(paid.id, "129.17")], "129.17");
    let mut asker = Browser::with(&server, &company.ana);
    let got = issue(&mut asker, Uuid::now_v7(), body).await;
    assert_eq!(got.status, 200);
    for (kind, invoice) in [("NC", &paid), ("ND", &open)] {
        let series = company.add_series(&mut it.it.app, kind, kind).await;
        let note = company
            .note(&mut it.it.app, series, invoice.id, &[(1, "1", "1")])
            .await;
        it.it.issue_this(note).await;
    }
    let back = listed(&ana, Request::ListOutstanding, "filter=to_return").await;
    assert_eq!(back.as_array().unwrap().len(), 1);
    assert_eq!(
        (&back[0]["id"], &back[0]["to_return"]),
        (&json!(paid.id), &json!("1.23"))
    );
    let owes = listed(&ana, Request::ListOutstanding, "").await;
    let note = owes
        .as_array()
        .unwrap()
        .iter()
        .find(|it| it["kind"] == json!("ND"))
        .unwrap();
    let corrects = json!({"id": open.id, "document_number": open.document_number});
    assert_eq!(
        (owes.as_array().unwrap().len(), &note["corrects"]),
        (2, &corrects)
    );
}

/// With the place of each thing, for the screen to show it there.
#[tokio::test]
async fn a_wrong_receipt_says_all_that_is_wrong() {
    let server = Connected::usual().await;
    let mut it = Receiving::new(&server).await;
    let invoice = it.it.issue().await;
    let mut ana = Browser::with(&server, &server.company.ana);
    let mut body = it.body(&[(invoice.id, "200"), (Uuid::now_v7(), "1")], "1");
    body["payments"][0]["date"] = json!("2999-01-01");
    body["withholdings"] = json!([
        {"document_id": invoice.id, "kind": "IRC", "description": "", "amount": "1"},
        {"document_id": Uuid::now_v7(), "kind": "IRC", "description": "x", "amount": "1"},
        {"document_id": invoice.id, "kind": "IS", "description": "Verba 22.2", "amount": "1"},
    ]);
    let expected = [
        ("more_than_outstanding", "/lines/0/received"),
        ("not_found", "/lines/1/document_id"),
        ("payment_in_future", "/payments/0/date"),
        ("required", "/withholdings/0/description"),
        ("not_in_receipt", "/withholdings/1/document_id"),
        ("not_an_item", "/withholdings/2/description"),
        ("does_not_add_up", "/payments"),
    ];
    let id = Uuid::now_v7();
    let got = ana.ask_about(Request::CheckReceipt, id, body.clone()).await;
    let check = got.answers(Request::CheckReceipt);
    assert_eq!(told(&check["problems"]), expected);
    assert_eq!(check["problems"][0]["value"], json!("129.17"));
    let got = issue(&mut ana, id, body).await;
    let problem = got.refuses(Request::IssueReceipt, Code::InvalidReceipt);
    assert_eq!(told(&errors(&problem)), expected);

    // Someone else writes down the same money in the meantime, and this one only saw what was there before.
    let part = it.body(&[(invoice.id, "100")], "100");
    let part = as_seen(&mut ana, id, part).await;
    let faster = it.body(&[(invoice.id, "20")], "20");
    let got = issue(&mut ana, Uuid::now_v7(), faster).await;
    assert_eq!(got.status, 200);
    let got = ana.ask_about(Request::IssueReceipt, id, part).await;
    got.refuses(Request::IssueReceipt, Code::ReceiptChanged);
    assert_eq!(owed(&mut ana, invoice.id).await, json!(["109.17", "0.00"]));
}

#[tokio::test]
async fn the_same_money_again_needs_confirmation() {
    let server = Connected::usual().await;
    let mut it = Receiving::new(&server).await;
    let invoice = it.it.issue().await;
    let mut ana = Browser::with(&server, &server.company.ana);
    let mut body = it.body(&[(invoice.id, "10")], "10");
    let first = Uuid::now_v7();
    let got = issue(&mut ana, first, body.clone()).await;
    assert_eq!(got.status, 200);
    // The same identifier, after the page was lost: there is nothing left to ask about.
    let got = ana
        .ask_about(Request::CheckReceipt, first, body.clone())
        .await;
    got.refuses(Request::CheckReceipt, Code::AlreadyIssued);
    let other = it.body(&[(invoice.id, "11")], "11");
    let got = issue(&mut ana, first, other).await;
    got.refuses(Request::IssueReceipt, Code::AlreadyIssued);

    let second = Uuid::now_v7();
    let got = ana
        .ask_about(Request::CheckReceipt, second, body.clone())
        .await;
    let check = got.answers(Request::CheckReceipt);
    assert_eq!(told(&check["warnings"]), [("repeated_receipt", "/lines/0")]);
    assert_eq!(check["to_confirm"], json!(["repeated_receipt"]));
    let got = issue(&mut ana, second, body.clone()).await;
    let problem = got.refuses(Request::IssueReceipt, Code::NeedsConfirmation);
    assert_eq!(told(&errors(&problem)), [("repeated_receipt", "/lines/0")]);
    assert_eq!(json!(problem.to_confirm), json!(["repeated_receipt"]));
    body["confirmed"] = json!(["repeated_receipt"]);
    let got = issue(&mut ana, second, body).await;
    assert_eq!(
        got.answers(Request::IssueReceipt)["document_number"],
        json!("RG R/2")
    );
}

/// Both can be right, so nobody has to confirm it. After issuing, a mistake takes cancelling the receipt.
#[tokio::test]
async fn tax_withheld_and_waived_is_told_and_not_asked() {
    let server = Connected::usual().await;
    let mut it = Receiving::new(&server).await;
    let invoice = it.it.issue().await;
    let mut ana = Browser::with(&server, &server.company.ana);
    let mut body = it.body(&[(invoice.id, "10")], "10");
    body["waives_withholding"] = json!(true);
    body["withholdings"] = json!([{
        "document_id": invoice.id, "kind": "IRS", "description": "Artigo 101.º do CIRS", "amount": "2",
    }]);
    let id = Uuid::now_v7();
    let got = ana.ask_about(Request::CheckReceipt, id, body.clone()).await;
    let check = got.answers(Request::CheckReceipt);
    let expected = [("withheld_and_waived", "/waives_withholding")];
    assert_eq!(told(&check["warnings"]), expected);
    assert_eq!(check["to_confirm"], json!([]));
    issue(&mut ana, id, body).await.did(Request::IssueReceipt);
}

/// It says what the law says, and whoever knows that it's right goes on.
#[tokio::test]
async fn cash_in_a_large_sale_can_be_confirmed() {
    let server = Connected::usual().await;
    let mut it = Receiving::new(&server).await;
    let company = &server.company;
    let draft = company.draft(&mut it.it.app).await;
    let dear = format!("update draft_lines set unit_price = 2000 where draft_id = '{draft}'");
    company.run(&mut it.it.app, &dear).await.unwrap();
    let invoice = it.it.issue_this(draft).await;
    let mut ana = Browser::with(&server, &server.company.ana);
    let mut body = it.body(&[(invoice.id, "10")], "10");
    body["payments"][0]["mechanism"] = json!("NU");
    let id = Uuid::now_v7();
    let got = ana.ask_about(Request::CheckReceipt, id, body.clone()).await;
    let check = got.answers(Request::CheckReceipt);
    let expected = [("large_sale_in_cash", "/payments")];
    assert_eq!(told(&check["warnings"]), expected);
    assert_eq!(check["to_confirm"], json!(["large_sale_in_cash"]));
    let got = issue(&mut ana, id, body.clone()).await;
    let problem = got.refuses(Request::IssueReceipt, Code::NeedsConfirmation);
    assert_eq!(told(&errors(&problem)), expected);
    body["confirmed"] = json!(["large_sale_in_cash"]);
    let got = issue(&mut ana, id, body).await;
    got.did(Request::IssueReceipt);
}

/// Someone presses the button twice, or the browser repeats the request.
#[tokio::test]
async fn two_requests_at_once_give_one_receipt() {
    let server = Connected::usual().await;
    let mut it = Receiving::new(&server).await;
    let invoice = it.it.issue().await;
    let mut ana = Browser::with(&server, &server.company.ana);
    let body = it.body(&[(invoice.id, "10")], "10");
    let id = Uuid::now_v7();
    let body = as_seen(&mut ana, id, body).await;
    let asking = ana.asking(Request::IssueReceipt, id, &body);
    let (one, other) = tokio::join!(server.send(&asking), server.send(&asking));
    assert_eq!((one.status, other.status), (200, 200));
    assert_eq!(
        one.answers(Request::IssueReceipt),
        other.answers(Request::IssueReceipt)
    );
    let receipts = listed(&ana, Request::ListReceipts, "").await;
    assert_eq!(receipts.as_array().unwrap().len(), 1);
}

/// Everything at once, or they would correct one thing and be refused for the other.
#[tokio::test]
async fn cancelling_a_receipt_says_all_that_is_missing() {
    let server = Connected::usual().await;
    let mut it = Receiving::new(&server).await;
    let invoice = it.it.issue().await;
    let mut chefe = Browser::with(&server, &server.company.chefe);
    let id = Uuid::now_v7();
    let body = it.body(&[(invoice.id, "10")], "10");
    let got = issue(&mut chefe, id, body).await;
    assert_eq!(got.status, 200);
    let both = [
        ("required", "/reason"),
        ("original_not_recovered", "/original_recovered"),
    ];
    let other = it.it.issue().await;
    for takes in [
        server.company.takes_receipt(id),
        server.company.takes_original(other.id),
    ] {
        server.company.run(&mut it.it.app, &takes).await.unwrap();
    }
    for (request, id, reason, recovered, expected) in [
        (Request::CancelDocument, other.id, " ", false, &both[..]),
        (Request::CancelReceipt, id, " ", false, &both[..]),
        (Request::CancelReceipt, id, " ", true, &both[..1]),
        (Request::CancelReceipt, id, "Engano", false, &both[1..]),
    ] {
        let cancel = json!({"reason": reason, "original_printed": true, "original_recovered": recovered, "confirmed": []});
        let got = chefe.ask_about(request, id, cancel).await;
        let problem = got.refuses(request, Code::InvalidFields);
        assert_eq!(told(&errors(&problem)), expected);
    }
}

/// The accountant sees everything and changes nothing.
#[tokio::test]
async fn whoever_only_reads_passes_no_receipts() {
    let server = Connected::usual().await;
    let mut it = Receiving::new(&server).await;
    let invoice = it.it.issue().await;
    let mut ana = Browser::with(&server, &server.company.ana);
    let reader = server
        .company
        .invite(&mut it.it.app, "conta", "reader")
        .await;
    let mut conta = Browser::with(&server, &reader);
    let (id, body) = (Uuid::now_v7(), it.body(&[(invoice.id, "10")], "10"));
    let got = conta
        .ask_about(Request::CheckReceipt, id, body.clone())
        .await;
    assert_eq!(got.status, 200);
    let got = issue(&mut conta, id, body.clone()).await;
    got.refuses(Request::IssueReceipt, Code::NotAllowed);
    assert_eq!(issue(&mut ana, id, body).await.status, 200);
    let got = conta.ask_about(Request::GetReceipt, id, Value::Null).await;
    assert_eq!(got.status, 200);
    for request in [Request::ListReceipts, Request::ListOutstanding] {
        assert_eq!(
            listed(&conta, request, "").await.as_array().unwrap().len(),
            1
        );
    }
    // An accountant can print it too, and only the first one is the original.
    for is_original in [true, false] {
        let shown = conta.gets(Request::GetReceipt, id).await;
        assert_eq!(shown["original_printed"], json!(!is_original));
        let printed = conta.gets(Request::PrintReceipt, id).await;
        assert_eq!(printed["is_original"], json!(is_original));
        assert_eq!(printed["file_name"], json!("RG-R-1.pdf"));
        assert!(printed["pdf"].as_str().unwrap().starts_with("JVBERi0"));
    }
    let cancel = json!({"reason": "x", "original_printed": true, "original_recovered": true, "confirmed": []});
    let got = conta.ask_about(Request::CancelReceipt, id, cancel).await;
    got.refuses(Request::CancelReceipt, Code::NotAllowed);
    let got = conta
        .ask_about(Request::GetReceipt, Uuid::now_v7(), Value::Null)
        .await;
    got.refuses(Request::GetReceipt, Code::NotFound);
}

/// Midnight can come between the two, and then it would have a day that nobody saw.
#[tokio::test]
async fn issuing_needs_the_day_that_checking_showed() {
    let server = Connected::usual().await;
    let mut it = Receiving::new(&server).await;
    let invoice = it.it.issue().await;
    let mut ana = Browser::with(&server, &server.company.ana);
    let (id, mut body) = (Uuid::now_v7(), it.body(&[(invoice.id, "10")], "10"));
    body["date"] = Value::Null;
    let got = ana.ask_about(Request::CheckReceipt, id, body.clone()).await;
    let check = got.answers(Request::CheckReceipt);
    assert_eq!(
        (&check["problems"], &check["date"]),
        (&json!([]), &json!(it.today))
    );
    let got = issue(&mut ana, id, body.clone()).await;
    let problem = got.refuses(Request::IssueReceipt, Code::InvalidReceipt);
    assert_eq!(told(&errors(&problem)), [("required", "/date")]);
    body["date"] = check["date"].clone();
    let got = issue(&mut ana, id, body).await;
    assert_eq!(got.answers(Request::IssueReceipt)["date"], json!(it.today));
}

/// Whoever is waiting for the receipt gets to know why there is none, and what to do. No number is used.
#[tokio::test]
async fn a_receipt_that_can_not_be_signed_says_why() {
    let mut server = alone().await;
    let session = server.company.ana.clone();
    let (body, id) = {
        let mut it = Receiving::new(&server).await;
        let invoice = it.it.issue().await;
        (it.body(&[(invoice.id, "10")], "10"), Uuid::now_v7())
    };
    let mut admin = server.place.postgres.connect(ADMIN).await;
    let right: Vec<u8> = sqlx::query_scalar("select public_key from signing_keys")
        .fetch_one(&mut admin)
        .await
        .unwrap();
    for (key, code) in [
        (Some(&b"another"[..]), Code::KeyReused),
        (None, Code::KeyNotProved),
    ] {
        know_key(&server, key).await;
        let mut ana = Browser::with(&server, &session);
        let got = issue(&mut ana, id, body.clone()).await;
        got.refuses(Request::IssueReceipt, code);
    }
    know_key(&server, Some(&right)).await;
    Arc::get_mut(&mut server.place).unwrap().signing.kill();
    let mut ana = Browser::with(&server, &session);
    let got = issue(&mut ana, id, body.clone()).await;
    got.refuses(Request::IssueReceipt, Code::SigningUnavailable);
    Arc::get_mut(&mut server.place).unwrap().signing.restart();
    let mut ana = Browser::with(&server, &session);
    let got = issue(&mut ana, id, body).await;
    let issued = got.answers(Request::IssueReceipt);
    assert_eq!(issued["document_number"], json!("RG R/1"));
}
