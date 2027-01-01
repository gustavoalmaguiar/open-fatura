// SPDX-License-Identifier: AGPL-3.0-or-later
//! An invoice in the place of another that was wrong (AT, Ofício-Circulado n.º 25131/2026, points 65 and 66).
#![allow(clippy::unwrap_used)]

mod common;

use common::{
    ADMIN, APP, NAMELESS, OWNER, PERSON_NIF, Setup, TELL_WHAT_IT_READ, assert_intact, message,
    producer, setup,
};
use open_fatura_servidor::{
    CancelRequest, CorrectionError, CustomerChoice, CustomerOnPaper, Document, DocumentWarning,
    ExportRequest, FieldProblem, IssueError, IssueReplacement, Issued, Issuer, Keys, NewNote,
    Period, ReceiptContent, ReceiptContentLine, ReceiptContentPayment, ReceiptRequest,
    ReplacementCheck, ReplacementContent, ReplacementError, ReplacementNote, ReplacementWarning,
    Session,
};
use sqlx::{Connection, Executor};
use std::sync::Arc;
use std::time::Duration;
use tokio::task::JoinSet;
use tokio::time::sleep;
use uuid::Uuid;

/// A company with an invoice for the wrong customer, and the record of the right one.
struct Wrong {
    it: Setup,
    credit: Uuid,
    invoice: Document,
    right: Uuid,
}

async fn wrong() -> Wrong {
    let mut it = setup().await;
    let credit = it.company.add_series(&mut it.app, "NC", "N").await;
    let right = customer(&mut it, "C9", "Cliente Certo").await;
    let draft = it.company.draft(&mut it.app).await;
    // It was delivered before the invoice.
    run(
        &mut it,
        "update draft_lines set tax_point_date = '2026-01-02' where line_number = 1",
    )
    .await;
    let invoice = it.try_issue(draft).await.unwrap();
    Wrong {
        it,
        credit,
        invoice,
        right,
    }
}

async fn run(it: &mut Setup, sql: &str) {
    it.company.run(&mut it.app, sql).await.unwrap();
}

async fn customer(it: &mut Setup, code: &str, name: &str) -> Uuid {
    let (id, company) = (Uuid::now_v7(), it.company.id);
    let sql = format!(
        "insert into customers (company_id, id, code, name, address, city, postal_code, country)
             values ('{company}', '{id}', '{code}', '{name}', 'Rua B, 2', 'Porto', '4000-001', 'PT')"
    );
    run(it, &sql).await;
    id
}

fn on_paper(document: &Document) -> CustomerOnPaper {
    let document = document.clone();
    CustomerOnPaper {
        id: document.customer_id,
        nif: document.customer_nif,
        name: document.customer_name,
        address: document.customer_address,
        city: document.customer_city,
        postal_code: document.customer_postal_code,
        country: document.customer_country,
    }
}

impl Wrong {
    fn content(&self) -> ReplacementContent {
        ReplacementContent {
            invoice: self.invoice.id,
            series: self.it.company.series[0],
            customer: CustomerChoice::Record(self.right),
            note: ReplacementNote::New(NewNote {
                id: Uuid::now_v7(),
                series: self.credit,
                reason: "Cliente errado".into(),
            }),
            undone_notes: Vec::new(),
        }
    }

    /// The same, after someone credited everything.
    fn after(&self, note: Uuid) -> ReplacementContent {
        ReplacementContent {
            note: ReplacementNote::Issued(note),
            ..self.content()
        }
    }

    async fn check(&self, content: &ReplacementContent) -> ReplacementCheck {
        let company = &self.it.company;
        let check =
            self.it
                .issuer
                .check_replacement(company.id, &company.ana, Uuid::now_v7(), content);
        check.await.unwrap()
    }

    async fn try_issue(
        &self,
        id: Uuid,
        content: &ReplacementContent,
        seen: &str,
        confirmed: &[ReplacementWarning],
    ) -> Result<(), ReplacementError> {
        let request = IssueReplacement {
            company: self.it.company.id,
            session: &self.it.company.ana,
            invoice: id,
            content,
            seen,
            confirmed,
        };
        self.it.issuer.issue_replacement(request).await
    }

    /// Issues it as someone who saw the check and confirmed what it asked.
    async fn replace(&self, content: &ReplacementContent) -> (Document, Document) {
        let check = self.check(content).await;
        assert_eq!(told(&check), []);
        let id = Uuid::now_v7();
        let result = self
            .try_issue(id, content, &check.fingerprint, &check.to_confirm)
            .await;
        result.unwrap();
        let (note, invoice) = (self.get(content.note_id()).await, self.get(id).await);
        // Whoever saw the check saw who each one is for.
        assert_eq!(check.customer, Some(on_paper(&invoice)));
        assert_eq!(check.wrong_customer, Some(on_paper(&note)));
        assert_eq!(
            (&check.note.unwrap().gross, &check.invoice.unwrap().gross),
            (&note.gross, &invoice.gross)
        );
        (note, invoice)
    }

    async fn shown(&self, id: Uuid) -> open_fatura_servidor::ShownDocument {
        let company = &self.it.company;
        self.it
            .issuer
            .document(company.id, &company.ana, id)
            .await
            .unwrap()
    }

    async fn get(&self, id: Uuid) -> Document {
        let Issued { document, .. } = self.shown(id).await.issued;
        document
    }

    /// The numbers of every document, and how many drafts there are.
    async fn saved(&mut self) -> (Vec<String>, i64) {
        let it = &mut self.it;
        let numbers = "select coalesce(array_agg(document_number order by document_number), '{}') from documents";
        let numbers = it.company.get(&mut it.app, numbers).await;
        let drafts = it
            .company
            .get(&mut it.app, "select count(*) from drafts")
            .await;
        (numbers, drafts)
    }

    /// What the database says of the new invoice after someone changes something behind its back. Nothing stays changed.
    async fn check_after(&self, new: Uuid, change: &str) -> Result<(), String> {
        let company = self.it.company.id;
        let mut admin = self.it.server.connect(ADMIN).await;
        let mut tx = admin.begin().await.unwrap();
        let changed = format!(
            "set local session_replication_role = replica; {change};
             set local session_replication_role = origin;
             select set_config('open_fatura.company_id', '{company}', true)"
        );
        tx.execute(sqlx::AssertSqlSafe(changed)).await.unwrap();
        let check = format!("select check_replacement(d) from documents d where d.id = '{new}'");
        let result = tx.execute(sqlx::AssertSqlSafe(check)).await;
        result.map(drop).map_err(message)
    }

    /// Cancels a document without the application, with a cancellation like this one.
    async fn cancel_in_database(
        &self,
        document: Uuid,
        like_this: &open_fatura_servidor::Cancellation,
    ) -> Result<(), String> {
        let cancellation = serde_json::to_string(&open_fatura_servidor::Cancellation {
            document_id: document,
            ..like_this.clone()
        });
        let cancel = format!(
            "select cancel_document(jsonb_set('{}', '{{saved_at}}',
                 to_jsonb(floor(extract(epoch from now()))::bigint)))",
            cancellation.unwrap()
        );
        let (company, mut app) = (&self.it.company, self.it.server.connect(APP).await);
        let result = company.run_as(&company.chefe, &mut app, &cancel).await;
        result.map(drop).map_err(message)
    }

    /// An invoice with the wrong rate in its two lines, and the note that corrects it.
    async fn invoice_with_wrong_rate(
        &mut self,
        series: Uuid,
        wrong: (&str, u8),
        right: (&str, u8),
    ) -> Document {
        self.invoice_at(wrong).await;
        self.correct_rate(series, wrong, right).await
    }

    async fn invoice_at(&mut self, wrong: (&str, u8)) {
        let first = self.it.company.draft(&mut self.it.app).await;
        let rate = format!(
            "update draft_lines set vat_category = '{}', vat_percent = {} where draft_id = '{first}'",
            wrong.0, wrong.1
        );
        run(&mut self.it, &rate).await;
        self.invoice = self.it.try_issue(first).await.unwrap();
    }

    async fn correct_rate(
        &mut self,
        series: Uuid,
        wrong: (&str, u8),
        right: (&str, u8),
    ) -> Document {
        let (company, draft) = (self.it.company.id, Uuid::now_v7());
        let mut sql = format!(
            "insert into drafts (company_id, id, series_id, corrects_document_id, correction_reason,
                     price_without_vat)
                 values ('{company}', '{draft}', '{series}', '{}', 'Taxa', {})",
            self.invoice.id,
            right.1 > wrong.1
        );
        for line in [1, 2] {
            sql += &format!(
                ";insert into draft_lines (company_id, draft_id, line_number, corrects_line, corrects_vat,
                         vat_category, vat_percent)
                     values ('{company}', '{draft}', {line}, {line}, true, '{}', {})",
                right.0, right.1
            );
        }
        run(&mut self.it, &sql).await;
        self.it.try_issue(draft).await.unwrap()
    }

    /// Someone pays this much of a document.
    async fn pay(&mut self, document: &Document, amount: &str) {
        let series = self
            .it
            .company
            .add_series(&mut self.it.app, "RG", "R")
            .await;
        let receipt = ReceiptContent {
            series_id: series,
            date: Some(document.date.clone()),
            lines: vec![ReceiptContentLine {
                document_id: document.id,
                received: amount.into(),
            }],
            payments: vec![ReceiptContentPayment {
                mechanism: "TB".into(),
                amount: Some(amount.into()),
                date: document.date.clone(),
            }],
            withholdings: Vec::new(),
            waives_withholding: false,
        };
        let (company, id) = (&self.it.company, Uuid::now_v7());
        let seen = self
            .it
            .issuer
            .check_receipt(company.id, &company.ana, id, &receipt);
        let seen = seen.await.unwrap().fingerprint;
        let request = ReceiptRequest {
            company: company.id,
            session: &company.ana,
            receipt: id,
            content: &receipt,
            seen: Some(&seen),
            confirmed: &[],
        };
        self.it.issuer.issue_receipt(request).await.unwrap();
    }

    /// A credit note that leaves the units with the customer.
    async fn lower(&mut self, lines: &[(u16, &str, &str)]) -> Document {
        let it = &mut self.it;
        let company = &it.company;
        let note = company.note(&mut it.app, self.credit, self.invoice.id, lines);
        let note = note.await;
        let stay =
            format!("update draft_lines set units_returned = false where draft_id = '{note}'");
        run(it, &stay).await;
        it.try_issue(note).await.unwrap()
    }

    async fn credit(&mut self, lines: &[(u16, &str, &str)]) -> Document {
        let it = &mut self.it;
        let draft = it
            .company
            .note(&mut it.app, self.credit, self.invoice.id, lines)
            .await;
        it.try_issue(draft).await.unwrap()
    }

    /// An invoice with these quantities and prices, instead of the one that there was.
    async fn invoice_of(&mut self, lines: &[(&str, &str)]) {
        let it = &mut self.it;
        let draft = it.company.draft(&mut it.app).await;
        let mut sql = format!("delete from draft_lines where draft_id = '{draft}';");
        for (number, (quantity, price)) in (1..).zip(lines) {
            sql += &format!(
                "insert into draft_lines (company_id, draft_id, line_number, product_id, quantity, unit_price,
                         vat_category, vat_percent, tax_point_date)
                     values ('{}', '{draft}', {number}, '{}', {quantity}, {price}, 'NOR', 23, '2026-01-02');",
                it.company.id, it.company.product
            );
        }
        run(it, &sql).await;
        self.invoice = it.try_issue(draft).await.unwrap();
    }
}

/// What keeps it from being issued: the code, the field and the value.
fn told(check: &ReplacementCheck) -> Vec<(&str, &str, &str)> {
    let problems = check.problems.iter();
    let told = problems.map(|it| {
        (
            it.code.code(),
            it.field.unwrap_or_default(),
            it.value.as_deref().unwrap_or_default(),
        )
    });
    told.collect()
}

const CLOCK: ReplacementWarning = ReplacementWarning::Document(DocumentWarning::ClockBehind);

#[tokio::test]
async fn the_new_invoice_only_changes_the_customer() {
    let mut it = wrong().await;
    let content = it.content();
    let before = it.saved().await;
    let check = it.check(&content).await;
    assert_eq!(told(&check), []);
    assert_eq!(check.to_confirm, []);
    let sold: Vec<_> = check
        .lines
        .iter()
        .map(|it| it.tax_point_date.as_str())
        .collect();
    assert_eq!(sold, ["2026-01-02", &it.invoice.date]);
    // Checking saves nothing, and what the person saw is what comes out.
    assert_eq!(it.saved().await, before);

    let (note, new) = it.replace(&content).await;
    assert_eq!(
        (&*note.document_number, &*new.document_number),
        ("NC N/1", "FT A/2")
    );
    assert_eq!(
        (&note.net, &note.vat, &note.gross),
        (&it.invoice.net, &it.invoice.vat, &it.invoice.gross)
    );
    assert_eq!(new.taxes, it.invoice.taxes);
    assert_eq!(note.customer_name, it.invoice.customer_name);
    assert_eq!(
        (&*new.customer_name, &*new.customer_city),
        ("Cliente Certo", "Porto")
    );
    // It says which one it corrects, and when the sale was (point 66).
    assert_eq!(new.replaces_document_id, Some(it.invoice.id));
    assert_eq!(new.replaces_document_number.as_deref(), Some("FT A/1"));
    assert_eq!(new.replaces_document_date.as_ref(), Some(&it.invoice.date));
    assert_eq!(new.replaces_note_id, Some(note.id));
    for (new, old) in new.lines.iter().zip(&it.invoice.lines) {
        let number = |it: &str| open_fatura_motor::parse_decimal(it).unwrap();
        let of = |it: &open_fatura_servidor::DocumentLine| {
            let texts = [&it.description, &it.tax_point_date].map(String::clone);
            let numbers = [&it.quantity, &it.unit_price, &it.discount_percent];
            (it.product_id, texts, numbers.map(|it| number(it)))
        };
        assert_eq!(of(new), of(old));
    }
    assert_eq!(it.saved().await.1, 0);
    let shown = it.shown(it.invoice.id).await;
    assert_eq!(shown.replaced_by.map(|it| it.id), Some(new.id));
    assert_eq!(shown.outstanding.as_deref(), Some("0.00"));
    assert!(it.shown(new.id).await.replaced_by.is_none());
    assert_intact(&it.it.server, &it.it.signing, 3).await;
}

/// The invoice was for someone who only gave the NIF, and it should have had the name of a company. Or the other way.
#[tokio::test]
async fn whoever_has_no_name_can_be_the_wrong_one_or_the_right_one() {
    let mut it = wrong().await;
    let nameless = format!("{NAMELESS} where id = '{}'", it.right);
    run(&mut it.it, &nameless).await;
    let content = it.content();
    let check = it.check(&content).await;
    assert_eq!(told(&check), []);
    assert_eq!(check.customer.as_ref().unwrap().name, "Omisso");
    let (note, new) = it.replace(&content).await;
    assert_eq!(note.customer_name, it.invoice.customer_name);
    assert_eq!(
        (&*new.customer_name, &*new.customer_nif),
        ("Omisso", PERSON_NIF)
    );
    // They have the same NIF, and only one of them says the name.
    let named = customer(&mut it.it, "C3", "Pessoa de Exemplo").await;
    let nif = format!("update customers set nif = '{PERSON_NIF}' where id = '{named}'");
    run(&mut it.it, &nif).await;
    let mut again = it;
    again.invoice = new;
    again.right = named;
    let (note, new) = again.replace(&again.content()).await;
    assert_eq!(
        (&*note.customer_name, &*new.customer_name),
        ("Omisso", "Pessoa de Exemplo")
    );
    assert_intact(&again.it.server, &again.it.signing, 5).await;
}

/// The answer gets lost, and the screen sends it again.
#[tokio::test]
async fn asking_again_gives_the_same_two() {
    let mut it = wrong().await;
    let content = it.content();
    let (seen, id) = (it.check(&content).await.fingerprint, Uuid::now_v7());
    it.try_issue(id, &content, &seen, &[]).await.unwrap();
    let saved = it.saved().await;
    // What it shows changed with it, and that isn't a reason to refuse.
    it.try_issue(id, &content, &seen, &[]).await.unwrap();
    // The same identifiers for something else, or the same invoice with others.
    let other_note = ReplacementContent {
        note: it.content().note,
        ..content.clone()
    };
    for (id, content) in [
        (id, &other_note),
        (Uuid::now_v7(), &content),
        (Uuid::now_v7(), &it.content()),
        (content.note_id(), &it.content()),
        (it.invoice.id, &content),
    ] {
        let again = it.try_issue(id, content, &seen, &[]).await;
        assert!(
            matches!(again, Err(ReplacementError::AlreadyReplaced)),
            "{again:?}"
        );
    }
    assert_eq!(it.saved().await, saved);
    assert_eq!(
        told(&it.check(&it.content()).await),
        [("replaced", "invoice_id", "FT A/2")]
    );
}

/// Two people correct the same invoice, and the same person sends it many times.
#[tokio::test]
async fn only_one_takes_the_place() {
    let mut it = wrong().await;
    let contents = [it.content(), it.content(), it.content()];
    let mut asking = JoinSet::new();
    let (company, session) = (it.it.company.id, it.it.company.ana.expose());
    for content in contents {
        let (seen, id) = (it.check(&content).await.fingerprint, Uuid::now_v7());
        for _ in 0..3 {
            let (issuer, content, seen) =
                (Arc::clone(&it.it.issuer), content.clone(), seen.clone());
            let session = Session::parse(&session).unwrap();
            asking.spawn(async move {
                let request = IssueReplacement {
                    company,
                    session: &session,
                    invoice: id,
                    content: &content,
                    seen: &seen,
                    confirmed: &[CLOCK],
                };
                (id, issuer.issue_replacement(request).await)
            });
        }
    }
    let mut done = Vec::new();
    while let Some(result) = asking.join_next().await {
        match result.unwrap() {
            (id, Ok(())) => done.push(id),
            (_, Err(ReplacementError::AlreadyReplaced)) => {}
            (_, Err(error)) => panic!("{error:?}"),
        }
    }
    // The three requests of one of them.
    assert_eq!(done.len(), 3);
    assert!(done.iter().all(|it| *it == done[0]));
    assert_eq!(
        it.saved().await,
        (vec!["FT A/1".into(), "FT A/2".into(), "NC N/1".into()], 0)
    );
    assert_intact(&it.it.server, &it.it.signing, 3).await;
}

/// Everyone who locks two series does it in the same order, whichever is the one of the note.
#[tokio::test]
async fn others_can_issue_and_cancel_at_the_same_time() {
    const EACH: usize = 6;
    let mut it = wrong().await;
    let (company, series) = (it.it.company.id, it.it.company.series[0]);
    // The second one has the opposite order.
    let other = it.it.company.add_series(&mut it.it.app, "NC", "0").await;
    let mut asking = JoinSet::new();
    let ana = it.it.company.ana.expose();
    for number in 0..EACH {
        let wrong = it.it.issue().await;
        let content = ReplacementContent {
            invoice: wrong.id,
            series: it.it.company.series[number % 2],
            note: ReplacementNote::New(NewNote {
                id: Uuid::now_v7(),
                series: [it.credit, other][number / 2 % 2],
                reason: "Cliente errado".into(),
            }),
            ..it.content()
        };
        let seen = it.check(&content).await.fingerprint;
        let (issuer, session) = (Arc::clone(&it.it.issuer), Session::parse(&ana).unwrap());
        asking.spawn(async move {
            let request = IssueReplacement {
                company,
                session: &session,
                invoice: Uuid::now_v7(),
                content: &content,
                seen: &seen,
                confirmed: &[CLOCK],
            };
            issuer.issue_replacement(request).await.unwrap();
        });
    }
    for _ in 0..EACH {
        let to_issue = it.it.company.draft(&mut it.it.app).await;
        let to_cancel = it.it.issue().await.id;
        let seen = it
            .it
            .issuer
            .draft(company, &it.it.company.ana, to_issue)
            .await
            .unwrap()
            .fingerprint();
        let (issuer, session) = (Arc::clone(&it.it.issuer), Session::parse(&ana).unwrap());
        asking.spawn(async move {
            let request = open_fatura_servidor::IssueRequest {
                company,
                session: &session,
                draft: to_issue,
                seen: &seen,
                confirmed: &[DocumentWarning::ClockBehind],
            };
            issuer.issue(request).await.unwrap();
        });
        let (issuer, chefe) = (Arc::clone(&it.it.issuer), it.it.company.chefe.expose());
        asking.spawn(async move {
            let request = open_fatura_servidor::CancelRequest {
                company,
                session: &Session::parse(&chefe).unwrap(),
                document: to_cancel,
                reason: "Engano",
                original_printed: false,
                original_recovered: false,
                confirmed: &[DocumentWarning::ClockBehind],
            };
            issuer.cancel(request).await.unwrap();
        });
    }
    while let Some(result) = asking.join_next().await {
        result.unwrap();
    }
    let count = format!("select count(*) from documents where series_id = '{series}'");
    let count: i64 = it.it.company.get(&mut it.it.app, &count).await;
    let all = i64::try_from(1 + EACH * 5).unwrap();
    assert!(count > 0 && count < all);
    assert_intact(&it.it.server, &it.it.signing, all).await;
}

/// The note takes a while to be saved, after it's signed. Gives what came out, once `meanwhile` is done.
async fn while_the_note_is_saved(
    it: &mut Wrong,
    id: Uuid,
    content: &ReplacementContent,
    seen: &str,
    meanwhile: impl AsyncFnOnce(&mut Setup),
) -> Result<(), ReplacementError> {
    let mut admin = it.it.server.connect(ADMIN).await;
    let slow = "create function slow() returns trigger language plpgsql as
            'begin perform pg_sleep(1); return new; end';
        create trigger slow before insert on documents for each row
            when (new.document_number like 'NC%') execute function slow()";
    admin.execute(slow).await.unwrap();
    let issuing = {
        let (issuer, content) = (Arc::clone(&it.it.issuer), content.clone());
        let (seen, ana) = (seen.to_string(), it.it.company.ana.expose());
        let company = it.it.company.id;
        tokio::spawn(async move {
            let request = IssueReplacement {
                company,
                session: &Session::parse(&ana).unwrap(),
                invoice: id,
                content: &content,
                seen: &seen,
                confirmed: &[],
            };
            issuer.issue_replacement(request).await
        })
    };
    let is_saving = "select exists (select from pg_stat_activity where wait_event = 'PgSleep')";
    let mut saving = false;
    while !saving {
        let asked = sqlx::query_scalar(is_saving).fetch_one(&mut admin);
        saving = asked.await.unwrap();
        sleep(Duration::from_millis(10)).await;
    }
    meanwhile(&mut it.it).await;
    let result = issuing.await.unwrap();
    let gone = "drop trigger slow on documents; drop function slow";
    admin.execute(gone).await.unwrap();
    result
}

/// The two are issued, or none is.
#[tokio::test]
async fn a_failure_between_the_two_leaves_nothing() {
    let mut it = wrong().await;
    let content = it.content();
    let (seen, id) = (it.check(&content).await.fingerprint, Uuid::now_v7());
    let before = it.saved().await;
    let kill = async |it: &mut Setup| it.signing.kill();
    let result = while_the_note_is_saved(&mut it, id, &content, &seen, kill).await;
    let expected =
        |it: &ReplacementError| matches!(it, ReplacementError::Other(IssueError::Signer(_)));
    assert!(result.as_ref().is_err_and(expected), "{result:?}");
    assert_eq!(it.saved().await, before);

    // The same request goes on from the start, with the same numbers.
    it.it.signing.restart();
    it.try_issue(id, &content, &seen, &[]).await.unwrap();
    assert_eq!(it.saved().await.0, ["FT A/1", "FT A/2", "NC N/1"]);
    assert_intact(&it.it.server, &it.it.signing, 3).await;
}

/// Stopping the company saves what is in the transaction, and that can't be the note by itself. The change can be
/// there from the start, or show up when the note is already signed.
#[tokio::test]
async fn a_changed_document_stops_the_company_and_leaves_no_note() {
    for is_late in [false, true] {
        let mut it = wrong().await;
        let content = it.content();
        // The last one of the series of the new invoice, which isn't the one that is wrong.
        let last = it.it.issue().await;
        let seen = it.check(&content).await.fingerprint;
        let before = it.saved().await;
        let id = Uuid::now_v7();
        let sql = format!(
            "update documents set customer_name = 'Outro' where id = '{}'",
            last.id
        );
        let result = if is_late {
            let change = async |it: &mut Setup| it.tamper(&sql).await;
            while_the_note_is_saved(&mut it, id, &content, &seen, change).await
        } else {
            it.it.tamper(&sql).await;
            it.try_issue(id, &content, &seen, &[]).await
        };
        let expected =
            |it: &ReplacementError| matches!(it, ReplacementError::Other(IssueError::Stopped));
        assert!(result.as_ref().is_err_and(expected), "{result:?}");
        assert_eq!(it.saved().await, before);
        let check = it.check(&content).await;
        assert!(told(&check).contains(&("company_stopped", "", "")));
        assert_eq!(it.saved().await, before);
        assert!(it.it.is_stopped().await);
    }
}

#[tokio::test]
async fn whatever_changed_has_to_be_seen_again() {
    let mut it = wrong().await;
    let content = it.content();
    let seen = it.check(&content).await.fingerprint;
    let before = it.saved().await;
    run(
        &mut it.it,
        "update customers set address = 'Rua C, 3' where code = 'C9'",
    )
    .await;
    let result = it.try_issue(Uuid::now_v7(), &content, &seen, &[]).await;
    assert!(
        matches!(result, Err(ReplacementError::Changed)),
        "{result:?}"
    );
    assert_eq!(it.saved().await, before);
    // Someone credited a part in the meantime.
    let seen = it.check(&content).await.fingerprint;
    it.credit(&[(1, "0.50", "10.01")]).await;
    let result = it.try_issue(Uuid::now_v7(), &content, &seen, &[]).await;
    assert!(
        matches!(result, Err(ReplacementError::Changed)),
        "{result:?}"
    );
}

/// What the customer really gave back isn't invoiced again.
#[tokio::test]
async fn after_a_return_it_only_has_what_is_left() {
    let mut it = wrong().await;
    it.credit(&[(1, "0.50", "10.01")]).await;
    let (note, new) = it.replace(&it.content()).await;
    let quantities = |it: &Document| -> Vec<_> {
        it.lines
            .iter()
            .map(|line| {
                line.quantity
                    .trim_end_matches('0')
                    .trim_end_matches('.')
                    .to_string()
            })
            .collect()
    };
    assert_eq!(quantities(&note), ["1", "2"]);
    assert_eq!(quantities(&new), ["1", "2"]);
    assert_eq!(new.lines[0].tax_point_date, "2026-01-02");
    assert_intact(&it.it.server, &it.it.signing, 4).await;
}

/// The last note takes the cents that the others rounded away. The new invoice has the same lines, and someone
/// has to accept the difference.
#[tokio::test]
async fn someone_accepts_the_cents_of_the_other_notes() {
    let mut it = wrong().await;
    // Only the total of each document is rounded, so the base of the last note moves for the ones before it.
    for (price, net) in [
        ("10.0425", ["20.082275", "20.085"]),
        // The other way around.
        ("9.917", ["19.8369100001", "19.834"]),
    ] {
        it.invoice_of(&[("3", price), ("1", "0")]).await;
        it.credit(&[(1, "1", price)]).await;
        let content = it.content();
        let check = it.check(&content).await;
        assert_eq!(told(&check), []);
        // One unit really came back.
        let to_confirm = [
            ReplacementWarning::LessThanInvoice,
            ReplacementWarning::CentsDiffer,
        ];
        assert_eq!(check.to_confirm, to_confirm);
        let warning = |it: &&FieldProblem| it.code.code() == "cents_differ";
        let warning = check.warnings.iter().find(warning).unwrap();
        assert_eq!(warning.value.as_deref(), Some("0.01"));
        let result = it.try_issue(Uuid::now_v7(), &content, &check.fingerprint, &[]);
        let result = result.await;
        assert!(
            matches!(result, Err(ReplacementError::NeedsConfirmation { .. })),
            "{result:?}"
        );
        // The note as it comes out, and not another calculation.
        let (note, new) = it.replace(&content).await;
        assert_eq!([&*note.net, &*new.net], net);
        assert_eq!(note.gross, new.gross);
        assert_eq!(
            it.shown(it.invoice.id).await.outstanding.as_deref(),
            Some("0.00")
        );
    }
    assert_intact(&it.it.server, &it.it.signing, 9).await;
}

/// Someone already saw them in the wrong invoice, and nobody can change a line here. As in a note, asking again
/// would only teach people not to read.
#[tokio::test]
async fn nobody_confirms_the_lines_again() {
    let mut it = wrong().await;
    let draft = it.it.company.draft(&mut it.it.app).await;
    let lines = "update draft_lines set vat_percent = 17 where line_number = 3;
        update draft_lines set unit_price = 0 where line_number = 1";
    run(&mut it.it, lines).await;
    let ana = &it.it.company.ana;
    let check = it
        .it
        .issuer
        .check_draft(it.it.company.id, ana, draft)
        .await
        .unwrap();
    let found = check.warnings.iter().map(|it| it.code.code());
    assert_eq!(found.collect::<Vec<_>>(), ["unusual_vat_rate", "free_line"]);
    let accepted = [DocumentWarning::UnusualVatRate];
    it.invoice = it.it.try_issue_confirming(draft, &accepted).await.unwrap();

    let content = it.content();
    let check = it.check(&content).await;
    assert_eq!(told(&check), []);
    assert_eq!(check.to_confirm, []);
    // The customer is new here, and nobody saw that before.
    let found = check.warnings.iter().map(|it| it.code.code());
    assert_eq!(found.collect::<Vec<_>>(), ["customer_without_nif"]);
    let id = Uuid::now_v7();
    it.try_issue(id, &content, &check.fingerprint, &[])
        .await
        .unwrap();
    let new = it.get(id).await;
    assert_eq!(new.taxes, it.invoice.taxes);
    // Nobody confirmed anything, so the log can't say that they did.
    let logged = format!(
        "select count(*) from audit_log where details ->> 'document_id' = '{id}'
             and action like 'confirmed %'"
    );
    let mut owner = it.it.server.connect(OWNER).await;
    assert_eq!(it.it.company.get::<i64>(&mut owner, &logged).await, 0);
}

/// Nobody knows why an invoice was credited, so someone has to say that the sale stands.
#[tokio::test]
async fn whoever_already_credited_everything_only_needs_the_invoice() {
    let mut it = wrong().await;
    let first = it.credit(&[(1, "0.50", "10.01")]).await;
    // It isn't all of it yet.
    let check = it.check(&it.after(first.id)).await;
    assert_eq!(told(&check), [("not_the_last_note", "note.issued", "")]);
    let last = it.credit(&[(1, "1", "10.01"), (2, "2", "45")]).await;
    let check = it.check(&it.after(first.id)).await;
    assert_eq!(told(&check), [("not_the_last_note", "note.issued", "")]);
    // There is nothing left for another note.
    assert_eq!(
        told(&it.check(&it.content()).await)[0],
        ("already_credited", "invoice_id", "")
    );

    let content = it.after(last.id);
    let check = it.check(&content).await;
    assert_eq!(told(&check), []);
    // Half a unit came back before.
    let expected = [
        ReplacementWarning::SaleStands,
        ReplacementWarning::LessThanInvoice,
    ];
    assert_eq!(check.to_confirm, expected);
    let result = it
        .try_issue(Uuid::now_v7(), &content, &check.fingerprint, &[])
        .await;
    let Err(ReplacementError::NeedsConfirmation {
        to_confirm,
        warnings,
    }) = result
    else {
        panic!("{result:?}");
    };
    assert_eq!((to_confirm, warnings.len()), (expected.to_vec(), 2));
    let (_, new) = it.replace(&content).await;
    assert_eq!(new.gross, last.gross);
    assert_eq!(new.replaces_note_id, Some(last.id));
    let logged = "select count(*) from audit_log
        where action = 'confirmed an invoice in the place of another' and details -> 'confirmed' ? 'the sale stands'";
    let mut owner = it.it.server.connect(OWNER).await;
    assert_eq!(it.it.company.get::<i64>(&mut owner, logged).await, 1);
    assert_intact(&it.it.server, &it.it.signing, 4).await;
}

#[tokio::test]
async fn says_what_keeps_it_from_being_issued() {
    let mut it = wrong().await;
    let receipts = it.it.company.add_series(&mut it.it.app, "FR", "R").await;
    let good = it.content();
    let series = |note| {
        ReplacementNote::New(NewNote {
            id: Uuid::now_v7(),
            series: note,
            reason: "Cliente errado".into(),
        })
    };
    let nobody = Uuid::now_v7();
    let (a, wrong_customer) = (it.it.company.series[0], it.it.company.customer);
    let of = |change: fn(&mut ReplacementContent, Uuid), id| {
        let mut content = good.clone();
        change(&mut content, id);
        content
    };
    for (content, expected) in [
        (
            of(|it, id| it.invoice = id, nobody),
            ("not_found", "invoice_id"),
        ),
        (
            of(|it, id| it.series = id, nobody),
            ("not_found", "series_id"),
        ),
        (
            of(|it, id| it.series = id, it.credit),
            ("wrong_series", "series_id"),
        ),
        // The new one would say that it was paid, and nobody said how.
        (
            of(|it, id| it.series = id, receipts),
            ("wrong_series", "series_id"),
        ),
        (
            of(|it, id| it.customer = CustomerChoice::Record(id), nobody),
            ("not_found", "customer"),
        ),
        (
            of(
                |it, id| it.customer = CustomerChoice::Record(id),
                wrong_customer,
            ),
            ("same_customer", "customer"),
        ),
        (
            of(|it, _| it.customer = CustomerChoice::Missing, nobody),
            ("required", "customer"),
        ),
        (
            ReplacementContent {
                note: series(a),
                ..good.clone()
            },
            ("wrong_series", "note.new.series_id"),
        ),
        (
            ReplacementContent {
                note: series(nobody),
                ..good.clone()
            },
            ("not_found", "note.new.series_id"),
        ),
        (
            it.after(it.invoice.id),
            ("not_the_last_note", "note.issued"),
        ),
    ] {
        let check = it.check(&content).await;
        let found = told(&check);
        assert!(
            found.contains(&(expected.0, expected.1, "")),
            "{expected:?}: {found:?}"
        );
        let result = it
            .try_issue(Uuid::now_v7(), &content, &check.fingerprint, &[])
            .await;
        assert!(
            matches!(result, Err(ReplacementError::Invalid(_))),
            "{expected:?}: {result:?}"
        );
    }
    // And nothing about payments, which aren't in what the screen sent.
    let of_receipts = of(|it, id| it.series = id, receipts);
    let check = it.check(&of_receipts).await;
    assert_eq!(told(&check), [("wrong_series", "series_id", "")]);
    let mut blank = good.clone();
    if let ReplacementNote::New(note) = &mut blank.note {
        note.reason = "  ".into();
    }
    assert_eq!(told(&it.check(&blank).await)[0].1, "note.new.reason");
    let close = "update series set closed_at = now() where code = 'N'";
    it.it.company.by_owner(close).await.unwrap();
    assert_eq!(
        told(&it.check(&good).await),
        [("series_closed", "note.new.series_id", "")]
    );
    assert_eq!(it.saved().await, (vec!["FT A/1".to_string()], 0));
}

/// What is true about the wrong invoice can't move to the new one yet.
#[tokio::test]
async fn receipts_and_debit_notes_keep_the_invoice_as_it_is() {
    let mut it = wrong().await;
    let content = it.content();
    let debit = it.it.company.add_series(&mut it.it.app, "ND", "D").await;
    let lines = [(1, "1", "5")];
    let draft = it
        .it
        .company
        .note(&mut it.it.app, debit, it.invoice.id, &lines)
        .await;
    let note = it.it.try_issue(draft).await.unwrap();
    let expected = ("debit_notes_of_other", "invoice_id", "ND D/1");
    assert_eq!(told(&it.check(&content).await), [expected]);
    let cancelled = it.it.company.cancel(&it.it.issuer, note.id, "Engano").await;
    cancelled.unwrap();
    let check = it.check(&content).await;
    assert_eq!(told(&check), []);

    let invoice = it.invoice.clone();
    it.pay(&invoice, "10.00").await;
    let expected = [("receipts_stay", "invoice_id", "")];
    assert_eq!(told(&it.check(&content).await), expected);
    // What would be issued is the same, so only the receipt keeps it from being issued.
    let result = it.try_issue(Uuid::now_v7(), &content, &check.fingerprint, &[]);
    let result = result.await;
    assert!(
        matches!(result, Err(ReplacementError::Invalid(_))),
        "{result:?}"
    );
}

/// The new one would be owed, and the customer already paid.
#[tokio::test]
async fn an_invoice_receipt_stays_as_it_is() {
    let mut it = wrong().await;
    let series = it.it.company.add_series(&mut it.it.app, "FR", "R").await;
    let draft = it.it.company.draft(&mut it.it.app).await;
    let paid = format!(
        "update drafts set series_id = '{series}'; update draft_lines set tax_point_date = null;
         insert into draft_payments (company_id, draft_id, line_number, mechanism)
             select company_id, id, 1, 'NU' from drafts"
    );
    run(&mut it.it, &paid).await;
    // The customer still owes the other one, of the same amount.
    let other_money = [open_fatura_servidor::DocumentWarning::MayPayInvoice];
    let paid = it.it.try_issue_confirming(draft, &other_money).await;
    it.invoice = paid.unwrap();
    let content = it.content();
    let check = it.check(&content).await;
    let expected = [("invoice_receipt_stays", "invoice_id", "")];
    assert_eq!(told(&check), expected);
    let result = it.try_issue(Uuid::now_v7(), &content, &check.fingerprint, &[]);
    let result = result.await;
    assert!(
        matches!(result, Err(ReplacementError::Invalid(_))),
        "{result:?}"
    );
}

/// Without the note, the sale would have two invoices.
#[tokio::test]
async fn what_came_before_stays_while_the_new_one_counts() {
    let mut it = wrong().await;
    let (note, new) = it.replace(&it.content()).await;
    let cancelled = it.it.company.cancel(&it.it.issuer, note.id, "Engano").await;
    assert!(
        matches!(cancelled, Err(IssueError::HasReplacement(number)) if number == new.document_number)
    );
    // Nor does the database cancel it by itself.
    let another = it.it.issue().await;
    let like_this = it
        .it
        .company
        .cancel(&it.it.issuer, another.id, "Engano")
        .await
        .unwrap();
    assert_eq!(
        it.cancel_in_database(note.id, &like_this).await,
        Err("an invoice came after this note".into())
    );
    // The new one is also for the wrong customer. Once it's cancelled, there can be another.
    it.it
        .company
        .cancel(&it.it.issuer, new.id, "Engano")
        .await
        .unwrap();
    assert!(it.shown(it.invoice.id).await.replaced_by.is_none());
    let (_, other) = it.replace(&it.after(note.id)).await;
    assert_eq!(other.document_number, "FT A/4");
    assert_eq!(
        it.shown(it.invoice.id).await.replaced_by.map(|it| it.id),
        Some(other.id)
    );
}

/// Someone cancels the credit note while someone else issues the invoice that comes after it. Only one of them
/// does it, or the sale would have two invoices.
#[tokio::test]
async fn the_note_is_not_cancelled_while_the_invoice_comes_out() {
    let mut it = wrong().await;
    let mut both = [0; 2];
    for _ in 0..6 {
        it.invoice = it.it.issue().await;
        let note = it.credit(&[(1, "1.5", "10.01"), (2, "2", "45")]).await;
        let content = it.after(note.id);
        let seen = it.check(&content).await.fingerprint;
        let confirmed = [ReplacementWarning::SaleStands, CLOCK];
        let replacing = it.try_issue(Uuid::now_v7(), &content, &seen, &confirmed);
        let cancel = CancelRequest {
            confirmed: &[DocumentWarning::ClockBehind],
            ..it.it.company.cancel_request(note.id, "Engano")
        };
        let (replaced, cancelled) = tokio::join!(replacing, it.it.issuer.cancel(cancel));
        match (replaced, cancelled) {
            (Ok(()), Err(IssueError::HasReplacement(_))) => both[0] += 1,
            // Without the note, what the person saw changed.
            (Err(ReplacementError::Changed), Ok(_)) => both[1] += 1,
            other => panic!("{other:?}"),
        }
    }
    assert_eq!(both[0] + both[1], 6);
}

/// The rate was corrected before, and the sale is what it is now.
#[tokio::test]
async fn after_a_correction_of_vat_it_has_the_right_rate() {
    let mut it = wrong().await;
    let more = it.it.company.add_series(&mut it.it.app, "ND", "D").await;
    // At 6% instead of 23%, and the other way around. The note that gives VAT back takes nothing from the lines.
    for (series, wrong, right) in [
        (more, ("RED", 6), ("NOR", 23)),
        (it.credit, ("NOR", 23), ("RED", 6)),
    ] {
        it.invoice_with_wrong_rate(series, wrong, right).await;
        let (note, new) = it.replace(&it.content()).await;
        assert_eq!(new.taxes, note.taxes);
        assert_eq!(new.net, it.invoice.net);
        assert!(new.lines.iter().all(|it| it.vat_category == right.0));
    }
    assert_intact(&it.it.server, &it.it.signing, 9).await;
}

/// What is wrong now is corrected in the invoice that counts.
#[tokio::test]
async fn nobody_adds_to_an_invoice_that_was_replaced() {
    let mut it = wrong().await;
    // The units stay with the customer, so a debit note would still fit.
    let lines = [(1, "1.5", "10.01"), (2, "2", "45")];
    let draft = it
        .it
        .company
        .note(&mut it.it.app, it.credit, it.invoice.id, &lines)
        .await;
    run(&mut it.it, "update draft_lines set units_returned = false").await;
    let note = it.it.try_issue(draft).await.unwrap();
    let debit = it.it.company.add_series(&mut it.it.app, "ND", "D").await;
    let draft = it
        .it
        .company
        .note(&mut it.it.app, debit, it.invoice.id, &[(1, "1", "5")])
        .await;
    let ana = &it.it.company.ana;
    let company = it.it.company.id;
    let check = it.it.issuer.check_draft(company, ana, draft).await.unwrap();
    assert_eq!(check.problems, []);

    let (_, new) = it.replace(&it.after(note.id)).await;
    let refused = it.it.try_issue(draft).await;
    let expected = CorrectionError::Replaced;
    assert!(
        matches!(refused, Err(IssueError::CannotCorrect(why)) if why == expected),
        "{refused:?}"
    );
    let check = it.it.issuer.check_draft(company, ana, draft).await.unwrap();
    let found = check
        .problems
        .iter()
        .map(|it| (it.code.code(), it.value.as_deref()));
    let expected = [("replaced", Some(&*new.document_number))];
    assert_eq!(found.collect::<Vec<_>>(), expected);
}

/// What was wrong in the replaced one was the customer, so its data only counts if there is nothing else. The new
/// one can be in the file of another month.
#[tokio::test]
async fn the_file_prefers_the_customer_of_the_other_invoices() {
    let mut it = wrong().await;
    let january = async |it: &mut Wrong, day: &str, address: &str| {
        let company = it.it.company.clone();
        let draft = company.draft_in(&mut it.it.app, 1).await;
        let sql = format!(
            "update customers set address = '{address}' where code = 'C1';
             update drafts set date = '2026-01-{day}' where id = '{draft}'"
        );
        run(&mut it.it, &sql).await;
        it.it.try_issue(draft).await.unwrap()
    };
    let right = january(&mut it, "10", "Rua Certa").await;
    it.invoice = january(&mut it, "20", "Rua Errada").await;
    let path = it.it.server.folder().join("saft.xml");
    let of_january = async |it: &Wrong| {
        let request = ExportRequest {
            company: it.it.company.id,
            session: &it.it.company.chefe,
            period: Period::Month {
                year: 2026,
                month: 1,
            },
            path: &path,
        };
        it.it.issuer.export_saft(request).await.unwrap();
        let file = std::fs::read(&path).unwrap();
        let file = String::from_utf8_lossy(&file).into_owned();
        // How many still count, which the replaced one does.
        let normal = "<InvoiceStatus>N</InvoiceStatus>";
        [normal, "Rua Certa", "Rua Errada"].map(|it| file.matches(it).count())
    };
    assert_eq!(of_january(&it).await, [2, 0, 1]);
    let (note, new) = it.replace(&it.content()).await;
    assert_eq!(of_january(&it).await, [2, 1, 0]);
    // Without the new one, the wrong one is like the others again.
    let company = it.it.company.clone();
    let cancelled = company.cancel(&it.it.issuer, new.id, "Engano").await;
    cancelled.unwrap();
    assert_eq!(of_january(&it).await, [2, 0, 1]);
    it.replace(&it.after(note.id)).await;
    assert_eq!(of_january(&it).await, [2, 1, 0]);
    // If none is right, the last one is in the file.
    let cancelled = company.cancel(&it.it.issuer, right.id, "Engano").await;
    cancelled.unwrap();
    assert_eq!(of_january(&it).await, [1, 0, 1]);
}

/// Someone finds the right customer, sees the check, and issues. The record can change at any moment, and the two documents
/// always go to who the check said.
#[tokio::test]
async fn nobody_replaces_an_invoice_for_a_customer_that_they_did_not_see() {
    let mut it = wrong().await;
    let content = it.content();
    // After the search, and before the check.
    run(
        &mut it.it,
        "update customers set address = 'Rua Nova, 3' where code = 'C9'",
    )
    .await;
    let mut check = it.check(&content).await;
    assert_eq!(told(&check), []);
    let seen = check.customer.clone().unwrap();
    assert_eq!((seen.id, &*seen.address), (Some(it.right), "Rua Nova, 3"));
    assert_eq!(check.wrong_customer, Some(on_paper(&it.invoice)));
    // Between the check and issuing.
    for change in [
        "name = 'Outro Nome'",
        "nif = '599900075'",
        "address = 'Rua Outra'",
        "city = 'Faro'",
        "postal_code = '8000-001'",
        "country = 'ES'",
        // It only goes to SAF-T.
        "code = 'C10'",
    ] {
        let sql = format!("update customers set {change} where id = '{}'", it.right);
        run(&mut it.it, &sql).await;
        let result = it
            .try_issue(
                Uuid::now_v7(),
                &content,
                &check.fingerprint,
                &check.to_confirm,
            )
            .await;
        assert!(
            matches!(result, Err(ReplacementError::Changed)),
            "{change}: {result:?}"
        );
        let again = it.check(&content).await;
        assert_eq!(told(&again), []);
        assert_eq!(
            again.customer == check.customer,
            change.starts_with("code"),
            "{change}"
        );
        check = again;
    }
    let seen = check.customer.clone();
    let id = Uuid::now_v7();
    let result = it
        .try_issue(id, &content, &check.fingerprint, &check.to_confirm)
        .await;
    result.unwrap();
    // And afterwards.
    let after = "update customers set address = 'Rua Depois' where code = 'C10'";
    run(&mut it.it, after).await;
    assert_eq!(Some(on_paper(&it.get(id).await)), seen);
    let note = it.get(content.note_id()).await;
    assert_eq!(on_paper(&note), on_paper(&it.invoice));

    it.invoice = it.it.issue().await;
    let to = |customer| ReplacementContent {
        customer,
        ..it.content()
    };
    let consumer = it.check(&to(CustomerChoice::FinalConsumer)).await;
    let nif = consumer.customer.map(|it| (it.id, it.nif));
    assert_eq!(nif, Some((None, "999999990".into())));
    for nobody in [
        CustomerChoice::Missing,
        CustomerChoice::Record(Uuid::now_v7()),
    ] {
        let check = it.check(&to(nobody)).await;
        assert_eq!(told(&check).len(), 1);
        assert_eq!(check.customer, None);
        assert_eq!(check.wrong_customer, Some(on_paper(&it.invoice)));
    }
}

/// Someone else issues another note of the same invoice in the middle of the check. All that it says is from one moment: with
/// a half from before that note and the other from after, it would refuse what is right.
#[tokio::test(flavor = "multi_thread")]
async fn a_check_while_another_note_goes_out_is_from_before_it() {
    // After preparing the credit note, and after the last thing that is checked in it. The new invoice comes next.
    for (function, types) in [
        ("shown_draft_json", ("uuid", "jsonb")),
        ("check_correction", ("jsonb", "void")),
    ] {
        let mut it = wrong().await;
        it.invoice_of(&[("4", "10")]).await;
        // In another series, so nobody waits for it.
        let other = it.it.company.add_series(&mut it.it.app, "NC", "O").await;
        let lines = [(1, "1", "10")];
        let company = it.it.company.clone();
        let one = company
            .note(&mut it.it.app, other, it.invoice.id, &lines)
            .await;
        let content = it.content();
        let held = it.it.server.hold_the_first(function, types).await;
        let checking = tokio::spawn({
            let (issuer, content) = (it.it.issuer.clone(), content.clone());
            async move {
                let (id, ana) = (Uuid::now_v7(), &company.ana);
                let check = issuer.check_replacement(company.id, ana, id, &content);
                check.await.unwrap()
            }
        });
        let held = held.until_it_came(&checking).await;
        // Whoever uses the series of the new invoice doesn't make the check fail either.
        it.it.try_issue(one).await.unwrap();
        it.it.issue().await;
        held.let_go().await;

        let check = checking.await.unwrap();
        assert_eq!(told(&check), [], "{function}");
        assert_eq!(check.earlier_notes, [], "{function}");
        let gross = [check.note, check.invoice].map(|it| it.unwrap().gross);
        assert_eq!(gross, ["49.20", "49.20"], "{function}");
        // Whoever asks now hears of the other one.
        let now = it.check(&content).await;
        assert_eq!(now.earlier_notes.len(), 1);
        assert_eq!(now.note.unwrap().gross, "36.90");
        assert!(!it.it.is_stopped().await);
    }
}

/// The note comes first. If there is no room for the sheet of the new invoice, there is no note either.
#[tokio::test]
async fn without_the_sheet_of_the_second_one_nothing_is_issued() {
    let mut it = wrong().await;
    let content = it.content();
    let check = it.check(&content).await;
    let before = it.saved().await;
    let mut admin = it.it.server.connect(ADMIN).await;
    let full = "create function full_disk() returns trigger language plpgsql as
            'begin raise exception ''no space left on device'' using errcode = ''disk_full''; end';
        create trigger full_disk before insert on document_sheets for each row
            when (new.sheet like '%\"title\":\"Fatura\"%') execute function full_disk()";
    admin.execute(sqlx::raw_sql(full)).await.unwrap();
    let id = Uuid::now_v7();
    let issue = || it.try_issue(id, &content, &check.fingerprint, &check.to_confirm);
    issue().await.unwrap_err();
    admin
        .execute("drop trigger full_disk on document_sheets")
        .await
        .unwrap();
    let sheets = "select count(*) from document_sheets";
    let left: i64 = sqlx::query_scalar(sheets)
        .fetch_one(&mut admin)
        .await
        .unwrap();
    assert_eq!(left, 1);
    issue().await.unwrap();
    let left: i64 = sqlx::query_scalar(sheets)
        .fetch_one(&mut admin)
        .await
        .unwrap();
    assert_eq!(left, 3);
    let (numbers, _) = it.saved().await;
    assert_eq!(
        (before.0, numbers),
        (
            vec!["FT A/1".into()],
            ["FT A/1", "FT A/2", "NC N/1"].map(String::from).into()
        )
    );
}

/// It takes the same time in a large company, where thousands of invoices were already replaced.
#[tokio::test]
async fn replacing_never_goes_through_every_document() {
    let mut it = wrong().await;
    let wrong_one = it.invoice.id;
    it.replace(&it.content()).await;
    // Copies of the three, in another series, to stay out of the way. Each new one is in the place of its own.
    let other = it.it.company.add_series(&mut it.it.app, "FT", "Z").await;
    let copy = |column: &str| format!("md5({column}::text || n)::uuid");
    let documents = format!(
        "insert into documents
         select copy.* from (select *, row_number() over () as place from documents) one,
             generate_series(1, 2000) n, jsonb_populate_record(null::documents, to_jsonb(one) || jsonb_build_object(
                 'id', {}, 'number', n * 3 + place, 'series_id', '{other}',
                 'replaces_document_id', {}, 'replaces_note_id', {}
             )) as copy",
        copy("one.id"),
        copy("one.replaces_document_id"),
        copy("one.replaces_note_id")
    );
    let lines = format!(
        "insert into document_lines
         select copy.* from document_lines one, generate_series(1, 2000) n,
             jsonb_populate_record(null::document_lines, to_jsonb(one) || jsonb_build_object(
                 'document_id', {}, 'corrects_document_id', {}
             )) as copy",
        copy("one.document_id"),
        copy("one.corrects_document_id")
    );
    let sheets = format!(
        "insert into document_sheets
         select one.company_id, {}, one.sheet from document_sheets one, generate_series(1, 2000) n",
        copy("one.document_id")
    );
    let mut admin = it.it.server.connect(ADMIN).await;
    let without_triggers = "set session_replication_role = replica";
    admin.execute(without_triggers).await.unwrap();
    // Each one is also in the log.
    let log = format!(
        "insert into audit_log (company_id, user_code, action, details)
         select one.company_id, one.user_code, one.action, jsonb_build_object(
             'document_id', {}, 'replacement', {}
         ) from audit_log one, generate_series(1, 6000) n where one.action = 'replaced an invoice'",
        copy("one.document_id"),
        copy("(one.details ->> 'replacement')")
    );
    for copies in [documents, lines, sheets, log] {
        assert!(it.it.company.run(&mut admin, &copies).await.unwrap() >= 6000);
    }
    admin.execute("vacuum analyze").await.unwrap();
    admin.execute(TELL_WHAT_IT_READ).await.unwrap();
    // The ones that prepared all this say what they read when they end, and this waits for it.
    let others = "select pg_terminate_backend(pid, 60000) from pg_stat_activity
        where pid <> pg_backend_pid() and backend_type = 'client backend'";
    admin.execute(others).await.unwrap();

    // From here on there are only these two connections.
    it.it.app = it.it.server.connect(APP).await;
    let pool = it.it.server.pool_of(APP, 1).await;
    let keys = Keys::from([(1, it.it.signing.key())]);
    let signer = it.it.signing.program();
    let issuer = Issuer::new(pool.clone(), keys, signer, producer()).await;
    it.it.issuer = Arc::new(issuer.unwrap());
    it.invoice = it.it.issue().await;
    it.it.app.execute(TELL_WHAT_IT_READ).await.unwrap();
    pool.execute(TELL_WHAT_IT_READ).await.unwrap();
    let mut before = it.it.rows_counted().await;
    let mut read = Vec::new();
    for step in ["check", "issue", "show", "cancel", "refuse"] {
        match step {
            "check" => assert_eq!(told(&it.check(&it.content()).await), []),
            "issue" => drop(it.replace(&it.content()).await),
            "show" => assert!(it.shown(it.invoice.id).await.replaced_by.is_some()),
            "cancel" => {
                let new = it.shown(it.invoice.id).await.replaced_by.unwrap().id;
                let cancelled = it.it.company.cancel(&it.it.issuer, new, "x").await;
                cancelled.unwrap();
            }
            _ => {
                let content = ReplacementContent {
                    invoice: wrong_one,
                    ..it.content()
                };
                assert_eq!(told(&it.check(&content).await)[0].0, "replaced");
            }
        }
        pool.execute(TELL_WHAT_IT_READ).await.unwrap();
        let now = it.it.rows_counted().await;
        assert!(now > before, "nothing was counted in {step}: {read:?}");
        read.push((step, now - before));
        before = now;
    }
    assert!(read.iter().all(|(_, rows)| *rows < 1000), "{read:?}");
}

/// Whatever the note leaves, the sale would have it in two invoices.
#[tokio::test]
async fn the_database_only_replaces_what_was_credited_in_full() {
    let mut it = wrong().await;
    // Only the lines count (`is_credited_in_full`). The total can be over before them, with prices of less than a cent, and
    // a cent of VAT that didn't fit doesn't keep the invoice open.
    for (sold, note_with, base, vat) in [
        (("2", "10"), "1", "10.00", "2.30"),
        (("3", "0.008"), "2", "0.016", "0.00368"),
        // It's worth nothing, so the units count.
        (("2", "0"), "1", "0.00", "0.00"),
    ] {
        it.invoice_of(&[sold]).await;
        let (note, new) = it.replace(&it.content()).await;
        assert_eq!(it.check_after(new.id, "select 1").await, Ok(()));
        let left = format!(
            "update document_lines set quantity = {note_with} where document_id = '{0}';
             update documents set net = {base}, vat = {vat}, gross = round({base} + {vat}, 2), taxes = jsonb_build_array(
                 taxes -> 0 || jsonb_build_object('base', '{base}', 'vat', '{vat}')
             ) where id = '{0}'",
            note.id
        );
        let refused = it.check_after(new.id, &left).await.unwrap_err();
        assert!(
            refused.contains("wasn't credited in full"),
            "{sold:?}: {refused}"
        );
    }
}

/// The database checks all of it again, whoever asks.
#[tokio::test]
async fn the_database_refuses_what_is_not_the_same_sale() {
    let mut it = wrong().await;
    // One of the cases makes a debit note of it.
    let first = it.credit(&[(2, "1", "45")]).await;
    let (_, new) = it.replace(&it.content()).await;
    let mut owner = it.it.server.connect(OWNER).await;
    let check = format!(
        "select check_replacement(d) from documents d where d.id = '{}'",
        new.id
    );
    it.it.company.run(&mut owner, &check).await.unwrap();
    let lines = |change: &str| {
        format!(
            "update document_lines set {change} where document_id = '{}' and line_number = 1",
            new.id
        )
    };
    let head = |change: &str| format!("update documents set {change} where id = '{}'", new.id);
    let same = format!(
        "(customer_nif, customer_name, customer_address, customer_city, customer_postal_code) =
         (select customer_nif, customer_name, customer_address, customer_city, customer_postal_code
          from documents where id = '{}')",
        it.invoice.id
    );
    for (change, expected) in [
        (lines("quantity = 9"), "the lines aren't the ones"),
        (lines("unit_price = 9"), "the lines aren't the ones"),
        // It costs the same, but it isn't what the customer saw.
        (
            lines("unit_price = unit_price * 2, discount_percent = 50"),
            "the lines aren't the ones",
        ),
        (
            lines("tax_point_date = '2026-01-03'"),
            "the lines aren't the ones",
        ),
        (lines("vat_percent = 6"), "the lines aren't the ones"),
        (
            head("taxes = jsonb_set(taxes, '{0,base}', '\"1.00\"')"),
            "the amounts aren't what was left",
        ),
        (head(&same), "the customer is the same"),
        (
            format!(
                "insert into cancellations select (jsonb_populate_record(null::cancellations, jsonb_build_object(
                     'company_id', d.company_id, 'document_id', d.id, 'reason', 'Engano', 'user_code', d.user_code,
                     'system_entry_date', d.system_entry_date, 'saved_at', d.saved_at, 'content_hash', d.content_hash
                 ))).* from documents d where d.id = '{}'",
                it.invoice.id
            ),
            "the invoice was cancelled",
        ),
        (
            format!(
                "insert into receipt_lines select d.company_id, uuidv7(), 1, d.id, d.document_number, d.date, 1.00
                 from documents d where d.id = '{}'",
                it.invoice.id
            ),
            "the invoice has receipts",
        ),
        // Of one of its notes, which can be paid by itself.
        (
            format!(
                "insert into receipt_lines select d.company_id, uuidv7(), 1, d.id, d.document_number, d.date, 1.00
                 from documents d where d.id = '{}'",
                first.id
            ),
            "the invoice has receipts",
        ),
        (
            format!(
                "insert into documents select (jsonb_populate_record(d, jsonb_build_object(
                     'id', uuidv7(), 'number', 99, 'document_number', 'FT A/99', 'atcud', 'AAAA1111-99'
                 ))).* from documents d where d.id = '{}'",
                new.id
            ),
            "already has another in its place",
        ),
        (
            format!("update documents set document_number = 'ND D/1' where id = '{}'", first.id),
            "the invoice has debit notes",
        ),
        (
            head(&format!(
                "replaces_undone_notes = array['{}']::uuid[]",
                it.invoice.id
            )),
            "only the credit notes of the wrong invoice",
        ),
        // It was paid, and this one says nothing of that.
        (
            format!(
                "update documents set document_number = 'FR A/1' where id = '{}'; {}",
                it.invoice.id,
                head("replaces_document_number = 'FR A/1'")
            ),
            "only an invoice takes the place",
        ),
        (
            head("replaces_document_number = 'FT A/9'"),
            "only an invoice takes the place",
        ),
        (
            head("replaces_document_date = '2020-01-01'"),
            "only an invoice takes the place",
        ),
        (
            head(&format!("replaces_note_id = '{}'", it.invoice.id)),
            "wasn't credited in full",
        ),
    ] {
        let refused = it.check_after(new.id, &change).await.unwrap_err();
        assert!(refused.contains(expected), "{change}: {refused}");
    }
    // Two cents can be rounding. What the note rounded for the ones before it doesn't matter.
    let base = |document: Uuid, more: &str| {
        format!(
            "update documents set taxes = jsonb_set(
                 taxes, '{{0,base}}', to_jsonb(((taxes #>> '{{0,base}}')::numeric + {more})::text)
             ) where id = '{document}'"
        )
    };
    for (change, is_right) in [
        (base(new.id, "0.02"), true),
        (base(new.id, "0.024"), true),
        (base(new.id, "0.03"), false),
        (base(new.id, "-0.03"), false),
        (base(new.replaces_note_id.unwrap(), "0.42"), true),
    ] {
        let result = it.check_after(new.id, &change).await;
        assert_eq!(result.is_ok(), is_right, "{change}: {result:?}");
    }
    // Without lines, there would be nothing to compare.
    let id = Uuid::now_v7();
    let empty = format!(
        "insert into documents select (jsonb_populate_record(d, jsonb_build_object(
             'id', '{id}', 'number', d.number + 1,
             'document_number', 'FT A/' || d.number + 1,
             'atcud', split_part(d.atcud, '-', 1) || '-' || d.number + 1
         ))).* from documents d where d.id = '{0}';
         insert into document_sheets
             select company_id, '{id}', sheet from document_sheets where document_id = '{0}'",
        new.id
    );
    let refused = it.it.company.run(&mut owner, &empty).await.unwrap_err();
    assert_eq!(message(refused), "the new invoice has no lines");
    // Nor does the application write in the log by itself.
    let mut app = it.it.server.connect(APP).await;
    let log = format!("select log_replacement('{}', '{{}}')", it.invoice.id);
    assert!(it.it.company.run(&mut app, &log).await.is_err());
}

/// The new invoice counts with all that they took. Without one of them, the wrong one would be owed again, and nobody
/// could credit it.
#[tokio::test]
async fn no_note_goes_while_the_new_invoice_counts() {
    let mut it = wrong().await;
    let first = it.credit(&[(1, "0.50", "10.01")]).await;
    let (last, new) = it.replace(&it.content()).await;
    let another = it.it.issue().await;
    let cancel = |document| it.it.company.cancel(&it.it.issuer, document, "Engano");
    let like_this = cancel(another.id).await.unwrap();
    for note in [first.id, last.id] {
        let result = cancel(note).await;
        assert!(
            matches!(&result, Err(IssueError::HasReplacement(number)) if *number == new.document_number),
            "{result:?}"
        );
        assert_eq!(
            it.cancel_in_database(note, &like_this).await,
            Err("an invoice came after this note".into())
        );
    }
    for document in [new.id, last.id, first.id] {
        cancel(document).await.unwrap();
    }
}

/// What was paid of a debit note is also from the wrong customer.
#[tokio::test]
async fn a_paid_note_keeps_the_invoice_as_it_is() {
    let mut it = wrong().await;
    let series = it.it.company.add_series(&mut it.it.app, "ND", "D").await;
    let note = it
        .invoice_with_wrong_rate(series, ("RED", 6), ("NOR", 23))
        .await;
    let content = it.content();
    let before = it.check(&content).await;
    assert_eq!(told(&before), []);
    it.pay(&note, "1.00").await;
    let check = it.check(&content).await;
    assert_eq!(told(&check), [("receipts_stay", "invoice_id", "")]);
}

/// Whoever asks again gets the same two. Another request with the same identifiers isn't the same, and the answer
/// can't look as if it was done.
#[tokio::test]
async fn asking_for_something_else_with_the_same_identifiers_is_refused() {
    let mut it = wrong().await;
    let other = customer(&mut it.it, "C8", "Outro Cliente").await;
    let more = it.it.company.add_series(&mut it.it.app, "FT", "Z").await;
    let credit = it.it.company.add_series(&mut it.it.app, "NC", "Z").await;
    let content = it.content();
    let check = it.check(&content).await;
    let id = Uuid::now_v7();
    let ask = |content: ReplacementContent| {
        let (it, seen) = (&it, &check.fingerprint);
        async move { it.try_issue(id, &content, seen, &[]).await }
    };
    ask(content.clone()).await.unwrap();
    ask(content.clone()).await.unwrap();
    let with_note = |change: fn(&mut NewNote, Uuid)| {
        let mut content = content.clone();
        if let ReplacementNote::New(note) = &mut content.note {
            change(note, credit);
        }
        content
    };
    for (changed, content) in [
        (
            "customer",
            ReplacementContent {
                customer: CustomerChoice::Record(other),
                ..content.clone()
            },
        ),
        (
            "nobody",
            ReplacementContent {
                customer: CustomerChoice::FinalConsumer,
                ..content.clone()
            },
        ),
        (
            "series",
            ReplacementContent {
                series: more,
                ..content.clone()
            },
        ),
        ("reason", with_note(|it, _| it.reason = "Outro".into())),
        (
            "series of the note",
            with_note(|it, series| it.series = series),
        ),
        (
            "notes",
            ReplacementContent {
                undone_notes: vec![other],
                ..content.clone()
            },
        ),
    ] {
        let result = ask(content).await;
        assert!(
            matches!(result, Err(ReplacementError::AlreadyReplaced)),
            "{changed}: {result:?}"
        );
    }
}

/// The records can change after the wrong invoice. The sale was what it said.
#[tokio::test]
async fn the_lines_are_the_ones_of_the_wrong_invoice() {
    let mut it = wrong().await;
    let draft = it.it.company.draft(&mut it.it.app).await;
    run(
        &mut it.it,
        "update draft_lines set description = 'Obra em casa', vat_category = 'ISE', vat_percent = 0,
             exemption_code = 'M07' where line_number = 1",
    )
    .await;
    it.invoice = it.it.try_issue(draft).await.unwrap();
    run(&mut it.it, "update products set unit = 'dia', kind = 'P'").await;
    let check = it.check(&it.content()).await;
    assert!(check.lines.iter().all(|line| line.unit == "h"));
    let (_, new) = it.replace(&it.content()).await;
    assert_eq!(new.lines.len(), it.invoice.lines.len());
    for (line, old) in new.lines.iter().zip(&it.invoice.lines) {
        let of = |line: &open_fatura_servidor::DocumentLine| {
            [
                Some(line.unit.clone()),
                Some(line.product_kind.clone()),
                Some(line.product_description.clone()),
                Some(line.description.clone()),
                line.exemption_mention.clone(),
            ]
        };
        assert_eq!(of(line), of(old));
    }
    for change in [
        "unit = 'dia'",
        "product_kind = 'P'",
        "product_code = 'X'",
        "product_description = 'Outra'",
        "description = 'Outra'",
        "exemption_mention = 'Outra'",
    ] {
        let change = format!(
            "update document_lines set {change} where document_id = '{}' and line_number = 1",
            new.id
        );
        let refused = it.check_after(new.id, &change).await.unwrap_err();
        assert!(
            refused.contains("the lines aren't the ones"),
            "{change}: {refused}"
        );
    }
}

/// A lower price doesn't take units away, and what was free is still with the customer.
#[tokio::test]
async fn the_units_are_the_ones_that_the_customer_has() {
    let of = |new: &Document| -> Vec<[String; 2]> {
        let plain = |it: &str| {
            let number = open_fatura_motor::parse_decimal(it).unwrap();
            number.normalize().to_string()
        };
        let lines = new.lines.iter();
        lines
            .map(|it| [plain(&it.quantity), plain(&it.unit_price)])
            .collect()
    };
    let mut it = wrong().await;
    let sold = [("10", "10"), ("1", "0")];
    // Half of the price of all of them.
    it.invoice_of(&sold).await;
    it.lower(&[(1, "5", "10")]).await;
    let (_, new) = it.replace(&it.content()).await;
    assert_eq!(of(&new), [["10", "5"], ["1", "0"]]);
    for (price, is_right) in [("5", true), ("5.01", false), ("4.99", false)] {
        let change = format!(
            "update document_lines set unit_price = {price} where document_id = '{}' and line_number = 1",
            new.id
        );
        let result = it.check_after(new.id, &change).await;
        assert_eq!(result.is_ok(), is_right, "{price}: {result:?}");
    }

    // The same, and someone else took the rest without any unit.
    it.invoice_of(&sold).await;
    it.lower(&[(1, "5", "10")]).await;
    let last = it.lower(&[(1, "5", "10")]).await;
    let (_, new) = it.replace(&it.after(last.id)).await;
    assert_eq!(of(&new), [["10", "5"], ["1", "0"]]);

    // Some came back before, and the last note took the value of the others.
    it.invoice_of(&sold).await;
    it.credit(&[(1, "3", "10")]).await;
    let last = it.lower(&[(1, "7", "10")]).await;
    let (_, new) = it.replace(&it.after(last.id)).await;
    assert_eq!(of(&new), [["7", "10"], ["1", "0"]]);

    // They came back for less than they cost. What stays isn't of any unit.
    it.invoice_of(&sold).await;
    it.credit(&[(1, "3", "4")]).await;
    assert_eq!(
        told(&it.check(&it.content()).await),
        [("value_without_units", "invoice_id", "")]
    );
    assert_intact(&it.it.server, &it.it.signing, 15).await;
}

/// The new invoice can't be older than the note, so nobody gets an error that says nothing.
#[tokio::test]
async fn a_note_in_the_future_has_to_wait() {
    let mut it = wrong().await;
    let lines = [(1, "1.5", "10.01"), (2, "2", "45")];
    let note = it
        .it
        .company
        .note(&mut it.it.app, it.credit, it.invoice.id, &lines)
        .await;
    run(&mut it.it, "update drafts set date = current_date + 3").await;
    let company = &it.it.company;
    let note = company.issue_confirming(&it.it.issuer, note, &[DocumentWarning::FutureDate]);
    let note = note.await.unwrap();
    let content = it.after(note.id);
    let check = it.check(&content).await;
    assert_eq!(
        told(&check),
        [("note_in_future", "note.issued", &*note.date)]
    );
    let result = it.try_issue(
        Uuid::now_v7(),
        &content,
        &check.fingerprint,
        &check.to_confirm,
    );
    assert!(matches!(result.await, Err(ReplacementError::Invalid(_))));
}

/// A reason counts from the day of the invoice, and not of the sale (Portaria n.º 302/2016). The wrong one had it.
#[tokio::test]
async fn keeps_a_reason_that_started_after_the_sale() {
    let mut it = wrong().await;
    let draft = it.it.company.draft(&mut it.it.app).await;
    run(
        &mut it.it,
        "update drafts set series_id = (select id from series where code = 'B'), date = '2026-07-02';
         update draft_lines set vat_category = 'ISE', vat_percent = 0, exemption_code = 'M35',
             tax_point_date = '2026-06-29'",
    )
    .await;
    it.invoice = it.it.try_issue(draft).await.unwrap();
    // The VAT is theirs to pay, so the invoice has their NIF.
    let with_nif = "update customers set nif = '500000001' where code = 'C9'";
    run(&mut it.it, with_nif).await;
    let (_, new) = it.replace(&it.content()).await;
    assert_eq!(new.lines[0].exemption_code.as_deref(), Some("M35"));
}

/// The lines can't change here, so it says that it's the customer.
#[tokio::test]
async fn refuses_a_customer_who_can_not_reverse_the_vat() {
    let mut it = wrong().await;
    let draft = it.it.company.draft(&mut it.it.app).await;
    run(
        &mut it.it,
        "update draft_lines set vat_category = 'ISE', vat_percent = 0, exemption_code = 'M31'",
    )
    .await;
    it.invoice = it.it.try_issue(draft).await.unwrap();
    let nobody = ReplacementContent {
        customer: CustomerChoice::FinalConsumer,
        ..it.content()
    };
    let refused = [("needs_taxable_person", "customer", "M31")];
    for content in [nobody, it.content()] {
        let check = it.check(&content).await;
        assert_eq!(told(&check), refused);
        let result = it.try_issue(Uuid::now_v7(), &content, &check.fingerprint, &[]);
        assert!(matches!(
            result.await,
            Err(ReplacementError::Invalid(problems)) if problems == check.problems
        ));
    }
    let right = "update customers set nif = '500000001' where code = 'C9'";
    run(&mut it.it, right).await;
    let (_, new) = it.replace(&it.content()).await;
    assert_eq!(new.lines[0].exemption_code.as_deref(), Some("M31"));
}

/// An older version let them in, and nobody can write that line in another way here.
#[tokio::test]
async fn replaces_an_invoice_with_letters_that_nobody_can_print() {
    let mut it = wrong().await;
    it.invoice = it.it.old_invoice(2, " \u{1f600}").await;
    let (_, new) = it.replace(&it.content()).await;
    assert_eq!(new.lines[0].description, it.invoice.lines[0].description);
    assert_eq!(new.lines[0].unit, it.invoice.lines[0].unit);
}

/// The price is the one of the day of the sale. Correcting the customer doesn't make it newer than the record, nor than
/// what this customer paid since then.
#[tokio::test]
async fn a_replacement_is_not_a_newer_sale() {
    let mut it = wrong().await;
    it.invoice_of(&[("1", "50")]).await;
    // After the sale, and before the correction.
    sleep(Duration::from_millis(1100)).await;
    it.it
        .tamper("update products set usual_price = 65, usual_price_since = now()")
        .await;
    sleep(Duration::from_millis(1100)).await;
    it.replace(&it.content()).await;
    let ask = |it: &Wrong| {
        let (issuer, company) = (Arc::clone(&it.it.issuer), it.it.company.clone());
        let customer = Some(it.right);
        async move {
            let request = open_fatura_servidor::ProposalRequest {
                company: company.id,
                session: &company.ana,
                product: company.product,
                customer,
                date: None,
                tax_point_date: None,
            };
            let proposal = issuer.propose_line(request).await.unwrap();
            let prices = proposal.prices.into_iter().map(|it| it.unit_price);
            prices.collect::<Vec<_>>()
        }
    };
    assert_eq!(ask(&it).await, ["50", "65"]);

    // This customer paid another price before the correction.
    it.invoice_of(&[("1", "40")]).await;
    let wrong_one = it.invoice.clone();
    let draft = it.it.company.draft(&mut it.it.app).await;
    let sale = format!(
        "delete from draft_lines where draft_id = '{draft}' and line_number > 1;
         update draft_lines set unit_price = 55 where draft_id = '{draft}';
         update drafts set customer_id = '{}' where id = '{draft}'",
        it.right
    );
    run(&mut it.it, &sale).await;
    sleep(Duration::from_millis(1100)).await;
    it.it.try_issue(draft).await.unwrap();
    it.invoice = wrong_one;
    it.replace(&it.content()).await;
    assert_eq!(ask(&it).await[0], "55");

    // A price that a note lowered isn't the usual one.
    it.invoice_of(&[("2", "90")]).await;
    it.lower(&[(1, "1", "30")]).await;
    it.replace(&it.content()).await;
    assert_eq!(ask(&it).await[0], "55");
}

/// Two notes can have undone the invoice between them. Only a person knows if the first one was a discount, and the new
/// invoice is the sale as it was.
#[tokio::test]
async fn someone_says_which_notes_only_undid_the_invoice() {
    let mut it = wrong().await;
    let less = |check: &ReplacementCheck| {
        let warnings = check.warnings.iter();
        let mut less = warnings.filter(|it| it.code.code() == "less_than_invoice");
        less.next().and_then(|it| it.value.clone())
    };
    for units_come_back in [false, true] {
        it.invoice_of(&[("10", "20"), ("1", "0")]).await;
        let notes = if units_come_back {
            let first = it.credit(&[(1, "5", "20")]).await;
            [first, it.credit(&[(1, "5", "20")]).await]
        } else {
            let first = it.lower(&[(1, "5", "20")]).await;
            [first, it.lower(&[(1, "5", "20")]).await]
        };
        let [first, last] = &notes;
        // As if the first one was a discount, or a return.
        let content = it.after(last.id);
        let check = it.check(&content).await;
        assert_eq!(told(&check), []);
        // What the person needs to remember it.
        let expected = open_fatura_servidor::EarlierNote {
            id: first.id,
            document_number: first.document_number.clone(),
            date: first.date.clone(),
            gross: "123.00".into(),
            reason: "Devolução".into(),
            returned: if units_come_back {
                vec![open_fatura_servidor::ReturnedUnits {
                    description: first.lines[0].description.clone(),
                    unit: "h".into(),
                    quantity: "5".into(),
                }]
            } else {
                Vec::new()
            },
        };
        assert_eq!(check.earlier_notes, [expected]);
        assert_eq!(less(&check).as_deref(), Some("100.00"));
        let to_confirm = [
            ReplacementWarning::SaleStands,
            ReplacementWarning::LessThanInvoice,
        ];
        assert_eq!(check.to_confirm, to_confirm);
        assert_eq!(check.invoice.as_ref().unwrap().net, "100.00");
        let result = it.try_issue(
            Uuid::now_v7(),
            &content,
            &check.fingerprint,
            &[ReplacementWarning::SaleStands],
        );
        let result = result.await;
        assert!(
            matches!(&result, Err(ReplacementError::NeedsConfirmation { to_confirm, .. })
                if *to_confirm == [ReplacementWarning::LessThanInvoice]),
            "{result:?}"
        );

        // It only undid the invoice, so the sale is all of it.
        let content = ReplacementContent {
            undone_notes: vec![first.id],
            ..content
        };
        let check = it.check(&content).await;
        assert_eq!((told(&check), less(&check)), (vec![], None));
        // If it says that units came back, whoever undoes it also says that they didn't.
        let expected: &[_] = if units_come_back {
            &[
                ReplacementWarning::UnitsNotReturned,
                ReplacementWarning::SaleStands,
            ]
        } else {
            &[ReplacementWarning::SaleStands]
        };
        assert_eq!(check.to_confirm, expected);
        let warning = |it: &&FieldProblem| it.code.code() == "units_not_returned";
        let note = check.warnings.iter().find(warning);
        let note = note.and_then(|it| it.value.as_deref());
        assert_eq!(note, units_come_back.then_some(&*first.document_number));
        let (_, new) = it.replace(&content).await;
        assert_eq!((&new.net, &new.gross), (&it.invoice.net, &it.invoice.gross));
        for (line, old) in new.lines.iter().zip(&it.invoice.lines) {
            assert_eq!(
                (&line.quantity, &line.unit_price),
                (&old.quantity, &old.unit_price)
            );
        }
        assert_eq!(new.replaces_undone_notes, Some(vec![first.id]));
        // Without saying it, the database would find another sale.
        let hidden = format!(
            "update documents set replaces_undone_notes = null where id = '{}'",
            new.id
        );
        let refused = it.check_after(new.id, &hidden).await.unwrap_err();
        assert!(refused.contains("the lines aren't the ones"), "{refused}");
    }
    assert_intact(&it.it.server, &it.it.signing, 9).await;
}

/// The new invoice has the right rate in all of it, and the note that undid a part still had the wrong one. That isn't
/// rounding, and nobody hears that it is.
#[tokio::test]
async fn says_when_the_vat_was_corrected_after_a_note() {
    let mut it = wrong().await;
    let more = it.it.company.add_series(&mut it.it.app, "ND", "D").await;
    for (series, wrong, right) in [
        (more, ("RED", 6), ("NOR", 23)),
        (it.credit, ("NOR", 23), ("RED", 6)),
    ] {
        it.invoice_at(wrong).await;
        let first = it.lower(&[(2, "2", "20")]).await;
        it.correct_rate(series, wrong, right).await;
        let last = it.lower(&[(1, "1.5", "10.01"), (2, "2", "25")]).await;
        let content = ReplacementContent {
            undone_notes: vec![first.id],
            ..it.after(last.id)
        };
        let check = it.check(&content).await;
        assert_eq!(told(&check), []);
        let expected = [
            ReplacementWarning::VatCorrectedSince,
            ReplacementWarning::SaleStands,
        ];
        assert_eq!(check.to_confirm, expected);
        // 17% of 40.
        let expected = format!("{} {} 6.80", wrong.1, right.1);
        assert_eq!(corrected(&check), [expected]);
        let (_, new) = it.replace(&content).await;
        assert_eq!(new.net, it.invoice.net);
        assert!(new.lines.iter().all(|it| it.vat_category == right.0));
    }
    assert_intact(&it.it.server, &it.it.signing, 11).await;
}

fn corrected(check: &ReplacementCheck) -> Vec<String> {
    let warnings = check.warnings.iter();
    let corrected = warnings.filter(|it| it.code.code() == "vat_corrected_since");
    corrected.filter_map(|it| it.value.clone()).collect()
}

/// One line went up and the other went down by the same. They add up to nothing, and someone still has to see them.
#[tokio::test]
async fn two_corrections_of_vat_never_hide_each_other() {
    let mut it = wrong().await;
    let more = it.it.company.add_series(&mut it.it.app, "ND", "D").await;
    let draft = it.it.company.draft(&mut it.it.app).await;
    run(
        &mut it.it,
        "update draft_lines set quantity = 2, unit_price = 50, discount_percent = 0;
         update draft_lines set vat_category = 'RED', vat_percent = 6 where line_number = 1;
         update draft_lines set vat_category = 'NOR', vat_percent = 23 where line_number = 2",
    )
    .await;
    it.invoice = it.it.try_issue(draft).await.unwrap();
    let first = it.lower(&[(1, "2", "20"), (2, "2", "20")]).await;
    for (series, line, category, percent) in [(more, 1, "NOR", 23), (it.credit, 2, "RED", 6)] {
        let (company, draft) = (it.it.company.id, Uuid::now_v7());
        let sql = format!(
            "insert into drafts (company_id, id, series_id, corrects_document_id, correction_reason,
                     price_without_vat)
                 values ('{company}', '{draft}', '{series}', '{}', 'Taxa', {});
             insert into draft_lines (company_id, draft_id, line_number, corrects_line, corrects_vat,
                     vat_category, vat_percent)
                 values ('{company}', '{draft}', 1, {line}, true, '{category}', {percent})",
            it.invoice.id,
            series == more
        );
        run(&mut it.it, &sql).await;
        it.it.try_issue(draft).await.unwrap();
    }
    let last = it.lower(&[(1, "2", "30"), (2, "2", "30")]).await;
    let content = ReplacementContent {
        undone_notes: vec![first.id],
        ..it.after(last.id)
    };
    let check = it.check(&content).await;
    assert_eq!(told(&check), []);
    assert_eq!(corrected(&check), ["6 23 6.80", "23 6 6.80"]);
    assert!(
        check
            .to_confirm
            .contains(&ReplacementWarning::VatCorrectedSince)
    );
    let (_, new) = it.replace(&content).await;
    assert_eq!((&new.net, &new.gross), (&it.invoice.net, &it.invoice.gross));
}

/// Nothing else writes in the log what isn't an invoice there, so it was changed.
#[tokio::test]
async fn whatever_the_log_says_of_a_replacement_is_checked() {
    for replacement in ["'x'", "null", "document_id"] {
        let it = wrong().await;
        let (note, _) = it.replace(&it.content()).await;
        let change = format!(
            "update audit_log set details = details || jsonb_build_object('replacement', {replacement})
             where action = 'replaced an invoice'"
        );
        it.it.tamper(&change).await;
        let result = it.it.company.cancel(&it.it.issuer, note.id, "Engano").await;
        assert!(
            matches!(result, Err(IssueError::Stopped)),
            "{replacement}: {result:?}"
        );
        assert!(it.it.is_stopped().await, "{replacement}");
    }
}

/// What is left of units that came back for less than they cost isn't of the ones that stayed.
#[tokio::test]
async fn the_database_never_makes_a_unit_cost_more() {
    let mut it = wrong().await;
    it.invoice_of(&[("10", "10")]).await;
    let first = it.credit(&[(1, "4", "10")]).await;
    let (last, new) = it.replace(&it.content()).await;
    let price = |id: Uuid, price: &str| {
        format!("update document_lines set unit_price = {price} where document_id = '{id}';")
    };
    // The four came back for 5 each, and the other six take what was left of them.
    let change = [
        price(first.id, "5"),
        price(last.id, "13.3333333333"),
        price(new.id, "13.3333333333"),
        format!(
            "update documents set taxes = jsonb_set(jsonb_set(taxes, '{{0,base}}', '\"80.00\"'), '{{0,vat}}', '\"18.40\"')
             where id = '{}'",
            new.id
        ),
    ];
    let refused = it.check_after(new.id, &change.concat()).await.unwrap_err();
    assert!(refused.contains("the lines aren't the ones"), "{refused}");
}

/// The same before there is a note for the rest. A line that was worth something never comes out at zero by itself.
#[tokio::test]
async fn a_line_at_zero_is_never_a_surprise() {
    let mut it = wrong().await;
    it.invoice_of(&[("10", "20"), ("1", "50")]).await;
    let first = it.lower(&[(1, "10", "20")]).await;
    let content = it.content();
    let check = it.check(&content).await;
    assert_eq!(check.to_confirm, [ReplacementWarning::LessThanInvoice]);
    assert_eq!(check.lines[0].net, "0.00");
    let content = ReplacementContent {
        undone_notes: vec![first.id],
        ..content
    };
    let (note, new) = it.replace(&content).await;
    assert_eq!((&*note.net, &*new.net), ("50.00", "250.00"));

    // Only the credit notes that came before the last one.
    let more = it.it.company.add_series(&mut it.it.app, "ND", "D").await;
    let vat = it
        .invoice_with_wrong_rate(more, ("RED", 6), ("NOR", 23))
        .await;
    let last = it.credit(&[(1, "1.5", "10.01"), (2, "2", "45")]).await;
    for undone in [vat.id, last.id, first.id, Uuid::now_v7()] {
        let content = ReplacementContent {
            undone_notes: vec![undone],
            ..it.after(last.id)
        };
        assert_eq!(
            told(&it.check(&content).await),
            [("not_found", "undone_notes", "")]
        );
    }
}

/// M26 was only valid until the start of 2024. The third invoice is still about the sale of the first.
#[tokio::test]
async fn a_reason_lasts_for_every_invoice_of_the_same_sale() {
    let mut it = wrong().await;
    let draft = it.it.company.draft(&mut it.it.app).await;
    run(
        &mut it.it,
        "update drafts set series_id = (select id from series where code = 'B'), date = '2023-06-01';
         update draft_lines set vat_category = 'ISE', vat_percent = 0, exemption_code = 'M26',
             tax_point_date = '2023-06-01'",
    )
    .await;
    it.invoice = it.it.try_issue(draft).await.unwrap();
    for (code, name) in [("C7", "Segundo"), ("C6", "Terceiro")] {
        it.right = customer(&mut it.it, code, name).await;
        let (_, new) = it.replace(&it.content()).await;
        assert_eq!(new.lines[0].exemption_code.as_deref(), Some("M26"));
        it.invoice = new;
    }
}
