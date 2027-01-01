// SPDX-License-Identifier: AGPL-3.0-or-later
//! Documents and receipts by email. Nothing here leaves the computer: whoever takes the messages is in this file.
#![allow(clippy::unwrap_used)]

mod common;

use common::{ADMIN, APP, IssueAsSeen, OWNER, Setup, setup};
use open_fatura_servidor::{
    Access, CancelReceiptRequest, CancelRequest, Document, EmailAnswer, EmailContent, EmailNeeds,
    EmailOutcome, EmailProblem, EmailStep, Emails, Handed, IssueError, Issuer, ListedEmail, Mailer,
    Message, PrintRequest, PrintingProgram, Receipt, ReceiptContent, ReceiptContentLine,
    ReceiptContentPayment, ReceiptRequest, ReceiptWarning, Refusal, RefusedBecause, RestoredCopy,
    SendRequest, SentEmail, Session, SessionLimits, Settles, ToSend, WhichEmails,
    use_restored_copy,
};
use open_fatura_servidor_protocol::printing::Sheet;
use sqlx::Executor;
use std::collections::VecDeque;
use std::fs::{self, File};
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::Notify;
use tokio::task::JoinHandle;
use uuid::Uuid;

const COMPANY: &str = "respostas@empresa.example";
const CUSTOMER: &str = "faturas@cliente.example";
const PROGRAM: &str = "envios@programa.example";

/// Not a test. A script of [`sender`] runs it, to have the printing program in another process.
#[test]
#[ignore = "only runs inside other tests"]
fn printing_program() {
    let Ok(sheet) = serde_json::from_reader::<_, Sheet>(std::io::stdin()) else {
        return;
    };
    let pdf = open_fatura_testes::print(&sheet).unwrap();
    // The test itself writes to the other output.
    File::create("/dev/fd/3").unwrap().write_all(&pdf).unwrap();
}

/// What the mail server does with the next message.
#[derive(Debug, Clone)]
enum How {
    Accepts,
    Refuses(RefusedBecause),
    /// The answer gets lost.
    Loses,
    /// It never answers. The program has to give up.
    Hangs,
    /// It accepts, but only when the test says.
    Waits(Arc<Notify>),
}

/// A message that got here, as the customer would see it.
#[derive(Debug, Clone)]
struct Got {
    id: Uuid,
    to: String,
    from: String,
    reply_to: String,
    subject: String,
    text: String,
    file_name: String,
    /// What the PDF says.
    page: String,
}

#[derive(Debug, Default)]
struct Post {
    next: Mutex<VecDeque<How>>,
    got: Mutex<Vec<Got>>,
}

impl Mailer for Post {
    fn address(&self) -> &'static str {
        PROGRAM
    }

    fn send<'a>(
        &'a self,
        message: Message<'a>,
    ) -> Pin<Box<dyn Future<Output = Handed> + Send + 'a>> {
        let page = pdf_extract::extract_text_from_mem(message.pdf).unwrap();
        self.got.lock().unwrap().push(Got {
            id: message.id,
            to: message.to.into(),
            from: message.from.into(),
            reply_to: message.reply_to.into(),
            subject: message.subject.into(),
            text: message.text.into(),
            file_name: message.file_name.into(),
            page: page.split_whitespace().collect::<Vec<_>>().join(" "),
        });
        let how = self.next.lock().unwrap().pop_front();
        Box::pin(async move {
            match how.unwrap_or(How::Accepts) {
                How::Accepts => Handed::Accepted,
                How::Refuses(because) => Handed::Refused(Refusal {
                    because,
                    detail: "O servidor de email respondeu 550.".into(),
                }),
                How::Loses => Handed::Unknown,
                How::Hangs => {
                    // Nobody waits for it in a test.
                    tokio::time::pause();
                    tokio::time::advance(Duration::from_secs(41)).await;
                    tokio::time::resume();
                    std::future::pending().await
                }
                How::Waits(goes) => {
                    goes.notified().await;
                    Handed::Accepted
                }
            }
        })
    }
}

/// The two steps, one right after the other, as the program does them.
trait SendNow {
    async fn send_document(
        &self,
        program: &PrintingProgram,
        mailer: Option<&dyn Mailer>,
        request: SendRequest<'_>,
    ) -> Result<Emails, IssueError>;
    async fn send_receipt(
        &self,
        program: &PrintingProgram,
        mailer: Option<&dyn Mailer>,
        request: SendRequest<'_>,
    ) -> Result<Emails, IssueError>;
}

async fn finish(issuer: &Issuer, ready: ToSend<'_>) -> Emails {
    match ready {
        ToSend::Done(emails) => *emails,
        ToSend::Ready(ready) => issuer.hand_over(*ready).await,
    }
}

impl SendNow for Issuer {
    async fn send_document(
        &self,
        program: &PrintingProgram,
        mailer: Option<&dyn Mailer>,
        request: SendRequest<'_>,
    ) -> Result<Emails, IssueError> {
        let ready = self.prepare_document(program, mailer, request).await?;
        Ok(finish(self, ready).await)
    }

    async fn send_receipt(
        &self,
        program: &PrintingProgram,
        mailer: Option<&dyn Mailer>,
        request: SendRequest<'_>,
    ) -> Result<Emails, IssueError> {
        let ready = self.prepare_receipt(program, mailer, request).await?;
        Ok(finish(self, ready).await)
    }
}

/// It only draws after someone takes away the file that it creates.
fn slow_program(folder: &Path) -> (PrintingProgram, PathBuf) {
    let drawing = folder.join("drawing");
    let slow = folder.join("slow");
    let run = format!(
        "#!/bin/sh\ntouch '{0}'\nwhile [ -e '{0}' ]; do sleep 0.01; done\nexec '{1}'\n",
        drawing.display(),
        folder.join("print").display()
    );
    fs::write(&slow, run).unwrap();
    fs::set_permissions(&slow, fs::Permissions::from_mode(0o700)).unwrap();
    (PrintingProgram::new(slow), drawing)
}

struct Sender {
    it: Setup,
    program: Arc<PrintingProgram>,
    post: Arc<Post>,
}

/// A company with an email, and a customer who accepted to receive documents.
async fn sender() -> Sender {
    let it = setup().await;
    let this = std::env::current_exe().unwrap();
    let run = format!(
        "#!/bin/sh\nexec 3>&1 '{}' --ignored --exact printing_program >/dev/null 2>&1\n",
        this.display()
    );
    let path = it.server.folder().join("print");
    fs::write(&path, run).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
    let mut it = Sender {
        program: Arc::new(PrintingProgram::new(path)),
        post: Arc::default(),
        it,
    };
    it.company_email(Some(COMPANY)).await;
    it.customer_email(None, CUSTOMER, EmailAnswer::Word).await;
    it
}

impl Sender {
    async fn company_email(&mut self, email: Option<&str>) {
        let company = self.it.company.clone();
        let revision = "select revision from companies where id = current_company()";
        let revision: i64 = company.get(&mut self.it.app, revision).await;
        let email = email.map_or("null".into(), |it| format!("'{it}'"));
        let change = format!("select change_company_email({revision}, {email})");
        let changed = company.run_as(&company.chefe, &mut self.it.app, &change);
        changed.await.unwrap();
    }

    async fn customer_email(&self, revision: Option<i64>, email: &str, answer: EmailAnswer) {
        let company = &self.it.company;
        let content = EmailContent {
            email: Some(email.into()),
            answer: Some(answer),
        };
        let issuer = &self.it.issuer;
        let saved = issuer.save_customer_email(
            company.id,
            &company.ana,
            company.customer,
            revision,
            &content,
        );
        saved.await.unwrap();
    }

    fn next(&self, how: How) {
        self.post.next.lock().unwrap().push_back(how);
    }

    fn got(&self) -> Vec<Got> {
        self.post.got.lock().unwrap().clone()
    }

    fn of(&self, document: Uuid) -> PrintRequest<'_> {
        PrintRequest {
            company: self.it.company.id,
            session: &self.it.company.ana,
            document,
        }
    }

    async fn emails(&self, document: Uuid) -> Emails {
        let emails = self
            .it
            .issuer
            .document_emails(Some(&*self.post), self.of(document));
        emails.await.unwrap()
    }

    async fn receipt_emails(&self, receipt: Uuid) -> Emails {
        let emails = self
            .it
            .issuer
            .receipt_emails(Some(&*self.post), self.of(receipt));
        emails.await.unwrap()
    }

    fn request<'a>(&'a self, document: Uuid, seen: &'a str) -> SendRequest<'a> {
        SendRequest {
            company: self.it.company.id,
            session: &self.it.company.ana,
            document,
            id: Uuid::new_v4(),
            seen,
            address_confirmed: true,
        }
    }

    async fn try_send(&self, request: SendRequest<'_>) -> Result<Emails, IssueError> {
        let issuer = &self.it.issuer;
        issuer
            .send_document(&self.program, Some(&*self.post), request)
            .await
    }

    /// What someone who read it just now gets. Gives what happened to it.
    async fn send(&self, document: Uuid) -> SentEmail {
        let seen = self.emails(document).await.fingerprint;
        let request = self.request(document, &seen);
        let id = request.id;
        let emails = self.try_send(request).await.unwrap();
        let sent = emails.sent.into_iter().find(|it| it.id == id);
        sent.unwrap()
    }

    /// In the background. It got to the mail server when this ends.
    async fn start(&self, document: Uuid, id: Uuid) -> JoinHandle<Result<Emails, IssueError>> {
        let seen = self.emails(document).await.fingerprint;
        let (issuer, company) = (Arc::clone(&self.it.issuer), self.it.company.clone());
        let (program, post) = (Arc::clone(&self.program), Arc::clone(&self.post));
        let sending = tokio::spawn(async move {
            let request = SendRequest {
                company: company.id,
                session: &company.ana,
                document,
                id,
                seen: &seen,
                address_confirmed: true,
            };
            issuer.send_document(&program, Some(&*post), request).await
        });
        while self.got().iter().all(|it| it.id != id) {
            assert!(!sending.is_finished(), "it ended before");
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        sending
    }

    /// Whether the next PDF is the original.
    async fn prints_the_original(&self, document: Uuid) -> bool {
        let printed = self.it.issuer.print(&self.program, self.of(document));
        printed.await.unwrap().is_original
    }

    async fn sends_receipt(&self, receipt: Uuid) {
        let seen = self.receipt_emails(receipt).await.fingerprint;
        let request = self.request(receipt, &seen);
        let sent = self
            .it
            .issuer
            .send_receipt(&self.program, Some(&*self.post), request);
        sent.await.unwrap();
    }

    async fn receive(&mut self, receipt: Uuid, invoice: &Document, amount: &str) -> Receipt {
        let company = self.it.company.clone();
        let find = "select coalesce((select id from series where kind = 'RG'), '00000000-0000-0000-0000-000000000000')";
        let mut series: Uuid = company.get(&mut self.it.app, find).await;
        if series.is_nil() {
            series = company.add_series(&mut self.it.app, "RG", "R").await;
        }
        let content = ReceiptContent {
            series_id: series,
            date: Some(invoice.date.clone()),
            lines: vec![ReceiptContentLine {
                document_id: invoice.id,
                received: amount.into(),
            }],
            payments: vec![ReceiptContentPayment {
                mechanism: "TB".into(),
                amount: Some(amount.into()),
                date: invoice.date.clone(),
            }],
            withholdings: Vec::new(),
            waives_withholding: false,
        };
        let request = ReceiptRequest {
            company: company.id,
            session: &company.ana,
            receipt,
            content: &content,
            seen: None,
            confirmed: &[ReceiptWarning::RepeatedReceipt, ReceiptWarning::ClockBehind],
        };
        let issued = self.it.issuer.issue_as_seen(request).await;
        issued.unwrap().receipt
    }

    async fn count(&mut self, rows: &str) -> i64 {
        let company = self.it.company.clone();
        let count = format!("select count(*) from {rows}");
        company.get(&mut self.it.app, &count).await
    }

    /// As if some time had passed since it was sent.
    async fn later(&self, id: Uuid, time: &str) {
        let sql = format!("update sent_emails set at = at - interval '{time}' where id = '{id}'");
        self.it.tamper(&sql).await;
    }
}

/// Only what the customer needs, and where to answer. The PDF is the original, and its name is the one of the document.
#[tokio::test]
async fn a_document_goes_with_its_pdf() {
    let mut it = sender().await;
    let document = it.it.issue().await;
    let emails = it.emails(document.id).await;
    let next = emails.next.unwrap();
    assert!(emails.problems.is_empty() && emails.sent.is_empty() && !emails.may_have_been_sent);
    assert!(next.is_test && next.is_original && next.is_new_address);
    // Looking at it takes nothing out.
    assert_eq!(it.count("sent_emails").await, 0);

    let sent = it.send(document.id).await;
    assert_eq!(sent.outcome, EmailOutcome::Accepted);
    assert!(sent.is_original && sent.refused.is_none() && sent.mistake.is_none());
    assert_eq!((sent.user_code.as_str(), sent.revision), ("ana", 1));
    let [got] = &it.got()[..] else {
        panic!("one message")
    };
    assert_eq!(got.id, sent.id);
    // What the person saw is what went.
    assert_eq!(
        (&got.to, &got.from, &got.reply_to, &got.subject, &got.text),
        (
            &next.to,
            &next.from_name,
            &next.reply_to,
            &next.subject,
            &next.text
        )
    );
    assert_eq!(sent.to.as_deref(), Some(next.to.as_str()));
    assert_eq!(
        (next.from.as_str(), got.reply_to.as_str()),
        (PROGRAM, COMPANY)
    );
    assert_eq!(got.subject, "[Teste] Fatura FT A/1, de Empresa de Exemplo");
    assert_eq!(got.file_name, "FT-A-1.pdf");
    assert_eq!(
        got.text,
        "Bom dia,\n\n\
         Isto é um teste. Não pague nada. O documento em anexo é de formação e não tem valor, e o cliente não recebeu nada.\n\n\
         Em anexo, a fatura FT A/1, de Empresa de Exemplo, NIF 599999993. Total: 129,17 €, por pagar.\n\n\
         Se tiver alguma dúvida, responda a esta mensagem.\n\n\
         Se não era para si, avise-nos, respondendo, e apague-a.\n"
    );
    assert!(got.page.contains("FT A/1") && !got.page.contains("2.ª via"));
}

/// Despacho n.º 8632/2014, 1.5, and AGENTS.md. Not even the database takes the address of the customer.
#[tokio::test]
async fn a_document_for_training_never_goes_to_the_customer() {
    let mut it = sender().await;
    let document = it.it.issue().await;
    let sent = it.send(document.id).await;
    assert_eq!(sent.to.as_deref(), Some(COMPANY));
    let receipt = it.receive(Uuid::now_v7(), &document, "10.00").await;
    let seen = it.receipt_emails(receipt.id).await.fingerprint;
    let request = it.request(receipt.id, &seen);
    let issuer = &it.it.issuer;
    let sent = issuer.send_receipt(&it.program, Some(&*it.post), request);
    sent.await.unwrap();
    assert_eq!(it.got().len(), 2);
    assert!(it.got().iter().all(|got| got.to == COMPANY));

    let company = it.it.company.clone();
    let insert = |column: &str, id: Uuid, email: &str| {
        format!(
            "insert into sent_emails (company_id, id, {column}, customer_id, revision, email)
                 values ('{}', gen_random_uuid(), '{id}', '{}', 1, '{email}')",
            company.id, company.customer
        )
    };
    for (column, id) in [("document_id", document.id), ("receipt_id", receipt.id)] {
        let wrong = insert(column, id, CUSTOMER);
        let refused = company.run(&mut it.it.app, &wrong).await.unwrap_err();
        assert!(common::message(refused).contains("can't go to this address"));
        let right = insert(column, id, COMPANY);
        company.run(&mut it.it.app, &right).await.unwrap();
    }
}

/// Despacho n.º 8632/2014, 2.2.15. By email or on paper, there is only one.
#[tokio::test]
async fn there_is_only_one_original() {
    let mut it = sender().await;
    // Taken by email.
    let document = it.it.issue().await;
    assert!(it.send(document.id).await.is_original);
    assert!(!it.prints_the_original(document.id).await);
    assert!(!it.send(document.id).await.is_original);
    let got = it.got();
    assert!(!got[0].page.contains("2.ª via") && !got[0].text.contains("2.ª via"));
    assert!(got[1].page.contains("2.ª via") && got[1].text.contains("É uma 2.ª via."));
    // Taken on paper.
    let document = it.it.issue().await;
    assert!(it.prints_the_original(document.id).await);
    assert!(!it.emails(document.id).await.next.unwrap().is_original);
    assert!(!it.send(document.id).await.is_original);
    // Nobody knows if it got there, so it may be out.
    let document = it.it.issue().await;
    it.next(How::Loses);
    let sent = it.send(document.id).await;
    assert_eq!(
        (sent.outcome, sent.is_original),
        (EmailOutcome::Unknown, true)
    );
    assert!(!it.prints_the_original(document.id).await);
}

/// The database keeps it by itself, whatever the program and its own functions say.
#[tokio::test]
async fn the_database_has_only_one_original() {
    let mut it = sender().await;
    let company = it.it.company.clone();
    let invoice = it.it.issue().await;
    it.send(invoice.id).await;
    it.send(invoice.id).await;
    let receipt = it.receive(Uuid::now_v7(), &invoice, "10.00").await;
    for _ in 0..2 {
        let seen = it.receipt_emails(receipt.id).await.fingerprint;
        let request = it.request(receipt.id, &seen);
        let issuer = &it.it.issuer;
        let sent = issuer.send_receipt(&it.program, Some(&*it.post), request);
        sent.await.unwrap();
    }
    let mut admin = it.it.server.connect(ADMIN).await;
    let alone = "set session_replication_role = replica";
    admin.execute(alone).await.unwrap();
    for (of, index) in [
        ("document_id", "sent_emails_originals"),
        ("receipt_id", "sent_emails_receipt_originals"),
    ] {
        let both = format!("update sent_emails set is_original = true where {of} is not null");
        let refused = company.run(&mut admin, &both).await.unwrap_err();
        assert!(common::message(refused).contains(&format!("\"{index}\"")));
    }
}

/// The program looks first, and says why. This is for a mistake in the program.
#[tokio::test]
async fn the_database_only_takes_what_counts_now() {
    let mut it = sender().await;
    let company = it.it.company.clone();
    let document = it.it.issue().await;
    let cancelled = it.it.issue().await;
    let invoice = it.it.issue().await;
    let receipt = it.receive(Uuid::now_v7(), &invoice, "10.00").await;
    company
        .cancel(&it.it.issuer, cancelled.id, "Engano")
        .await
        .unwrap();
    let request = CancelReceiptRequest {
        company: company.id,
        session: &company.chefe,
        receipt: receipt.id,
        reason: "Engano",
        original_printed: false,
        original_recovered: false,
        confirmed: &[],
    };
    it.it.issuer.cancel_receipt(request).await.unwrap();
    // Another customer, who accepted it too.
    let other = Uuid::now_v7();
    let add = format!(
        "insert into customers (company_id, id, code, nif, name, address, city, postal_code, country)
             values ('{0}', '{other}', 'C2', '999999990', 'Outro', 'Rua', 'Porto', '4000-001', 'PT');
         insert into customer_emails (company_id, customer_id, revision, email, answer)
             values ('{0}', '{other}', 1, '{CUSTOMER}', 'word');
         insert into customer_emails (company_id, customer_id, revision, email, answer)
             values ('{0}', '{other}', 2, '{CUSTOMER}', 'writing')",
        company.id
    );
    company.run(&mut it.it.app, &add).await.unwrap();
    it.customer_email(Some(1), CUSTOMER, EmailAnswer::Writing)
        .await;
    let insert = |column: &str, id: Uuid, customer: Uuid, revision: i64| {
        format!(
            "insert into sent_emails (company_id, id, {column}, customer_id, revision, email)
                 values ('{}', gen_random_uuid(), '{id}', '{customer}', {revision}, '{COMPANY}')",
            company.id
        )
    };
    let customer = company.customer;
    for (sql, why) in [
        (
            insert("document_id", cancelled.id, customer, 2),
            "it was cancelled",
        ),
        (
            insert("receipt_id", receipt.id, customer, 2),
            "it was cancelled",
        ),
        (
            insert("document_id", document.id, customer, 1),
            "didn't accept it",
        ),
        (
            insert("document_id", document.id, other, 2),
            "didn't accept it",
        ),
    ] {
        let refused = company.run(&mut it.it.app, &sql).await.unwrap_err();
        let refused = common::message(refused);
        assert!(refused.contains(why), "{sql}: {refused}");
    }
    let restored = "insert into restorations (company_id, number, done_by, series)
        values (current_company(), 1, 'chefe', '[]')";
    it.it.as_owner(restored).await;
    let right = insert("document_id", document.id, customer, 2);
    let refused = company.run(&mut it.it.app, &right).await.unwrap_err();
    assert!(common::message(refused).contains("didn't accept it"));
    it.customer_email(Some(2), CUSTOMER, EmailAnswer::Writing)
        .await;
    let right = insert("document_id", document.id, customer, 3);
    let refused = company.run(&mut it.it.app, &right).await.unwrap_err();
    assert!(common::message(refused).contains("can't go to this address"));
    it.company_email(Some(COMPANY)).await;
    company.run(&mut it.it.app, &right).await.unwrap();
}

/// Then nobody has it, and the next one is still the original.
#[tokio::test]
async fn what_the_mail_server_refuses_never_left() {
    let mut it = sender().await;
    let document = it.it.issue().await;
    for because in [
        RefusedBecause::Address,
        RefusedBecause::Later,
        RefusedBecause::Message,
        RefusedBecause::Installation,
    ] {
        it.next(How::Refuses(because));
        let sent = it.send(document.id).await;
        assert_eq!(
            (sent.outcome, sent.is_original),
            (EmailOutcome::Refused, true)
        );
        let refused = sent.refused.unwrap();
        assert_eq!(refused.because, because);
        assert_eq!(refused.detail, "O servidor de email respondeu 550.");
        // Nothing ever got to this address.
        assert!(it.emails(document.id).await.next.unwrap().is_new_address);
    }
    assert!(it.send(document.id).await.is_original);
    assert!(!it.got()[4].page.contains("2.ª via"));
    assert!(!it.emails(document.id).await.next.unwrap().is_new_address);

    let document = it.it.issue().await;
    it.next(How::Refuses(RefusedBecause::Later));
    it.send(document.id).await;
    assert!(it.prints_the_original(document.id).await);
}

/// The browser asks again when it loses an answer. Whatever changed since then, it hears what happened to that one.
#[tokio::test]
async fn the_same_request_never_sends_twice() {
    let mut it = sender().await;
    let document = it.it.issue().await;
    let other = it.it.issue().await;
    let seen = it.emails(document.id).await.fingerprint;
    let request = it.request(document.id, &seen);
    let first = it.try_send(request).await.unwrap();
    assert_eq!(it.try_send(request).await.unwrap(), first);
    // Not even if the customer doesn't want it any more, or if it was cancelled.
    it.customer_email(Some(1), CUSTOMER, EmailAnswer::Refused)
        .await;
    let company = it.it.company.clone();
    let cancel = CancelRequest {
        original_printed: true,
        original_recovered: true,
        ..company.cancel_request(document.id, "Engano")
    };
    it.it.issuer.cancel(cancel).await.unwrap();
    assert_eq!(it.try_send(request).await.unwrap().sent, first.sent);
    assert_eq!(it.got().len(), 1);
    // The identifier of one says nothing about another.
    let seen = it.emails(other.id).await.fingerprint;
    let stranger = SendRequest {
        document: other.id,
        seen: &seen,
        ..request
    };
    let error = it.try_send(stranger).await.unwrap_err();
    assert!(matches!(error, IssueError::NotFound), "{error:?}");
}

/// Two people, or two windows. Whoever comes second saw a document that nobody had sent.
#[tokio::test]
async fn only_one_goes_at_a_time() {
    let mut it = sender().await;
    let document = it.it.issue().await;
    let seen = it.emails(document.id).await.fingerprint;
    let (one, two) = (
        it.request(document.id, &seen),
        it.request(document.id, &seen),
    );
    let (one, two) = tokio::join!(it.try_send(one), it.try_send(two));
    assert_ne!(one.is_ok(), two.is_ok(), "{one:?} {two:?}");
    let error = one.err().or(two.err()).unwrap();
    assert!(matches!(error, IssueError::EmailChanged), "{error:?}");
    assert_eq!(it.got().len(), 1);

    // The same request, from a browser that didn't wait for the answer.
    let document = it.it.issue().await;
    let seen = it.emails(document.id).await.fingerprint;
    let request = it.request(document.id, &seen);
    let (one, two) = tokio::join!(it.try_send(request), it.try_send(request));
    assert_eq!(one.unwrap().sent.len(), 1);
    assert_eq!(two.unwrap().sent.len(), 1);
    assert_eq!(it.got().len(), 2);

    // While the mail server doesn't answer, whoever looks sees it, and can't send another.
    let document = it.it.issue().await;
    let goes = Arc::new(Notify::new());
    it.next(How::Waits(Arc::clone(&goes)));
    let id = Uuid::new_v4();
    let sending = it.start(document.id, id).await;
    let emails = it.emails(document.id).await;
    assert_eq!(emails.sent[0].outcome, EmailOutcome::Sending);
    assert_eq!(emails.problems, [EmailProblem::StillSending]);
    let error = it
        .try_send(it.request(document.id, &emails.fingerprint))
        .await
        .unwrap_err();
    assert!(
        matches!(&error, IssueError::CannotEmail(why) if why[..] == [EmailProblem::StillSending])
    );
    // The database keeps it too, whoever asks.
    let company = it.it.company.clone();
    let another = format!(
        "insert into sent_emails (company_id, id, document_id, customer_id, revision, email)
             values ('{}', gen_random_uuid(), '{}', '{}', 1, '{COMPANY}')",
        company.id, document.id, company.customer
    );
    let refused = company.run(&mut it.it.app, &another).await.unwrap_err();
    assert!(common::message(refused).contains("someone is sending it"));
    goes.notify_one();
    let emails = sending.await.unwrap().unwrap();
    assert_eq!(emails.sent[0].outcome, EmailOutcome::Accepted);
    assert_eq!(it.got().len(), 3);
}

/// Until it's known, nobody can say who has the original.
#[tokio::test]
async fn nobody_cancels_while_it_goes() {
    let mut it = sender().await;
    let company = it.it.company.clone();
    let document = it.it.issue().await;
    let goes = Arc::new(Notify::new());
    it.next(How::Waits(Arc::clone(&goes)));
    let id = Uuid::new_v4();
    let sending = it.start(document.id, id).await;
    // Whatever they say about the original.
    for said in [false, true] {
        let request = CancelRequest {
            original_printed: said,
            original_recovered: said,
            ..company.cancel_request(document.id, "Engano")
        };
        let error = it.it.issuer.cancel(request).await.unwrap_err();
        assert!(matches!(error, IssueError::BeingSent), "{error:?}");
    }
    goes.notify_one();
    sending.await.unwrap().unwrap();
    // Now it's out, and whoever cancels hears about it.
    let request = company.cancel_request(document.id, "Engano");
    let error = it.it.issuer.cancel(request).await.unwrap_err();
    assert!(matches!(error, IssueError::OriginalWasPrinted), "{error:?}");
    let request = CancelRequest {
        original_printed: true,
        original_recovered: true,
        ..request
    };
    it.it.issuer.cancel(request).await.unwrap();
    let emails = it.emails(document.id).await;
    assert_eq!(
        (emails.next, emails.problems),
        (None, vec![EmailProblem::Cancelled])
    );

    // Someone cancelled it after the person saw it.
    let document = it.it.issue().await;
    let seen = it.emails(document.id).await.fingerprint;
    company
        .cancel(&it.it.issuer, document.id, "Engano")
        .await
        .unwrap();
    let error = it
        .try_send(it.request(document.id, &seen))
        .await
        .unwrap_err();
    assert!(matches!(error, IssueError::EmailChanged), "{error:?}");
    assert_eq!(it.got().len(), 1);
}

/// The database refuses it too, whoever asks and whatever they say.
#[tokio::test]
async fn the_database_cancels_nothing_that_is_going() {
    let mut it = sender().await;
    let company = it.it.company.clone();
    let invoice = it.it.issue().await;
    let receipt = it.receive(Uuid::now_v7(), &invoice, "10.00").await;
    let other = it.it.issue().await;
    for (column, id) in [("document_id", other.id), ("receipt_id", receipt.id)] {
        let insert = format!(
            "insert into sent_emails (company_id, id, {column}, customer_id, revision, email)
                 values ('{}', gen_random_uuid(), '{id}', '{}', 1, '{COMPANY}')",
            company.id, company.customer
        );
        company.run(&mut it.it.app, &insert).await.unwrap();
    }
    let mut owner = it.it.server.connect(OWNER).await;
    for (table, column, id) in [
        ("cancellations", "document_id", other.id),
        ("receipt_cancellations", "receipt_id", receipt.id),
    ] {
        let cancel = format!(
            "insert into {table} (company_id, {column}, user_code, system_entry_date, saved_at, reason, content_hash)
                 values ('{}', '{id}', 'chefe', now(), now(), 'Engano', sha256(''))",
            company.id
        );
        let refused = company
            .run_as(&company.chefe, &mut owner, &cancel)
            .await
            .unwrap_err();
        let refused = common::message(refused);
        assert!(
            refused.contains("being sent by email"),
            "{table}: {refused}"
        );
    }
    // Whatever they say about the original.
    for said in [false, true] {
        let request = CancelReceiptRequest {
            company: company.id,
            session: &company.chefe,
            receipt: receipt.id,
            reason: "Engano",
            original_printed: said,
            original_recovered: said,
            confirmed: &[],
        };
        let error = it.it.issuer.cancel_receipt(request).await.unwrap_err();
        assert!(matches!(error, IssueError::BeingSent), "{error:?}");
    }
}

/// Before the message, nothing happened. After it, nobody knows, and the program never sends another by itself.
#[tokio::test]
async fn a_program_that_dies_halfway_says_that_it_may_have_gone() {
    let mut it = sender().await;
    // While the paper is drawn.
    let document = it.it.issue().await;
    let path = it.it.server.folder().join("stuck");
    fs::write(&path, "#!/bin/sh\nexec sleep 60\n").unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
    let stuck = PrintingProgram::new(path);
    let seen = it.emails(document.id).await.fingerprint;
    let request = it.request(document.id, &seen);
    let issuer = &it.it.issuer;
    let sending = issuer.send_document(&stuck, Some(&*it.post), request);
    let ended = tokio::time::timeout(Duration::from_millis(500), sending).await;
    assert!(ended.is_err());
    assert_eq!(it.emails(document.id).await.sent, []);
    assert!(it.prints_the_original(document.id).await);

    // While the mail server has it, or before anyone writes down what it said.
    let document = it.it.issue().await;
    it.next(How::Waits(Arc::default()));
    let id = Uuid::new_v4();
    let sending = it.start(document.id, id).await;
    sending.abort();
    assert!(sending.await.unwrap_err().is_cancelled());
    assert_eq!(
        it.emails(document.id).await.sent[0].outcome,
        EmailOutcome::Sending
    );
    it.later(id, "1 minute").await;
    let emails = it.emails(document.id).await;
    assert_eq!(emails.sent[0].outcome, EmailOutcome::Unknown);
    assert!(!emails.next.unwrap().is_original);
    // Whoever asks with the same one only hears that.
    let again = SendRequest {
        id,
        ..it.request(document.id, "")
    };
    let emails = it.try_send(again).await.unwrap();
    assert_eq!(emails.sent.len(), 1);
    assert_eq!(it.got().len(), 1);
    // Someone may have sent another since then, so an answer that comes late changes nothing.
    for outcome in ["refused', because = 'later', detail = 'x", "accepted"] {
        let late = format!("update sent_emails set outcome = '{outcome}' where id = '{id}'");
        let company = it.it.company.clone();
        let refused = company.run(&mut it.it.app, &late).await.unwrap_err();
        assert!(common::message(refused).contains("doesn't change"));
    }
    // A person can.
    assert!(!it.send(document.id).await.is_original);
}

/// The computer slept, or the database was away. Whoever looked in the meantime read that nobody knows.
#[tokio::test]
async fn an_answer_that_comes_too_late_changes_nothing() {
    let mut it = sender().await;
    let document = it.it.issue().await;
    let goes = Arc::new(Notify::new());
    it.next(How::Waits(Arc::clone(&goes)));
    let id = Uuid::new_v4();
    let sending = it.start(document.id, id).await;
    it.later(id, "1 minute").await;
    goes.notify_one();
    let emails = sending.await.unwrap().unwrap();
    assert_eq!(emails.sent[0].outcome, EmailOutcome::Unknown);
    // It isn't an error either, so the person can already send another.
    assert!(emails.next.is_some() && emails.problems.is_empty());
}

/// The message left, and then something else goes wrong. Whoever heard that nothing was done would send another.
#[tokio::test]
async fn whatever_goes_wrong_after_the_message_left_says_that_it_may_have_gone() {
    for goes_away in [false, true] {
        let mut it = sender().await;
        let document = it.it.issue().await;
        let goes = Arc::new(Notify::new());
        it.next(How::Waits(Arc::clone(&goes)));
        let id = Uuid::new_v4();
        let sending = it.start(document.id, id).await;
        let company = it.it.company.clone();
        if goes_away {
            it.it.server.crash();
        } else {
            // The person can't write here any more.
            let revision = "select revision from memberships where code = 'ana'";
            let revision: i64 = company.get(&mut it.it.app, revision).await;
            let user = company.user;
            let change = format!("select change_member('{user}', {revision}, 'Ana', 'reader')");
            let changed = company.run_as(&company.chefe, &mut it.it.app, &change);
            changed.await.unwrap();
        }
        goes.notify_one();
        let emails = sending.await.unwrap().unwrap();
        assert_eq!(emails.sent.len(), 1);
        assert_eq!(emails.sent[0].id, id);
        assert_eq!(emails.sent[0].outcome, EmailOutcome::Unknown);
        assert_eq!(emails.next, None);
        assert_eq!(emails.problems, [EmailProblem::StillSending]);
        if goes_away {
            it.it.server.restart();
        }
        it.later(id, "1 minute").await;
        let emails = it.emails(document.id).await;
        assert_eq!(emails.sent[0].outcome, EmailOutcome::Unknown);
        assert!(!emails.next.unwrap().is_original);
    }
}

/// Whoever cancels only waits a minute, and it counts from the row. If saving that row takes too long, the message would
/// still be on its way when someone already could cancel the document.
#[tokio::test]
async fn a_message_that_would_go_too_late_never_leaves() {
    let mut it = sender().await;
    let document = it.it.issue().await;
    let mut admin = it.it.server.connect(ADMIN).await;
    // As when Postgres waits for another machine.
    let slow = "create function slow() returns trigger language plpgsql as $$
            begin perform pg_sleep(11); return null; end $$;
        create constraint trigger slow after insert on sent_emails deferrable initially deferred
            for each row execute function slow()";
    admin.execute(slow).await.unwrap();
    let sent = it.send(document.id).await;
    assert_eq!(it.got().len(), 0);
    assert_eq!(sent.outcome, EmailOutcome::Refused);
    assert_eq!(sent.refused.unwrap().because, RefusedBecause::Later);
    admin
        .execute("drop trigger slow on sent_emails")
        .await
        .unwrap();
    // It never left, so the original is still there.
    assert!(it.send(document.id).await.is_original);
    assert_eq!(it.got().len(), 1);
}

/// The next time, someone has to say that it's the right one.
#[tokio::test]
async fn an_address_that_was_a_mistake_is_not_known() {
    let mut it = sender().await;
    let company = it.it.company.clone();
    let issuer = Arc::clone(&it.it.issuer);
    let document = it.it.issue().await;
    // Also what went there before that one, and nobody said anything about.
    it.send(document.id).await;
    let wrong = it.send(document.id).await;
    assert!(!it.emails(document.id).await.next.unwrap().is_new_address);
    let marked = issuer.mark_email_mistake(company.id, &company.chefe, wrong.id, 0);
    marked.await.unwrap();
    let emails = it.emails(document.id).await;
    assert!(emails.next.unwrap().is_new_address);
    let request = SendRequest {
        address_confirmed: false,
        ..it.request(document.id, &emails.fingerprint)
    };
    let error = it.try_send(request).await.unwrap_err();
    assert!(
        matches!(error, IssueError::AddressNotConfirmed),
        "{error:?}"
    );
    // Someone said it since then.
    it.send(document.id).await;
    assert!(!it.emails(document.id).await.next.unwrap().is_new_address);
}

/// Without the address, nobody knows any more which one it was. So everything that went to this customer before is in doubt.
#[tokio::test]
async fn a_mistake_without_its_address_still_counts() {
    let mut it = sender().await;
    let company = it.it.company.clone();
    let issuer = Arc::clone(&it.it.issuer);
    let document = it.it.issue().await;
    it.send(document.id).await;
    let wrong = it.send(document.id).await;
    let marked = issuer.mark_email_mistake(company.id, &company.chefe, wrong.id, 0);
    marked.await.unwrap();
    let erased = issuer.erase_sent_address(company.id, &company.chefe, wrong.id, true);
    assert_eq!(erased.await.unwrap().to, None);
    let emails = it.emails(document.id).await;
    assert!(emails.next.unwrap().is_new_address);
    let request = SendRequest {
        address_confirmed: false,
        ..it.request(document.id, &emails.fingerprint)
    };
    let error = it.try_send(request).await.unwrap_err();
    assert!(
        matches!(error, IssueError::AddressNotConfirmed),
        "{error:?}"
    );
    // Someone said since then that it's right.
    it.send(document.id).await;
    assert!(!it.emails(document.id).await.next.unwrap().is_new_address);
}

/// The person didn't confirm it, because it was known when they looked.
#[tokio::test]
async fn an_address_marked_while_it_is_drawn_has_to_be_confirmed() {
    let mut it = sender().await;
    let company = it.it.company.clone();
    let issuer = Arc::clone(&it.it.issuer);
    // It went there with another invoice, so what they saw of this one stays the same.
    let other = it.it.issue().await;
    let sent = it.send(other.id).await;
    let document = it.it.issue().await;
    let seen = it.emails(document.id).await.fingerprint;
    let request = SendRequest {
        address_confirmed: false,
        ..it.request(document.id, &seen)
    };
    let (slow, drawing) = slow_program(it.it.server.folder());
    let mark = async {
        while !drawing.exists() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let marked = issuer.mark_email_mistake(company.id, &company.chefe, sent.id, 0);
        marked.await.unwrap();
        fs::remove_file(&drawing).unwrap();
    };
    let sending = issuer.send_document(&slow, Some(&*it.post), request);
    let (got, ()) = tokio::join!(sending, mark);
    let error = got.unwrap_err();
    assert!(
        matches!(error, IssueError::AddressNotConfirmed),
        "{error:?}"
    );
    assert_eq!(it.got().len(), 1);
    assert_eq!(it.emails(document.id).await.sent, []);
}

impl Sender {
    async fn steps(&self, documents: &[Uuid]) -> Vec<Option<(EmailStep, bool)>> {
        let company = &self.it.company;
        let states =
            self.it
                .issuer
                .document_email_states(company.id, &company.ana, documents, true);
        let states = states.await.unwrap();
        let of = |id| states.get(id).map(|it| (it.step, it.needs_someone));
        documents.iter().map(of).collect()
    }

    async fn list(&self, which: WhichEmails) -> Vec<ListedEmail> {
        let company = &self.it.company;
        let list = self
            .it
            .issuer
            .list_emails(company.id, &company.ana, which, None, 50);
        list.await.unwrap().items
    }

    async fn to_settle(&self) -> Vec<(Uuid, EmailNeeds)> {
        let list = self.list(WhichEmails::ToSettle).await;
        list.iter()
            .map(|it| (it.document, it.needs.unwrap()))
            .collect()
    }

    async fn settle(&self, session: &Session, id: Uuid, what: Settles) -> Result<(), IssueError> {
        let company = self.it.company.id;
        self.it
            .issuer
            .settle_email(company, session, id, what)
            .await
    }
}

#[tokio::test]
async fn the_list_of_documents_has_the_last_email_of_each_one() {
    let mut it = sender().await;
    let mut documents = Vec::new();
    for how in [
        Some(How::Accepts),
        Some(How::Refuses(RefusedBecause::Later)),
        Some(How::Loses),
        // The third one at the same time is refused, and nothing is written down about it.
        None,
    ] {
        let id = it.it.issue().await.id;
        if let Some(how) = how {
            it.next(how);
            it.send(id).await;
        }
        documents.push(id);
    }
    assert_eq!(
        it.steps(&documents).await,
        [
            Some((EmailStep::Accepted, false)),
            Some((EmailStep::Refused, true)),
            Some((EmailStep::Unknown, true)),
            Some((EmailStep::ToSend, false)),
        ]
    );
    let needed = [
        (documents[2], EmailNeeds::Customer),
        (documents[1], EmailNeeds::Customer),
    ];
    assert_eq!(it.to_settle().await, needed);
    it.send(documents[1]).await;
    it.send(documents[2]).await;
    it.next(How::Refuses(RefusedBecause::Address));
    it.send(documents[0]).await;
    let steps = it.steps(&documents[..3]).await;
    let accepted = Some((EmailStep::Accepted, false));
    assert_eq!(
        steps,
        [Some((EmailStep::Refused, true)), accepted, accepted]
    );
    assert_eq!(it.to_settle().await, [(documents[0], EmailNeeds::Customer)]);
    // Still going.
    let goes = Arc::new(Notify::new());
    it.next(How::Waits(Arc::clone(&goes)));
    let sending = it.start(documents[0], Uuid::new_v4()).await;
    assert_eq!(
        it.steps(&documents[..1]).await,
        [Some((EmailStep::Sending, false))]
    );
    assert_eq!(it.to_settle().await, []);
    goes.notify_one();
    sending.await.unwrap().unwrap();
    // Without a mail server.
    let company = &it.it.company;
    let issuer = &it.it.issuer;
    let states = issuer.document_email_states(company.id, &company.ana, &documents, false);
    assert!(!states.await.unwrap().contains_key(&documents[3]));
    // After its PDF.
    assert!(it.prints_the_original(documents[3]).await);
    assert_eq!(it.steps(&documents[3..]).await, [None]);
}

#[tokio::test]
async fn only_what_came_after_the_customer_accepted_is_to_be_sent() {
    let mut it = sender().await;
    let first = it.it.issue().await.id;
    let to_send = [Some((EmailStep::ToSend, false))];
    assert_eq!(it.steps(&[first]).await, to_send);
    // Another address, after the document. They accepted before it, and it can go there.
    it.customer_email(Some(1), "outro@cliente.example", EmailAnswer::Word)
        .await;
    let later = "update customer_emails set at = at + interval '1 minute' where revision = ";
    it.it.tamper(&format!("{later}2")).await;
    assert_eq!(it.steps(&[first]).await, to_send);
    // They refused, and accepted again after the document.
    for (revision, answer) in [(2, EmailAnswer::Refused), (3, EmailAnswer::Word)] {
        it.customer_email(Some(revision), "outro@cliente.example", answer)
            .await;
    }
    it.it.tamper(&format!("{later}4")).await;
    assert_eq!(it.steps(&[first]).await, [None]);
    let earlier = "update customer_emails set at = at - interval '2 minutes' where revision = 4";
    it.it.tamper(earlier).await;
    let second = it.it.issue().await.id;
    assert_eq!(it.steps(&[second]).await, to_send);
    // After a copy of the database was put back.
    let restored = "insert into restorations (company_id, number, done_by, series)
        select id, 1, 'chefe', '[]' from companies";
    it.it.tamper(restored).await;
    assert_eq!(it.steps(&[second]).await, [None]);
    // Someone confirmed the address, and the documents from before may already have gone.
    it.customer_email(Some(4), "outro@cliente.example", EmailAnswer::Word)
        .await;
    let after = it.it.issue().await.id;
    // Not in the second in which it was confirmed.
    let earlier = "update documents set saved_at = saved_at - interval '1 minute' where id = ";
    it.it.tamper(&format!("{earlier}'{second}'")).await;
    assert_eq!(it.steps(&[second, after]).await, [None, to_send[0]]);
    it.customer_email(Some(5), "outro@cliente.example", EmailAnswer::Refused)
        .await;
    let third = it.it.issue().await.id;
    assert_eq!(it.steps(&[third]).await, [None]);
}

#[tokio::test]
async fn each_way_of_settling_an_email_takes_it_out_of_the_list() {
    let mut it = sender().await;
    let company = it.it.company.clone();
    let reader = company.invite(&mut it.it.app, "leitor", "reader").await;
    let document = it.it.issue().await.id;
    it.next(How::Loses);
    let sent = it.send(document).await;
    let has_it = Settles::CustomerHasIt;
    // Whoever only reads.
    let issuer = Arc::clone(&it.it.issuer);
    let seen = issuer.list_emails(company.id, &reader, WhichEmails::ToSettle, None, 50);
    assert_eq!(seen.await.unwrap().items.len(), 1);
    let error = it.settle(&reader, sent.id, has_it).await.unwrap_err();
    assert!(matches!(error, IssueError::NotAllowed), "{error:?}");
    let nothing = it.settle(&company.ana, Uuid::new_v4(), has_it).await;
    assert!(matches!(nothing.unwrap_err(), IssueError::NotFound));
    let error = it.settle(&company.chefe, sent.id, Settles::MistakeHandled);
    let error = error.await.unwrap_err();
    assert!(matches!(error, IssueError::NothingToSettle), "{error:?}");
    for _ in 0..2 {
        it.settle(&company.ana, sent.id, has_it).await.unwrap();
    }
    assert_eq!(it.to_settle().await, []);
    assert_eq!(
        it.steps(&[document]).await,
        [Some((EmailStep::Unknown, false))]
    );
    // The next one that fails is in the list.
    it.next(How::Refuses(RefusedBecause::Later));
    it.send(document).await;
    assert_eq!(it.to_settle().await, [(document, EmailNeeds::Customer)]);
    let accepted = it.send(document).await;
    assert_eq!(it.to_settle().await, []);
    let error = it.settle(&company.ana, accepted.id, has_it).await;
    assert!(matches!(error.unwrap_err(), IssueError::NothingToSettle));

    // The original was refused, and someone took its PDF.
    let document = it.it.issue().await.id;
    it.next(How::Refuses(RefusedBecause::Message));
    it.send(document).await;
    assert_eq!(it.to_settle().await.len(), 1);
    assert!(it.prints_the_original(document).await);
    assert_eq!(it.to_settle().await, []);
    // The PDF of a second copy doesn't count.
    it.next(How::Refuses(RefusedBecause::Message));
    it.send(document).await;
    assert!(!it.prints_the_original(document).await);
    assert_eq!(it.to_settle().await.len(), 1);
    // Cancelled.
    let request = CancelRequest {
        original_printed: true,
        original_recovered: true,
        ..company.cancel_request(document, "Engano")
    };
    it.it.issuer.cancel(request).await.unwrap();
    assert_eq!(it.to_settle().await, []);
    assert_eq!(it.steps(&[document]).await, [None]);
}

/// The customer still doesn't have it, whatever happened to the email that went to someone else.
#[tokio::test]
async fn a_mistake_that_was_settled_can_still_need_another_email() {
    let mut it = sender().await;
    let company = it.it.company.clone();
    let issuer = Arc::clone(&it.it.issuer);
    for how in [
        How::Refuses(RefusedBecause::Address),
        How::Loses,
        How::Accepts,
    ] {
        let document = it.it.issue().await.id;
        it.next(how);
        let sent = it.send(document).await;
        let marked = issuer.mark_email_mistake(company.id, &company.chefe, sent.id, 0);
        marked.await.unwrap();
        let handled = it.settle(&company.chefe, sent.id, Settles::MistakeHandled);
        handled.await.unwrap();
        assert_eq!(it.to_settle().await, [(document, EmailNeeds::Customer)]);
        assert_eq!(
            it.steps(&[document]).await,
            [Some((EmailStep::Mistake, true))]
        );
        it.settle(&company.ana, sent.id, Settles::CustomerHasIt)
            .await
            .unwrap();
        assert_eq!(it.to_settle().await, []);
    }
    // What was said before the mark was about the wrong person.
    let document = it.it.issue().await.id;
    it.next(How::Loses);
    let sent = it.send(document).await;
    it.settle(&company.ana, sent.id, Settles::CustomerHasIt)
        .await
        .unwrap();
    let marked = issuer.mark_email_mistake(company.id, &company.chefe, sent.id, 0);
    marked.await.unwrap();
    it.settle(&company.chefe, sent.id, Settles::MistakeHandled)
        .await
        .unwrap();
    assert_eq!(it.to_settle().await, [(document, EmailNeeds::Customer)]);
    it.send(document).await;
    assert_eq!(it.to_settle().await, []);
}

impl Sender {
    /// The last email went to the wrong person, and an administrator dealt with it.
    async fn settles_the_last_one_as_a_mistake(&self, emails: Emails) {
        let company = &self.it.company;
        let last = emails.sent.last().unwrap().id;
        let issuer = &self.it.issuer;
        let marked = issuer.mark_email_mistake(company.id, &company.chefe, last, 0);
        marked.await.unwrap();
        self.settle(&company.chefe, last, Settles::MistakeHandled)
            .await
            .unwrap();
    }
}

/// Only a second copy went to the wrong person.
#[tokio::test]
async fn a_customer_who_got_an_email_needs_no_other_after_a_mistake() {
    let mut it = sender().await;
    let document = it.it.issue().await;
    let first = it.send(document.id).await.id;
    it.send(document.id).await;
    let emails = it.emails(document.id).await;
    it.settles_the_last_one_as_a_mistake(emails).await;
    assert_eq!(it.to_settle().await, []);
    assert_eq!(
        it.steps(&[document.id]).await,
        [Some((EmailStep::Mistake, false))]
    );
    let receipt = it.receive(document.id, &document, "10.00").await.id;
    for _ in 0..2 {
        it.sends_receipt(receipt).await;
    }
    let emails = it.receipt_emails(receipt).await;
    it.settles_the_last_one_as_a_mistake(emails).await;
    assert_eq!(it.to_settle().await, []);
    // The first one was also for someone else, so nobody has it.
    let company = it.it.company.clone();
    let issuer = Arc::clone(&it.it.issuer);
    let marked = issuer.mark_email_mistake(company.id, &company.chefe, first, 0);
    marked.await.unwrap();
    it.settle(&company.chefe, first, Settles::MistakeHandled)
        .await
        .unwrap();
    assert_eq!(it.to_settle().await, [(document.id, EmailNeeds::Customer)]);
}

/// The same, with the original on paper.
#[tokio::test]
async fn a_customer_who_got_the_paper_needs_no_email_after_a_mistake() {
    let mut it = sender().await;
    let document = it.it.issue().await;
    assert!(it.prints_the_original(document.id).await);
    it.send(document.id).await;
    let emails = it.emails(document.id).await;
    it.settles_the_last_one_as_a_mistake(emails).await;
    assert_eq!(it.to_settle().await, []);
    let receipt = it.receive(document.id, &document, "10.00").await.id;
    let issuer = Arc::clone(&it.it.issuer);
    let printed = issuer.print_receipt(&it.program, it.of(receipt)).await;
    assert!(printed.unwrap().is_original);
    it.sends_receipt(receipt).await;
    let emails = it.receipt_emails(receipt).await;
    it.settles_the_last_one_as_a_mistake(emails).await;
    assert_eq!(it.to_settle().await, []);
}

/// Then the log says that every original left, so that the next PDF is a second copy. Nobody gave those to anyone.
#[tokio::test]
async fn a_copy_that_was_put_back_keeps_who_still_needs_an_email() {
    let mut it = sender().await;
    let needs = EmailNeeds::Customer;
    let refuses = || How::Refuses(RefusedBecause::Address);
    let mut expected = Vec::new();
    for how in [How::Accepts, refuses()] {
        let is_mistake = matches!(how, How::Accepts);
        let document = it.it.issue().await;
        it.next(how);
        it.send(document.id).await;
        if is_mistake {
            let emails = it.emails(document.id).await;
            it.settles_the_last_one_as_a_mistake(emails).await;
        }
        expected.insert(0, (document.id, needs));
        let receipt = it.receive(document.id, &document, "10.00").await.id;
        if !is_mistake {
            it.next(refuses());
        }
        it.sends_receipt(receipt).await;
        if is_mistake {
            let emails = it.receipt_emails(receipt).await;
            it.settles_the_last_one_as_a_mistake(emails).await;
        }
        expected.insert(0, (receipt, needs));
    }
    assert_eq!(it.to_settle().await, expected);

    let login = format!("chefe-{}", it.it.company.id);
    let copy = RestoredCopy {
        company: it.it.company.id,
        done_by: "Quem gere",
        administrator: &login,
        before: 0,
        // As after putting back an image of the whole disk.
        looks_original: true,
    };
    let mut owner = it.it.server.connect(OWNER).await;
    let restored = use_restored_copy(&mut owner, copy).await.unwrap().unwrap();
    let access = Access::new(it.it.server.pool(APP).await, SessionLimits::default());
    let access = access.await.unwrap();
    let password = common::made_up::made_up("right");
    access.recover(&restored.code, password).await.unwrap();
    let session = access.sign_in(&login, password).await.unwrap();
    it.it.company.ana = session.clone();
    it.it.company.chefe = session;
    assert_eq!(it.to_settle().await, expected);
    // The one that was refused.
    assert!(!it.prints_the_original(expected[1].0).await);
}

/// The same three ways out as a document: another email, the PDF of the original and the cancellation.
#[tokio::test]
async fn a_receipt_leaves_the_list_as_a_document_does() {
    let mut it = sender().await;
    let company = it.it.company.clone();
    let issuer = Arc::clone(&it.it.issuer);
    let needs = EmailNeeds::Customer;
    let mut receipts = Vec::new();
    // If the first one was refused, the next one would count as the original that was given.
    let refused = || How::Refuses(RefusedBecause::Message);
    for how in [How::Loses, refused(), refused()] {
        let document = it.it.issue().await;
        // An email of the invoice isn't one of the receipt, which has its identifier.
        it.send(document.id).await;
        let receipt = it.receive(document.id, &document, "10.00").await.id;
        it.next(how);
        it.sends_receipt(receipt).await;
        assert_eq!(it.to_settle().await[0], (receipt, needs));
        receipts.push(receipt);
    }
    it.sends_receipt(receipts[0]).await;
    let left = [(receipts[2], needs), (receipts[1], needs)];
    assert_eq!(it.to_settle().await, left);
    let printed = issuer.print_receipt(&it.program, it.of(receipts[1])).await;
    assert!(printed.unwrap().is_original);
    assert_eq!(it.to_settle().await, left[..1]);
    let request = CancelReceiptRequest {
        company: company.id,
        session: &company.chefe,
        receipt: receipts[2],
        reason: "Engano",
        original_printed: false,
        original_recovered: false,
        confirmed: &[],
    };
    issuer.cancel_receipt(request).await.unwrap();
    assert_eq!(it.to_settle().await, []);
}

/// Someone marks it while another person says that the customer has it.
#[tokio::test]
async fn settling_waits_for_a_change_of_the_email() {
    let mut it = sender().await;
    let document = it.it.issue().await.id;
    it.next(How::Loses);
    let sent = it.send(document).await.id;
    let mut holding = it.it.server.connect(ADMIN).await;
    let mark = "begin; set local session_replication_role = replica;
        update sent_emails set mistake_by = 'chefe', mistake_at = clock_timestamp(), marks = 1";
    holding.execute(mark).await.unwrap();
    let (issuer, company) = (Arc::clone(&it.it.issuer), it.it.company.clone());
    let settling = tokio::spawn(async move {
        let what = Settles::CustomerHasIt;
        issuer
            .settle_email(company.id, &company.ana, sent, what)
            .await
    });
    let mut looking = it.it.server.connect(ADMIN).await;
    let waits = "select exists (
        select from pg_stat_activity where wait_event_type = 'Lock' and usename = 'open_fatura_app')";
    for tries in 0.. {
        let waits = sqlx::query_scalar(waits).fetch_one(&mut looking);
        if waits.await.unwrap() {
            break;
        }
        assert!(!settling.is_finished() && tries < 1000, "nobody waits");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    holding.execute("commit").await.unwrap();
    let error = settling.await.unwrap().unwrap_err();
    assert!(matches!(error, IssueError::NothingToSettle), "{error:?}");
}

/// Another email doesn't settle it.
#[tokio::test]
async fn only_an_administrator_settles_a_mistake() {
    let mut it = sender().await;
    let company = it.it.company.clone();
    let issuer = Arc::clone(&it.it.issuer);
    let document = it.it.issue().await.id;
    // Unknown, so only the mark refuses `CustomerHasIt` below.
    it.next(How::Loses);
    let sent = it.send(document).await;
    let handled = Settles::MistakeHandled;
    let marked = issuer.mark_email_mistake(company.id, &company.chefe, sent.id, 0);
    marked.await.unwrap();
    let waits = [(document, EmailNeeds::Mistake)];
    assert_eq!(it.to_settle().await, waits);
    assert_eq!(
        it.steps(&[document]).await,
        [Some((EmailStep::Mistake, true))]
    );
    // After another one was accepted.
    it.send(document).await;
    assert_eq!(it.to_settle().await, waits);
    let error = it.settle(&company.ana, sent.id, handled).await;
    assert!(matches!(error.unwrap_err(), IssueError::NotAllowed));
    let error = it
        .settle(&company.ana, sent.id, Settles::CustomerHasIt)
        .await;
    assert!(matches!(error.unwrap_err(), IssueError::NothingToSettle));
    it.settle(&company.chefe, sent.id, handled).await.unwrap();
    assert_eq!(it.to_settle().await, []);
    // The mark goes away, and another one comes.
    let right = issuer.take_back_email_mistake(company.id, &company.chefe, sent.id, 1);
    right.await.unwrap();
    assert_eq!(it.to_settle().await, []);
    let again = issuer.mark_email_mistake(company.id, &company.chefe, sent.id, 2);
    again.await.unwrap();
    assert_eq!(it.to_settle().await, waits);
    it.settle(&company.chefe, sent.id, handled).await.unwrap();
    assert_eq!(it.to_settle().await, []);
    // Nobody changes who said it, and the application can't say that it was someone else.
    let mut owner = it.it.server.connect(OWNER).await;
    for change in [
        "update settled_emails set user_code = 'ana'",
        "delete from settled_emails",
    ] {
        assert!(company.run(&mut owner, change).await.is_err(), "{change}");
    }
    let someone_else = "insert into settled_emails (company_id, email_id, what, user_code)
        select company_id, id, 'mistake_handled', 'rui' from sent_emails";
    let refused = company.run(&mut it.it.app, someone_else).await.unwrap_err();
    assert!(common::message(refused).contains("permission denied"));
    // Not even past the application.
    let past = "insert into settled_emails (company_id, email_id, what)
        select company_id, id, 'mistake_handled' from sent_emails where mistake_at is not null";
    let refused = company.run(&mut it.it.app, past).await.unwrap_err();
    assert!(common::message(refused).contains("only an administrator"));
}

#[tokio::test]
async fn everything_that_went_to_a_customer_is_in_one_place() {
    let mut it = sender().await;
    let company = it.it.company.clone();
    let document = it.it.issue().await;
    let first = it.send(document.id).await;
    let receipt = it.receive(document.id, &document, "10.00").await;
    let seen = it.receipt_emails(receipt.id).await.fingerprint;
    it.next(How::Loses);
    let request = it.request(receipt.id, &seen);
    let of_receipt = request.id;
    let issuer = Arc::clone(&it.it.issuer);
    issuer
        .send_receipt(&it.program, Some(&*it.post), request)
        .await
        .unwrap();
    // The receipt has the identifier of its invoice, and each one has its own.
    let ids = [document.id];
    let states = issuer.receipt_email_states(company.id, &company.ana, &ids, true);
    assert_eq!(states.await.unwrap()[&document.id].step, EmailStep::Unknown);
    assert_eq!(it.steps(&ids).await, [Some((EmailStep::Accepted, false))]);
    it.settle(&company.ana, of_receipt, Settles::CustomerHasIt)
        .await
        .unwrap();
    let list = it.list(WhichEmails::OfCustomer(company.customer)).await;
    let found: Vec<_> = list
        .iter()
        .map(|it| (it.sent.id, it.is_receipt, it.document_number.as_str()))
        .collect();
    assert_eq!(
        found,
        [(of_receipt, true, "RG R/1"), (first.id, false, "FT A/1")]
    );
    assert_eq!(list[0].customer_nif, "599999993");
    assert_eq!(list[0].customer_name, "Cliente de Exemplo");
    assert_eq!(list[1].sent, first);
    let settled: Vec<_> = list[0]
        .settled
        .iter()
        .map(|it| (it.what, it.user_code.as_str()))
        .collect();
    assert_eq!(settled, [(Settles::CustomerHasIt, "ana")]);
    assert_eq!(list[1].settled, []);
    assert_eq!(it.list(WhichEmails::OfCustomer(Uuid::new_v4())).await, []);
    // One page at a time.
    let which = WhichEmails::OfCustomer(company.customer);
    let page = issuer.list_emails(company.id, &company.ana, which, None, 1);
    let page = page.await.unwrap();
    assert_eq!(page.items, list[..1]);
    let next = page.next.as_deref();
    let page = issuer.list_emails(company.id, &company.ana, which, next, 1);
    let page = page.await.unwrap();
    assert_eq!((page.items.as_slice(), page.next), (&list[1..], None));
    let wrong = issuer.list_emails(company.id, &company.ana, which, Some("x"), 1);
    assert!(matches!(
        wrong.await.unwrap_err(),
        IssueError::InvalidCursor
    ));
}

/// With 5000 that were accepted.
#[tokio::test]
async fn what_is_missing_does_not_read_everything_that_went() {
    let mut it = sender().await;
    let company = it.it.company.clone();
    let document = it.it.issue().await.id;
    let accepted = it.send(document).await;
    let other = it.it.issue().await.id;
    it.next(How::Loses);
    it.send(other).await;
    let mut admin = it.it.server.connect(ADMIN).await;
    let many = format!(
        "insert into sent_emails select (jsonb_populate_record(e, jsonb_build_object(
                 'id', gen_random_uuid(), 'document_id', gen_random_uuid(), 'customer_id', gen_random_uuid()))).*
             from sent_emails e, generate_series(1, 5000) where e.id = '{}'",
        accepted.id
    );
    admin
        .execute("set session_replication_role = replica")
        .await
        .unwrap();
    company.run(&mut admin, &many).await.unwrap();
    admin.execute("vacuum analyze").await.unwrap();
    admin.execute(common::TELL_WHAT_IT_READ).await.unwrap();
    let pool = it.it.server.pool_of(APP, 1).await;
    let keys = open_fatura_servidor::Keys::from([(1, it.it.signing.key())]);
    let issuer = Issuer::new(
        pool.clone(),
        keys,
        it.it.signing.program(),
        common::producer(),
    );
    let issuer = issuer.await.unwrap();
    let mut before = it.it.rows_read_by(&pool).await;
    for what in ["states", "to settle", "of a customer"] {
        let found = match what {
            "states" => {
                let ids = [document, other];
                let states = issuer.document_email_states(company.id, &company.ana, &ids, true);
                states.await.unwrap().len()
            }
            _ => {
                let which = match what {
                    "to settle" => WhichEmails::ToSettle,
                    _ => WhichEmails::OfCustomer(company.customer),
                };
                let list = issuer.list_emails(company.id, &company.ana, which, None, 50);
                list.await.unwrap().items.len()
            }
        };
        assert_eq!(found, if what == "to settle" { 1 } else { 2 }, "{what}");
        let now = it.it.rows_read_by(&pool).await;
        assert!(
            (1..1000).contains(&(now - before)),
            "{what}: {}",
            now - before
        );
        before = now;
    }
}

/// Each function of what is sent by email says where it looks for the tables.
#[tokio::test]
async fn the_functions_have_a_fixed_search_path() {
    let it = sender().await;
    let mut admin = it.it.server.connect(ADMIN).await;
    let without = "select coalesce(string_agg(p.proname, ' ' order by p.proname), '') from pg_proc p
        where p.pronamespace = 'public'::regnamespace and p.prosqlbody is null
            and (p.prosrc like '%sent_emails%' or p.proname in ('follow_the_rules_of_an_email',
                'only_the_next_step', 'refuse_while_being_sent', 'address_kept_until', 'is_address_due'))
            and not coalesce(array_to_string(p.proconfig, ' '), '') like '%search_path=public, pg_temp%'";
    let without: String = sqlx::query_scalar(without)
        .fetch_one(&mut admin)
        .await
        .unwrap();
    assert_eq!(without, "");
}

/// Someone is waiting in front of the screen, and the document can't stay locked for ever.
#[tokio::test]
async fn gives_up_a_mail_server_that_never_answers() {
    let mut it = sender().await;
    let document = it.it.issue().await;
    it.next(How::Hangs);
    let sent = tokio::time::timeout(Duration::from_secs(60), it.send(document.id)).await;
    assert_eq!(sent.unwrap().outcome, EmailOutcome::Unknown);
}

/// With all of them at once, because each one is another thing to do.
#[tokio::test]
async fn says_everything_that_keeps_it_from_going() {
    let mut it = sender().await;
    let document = it.it.issue().await;
    let issuer = Arc::clone(&it.it.issuer);
    let without = |issuer: Arc<Issuer>, company: common::Company, document: Uuid| async move {
        let request = PrintRequest {
            company: company.id,
            session: &company.ana,
            document,
        };
        let emails = issuer.document_emails(None, request).await.unwrap();
        assert_eq!(emails.next, None);
        emails.problems
    };
    let company = it.it.company.clone();
    let problems = without(Arc::clone(&issuer), company.clone(), document.id).await;
    assert_eq!(problems, [EmailProblem::NoMailServer]);
    it.company_email(None).await;
    for (revision, answer, why) in [
        (1, EmailAnswer::NotAsked, EmailProblem::CustomerNotAsked),
        (2, EmailAnswer::Refused, EmailProblem::CustomerRefused),
    ] {
        it.customer_email(Some(revision), CUSTOMER, answer).await;
        let problems = without(Arc::clone(&issuer), company.clone(), document.id).await;
        let expected = [
            EmailProblem::NoMailServer,
            EmailProblem::CompanyWithoutEmail,
            why,
        ];
        assert_eq!(problems, expected);
        let emails = it.emails(document.id).await;
        assert_eq!(emails.problems, expected[1..]);
        let request = it.request(document.id, &emails.fingerprint);
        let error = it.try_send(request).await.unwrap_err();
        assert!(matches!(&error, IssueError::CannotEmail(why) if why[..] == expected[1..]));
        // Nor straight to the database.
        let insert = format!(
            "insert into sent_emails (company_id, id, document_id, customer_id, revision, email)
                 values ('{}', gen_random_uuid(), '{}', '{}', {}, '{COMPANY}')",
            company.id,
            document.id,
            company.customer,
            revision + 1
        );
        let refused = company.run(&mut it.it.app, &insert).await.unwrap_err();
        assert!(common::message(refused).contains("didn't accept it"));
    }
    let nothing = EmailContent {
        email: None,
        answer: None,
    };
    issuer
        .save_customer_email(
            company.id,
            &company.ana,
            company.customer,
            Some(3),
            &nothing,
        )
        .await
        .unwrap();
    it.company_email(Some(COMPANY)).await;
    let problems = it.emails(document.id).await.problems;
    assert_eq!(problems, [EmailProblem::CustomerWithoutEmail]);
    // A final consumer has no record.
    let draft = company.draft(&mut it.it.app).await;
    let anonymous =
        format!("update drafts set customer_id = null, final_consumer = true where id = '{draft}'");
    company.run(&mut it.it.app, &anonymous).await.unwrap();
    let document = it.it.try_issue(draft).await.unwrap();
    let problems = it.emails(document.id).await.problems;
    assert_eq!(problems, [EmailProblem::NoCustomerRecord]);
    assert_eq!(it.got().len(), 0);
}

/// The person agreed to send what was on the screen, and not something else.
#[tokio::test]
async fn whatever_changed_since_the_person_saw_it_stops_it() {
    let mut it = sender().await;
    let document = it.it.issue().await;
    let mut seen = it.emails(document.id).await.fingerprint;
    for change in 0..5 {
        match change {
            // Another answer of the customer, even at the same address.
            0 => {
                it.customer_email(Some(1), CUSTOMER, EmailAnswer::Writing)
                    .await
            }
            // Where the customer answers, and where a test goes.
            1 => it.company_email(Some("outro@empresa.example")).await,
            // What it says that is owed.
            2 => {
                it.receive(Uuid::now_v7(), &document, "10.00").await;
            }
            // The original.
            3 => {
                it.prints_the_original(document.id).await;
            }
            // The name of the sender.
            _ => {
                // It's one line in the headers of the message.
                let name = "update companies set name = E'Outro\\n Nome, Lda.' where id = current_company()";
                it.it.as_owner(name).await;
                let next = it.emails(document.id).await.next.unwrap();
                assert_eq!(next.from_name, "Outro Nome, Lda.");
                assert_eq!(next.subject, "[Teste] Fatura FT A/1, de Outro Nome, Lda.");
                let says = "de Outro Nome, Lda., NIF 599999993. É uma 2.ª via. Total: 129,17 €. Falta pagar 119,17 €.";
                assert!(next.text.contains(says), "{}", next.text);
            }
        }
        let error = it
            .try_send(it.request(document.id, &seen))
            .await
            .unwrap_err();
        assert!(
            matches!(error, IssueError::EmailChanged),
            "{change}: {error:?}"
        );
        let now = it.emails(document.id).await.fingerprint;
        assert_ne!(now, seen, "{change}");
        seen = now;
    }
    assert_eq!(it.got().len(), 0);
    it.try_send(it.request(document.id, &seen)).await.unwrap();
    // Also if it changes while the paper is drawn, when nothing is locked.
    let document = it.it.issue().await;
    let seen = it.emails(document.id).await.fingerprint;
    let (slow, drawing) = slow_program(it.it.server.folder());
    let request = it.request(document.id, &seen);
    let changes = async {
        while !drawing.exists() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        // The database doesn't look at the words.
        let name = "update companies set name = 'Mais Um' where id = current_company()";
        it.it.as_owner(name).await;
        fs::remove_file(&drawing).unwrap();
    };
    let sending = it.it.issuer.send_document(&slow, Some(&*it.post), request);
    let (sent, ()) = tokio::join!(sending, changes);
    let error = sent.unwrap_err();
    assert!(matches!(error, IssueError::EmailChanged), "{error:?}");
    assert_eq!(it.got().len(), 1);
    assert_eq!(it.emails(document.id).await.sent, []);
}

/// It's where most mistakes happen, and a message never comes back.
#[tokio::test]
async fn a_new_address_has_to_be_confirmed() {
    let mut it = sender().await;
    let document = it.it.issue().await;
    let seen = it.emails(document.id).await.fingerprint;
    let request = SendRequest {
        address_confirmed: false,
        ..it.request(document.id, &seen)
    };
    // It doesn't even draw the paper.
    let drew = it.it.server.folder().join("drew");
    let program = it.it.server.folder().join("notices");
    let run = format!("#!/bin/sh\ntouch '{}'\nexit 1\n", drew.display());
    fs::write(&program, run).unwrap();
    fs::set_permissions(&program, fs::Permissions::from_mode(0o700)).unwrap();
    let program = PrintingProgram::new(program);
    let sending = it
        .it
        .issuer
        .send_document(&program, Some(&*it.post), request);
    let error = sending.await.unwrap_err();
    assert!(!drew.exists());
    assert!(
        matches!(error, IssueError::AddressNotConfirmed),
        "{error:?}"
    );
    assert_eq!(it.got().len(), 0);
    it.send(document.id).await;
    // The second time, also written in another way.
    it.company_email(Some(&COMPANY.to_uppercase())).await;
    let emails = it.emails(document.id).await;
    assert!(!emails.next.unwrap().is_new_address);
    let request = SendRequest {
        address_confirmed: false,
        ..it.request(document.id, &emails.fingerprint)
    };
    it.try_send(request).await.unwrap();
}

/// Someone who only reads can print it, but not speak for the company.
#[tokio::test]
async fn only_whoever_writes_sends() {
    let mut it = sender().await;
    let company = it.it.company.clone();
    let document = it.it.issue().await;
    let reader = company.invite(&mut it.it.app, "contas", "reader").await;
    let seen = it.emails(document.id).await;
    let request = SendRequest {
        session: &reader,
        ..it.request(document.id, &seen.fingerprint)
    };
    let error = it.try_send(request).await.unwrap_err();
    assert!(matches!(error, IssueError::NotAllowed), "{error:?}");
    let look = PrintRequest {
        session: &reader,
        ..it.of(document.id)
    };
    let issuer = &it.it.issuer;
    let shown = issuer.document_emails(Some(&*it.post), look).await.unwrap();
    assert_eq!(shown, seen);
    // Nor someone from another company, who can't find out that it exists.
    let other = common::Company::another(&it.it.server, 1).await;
    let stranger = SendRequest {
        company: other.id,
        session: &other.ana,
        ..it.request(document.id, &seen.fingerprint)
    };
    let error = it.try_send(stranger).await.unwrap_err();
    assert!(matches!(error, IssueError::NotFound), "{error:?}");
    let stranger = SendRequest {
        session: &other.ana,
        ..stranger
    };
    let wrong = SendRequest {
        company: company.id,
        ..stranger
    };
    let error = it.try_send(wrong).await.unwrap_err();
    assert!(matches!(error, IssueError::UnknownUser), "{error:?}");
    // Nor who is gone.
    let gone = SendRequest {
        session: &Session::parse(&"a".repeat(64)).unwrap(),
        ..it.request(document.id, &seen.fingerprint)
    };
    let error = it.try_send(gone).await.unwrap_err();
    assert!(matches!(error, IssueError::SignedOut), "{error:?}");
    assert_eq!(it.got().len(), 0);
}

/// Decreto-Lei n.º 28/2019, article 11(2)(c).
#[tokio::test]
async fn a_changed_document_is_never_sent() {
    let mut it = sender().await;
    let document = it.it.issue().await;
    let seen = it.emails(document.id).await.fingerprint;
    let change = format!(
        "update documents set customer_name = 'Outro' where id = '{}'",
        document.id
    );
    it.it.tamper(&change).await;
    let error = it
        .try_send(it.request(document.id, &seen))
        .await
        .unwrap_err();
    assert!(matches!(error, IssueError::Stopped), "{error:?}");
    assert!(it.it.is_stopped().await);
    assert_eq!(it.got().len(), 0);
}

/// Sending changes nothing in the document, nor in the checks of the company.
#[tokio::test]
async fn a_document_stays_as_it_was() {
    let mut it = sender().await;
    let company = it.it.company.clone();
    let document = it.it.issue().await;
    let issuer = Arc::clone(&it.it.issuer);
    let before = issuer.document(company.id, &company.ana, document.id).await;
    it.send(document.id).await;
    let after = issuer.document(company.id, &company.ana, document.id).await;
    let (before, after) = (before.unwrap(), after.unwrap());
    assert_eq!(before.issued, after.issued);
    assert!(!before.original_printed && after.original_printed);
    common::assert_intact(&it.it.server, &it.it.signing, 1).await;
}

/// What each kind says of the money, and what it asks.
#[tokio::test]
async fn each_kind_of_document_says_what_it_is() {
    let mut it = sender().await;
    let company = it.it.company.clone();
    let invoice = it.it.issue().await;
    let says = |emails: Emails| {
        let next = emails.next.unwrap();
        (next.subject, next.text)
    };
    let receipt = it.receive(Uuid::now_v7(), &invoice, "100.00").await;
    let (_, text) = says(it.emails(invoice.id).await);
    assert!(
        text.contains("Total: 129,17 €. Falta pagar 29,17 €."),
        "{text}"
    );
    let (subject, text) = says(it.receipt_emails(receipt.id).await);
    assert_eq!(subject, "[Teste] Recibo RG R/1, de Empresa de Exemplo");
    assert!(
        text.contains(
            "Em anexo, o recibo RG R/1, de Empresa de Exemplo, NIF 599999993. Recebemos 100,00 €."
        ),
        "{text}"
    );
    it.receive(Uuid::now_v7(), &invoice, "29.17").await;
    let (_, text) = says(it.emails(invoice.id).await);
    assert!(
        text.contains("Total: 129,17 €. Não falta pagar nada."),
        "{text}"
    );

    let series = company.add_series(&mut it.it.app, "FR", "F").await;
    let draft = company.draft(&mut it.it.app).await;
    let paid = format!(
        "update drafts set series_id = '{series}' where id = '{draft}';
         insert into draft_payments select company_id, id, 1, 'NU', 129.17 from drafts where id = '{draft}'"
    );
    company.run(&mut it.it.app, &paid).await.unwrap();
    let paid = it.it.try_issue(draft).await.unwrap();
    let (subject, text) = says(it.emails(paid.id).await);
    assert_eq!(
        subject,
        "[Teste] Fatura-recibo FR F/1, de Empresa de Exemplo"
    );
    assert!(
        text.contains("a fatura-recibo FR F/1, de Empresa de Exemplo, NIF 599999993. Total: 129,17 €, já pago."),
        "{text}"
    );

    let series = company.add_series(&mut it.it.app, "NC", "N").await;
    let invoice = it.it.issue().await;
    let note = company
        .note(&mut it.it.app, series, invoice.id, &[(1, "1.50", "10.01")])
        .await;
    let note = it.it.try_issue(note).await.unwrap();
    let (subject, text) = says(it.emails(note.id).await);
    assert_eq!(
        subject,
        "[Teste] Nota de crédito NC N/1, de Empresa de Exemplo"
    );
    // Ofício-Circulado n.º 25131/2026, example 2.
    assert!(
        text.contains("com estas palavras: Confirmamos a receção da nota de crédito NC N/1."),
        "{text}"
    );
    assert!(text.contains("NIF 599999993. Creditámos-lhe "), "{text}");
    for wrong in ["Total", "por pagar", "dúvida"] {
        assert!(!text.contains(wrong), "{text}");
    }
}

/// RGPD, article 33. Whoever got it by mistake is someone else, and only their address can go away.
#[tokio::test]
async fn a_mistake_keeps_its_address_until_its_day() {
    let mut it = sender().await;
    let company = it.it.company.clone();
    let issuer = Arc::clone(&it.it.issuer);
    let document = it.it.issue().await;
    let sent = it.send(document.id).await;
    let mark = |session| issuer.mark_email_mistake(company.id, session, sent.id, 0);
    let erase = |session, early| issuer.erase_sent_address(company.id, session, sent.id, early);
    // Only administrators, also when there is nothing.
    for error in [
        mark(&company.ana).await.unwrap_err(),
        erase(&company.ana, true).await.unwrap_err(),
    ] {
        assert!(matches!(error, IssueError::NotAllowed), "{error:?}");
    }
    let nothing = issuer.mark_email_mistake(company.id, &company.chefe, Uuid::new_v4(), 0);
    assert!(matches!(nothing.await.unwrap_err(), IssueError::NotFound));
    let nothing = issuer.erase_sent_address(company.id, &company.chefe, Uuid::new_v4(), true);
    assert!(matches!(nothing.await.unwrap_err(), IssueError::NotFound));
    // Of what wasn't a mistake, not even if they say that they know it.
    let error = erase(&company.chefe, true).await.unwrap_err();
    assert!(
        matches!(&error, IssueError::NotAMistake(until) if *until == sent.erase_from),
        "{error:?}"
    );

    let marked = mark(&company.chefe).await.unwrap();
    let mistake = marked.mistake.clone().unwrap();
    assert_eq!(
        (mistake.user_code.as_str(), &marked.erased),
        ("chefe", &None)
    );
    let in_three_years =
        "select ((now() at time zone 'Europe/Lisbon')::date + interval '3 years')::date::text";
    let day: String = company.get(&mut it.it.app, in_three_years).await;
    assert_eq!(marked.erase_from, day);
    assert_eq!(marked.to.as_deref(), Some(COMPANY));
    // The first time is what counts.
    assert_eq!(mark(&company.chefe).await.unwrap(), marked);

    let error = erase(&company.chefe, false).await.unwrap_err();
    assert!(
        matches!(&error, IssueError::TooSoonToErase(until) if *until == day),
        "{error:?}"
    );
    // Not the day before, either.
    let aged = |time: &str| {
        format!(
            "update sent_emails set mistake_at = mistake_at - interval '{time}' where id = '{}'",
            sent.id
        )
    };
    it.it.tamper(&aged("3 years -1 day")).await;
    let error = erase(&company.chefe, false).await.unwrap_err();
    assert!(matches!(error, IssueError::TooSoonToErase(_)), "{error:?}");
    // From its day on, nobody has to say anything.
    it.it.tamper(&aged("1 day")).await;
    let erased = erase(&company.chefe, false).await.unwrap();
    assert_eq!(erased.to, None);
    let (who, _) = erased.erased.clone().unwrap();
    assert_eq!(who, "chefe");
    assert_eq!(erase(&company.chefe, false).await.unwrap(), erased);
    // The rest stays, and the original is still out.
    assert_eq!(
        (erased.outcome, erased.at, erased.is_original),
        (sent.outcome, sent.at, true)
    );
    assert!(!it.prints_the_original(document.id).await);
    // Before its day, if they say that they know it.
    let sent = it.send(document.id).await;
    let marked = issuer.mark_email_mistake(company.id, &company.chefe, sent.id, 0);
    marked.await.unwrap();
    let erased = issuer.erase_sent_address(company.id, &company.chefe, sent.id, true);
    assert_eq!(erased.await.unwrap().to, None);
    let log = "audit_log where user_code = 'chefe'
        and action in ('marked an email as a mistake', 'erased the address of an email')";
    assert_eq!(it.count(log).await, 4);
    let addresses = format!("audit_log where details::text like '%{COMPANY}%'");
    assert_eq!(it.count(&addresses).await, 0);
}

#[tokio::test]
async fn whoever_marked_the_wrong_one_can_say_that_it_was_right() {
    let mut it = sender().await;
    let company = it.it.company.clone();
    let issuer = Arc::clone(&it.it.issuer);
    let document = it.it.issue().await;
    let sent = it.send(document.id).await;
    assert_eq!(sent.marks, []);
    let mark = |seen| issuer.mark_email_mistake(company.id, &company.chefe, sent.id, seen);
    let take_back =
        |session, seen| issuer.take_back_email_mistake(company.id, session, sent.id, seen);
    let erase = |early| issuer.erase_sent_address(company.id, &company.chefe, sent.id, early);
    // With nothing to take back, nothing changes.
    assert_eq!(take_back(&company.chefe, 0).await.unwrap(), sent);
    let marked = mark(0).await.unwrap();
    assert!(it.emails(document.id).await.next.unwrap().is_new_address);
    let error = take_back(&company.ana, 1).await.unwrap_err();
    assert!(matches!(error, IssueError::NotAllowed), "{error:?}");
    let nothing = issuer.take_back_email_mistake(company.id, &company.chefe, Uuid::new_v4(), 0);
    assert!(matches!(nothing.await.unwrap_err(), IssueError::NotFound));

    let right = take_back(&company.chefe, 1).await.unwrap();
    let said = |it: &SentEmail| {
        let marks = it.marks.iter();
        marks
            .map(|it| (it.is_mistake, it.user_code.clone()))
            .collect::<Vec<_>>()
    };
    let chefe = |is_mistake| (is_mistake, "chefe".to_string());
    assert_eq!(said(&marked), [chefe(true)]);
    assert_eq!(said(&right), [chefe(true), chefe(false)]);
    let as_before = SentEmail {
        marks: Vec::new(),
        ..right.clone()
    };
    assert_eq!(as_before, sent);
    assert!(!it.emails(document.id).await.next.unwrap().is_new_address);
    let error = erase(true).await.unwrap_err();
    assert!(
        matches!(&error, IssueError::NotAMistake(until) if *until == sent.erase_from),
        "{error:?}"
    );
    // Asking again, because the answer got lost.
    assert_eq!(take_back(&company.chefe, 1).await.unwrap(), right);

    // Marked again, with a date of its own.
    let error = mark(0).await.unwrap_err();
    assert!(matches!(error, IssueError::MarkedMeanwhile), "{error:?}");
    let again = mark(2).await.unwrap();
    assert_eq!(said(&again), [chefe(true), chefe(false), chefe(true)]);
    assert_eq!(again.erase_from, marked.erase_from);
    // That lost answer doesn't undo what someone said since then.
    let error = take_back(&company.chefe, 1).await.unwrap_err();
    assert!(matches!(error, IssueError::MarkedMeanwhile), "{error:?}");
    assert_eq!(it.emails(document.id).await.sent, [again]);
    // Nobody does it without a word, nor changes anything else with it.
    let quietly = "update sent_emails set mistake_by = null, mistake_at = null, marks = marks + 1";
    let refused = company.run(&mut it.it.app, quietly).await.unwrap_err();
    assert!(common::message(refused).contains("permission denied"));
    let mut owner = it.it.server.connect(OWNER).await;
    for more in [
        format!("{quietly}, is_original = false"),
        "update sent_emails set mistake_by = null, mistake_at = null, marks = 1".into(),
        "update sent_emails set marks = marks + 2".into(),
    ] {
        let refused = company.run(&mut owner, &more).await.unwrap_err();
        assert!(
            common::message(refused).contains("doesn't change"),
            "{more}"
        );
    }
    // Without the address, nobody knows any longer.
    let erased = erase(true).await.unwrap();
    let error = take_back(&company.chefe, 3).await.unwrap_err();
    assert!(matches!(error, IssueError::AddressErased), "{error:?}");
    let refused = company.run(&mut owner, quietly).await.unwrap_err();
    assert!(common::message(refused).contains("doesn't change"));
    assert_eq!(it.emails(document.id).await.sent, [erased]);
}

#[tokio::test]
async fn an_address_is_not_erased_while_someone_says_that_it_was_right() {
    let mut it = sender().await;
    let company = it.it.company.clone();
    let issuer = Arc::clone(&it.it.issuer);
    let document = it.it.issue().await;
    let sent = it.send(document.id).await;
    let marked = issuer.mark_email_mistake(company.id, &company.chefe, sent.id, 0);
    marked.await.unwrap();
    let mut admin = it.it.server.connect(ADMIN).await;
    let right = "begin; update sent_emails set mistake_by = null, mistake_at = null, marks = 2";
    admin.execute(right).await.unwrap();
    let erasing = tokio::spawn({
        let (company, issuer) = (company.clone(), Arc::clone(&issuer));
        async move {
            let erasing = issuer.erase_sent_address(company.id, &company.chefe, sent.id, true);
            erasing.await
        }
    });
    let waits = "select exists (
        select from pg_stat_activity where pg_backend_pid() = any(pg_blocking_pids(pid)))";
    for tries in 0.. {
        let again = "select pg_stat_clear_snapshot()";
        admin.execute(again).await.unwrap();
        let waits = sqlx::query_scalar(waits).fetch_one(&mut admin);
        if waits.await.unwrap() {
            break;
        }
        assert!(tries < 1000, "nobody waits");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    admin.execute("commit").await.unwrap();
    let error = erasing.await.unwrap().unwrap_err();
    assert!(
        matches!(&error, IssueError::NotAMistake(until) if *until == sent.erase_from),
        "{error:?}"
    );

    // At the same time, neither has to ask again.
    for _ in 0..8 {
        let sent = it.send(document.id).await;
        let marked = issuer.mark_email_mistake(company.id, &company.chefe, sent.id, 0);
        marked.await.unwrap();
        let (erased, right) = tokio::join!(
            issuer.erase_sent_address(company.id, &company.chefe, sent.id, true),
            issuer.take_back_email_mistake(company.id, &company.chefe, sent.id, 1),
        );
        assert!(
            matches!(
                (&erased, &right),
                (Ok(_), Err(IssueError::AddressErased)) | (Err(IssueError::NotAMistake(_)), Ok(_))
            ),
            "{erased:?} {right:?}"
        );
    }
}

/// Decreto-Lei n.º 28/2019, article 19(1), and RGPD, articles 5(1)(e) and 17(3). The address goes with the document that went
/// there, and no longer.
#[tokio::test]
async fn an_address_goes_ten_years_after_its_document() {
    let mut it = sender().await;
    let company = it.it.company.clone();
    let issuer = Arc::clone(&it.it.issuer);
    let document = it.it.issue().await;
    let receipt = it.receive(Uuid::now_v7(), &document, "10.00").await;
    it.send(document.id).await;
    let seen = it.receipt_emails(receipt.id).await.fingerprint;
    let sent = issuer.send_receipt(&it.program, Some(&*it.post), it.request(receipt.id, &seen));
    sent.await.unwrap();
    let year: i32 = document.date[..4].parse().unwrap();
    let this = "select extract(year from now() at time zone 'Europe/Lisbon')::integer";
    let this: i32 = company.get(&mut it.it.app, this).await;
    for emails in [
        it.emails(document.id).await,
        it.receipt_emails(receipt.id).await,
    ] {
        let sent = &emails.sent[0];
        assert_eq!(sent.erase_from, format!("{}-01-01", year + 11));
        assert_eq!(sent.erased, None);
        let erase = || issuer.erase_sent_address(company.id, &company.chefe, sent.id, true);
        let is_of = |date: String| {
            let id = sent.id;
            format!("update sent_emails set document_date = '{date}' where id = '{id}'")
        };
        // Its ten years end with this one.
        it.it.tamper(&is_of(format!("{}-01-01", this - 10))).await;
        let until = format!("{}-01-01", this + 1);
        let error = erase().await.unwrap_err();
        assert!(
            matches!(&error, IssueError::NotAMistake(day) if *day == until),
            "{error:?}"
        );
        // The database keeps it too, whoever asks.
        let mut owner = it.it.server.connect(OWNER).await;
        let gone = format!(
            "update sent_emails set email = null, erased_by = 'chefe', erased_at = now() where id = '{}'",
            sent.id
        );
        let refused = company.run(&mut owner, &gone).await.unwrap_err();
        assert!(common::message(refused).contains("doesn't change"));
        // The last day of the year before.
        it.it.tamper(&is_of(format!("{}-12-31", this - 11))).await;
        let erased = erase().await.unwrap();
        assert_eq!((erased.to, erased.mistake), (None, None));
        assert_eq!(erased.erased.unwrap().0, "chefe");
        assert_eq!(erased.outcome, EmailOutcome::Accepted);
    }
}

/// Whoever reaches the table, with any account of the program, can't make up what happened.
#[tokio::test]
async fn nobody_rewrites_what_was_sent() {
    let mut it = sender().await;
    let company = it.it.company.clone();
    let document = it.it.issue().await;
    it.next(How::Refuses(RefusedBecause::Later));
    let sent = it.send(document.id).await;
    let mut owner = it.it.server.connect(OWNER).await;
    for change in [
        "outcome = 'accepted', because = null, detail = null",
        "outcome = null, because = null, detail = null",
        "detail = 'outra'",
        "email = 'outro@cliente.example'",
        "email = null, erased_by = 'chefe', erased_at = now()",
        "is_original = false",
        "is_test = false",
        "at = now()",
        "user_code = 'chefe'",
        "revision = 2",
        "document_date = '2000-01-01'",
        "mistake_by = 'chefe', mistake_at = now(), marks = 1, user_code = 'chefe'",
    ] {
        let change = format!("update sent_emails set {change} where id = '{}'", sent.id);
        let refused = company.run(&mut owner, &change).await.unwrap_err();
        assert!(
            common::message(refused).contains("doesn't change"),
            "{change}"
        );
    }
    let delete = "delete from sent_emails";
    assert!(company.run(&mut owner, delete).await.is_err());
    // The application doesn't even choose these.
    for column in [
        "is_original",
        "is_test",
        "user_code",
        "at",
        "outcome",
        "mistake_by",
        "erased_by",
    ] {
        let insert = format!(
            "insert into sent_emails (company_id, id, document_id, customer_id, revision, email, {column})
                 select company_id, gen_random_uuid(), document_id, customer_id, revision, email, {column}
                 from sent_emails"
        );
        let refused = company.run(&mut it.it.app, &insert).await.unwrap_err();
        assert!(
            common::message(refused).contains("permission denied"),
            "{column}"
        );
    }
}

/// Nothing goes by itself, and the program says what it can't know any more.
#[tokio::test]
async fn a_copy_that_was_put_back_sends_nothing() {
    let mut it = sender().await;
    let company = it.it.company.clone();
    let document = it.it.issue().await;
    let sent = it.it.issue().await;
    it.send(sent.id).await;
    let going = it.it.issue().await;
    it.next(How::Waits(Arc::default()));
    let id = Uuid::new_v4();
    let sending = it.start(going.id, id).await;
    sending.abort();
    let before = it.got().len();
    let restored = "insert into restorations (company_id, number, done_by, series)
        values (current_company(), 1, 'chefe', '[]')";
    it.it.as_owner(restored).await;
    it.later(id, "1 minute").await;
    let emails = it.emails(document.id).await;
    // Nobody sent it, as far as this copy knows.
    assert!(emails.may_have_been_sent && emails.sent.is_empty());
    let both = [
        EmailProblem::CompanyEmailFromACopy,
        EmailProblem::EmailFromACopy,
    ];
    assert_eq!(emails.problems, both);
    assert_eq!(
        it.emails(going.id).await.sent[0].outcome,
        EmailOutcome::Unknown
    );
    // Until someone says that each one is still right.
    it.company_email(Some(COMPANY)).await;
    it.customer_email(Some(1), CUSTOMER, EmailAnswer::Word)
        .await;
    let emails = it.emails(document.id).await;
    assert!(emails.next.is_some() && emails.may_have_been_sent);
    assert_eq!(it.got().len(), before);
    // What came later isn't in doubt.
    let mut admin = it.it.server.connect(ADMIN).await;
    let earlier = "set session_replication_role = replica; set role open_fatura_owner";
    admin.execute(earlier).await.unwrap();
    let earlier = "update restorations set at = at - interval '1 hour'";
    company.run(&mut admin, earlier).await.unwrap();
    let new = it.it.issue().await;
    assert!(!it.emails(new.id).await.may_have_been_sent);
}

/// The screen of a document asks for it each time, and the table grows with each message.
#[tokio::test]
async fn an_email_does_not_read_all_the_others() {
    let mut it = sender().await;
    let company = it.it.company.clone();
    let document = it.it.issue().await;
    let sent = it.send(document.id).await;
    let mut admin = it.it.server.connect(ADMIN).await;
    let many = format!(
        "insert into sent_emails select (jsonb_populate_record(e, jsonb_build_object(
                 'id', gen_random_uuid(), 'document_id', gen_random_uuid(), 'customer_id', gen_random_uuid()))).*
             from sent_emails e, generate_series(1, 5000) where e.id = '{}'",
        sent.id
    );
    admin
        .execute("set session_replication_role = replica")
        .await
        .unwrap();
    company.run(&mut admin, &many).await.unwrap();
    // A long log, and only some mistakes in it.
    let marks = "insert into audit_log (company_id, user_code, action, details)
        select company_id, 'chefe', case when n <= 20 then 'marked an email as a mistake' else 'changed' end,
            jsonb_build_object('email_id', id)
        from (select *, row_number() over (order by id = $id$ID$id$ desc) as n from sent_emails) e";
    let marks = marks.replace("ID", &sent.id.to_string());
    company.run(&mut admin, &marks).await.unwrap();
    admin.execute("vacuum analyze").await.unwrap();
    admin.execute(common::TELL_WHAT_IT_READ).await.unwrap();
    let pool = it.it.server.pool_of(APP, 1).await;
    let before = it.it.rows_read_by(&pool).await;
    let keys = open_fatura_servidor::Keys::from([(1, it.it.signing.key())]);
    let issuer = Issuer::new(
        pool.clone(),
        keys,
        it.it.signing.program(),
        common::producer(),
    );
    let issuer = issuer.await.unwrap();
    let emails = issuer.document_emails(Some(&*it.post), it.of(document.id));
    let emails = emails.await.unwrap();
    assert_eq!((emails.sent.len(), emails.sent[0].marks.len()), (1, 1));
    let rows = it.it.rows_read_by(&pool).await - before;
    assert!((1..1000).contains(&rows), "{rows} rows");
}

#[tokio::test]
async fn a_receipt_and_an_invoice_with_the_same_identifier_are_apart() {
    let mut it = sender().await;
    let invoice = it.it.issue().await;
    let receipt = it.receive(invoice.id, &invoice, "10.00").await;
    assert_eq!(receipt.id, invoice.id);
    it.send(invoice.id).await;
    let emails = it.receipt_emails(receipt.id).await;
    assert!(emails.sent.is_empty() && emails.next.unwrap().is_original);
    let seen = it.receipt_emails(receipt.id).await.fingerprint;
    let request = it.request(receipt.id, &seen);
    let issuer = &it.it.issuer;
    let sent = issuer.send_receipt(&it.program, Some(&*it.post), request);
    let sent = sent.await.unwrap().sent;
    assert!(sent.len() == 1 && sent[0].is_original);
    assert_eq!(it.emails(invoice.id).await.sent.len(), 1);
    let printed = issuer.print_receipt(&it.program, it.of(receipt.id)).await;
    assert!(!printed.unwrap().is_original);
    // One can't be asked for as if it were the other.
    let error = it
        .it
        .issuer
        .receipt_emails(Some(&*it.post), it.of(Uuid::new_v4()));
    assert!(matches!(error.await.unwrap_err(), IssueError::NotFound));
}
