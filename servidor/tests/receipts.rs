// SPDX-License-Identifier: AGPL-3.0-or-later
//! Receipts: what was received for invoices and debit notes, with what the customer withheld.
#![allow(clippy::unwrap_used)]

#[path = "receipts/asking.rs"]
mod asking;
mod common;
#[path = "receipts/reading.rs"]
mod reading;
#[path = "receipts/withholding.rs"]
mod withholding;

use common::{
    ADMIN, APP, CHECKS, IssueAsSeen, OWNER, Setup, Signing, TELL_WHAT_IT_READ, issuer, message,
    setup,
};
use open_fatura_motor::saft::SaftError;
use open_fatura_motor::{Decimal, parse_decimal, to_cents};
use open_fatura_servidor::{
    CancelReceiptRequest, Checker, Document, DocumentWarning as Warning, ExportRequest,
    InvoiceAfter, IssueError, IssuedReceipt, Issuer, Keys, Owed, Period, Producer, Receipt,
    ReceiptCancellation, ReceiptContent, ReceiptContentLine, ReceiptContentPayment, ReceiptError,
    ReceiptProblem, ReceiptProblemCode as Code, ReceiptRequest, ReceiptWarning, ReceiptWithholding,
    Session, SigningProgram, registered_keys,
};
use open_fatura_servidor_protocol::signing::SignRequest;
use sha2::{Digest, Sha256};
use sqlx::{AssertSqlSafe, Executor};
use std::process::Command;
use std::sync::Arc;
use tokio::task::JoinSet;
use uuid::Uuid;

const TOTAL: &str = "129.17";
const TODAY: &str = "(statement_timestamp() at time zone 'Europe/Lisbon')::date";

struct Receipts {
    it: Setup,
    series: Uuid,
    today: String,
}

async fn receipts() -> Receipts {
    let mut it = setup().await;
    let series = it.company.add_series(&mut it.app, "RG", "R").await;
    let today = format!("select {TODAY}::text");
    let today = it.company.get(&mut it.app, &today).await;
    Receipts { it, series, today }
}

fn invalid(result: Result<IssuedReceipt, ReceiptError>) -> Vec<ReceiptProblem> {
    match result {
        Err(ReceiptError::Invalid(problems)) => problems,
        other => panic!("{other:?}"),
    }
}

fn codes(result: Result<IssuedReceipt, ReceiptError>) -> Vec<(Code, &'static str, Option<u16>)> {
    let problems = invalid(result).into_iter();
    problems.map(|it| (it.code, it.field, it.line)).collect()
}

fn withheld(document: Uuid, amount: &str) -> ReceiptWithholding {
    ReceiptWithholding {
        document_id: document,
        kind: "IRS".into(),
        description: "Artigo 101.º do Código do IRS".into(),
        amount: amount.into(),
    }
}

/// The customer kept this part of what the first line settles.
fn withhold(mut content: ReceiptContent, amount: &str) -> ReceiptContent {
    let line = &mut content.lines[0];
    let [settled, kept] = [&line.received, amount].map(open_fatura_motor::parse_decimal);
    line.received = (settled.unwrap() - kept.unwrap()).to_string();
    content
        .withholdings
        .push(withheld(line.document_id, amount));
    content
}

impl Receipts {
    /// All paid by bank transfer, today.
    fn content(&self, lines: &[(&Document, &str)]) -> ReceiptContent {
        let sum: open_fatura_motor::Decimal = lines
            .iter()
            .filter_map(|(_, amount)| open_fatura_motor::parse_decimal(amount))
            .sum();
        ReceiptContent {
            series_id: self.series,
            date: Some(self.today.clone()),
            lines: lines
                .iter()
                .map(|(document, amount)| ReceiptContentLine {
                    document_id: document.id,
                    received: (*amount).to_string(),
                })
                .collect(),
            payments: vec![self.payment(&sum.to_string())],
            withholdings: Vec::new(),
            waives_withholding: false,
        }
    }

    fn payment(&self, amount: &str) -> ReceiptContentPayment {
        ReceiptContentPayment {
            mechanism: "TB".into(),
            amount: Some(amount.into()),
            date: self.today.clone(),
        }
    }

    fn request<'a>(&'a self, receipt: Uuid, content: &'a ReceiptContent) -> ReceiptRequest<'a> {
        ReceiptRequest {
            company: self.it.company.id,
            session: &self.it.company.ana,
            receipt,
            content,
            seen: None,
            confirmed: &[],
        }
    }

    /// Asks before, and what it says is always what happens.
    async fn issue(&self, content: &ReceiptContent) -> Result<IssuedReceipt, ReceiptError> {
        let id = Uuid::now_v7();
        let (company, issuer) = (&self.it.company, &self.it.issuer);
        let checked = issuer.check_receipt(company.id, &company.ana, id, content);
        let checked = checked.await;
        let request = ReceiptRequest {
            seen: Some(checked.as_ref().map_or("", |it| &it.fingerprint)),
            ..self.request(id, content)
        };
        let result = issuer.issue_receipt(request).await;
        match (checked, &result) {
            (Ok(check), Ok(issued)) => {
                assert_eq!((check.problems, check.to_confirm), (vec![], vec![]));
                assert_eq!(check.date.as_ref(), Some(&issued.receipt.date));
                assert_eq!(check.totals.unwrap().total, issued.receipt.total);
                let settled = check.lines.iter().map(|it| it.settled.as_ref());
                assert!(settled.eq(issued.receipt.lines.iter().map(|it| Some(&it.amount))));
                assert!(check.lines.iter().all(|it| it.outstanding_after.is_some()));
            }
            (Ok(check), Err(ReceiptError::Invalid(problems))) => {
                assert_eq!(&check.problems, problems);
            }
            (Ok(check), Err(ReceiptError::NeedsConfirmation { warnings, repeated })) => {
                assert_eq!(check.problems, []);
                assert_eq!((&check.to_confirm, &check.repeated), (warnings, repeated));
            }
            (checked, result) => assert_eq!(
                format!("{:?}", checked.unwrap_err()),
                format!("{:?}", result.as_ref().unwrap_err())
            ),
        }
        result
    }

    /// As if a key that never existed had signed it.
    async fn sign_with_nothing(&mut self, receipt: &mut Receipt) {
        receipt.signature = "A".repeat(172);
        receipt.key_version = 9;
        self.forge(receipt).await;
    }

    /// Without asking first.
    async fn receive_again(
        &self,
        document: &Document,
        amount: &str,
    ) -> Result<IssuedReceipt, ReceiptError> {
        let content = self.content(&[(document, amount)]);
        let request = self.request(Uuid::now_v7(), &content);
        self.it.issuer.issue_as_seen(request).await
    }

    async fn receive(&self, document: &Document, amount: &str) -> Receipt {
        let content = self.content(&[(document, amount)]);
        let id = Uuid::now_v7();
        let request = ReceiptRequest {
            confirmed: &[ReceiptWarning::RepeatedReceipt, ReceiptWarning::ClockBehind],
            ..self.request(id, &content)
        };
        self.it.issuer.issue_as_seen(request).await.unwrap().receipt
    }

    fn cancel_request<'a>(
        &'a self,
        receipt: Uuid,
        session: &'a Session,
    ) -> CancelReceiptRequest<'a> {
        CancelReceiptRequest {
            company: self.it.company.id,
            session,
            receipt,
            reason: "Valor errado",
            original_printed: false,
            original_recovered: false,
            confirmed: &[],
        }
    }

    async fn cancel(&self, receipt: &Receipt) -> Result<ReceiptCancellation, IssueError> {
        let request = self.cancel_request(receipt.id, &self.it.company.chefe);
        self.it.issuer.cancel_receipt(request).await
    }

    /// What was credited and settled, what is outstanding and what there is to give back.
    async fn balance(&mut self, document: &Document) -> String {
        let sql = format!(
            "select concat_ws(' ', credited, settled, outstanding, to_return)
             from document_balance('{}')",
            document.id
        );
        self.it.company.get(&mut self.it.app, &sql).await
    }

    async fn count(&mut self, what: &str) -> i64 {
        let sql = format!("select count(*) from {what}");
        self.it.company.get(&mut self.it.app, &sql).await
    }

    /// Changes the database without any protection, in one place or more.
    async fn tamper(&self, sql: &str) {
        let mut admin = self.it.server.connect(ADMIN).await;
        let off = "set session_replication_role = replica";
        admin.execute(off).await.unwrap();
        let result = admin.execute(AssertSqlSafe(sql.to_string())).await;
        assert!(result.unwrap().rows_affected() > 0, "{sql}");
    }

    /// The same as [`Self::forge`], by someone who also has the private key.
    async fn sign_again(&self, receipt: &mut Receipt, previous: Option<&Receipt>) {
        let signer = self.it.signing.signer();
        let request = SignRequest {
            date: receipt.date.clone(),
            system_entry_date: receipt.system_entry_date.clone(),
            number: receipt.document_number.clone(),
            gross: receipt.total.clone(),
            previous_signature: previous.map(|it| it.signature.clone()),
        };
        receipt.signature = signer.sign(&request).unwrap();
        self.forge(receipt).await;
    }

    /// Changes a receipt with its hash, here and in the log, as someone who knows this code and can write in
    /// the database without protections would.
    async fn forge(&self, receipt: &mut Receipt) {
        receipt.content_hash = String::new();
        let hash = Sha256::digest(serde_json::to_vec(receipt).unwrap());
        receipt.content_hash = hash.iter().map(|byte| format!("{byte:02x}")).collect();
        let Receipt {
            id,
            saved_at,
            total,
            signature,
            key_version,
            content_hash,
            ..
        } = receipt;
        let (line, payment) = (&receipt.lines[0].amount, &receipt.payments[0].amount);
        self.tamper(&format!(
            "update receipts set total = {total}, saved_at = to_timestamp({saved_at}),
                 signature = '{signature}', key_version = {key_version},
                 content_hash = '\\x{content_hash}' where id = '{id}';
             update receipt_lines set amount = {line} where receipt_id = '{id}';
             update receipt_payments set amount = {payment} where receipt_id = '{id}';
             update audit_log set details = details || '{{\"content_hash\": \"{content_hash}\"}}'
                 where document_id = '{id}' and action = 'issued a receipt'"
        ))
        .await;
    }

    /// A note that corrects only the VAT of these lines of the invoice, to this rate.
    async fn correct_vat(
        &mut self,
        series: Uuid,
        invoice: &Document,
        lines: &[(u16, &str, &str)],
    ) -> Document {
        let draft = self.vat_draft(series, invoice, lines).await;
        self.issue_note(draft).await.unwrap()
    }

    async fn vat_draft(
        &mut self,
        series: Uuid,
        invoice: &Document,
        lines: &[(u16, &str, &str)],
    ) -> Uuid {
        let (id, draft) = (self.it.company.id, Uuid::now_v7());
        let mut sql = format!(
            "insert into drafts (company_id, id, series_id, corrects_document_id, correction_reason)
                 values ('{id}', '{draft}', '{series}', '{}', 'Taxa errada');",
            invoice.id
        );
        for (number, (line, category, percent)) in (1..).zip(lines) {
            sql += &format!(
                "insert into draft_lines (company_id, draft_id, line_number, corrects_line,
                         corrects_vat, vat_category, vat_percent, exemption_code)
                     values ('{id}', '{draft}', {number}, {line}, true, '{category}', {percent},
                         case when {percent} = 0 then 'M07' end);"
            );
        }
        let company = self.it.company.clone();
        company.run(&mut self.it.app, &sql).await.unwrap();
        draft
    }

    /// What is asked of each line, with all of the notes and without each of them. It has to be what reading all of the notes
    /// says, as before `0037_fast_notes.sql`. Gives how many it asked.
    async fn asks_as_before(&mut self, invoice: Uuid) -> i64 {
        let compare = format!(
            "select array[count(*), count(*) filter (
                 where (now.returned, now.net) is distinct from (old.returned, old.net)
                     or tax_now is distinct from tax_old
             )] from document_lines o
                 cross join (select id from active_notes('{invoice}') union all select null) x(without)
                 cross join lateral credited_line('{invoice}', o.line_number, without) now
                 cross join lateral (
                     select coalesce(sum(l.quantity) filter (where l.units_returned), 0) as returned,
                         coalesce(sum(line_net(l)), 0) as net
                     from active_notes('{invoice}') n
                         join document_lines l on l.company_id = current_company() and l.document_id = n.id
                     where is_credit_note(n.document_number) and n.id is distinct from without
                         and l.corrects_document_id = '{invoice}' and l.corrects_line = o.line_number
                 ) old
                 cross join lateral current_tax('{invoice}', o.line_number, without) tax_now
                 cross join lateral (
                     with corrections as (
                         select c.document_number, (c.line).* from active_vat_corrections('{invoice}', without) c
                         where (c.line).corrects_line = o.line_number
                     )
                     select t.vat_category, t.vat_percent, t.exemption_code, t.exemption_mention from (
                         select 1 as priority, c.vat_category, c.vat_percent, c.exemption_code, c.exemption_mention
                         from corrections c
                         where not exists (
                             select from corrections later where c.document_number = any(later.corrects_after)
                         )
                         union all
                         select 2, o.vat_category, o.vat_percent, o.exemption_code, o.exemption_mention
                     ) t order by t.priority limit 1
                 ) tax_old
             where o.company_id = current_company() and o.document_id = '{invoice}'"
        );
        let found: Vec<i64> = self.it.company.get(&mut self.it.app, &compare).await;
        assert_eq!(found[1], 0, "{found:?}");
        found[0]
    }

    /// `None` if its check finds something wrong.
    async fn issue_if_right(&self, draft: Uuid) -> Option<Document> {
        let company = &self.it.company;
        let check = self.it.issuer.check_draft(company.id, &company.ana, draft);
        let is_right = check.await.unwrap().problems.is_empty();
        if is_right {
            Some(self.issue_note(draft).await.unwrap())
        } else {
            None
        }
    }

    /// Issues a note. What its check said that the invoice would have is what anyone reads afterwards.
    async fn issue_note(&self, draft: Uuid) -> Result<Document, IssueError> {
        let company = &self.it.company;
        let check = self.it.issuer.check_draft(company.id, &company.ana, draft);
        let check = check.await.unwrap();
        let note = self.it.try_issue(draft).await?;
        let invoice = check.draft.shown.corrects.unwrap().id;
        let after = self.it.invoice_as_read(invoice).await;
        assert_eq!(check.invoice_after, Some(after), "{}", note.document_number);
        Ok(note)
    }

    /// An invoice with both lines at 6%: 15.02 and 90.00, without VAT.
    async fn at_reduced_rate(&mut self) -> Document {
        let company = self.it.company.clone();
        let draft = company.draft(&mut self.it.app).await;
        let reduced = format!(
            "update draft_lines set vat_category = 'RED', vat_percent = 6 where draft_id = '{draft}'"
        );
        company.run(&mut self.it.app, &reduced).await.unwrap();
        self.it.try_issue(draft).await.unwrap()
    }

    /// An invoice with one line at 6%, that costs this without VAT.
    async fn sale_of(&mut self, price: &str) -> Document {
        let company = self.it.company.clone();
        let draft = company.draft(&mut self.it.app).await;
        let line = format!(
            "delete from draft_lines where draft_id = '{draft}' and line_number = 3;
             update draft_lines set quantity = 1, unit_price = {price}, vat_category = 'RED', vat_percent = 6
                 where draft_id = '{draft}'"
        );
        company.run(&mut self.it.app, &line).await.unwrap();
        self.it.try_issue(draft).await.unwrap()
    }

    /// The same sale, in an invoice-receipt. The customer paid it, less what they withheld.
    async fn paid_at_reduced_rate(&mut self, series: Uuid, withheld: Option<&str>) -> Document {
        let company = self.it.company.clone();
        let (id, draft) = (company.id, company.draft(&mut self.it.app).await);
        let mut paid = format!(
            "update draft_lines set vat_category = 'RED', vat_percent = 6 where draft_id = '{draft}';
             insert into draft_payments (company_id, draft_id, line_number, mechanism)
                 values ('{id}', '{draft}', 1, 'TB');"
        );
        if let Some(withheld) = withheld {
            paid += &format!(
                "insert into draft_withholdings
                         (company_id, draft_id, line_number, kind, description, amount)
                     values ('{id}', '{draft}', 1, 'IRS', 'Artigo 101.º do Código do IRS', {withheld});"
            );
        }
        paid += &format!("update drafts set series_id = '{series}' where id = '{draft}'");
        company.run(&mut self.it.app, &paid).await.unwrap();
        // It may ask if this is the same money as in one before.
        let check = self.it.issuer.check_draft(company.id, &company.ana, draft);
        let confirmed = check.await.unwrap().to_confirm;
        let issued = self.it.try_issue_confirming(draft, &confirmed).await;
        issued.unwrap()
    }

    async fn verify(&self) -> Vec<String> {
        self.it.checker.verify(self.it.company.id).await.unwrap()
    }

    /// A credit note of the first line, for 1.5 hours at this price.
    async fn credit(&mut self, invoice: &Document, price: &str) -> Result<Document, IssueError> {
        let known = "select id::text from series where kind = 'NC'
            union all select '' order by 1 desc limit 1";
        let known: String = self.it.company.get(&mut self.it.app, known).await;
        let series = match known.parse() {
            Ok(series) => series,
            Err(_) => {
                self.it
                    .company
                    .add_series(&mut self.it.app, "NC", "N")
                    .await
            }
        };
        let lines = [(1, "1.5", price)];
        let company = self.it.company.clone();
        let draft = company
            .note(&mut self.it.app, series, invoice.id, &lines)
            .await;
        self.issue_note(draft).await
    }
}

/// Código do IRS, article 101(8), and Portaria n.º 302/2016, annex I, 4.4.4.15.3 and 4.4.4.16. The invoice
/// is paid, although the customer kept a part.
#[tokio::test]
async fn what_was_withheld_also_settles_the_invoice() {
    let mut it = receipts().await;
    let invoice = it.it.issue().await;
    assert_eq!(it.balance(&invoice).await, "0.00 0.00 129.17 0.00");
    let content = ReceiptContent {
        payments: vec![it.payment("100"), it.payment("5.02")],
        waives_withholding: true,
        ..withhold(it.content(&[(&invoice, TOTAL)]), "24.15")
    };
    let IssuedReceipt {
        receipt,
        cancellation,
    } = it.issue(&content).await.unwrap();
    assert_eq!(cancellation, None);
    assert_eq!(receipt.document_number, "RG R/1");
    assert_eq!(receipt.atcud, "RGR000000-1");
    assert_eq!((receipt.number, receipt.total.as_str()), (1, TOTAL));
    assert_eq!((&receipt.date, &*receipt.user_code), (&it.today, "ana"));
    // As the invoice has them.
    assert_eq!(receipt.customer_id, invoice.customer_id);
    assert_eq!(receipt.customer_nif, invoice.customer_nif);
    assert_eq!(receipt.issuer_name, invoice.issuer_name);
    let [line] = &receipt.lines[..] else {
        panic!("{:?}", receipt.lines);
    };
    assert_eq!(line.document_number, "FT A/1");
    assert_eq!(line.document_date, invoice.date);
    // Always with cents, whatever the way they were written.
    let amounts: Vec<_> = receipt.payments.iter().map(|it| &*it.amount).collect();
    assert_eq!(amounts, ["100.00", "5.02"]);
    assert_eq!(receipt.withholdings, content.withholdings);
    assert!(receipt.waives_withholding);
    assert_eq!(it.balance(&invoice).await, "0.00 129.17 0.00 0.00");
    let log = "select user_code || ' ' || (details ->> 'content_hash') from audit_log
        where action = 'issued a receipt'";
    let logged: String = it.it.company.get(&mut it.it.app, log).await;
    assert_eq!(logged, format!("ana {}", receipt.content_hash));
    assert_eq!(it.verify().await, Vec::<String>::new());
}

/// Someone forgot it in the last receipt (docs/duvidas-at.md, 5.14).
#[tokio::test]
async fn a_receipt_can_have_only_what_was_withheld() {
    let mut it = receipts().await;
    let invoice = it.it.issue().await;
    it.receive(&invoice, "105.02").await;
    let content = ReceiptContent {
        payments: Vec::new(),
        ..withhold(it.content(&[(&invoice, "24.15")]), "24.15")
    };
    it.issue(&content).await.unwrap();
    assert_eq!(it.balance(&invoice).await, "0.00 129.17 0.00 0.00");
    // What there is to give back has it too, although only 105.02 came in. Whoever shows it has to say so
    // (docs/contrato.md).
    let company = it.it.company.clone();
    let notes = company.add_series(&mut it.it.app, "NC", "N").await;
    let all = [(1, "1.5", "10.01"), (2, "2", "45")];
    let draft = company.note(&mut it.it.app, notes, invoice.id, &all).await;
    it.issue_note(draft).await.unwrap();
    assert_eq!(it.balance(&invoice).await, "129.17 129.17 0.00 129.17");
}

#[tokio::test]
async fn nobody_receives_more_than_what_is_outstanding() {
    let mut it = receipts().await;
    let invoice = it.it.issue().await;
    let more = invalid(it.issue(&it.content(&[(&invoice, "129.18")])).await);
    assert_eq!(more[0].value.as_deref(), Some(TOTAL));
    it.receive(&invoice, "100").await;
    let more = invalid(it.issue(&it.content(&[(&invoice, "29.18")])).await);
    assert_eq!(
        more,
        [ReceiptProblem {
            code: Code::MoreThanOutstanding,
            field: "lines.received",
            line: Some(1),
            value: Some("29.17".into()),
        }]
    );
    assert_eq!(
        it.receive(&invoice, "29.17").await.document_number,
        "RG R/2"
    );
    let none = codes(it.issue(&it.content(&[(&invoice, "0.01")])).await);
    let expected = (Code::NothingOutstanding, "lines.document_id", Some(1));
    assert_eq!(none, [expected]);
    // 15.02 without VAT are 18.47 with it.
    let other = it.it.issue().await;
    it.credit(&other, "10.01").await.unwrap();
    assert_eq!(it.balance(&other).await, "18.47 0.00 110.70 0.00");
    let more = invalid(it.issue(&it.content(&[(&other, "110.71")])).await);
    assert_eq!(more[0].value.as_deref(), Some("110.70"));
    it.receive(&other, "110.70").await;
    assert_eq!(it.verify().await, Vec::<String>::new());
}

/// Someone gives something back after paying. The note is issued all the same, and what is outstanding is
/// never below zero.
#[tokio::test]
async fn a_paid_invoice_can_still_be_credited() {
    let mut it = receipts().await;
    let invoice = it.it.issue().await;
    let receipt = it.receive(&invoice, TOTAL).await;
    let note = it.credit(&invoice, "10.01").await.unwrap();
    assert_eq!(it.balance(&invoice).await, "18.47 129.17 0.00 18.47");
    let result = it.issue(&it.content(&[(&invoice, "0.01")])).await;
    assert_eq!(codes(result)[0].0, Code::NothingOutstanding);
    // The daily check doesn't take it for a mistake.
    assert_eq!(it.verify().await, Vec::<String>::new());
    // Without the note, or without the receipt, everything goes back.
    it.it
        .company
        .cancel(&it.it.issuer, note.id, "Engano")
        .await
        .unwrap();
    assert_eq!(it.balance(&invoice).await, "0.00 129.17 0.00 0.00");
    it.cancel(&receipt).await.unwrap();
    assert_eq!(it.balance(&invoice).await, "0.00 0.00 129.17 0.00");
}

#[tokio::test]
async fn one_receipt_settles_several_documents() {
    let mut it = receipts().await;
    let first = it.it.issue().await;
    let second = it.it.issue().await;
    // In any order.
    let content = it.content(&[(&second, "10"), (&first, TOTAL)]);
    let receipt = it.issue(&content).await.unwrap().receipt;
    assert_eq!(receipt.total, "139.17");
    let numbers: Vec<_> = receipt
        .lines
        .iter()
        .map(|it| &*it.document_number)
        .collect();
    assert_eq!(numbers, ["FT A/2", "FT A/1"]);
    assert_eq!(it.balance(&first).await, "0.00 129.17 0.00 0.00");
    assert_eq!(it.balance(&second).await, "0.00 10.00 119.17 0.00");
}

/// Everything at once, with its place.
#[tokio::test]
async fn says_all_that_is_wrong_and_uses_no_number() {
    let mut it = receipts().await;
    let invoice = it.it.issue().await;
    let other = it.it.issue().await;
    let right = it.content(&[(&invoice, "20")]);
    let day_after = format!("select ({TODAY} + 1)::text");
    let tomorrow: String = it.it.company.get(&mut it.it.app, &day_after).await;

    let content = ReceiptContent {
        lines: it
            .content(&[(&invoice, "0"), (&other, "1.005"), (&other, "-1")])
            .lines,
        payments: vec![ReceiptContentPayment {
            mechanism: "XX".into(),
            amount: Some("NaN".into()),
            date: "2026-02-30".into(),
        }],
        withholdings: vec![ReceiptWithholding {
            document_id: Uuid::now_v7(),
            kind: "IVA".into(),
            description: "\u{200b}".into(),
            amount: "0.00".into(),
        }],
        ..right.clone()
    };
    let expected = [
        (Code::Zero, "lines.received", Some(1)),
        (Code::TooPrecise, "lines.received", Some(2)),
        (Code::RepeatedDocument, "lines.document_id", Some(3)),
        (Code::Negative, "lines.received", Some(3)),
        (Code::Invalid, "payments.mechanism", Some(1)),
        (Code::Invalid, "payments.amount", Some(1)),
        (Code::Invalid, "payments.date", Some(1)),
        (Code::NotInReceipt, "withholdings.document_id", Some(1)),
        (Code::Invalid, "withholdings.kind", Some(1)),
        (Code::Required, "withholdings.description", Some(1)),
        (Code::Zero, "withholdings.amount", Some(1)),
    ];
    assert_eq!(codes(it.issue(&content).await), expected);

    let change = |change: fn(&mut ReceiptContent, &str)| {
        let mut content = right.clone();
        change(&mut content, &tomorrow);
        content
    };
    let long = |it: &mut ReceiptContent, letter: &str, times: usize| {
        it.payments[0].amount = Some("10".into());
        *it = withhold(it.clone(), "10");
        it.withholdings[0].description = letter.repeat(times);
    };
    for (content, code, field, line, value) in [
        (
            change(|it, _| it.lines.clear()),
            Code::Required,
            "lines",
            None,
            None,
        ),
        (
            change(|it, _| it.payments[0].amount = Some("19.99".into())),
            Code::DoesNotAddUp,
            "payments",
            None,
            Some("20.00"),
        ),
        (
            change(|it, tomorrow| it.payments[0].date = tomorrow.into()),
            Code::PaymentInFuture,
            "payments.date",
            Some(1),
            None,
        ),
        (
            change(|it, _| it.date = Some("2020-01-01".into())),
            Code::PaymentAfterReceipt,
            "payments.date",
            Some(1),
            None,
        ),
        (
            change(|it, _| it.date = Some("2020-01-01".into())),
            Code::BeforeDocument,
            "lines.document_id",
            Some(1),
            Some(&*invoice.date),
        ),
        (
            change(|it, _| it.date = Some("1999-12-31".into())),
            Code::DateTooOld,
            "date",
            None,
            None,
        ),
        (
            change(|it, _| it.payments[0].date = "1999-12-31".into()),
            Code::DateTooOld,
            "payments.date",
            Some(1),
            None,
        ),
        (
            {
                let mut content = right.clone();
                long(&mut content, "a\nb", 1);
                content
            },
            Code::InvalidCharacters,
            "withholdings.description",
            Some(1),
            None,
        ),
        (
            change(|it, _| it.date = Some("hoje".into())),
            Code::Invalid,
            "date",
            None,
            None,
        ),
        (
            change(|it, _| it.lines[0].document_id = Uuid::now_v7()),
            Code::NotFound,
            "lines.document_id",
            Some(1),
            None,
        ),
        (
            change(|it, _| it.series_id = Uuid::now_v7()),
            Code::NotFound,
            "series_id",
            None,
            None,
        ),
        (
            ReceiptContent {
                series_id: it.it.company.series[0],
                ..right.clone()
            },
            Code::WrongSeries,
            "series_id",
            None,
            None,
        ),
        (
            {
                let mut content = right.clone();
                long(&mut content, "é", 61);
                content
            },
            Code::TooLong,
            "withholdings.description",
            Some(1),
            None,
        ),
        (
            {
                let mut content = right.clone();
                long(&mut content, "😀", 2);
                content
            },
            Code::CannotPrint,
            "withholdings.description",
            Some(1),
            Some("😀"),
        ),
    ] {
        let problems = invalid(it.issue(&content).await);
        let expected = ReceiptProblem {
            code,
            field,
            line,
            value: value.map(Into::into),
        };
        // A date before the invoice is also before the payment.
        assert!(problems.contains(&expected), "{expected:?}\n{problems:?}");
        let alone = problems.len() == 1 || content.date.as_deref() == Some("2020-01-01");
        assert!(alone, "{problems:?}");
    }
    assert_eq!(it.count("receipts").await, 0);
    let mut content = right.clone();
    long(&mut content, "é", 60);
    let receipt = it.issue(&content).await.unwrap().receipt;
    assert_eq!(receipt.document_number, "RG R/1");
}

/// Decreto-Lei n.º 71/2013, annex, article 6(3), for the cash accounting scheme. The rest is our choice.
#[tokio::test]
async fn only_what_can_be_received_has_receipts() {
    let mut it = receipts().await;
    let invoice = it.it.issue().await;
    let note = it.credit(&invoice, "1").await.unwrap();
    let cancelled = it.it.issue().await;
    let company = it.it.company.clone();
    company
        .cancel(&it.it.issuer, cancelled.id, "Engano")
        .await
        .unwrap();

    let cash = Uuid::now_v7();
    let sql = format!(
        "insert into series (company_id, id, kind, code, validation_code, cash_vat)
             values ('{}', '{cash}', 'FT', 'CX', 'CAIXA00000', true)",
        company.id
    );
    company.by_owner(&sql).await.unwrap();
    let mut in_cash = company.clone();
    in_cash.series[0] = cash;
    let draft = in_cash.draft(&mut it.it.app).await;
    let cash = it.it.try_issue(draft).await.unwrap();

    let other = Uuid::now_v7();
    let sql = format!(
        "insert into customers (company_id, id, code, nif, name, address, city, postal_code, country)
             select company_id, '{other}', 'C2', nif, name, address, city, postal_code, country
             from customers where id = '{}'",
        company.customer
    );
    company.run(&mut it.it.app, &sql).await.unwrap();
    let mut of_other = company.clone();
    of_other.customer = other;
    let draft = of_other.draft(&mut it.it.app).await;
    let same_nif = it.it.try_issue(draft).await.unwrap();

    for (document, code) in [
        (&note, Code::NotReceivable),
        (&cancelled, Code::DocumentCancelled),
        (&cash, Code::CashVat),
    ] {
        let result = it.issue(&it.content(&[(document, "1")])).await;
        assert_eq!(codes(result), [(code, "lines.document_id", Some(1))]);
    }
    // The same person, but SAF-T has two customers.
    let result = it
        .issue(&it.content(&[(&invoice, "1"), (&same_nif, "1")]))
        .await;
    assert_eq!(
        codes(result),
        [(Code::OtherCustomer, "lines.document_id", Some(2))]
    );

    // Nobody knows if two final consumers are the same one.
    let mut consumers = Vec::new();
    for _ in 0..2 {
        let draft = company.draft(&mut it.it.app).await;
        let sql = format!(
            "update drafts set customer_id = null, final_consumer = true where id = '{draft}'"
        );
        company.run(&mut it.it.app, &sql).await.unwrap();
        consumers.push(it.it.try_issue(draft).await.unwrap());
    }
    let result = it
        .issue(&it.content(&[(&consumers[0], "1"), (&consumers[1], "1")]))
        .await;
    assert_eq!(
        codes(result),
        [(Code::OneDocumentEach, "lines.document_id", Some(2))]
    );
    let receipt = it.receive(&consumers[0], "1").await;
    assert_eq!(
        (receipt.customer_id, &*receipt.customer_nif),
        (None, "999999990")
    );

    let debit = company.add_series(&mut it.it.app, "ND", "D").await;
    let invoice = it.it.issue().await;
    let draft = company
        .note(&mut it.it.app, debit, invoice.id, &[(1, "1", "2")])
        .await;
    let debit = it.it.try_issue(draft).await.unwrap();
    let receipt = it.receive(&debit, &debit.gross).await;
    assert_eq!(receipt.lines[0].document_number, "ND D/1");
    // It's paid by itself, and doesn't count for its invoice.
    assert_eq!(it.balance(&invoice).await, "0.00 0.00 129.17 0.00");
    assert_eq!(it.verify().await, Vec::<String>::new());
}

/// Asking again always gives the same receipt, also on another day. `docs/contrato.md` promises it.
#[tokio::test]
async fn asking_again_gives_the_same_receipt() {
    let mut it = receipts().await;
    let invoice = it.it.issue().await;
    let id = Uuid::now_v7();
    let content = ReceiptContent {
        payments: vec![it.payment("30.5")],
        ..withhold(it.content(&[(&invoice, "40.5")]), "10")
    };
    let first = it
        .it
        .issuer
        .issue_as_seen(it.request(id, &content))
        .await
        .unwrap();
    let mut same = content.clone();
    same.date = None;
    same.lines[0].received = "30.50".into();
    same.payments[0].amount = Some("030.500".into());
    for content in [&content, &same] {
        let again = it.it.issuer.issue_as_seen(it.request(id, content)).await;
        assert_eq!(again.unwrap(), first);
    }
    let changes: [fn(&mut ReceiptContent); 7] = [
        |it| it.date = Some("2026-01-01".into()),
        |it| it.lines[0].received = "30.51".into(),
        |it| it.payments[0].mechanism = "NU".into(),
        |it| it.withholdings[0].description = "Outro".into(),
        |it| it.withholdings[0].document_id = Uuid::now_v7(),
        |it| it.waives_withholding = true,
        |it| it.series_id = Uuid::now_v7(),
    ];
    for change in changes {
        let mut other = content.clone();
        change(&mut other);
        let result = it.it.issuer.issue_as_seen(it.request(id, &other)).await;
        assert!(
            matches!(result, Err(ReceiptError::AlreadyIssued)),
            "{result:?}"
        );
    }
    // Also after it's cancelled, and then it says so.
    let cancellation = it.cancel(&first.receipt).await.unwrap();
    let again = it
        .it
        .issuer
        .issue_as_seen(it.request(id, &content))
        .await
        .unwrap();
    assert_eq!(again.cancellation, Some(cancellation));
    assert_eq!(it.count("receipts").await, 1);
}

/// The two have nothing else in common, so the second one only finds out when it's saved.
#[tokio::test(flavor = "multi_thread")]
async fn an_identifier_is_only_of_one_receipt() {
    let mut it = receipts().await;
    let first = it.it.issue().await;
    let second = it.it.issue().await;
    let series = it.it.company.add_series(&mut it.it.app, "RG", "S").await;
    let id = Uuid::now_v7();
    let one = it.content(&[(&first, "1")]);
    let other = ReceiptContent {
        series_id: series,
        ..it.content(&[(&second, "1")])
    };
    // Whoever saves first stays there until the other one is waiting.
    let mut admin = it.it.server.connect(ADMIN).await;
    admin
        .execute("begin; lock table audit_log in share mode")
        .await
        .unwrap();
    let release = async {
        let waiting = "select count(*) from pg_stat_activity where wait_event_type = 'Lock'";
        let mut other = it.it.server.connect(ADMIN).await;
        for _ in 0..200 {
            let found: i64 = sqlx::query_scalar(waiting)
                .fetch_one(&mut other)
                .await
                .unwrap();
            if found == 2 {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        admin.execute("commit").await.unwrap();
    };
    let (one, other, ()) = tokio::join!(
        it.it.issuer.issue_as_seen(it.request(id, &one)),
        it.it.issuer.issue_as_seen(it.request(id, &other)),
        release
    );
    assert!(
        matches!(
            (&one, &other),
            (Ok(_), Err(ReceiptError::AlreadyIssued)) | (Err(ReceiptError::AlreadyIssued), Ok(_))
        ),
        "{one:?}\n{other:?}"
    );
    assert_eq!(it.count("receipts").await, 1);
}

/// It can still go, and nobody has to confirm it: a part can be the reimbursement of expenses (Código do IRS, article
/// 101-B(1)(b)).
#[tokio::test]
async fn warns_of_tax_that_was_withheld_and_waived() {
    let mut it = receipts().await;
    let invoice = it.it.issue().await;
    let company = &it.it.company;
    for (kind, law, waives, warns) in [
        ("IRS", "Lei", true, true),
        ("IRC", "Lei", true, true),
        ("IS", "22.2", true, false),
        ("IRS", "Lei", false, false),
    ] {
        let mut content = withhold(it.content(&[(&invoice, "10")]), "2");
        content.payments[0].amount = Some("8".into());
        content.withholdings[0].kind = kind.into();
        content.withholdings[0].description = law.into();
        content.waives_withholding = waives;
        let id = Uuid::now_v7();
        let check = it
            .it
            .issuer
            .check_receipt(company.id, &company.ana, id, &content);
        let check = check.await.unwrap();
        assert_eq!(check.withheld_and_waived, warns, "{kind} {waives}");
        assert_eq!((check.problems, check.to_confirm), (vec![], vec![]));
        let issued = it.issue(&content).await.unwrap();
        it.cancel(&issued.receipt).await.unwrap();
    }
    // Without any tax, the words are what they always were.
    let mut content = it.content(&[(&invoice, "10")]);
    content.waives_withholding = true;
    let id = Uuid::now_v7();
    let check = it
        .it
        .issuer
        .check_receipt(company.id, &company.ana, id, &content);
    assert!(!check.await.unwrap().withheld_and_waived);
}

/// The law looks at the whole sale, and not at what comes in each time (Lei Geral Tributária, article 63-E).
#[tokio::test]
async fn cash_in_a_large_sale_needs_confirmation() {
    let mut it = receipts().await;
    let company = it.it.company.clone();
    let issuer = Arc::clone(&it.it.issuer);
    let credit = company.add_series(&mut it.it.app, "NC", "N").await;
    let debit = company.add_series(&mut it.it.app, "ND", "D").await;
    // With 6% of VAT: 3000.00 and 2999.99.
    let at_limit = it.sale_of("2830.19").await;
    let below = it.sale_of("2830.18").await;
    assert_eq!([&*at_limit.gross, &*below.gross], ["3000.00", "2999.99"]);
    let asks = async |it: &Receipts, content: &ReceiptContent| {
        let id = Uuid::now_v7();
        let check = issuer.check_receipt(company.id, &company.ana, id, content);
        let check = check.await.unwrap();
        assert_eq!(check.problems, []);
        // Issuing asks for the same.
        let to_confirm = match it.issue(content).await {
            Err(ReceiptError::NeedsConfirmation { warnings, .. }) => warnings,
            result => {
                it.cancel(&result.unwrap().receipt).await.unwrap();
                Vec::new()
            }
        };
        assert_eq!(check.to_confirm, to_confirm);
        to_confirm
    };
    let in_cash = |mut content: ReceiptContent| {
        content.payments[0].mechanism = "NU".into();
        content
    };
    let large = [ReceiptWarning::LargeSaleInCash];
    let all = it.content(&[(&at_limit, "3000")]);
    assert_eq!(asks(&it, &all).await, []);
    assert_eq!(asks(&it, &in_cash(all)).await, large);
    let all = in_cash(it.content(&[(&below, "2999.99")]));
    assert_eq!(asks(&it, &all).await, []);
    // The rest was, or will be, paid in another way, or withheld.
    let part = in_cash(it.content(&[(&at_limit, "1")]));
    assert_eq!(asks(&it, &part).await, large);
    let mut kept = in_cash(withhold(it.content(&[(&at_limit, "3000")]), "500"));
    kept.payments[0].amount = Some("2500".into());
    assert_eq!(asks(&it, &kept).await, large);
    let mut mixed = it.content(&[(&at_limit, "3000")]);
    mixed.payments = vec![it.payment("2990"), it.payment("10")];
    mixed.payments[1].mechanism = "NU".into();
    assert_eq!(asks(&it, &mixed).await, large);
    // Two sales aren't one, but each one counts.
    let small = it.it.issue().await;
    let two = in_cash(it.content(&[(&below, "2999.99"), (&small, "10")]));
    assert_eq!(asks(&it, &two).await, []);
    let two = in_cash(it.content(&[(&small, "10"), (&at_limit, "10")]));
    assert_eq!(asks(&it, &two).await, large);

    // In two times, and each one asks. Who confirmed it stays in the log.
    for _ in 0..2 {
        let content = in_cash(it.content(&[(&at_limit, "1500")]));
        let request = ReceiptRequest {
            confirmed: &[
                ReceiptWarning::LargeSaleInCash,
                ReceiptWarning::RepeatedReceipt,
            ],
            ..it.request(Uuid::now_v7(), &content)
        };
        assert_eq!(asks(&it, &content).await.last(), large.last());
        issuer.issue_as_seen(request).await.unwrap();
    }
    let logged = "audit_log where action = 'confirmed cash in a large sale'";
    assert_eq!(it.count(logged).await, 2);

    // A sale is what stays of it, with what was charged later. A note that was cancelled doesn't count.
    let ten = |price: &'static str| [(1, "1", price)];
    let more = company
        .note(&mut it.it.app, debit, below.id, &ten("10"))
        .await;
    let more = it.issue_note(more).await.unwrap();
    assert_eq!(more.gross, "10.60");
    let of_both = [&below, &more].map(|document| in_cash(it.content(&[(document, "1")])));
    for content in &of_both {
        assert_eq!(asks(&it, content).await, large);
    }
    let less = company
        .note(&mut it.it.app, credit, below.id, &ten("10"))
        .await;
    let less = it.issue_note(less).await.unwrap();
    for content in &of_both {
        assert_eq!(asks(&it, content).await, []);
    }
    company.cancel(&issuer, less.id, "Engano").await.unwrap();
    assert_eq!(asks(&it, &of_both[0]).await, large);
    assert_eq!(it.verify().await, Vec::<String>::new());
}

/// Someone lost the answer, closed the page and started again.
#[tokio::test]
async fn the_same_money_twice_needs_confirmation() {
    let mut it = receipts().await;
    let invoice = it.it.issue().await;
    let content = it.content(&[(&invoice, "10")]);
    let first = it.issue(&content).await.unwrap().receipt;
    let result = it.issue(&content).await;
    let Err(ReceiptError::NeedsConfirmation { warnings, repeated }) = result else {
        panic!("{result:?}");
    };
    assert_eq!(warnings, [ReceiptWarning::RepeatedReceipt]);
    assert_eq!(repeated, [1]);
    // With others, it says which one.
    let another = it.it.issue().await;
    let result = it
        .issue(&it.content(&[(&another, "10"), (&invoice, "10")]))
        .await;
    let Err(ReceiptError::NeedsConfirmation { repeated, .. }) = result else {
        panic!("{result:?}");
    };
    assert_eq!(repeated, [2]);
    // Another amount or another day isn't the same.
    it.issue(&it.content(&[(&invoice, "11")])).await.unwrap();
    let mut day_before = content.clone();
    let sql = format!("select ({TODAY} - 1)::text");
    day_before.payments[0].date = it.it.company.get(&mut it.it.app, &sql).await;
    it.issue(&day_before).await.unwrap();
    // Without payments, it's the day of the receipt.
    let only_withheld = ReceiptContent {
        payments: Vec::new(),
        ..withhold(it.content(&[(&invoice, "12")]), "12")
    };
    it.issue(&only_withheld).await.unwrap();
    let result = it.issue(&only_withheld).await;
    assert!(
        matches!(result, Err(ReceiptError::NeedsConfirmation { .. })),
        "{result:?}"
    );

    let request = ReceiptRequest {
        confirmed: &[ReceiptWarning::RepeatedReceipt],
        ..it.request(Uuid::now_v7(), &content)
    };
    it.it.issuer.issue_as_seen(request).await.unwrap();
    let logged = "audit_log where action = 'confirmed a repeated receipt'";
    assert_eq!(it.count(logged).await, 1);
    // One that was cancelled doesn't count.
    let content = it.content(&[(&invoice, "13")]);
    let wrong = it.issue(&content).await.unwrap().receipt;
    it.cancel(&wrong).await.unwrap();
    it.issue(&content).await.unwrap();
    assert_eq!(first.document_number, "RG R/1");
}

#[tokio::test(flavor = "multi_thread")]
async fn at_the_same_time_nobody_receives_too_much() {
    let mut it = receipts().await;
    let invoice = it.it.issue().await;
    let other = it.it.issue().await;
    // In opposite orders, which must not make them wait for each other for ever, and in two series.
    let series = it.it.company.add_series(&mut it.it.app, "RG", "S").await;
    let contents = [
        it.content(&[(&invoice, "100"), (&other, "100")]),
        ReceiptContent {
            series_id: series,
            ..it.content(&[(&other, "100"), (&invoice, "100")])
        },
    ];
    let mut tasks = JoinSet::new();
    let same = Uuid::now_v7();
    for turn in 0..6 {
        let issuer = Arc::clone(&it.it.issuer);
        let company = it.it.company.clone();
        let content = contents[turn % 2].clone();
        // The first ones are the same receipt.
        let receipt = if turn % 2 == 0 { same } else { Uuid::now_v7() };
        tasks.spawn(async move {
            let request = ReceiptRequest {
                company: company.id,
                session: &company.ana,
                receipt,
                content: &content,
                seen: None,
                confirmed: &[ReceiptWarning::RepeatedReceipt],
            };
            issuer.issue_as_seen(request).await
        });
    }
    let mut issued = Vec::new();
    while let Some(result) = tasks.join_next().await {
        match result.unwrap() {
            Ok(it) => issued.push(it.receipt.id),
            // Whoever saw it before the first one, or after.
            Err(ReceiptError::Changed) => {}
            Err(ReceiptError::Invalid(problems)) => {
                assert!(
                    problems
                        .iter()
                        .all(|it| it.code == Code::MoreThanOutstanding)
                );
            }
            Err(error) => panic!("{error:?}"),
        }
    }
    issued.dedup();
    assert_eq!(issued.len(), 1);
    assert_eq!(it.count("receipts").await, 1);
    assert_eq!(it.balance(&invoice).await, "0.00 100.00 29.17 0.00");
    assert_eq!(it.verify().await, Vec::<String>::new());
}

/// Despacho n.º 8632/2014, 3.4.2, and 1.6 for the order of the series.
#[tokio::test]
async fn a_date_in_the_future_needs_confirmation() {
    let mut it = receipts().await;
    let invoice = it.it.issue().await;
    let day_after = format!("select ({TODAY} + 1)::text");
    let tomorrow: String = it.it.company.get(&mut it.it.app, &day_after).await;
    let content = ReceiptContent {
        date: Some(tomorrow.clone()),
        ..it.content(&[(&invoice, "10")])
    };
    // The money has to be there already, whatever someone confirms.
    let mut not_yet = content.clone();
    not_yet.payments[0].date = tomorrow.clone();
    let request = ReceiptRequest {
        confirmed: &[ReceiptWarning::FutureDate],
        ..it.request(Uuid::now_v7(), &not_yet)
    };
    let result = codes(it.it.issuer.issue_as_seen(request).await);
    assert_eq!(result, [(Code::PaymentInFuture, "payments.date", Some(1))]);
    let result = it.issue(&content).await;
    let Err(ReceiptError::NeedsConfirmation { warnings, repeated }) = result else {
        panic!("{result:?}");
    };
    assert_eq!(warnings, [ReceiptWarning::FutureDate]);
    assert_eq!(repeated, [0; 0]);
    let request = ReceiptRequest {
        confirmed: &warnings,
        ..it.request(Uuid::now_v7(), &content)
    };
    it.it.issuer.issue_as_seen(request).await.unwrap();
    let logged = "audit_log where action = 'confirmed a date in the future'";
    assert_eq!(it.count(logged).await, 1);
    let problems = invalid(it.issue(&it.content(&[(&invoice, "11")])).await);
    assert_eq!(
        problems,
        [ReceiptProblem {
            code: Code::DateBeforeLast,
            field: "date",
            line: None,
            value: Some(tomorrow),
        }]
    );
}

#[tokio::test]
async fn a_closed_series_takes_no_receipts() {
    let mut it = receipts().await;
    let invoice = it.it.issue().await;
    let close = format!(
        "update series set closed_at = now() where id = '{}'",
        it.series
    );
    it.it.company.by_owner(&close).await.unwrap();
    let result = it.issue(&it.content(&[(&invoice, "10")])).await;
    assert_eq!(codes(result), [(Code::SeriesClosed, "series_id", None)]);
    // The one of the cash accounting scheme would be `RC`.
    let sql = format!(
        "insert into series (company_id, kind, code, validation_code, cash_vat)
             values ('{}', 'RG', 'X', 'XXXXXXXX', true)",
        it.it.company.id
    );
    let error = it.it.company.by_owner(&sql).await.unwrap_err();
    assert!(message(error).contains("receipts_outside_cash_vat"));
}

/// The series has numbers and no documents, which isn't a document missing.
#[tokio::test]
async fn a_draft_in_a_series_of_receipts_stops_nobody() {
    let mut it = receipts().await;
    let invoice = it.it.issue().await;
    it.receive(&invoice, "10").await;
    let mut wrong = it.it.company.clone();
    wrong.series[0] = it.series;
    let draft = wrong.draft(&mut it.it.app).await;
    let result = it.it.try_issue(draft).await;
    assert!(
        matches!(&result, Err(IssueError::UnsupportedType(kind)) if kind == "RG"),
        "{result:?}"
    );
    assert!(!it.it.is_stopped().await);
}

#[tokio::test]
async fn an_older_version_leaves_the_receipts_alone() {
    let mut it = receipts().await;
    let invoice = it.it.issue().await;
    let receipt = it.receive(&invoice, TOTAL).await;
    let second = it.it.issue().await;
    let mut admin = it.it.server.connect(ADMIN).await;
    let updated =
        "create or replace function tables_version() returns bigint language sql immutable
        as 'select 9999::bigint'";
    admin.execute(updated).await.unwrap();
    let result = it.cancel(&receipt).await;
    let is_it = matches!(result, Err(IssueError::NewerDatabase));
    assert!(is_it, "{result:?}");
    let other = it.receive_again(&second, "10").await;
    let other = format!("{other:?}");
    assert!(other.contains("NewerDatabase"), "{other}");
}

/// Our choice, as with invoices. What it settled is outstanding again.
#[tokio::test]
async fn only_an_administrator_cancels_a_receipt() {
    let mut it = receipts().await;
    let invoice = it.it.issue().await;
    let receipt = it.receive(&invoice, TOTAL).await;
    let company = it.it.company.clone();
    let result = it
        .it
        .issuer
        .cancel_receipt(it.cancel_request(receipt.id, &company.ana))
        .await;
    assert!(matches!(result, Err(IssueError::NotAllowed)), "{result:?}");
    let request = it.cancel_request(receipt.id, &company.chefe);
    let mut app = it.it.server.connect(APP).await;
    let takes = company.takes_receipt(receipt.id);
    company.run(&mut app, &takes).await.unwrap();
    let seen = CancelReceiptRequest {
        original_printed: true,
        original_recovered: true,
        ..request
    };
    let kept = CancelReceiptRequest {
        original_recovered: false,
        ..seen
    };
    for (request, expected) in [
        (request, "someone took the original in the meantime"),
        (kept, "the customer may still have the original"),
    ] {
        let result = it.it.issuer.cancel_receipt(request).await;
        assert_eq!(result.unwrap_err().to_string(), expected);
    }
    let request = seen;
    for reason in ["", " \t", &"é".repeat(51)] {
        let request = CancelReceiptRequest { reason, ..request };
        let result = it.it.issuer.cancel_receipt(request).await;
        let is_reason = matches!(
            result,
            Err(IssueError::Invalid(SaftError::InvalidField("Reason")))
        );
        assert!(is_reason, "{result:?}");
    }
    let unknown = CancelReceiptRequest {
        receipt: Uuid::now_v7(),
        ..request
    };
    let result = it.it.issuer.cancel_receipt(unknown).await;
    assert!(matches!(result, Err(IssueError::NotFound)), "{result:?}");
    assert_eq!(it.balance(&invoice).await, "0.00 129.17 0.00 0.00");

    let request = CancelReceiptRequest {
        original_printed: true,
        original_recovered: true,
        ..it.cancel_request(receipt.id, &company.chefe)
    };
    let cancellation = it.it.issuer.cancel_receipt(request).await.unwrap();
    assert_eq!(cancellation.user_code, "chefe");
    assert_eq!(cancellation.reason, "Valor errado");
    assert_eq!(it.cancel(&receipt).await.unwrap(), cancellation);
    assert_eq!(it.balance(&invoice).await, "0.00 0.00 129.17 0.00");
    assert_eq!(it.receive(&invoice, "1").await.document_number, "RG R/2");
    let logged = format!(
        "select count(*) from audit_log where action = 'cancelled a receipt'
             and details ->> 'document_id' = '{}' and details ? 'confirmed'",
        receipt.id
    );
    assert_eq!(company.get::<i64>(&mut app, &logged).await, 1);
    assert_eq!(it.verify().await, Vec::<String>::new());
}

/// Nobody corrects what someone changed by cancelling it.
#[tokio::test]
async fn a_changed_receipt_is_not_cancelled() {
    let mut it = receipts().await;
    let invoice = it.it.issue().await;
    let receipt = it.receive(&invoice, "1").await;
    it.tamper("update receipts set customer_name = 'Outro'")
        .await;
    let result = it.cancel(&receipt).await;
    assert!(matches!(result, Err(IssueError::Stopped)), "{result:?}");
    assert_eq!(it.count("receipt_cancellations").await, 0);
    assert!(it.it.is_stopped().await);
}

#[tokio::test]
async fn a_stopped_company_does_not_cancel_a_receipt() {
    let mut it = receipts().await;
    let invoice = it.it.issue().await;
    let before = it.receive(&invoice, "1").await;
    let receipt = it.receive(&invoice, "2").await;
    let cancellation = it.cancel(&before).await.unwrap();
    let stop = "insert into integrity_failures (company_id, problem) select id, 'x' from companies";
    it.it.company.run(&mut it.it.app, stop).await.unwrap();
    let result = it.cancel(&receipt).await;
    assert!(matches!(result, Err(IssueError::Stopped)), "{result:?}");
    // What was already done can still be seen.
    assert_eq!(it.cancel(&before).await.unwrap(), cancellation);
}

/// Otherwise nobody could tell that it's not the program that is wrong about the time.
#[tokio::test]
async fn a_clock_that_is_behind_is_confirmed_before_cancelling_a_receipt() {
    let mut it = receipts().await;
    let invoice = it.it.issue().await;
    let receipt = it.receive(&invoice, "1").await;
    it.tamper("update series set last_saved_at = now() + interval '1 hour' where kind = 'RG'")
        .await;
    let result = it.cancel(&receipt).await;
    let asks = matches!(
        &result,
        Err(IssueError::NeedsConfirmation { warnings, .. }) if *warnings == [Warning::ClockBehind]
    );
    assert!(asks, "{result:?}");
    let company = it.it.company.clone();
    let request = CancelReceiptRequest {
        confirmed: &[Warning::ClockBehind],
        ..it.cancel_request(receipt.id, &company.chefe)
    };
    it.it.issuer.cancel_receipt(request).await.unwrap();
    let logged = format!(
        "select count(*) from audit_log where user_code = 'chefe'
             and action = 'confirmed a clock that is behind' and details ->> 'document_id' = '{}'",
        receipt.id
    );
    let app = &mut it.it.app;
    assert_eq!(company.get::<i64>(app, &logged).await, 1);
}

/// Otherwise it could be saved after another request read the clock, and that one would say that the clock is
/// behind. The same for whoever has the receipt.
#[tokio::test(flavor = "multi_thread")]
async fn cancelling_a_receipt_waits_for_whoever_holds_it_or_its_invoice() {
    let mut it = receipts().await;
    let invoice = it.it.issue().await;
    let company = it.it.company.clone();
    let mut admin = it.it.server.connect(ADMIN).await;
    let mut holder = it.it.server.connect(ADMIN).await;
    for (table, id) in [("documents", Some(invoice.id)), ("receipts", None)] {
        let receipt = it.receive(&invoice, "1").await;
        // Saving the cancellation alone doesn't wait for this kind of lock.
        let hold = format!(
            "begin; select from {table} where id = '{}' for no key update",
            id.unwrap_or(receipt.id)
        );
        holder.execute(AssertSqlSafe(hold)).await.unwrap();
        let (issuer, company) = (Arc::clone(&it.it.issuer), company.clone());
        let cancelling = tokio::spawn(async move {
            let request = CancelReceiptRequest {
                company: company.id,
                session: &company.chefe,
                receipt: receipt.id,
                reason: "Engano",
                original_printed: false,
                original_recovered: false,
                confirmed: &[],
            };
            issuer.cancel_receipt(request).await
        });
        let waiting = "select exists (select from pg_stat_activity where wait_event_type = 'Lock')";
        for _ in 0..200 {
            if sqlx::query_scalar(waiting)
                .fetch_one(&mut admin)
                .await
                .unwrap()
            {
                break;
            }
            assert!(!cancelling.is_finished(), "{table}: it didn't wait");
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        assert!(!cancelling.is_finished(), "{table}: it didn't wait");
        holder.execute("commit").await.unwrap();
        cancelling.await.unwrap().unwrap();
    }
}

/// A receipt that was changed, or a cancellation made up for it, would let the invoice go.
#[tokio::test]
async fn an_invoice_with_a_changed_receipt_stops_the_company() {
    let mut it = receipts().await;
    let invoice = it.it.issue().await;
    it.receive(&invoice, "1").await;
    let company = it.it.company.clone();
    it.tamper(
        "insert into receipt_cancellations
             select company_id, id, 'chefe', now(), now(), 'x', sha256('') from receipts",
    )
    .await;
    let result = company.cancel(&it.it.issuer, invoice.id, "Engano").await;
    assert!(matches!(result, Err(IssueError::Stopped)), "{result:?}");
    assert_eq!(it.count("cancellations").await, 0);
}

/// Our choice (docs/duvidas-at.md, 5.12).
#[tokio::test]
async fn an_invoice_with_receipts_is_not_cancelled() {
    let mut it = receipts().await;
    let invoice = it.it.issue().await;
    let receipt = it.receive(&invoice, "1").await;
    let company = it.it.company.clone();
    let result = company.cancel(&it.it.issuer, invoice.id, "Engano").await;
    assert!(matches!(result, Err(IssueError::HasReceipts)), "{result:?}");
    // The database says the same to whoever doesn't ask the application.
    let sql = format!(
        "insert into cancellations (company_id, document_id, user_code, system_entry_date, saved_at,
                 reason, content_hash)
             values ('{}', '{}', 'ana', now(), now(), 'x', sha256(''))",
        company.id, invoice.id
    );
    let mut owner = it.it.server.connect(OWNER).await;
    let error = company.run(&mut owner, &sql).await.unwrap_err();
    assert!(message(error).contains("receipts that still count"));
    it.cancel(&receipt).await.unwrap();
    company
        .cancel(&it.it.issuer, invoice.id, "Engano")
        .await
        .unwrap();
}

/// Whoever only reads can't issue, and nobody sees the receipts of another company.
#[tokio::test]
async fn only_who_works_in_the_company_issues_receipts() {
    let mut it = receipts().await;
    let invoice = it.it.issue().await;
    let receipt = it.receive(&invoice, "1").await;
    let content = it.content(&[(&invoice, "2")]);
    let reader = it.it.company.invite(&mut it.it.app, "rui", "reader").await;
    let other = common::Company::another(&it.it.server, 1).await;
    let request = it.request(Uuid::now_v7(), &content);
    let as_reader = ReceiptRequest {
        session: &reader,
        ..request
    };
    let result = it.it.issuer.issue_as_seen(as_reader).await;
    assert!(
        matches!(result, Err(ReceiptError::Other(IssueError::NotAllowed))),
        "{result:?}"
    );
    // Whatever is wrong with it.
    let elsewhere = ReceiptContent {
        series_id: it.it.company.series[0],
        ..content.clone()
    };
    let too_long = ReceiptContent {
        lines: vec![content.lines[0].clone(); 2001],
        ..content.clone()
    };
    for content in [&elsewhere, &too_long] {
        let result = it
            .it
            .issuer
            .issue_as_seen(ReceiptRequest {
                content,
                seen: None,
                ..as_reader
            })
            .await;
        assert!(
            matches!(result, Err(ReceiptError::Other(IssueError::NotAllowed))),
            "{result:?}"
        );
    }
    let result = codes(it.issue(&too_long).await);
    assert_eq!(result, [(Code::TooManyLines, "lines", None)]);
    let from_outside = ReceiptRequest {
        session: &other.ana,
        ..request
    };
    let result = it.it.issuer.issue_as_seen(from_outside).await;
    assert!(
        matches!(result, Err(ReceiptError::Other(IssueError::UnknownUser))),
        "{result:?}"
    );
    let theirs = ReceiptRequest {
        company: other.id,
        session: &other.ana,
        ..request
    };
    let result = it.it.issuer.issue_as_seen(theirs).await;
    let expected = [
        (Code::NotFound, "series_id", None),
        (Code::NotFound, "lines.document_id", Some(1)),
    ];
    assert_eq!(codes(result), expected);
    let cancel = CancelReceiptRequest {
        company: other.id,
        ..it.cancel_request(receipt.id, &other.chefe)
    };
    let result = it.it.issuer.cancel_receipt(cancel).await;
    assert!(matches!(result, Err(IssueError::NotFound)), "{result:?}");
}

/// Decreto-Lei n.º 28/2019, article 11(2)(c). The signature doesn't cover everything, so what finds most of these is
/// the hash, which is also in the log.
#[tokio::test]
async fn a_receipt_that_was_changed_stops_the_company() {
    let made_up = "insert into receipts select (jsonb_populate_record(r, jsonb_build_object(
            'id', uuidv7(), 'number', 3, 'document_number', 'RG R/3'))).* from receipts r where number = 2;
        update series set last_number = 3 where kind = 'RG'";
    for change in [
        "update receipts set total = total + 1 where number = 1",
        "update receipts set waives_withholding = true where number = 1",
        "update receipts set key_version = 99, signature = repeat('A', 172) where number = 1",
        "update receipt_lines set amount = 1.00 where amount = 10",
        "update receipt_payments set date = date - 1 where amount = 10",
        "delete from receipt_withholdings",
        "delete from receipt_cancellations",
        "update receipt_cancellations set reason = 'Outro'",
        "delete from receipts where number = 1",
        "delete from receipts where number = 2;
         update series set last_number = 1, last_saved_at = (select saved_at from receipts where number = 1)
             where kind = 'RG'",
        "delete from audit_log where action = 'issued a receipt'",
        "delete from audit_log where action = 'cancelled a receipt'",
        "update series set last_number = 1 where kind = 'RG'",
        "update series set last_saved_at = last_saved_at - interval '1 day' where kind = 'RG'",
        made_up,
        // Far from the others, where nobody would look, and as if it had been counted.
        "insert into receipts select (jsonb_populate_record(r, jsonb_build_object(
             'id', uuidv7(), 'number', 5000, 'document_number', 'RG R/5000'))).* from receipts r where number = 2",
        "update receipts set number = 1001, document_number = 'RG R/1001' where number = 2;
         update series set last_number = 1001 where kind = 'RG'",
        "update receipts set number = 1000000000000, document_number = 'RG R/1000000000000' where number = 2;
         update series set last_number = 1000000000000 where kind = 'RG'",
        // An invoice hidden in a series where only the receipts are checked.
        "update documents set series_id = (select id from series where kind = 'RG'), customer_name = 'Outro';
         update series set last_number = 0, last_saved_at = null where code = 'A'",
    ] {
        let mut it = receipts().await;
        let invoice = it.it.issue().await;
        it.receive(&invoice, "10").await;
        let content = ReceiptContent {
            payments: vec![it.payment("11")],
            ..withhold(it.content(&[(&invoice, "20")]), "9")
        };
        let second = it.issue(&content).await.unwrap().receipt;
        it.cancel(&second).await.unwrap();
        assert_eq!(it.verify().await, Vec::<String>::new());
        it.tamper(change).await;
        assert!(!it.verify().await.is_empty(), "{change}");
        assert!(it.it.is_stopped().await);
        let result = it.issue(&it.content(&[(&invoice, "5")])).await;
        assert!(
            matches!(result, Err(ReceiptError::Other(IssueError::Stopped))),
            "{change}: {result:?}"
        );
    }
}

/// The hash alone wouldn't show it, because whoever writes in every table can also write that one.
#[tokio::test]
async fn whoever_can_write_everywhere_still_needs_the_key() {
    let mut it = receipts().await;
    let invoice = it.it.issue().await;
    let right = it.receive(&invoice, "10").await;
    let second = it.receive(&invoice, "11").await;
    let mut receipt = right.clone();
    receipt.total = "20.00".into();
    receipt.lines[0].amount = "20.00".into();
    receipt.payments[0].amount = "20.00".into();
    it.forge(&mut receipt).await;
    let mismatch = |number| format!("RG R/{number}: the signature doesn't match the document");
    assert_eq!(it.verify().await, [mismatch(1)]);
    // The signature of another receipt, and a right one that breaks the chain.
    receipt.clone_from(&right);
    receipt.signature.clone_from(&second.signature);
    it.forge(&mut receipt).await;
    assert_eq!(it.verify().await, [mismatch(1)]);
    receipt.clone_from(&right);
    it.forge(&mut receipt).await;
    it.sign_again(&mut second.clone(), None).await;
    assert_eq!(it.verify().await, [mismatch(2)]);
    let result = it.issue(&it.content(&[(&invoice, "5")])).await;
    assert!(
        matches!(result, Err(ReceiptError::Other(IssueError::Stopped))),
        "{result:?}"
    );
    it.forge(&mut second.clone()).await;
    assert_eq!(it.verify().await, Vec::<String>::new());

    // Whoever has the key can't make it add up to something else, or have more than the invoice.
    receipt.total = "21.00".into();
    it.sign_again(&mut receipt, None).await;
    assert_eq!(it.verify().await, ["RG R/1: it doesn't add up"]);
    receipt.total = "500.00".into();
    receipt.lines[0].amount = "500.00".into();
    receipt.payments[0].amount = "500.00".into();
    it.sign_again(&mut receipt, None).await;
    let problems = it.verify().await;
    assert!(
        problems
            .iter()
            .any(|it| it.contains("have more than their total: 1")),
        "{problems:?}"
    );
}

/// What the AT answered on 28 December 2026: the same rules as in an invoice (docs/duvidas-at.md, 5.6). So this
/// works out the text by itself, as Despacho n.º 8632/2014, 7.1, writes it.
#[tokio::test]
async fn each_receipt_is_signed_with_the_one_before_it() {
    let mut it = receipts().await;
    let invoice = it.it.issue().await;
    let first = it.receive(&invoice, "10").await;
    // The total has what was withheld too (Portaria n.º 302/2016, annex I, 4.4.4.15.3).
    let content = ReceiptContent {
        payments: vec![it.payment("15")],
        ..withhold(it.content(&[(&invoice, "20")]), "5")
    };
    let second = it.issue(&content).await.unwrap().receipt;
    // One that is cancelled is still in the chain.
    it.cancel(&second).await.unwrap();
    let third = it.receive(&invoice, "3").await;
    // Another series starts its own.
    let series_id = it.it.company.add_series(&mut it.it.app, "RG", "S").await;
    let content = ReceiptContent {
        series_id,
        ..it.content(&[(&invoice, "4")])
    };
    let other = it.issue(&content).await.unwrap().receipt;
    let folder = it.it.server.folder();
    let key = folder.join("key.pem");
    std::fs::write(&key, it.it.signing.key().to_pem().unwrap()).unwrap();
    for (receipt, total, previous) in [
        (&first, "10.00", ""),
        (&second, "20.00", &*first.signature),
        (&third, "3.00", &*second.signature),
        (&other, "4.00", ""),
    ] {
        let Receipt {
            date,
            system_entry_date,
            document_number,
            ..
        } = receipt;
        let text = format!("{date};{system_entry_date};{document_number};{total};{previous}");
        let (message, signature) = (folder.join("message"), folder.join("signature"));
        std::fs::write(&message, text).unwrap();
        let written = folder.join("written");
        std::fs::write(&written, &receipt.signature).unwrap();
        let read = Command::new("openssl")
            .args(["base64", "-d", "-A", "-in"])
            .arg(&written)
            .arg("-out")
            .arg(&signature)
            .status();
        assert!(read.unwrap().success());
        let checked = Command::new("openssl")
            .args(["dgst", "-sha1", "-verify"])
            .arg(&key)
            .arg("-signature")
            .args([&signature, &message])
            .output()
            .unwrap();
        assert!(checked.status.success(), "{document_number}");
        assert_eq!(receipt.key_version, 1);
    }
    assert_eq!(it.verify().await, Vec::<String>::new());
}

/// As with a document: no number is used, and it works afterwards.
#[tokio::test]
async fn without_a_signature_no_number_is_used() {
    let mut it = receipts().await;
    let invoice = it.it.issue().await;
    let content = it.content(&[(&invoice, "10")]);
    let id = Uuid::now_v7();
    let nobody = SigningProgram::new(it.it.server.folder().join("nobody"));
    let nobody = issuer(&it.it.server, it.it.signing.key(), nobody).await;
    // Asking doesn't need it.
    let (company, session) = (it.it.company.id, &it.it.company.ana);
    let check = nobody.check_receipt(company, session, id, &content).await;
    assert_eq!(check.unwrap().problems, []);
    let result = nobody.issue_as_seen(it.request(id, &content)).await;
    assert!(
        matches!(result, Err(ReceiptError::Other(IssueError::Signer(_)))),
        "{result:?}"
    );
    // Another key that says it's the same version.
    let other = Signing::in_folder(&it.it.server, "other", 1);
    let wrong = issuer(&it.it.server, it.it.signing.key(), other.program()).await;
    let result = wrong.issue_as_seen(it.request(id, &content)).await;
    assert!(
        matches!(result, Err(ReceiptError::Other(IssueError::Signer(_)))),
        "{result:?}"
    );
    assert_eq!(it.count("receipts").await, 0);
    let issued = it.it.issuer.issue_as_seen(it.request(id, &content)).await;
    assert_eq!(issued.unwrap().receipt.document_number, "RG R/1");
}

/// Every version that signed something is registered, so one that isn't comes from a change.
#[tokio::test]
async fn a_receipt_can_not_have_a_key_that_signed_nothing() {
    let mut it = receipts().await;
    let invoice = it.it.issue().await;
    let mut receipt = it.receive(&invoice, "10").await;
    it.sign_with_nothing(&mut receipt).await;
    let problem = "RG R/1: its key never signed anything";
    assert_eq!(it.verify().await, [problem]);
    assert!(it.it.is_stopped().await);
}

/// Nothing says if a receipt is intact without its key, and that never stops a company. The next ones can have
/// another key.
#[tokio::test]
async fn receipts_go_on_with_a_new_key() {
    let mut it = receipts().await;
    let invoice = it.it.issue().await;
    it.receive(&invoice, "10").await;
    let new = Signing::with_version(&it.it.server, 2);
    let both = || Keys::from([(1, it.it.signing.key()), (2, new.key())]);
    let pool = it.it.server.pool(APP).await;
    let issuer = Issuer::new(pool.clone(), both(), new.program(), common::producer());
    let issuer = issuer.await.unwrap();
    let content = it.content(&[(&invoice, "11")]);
    // The first thing that the new key signs is a receipt, and the database gets to know it.
    let issued = issuer.issue_as_seen(it.request(Uuid::now_v7(), &content));
    let second = issued.await.unwrap().receipt;
    assert_eq!((second.number, second.key_version), (2, 2));
    let checks = it.it.server.pool(CHECKS).await;
    let known = registered_keys(&checks).await.unwrap();
    assert_eq!(known[&2], Some(new.key().to_der().unwrap()));
    let company = it.it.company.id;
    let checker = Checker::new(checks.clone(), both()).await.unwrap();
    assert_eq!(checker.verify(company).await.unwrap(), Vec::<String>::new());

    let only_old = Keys::from([(1, it.it.signing.key())]);
    let forgot = Checker::new(checks, only_old.clone()).await.unwrap();
    let result = forgot.verify(company).await;
    assert!(
        matches!(result, Err(IssueError::UnknownKey(2))),
        "{result:?}"
    );
    let forgot = Issuer::new(pool, only_old, it.it.signing.program(), common::producer());
    let forgot = forgot.await.unwrap();
    let shown = forgot.receipt(company, &it.it.company.ana, second.id).await;
    assert!(matches!(shown, Err(IssueError::UnknownKey(2))), "{shown:?}");
    assert!(!it.it.is_stopped().await);

    // Once it's stopped for another reason, that is what matters.
    let stop = "insert into integrity_failures (company_id, problem) select id, 'x' from companies";
    it.it.as_owner(stop).await;
    let shown = forgot.receipt(company, &it.it.company.ana, second.id).await;
    // Except for whoever only wants to see one, which nobody changed.
    assert!(matches!(shown, Err(IssueError::UnknownKey(2))), "{shown:?}");
    let cancelled = forgot.cancel_receipt(it.cancel_request(second.id, &it.it.company.chefe));
    let cancelled = cancelled.await;
    assert!(
        matches!(cancelled, Err(IssueError::Stopped)),
        "{cancelled:?}"
    );
    let result = forgot
        .issue_as_seen(it.request(Uuid::now_v7(), &content))
        .await;
    assert!(
        matches!(result, Err(ReceiptError::Other(IssueError::Stopped))),
        "{result:?}"
    );
}

/// Without the key of a receipt, nothing says whether its signature is right. The rest still shows what was
/// changed, there or in another receipt of the same invoice.
#[tokio::test]
async fn an_unknown_key_does_not_hide_a_changed_receipt() {
    let changes = [
        "delete from receipt_cancellations",
        "update receipt_lines set amount = 9.00 where amount = 10",
        "update receipts set number = 5, document_number = 'RG R/5' where number = 1;
         update series set last_number = 5 where kind = 'RG'",
        // The last one is gone, and the one before it has the key that isn't there.
        "delete from audit_log where document_id in (select id from receipts where number = 2);
         delete from receipt_lines where receipt_id in (select id from receipts where number = 2);
         delete from receipt_payments where receipt_id in (select id from receipts where number = 2);
         delete from receipts where number = 2",
    ];
    // Each one by itself, because the first one to notice stops the company.
    for (change, checks) in changes.iter().flat_map(|it| [(*it, true), (*it, false)]) {
        let mut it = receipts().await;
        let invoice = it.it.issue().await;
        let first = it.receive(&invoice, "11").await;
        it.cancel(&first).await.unwrap();
        // The key of the first ones isn't there any more.
        let new = Signing::with_version(&it.it.server, 2);
        let only_new = Keys::from([(2, new.key())]);
        let pool = it.it.server.pool(APP).await;
        let both = Keys::from([(1, it.it.signing.key()), (2, new.key())]);
        let issuer = Issuer::new(pool.clone(), both, new.program(), common::producer());
        let content = it.content(&[(&invoice, "10")]);
        let request = it.request(Uuid::now_v7(), &content);
        issuer.await.unwrap().issue_as_seen(request).await.unwrap();
        it.tamper(change).await;
        if checks {
            let checker = Checker::new(it.it.server.pool(CHECKS).await, only_new);
            let result = checker.await.unwrap().verify(it.it.company.id).await;
            assert!(
                matches!(result, Err(IssueError::UnknownKey(1))),
                "{result:?}"
            );
        } else {
            let forgot = Issuer::new(pool, only_new, new.program(), common::producer());
            let content = it.content(&[(&invoice, "1")]);
            let request = it.request(Uuid::now_v7(), &content);
            let result = forgot.await.unwrap().issue_as_seen(request).await;
            assert!(
                matches!(result, Err(ReceiptError::Other(IssueError::Stopped))),
                "{change}: {result:?}"
            );
        }
        assert!(it.it.is_stopped().await, "{change}, {checks}");
    }
}

/// What was already found stops the company, even if Postgres can't read the next thing.
#[tokio::test]
async fn an_error_does_not_hide_a_change_that_was_found() {
    let mut it = receipts().await;
    let invoice = it.it.issue().await;
    let note = it.credit(&invoice, "1").await.unwrap();
    let receipt = it.receive(&invoice, "10").await;
    it.tamper(&format!(
        "update documents set customer_name = 'Outro' where id = '{}'",
        note.id
    ))
    .await;
    let mut admin = it.it.server.connect(ADMIN).await;
    let broken = format!(
        "create or replace function issued_receipt_json(p_receipt uuid) returns jsonb
             language plpgsql stable as $$ begin
                 if p_receipt = '{}' then raise exception 'broken'; end if;
                 return null;
             end $$",
        receipt.id
    );
    admin.execute(AssertSqlSafe(broken)).await.unwrap();
    let result = it.receive_again(&invoice, "5").await;
    assert!(
        matches!(result, Err(ReceiptError::Other(IssueError::Stopped))),
        "{result:?}"
    );
    it.tamper("delete from integrity_failures").await;
    let company = it.it.company.clone();
    let result = company.cancel(&it.it.issuer, invoice.id, "Engano").await;
    assert!(matches!(result, Err(IssueError::Stopped)), "{result:?}");
}

/// Cancelling a debit note that corrected the VAT also looks at its invoice and at the other notes.
#[tokio::test]
async fn an_unknown_key_does_not_hide_a_change_from_a_cancellation() {
    let mut it = receipts().await;
    let company = it.it.company.clone();
    let invoice = it.at_reduced_rate().await;
    let debit = company.add_series(&mut it.it.app, "ND", "D").await;
    let normal = [(1, "NOR", "23"), (2, "NOR", "23")];
    let added = it.correct_vat(debit, &invoice, &normal).await;
    let new = Signing::with_version(&it.it.server, 2);
    let pool = it.it.server.pool(APP).await;
    let both = Keys::from([(1, it.it.signing.key()), (2, new.key())]);
    let issuer = Issuer::new(pool.clone(), both, new.program(), common::producer());
    let content = it.content(&[(&invoice, "1")]);
    let request = it.request(Uuid::now_v7(), &content);
    issuer.await.unwrap().issue_as_seen(request).await.unwrap();
    it.tamper(&format!(
        "update documents set customer_name = 'Outro' where id = '{}'",
        invoice.id
    ))
    .await;
    // The key of the receipt isn't there.
    let only_old = Keys::from([(1, it.it.signing.key())]);
    let forgot = Issuer::new(pool, only_old, it.it.signing.program(), common::producer());
    let result = company
        .cancel(&forgot.await.unwrap(), added.id, "Engano")
        .await;
    assert!(matches!(result, Err(IssueError::Stopped)), "{result:?}");
}

/// The same when the receipt goes to a series that is still empty, whose last receipt can't show anything.
#[tokio::test]
async fn an_unknown_key_does_not_hide_a_change_from_another_series() {
    let mut it = receipts().await;
    let invoice = it.it.issue().await;
    // More than one, so that some come before the one that was changed, in any order.
    for amount in ["11", "12", "13", "14"] {
        it.receive(&invoice, amount).await;
    }
    let new = Signing::with_version(&it.it.server, 2);
    let pool = it.it.server.pool(APP).await;
    let both = Keys::from([(1, it.it.signing.key()), (2, new.key())]);
    let issuer = Issuer::new(pool.clone(), both, new.program(), common::producer());
    let content = it.content(&[(&invoice, "10")]);
    let request = it.request(Uuid::now_v7(), &content);
    issuer.await.unwrap().issue_as_seen(request).await.unwrap();
    it.tamper("update receipt_lines set amount = 9.00 where amount = 10")
        .await;
    let only_new = Keys::from([(2, new.key())]);
    let forgot = Issuer::new(pool, only_new, new.program(), common::producer());
    let other = ReceiptContent {
        series_id: it.it.company.add_series(&mut it.it.app, "RG", "S").await,
        ..it.content(&[(&invoice, "1")])
    };
    let request = it.request(Uuid::now_v7(), &other);
    let result = forgot.await.unwrap().issue_as_seen(request).await;
    assert!(
        matches!(result, Err(ReceiptError::Other(IssueError::Stopped))),
        "{result:?}"
    );
    assert!(it.it.is_stopped().await);
}

/// Despacho n.º 8632/2014, 3.4.3. Once someone confirms a clock that is behind, the last document of the
/// company can be older than others, so each thing is compared with its own time.
#[tokio::test]
async fn nothing_comes_before_what_it_depends_on() {
    let behind = [ReceiptWarning::ClockBehind];
    let mut it = receipts().await;
    let first = it.it.issue().await;
    let second = it.it.issue().await;
    // As if the clock had been an hour ahead for the first one, and then it was corrected.
    let mut ahead = Document {
        saved_at: first.saved_at + 3600,
        ..first
    };
    it.tamper("update documents set saved_at = saved_at + interval '1 hour' where number = 1")
        .await;
    it.it.replace(&mut ahead).await;
    let content = it.content(&[(&ahead, "1")]);
    let result = it.issue(&content).await;
    assert!(
        matches!(&result, Err(ReceiptError::NeedsConfirmation { warnings, .. }) if *warnings == behind),
        "{result:?}"
    );
    let request = ReceiptRequest {
        confirmed: &behind,
        ..it.request(Uuid::now_v7(), &content)
    };
    it.it.issuer.issue_as_seen(request).await.unwrap();
    let logged = "audit_log where action = 'confirmed a clock that is behind'";
    assert_eq!(it.count(logged).await, 1);

    // The same for a receipt that is cancelled, and for an invoice whose receipt was cancelled.
    let mut receipt = it.receive(&second, "2").await;
    receipt.saved_at += 3600;
    it.forge(&mut receipt).await;
    // First what someone has to correct, or they would confirm it and then be refused.
    let company = it.it.company.clone();
    let without_reason = CancelReceiptRequest {
        reason: " ",
        ..it.cancel_request(receipt.id, &company.chefe)
    };
    let result = it.it.issuer.cancel_receipt(without_reason).await;
    assert!(matches!(result, Err(IssueError::Invalid(_))), "{result:?}");
    let result = it.cancel(&receipt).await;
    let is_behind = |result: &Result<_, IssueError>| matches!(result, Err(IssueError::NeedsConfirmation { warnings: it, .. }) if *it == [Warning::ClockBehind]);
    assert!(is_behind(&result.map(drop)));
    let request = CancelReceiptRequest {
        confirmed: &[Warning::ClockBehind],
        ..it.cancel_request(receipt.id, &company.chefe)
    };
    it.it.issuer.cancel_receipt(request).await.unwrap();
    let result = company.cancel(&it.it.issuer, second.id, "Engano").await;
    assert!(is_behind(&result.map(drop)));

    // And for a debit note, whose receipts aren't the ones of its invoice.
    let series = company.add_series(&mut it.it.app, "ND", "D").await;
    let third = it.it.issue().await;
    let draft = company
        .note(&mut it.it.app, series, third.id, &[(1, "1", "2")])
        .await;
    let note = it.it.try_issue(draft).await.unwrap();
    // What is left of it also depends on the other notes of its invoice.
    let credit = it.credit(&third, "1").await.unwrap();
    let id = credit.id;
    it.tamper(&format!(
        "update documents set saved_at = saved_at + interval '1 hour' where id = '{id}'"
    ))
    .await;
    let mut ahead = Document {
        saved_at: credit.saved_at + 3600,
        ..credit
    };
    it.it.replace(&mut ahead).await;
    let other = ReceiptContent {
        series_id: company.add_series(&mut it.it.app, "RG", "S").await,
        ..it.content(&[(&note, "1")])
    };
    let result = it.issue(&other).await;
    assert!(
        matches!(&result, Err(ReceiptError::NeedsConfirmation { warnings, .. }) if *warnings == behind),
        "{result:?}"
    );
    let mut receipt = it.receive(&note, "1").await;
    receipt.saved_at += 3600;
    it.forge(&mut receipt).await;
    let request = CancelReceiptRequest {
        confirmed: &[Warning::ClockBehind],
        ..it.cancel_request(receipt.id, &company.chefe)
    };
    it.it.issuer.cancel_receipt(request).await.unwrap();
    let result = company.cancel(&it.it.issuer, note.id, "Engano").await;
    assert!(is_behind(&result.map(drop)));
}

/// What the application can call without going through its own checks.
#[tokio::test]
async fn the_database_only_takes_a_receipt_of_now() {
    let mut it = receipts().await;
    let invoice = it.it.issue().await;
    let receipt = it.receive(&invoice, "1").await;
    let company = it.it.company.clone();
    let now = "floor(extract(epoch from clock_timestamp()))::bigint";
    let key = it.it.signing.key_text();
    let issue = |saved_at: &str, more: &str| {
        format!(
            "select issue_receipt_with_sheet(receipt_json(r) || jsonb_build_object('id', uuidv7(), 'number', 2,
                 'document_number', 'RG R/2', 'atcud', 'RGR000000-2', 'saved_at', {saved_at}) || '{more}',
                 '{key}', (select sheet from receipt_sheets where receipt_id = r.id))
             from receipts r"
        )
    };
    let cancel = |saved_at: &str, user: &str| {
        format!(
            "select cancel_receipt(jsonb_build_object('receipt_id', '{}', 'user_code', '{user}',
                 'system_entry_date', '2026-12-28T10:00:00', 'saved_at', {saved_at}, 'reason', 'x',
                 'content_hash', encode(sha256(''), 'hex')))",
            receipt.id
        )
    };
    let later = format!("{now} + 3600");
    let time = "the time isn't the one of this transaction";
    for (sql, reason) in [
        (issue(&later, "{}"), time),
        (issue(now, "{\"lines\": []}"), "a receipt needs lines"),
        (cancel(&later, "chefe"), time),
        (
            cancel(now, "ana"),
            "only an administrator can cancel a receipt",
        ),
    ] {
        let error = company.run(&mut it.it.app, &sql).await.unwrap_err();
        let why = message(error);
        assert!(why.contains(reason), "{sql}: {why}");
    }
    company
        .run(&mut it.it.app, &issue(now, "{}"))
        .await
        .unwrap();
}

/// Whoever cancels without the application may not have locked the receipt. Someone else is taking the original.
#[tokio::test]
async fn the_database_waits_for_whoever_takes_the_original() {
    let mut it = receipts().await;
    let invoice = it.it.issue().await;
    let receipt = it.receive(&invoice, "1").await;
    let company = it.it.company.clone();
    let mut other = it.it.server.connect(APP).await;
    let takes = format!(
        "{}; select from lock_receipt('{}'); {}",
        company.begin(),
        receipt.id,
        company.takes_receipt(receipt.id)
    );
    let takes = sqlx::raw_sql(AssertSqlSafe(takes));
    other.execute(takes).await.unwrap();
    let cancel = format!(
        "select cancel_receipt(jsonb_build_object('receipt_id', '{}', 'user_code', 'chefe',
             'system_entry_date', '2026-12-28T10:00:00', 'reason', 'x',
             'saved_at', floor(extract(epoch from clock_timestamp()))::bigint,
             'content_hash', encode(sha256(''), 'hex')))",
        receipt.id
    );
    let ends = async {
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
        other.execute("commit").await.unwrap();
    };
    let cancelling = company.run_as(&company.chefe, &mut it.it.app, &cancel);
    let (result, ()) = tokio::join!(cancelling, ends);
    let why = message(result.unwrap_err());
    assert!(why.contains("nobody said where the original is"), "{why}");
    assert_eq!(it.count("receipt_cancellations").await, 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn cancelling_twice_at_the_same_time_cancels_once() {
    let mut it = receipts().await;
    let invoice = it.it.issue().await;
    let receipt = it.receive(&invoice, "1").await;
    let mut tasks = JoinSet::new();
    for _ in 0..4 {
        let (issuer, company) = (Arc::clone(&it.it.issuer), it.it.company.clone());
        let id = receipt.id;
        tasks.spawn(async move {
            let request = CancelReceiptRequest {
                company: company.id,
                session: &company.chefe,
                receipt: id,
                reason: "Engano",
                original_printed: false,
                original_recovered: false,
                confirmed: &[],
            };
            issuer.cancel_receipt(request).await
        });
    }
    let done: Vec<_> = tasks
        .join_all()
        .await
        .into_iter()
        .map(Result::unwrap)
        .collect();
    assert!(done.iter().all(|it| *it == done[0]));
    assert_eq!(it.count("receipt_cancellations").await, 1);
}

/// What is outstanding comes from them, so nobody waits for the daily check.
#[tokio::test]
async fn what_a_receipt_counts_with_has_to_be_intact() {
    for change in [
        // The invoice, another receipt of it, one that seems cancelled, and the last one of the series.
        "update documents set gross = 200.00, vat = 94.98",
        "update receipt_lines set amount = 1.00 where amount = 100",
        "insert into receipt_cancellations select company_id, id, 'chefe', now(), now(), 'x', sha256('')
             from receipts where number = 1",
        "delete from receipts where number = 2",
    ] {
        let mut it = receipts().await;
        let invoice = it.it.issue().await;
        let other = it.it.issue().await;
        it.receive(&invoice, "100").await;
        it.receive(&other, "1").await;
        it.tamper(change).await;
        // Without asking first, because that also stops the company.
        let content = it.content(&[(&invoice, "20")]);
        let request = it.request(Uuid::now_v7(), &content);
        let result = it.it.issuer.issue_as_seen(request).await;
        assert!(
            matches!(result, Err(ReceiptError::Other(IssueError::Stopped))),
            "{change}: {result:?}"
        );
        assert!(it.it.is_stopped().await, "{change}");
    }
}

/// An error half way doesn't hide what was already found.
#[tokio::test]
async fn a_changed_receipt_stops_the_company_even_if_the_check_fails() {
    let mut it = receipts().await;
    let invoice = it.it.issue().await;
    it.receive(&invoice, "1").await;
    it.series = it.it.company.add_series(&mut it.it.app, "RG", "S").await;
    it.receive(&invoice, "2").await;
    it.tamper("update receipts set waives_withholding = true where document_number = 'RG R/1'")
        .await;
    let mut owner = it.it.server.connect(OWNER).await;
    let broken =
        "create or replace function receipt_json(r receipts) returns jsonb language plpgsql stable as $$ begin
            if r.document_number ~ 'S/' then raise exception 'broken'; end if;
            return to_jsonb(r);
        end $$";
    owner.execute(broken).await.unwrap();
    let result = it.it.checker.verify(it.it.company.id).await;
    assert!(matches!(result, Err(IssueError::Database(_))), "{result:?}");
    assert!(it.it.is_stopped().await);
}

/// The same for a key that never signed anything, whatever the error is.
#[tokio::test]
async fn a_key_that_signed_nothing_is_found_even_if_the_check_fails() {
    // The second one is what Postgres says when it waited too long for somebody else.
    for error in ["P0001", "55P03"] {
        let mut it = receipts().await;
        let invoice = it.it.issue().await;
        let mut receipt = it.receive(&invoice, "1").await;
        it.series = it.it.company.add_series(&mut it.it.app, "RG", "S").await;
        it.receive(&invoice, "2").await;
        it.sign_with_nothing(&mut receipt).await;
        // Only for the next series.
        let mut admin = it.it.server.connect(ADMIN).await;
        let broken = format!(
            "alter function issued_receipt_json(uuid) rename to whole;
             create function issued_receipt_json(p_receipt uuid) returns jsonb language plpgsql stable as $$
             begin
                 if exists (select from receipts where id = p_receipt and document_number = 'RG S/1') then
                     raise exception 'broken' using errcode = '{error}';
                 end if;
                 return whole(p_receipt);
             end $$;
             grant execute on function issued_receipt_json(uuid) to public"
        );
        admin.execute(AssertSqlSafe(broken)).await.unwrap();
        let result = it.it.checker.verify(it.it.company.id).await;
        assert!(
            matches!(result, Err(IssueError::Database(_) | IssueError::Busy)),
            "{result:?}"
        );
        assert!(it.it.is_stopped().await, "{error}");
    }
}

/// Each series has its own problem, and a key that is really missing is still missing.
#[tokio::test]
async fn a_key_that_signed_nothing_hides_nothing_else() {
    let mut it = receipts().await;
    let invoice = it.it.issue().await;
    let other = it.it.issue().await;
    let new = Signing::with_version(&it.it.server, 2);
    let both = Keys::from([(1, it.it.signing.key()), (2, new.key())]);
    let pool = it.it.server.pool(APP).await;
    let issuer = Issuer::new(pool, both.clone(), new.program(), common::producer());
    let content = it.content(&[(&other, "1")]);
    let request = it.request(Uuid::now_v7(), &content);
    issuer.await.unwrap().issue_as_seen(request).await.unwrap();
    let mut signed = Vec::new();
    for code in ["S", "T", "U"] {
        it.series = it.it.company.add_series(&mut it.it.app, "RG", code).await;
        signed.push(it.receive(&invoice, "2").await);
    }
    for receipt in &mut signed {
        it.sign_with_nothing(receipt).await;
    }
    it.tamper("update receipts set waives_withholding = true where document_number = 'RG S/1'")
        .await;
    let company = it.it.company.id;
    // Without the key of the first one.
    let result = it.it.checker.verify(company).await;
    assert!(
        matches!(result, Err(IssueError::UnknownKey(2))),
        "{result:?}"
    );
    let checker = Checker::new(it.it.server.pool(CHECKS).await, both);
    let found = checker.await.unwrap().verify(company).await.unwrap();
    assert_eq!(
        found,
        [
            "RG S/1: the receipt isn't the one that was issued",
            "RG T/1: its key never signed anything",
            "RG U/1: its key never signed anything"
        ]
    );
}

/// After a debit note corrects the VAT, a credit note of everything also takes back what that one charged.
/// Then nobody owes anything.
#[tokio::test]
async fn crediting_everything_also_credits_the_vat_that_was_added() {
    let mut it = receipts().await;
    let company = it.it.company.clone();
    let invoice = it.at_reduced_rate().await;
    let debit = company.add_series(&mut it.it.app, "ND", "D").await;
    let normal = [(1, "NOR", "23"), (2, "NOR", "23")];
    let added = it.correct_vat(debit, &invoice, &normal).await;
    // 105.02 at 6% are 111.32, and at 23% are 129.17.
    assert_eq!((&*invoice.gross, &*added.gross), ("111.32", "17.85"));
    assert_eq!(it.balance(&invoice).await, "0.00 0.00 111.32 0.00");
    assert_eq!(it.balance(&added).await, "0.00 0.00 17.85 0.00");
    it.receive(&invoice, "111.32").await;

    let notes = company.add_series(&mut it.it.app, "NC", "N").await;
    let part = company
        .note(&mut it.it.app, notes, invoice.id, &[(1, "1.5", "10.01")])
        .await;
    let part = it.it.try_issue(part).await.unwrap();
    assert_eq!(part.gross, "18.47");
    // They should have paid 110.70 in total, so nothing is outstanding and 0.62 go back.
    assert_eq!(it.balance(&invoice).await, "0.62 111.32 0.00 0.62");
    assert_eq!(it.balance(&added).await, "17.85 0.00 0.00 0.00");
    let rest = company
        .note(&mut it.it.app, notes, invoice.id, &[(2, "2", "45")])
        .await;
    it.it.try_issue(rest).await.unwrap();
    assert_eq!(it.balance(&invoice).await, "111.32 111.32 0.00 111.32");
    assert_eq!(it.balance(&added).await, "17.85 0.00 0.00 0.00");
    let result = it.issue(&it.content(&[(&added, "17.85")])).await;
    assert_eq!(codes(result)[0].0, Code::NothingOutstanding);
    assert_eq!(it.verify().await, Vec::<String>::new());
}

fn after(amounts: [&str; 4]) -> Option<InvoiceAfter> {
    let [total, outstanding, to_return, debits] = amounts.map(Into::into);
    Some(InvoiceAfter {
        total,
        outstanding,
        to_return,
        withheld: None,
        outstanding_in_debit_notes: debits,
    })
}

/// Whoever writes a note sees what stays of the invoice before issuing it, and what the customer still has to pay.
#[tokio::test]
async fn whoever_writes_a_note_knows_what_the_invoice_has_after_it() {
    let mut it = receipts().await;
    let company = it.it.company.clone();
    let invoice = it.at_reduced_rate().await;
    let debit = company.add_series(&mut it.it.app, "ND", "D").await;
    let credit = company.add_series(&mut it.it.app, "NC", "N").await;
    let normal = [(1, "NOR", "23"), (2, "NOR", "23")];
    let added = it.correct_vat(debit, &invoice, &normal).await;
    it.receive(&invoice, "50").await;
    let issuer = Arc::clone(&it.it.issuer);
    let check = async |draft| {
        let check = issuer.check_draft(company.id, &company.ana, draft).await;
        check.unwrap()
    };
    let lines = |price: &'static str| [(1, "1.5", price)];
    let note = company
        .note(&mut it.it.app, credit, invoice.id, &lines("10.01"))
        .await;
    // 111.32 and 17.85, less 18.47. It first takes what the other one added, and then 0.62 of the invoice.
    let part = after(["110.70", "60.70", "0.00", "0.00"]);
    assert_eq!(check(note).await.invoice_after, part);
    // What is received meanwhile counts, and the draft is still the same.
    let paid = it.receive(&added, "10").await;
    let less = after(["110.70", "50.70", "0.00", "0.00"]);
    assert_eq!(check(note).await.invoice_after, less);
    it.cancel(&paid).await.unwrap();
    assert_eq!(check(note).await.invoice_after, part);
    // One that charges more is owed by itself: 1.5 at 1.00, with 23%.
    let more = company
        .note(&mut it.it.app, debit, invoice.id, &lines("1"))
        .await;
    let expected = after(["131.02", "61.32", "0.00", "19.70"]);
    let checked = check(more).await;
    assert_eq!(checked.totals.unwrap().gross, "1.85");
    assert_eq!(checked.invoice_after, expected);

    // Without a reason it can't be issued yet, but this is already known.
    let no_reason =
        "update drafts set correction_reason = null where corrects_document_id is not null";
    company.run(&mut it.it.app, no_reason).await.unwrap();
    let checked = check(note).await;
    assert_eq!((checked.problems.len(), checked.invoice_after), (1, part));
    // Nobody knows what it would take.
    let too_much = company
        .note(&mut it.it.app, credit, invoice.id, &lines("99"))
        .await;
    assert_eq!(check(too_much).await.invoice_after, None);
    let sale = company.draft(&mut it.it.app).await;
    assert_eq!(check(sale).await.invoice_after, None);
    // Nobody corrects a note, and it isn't what stays of an invoice.
    let more = company
        .note(&mut it.it.app, debit, invoice.id, &lines("1"))
        .await;
    let more = it.issue_note(more).await.unwrap();
    let over = company
        .note(&mut it.it.app, credit, more.id, &lines("0.5"))
        .await;
    let checked = check(over).await;
    assert!(!checked.problems.is_empty() && checked.totals.is_some());
    assert_eq!(checked.invoice_after, None);
    // Nobody owes anything of one that was cancelled.
    let other = it.it.issue().await;
    let note = company
        .note(&mut it.it.app, credit, other.id, &lines("10.01"))
        .await;
    company.cancel(&issuer, other.id, "Engano").await.unwrap();
    let checked = check(note).await;
    assert!(checked.totals.is_some());
    assert_eq!(checked.invoice_after, None);
}

/// Each debit note is received by itself, so the invoice says how much is missing in all of them. It's the same that anyone
/// gets by adding up what each one says.
#[tokio::test]
async fn an_invoice_says_what_is_outstanding_in_its_debit_notes() {
    let mut it = receipts().await;
    let company = it.it.company.clone();
    let issuer = Arc::clone(&it.it.issuer);
    let debit = company.add_series(&mut it.it.app, "ND", "D").await;
    let invoice = it.at_reduced_rate().await;
    let shown = async |document: Uuid| {
        let shown = issuer.document(company.id, &company.ana, document).await;
        shown.unwrap()
    };
    let all = async |notes: &[&Document]| {
        let mut sum = Decimal::new(0, 2);
        for note in notes {
            let note = shown(note.id).await;
            assert_eq!(note.outstanding_in_debit_notes, None);
            sum += parse_decimal(&note.outstanding.unwrap()).unwrap();
        }
        let found = shown(invoice.id).await.outstanding_in_debit_notes;
        assert_eq!(found.as_deref(), Some(&*sum.to_string()));
        sum.to_string()
    };
    assert_eq!(all(&[]).await, "0.00");
    // Two units that cost 2.00 more, and the VAT of the first line. Their amounts are added up in two ways.
    let more = [(2, "2", "2")];
    let more = company.note(&mut it.it.app, debit, invoice.id, &more).await;
    let more = it.issue_note(more).await.unwrap();
    assert_eq!(all(&[&more]).await, "4.24");
    let vat = it.correct_vat(debit, &invoice, &[(1, "NOR", "23")]).await;
    assert_eq!(all(&[&more, &vat]).await, "6.79");
    // Paid in part, and then whole.
    it.receive(&more, "1.24").await;
    assert_eq!(all(&[&more, &vat]).await, "5.55");
    let rest = it.receive(&vat, "2.55").await;
    assert_eq!(all(&[&more, &vat]).await, "3.00");
    it.cancel(&rest).await.unwrap();
    company.cancel(&issuer, vat.id, "Engano").await.unwrap();
    assert_eq!(all(&[&more]).await, "3.00");

    // Nobody receives of these.
    let cancelled = it.it.issue().await;
    let credit = it.credit(&cancelled, "1").await.unwrap();
    assert_eq!(shown(credit.id).await.outstanding_in_debit_notes, None);
    company.cancel(&issuer, credit.id, "Engano").await.unwrap();
    company
        .cancel(&issuer, cancelled.id, "Engano")
        .await
        .unwrap();
    assert_eq!(shown(cancelled.id).await.outstanding_in_debit_notes, None);
}

/// What the customer withheld never came in, and it's in what there is to give back. Whoever sold has to know how much.
#[tokio::test]
async fn says_how_much_was_withheld_of_each_document() {
    let mut it = receipts().await;
    let company = it.it.company.clone();
    let issuer = Arc::clone(&it.it.issuer);
    let credit = company.add_series(&mut it.it.app, "NC", "N").await;
    let debit = company.add_series(&mut it.it.app, "ND", "D").await;
    let (one, other) = (it.it.issue().await, it.it.issue().await);
    let shown = async |document: Uuid| {
        let shown = issuer.document(company.id, &company.ana, document).await;
        let shown = shown.unwrap();
        (shown.to_return, shown.withheld)
    };
    let nothing = |amount: &str| (Some(amount.to_string()), None);
    assert_eq!(shown(one.id).await, nothing("0.00"));
    // One receipt of the two, and each one has its own. Then another one, and one that was cancelled.
    let mut content = it.content(&[(&one, "80"), (&other, "90")]);
    content.withholdings = vec![
        withheld(one.id, "20"),
        withheld(other.id, "10.50"),
        ReceiptWithholding {
            kind: "IS".into(),
            description: "17.3.1".into(),
            ..withheld(one.id, "1.25")
        },
    ];
    it.issue(&content).await.unwrap();
    let more = |document: &Document, received, amount| ReceiptContent {
        withholdings: vec![withheld(document.id, amount)],
        ..it.content(&[(document, received)])
    };
    it.issue(&more(&one, "2", "3")).await.unwrap();
    let cancelled = it.issue(&more(&one, "1", "4")).await.unwrap().receipt;
    let with = |returned: &str, amount: &str| (Some(returned.into()), Some(amount.into()));
    assert_eq!(shown(one.id).await, with("0.00", "28.25"));
    it.cancel(&cancelled).await.unwrap();
    assert_eq!(shown(one.id).await, with("0.00", "24.25"));
    assert_eq!(shown(other.id).await, with("0.00", "10.50"));

    // The check of a note says it before, and it's the same afterwards, as `issue_note` compares.
    let all = [(1, "1.5", "10.01"), (2, "2", "45")];
    let note = company.note(&mut it.it.app, credit, one.id, &all).await;
    let check = issuer.check_draft(company.id, &company.ana, note).await;
    let after = check.unwrap().invoice_after.unwrap();
    assert_eq!(
        (&*after.to_return, after.withheld),
        ("106.25", Some("24.25".into()))
    );
    let note = it.issue_note(note).await.unwrap();
    assert_eq!(shown(one.id).await, with("106.25", "24.25"));
    assert_eq!(shown(note.id).await, (None, None));

    // Each debit note is received by itself.
    let lines = [(1, "1", "10")];
    let added = company.note(&mut it.it.app, debit, other.id, &lines).await;
    let added = it.issue_note(added).await.unwrap();
    assert_eq!(shown(added.id).await, nothing("0.00"));
    let content = ReceiptContent {
        withholdings: vec![withheld(added.id, "2.30")],
        ..it.content(&[(&added, "10")])
    };
    it.issue(&content).await.unwrap();
    assert_eq!(shown(added.id).await, with("0.00", "2.30"));
    assert_eq!(shown(other.id).await, with("0.00", "10.50"));
}

/// In the wrong kind of series, a correction of VAT would go the other way. Whoever sees an amount has to be able to
/// trust it, so there is none until the lines are right.
#[tokio::test]
async fn a_note_with_something_wrong_in_its_lines_says_nothing_of_the_invoice() {
    let mut it = receipts().await;
    let company = it.it.company.clone();
    let invoice = it.at_reduced_rate().await;
    let debit = company.add_series(&mut it.it.app, "ND", "D").await;
    let credit = company.add_series(&mut it.it.app, "NC", "N").await;
    for (series, to, problem) in [
        (credit, ("NOR", "23"), Some("other_kind_of_note")),
        (debit, ("NOR", "23"), None),
        (debit, ("ISE", "0"), Some("other_kind_of_note")),
        (credit, ("ISE", "0"), None),
        (credit, ("RED", "6"), Some("same_rate")),
    ] {
        let draft = it.vat_draft(series, &invoice, &[(1, to.0, to.1)]).await;
        let check = it.it.issuer.check_draft(company.id, &company.ana, draft);
        let check = check.await.unwrap();
        let found: Vec<_> = check.problems.iter().map(|it| it.code.code()).collect();
        assert_eq!(found, problem.into_iter().collect::<Vec<_>>());
        assert_eq!(check.invoice_after.is_some(), problem.is_none(), "{to:?}");
    }
}

/// `document_balance` reads all the notes of the invoice each time. However many debit notes there are, the check of
/// another note asks for it once, as whoever reads the invoice.
#[tokio::test]
async fn the_check_of_a_note_works_out_what_is_owed_only_once() {
    let mut it = receipts().await;
    let company = it.it.company.clone();
    let invoice = it.at_reduced_rate().await;
    let debit = company.add_series(&mut it.it.app, "ND", "D").await;
    let credit = company.add_series(&mut it.it.app, "NC", "N").await;
    for _ in 0..3 {
        it.correct_vat(debit, &invoice, &[(1, "NOR", "23")]).await;
        it.correct_vat(credit, &invoice, &[(1, "RED", "6")]).await;
        let more = company
            .note(&mut it.it.app, debit, invoice.id, &[(2, "1", "1")])
            .await;
        it.issue_note(more).await.unwrap();
    }
    let draft = company
        .note(&mut it.it.app, credit, invoice.id, &[(2, "1", "1")])
        .await;
    let mut admin = it.it.server.connect(ADMIN).await;
    let count = "alter role open_fatura_app set track_functions = 'pl'";
    admin.execute(count).await.unwrap();
    let mut calls = Vec::new();
    for asks in ["document", "check"] {
        admin.execute("select pg_stat_reset()").await.unwrap();
        let pool = it.it.server.pool_of(APP, 1).await;
        let keys = Keys::from([(1, it.it.signing.key())]);
        let signer = it.it.signing.program();
        let issuer = Issuer::new(pool.clone(), keys, signer, common::producer());
        let issuer = issuer.await.unwrap();
        if asks == "document" {
            let shown = issuer.document(company.id, &company.ana, invoice.id);
            assert!(shown.await.unwrap().outstanding.is_some());
        } else {
            let check = issuer.check_draft(company.id, &company.ana, draft).await;
            assert!(check.unwrap().invoice_after.is_some());
        }
        pool.execute(TELL_WHAT_IT_READ).await.unwrap();
        let called = "select calls from pg_stat_user_functions where funcname = 'document_balance'";
        calls.push(company.get::<i64>(&mut admin, called).await);
    }
    assert_eq!(calls, [1, 1]);
}

/// `document_balance` as it was before 0035_balances.sql, which worked out each document by itself. Slow, but simpler.
fn balance_of_each() -> String {
    let before = include_str!("../migrations/0034_invoice_receipts.sql");
    let (_, from) = before
        .split_once("create or replace function document_balance(")
        .unwrap();
    let (body, _) = from.split_once("end $$;").unwrap();
    format!("create function balance_of_each({body}end $$;")
}

/// The VAT of the same invoice, corrected many times. With twice as many notes there is twice as much to read, and not
/// four times or eight, as when each one read all the others.
#[tokio::test]
async fn an_invoice_with_many_notes_is_read_once() {
    let mut it = receipts().await;
    let company = it.it.company.clone();
    let invoice = it.at_reduced_rate().await;
    let debit = company.add_series(&mut it.it.app, "ND", "D").await;
    let credit = company.add_series(&mut it.it.app, "NC", "N").await;
    let mut admin = it.it.server.connect(ADMIN).await;
    let mut reads = Vec::new();
    for half in 0..2 {
        for _ in 0..12 {
            it.correct_vat(debit, &invoice, &[(1, "NOR", "23")]).await;
            it.correct_vat(credit, &invoice, &[(1, "RED", "6")]).await;
        }
        // So few rows would all be read each time, without looking for any.
        let index = "alter role open_fatura_app set enable_seqscan = off";
        admin.execute(index).await.unwrap();
        admin.execute("vacuum analyze").await.unwrap();
        admin.execute(TELL_WHAT_IT_READ).await.unwrap();
        let pool = it.it.server.pool_of(APP, 1).await;
        let keys = Keys::from([(1, it.it.signing.key())]);
        let signer = it.it.signing.program();
        let issuer = Issuer::new(pool.clone(), keys, signer, common::producer());
        let issuer = issuer.await.unwrap();
        let (company, ana) = (company.id, &company.ana);
        for asks in ["document", "outstanding"] {
            let before = it.it.rows_read_by(&pool).await;
            match asks {
                "document" => {
                    let shown = issuer.document(company, ana, invoice.id).await;
                    assert_eq!(shown.unwrap().outstanding.unwrap(), "111.32");
                }
                _ => {
                    let page = issuer
                        .list_outstanding(company, ana, Owed::Outstanding, None, None, 20)
                        .await;
                    assert_eq!(page.unwrap().items.len(), 1);
                }
            }
            reads.push((half, asks, it.it.rows_read_by(&pool).await - before));
        }
    }
    let (few, many) = reads.split_at(2);
    let is_twice =
        |((_, _, few), (_, _, many)): (&(_, _, i64), &(_, _, i64))| (1..few * 5 / 2).contains(many);
    assert!(few.iter().zip(many).all(is_twice), "{reads:?}");

    // A page with all of them. In a company with so little, Postgres would read all of it for each one.
    let without_triggers = "set session_replication_role = replica";
    admin.execute(without_triggers).await.unwrap();
    for (table, change) in [
        (
            "documents",
            "'id', {id}, 'number', n + 100, 'saved_at', to_timestamp(n)",
        ),
        ("document_lines", "'document_id', {id}"),
    ] {
        let change = change.replace("{id}", "lpad(to_hex(n), 32, '0')");
        let copies = format!(
            "insert into {table}
             select copy.* from (
                     select * from {table} where '{}' in (to_jsonb({table}) ->> 'id', to_jsonb({table}) ->> 'document_id')
                     limit 1
                 ) as one, generate_series(1, 5000) n,
                 jsonb_populate_record(null::{table}, to_jsonb(one) || jsonb_build_object({change})) as copy",
            invoice.id
        );
        assert_eq!(company.run(&mut admin, &copies).await.unwrap(), 5000);
    }
    admin.execute("vacuum analyze").await.unwrap();
    admin.execute(TELL_WHAT_IT_READ).await.unwrap();
    let pool = it.it.server.pool_of(APP, 1).await;
    let keys = Keys::from([(1, it.it.signing.key())]);
    let signer = it.it.signing.program();
    let issuer = Issuer::new(pool.clone(), keys, signer, common::producer());
    let issuer = issuer.await.unwrap();
    let before = it.it.rows_read_by(&pool).await;
    let page = issuer.list_documents(company.id, &company.ana, None, None, 49);
    let page = page.await.unwrap();
    assert_eq!(page.items.last().unwrap().id, invoice.id);
    let rows = it.it.rows_read_by(&pool).await - before;
    // What the invoice reads by itself, and a few of each one.
    let (_, _, by_itself) = many[0];
    assert!(
        (by_itself..by_itself * 5).contains(&rows),
        "{rows} rows, {reads:?}"
    );
}

/// Notes of every kind, receipts and cancellations, in any order. [`Receipts::issue_note`] compares each one with what is
/// read after it. What is owed of each document, worked out for all at once, is also the same as one by one.
#[tokio::test]
async fn whatever_came_before_a_note_the_invoice_has_what_its_check_said() {
    let mut it = receipts().await;
    let company = it.it.company.clone();
    let issuer = Arc::clone(&it.it.issuer);
    let debit = company.add_series(&mut it.it.app, "ND", "D").await;
    let credit = company.add_series(&mut it.it.app, "NC", "N").await;
    let paid = company.add_series(&mut it.it.app, "FR", "P").await;
    let mut state = 7_u64;
    let mut any = |below: usize| {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        usize::try_from(state >> 33).unwrap() % below
    };
    let mut owner = it.it.server.connect(OWNER).await;
    owner
        .execute(AssertSqlSafe(balance_of_each()))
        .await
        .unwrap();
    // Of all the documents, and also without each receipt.
    let differ = "with asked as (
            select d.id, r.id as receipt from documents d
                cross join lateral (
                    select null::uuid as id
                    union all
                    select l.receipt_id from receipt_lines l where l.document_id = d.id
                ) r
        )
        select count(*) from asked a
        where (select array_agg(b order by b) from document_balance(a.id, a.receipt) b)
            is distinct from (select array_agg(b order by b) from balance_of_each(a.id, a.receipt) b)";
    let (mut notes, mut returns, mut in_both, mut cancelled) = (0, 0, 0, 0);
    let mut answers = 0;
    let mut returns_of_paid = 0;
    for round in 0..7 {
        let invoice = match round {
            4 | 5 => it.paid_at_reduced_rate(paid, None).await,
            6 => it.paid_at_reduced_rate(paid, Some("26.25")).await,
            _ => it.at_reduced_rate().await,
        };
        let mut issued = vec![invoice.clone()];
        let mut received = Vec::new();
        for _ in 0..22 {
            let series = [credit, debit][any(2)];
            match any(6) {
                // Prices that don't end in cents.
                0..=2 => {
                    let price = ["0.333", "1.005", "4.1", "0.0149"][any(4)];
                    let line = [(1, "0.5", price), (2, "1", price)][any(2)];
                    let draft = company
                        .note(&mut it.it.app, series, invoice.id, &[line])
                        .await;
                    issued.extend(it.issue_if_right(draft).await);
                }
                3 => {
                    let rate = [("RED", "6"), ("INT", "13"), ("NOR", "23")][any(3)];
                    let line = [1, 2][any(2)];
                    let draft = it
                        .vat_draft(series, &invoice, &[(line, rate.0, rate.1)])
                        .await;
                    issued.extend(it.issue_if_right(draft).await);
                }
                4 => {
                    let paid = &issued[any(issued.len())];
                    let left = issuer.document(company.id, &company.ana, paid.id);
                    let left = left.await.unwrap().outstanding;
                    // Nothing of a credit note, or of what was cancelled.
                    let left = left.and_then(|it| parse_decimal(&it)).unwrap_or_default();
                    let part = to_cents(left / Decimal::from([1, 3][any(2)]));
                    if part > Decimal::ZERO {
                        received.push(it.receive(paid, &part.to_string()).await);
                    }
                }
                _ if any(2) == 0 && !received.is_empty() => {
                    let receipt = received.swap_remove(any(received.len()));
                    it.cancel(&receipt).await.unwrap();
                    cancelled += 1;
                }
                // Some of them have receipts, or others that came after.
                _ if issued.len() > 1 => {
                    let note = 1 + any(issued.len() - 1);
                    let result = company.cancel(&issuer, issued[note].id, "Engano").await;
                    cancelled += usize::from(result.is_ok());
                }
                _ => {}
            }
        }
        assert_eq!(company.get::<i64>(&mut it.it.app, differ).await, 0);
        notes += issued.len() - 1;
        answers += it.asks_as_before(invoice.id).await;
        let last = it.it.invoice_as_read(invoice.id).await;
        let to_return = usize::from(last.to_return != "0.00");
        if invoice.document_number.starts_with("FR ") {
            assert_eq!(last.outstanding, "0.00");
            returns_of_paid += to_return;
        } else {
            returns += to_return;
        }
        in_both += usize::from(last.outstanding_in_debit_notes != "0.00");
    }
    // If it stops trying them, it proves nothing.
    assert!(answers > 60, "{answers}");
    assert!(
        notes > 20 && cancelled > 8 && returns > 0 && returns_of_paid > 0 && in_both > 0,
        "{notes} {cancelled} {returns} {returns_of_paid} {in_both}"
    );

    // One that was credited whole, with and without the VAT that a note added, and one that was cancelled.
    for (corrected, withheld) in [(true, None), (false, Some("26.25"))] {
        let invoice = it.paid_at_reduced_rate(paid, withheld).await;
        if corrected {
            it.correct_vat(debit, &invoice, &[(1, "NOR", "23")]).await;
        }
        let whole = [(1, "1.5", "10.01"), (2, "2", "45")];
        let whole = company
            .note(&mut it.it.app, credit, invoice.id, &whole)
            .await;
        it.issue_note(whole).await.unwrap();
        // All that came in. The VAT that the note added was never paid.
        assert_eq!(it.balance(&invoice).await, "111.32 111.32 0.00 111.32");
    }
    let wrong = it.paid_at_reduced_rate(paid, None).await;
    company.cancel(&issuer, wrong.id, "Engano").await.unwrap();
    assert_eq!(company.get::<i64>(&mut it.it.app, differ).await, 0);
}

/// Someone corrected the rate by mistake, and corrected it back. The invoice was right, and may be paid.
#[tokio::test]
async fn a_correction_of_vat_that_was_undone_is_owed_by_nobody() {
    let mut it = receipts().await;
    let company = it.it.company.clone();
    let invoice = it.at_reduced_rate().await;
    let debit = company.add_series(&mut it.it.app, "ND", "D").await;
    let credit = company.add_series(&mut it.it.app, "NC", "N").await;
    // 15.02 and 90.00, from 6% to 23%.
    let both = [(1, "NOR", "23"), (2, "NOR", "23")];
    let added = it.correct_vat(debit, &invoice, &both).await;
    assert_eq!(added.gross, "17.85");
    // Until it's paid, what is outstanding is first of the invoice.
    let undone = it.correct_vat(credit, &invoice, &[(1, "RED", "6")]).await;
    assert_eq!(undone.gross, "2.55");
    assert_eq!(it.balance(&invoice).await, "0.00 0.00 111.32 0.00");
    assert_eq!(it.balance(&added).await, "2.55 0.00 15.30 0.00");
    it.receive(&invoice, "111.32").await;
    // The first line didn't need any VAT. It comes from the invoice, but the customer still owes more.
    let exempt = it.correct_vat(credit, &invoice, &[(1, "ISE", "0")]).await;
    assert_eq!(exempt.gross, "0.90");
    assert_eq!(it.balance(&invoice).await, "0.00 111.32 0.00 0.00");
    assert_eq!(it.balance(&added).await, "3.45 0.00 14.40 0.00");
    let result = invalid(it.issue(&it.content(&[(&added, "14.41")])).await);
    assert_eq!(result[0].value.as_deref(), Some("14.40"));
    let receipt = it.receive(&added, "14.40").await;
    assert_eq!(it.balance(&added).await, "3.45 14.40 0.00 0.00");
    // They had paid what they owed, so all of this goes back.
    let rest = it.correct_vat(credit, &invoice, &[(2, "RED", "6")]).await;
    assert_eq!(rest.gross, "15.30");
    assert_eq!(it.balance(&invoice).await, "15.30 111.32 0.00 15.30");
    assert_eq!(it.balance(&added).await, "3.45 14.40 0.00 0.00");
    it.cancel(&receipt).await.unwrap();
    // 0.90 more than what was owed.
    assert_eq!(it.balance(&invoice).await, "0.90 111.32 0.00 0.90");
    assert_eq!(it.balance(&added).await, "17.85 0.00 0.00 0.00");

    // One that was cancelled isn't part of the debt any more.
    let invoice = it.at_reduced_rate().await;
    let wrong = it.correct_vat(debit, &invoice, &both).await;
    let issuer = Arc::clone(&it.it.issuer);
    company.cancel(&issuer, wrong.id, "Engano").await.unwrap();
    assert_eq!(it.balance(&invoice).await, "0.00 0.00 111.32 0.00");
    let result = codes(it.issue(&it.content(&[(&wrong, "1")])).await);
    assert_eq!(
        result,
        [(Code::DocumentCancelled, "lines.document_id", Some(1))]
    );
    assert_eq!(it.verify().await, Vec::<String>::new());
}

/// A credit note from before the correction of the VAT can only be for the invoice. What it took may have been
/// given back already, and the program doesn't know, so the debit note is owed by itself.
#[tokio::test]
async fn what_was_credited_before_the_vat_was_corrected_is_of_the_invoice() {
    let mut it = receipts().await;
    let company = it.it.company.clone();
    let debit = company.add_series(&mut it.it.app, "ND", "D").await;
    let paid = it.at_reduced_rate().await;
    it.receive(&paid, "111.32").await;
    let closed = it.at_reduced_rate().await;
    for (invoice, settled) in [(&paid, "111.32"), (&closed, "95.40")] {
        let note = it.credit(invoice, "10.01").await.unwrap();
        assert_eq!(note.gross, "15.92");
        if settled == "95.40" {
            it.receive(invoice, settled).await;
        }
        let added = it.correct_vat(debit, invoice, &[(2, "NOR", "23")]).await;
        assert_eq!(added.gross, "15.30");
        let to_return = if settled == "95.40" { "0.00" } else { "15.92" };
        let expected = format!("15.92 {settled} 0.00 {to_return}");
        assert_eq!(it.balance(invoice).await, expected);
        assert_eq!(it.balance(&added).await, "0.00 0.00 15.30 0.00");
        it.receive(&added, "15.30").await;
        assert_eq!(it.balance(&added).await, "0.00 15.30 0.00 0.00");
        assert_eq!(it.balance(invoice).await, expected);
    }
    assert_eq!(it.verify().await, Vec::<String>::new());
}

/// Each correction keeps the notes that came before it, also the ones that were cancelled afterwards. So a later
/// one can have fewer, and only the other corrections in that list say which one came first.
#[tokio::test]
async fn cancelled_notes_do_not_change_the_order_of_the_corrections() {
    let mut it = receipts().await;
    let company = it.it.company.clone();
    let issuer = Arc::clone(&it.it.issuer);
    let debit = company.add_series(&mut it.it.app, "ND", "D").await;
    let invoice = it.at_reduced_rate().await;
    it.receive(&invoice, "111.32").await;
    let mut prices = Vec::new();
    for _ in 0..3 {
        let lines = [(2, "1", "1")];
        let draft = company
            .note(&mut it.it.app, debit, invoice.id, &lines)
            .await;
        prices.push(it.it.try_issue(draft).await.unwrap().id);
    }
    let first = it.correct_vat(debit, &invoice, &[(1, "NOR", "23")]).await;
    for price in prices {
        company.cancel(&issuer, price, "Engano").await.unwrap();
    }
    let note = it.credit(&invoice, "10.01").await.unwrap();
    assert_eq!(note.gross, "18.47");
    let second = it.correct_vat(debit, &invoice, &[(2, "NOR", "23")]).await;
    assert_eq!(it.balance(&first).await, "2.55 0.00 0.00 0.00");
    assert_eq!(it.balance(&second).await, "0.00 0.00 15.30 0.00");
    assert_eq!(it.balance(&invoice).await, "15.92 111.32 0.00 15.92");
}

/// Nothing that the person sees in the draft changed.
#[tokio::test]
async fn a_receipt_does_not_change_the_draft_of_a_note() {
    let mut it = receipts().await;
    let invoice = it.it.issue().await;
    let company = it.it.company.clone();
    let notes = company.add_series(&mut it.it.app, "NC", "N").await;
    let draft = company
        .note(&mut it.it.app, notes, invoice.id, &[(1, "1.5", "10.01")])
        .await;
    let before = it
        .it
        .issuer
        .draft(company.id, &company.ana, draft)
        .await
        .unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(1100)).await;
    let receipt = it.receive(&invoice, "1").await;
    it.cancel(&receipt).await.unwrap();
    let after = it
        .it
        .issuer
        .draft(company.id, &company.ana, draft)
        .await
        .unwrap();
    assert_eq!(before.fingerprint(), after.fingerprint());
}

/// The money came in, whatever the old invoice has. Nobody can issue one like this any more.
#[tokio::test]
async fn an_old_invoice_can_still_be_paid() {
    let mut it = receipts().await;
    let mut old = it.it.issue().await;
    old.customer_nif = "599999993\u{200b}".into();
    old.customer_name = "😀".into();
    it.tamper(&format!(
        "update documents set customer_nif = '{}', customer_name = '{}'",
        old.customer_nif, old.customer_name
    ))
    .await;
    it.it.replace(&mut old).await;
    let receipt = it.receive(&old, "1").await;
    assert_eq!(receipt.customer_nif, old.customer_nif);
    assert_eq!(receipt.customer_name, old.customer_name);
    assert_eq!(it.verify().await, Vec::<String>::new());
}

/// A debit note repeats what its invoice says, which may be from before the customer gave their NIF. A
/// receipt can't be corrected, so it takes the customer from the last invoice.
#[tokio::test]
async fn the_customer_is_the_one_of_the_last_invoice() {
    let mut it = receipts().await;
    let company = it.it.company.clone();
    let nif = |nif: &str| format!("update customers set nif = {nif}");
    company.run(&mut it.it.app, &nif("null")).await.unwrap();
    let without = it.it.issue().await;
    company
        .run(&mut it.it.app, &nif("'599999993'"))
        .await
        .unwrap();
    let with = it.it.issue().await;
    let series = company.add_series(&mut it.it.app, "ND", "D").await;
    let draft = company
        .note(&mut it.it.app, series, without.id, &[(1, "1", "2")])
        .await;
    let note = it.it.try_issue(draft).await.unwrap();
    assert_eq!(note.customer_nif, "999999990");
    // Something about the first one is the last thing that was saved.
    it.credit(&without, "1").await.unwrap();
    for lines in [
        [(&with, "1"), (&note, "1")],
        [(&without, "2"), (&with, "2")],
    ] {
        let receipt = it.issue(&it.content(&lines)).await.unwrap().receipt;
        assert_eq!(receipt.customer_nif, "599999993");
    }
    // Whatever the order in the request, or the clock: a NIF is only ever added.
    let mut ahead = Document {
        saved_at: without.saved_at + 3600,
        ..without.clone()
    };
    let id = without.id;
    it.tamper(&format!(
        "update documents set saved_at = saved_at + interval '1 hour' where id = '{id}'"
    ))
    .await;
    it.it.replace(&mut ahead).await;
    for lines in [
        [(&with, "4"), (&without, "4")],
        [(&without, "5"), (&with, "5")],
    ] {
        let content = it.content(&lines);
        let request = ReceiptRequest {
            confirmed: &[ReceiptWarning::ClockBehind],
            ..it.request(Uuid::now_v7(), &content)
        };
        let issued = it.it.issuer.issue_as_seen(request).await.unwrap();
        assert_eq!(issued.receipt.customer_nif, "599999993");
    }
    // One with an earlier date can be issued later, in another series.
    let sql = format!("select ({TODAY} - 5)::text");
    let before: String = it.it.company.get(&mut it.it.app, &sql).await;
    company
        .run(&mut it.it.app, &nif("'599999993'"))
        .await
        .unwrap();
    let mut other = company.clone();
    other.series[0] = company.add_series(&mut it.it.app, "FT", "Z").await;
    let sql = "update customers set address = 'Rua Nova'";
    company.run(&mut it.it.app, sql).await.unwrap();
    let draft = other.draft(&mut it.it.app).await;
    let sql = format!("update drafts set date = '{before}' where id = '{draft}'");
    company.run(&mut it.it.app, &sql).await.unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(1100)).await;
    let late = it.it.try_issue(draft).await.unwrap();
    assert!(late.date < with.date);
    let content = it.content(&[(&late, "3"), (&with, "3")]);
    let request = ReceiptRequest {
        confirmed: &[ReceiptWarning::ClockBehind],
        ..it.request(Uuid::now_v7(), &content)
    };
    let issued = it.it.issuer.issue_as_seen(request).await.unwrap();
    let receipt = issued.receipt;
    assert_eq!(receipt.customer_address, "Rua Nova");
}

/// The debit note that was issued last can be of the oldest invoice.
#[tokio::test]
async fn a_debit_note_is_as_old_as_its_invoice() {
    let mut it = receipts().await;
    let company = it.it.company.clone();
    let debit = company.add_series(&mut it.it.app, "ND", "D").await;
    let mut invoices = Vec::new();
    for address in ["Rua Velha", "Rua Nova"] {
        let sql = format!("update customers set address = '{address}'");
        company.run(&mut it.it.app, &sql).await.unwrap();
        invoices.push(it.it.issue().await);
        tokio::time::sleep(std::time::Duration::from_millis(1100)).await;
    }
    let mut notes = Vec::new();
    for invoice in invoices.iter().rev() {
        let lines = [(1, "1", "2")];
        let draft = company
            .note(&mut it.it.app, debit, invoice.id, &lines)
            .await;
        notes.push(it.it.try_issue(draft).await.unwrap());
        tokio::time::sleep(std::time::Duration::from_millis(1100)).await;
    }
    assert_eq!(notes[1].customer_address, "Rua Velha");
    for lines in [
        [(&notes[0], "1"), (&notes[1], "1")],
        [(&notes[0], "1.10"), (&invoices[0], "1.10")],
    ] {
        let receipt = it.issue(&it.content(&lines)).await.unwrap().receipt;
        assert_eq!(receipt.customer_address, "Rua Nova");
    }
}

/// The header of a receipt says who makes the program, as in an invoice.
#[tokio::test]
async fn no_receipt_without_who_makes_the_program() {
    let mut it = receipts().await;
    let invoice = it.it.issue().await;
    let content = it.content(&[(&invoice, "10.00")]);
    let id = Uuid::now_v7();
    let issued = it.it.issuer.issue_as_seen(it.request(id, &content)).await;
    let issued = issued.unwrap();
    for (nif, name) in [("", "x"), ("599999993", " ")] {
        let missing = Producer {
            nif: nif.into(),
            name: name.into(),
            ..common::producer()
        };
        let keys = Keys::from([(1, it.it.signing.key())]);
        let pool = it.it.server.pool(APP).await;
        let issuer = Issuer::new(pool, keys, it.it.signing.program(), missing)
            .await
            .unwrap();
        let other = it.content(&[(&invoice, "20.00")]);
        let result = issuer
            .issue_as_seen(it.request(Uuid::now_v7(), &other))
            .await;
        assert!(
            matches!(result, Err(ReceiptError::Other(IssueError::NoProducer))),
            "{result:?}"
        );
        // What already exists is still given.
        let again = issuer.issue_as_seen(it.request(id, &content)).await;
        assert_eq!(again.unwrap(), issued);
    }
}

/// A credit note at the same time always gets issued, and the receipt never has more than what it left.
#[tokio::test(flavor = "multi_thread")]
async fn a_receipt_and_a_credit_note_wait_for_each_other() {
    let mut it = receipts().await;
    let notes = it.it.company.add_series(&mut it.it.app, "NC", "N").await;
    for _ in 0..4 {
        let invoice = it.it.issue().await;
        let company = it.it.company.clone();
        let lines = [(1, "1.5", "10.01")];
        let draft = company
            .note(&mut it.it.app, notes, invoice.id, &lines)
            .await;
        let content = it.content(&[(&invoice, TOTAL)]);
        // The note can come in between.
        let request = it.request(Uuid::now_v7(), &content);
        let receiving = it.it.issuer.issue_as_seen(request);
        let (note, receipt) = tokio::join!(it.it.try_issue(draft), receiving);
        note.unwrap();
        let expected = match receipt {
            // The money came first, and a part has to be given back.
            Ok(_) => "18.47 129.17 0.00 18.47",
            // Whoever saw it before the note, or after.
            Err(ReceiptError::Changed) => "18.47 0.00 110.70 0.00",
            Err(ReceiptError::Invalid(problems)) => {
                assert_eq!(problems[0].code, Code::MoreThanOutstanding);
                "18.47 0.00 110.70 0.00"
            }
            Err(error) => panic!("{error:?}"),
        };
        assert_eq!(it.balance(&invoice).await, expected);
    }
}

/// The rules are also in the database, for whatever doesn't go through the application.
#[tokio::test]
async fn receipts_never_change() {
    let mut it = receipts().await;
    let another = it.it.issue().await;
    let invoice = it.it.issue().await;
    let content = ReceiptContent {
        payments: vec![it.payment("10")],
        ..withhold(it.content(&[(&invoice, "20")]), "10")
    };
    let receipt = it.issue(&content).await.unwrap().receipt;
    it.cancel(&receipt).await.unwrap();
    let company = it.it.company.clone();
    let mut owner = it.it.server.connect(OWNER).await;
    let mut app = it.it.server.connect(APP).await;
    for table in [
        "receipts",
        "receipt_lines",
        "receipt_payments",
        "receipt_withholdings",
        "receipt_cancellations",
    ] {
        for sql in [
            format!("update {table} set company_id = company_id"),
            format!("delete from {table}"),
            format!("truncate {table} cascade"),
        ] {
            let error = company.run(&mut owner, &sql).await.unwrap_err();
            assert!(message(error).contains("never change or go away"), "{sql}");
            let error = company.run(&mut app, &sql).await.unwrap_err();
            assert!(message(error).contains("permission denied"), "{sql}");
        }
    }
    for (table, columns) in [
        ("receipt_lines", &*format!("document_id = '{}'", another.id)),
        ("receipt_payments", "line_number = 9"),
        ("receipt_withholdings", "line_number = 9"),
    ] {
        let (column, value) = columns.split_once(" = ").unwrap();
        let sql = format!(
            "insert into {table} select (jsonb_populate_record(l,
                 jsonb_build_object('{column}', {value}, 'line_number', 9))).* from {table} l"
        );
        let error = company.run(&mut owner, &sql).await.unwrap_err();
        let why = message(error);
        assert!(why.contains("don't take new lines"), "{table}: {why}");
    }
    // Nobody writes them without the function.
    let error = company
        .run(&mut app, "insert into receipts select * from receipts")
        .await
        .unwrap_err();
    assert!(message(error).contains("permission denied"));
}

/// Postgres keeps plans in each connection. The ones made when the company had a few documents read every document
/// millions of times later, until Postgres counts them again.
#[tokio::test]
async fn a_company_that_grows_does_not_slow_down() {
    let mut it = receipts().await;
    let company = it.it.company.clone();
    let invoice = it.it.issue().await;
    it.receive(&invoice, "1").await;
    let mut app = it.it.server.connect(APP).await;
    let notes = company.add_series(&mut app, "NC", "N").await;
    let receipts = company.add_series(&mut app, "RG", "Q").await;
    let invoices = company.add_series(&mut app, "FT", "Q").await;
    let mut drafts = Vec::new();
    for _ in 0..8 {
        let draft = company.draft(&mut app).await;
        let sql = format!("update drafts set series_id = '{invoices}' where id = '{draft}'");
        company.run(&mut app, &sql).await.unwrap();
        drafts.push(draft);
    }
    let mut admin = it.it.server.connect(ADMIN).await;
    let without_triggers = "set session_replication_role = replica";
    admin.execute(without_triggers).await.unwrap();
    let pool = it.it.server.pool_of(APP, 1).await;
    let keys = Keys::from([(1, it.it.signing.key())]);
    let issuer = Issuer::new(
        pool.clone(),
        keys,
        it.it.signing.program(),
        common::producer(),
    );
    let issuer = issuer.await.unwrap();
    let mut before = 0;
    for (turn, draft) in drafts.into_iter().enumerate() {
        // After some calls, Postgres can plan without looking at the parameters.
        if turn == 7 {
            // Each document is corrected by another one and has its receipt.
            for (table, change) in [
        (
            "documents",
            "'id', {d}, 'number', n + 2, 'document_number', 'FT A/' || n + 2,
                 'saved_at', to_timestamp(n)",
        ),
        (
            "document_lines",
            "'document_id', {d}, 'corrects_document_id', {d}, 'corrects_line', 1,
                 'corrects_document_number', 'FT A/1', 'correction_reason', 'x', 'units_returned', true",
        ),
        (
            "receipts",
            "'id', {r}, 'number', n + 2, 'document_number', 'RG R/' || n + 2,
                 'saved_at', to_timestamp(n)",
        ),
        ("receipt_lines", "'receipt_id', {r}, 'document_id', {d}"),
        ("receipt_payments", "'receipt_id', {r}"),
    ] {
        let change = change
            .replace("{d}", "lpad(to_hex(n), 32, '0')")
            .replace("{r}", "lpad(to_hex(n + 1000000), 32, '0')");
        let copies = format!(
            "insert into {table}
             select copy.* from (select * from {table} limit 1) as one, generate_series(1, 5000) n,
                 jsonb_populate_record(
                     null::{table}, to_jsonb(one) || jsonb_build_object({change})
                 ) as copy"
        );
        company.run(&mut admin, &copies).await.unwrap();
    }
            admin.execute(TELL_WHAT_IT_READ).await.unwrap();
            before = it.it.rows_read_by(&pool).await;
        }
        let first = company.issue(&issuer, draft).await.unwrap();
        let note = company
            .note(&mut app, notes, first.id, &[(1, "1", "1")])
            .await;
        let note = company.issue(&issuer, note).await.unwrap();
        let content = ReceiptContent {
            series_id: receipts,
            ..it.content(&[(&first, "5")])
        };
        let request = ReceiptRequest {
            company: company.id,
            session: &company.ana,
            receipt: Uuid::now_v7(),
            content: &content,
            seen: None,
            confirmed: &[],
        };
        let receipt = issuer.issue_as_seen(request).await.unwrap().receipt;
        issuer
            .document(company.id, &company.ana, first.id)
            .await
            .unwrap();
        issuer
            .list_documents(company.id, &company.ana, None, None, 20)
            .await
            .unwrap();
        let cancel = CancelReceiptRequest {
            company: company.id,
            session: &company.chefe,
            receipt: receipt.id,
            reason: "Engano",
            original_printed: false,
            original_recovered: false,
            confirmed: &[],
        };
        issuer.cancel_receipt(cancel).await.unwrap();
        company.cancel(&issuer, note.id, "Engano").await.unwrap();
        company.cancel(&issuer, first.id, "Engano").await.unwrap();
    }
    let rows = it.it.rows_read_by(&pool).await - before;
    // Without the plans of before, about as many as the documents. With them, hundreds of millions.
    assert!((1..50_000).contains(&rows), "{rows} rows");
}
