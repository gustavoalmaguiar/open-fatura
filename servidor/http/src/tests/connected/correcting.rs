// SPDX-License-Identifier: AGPL-3.0-or-later
//! Notes and cancelling. The cases are in docs/servidor-http.md.

use super::drafting::*;
use super::*;

/// An invoice of 4 units at 10.00, with 23% of VAT: 49.20.
pub(super) async fn four_units(ana: &mut Browser<'_>) -> Uuid {
    let (id, mut body) = (Uuid::now_v7(), sale(&ana.server.company));
    body["lines"][0]["quantity"] = json!("4");
    assert_eq!(ana.save(id, None, &body).await.status, 201);
    issue(ana, id).await;
    id
}

async fn issue(ana: &mut Browser<'_>, draft: Uuid) -> Value {
    let check = ana.gets(Request::CheckDraft, draft).await;
    let seen = ana.seen(draft).await;
    let got = ana.issue(draft, &seen).await;
    assert_eq!(got.status, 200);
    let issued = got.answers(Request::IssueDraft);
    // Whoever reviews it sees what the document says.
    let lines = issued["lines"].as_array().unwrap().iter();
    let amounts: Vec<_> = lines.map(|it| it["amounts"].clone()).collect();
    assert_eq!(json!(amounts), check["lines"]);
    assert_eq!(issued["totals"], check["totals"]);
    let after = &check["invoice_after"];
    match issued["corrects"]["id"].as_str() {
        Some(invoice) => {
            let shown = ana.gets(Request::GetDocument, invoice.parse().unwrap());
            let shown = shown.await;
            for name in ["outstanding", "to_return"] {
                assert_eq!(after[name], shown[name], "{name}");
            }
        }
        None => assert_eq!(after, &Value::Null),
    }
    issued
}

async fn save_note(ana: &Browser<'_>, id: Uuid, revision: Option<i64>, body: &Value) -> Got {
    let asking = ana.asking(Request::SaveNote, id, body);
    ana.server.send(&since(asking, revision)).await
}

/// Saves it, sees that it reads as it was written, and issues it.
pub(super) async fn correct(ana: &mut Browser<'_>, body: &Value) -> Uuid {
    let id = Uuid::now_v7();
    let got = save_note(ana, id, None, body).await;
    assert_eq!(
        (got.status, id),
        (201, id_of(&got.answers(Request::SaveNote)))
    );
    let shown = ana.gets(Request::GetDraft, id).await;
    assert_eq!(shown["corrects"]["correction"], body["correction"]);
    issue(ana, id).await;
    id
}

fn id_of(it: &Value) -> Uuid {
    it["id"].as_str().unwrap().parse().unwrap()
}

/// Some units of the first line.
fn change(units: &str, change: &Value) -> Value {
    json!({"lines": [{
        "line_number": 1, "change": change, "units": units, "description": null,
        "tax_point_date": null,
    }]})
}

pub(super) fn returned(units: &str) -> Value {
    change(units, &json!({"returned": {"unit_value": null}}))
}

async fn series(server: &Connected, kind: &str) -> Uuid {
    let app = &mut server.place.postgres.connect(APP).await;
    server.company.add_series(app, kind, kind).await
}

/// The codes and the places of what was refused.
fn refused(got: &Got, request: Request) -> Vec<(String, String)> {
    let problem = got.refuses(request, Code::InvalidFields);
    let errors = json!(problem.errors);
    let owned = |(code, place): (&str, &str)| (code.to_string(), place.to_string());
    told(&errors).into_iter().map(owned).collect()
}

fn is(code: &str, place: &str) -> Vec<(String, String)> {
    vec![(code.into(), place.into())]
}

/// Everything that someone does with an invoice that was wrong, until it's gone.
#[tokio::test]
async fn an_invoice_is_credited_in_parts_and_cancelled_after_its_notes() {
    let server = Connected::usual().await;
    let mut ana = Browser::with(&server, &server.company.ana);
    let mut chefe = Browser::with(&server, &server.company.chefe);
    let credit = series(&server, "NC").await;
    let invoice = four_units(&mut ana).await;
    let first = ana.gets(Request::GetCorrectable, invoice).await;
    assert_eq!(first["document_number"], json!("FT A/1"));
    assert_eq!(
        (&first["cancelled"], &first["credited"], &first["notes"]),
        (&json!(false), &json!(false), &json!([]))
    );
    let line = &first["lines"][0];
    assert_eq!(
        (
            &line["units_left"],
            &line["value_left"],
            &line["unit_price_now"]
        ),
        (&json!("4"), &json!("40"), &json!("10"))
    );

    // One unit comes back, and the others cost one euro less.
    let one = correct(&mut ana, &note(credit, invoice, &returned("1"))).await;
    let shown = ana.gets(Request::GetDocument, invoice).await;
    assert_eq!(shown["outstanding"], json!("36.90"));
    let less = change("3", &json!({"less": {"by": "1"}}));
    let two = correct(&mut ana, &note(credit, invoice, &less)).await;
    let shown = ana.gets(Request::GetDocument, invoice).await;
    assert_eq!(shown["outstanding"], json!("33.21"));
    let now = ana.gets(Request::GetCorrectable, invoice).await;
    let line = &now["lines"][0];
    assert_eq!(
        (
            &line["units_left"],
            &line["value_left"],
            &line["unit_price_now"]
        ),
        (&json!("3"), &json!("27"), &json!("9"))
    );
    assert_eq!(line["left_of_returned"], json!("0"));
    assert_eq!(
        (&now["left"][0]["base"], &now["left"][0]["vat"]),
        (&json!("27.00"), &json!("6.21"))
    );
    assert_eq!(now["notes"].as_array().unwrap().len(), 2);

    // Then all the rest.
    let three = correct(&mut ana, &everything(credit, invoice)).await;
    let shown = ana.gets(Request::GetDocument, invoice).await;
    assert_eq!(shown["outstanding"], json!("0.00"));
    let gone = ana.gets(Request::GetCorrectable, invoice).await;
    assert_eq!(
        (&gone["credited"], &gone["left"]),
        (&json!(true), &json!([]))
    );
    let got = save_note(&ana, Uuid::now_v7(), None, &everything(credit, invoice)).await;
    let expected = is("already_credited", "/invoice_id");
    assert_eq!(refused(&got, Request::SaveNote), expected);
    // Whoever still has the other tab open finds out that this one was issued.
    let got = save_note(&ana, three, Some(1), &everything(credit, invoice)).await;
    got.refuses(Request::SaveNote, Code::DraftIssued);

    let cancel = Request::CancelDocument;
    let got = ana.ask_about(cancel, three, cancelling()).await;
    got.refuses(cancel, Code::NotAllowed);
    let got = chefe.ask_about(cancel, invoice, cancelling()).await;
    assert_eq!(refused(&got, cancel), is("has_notes", ""));
    let got = chefe.ask_about(cancel, three, cancelling()).await;
    assert_eq!(got.status, 200);
    let shown = ana.gets(Request::GetDocument, invoice).await;
    assert_eq!(shown["outstanding"], json!("33.21"));
    let got = chefe.ask_about(cancel, invoice, cancelling()).await;
    assert_eq!(refused(&got, cancel), is("has_notes", ""));
    for id in [two, one, invoice] {
        let got = chefe.ask_about(cancel, id, cancelling()).await;
        assert_eq!(got.status, 200);
        let shown = ana.gets(Request::GetDocument, id).await;
        assert_eq!(shown["cancellation"], got.answers(cancel));
    }
    let gone = ana.gets(Request::GetCorrectable, invoice).await;
    assert_eq!(
        (&gone["cancelled"], &gone["notes"]),
        (&json!(true), &json!([]))
    );
}

/// Each refusal says what is wrong with what was sent, and nothing is cancelled.
#[tokio::test]
async fn a_document_that_can_not_be_cancelled_says_why() {
    let server = Connected::usual().await;
    let mut chefe = Browser::with(&server, &server.company.chefe);
    let invoice = four_units(&mut chefe).await;
    let cancel = Request::CancelDocument;
    let too_long = "é".repeat(51);
    // Nobody has the original yet, so nobody is asked where it is. Then someone takes it.
    let mut unseen = cancelling();
    let mut app = server.place.postgres.connect(APP).await;
    let takes = server.company.takes_original(invoice);
    server.company.run(&mut app, &takes).await.unwrap();
    for (reason, expected) in [
        (
            "Engano",
            &[("original_was_printed", "/original_printed")][..],
        ),
        (
            "",
            &[
                ("required", "/reason"),
                ("original_was_printed", "/original_printed"),
            ],
        ),
    ] {
        unseen["reason"] = json!(reason);
        let got = chefe.ask_about(cancel, invoice, unseen.clone()).await;
        let problem = got.refuses(cancel, Code::InvalidFields);
        assert_eq!(told(&json!(problem.errors)), expected);
    }
    // From here on, they saw it, and it came back.
    let cancelling = || {
        let mut body = cancelling();
        body["original_printed"] = json!(true);
        body["original_recovered"] = json!(true);
        body
    };
    for (name, value, code) in [
        ("original_recovered", json!(false), "original_not_recovered"),
        ("reason", json!(""), "required"),
        ("reason", json!("  "), "required"),
        ("reason", json!(too_long), "too_long"),
        ("reason", json!("a\u{1}"), "invalid_characters"),
        ("reason", json!("a\0"), "invalid_characters"),
    ] {
        let mut body = cancelling();
        body[name] = value;
        let got = chefe.ask_about(cancel, invoice, body).await;
        assert_eq!(refused(&got, cancel), is(code, &format!("/{name}")));
    }
    // The other tests are in the same database.
    let behind = format!(
        "update series set last_saved_at = now() + interval '1 hour' where id = '{}'",
        server.company.series[0]
    );
    super::drafting::change(&server, &behind).await;
    // First what has to be corrected, and only then what has to be confirmed.
    let mut body = cancelling();
    body["reason"] = json!("");
    let got = chefe.ask_about(cancel, invoice, body).await;
    assert_eq!(refused(&got, cancel), is("required", "/reason"));
    let got = chefe.ask_about(cancel, invoice, cancelling()).await;
    let problem = got.refuses(cancel, Code::NeedsConfirmation);
    assert_eq!(json!(problem.to_confirm), json!(["clock_behind"]));
    let shown = chefe.gets(Request::GetDocument, invoice).await;
    assert_eq!(shown["cancellation"], Value::Null);
    let mut body = cancelling();
    body["confirmed"] = json!(["clock_behind"]);
    assert_eq!(chefe.ask_about(cancel, invoice, body).await.status, 200);
}

/// The rate that the notes after it used came from the correction.
#[tokio::test]
async fn notes_around_a_correction_of_vat_go_from_the_last() {
    let server = Connected::usual().await;
    let mut chefe = Browser::with(&server, &server.company.chefe);
    let credit = series(&server, "NC").await;
    let invoice = four_units(&mut chefe).await;
    let vat = json!({"vat": {"price_without_vat": false, "lines": [{
        "line_number": 1, "vat_category": "RED", "vat_percent": "6", "exemption_code": null,
        "description": null, "tax_point_date": null,
    }]}});
    let correction = correct(&mut chefe, &note(credit, invoice, &vat)).await;
    let shown = chefe.gets(Request::GetDocument, correction).await;
    let amounts = json!({"net": null, "corrected_vat": "6.80"});
    assert_eq!(shown["lines"][0]["amounts"], amounts);
    let now = chefe.gets(Request::GetCorrectable, invoice).await;
    assert_eq!(now["lines"][0]["vat_percent"], json!("6"));
    assert_eq!(now["left"].as_array().unwrap().len(), 1);
    let last = correct(&mut chefe, &everything(credit, invoice)).await;
    let gone = chefe.gets(Request::GetCorrectable, invoice).await;
    assert_eq!(
        (&gone["credited"], &gone["left"]),
        (&json!(true), &json!([]))
    );
    let cancel = Request::CancelDocument;
    let got = chefe.ask_about(cancel, correction, cancelling()).await;
    assert_eq!(refused(&got, cancel), is("has_later_notes", ""));
    for id in [last, correction, invoice] {
        let got = chefe.ask_about(cancel, id, cancelling()).await;
        assert_eq!(got.status, 200);
    }
}

/// The document says whether it was cancelled, and asking again gives what the first one did.
#[tokio::test]
async fn a_lost_answer_is_asked_again_here_too() {
    let server = Connected::usual().await;
    let mut chefe = Browser::with(&server, &server.company.chefe);
    let credit = series(&server, "NC").await;
    let invoice = four_units(&mut chefe).await;
    let id = Uuid::now_v7();
    let body = note(credit, invoice, &returned("1"));
    let save = since(chefe.asking(Request::SaveNote, id, &body), None);
    lose(&server, &save).await;
    let got = server.send(&save).await;
    let saved = got.answers(Request::SaveNote);
    assert_eq!((got.status, &saved["revision"]), (201, &json!(1)));

    let cancel = Request::CancelDocument;
    lose(&server, &chefe.asking(cancel, invoice, &cancelling())).await;
    let shown = chefe.gets(Request::GetDocument, invoice).await;
    let mut other = cancelling();
    other["reason"] = json!("Outro motivo");
    // Nobody took it, so this would be refused if it hadn't been cancelled yet.
    other["original_printed"] = json!(true);
    for body in [cancelling(), other] {
        let again = chefe.ask_about(cancel, invoice, body).await;
        assert_eq!(again.answers(cancel), shown["cancellation"]);
    }
    assert_eq!(shown["cancellation"]["reason"], json!("Cliente errado"));
}

/// The place is the one of what the person sent, and not of the draft that the server makes from it.
#[tokio::test]
async fn a_note_that_can_not_be_saved_says_where() {
    let server = Connected::usual().await;
    let mut ana = Browser::with(&server, &server.company.ana);
    let (credit, debit) = (series(&server, "NC").await, series(&server, "ND").await);
    let sales = server.company.series[0];
    let invoice = four_units(&mut ana).await;
    let less = |by: &str| change("1", &json!({"less": {"by": by}}));
    let more = change("1", &json!({"more": {"by": "1"}}));
    let mut other_line = returned("1");
    other_line["lines"][0]["line_number"] = json!(2);
    let first = "/correction/lines/0";
    for (series, correction, code, place) in [
        (
            credit,
            more,
            "only_in_debit_notes",
            format!("{first}/change"),
        ),
        (
            debit,
            returned("1"),
            "only_in_credit_notes",
            format!("{first}/change"),
        ),
        (
            credit,
            other_line,
            "not_found",
            format!("{first}/line_number"),
        ),
        (credit, returned("-1"), "negative", format!("{first}/units")),
        (credit, returned("1,5"), "invalid", format!("{first}/units")),
        (
            credit,
            less("-1"),
            "negative",
            format!("{first}/change/less/by"),
        ),
        (
            credit,
            less("1,5"),
            "invalid",
            format!("{first}/change/less/by"),
        ),
        (sales, returned("1"), "wrong_series", "/series_id".into()),
        (Uuid::nil(), returned("1"), "not_found", "/series_id".into()),
    ] {
        let body = note(series, invoice, &correction);
        let got = save_note(&ana, Uuid::now_v7(), None, &body).await;
        assert_eq!(refused(&got, Request::SaveNote), is(code, &place));
    }
    // An invoice isn't there for whoever asks for what isn't one.
    let got = save_note(&ana, Uuid::now_v7(), None, &everything(credit, credit)).await;
    assert_eq!(
        refused(&got, Request::SaveNote),
        is("not_found", "/invoice_id")
    );
    let vat = json!({"vat": {"price_without_vat": true, "lines": []}});
    let got = save_note(&ana, Uuid::now_v7(), None, &note(debit, invoice, &vat)).await;
    let expected = is("required", "/correction/vat/lines");
    assert_eq!(refused(&got, Request::SaveNote), expected);
    let one = correct(&mut ana, &note(credit, invoice, &returned("1"))).await;
    let got = save_note(&ana, Uuid::now_v7(), None, &everything(credit, one)).await;
    let expected = is("not_an_invoice", "/invoice_id");
    assert_eq!(refused(&got, Request::SaveNote), expected);
    for id in [one, credit] {
        let got = ana
            .ask_about(Request::GetCorrectable, id, Value::Null)
            .await;
        got.refuses(Request::GetCorrectable, Code::NotFound);
    }
    // The draft of an invoice stays one.
    let draft = ana.draft().await;
    let got = save_note(&ana, draft, Some(1), &everything(credit, invoice)).await;
    assert_eq!(refused(&got, Request::SaveNote), is("other_draft", ""));
    let shown = ana.gets(Request::GetDraft, draft).await;
    assert_eq!(
        (&shown["revision"], &shown["corrects"]),
        (&json!(1), &Value::Null)
    );
}

/// What was everything isn't any more, and nobody issues that without seeing it.
#[tokio::test]
async fn another_note_comes_before_the_one_for_everything() {
    let server = Connected::usual().await;
    let mut ana = Browser::with(&server, &server.company.ana);
    let credit = series(&server, "NC").await;
    let invoice = four_units(&mut ana).await;
    let (id, body) = (Uuid::now_v7(), everything(credit, invoice));
    assert_eq!(save_note(&ana, id, None, &body).await.status, 201);
    let seen = ana.seen(id).await;
    correct(&mut ana, &note(credit, invoice, &returned("1"))).await;
    let got = ana.issue(id, &seen).await;
    got.refuses(Request::IssueDraft, Code::DraftChanged);
    let check = ana.gets(Request::CheckDraft, id).await;
    let found = told(&check["problems"]);
    assert!(
        found.contains(&("too_much_quantity", "/lines/0/quantity")),
        "{found:?}"
    );
    let shown = ana.gets(Request::GetDraft, id).await;
    assert_eq!(shown["corrects"]["correction"], returned("4"));
    // Choosing it again is enough.
    let got = save_note(&ana, id, Some(1), &body).await;
    assert_eq!(got.status, 200);
    let shown = ana.gets(Request::GetDraft, id).await;
    assert_eq!(shown["corrects"]["correction"], body["correction"]);
    issue(&mut ana, id).await;
    let gone = ana.gets(Request::GetCorrectable, invoice).await;
    assert_eq!(gone["credited"], json!(true));
}

/// The tables take any category in a draft. It can't be issued, but people still see it.
#[tokio::test]
async fn a_note_with_an_unknown_category_still_shows() {
    let server = Connected::usual().await;
    let mut ana = Browser::with(&server, &server.company.ana);
    let credit = series(&server, "NC").await;
    let invoice = four_units(&mut ana).await;
    let vat = json!({"vat": {"price_without_vat": false, "lines": [{
        "line_number": 1, "vat_category": "RED", "vat_percent": "6", "exemption_code": null,
        "description": null, "tax_point_date": null,
    }]}});
    let id = Uuid::now_v7();
    let got = save_note(&ana, id, None, &note(credit, invoice, &vat)).await;
    assert_eq!(got.status, 201);
    let app = &mut server.place.postgres.connect(APP).await;
    let odd = format!("update draft_lines set vat_category = 'XYZ' where draft_id = '{id}'");
    server.company.run(app, &odd).await.unwrap();
    let shown = ana.gets(Request::GetDraft, id).await;
    assert_eq!(shown["corrects"]["correction"], Value::Null);
    assert_eq!(shown["lines"][0]["vat_category"], json!("XYZ"));
}

/// Records that this document was paid. `receiving` does it through the requests.
async fn receive(server: &Connected, document: Uuid, amount: &str) -> Uuid {
    let series = series(server, "RG").await;
    let mut ana = Browser::with(server, &server.company.ana);
    let shown = ana.gets(Request::GetDocument, document).await;
    let content = ReceiptContent {
        series_id: series,
        date: Some(shown["date"].as_str().unwrap().into()),
        lines: vec![ReceiptContentLine {
            document_id: document,
            received: amount.into(),
        }],
        payments: vec![ReceiptContentPayment {
            mechanism: "TB".into(),
            amount: Some(amount.into()),
            date: shown["date"].as_str().unwrap().into(),
        }],
        withholdings: Vec::new(),
        waives_withholding: false,
    };
    let request = ReceiptRequest {
        company: server.company.id,
        session: &server.company.ana,
        receipt: Uuid::now_v7(),
        content: &content,
        seen: None,
        confirmed: &[],
    };
    let issued = server.services.issuer.issue_as_seen(request).await;
    issued.unwrap();
    request.receipt
}

async fn cancel_receipt(server: &Connected, receipt: Uuid) {
    let request = CancelReceiptRequest {
        company: server.company.id,
        session: &server.company.chefe,
        receipt,
        reason: "Engano",
        original_printed: false,
        original_recovered: false,
        confirmed: &[],
    };
    let cancelled = server.services.issuer.cancel_receipt(request).await;
    cancelled.unwrap();
}

/// A receipt says which invoice it settles, so that one can't go before it.
#[tokio::test]
async fn an_invoice_that_was_paid_is_cancelled_after_its_receipt() {
    let server = Connected::usual().await;
    let mut chefe = Browser::with(&server, &server.company.chefe);
    let invoice = four_units(&mut chefe).await;
    let receipt = receive(&server, invoice, "49.20").await;
    assert_eq!(owed(&mut chefe, invoice).await, json!(["0.00", "0.00"]));
    let cancel = Request::CancelDocument;
    let got = chefe.ask_about(cancel, invoice, cancelling()).await;
    assert_eq!(refused(&got, cancel), is("has_receipts", ""));
    let shown = chefe.gets(Request::GetDocument, invoice).await;
    assert_eq!(shown["cancellation"], Value::Null);
    cancel_receipt(&server, receipt).await;
    let got = chefe.ask_about(cancel, invoice, cancelling()).await;
    assert_eq!(got.status, 200);
    assert_eq!(owed(&mut chefe, invoice).await, json!([null, null]));
}

/// The money has to go back, and the program says how much. The receipt stays, because it was received.
#[tokio::test]
async fn a_note_over_a_paid_invoice_says_what_to_give_back() {
    let server = Connected::usual().await;
    let mut chefe = Browser::with(&server, &server.company.chefe);
    let (credit, debit) = (series(&server, "NC").await, series(&server, "ND").await);
    let invoice = four_units(&mut chefe).await;
    receive(&server, invoice, "40.00").await;
    assert_eq!(owed(&mut chefe, invoice).await, json!(["9.20", "0.00"]));
    // Nobody pays a credit note, and a debit note is owed apart.
    let more = change("4", &json!({"more": {"by": "1"}}));
    let raised = correct(&mut chefe, &note(debit, invoice, &more)).await;
    assert_eq!(owed(&mut chefe, raised).await, json!(["4.92", "0.00"]));
    assert_eq!(owed(&mut chefe, invoice).await, json!(["9.20", "0.00"]));
    // First it takes what wasn't paid yet, and only then what was.
    let one = correct(&mut chefe, &note(credit, invoice, &returned("1"))).await;
    assert_eq!(owed(&mut chefe, invoice).await, json!(["0.00", "3.10"]));
    assert_eq!(owed(&mut chefe, one).await, json!([null, null]));
    let all = correct(&mut chefe, &everything(credit, invoice)).await;
    assert_eq!(owed(&mut chefe, invoice).await, json!(["0.00", "40.00"]));
    assert_eq!(owed(&mut chefe, raised).await, json!(["4.92", "0.00"]));
    let got = chefe
        .ask_about(Request::CancelDocument, all, cancelling())
        .await;
    assert_eq!(got.status, 200);
    assert_eq!(owed(&mut chefe, invoice).await, json!(["0.00", "3.10"]));
}

/// Whoever asks hears that the company isn't there for now, and not that someone changed a document.
#[tokio::test]
async fn what_a_newer_version_wrote_stops_nobody() {
    // The others share theirs.
    let place = Arc::new(Place::new().await);
    let server = Connected::start_in(place, Limits::default(), Screens::default()).await;
    let invoice = Issuing::new(&server).await.issue().await.id;
    let mut admin = server.place.postgres.connect(ADMIN).await;
    let newer = "set session_replication_role = replica;
        update documents set customer_name = 'Outro';
        create or replace function tables_version() returns bigint
            language sql immutable as 'select 9999::bigint'";
    admin.execute(newer).await.unwrap();
    let mut ana = Browser::with(&server, &server.company.ana);
    let got = ana
        .ask_about(Request::GetDocument, invoice, Value::Null)
        .await;
    got.refuses(Request::GetDocument, Code::CompanyUnavailable);
    let stopped = "select count(*) from integrity_failures";
    let stopped: i64 = sqlx::query_scalar(stopped)
        .fetch_one(&mut admin)
        .await
        .unwrap();
    assert_eq!(stopped, 0);
}
