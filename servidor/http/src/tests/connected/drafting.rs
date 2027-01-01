// SPDX-License-Identifier: AGPL-3.0-or-later
//! Records, drafts and issuing. The cases are in docs/servidor-http.md.

use super::*;

/// With a Postgres and a signing program that nobody else uses, for the tests that break them.
pub(super) async fn alone() -> Connected {
    let place = Arc::new(Place::new().await);
    Connected::start_in(place, Limits::default(), Screens::default()).await
}

fn customer(name: &str) -> Value {
    json!({
        "code": null, "nif": "599999993", "name": name, "address": "Rua Um", "city": "Porto",
        "postal_code": "4000-001", "country": "PT", "is_taxable_person": true,
    })
}

pub(super) fn line(product: Uuid) -> Value {
    json!({
        "product_id": product, "description": null, "quantity": "2", "unit_price": "10.00",
        "discount_percent": "0", "tax_region": "PT", "vat_category": "NOR", "vat_percent": "23",
        "exemption_code": null, "tax_point_date": null, "proposed": null,
    })
}

/// An invoice of 24.60, for the customer of the test.
pub(super) fn sale(company: &Company) -> Value {
    json!({
        "series_id": company.series[0], "date": null, "customer": {"record": company.customer},
        "lines": [line(company.product)],
        "payments": [], "withholdings": [], "waives_withholding": false,
    })
}

/// The header that some requests need: the revision that was read, or none to create.
pub(super) fn since(asking: Asking, revision: Option<i64>) -> Asking {
    match revision {
        Some(revision) => asking.with("If-Match", &format!("\"{revision}\"")),
        None => asking.with("If-None-Match", "*"),
    }
}

/// A note for everything that is left of an invoice.
pub(super) fn everything(series: Uuid, invoice: Uuid) -> Value {
    let correction = json!({"everything": {"units_returned": true}});
    note(series, invoice, &correction)
}

pub(super) fn note(series: Uuid, invoice: Uuid, correction: &Value) -> Value {
    json!({
        "series_id": series, "date": null, "invoice_id": invoice, "reason": "Engano",
        "correction": correction,
    })
}

pub(super) fn cancelling() -> Value {
    json!({"reason": "Cliente errado", "original_printed": false, "original_recovered": false, "confirmed": []})
}

/// Sends it, waits for the answer and never reads it.
pub(super) async fn lose(server: &Connected, asking: &Asking) {
    let mut connection = server.connect().await;
    connection.write_all(&asking.bytes()).await.unwrap();
    timeout(LONG, connection.readable()).await.unwrap().unwrap();
}

impl Browser<'_> {
    pub(super) fn asking(&self, request: Request, id: Uuid, body: &Value) -> Asking {
        let asking = asking(self.server.company.id, request, id, body);
        asking.cookie(self.cookie.as_ref().unwrap())
    }

    pub(super) async fn gets(&mut self, request: Request, id: Uuid) -> Value {
        let got = self.ask_about(request, id, Value::Null).await;
        assert_eq!(got.status, 200, "{request:?}");
        got.answers(request)
    }

    pub(super) async fn save(&self, draft: Uuid, revision: Option<i64>, body: &Value) -> Got {
        self.save_as(Request::SaveDraft, draft, revision, body)
            .await
    }

    /// Also for customers and products.
    pub(super) async fn save_as(
        &self,
        request: Request,
        id: Uuid,
        revision: Option<i64>,
        body: &Value,
    ) -> Got {
        let asking = self.asking(request, id, body);
        self.server.send(&since(asking, revision)).await
    }

    pub(super) async fn delete(&self, draft: Uuid, revision: i64) -> Got {
        let asking = self.asking(Request::DeleteDraft, draft, &Value::Null);
        self.server.send(&since(asking, Some(revision))).await
    }

    /// A draft that can be issued.
    pub(super) async fn draft(&self) -> Uuid {
        let id = Uuid::now_v7();
        let got = self.save(id, None, &sale(&self.server.company)).await;
        assert_eq!(got.answers(Request::SaveDraft)["revision"], json!(1));
        id
    }

    /// What issuing sends, for the draft as it is now.
    pub(super) async fn seen(&mut self, draft: Uuid) -> Value {
        let check = self.gets(Request::CheckDraft, draft).await;
        json!({"fingerprint": check["fingerprint"], "confirmed": []})
    }

    pub(super) async fn issue(&mut self, draft: Uuid, seen: &Value) -> Got {
        self.ask_about(Request::IssueDraft, draft, seen.clone())
            .await
    }

    /// The numbers of the documents, from the newest.
    pub(super) async fn numbers(&mut self) -> Vec<String> {
        let list = self.gets(Request::ListDocuments, Uuid::nil()).await;
        let items = list["items"].as_array().unwrap().iter();
        let number = |it: &Value| it["document_number"].as_str().unwrap().to_string();
        items.map(number).collect()
    }
}

/// The code and the place of each problem.
pub(super) fn told(problems: &Value) -> Vec<(&str, &str)> {
    let problems = problems.as_array().unwrap().iter();
    let told = problems.map(|it| {
        (
            it["code"].as_str().unwrap(),
            it["pointer"].as_str().unwrap(),
        )
    });
    told.collect()
}

/// Runs this as someone with full access to the server, without the protections.
pub(super) async fn change(server: &Connected, sql: &str) {
    let mut admin = server.place.postgres.connect(ADMIN).await;
    let sql = format!("set session_replication_role = replica; {sql}");
    admin.execute(AssertSqlSafe(sql)).await.unwrap();
}

/// Its paper was written in a way that only a newer version knows. It's all there, and nobody has to stop.
#[tokio::test]
async fn a_document_of_a_newer_version_waits_for_the_update() {
    let server = Connected::usual().await;
    let mut ana = Browser::with(&server, &server.company.ana);
    let id = correcting::four_units(&mut ana).await;
    // With all the hashes right, as that version would leave it.
    let mut admin = server.place.postgres.connect(ADMIN).await;
    let company = format!("set open_fatura.company_id = '{}'", server.company.id);
    admin.execute(AssertSqlSafe(company)).await.unwrap();
    let newer = format!(
        "set session_replication_role = replica;
         update document_sheets set sheet = replace(sheet, '\"format\":1', '\"format\":2') where document_id = '{id}';
         update documents set sheet_hash = (
             select sheet_hash_of(sheet) from document_sheets where document_id = '{id}'
         ) where id = '{id}'"
    );
    admin
        .execute(sqlx::raw_sql(AssertSqlSafe(newer)))
        .await
        .unwrap();
    let read = "select issued_json($1) -> 'document'";
    let read = sqlx::query_scalar(read).bind(id).fetch_one(&mut admin);
    let sqlx::types::Json(document) = read.await.unwrap();
    let hash = common::document_hash(&document);
    let hash = format!("update documents set content_hash = '\\x{hash}' where id = '{id}'");
    admin.execute(AssertSqlSafe(hash)).await.unwrap();

    let asking = ana.asking(Request::PrintDocument, id, &Value::Null);
    let got = server.send(&asking).await;
    let problem = got.refuses(Request::PrintDocument, Code::NewerDocument);
    for part in ["está guardado", "atualizá-lo"] {
        assert!(problem.detail.contains(part), "{}", problem.detail);
    }
    let shown = ana.gets(Request::GetDocument, id).await;
    assert_eq!(shown["original_printed"], json!(false));
    correcting::four_units(&mut ana).await;
}

/// Everything that a person does, from the first time they sign in until the PDF.
#[tokio::test]
async fn an_invoice_from_signing_in_to_the_pdf() {
    let server = Connected::usual().await;
    let login = person(&server, "rita").await;
    let mut rita = Browser::new(&server);
    let got = rita.sign_in(&login, made_up("right")).await;
    assert_eq!(got.status, 200);

    let (client, thing) = (Uuid::now_v7(), Uuid::now_v7());
    let body = customer("Joana Exemplo");
    let got = rita
        .save_as(Request::SaveCustomer, client, None, &body)
        .await;
    assert_eq!(got.status, 201);
    let saved = got.answers(Request::SaveCustomer);
    assert_eq!(saved["customer"]["name"], json!("Joana Exemplo"));
    assert_eq!(
        (&saved["warnings"], &saved["has_documents"]),
        (&json!([]), &json!(false))
    );
    let body = json!({"code": "H", "kind": "S", "description": "Hora de trabalho", "unit": "h", "usual": null});
    let got = rita.save_as(Request::SaveProduct, thing, None, &body).await;
    assert_eq!(got.status, 201);
    for (request, search, approximate) in [
        (Request::ListCustomers, "q=joana&limit=1", false),
        (Request::ListProducts, "q=TRABALHO", false),
        (Request::ListCustomers, "q=jaona", true),
        (Request::ListProducts, "q=trablho", true),
    ] {
        let found = rita
            .asking(request, Uuid::nil(), &Value::Null)
            .query(search);
        let found = server.send(&found).await.answers(request);
        assert_eq!(found["items"].as_array().unwrap().len(), 1);
        assert_eq!(found["next"], Value::Null);
        assert_eq!(found["approximate"], json!(approximate), "{search}");
        if request == Request::ListCustomers {
            // What tells apart two people with the same name, or almost.
            let one = &found["items"][0];
            assert_eq!(
                (&one["nif"], &one["city"]),
                (&json!("599999993"), &json!("Porto"))
            );
        }
    }
    let series = rita.gets(Request::ListSeries, Uuid::nil()).await;

    // Still without a price or a customer.
    let draft = Uuid::now_v7();
    let mut body = sale(&server.company);
    body["series_id"] = series["items"][0]["id"].clone();
    body["customer"] = json!("missing");
    body["lines"][0]["product_id"] = json!(thing);
    body["lines"][0]["unit_price"] = Value::Null;
    let got = rita.save(draft, None, &body).await;
    assert_eq!(got.status, 201);
    let check = rita.gets(Request::CheckDraft, draft).await;
    let expected = [
        ("required", "/customer"),
        ("required", "/lines/0/unit_price"),
    ];
    let mut found = told(&check["problems"]);
    found.sort_by_key(|(_, place)| *place);
    assert_eq!(found, expected);
    assert_eq!(check["totals"], Value::Null);
    let nothing = json!([{"net": null, "corrected_vat": null}]);
    assert_eq!(check["lines"], nothing);
    let seen = json!({"fingerprint": check["fingerprint"], "confirmed": []});
    let problem = rita.issue(draft, &seen).await;
    let problem = problem.refuses(Request::IssueDraft, Code::InvalidDraft);
    assert_eq!(json!(problem.errors), check["problems"]);

    body["customer"] = json!({"record": client});
    body["lines"][0]["unit_price"] = json!("10.00");
    let got = rita.save(draft, Some(1), &body).await;
    assert_eq!(got.status, 200);
    assert_eq!(got.answers(Request::SaveDraft)["revision"], json!(2));
    let shown = rita.gets(Request::GetDraft, draft).await;
    assert_eq!(shown["customer"]["name"], json!("Joana Exemplo"));
    assert_eq!(
        shown["changed_by"],
        json!({"kind": "person", "name": "rita"})
    );
    let check = rita.gets(Request::CheckDraft, draft).await;
    assert_eq!(
        (&check["problems"], &check["warnings"]),
        (&json!([]), &json!([]))
    );
    assert_eq!(check["totals"]["gross"], json!("24.60"));
    assert_eq!(check["totals"]["lines_add_up"], json!(true));
    let amount = json!({"net": "20.00", "corrected_vat": null});
    assert_eq!(check["lines"], json!([amount]));
    assert_eq!(check["fingerprint"], shown["fingerprint"]);
    let listed = rita.gets(Request::ListDrafts, Uuid::nil()).await;
    assert_eq!(listed["items"][0]["id"], json!(draft));

    // The answer gets lost, and asking again gives the same document.
    let seen = json!({"fingerprint": check["fingerprint"], "confirmed": []});
    lose(&server, &rita.asking(Request::IssueDraft, draft, &seen)).await;
    let got = rita.issue(draft, &seen).await;
    let issued = got.answers(Request::IssueDraft);
    assert_eq!(got.status, 200);
    assert_eq!(issued["id"], json!(draft));
    assert_eq!(issued["document_number"], json!("FT A/1"));
    assert_eq!(issued["user_code"], json!("rita"));
    assert_eq!(issued["lines"][0]["amounts"], amount);
    assert_eq!(issued["totals"], check["totals"]);
    assert_eq!(
        (&issued["outstanding"], &issued["to_return"]),
        (&json!("24.60"), &json!("0.00"))
    );
    assert_eq!(rita.gets(Request::GetDocument, draft).await, issued);
    let listed = rita.gets(Request::ListDocuments, Uuid::nil()).await;
    assert_eq!(listed["items"].as_array().unwrap().len(), 1);
    assert_eq!(listed["items"][0]["outstanding"], json!("24.60"));
    let listed = rita.gets(Request::ListDrafts, Uuid::nil()).await;
    assert_eq!(listed["items"], json!([]));
    let printed = rita.gets(Request::PrintDocument, draft).await;
    assert_eq!(printed["is_original"], json!(true));
    // From now on part of the record is locked.
    let saved = rita.gets(Request::GetCustomer, client).await;
    assert_eq!(saved["has_documents"], json!(true));
    // But nobody changed it, so whoever has it open can still save.
    assert_eq!(saved["revision"], json!(1));
    let mut moved = customer("Joana Exemplo");
    moved["city"] = json!("Faro");
    let got = rita
        .save_as(Request::SaveCustomer, client, Some(1), &moved)
        .await;
    assert_eq!(got.answers(Request::SaveCustomer)["revision"], json!(2));
}

/// Of every request that saves something. Asking again as it was gives what the first one did.
#[tokio::test]
async fn an_answer_that_was_lost_is_asked_again() {
    let server = Connected::usual().await;
    let mut ana = Browser::with(&server, &server.company.ana);
    let (id, thing) = (Uuid::now_v7(), Uuid::now_v7());
    let product =
        json!({"code": null, "kind": "S", "description": "Outra", "unit": "h", "usual": null});
    for (request, id, body) in [
        (Request::SaveCustomer, id, customer("Rui")),
        (Request::SaveProduct, thing, product),
    ] {
        let mut body = body;
        for (revision, status, now) in [(None, 201, 1), (Some(1), 200, 2)] {
            lose(&server, &since(ana.asking(request, id, &body), revision)).await;
            let first = ana.save_as(request, id, revision, &body).await;
            assert_eq!(first.status, status, "{request:?}");
            assert_eq!(first.answers(request)["revision"], json!(now));
            let again = ana.save_as(request, id, revision, &body).await;
            assert_eq!(again.answers(request), first.answers(request));
            // What the second round changes.
            let field = if request == Request::SaveProduct {
                "unit"
            } else {
                "city"
            };
            body[field] = json!("Faro");
        }
    }
    let customers = ana.gets(Request::ListCustomers, Uuid::nil()).await;
    assert_eq!(customers["items"].as_array().unwrap().len(), 2);

    let (draft, mut body) = (Uuid::now_v7(), sale(&server.company));
    let save = |body: &Value, revision| {
        let asking = ana.asking(Request::SaveDraft, draft, body);
        since(asking, revision)
    };
    lose(&server, &save(&body, None)).await;
    let got = server.send(&save(&body, None)).await;
    let saved = got.answers(Request::SaveDraft);
    assert_eq!((got.status, &saved["revision"]), (201, &json!(1)));
    body["lines"][0]["quantity"] = json!("3");
    lose(&server, &save(&body, Some(1))).await;
    let got = server.send(&save(&body, Some(1))).await;
    let saved = got.answers(Request::SaveDraft);
    assert_eq!((got.status, &saved["revision"]), (200, &json!(2)));

    let delete = ana.asking(Request::DeleteDraft, draft, &Value::Null);
    let delete = since(delete, Some(2));
    lose(&server, &delete).await;
    assert_eq!(server.send(&delete).await.status, 204);
}

/// Whoever is late finds out, and nobody loses what the other one wrote.
#[tokio::test]
async fn two_tabs_with_the_same_draft() {
    let server = Connected::usual().await;
    let mut ana = Browser::with(&server, &server.company.ana);
    let mut chefe = Browser::with(&server, &server.company.chefe);
    let (request, draft) = (Request::SaveDraft, ana.draft().await);
    let mut body = sale(&server.company);
    body["lines"][0]["quantity"] = json!("3");
    assert_eq!(chefe.save(draft, Some(1), &body).await.status, 200);
    body["lines"][0]["quantity"] = json!("4");
    let got = ana.save(draft, Some(1), &body).await;
    got.refuses(request, Code::ChangedMeanwhile);
    let got = ana.save(draft, None, &body).await;
    got.refuses(request, Code::ChangedMeanwhile);
    let got = ana.delete(draft, 1).await;
    got.refuses(Request::DeleteDraft, Code::ChangedMeanwhile);
    let shown = ana.gets(Request::GetDraft, draft).await;
    assert_eq!(shown["lines"][0]["quantity"], json!("3"));
    // Nobody issues what they didn't see.
    let old = json!({"fingerprint": "0".repeat(64), "confirmed": []});
    let got = ana.issue(draft, &old).await;
    got.refuses(Request::IssueDraft, Code::DraftChanged);

    // Both issue it at the same time, and there is one document.
    let seen = ana.seen(draft).await;
    let (one, other) = tokio::join!(ana.issue(draft, &seen), chefe.issue(draft, &seen));
    let one = one.answers(Request::IssueDraft);
    assert_eq!(one["document_number"], json!("FT A/1"));
    assert_eq!(other.answers(Request::IssueDraft), one);
    assert_eq!(ana.numbers().await, ["FT A/1"]);

    // It's a document now, whoever asks.
    let got = ana.save(draft, Some(2), &body).await;
    got.refuses(request, Code::DraftIssued);
    let got = ana.save(draft, None, &body).await;
    got.refuses(request, Code::DraftIssued);
    let got = ana.delete(draft, 2).await;
    got.refuses(Request::DeleteDraft, Code::DraftIssued);
    for request in [Request::GetDraft, Request::CheckDraft] {
        let got = ana.ask_about(request, draft, Value::Null).await;
        got.refuses(request, Code::DraftIssued);
    }

    // And one that was deleted never comes back.
    let draft = ana.draft().await;
    let seen = ana.seen(draft).await;
    assert_eq!(chefe.delete(draft, 1).await.status, 204);
    let got = ana.issue(draft, &seen).await;
    got.refuses(Request::IssueDraft, Code::DraftDeleted);
    for revision in [Some(1), None] {
        let got = ana.save(draft, revision, &body).await;
        got.refuses(request, Code::DraftDeleted);
    }
    for request in [Request::GetDraft, Request::CheckDraft] {
        let got = ana.ask_about(request, draft, Value::Null).await;
        got.refuses(request, Code::DraftDeleted);
    }
    assert_eq!(ana.delete(draft, 1).await.status, 204);
}

/// Whoever is late finds out, and what the other one corrected stays.
#[tokio::test]
async fn two_tabs_with_the_same_record() {
    let server = Connected::usual().await;
    let request = Request::SaveCustomer;
    let mut ana = Browser::with(&server, &server.company.ana);
    let chefe = Browser::with(&server, &server.company.chefe);
    // Both thought that they were creating it.
    for _ in 0..5 {
        let id = Uuid::now_v7();
        let bodies = [customer("Um"), customer("Outro")];
        let (one, other) = tokio::join!(
            ana.save_as(request, id, None, &bodies[0]),
            chefe.save_as(request, id, None, &bodies[1]),
        );
        let (won, lost, name) = match one.status {
            201 => (one, other, "Um"),
            _ => (other, one, "Outro"),
        };
        assert_eq!(won.status, 201);
        lost.refuses(request, Code::ChangedMeanwhile);
        let saved = ana.gets(Request::GetCustomer, id).await;
        assert_eq!(saved, won.answers(request));
        assert_eq!(saved["customer"]["name"], json!(name));
    }

    // One corrects the address, and the other one had already read the old one.
    let mut unit = json!({"code": null, "kind": "S", "description": "Consultoria", "unit": "dia", "usual": null});
    let mut address = customer("Cliente");
    address["address"] = json!("Rua Certa");
    let mut late = customer("Cliente");
    late["city"] = json!("Faro");
    let late_unit = unit.clone();
    unit["unit"] = json!("mês");
    let Company {
        customer: client,
        product,
        ..
    } = server.company;
    for (request, read, id, first, late) in [
        (request, Request::GetCustomer, client, address, late),
        (
            Request::SaveProduct,
            Request::GetProduct,
            product,
            unit,
            late_unit,
        ),
    ] {
        assert_eq!(ana.gets(read, id).await["revision"], json!(1));
        let got = chefe.save_as(request, id, Some(1), &first).await;
        let saved = got.answers(request);
        assert_eq!((got.status, &saved["revision"]), (200, &json!(2)));
        for old in [Some(1), Some(3), None] {
            let got = ana.save_as(request, id, old, &late).await;
            got.refuses(request, Code::ChangedMeanwhile);
        }
        assert_eq!(ana.gets(read, id).await, saved);
        // After comparing both.
        let got = ana.save_as(request, id, Some(2), &late).await;
        assert_eq!(got.answers(request)["revision"], json!(3));
    }
}

/// The address and the acceptance go together, and what is wrong never comes back in the answer.
#[tokio::test]
async fn a_customer_says_where_they_receive_documents() {
    let server = Connected::usual().await;
    let ana = Browser::with(&server, &server.company.ana);
    let (get, save) = (Request::GetCustomerEmail, Request::SaveCustomerEmail);
    let id = server.company.customer;
    let read = async |request, id| {
        let asking = ana.asking(request, id, &Value::Null);
        server.send(&asking).await
    };
    let nothing = json!({"revision": null, "email": null, "answer": null, "is_from_a_copy": false});
    assert_eq!(read(get, id).await.answers(get), nothing);
    let agreed = json!({"email": "faturas@cliente.example", "answer": "word"});
    // Twice, as whoever doesn't get the answer.
    for _ in 0..2 {
        let got = ana.save_as(save, id, None, &agreed).await;
        assert_eq!(got.status, 201);
        let saved = got.answers(save);
        assert_eq!(
            (&saved["revision"], &saved["email"]),
            (&json!(1), &agreed["email"])
        );
        assert_eq!(saved["answer"]["said"], "word");
        assert_eq!(saved["answer"]["user_code"], "ana");
    }
    let moved = json!({"email": "outro@cliente.example", "answer": "not_asked"});
    let got = ana.save_as(save, id, None, &moved).await;
    got.refuses(save, Code::ChangedMeanwhile);
    let got = ana.save_as(save, id, Some(1), &moved).await;
    assert_eq!(got.answers(save)["answer"]["said"], "not_asked");
    for (body, code) in [
        (
            json!({"email": "a@x.example\r\nBcc: b@x.example", "answer": "not_asked"}),
            "invalid_email",
        ),
        (
            json!({"email": "a@x.example, b@x.example", "answer": "not_asked"}),
            "invalid_email",
        ),
        (json!({"email": null, "answer": "contract"}), "required"),
    ] {
        let got = ana.save_as(save, id, Some(2), &body).await;
        let problem = got.refuses(save, Code::InvalidFields);
        assert_eq!(told(&json!(problem.errors)), [(code, "/email")]);
        assert!(!String::from_utf8_lossy(&got.body).contains("x.example"));
    }
    let list = Request::ListCustomerEmails;
    let page = read(list, id).await.answers(list);
    let changes = page["items"].as_array().unwrap();
    let emails: Vec<_> = changes
        .iter()
        .map(|it| (&it["email"], &it["answer"]))
        .collect();
    let before = (&agreed["email"], &agreed["answer"]);
    assert_eq!(emails, [(&moved["email"], &moved["answer"]), before]);
    // The customer accepted the first one, so it only goes away if it was someone else's.
    let erase = Request::EraseCustomerEmail;
    let body = |revision, because| json!({"revision": revision, "because": because});
    for (revision, because, code) in [
        (2, "wrong_person", ("email_in_use", "/revision")),
        (1, "never_accepted", ("email_was_accepted", "/because")),
    ] {
        let got = server
            .send(&ana.asking(erase, id, &body(revision, because)))
            .await;
        let problem = got.refuses(erase, Code::InvalidFields);
        assert_eq!(told(&json!(problem.errors)), [code]);
    }
    let got = server
        .send(&ana.asking(erase, id, &body(1, "wrong_person")))
        .await;
    assert_eq!(got.status, 204);
    got.answers(erase);
    let erased = read(list, id).await.answers(list)["items"][1].clone();
    assert_eq!(erased["email"], Value::Null);
    assert_eq!(erased["erased"]["because"], "wrong_person");
    assert_eq!(page["next"], Value::Null);
    // The record doesn't have it, and stays as it was.
    let record = read(Request::GetCustomer, id).await;
    assert_eq!(record.answers(Request::GetCustomer)["revision"], json!(1));
    assert!(!String::from_utf8_lossy(&record.body).contains("cliente.example"));
    for request in [get, list] {
        let got = read(request, Uuid::now_v7()).await;
        got.refuses(request, Code::NotFound);
    }
}

/// `null` is something that a person says, and not a field that was left out.
#[tokio::test]
async fn a_record_keeps_only_what_was_said() {
    let server = Connected::usual().await;
    let ana = Browser::with(&server, &server.company.ana);
    let (request, id) = (Request::SaveCustomer, Uuid::now_v7());
    let mut body = customer("Rita");
    for (revision, is_taxable) in [
        (None, json!(false)),
        (Some(1), Value::Null),
        (Some(2), json!(true)),
    ] {
        body["is_taxable_person"] = is_taxable.clone();
        let got = ana.save_as(request, id, revision, &body).await;
        assert_eq!(
            got.answers(request)["customer"]["is_taxable_person"],
            is_taxable
        );
    }
    body["nif"] = Value::Null;
    body["address"] = Value::Null;
    let got = ana.save_as(request, id, Some(3), &body).await;
    let saved = got.answers(request);
    assert_eq!(saved["customer"]["address"], Value::Null);
    let expected = [
        ("customer_without_nif", "/nif"),
        ("customer_without_address", "/address"),
    ];
    assert_eq!(told(&saved["warnings"]), expected);
    // Everything that is wrong, at once.
    body["name"] = json!("");
    body["country"] = json!("Portugal");
    body["code"] = json!("C1");
    let got = ana.save_as(request, id, Some(4), &body).await;
    let problem = got.refuses(request, Code::InvalidFields);
    assert_eq!(pointers(&problem), ["/name", "/country"]);
    body["name"] = json!("Rita");
    body["country"] = json!("PT");
    let got = ana.save_as(request, id, Some(4), &body).await;
    let problem = got.refuses(request, Code::InvalidFields);
    assert_eq!(told(&json!(problem.errors)), [("taken", "/code")]);
}

/// Such as an accountant. They find out before anything else that is wrong.
#[tokio::test]
async fn whoever_only_reads_changes_nothing() {
    let server = Connected::usual().await;
    let mut ana = Browser::with(&server, &server.company.ana);
    let (issued, draft) = (ana.draft().await, ana.draft().await);
    let seen = ana.seen(issued).await;
    assert_eq!(ana.issue(issued, &seen).await.status, 200);
    let app = &mut server.place.postgres.connect(APP).await;
    let session = server.company.invite(app, "conta", "reader").await;
    let mut reader = Browser::with(&server, &session);
    let Company {
        customer, product, ..
    } = server.company;
    let kind = server.company.series[0];
    for (request, id) in [
        (Request::ListCustomers, draft),
        (Request::GetCustomer, customer),
        (Request::ListProducts, draft),
        (Request::GetProduct, product),
        (Request::ListDrafts, draft),
        (Request::GetDraft, draft),
        (Request::CheckDraft, draft),
        (Request::ListDocuments, draft),
        (Request::GetDocument, issued),
        (Request::PrintDocument, issued),
        (Request::GetCorrectable, issued),
    ] {
        reader.gets(request, id).await;
    }
    let mut wrong = sale(&server.company);
    wrong["date"] = json!("0000-01-01");
    let got = reader.save(draft, Some(7), &wrong).await;
    got.refuses(Request::SaveDraft, Code::NotAllowed);
    let got = reader.delete(draft, 7).await;
    got.refuses(Request::DeleteDraft, Code::NotAllowed);
    let note = since(
        reader.asking(Request::SaveNote, draft, &everything(kind, issued)),
        Some(7),
    );
    let got = server.send(&note).await;
    got.refuses(Request::SaveNote, Code::NotAllowed);
    let product = json!({"code": null, "kind": "S", "description": "", "unit": "", "usual": null});
    for (request, id, body) in [
        (
            Request::SaveCustomer,
            customer,
            super::drafting::customer(""),
        ),
        (Request::SaveProduct, draft, product),
        (Request::IssueDraft, draft, seen.clone()),
        (Request::IssueDraft, issued, seen),
        (Request::CancelDocument, issued, cancelling()),
    ] {
        let mut asking = reader.asking(request, id, &body);
        if request.spec().needs_revision {
            asking = since(asking, Some(7));
        }
        let got = server.send(&asking).await;
        got.refuses(request, Code::NotAllowed);
    }
    assert_eq!(
        ana.gets(Request::GetDraft, draft).await["revision"],
        json!(1)
    );
}

/// Neither with the company that is theirs, nor with what is theirs in the one of whoever asks.
#[tokio::test]
async fn nothing_of_another_company_shows() {
    let (server, elsewhere) = (Connected::usual().await, Connected::usual().await);
    // It knows both, so what refuses is in the database.
    server.companies.look_everywhere().await;
    let ana = Browser::with(&server, &server.company.ana);
    let mut theirs = Browser::with(&elsewhere, &elsewhere.company.ana);
    let (issued, draft) = (theirs.draft().await, theirs.draft().await);
    let seen = theirs.seen(issued).await;
    theirs.issue(issued, &seen).await;
    let product =
        json!({"code": null, "kind": "S", "description": "Outra", "unit": "h", "usual": null});
    for (request, id, body) in [
        (Request::ListCustomers, draft, Value::Null),
        (
            Request::GetCustomer,
            elsewhere.company.customer,
            Value::Null,
        ),
        (
            Request::SaveCustomer,
            elsewhere.company.customer,
            customer("Eu"),
        ),
        (Request::ListProducts, draft, Value::Null),
        (Request::GetProduct, elsewhere.company.product, Value::Null),
        (Request::ProposeLine, elsewhere.company.product, Value::Null),
        (
            Request::ProposeLines,
            draft,
            json!({"customer_id": null, "date": null, "lines": []}),
        ),
        (Request::SaveProduct, elsewhere.company.product, product),
        (Request::ListDrafts, draft, Value::Null),
        (Request::GetDraft, draft, Value::Null),
        (Request::SaveDraft, draft, sale(&elsewhere.company)),
        (Request::DeleteDraft, draft, Value::Null),
        (Request::CheckDraft, draft, Value::Null),
        (Request::IssueDraft, draft, seen.clone()),
        (Request::IssueDraft, issued, seen.clone()),
        (Request::ListDocuments, draft, Value::Null),
        (Request::GetDocument, issued, Value::Null),
        (Request::GetCorrectable, issued, Value::Null),
        (Request::CancelDocument, issued, cancelling()),
        (
            Request::SaveNote,
            draft,
            everything(elsewhere.company.series[0], issued),
        ),
    ] {
        for company in [elsewhere.company.id, server.company.id] {
            let has_id = request.spec().path.contains("{id}");
            if company == server.company.id && !has_id {
                continue;
            }
            let mut ask = asking(company, request, id, &body);
            // Whoever can't cancel here finds that out before anything else.
            let asks = match request {
                Request::CancelDocument => &server.company.chefe,
                _ => &server.company.ana,
            };
            // As if someone changed the name of the cookie.
            ask = ask.signed_in(asks);
            if request.spec().needs_revision {
                ask = since(ask, Some(1));
            }
            let got = server.send(&ask).await;
            got.refuses(request, Code::NotFound);
        }
    }
    // What is theirs can't go in a draft either.
    let got = ana
        .save(Uuid::now_v7(), None, &sale(&elsewhere.company))
        .await;
    let problem = got.refuses(Request::SaveDraft, Code::InvalidFields);
    let expected = ["/series_id", "/customer", "/lines/0/product_id"];
    assert_eq!(pointers(&problem), expected);
    assert_eq!(
        theirs.gets(Request::GetDraft, draft).await["revision"],
        json!(1)
    );
}

/// The body of each one gets here after the session ended in another tab.
#[tokio::test]
async fn a_session_that_ends_meanwhile_saves_nothing() {
    let server = Connected::usual().await;
    let mut chefe = Browser::with(&server, &server.company.chefe);
    let draft = chefe.draft().await;
    let seen = chefe.seen(draft).await;
    let app = &mut server.place.postgres.connect(APP).await;
    for (code, request, id, body) in [
        (
            "um",
            Request::SaveDraft,
            Uuid::now_v7(),
            sale(&server.company),
        ),
        ("dois", Request::IssueDraft, draft, seen),
        (
            "tres",
            Request::SaveCustomer,
            server.company.customer,
            customer("Outro"),
        ),
    ] {
        let session = server.company.invite(app, code, "member").await;
        let mut asking = Browser::with(&server, &session).asking(request, id, &body);
        if request.spec().needs_revision {
            asking = since(asking, None);
        }
        let mut slow = server.connect().await;
        let (head, body) = (asking.head(), body.to_string());
        let head = format!("{head}Content-Length: {}\r\n\r\n", body.len());
        slow.write_all(head.as_bytes()).await.unwrap();
        sleep(5 * SHORT).await;
        server.services.access.sign_out(&session).await.unwrap();
        slow.write_all(body.as_bytes()).await.unwrap();
        let got = read_all(&mut slow).await.remove(0);
        got.refuses(request, Code::SignedOut);
    }
    assert_eq!(chefe.numbers().await, [""; 0]);
    let drafts = chefe.gets(Request::ListDrafts, Uuid::nil()).await;
    assert_eq!(drafts["items"].as_array().unwrap().len(), 1);
    let saved = chefe
        .gets(Request::GetCustomer, server.company.customer)
        .await;
    assert_eq!(saved["customer"]["name"], json!("Cliente de Exemplo"));
}

/// Whoever saw one day never issues with another.
#[tokio::test]
async fn midnight_comes_between_seeing_and_issuing() {
    let server = alone().await;
    let mut ana = Browser::with(&server, &server.company.ana);
    let draft = ana.draft().await;
    let mut owner = server.place.postgres.connect(OWNER).await;
    let before = "alter function shown_draft_json rename to draft_today;
        create function shown_draft_json(p_draft uuid) returns jsonb language sql stable
            return draft_today(p_draft) || '{\"today\": \"2000-01-01\"}'";
    owner.execute(before).await.unwrap();
    let seen = ana.gets(Request::GetDraft, draft).await;
    assert_eq!(seen["today"], json!("2000-01-01"));
    let after = "drop function shown_draft_json;
        alter function draft_today rename to shown_draft_json";
    owner.execute(after).await.unwrap();
    let seen = json!({"fingerprint": seen["fingerprint"], "confirmed": []});
    let got = ana.issue(draft, &seen).await;
    got.refuses(Request::IssueDraft, Code::DraftChanged);
    let check = ana.gets(Request::CheckDraft, draft).await;
    let seen = ana.seen(draft).await;
    let issued = ana.issue(draft, &seen).await.answers(Request::IssueDraft);
    assert_eq!(issued["date"], check["date"]);
}

/// With the text of each one, because it may be the first time that the person hears about it.
#[tokio::test]
async fn an_odd_date_or_clock_has_to_be_confirmed() {
    let server = Connected::usual().await;
    let mut ana = Browser::with(&server, &server.company.ana);
    let (first, draft) = (ana.draft().await, Uuid::now_v7());
    let seen = ana.seen(first).await;
    assert_eq!(ana.issue(first, &seen).await.status, 200);
    let mut body = sale(&server.company);
    body["date"] = json!("2099-12-31");
    assert_eq!(ana.save(draft, None, &body).await.status, 201);
    let behind = format!(
        "update series set last_saved_at = now() + interval '1 hour' where id = '{}'",
        server.company.series[0]
    );
    let check = ana.gets(Request::CheckDraft, draft).await;
    assert_eq!(check["to_confirm"], json!(["future_date"]));
    // The clock goes back after the person saw it.
    change(&server, &behind).await;
    let mut seen = json!({"fingerprint": check["fingerprint"], "confirmed": ["future_date"]});
    let got = ana.issue(draft, &seen).await;
    let problem = got.refuses(Request::IssueDraft, Code::NeedsConfirmation);
    assert_eq!(json!(problem.to_confirm), json!(["clock_behind"]));
    assert_eq!(told(&json!(problem.errors)), [("clock_behind", "")]);
    seen["confirmed"] = json!([]);
    let got = ana.issue(draft, &seen).await;
    let problem = got.refuses(Request::IssueDraft, Code::NeedsConfirmation);
    let expected = [("future_date", "/date"), ("clock_behind", "")];
    assert_eq!(told(&json!(problem.errors)), expected);
    assert_eq!(ana.numbers().await, ["FT A/1"]);
    seen["confirmed"] = json!(["future_date", "clock_behind"]);
    let got = ana.issue(draft, &seen).await;
    assert_eq!(
        got.answers(Request::IssueDraft)["date"],
        json!("2099-12-31")
    );
}

/// Any screen, and any other program, hears about it before there is a document.
#[tokio::test]
async fn an_odd_vat_rate_has_to_be_confirmed_and_a_free_line_does_not() {
    let server = Connected::usual().await;
    let mut ana = Browser::with(&server, &server.company.ana);
    let (draft, mut body) = (Uuid::now_v7(), sale(&server.company));
    let mut free = line(server.company.product);
    free["unit_price"] = json!("0");
    body["lines"] = json!([line(server.company.product), free]);
    body["lines"][0]["vat_percent"] = json!("13");
    assert_eq!(ana.save(draft, None, &body).await.status, 201);
    let check = ana.gets(Request::CheckDraft, draft).await;
    let odd = ("unusual_vat_rate", "/lines/0/vat_category");
    let expected = [odd, ("free_line", "/lines/1/unit_price")];
    assert_eq!(told(&check["warnings"]), expected);
    assert_eq!(check["warnings"][0]["value"], json!("INT"));
    assert_eq!(check["to_confirm"], json!(["unusual_vat_rate"]));
    let mut seen = json!({"fingerprint": check["fingerprint"], "confirmed": []});
    let got = ana.issue(draft, &seen).await;
    let problem = got.refuses(Request::IssueDraft, Code::NeedsConfirmation);
    assert_eq!(json!(problem.to_confirm), check["to_confirm"]);
    assert_eq!(json!(problem.errors), json!([check["warnings"][0]]));
    assert_eq!(ana.numbers().await, [""; 0]);
    seen["confirmed"] = check["to_confirm"].clone();
    let issued = ana.issue(draft, &seen).await.answers(Request::IssueDraft);
    assert_eq!(issued["document_number"], json!("FT A/1"));
}

/// Whoever only knows invoices would erase what a note corrects.
#[tokio::test]
async fn a_draft_of_a_note_is_never_saved_as_an_invoice() {
    let server = Connected::usual().await;
    let mut ana = Browser::with(&server, &server.company.ana);
    let (invoice, app) = (
        ana.draft().await,
        &mut server.place.postgres.connect(APP).await,
    );
    let seen = ana.seen(invoice).await;
    ana.issue(invoice, &seen).await;
    let series = server.company.add_series(app, "NC", "N").await;
    let lines = [(1, "1", "10.00")];
    let note = server.company.note(app, series, invoice, &lines).await;
    let shown = ana.gets(Request::GetDraft, note).await;
    assert_eq!(shown["corrects"]["document_number"], json!("FT A/1"));
    assert_eq!(shown["lines"][0]["corrects"]["line_number"], json!(1));
    let revision = shown["revision"].as_i64();
    let got = ana.save(note, revision, &sale(&server.company)).await;
    let problem = got.refuses(Request::SaveDraft, Code::InvalidFields);
    assert_eq!(told(&json!(problem.errors)), [("other_draft", "")]);
    let seen = ana.seen(note).await;
    let issued = ana.issue(note, &seen).await.answers(Request::IssueDraft);
    assert_eq!(
        (&issued["kind"], &issued["outstanding"]),
        (&json!("NC"), &Value::Null)
    );
    // And the invoice that is given again has less to pay.
    let old = ana
        .issue(invoice, &json!({"fingerprint": "", "confirmed": []}))
        .await;
    let old = old.answers(Request::IssueDraft);
    assert_eq!(old["outstanding"], json!("12.30"));
    let listed = ana.gets(Request::ListDocuments, Uuid::nil()).await;
    let owed = |index: usize| listed["items"][index]["outstanding"].clone();
    assert_eq!((owed(0), owed(1)), (Value::Null, json!("12.30")));
}

/// Nobody makes up who wrote it, or when.
#[tokio::test]
async fn a_draft_from_before_people_were_kept() {
    let server = Connected::usual().await;
    let mut ana = Browser::with(&server, &server.company.ana);
    let draft = ana.draft().await;
    let forget = format!(
        "update drafts set changed_at = null, created_by = null, created_by_kind = null,
             changed_by = null, changed_by_kind = null where id = '{draft}'"
    );
    change(&server, &forget).await;
    let shown = ana.gets(Request::GetDraft, draft).await;
    let listed = ana.gets(Request::ListDrafts, Uuid::nil()).await;
    for it in [&shown, &listed["items"][0]] {
        for name in ["created_by", "changed_by", "changed_at"] {
            assert_eq!(it[name], Value::Null, "{name}");
        }
    }
    // Nothing is saved, so nothing says when.
    let body = sale(&server.company);
    let saved = ana
        .save(draft, None, &body)
        .await
        .answers(Request::SaveDraft);
    assert_eq!(saved["changed_at"], Value::Null);
    let saved = ana
        .save(draft, Some(1), &body)
        .await
        .answers(Request::SaveDraft);
    assert!(saved["changed_at"].is_i64());
}

#[tokio::test]
async fn a_wrong_revision_or_page_is_refused() {
    let server = Connected::usual().await;
    let ana = Browser::with(&server, &server.company.ana);
    let draft = ana.draft().await;
    let delete = ana.asking(Request::DeleteDraft, draft, &Value::Null);
    let got = server.send(&delete).await;
    got.refuses(Request::DeleteDraft, Code::PreconditionRequired);
    let got = server.send(&since(delete, None)).await;
    got.refuses(Request::DeleteDraft, Code::InvalidRequest);
    let save = ana.asking(Request::SaveDraft, draft, &sale(&server.company));
    let got = server.send(&save).await;
    got.refuses(Request::SaveDraft, Code::PreconditionRequired);
    let got = ana
        .save(Uuid::now_v7(), Some(1), &sale(&server.company))
        .await;
    got.refuses(Request::SaveDraft, Code::NotFound);
    for request in [
        Request::ListCustomers,
        Request::ListProducts,
        Request::ListDrafts,
        Request::ListDocuments,
    ] {
        let list = ana.asking(request, Uuid::nil(), &Value::Null);
        let got = server.send(&list.query("after=eyJhIjoxfQ")).await;
        let problem = got.refuses(request, Code::InvalidRequest);
        assert_eq!(pointers(&problem), ["/after"]);
    }
}

/// The most that a document can have, and one more.
#[tokio::test]
async fn an_invoice_with_all_the_lines() {
    let server = Connected::usual().await;
    let mut ana = Browser::with(&server, &server.company.ana);
    let (draft, mut body) = (Uuid::now_v7(), sale(&server.company));
    let lines = |count| vec![line(server.company.product); count];
    body["lines"] = json!(lines(2001));
    let got = ana.save(draft, None, &body).await;
    let problem = got.refuses(Request::SaveDraft, Code::InvalidFields);
    assert_eq!(told(&json!(problem.errors)), [("too_many_lines", "/lines")]);
    body["lines"] = json!(lines(2000));
    assert_eq!(ana.save(draft, None, &body).await.status, 201);
    let shown = ana.gets(Request::GetDraft, draft).await;
    assert_eq!(shown["lines"].as_array().unwrap().len(), 2000);
    let seen = ana.seen(draft).await;
    let issued = ana.issue(draft, &seen).await.answers(Request::IssueDraft);
    assert_eq!(issued["totals"]["gross"], json!("49200.00"));
}

/// Nobody knows if it was issued, so nothing says that it wasn't. Afterwards there is only one.
#[tokio::test]
async fn postgres_goes_away_in_the_middle_of_issuing() {
    let mut server = alone().await;
    let session = server.company.ana.clone();
    let mut ana = Browser::with(&server, &session);
    let draft = ana.draft().await;
    let seen = ana.seen(draft).await;
    let issue = ana.asking(Request::IssueDraft, draft, &seen);
    let check = ana.asking(Request::CheckDraft, draft, &Value::Null);
    let mut admin = server.place.postgres.connect(ADMIN).await;
    admin
        .execute("begin; select from series for update")
        .await
        .unwrap();
    let mut waiting = server.connect().await;
    waiting.write_all(&issue.bytes()).await.unwrap();
    until_they_wait(&mut admin, 1).await;
    Arc::get_mut(&mut server.place).unwrap().postgres.crash();
    let got = read_all(&mut waiting).await.remove(0);
    got.refuses(Request::IssueDraft, Code::InternalError);
    // This one did nothing for sure, and it only says that about itself.
    let got = server.send(&issue).await;
    got.refuses(Request::IssueDraft, Code::TryAgain);
    Arc::get_mut(&mut server.place).unwrap().postgres.restart();
    server.send_until(&check, 200).await;
    for _ in 0..2 {
        let got = server.send(&issue).await;
        let issued = got.answers(Request::IssueDraft);
        assert_eq!(issued["document_number"], json!("FT A/1"));
    }
    let mut ana = Browser::with(&server, &session);
    assert_eq!(ana.numbers().await, ["FT A/1"]);
}

/// The answer is read before the end, so a document that can't be read isn't there either. Nobody hears that something
/// failed about one that was issued.
#[tokio::test]
async fn a_document_that_can_not_be_shown_is_not_issued() {
    let server = alone().await;
    let mut ana = Browser::with(&server, &server.company.ana);
    let draft = ana.draft().await;
    let seen = ana.seen(draft).await;
    let mut admin = server.place.postgres.connect(ADMIN).await;
    let right: String = sqlx::query_scalar("select pg_get_functiondef('issued_json'::regproc)")
        .fetch_one(&mut admin)
        .await
        .unwrap();
    // As if someone else had it locked for too long.
    let busy = "create or replace function issued_json(p_document uuid) returns jsonb
        language plpgsql stable as $$ begin
            raise exception 'x' using errcode = 'lock_not_available';
        end $$";
    let gone = "create or replace function issued_json(p_document uuid) returns jsonb
        language sql stable as $$ select '{\"document\": {}}'::jsonb $$";
    for (broken, code) in [(busy, Code::TryAgain), (gone, Code::InternalError)] {
        admin.execute(broken).await.unwrap();
        let got = ana.issue(draft, &seen).await;
        got.refuses(Request::IssueDraft, code);
        admin.execute(AssertSqlSafe(right.clone())).await.unwrap();
        assert_eq!(ana.numbers().await, Vec::<String>::new());
    }
    // Nor did it stop the company, as a document that someone changed would.
    let issued = ana.issue(draft, &seen).await.answers(Request::IssueDraft);
    assert_eq!(issued["document_number"], json!("FT A/1"));
}

/// No number is used, and what was already issued doesn't need another signature.
#[tokio::test]
async fn the_signing_program_is_stopped() {
    let mut server = alone().await;
    let session = server.company.ana.clone();
    let mut ana = Browser::with(&server, &session);
    let (first, second) = (ana.draft().await, ana.draft().await);
    let (seen, other) = (ana.seen(first).await, ana.seen(second).await);
    let issued = ana.issue(first, &seen).await.answers(Request::IssueDraft);
    Arc::get_mut(&mut server.place).unwrap().signing.kill();
    let mut ana = Browser::with(&server, &session);
    let got = ana.issue(second, &other).await;
    got.refuses(Request::IssueDraft, Code::SigningUnavailable);
    let again = ana.issue(first, &seen).await;
    assert_eq!(again.answers(Request::IssueDraft), issued);
    Arc::get_mut(&mut server.place).unwrap().signing.restart();
    let mut ana = Browser::with(&server, &session);
    let got = ana.issue(second, &other).await;
    let issued = got.answers(Request::IssueDraft);
    assert_eq!(issued["document_number"], json!("FT A/2"));
}

/// Whoever installed the program has to look at the keys. No number is used, and what exists is still given.
#[tokio::test]
async fn a_key_that_is_not_the_right_one_issues_nothing() {
    let server = alone().await;
    let mut ana = Browser::with(&server, &server.company.ana);
    let (first, second) = (ana.draft().await, ana.draft().await);
    let (seen, other) = (ana.seen(first).await, ana.seen(second).await);
    let issued = ana.issue(first, &seen).await.answers(Request::IssueDraft);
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
        let got = ana.issue(second, &other).await;
        got.refuses(Request::IssueDraft, code);
        let again = ana.issue(first, &seen).await;
        assert_eq!(again.answers(Request::IssueDraft), issued);
    }
    know_key(&server, Some(&right)).await;
    let got = ana.issue(second, &other).await;
    let issued = got.answers(Request::IssueDraft);
    assert_eq!(issued["document_number"], json!("FT A/2"));
}

/// What the database takes for the key of the only version.
pub(super) async fn know_key(server: &Connected, key: Option<&[u8]>) {
    let mut admin = server.place.postgres.connect(ADMIN).await;
    let alone = "set session_replication_role = replica";
    admin.execute(alone).await.unwrap();
    let change = sqlx::query("update signing_keys set public_key = $1").bind(key);
    change.execute(&mut admin).await.unwrap();
}

/// As in every version, until there is a producer to put in it.
#[tokio::test]
async fn a_version_without_a_producer_only_shows() {
    let place = Arc::new(Place::of_a_producer().await);
    let limits = Limits::default();
    let server =
        Connected::start_by(common::real_producer(), place, limits, Screens::default()).await;
    let mut ana = Browser::with(&server, &server.company.ana);
    let (issued, draft) = (ana.draft().await, ana.draft().await);
    let seen = ana.seen(issued).await;
    let document = ana.issue(issued, &seen).await.answers(Request::IssueDraft);

    let nobody = crate::producer::producer();
    assert!(!nobody.is_known());
    let companies = Companies::open(&server.place.outside, nobody).await;
    let companies = Arc::new(companies.unwrap());
    let origin = Origin::parse(HERE).unwrap();
    let without = Server::with(limits, |work| {
        router(origin, Screens::default(), None, limits, work, companies)
    });
    let without = without.await;
    let check = ana.asking(Request::CheckDraft, draft, &Value::Null);
    let check = without.send(&check).await.answers(Request::CheckDraft);
    assert_eq!(told(&check["problems"]), [("no_producer", "")]);
    let seen = json!({"fingerprint": check["fingerprint"], "confirmed": []});
    let got = without
        .send(&ana.asking(Request::IssueDraft, draft, &seen))
        .await;
    got.refuses(Request::IssueDraft, Code::NoProducer);
    let got = without
        .send(&ana.asking(Request::IssueDraft, issued, &seen))
        .await;
    assert_eq!(got.answers(Request::IssueDraft), document);
    // The header of the file would be blank too.
    let year: u16 = document["date"].as_str().unwrap()[..4].parse().unwrap();
    let body = json!({"year": year, "month": null});
    let chefe = Browser::with(&server, &server.company.chefe);
    let export = chefe.asking(Request::ExportSaft, Uuid::nil(), &body);
    let got = without.send(&export).await;
    got.refuses(Request::ExportSaft, Code::NoProducer);
    assert_eq!(server.send(&export).await.status, 200);
}

/// Made-up documents and real ones never go in the same database.
#[tokio::test]
async fn a_made_up_producer_never_mixes_with_another() {
    let limits = Limits::default();
    let (real, nobody) = (common::real_producer(), crate::producer::producer());
    let refused = async |server: &Connected, producer: Producer| {
        let opened = Companies::open(&server.place.outside, producer).await;
        opened.err().unwrap_or_default()
    };
    let server = alone().await;
    // Nothing was issued yet, but the key is only for tests.
    let reason = refused(&server, real.clone()).await;
    assert!(
        reason.contains("1.txt") && reason.contains("só serve para testes"),
        "{reason}"
    );
    assert_eq!(refused(&server, nobody.clone()).await, "");
    issue_one(&server).await;
    // Also by a version that issues nothing, or the first one that does would find it too late.
    for normal in [real.clone(), nobody.clone()] {
        let reason = refused(&server, normal).await;
        assert!(reason.contains("produtor fictício"), "{reason}");
    }
    assert_eq!(refused(&server, common::producer()).await, "");

    let place = Arc::new(Place::of_a_producer().await);
    let server = Connected::start_by(real.clone(), place, limits, Screens::default()).await;
    let document = issue_one(&server).await;
    let reason = refused(&server, common::producer()).await;
    assert!(reason.contains("versão verdadeira"), "{reason}");
    // A project can change hands.
    let other = Producer {
        // Also with a wrong check digit.
        nif: "510000000".into(),
        ..real.clone()
    };
    for normal in [real.clone(), other, nobody] {
        assert_eq!(refused(&server, normal).await, "");
    }
    // A document that was changed only stops its company.
    let sql = format!("update documents set issuer_nif = '599999993' where id = '{document}'");
    change(&server, &sql).await;
    assert_eq!(refused(&server, real).await, "");
    let mut ana = Browser::with(&server, &server.company.ana);
    let got = ana
        .ask_about(Request::GetDocument, document, Value::Null)
        .await;
    got.refuses(Request::GetDocument, Code::CompanyStopped);
}

pub(super) async fn issue_one(server: &Connected) -> Uuid {
    let mut ana = Browser::with(server, &server.company.ana);
    let draft = ana.draft().await;
    let seen = ana.seen(draft).await;
    assert_eq!(ana.issue(draft, &seen).await.status, 200);
    draft
}

/// Each reason that only the draft can have, and all of them come with their place.
#[tokio::test]
async fn a_draft_that_can_not_be_issued_says_why() {
    let server = Connected::usual().await;
    let mut ana = Browser::with(&server, &server.company.ana);
    let invoice = issue_one(&server).await;
    let app = &mut server.place.postgres.connect(APP).await;
    // A simplified invoice, that nobody can issue yet.
    let kind = server.company.add_series(app, "FS", "S").await;
    let notes = server.company.add_series(app, "NC", "N").await;
    let lines = [(1, "99", "10.00")];
    let note = server.company.note(app, notes, invoice, &lines).await;
    let mut drafts = Vec::new();
    for change in [
        |body: &mut Value, _: Uuid| body["date"] = json!("2020-01-01"),
        |body: &mut Value, _: Uuid| body["lines"][0]["description"] = json!("Hora 🎉"),
        |body: &mut Value, series: Uuid| body["series_id"] = json!(series),
    ] {
        let (id, mut body) = (Uuid::now_v7(), sale(&server.company));
        change(&mut body, kind);
        assert_eq!(ana.save(id, None, &body).await.status, 201);
        drafts.push(id);
    }
    drafts.push(note);
    let expected = [
        ("date_before_last", "/date"),
        ("cannot_print", "/lines/0/description"),
        ("unsupported_type", "/series_id"),
        ("too_much_quantity", "/lines/0/quantity"),
    ];
    for (draft, expected) in drafts.into_iter().zip(expected) {
        let seen = ana.seen(draft).await;
        let got = ana.issue(draft, &seen).await;
        let problem = got.refuses(Request::IssueDraft, Code::InvalidDraft);
        assert_eq!(told(&json!(problem.errors)), [expected]);
    }
    // The series closes after someone saw the draft.
    let draft = ana.draft().await;
    let seen = ana.seen(draft).await;
    let series = server.company.series[0];
    let close = format!("update series set closed_at = now() where id = '{series}'");
    server.company.by_owner(&close).await.unwrap();
    let got = ana.issue(draft, &seen).await;
    got.refuses(Request::IssueDraft, Code::SeriesClosed);
}

/// Gives this the first time that someone reads the draft, and `then` the next ones. Whoever only reads can't write
/// anything, so what says that it was read is a lock, which stays with the connection.
async fn read_first(server: &Connected, first: &str, then: &str) {
    let mut owner = server.place.postgres.connect(OWNER).await;
    let change = format!(
        "alter function shown_draft_json rename to draft_now;
         create function shown_draft_json(p_draft uuid) returns jsonb language plpgsql volatile as $$
         declare
             was_read boolean := exists (
                 select from pg_locks where locktype = 'advisory' and objid = 1
             );
         begin
             perform pg_try_advisory_lock(1);
             return case when was_read then {then} else {first} end;
         end $$"
    );
    owner.execute(AssertSqlSafe(change)).await.unwrap();
}

/// What is wrong with the new one isn't what the person saw.
#[tokio::test]
async fn a_draft_that_changes_while_it_is_refused() {
    let server = alone().await;
    let mut ana = Browser::with(&server, &server.company.ana);
    let (draft, mut body) = (Uuid::now_v7(), sale(&server.company));
    body["lines"][0]["unit_price"] = Value::Null;
    ana.save(draft, None, &body).await;
    let seen = ana.seen(draft).await;
    let changed = "draft_now(p_draft) || '{\"today\": \"2000-01-01\"}'::jsonb";
    read_first(&server, "draft_now(p_draft)", changed).await;
    let got = ana.issue(draft, &seen).await;
    got.refuses(Request::IssueDraft, Code::DraftChanged);
}

/// Someone else corrects it and issues it at the same moment. The person gets that document, and not what
/// was wrong before.
#[tokio::test]
async fn a_draft_that_is_issued_while_it_is_refused() {
    let server = alone().await;
    let mut ana = Browser::with(&server, &server.company.ana);
    let (draft, mut body) = (Uuid::now_v7(), sale(&server.company));
    body["lines"][0]["unit_price"] = Value::Null;
    ana.save(draft, None, &body).await;
    let old = ana.seen(draft).await;
    let mut admin = server.place.postgres.connect(ADMIN).await;
    let company = format!("set open_fatura.company_id = '{}'", server.company.id);
    admin.execute(AssertSqlSafe(company)).await.unwrap();
    let as_it_was: String = sqlx::query_scalar("select shown_draft_json($1)::text")
        .bind(draft)
        .fetch_one(&mut admin)
        .await
        .unwrap();
    let got = ana.save(draft, Some(1), &sale(&server.company)).await;
    assert_eq!(got.status, 200);
    let seen = ana.seen(draft).await;
    let issued = ana.issue(draft, &seen).await.answers(Request::IssueDraft);
    let first = format!("'{}'::jsonb", as_it_was.replace('\'', "''"));
    read_first(&server, &first, "draft_now(p_draft)").await;
    let got = ana.issue(draft, &old).await;
    assert_eq!(got.answers(Request::IssueDraft), issued);
}

/// The other one is still being saved when this one finds out that there is none.
#[tokio::test]
async fn two_people_create_the_same_record() {
    let server = Connected::usual().await;
    let mut ana = Browser::with(&server, &server.company.ana);
    let company = server.company.id;
    let (one, other) = (Uuid::now_v7(), Uuid::now_v7());
    let product =
        json!({"code": "X", "kind": "S", "description": "Deste", "unit": "h", "usual": null});
    let mut client = customer("Deste");
    client["code"] = json!("X");
    for (request, read, id, body, insert, place) in [
        (
            Request::SaveCustomer,
            Request::GetCustomer,
            one,
            client,
            format!(
                "insert into customers (company_id, id, code, name, address, city, postal_code, country)
                 values ('{company}', '{one}', 'Y', 'Do outro', 'Rua', 'Porto', '4000-001', 'PT')"
            ),
            "/customer/name",
        ),
        (
            Request::SaveProduct,
            Request::GetProduct,
            other,
            product,
            format!(
                "insert into products (company_id, id, code, kind, description, unit)
                 values ('{company}', '{other}', 'Y', 'S', 'Do outro', 'h')"
            ),
            "/product/description",
        ),
    ] {
        let mut admin = server.place.postgres.connect(ADMIN).await;
        let begin = format!("set session_replication_role = replica; begin; {insert}");
        admin.execute(AssertSqlSafe(begin)).await.unwrap();
        let (got, ()) = tokio::join!(ana.save_as(request, id, None, &body), async {
            sleep(5 * SHORT).await;
            admin.execute("commit").await.unwrap();
        });
        got.refuses(request, Code::ChangedMeanwhile);
        let saved = ana.gets(read, id).await;
        assert_eq!(saved.pointer(place), Some(&json!("Do outro")));
    }
}

/// The others still show, and so does this one. Only reading it says whether it's as it was issued.
#[tokio::test]
async fn a_changed_number_does_not_hide_the_list() {
    let server = Connected::usual().await;
    let (first, second) = (issue_one(&server).await, issue_one(&server).await);
    let sql = format!("update documents set document_number = 'x' where id = '{first}'");
    change(&server, &sql).await;
    let mut ana = Browser::with(&server, &server.company.ana);
    let listed = ana.gets(Request::ListDocuments, Uuid::nil()).await;
    let shown = |index: usize| {
        let it = &listed["items"][index];
        (
            it["id"].clone(),
            it["kind"].clone(),
            it["document_number"].clone(),
        )
    };
    assert_eq!(shown(0), (json!(second), json!("FT"), json!("FT A/2")));
    assert_eq!(shown(1), (json!(first), json!("FT"), json!("x")));
}

/// Whether everything was paid is the last question, so the type of the document can change until then.
#[tokio::test]
async fn what_was_received_stays_in_the_draft() {
    let server = Connected::usual().await;
    let mut it = Issuing::new(&server).await;
    let receipts = server.company.add_series(&mut it.app, "FR", "R").await;
    let mut ana = Browser::with(&server, &server.company.ana);
    let mut body = sale(&server.company);
    body["series_id"] = json!(receipts);
    body["payments"] = json!([
        {"mechanism": "NU", "amount": "4.60", "date": null},
        {"mechanism": "TB", "amount": "10", "date": "2026-12-01"},
        {"mechanism": null, "amount": null, "date": null},
    ]);
    body["withholdings"] = json!([
        {"kind": "IRS", "description": "Artigo 101.º do CIRS", "amount": "5"},
        {"kind": "IS", "description": "Artigo 101.º do CIRS", "amount": "0"},
    ]);
    body["waives_withholding"] = json!(true);
    let draft = Uuid::now_v7();
    let saved = ana.save(draft, None, &body).await;
    saved.did(Request::SaveDraft);
    let read = ana.gets(Request::GetDraft, draft).await;
    for name in ["payments", "withholdings", "waives_withholding"] {
        assert_eq!(read[name], body[name], "{name}");
    }

    // Each problem is where the screen has the field.
    let checked = ana.ask_about(Request::CheckDraft, draft, Value::Null).await;
    let checked = checked.answers(Request::CheckDraft);
    let problems = checked["problems"].as_array().unwrap();
    let place = |code: &str| {
        let found: Vec<_> = problems.iter().filter(|it| it["code"] == code).collect();
        found
            .iter()
            .map(|it| it["pointer"].clone())
            .collect::<Vec<_>>()
    };
    let required = ["/payments/2/mechanism", "/payments/2/amount"];
    assert_eq!(place("required"), required, "{problems:#?}");
    assert_eq!(place("paid_before_sale"), ["/payments/1/date"]);
    assert_eq!(place("not_an_item"), ["/withholdings/1/description"]);
    assert_eq!(place("zero"), ["/withholdings/1/amount"]);
    assert_eq!(checked["to_receive"], Value::Null);

    // All on the same day, but before today. Each payment says so in its place.
    body["lines"][0]["tax_point_date"] = json!("2026-12-01");
    body["payments"] = json!([
        {"mechanism": "NU", "amount": "4.60", "date": "2026-12-01"},
        {"mechanism": "TB", "amount": "15.00", "date": "2026-12-01"},
    ]);
    body["withholdings"].as_array_mut().unwrap().pop();
    let saved = ana.save(draft, Some(1), &body).await;
    saved.did(Request::SaveDraft);
    let checked = ana.ask_about(Request::CheckDraft, draft, Value::Null).await;
    let checked = checked.answers(Request::CheckDraft);
    assert_eq!(checked["to_receive"], "19.60");
    let warnings = checked["warnings"].as_array().unwrap();
    let late = warnings.iter().filter(|it| it["code"] == "paid_earlier");
    let late: Vec<_> = late.map(|it| it["pointer"].clone()).collect();
    assert_eq!(late, ["/payments/0/date", "/payments/1/date"]);

    // It was only a part. As an invoice, the draft still has it, and says why it can't go like that.
    body["series_id"] = json!(server.company.series[0]);
    body["payments"] = json!([{"mechanism": "NU", "amount": "4.60", "date": null}]);
    body["withholdings"] = json!([]);
    body["waives_withholding"] = json!(false);
    let saved = ana.save(draft, Some(2), &body).await;
    saved.did(Request::SaveDraft);
    let checked = ana.ask_about(Request::CheckDraft, draft, Value::Null).await;
    let checked = checked.answers(Request::CheckDraft);
    assert_eq!(checked["problems"][0]["code"], "only_in_invoice_receipts");
    assert_eq!(checked["problems"][0]["pointer"], "/payments");
    let read = ana.gets(Request::GetDraft, draft).await;
    assert_eq!(read["payments"], body["payments"]);
}

/// Someone duplicates a line, or opens the draft again, and changes the customer.
#[tokio::test]
async fn a_price_of_another_customer_is_not_issued() {
    let server = Connected::usual().await;
    let mut ana = Browser::with(&server, &server.company.ana);
    let other = Uuid::now_v7();
    let got = ana
        .save_as(Request::SaveCustomer, other, None, &customer("Outro"))
        .await;
    assert_eq!(got.status, 201);
    let (draft, mut body) = (Uuid::now_v7(), sale(&server.company));
    ana.save(draft, None, &body).await.did(Request::SaveDraft);
    let read = ana.gets(Request::GetDraft, draft).await;
    assert_eq!(read["lines"][0]["proposed"], Value::Null);
    let customer = server.company.customer;
    let proposed = json!({"customer_id": customer, "price": true, "vat": true, "discount": false});
    body["lines"][0]["proposed"] = proposed.clone();
    ana.save(draft, Some(1), &body)
        .await
        .did(Request::SaveDraft);
    let read = ana.gets(Request::GetDraft, draft).await;
    assert_eq!(read["lines"][0]["proposed"], proposed);
    let seen = ana.seen(draft).await;

    body["customer"] = json!({"record": other});
    ana.save(draft, Some(2), &body)
        .await
        .did(Request::SaveDraft);
    let checked = ana.gets(Request::CheckDraft, draft).await;
    let expected = [
        ("proposed_to_another", "/lines/0/unit_price"),
        ("proposed_to_another", "/lines/0/vat_category"),
    ];
    assert_eq!(told(&checked["problems"]), expected);
    let now = json!({"fingerprint": checked["fingerprint"], "confirmed": []});
    let got = ana.issue(draft, &now).await;
    let problem = got.refuses(Request::IssueDraft, Code::InvalidDraft);
    assert_eq!(told(&json!(problem.errors)), expected);
    ana.issue(draft, &seen)
        .await
        .refuses(Request::IssueDraft, Code::DraftChanged);

    // A person wrote them now.
    body["lines"][0]["proposed"] = Value::Null;
    ana.save(draft, Some(3), &body)
        .await
        .did(Request::SaveDraft);
    let read = ana.gets(Request::GetDraft, draft).await;
    assert_eq!(read["lines"][0]["proposed"], Value::Null);
    let seen = ana.seen(draft).await;
    ana.issue(draft, &seen).await.did(Request::IssueDraft);

    let draft = Uuid::now_v7();
    body["lines"][0]["proposed"] = json!({
        "customer_id": draft, "price": false, "vat": false, "discount": false,
    });
    let got = ana.save(draft, None, &body).await;
    let problem = got.refuses(Request::SaveDraft, Code::InvalidFields);
    assert_eq!(pointers(&problem), ["/lines/0/proposed/customer_id"]);
    for wrong in [
        json!({"price": true, "vat": true, "discount": true}),
        json!({"customer_id": null, "price": true, "vat": true}),
        json!({"customer_id": null, "price": true, "vat": true, "discount": true, "quantity": true}),
    ] {
        body["lines"][0]["proposed"] = wrong;
        let got = ana.save(draft, None, &body).await;
        got.refuses(Request::SaveDraft, Code::InvalidRequest);
    }
}

#[tokio::test]
async fn an_invoice_receipt_answers_how_it_was_paid() {
    let server = Connected::usual().await;
    let mut it = Issuing::new(&server).await;
    let receipts = server.company.add_series(&mut it.app, "FR", "R").await;
    let mut ana = Browser::with(&server, &server.company.ana);
    let mut body = sale(&server.company);
    body["series_id"] = json!(receipts);
    body["payments"] = json!([{"mechanism": "MB", "amount": null, "date": null}]);
    body["withholdings"] = json!([
        {"kind": "IRS", "description": "Artigo 101.º do CIRS", "amount": "4.60"},
    ]);
    body["waives_withholding"] = json!(true);
    let first = Uuid::now_v7();
    ana.save(first, None, &body).await.did(Request::SaveDraft);
    let seen = ana.seen(first).await;
    let issued = ana.issue(first, &seen).await;
    let issued = issued.answers(Request::IssueDraft);
    let read = ana.gets(Request::GetDocument, first).await;
    for shown in [&issued, &read] {
        assert_eq!(shown["kind"], "FR", "{shown:#}");
        let paid = json!([{"mechanism": "MB", "amount": "20.00", "date": shown["date"]}]);
        assert_eq!(shown["payments"], paid);
        let withheld = json!([
            {"kind": "IRS", "description": "Artigo 101.º do CIRS", "amount": "4.60"},
        ]);
        assert_eq!(shown["withholdings"], withheld);
        assert_eq!(shown["waives_withholding"], true);
        assert_eq!(shown["totals"]["gross"], "24.60");
        assert_eq!(shown["outstanding"], "0.00");
    }

    // The same money again. It says of which one, and only goes on if someone confirms it.
    let second = Uuid::now_v7();
    ana.save(second, None, &body).await.did(Request::SaveDraft);
    let checked = ana
        .ask_about(Request::CheckDraft, second, Value::Null)
        .await;
    let checked = checked.answers(Request::CheckDraft);
    assert_eq!(checked["to_confirm"], json!(["repeated_payment"]));
    let warnings = checked["warnings"].as_array().unwrap();
    let place = |code: &str| {
        let found = warnings.iter().find(|it| it["code"] == code);
        found.map(|it| it["pointer"].clone()).unwrap()
    };
    // This one only says it, and nobody has to confirm it.
    assert_eq!(place("withheld_and_waived"), "/waives_withholding");
    assert_eq!(place("repeated_payment"), "/payments");
    let warning = warnings.iter().find(|it| it["code"] == "repeated_payment");
    let warning = warning.unwrap();
    let detail = warning["detail"].as_str().unwrap();
    assert!(detail.contains("FR R/1, às "), "{detail}");
    let mut seen = json!({"fingerprint": checked["fingerprint"], "confirmed": []});
    let refused = ana.issue(second, &seen).await;
    refused.refuses(Request::IssueDraft, Code::NeedsConfirmation);
    seen["confirmed"] = json!(["repeated_payment"]);
    ana.issue(second, &seen).await.did(Request::IssueDraft);
}
