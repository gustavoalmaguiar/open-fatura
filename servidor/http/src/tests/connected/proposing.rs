// SPDX-License-Identifier: AGPL-3.0-or-later
//! What a new line probably has, as the screens ask for it.

use super::drafting::told;
use super::*;

fn product(usual: &Value) -> Value {
    json!({"code": null, "kind": "S", "description": "Consultoria", "unit": "h", "usual": usual})
}

fn usual(price: &str, category: &str, reason: Option<&str>) -> Value {
    json!({"unit_price": price, "vat_category": category, "exemption_code": reason})
}

impl Browser<'_> {
    async fn proposes(&self, product: Uuid, query: &str) -> Got {
        let asking = self.asking(Request::ProposeLine, product, &Value::Null);
        self.server.send(&asking.query(query)).await
    }
}

#[tokio::test]
async fn a_new_line_starts_with_what_is_known() {
    let server = Connected::usual().await;
    let mut ana = Browser::with(&server, &server.company.ana);
    let (request, id) = (Request::SaveProduct, server.company.product);
    let terms = usual("60.00", "ISE", Some("M07"));
    let got = ana.save_as(request, id, Some(1), &product(&terms)).await;
    let saved = got.answers(request);
    let kept = usual("60", "ISE", Some("M07"));
    assert_eq!((&saved["usual"], &saved["revision"]), (&kept, &json!(2)));
    // A screen that doesn't show them changes nothing.
    let got = ana
        .save_as(request, id, Some(2), &product(&Value::Null))
        .await;
    assert_eq!(got.answers(request), saved);
    let list = ana.gets(Request::ListProducts, Uuid::nil()).await;
    assert_eq!(list["items"][0]["usual"], kept);

    let got = ana.proposes(id, "date=2026-12-28").await;
    let first = got.answers(Request::ProposeLine);
    let price = json!({"source": "record", "unit_price": "60", "sale": null, "changed_on": null});
    assert_eq!(
        (&first["price_options"], &first["ended_exemption"]),
        (&json!([price]), &Value::Null)
    );
    let vat = json!({"source": "record", "tax_region": "PT", "vat_category": "ISE",
        "vat_percent": "0", "exemption_code": "M07",
        "exemption_mention": "Isento artigo 9.º do CIVA", "sale": null, "changed_on": null});
    assert_eq!(
        (&first["vat_options"][0], &first["date"]),
        (&vat, &json!("2026-12-28"))
    );

    // The customer already bought it.
    let draft = ana.draft().await;
    let seen = ana.seen(draft).await;
    assert_eq!(ana.issue(draft, &seen).await.status, 200);
    let customer = server.company.customer;
    let got = ana.proposes(id, &format!("customer_id={customer}")).await;
    let then = got.answers(Request::ProposeLine);
    assert_eq!(then["price_options"][0]["source"], json!("last_sale"));
    assert_eq!(then["vat_options"][0]["source"], json!("last_sale"));
    assert_eq!(
        then["price_options"][0]["sale"]["document"]["id"],
        json!(draft)
    );
    assert_eq!(then["usual"], kept);
}

#[tokio::test]
async fn what_is_wrong_in_the_usual_terms_has_its_place() {
    let server = Connected::usual().await;
    let ana = Browser::with(&server, &server.company.ana);
    let (request, id) = (Request::SaveProduct, server.company.product);
    let wrong = product(&usual("-1", "ISE", None));
    let got = ana.save_as(request, id, Some(1), &wrong).await;
    let problem = got.refuses(request, Code::InvalidFields);
    let expected = [
        ("negative", "/usual/unit_price"),
        ("required", "/usual/exemption_code"),
    ];
    assert_eq!(told(&json!(problem.errors)), expected);
    for (query, place) in [
        ("date=2026-02-30", "/date"),
        ("tax_point_date=", "/tax_point_date"),
        ("customer_id=x", ""),
        ("other=1", ""),
    ] {
        let got = ana.proposes(id, query).await;
        let problem = got.refuses(Request::ProposeLine, Code::InvalidRequest);
        assert_eq!(
            told(&json!(problem.errors)),
            [("invalid", place)],
            "{query}"
        );
    }
    let nobody = format!("customer_id={}", Uuid::now_v7());
    let got = ana.proposes(id, &nobody).await;
    got.refuses(Request::ProposeLine, Code::NotFound);
}

/// The answers are the ones of one line at a time.
#[tokio::test]
async fn several_lines_are_proposed_at_once() {
    let server = Connected::usual().await;
    let ana = Browser::with(&server, &server.company.ana);
    let id = server.company.product;
    let terms = usual("60.00", "NOR", None);
    let got = ana
        .save_as(Request::SaveProduct, id, Some(1), &product(&terms))
        .await;
    assert_eq!(got.status, 200);
    let customer = server.company.customer;
    let line = |product: Uuid, day: Value| json!({"product_id": product, "tax_point_date": day});
    let ask = async |lines: Value| {
        let body = json!({"customer_id": customer, "date": "2026-12-28", "lines": lines});
        let asking = ana.asking(Request::ProposeLines, Uuid::nil(), &body);
        server.send(&asking).await
    };
    let lines = json!([line(id, Value::Null), line(id, json!("2026-12-01"))]);
    let all = ask(lines).await.answers(Request::ProposeLines);
    let mut one_by_one = Vec::new();
    for day in ["", "&tax_point_date=2026-12-01"] {
        let query = format!("customer_id={customer}&date=2026-12-28{day}");
        let got = ana.proposes(id, &query).await;
        one_by_one.push(got.answers(Request::ProposeLine));
    }
    assert_eq!(all["lines"], json!(one_by_one));
    let lines = json!([line(id, Value::Null), line(customer, Value::Null)]);
    let got = ask(lines).await;
    let problem = got.refuses(Request::ProposeLines, Code::InvalidFields);
    let expected = [("not_found", "/lines/1/product_id")];
    assert_eq!(told(&json!(problem.errors)), expected);
}

/// Such as an accountant, who finds what is wrong in a record, and doesn't write invoices.
#[tokio::test]
async fn whoever_only_reads_sees_the_usual_terms_and_no_proposal() {
    let server = Connected::usual().await;
    let ana = Browser::with(&server, &server.company.ana);
    let (request, id) = (Request::SaveProduct, server.company.product);
    let terms = usual("61.37", "NOR", None);
    let got = ana.save_as(request, id, Some(1), &product(&terms)).await;
    assert_eq!(got.status, 200);
    let app = &mut server.place.postgres.connect(APP).await;
    let session = server.company.invite(app, "conta", "reader").await;
    let mut reader = Browser::with(&server, &session);
    assert_eq!(reader.gets(Request::GetProduct, id).await["usual"], terms);
    let list = reader.gets(Request::ListProducts, Uuid::nil()).await;
    assert_eq!(list["items"][0]["usual"], terms);
    let got = reader.proposes(id, "").await;
    got.refuses(Request::ProposeLine, Code::NotAllowed);
}
