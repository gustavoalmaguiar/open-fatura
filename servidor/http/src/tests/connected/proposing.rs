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

/// Such as an accountant, who finds what is wrong in a record, and doesn't write invoices.
#[tokio::test]
async fn whoever_only_reads_sees_the_usual_terms_and_no_proposal() {
    let server = Connected::usual().await;
    let ana = Browser::with(&server, &server.company.ana);
    let (request, id) = (Request::SaveProduct, server.company.product);
    let terms = usual("61.37", "NOR", None);
    let got = ana.save_as(request, id, Some(1), &product(&terms)).await;
    assert_eq!(got.status, 200);
    let without =
        json!({"code": "Z", "kind": "P", "description": "Zinco", "unit": "kg", "usual": null});
    let got = ana.save_as(request, Uuid::now_v7(), None, &without).await;
    assert_eq!(got.status, 201);
    let app = &mut server.place.postgres.connect(APP).await;
    let session = server.company.invite(app, "conta", "reader").await;
    let mut reader = Browser::with(&server, &session);
    assert_eq!(reader.gets(Request::GetProduct, id).await["usual"], terms);
    let list = reader.gets(Request::ListProducts, Uuid::nil()).await;
    assert_eq!(list["items"][0]["usual"], terms);
    let price = json!({"unit_price": "61.37", "source": "record", "sold_on": null});
    let vat = json!({"vat_category": "NOR", "source": "record", "sold_on": null});
    assert_eq!(
        (&list["items"][0]["price"], &list["items"][0]["vat"]),
        (&price, &vat)
    );
    let nothing = (&Value::Null, &Value::Null);
    assert_eq!(
        (&list["items"][1]["price"], &list["items"][1]["vat"]),
        nothing
    );
    // They look for the ones of a VAT, to see if it's still the right one.
    let one = |vat: &str| json!({"vat_category": vat, "products": 1});
    for (search, expected) in [
        ("", json!([one("NOR"), one("none")])),
        ("q=zinco", json!([one("none")])),
    ] {
        let asking = reader
            .asking(Request::CountProducts, Uuid::nil(), &Value::Null)
            .query(search);
        let counts = server.send(&asking).await.answers(Request::CountProducts);
        assert_eq!(counts["items"], expected, "{search}");
    }
    let has_one = |vat: &str| ["NOR", "none"].contains(&vat);
    for vat in ["NOR", "INT", "RED", "ISE", "NS", "none"] {
        let asking = reader
            .asking(Request::ListProducts, Uuid::nil(), &Value::Null)
            .query(&format!("vat_category={vat}"));
        let list = server.send(&asking).await.answers(Request::ListProducts);
        let found = list["items"].as_array().unwrap().len();
        assert_eq!(found, usize::from(has_one(vat)), "{vat}");
    }
    for wrong in ["nor", "23", ""] {
        let asking = reader
            .asking(Request::ListProducts, Uuid::nil(), &Value::Null)
            .query(&format!("vat_category={wrong}"));
        let got = server.send(&asking).await;
        got.refuses(Request::ListProducts, Code::InvalidRequest);
    }
    let got = reader.proposes(id, "").await;
    got.refuses(Request::ProposeLine, Code::NotAllowed);
}
