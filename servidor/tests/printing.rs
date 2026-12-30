// SPDX-License-Identifier: AGPL-3.0-or-later
#![allow(clippy::unwrap_used)]
mod common;

use common::made_up::made_up;
use common::{ADMIN, APP, IssueAsSeen, NAMELESS, PERSON_NIF, Setup, dump, put_back, setup};
use open_fatura_motor::saft::SaftError;
use open_fatura_servidor::{
    Access, CancelReceiptRequest, CancelRequest, Document, ExportRequest, IssueError, Issuer, Keys,
    Period, PrintRequest, Printed, PrintingError, PrintingProgram, Receipt, ReceiptContent,
    ReceiptContentLine, ReceiptContentPayment, ReceiptRequest, ReceiptWarning, ReceiptWithholding,
    RestoredCopy, Session, SessionLimits, SignatureState, use_restored_copy,
};
use open_fatura_servidor_protocol::printing::Sheet;
use sha2::{Digest, Sha256};
use sqlx::{AssertSqlSafe, Executor, Row};
use std::fs::{self, File};
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::task::{JoinHandle, JoinSet};
use uuid::Uuid;

/// Not a test. A script of [`Printer`] runs it, to have the printing program in another process.
#[test]
#[ignore = "only runs inside other tests"]
fn printing_program() {
    let Ok(sheet) = serde_json::from_reader::<_, Sheet>(std::io::stdin()) else {
        return;
    };
    match open_fatura_testes::print(&sheet) {
        // The test itself writes to the other output.
        Ok(pdf) => File::create("/dev/fd/3").unwrap().write_all(&pdf).unwrap(),
        Err(error) => {
            write!(File::create("/dev/fd/4").unwrap(), "{error}").unwrap();
            std::process::exit(1);
        }
    }
}

struct Printer {
    it: Setup,
    program: PrintingProgram,
}

fn script(it: &Setup, name: &str, commands: &str) -> PathBuf {
    let path = it.server.folder().join(name);
    fs::write(&path, format!("#!/bin/sh\n{commands}\n")).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
    path
}

/// For a program that creates this file when it starts. If it never does, the test fails here, and doesn't
/// wait for ever.
async fn wait_until_it_starts<T>(started: &Path, printing: &JoinHandle<T>) {
    let limit = Instant::now() + Duration::from_secs(30);
    while !started.exists() {
        assert!(!printing.is_finished(), "the printing ended before");
        assert!(Instant::now() < limit, "the printing never started");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// With the one for tests, or with any other in this variable, which has to pass the same tests.
async fn printer() -> Printer {
    let it = setup().await;
    if let Some(other) = std::env::var_os("OPEN_FATURA_TEST_PRINTING") {
        fs::copy(&other, it.server.folder().join("print")).unwrap();
        let program = PrintingProgram::new(it.server.folder().join("print"));
        return Printer { it, program };
    }
    let this = std::env::current_exe().unwrap();
    let run = format!(
        "exec 3>&1 4>&2 '{}' --ignored --exact printing_program >/dev/null 2>&1",
        this.display()
    );
    let program = PrintingProgram::new(script(&it, "print", &run));
    Printer { it, program }
}

fn text(pdf: &[u8]) -> String {
    let text = pdf_extract::extract_text_from_mem(pdf).unwrap();
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

type Change = fn(&mut ReceiptContent);

/// The customer kept this part of what a line settles.
fn withhold(it: &mut ReceiptContent, line: usize, kind: &str, law: &str, amount: &str) {
    let line = &mut it.lines[line];
    let number = |text: &str| open_fatura_motor::parse_decimal(text).unwrap();
    line.received = (number(&line.received) - number(amount)).to_string();
    it.withholdings.push(ReceiptWithholding {
        document_id: line.document_id,
        kind: kind.into(),
        description: law.into(),
        amount: amount.into(),
    });
}

impl Printer {
    fn request(&self, document: Uuid) -> PrintRequest<'_> {
        PrintRequest {
            company: self.it.company.id,
            session: &self.it.company.ana,
            document,
        }
    }

    /// In the background, for whoever has this session.
    fn start(
        &self,
        program: PrintingProgram,
        session: &Session,
        document: Uuid,
    ) -> JoinHandle<Result<Printed, IssueError>> {
        let (issuer, company) = (Arc::clone(&self.it.issuer), self.it.company.id);
        let session = session.clone();
        tokio::spawn(async move {
            let request = PrintRequest {
                company,
                session: &session,
                document,
            };
            issuer.print(&program, request).await
        })
    }

    async fn try_print(&self, document: Uuid) -> Result<(String, bool), IssueError> {
        let request = self.request(document);
        let printed = self.it.issuer.print(&self.program, request).await?;
        if let Some(folder) = std::env::var_os("OPEN_FATURA_KEEP_PDF") {
            // To look at them. No test can say if a page looks good.
            fs::write(
                PathBuf::from(folder).join(format!("{document}.pdf")),
                &printed.pdf,
            )?;
        }
        Ok((text(&printed.pdf), printed.is_original))
    }

    async fn try_print_receipt(&self, receipt: Uuid) -> Result<(String, bool), IssueError> {
        let request = self.request(receipt);
        let printed = self.it.issuer.print_receipt(&self.program, request);
        let printed = printed.await?;
        if let Some(folder) = std::env::var_os("OPEN_FATURA_KEEP_PDF") {
            let path = PathBuf::from(folder).join(format!("{receipt}.pdf"));
            fs::write(path, &printed.pdf)?;
        }
        Ok((text(&printed.pdf), printed.is_original))
    }

    /// Until the application waits for what another connection has. After some time instead, a slow computer would
    /// only ask when nobody has it any more.
    async fn someone_waits(&self) {
        let mut admin = self.it.server.connect(ADMIN).await;
        let waiting = "select exists (select from pg_stat_activity
            where wait_event_type = 'Lock' and usename = 'open_fatura_app')";
        let start = Instant::now();
        while !sqlx::query_scalar::<_, bool>(waiting)
            .fetch_one(&mut admin)
            .await
            .unwrap()
        {
            assert!(start.elapsed().as_secs() < 20, "nobody waits");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    /// Issues a receipt for these amounts of these documents, all in the first way of paying.
    async fn receive(&mut self, lines: &[(&Document, &str)], change: Change) -> Receipt {
        self.receive_as(Uuid::now_v7(), lines, change).await
    }

    async fn receive_as(
        &mut self,
        receipt: Uuid,
        lines: &[(&Document, &str)],
        change: Change,
    ) -> Receipt {
        let company = self.it.company.clone();
        let find = "select coalesce((select id from series where kind = 'RG'), '00000000-0000-0000-0000-000000000000')";
        let mut series: Uuid = company.get(&mut self.it.app, find).await;
        if series.is_nil() {
            series = company.add_series(&mut self.it.app, "RG", "R").await;
        }
        let total: f64 = lines.iter().map(|it| it.1.parse::<f64>().unwrap()).sum();
        let line = |(document, amount): &(&Document, &str)| ReceiptContentLine {
            document_id: document.id,
            received: (*amount).into(),
        };
        let mut content = ReceiptContent {
            series_id: series,
            date: Some(lines[0].0.date.clone()),
            lines: lines.iter().map(line).collect(),
            payments: vec![ReceiptContentPayment {
                mechanism: "TB".into(),
                amount: Some(format!("{total:.2}")),
                date: lines[0].0.date.clone(),
            }],
            withholdings: Vec::new(),
            waives_withholding: false,
        };
        change(&mut content);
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

    async fn print(&self, document: &Document) -> String {
        self.try_print(document.id).await.unwrap().0
    }

    async fn run(&mut self, sql: &str) {
        self.it.company.run(&mut self.it.app, sql).await.unwrap();
    }

    async fn count(&self, rows: &str) -> i64 {
        let mut admin = self.it.server.connect(common::ADMIN).await;
        let count = format!("select count(*) from {rows}");
        let row = admin.fetch_one(AssertSqlSafe(count)).await.unwrap();
        row.get(0)
    }

    /// Issues an invoice with these lines: description, quantity, price, discount, category, rate,
    /// reason and date.
    async fn invoice(&mut self, lines: &[[&str; 8]]) -> Document {
        let draft = self.it.company.draft(&mut self.it.app).await;
        self.run(&format!(
            "delete from draft_lines where draft_id = '{draft}'"
        ))
        .await;
        let (company, product) = (self.it.company.id, self.it.company.product);
        for (number, line) in (1..).zip(lines) {
            let [
                text,
                quantity,
                price,
                discount,
                category,
                rate,
                reason,
                date,
            ] = line;
            self.run(&format!(
                "insert into draft_lines (company_id, draft_id, line_number, product_id, description,
                         quantity, unit_price, discount_percent, vat_category, vat_percent,
                         exemption_code, tax_point_date)
                     values ('{company}', '{draft}', {number}, '{product}', '{text}', {quantity},
                         {price}, {discount}, '{category}', {rate}, nullif('{reason}', ''),
                         nullif('{date}', '')::date)"
            ))
            .await;
        }
        self.it.try_issue(draft).await.unwrap()
    }
}

/// Without spaces, because the library that reads the PDF loses the ones between two lines.
fn assert_has(page: &str, expected: &[&str]) {
    let squeeze = |it: &str| it.replace(char::is_whitespace, "");
    for expected in expected {
        assert!(
            squeeze(page).contains(&squeeze(expected)),
            "{expected}: {page}"
        );
    }
}

/// What is inside the QR code. The program for tests writes it, and one that draws it has nothing to read here: that is for
/// the checks that every program runs.
fn assert_qr_has(page: &str, expected: &[&str]) {
    let written = page.split_once("QR: ").map(|(_, qr)| qr);
    if written.is_none() && std::env::var_os("OPEN_FATURA_TEST_PRINTING").is_some() {
        return;
    }
    assert_has(written.unwrap_or_default(), expected);
}

/// What a person reads. The program for tests writes at the end what is inside the QR code, where the
/// numbers of the AT belong.
fn without_qr(page: &str) -> &str {
    page.split_once(" QR: ").map_or(page, |(before, _)| before)
}

/// Código do IVA, article 36(5), and Despacho n.º 8632/2014, 1.5 and 2.2.
#[tokio::test]
async fn an_invoice_has_all_that_the_law_asks() {
    let mut it = printer().await;
    let document = it.it.issue().await;
    let (page, is_original) = it.try_print(document.id).await.unwrap();
    assert!(is_original);
    let signature: Vec<_> = document.signature.chars().collect();
    let printed: String = [0, 10, 20, 30].map(|it| signature[it]).iter().collect();
    assert_has(
        &page,
        &[
            "Fatura FT A/1",
            &format!("Data {}", document.date),
            // Who makes the program, and not the company.
            "Produtor de Exemplo",
            "Rua do Exemplo",
            "1000-001 Lisboa",
            "NIF 599999993",
            "Documento emitido para fins de Formação",
            "FORMAÇÃO",
            "Cliente de Exemplo",
            "Rua Um",
            "4000-001 Porto",
            "Consultoria 1,5 h 10,01 € 23% 15,02 €",
            "Reuniões 2 h 50,00 € 10% 23% 90,00 €",
            "23% 105,02 € 24,15 €",
            "Total sem IVA 105,02 €",
            "IVA 24,15 €",
            "Total 129,17 €",
            &printed,
            &format!("ATCUD:{}", document.atcud),
            "Página 1 de 1",
        ],
    );
    assert!(!page.contains("Empresa de Exemplo"), "{page}");
    // It has no certificate, and can't look like it has (2.2.2 and 2.2.3).
    let lower = page.to_lowercase();
    assert!(!lower.contains("certificad"), "{page}");
    assert!(!page.contains("via"), "{page}");
}

/// 2.2.14: each line says which reason or rate it has.
#[tokio::test]
async fn lines_say_their_rate_or_why_they_have_none() {
    let mut it = printer().await;
    let document = it
        .invoice(&[
            ["Livros", "3", "10", "0", "RED", "6", "", ""],
            ["Refeições", "1", "20", "0", "INT", "13", "", ""],
            ["Consulta", "1", "30", "0", "ISE", "0", "M07", ""],
            ["Obra", "1", "40", "0", "ISE", "0", "M31", ""],
            ["Exame", "1", "50", "0", "ISE", "0", "M07", ""],
        ])
        .await;
    assert_has(
        &it.print(&document).await,
        &[
            "Livros 3 h 10,00 € 6% 30,00 €",
            "Refeições 1 h 20,00 € 13% 20,00 €",
            "Consulta 1 h 30,00 € 0% (1) 30,00 €",
            "Obra 1 h 40,00 € 0% (2) 40,00 €",
            "Exame 1 h 50,00 € 0% (1) 50,00 €",
            "(1) Isento artigo 9.º do CIVA",
            "(2) IVA - autoliquidação",
        ],
    );
}

/// Código do IVA, article 36(5)(f).
#[tokio::test]
async fn says_when_the_service_was_if_it_was_another_day() {
    let mut it = printer().await;
    let day = ["Consultoria", "1", "10", "0", "NOR", "23", "", "2026-03-10"];
    let mut other = day;
    other[7] = "2026-03-11";
    let same = it.invoice(&[day, day]).await;
    assert_has(&it.print(&same).await, &["Data da operação 2026-03-10"]);
    let different = it.invoice(&[day, other]).await;
    let page = it.print(&different).await;
    assert_has(
        &page,
        &["Consultoria (2026-03-10)", "Consultoria (2026-03-11)"],
    );
    assert!(!page.contains("Data da operação"), "{page}");
    let today = it.it.issue().await;
    assert!(!it.print(&today).await.contains("Data da operação"));
}

/// 2.2.5.
#[tokio::test]
async fn a_final_consumer_has_no_made_up_data() {
    let mut it = printer().await;
    let draft = it.it.company.draft(&mut it.it.app).await;
    it.run("update drafts set customer_id = null, final_consumer = true")
        .await;
    let document = it.it.try_issue(draft).await.unwrap();
    let page = it.print(&document).await;
    let page = without_qr(&page);
    assert_eq!(page.matches("Consumidor final").count(), 1, "{page}");
    assert!(!page.contains("Desconhecido"), "{page}");
    assert!(!page.contains("999999990"), "{page}");
    // One that gave a name, but no NIF.
    let customer = Uuid::now_v7();
    it.run(&format!(
        "insert into customers (company_id, id, code, name, address, city, postal_code, country)
             values ('{}', '{customer}', 'C2', 'Pessoa de Exemplo', 'Rua Dois', 'Faro', '8000-001',
                 'PT')",
        it.it.company.id
    ))
    .await;
    let draft = it.it.company.draft(&mut it.it.app).await;
    it.run(&format!("update drafts set customer_id = '{customer}'"))
        .await;
    let document = it.it.try_issue(draft).await.unwrap();
    let page = it.print(&document).await;
    assert_has(
        &page,
        &["Pessoa de Exemplo", "Rua Dois", "Consumidor final"],
    );
    assert!(!without_qr(&page).contains("999999990"), "{page}");
}

/// Código do IVA, article 36(16). Neither the word that SAF-T needs, nor "Consumidor final", which is for whoever doesn't
/// give the NIF (Despacho n.º 8632/2014, 2.2.5).
#[tokio::test]
async fn whoever_only_gave_the_nif_has_only_that_on_paper() {
    let mut it = printer().await;
    it.run(NAMELESS).await;
    let invoice = it.it.issue().await;
    let credit = it.it.company.add_series(&mut it.it.app, "NC", "N").await;
    let company = it.it.company.clone();
    let back = company.note(&mut it.it.app, credit, invoice.id, &[(1, "1", "10.01")]);
    let note = back.await;
    let note = it.it.try_issue(note).await.unwrap();
    let receipt = it.receive(&[(&invoice, "10.00")], |_| {}).await;
    // Most of them pay right there.
    let series = it.it.company.add_series(&mut it.it.app, "FR", "B").await;
    let draft = it.it.company.draft(&mut it.it.app).await;
    it.run(&format!(
        "update drafts set series_id = '{series}';
         update draft_lines set tax_point_date = null;
         insert into draft_payments select company_id, id, 1, 'NU' from drafts"
    ))
    .await;
    let paid = it.it.try_issue(draft).await.unwrap();
    // Whoever says it later has it in the next one, and the ones from before stay as they were.
    it.run("update customers set name = 'Pessoa de Exemplo'")
        .await;
    for is_original in [true, false] {
        for (title, printed) in [
            ("Fatura FT A/1", it.try_print(invoice.id).await),
            ("Fatura-recibo FR B/1", it.try_print(paid.id).await),
            ("Nota de crédito NC N/1", it.try_print(note.id).await),
            ("Recibo RG R/1", it.try_print_receipt(receipt.id).await),
        ] {
            let (page, original) = printed.unwrap();
            assert_eq!(original, is_original, "{title}");
            assert_has(&page, &[title, &format!("NIF {PERSON_NIF}")]);
            let page = without_qr(&page);
            for word in ["Omisso", "Desconhecido", "Consumidor", "Pessoa"] {
                assert!(!page.contains(word), "{word}: {page}");
            }
        }
    }
    let next = it.it.issue().await;
    assert_has(&it.print(&next).await, &["Pessoa de Exemplo"]);
    // It was the name of someone, before it was the one of nobody.
    it.run(
        "insert into customers (company_id, code, name, address, city, postal_code, country)
             select id, 'C2', 'Omisso, Lda.', 'Rua Dois', 'Faro', '8000-001', 'PT' from companies",
    )
    .await;
    let draft = it.it.company.draft(&mut it.it.app).await;
    it.run("update drafts set customer_id = (select id from customers where code = 'C2')")
        .await;
    let document = it.it.try_issue(draft).await.unwrap();
    assert_has(&it.print(&document).await, &["Omisso, Lda."]);
}

/// Código do IVA, article 36(6). The reason isn't mandatory, but helps.
#[tokio::test]
async fn a_note_says_what_it_corrects() {
    let mut it = printer().await;
    let company = it.it.company.clone();
    let invoice = it.it.issue().await;
    for (kind, title) in [("NC", "Nota de crédito"), ("ND", "Nota de débito")] {
        let series = company.add_series(&mut it.it.app, kind, "N").await;
        let lines = [(1, "0.5", "4")];
        let draft = company
            .note(&mut it.it.app, series, invoice.id, &lines)
            .await;
        let note = it.it.try_issue(draft).await.unwrap();
        let reason = note.lines[0].correction_reason.clone().unwrap();
        assert_has(
            &it.print(&note).await,
            &[
                &format!("{title} {kind} N/1"),
                "Corrige a fatura FT A/1",
                &format!("Motivo {reason}"),
                "Total 2,46 €",
            ],
        );
    }
}

/// A note says what it changes in the invoice (Código do IVA, article 36(6)). Giving units back and
/// lowering the price are two different things (article 78(2)).
#[tokio::test]
async fn a_credit_note_says_if_the_units_came_back() {
    let mut it = printer().await;
    let company = it.it.company.clone();
    let invoice = it.it.issue().await;
    let series = company.add_series(&mut it.it.app, "NC", "N").await;
    let lines = [(1, "0.5", "4")];
    for (returned, expected, other) in [
        (true, "Consultoria (devolução)", "redução"),
        (false, "Consultoria (redução do preço)", "devolução"),
    ] {
        let draft = company
            .note(&mut it.it.app, series, invoice.id, &lines)
            .await;
        it.run(&format!(
            "update draft_lines set units_returned = {returned} where draft_id = '{draft}';
             update drafts set correction_reason = 'Acordo' where id = '{draft}'"
        ))
        .await;
        // A reason that nobody sees isn't one.
        it.run(
            "update drafts set correction_reason = E'\\u200b' where correction_reason = 'Acordo'",
        )
        .await;
        let result = it.it.try_issue(draft).await;
        assert!(
            matches!(
                result,
                Err(IssueError::Invalid(SaftError::InvalidField("Reason")))
            ),
            "{result:?}"
        );
        it.run(
            "update drafts set correction_reason = 'Acordo' where correction_reason = E'\\u200b'",
        )
        .await;
        let note = it.it.try_issue(draft).await.unwrap();
        let page = it.print(&note).await;
        assert_has(&page, &[expected]);
        assert!(!page.contains(other), "{page}");
    }
}

/// Whoever adds up the lines of the note gets another amount, so it says why, and which way in words. Never with a
/// sign (Despacho n.º 8632/2014, 2.2.6).
#[tokio::test]
async fn a_note_says_which_cents_it_settles() {
    let mut it = printer().await;
    let company = it.it.company.clone();
    let series = company.add_series(&mut it.it.app, "NC", "N").await;
    let settles = "Esta nota acerta os cêntimos para que as notas somem o total da fatura";
    for (units, price, returned, shown) in [
        ("3", "10.02", ["1", "1"], "0,01 € a mais no total."),
        ("6", "10.02", ["4", "1"], "0,01 € a mais no total."),
    ] {
        let draft = company.draft(&mut it.it.app).await;
        it.run(&format!(
            "update draft_lines set quantity = {units}, unit_price = {price} where line_number = 1;
             update draft_lines set vat_category = 'RED', vat_percent = 6 where line_number = 3"
        ))
        .await;
        let invoice = it.it.try_issue(draft).await.unwrap();
        assert!(!it.print(&invoice).await.contains("acerta"));
        for (units, is_last) in returned.into_iter().zip([false, true]) {
            let lines = [(1, units, price)];
            let note = company
                .note(&mut it.it.app, series, invoice.id, &lines)
                .await;
            let note = it.it.try_issue(note).await.unwrap();
            let page = it.print(&note).await;
            assert_eq!(page.contains(settles), is_last, "{page}");
            if is_last {
                let total = note.gross.replace('.', ",");
                assert_has(
                    &page,
                    &[&format!("{settles}: {shown}"), &format!("Total {total} €")],
                );
                // It already says where the cent comes from, and the total isn't the one of the exact lines.
                assert!(!page.contains("valores exatos"), "{page}");
                assert!(!page.contains("arredondadas ao cêntimo"), "{page}");
            }
        }
    }
}

/// What the note settles may not explain everything. The other cents come from what shows being rounded.
#[tokio::test]
async fn a_note_that_settles_can_also_have_rounded_amounts() {
    let mut it = printer().await;
    let company = it.it.company.clone();
    let series = company.add_series(&mut it.it.app, "NC", "N").await;
    let settles = "Esta nota acerta os cêntimos para que as notas somem o total da fatura: 0,01 € a mais no total.";
    let rounded = "As parcelas que aqui se mostram estão arredondadas ao cêntimo.";
    let line =
        |units, price, category, rate| ["Consultoria", units, price, "0", category, rate, "", ""];
    for (lines, before, shown) in [
        // The lines show 0.05 and 0.86, and the base 0.92.
        (
            [
                line("2", "0.054", "RED", "6"),
                line("3", "0.863", "RED", "6"),
            ],
            1,
            ["0,05 €", "0,86 €", "Total sem IVA 0,92 €"],
        ),
        // The rates show 0.00 and 0.07 of VAT, and the total has 0.08.
        (
            [
                line("4", "0.016", "RED", "6"),
                line("3", "0.572", "INT", "13"),
            ],
            0,
            ["6% 0,02 € 0,00 €", "13% 0,57 € 0,07 €", "IVA 0,08 €"],
        ),
    ] {
        let invoice = it.invoice(&lines).await;
        let units = [(1, "1", lines[0][2]), (2, "1", lines[1][2])];
        let mut last = None;
        for _ in 0..=before {
            let note = company
                .note(&mut it.it.app, series, invoice.id, &units)
                .await;
            last = Some(it.it.try_issue(note).await.unwrap());
        }
        let page = it.print(&last.unwrap()).await;
        assert_has(&page, &[&format!("{settles} {rounded}")]);
        assert_has(&page, &shown);
        assert!(!page.contains("valores exatos"), "{page}");
    }
}

/// 0.102 and its VAT are 0.12546, which would be 0.13, and the note takes a cent less. Its amounts show as 0.10 and
/// 0.02, which already give 0.12. Without saying that they are rounded, nobody could tell where that cent is.
#[tokio::test]
async fn a_note_says_why_the_cent_it_settles_does_not_show() {
    let mut it = printer().await;
    let company = it.it.company.clone();
    let series = company.add_series(&mut it.it.app, "NC", "N").await;
    let invoice = it
        .invoice(&[["Consultoria", "2", "0.102", "0", "NOR", "23", "", ""]])
        .await;
    let unit = [(1, "1", "0.102")];
    let note = company
        .note(&mut it.it.app, series, invoice.id, &unit)
        .await;
    let note = it.it.try_issue(note).await.unwrap();
    assert!(note.lines_add_up());
    assert!(!note.totals_add_up());
    let page = it.print(&note).await;
    assert_has(
        &page,
        &[
            "Total sem IVA 0,10 € IVA 0,02 € Total 0,12 €",
            "0,01 € a menos no total. As parcelas que aqui se mostram estão arredondadas ao cêntimo.",
        ],
    );
}

/// See `whoever_writes_a_note_knows_that_some_vat_does_not_fit`. The page and the QR code have two decimal places, and
/// the same amounts.
#[tokio::test]
async fn a_note_without_a_base_shows_its_vat() {
    let mut it = printer().await;
    let company = it.it.company.clone();
    let series = company.add_series(&mut it.it.app, "NC", "N").await;
    let line = ["Parafusos", "60", "0.004", "0", "NOR", "23", "", ""];
    let invoice = it.invoice(&[line]).await;
    let mut notes = Vec::new();
    for _ in 0..60 {
        let lines = [(1, "1", "0.004")];
        let note = company.note(&mut it.it.app, series, invoice.id, &lines);
        let note = note.await;
        notes.push(it.it.try_issue(note).await.unwrap());
    }
    let cancelled = common::worth_nothing_and_one_more(&notes);
    let units = cancelled.len().to_string();
    for note in cancelled {
        company.cancel(&it.it.issuer, note, "Engano").await.unwrap();
    }
    let lines = [(1, &*units, "0.004")];
    let note = company
        .note(&mut it.it.app, series, invoice.id, &lines)
        .await;
    let note = it.it.try_issue(note).await.unwrap();
    let page = it.print(&note).await;
    assert_has(
        &page,
        &[
            "Total sem IVA 0,00 €",
            "IVA 0,01 €",
            "Total 0,01 €",
            "0,12 € a menos no valor sem IVA, 0,02 € a menos no IVA e 0,14 € a menos no total.",
        ],
    );
    assert_qr_has(&page, &["*I1:PT*I8:0.01*N:0.01*O:0.01*"]);
}

/// Ofício-Circulado n.º 25131/2026, example 9: "evidenciando a referência à fatura original e a taxa
/// corrigida".
#[tokio::test]
async fn a_note_of_vat_shows_both_rates() {
    let mut it = printer().await;
    let company = it.it.company.clone();
    let invoice = it
        .invoice(&[["Livros", "10", "100", "0", "NOR", "23", "", ""]])
        .await;
    let series = company.add_series(&mut it.it.app, "NC", "N").await;
    for (category, rate, reason, expected) in [
        (
            "RED",
            "6",
            "null",
            "Livros 10 h 1 000,00 € 23% 230,00 € 6% 60,00 € 170,00 €",
        ),
        (
            "ISE",
            "0",
            "'M07'",
            "Livros 10 h 1 000,00 € 6% 60,00 € 0% (1) 0,00 € 60,00 €",
        ),
    ] {
        let draft = Uuid::now_v7();
        it.run(&format!(
            "insert into drafts (company_id, id, series_id, corrects_document_id,
                     correction_reason)
                 values ('{0}', '{draft}', '{series}', '{1}', 'Taxa errada');
             insert into draft_lines (company_id, draft_id, line_number, corrects_line, corrects_vat,
                     vat_category, vat_percent, exemption_code)
                 values ('{0}', '{draft}', 1, 1, true, '{category}', {rate}, {reason})",
            company.id, invoice.id
        ))
        .await;
        let note = it.it.try_issue(draft).await.unwrap();
        let page = it.print(&note).await;
        assert_has(
            &page,
            &["Corrige a fatura FT A/1", "Motivo Taxa errada", expected],
        );
        // The second one starts from 6%, and the invoice never had that rate.
        assert!(!page.contains("faturad"), "{page}");
        assert_eq!(page.contains("(1) Isento artigo 9.º do CIVA"), rate == "0");
        assert!(!page.contains('-') || !page.contains("€ -"), "{page}");
    }
}

/// From 23% to 13%, each line of 0.65 has 0.065 of VAT less. They show 0.14 in all, and the note has 0.13.
#[tokio::test]
async fn a_note_of_vat_says_that_its_lines_show_a_cent_more() {
    let mut it = printer().await;
    let company = it.it.company.clone();
    let line = ["Lápis", "1", "0.65", "0", "NOR", "23", "", ""];
    let series = company.add_series(&mut it.it.app, "NC", "N").await;
    for (lines, shown, says_it) in [(2, "0,13 €", true), (1, "0,07 €", false)] {
        let invoice = it.invoice(&vec![line; lines]).await;
        let draft = Uuid::now_v7();
        it.run(&format!(
            "insert into drafts (company_id, id, series_id, corrects_document_id, correction_reason)
                 values ('{0}', '{draft}', '{series}', '{1}', 'Taxa errada');
             insert into draft_lines (company_id, draft_id, line_number, corrects_line, corrects_vat,
                     vat_category, vat_percent)
                 select '{0}', '{draft}', n, n, true, 'INT', 13 from generate_series(1, {lines}) n",
            company.id, invoice.id
        ))
        .await;
        let note = it.it.try_issue(draft).await.unwrap();
        assert_eq!(note.lines_add_up(), !says_it);
        let page = it.print(&note).await;
        assert!(page.matches("0,07 €").count() >= lines, "{page}");
        assert_has(&page, &[&format!("IVA {shown}")]);
        let told = page.contains("Os totais são calculados com os valores exatos.");
        assert_eq!(told, says_it, "{page}");
    }
}

/// 2.2.15. The content stays, also when the customer changes.
#[tokio::test]
async fn only_the_first_one_is_the_original() {
    let mut it = printer().await;
    let document = it.it.issue().await;
    let (first, is_original) = it.try_print(document.id).await.unwrap();
    assert!(is_original);
    it.run("update customers set address = 'Rua Nova'").await;
    let (second, is_original) = it.try_print(document.id).await.unwrap();
    assert!(!is_original);
    assert_has(&second, &["2.ª via, não é o original"]);
    assert_eq!(second.replace("2.ª via, não é o original ", ""), first);
    // Not even if two people ask at once.
    let document = it.it.issue().await;
    let (one, two) = tokio::join!(it.try_print(document.id), it.try_print(document.id));
    assert_ne!(one.unwrap().1, two.unwrap().1);
    // Nor if someone else is about to get it. Whoever comes next waits, and gets a copy.
    let document = it.it.issue().await;
    let mut other = it.it.server.connect(APP).await;
    let gets_it = format!(
        "{}; select from lock_document('{1}');
         insert into audit_log (company_id, user_code, action, details)
         values ('{2}', 'ana', 'printed the original', jsonb_build_object('document_id', '{1}'))",
        it.it.company.begin(),
        document.id,
        it.it.company.id
    );
    other
        .execute(sqlx::raw_sql(AssertSqlSafe(gets_it)))
        .await
        .unwrap();
    let ends = async {
        it.someone_waits().await;
        other.execute("commit").await.unwrap();
    };
    let (printed, ()) = tokio::join!(it.try_print(document.id), ends);
    assert!(!printed.unwrap().1);
}

/// Another way for an original to leave only changes the two functions that say it. Whoever prints, shows or cancels, and
/// what the log says of it, follows them.
#[tokio::test]
async fn one_place_says_if_the_original_is_out() {
    let mut it = printer().await;
    let document = it.it.issue().await;
    let receipt = it.receive(&[(&document, "10.00")], |_| ()).await;
    let other = it.it.issue().await;
    let company = it.it.company.clone();
    let mut owner = it.it.server.connect(common::OWNER).await;
    for (function, id) in [
        ("is_document_printed(p_document uuid)", "p_document"),
        ("is_receipt_printed(p_receipt uuid)", "p_receipt"),
    ] {
        let sent = format!(
            "create or replace function {function} returns boolean language sql stable
                 return {id} is not null"
        );
        owner.execute(AssertSqlSafe(sent)).await.unwrap();
    }
    let issuer = &it.it.issuer;
    assert!(!it.try_print(document.id).await.unwrap().1);
    assert!(!it.try_print_receipt(receipt.id).await.unwrap().1);
    let shown = issuer.document(company.id, &company.ana, document.id).await;
    assert!(shown.unwrap().original_printed);
    let shown = issuer.receipt(company.id, &company.ana, receipt.id).await;
    assert!(shown.unwrap().original_printed);

    let request = company.cancel_request(other.id, "Engano");
    let error = issuer.cancel(request).await.unwrap_err();
    assert!(matches!(error, IssueError::OriginalWasPrinted), "{error:?}");
    let request = CancelRequest {
        original_printed: true,
        original_recovered: true,
        ..request
    };
    issuer.cancel(request).await.unwrap();
    let request = CancelReceiptRequest {
        company: company.id,
        session: &company.chefe,
        receipt: receipt.id,
        reason: "Engano",
        original_printed: false,
        original_recovered: false,
        confirmed: &[],
    };
    let error = issuer.cancel_receipt(request).await.unwrap_err();
    assert!(matches!(error, IssueError::OriginalWasPrinted), "{error:?}");
    let request = CancelReceiptRequest {
        original_printed: true,
        original_recovered: true,
        ..request
    };
    issuer.cancel_receipt(request).await.unwrap();
    // It would say `not in this log` if the database had asked in another place.
    let log = "audit_log where action like 'cancelled a %' and details ? 'confirmed'
        and not details ? 'original'";
    assert_eq!(it.count(log).await, 2);
}

/// AT, frequently asked questions 2764 and 4443.
#[tokio::test]
async fn a_cancelled_document_says_so() {
    let mut it = printer().await;
    let document = it.it.issue().await;
    let company = it.it.company.clone();
    company
        .cancel(&it.it.issuer, document.id, "Engano")
        .await
        .unwrap();
    let (page, is_original) = it.try_print(document.id).await.unwrap();
    // Nobody got the original, and now nobody can.
    assert!(!is_original);
    assert_has(
        &page,
        &[
            "DOCUMENTO ANULADO",
            "2.ª via, não é o original",
            "Total 129,17 €",
        ],
    );
}

/// Despacho n.º 8632/2014, 1.10 and 1.11.
#[tokio::test]
async fn only_prints_what_was_issued() {
    let mut it = printer().await;
    let draft = it.it.company.draft(&mut it.it.app).await;
    let not_found = |result: &Result<_, _>| matches!(result, Err(IssueError::NotFound));
    assert!(not_found(&it.try_print(draft).await));
    let document = it.it.issue().await;
    // Someone from another company.
    let other = common::Company::another(&it.it.server, 1).await;
    let stranger = PrintRequest {
        session: &other.ana,
        ..it.request(document.id)
    };
    let result = it.it.issuer.print(&it.program, stranger).await;
    assert!(matches!(result, Err(IssueError::UnknownUser)), "{result:?}");
    let request = PrintRequest {
        company: other.id,
        session: &other.ana,
        document: document.id,
    };
    let result = it.it.issuer.print(&it.program, request).await;
    assert!(matches!(result, Err(IssueError::NotFound)));
    it.it
        .tamper("update document_lines set description = 'Outra' where line_number = 1")
        .await;
    assert!(matches!(
        it.try_print(document.id).await,
        Err(IssueError::Stopped)
    ));
}

/// Nothing is printed without a session, and it has to last until the PDF is given.
#[tokio::test(flavor = "multi_thread")]
async fn only_prints_for_who_is_signed_in() {
    let mut it = printer().await;
    let document = it.it.issue().await;
    let pool = it.it.server.pool(APP).await;
    let access = Access::new(pool, SessionLimits::default()).await.unwrap();
    let nobody = Session::parse(&"0".repeat(64)).unwrap();
    let ended = it.it.company.invite(&mut it.it.app, "eva", "member").await;
    access.sign_out(&ended).await.unwrap();
    // It doesn't even get to the program.
    let never = PrintingProgram::new("/nonexistent/print");
    for session in [&nobody, &ended] {
        let request = PrintRequest {
            session,
            ..it.request(document.id)
        };
        let result = it.it.issuer.print(&never, request).await;
        assert!(matches!(result, Err(IssueError::SignedOut)), "{result:?}");
    }

    let started = it.it.server.folder().join("started");
    let slow = format!(
        "touch '{}'; sleep 1; exec '{}'",
        started.display(),
        it.it.server.folder().join("print").display()
    );
    let slow = script(&it.it, "slow", &slow);
    let printed = "audit_log where action = 'printed the original'";
    let pool = it.it.server.pool(APP).await;
    let access = Access::new(pool, SessionLimits::default()).await.unwrap();
    // The original, and then a copy.
    for was_printed in [false, true] {
        if was_printed {
            assert!(it.try_print(document.id).await.unwrap().1);
        }
        let logged = it.count(printed).await;
        let bia = if was_printed { "bia2" } else { "bia" };
        let session = it.it.company.invite(&mut it.it.app, bia, "member").await;
        let printing = it.start(PrintingProgram::new(&slow), &session, document.id);
        wait_until_it_starts(&started, &printing).await;
        access.sign_out(&session).await.unwrap();
        let result = printing.await.unwrap();
        assert!(matches!(result, Err(IssueError::SignedOut)), "{result:?}");
        assert_eq!(it.count(printed).await, logged);
        fs::remove_file(&started).unwrap();
    }
}

/// An accountant also needs the documents (docs/base-de-dados.md). The log says who got the original.
#[tokio::test]
async fn someone_who_only_reads_can_print() {
    let mut it = printer().await;
    let document = it.it.issue().await;
    let session = it
        .it
        .company
        .invite(&mut it.it.app, "contas", "reader")
        .await;
    for is_original in [true, false] {
        let request = PrintRequest {
            session: &session,
            ..it.request(document.id)
        };
        let printed = it.it.issuer.print(&it.program, request).await.unwrap();
        assert_eq!(printed.is_original, is_original);
    }
    let log = format!(
        "audit_log l join sessions s on s.id = l.session_id
         where l.action = 'printed the original' and l.user_code = 'contas'
             and s.token_hash = '\\x{}'",
        common::hash_of(&session.expose())
    );
    assert_eq!(it.count(&log).await, 1);
}

/// The document is issued either way, and can be printed later.
#[tokio::test]
async fn a_failure_does_not_use_up_the_original() {
    let mut it = printer().await;
    let document = it.it.issue().await;
    let request = it.request(document.id);
    let good = |name: &str, commands: &str| PrintingProgram::new(script(&it.it, name, commands));
    let broken = PrintingProgram::new("/nonexistent/print");
    let result = it.it.issuer.print(&broken, request).await;
    assert!(matches!(
        result,
        Err(IssueError::Printing(PrintingError::Unavailable(_)))
    ));
    let refuses = good("refuses", "echo 'no such letter' >&2; exit 1");
    let result = it.it.issuer.print(&refuses, request).await;
    assert!(matches!(
        result,
        Err(IssueError::Printing(PrintingError::Refused(why))) if why == "no such letter"
    ));
    // It crashed, or the system ended it. That says nothing about the document.
    for commands in ["cat >/dev/null; kill -9 $$", "cat >/dev/null; exit 101"] {
        let program = good("crashes", commands);
        let result = it.it.issuer.print(&program, request).await;
        assert!(
            matches!(
                result,
                Err(IssueError::Printing(PrintingError::Unavailable(_)))
            ),
            "{commands}"
        );
    }
    // Half a file, or something else.
    for commands in [
        "cat >/dev/null; printf '%%PDF-1.7 half'",
        "cat >/dev/null; echo hello",
        "exit 0",
    ] {
        let program = good("strange", commands);
        let result = it.it.issuer.print(&program, request).await;
        assert!(matches!(result, Err(IssueError::Printing(_))), "{commands}");
    }
    let slow = good("slow", "exec sleep 60").with_patience(Duration::from_millis(300));
    let start = Instant::now();
    let result = it.it.issuer.print(&slow, request).await;
    assert!(matches!(
        result,
        Err(IssueError::Printing(PrintingError::TimedOut))
    ));
    assert!(start.elapsed() < Duration::from_secs(5));
    assert!(it.try_print(document.id).await.unwrap().1);
}

/// Someone is waiting for the paper, and only the program knows why there is none. Neither cancelling that document nor
/// issuing the next one can depend on it.
#[tokio::test]
async fn one_that_cannot_be_drawn_can_be_cancelled_and_issued_again() {
    let mut it = printer().await;
    let company = it.it.company.clone();
    let real = it.it.server.folder().join("print");
    let refuses = format!(
        "sheet=$(/bin/cat)
        case $sheet in *'\"number\":\"FT A/1\"'*|*'\"number\":\"RG R/1\"'*) echo 'no' >&2; exit 1;; esac
        printf %s \"$sheet\" | '{}'",
        real.display()
    );
    it.program = PrintingProgram::new(script(&it.it, "refuses", &refuses));
    let is_refused = |result: Result<(String, bool), IssueError>| {
        let refused = matches!(
            &result,
            Err(IssueError::Printing(PrintingError::Refused(_)))
        );
        assert!(refused, "{result:?}");
    };

    let wrong = it.it.issue().await;
    is_refused(it.try_print(wrong.id).await);
    // Nobody is asked about a paper that never existed.
    let cancelled = company.cancel(&it.it.issuer, wrong.id, "Não se imprime");
    cancelled.await.unwrap();
    // It's still the only one that can't be drawn.
    is_refused(it.try_print(wrong.id).await);
    let right = it.it.issue().await;
    assert_eq!(right.document_number, "FT A/2");
    let (page, is_original) = it.try_print(right.id).await.unwrap();
    assert!(is_original);
    assert_has(&page, &["FT A/2"]);

    // The same for a receipt.
    let lines = [(&right, "10.00")];
    let wrong = it.receive(&lines, |_| ()).await;
    is_refused(it.try_print_receipt(wrong.id).await);
    let request = CancelReceiptRequest {
        company: company.id,
        session: &company.chefe,
        receipt: wrong.id,
        reason: "Não se imprime",
        original_printed: false,
        original_recovered: false,
        confirmed: &[],
    };
    it.it.issuer.cancel_receipt(request).await.unwrap();
    let right = it.receive(&lines, |_| ()).await;
    assert_eq!(right.document_number, "RG R/2");
    assert!(it.try_print_receipt(right.id).await.unwrap().1);
}

/// Someone with full access puts this sheet in the place of the one of a document, with all the hashes right.
async fn keep_another(it: &Printer, document: &mut Document, sheet: &str) {
    let mut admin = it.it.server.connect(ADMIN).await;
    let set = "set session_replication_role = replica";
    admin.execute(set).await.unwrap();
    sqlx::query("update document_sheets set sheet = $1 where document_id = $2")
        .bind(sheet)
        .bind(document.id)
        .execute(&mut admin)
        .await
        .unwrap();
    document.sheet_hash = Some(sha256(sheet));
    it.it.replace(document).await;
}

fn sha256(text: &str) -> String {
    let hash = Sha256::digest(text);
    hash.iter().map(|byte| format!("{byte:02x}")).collect()
}

async fn kept(it: &mut Printer, document: Uuid) -> String {
    let sheet = format!("select sheet from document_sheets where document_id = '{document}'");
    it.it.company.get(&mut it.it.app, &sheet).await
}

/// Despacho n.º 8632/2014, 2.2.15. The words of the program can change after a document was issued, and its paper can't.
#[tokio::test]
async fn the_paper_has_the_words_of_the_day_it_was_issued() {
    let mut it = printer().await;
    let mut document = it.it.issue().await;
    // As if the program of that day had other words, and another way to write an amount.
    let sheet = kept(&mut it, document.id).await;
    let older = sheet.replace("Total sem IVA", "Base de outrora").replace(
        "Documento emitido para fins de Formação",
        "Formação de outrora",
    );
    assert_ne!(sheet, older);
    keep_another(&it, &mut document, &older).await;
    let words = ["Base de outrora", "Formação de outrora"];
    let (original, is_original) = it.try_print(document.id).await.unwrap();
    assert!(is_original);
    let (copy, is_original) = it.try_print(document.id).await.unwrap();
    assert!(!is_original);
    let company = it.it.company.clone();
    let mut request = company.cancel_request(document.id, "Engano");
    (request.original_printed, request.original_recovered) = (true, true);
    it.it.issuer.cancel(request).await.unwrap();
    let (cancelled, _) = it.try_print(document.id).await.unwrap();
    for (page, later) in [
        (&original, ""),
        (&copy, "2.ª via, não é o original"),
        (&cancelled, "DOCUMENTO ANULADO 2.ª via, não é o original"),
    ] {
        assert_has(page, &words);
        // Only what happened since then goes with it, and after what it had.
        assert_has(
            page,
            &[&format!("Formação de outrora {later} Fatura FT A/1")],
        );
        assert!(!page.contains("Total sem IVA"), "{page}");
        let squeeze = |it: &str| it.replace(char::is_whitespace, "");
        assert_eq!(
            squeeze(page).replacen(&squeeze(later), "", 1),
            squeeze(&original)
        );
    }
}

/// Every kind of document has one, and nobody has to print it first.
#[tokio::test]
async fn whatever_is_issued_has_its_sheet() {
    let mut it = printer().await;
    let company = it.it.company.clone();
    let invoice = it.it.issue().await;
    for kind in ["NC", "ND"] {
        let series = company.add_series(&mut it.it.app, kind, "N").await;
        let lines = [(1, "0.5", "4")];
        let note = company.note(&mut it.it.app, series, invoice.id, &lines);
        let note = note.await;
        it.it.try_issue(note).await.unwrap();
    }
    it.receive(&[(&invoice, "10.00")], |_| ()).await;
    let series = company.add_series(&mut it.it.app, "FR", "R").await;
    for withheld in ["0", "29.17"] {
        let draft = company.draft(&mut it.it.app).await;
        it.run(&format!(
            "update drafts set series_id = '{series}', date = '2026-12-01';
             update draft_lines set tax_point_date = null;
             insert into draft_payments select company_id, id, 1, 'NU', 129.17 - {withheld} from drafts;
             insert into draft_withholdings
                 select company_id, id, 1, 'IRS', 'Lei A', {withheld} from drafts where {withheld} > 0"
        ))
        .await;
        it.it.try_issue(draft).await.unwrap();
    }
    let mut admin = it.it.server.connect(ADMIN).await;
    let kept: Vec<(String, String)> = sqlx::query_as(
        "select d.document_number, s.sheet from documents d join document_sheets s on s.document_id = d.id
             where d.sheet_hash = encode(sha256(convert_to(s.sheet, 'UTF8')), 'hex')
         union all
         select r.document_number, s.sheet from receipts r join receipt_sheets s on s.receipt_id = r.id
             where r.sheet_hash = encode(sha256(convert_to(s.sheet, 'UTF8')), 'hex')
         order by 1",
    )
    .fetch_all(&mut admin)
    .await
    .unwrap();
    let numbers: Vec<_> = kept.iter().map(|it| &*it.0).collect();
    assert_eq!(
        numbers,
        ["FR R/1", "FR R/2", "FT A/1", "NC N/1", "ND N/1", "RG R/1"]
    );
    for (number, sheet) in kept {
        assert!(sheet.contains("\"format\":1"), "{sheet}");
        assert!(
            sheet.contains(&format!("\"number\":\"{number}\"")),
            "{sheet}"
        );
        // What comes later isn't there.
        for later in ["ANULADO", "2.ª via"] {
            assert!(!sheet.contains(later), "{sheet}");
        }
    }
    assert!(it.it.checker.verify(company.id).await.unwrap().is_empty());
    // Whoever describes a stopped company knows everything that each kind of document has.
    let stop = "insert into audit_log (company_id, action, details)
            select company_id, 'created a series', jsonb_build_object('kind', kind, 'code', code) from series;
        insert into integrity_failures (company_id, problem) select id,
            'FR R/1 FR R/2 FT A/1 NC N/1 ND N/1 RG R/1' from companies";
    admin.execute(stop).await.unwrap();
    let described = it.it.checker.describe(company.id, "599999993", 40).await;
    let described = described.unwrap().unwrap();
    // Also the one of a receipt.
    let used = described.series.iter().filter(|it| it.documents > Some(0));
    let states: Vec<_> = used.map(|it| it.last_signature_state).collect();
    assert_eq!(states, vec![Some(SignatureState::Right); states.len()]);
    assert!(states.len() >= 5, "{states:?}");
    let documents = described.documents;
    assert_eq!(documents.len(), 6);
    for document in documents {
        assert!(document.is_complete, "{document:?}");
        assert_eq!(document.unknown_fields, 0, "{document:?}");
    }
}

#[tokio::test]
async fn a_sheet_that_is_not_the_one_of_its_document_stops_the_company() {
    for change in [
        "update document_sheets set sheet = replace(sheet, 'Fatura', 'Factura') where document_id = '{first}'",
        "update document_sheets set sheet = (
             select sheet from document_sheets where document_id = '{second}'
         ) where document_id = '{first}'",
        "delete from document_sheets where document_id = '{first}'",
    ] {
        let mut it = printer().await;
        let (first, second) = (it.it.issue().await.id, it.it.issue().await.id);
        let change = change
            .replace("{first}", &first.to_string())
            .replace("{second}", &second.to_string());
        it.it.tamper(&change).await;
        let result = it.try_print(first).await;
        assert!(
            matches!(result, Err(IssueError::Stopped)),
            "{change}: {result:?}"
        );
        let why = "select problem from integrity_failures";
        let why: String = it.it.company.get(&mut it.it.app, why).await;
        assert_eq!(why, "FT A/1: its sheet isn't the one that was issued");
        assert!(it.it.is_stopped().await, "{change}");
        // The others still come out.
        assert!(it.try_print(second).await.unwrap().1);
    }
    // The same for a receipt.
    let mut it = printer().await;
    let invoice = it.it.issue().await;
    let receipt = it.receive(&[(&invoice, "10.00")], |_| ()).await;
    it.it
        .tamper("update receipt_sheets set sheet = replace(sheet, 'Recibo', 'Fatura')")
        .await;
    let result = it.try_print_receipt(receipt.id).await;
    assert!(matches!(result, Err(IssueError::Stopped)), "{result:?}");
    assert!(it.it.is_stopped().await);
}

/// The signature covers the number, the date and the total, and not the sheet. So nothing comes out with others, even if
/// all the hashes are right.
#[tokio::test]
async fn a_sheet_with_another_total_is_not_printed() {
    let mut it = printer().await;
    let mut document = it.it.issue().await;
    let sheet = kept(&mut it, document.id).await;
    let other = sheet.replace("[\"Total\",\"", "[\"Total\",\"9");
    assert_ne!(sheet, other);
    keep_another(&it, &mut document, &other).await;
    let result = it.try_print(document.id).await;
    assert!(matches!(result, Err(IssueError::Stopped)), "{result:?}");
    assert!(it.it.is_stopped().await);
}

/// Only the ones from before the sheets come out with the words of now.
#[tokio::test]
async fn a_new_document_without_its_sheet_is_not_printed() {
    let mut it = printer().await;
    let (mut first, mut second) = (it.it.issue().await, it.it.issue().await);
    for document in [&mut first, &mut second] {
        let id = document.id;
        let gone = format!("delete from document_sheets where document_id = '{id}'");
        it.it.tamper(&gone).await;
        document.sheet_hash = None;
        it.it.replace(document).await;
    }
    it.it.had_no_sheets(&first).await;
    assert!(it.try_print(first.id).await.unwrap().1);
    let result = it.try_print(second.id).await;
    assert!(matches!(result, Err(IssueError::Stopped)), "{result:?}");
    let why = "select problem from integrity_failures";
    let why: String = it.it.company.get(&mut it.it.app, why).await;
    assert_eq!(why, "FT A/2: its sheet isn't the one that was issued");
}

/// It's all there, and nobody changed it. Only another version of the program can say what it means.
#[tokio::test]
async fn a_sheet_of_a_newer_program_does_not_stop_the_company() {
    let mut it = printer().await;
    let mut document = it.it.issue().await;
    let sheet = kept(&mut it, document.id).await;
    let newer = sheet.replace("\"format\":1", "\"format\":2,\"more\":[]");
    assert_ne!(sheet, newer);
    keep_another(&it, &mut document, &newer).await;
    let result = it.try_print(document.id).await;
    assert!(
        matches!(result, Err(IssueError::Printing(PrintingError::NewerSheet))),
        "{result:?}"
    );
    assert!(!it.it.is_stopped().await);
    let company = it.it.company.id;
    assert!(it.it.checker.verify(company).await.unwrap().is_empty());
}

/// All of it or nothing: no document, no number and no sheet.
#[tokio::test]
async fn without_room_for_the_sheet_nothing_is_issued() {
    let mut it = printer().await;
    let invoice = it.it.issue().await;
    let draft = it.it.company.draft(&mut it.it.app).await;
    let mut admin = it.it.server.connect(ADMIN).await;
    let full = "create function full_disk() returns trigger language plpgsql as
            'begin raise exception ''no space left on device'' using errcode = ''disk_full''; end';
        create trigger full_disk before insert on document_sheets for each row execute function full_disk();
        create trigger full_disk before insert on receipt_sheets for each row execute function full_disk()";
    admin.execute(sqlx::raw_sql(full)).await.unwrap();
    let result = it.it.try_issue(draft).await;
    assert!(matches!(result, Err(IssueError::Database(_))), "{result:?}");
    let everything = "(select id from documents union all select id from receipts
        union all select document_id from document_sheets union all select receipt_id from receipt_sheets) x";
    assert_eq!(it.count(everything).await, 2);
    assert_eq!(it.count("drafts").await, 1);
    let again =
        "drop trigger full_disk on document_sheets; drop trigger full_disk on receipt_sheets";
    admin.execute(sqlx::raw_sql(again)).await.unwrap();
    let next = it.it.try_issue(draft).await.unwrap();
    assert_eq!(next.number, invoice.number + 1);
}

/// The most lines that were ever printed in time.
#[tokio::test]
async fn a_document_that_is_too_long_to_print_is_not_issued() {
    let mut it = printer().await;
    let (company, product) = (it.it.company.id, it.it.company.product);
    for (lines, is_issued) in [(2001, false), (2000, true)] {
        let draft = it.it.company.draft(&mut it.it.app).await;
        it.run(&format!(
            "delete from draft_lines where draft_id = '{draft}';
             insert into draft_lines (company_id, draft_id, line_number, product_id, quantity,
                     unit_price, discount_percent, vat_category, vat_percent)
                 select '{company}', '{draft}', n, '{product}', 1, 1, 0, 'NOR', 23
                 from generate_series(1, {lines}) n"
        ))
        .await;
        let result = it.it.try_issue(draft).await;
        assert_eq!(result.is_ok(), is_issued, "{:?}", result.err());
        if let Err(error) = result {
            assert!(matches!(
                error,
                IssueError::Invalid(SaftError::InvalidField("LineNumber"))
            ));
        }
    }
}

/// An issued document can't be changed, so it would never have a PDF.
#[tokio::test]
async fn letters_that_cannot_be_printed_are_not_issued() {
    let mut it = printer().await;
    let line = ["Consultoria", "1", "10", "0", "NOR", "23", "", ""];
    let company = it.it.company.id;
    for (place, sql) in [
        (
            "line",
            "update draft_lines set description = 'Loja 😀 北京' where draft_id = '{}'",
        ),
        (
            "customer",
            "update customers set name = 'Loja 😀 北京' where '{}' <> ''",
        ),
    ] {
        let draft = it.it.company.draft(&mut it.it.app).await;
        it.run(&sql.replace("{}", &draft.to_string())).await;
        let result = it.it.try_issue(draft).await;
        assert!(
            matches!(&result, Err(IssueError::CannotPrint(it)) if it == "😀北京"),
            "{place}: {result:?}"
        );
    }
    it.run("update customers set name = 'Cliente de Exemplo'")
        .await;
    // Nobody sees these, so the paper would say less than what was signed, or nothing.
    for (description, expected) in [("Vale 50\u{80}", "\u{80}"), ("Loja \u{e001}", "\u{e001}")] {
        let draft = it.it.company.draft(&mut it.it.app).await;
        it.run(&format!(
            "update draft_lines set description = '{description}' where draft_id = '{draft}'"
        ))
        .await;
        let result = it.it.try_issue(draft).await;
        assert!(
            matches!(&result, Err(IssueError::CannotPrint(it)) if it == expected),
            "{result:?}"
        );
    }
    // Text that shows nothing isn't a problem of its characters, so the error says which field it is.
    for (sql, field) in [
        (
            "update draft_lines set description = E'\\u200b\\u00ad\\u034f' where draft_id = '{}'",
            "Description",
        ),
        (
            "update draft_lines set description = '   ' where draft_id = '{}'",
            "Description",
        ),
        (
            "update customers set name = E' \\u200b' where '{}' <> ''",
            "CompanyName",
        ),
        (
            "update customers set name = 'A', address = '   ' where '{}' <> ''",
            "AddressDetail",
        ),
        (
            "update customers set address = 'A', city = E'\\u00ad' where '{}' <> ''",
            "City",
        ),
        (
            "update customers set city = 'A', postal_code = E'\\u200b' where '{}' <> ''",
            "PostalCode",
        ),
        (
            "update customers set postal_code = '4000-001';
             update products set unit = E'\\u200b' where '{}' <> ''",
            "UnitOfMeasure",
        ),
    ] {
        let draft = it.it.company.draft(&mut it.it.app).await;
        it.run(&sql.replace("{}", &draft.to_string())).await;
        let result = it.it.try_issue(draft).await;
        assert!(
            matches!(&result, Err(IssueError::Invalid(SaftError::InvalidField(it))) if *it == field),
            "{sql}: {result:?}"
        );
    }
    it.run("update products set unit = 'h'").await;
    // The table refuses these now, but may have them from before. All of it, in a foreign one, and one
    // letter after the right number, as when it's copied from a page.
    let mut admin = it.it.server.connect(ADMIN).await;
    admin
        .execute("set session_replication_role = replica")
        .await
        .unwrap();
    for text in ["\\u200b\\u00ad", "599999993\\u200b", "599999993\\u00a0"] {
        let sql = format!("update customers set country = 'ES', nif = E'{text}'");
        admin
            .execute(sqlx::raw_sql(AssertSqlSafe(sql)))
            .await
            .unwrap();
        let draft = it.it.company.draft(&mut it.it.app).await;
        let result = it.it.try_issue(draft).await;
        assert!(
            matches!(
                result,
                Err(IssueError::Invalid(SaftError::InvalidField(
                    "CustomerTaxID"
                )))
            ),
            "{text}: {result:?}"
        );
    }
    it.run("update customers set name = 'Cliente de Exemplo', nif = '599999993', country = 'PT'")
        .await;
    // Refused before it's signed: without the signing program, the answer is the same.
    let draft = it.it.company.draft(&mut it.it.app).await;
    it.run(&format!(
        "update draft_lines set description = '😀' where draft_id = '{draft}'"
    ))
    .await;
    it.it.signing.kill();
    let result = it.it.try_issue(draft).await;
    assert!(
        matches!(result, Err(IssueError::CannotPrint(_))),
        "{result:?}"
    );
    it.it.signing.restart();
    it.run(&format!(
        "update customers set name = 'Conﬁança, Lda.' where company_id = '{company}'"
    ))
    .await;
    // Copied from another PDF, where two letters are one.
    let mut copied = line;
    copied[0] = "Conﬁguração\tdo servidor – 5 m²";
    let document = it.invoice(&[copied]).await;
    let page = it.print(&document).await;
    assert_has(
        &page,
        &["Configuração do servidor – 5 m²", "Confiança, Lda."],
    );
}

/// The PDF takes its time, and nobody else has to wait for it. If the document is cancelled in the
/// meantime, the original isn't given, and a copy says it too (AT, frequently asked question 2764).
#[tokio::test(flavor = "multi_thread")]
async fn cancelling_does_not_wait_for_the_printer() {
    let mut it = printer().await;
    // It says when it starts, and only ends when it's told to. So the test doesn't depend on how busy the
    // computer is.
    let folder = it.it.server.folder().to_path_buf();
    let [started, go] = ["started", "go"].map(|it| folder.join(it));
    let slow = format!(
        "touch '{}'; while [ ! -e '{}' ]; do sleep 0.05; done; exec '{}'",
        started.display(),
        go.display(),
        folder.join("print").display()
    );
    let slow = script(&it.it, "slow", &slow);
    for was_printed in [false, true] {
        let document = it.it.issue().await;
        if was_printed {
            it.print(&document).await;
        }
        let program = PrintingProgram::new(&slow);
        let printing = it.start(program, &it.it.company.ana, document.id);
        wait_until_it_starts(&started, &printing).await;
        let company = it.it.company.clone();
        let request = CancelRequest {
            original_printed: was_printed,
            original_recovered: was_printed,
            ..company.cancel_request(document.id, "Engano")
        };
        it.it.issuer.cancel(request).await.unwrap();
        assert!(!printing.is_finished());
        File::create(&go).unwrap();
        let printed = printing.await.unwrap().unwrap();
        assert!(!printed.is_original);
        assert_has(
            &text(&printed.pdf),
            &["DOCUMENTO ANULADO", "2.ª via, não é o original"],
        );
        fs::remove_file(&started).unwrap();
        fs::remove_file(&go).unwrap();
    }
}

/// The same that the screens show, line by line.
#[tokio::test]
async fn each_line_has_the_amount_that_the_screens_show() {
    let mut it = printer().await;
    let document = it
        .invoice(&[
            ["Primeira", "3", "0.335", "0", "NOR", "23", "", ""],
            ["Segunda", "2", "19.905", "10", "RED", "6", "", ""],
        ])
        .await;
    let page = it.print(&document).await;
    let shown = document.line_amounts();
    let shown: Vec<_> = shown.iter().map(|it| it.net.as_deref().unwrap()).collect();
    assert_eq!(shown, ["1.01", "35.83"]);
    assert_has(&page, &["0,335 € 23% 1,01 €", "19,905 € 10% 6% 35,83 €"]);
}

/// Nobody can take it back, so nothing about one line can keep it without a PDF.
#[tokio::test]
async fn a_document_prints_even_if_the_vat_of_a_line_alone_has_too_many_digits() {
    let mut it = printer().await;
    let price = |digits: &'static str| ["Metade", "1", digits, "0", "NOR", "23", "", ""];
    let lines = [
        "0.555555555555555555555555556",
        "0.444444444444444444444444444",
    ];
    let document = it.invoice(&lines.map(price)).await;
    let page = it.print(&document).await;
    assert_has(&page, &["23% 0,56 €", "23% 0,44 €", "Total sem IVA 1,00 €"]);
}

/// Whoever adds up what the page shows can be a cent away from the totals, and the page says why.
#[tokio::test]
async fn a_page_says_that_its_totals_come_from_exact_amounts() {
    let mut it = printer().await;
    let exact = "Os totais são calculados com os valores exatos.";
    let line = |price, category, rate, reason| {
        ["Consultoria", "1", price, "0", category, rate, reason, ""]
    };
    for (lines, total, is_said) in [
        // 0.34 and 0.08 are 0.42.
        (vec![line("0.335", "NOR", "23", "")], "0.41", true),
        // The two lines show 0.34 each, and the base is 0.67.
        (vec![line("0.335", "NOR", "23", ""); 2], "0.82", true),
        (vec![line("10", "NOR", "23", "")], "12.30", false),
        (vec![line("0.335", "ISE", "0", "M07"); 2], "0.67", true),
    ] {
        let mut document = it.invoice(&lines).await;
        assert_eq!(document.gross, total);
        let page = it.print(&document).await;
        assert_eq!(page.contains(exact), is_said, "{page}");
        // An older document can have the same amounts. Its page didn't say it, and it can't change.
        document.exact_amounts = None;
        it.it.replace(&mut document).await;
        let page = it.print(&document).await;
        assert!(!page.contains(exact), "{page}");
    }
    // An hour and a half and half an hour, at 33.33: 50.00 and 16.67, with a total of 66.66.
    let hours = |quantity| ["Consultoria", quantity, "33.33", "0", "ISE", "0", "M07", ""];
    let document = it.invoice(&[hours("1.5"), hours("0.5")]).await;
    let page = it.print(&document).await;
    assert_has(&page, &["50,00 €", "16,67 €", "Total 66,66 €", exact]);
}

/// Each rate is rounded by itself, so the lines added all together can be a cent away from the total.
#[tokio::test]
async fn the_amount_carried_over_is_the_same_as_the_total() {
    let mut it = printer().await;
    // 13 lines are 4.485, which show as 4.49. Both rates together are 8.97, and not 8.98.
    let rates = [("NOR", "23"), ("RED", "6")];
    let lines: Vec<_> = (0..26)
        .map(|it| rates[it % 2])
        .map(|(category, rate)| ["Consultoria", "1", "0.345", "0", category, rate, "", ""])
        .collect();
    let document = it.invoice(&lines).await;
    let page = it.print(&document).await;
    // The last page only has the totals.
    let (_, last) = page.rsplit_once("Transportado").unwrap();
    assert!(!last.contains("Consultoria"), "{last}");
    assert_eq!(document.net, "8.97");
    assert_has(last, &["8,97 €", "Total sem IVA 8,97 €"]);
    assert!(!page.contains("8,98"), "{page}");
    // The two rates that show don't add up to it.
    assert_has(last, &["4,49 €"]);
    assert_has(&page, &["Os totais são calculados com os valores exatos."]);
}

/// 2.2.15. A 2.ª via has what the original had. Before the ten decimal places, each rate was rounded by itself, and a
/// note took the cents that the ones before it had rounded away.
#[tokio::test]
async fn an_older_page_keeps_its_cents_and_its_words() {
    let mut it = printer().await;
    // 13 lines at each rate are 3.965 and 4.225, and had 3.97 and 4.23. The total is the same by both rules, or its
    // signature would be another one.
    let rates = [("0.305", "NOR", "23"), ("0.325", "RED", "6")];
    let lines: Vec<_> = (0..26)
        .map(|it| rates[it % 2])
        .map(|(price, category, rate)| ["Consultoria", "1", price, "0", category, rate, "", ""])
        .collect();
    let mut invoice = it.invoice(&lines).await;
    assert_eq!([&*invoice.net, &*invoice.gross], ["8.19", "9.36"]);
    for tax in &mut invoice.taxes {
        let is_first = tax.vat_percent == "23";
        let (base, vat) = if is_first {
            ("3.97", "0.91")
        } else {
            ("4.23", "0.25")
        };
        (tax.base, tax.vat) = (base.into(), vat.into());
    }
    (invoice.net, invoice.vat) = ("8.20".into(), "1.16".into());
    invoice.exact_amounts = None;
    it.it.replace(&mut invoice).await;
    let page = it.print(&invoice).await;
    let (_, last) = page.rsplit_once("Transportado").unwrap();
    assert!(!last.contains("Consultoria"), "{last}");
    // The amount that comes from the page before, and not only the total.
    assert!(last.trim_start().starts_with("8,20 €"), "{last}");
    assert_has(last, &["Total sem IVA 8,20 €"]);
}

#[tokio::test]
async fn an_older_note_says_what_it_settles_as_it_did() {
    let mut it = printer().await;
    let company = it.it.company.clone();
    let invoice = it
        .invoice(&[["Consultoria", "3", "10.01", "0", "NOR", "23", "", ""]])
        .await;
    let series = company.add_series(&mut it.it.app, "NC", "N").await;
    let unit = [(1, "1", "10.01")];
    let note = company
        .note(&mut it.it.app, series, invoice.id, &unit)
        .await;
    let mut note = it.it.try_issue(note).await.unwrap();
    assert_eq!(note.gross, "12.32");
    // Alone, it had 2.30 of VAT, and 12.31 in all.
    (note.net, note.vat) = ("10.01".into(), "2.31".into());
    (note.taxes[0].base, note.taxes[0].vat) = ("10.01".into(), "2.31".into());
    note.exact_amounts = None;
    it.it.replace(&mut note).await;
    let page = it.print(&note).await;
    let words = "Esta nota acerta os cêntimos que as notas anteriores da mesma fatura arredondaram: 0,01 € a mais no \
                 IVA.";
    assert_has(&page, &[words]);
    assert!(!page.contains("somem"), "{page}");
}

/// Someone can write where it is from the folder of the server.
#[tokio::test]
async fn the_program_can_have_a_relative_path() {
    let mut it = printer().await;
    let document = it.it.issue().await;
    let refuses = script(&it.it, "relative", "cat >/dev/null; echo found >&2; exit 1");
    let here = std::env::current_dir().unwrap();
    // Out of this folder and back, which only works from here, and then up to `/` and down to the program.
    let up: PathBuf = here.components().skip(1).map(|_| "..").collect();
    let back = Path::new("..").join(here.file_name().unwrap());
    let relative = back.join(up).join(refuses.strip_prefix("/").unwrap());
    let program = PrintingProgram::new(relative);
    let result = it.it.issuer.print(&program, it.request(document.id)).await;
    assert!(
        matches!(
            &result,
            Err(IssueError::Printing(PrintingError::Refused(why))) if why == "found"
        ),
        "{result:?}"
    );
}

/// The printing program has no business with the passwords of this one.
#[tokio::test]
async fn the_printing_program_sees_no_variables() {
    let mut it = printer().await;
    let document = it.it.issue().await;
    // `cargo test` always sets this one.
    assert!(std::env::var_os("CARGO_MANIFEST_DIR").is_some());
    let nosy = script(
        &it.it,
        "nosy",
        "cat >/dev/null; echo \"[$CARGO_MANIFEST_DIR$HOME]\" >&2; exit 1",
    );
    let nosy = PrintingProgram::new(nosy);
    let result = it.it.issuer.print(&nosy, it.request(document.id)).await;
    assert!(
        matches!(
            &result,
            Err(IssueError::Printing(PrintingError::Refused(why))) if why == "[]"
        ),
        "{result:?}"
    );
}

/// The log grows with each document, and the document is locked in the meantime.
#[tokio::test]
async fn printing_does_not_read_the_whole_log() {
    let mut it = printer().await;
    let document = it.it.issue().await;
    it.print(&document).await;
    // The one that isn't there yet is the one that takes the longest to look for.
    let new = it.it.issue().await;
    let receipt = it.receive(&[(&document, "10.00")], |_| ()).await;
    let mut admin = it.it.server.connect(common::ADMIN).await;
    let log = "insert into audit_log (company_id, action, details)
        select company_id, action || of,
            details || jsonb_build_object('document_id', lpad(to_hex(n), 32, '0'))
        from (select * from audit_log where action = 'printed the original') as one,
            generate_series(1, 5000) n, (values (''), (' receipt')) as each(of)";
    assert_eq!(it.it.company.run(&mut admin, log).await.unwrap(), 10_000);
    admin.execute("vacuum analyze").await.unwrap();
    admin.execute(common::TELL_WHAT_IT_READ).await.unwrap();
    let pool = it.it.server.pool_of(common::APP, 1).await;
    let before = it.it.rows_read_by(&pool).await;
    let keys = Keys::from([(1, it.it.signing.key())]);
    let signer = it.it.signing.program();
    let issuer = Issuer::new(pool.clone(), keys, signer, common::producer());
    let issuer = issuer.await.unwrap();
    let request = it.request(new.id);
    let printed = issuer.print(&it.program, request).await.unwrap();
    assert!(printed.is_original);
    for is_original in [true, false] {
        let printed = issuer.print_receipt(&it.program, it.request(receipt.id));
        assert_eq!(printed.await.unwrap().is_original, is_original);
    }
    let rows = it.it.rows_read_by(&pool).await - before;
    assert!((1..1000).contains(&rows), "{rows} rows");
    // The database keeps it too, whoever asks.
    let again = format!(
        "insert into audit_log (company_id, user_code, action, details)
             values ('{}', 'ana', 'printed the original', jsonb_build_object('document_id', '{}'))",
        it.it.company.id, document.id
    );
    let result = it.it.company.run(&mut it.it.app, &again).await;
    assert!(common::message(result.unwrap_err()).contains("audit_log_originals"));
}

/// Whoever waits to print holds nothing that others need.
#[tokio::test(flavor = "multi_thread")]
async fn a_stuck_printer_does_not_stop_the_invoices() {
    let mut it = printer().await;
    let stuck = script(&it.it, "stuck", "exec sleep 60");
    let stuck = PrintingProgram::new(stuck).with_patience(Duration::from_secs(4));
    let stuck = Arc::new(stuck);
    let company = it.it.company.clone();
    let mut documents = Vec::new();
    // More than all the connections.
    for _ in 0..12 {
        documents.push(it.it.issue().await.id);
    }
    let draft = it.it.company.draft(&mut it.it.app).await;
    let mut printing = JoinSet::new();
    for document in documents {
        let (issuer, stuck) = (Arc::clone(&it.it.issuer), Arc::clone(&stuck));
        let (company, session) = (company.id, company.ana.clone());
        printing.spawn(async move {
            let request = PrintRequest {
                company,
                session: &session,
                document,
            };
            issuer.print(&stuck, request).await
        });
    }
    tokio::time::sleep(Duration::from_millis(300)).await;
    let start = Instant::now();
    it.it.try_issue(draft).await.unwrap();
    assert!(start.elapsed() < Duration::from_secs(2), "{start:?}");
    for result in printing.join_all().await {
        assert!(matches!(
            result,
            Err(IssueError::Printing(PrintingError::TimedOut))
        ));
    }
}

/// Despacho n.º 8632/2014, 1.2, 1.5, 2.2.2, 2.2.4 and 2.2.7, and Portaria n.º 195/2020, article 4.
#[tokio::test]
async fn a_receipt_has_all_that_the_law_asks() {
    let mut it = printer().await;
    let first = it.it.issue().await;
    let second = it.it.issue().await;
    let lines = [(&first, "100.00"), (&second, "25.50")];
    let receipt = it
        .receive(&lines, |it| {
            it.payments[0].amount = Some("50.00".into());
            it.payments.push(ReceiptContentPayment {
                mechanism: "NU".into(),
                amount: Some("50.50".into()),
                ..it.payments[0].clone()
            });
            withhold(it, 0, "IRS", "Artigo 101.º do CIRS", "25.00");
        })
        .await;
    let (page, is_original) = it.try_print_receipt(receipt.id).await.unwrap();
    assert!(is_original);
    let signature: Vec<_> = receipt.signature.chars().collect();
    let printed: String = [0, 10, 20, 30].map(|it| signature[it]).iter().collect();
    let date = &receipt.date;
    assert_has(
        &page,
        &[
            "Recibo RG R/1",
            &format!("Data {date}"),
            // What it is, and who makes the program in the place of the company.
            "Este documento não serve de fatura",
            "Documento emitido para fins de Formação",
            "FORMAÇÃO",
            "Produtor de Exemplo",
            "NIF 599999993",
            "Cliente de Exemplo",
            // The invoice is of more than that, and not all of it was paid.
            "Documento Data Liquidado neste recibo",
            &format!("Fatura FT A/1 {date} 100,00 €"),
            &format!("Fatura FT A/2 {date} 25,50 €"),
            "Retenção na fonte de IRS: Artigo 101.º do CIRS",
            &printed,
            &format!("ATCUD:{}", receipt.atcud),
            "Página 1 de 1",
        ],
    );
    // The total doesn't change with the tax, which comes after it, and then how much came in.
    let (_, after) = page.split_once("Total 125,50 €").unwrap();
    assert_has(
        after,
        &[
            "Retenção na fonte de IRS 25,00 € FT A/1",
            "Recebido 100,50 €",
        ],
    );
    // How it came in goes where it fits.
    assert_has(
        &page,
        &[
            &format!("Recebido por transferência bancária ou débito direto, {date} 50,00 €"),
            &format!("Recebido em numerário, {date} 50,50 €"),
        ],
    );
    // The QR code has the total without the VAT apart, what was withheld and the signature.
    let printed = format!("*Q:{printed}*");
    assert_qr_has(
        &page,
        &["*D:RG*", "*L:125.50*", "*O:125.50*", "*P:25.00*", &printed],
    );
    let lower = page.to_lowercase();
    assert!(!lower.contains("certificad"), "{page}");
    assert!(!page.contains("Sem retenção"), "{page}");
    assert!(!page.contains("Empresa de Exemplo"), "{page}");
}

/// A quarter was withheld, and the words of the law are for what is left.
fn waive_the_rest(it: &mut ReceiptContent, kind: &str, law: &str) {
    it.waives_withholding = true;
    it.payments[0].amount = Some("75.00".into());
    withhold(it, 0, kind, law, "25.00");
}

/// Some tax was withheld, and the law fixes the words that say that it wasn't. A receipt whose original can already be out
/// goes on without what is new before them (Despacho n.º 8632/2014, 2.2.15).
#[tokio::test]
async fn a_receipt_says_what_the_waiver_is_for() {
    let mut it = printer().await;
    let mut admin = it.it.server.connect(ADMIN).await;
    let without_rules = "set session_replication_role = replica";
    admin.execute(without_rules).await.unwrap();
    let words = "Sem retenção, nos termos do n.º 1 do artigo 101.º-B do Código do IRS.";
    let rest = format!("Na parte restante: {words}");
    for (number, kind, has_rest) in [
        (1, None, false),
        (2, Some("IRS"), true),
        // The words are about income, and not about stamp duty.
        (3, Some("IS"), false),
    ] {
        let invoice = it.it.issue().await;
        let waive: fn(&mut ReceiptContent) = match kind {
            None => |it| it.waives_withholding = true,
            Some("IRS") => |it| waive_the_rest(it, "IRS", "Lei"),
            Some(_) => |it| waive_the_rest(it, "IS", "22.2"),
        };
        let receipt = it.receive(&[(&invoice, "100.00")], waive).await;
        let (page, _) = it.try_print_receipt(receipt.id).await.unwrap();
        assert!(page.contains(words), "{kind:?}: {page}");
        assert_eq!(page.contains(&rest), has_rest, "{kind:?}: {page}");
        let name = format!("RG R/{number}");
        it.it
            .is_from_before_sheets(&mut admin, "receipt", &name)
            .await;
        let (page, _) = it.try_print_receipt(receipt.id).await.unwrap();
        assert!(page.contains(words), "{kind:?}: {page}");
        assert!(!page.contains("Na parte restante"), "{kind:?}: {page}");
    }
}

/// The total alone would look like what came in.
#[tokio::test]
async fn a_receipt_of_only_the_tax_says_that_nothing_came_in() {
    let mut it = printer().await;
    let invoice = it.it.issue().await;
    let lines = [(&invoice, "25.00")];
    let receipt = it
        .receive(&lines, |it| {
            it.payments.clear();
            withhold(it, 0, "IRC", "Artigo 94.º do CIRC", "25.00");
        })
        .await;
    let (page, _) = it.try_print_receipt(receipt.id).await.unwrap();
    let (_, after) = page.split_once("Total 25,00 €").unwrap();
    assert_has(
        after,
        &["Retenção na fonte de IRC 25,00 €", "Recebido 0,00 €"],
    );
}

/// One field for each tax, with what is of each invoice, and nothing before the total (Despacho n.º 8632/2014, 2.2.7).
#[tokio::test]
async fn a_receipt_adds_up_what_each_tax_withheld() {
    let mut it = printer().await;
    let (first, second) = (it.it.issue().await, it.it.issue().await);
    let lines = [(&first, "60.00"), (&second, "40.00")];
    let receipt = it
        .receive(&lines, |it| {
            it.payments[0].amount = Some("69.50".into());
            withhold(it, 0, "IRS", "Primeira", "13.00");
            withhold(it, 1, "IRS", "Primeira", "7.00");
            withhold(it, 1, "IRS", "Terceira", "10.50");
        })
        .await;
    let (page, _) = it.try_print_receipt(receipt.id).await.unwrap();
    let (_, after) = page.split_once("Total 100,00 €").unwrap();
    let sums = [
        "Retenção na fonte de IRS 30,50 € Lei 1: 20,00 € (FT A/1: 13,00 €; FT A/2: 7,00 €) Lei 2: 10,50 € (FT A/2)",
        "Recebido 69,50 €",
    ];
    assert_has(after, &sums);
    assert_has(&page, &["IRS, lei 1: Primeira", "IRS, lei 2: Terceira"]);
    // Only after the total, and not next to the laws, which can be before it.
    for amount in ["30,50 €", "20,00 €", "13,00 €", " 7,00 €", "10,50 €"] {
        assert_eq!(page.matches(amount).count(), 1, "{amount}: {page}");
        assert!(after.contains(amount), "{amount}: {page}");
    }
}

/// Despacho n.º 8632/2014, 2.2.15. With more than three, the paper says whom to ask, and it says so for good: also in a
/// copy of the database that never heard of the original, and with a program that would have room for all of it.
#[tokio::test]
async fn a_receipt_with_many_withholdings_always_says_the_same() {
    let mut it = printer().await;
    let (first, second) = (it.it.issue().await, it.it.issue().await);
    let lines = [(&first, "61.00"), (&second, "39.00")];
    let receipt = it
        .receive(&lines, |it| {
            it.payments[0].amount = Some("64.50".into());
            withhold(it, 0, "IRS", "Primeira", "13.00");
            withhold(it, 0, "IS", "22.2", "5.00");
            withhold(it, 1, "IRS", "Primeira", "7.00");
            withhold(it, 1, "IRS", "Terceira", "10.50");
        })
        .await;
    let copy_of_the_database = dump(&it.it, "copy");

    // No program is ever asked for more than what comes out.
    let folder = it.it.server.folder();
    let asked = folder.join("asked");
    let real = folder.join("print");
    let keep = format!("tee -a '{}' | '{}'", asked.display(), real.display());
    it.program = PrintingProgram::new(script(
        &it.it,
        "keep",
        &format!("PATH=/usr/bin:/bin\n{keep}"),
    ));
    let (original, is_original) = it.try_print_receipt(receipt.id).await.unwrap();
    assert!(is_original);
    let asked = fs::read_to_string(asked).unwrap();
    assert_eq!(asked.matches("\"title\"").count(), 1, "{asked}");
    let (_, after) = original.split_once("Total 100,00 €").unwrap();
    let ask = "A retenção de cada fatura pode ser pedida a quem emitiu este recibo.";
    let sums = [
        "Retenção na fonte de IRS 30,50 €",
        &format!("Retenção na fonte de Imposto do Selo 5,00 € {ask}"),
        "Recebido 64,50 €",
    ];
    assert_has(after, &sums);
    let laws = [
        "IRS: Primeira",
        "IRS: Terceira",
        "Imposto do Selo: verba 22.2",
    ];
    assert_has(&original, &laws);
    for amount in ["20,00 €", "13,00 €", " 7,00 €", "10,50 €"] {
        assert!(!original.contains(amount), "{amount}: {original}");
    }

    let says_the_same = |(copy, is_original): (String, bool)| {
        assert!(!is_original);
        let notice = "2.ª via, não é o original";
        assert_has(&copy, &[notice]);
        let squeeze = |it: &str| it.replace(char::is_whitespace, "");
        let without = squeeze(&copy).replace(&squeeze(notice), "");
        assert_eq!(without, squeeze(&original));
    };
    says_the_same(it.try_print_receipt(receipt.id).await.unwrap());

    // What the log said of the original is gone.
    put_back(
        &it.it,
        &copy_of_the_database,
        &["--clean", "--dbname", "open_fatura"],
    );
    let chefe = format!("chefe-{}", it.it.company.id);
    let restored = RestoredCopy {
        company: it.it.company.id,
        done_by: "Quem gere",
        administrator: &chefe,
        before: 0,
        looks_original: false,
    };
    let mut owner = it.it.server.connect(common::OWNER).await;
    let restored = use_restored_copy(&mut owner, restored).await.unwrap();
    let access = Access::new(it.it.server.pool(APP).await, SessionLimits::default());
    let access = access.await.unwrap();
    let code = restored.unwrap().code;
    access.recover(&code, made_up("other")).await.unwrap();
    it.it.company.ana = access.sign_in(&chefe, made_up("other")).await.unwrap();
    says_the_same(it.try_print_receipt(receipt.id).await.unwrap());
}

/// Código do IRS, article 101-B(2). It has to be these words, in the receipt.
#[tokio::test]
async fn a_receipt_says_that_the_tax_is_not_withheld() {
    let mut it = printer().await;
    let invoice = it.it.issue().await;
    let lines = [(&invoice, "10.00")];
    let receipt = it.receive(&lines, |it| it.waives_withholding = true).await;
    let (page, _) = it.try_print_receipt(receipt.id).await.unwrap();
    let words = "Sem retenção, nos termos do n.º 1 do artigo 101.º-B do Código do IRS.";
    assert_has(&page, &[words]);
}

/// AT, frequently asked question 2764, and Despacho n.º 8632/2014, 2.2.15.
#[tokio::test]
async fn only_the_first_receipt_is_the_original() {
    let mut it = printer().await;
    let invoice = it.it.issue().await;
    let lines = [(&invoice, "10.00")];
    let receipt = it.receive(&lines, |_| ()).await;
    // Not even if two people ask at once.
    let (one, two) = tokio::join!(
        it.try_print_receipt(receipt.id),
        it.try_print_receipt(receipt.id)
    );
    let (one, two) = (one.unwrap(), two.unwrap());
    assert_ne!(one.1, two.1);
    let copy = if one.1 { two.0 } else { one.0 };
    assert_has(&copy, &["2.ª via, não é o original"]);
    // Nor if someone else is about to get it. Whoever comes next waits, and gets a copy.
    let receipt = it.receive(&lines, |_| ()).await;
    let mut first = it.it.server.connect(APP).await;
    let gets_it = format!(
        "{}; select from lock_receipt('{1}');
         insert into audit_log (company_id, user_code, action, details)
         values ('{2}', 'ana', 'printed the original receipt', jsonb_build_object('document_id', '{1}'))",
        it.it.company.begin(),
        receipt.id,
        it.it.company.id
    );
    let gets_it = first.execute(sqlx::raw_sql(AssertSqlSafe(gets_it)));
    gets_it.await.unwrap();
    let ends = async {
        it.someone_waits().await;
        first.execute("commit").await.unwrap();
    };
    let (printed, ()) = tokio::join!(it.try_print_receipt(receipt.id), ends);
    assert!(!printed.unwrap().1);

    let other = it.receive(&lines, |_| ()).await;
    let company = it.it.company.clone();
    let request = CancelReceiptRequest {
        company: company.id,
        session: &company.chefe,
        receipt: other.id,
        reason: "Engano",
        original_printed: false,
        original_recovered: false,
        confirmed: &[],
    };
    it.it.issuer.cancel_receipt(request).await.unwrap();
    let (page, is_original) = it.try_print_receipt(other.id).await.unwrap();
    assert!(!is_original);
    assert_has(&page, &["DOCUMENTO ANULADO", "2.ª via, não é o original"]);
    // Neither one is the other.
    for result in [
        it.try_print_receipt(invoice.id).await,
        it.try_print(receipt.id).await,
    ] {
        assert!(matches!(result, Err(IssueError::NotFound)), "{result:?}");
    }
}

/// AT, frequently asked question 2764. The receipt has the identifier of its invoice, and each original is apart.
#[tokio::test]
async fn whoever_cancels_a_receipt_hears_about_its_original() {
    let mut it = printer().await;
    let company = it.it.company.clone();
    let log = "select coalesce(details ->> 'confirmed', '') || '/' || coalesce(details ->> 'original', '')
        from audit_log where action = 'cancelled a receipt'
        order by at desc limit 1";
    for (prints_receipt, expected) in [
        (true, "the customer doesn't have the original/"),
        (false, "/nobody took it"),
    ] {
        let invoice = it.it.issue().await;
        let lines = [(&invoice, "10.00")];
        let receipt = it.receive_as(invoice.id, &lines, |_| ()).await;
        let unseen = CancelReceiptRequest {
            company: company.id,
            session: &company.chefe,
            receipt: receipt.id,
            reason: "Engano",
            original_printed: false,
            original_recovered: false,
            confirmed: &[],
        };
        let mut request = unseen;
        if prints_receipt {
            assert!(it.try_print_receipt(receipt.id).await.unwrap().1);
            let result = it.it.issuer.cancel_receipt(unseen).await;
            assert!(
                matches!(result, Err(IssueError::OriginalWasPrinted)),
                "{result:?}"
            );
            request.original_printed = true;
            let result = it.it.issuer.cancel_receipt(request).await;
            assert!(
                matches!(result, Err(IssueError::OriginalNotRecovered)),
                "{result:?}"
            );
            request.original_recovered = true;
        } else {
            assert!(it.try_print(invoice.id).await.unwrap().1);
        }
        it.it.issuer.cancel_receipt(request).await.unwrap();
        let logged: String = company.get(&mut it.it.app, log).await;
        assert_eq!(logged, expected);
    }
}

/// Whoever asks for a receipt chooses its identifier. Each one still has its own original (2.2.15).
#[tokio::test]
async fn a_receipt_with_the_identifier_of_an_invoice_has_its_own_original() {
    let mut it = printer().await;
    let invoice = it.it.issue().await;
    let receipt = it
        .receive_as(invoice.id, &[(&invoice, "10.00")], |_| ())
        .await;
    assert_eq!(receipt.id, invoice.id);
    let company = it.it.company.clone();
    for is_original in [true, false] {
        let shown = it.it.issuer.receipt(company.id, &company.ana, receipt.id);
        assert_eq!(shown.await.unwrap().original_printed, !is_original);
        assert_eq!(it.try_print(invoice.id).await.unwrap().1, is_original);
        assert_eq!(
            it.try_print_receipt(receipt.id).await.unwrap().1,
            is_original
        );
    }
    // Also when the receipt comes out first. Nobody has the invoice yet, so whoever cancels it isn't asked for it.
    let invoice = it.it.issue().await;
    let receipt = it
        .receive_as(invoice.id, &[(&invoice, "10.00")], |_| ())
        .await;
    assert!(it.try_print_receipt(receipt.id).await.unwrap().1);
    let shown = it.it.issuer.document(company.id, &company.ana, invoice.id);
    assert!(!shown.await.unwrap().original_printed);
    let cancel = CancelReceiptRequest {
        company: company.id,
        session: &company.chefe,
        receipt: receipt.id,
        reason: "Engano",
        original_printed: true,
        original_recovered: true,
        confirmed: &[],
    };
    it.it.issuer.cancel_receipt(cancel).await.unwrap();
    company
        .cancel(&it.it.issuer, invoice.id, "Engano")
        .await
        .unwrap();
    let log = format!(
        "audit_log where action = 'cancelled a document' and document_id = '{}'
             and details ->> 'original' = 'nobody took it'",
        invoice.id
    );
    assert_eq!(it.count(&log).await, 1);
    let invoice = it.it.issue().await;
    let receipt = it
        .receive_as(invoice.id, &[(&invoice, "10.00")], |_| ())
        .await;
    assert!(it.try_print_receipt(receipt.id).await.unwrap().1);
    assert!(it.try_print(invoice.id).await.unwrap().1);
    // The database keeps it too, whoever asks.
    let again = format!(
        "insert into audit_log (company_id, user_code, action, details)
             values ('{}', 'ana', 'printed the original receipt',
                 jsonb_build_object('document_id', '{}'))",
        company.id, receipt.id
    );
    let error = company.run(&mut it.it.app, &again).await.unwrap_err();
    assert!(common::message(error).contains("audit_log_receipt_originals"));
}

/// Despacho n.º 8632/2014, 2.2.11.
#[tokio::test]
async fn a_long_receipt_carries_the_amounts_over() {
    let mut it = printer().await;
    let mut invoices = Vec::new();
    for _ in 0..60 {
        invoices.push(it.it.issue().await);
    }
    let lines: Vec<_> = invoices.iter().map(|it| (it, "1.00")).collect();
    let receipt = it.receive(&lines, |_| ()).await;
    let (page, _) = it.try_print_receipt(receipt.id).await.unwrap();
    let (_, sent) = page.split_once("A transportar ").unwrap();
    let sent = sent.split(" €").next().unwrap();
    let before = page.split("A transportar").next().unwrap();
    let on_the_first = before.matches("Fatura FT A/").count();
    assert!(on_the_first > 1 && on_the_first < 60, "{on_the_first}");
    assert_eq!(sent, format!("{on_the_first},00"));
    assert_has(&page, &[&format!("Transportado {sent} €"), "Total 60,00 €"]);
}

/// What was changed isn't printed, and stops the company.
#[tokio::test]
async fn a_changed_receipt_is_not_printed() {
    let mut it = printer().await;
    let invoice = it.it.issue().await;
    let receipt = it.receive(&[(&invoice, "10.00")], |_| ()).await;
    it.it
        .tamper("update receipts set customer_name = 'Outro'")
        .await;
    let result = it.try_print_receipt(receipt.id).await;
    assert!(matches!(result, Err(IssueError::Stopped)), "{result:?}");
    assert!(it.it.is_stopped().await);
}

fn why<T, E: std::fmt::Debug>(result: Result<T, E>) -> String {
    result.map_or_else(
        |error| format!("{error:?}"),
        |_| "nothing refused it".into(),
    )
}

/// Despacho n.º 8632/2014, 1.5 and 2.2.3. Someone who changes the database alone doesn't make the program look like a
/// certified one. The numbers are only examples.
#[tokio::test]
async fn nothing_comes_out_of_a_series_that_is_not_for_training() {
    let mut it = printer().await;
    let invoice = it.it.issue().await;
    let receipt = it.receive(&[(&invoice, "10.00")], |_| ()).await;
    let mut admin = it.it.server.connect(ADMIN).await;
    let without_rules = "set session_replication_role = replica;
        alter table series drop constraint series_only_for_training, drop constraint series_without_certificate,
            drop constraint series_real_with_certificate";
    admin.execute(sqlx::raw_sql(without_rules)).await.unwrap();
    // Without a sheet to compare, so that only this refuses them.
    for (one, name) in [("document", "FT A/1"), ("receipt", "RG R/1")] {
        it.it.is_from_before_sheets(&mut admin, one, name).await;
    }
    let company = it.it.company.clone();
    let path = it.it.server.folder().join("saft.xml");
    let year = invoice.date[..4].parse().unwrap();
    let export = || ExportRequest {
        company: company.id,
        session: &company.chefe,
        period: Period::Year(year),
        path: &path,
    };
    let content = ReceiptContent {
        series_id: receipt.series_id,
        date: Some(invoice.date.clone()),
        lines: vec![ReceiptContentLine {
            document_id: invoice.id,
            received: "5.00".into(),
        }],
        payments: vec![ReceiptContentPayment {
            mechanism: "TB".into(),
            amount: Some("5.00".into()),
            date: invoice.date.clone(),
        }],
        withholdings: Vec::new(),
        waives_withholding: false,
    };
    let (issuer, id) = (Arc::clone(&it.it.issuer), company.id);
    let new = Uuid::now_v7();
    let receive = || ReceiptRequest {
        company: company.id,
        session: &company.ana,
        receipt: new,
        content: &content,
        seen: None,
        confirmed: &[],
    };
    let draft = company.draft(&mut it.it.app).await;
    let saved = "(select id from documents union all select id from receipts union all select id from audit_log) all_of_it";
    let before = it.count(saved).await;
    for change in [
        "update series set training = false",
        "update series set training = true, certificate = 1",
        "update series set training = false, certificate = 9999",
    ] {
        admin.execute(change).await.unwrap();
        let refused = [
            why(it.it.try_issue(draft).await),
            why(it.try_print(invoice.id).await),
            why(it.try_print_receipt(receipt.id).await),
            why(it.it.issuer.export_saft(export()).await),
            why(it.it.issuer.issue_as_seen(receive()).await),
            why(issuer.check_receipt(id, &company.ana, new, &content).await),
            why(issuer.check_draft(id, &company.ana, draft).await),
        ];
        for (place, why) in refused.iter().enumerate() {
            let is_it = why.contains("OnlyTraining");
            assert!(is_it, "{place} after {change}: {why}");
        }
        assert!(!path.exists());
    }
    assert_eq!(it.count(saved).await, before);
    // The other way around, everything is as it was.
    let change = "update series set training = true, certificate = 0";
    admin.execute(change).await.unwrap();
    for (page, is_original) in [
        it.try_print(invoice.id).await.unwrap(),
        it.try_print_receipt(receipt.id).await.unwrap(),
    ] {
        assert!(is_original);
        assert_has(&page, &["Documento emitido para fins de Formação"]);
        assert!(!page.to_lowercase().contains("certificad"), "{page}");
    }
    it.it.try_issue(draft).await.unwrap();
    it.it.issuer.export_saft(export()).await.unwrap();
}

/// The paper says that it's for training, and so does its code. Here nothing asks the series before looking at them.
#[tokio::test]
async fn a_paper_for_training_is_not_of_another_series() {
    let mut it = printer().await;
    let invoice = it.it.issue().await;
    it.receive(&[(&invoice, "10.00")], |_| ()).await;
    let company = it.it.company.id;
    let mut admin = it.it.server.connect(ADMIN).await;
    let without_rules = "set session_replication_role = replica;
        alter table series drop constraint series_only_for_training, drop constraint series_without_certificate,
            drop constraint series_real_with_certificate";
    admin.execute(sqlx::raw_sql(without_rules)).await.unwrap();
    for change in ["training = false", "certificate = 1"] {
        let change = format!("update series set {change}");
        admin.execute(AssertSqlSafe(change.clone())).await.unwrap();
        let found = it.it.checker.verify(company).await.unwrap();
        for name in ["FT A/1", "RG R/1"] {
            let expected = format!("{name}: its sheet isn't the one that was issued");
            assert!(found.contains(&expected), "{change}: {found:?}");
        }
        let undo =
            "update series set training = true, certificate = 0; delete from integrity_failures";
        admin.execute(sqlx::raw_sql(undo)).await.unwrap();
        assert!(it.it.checker.verify(company).await.unwrap().is_empty());
    }
}

/// Whatever is about a document is in a series like its own. The numbers are only examples.
#[tokio::test]
async fn nothing_new_is_about_a_document_of_another_certificate() {
    let mut it = printer().await;
    let real = it.it.issue_in(1).await;
    let same = it.it.issue().await;
    let company = it.it.company.clone();
    let credit = company.add_series(&mut it.it.app, "NC", "N").await;
    let settled = it.receive(&[(&same, "1.00")], |_| ()).await;
    let note = |invoice: Uuid| (invoice, [(1, "0.5", "10.01")]);
    let mut drafts = Vec::new();
    for (invoice, lines) in [note(real.id), note(same.id)] {
        let draft = company.note(&mut it.it.app, credit, invoice, &lines);
        drafts.push(draft.await);
    }
    let mut admin = it.it.server.connect(ADMIN).await;
    let change = format!(
        "set session_replication_role = replica;
         alter table series drop constraint series_only_for_training, drop constraint series_without_certificate,
            drop constraint series_real_with_certificate;
         update series set certificate = 1 where id = '{}'",
        company.series[1]
    );
    admin
        .execute(sqlx::raw_sql(AssertSqlSafe(change)))
        .await
        .unwrap();
    let content = |invoices: &[Uuid]| ReceiptContent {
        series_id: settled.series_id,
        date: Some(same.date.clone()),
        lines: invoices
            .iter()
            .map(|id| ReceiptContentLine {
                document_id: *id,
                received: "5.00".into(),
            })
            .collect(),
        payments: vec![ReceiptContentPayment {
            mechanism: "TB".into(),
            amount: Some(format!("{}.00", invoices.len() * 5)),
            date: same.date.clone(),
        }],
        withholdings: Vec::new(),
        waives_withholding: false,
    };
    let (issuer, id) = (Arc::clone(&it.it.issuer), company.id);
    let mixed = content(&[same.id, real.id]);
    let new = Uuid::now_v7();
    let receive = |content| ReceiptRequest {
        company: id,
        session: &company.ana,
        receipt: new,
        content,
        seen: None,
        confirmed: &[],
    };
    let saved = "(select id from documents union all select id from receipts) all_of_it";
    let before = it.count(saved).await;
    for refused in [
        why(it.it.try_issue(drafts[0]).await),
        why(issuer.check_draft(id, &company.ana, drafts[0]).await),
        why(issuer.issue_as_seen(receive(&mixed)).await),
        why(issuer.check_receipt(id, &company.ana, new, &mixed).await),
    ] {
        assert!(refused.contains("OnlyTraining"), "{refused}");
    }
    assert_eq!(it.count(saved).await, before);
    // About one like it, nothing changes.
    it.it.try_issue(drafts[1]).await.unwrap();
    let alone = content(&[same.id]);
    let request = ReceiptRequest {
        confirmed: &[ReceiptWarning::RepeatedReceipt],
        ..receive(&alone)
    };
    issuer.issue_as_seen(request).await.unwrap();
}

/// It's an invoice, so it can't have the words that only a receipt has (Despacho n.º 8632/2014, 1.2).
#[tokio::test]
async fn an_invoice_receipt_says_that_it_was_paid() {
    let mut it = printer().await;
    let series = it.it.company.add_series(&mut it.it.app, "FR", "R").await;
    let day = "2026-12-01";
    let mut pages = Vec::new();
    for (cash, withheld) in [
        ("129.17", ""),
        (
            "100",
            "insert into draft_withholdings
        select company_id, id, 1, 'IRS', 'Artigo 101.º do CIRS', 29.17 from drafts;
        update drafts set waives_withholding = true",
        ),
    ] {
        let draft = it.it.company.draft(&mut it.it.app).await;
        let change = format!(
            "update drafts set series_id = '{series}', date = '{day}';
             update draft_lines set tax_point_date = null;
             insert into draft_payments select company_id, id, 1, 'NU', 20 from drafts;
             insert into draft_payments select company_id, id, 2, 'MB', {cash} - 20 from drafts;
             {withheld}"
        );
        it.it.company.run(&mut it.it.app, &change).await.unwrap();
        let document = it.it.try_issue(draft).await.unwrap();
        pages.push(it.try_print(document.id).await.unwrap().0);
    }
    for page in &pages {
        assert_has(page, &["Fatura-recibo FR R/", "Total 129,17 €", "20,00 €"]);
        for only_in_receipts in ["não serve de fatura", "neste recibo", "certificad"] {
            assert!(
                !page.contains(only_in_receipts),
                "{only_in_receipts}: {page}"
            );
        }
    }
    let [paid, kept] = &pages[..] else { panic!() };
    assert_has(
        paid,
        &[
            "Pago 1 de dezembro de 2026. Nada a pagar.",
            "Recebido 129,17 €",
            "Recebido em numerário, 2026-12-01 20,00 €",
            "109,17 €",
        ],
    );
    assert!(!paid.contains("Retenção"), "{paid}");
    // It's in the QR code too, and not in its total.
    if std::env::var_os("OPEN_FATURA_TEST_PRINTING").is_none() {
        let qr = |page: &str| page.split_once("QR:").unwrap().1.replace(' ', "");
        assert!(!qr(paid).contains("*P:"), "{paid}");
        for field in ["*D:FR*", "*O:129.17*", "*P:29.17*"] {
            assert!(qr(kept).contains(field), "{field}: {kept}");
        }
    }
    // The customer still has to hand over what they kept.
    assert_has(
        kept,
        &[
            "Pago 1 de dezembro de 2026",
            "Retenção na fonte de IRS 29,17 €",
            "Recebido 100,00 €",
            "Artigo 101.º do CIRS",
            // Or the page would say one thing and the opposite. The rest is what the law writes.
            "Na parte restante: Sem retenção, nos termos do n.º 1 do artigo 101.º-B do Código do IRS.",
        ],
    );
    assert!(!kept.contains("Nada a pagar"), "{kept}");
}

/// The total is on the last page (Despacho n.º 8632/2014, 2.2.11), also with the longest amounts and all that can go
/// around it. To know if it fits, it has to be the program that draws the pages (`OPEN_FATURA_TEST_PRINTING`).
#[tokio::test]
async fn the_total_of_an_invoice_receipt_is_on_its_last_page() {
    let mut it = printer().await;
    // What is under the sum had this number once, and then the total didn't fit.
    let (company, series) = (it.it.company.id, Uuid::now_v7());
    let long = format!(
        "insert into series (company_id, id, kind, code, validation_code)
             values ('{company}', '{series}', 'FR', '{}', 'FRLONGA00')",
        "W".repeat(35),
    );
    it.it.company.by_owner(&long).await.unwrap();
    let long = format!(
        "update customers set name = '{}', address = '{}', city = '{}'",
        "W".repeat(100),
        "W".repeat(210),
        "W".repeat(50)
    );
    it.it.company.run(&mut it.it.app, &long).await.unwrap();
    let rates = [
        ("PT", "NOR", 23),
        ("PT", "INT", 13),
        ("PT", "RED", 6),
        ("PT-AC", "NOR", 16),
        ("PT-MA", "NOR", 22),
        ("PT-MA", "INT", 12),
    ];
    for count in [6, 20] {
        let draft = it.it.company.draft(&mut it.it.app).await;
        let mut change = format!(
            "update drafts set series_id = '{series}', date = '2026-12-01', waives_withholding = true
                 where id = '{draft}';
             delete from draft_lines where draft_id = '{draft}';"
        );
        for number in 1..=count {
            let (region, category, rate) = rates[(number - 1) % rates.len()];
            change += &format!(
                "insert into draft_lines (company_id, draft_id, line_number, product_id, quantity, unit_price,
                         tax_region, vat_category, vat_percent)
                     values ('{}', '{draft}', {number}, '{}', 1, 100000000000, '{region}', '{category}', {rate});",
                it.it.company.id, it.it.company.product
            );
        }
        let law = |last: &str| format!("{}{last}", "W".repeat(59));
        let withheld = [
            ("IRS", law("1")),
            ("IRS", law("2")),
            ("IRS", law("3")),
            ("IRC", law("4")),
            ("IS", "17.3.4".into()),
        ];
        for (number, (kind, law)) in (1..).zip(withheld) {
            change += &format!(
                "insert into draft_withholdings (company_id, draft_id, line_number, kind, description, amount)
                     values ('{}', '{draft}', {number}, '{kind}', '{law}', 99999999999.99);",
                it.it.company.id
            );
        }
        change += &format!(
            "insert into draft_payments (company_id, draft_id, line_number, mechanism)
                 values ('{}', '{draft}', 1, 'TB')",
            it.it.company.id
        );
        it.it.company.run(&mut it.it.app, &change).await.unwrap();
        let confirmed = [open_fatura_servidor::DocumentWarning::RepeatedPayment];
        let document = it.it.try_issue_confirming(draft, &confirmed).await.unwrap();
        let (page, _) = it.try_print(document.id).await.unwrap();
        // Each page ends with its number.
        let pages: Vec<_> = page.split("Página ").collect();
        let last = pages[pages.len() - 2];
        assert_has(last, &["Total sem IVA", "Lei 3: 99", "Recebido"]);
        assert!(!page.contains("(FR"), "{page}");
    }
}
