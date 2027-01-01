// SPDX-License-Identifier: AGPL-3.0-or-later
//! Documents and receipts by email. Nothing leaves the computer: whoever takes the messages is here. What each case does
//! is in `servidor/tests/sending.rs`.

use super::companies::{add_company, cookie};
use super::drafting::since;
use super::receiving::{self, Receiving};
use super::second_copy::wait_for;
use super::*;
use crate::services::Patience;
use common::OTHER_NIF;
use open_fatura_servidor::{EmailAnswer, EmailContent, Handed, Mailer, Message};
use std::pin::Pin;
use tokio::sync::Notify;

/// It keeps where each message went, and only answers when the test says.
#[derive(Debug, Default)]
struct Post {
    got: std::sync::Mutex<Vec<String>>,
    goes: Notify,
}

impl Mailer for Post {
    fn address(&self) -> &'static str {
        "envios@programa.example"
    }

    fn send<'a>(
        &'a self,
        message: Message<'a>,
    ) -> Pin<Box<dyn Future<Output = Handed> + Send + 'a>> {
        self.got.lock().unwrap().push(message.to.into());
        Box::pin(async {
            self.goes.notified().await;
            Handed::Accepted
        })
    }
}

impl Post {
    fn got(&self) -> usize {
        self.got.lock().unwrap().len()
    }
}

async fn with(post: &Arc<Post>) -> Connected {
    with_in(Place::shared().await, post, Limits::default()).await
}

async fn with_in(place: Arc<Place>, post: &Arc<Post>, limits: Limits) -> Connected {
    let post: Arc<dyn Mailer> = Arc::<Post>::clone(post);
    let producer = common::producer();
    let server = Connected::start_as(producer, place, limits, Screens::default(), |it| {
        it.sending_by(post)
    });
    let server = server.await;
    ready(&server).await;
    server
}

/// The company has an email, and its customer accepted to receive documents.
async fn ready(server: &Connected) {
    let company = &server.company;
    let mut app = server.place.postgres.connect(APP).await;
    let email = "select change_company_email(
        (select revision from companies where id = current_company()), 'respostas@empresa.example')";
    let changed = company.run_as(&company.chefe, &mut app, email).await;
    changed.unwrap();
    let content = EmailContent {
        email: Some("faturas@cliente.example".into()),
        answer: Some(EmailAnswer::Word),
    };
    let issuer = &server.services.issuer;
    let saved =
        issuer.save_customer_email(company.id, &company.ana, company.customer, None, &content);
    saved.await.unwrap();
}

/// What the screen sends, after showing this.
fn agreed(seen: &Value) -> Value {
    json!({"id": Uuid::new_v4(), "fingerprint": seen["fingerprint"], "address_confirmed": true})
}

/// Nobody has to wait for the mail server. The person goes on to the next invoice, and finds out later.
#[tokio::test]
async fn it_goes_on_without_the_browser() {
    let post = Arc::<Post>::default();
    let server = with(&post).await;
    let document = Issuing::new(&server).await.issue().await;
    let mut ana = Browser::with(&server, &server.company.ana);
    let seen = ana
        .ask_about(Request::GetDocumentEmails, document.id, Value::Null)
        .await
        .did(Request::GetDocumentEmails);
    let asking = asking(
        server.company.id,
        Request::SendDocument,
        document.id,
        &agreed(&seen),
    );
    let asking = asking.cookie(ana.cookie.as_deref().unwrap());
    let mut connection = server.connect().await;
    connection.write_all(&asking.bytes()).await.unwrap();
    let limit = Instant::now() + LONG;
    while post.got() == 0 {
        assert!(Instant::now() < limit, "it never got to the mail server");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    // The person closes the page.
    drop(connection);
    let outcome = async |ana: &mut Browser<'_>| {
        let got = ana.ask_about(Request::GetDocumentEmails, document.id, Value::Null);
        let shown = got.await.did(Request::GetDocumentEmails);
        shown["sent"][0]["outcome"].as_str().unwrap().to_string()
    };
    tokio::time::sleep(SHORT).await;
    assert_eq!(outcome(&mut ana).await, "sending");
    let mut chefe = Browser::with(&server, &server.company.chefe);
    let cancel = Request::CancelDocument;
    let request = json!({"reason": "Engano", "original_printed": true, "original_recovered": true,
        "confirmed": []});
    let problem = chefe.ask_about(cancel, document.id, request).await;
    let problem = problem.refuses(cancel, Code::InvalidFields);
    assert_eq!(json!(problem.errors[0].code), "being_sent");
    post.goes.notify_one();
    while outcome(&mut ana).await == "sending" {
        assert!(Instant::now() < limit, "nobody wrote down what happened");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert_eq!(outcome(&mut ana).await, "accepted");
    assert_eq!(post.got(), 1);
}

/// The mail server is someone else's. When it's stuck, whoever issues, looks or signs in doesn't notice, in this company or
/// in another one.
#[tokio::test]
async fn a_stuck_mail_server_stops_nobody() {
    let usual = Limits::default();
    // The ones of one company, and then the ones of all of them.
    let of_all = Limits {
        mailing_of_company: usual.company,
        ..usual
    };
    for (limits, most) in [(usual, 2), (of_all, 4)] {
        stuck(limits, most).await;
    }
}

async fn stuck(limits: Limits, most: usize) {
    let post = Arc::<Post>::default();
    let place = Arc::new(Place::new().await);
    let server = with_in(place, &post, limits).await;
    let login = name("rita");
    let password = made_up("right");
    let postgres = &server.place.postgres;
    let other = add_company(postgres, 1, OTHER_NIF, &login, password).await;
    server.companies.look(Patience::Little).await.unwrap();

    let mut it = Issuing::new(&server).await;
    let mut ana = Browser::with(&server, &server.company.ana);
    let get = Request::GetDocumentEmails;
    let send = Request::SendDocument;
    let mut documents = Vec::new();
    for _ in 0..=most {
        let id = it.issue().await.id;
        let seen = ana.ask_about(get, id, Value::Null).await.did(get);
        documents.push((id, agreed(&seen)));
    }
    let (last, agreed_last) = documents.pop().unwrap();
    let mut waiting = Vec::new();
    for (id, body) in &documents {
        let before = post.got();
        let mut one = server.connect().await;
        let ask = ana.asking(send, *id, body);
        one.write_all(&ask.bytes()).await.unwrap();
        let limit = Instant::now() + LONG;
        while post.got() == before {
            assert!(Instant::now() < limit, "it never got to the mail server");
            tokio::time::sleep(SHORT / 10).await;
        }
        waiting.push(one);
    }
    // There is no place for another one. It hears so at once, and nothing was done.
    let start = Instant::now();
    let got = ana.ask_about(send, last, agreed_last.clone()).await;
    got.refuses(send, Code::TryAgain);
    assert!(start.elapsed() < limits.room, "{:?}", start.elapsed());
    let there = ana.ask_about(get, last, Value::Null).await.did(get);
    assert_eq!(there["sent"], json!([]));
    // Whoever lost the answer to one of the others hears what is known about it, and never that it wasn't done.
    let (id, body) = &documents[0];
    let again = ana.ask_about(send, *id, body.clone()).await.did(send);
    assert_eq!(again["sent"][0]["outcome"], "sending");
    // Everything else goes on, also for the same person.
    for _ in 0..3 {
        let draft = ana.draft().await;
        let seen = ana.seen(draft).await;
        assert_eq!(ana.issue(draft, &seen).await.status, 200);
        ana.gets(Request::ListDocuments, Uuid::nil()).await;
    }
    let body = json!({"login": login, "password": password});
    let sign_in = asking(other, Request::SignIn, Uuid::nil(), &body);
    let theirs = cookie(&server.send(&sign_in).await);
    let look = asking(other, Request::ListDocuments, Uuid::nil(), &Value::Null);
    assert_eq!(server.send(&look.cookie(&theirs)).await.status, 200);
    assert_eq!(post.got(), most);
    // When there is a place, the same request goes.
    for one in &mut waiting {
        post.goes.notify_one();
        let got = read_all(one).await.remove(0).did(send);
        assert_eq!(got["sent"][0]["outcome"], "accepted");
    }
    post.goes.notify_one();
    let sent = ana.ask_about(send, last, agreed_last).await.did(send);
    assert_eq!(sent["sent"][0]["outcome"], "accepted");
}

/// The message left, and Postgres went away before anyone saved what happened.
#[tokio::test]
async fn an_error_after_the_message_left_is_not_a_refusal() {
    let post = Arc::<Post>::default();
    let place = Arc::new(Place::new().await);
    let mut server = with_in(place, &post, Limits::default()).await;
    let document = Issuing::new(&server).await.issue().await;
    let mut ana = Browser::with(&server, &server.company.ana);
    let get = Request::GetDocumentEmails;
    let seen = ana.ask_about(get, document.id, Value::Null).await.did(get);
    let send = Request::SendDocument;
    let ask = asking(server.company.id, send, document.id, &agreed(&seen));
    let ask = ask.cookie(ana.cookie.as_deref().unwrap());
    let mut connection = server.connect().await;
    connection.write_all(&ask.bytes()).await.unwrap();
    let limit = Instant::now() + LONG;
    while post.got() == 0 {
        assert!(Instant::now() < limit, "it never got to the mail server");
        tokio::time::sleep(SHORT / 10).await;
    }
    Arc::get_mut(&mut server.place).unwrap().postgres.crash();
    post.goes.notify_one();
    let got = read_all(&mut connection).await.remove(0).did(send);
    assert_eq!(got["sent"][0]["outcome"], "unknown");
    assert_eq!(got["next"], Value::Null);
}

/// Whoever saves is told after some seconds that the other machine stopped. A message that already left can't be left alone
/// like that, or nobody would write down what the mail server says.
#[tokio::test]
async fn a_message_on_its_way_waits_for_the_answer_without_the_other_machine() {
    let post = Arc::<Post>::default();
    let place = Arc::new(Place::new().await);
    let server = with_in(place, &post, Limits::default()).await;
    let document = Issuing::new(&server).await.issue().await;
    let postgres = &server.place.postgres;
    let receiver = common::Receiver::start(postgres).await;
    wait_for(postgres, "other").await;
    let mut ana = Browser::with(&server, &server.company.ana);
    let get = Request::GetDocumentEmails;
    let seen = ana.ask_about(get, document.id, Value::Null).await.did(get);
    let send = Request::SendDocument;
    let ask = ana.asking(send, document.id, &agreed(&seen));
    let mut connection = server.connect().await;
    connection.write_all(&ask.bytes()).await.unwrap();
    let limit = Instant::now() + LONG;
    while post.got() == 0 {
        assert!(Instant::now() < limit, "it never got to the mail server");
        tokio::time::sleep(SHORT / 10).await;
    }
    drop(receiver);
    // Longer than whoever saves waits for it.
    tokio::time::sleep(Duration::from_secs(12)).await;
    let mut first = [0];
    let early = timeout(SHORT, connection.peek(&mut first)).await;
    assert!(early.is_err(), "it was given up");
    // It comes back, and what the mail server said is saved.
    wait_for(postgres, "").await;
    post.goes.notify_one();
    let got = read_all(&mut connection).await.remove(0).did(send);
    assert_eq!(got["sent"][0]["outcome"], "accepted");
}

/// Whoever saves leaves one connection of the company to whoever looks, and a message on its way counts as one that saves.
/// With two of them waiting for the mail server, someone still issues. Then the other machine stops, and looking goes on.
#[tokio::test]
async fn messages_on_their_way_leave_a_connection_for_whoever_looks() {
    let post = Arc::<Post>::default();
    let place = Arc::new(Place::new().await);
    let server = with_in(place, &post, Limits::default()).await;
    let mut it = Issuing::new(&server).await;
    let postgres = &server.place.postgres;
    let receiver = common::Receiver::start(postgres).await;
    wait_for(postgres, "other").await;
    let mut ana = Browser::with(&server, &server.company.ana);
    let mut sending = Vec::new();
    for number in 1..=Limits::default().mailing_of_company {
        let id = it.issue().await.id;
        let get = Request::GetDocumentEmails;
        let seen = ana.ask_about(get, id, Value::Null).await.did(get);
        let mut one = server.connect().await;
        let ask = ana.asking(Request::SendDocument, id, &agreed(&seen));
        one.write_all(&ask.bytes()).await.unwrap();
        let limit = Instant::now() + LONG;
        while post.got() < number {
            assert!(Instant::now() < limit, "it never got to the mail server");
            tokio::time::sleep(SHORT / 10).await;
        }
        sending.push(one);
    }
    let draft = ana.draft().await;
    let seen = ana.seen(draft).await;
    assert_eq!(ana.issue(draft, &seen).await.status, 200);

    // Two more that save, stopped halfway.
    let mut admin = postgres.connect(ADMIN).await;
    let hold = "begin; lock table customers in exclusive mode";
    admin.execute(hold).await.unwrap();
    let customer = json!({"code": null, "name": "Cliente", "nif": null, "address": null, "city": null,
        "postal_code": null, "country": "PT", "is_taxable_person": null});
    let mut saving = Vec::new();
    for _ in 0..2 {
        let mut one = server.connect().await;
        let ask = ana.asking(Request::SaveCustomer, Uuid::now_v7(), &customer);
        one.write_all(&since(ask, None).bytes()).await.unwrap();
        saving.push(one);
    }
    let mut look = postgres.connect(ADMIN).await;
    let mut waiting = async |event: &str, most: i64| {
        let count = "select count(*) from pg_stat_activity
            where usename = 'open_fatura_app' and (wait_event = $1 or wait_event_type = $1)";
        let limit = Instant::now() + LONG;
        loop {
            let there: i64 = sqlx::query_scalar(count)
                .bind(event)
                .fetch_one(&mut look)
                .await
                .unwrap();
            if there >= most {
                return;
            }
            assert!(
                Instant::now() < limit,
                "only {there} of {most} wait for {event}"
            );
            tokio::time::sleep(SHORT / 10).await;
        }
    };
    waiting("Lock", 1).await;
    // Any other one would be there by now.
    tokio::time::sleep(5 * SHORT).await;
    drop(receiver);
    for _ in &sending {
        post.goes.notify_one();
        tokio::time::sleep(SHORT / 10).await;
    }
    admin.execute("rollback").await.unwrap();
    waiting("SyncRep", 3).await;
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(3) {
        let got = ana
            .ask_about(Request::GetCompany, Uuid::nil(), Value::Null)
            .await;
        assert_eq!(got.status, 200);
        assert!(start.elapsed() < Duration::from_secs(5), "it had to wait");
    }
    wait_for(postgres, "").await;
}

#[tokio::test]
async fn the_lists_have_the_last_email_and_what_to_settle() {
    let post = Arc::<Post>::default();
    let server = with(&post).await;
    let mut it = Receiving::new(&server).await;
    let (first, second) = (it.it.issue().await.id, it.it.issue().await.id);
    let mut ana = Browser::with(&server, &server.company.ana);
    let mut chefe = Browser::with(&server, &server.company.chefe);
    let step = |list: &Value, id: Uuid| {
        let items = list["items"].as_array().unwrap();
        let item = items.iter().find(|it| it["id"] == json!(id)).unwrap();
        item["email"]["step"].clone()
    };
    let documents = Request::ListDocuments;
    let list = ana.gets(documents, Uuid::nil()).await;
    assert_eq!(step(&list, first), "to_send");
    let get = Request::GetDocumentEmails;
    let seen = ana.ask_about(get, first, Value::Null).await.did(get);
    post.goes.notify_one();
    let send = Request::SendDocument;
    let sent = ana.ask_about(send, first, agreed(&seen)).await.did(send);
    let email: Uuid = sent["sent"][0]["id"].as_str().unwrap().parse().unwrap();
    let list = ana.gets(documents, Uuid::nil()).await;
    assert_eq!(step(&list, first), "accepted");
    assert_eq!(step(&list, second), "to_send");
    // The receipts have their own, and nobody tried with this one.
    let body = it.body(&[(first, "10.00")], "10.00");
    receiving::issue(&mut ana, first, body)
        .await
        .did(Request::IssueReceipt);
    let list = ana.gets(Request::ListReceipts, Uuid::nil()).await;
    assert_eq!(step(&list, first), "to_send");

    let emails = Request::ListEmails;
    let list = ana.gets(emails, Uuid::nil()).await;
    assert_eq!(list["items"], json!([]));
    let mark = Request::MarkEmailMistake;
    let marked = chefe.save_as(mark, email, Some(0), &Value::Null).await;
    marked.did(mark);
    let list = ana.gets(emails, Uuid::nil()).await;
    assert_eq!(list["items"][0]["document_id"], json!(first));
    assert_eq!(list["items"][0]["needs"], "mistake");
    let settle = Request::SettleEmail;
    let has_it = json!({"what": "customer_has_it"});
    let refused = ana.ask_about(settle, email, has_it.clone()).await;
    let problem = refused.refuses(settle, Code::InvalidFields);
    assert_eq!(json!(problem.errors[0].code), "nothing_to_settle");
    let handled = json!({"what": "mistake_handled"});
    let refused = ana.ask_about(settle, email, handled.clone()).await;
    refused.refuses(settle, Code::NotAllowed);
    let done = chefe.ask_about(settle, email, handled).await;
    assert_eq!(done.status, 204);
    // Nothing else went, so the customer still doesn't have it.
    let list = ana.gets(emails, Uuid::nil()).await;
    assert_eq!(list["items"][0]["needs"], "customer");
    let done = ana.ask_about(settle, email, has_it).await;
    assert_eq!(done.status, 204);
    let list = ana.gets(emails, Uuid::nil()).await;
    assert_eq!(list["items"], json!([]));
    let customer = server.company.customer;
    let ask = ana.asking(emails, Uuid::nil(), &Value::Null);
    let list = server
        .send(&ask.query(&format!("customer_id={customer}")))
        .await;
    let list = list.did(emails);
    assert_eq!(list["items"][0]["settled"][0]["what"], "mistake_handled");
    assert_eq!(list["items"][0]["settled"][0]["user_code"], "chefe");
}

/// From the page of a document until its address is gone.
#[tokio::test]
async fn a_document_goes_by_email() {
    let post = Arc::<Post>::default();
    let server = with(&post).await;
    let document = Issuing::new(&server).await.issue().await;
    let id = document.id;
    let mut ana = Browser::with(&server, &server.company.ana);
    let mut chefe = Browser::with(&server, &server.company.chefe);
    let get = Request::GetDocumentEmails;
    let seen = ana.ask_about(get, id, Value::Null).await.did(get);
    assert_eq!(seen["next"]["to"], "respostas@empresa.example");
    assert_eq!(seen["next"]["is_test"], true);
    let send = Request::SendDocument;
    let mut body = agreed(&seen);
    body["address_confirmed"] = json!(false);
    let problem = ana.ask_about(send, id, body.clone()).await;
    let problem = problem.refuses(send, Code::InvalidFields);
    assert_eq!(pointers(&problem), ["/address_confirmed"]);
    assert_eq!(json!(problem.errors[0].code), "address_not_confirmed");
    body["address_confirmed"] = json!(true);
    body["fingerprint"] = json!("x");
    let old = ana.ask_about(send, id, body.clone()).await;
    old.refuses(send, Code::EmailChanged);
    body["fingerprint"] = seen["fingerprint"].clone();
    post.goes.notify_one();
    let sent = ana.ask_about(send, id, body.clone()).await.did(send);
    assert_eq!(sent["sent"][0]["outcome"], "accepted");
    assert_eq!(sent["sent"][0]["id"], body["id"]);
    assert_eq!(ana.ask_about(send, id, body.clone()).await.did(send), sent);
    assert_eq!(post.got(), 1);
    // Whoever cancels hears that the original is out.
    let cancel = Request::CancelDocument;
    let request = json!({"reason": "Engano", "original_printed": false, "original_recovered": false,
        "confirmed": []});
    let problem = chefe.ask_about(cancel, id, request).await;
    let problem = problem.refuses(cancel, Code::InvalidFields);
    assert_eq!(json!(problem.errors[0].code), "original_was_printed");

    let email: Uuid = serde_json::from_value(body["id"].clone()).unwrap();
    let erase = Request::EraseSentAddress;
    let later = json!({"before_the_day": false});
    let problem = chefe.ask_about(erase, email, later.clone()).await;
    let problem = problem.refuses(erase, Code::InvalidFields);
    assert_eq!(json!(problem.errors[0].code), "not_a_mistake");
    let mark = Request::MarkEmailMistake;
    let nothing = Value::Null;
    let refused = ana.save_as(mark, email, Some(0), &nothing).await;
    refused.refuses(mark, Code::NotAllowed);
    let marked = chefe.save_as(mark, email, Some(0), &nothing).await;
    let marked = marked.did(mark);
    assert_eq!(marked["mistake"]["user_code"], "chefe");
    let take_back = Request::TakeBackEmailMistake;
    let refused = ana.save_as(take_back, email, Some(1), &nothing).await;
    refused.refuses(take_back, Code::NotAllowed);
    let right = chefe.save_as(take_back, email, Some(1), &nothing).await;
    let right = right.did(take_back);
    assert_eq!(right["mistake"], Value::Null);
    let said = right["marks"].as_array().unwrap().iter();
    let said: Vec<_> = said.map(|it| &it["is_mistake"]).collect();
    assert_eq!(said, [&json!(true), &json!(false)]);
    let late = chefe.save_as(mark, email, Some(0), &nothing).await;
    late.refuses(mark, Code::ChangedMeanwhile);
    let marked = chefe.save_as(mark, email, Some(2), &nothing).await;
    let marked = marked.did(mark);
    let problem = chefe.ask_about(erase, email, later).await;
    let problem = problem.refuses(erase, Code::InvalidFields);
    assert_eq!(pointers(&problem), ["/before_the_day"]);
    assert_eq!(json!(problem.errors[0].value), marked["erase_from"]);
    let now = json!({"before_the_day": true});
    let erased = chefe.ask_about(erase, email, now).await.did(erase);
    assert_eq!(erased["to"], Value::Null);
    assert_eq!(erased["erased"]["user_code"], "chefe");
    let problem = chefe.save_as(take_back, email, Some(3), &nothing).await;
    let problem = problem.refuses(take_back, Code::InvalidFields);
    assert_eq!(json!(problem.errors[0].code), "address_erased");
}

#[tokio::test]
async fn a_receipt_goes_by_email() {
    let post = Arc::<Post>::default();
    let server = with(&post).await;
    let mut it = Receiving::new(&server).await;
    let invoice = it.it.issue().await;
    let mut ana = Browser::with(&server, &server.company.ana);
    // With the same identifier as its invoice, so one of them in the place of the other shows.
    let body = it.body(&[(invoice.id, "10.00")], "10.00");
    let issued = receiving::issue(&mut ana, invoice.id, body).await;
    issued.did(Request::IssueReceipt);
    let (get, send) = (Request::GetReceiptEmails, Request::SendReceipt);
    let seen = ana.ask_about(get, invoice.id, Value::Null).await.did(get);
    let subject = seen["next"]["subject"].as_str().unwrap();
    assert!(subject.starts_with("[Teste] Recibo RG R/1, "), "{subject}");
    post.goes.notify_one();
    let sent = ana
        .ask_about(send, invoice.id, agreed(&seen))
        .await
        .did(send);
    assert_eq!(sent["sent"][0]["outcome"], "accepted");
    let get = Request::GetDocumentEmails;
    let seen = ana.ask_about(get, invoice.id, Value::Null).await.did(get);
    assert_eq!(seen["sent"], json!([]));
}

/// The document is issued, and the PDF is there to download.
#[tokio::test]
async fn without_a_mail_server_nothing_goes() {
    let server = Connected::usual().await;
    ready(&server).await;
    let document = Issuing::new(&server).await.issue().await;
    let mut ana = Browser::with(&server, &server.company.ana);
    let get = Request::GetDocumentEmails;
    let seen = ana.ask_about(get, document.id, Value::Null).await.did(get);
    assert_eq!(seen["next"], Value::Null);
    assert_eq!(seen["problems"][0]["code"], "no_mail_server");
    let send = Request::SendDocument;
    let refused = ana.ask_about(send, document.id, agreed(&seen)).await;
    let problem = refused.refuses(send, Code::InvalidFields);
    assert_eq!(json!(problem.errors), seen["problems"]);
    let print = Request::PrintDocument;
    let printed = ana
        .ask_about(print, document.id, Value::Null)
        .await
        .did(print);
    assert_eq!(printed["is_original"], true);
}
