// SPDX-License-Identifier: AGPL-3.0-or-later
//! Takes an issued document to the official SAF-T schema. Exporting comes later, but by then the
//! documents that exist can't change any more. Run `scripts/fetch-official-files.sh` first.
#![allow(clippy::unwrap_used)]

mod common;

use common::{APP, Company, Server, Signing, issuer};
use open_fatura_motor::saft::{
    Address, Customer, Header, Invoice, InvoiceLine, InvoiceStatus, InvoiceType, Product,
    ProductType, Reference, SaftWriter, SalesSummary, StatusChange, TaxTableEntry,
};
use open_fatura_motor::{ExemptionReason, Line, TaxRegion, VatCategory, parse_decimal, totals};
use open_fatura_servidor::{Cancellation, Document};
use xsd_schema::SchemaSetBuilder;
use xsd_schema::validation::{
    CollectingValidationSink, SchemaValidator, ValidationFlags, drive_quick_xml,
};

/// The oddest values that can be issued: the longest texts, characters that XML and Windows-1252
/// don't have, line breaks, many decimal places, other regions and lines without VAT.
const ODD: &str = "
    insert into series (company_id, kind, code, validation_code, cash_vat)
        select id, 'FT', 'CAIXA', 'CAIXA000', true from companies;
    update drafts set series_id = (select id from series where cash_vat);
    update customers set code = repeat('é', 30), nif = 'ESX-1234567/L', name = repeat('ł', 100),
        address = E'Rua <do> \"Exemplo\" & Filhos, 1\\n2.º Dto. ☕', city = repeat('ã', 50),
        postal_code = '1000-001 LISBOA', country = 'ES';
    update products set code = repeat('&', 60), kind = 'O', description = repeat('😀', 200),
        unit = 'm³';
    update draft_lines set description = E'😀 <&>\\t\\n' || repeat('ç', 190), quantity = 0.0000001,
        unit_price = 1234567.123456, discount_percent = 33.333, tax_region = 'PT-AC',
        vat_percent = 16, tax_point_date = '2000-01-01' where line_number = 1;
    update draft_lines set vat_category = 'ISE', vat_percent = 0, exemption_code = 'M45',
        quantity = 0 where line_number = 3;
    insert into draft_lines (company_id, draft_id, line_number, product_id, quantity, unit_price,
            discount_percent, vat_category, vat_percent, exemption_code)
        select company_id, draft_id, 32767, product_id, 1, 0.005, 100, 'NS', 0, 'M99'
        from draft_lines where line_number = 1";

#[tokio::test]
async fn the_oddest_document_fits_in_the_official_schema() {
    let server = Server::new().await;
    let signing = Signing::start(&server);
    let mut app = server.connect(APP).await;
    let company = Company::new(&mut app, 1).await;
    let draft = company.draft(&mut app).await;
    company.run(&mut app, ODD).await.unwrap();
    let issuer = issuer(&server, signing.key(), signing.program()).await;
    company.issue(&issuer, draft).await.unwrap();
    // As the export will find it, in the database.
    let document = company.issue(&issuer, draft).await.unwrap();
    assert_eq!(document.lines.len(), 3);
    assert_eq!(problems(&export(&document, None)), Vec::<String>::new());

    // A credit note over the same invoice, also with the oddest values.
    let sql = "insert into series (company_id, kind, code, validation_code, cash_vat)
                   select id, kind, 'CAIXA2', 'CAIXA2' || kind, true
                   from companies, unnest(array['NC', 'ND']) as kind";
    company.run(&mut app, sql).await.unwrap();
    let reason = format!("😀 <&>\t\n{}", "ł".repeat(43));
    for (kind, amount) in [("NC", "DebitAmount"), ("ND", "CreditAmount")] {
        let series = format!("select id from series where kind = '{kind}'");
        let series = company.get(&mut app, &series).await;
        let lines = [(1, "0.0000001", "1234567.123456"), (3, "1", "0.005")];
        let note = company.note(&mut app, series, draft, &lines).await;
        let odd = format!(
            "update draft_lines set description = E'😀 <&>\\t\\n' || repeat('ç', 190),
                 discount_percent = case when corrects_line = 1 then 33.333
                     when units_returned then 100 else 99.999 end;
             update drafts set correction_reason = '{reason}'"
        );
        company.run(&mut app, &odd).await.unwrap();
        let note = company.issue(&issuer, note).await.unwrap();
        let file = export(&note, None);
        assert_eq!(problems(&file), Vec::<String>::new(), "{kind}");
        let text = windows_1252(&file);
        assert_eq!(text.matches("<Reference>FT CAIXA/1</Reference>").count(), 2);
        assert_eq!(text.matches(&format!("<{amount}>")).count(), 2);
        company.cancel(&issuer, note.id, &reason).await.unwrap();
    }

    let cancellation = company.cancel(&issuer, draft, &reason).await.unwrap();
    let file = export(&document, Some(&cancellation));
    assert_eq!(problems(&file), Vec::<String>::new());
    let text = windows_1252(&file);
    assert!(text.contains("<InvoiceStatus>A</InvoiceStatus>"));
    assert!(text.contains("<TotalCredit>0.00</TotalCredit>"));
}

fn kind(document: &Document) -> InvoiceType {
    match &document.document_number[..2] {
        "NC" => InvoiceType::CreditNote,
        "ND" => InvoiceType::DebitNote,
        _ => InvoiceType::Invoice,
    }
}

fn export(document: &Document, cancellation: Option<&Cancellation>) -> Vec<u8> {
    let dec = |value: &str| parse_decimal(value).unwrap();
    let lines: Vec<Line> = document
        .lines
        .iter()
        .map(|line| Line {
            quantity: dec(&line.quantity),
            unit_price: dec(&line.unit_price),
            discount_percent: dec(&line.discount_percent),
            tax_region: TaxRegion::from_code(&line.tax_region).unwrap(),
            vat_category: VatCategory::from_code(&line.vat_category).unwrap(),
            vat_percent: dec(&line.vat_percent),
        })
        .collect();
    let references: Vec<Option<Reference<'_>>> = document
        .lines
        .iter()
        .map(|line| {
            line.corrects_document_number
                .as_deref()
                .map(|number| Reference::Invoice {
                    number,
                    reason: line.correction_reason.as_deref(),
                })
        })
        .collect();
    let invoice_lines: Vec<InvoiceLine<'_>> = document
        .lines
        .iter()
        .zip(&lines)
        .zip(&references)
        .map(|((line, amounts), references)| InvoiceLine {
            line: amounts,
            product_code: &line.product_code,
            product_description: &line.product_description,
            description: &line.description,
            unit: &line.unit,
            tax_point_date: &line.tax_point_date,
            references: references.as_slice(),
            exemption: line
                .exemption_code
                .as_deref()
                .map(|code| ExemptionReason::from_code(code).unwrap()),
        })
        .collect();
    let totals = totals(&lines).unwrap();
    assert_eq!(totals.gross.to_string(), document.gross);
    let invoice = Invoice {
        number: &document.document_number,
        atcud: &document.atcud,
        status: match cancellation {
            None => StatusChange {
                status: InvoiceStatus::Normal,
                date: &document.system_entry_date,
                reason: None,
                user: &document.user_code,
            },
            Some(cancellation) => StatusChange {
                status: InvoiceStatus::Cancelled,
                date: &cancellation.system_entry_date,
                reason: Some(&cancellation.reason),
                user: &cancellation.user_code,
            },
        },
        // The program has no certificate yet (docs/duvidas-at.md, 6.6).
        signature: None,
        date: &document.date,
        kind: kind(document),
        cash_vat: document.cash_vat,
        user: &document.user_code,
        system_entry_date: &document.system_entry_date,
        customer_id: &document.customer_code,
        lines: &invoice_lines,
        totals: &totals,
        payments: &[],
        withholdings: &[],
    };
    let mut summary = SalesSummary::default();
    summary.add(&invoice).unwrap();

    let year = &document.date[..4];
    let mut file = Vec::new();
    let mut saft = SaftWriter::new(
        &mut file,
        &Header {
            company_id: &document.issuer_nif,
            nif: &document.issuer_nif,
            company_name: &document.issuer_name,
            address: Address {
                detail: &document.issuer_address,
                city: &document.issuer_city,
                postal_code: &document.issuer_postal_code,
                country: "PT",
            },
            fiscal_year: year.parse().unwrap(),
            start_date: &format!("{year}-01-01"),
            end_date: &format!("{year}-12-31"),
            date_created: &document.date,
            producer_nif: &document.issuer_nif,
            certificate: 0,
            product_id: "open-fatura/Produtor de Exemplo",
            product_version: "0.0.0",
        },
    )
    .unwrap();
    saft.customer(&Customer {
        id: &document.customer_code,
        tax_id: &document.customer_nif,
        name: &document.customer_name,
        address: Address {
            detail: &document.customer_address,
            city: &document.customer_city,
            postal_code: &document.customer_postal_code,
            country: &document.customer_country,
        },
        self_billing: false,
    })
    .unwrap();
    let product = &document.lines[0];
    saft.product(&Product {
        kind: ProductType::Other,
        code: &product.product_code,
        description: &product.product_description,
        barcode: None,
    })
    .unwrap();
    for tax in &totals.taxes {
        saft.tax(&TaxTableEntry {
            tax_region: tax.tax_region,
            vat_category: tax.vat_category,
            vat_percent: tax.vat_percent,
            description: "Taxa",
        })
        .unwrap();
    }
    saft.start_invoices(&summary).unwrap();
    saft.invoice(&invoice).unwrap();
    saft.finish().unwrap();
    file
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
