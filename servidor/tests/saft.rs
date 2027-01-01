// SPDX-License-Identifier: AGPL-3.0-or-later
//! Exports companies and takes the files to the official SAF-T schema. Run
//! `scripts/fetch-official-files.sh` first.
#![allow(clippy::unwrap_used)]

mod common;

use common::{
    ADMIN, APP, Company, IssueAsSeen, NAMELESS, OWNER, PERSON_NIF, Setup, TELL_WHAT_IT_READ,
    producer, setup,
};
use open_fatura_motor::saft::SaftError;
use open_fatura_servidor::{
    Access, AccessError, CancelReceiptRequest, CustomerContent, Document, DocumentTax,
    DocumentWarning as Warning, EmailAnswer, EmailContent, Export, ExportRequest, Invitation,
    IssueError, IssueRequest, Issuer, Keys, NewSeries, Original, OriginalError, Period,
    PrintRequest, PrintingProgram, Producer, Receipt, ReceiptContent, ReceiptContentLine,
    ReceiptContentPayment, ReceiptRequest, ReceiptWarning, ReceiptWithholding, RecoverRequest,
    Role, Session, SessionLimits, create_series,
};
use sqlx::{AssertSqlSafe, Executor, PgConnection, Row};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;
use tokio::task::JoinHandle;
use tokio::time::sleep;
use uuid::Uuid;
use xsd_schema::SchemaSetBuilder;
use xsd_schema::validation::{
    CollectingValidationSink, SchemaValidator, ValidationFlags, drive_quick_xml,
};

const YEAR: Period = Period::Year(2026);

const fn month(month: u8) -> Period {
    Period::Month { year: 2026, month }
}

/// Where the tests write. Nothing else is there.
fn folder(it: &Setup) -> PathBuf {
    let folder = it.server.folder().join("saft");
    fs::create_dir_all(&folder).unwrap();
    folder
}

fn files(it: &Setup) -> Vec<String> {
    let mut files: Vec<_> = fs::read_dir(folder(it))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    files.sort();
    files
}

async fn export(it: &Setup, period: Period) -> Result<(Export, String), IssueError> {
    let path = folder(it).join("saft.xml");
    let request = ExportRequest {
        company: it.company.id,
        session: &it.company.chefe,
        period,
        path: &path,
    };
    let export = it.issuer.export_saft(request).await?;
    let file = fs::read(path).unwrap();
    assert_eq!(files(it), ["saft.xml"]);
    assert_eq!(problems(&file), Vec::<String>::new());
    Ok((export, windows_1252(&file)))
}

/// Issues an invoice of the first series with this date, after running something on its draft.
///
/// The dates are always written down, or these tests would stop working next year.
async fn issue(it: &mut Setup, date: &str, change: &str) -> Document {
    let draft = it.company.draft(&mut it.app).await;
    issue_draft(it, draft, date, change).await
}

async fn issue_draft(it: &mut Setup, draft: Uuid, date: &str, change: &str) -> Document {
    let change = format!("update drafts set date = '{date}'; {change}");
    it.company.run(&mut it.app, &change).await.unwrap();
    it.try_issue(draft).await.unwrap()
}

/// Exports the year in another task, and waits until its check gets to the log. By then it already
/// went through the documents. It goes on when the connection it gives rolls back.
async fn export_half_way(it: &Setup) -> (PgConnection, JoinHandle<Result<Export, IssueError>>) {
    let mut admin = it.server.connect(ADMIN).await;
    let lock = "begin; lock table audit_log in access exclusive mode";
    admin.execute(lock).await.unwrap();
    let path = folder(it).join("saft.xml");
    let (issuer, company) = (Arc::clone(&it.issuer), it.company.clone());
    let exporting = tokio::spawn(async move {
        let request = ExportRequest {
            company: company.id,
            session: &company.chefe,
            period: YEAR,
            path: &path,
        };
        issuer.export_saft(request).await
    });
    let waiting = "select count(*) from pg_stat_activity
        where wait_event_type = 'Lock' and usename = 'open_fatura_app'";
    let mut other = it.server.connect(ADMIN).await;
    while !exporting.is_finished() && it.company.get::<i64>(&mut other, waiting).await == 0 {
        sleep(Duration::from_millis(10)).await;
    }
    (admin, exporting)
}

/// What each of these elements has, in order.
fn all<'a>(text: &'a str, name: &str) -> Vec<&'a str> {
    let (open, close) = (format!("<{name}>"), format!("</{name}>"));
    text.split(&open)
        .skip(1)
        .map(|rest| rest.split_once(&close).unwrap().0)
        .collect()
}

/// The oddest values that can be issued: the longest texts, characters that XML and Windows-1252
/// don't have, line breaks, many decimal places, other regions and lines without VAT.
const ODD: &str = "
    insert into series (company_id, kind, code, validation_code, cash_vat)
        select id, 'FT', 'CAIXA', 'CAIXA000', true from companies;
    update drafts set series_id = (select id from series where cash_vat);
    update customers set code = repeat('é', 30), nif = 'ESX-1234567/L', name = repeat('ł', 100),
        address = E'Rua <do> \"Exemplo\" & Filhos, 1\\n2.º Dto. Ж', city = repeat('ã', 50),
        postal_code = '1000-001 LISBOA', country = 'ES';
    update products set code = repeat('&', 60), kind = 'O', description = repeat('Ж', 200),
        unit = 'm³';
    update draft_lines set description = E'Ж <&>\\t\\n' || repeat('ç', 190), quantity = 0.0000001,
        unit_price = 1234567.123456, discount_percent = 33.333, tax_region = 'PT-AC',
        vat_percent = 16, tax_point_date = '2000-01-01' where line_number = 1;
    update draft_lines set vat_category = 'ISE', vat_percent = 0, exemption_code = 'M45',
        quantity = 0 where line_number = 3;
    insert into draft_lines (company_id, draft_id, line_number, product_id, quantity, unit_price,
            discount_percent, vat_category, vat_percent, exemption_code)
        select company_id, draft_id, 32767, product_id, 1, 0.005, 100, 'NS', 0, 'M99'
        from draft_lines where line_number = 1";

#[tokio::test]
async fn the_oddest_documents_fit_in_the_official_schema() {
    let mut it = setup().await;
    let draft = it.company.draft(&mut it.app).await;
    let series = "insert into series (company_id, kind, code, validation_code, cash_vat)
                   select id, kind, 'CAIXA2', 'CAIXA2' || kind, true
                   from companies, unnest(array['NC', 'ND']) as kind";
    for sql in [ODD, series] {
        it.company.run(&mut it.app, sql).await.unwrap();
    }
    let invoice = issue_draft(&mut it, draft, "2026-01-01", "").await;
    assert_eq!(invoice.lines.len(), 3);
    let reason = format!("Ж <&>\t\n{}", "ł".repeat(43));
    // Only SAF-T has this one. What goes on paper can't have letters that the font doesn't.
    let cancelled = reason.replace('Ж', "😀");
    let mut last = invoice.id;
    for kind in ["ND", "NC"] {
        let series = format!("select id from series where kind = '{kind}'");
        let series = it.company.get(&mut it.app, &series).await;
        let lines = [(1, "0.0000001", "1234567.123456"), (3, "1", "0.005")];
        let company = &it.company;
        last = company.note(&mut it.app, series, invoice.id, &lines).await;
        let odd = format!(
            "update draft_lines set description = E'Ж <&>\\t\\n' || repeat('ç', 190),
                 discount_percent = case when corrects_line = 1 then 33.333
                     when units_returned then 100 else 99.999 end;
             update drafts set correction_reason = '{reason}'"
        );
        issue_draft(&mut it, last, "2026-01-01", &odd).await;
    }
    it.company
        .cancel(&it.issuer, last, &cancelled)
        .await
        .unwrap();

    let (export, text) = export(&it, YEAR).await.unwrap();
    assert_eq!(export.documents, 3);
    assert_eq!(all(&text, "InvoiceType"), ["FT", "NC", "ND"]);
    assert_eq!(all(&text, "InvoiceStatus"), ["N", "A", "N"]);
    assert_eq!(all(&text, "Reference"), ["FT CAIXA/1"; 4]);
    assert_eq!(all(&text, "DebitAmount").len(), 2);
    assert_eq!(all(&text, "CreditAmount").len(), 3 + 2);
}

/// A note that corrects only the VAT has `TaxBase` and no amount (AT, frequently asked question 2958),
/// and the file has only the rates it uses (2747).
#[tokio::test]
async fn corrections_of_vat_fit_in_the_official_schema() {
    let mut it = setup().await;
    let (mut corrected, date) = (Vec::new(), "2026-02-01");
    for (kind, charged, due) in [
        ("NC", "'NOR', 23, null", "'RED', 6, null"),
        ("ND", "'RED', 6, null", "'NOR', 23, null"),
        ("ND", "'ISE', 0, 'M07'", "'INT', 13, null"),
        // Reverse charge goes under the rate that was charged (docs/duvidas-at.md, 7.8).
        ("NC", "'INT', 13, null", "'ISE', 0, 'M31'"),
    ] {
        let tax = "(vat_category, vat_percent, exemption_code)";
        let sale = format!("update draft_lines set {tax} = ({charged}), quantity = 1.234567");
        let invoice = issue(&mut it, date, &sale).await;
        let code = format!("{kind}{}", corrected.len());
        let series = it.company.add_series(&mut it.app, kind, &code).await;
        let note = Uuid::now_v7();
        let company = it.company.id;
        let lines = format!(
            "insert into drafts (company_id, id, series_id, corrects_document_id,
                     correction_reason)
                 values ('{company}', '{note}', '{series}', '{}', 'Taxa errada');
             insert into draft_lines (company_id, draft_id, line_number, corrects_line,
                     corrects_vat, vat_category, vat_percent, exemption_code)
                 select '{company}', '{note}', line, line, true, {due}
                 from generate_series(1, 2) as line",
            invoice.id
        );
        it.company.run(&mut it.app, &lines).await.unwrap();
        corrected.push(issue_draft(&mut it, note, date, "").await);
    }
    let cancelled = it.company.cancel(&it.issuer, corrected[3].id, "Engano");
    cancelled.await.unwrap();
    let (_, text) = export(&it, YEAR).await.unwrap();
    let invoices = all(&text, "Invoice");
    assert_eq!(all(&text, "TaxBase").len(), 8);
    for (note, rate) in corrected.iter().zip(["6", "23", "13", "13"]) {
        let number = format!("<InvoiceNo>{}</InvoiceNo>", note.document_number);
        let exported = invoices.iter().find(|it| it.contains(&number)).unwrap();
        assert_eq!(all(exported, "TaxPercentage"), [rate; 2]);
        assert_eq!(all(exported, "UnitPrice"), ["0"; 2]);
        assert_eq!(all(exported, "NetTotal"), ["0.00"]);
        assert_eq!(all(exported, "TaxPayable"), [&note.vat]);
        assert_eq!(all(exported, "GrossTotal"), [&note.gross]);
        assert_eq!(all(exported, "TaxExemptionCode").len(), 0);
    }
    // None of it is revenue, so the totals only have the four invoices.
    assert_eq!(all(&text, "TotalDebit"), ["0.00"]);
    let table = all(&text, "TaxTableEntry");
    let codes: Vec<_> = table.iter().map(|it| all(it, "TaxCode")[0]).collect();
    assert_eq!(codes, ["INT", "ISE", "NOR", "RED"]);
}

/// See `whoever_writes_a_note_knows_that_some_vat_does_not_fit`. Only the total has two decimal places.
#[tokio::test]
async fn a_note_without_a_base_fits_in_the_official_schema() {
    let mut it = setup().await;
    let date = "2026-03-01";
    let series = it.company.add_series(&mut it.app, "NC", "N").await;
    let draft = it.company.draft(&mut it.app).await;
    let change = "delete from draft_lines where line_number = 3;
        update draft_lines set quantity = 60, unit_price = 0.004, discount_percent = 0";
    let invoice = issue_draft(&mut it, draft, date, change).await;
    let mut notes = Vec::new();
    for _ in 0..60 {
        let lines = [(1, "1", "0.004")];
        let note = it.company.note(&mut it.app, series, invoice.id, &lines);
        let note = note.await;
        notes.push(issue_draft(&mut it, note, date, "").await);
    }
    let cancelled = common::worth_nothing_and_one_more(&notes);
    let units = cancelled.len().to_string();
    for note in cancelled {
        let result = it.company.cancel(&it.issuer, note, "Engano").await;
        result.unwrap();
    }
    let lines = [(1, &*units, "0.004")];
    let note = it
        .company
        .note(&mut it.app, series, invoice.id, &lines)
        .await;
    let note = issue_draft(&mut it, note, date, "").await;
    let (_, text) = export(&it, YEAR).await.unwrap();
    let number = format!("<InvoiceNo>{}</InvoiceNo>", note.document_number);
    let invoices = all(&text, "Invoice");
    let exported = invoices.iter().find(|it| it.contains(&number)).unwrap();
    assert_eq!(all(exported, "NetTotal"), ["0.00"]);
    assert_eq!(all(exported, "TaxPayable"), ["0.0149999999"]);
    assert_eq!(all(exported, "GrossTotal"), ["0.01"]);
}

/// `NetTotal` can be some cents away from the lines, if the note takes the ones that others rounded away
/// (docs/duvidas-at.md, 7.1). The schema says nothing about it, and neither does the Portaria. One of these has
/// VAT and no base.
#[tokio::test]
async fn notes_that_settle_cents_fit_in_the_official_schema() {
    let mut it = setup().await;
    let date = "2026-03-01";
    let notes = it.company.add_series(&mut it.app, "NC", "N").await;
    let rates = [("NOR", "23"), ("INT", "13"), ("RED", "6")];
    let mut expected = Vec::new();
    for (sold, returned, count, last) in [
        (("3", "0.333"), ["1", "1"], 1, ["0.333", "0.07659"]),
        (("3", "0.333"), ["1", "1"], 2, ["0.6668800001", "0.11988"]),
        (("3", "0.333"), ["1", "1"], 3, ["0.999", "0.13986"]),
        (("55", "0.002"), ["54", "1"], 1, ["0.002", "0.00046"]),
    ] {
        let draft = it.company.draft(&mut it.app).await;
        // The first line is of something else, so that the invoice still has some value.
        let mut change = "delete from draft_lines where line_number = 3;".to_string();
        for (line, (category, percent)) in (2..).zip(&rates[..count]) {
            change += &format!(
                "insert into draft_lines (company_id, draft_id, line_number, product_id, quantity,
                         unit_price, vat_category, vat_percent)
                     select company_id, draft_id, {line}, product_id, {}, {}, '{category}', {percent}
                     from draft_lines where line_number = 1;",
                sold.0, sold.1
            );
        }
        change +=
            "update draft_lines set vat_category = 'NS', vat_percent = 0, exemption_code = 'M99'
            where line_number = 1";
        let invoice = issue_draft(&mut it, draft, date, &change).await;
        for (units, is_last) in returned.into_iter().zip([false, true]) {
            let lines: Vec<_> = (2..)
                .take(count)
                .map(|line| (line, units, sold.1))
                .collect();
            let note = it
                .company
                .note(&mut it.app, notes, invoice.id, &lines)
                .await;
            let note = issue_draft(&mut it, note, date, "").await;
            if is_last {
                assert_eq!([&note.net, &note.vat], last);
                expected.push(note);
            }
        }
    }
    let (_, text) = export(&it, YEAR).await.unwrap();
    let invoices = all(&text, "Invoice");
    for note in &expected {
        let number = format!("<InvoiceNo>{}</InvoiceNo>", note.document_number);
        let exported = invoices.iter().find(|it| it.contains(&number)).unwrap();
        let price = &note.lines[0].unit_price;
        assert_eq!(all(exported, "DebitAmount"), vec![price; note.lines.len()]);
        assert_eq!(all(exported, "NetTotal"), [&note.net]);
        assert_eq!(all(exported, "TaxPayable"), [&note.vat]);
        assert_eq!(all(exported, "GrossTotal"), [&note.gross]);
    }
}

/// The table of taxes has the rate that a note goes under, and not the other one.
#[tokio::test]
async fn the_file_has_no_rate_that_it_does_not_use() {
    let mut it = setup().await;
    let invoice = issue(&mut it, "2026-01-31", "").await;
    let series = it.company.add_series(&mut it.app, "NC", "N").await;
    let (company, note) = (it.company.id, Uuid::now_v7());
    let lines = format!(
        "insert into drafts (company_id, id, series_id, corrects_document_id, correction_reason)
             values ('{company}', '{note}', '{series}', '{}', 'Taxa errada');
         insert into draft_lines (company_id, draft_id, line_number, corrects_line, corrects_vat,
                 vat_category, vat_percent, exemption_code)
             values ('{company}', '{note}', 1, 1, true, 'ISE', 0, 'M31')",
        invoice.id
    );
    it.company.run(&mut it.app, &lines).await.unwrap();
    issue_draft(&mut it, note, "2026-02-01", "").await;
    let (_, text) = export(&it, month(2)).await.unwrap();
    let table = all(&text, "TaxTableEntry");
    assert_eq!(table.len(), 1);
    assert_eq!(all(table[0], "TaxPercentage"), ["23"]);
}

/// Portaria n.º 302/2016, annex I, 4.1.1 to 4.1.3: cancelled documents count, but not their amounts.
/// Without a certificate there is no signature (docs/duvidas-at.md, 6.6).
#[tokio::test]
async fn a_year_has_every_document() {
    let mut it = setup().await;
    let notes = it.company.add_series(&mut it.app, "NC", "N").await;
    let first = issue(&mut it, "2026-01-31", "").await;
    let cancelled = issue(&mut it, "2026-02-01", "").await;
    let draft = it.company.draft_in(&mut it.app, 1).await;
    issue_draft(&mut it, draft, "2026-02-01", "").await;
    let lines = [(1, "1", "10.01")];
    let note = it.company.note(&mut it.app, notes, first.id, &lines);
    let draft = note.await;
    issue_draft(&mut it, draft, "2026-02-01", "").await;
    let cancellation = it.company.cancel(&it.issuer, cancelled.id, "Engano");
    let cancellation = cancellation.await.unwrap();

    let (export, text) = export(&it, YEAR).await.unwrap();
    let today = "select to_char(now() at time zone 'Europe/Lisbon', 'YYYY-MM-DD')";
    let today: String = it.company.get(&mut it.app, today).await;
    assert_eq!(
        export,
        Export {
            start_date: "2026-01-01".into(),
            end_date: today.clone().min("2026-12-31".into()),
            receipts: 0,
            documents: 4,
        }
    );
    assert_eq!(all(&text, "NumberOfEntries"), ["4"]);
    // The invoices have 105.015 without VAT, before the rounding.
    assert_eq!(all(&text, "TotalCredit"), ["210.03"]);
    assert_eq!(all(&text, "TotalDebit"), ["10.01"]);
    let numbers = ["FT A/1", "FT A/2", "FT B/1", "NC N/1"];
    assert_eq!(all(&text, "InvoiceNo"), numbers);
    assert_eq!(all(&text, "InvoiceStatus"), ["N", "A", "N", "N"]);
    let dates = all(&text, "InvoiceStatusDate");
    assert_eq!(dates[0], first.system_entry_date);
    assert_eq!(dates[1], cancellation.system_entry_date);
    assert_eq!(all(&text, "Reason"), ["Engano", "Devolução"]);
    assert_eq!(
        all(&text, "GrossTotal")[..2],
        [&first.gross, &cancelled.gross]
    );
    assert_eq!(all(&text, "Hash"), ["0"; 4]);
    assert_eq!(all(&text, "HashControl"), ["0"; 4]);

    // The header has whoever makes the program, as the documents do (Despacho n.º 8632/2014, 1.5).
    assert_eq!(all(&text, "TaxRegistrationNumber")[0], first.issuer_nif);
    assert_eq!(all(&text, "CompanyName")[0], first.issuer_name);
    assert_eq!(all(&text, "FiscalYear"), ["2026"]);
    assert_eq!(all(&text, "StartDate"), [&export.start_date]);
    assert_eq!(all(&text, "EndDate"), [&export.end_date]);
    assert_eq!(all(&text, "DateCreated"), [today]);
}

/// The name of a file can change, and who gets it may have never seen the screen.
#[tokio::test]
async fn a_file_without_a_certificate_says_so_inside() {
    let mut it = setup().await;
    issue(&mut it, "2026-01-31", "").await;
    let (_, text) = export(&it, YEAR).await.unwrap();
    assert_eq!(all(&text, "SoftwareCertificateNumber"), ["0"]);
    let expected = "Só para desenvolver, com dados inventados. Não o entregue à AT nem ao contabilista. \
        Os documentos não são faturas.";
    assert_eq!(all(&text, "HeaderComment"), [expected]);
    // It's what the screen says, and it leaves room for something else, such as the time zone.
    let screen = include_str!("../../docs/contrato.md").replace("**", "");
    assert!(screen.contains(&format!("> {expected}")));
    assert!(expected.chars().count() <= 255 - 100);
}

/// Annex I, 1(i): whole months.
#[tokio::test]
async fn a_month_only_has_its_documents() {
    let mut it = setup().await;
    let notes = it.company.add_series(&mut it.app, "NC", "N").await;
    let mut last = issue(&mut it, "2026-01-31", "").await;
    for date in ["2026-02-01", "2026-02-28", "2026-03-01"] {
        last = issue(&mut it, date, "").await;
    }
    // A note over an invoice of another month, which isn't in the file.
    let note = it
        .company
        .note(&mut it.app, notes, last.id, &[(1, "1", "1")]);
    let draft = note.await;
    issue_draft(&mut it, draft, "2026-04-30", "").await;

    for (period, start_date, end_date, numbers) in [
        (month(1), "2026-01-01", "2026-01-31", &["FT A/1"][..]),
        (month(2), "2026-02-01", "2026-02-28", &["FT A/2", "FT A/3"]),
        (month(3), "2026-03-01", "2026-03-31", &["FT A/4"]),
        (month(4), "2026-04-01", "2026-04-30", &["NC N/1"]),
    ] {
        let (export, text) = export(&it, period).await.unwrap();
        assert_eq!(all(&text, "InvoiceNo"), numbers, "{period:?}");
        assert_eq!(
            [&export.start_date, &export.end_date],
            [start_date, end_date]
        );
        assert_eq!(export.documents, numbers.len() as u64);
        // Only what is in the documents (AT, frequently asked question 2747).
        for table in ["Customer", "Product", "TaxTableEntry"] {
            assert_eq!(all(&text, table).len(), 1, "{period:?} {table}");
        }
    }
}

/// The last day of February depends on the year.
#[tokio::test]
async fn february_has_all_its_days() {
    let mut it = setup().await;
    for (year, last) in [(2024, "2024-02-29"), (2025, "2025-02-28")] {
        issue(&mut it, last, "").await;
        let (export, _) = export(&it, Period::Month { year, month: 2 }).await.unwrap();
        assert_eq!((export.end_date.as_str(), export.documents), (last, 1));
    }
}

/// Decreto-Lei n.º 198/2012, article 3(9): a month without documents is said to the AT in another way, so an
/// empty file would only mislead.
#[tokio::test]
async fn a_period_without_documents_has_no_file() {
    let mut it = setup().await;
    issue(&mut it, "2026-02-28", "").await;
    issue(&mut it, "2026-04-01", "").await;
    for period in [month(1), month(3), Period::Year(2025)] {
        let result = export(&it, period).await;
        assert!(
            matches!(result, Err(IssueError::NothingToExport)),
            "{period:?}"
        );
    }
    assert_eq!(files(&it), Vec::<String>::new());
    let log = "select count(*) from audit_log where action = 'exported SAF-T'";
    assert_eq!(it.company.get::<i64>(&mut it.app, log).await, 0);
    for period in [month(2), month(4)] {
        assert_eq!(export(&it, period).await.unwrap().0.documents, 1);
    }
    assert_eq!(export(&it, YEAR).await.unwrap().0.documents, 2);
}

#[tokio::test]
async fn refuses_periods_that_do_not_exist_yet() {
    let mut it = setup().await;
    let mut app = it.server.connect(APP).await;
    let now = "select extract(year from now() at time zone 'Europe/Lisbon')::integer";
    let year: i32 = it.company.get(&mut app, now).await;
    let next = u16::try_from(year).unwrap() + 1;
    let refused = [
        Period::Year(1999),
        Period::Year(next),
        Period::Year(u16::MAX),
        month(0),
        month(13),
        Period::Month {
            year: next,
            month: 1,
        },
        Period::Month { year: 0, month: 1 },
    ];
    for period in refused {
        let result = export(&it, period).await;
        assert!(
            matches!(result, Err(IssueError::InvalidPeriod)),
            "{period:?}"
        );
    }
    // These exist, with or without documents.
    let result = export(&it, Period::Year(2000)).await;
    assert!(matches!(result, Err(IssueError::NothingToExport)));
    it.issue().await;
    assert!(export(&it, Period::Year(next - 1)).await.is_ok());
    assert_eq!(files(&it), ["saft.xml"]);
}

/// Despacho n.º 8632/2014, 3.4.2: someone can confirm a later date. The file can't leave it out.
#[tokio::test]
async fn a_date_ahead_is_in_the_file() {
    let mut it = setup().await;
    let year = it.issue().await.date[..4].to_string();
    let draft = it.company.draft(&mut it.app).await;
    let date = format!("update drafts set date = '{year}-12-31'");
    it.company.run(&mut it.app, &date).await.unwrap();
    let confirmed = [Warning::FutureDate];
    it.try_issue_confirming(draft, &confirmed).await.unwrap();
    let (export, _) = export(&it, Period::Year(year.parse().unwrap()))
        .await
        .unwrap();
    assert_eq!(export.end_date, format!("{year}-12-31"));
    assert_eq!(export.documents, 2);
}

/// The record that an invoice points to: its `CustomerID`, NIF and address.
fn customer_of<'a>(text: &'a str, document: &Document) -> [&'a str; 3] {
    let invoice = all(text, "Invoice")
        .into_iter()
        .find(|invoice| all(invoice, "InvoiceNo") == [&document.document_number])
        .unwrap();
    let id = all(invoice, "CustomerID")[0];
    let mut records = all(text, "Customer").into_iter();
    let record = records.find(|it| all(it, "CustomerID") == [id]).unwrap();
    assert!(!records.any(|it| all(it, "CustomerID") == [id]));
    [
        id,
        all(record, "CustomerTaxID")[0],
        all(record, "AddressDetail")[0],
    ]
}

/// Annex I, 2.2.1: a customer has one record. It has the data of the last sale that counts, because a
/// note only repeats what its invoice had, and whoever cancels an invoice may do it for its address.
#[tokio::test]
async fn customers_and_products_that_changed() {
    let mut it = setup().await;
    let notes = it.company.add_series(&mut it.app, "NC", "N").await;
    let consumer = "update drafts set customer_id = null, final_consumer = true";
    let consumer = issue(&mut it, "2026-01-01", consumer).await;
    let first = issue(&mut it, "2026-01-01", "").await;
    let moved = "update customers set address = 'Rua Nova', name = 'Outro nome';
        update products set kind = 'O', unit = 'dia'";
    let second = issue(&mut it, "2026-01-02", moved).await;
    let mistake = "update customers set address = 'Rua Errada'; update products set kind = 'I'";
    let cancelled = issue(&mut it, "2026-01-02", mistake).await;
    let cancellation = it.company.cancel(&it.issuer, cancelled.id, "Morada");
    cancellation.await.unwrap();
    let note = it
        .company
        .note(&mut it.app, notes, first.id, &[(1, "1", "1")]);
    let draft = note.await;
    let note = issue_draft(&mut it, draft, "2026-01-31", "").await;
    assert_eq!(note.customer_address, first.customer_address);
    // Who has no documents isn't in the file.
    let unused =
        "insert into customers (company_id, code, name, address, city, postal_code, country)
            select id, 'C3', 'Ninguém', 'Rua Um', 'Porto', '4000-001', 'PT' from companies;
        insert into products (company_id, code, kind, description, unit)
            select id, 'P3', 'P', 'Nada', 'un' from companies";
    it.company.run(&mut it.app, unused).await.unwrap();

    let (_, text) = export(&it, YEAR).await.unwrap();
    assert_eq!(all(&text, "Customer").len(), 2);
    for document in [&first, &second, &cancelled, &note] {
        assert_eq!(
            customer_of(&text, document),
            ["C1", "599999993", "Rua Nova"]
        );
    }
    let unknown = ["Consumidor final", "999999990", "Desconhecido"];
    assert_eq!(customer_of(&text, &consumer), unknown);
    assert_eq!(all(&text, "ProductType"), ["O"]);

    // Without any sale, there are only the notes.
    let note = it
        .company
        .note(&mut it.app, notes, first.id, &[(1, "0.1", "1")]);
    let draft = note.await;
    let note = issue_draft(&mut it, draft, "2026-02-01", "").await;
    let (_, text) = export(&it, month(2)).await.unwrap();
    assert_eq!(customer_of(&text, &note), ["C1", "599999993", "Rua Um"]);
}

/// Portaria n.º 302/2016, annex I, 2.2.6: what isn't known has this word.
#[tokio::test]
async fn an_address_that_nobody_wrote() {
    let mut it = setup().await;
    let id = Uuid::now_v7();
    let customer = CustomerContent {
        code: None,
        nif: Some("599999993".into()),
        name: Some("Sem morada".into()),
        address: None,
        city: None,
        postal_code: None,
        country: None,
        is_taxable_person: Some(None),
    };
    it.issuer
        .create_customer(it.company.id, &it.company.ana, id, &customer)
        .await
        .unwrap();
    let to = format!("update drafts set customer_id = '{id}'");
    let document = issue(&mut it, "2026-01-01", &to).await;
    let (_, text) = export(&it, YEAR).await.unwrap();
    assert_eq!(
        customer_of(&text, &document),
        ["1", "599999993", "Desconhecido"]
    );
    let address = all(&text, "BillingAddress");
    assert_eq!(address.len(), 1);
    for name in ["AddressDetail", "City", "PostalCode", "Country"] {
        let field = format!("<{name}>Desconhecido</{name}>");
        assert!(address[0].contains(&field), "{name}: {}", address[0]);
    }
}

/// AT, frequently asked question 2755: the file has to have a name, and says that there is none.
#[tokio::test]
async fn whoever_only_gave_the_nif_has_a_word_in_the_place_of_the_name() {
    let mut it = setup().await;
    let first = issue(&mut it, "2026-01-01", NAMELESS).await;
    let named = "update customers set name = 'Pessoa de Exemplo'";
    let second = issue(&mut it, "2026-02-01", named).await;
    for (number, document, name) in [(1, &first, "Omisso"), (2, &second, "Pessoa de Exemplo")] {
        let (_, text) = export(&it, month(number)).await.unwrap();
        assert_eq!(all(&text, "Customer").len(), 1);
        assert_eq!(all(all(&text, "Customer")[0], "CompanyName"), [name]);
        let customer = customer_of(&text, document);
        assert_eq!(customer, ["C1", PERSON_NIF, "Desconhecido"]);
    }
    // It's the same customer, and the file has the last one.
    let (_, year) = export(&it, YEAR).await.unwrap();
    let customers = all(&year, "Customer");
    assert_eq!(customers.len(), 1);
    assert_eq!(all(customers[0], "CompanyName"), ["Pessoa de Exemplo"]);
}

/// AT, frequently asked question 2753: without a NIF, each identification in the documents has a
/// `CustomerID` of its own. An invoice has the same one in every file.
#[tokio::test]
async fn customers_without_a_nif() {
    let mut it = setup().await;
    let to = "update drafts set customer_id = company_id";
    let customer = format!(
        "insert into customers (company_id, id, code, name, address, city, postal_code, country)
             select id, id, 'C2', 'Sem NIF', 'Rua Um', 'Porto', '4000-001', 'PT' from companies;
         {to}"
    );
    let first = issue(&mut it, "2026-01-01", &customer).await;
    let again = issue(&mut it, "2026-01-02", to).await;
    let moved = format!("update customers set address = 'Rua Dois' where code = 'C2'; {to}");
    let moved = issue(&mut it, "2026-02-01", &moved).await;
    let with_nif = format!("update customers set nif = '599999993' where code = 'C2'; {to}");
    let with_nif = issue(&mut it, "2026-03-01", &with_nif).await;

    let (_, year) = export(&it, YEAR).await.unwrap();
    assert_eq!(all(&year, "Customer").len(), 3);
    let [id, nif, address] = customer_of(&year, &first);
    assert!(id.starts_with("C2-") && id.len() == 19);
    assert_eq!([nif, address], ["999999990", "Rua Um"]);
    assert_eq!(customer_of(&year, &again)[0], id);
    let [other, nif, address] = customer_of(&year, &moved);
    assert!(other.starts_with("C2-") && other != id);
    assert_eq!([nif, address], ["999999990", "Rua Dois"]);
    assert_eq!(
        customer_of(&year, &with_nif),
        ["C2", "599999993", "Rua Dois"]
    );

    for (number, document) in [(1, &first), (1, &again), (2, &moved), (3, &with_nif)] {
        let (_, text) = export(&it, month(number)).await.unwrap();
        assert_eq!(customer_of(&text, document), customer_of(&year, document));
    }
}

/// `CustomerID` takes 30 characters, and the codes of the customers can already have them all.
#[tokio::test]
async fn customers_without_a_nif_and_with_long_codes() {
    let mut it = setup().await;
    let customers =
        "insert into customers (company_id, code, name, address, city, postal_code, country)
        select id, repeat('é', 29) || n, 'Sem NIF', 'Rua Um', 'Porto', '4000-001', 'PT'
        from companies, generate_series(1, 2) n";
    it.company.run(&mut it.app, customers).await.unwrap();
    for number in 1..=2 {
        let to = format!(
            "update drafts set customer_id = (select id from customers where code like '%é{number}')"
        );
        issue(&mut it, "2026-01-01", &to).await;
    }
    let (_, text) = export(&it, YEAR).await.unwrap();
    assert_eq!(all(&text, "Customer").len(), 2);
}

/// The check and both passes over the documents see the same, whatever others do meanwhile.
#[tokio::test]
async fn the_file_is_of_a_single_moment() {
    let mut it = setup().await;
    issue(&mut it, "2026-01-01", "").await;
    let (mut admin, exporting) = export_half_way(&it).await;
    // Issuing also writes in the log, so the export has to stay there without the lock.
    let waiting = "select pid from pg_stat_activity
        where wait_event_type = 'Lock' and usename = 'open_fatura_app'";
    let process: i32 = admin.fetch_one(waiting).await.unwrap().get(0);
    let signal = |name: &str| {
        let mut kill = Command::new("kill");
        let done = kill.args([name, &process.to_string()]).status().unwrap();
        assert!(done.success());
    };
    signal("-STOP");
    admin.execute("rollback").await.unwrap();
    issue(&mut it, "2026-01-01", "").await;
    signal("-CONT");
    assert_eq!(exporting.await.unwrap().unwrap().documents, 1);
    let text = windows_1252(&fs::read(folder(&it).join("saft.xml")).unwrap());
    assert_eq!(all(&text, "InvoiceNo"), ["FT A/1"]);
    assert_eq!(export(&it, YEAR).await.unwrap().0.documents, 2);
}

/// Someone else finds a changed document meanwhile.
#[tokio::test]
async fn a_company_that_stops_half_way_has_no_file() {
    let mut it = setup().await;
    issue(&mut it, "2026-01-01", "").await;
    let (mut admin, exporting) = export_half_way(&it).await;
    let stop = "insert into integrity_failures (company_id, problem) select id, 'x' from companies";
    it.company.run(&mut it.app, stop).await.unwrap();
    admin.execute("rollback").await.unwrap();
    let result = exporting.await.unwrap();
    assert!(matches!(result, Err(IssueError::Stopped)));
    assert_eq!(files(&it), Vec::<String>::new());
}

/// Each query reads a thousand rows.
#[tokio::test]
async fn a_file_with_many_documents_and_customers() {
    let mut it = setup().await;
    let customers =
        "insert into customers (company_id, code, name, address, city, postal_code, country)
        select id, 'N' || n, 'Sem NIF', 'Rua Um', 'Porto', '4000-001', 'PT'
        from companies, generate_series(1, 1001) n";
    it.company.run(&mut it.app, customers).await.unwrap();
    let mut documents = Vec::new();
    for number in 1..=1001 {
        let to = format!(
            "update drafts set customer_id = (select id from customers where code = 'N{number}')"
        );
        documents.push(issue(&mut it, "2026-01-01", &to).await);
    }
    let (file, text) = export(&it, YEAR).await.unwrap();
    assert_eq!(file.documents, 1001);
    assert_eq!(all(&text, "Customer").len(), 1001);
    assert_eq!(all(&text, "Invoice").len(), 1001);
    assert_eq!(all(&text, "TotalCredit"), ["105120.015"]);

    // With many more documents, a list of all of them doesn't fit in memory, and Postgres makes it again each time
    // that it needs one. Here it can't have any, so each document that it looks for without the index reads them all.
    let mut admin = it.server.connect(ADMIN).await;
    for sql in [
        "alter system set enable_hashjoin = off",
        "alter system set enable_mergejoin = off",
        "alter system set enable_material = off",
        "select pg_reload_conf()",
    ] {
        admin.execute(sql).await.unwrap();
    }
    let series = it.company.add_series(&mut it.app, "RG", "R").await;
    let mut reads = Vec::new();
    for receipts in [0, 40] {
        // The last ones, because Postgres stops reading at the one that it was looking for.
        for invoice in documents.iter().rev().take(receipts) {
            receive(
                &it,
                series,
                "2026-02-01",
                &[(invoice, "1.00")],
                &["NU 1.00"],
            )
            .await;
        }
        admin.execute("vacuum analyze").await.unwrap();
        // Only the documents: there are so few receipts that Postgres reads them all each time.
        let read = "select coalesce(seq_tup_read, 0) + coalesce(idx_tup_fetch, 0)
            from pg_stat_user_tables where relname = 'documents'";
        admin.execute(TELL_WHAT_IT_READ).await.unwrap();
        let before: i64 = it.company.get(&mut admin, read).await;
        let pool = it.server.pool_of(APP, 1).await;
        let keys = Keys::from([(1, it.signing.key())]);
        let issuer = Issuer::new(pool.clone(), keys, it.signing.program(), producer());
        let request = ExportRequest {
            company: it.company.id,
            session: &it.company.chefe,
            period: month(2),
            path: &folder(&it).join("saft.xml"),
        };
        let export = issuer.await.unwrap().export_saft(request).await;
        assert_eq!(export.is_ok(), receipts > 0);
        pool.execute(TELL_WHAT_IT_READ).await.unwrap();
        reads.push(it.company.get::<i64>(&mut admin, read).await - before);
    }
    assert!(reads[1] < reads[0] + 20 * 1001, "{reads:?}");

    // The last document of a query and the first one of the next. Each one goes to the other series and back.
    documents.push(issue(&mut it, "2026-01-01", "").await);
    for missing in [1000, 1001] {
        let [from, to] = [it.company.series[0], it.company.series[1]];
        let moves = |from, to| {
            format!(
                "update documents set series_id = '{to}'
                 where series_id = '{from}' and number = {missing}"
            )
        };
        it.tamper(&moves(from, to)).await;
        let problems = it.checker.verify(it.company.id).await.unwrap();
        let next = format!("FT A/{}: ", missing + 1);
        assert!(problems[0].starts_with(&next), "{problems:?}");
        it.tamper(&moves(to, from)).await;
    }
    assert!(it.checker.verify(it.company.id).await.unwrap().is_empty());

    // A number that is there twice, at the start, in the middle and at the end of what a query reads. Both
    // documents have the right hash, so only the order of the numbers shows it.
    let mut admin = it.server.connect(ADMIN).await;
    let alone = "set session_replication_role = replica;
        delete from integrity_failures;
        alter table documents drop constraint documents_company_id_series_id_number_key";
    admin.execute(alone).await.unwrap();
    for number in [1, 500, 1000, 1001, 1002] {
        let mut copy = documents[number - 1].clone();
        let original = std::mem::replace(&mut copy.id, Uuid::now_v7());
        let id = copy.id;
        let add = format!(
            "insert into documents select (jsonb_populate_record(d, '{{\"id\": \"{id}\"}}')).*
                 from documents d where id = '{original}';
             insert into document_lines
                 select (jsonb_populate_record(l, '{{\"document_id\": \"{id}\"}}')).*
                 from document_lines l where document_id = '{original}'"
        );
        admin.execute(AssertSqlSafe(add)).await.unwrap();
        it.replace(&mut copy).await;
        // Only the query of the file sees it, or the check would find it first.
        let hide = format!(
            "create policy hidden on documents as restrictive for select
                 using (id <> '{id}' or strpos(current_query(), 'as cancellation') > 0);
             create policy hidden on document_lines as restrictive for select
                 using (document_id <> '{id}' or strpos(current_query(), 'as cancellation') > 0)"
        );
        admin.execute(AssertSqlSafe(hide)).await.unwrap();
        let result = export(&it, YEAR).await;
        assert!(
            matches!(result, Err(IssueError::Invalid(_))),
            "{number}: {:?}",
            result.map(|(export, _)| export)
        );
        let show = "drop policy hidden on documents; drop policy hidden on document_lines";
        admin.execute(show).await.unwrap();
        let problems = it.checker.verify(it.company.id).await.unwrap();
        let twice = format!("FT A/{number}: ");
        assert!(problems[0].starts_with(&twice), "{number}: {problems:?}");
        let take_away = format!(
            "delete from document_lines where document_id = '{id}';
             delete from documents where id = '{id}';
             delete from integrity_failures"
        );
        admin.execute(AssertSqlSafe(take_away)).await.unwrap();
    }
    assert_eq!(export(&it, YEAR).await.unwrap().0.documents, 1002);
}

/// It reads everything as it was when it started, but the log has to say who exported.
#[tokio::test]
async fn a_session_that_ends_half_way_leaves_no_file() {
    let mut it = setup().await;
    issue(&mut it, "2026-01-01", "").await;
    let (mut admin, exporting) = export_half_way(&it).await;
    let pool = it.server.pool(APP).await;
    let access = Access::new(pool, SessionLimits::default()).await.unwrap();
    access.sign_out(&it.company.chefe).await.unwrap();
    admin.execute("rollback").await.unwrap();
    let result = exporting.await.unwrap();
    assert!(matches!(result, Err(IssueError::SignedOut)));
    assert_eq!(files(&it), Vec::<String>::new());
    assert!(!it.is_stopped().await);
}

/// The role is confirmed again before the file has its name.
#[tokio::test]
async fn whoever_loses_the_role_half_way_leaves_no_file() {
    let mut it = setup().await;
    issue(&mut it, "2026-01-01", "").await;
    let (mut admin, exporting) = export_half_way(&it).await;
    it.as_owner("update memberships set role = 'member' where code = 'chefe'")
        .await;
    admin.execute("rollback").await.unwrap();
    let result = exporting.await.unwrap();
    assert!(matches!(result, Err(IssueError::NotAllowed)), "{result:?}");
    assert_eq!(files(&it), Vec::<String>::new());
}

#[tokio::test]
async fn only_an_administrator_of_the_company_exports() {
    let mut it = setup().await;
    issue(&mut it, "2026-01-01", "").await;
    let other = Company::another(&it.server, 1).await;
    let path = folder(&it).join("saft.xml");
    let request = ExportRequest {
        company: it.company.id,
        session: &it.company.ana,
        period: YEAR,
        path: &path,
    };
    let result = it.issuer.export_saft(request).await;
    assert!(matches!(result, Err(IssueError::NotAllowed)));
    // The role comes first: they aren't even told what is wrong with the period.
    let result = it
        .issuer
        .export_saft(ExportRequest {
            period: Period::Month {
                year: 2026,
                month: 13,
            },
            ..request
        })
        .await;
    assert!(matches!(result, Err(IssueError::NotAllowed)), "{result:?}");
    let nobody = Session::parse(&"0".repeat(64)).unwrap();
    let request = ExportRequest {
        session: &nobody,
        ..request
    };
    let result = it.issuer.export_saft(request).await;
    assert!(matches!(result, Err(IssueError::SignedOut)));
    for (company, session) in [
        (it.company.id, &other.chefe),
        (other.id, &it.company.chefe),
        (Uuid::nil(), &it.company.chefe),
    ] {
        let request = ExportRequest {
            company,
            session,
            ..request
        };
        let result = it.issuer.export_saft(request).await;
        assert!(matches!(result, Err(IssueError::UnknownUser)));
    }
    assert_eq!(files(&it), Vec::<String>::new());

    // The other one only has its own.
    let draft = other.draft(&mut it.app).await;
    let date = "update drafts set date = '2026-01-01'";
    other.run(&mut it.app, date).await.unwrap();
    let theirs = other.issue(&it.issuer, draft).await.unwrap();
    let request = ExportRequest {
        company: other.id,
        session: &other.chefe,
        ..request
    };
    assert_eq!(it.issuer.export_saft(request).await.unwrap().documents, 1);
    let text = windows_1252(&fs::read(&path).unwrap());
    assert_eq!(all(&text, "ATCUD"), [theirs.atcud]);
}

/// An accountant exports without being an administrator, who could also take the place of the others.
#[tokio::test]
async fn whoever_only_reads_can_export_and_nothing_else() {
    let mut it = setup().await;
    let document = issue(&mut it, "2026-01-01", "").await;
    let draft = it.company.draft(&mut it.app).await;
    let reader = it.company.invite(&mut it.app, "contas", "reader").await;
    let (export, _) = {
        let chefe = std::mem::replace(&mut it.company.chefe, reader.clone());
        let export = export(&it, YEAR).await.unwrap();
        it.company.chefe = chefe;
        export
    };
    assert_eq!(export.documents, 1);
    let company = Company {
        ana: reader.clone(),
        chefe: reader.clone(),
        ..it.company.clone()
    };
    let who = "select user_code from audit_log where action = 'exported SAF-T'";
    assert_eq!(company.get::<String>(&mut it.app, who).await, "contas");

    // They see everything, even a draft before it's issued.
    let seen = it.issuer.draft(company.id, &reader, draft).await.unwrap();
    let result = company.issue(&it.issuer, draft).await;
    assert!(matches!(result, Err(IssueError::NotAllowed)), "{result:?}");
    let result = company.cancel(&it.issuer, document.id, "Engano").await;
    assert!(matches!(result, Err(IssueError::NotAllowed)), "{result:?}");
    let only_reads = "this person only reads";
    for change in [
        "insert into customers (company_id, code, name, address, city, postal_code, country)
            select id, 'C9', '', '', '', '', 'PT' from companies",
        "update customers set name = 'Outro'",
        "delete from customers",
        "insert into products (company_id, code, kind, description, unit)
            select id, 'P9', 'S', '', '' from companies",
        "update products set unit = 'dia'",
        "delete from products",
        "insert into series (company_id, kind, code, validation_code)
            select id, 'FT', 'Z', 'ZZZZZZZZ' from companies",
        "update series set closed_at = now()",
        "insert into drafts (company_id, series_id) select company_id, id from series",
        "update drafts set date = null",
        "delete from drafts",
        "insert into draft_lines (company_id, draft_id, line_number)
            select company_id, id, 9 from drafts",
        "update draft_lines set quantity = 9",
        "delete from draft_lines",
    ] {
        let error = company.run(&mut it.app, change).await.unwrap_err();
        assert_eq!(common::message(error), only_reads, "{change}");
    }
    // Without the rest of the application.
    let forged = Document {
        id: draft,
        user_code: "contas".into(),
        number: 2,
        document_number: "FT A/2".into(),
        atcud: "AAAAAAAA-2".into(),
        ..document
    };
    let error = company
        .run(&mut it.app, &common::saving(&forged, 0, &it.signing))
        .await;
    assert_eq!(common::message(error.unwrap_err()), only_reads);

    // Nor who is in the company.
    let pool = it.server.pool(APP).await;
    let access = Access::new(pool, SessionLimits::default()).await.unwrap();
    let ana = it.company.user;
    let person = Invitation {
        user_code: "outro",
        name: "Outro",
        role: Role::Admin,
    };
    for result in [
        access.invite(company.id, &reader, person).await.map(drop),
        access
            .offer_recovery(company.id, &reader, ana)
            .await
            .map(drop),
        access.remove_member(company.id, &reader, ana, 1).await,
        access
            .change_member(company.id, &reader, ana, 1, "Ana", Role::Reader)
            .await
            .map(drop),
    ] {
        assert!(matches!(result, Err(AccessError::NotAllowed)), "{result:?}");
    }
    let companies = access.companies(&reader).await.unwrap();
    assert_eq!(companies[0].role, Role::Reader);
    // Nothing changed for the others.
    let seen = seen.fingerprint();
    let request = it.company.request(draft, &seen);
    assert_eq!(it.issuer.issue(request).await.unwrap().document.number, 2);
}

/// If the chain is broken, there is no file at all (Decreto-Lei n.º 28/2019, article 11(2)(c)).
#[tokio::test]
async fn a_changed_document_stops_the_export() {
    let mut it = setup().await;
    issue(&mut it, "2026-01-01", "").await;
    issue(&mut it, "2026-02-01", "").await;
    let (_, before) = export(&it, month(2)).await.unwrap();
    // It isn't even in the month that is exported.
    it.tamper("update documents set customer_name = 'Outro' where number = 1")
        .await;
    let result = export(&it, month(2)).await;
    assert!(matches!(result, Err(IssueError::Stopped)));
    assert!(it.is_stopped().await);
    // Also once it's repaired, until someone closes it with a report.
    let repair = "update documents set customer_name = (select customer_name from documents where number = 2)
        where number = 1";
    it.tamper(repair).await;
    let result = export(&it, month(2)).await;
    assert!(matches!(result, Err(IssueError::Stopped)));
    // It isn't even tried.
    let request = ExportRequest {
        company: it.company.id,
        session: &it.company.chefe,
        period: YEAR,
        path: &folder(&it).join("nowhere/saft.xml"),
    };
    let result = it.issuer.export_saft(request).await;
    assert!(matches!(result, Err(IssueError::Stopped)));
    // The one from before is still whole.
    assert_eq!(files(&it), ["saft.xml"]);
    let kept = windows_1252(&fs::read(folder(&it).join("saft.xml")).unwrap());
    assert!(kept == before);

    let mut owner = it.server.connect(OWNER).await;
    let close = "update integrity_failures set closed_at = now(), report = 'Relatório'";
    it.company.run(&mut owner, close).await.unwrap();
    assert!(export(&it, month(2)).await.is_ok());
}

/// A code like the ones that files give would stop every file with both customers, and neither the
/// documents nor the code can change later. Before that, it can.
#[tokio::test]
async fn a_customer_cannot_have_the_code_of_another_in_the_file() {
    let mut it = setup().await;
    let customer = "insert into customers (company_id, id, code, name, address, city, postal_code,
                country)
            select id, id, 'C2', 'Sem NIF', 'Rua Um', 'Porto', '4000-001', 'PT' from companies;
        update drafts set customer_id = company_id";
    let document = issue(&mut it, "2026-01-01", customer).await;
    let (_, text) = export(&it, YEAR).await.unwrap();
    let id = customer_of(&text, &document)[0];
    let draft = it.company.draft(&mut it.app).await;
    let date = "update drafts set date = '2026-01-01'";
    it.company.run(&mut it.app, date).await.unwrap();
    for nif in ["'599999993'", "null"] {
        let taken = format!("update customers set code = '{id}', nif = {nif} where code <> 'C2'");
        it.company.run(&mut it.app, &taken).await.unwrap();
        let result = it.try_issue(draft).await;
        assert!(matches!(
            result,
            Err(IssueError::Invalid(SaftError::InvalidField("CustomerID")))
        ));
    }
    let almost = format!(
        "update customers set code = '{}' where code <> 'C2'",
        &id[..18]
    );
    it.company.run(&mut it.app, &almost).await.unwrap();
    it.try_issue(draft).await.unwrap();
    assert_eq!(export(&it, YEAR).await.unwrap().0.documents, 2);
}

/// An incomplete file never looks complete, and doesn't stay behind.
#[tokio::test]
async fn a_failure_half_way_leaves_nothing() {
    let mut it = setup().await;
    issue(&mut it, "2026-01-01", "").await;
    // It only shows once the file is being written.
    let mistake = Producer {
        postal_code: "1000-001 Lisboa".into(),
        ..producer()
    };
    let keys = Keys::from([(1, it.signing.key())]);
    let pool = it.server.pool(APP).await;
    let issuer = Issuer::new(pool, keys, it.signing.program(), mistake);
    it.issuer = Arc::new(issuer.await.unwrap());
    let result = export(&it, YEAR).await;
    assert!(matches!(
        result,
        Err(IssueError::Invalid(SaftError::InvalidField("PostalCode")))
    ));
    assert_eq!(files(&it), Vec::<String>::new());
    let log = "select count(*) from audit_log where action = 'exported SAF-T'";
    assert_eq!(it.company.get::<i64>(&mut it.app, log).await, 0);
}

/// The documents are from a version that had one.
#[tokio::test]
async fn a_version_without_a_producer_has_no_file() {
    let mut it = setup().await;
    issue(&mut it, "2026-01-01", "").await;
    let nobody = Producer {
        nif: String::new(),
        name: String::new(),
        address: String::new(),
        city: String::new(),
        postal_code: String::new(),
    };
    let keys = Keys::from([(1, it.signing.key())]);
    let pool = it.server.pool(APP).await;
    let issuer = Issuer::new(pool, keys, it.signing.program(), nobody);
    let issuer = Arc::new(issuer.await.unwrap());
    let with_producer = std::mem::replace(&mut it.issuer, issuer);
    let result = export(&it, YEAR).await;
    assert!(matches!(result, Err(IssueError::NoProducer)), "{result:?}");
    it.issuer = with_producer;
    assert!(export(&it, YEAR).await.is_ok());
}

#[tokio::test]
async fn a_file_that_cannot_be_written_is_an_error() {
    let mut it = setup().await;
    issue(&mut it, "2026-01-01", "").await;
    let request = |path| ExportRequest {
        company: it.company.id,
        session: &it.company.chefe,
        period: YEAR,
        path,
    };
    let nowhere = folder(&it).join("nowhere/saft.xml");
    let result = it.issuer.export_saft(request(&nowhere)).await;
    assert!(matches!(result, Err(IssueError::File(_))));
    // The name is taken by a folder, which only shows at the end.
    let taken = folder(&it).join("saft.xml");
    fs::create_dir(&taken).unwrap();
    let result = it.issuer.export_saft(request(&taken)).await;
    assert!(matches!(result, Err(IssueError::File(_))));
    assert_eq!(files(&it), ["saft.xml"]);
}

/// Exporting twice gives the same, except for the day in which it was made.
#[tokio::test]
async fn every_export_is_in_the_log() {
    let mut it = setup().await;
    issue(&mut it, "2026-01-01", "").await;
    let (first, before) = export(&it, month(1)).await.unwrap();
    issue(&mut it, "2026-02-01", "").await;
    let (second, after) = export(&it, month(1)).await.unwrap();
    assert_eq!(first, second);
    let without_day = |text: &str| {
        let day = format!("<DateCreated>{}<", all(text, "DateCreated")[0]);
        text.replace(&day, "")
    };
    assert!(without_day(&before) == without_day(&after));
    let log = "select count(*) from audit_log
        where action = 'exported SAF-T' and user_code = 'chefe' and details =
            '{\"start_date\": \"2026-01-01\", \"end_date\": \"2026-01-31\", \"documents\": 1, \"receipts\": 0}'";
    assert_eq!(it.company.get::<i64>(&mut it.app, log).await, 2);
    // It has everything about the customers.
    let file = fs::metadata(folder(&it).join("saft.xml")).unwrap();
    assert_eq!(file.permissions().mode() & 0o777, 0o600);
}

/// AT, frequently asked question 2763. What was exported before doesn't change what comes next.
#[tokio::test]
async fn a_document_cancelled_after_it_was_exported() {
    let mut it = setup().await;
    let document = issue(&mut it, "2026-01-01", "").await;
    let (_, text) = export(&it, month(1)).await.unwrap();
    assert_eq!(all(&text, "InvoiceStatus"), ["N"]);
    assert_eq!(all(&text, "TotalCredit"), ["105.015"]);
    let cancellation = it.company.cancel(&it.issuer, document.id, "Engano");
    let cancellation = cancellation.await.unwrap();
    let (_, text) = export(&it, month(1)).await.unwrap();
    assert_eq!(all(&text, "InvoiceStatus"), ["A"]);
    assert_eq!(
        all(&text, "InvoiceStatusDate"),
        [cancellation.system_entry_date]
    );
    assert_eq!(all(&text, "TotalCredit"), ["0.00"]);
    assert_eq!(all(&text, "NumberOfEntries"), ["1"]);
}

/// Issues a receipt on this date, for these amounts of these documents. What was paid and what was withheld are
/// `TB 10.00` or `IRS 25.00`.
async fn receive(
    it: &Setup,
    series: Uuid,
    date: &str,
    lines: &[(&Document, &str)],
    money: &[&str],
) -> Receipt {
    let money = money.iter().map(|it| it.split_once(' ').unwrap());
    let (withheld, paid): (Vec<_>, Vec<_>) = money.partition(|(kind, _)| *kind == "IRS");
    let number = |text: &str| open_fatura_motor::parse_decimal(text).unwrap();
    // What was withheld is of the first one.
    let kept = |id| withheld.iter().filter(move |_| id == lines[0].0.id);
    let line = |(document, amount): &(&Document, &str)| {
        let kept: open_fatura_motor::Decimal = kept(document.id).map(|it| number(it.1)).sum();
        ReceiptContentLine {
            document_id: document.id,
            received: (number(amount) - kept).to_string(),
        }
    };
    let payment = |(mechanism, amount): (&str, &str)| ReceiptContentPayment {
        mechanism: mechanism.into(),
        amount: Some(amount.into()),
        // Nobody received it yet on a date ahead.
        date: lines[0].0.date.clone(),
    };
    let withholding = |(kind, amount): &(&str, &str)| ReceiptWithholding {
        document_id: lines[0].0.id,
        kind: (*kind).into(),
        description: "Artigo 101.º do CIRS".into(),
        amount: (*amount).into(),
    };
    let content = ReceiptContent {
        series_id: series,
        date: Some(date.into()),
        lines: lines.iter().map(line).collect(),
        payments: paid.into_iter().map(payment).collect(),
        withholdings: withheld.iter().map(withholding).collect(),
        waives_withholding: false,
    };
    let request = ReceiptRequest {
        company: it.company.id,
        session: &it.company.ana,
        receipt: Uuid::now_v7(),
        content: &content,
        seen: None,
        confirmed: &[
            ReceiptWarning::RepeatedReceipt,
            ReceiptWarning::ClockBehind,
            ReceiptWarning::FutureDate,
        ],
    };
    it.issuer.issue_as_seen(request).await.unwrap().receipt
}

async fn cancel_receipt(it: &Setup, receipt: &Receipt) {
    let request = CancelReceiptRequest {
        company: it.company.id,
        session: &it.company.chefe,
        receipt: receipt.id,
        reason: "Valor errado",
        original_printed: false,
        original_recovered: false,
        confirmed: &[],
    };
    it.issuer.cancel_receipt(request).await.unwrap();
}

/// What this element has inside each of the ones around it.
fn inside<'a>(text: &'a str, around: &str, name: &str) -> Vec<Vec<&'a str>> {
    let around = all(text, around).into_iter();
    around.map(|it| all(it, name)).collect()
}

/// Portaria n.º 302/2016, annex I, 4.4, and AT, frequently asked questions 2791, 2794 and 2795.
#[tokio::test]
async fn the_file_has_the_receipts() {
    let mut it = setup().await;
    let series = it.company.add_series(&mut it.app, "RG", "R").await;
    let first = issue(&mut it, "2026-01-10", "").await;
    let second = issue(&mut it, "2026-01-11", "").await;
    let lines = [(&first, "10.00"), (&second, "20.50")];
    receive(&it, series, "2026-01-12", &lines, &["TB 30.50"]).await;
    let lines = [(&first, "5.00")];
    let cancelled = receive(&it, series, "2026-01-13", &lines, &["NU 5.00"]).await;
    cancel_receipt(&it, &cancelled).await;
    let lines = [(&second, "7.00")];
    let money = ["MB 1.00", "NU 4.00", "IRS 2.00"];
    receive(&it, series, "2026-01-14", &lines, &money).await;

    let (export, text) = export(&it, month(1)).await.unwrap();
    assert_eq!((export.documents, export.receipts), (2, 3));
    let [table] = all(&text, "Payments")[..] else {
        panic!("{text}");
    };
    assert_eq!(all(table, "NumberOfEntries"), ["3"]);
    assert_eq!(all(table, "TotalDebit"), ["0.00"]);
    // Without the cancelled one.
    assert_eq!(all(table, "TotalCredit"), ["37.50"]);
    assert_eq!(all(table, "PaymentRefNo"), ["RG R/1", "RG R/2", "RG R/3"]);
    assert_eq!(all(table, "PaymentType"), ["RG"; 3]);
    assert_eq!(all(table, "PaymentStatus"), ["N", "A", "N"]);
    assert_eq!(all(table, "Reason"), ["Valor errado"]);
    assert_eq!(
        all(table, "OriginatingON"),
        ["FT A/1", "FT A/2", "FT A/1", "FT A/2"]
    );
    assert_eq!(
        all(table, "CreditAmount"),
        ["10.00", "20.50", "5.00", "7.00"]
    );
    assert_eq!(all(table, "TaxPayable"), ["0.00"; 3]);
    assert_eq!(all(table, "GrossTotal"), ["30.50", "5.00", "7.00"]);
    assert_eq!(
        inside(table, "Payment", "PaymentAmount"),
        [vec!["30.50"], vec!["5.00"], vec!["1.00", "4.00"]]
    );
    assert_eq!(all(table, "WithholdingTaxAmount"), ["2.00"]);
    // One customer, who is also the one of the invoices.
    assert_eq!(all(&text, "Customer").len(), 1);
}

/// The file has the tax, the law and the amount of what was withheld, and not of which invoice (Portaria n.º 302/2016,
/// annex I, 4.4.4.16). Two of the same law are one.
#[tokio::test]
async fn the_file_adds_up_what_each_law_withheld() {
    let mut it = setup().await;
    let series = it.company.add_series(&mut it.app, "RG", "R").await;
    let first = issue(&mut it, "2026-01-10", "").await;
    let second = issue(&mut it, "2026-01-11", "").await;
    let withheld = [
        (&first, "IRS", "Lei 1", "2.00"),
        (&second, "IRS", "Lei 1", "3.50"),
        (&second, "IRS", "Lei 2", "1.00"),
        (&second, "IRC", "Lei 1", "4.00"),
    ];
    let withheld = withheld.map(|(invoice, kind, law, amount)| ReceiptWithholding {
        document_id: invoice.id,
        kind: kind.into(),
        description: law.into(),
        amount: amount.into(),
    });
    let line = |invoice: &Document| ReceiptContentLine {
        document_id: invoice.id,
        received: "10".into(),
    };
    let content = ReceiptContent {
        series_id: series,
        date: Some("2026-02-01".into()),
        lines: vec![line(&first), line(&second)],
        payments: vec![ReceiptContentPayment {
            mechanism: "TB".into(),
            amount: Some("20".into()),
            date: "2026-02-01".into(),
        }],
        withholdings: withheld.into(),
        waives_withholding: false,
    };
    let request = ReceiptRequest {
        company: it.company.id,
        session: &it.company.ana,
        receipt: Uuid::now_v7(),
        content: &content,
        seen: None,
        confirmed: &[ReceiptWarning::ClockBehind],
    };
    it.issuer.issue_as_seen(request).await.unwrap();
    let (_, text) = export(&it, month(2)).await.unwrap();
    let table = all(&text, "Payments")[0];
    assert_eq!(all(table, "CreditAmount"), ["12.00", "18.50"]);
    assert_eq!(all(table, "GrossTotal"), ["30.50"]);
    assert_eq!(all(table, "WithholdingTaxType"), ["IRS", "IRS", "IRC"]);
    assert_eq!(
        all(table, "WithholdingTaxDescription"),
        ["Lei 1", "Lei 2", "Lei 1"]
    );
    assert_eq!(all(table, "WithholdingTaxAmount"), ["5.50", "1.00", "4.00"]);
}

/// What was received goes in the invoice too, whenever the database knows it and only then, even if it was later
/// (AT, frequently asked question 2783).
#[tokio::test]
async fn an_invoice_says_how_it_was_paid() {
    let mut it = setup().await;
    let series = it.company.add_series(&mut it.app, "RG", "R").await;
    let first = issue(&mut it, "2026-01-10", "").await;
    let second = issue(&mut it, "2026-01-11", "").await;
    let paid = |text: &str| {
        let invoices = all(all(text, "SalesInvoices")[0], "Invoice");
        ["PaymentMechanism", "PaymentAmount", "WithholdingTax"]
            .map(|name| [0, 1].map(|place| all(invoices[place], name).join(" ")))
    };
    let (_, text) = export(&it, month(1)).await.unwrap();
    assert_eq!(paid(&text), [["", ""]; 3]);

    // All of it is for the only document that the receipt has.
    let lines = [(&first, "10.00")];
    receive(
        &it,
        series,
        "2026-02-01",
        &lines,
        &["MB 3.00", "NU 5.00", "IRS 2.00"],
    )
    .await;
    // It was all paid in the same way, also when it came twice.
    let lines = [(&first, "1.00"), (&second, "2.00")];
    receive(&it, series, "2026-02-02", &lines, &["TB 3.00"]).await;
    receive(&it, series, "2026-02-02", &lines, &["NU 2.50", "NU 0.50"]).await;
    // Nobody knows which money was for each one.
    receive(&it, series, "2026-02-03", &lines, &["TB 1.50", "NU 1.50"]).await;
    // What the customer kept of the first one didn't come in, and once it was all of it.
    let money = ["CD 2.30", "IRS 0.50", "IRS 0.20"];
    receive(&it, series, "2026-02-04", &lines, &money).await;
    receive(&it, series, "2026-02-04", &lines, &["CC 2.00", "IRS 1.00"]).await;
    // Neither did all of it here, but nobody knows how the rest did.
    let money = ["TB 1.00", "NU 1.50", "IRS 0.50"];
    receive(&it, series, "2026-02-04", &lines, &money).await;
    // This one doesn't count.
    let lines = [(&second, "9.00")];
    let cancelled = receive(&it, series, "2026-02-05", &lines, &["CH 9.00"]).await;
    cancel_receipt(&it, &cancelled).await;

    let (export, text) = export(&it, month(1)).await.unwrap();
    assert_eq!(export.receipts, 0);
    assert_eq!(all(&text, "Payments").len(), 0);
    let expected = [
        ["MB NU TB NU CD", "TB NU CD CC"],
        ["3.00 5.00 1.00 1.00 0.30", "2.00 2.00 2.00 2.00"],
        // It isn't in its QR code either.
        ["", ""],
    ];
    assert_eq!(paid(&text), expected);
}

/// Someone may export the same month again. This is what the file had before it could say what was withheld of each
/// document. The names of the fields aren't here, because the official schema already checks them.
#[tokio::test]
async fn a_receipt_without_tax_is_in_the_file_as_it_always_was() {
    let mut it = setup().await;
    let series = it.company.add_series(&mut it.app, "RG", "R").await;
    let first = issue(&mut it, "2026-01-10", "").await;
    let second = issue(&mut it, "2026-01-11", "").await;
    let lines = [(&first, "10.00"), (&second, "20.50")];
    let receipt = receive(&it, series, "2026-01-12", &lines, &["TB 30.50"]).await;
    let (_, text) = export(&it, month(1)).await.unwrap();
    let values = |text: &str| {
        let values = text.split('<').filter_map(|it| it.split_once('>'));
        let values = values.map(|(_, value)| value.trim());
        let values: Vec<_> = values.filter(|it| !it.is_empty()).collect();
        values.join(" ")
    };
    let invoices = all(all(&text, "SalesInvoices")[0], "Payment");
    assert_eq!(
        invoices.into_iter().map(values).collect::<Vec<_>>(),
        ["TB 10.00 2026-01-10", "TB 20.50 2026-01-10"]
    );
    let (time, customer) = (&receipt.system_entry_date, all(&text, "CustomerID")[0]);
    let expected = [
        "1 0.00 30.50",
        &format!("RG R/1 RGR000000-1 2026-01-12 RG N {time} ana P"),
        "TB 30.50 2026-01-10",
        &format!("ana {time} {customer}"),
        "1 FT A/1 2026-01-10 10.00",
        "2 FT A/2 2026-01-11 20.50",
        "0.00 30.50 30.50",
    ];
    assert_eq!(values(all(&text, "Payments")[0]), expected.join(" "));
}

/// The invoice is of the month before (4.4.4.14.2.1). The customer still has to be in the file (2747).
#[tokio::test]
async fn a_month_can_have_only_receipts() {
    let mut it = setup().await;
    let series = it.company.add_series(&mut it.app, "RG", "R").await;
    let invoice = issue(&mut it, "2026-01-10", "").await;
    let lines = [(&invoice, "10.00")];
    receive(&it, series, "2026-02-01", &lines, &["TB 10.00"]).await;
    let (export, text) = export(&it, month(2)).await.unwrap();
    assert_eq!((export.documents, export.receipts), (0, 1));
    assert_eq!(all(&text, "NumberOfEntries"), ["0", "1"]);
    let customer = all(&text, "Customer")[0];
    let id = all(customer, "CustomerID")[0];
    assert_eq!(all(all(&text, "Payments")[0], "CustomerID"), [id]);
    assert_eq!(all(&text, "Product").len(), 0);
}

/// Each identification without a NIF is another customer (2753), also in the receipts.
#[tokio::test]
async fn a_receipt_has_the_customer_of_its_invoice() {
    let mut it = setup().await;
    let series = it.company.add_series(&mut it.app, "RG", "R").await;
    let without_nif = "update customers set nif = null, name = 'Ana'";
    let first = issue(&mut it, "2026-01-10", without_nif).await;
    let moved = "update customers set address = 'Outra rua'";
    let second = issue(&mut it, "2026-01-11", moved).await;
    for invoice in [&first, &second] {
        let lines = [(invoice, "1.00")];
        receive(&it, series, "2026-02-01", &lines, &["NU 1.00"]).await;
    }
    let (_, text) = export(&it, YEAR).await.unwrap();
    let invoices = all(all(&text, "SalesInvoices")[0], "CustomerID");
    assert_eq!(all(all(&text, "Payments")[0], "CustomerID"), invoices);
    assert_ne!(invoices[0], invoices[1]);
    assert_eq!(all(all(&text, "MasterFiles")[0], "CustomerID").len(), 2);
}

/// What is saved last can be of an older invoice, which has the old address.
#[tokio::test]
async fn a_receipt_or_a_note_does_not_bring_back_the_old_address() {
    let mut it = setup().await;
    let company = it.company.clone();
    let series = company.add_series(&mut it.app, "RG", "R").await;
    let first = issue(
        &mut it,
        "2026-01-10",
        "update customers set address = 'Rua Velha'",
    )
    .await;
    let second = issue(
        &mut it,
        "2026-01-11",
        "update customers set address = 'Rua Nova'",
    )
    .await;
    let lines = [(1, "1", "1.00")];
    for (kind, date) in [("ND", "2026-01-12"), ("NC", "2026-03-02")] {
        let notes = company.add_series(&mut it.app, kind, "C").await;
        if kind == "NC" {
            let note = company.note(&mut it.app, notes, second.id, &lines).await;
            issue_draft(&mut it, note, date, "").await;
        }
        let note = company.note(&mut it.app, notes, first.id, &lines).await;
        let note = issue_draft(&mut it, note, date, "").await;
        if kind == "ND" {
            // Its invoice is still the old one. The receipt of the other was only for a wrong amount.
            let lines = [(&second, "1.00")];
            let receipt = receive(&it, series, "2026-02-02", &lines, &["NU 1.00"]).await;
            cancel_receipt(&it, &receipt).await;
            for old in [&first, &note] {
                receive(&it, series, "2026-02-03", &[(old, "1.00")], &["NU 1.00"]).await;
            }
        }
    }
    let address = async |it: &Setup, period| {
        let (_, text) = export(it, period).await.unwrap();
        let [customer] = all(&text, "Customer")[..] else {
            panic!("{text}");
        };
        all(customer, "AddressDetail")[0].to_string()
    };
    for only in [month(2), month(3)] {
        assert_eq!(address(&it, only).await, "Rua Nova", "{only:?}");
    }
    // Cancelled because the address was wrong, so the other one is right. That month still has its receipt.
    let note = "select id::text from documents where document_number = 'NC C/1'";
    let note: String = it.company.get(&mut it.app, note).await;
    for id in [note.parse().unwrap(), second.id] {
        let cancelled = company.cancel(&it.issuer, id, "Morada errada").await;
        cancelled.unwrap();
    }
    for only in [month(2), month(3)] {
        assert_eq!(address(&it, only).await, "Rua Velha", "{only:?}");
    }
}

/// The receipt has the customer of its last invoice. If that one was cancelled, the others still say where the
/// customer is.
#[tokio::test]
async fn a_cancelled_receipt_still_has_its_other_invoices() {
    let mut it = setup().await;
    let company = it.company.clone();
    let series = company.add_series(&mut it.app, "RG", "R").await;
    let mut invoices = Vec::new();
    for (nif, address) in [
        ("null", "Rua Sem NIF"),
        ("'599999993'", "Rua Velha"),
        ("'599999993'", "Rua Nova"),
        ("'599999993'", "Rua Errada"),
    ] {
        let change = format!("update customers set nif = {nif}, address = '{address}'");
        invoices.push(issue(&mut it, "2026-01-10", &change).await);
    }
    let [without_nif, old, new, wrong] = &invoices[..] else {
        unreachable!()
    };
    receive(&it, series, "2026-02-01", &[(old, "1.00")], &["NU 1.00"]).await;
    let lines = [(without_nif, "1.00"), (new, "1.00"), (wrong, "1.00")];
    let receipt = receive(&it, series, "2026-02-01", &lines, &["NU 3.00"]).await;
    let address = async |it: &Setup| {
        let (_, text) = export(it, month(2)).await.unwrap();
        let [customer] = all(&text, "Customer")[..] else {
            panic!("{text}");
        };
        all(customer, "AddressDetail")[0].to_string()
    };
    assert_eq!(address(&it).await, "Rua Errada");
    cancel_receipt(&it, &receipt).await;
    let cancelled = company.cancel(&it.issuer, wrong.id, "Morada errada").await;
    cancelled.unwrap();
    assert_eq!(address(&it).await, "Rua Nova");
}

/// Without a NIF, another address is another customer (2753), and only the one of the receipt is in the file.
#[tokio::test]
async fn a_receipt_without_a_nif_has_one_customer() {
    let mut it = setup().await;
    let series = it.company.add_series(&mut it.app, "RG", "R").await;
    let without_nif = "update customers set nif = null, name = 'Ana'";
    let first = issue(&mut it, "2026-01-10", without_nif).await;
    let moved = "update customers set address = 'Outra rua'";
    let second = issue(&mut it, "2026-01-11", moved).await;
    let lines = [(&first, "1.00"), (&second, "1.00")];
    receive(&it, series, "2026-02-01", &lines, &["NU 2.00"]).await;
    let (_, text) = export(&it, month(2)).await.unwrap();
    let [customer] = all(&text, "Customer")[..] else {
        panic!("{text}");
    };
    assert_eq!(all(customer, "AddressDetail"), ["Outra rua"]);
}

/// With the clock ahead, the invoice from before the NIF looks later than the one that the receipt has the customer of.
#[tokio::test]
async fn a_clock_that_was_ahead_does_not_bring_back_the_old_address() {
    let mut it = setup().await;
    let company = it.company.clone();
    let series = company.add_series(&mut it.app, "RG", "R").await;
    let customer = |nif: &str, address: &str| {
        format!("update customers set nif = {nif}, address = '{address}'")
    };
    company
        .run(&mut it.app, &customer("null", "Rua Velha"))
        .await
        .unwrap();
    let draft = company.draft_in(&mut it.app, 1).await;
    let mut ahead = issue_draft(&mut it, draft, "2026-01-10", "").await;
    let mut invoices = Vec::new();
    for address in ["Rua Velha", "Rua Nova"] {
        let change = customer("'599999993'", address);
        invoices.push(issue(&mut it, "2026-01-11", &change).await);
    }
    ahead.saved_at += 3600;
    for (table, column, id) in [
        ("documents", "saved_at", ahead.id),
        ("series", "last_saved_at", ahead.series_id),
    ] {
        let later =
            format!("update {table} set {column} = {column} + interval '1 hour' where id = '{id}'");
        it.tamper(&later).await;
    }
    it.replace(&mut ahead).await;
    let lines = [(&ahead, "1.00"), (&invoices[0], "1.00")];
    receive(&it, series, "2026-02-01", &lines, &["NU 2.00"]).await;
    let lines = [(&invoices[1], "1.00")];
    receive(&it, series, "2026-02-01", &lines, &["NU 1.00"]).await;
    let (_, text) = export(&it, month(2)).await.unwrap();
    let customer = all(&text, "Customer")[0];
    assert_eq!(all(customer, "AddressDetail"), ["Rua Nova"]);
}

/// Someone confirmed the date, and there is nothing else that late.
#[tokio::test]
async fn a_receipt_with_a_date_ahead_is_in_the_file() {
    let mut it = setup().await;
    let series = it.company.add_series(&mut it.app, "RG", "R").await;
    let year = "select extract(year from now() at time zone 'Europe/Lisbon')::int";
    let year: i32 = it.company.get(&mut it.app, year).await;
    let invoice = it.issue().await;
    let last = format!("{year}-12-31");
    for date in [&invoice.date, &last] {
        receive(&it, series, date, &[(&invoice, "1.00")], &["TB 1.00"]).await;
    }
    let period = Period::Year(year.try_into().unwrap());
    let (export, text) = export(&it, period).await.unwrap();
    assert_eq!((export.receipts, export.end_date), (2, last));
    assert_eq!(all(&text, "PaymentRefNo"), ["RG R/1", "RG R/2"]);
}

/// The problems the official schema finds in a file, XSD 1.1 assertions included.
fn problems(file: &[u8]) -> Vec<String> {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../.cache/at/saft-schema.xsd");
    let schema = std::fs::read(path).expect("run scripts/fetch-official-files.sh first");
    let schema = windows_1252(&schema).replacen("Windows-1252", "UTF-8", 1);
    let schema = SchemaSetBuilder::xsd11()
        .add_source(&schema, "saft.xsd")
        .and_then(|builder| builder.compile())
        .unwrap()
        .into_schema_set();
    let xml = windows_1252(file).replacen("Windows-1252", "UTF-8", 1);
    let flags = ValidationFlags::default() | ValidationFlags::PROCESS_ASSERTIONS;
    let validator = SchemaValidator::new(&schema, flags);
    let (mut errors, mut warnings) = (Vec::new(), Vec::new());
    let mut run = validator.start_run(CollectingValidationSink {
        errors: &mut errors,
        warnings: &mut warnings,
    });
    let outcome = drive_quick_xml(xml.as_bytes(), &mut run, &schema);
    drop(run);
    let mut problems: Vec<String> = errors.iter().map(ToString::to_string).collect();
    problems.extend(outcome.err().map(|error| error.to_string()));
    problems
}

/// Reads bytes in Windows-1252. The five bytes it leaves undefined don't come up.
fn windows_1252(bytes: &[u8]) -> String {
    const SPECIAL: &str = "€\u{81}‚ƒ„…†‡ˆ‰Š‹Œ\u{8d}Ž\u{8f}\u{90}‘’“”•–—˜™š›œ\u{9d}žŸ";
    let special: Vec<char> = SPECIAL.chars().collect();
    bytes
        .iter()
        .map(|&byte| match byte {
            0x80..=0x9f => special[usize::from(byte - 0x80)],
            _ => char::from(byte),
        })
        .collect()
}

/// Invoices of March and of February that a copy lost, in the order in which someone found them. Whatever is about them
/// has the number that the customer knows (Despacho n.º 8632/2014, 2.5.7).
#[tokio::test]
async fn a_month_has_its_recovered_invoices() {
    let mut it = setup().await;
    let series = series_to_recover(&it).await;
    let mut recovered = Vec::new();
    for (number, date) in [(7, "2025-03-30"), (5, "2025-02-27"), (6, "2025-03-10")] {
        recovered.push(recover(&mut it, series, number, date).await);
    }
    let notes = it.company.add_series(&mut it.app, "NC", "N").await;
    let first = recovered[0].id;
    let note = it
        .company
        .note(&mut it.app, notes, first, &[(1, "1", "10.01")]);
    let note = note.await;
    let note = issue_draft(&mut it, note, "2025-03-31", "").await;

    let receipts = it.company.add_series(&mut it.app, "RG", "G").await;
    let paid = [(&recovered[2], "50")];
    let receipt = receive(&it, receipts, "2025-03-31", &paid, &["TB 50"]).await;

    let march = Period::Month {
        year: 2025,
        month: 3,
    };
    let (_, xml) = export(&it, march).await.unwrap();
    assert_eq!(all(&xml, "InvoiceNo"), ["FT R/1", "FT R/3", "NC N/1"]);
    assert_eq!(all(&xml, "SourceBilling"), ["M", "M", "P"]);
    let references = all(&xml, "Reference");
    assert!(
        !references.is_empty() && references.iter().all(|it| *it == "FT Z/7"),
        "{references:?}"
    );
    assert_eq!(all(&xml, "OriginatingON"), ["FT Z/6"]);
    let february = Period::Month {
        year: 2025,
        month: 2,
    };
    let (_, xml) = export(&it, february).await.unwrap();
    assert_eq!(all(&xml, "InvoiceNo"), ["FT R/2"]);
    let (_, xml) = export(&it, Period::Year(2025)).await.unwrap();
    assert_eq!(all(&xml, "InvoiceNo").len(), 4);

    // On paper, each of these needs words that nothing writes yet. There is no program here to draw them, so whoever gets
    // that far hears something else.
    let program = PrintingProgram::new(it.server.folder().join("nothing"));
    let kept = it.issue().await;
    let of = |document| PrintRequest {
        company: it.company.id,
        session: &it.company.ana,
        document,
    };
    for (document, is_recovered) in [(recovered[0].id, true), (note.id, true), (kept.id, false)] {
        let refused = it.issuer.print(&program, of(document)).await.unwrap_err();
        let why = matches!(refused, IssueError::Original(OriginalError::CannotPrint));
        assert_eq!(why, is_recovered, "{refused:?}");
    }
    let refused = it
        .issuer
        .print_receipt(&program, of(receipt.id))
        .await
        .unwrap_err();
    let why = matches!(refused, IssueError::Original(OriginalError::CannotPrint));
    assert!(why, "{refused:?}");
}

/// After a copy was put back, of documents of 2025.
async fn series_to_recover(it: &Setup) -> Uuid {
    let mut admin = it.server.connect(ADMIN).await;
    let put_back = "insert into restorations (company_id, number, done_by, series)
        select id, 1, 'Quem gere', '[]' from companies";
    admin.execute(put_back).await.unwrap();
    let new = NewSeries {
        kind: "FT",
        code: "R",
        validation_code: None,
        cash_vat: false,
        recovers_year: Some(2025),
    };
    let mut owner = it.server.connect(OWNER).await;
    create_series(&mut owner, it.company.id, new).await.unwrap()
}

async fn recover(it: &mut Setup, series: Uuid, number: u32, date: &str) -> Document {
    recover_as(it, series, number, date, |_| {}).await
}

async fn recover_as(
    it: &mut Setup,
    series: Uuid,
    number: u32,
    date: &str,
    as_on_paper: impl FnOnce(&mut Original),
) -> Document {
    let draft = it.company.draft(&mut it.app).await;
    let change = format!("update drafts set date = '{date}', series_id = '{series}'");
    it.company.run(&mut it.app, &change).await.unwrap();
    let session = &it.company.chefe;
    let shown = it.issuer.draft(it.company.id, session, draft).await;
    let shown = shown.unwrap();
    let mut original = Original {
        issuer_nif: "599999993".into(),
        number: format!("FT Z/{number}"),
        atcud: format!("ABCD1234-{number}"),
        customer_nif: "599999993".into(),
        cash_vat: false,
        vat: "24.15".into(),
        gross: "129.17".into(),
        is_of_a_new_series: true,
        taxes: None,
    };
    as_on_paper(&mut original);
    let seen = shown.fingerprint();
    let issue = IssueRequest {
        session,
        ..it.company.request(draft, &seen)
    };
    let request = RecoverRequest {
        issue,
        original: &original,
    };
    it.issuer.recover(request).await.unwrap().document
}

/// The file has the last address that the customer had, and an old duplicate has an old one.
#[tokio::test]
async fn an_old_duplicate_does_not_move_the_customer() {
    let mut it = setup().await;
    let last = issue(
        &mut it,
        "2025-06-01",
        "update customers set address = 'Rua Nova'",
    )
    .await;
    let series = series_to_recover(&it).await;
    let before = "update customers set address = 'Rua Antiga'; update products set kind = 'P'";
    it.company.run(&mut it.app, before).await.unwrap();
    let old = recover(&mut it, series, 5, "2025-02-27").await;
    let (_, text) = export(&it, Period::Year(2025)).await.unwrap();
    for document in [&last, &old] {
        assert_eq!(customer_of(&text, document)[2], "Rua Nova");
    }
    // Nor the type of what it sold.
    assert_eq!(all(&text, "ProductType"), ["S"]);
}

/// The schema takes the totals of a duplicate that adds up to something else.
#[tokio::test]
async fn a_file_has_the_totals_of_the_duplicate() {
    let mut it = setup().await;
    let series = series_to_recover(&it).await;
    let old = |original: &mut Original| {
        (original.vat, original.gross) = ("24.16".into(), "129.18".into());
        original.taxes = Some(vec![DocumentTax {
            tax_region: "PT".into(),
            vat_category: "NOR".into(),
            vat_percent: "23".into(),
            base: "105.02".into(),
            vat: "24.16".into(),
        }]);
    };
    recover_as(&mut it, series, 5, "2025-02-27", old).await;
    let (_, text) = export(&it, Period::Year(2025)).await.unwrap();
    let of = |name| all(&text, name);
    assert_eq!(of("GrossTotal"), ["129.18"]);
    assert_eq!(
        (of("NetTotal"), of("TaxPayable")),
        (vec!["105.02"], vec!["24.16"])
    );
}

/// Its payments and what was withheld are its own, and they stay when it's cancelled: nothing changes in the file besides
/// the status (AT, frequently asked question 2798).
#[tokio::test]
async fn an_invoice_receipt_says_how_it_was_paid() {
    let mut it = setup().await;
    let series = it.company.add_series(&mut it.app, "FR", "R").await;
    let notes = it.company.add_series(&mut it.app, "NC", "N").await;
    let paid = |amount: &str| {
        format!(
            "update drafts set series_id = '{series}', waives_withholding = true;
             update draft_lines set tax_point_date = null;
             insert into draft_payments select company_id, id, 1, 'CC', {amount} from drafts;
             insert into draft_payments select company_id, id, 2, 'MB', 20 from drafts;
             insert into draft_withholdings
                 select company_id, id, n, 'IRS', law, 5 from drafts,
                     (values (1, 'Lei 1'), (2, 'Lei 2'), (3, 'Lei 1')) l(n, law)"
        )
    };
    // 129.17 with what was withheld.
    let sale = issue(&mut it, "2026-01-10", &paid("94.17")).await;
    let draft = it.company.draft(&mut it.app).await;
    let change = format!("update drafts set date = '2026-01-10'; {}", paid("94.17"));
    it.company.run(&mut it.app, &change).await.unwrap();
    let again = [open_fatura_servidor::DocumentWarning::RepeatedPayment];
    let wrong = it.try_issue_confirming(draft, &again).await.unwrap();
    let before = export(&it, month(1)).await.unwrap().1;
    it.company
        .cancel(&it.issuer, wrong.id, "Engano")
        .await
        .unwrap();
    let note = it
        .company
        .note(&mut it.app, notes, sale.id, &[(1, "1", "10.01")])
        .await;
    issue_draft(&mut it, note, "2026-01-11", "").await;

    let (_, text) = export(&it, month(1)).await.unwrap();
    let invoices = all(all(&text, "SalesInvoices")[0], "Invoice");
    assert_eq!(invoices.len(), 3);
    for invoice in &invoices[..2] {
        assert_eq!(all(invoice, "InvoiceType"), ["FR"]);
        assert_eq!(all(invoice, "PaymentMechanism"), ["CC", "MB"]);
        assert_eq!(all(invoice, "PaymentAmount"), ["94.17", "20.00"]);
        assert_eq!(all(invoice, "PaymentDate"), ["2026-01-10"; 2]);
        assert_eq!(
            all(invoice, "WithholdingTaxDescription"),
            ["Lei 1", "Lei 2"]
        );
        assert_eq!(all(invoice, "WithholdingTaxAmount"), ["10.00", "5.00"]);
        // What was withheld doesn't change it (Portaria n.º 302/2016, annex I, 4.1.4.20.3).
        assert_eq!(all(invoice, "GrossTotal"), ["129.17"]);
    }
    let statuses: Vec<_> = invoices
        .iter()
        .map(|it| all(it, "InvoiceStatus")[0])
        .collect();
    assert_eq!(statuses, ["N", "A", "N"]);
    // The cancelled one is as it was, without what says that it's cancelled.
    let of_before = all(all(&before, "SalesInvoices")[0], "Invoice")[1];
    let after = |invoice: &str| invoice[invoice.find("</DocumentStatus>").unwrap()..].to_string();
    assert_eq!(after(invoices[1]), after(of_before));
    // And it's out of the control totals.
    let credit = all(all(&text, "SalesInvoices")[0], "TotalCredit")[0];
    assert_eq!(credit, sale.net);
    // It has no receipt of its own.
    assert_eq!(all(&text, "Payments"), Vec::<&str>::new());
}

/// The file has what the program knows (Portaria n.º 302/2016, annex I, 1(d) and 2.2.10): the last address, also of whoever
/// doesn't accept documents there, and none after someone took it away.
#[tokio::test]
async fn a_customer_has_their_last_email() {
    let mut it = setup().await;
    for _ in 0..2 {
        issue(&mut it, "2026-01-01", "").await;
    }
    let (_, file) = export(&it, YEAR).await.unwrap();
    assert!(!file.contains("<Email>"));
    let mut last = None;
    for (address, answer) in [
        (Some("faturas@cliente.example"), Some(EmailAnswer::Word)),
        (Some("outro@cliente.example"), Some(EmailAnswer::Refused)),
        (None, None),
    ] {
        let content = EmailContent {
            email: address.map(Into::into),
            answer,
        };
        let (company, customer) = (it.company.id, it.company.customer);
        let ana = &it.company.ana;
        let saved = it
            .issuer
            .save_customer_email(company, ana, customer, last, &content);
        last = saved.await.unwrap().last.map(|it| it.revision);
        // It also goes through the official schema, where the order counts.
        let (_, file) = export(&it, YEAR).await.unwrap();
        let expected = address.map(|it| format!("<Email>{it}</Email>"));
        assert_eq!(file.matches("<Email>").count(), expected.iter().count());
        assert!(expected.is_none_or(|it| file.contains(&it)), "{file}");
        assert_eq!(file.matches("<Customer>").count(), 1);
    }
}
