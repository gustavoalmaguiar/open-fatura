// SPDX-License-Identifier: AGPL-3.0-or-later
//! Documents and receipts by email. Nothing leaves the computer: whoever takes the messages is here. What each case does
//! is in `servidor/tests/sending.rs`.

use super::receiving::{self, Receiving};
use super::*;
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
    let post: Arc<dyn Mailer> = Arc::<Post>::clone(post);
    let place = Place::shared().await;
    let (producer, limits) = (common::producer(), Limits::default());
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
    let refused = ana.ask_about(mark, email, Value::Null).await;
    refused.refuses(mark, Code::NotAllowed);
    let marked = chefe.ask_about(mark, email, Value::Null).await.did(mark);
    assert_eq!(marked["mistake"]["user_code"], "chefe");
    let problem = chefe.ask_about(erase, email, later).await;
    let problem = problem.refuses(erase, Code::InvalidFields);
    assert_eq!(pointers(&problem), ["/before_the_day"]);
    assert_eq!(
        json!(problem.errors[0].value),
        marked["mistake"]["erase_from"]
    );
    let now = json!({"before_the_day": true});
    let erased = chefe.ask_about(erase, email, now).await.did(erase);
    assert_eq!(erased["to"], Value::Null);
    assert_eq!(erased["mistake"]["erased"]["user_code"], "chefe");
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
