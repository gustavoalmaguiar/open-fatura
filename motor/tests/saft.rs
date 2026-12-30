// SPDX-License-Identifier: Apache-2.0
//! Validates what `SaftWriter` writes with the official schema, XSD 1.1 assertions included.
//! Run `scripts/fetch-official-files.sh` first.
#![allow(clippy::unwrap_used)]

use open_fatura_motor::saft::{
    Address, Customer, Header, Invoice, InvoiceLine, InvoiceStatus, InvoiceType, Payment, Product,
    ProductType, Receipt, ReceiptLine, ReceiptsSummary, Reference, SaftError, SaftWriter,
    SalesSummary, StatusChange, TaxTableEntry, Withholding,
};
use open_fatura_motor::{
    AnyLine, Decimal, ExemptionReason, Line, LineTax, TaxRegion, Totals, TotalsError, VatCategory,
    VatOnlyLine, totals,
};
use xsd_schema::SchemaSetBuilder;
use xsd_schema::validation::{
    CollectingValidationSink, SchemaValidator, ValidationFlags, drive_quick_xml,
};

fn dec(value: &str) -> Decimal {
    Decimal::from_str_exact(value).unwrap()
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

/// The problems the official schema finds in a file.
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

const ADDRESS: Address<'static> = Address {
    detail: "Rua do Exemplo, 1",
    city: "Lisboa",
    postal_code: "1000-001",
    country: "PT",
};

const HEADER: Header<'static> = Header {
    company_id: "599999993",
    nif: "599999993",
    company_name: "Empresa de Exemplo & Filhos, Lda.",
    address: ADDRESS,
    fiscal_year: 2026,
    start_date: "2026-01-01",
    end_date: "2026-12-31",
    date_created: "2026-12-26",
    producer_nif: "599999993",
    certificate: 0,
    product_id: "open-fatura/Produtor de Exemplo",
    product_version: "0.0.0",
    comment: None,
};

const CERTIFIED: Header<'static> = Header {
    certificate: 9999,
    ..HEADER
};

const CUSTOMER: Customer<'static> = Customer {
    id: "C1",
    tax_id: "999999990",
    name: "Consumidor final",
    address: Address::UNKNOWN,
    email: None,
    self_billing: false,
};

const PRODUCT: Product<'static> = Product {
    kind: ProductType::Service,
    code: "S1",
    description: "Consultoria",
    barcode: None,
};

fn line(quantity: &str, price: &str, discount: &str, category: VatCategory) -> Line {
    Line {
        quantity: dec(quantity),
        unit_price: dec(price),
        discount_percent: dec(discount),
        tax_region: TaxRegion::MAINLAND,
        vat_category: category,
        vat_percent: dec(if category.is_taxed() { "23" } else { "0" }),
    }
}

fn invoice_line(line: &Line) -> InvoiceLine<'_> {
    InvoiceLine {
        line: line.into(),
        product_code: "S1",
        product_description: "Consultoria",
        description: "Consultoria de março",
        unit: "h",
        tax_point_date: "2026-03-10",
        references: &[],
        exemption: match line.vat_category {
            VatCategory::Exempt => ExemptionReason::from_code("M10"),
            VatCategory::NotSubject => ExemptionReason::from_code("M99"),
            _ => None,
        },
    }
}

fn invoice<'a>(number: &'a str, lines: &'a [InvoiceLine<'a>], totals: &'a Totals) -> Invoice<'a> {
    Invoice {
        number,
        atcud: "CSDF7T5H-1",
        status: StatusChange {
            status: InvoiceStatus::Normal,
            date: "2026-03-10T15:00:00",
            reason: None,
            user: "ana",
        },
        signature: None,
        date: "2026-03-10",
        kind: InvoiceType::Invoice,
        recovers: None,
        cash_vat: false,
        user: "ana",
        system_entry_date: "2026-03-10T15:00:00",
        customer_id: "C1",
        lines,
        totals,
        payments: &[],
        withholdings: &[],
    }
}

/// Writes a file with one customer, one product and these invoices.
fn write(invoices: &[Invoice<'_>]) -> Result<Vec<u8>, SaftError> {
    write_with(&HEADER, invoices)
}

fn write_with(header: &Header<'_>, invoices: &[Invoice<'_>]) -> Result<Vec<u8>, SaftError> {
    let mut summary = SalesSummary::default();
    for invoice in invoices {
        summary.add(invoice)?;
    }
    let mut file = Vec::new();
    let mut saft = SaftWriter::new(&mut file, header)?;
    saft.customer(&CUSTOMER)?;
    saft.product(&PRODUCT)?;
    for (tax_region, vat_category, percent) in [
        (TaxRegion::MAINLAND, VatCategory::Normal, "23"),
        (TaxRegion::MAINLAND, VatCategory::Reduced, "6"),
        (TaxRegion::MAINLAND, VatCategory::Exempt, "0"),
        (TaxRegion::MAINLAND, VatCategory::NotSubject, "0"),
    ] {
        saft.tax(&TaxTableEntry {
            tax_region,
            vat_category,
            vat_percent: dec(percent),
            description: "Taxa",
        })?;
    }
    saft.start_invoices(&summary)?;
    for invoice in invoices {
        saft.invoice(invoice)?;
    }
    saft.finish()?;
    Ok(file)
}

/// Writes one invoice with these lines and returns it as text.
fn write_lines(lines: &[Line]) -> String {
    let totals = totals(lines).unwrap();
    let lines: Vec<_> = lines.iter().map(invoice_line).collect();
    let file = write(&[invoice("FT A/1", &lines, &totals)]).unwrap();
    assert_eq!(problems(&file), Vec::<String>::new());
    windows_1252(&file)
}

/// The text of every element with this name.
fn values<'a>(xml: &'a str, element: &str) -> Vec<&'a str> {
    let (open, close) = (format!("<{element}>"), format!("</{element}>"));
    xml.split(&open)
        .skip(1)
        .map(|rest| rest.split(&close).next().unwrap())
        .collect()
}

#[test]
fn the_validator_applies_the_assertions_of_the_schema() {
    // The assertion says a zero rate needs a reason. Without assertions, this file would pass.
    let good = write_lines(&[line("1", "10", "0", VatCategory::Exempt)]);
    let start = good.find("<TaxExemptionReason>").unwrap();
    let end = good.find("</TaxExemptionCode>").unwrap() + "</TaxExemptionCode>".len();
    let bad = good[..start].to_string() + &good[end..];
    assert!(!problems(bad.as_bytes()).is_empty());
}

#[test]
fn writes_a_file_that_passes_the_official_schema() {
    let lines = [
        line("2", "10.125", "0", VatCategory::Normal),
        line("1", "100", "12.5", VatCategory::Normal),
        line("1", "50", "0", VatCategory::Exempt),
        line("1", "5", "0", VatCategory::NotSubject),
    ];
    let xml = write_lines(&lines);
    assert!(xml.starts_with("<?xml version=\"1.0\" encoding=\"Windows-1252\"?>"));
    assert_eq!(values(&xml, "Quantity"), ["2", "1", "1", "1"]);
    // Without the discount (Portaria n.º 302/2016, annex I, 4.1.4.19.7).
    assert_eq!(values(&xml, "UnitPrice"), ["10.125", "87.5", "50", "5"]);
    assert_eq!(values(&xml, "CreditAmount"), ["20.25", "87.5", "50", "5"]);
    assert_eq!(values(&xml, "SettlementAmount"), ["12.5"]);
    assert_eq!(values(&xml, "TaxExemptionCode"), ["M10", "M99"]);
    // 107.75 x 23% = 24.7825.
    assert_eq!(values(&xml, "TaxPayable"), ["24.7825"]);
    assert_eq!(values(&xml, "NetTotal"), ["162.75"]);
    assert_eq!(values(&xml, "GrossTotal"), ["187.53"]);
    assert_eq!(values(&xml, "TotalCredit"), ["162.75"]);
    assert_eq!(values(&xml, "TotalDebit"), ["0.00"]);
}

#[test]
fn an_empty_period_is_a_valid_file() {
    let file = write(&[]).unwrap();
    assert_eq!(problems(&file), Vec::<String>::new());
    assert_eq!(values(&windows_1252(&file), "NumberOfEntries"), ["0"]);
}

#[test]
fn a_credit_note_goes_to_debit_and_refers_to_the_invoice() {
    let line = line("1", "100", "0", VatCategory::Normal);
    let document_totals = totals(std::slice::from_ref(&line)).unwrap();
    let references = [Reference::Invoice {
        number: "FT A/1",
        reason: Some("Devolução"),
    }];
    let lines = [InvoiceLine {
        references: &references,
        ..invoice_line(&line)
    }];
    let note = Invoice {
        kind: InvoiceType::CreditNote,
        ..invoice("NC A/1", &lines, &document_totals)
    };
    let file = write(&[note]).unwrap();
    assert_eq!(problems(&file), Vec::<String>::new());
    let xml = windows_1252(&file);
    assert_eq!(values(&xml, "InvoiceType"), ["NC"]);
    assert_eq!(values(&xml, "DebitAmount"), ["100"]);
    assert_eq!(values(&xml, "CreditAmount"), Vec::<&str>::new());
    assert_eq!(values(&xml, "Reference"), ["FT A/1"]);
    assert_eq!(values(&xml, "TotalDebit"), ["100.00"]);
}

/// Despacho n.º 8632/2014, 1.3. A note can't say it, because it corrects its invoice (1.4).
#[test]
fn an_invoice_says_which_document_it_comes_from() {
    let line = line("1", "100", "0", VatCategory::Normal);
    let document_totals = totals(std::slice::from_ref(&line)).unwrap();
    let export = |kind, number, references: &[Reference<'_>]| {
        let lines = [InvoiceLine {
            references,
            ..invoice_line(&line)
        }];
        write(&[Invoice {
            kind,
            ..invoice(number, &lines, &document_totals)
        }])
    };
    let origin = |number, date| Reference::Origin { number, date };
    let right = [origin("FT B/9", "2026-01-02")];
    let file = export(InvoiceType::Invoice, "FT A/1", &right).unwrap();
    assert_eq!(problems(&file), Vec::<String>::new());
    let xml = windows_1252(&file);
    assert_eq!(values(&xml, "OriginatingON"), ["FT B/9"]);
    assert_eq!(values(&xml, "OrderDate"), ["2026-01-02"]);
    assert_eq!(values(&xml, "Reference"), Vec::<&str>::new());
    for (kind, number, references, field) in [
        (
            InvoiceType::Invoice,
            "FT A/1",
            origin("", "2026-01-02"),
            "OriginatingON",
        ),
        (
            InvoiceType::Invoice,
            "FT A/1",
            origin("FT B/9", "ontem"),
            "OrderDate",
        ),
        (
            InvoiceType::CreditNote,
            "NC A/1",
            right[0],
            "OrderReferences",
        ),
    ] {
        let result = export(kind, number, &[references]);
        assert!(
            matches!(result, Err(SaftError::InvalidField(name)) if name == field),
            "{field}"
        );
    }
}

#[test]
fn cancelled_documents_count_but_do_not_add_up() {
    let line = line("1", "100", "0", VatCategory::Normal);
    let document_totals = totals(std::slice::from_ref(&line)).unwrap();
    let lines = [invoice_line(&line)];
    let good = invoice("FT A/1", &lines, &document_totals);
    let cancelled = Invoice {
        number: "FT A/2",
        atcud: "CSDF7T5H-2",
        status: StatusChange {
            status: InvoiceStatus::Cancelled,
            date: "2026-03-11T09:00:00",
            reason: Some("Engano no cliente"),
            user: "rui",
        },
        ..good
    };
    let file = write(&[good, cancelled]).unwrap();
    assert_eq!(problems(&file), Vec::<String>::new());
    let xml = windows_1252(&file);
    assert_eq!(values(&xml, "NumberOfEntries"), ["2"]);
    assert_eq!(values(&xml, "TotalCredit"), ["100.00"]);
    assert_eq!(values(&xml, "InvoiceStatus"), ["N", "A"]);
}

#[test]
fn writes_signatures_payments_and_withholdings() {
    let line = line("1", "100", "0", VatCategory::Normal);
    let document_totals = totals(std::slice::from_ref(&line)).unwrap();
    let lines = [invoice_line(&line)];
    let signature = "A".repeat(171) + "=";
    let receipt = Invoice {
        kind: InvoiceType::InvoiceReceipt,
        signature: Some((&signature, 1)),
        payments: &[Payment {
            mechanism: "TB",
            amount: dec("98"),
            date: "2026-03-10",
        }],
        withholdings: &[Withholding {
            kind: "IRS",
            description: "Retenção",
            amount: dec("25"),
        }],
        ..invoice("FR A/1", &lines, &document_totals)
    };
    let file = write_with(&CERTIFIED, &[receipt]).unwrap();
    assert_eq!(problems(&file), Vec::<String>::new());
    let xml = windows_1252(&file);
    assert_eq!(values(&xml, "Hash"), [signature.as_str()]);
    assert_eq!(values(&xml, "HashControl"), ["1"]);
    assert_eq!(values(&xml, "PaymentAmount"), ["98.00"]);
    assert_eq!(values(&xml, "WithholdingTaxAmount"), ["25.00"]);
    // The total doesn't change with what was withheld (4.1.4.20.3).
    assert_eq!(values(&xml, "GrossTotal"), ["123.00"]);
}

#[test]
fn a_program_without_a_certificate_writes_zeros() {
    let xml = write_lines(&[line("1", "1", "0", VatCategory::Normal)]);
    assert_eq!(values(&xml, "Hash"), ["0"]);
    assert_eq!(values(&xml, "HashControl"), ["0"]);
    assert_eq!(values(&xml, "SoftwareCertificateNumber"), ["0"]);
}

#[test]
fn text_survives_the_encoding() {
    let customer = Customer {
        name: "Çağrı <Zoë> & \"Łukasz\" €",
        ..CUSTOMER
    };
    let mut file = Vec::new();
    let mut saft = SaftWriter::new(&mut file, &HEADER).unwrap();
    saft.customer(&customer).unwrap();
    saft.start_invoices(&SalesSummary::default()).unwrap();
    saft.finish().unwrap();
    assert_eq!(problems(&file), Vec::<String>::new());
    let xml = windows_1252(&file);
    // Windows-1252 has "Ç" and "€". The others need a character reference.
    assert_eq!(
        values(&xml, "CompanyName")[1],
        "Ça&#287;r&#305; &lt;Zoë&gt; &amp; \"&#321;ukasz\" €"
    );
}

#[test]
fn refuses_values_the_schema_would_refuse() {
    let line = line("1", "1", "0", VatCategory::Normal);
    let document_totals = totals(std::slice::from_ref(&line)).unwrap();
    let field = |result: Result<Vec<u8>, SaftError>| match result {
        Err(SaftError::InvalidField(field)) => field,
        other => panic!("{:?}", other.map(|file| file.len())),
    };
    let good = invoice_line(&line);
    let long = "a".repeat(201);
    for (expected, bad) in [
        (
            "ProductDescription",
            InvoiceLine {
                product_description: "a",
                ..good
            },
        ),
        (
            "Description",
            InvoiceLine {
                description: &long,
                ..good
            },
        ),
        (
            "Description",
            InvoiceLine {
                description: "a\u{0}b",
                ..good
            },
        ),
        (
            "TaxPointDate",
            InvoiceLine {
                tax_point_date: "10-03-2026",
                ..good
            },
        ),
        (
            "TaxExemptionCode",
            InvoiceLine {
                exemption: ExemptionReason::from_code("M10"),
                ..good
            },
        ),
    ] {
        let lines = [bad];
        assert_eq!(
            field(write(&[invoice("FT A/1", &lines, &document_totals)])),
            expected
        );
    }
    let mut saft = SaftWriter::new(Vec::new(), &HEADER).unwrap();
    let result = saft.product(&Product {
        code: "",
        ..PRODUCT
    });
    assert!(matches!(
        result,
        Err(SaftError::InvalidField("ProductCode"))
    ));
    let lines = [good];
    let good = invoice("FT A/1", &lines, &document_totals);
    assert_eq!(
        field(write(&[Invoice {
            number: "FT1",
            ..good
        }])),
        "InvoiceNo"
    );
    assert_eq!(field(write(&[Invoice { lines: &[], ..good }])), "Line");
    assert_eq!(
        field(write_with(
            &CERTIFIED,
            &[Invoice {
                signature: Some(("AAAA", 1)),
                ..good
            }]
        )),
        "Hash"
    );
    assert_eq!(
        field(write(&[Invoice {
            system_entry_date: "2026-03-10",
            ..good
        }])),
        "SystemEntryDate"
    );
}

#[test]
fn an_exempt_line_needs_a_reason() {
    let line = line("1", "1", "0", VatCategory::Exempt);
    let document_totals = totals(std::slice::from_ref(&line)).unwrap();
    let lines = [InvoiceLine {
        exemption: None,
        ..invoice_line(&line)
    }];
    let result = write(&[invoice("FT A/1", &lines, &document_totals)]);
    assert!(matches!(
        result,
        Err(SaftError::InvalidField("TaxExemptionCode"))
    ));
}

#[test]
fn refuses_a_summary_that_does_not_match_the_invoices() {
    with_invoice(|good, _| {
        let mut saft = ready(&SalesSummary::default());
        saft.invoice(&good).unwrap();
        assert!(matches!(saft.finish(), Err(SaftError::SummaryMismatch)));
    });
}

#[test]
fn refuses_parts_out_of_order() {
    let mut saft = SaftWriter::new(Vec::new(), &HEADER).unwrap();
    saft.product(&PRODUCT).unwrap();
    assert!(matches!(
        saft.customer(&CUSTOMER),
        Err(SaftError::OutOfOrder)
    ));
    let saft = SaftWriter::new(Vec::new(), &HEADER).unwrap();
    assert!(matches!(saft.finish(), Err(SaftError::OutOfOrder)));
}

/// Runs a test with a good invoice of 100 euros, `FT A/1`, that it can change.
fn with_invoice(test: impl FnOnce(Invoice<'_>, InvoiceLine<'_>)) {
    let line = line("1", "100", "0", VatCategory::Normal);
    let document_totals = totals(std::slice::from_ref(&line)).unwrap();
    let lines = [invoice_line(&line)];
    test(invoice("FT A/1", &lines, &document_totals), lines[0]);
}

/// A writer that is ready for the invoices in the summary.
fn ready(summary: &SalesSummary) -> SaftWriter<Vec<u8>> {
    let mut saft = SaftWriter::new(Vec::new(), &HEADER).unwrap();
    saft.customer(&CUSTOMER).unwrap();
    saft.product(&PRODUCT).unwrap();
    saft.tax(&TaxTableEntry {
        tax_region: TaxRegion::MAINLAND,
        vat_category: VatCategory::Normal,
        vat_percent: dec("23"),
        description: "Taxa normal",
    })
    .unwrap();
    saft.start_invoices(summary).unwrap();
    saft
}

#[test]
fn a_file_with_an_error_can_not_be_finished() {
    with_invoice(|good, _| {
        let mut summary = SalesSummary::default();
        summary.add(&good).unwrap();
        let mut saft = ready(&summary);
        assert!(saft.invoice(&Invoice { user: "", ..good }).is_err());
        assert!(matches!(saft.invoice(&good), Err(SaftError::Incomplete)));
        assert!(matches!(saft.finish(), Err(SaftError::Incomplete)));
    });
}

#[test]
fn an_invoice_with_an_error_does_not_count() {
    let lines = [
        line("1", "100", "0", VatCategory::Normal),
        line("1", "-1", "0", VatCategory::Normal),
    ];
    let good_totals = totals(&lines[..1]).unwrap();
    let lines: Vec<_> = lines.iter().map(invoice_line).collect();
    let mut summary = SalesSummary::default();
    assert!(
        summary
            .add(&invoice("FT A/1", &lines, &good_totals))
            .is_err()
    );
    assert_eq!(summary, SalesSummary::default());
}

#[test]
fn refuses_a_header_the_schema_would_refuse() {
    let field = |header: Header<'_>| match SaftWriter::new(Vec::new(), &header) {
        Err(SaftError::InvalidField(field)) => field,
        _ => "accepted",
    };
    for company_id in [
        "PT599999993",
        "Lisboa 12345A",
        "Lisboa",
        "59999999",
        "Lis^boa 1",
    ] {
        assert_eq!(
            field(Header {
                company_id,
                ..HEADER
            }),
            "CompanyID",
            "{company_id}"
        );
    }
    for company_id in [
        "599999993",
        "Lisboa 12345/20",
        "5.ª Conservatória de Lisboa 3452/23",
    ] {
        assert_eq!(
            field(Header {
                company_id,
                ..HEADER
            }),
            "accepted",
            "{company_id}"
        );
    }
    assert_eq!(
        field(Header {
            fiscal_year: 10_000,
            ..HEADER
        }),
        "FiscalYear"
    );
    assert_eq!(
        field(Header {
            start_date: "1999-12-31",
            ..HEADER
        }),
        "StartDate"
    );
    assert_eq!(
        field(Header {
            end_date: "1999-12-31",
            ..HEADER
        }),
        "EndDate"
    );
    assert_eq!(
        field(Header {
            date_created: "1999-12-31",
            ..HEADER
        }),
        "DateCreated"
    );
    assert_eq!(
        field(Header {
            product_id: "open-fatura",
            ..HEADER
        }),
        "ProductID"
    );
    // Portaria n.º 302/2016, annex I, 1.18.
    let longest = "ç".repeat(255);
    for comment in ["", "one\nother", "one\r", &format!("{longest}a")] {
        let header = Header {
            comment: Some(comment),
            ..HEADER
        };
        assert_eq!(field(header), "HeaderComment", "{comment:?}");
    }
    for comment in ["Só <para> \"desenvolver\" & mais nada", &longest] {
        let header = Header {
            comment: Some(comment),
            ..HEADER
        };
        let file = write_with(&header, &[]).unwrap();
        assert_eq!(problems(&file), Vec::<String>::new());
        assert!(windows_1252(&file).contains("<HeaderComment>"));
    }
    let without = write_with(&HEADER, &[]).unwrap();
    assert!(!windows_1252(&without).contains("HeaderComment"));
}

#[test]
fn refuses_invoices_that_use_something_missing_from_the_tables() {
    with_invoice(|good, good_line| {
        let error = |invoice: Invoice<'_>| {
            let mut summary = SalesSummary::default();
            summary.add(&invoice).unwrap();
            match ready(&summary).invoice(&invoice) {
                Err(SaftError::NotInTables(field)) => field,
                other => panic!("{other:?}"),
            }
        };
        assert_eq!(
            error(Invoice {
                customer_id: "C2",
                ..good
            }),
            "CustomerID"
        );
        let lines = [InvoiceLine {
            product_code: "S2",
            ..good_line
        }];
        assert_eq!(
            error(Invoice {
                lines: &lines,
                ..good
            }),
            "ProductCode"
        );
        let azores = Line {
            tax_region: TaxRegion::AZORES,
            ..line("1", "100", "0", VatCategory::Normal)
        };
        let lines = [InvoiceLine {
            line: AnyLine::Sale(&azores),
            ..good_line
        }];
        assert_eq!(
            error(Invoice {
                lines: &lines,
                ..good
            }),
            "TaxCode"
        );
    });
}

#[test]
fn refuses_repeated_and_missing_records() {
    let mut saft = SaftWriter::new(Vec::new(), &HEADER).unwrap();
    saft.customer(&CUSTOMER).unwrap();
    assert!(matches!(
        saft.customer(&CUSTOMER),
        Err(SaftError::Repeated("CustomerID"))
    ));
    let mut saft = SaftWriter::new(Vec::new(), &HEADER).unwrap();
    saft.product(&PRODUCT).unwrap();
    assert!(matches!(
        saft.product(&PRODUCT),
        Err(SaftError::Repeated("ProductCode"))
    ));

    with_invoice(|good, _| {
        for (first, second, problem) in [
            (
                "FT A/1",
                "FT A/1",
                Some("InvoiceNo is repeated or out of order"),
            ),
            (
                "FT A/2",
                "FT A/1",
                Some("InvoiceNo is repeated or out of order"),
            ),
            ("FT A/1", "FT A/3", Some("FT A/2 is missing")),
            ("FT A/1", "FT A/2", None),
            ("FT A/7", "FT A/8", None),
            ("FT A/1", "FT B/5", None),
        ] {
            let atcud = |number: &str| format!("CSDF7T5H-{}", number.rsplit('/').next().unwrap());
            let mut saft = ready(&SalesSummary::default());
            let atcuds = [atcud(first), atcud(second)];
            let first = Invoice {
                number: first,
                atcud: &atcuds[0],
                ..good
            };
            saft.invoice(&first).unwrap();
            let second = Invoice {
                number: second,
                atcud: &atcuds[1],
                ..good
            };
            let result = saft.invoice(&second).map_err(|error| error.to_string());
            assert_eq!(result.err().as_deref(), problem);
        }
    });
}

#[test]
fn line_breaks_and_tabs_survive() {
    with_invoice(|good, good_line| {
        let lines = [InvoiceLine {
            description: "Março\n\tabril\r",
            ..good_line
        }];
        let file = write(&[Invoice {
            lines: &lines,
            ..good
        }])
        .unwrap();
        assert_eq!(problems(&file), Vec::<String>::new());
        let xml = windows_1252(&file);
        assert!(xml.contains("<Description>Março&#10;&#9;abril&#13;</Description>"));
    });
}

#[test]
fn every_line_that_can_be_issued_can_be_exported() {
    // The first two don't fit in a Decimal once SAF-T needs the price after the discount, so
    // they're refused before there is a document.
    for (quantity, price, discount, can_be_issued) in [
        ("1", "8.13008130081300813008130081", "50", false),
        ("4", "0.0000000000000000000000000025", "50", false),
        ("3", "0.333333", "33.33", true),
        ("0.000001", "0.000001", "99.99", true),
    ] {
        let line = line(quantity, price, discount, VatCategory::Normal);
        let document_totals = totals(std::slice::from_ref(&line));
        assert_eq!(
            document_totals.is_ok(),
            can_be_issued,
            "{quantity} x {price}"
        );
        let Ok(document_totals) = document_totals else {
            continue;
        };
        let lines = [invoice_line(&line)];
        let file = write(&[invoice("FT A/1", &lines, &document_totals)]).unwrap();
        assert_eq!(problems(&file), Vec::<String>::new());
    }
}

#[test]
fn a_correction_says_what_it_corrects() {
    with_invoice(|good, good_line| {
        for (kind, number) in [
            (InvoiceType::CreditNote, "NC A/1"),
            (InvoiceType::DebitNote, "ND A/1"),
        ] {
            let export = |references: &[Reference<'_>]| {
                let lines = [InvoiceLine {
                    references,
                    ..good_line
                }];
                write(&[Invoice {
                    kind,
                    number,
                    lines: &lines,
                    ..good
                }])
            };
            for (bad, field) in [
                (&[][..], "References"),
                (
                    &[Reference::Invoice {
                        number: "",
                        reason: Some("Devolução"),
                    }],
                    "Reference",
                ),
                (&[Reference::Period("")], "Reason"),
            ] {
                let result = export(bad);
                assert!(matches!(result, Err(SaftError::InvalidField(name)) if name == field));
            }
            // As in 2T A/2 in the AT demo file.
            let period = Reference::Period("2026-01-01 / 2026-03-31");
            assert_eq!(problems(&export(&[period]).unwrap()), Vec::<String>::new());
        }
    });
}

#[test]
fn refuses_the_margin_schemes_until_there_is_a_code_for_them() {
    let line = line("1", "100", "0", VatCategory::Exempt);
    let document_totals = totals(std::slice::from_ref(&line)).unwrap();
    for code in ["M12", "M13", "M14", "M15"] {
        let exemption = ExemptionReason::from_code(code);
        let lines = [InvoiceLine {
            exemption,
            ..invoice_line(&line)
        }];
        let result = write(&[invoice("FT A/1", &lines, &document_totals)]);
        assert!(
            matches!(result, Err(SaftError::InvalidField("TaxCode"))),
            "{code}"
        );
    }
}

#[test]
fn two_types_can_not_share_an_internal_code() {
    with_invoice(|good, good_line| {
        let references = [Reference::Period("2026")];
        let lines = [InvoiceLine {
            references: &references,
            ..good_line
        }];
        let note = Invoice {
            kind: InvoiceType::CreditNote,
            lines: &lines,
            ..good
        };
        // In the same series, and in another one.
        for (number, atcud) in [("FT A/2", "CSDF7T5H-2"), ("FT B/1", "CSDF7T5J-1")] {
            let result = write(&[
                good,
                Invoice {
                    number,
                    atcud,
                    ..note
                },
            ]);
            assert!(matches!(
                result,
                Err(SaftError::InvalidField("InvoiceType"))
            ));
        }
    });
}

#[test]
fn signatures_and_certificate_go_together() {
    with_invoice(|good, _| {
        let signature = "A".repeat(171) + "=";
        let signed = |version| Invoice {
            signature: Some((&signature, version)),
            ..good
        };
        for (header, invoice, field) in [
            (HEADER, good, None),
            (CERTIFIED, signed(1), None),
            (HEADER, signed(1), Some("Hash")),
            (CERTIFIED, good, Some("Hash")),
            (CERTIFIED, signed(0), Some("HashControl")),
        ] {
            let result = write_with(&header, &[invoice]);
            match field {
                None => assert_eq!(problems(&result.unwrap()), Vec::<String>::new()),
                Some(field) => {
                    assert!(matches!(result, Err(SaftError::InvalidField(name)) if name == field));
                }
            }
        }
    });
}

/// It keeps the date of the one that was lost, and has a number of its own (Despacho n.º 8632/2014, 2.5).
#[test]
fn a_recovered_document_says_which_one_it_was() {
    with_invoice(|good, _| {
        let signature = "A".repeat(171) + "=";
        let now = "2026-04-02T09:30:00";
        let recovered = Invoice {
            number: "FT R2026/1",
            recovers: Some("FT A/6"),
            system_entry_date: now,
            status: StatusChange {
                date: now,
                ..good.status
            },
            ..good
        };
        let signed = Invoice {
            signature: Some((&signature, 1)),
            ..recovered
        };
        let receipt = Invoice {
            number: "FR R2026/1",
            kind: InvoiceType::InvoiceReceipt,
            recovers: Some("FR A/6"),
            ..signed
        };
        let cancelled = Invoice {
            status: StatusChange {
                status: InvoiceStatus::Cancelled,
                date: "2026-04-03T10:00:00",
                reason: Some("Engano"),
                user: "chefe",
            },
            ..signed
        };
        for (header, invoice, control) in [
            (CERTIFIED, signed, "1-FTD FT A/6"),
            (CERTIFIED, cancelled, "1-FTD FT A/6"),
            (CERTIFIED, receipt, "1-FRD FR A/6"),
            (HEADER, recovered, "0"),
        ] {
            let file = write_with(&header, &[invoice]).unwrap();
            assert_eq!(problems(&file), Vec::<String>::new());
            let xml = windows_1252(&file);
            assert_eq!(values(&xml, "HashControl"), [control]);
            assert_eq!(values(&xml, "SourceBilling"), ["M"]);
            assert_eq!(values(&xml, "InvoiceNo"), [invoice.number]);
            assert_eq!(values(&xml, "InvoiceDate"), ["2026-03-10"]);
            assert_eq!(values(&xml, "SystemEntryDate"), [now]);
        }
    });
}

#[test]
fn a_recovered_note_says_which_one_it_was() {
    let line = line("1", "10", "0", VatCategory::Normal);
    let note_totals = totals(std::slice::from_ref(&line)).unwrap();
    // Whatever refers to a recovered invoice uses the number of the original (2.5.7).
    let references = [Reference::Invoice {
        number: "FT A/6",
        reason: Some("Devolução"),
    }];
    let lines = [InvoiceLine {
        references: &references,
        ..invoice_line(&line)
    }];
    let signature = "A".repeat(171) + "=";
    let note = Invoice {
        kind: InvoiceType::CreditNote,
        recovers: Some("NC A/2"),
        signature: Some((&signature, 1)),
        ..invoice("NC R2026/1", &lines, &note_totals)
    };
    let file = write_with(&CERTIFIED, &[note]).unwrap();
    assert_eq!(problems(&file), Vec::<String>::new());
    let xml = windows_1252(&file);
    assert_eq!(values(&xml, "HashControl"), ["1-NCD NC A/2"]);

    // Next to an invoice that was never lost, its note, and the invoice that this one is about.
    let plain = [invoice_line(&line)];
    let kept = Invoice {
        signature: note.signature,
        ..invoice("FT B/1", &plain, &note_totals)
    };
    let references = [Reference::Invoice {
        number: "FT B/1",
        reason: Some("Devolução"),
    }];
    let lines = [InvoiceLine {
        references: &references,
        ..invoice_line(&line)
    }];
    let kept_note = Invoice {
        kind: InvoiceType::CreditNote,
        signature: note.signature,
        ..invoice("NC B/1", &lines, &note_totals)
    };
    let recovered = Invoice {
        recovers: Some("FT A/6"),
        signature: note.signature,
        ..invoice("FT R2026/1", &plain, &note_totals)
    };
    let file = write_with(&CERTIFIED, &[kept, kept_note, recovered, note]).unwrap();
    assert_eq!(problems(&file), Vec::<String>::new());
    let xml = windows_1252(&file);
    assert_eq!(values(&xml, "SourceBilling"), ["P", "P", "M", "M"]);
    let controls = ["1", "1", "1-FTD FT A/6", "1-NCD NC A/2"];
    assert_eq!(values(&xml, "HashControl"), controls);
    assert_eq!(values(&xml, "Reference"), ["FT B/1", "FT A/6"]);
}

#[test]
fn refuses_to_recover_what_can_not_be_the_original() {
    with_invoice(|good, _| {
        let signature = "A".repeat(171) + "=";
        let longest = format!("FT {}/6", "A".repeat(55));
        for (original, version, is_good) in [
            ("FT A/6", 1, true),
            // The examples of the law and of the demo file, where the code isn't the one of the AT.
            ("XY 2013A/00099", 1, true),
            ("1T 1/7", 1, true),
            // Whatever it was, the new one is of the same type (2.5.3).
            ("NC A/6", 1, false),
            ("RG A/6", 1, false),
            // Itself, and another one of its series.
            ("FT R2026/1", 1, false),
            ("FT R2026/01", 1, false),
            ("FT R2026/6", 1, false),
            ("FT A", 1, false),
            ("", 1, false),
            ("FT A\u{fffe}/6", 1, false),
            // The schema takes 70 characters.
            (&longest, 99_999, true),
            (&longest, 100_000, false),
        ] {
            let invoice = Invoice {
                number: "FT R2026/1",
                recovers: Some(original),
                signature: Some((&signature, version)),
                ..good
            };
            let result = write_with(&CERTIFIED, &[invoice]);
            if is_good {
                assert_eq!(
                    problems(&result.unwrap()),
                    Vec::<String>::new(),
                    "{original}"
                );
            } else {
                let field = matches!(result, Err(SaftError::InvalidField("HashControl")));
                assert!(field, "{original}");
            }
            // Also before signing, and in training.
            let invoice = Invoice {
                signature: None,
                ..invoice
            };
            let fits = is_good || version > 1;
            assert_eq!(invoice.check().is_ok(), fits, "{original}");
        }
    });
}

/// Someone finds the duplicate of another month later. The numbers are in the order in which they were found.
#[test]
fn a_month_with_recovered_documents_of_others() {
    enum Of<'a> {
        File(Box<Invoice<'a>>),
        Another(&'a str, &'a str),
    }
    with_invoice(|good, _| {
        let march = Header {
            start_date: "2026-03-01",
            end_date: "2026-03-31",
            ..HEADER
        };
        let recovered = |number, atcud, date| {
            Of::File(Box::new(Invoice {
                number,
                atcud,
                date,
                recovers: Some("FT A/6"),
                ..good
            }))
        };
        let first = || recovered("FT R/1", "CSDF7T5H-1", "2026-03-30");
        let third = || recovered("FT R/3", "CSDF7T5H-3", "2026-03-10");
        let write = |documents: &[Of<'_>]| {
            let mut summary = SalesSummary::default();
            for document in documents {
                if let Of::File(invoice) = document {
                    summary.add(invoice)?;
                }
            }
            let mut file = Vec::new();
            let mut saft = SaftWriter::new(&mut file, &march)?;
            saft.customer(&CUSTOMER)?;
            saft.product(&PRODUCT)?;
            saft.tax(&TaxTableEntry {
                tax_region: TaxRegion::MAINLAND,
                vat_category: VatCategory::Normal,
                vat_percent: dec("23"),
                description: "Taxa normal",
            })?;
            saft.start_invoices(&summary)?;
            for document in documents {
                match document {
                    Of::File(invoice) => saft.invoice(invoice)?,
                    Of::Another(number, date) => saft.recovered_outside(number, date)?,
                }
            }
            saft.finish()?;
            Ok::<_, SaftError>(file)
        };
        let february = || Of::Another("FT R/2", "2026-02-27");
        let file = write(&[first(), february(), third()]).unwrap();
        assert_eq!(problems(&file), Vec::<String>::new());
        let xml = windows_1252(&file);
        assert_eq!(values(&xml, "InvoiceNo"), ["FT R/1", "FT R/3"]);

        let error = |documents: &[Of<'_>]| write(documents).unwrap_err().to_string();
        // One that is really missing is still noticed, also if it's declared with a date of this month.
        let missing = "FT R/2 is missing";
        assert_eq!(error(&[first(), third()]), missing);
        for in_march in ["2026-03-01", "2026-03-31"] {
            let declared = Of::Another("FT R/2", in_march);
            assert_eq!(error(&[first(), declared, third()]), missing);
        }
        let later = || Of::Another("FT R/4", "2026-04-01");
        assert_eq!(error(&[first(), february(), later()]), "FT R/3 is missing");
        // Theirs always starts at 1, so the first one can also be missing.
        assert_eq!(error(&[third()]), "FT R/1 is missing");
        assert_eq!(error(&[february()]), "FT R/1 is missing");
        let repeated = "InvoiceNo is repeated or out of order";
        assert_eq!(error(&[first(), february(), february()]), repeated);
        let no_date = Of::Another("FT R/2", "2026-02-30");
        assert_eq!(
            error(&[first(), no_date]),
            "InvoiceDate isn't valid in SAF-T"
        );
        // Their series is only for them.
        let other = Of::File(Box::new(Invoice {
            number: "FT R/3",
            atcud: "CSDF7T5H-3",
            ..good
        }));
        let mixed = "SourceBilling isn't valid in SAF-T";
        assert_eq!(error(&[first(), february(), other]), mixed);
        let ours = Of::File(Box::new(Invoice {
            number: "FT R/1",
            ..good
        }));
        assert_eq!(error(&[ours, february()]), mixed);

        // It's one more step of the file.
        let outside = |saft: &mut SaftWriter<Vec<u8>>| {
            let result = saft.recovered_outside("FT R/1", "2026-02-27");
            result.map_err(|error| error.to_string())
        };
        let mut early = SaftWriter::new(Vec::new(), &march).unwrap();
        let out_of_order = "the parts of the SAF-T file are out of order";
        assert_eq!(outside(&mut early).unwrap_err(), out_of_order);
        let mut twice = ready(&SalesSummary::default());
        let year = "2025-12-31";
        twice.recovered_outside("FT R/1", year).unwrap();
        assert!(twice.recovered_outside("FT R/1", year).is_err());
        assert!(matches!(twice.finish(), Err(SaftError::Incomplete)));
    });
}

#[test]
fn control_totals_keep_every_digit() {
    let lines = [
        line("1", "10000", "0", VatCategory::Exempt),
        line(
            "1",
            "0.0000000000000000000000000001",
            "0",
            VatCategory::Exempt,
        ),
    ];
    let document_totals = lines
        .each_ref()
        .map(|line| totals(std::slice::from_ref(line)).unwrap());
    let lines = lines.each_ref().map(|line| [invoice_line(line)]);
    let first = invoice("FT A/1", &lines[0], &document_totals[0]);
    let second = Invoice {
        atcud: "CSDF7T5H-2",
        ..invoice("FT A/2", &lines[1], &document_totals[1])
    };
    let file = write(&[first, second]).unwrap();
    assert_eq!(problems(&file), Vec::<String>::new());
    let xml = windows_1252(&file);
    assert_eq!(
        values(&xml, "TotalCredit"),
        ["10000.0000000000000000000000000001"]
    );
}

#[test]
fn a_document_can_be_checked_before_it_is_signed() {
    with_invoice(|good, good_line| {
        assert!(good.check().is_ok());
        let lines = [InvoiceLine {
            product_description: "a",
            ..good_line
        }];
        let bad = Invoice {
            lines: &lines,
            ..good
        };
        assert!(matches!(
            bad.check(),
            Err(SaftError::InvalidField("ProductDescription"))
        ));
    });
    let margin = line("1", "100", "0", VatCategory::Exempt);
    let document_totals = totals(std::slice::from_ref(&margin)).unwrap();
    let exemption = ExemptionReason::from_code("M13");
    let lines = [InvoiceLine {
        exemption,
        ..invoice_line(&margin)
    }];
    let result = invoice("FT A/1", &lines, &document_totals).check();
    assert!(matches!(result, Err(SaftError::InvalidField("TaxCode"))));

    assert!(CUSTOMER.check().is_ok());
    let long = "a".repeat(101);
    let result = Customer {
        name: &long,
        ..CUSTOMER
    }
    .check();
    assert!(matches!(
        result,
        Err(SaftError::InvalidField("CompanyName"))
    ));
    assert!(PRODUCT.check().is_ok());
    let result = Product {
        description: "a",
        ..PRODUCT
    }
    .check();
    assert!(matches!(
        result,
        Err(SaftError::InvalidField("ProductDescription"))
    ));
}

#[test]
fn the_file_covers_one_period() {
    with_invoice(|good, _| {
        let march = Header {
            start_date: "2026-03-01",
            end_date: "2026-03-31",
            ..HEADER
        };
        for (date, inside) in [
            ("2026-02-28", false),
            ("2026-03-01", true),
            ("2026-03-31", true),
            ("2026-04-01", false),
        ] {
            let result = write_with(&march, &[Invoice { date, ..good }]);
            assert_eq!(result.is_ok(), inside, "{date}");
            assert!(inside || matches!(result, Err(SaftError::OutsidePeriod)));
        }
        let backwards = Header {
            start_date: "2026-03-31",
            end_date: "2026-03-01",
            ..HEADER
        };
        let result = SaftWriter::new(Vec::new(), &backwards);
        assert!(matches!(result, Err(SaftError::InvalidField("EndDate"))));
    });
}

#[test]
fn the_atcud_is_the_one_of_the_document() {
    with_invoice(|good, _| {
        for atcud in ["CSDF7T5H-2", "CSDF7T5H-01", "-1", "1", "0", ""] {
            let result = write(&[Invoice { atcud, ..good }]);
            assert!(
                matches!(result, Err(SaftError::InvalidField("ATCUD"))),
                "{atcud}"
            );
        }
    });
}

const fn tax(tax_region: TaxRegion, vat_category: VatCategory, vat_percent: u32) -> LineTax {
    LineTax {
        tax_region,
        vat_category,
        vat_percent: Decimal::from_parts(vat_percent, 0, 0, false, 0),
    }
}

const NORMAL: LineTax = tax(TaxRegion::MAINLAND, VatCategory::Normal, 23);
const REDUCED: LineTax = tax(TaxRegion::MAINLAND, VatCategory::Reduced, 6);
const EXEMPT: LineTax = tax(TaxRegion::MAINLAND, VatCategory::Exempt, 0);

const INVOICE: Reference<'static> = Reference::Invoice {
    number: "FT A/1",
    reason: Some("Taxa errada"),
};

/// Exports a note with these lines, which correct `FT A/1`. The totals are the ones of the engine.
fn export_note(kind: InvoiceType, lines: &[VatOnlyLine]) -> Result<Vec<u8>, SaftError> {
    let references = [INVOICE];
    let document_totals = totals(lines)?;
    let lines: Vec<_> = lines
        .iter()
        .map(|line| vat_only(line, &references))
        .collect();
    let number = format!("{} A/1", kind.code());
    write(&[Invoice {
        kind,
        ..invoice(&number, &lines, &document_totals)
    }])
}

fn vat_only<'a>(line: &'a VatOnlyLine, references: &'a [Reference<'a>]) -> InvoiceLine<'a> {
    InvoiceLine {
        line: line.into(),
        product_code: "S1",
        product_description: "Consultoria",
        description: "Correção da taxa de IVA",
        unit: "h",
        tax_point_date: "2026-03-10",
        references,
        exemption: if line.due.vat_category.is_taxed() {
            None
        } else {
            ExemptionReason::from_code("M31")
        },
    }
}

fn correction(quantity: &str, charged: LineTax, due: LineTax, vat: &str) -> VatOnlyLine {
    VatOnlyLine {
        quantity: dec(quantity),
        charged,
        due,
        vat: dec(vat),
    }
}

#[test]
fn a_wrong_rate_is_corrected_with_a_line_that_has_only_vat() {
    // A sale of 1000 euros, as in examples 9, 11, 10 and 8 of Ofício-Circulado n.º 25131/2026.
    const CREDIT: InvoiceType = InvoiceType::CreditNote;
    const DEBIT: InvoiceType = InvoiceType::DebitNote;
    for (kind, charged, due, vat, base, filed) in [
        (CREDIT, NORMAL, REDUCED, "170.00", "2833.3333333", REDUCED),
        (DEBIT, REDUCED, NORMAL, "170.00", "739.1304348", NORMAL),
        (DEBIT, EXEMPT, NORMAL, "230.00", "1000", NORMAL),
        (CREDIT, NORMAL, EXEMPT, "230.00", "1000", NORMAL),
    ] {
        let file = export_note(kind, &[correction("1", charged, due, vat)]).unwrap();
        assert_eq!(problems(&file), Vec::<String>::new());
        let xml = windows_1252(&file);
        assert_eq!(values(&xml, "TaxBase"), [base]);
        // The assertions of the schema want both at zero.
        assert_eq!(values(&xml, "UnitPrice"), ["0"]);
        let (used, unused) = match kind {
            InvoiceType::CreditNote => ("DebitAmount", "CreditAmount"),
            _ => ("CreditAmount", "DebitAmount"),
        };
        assert_eq!(values(&xml, used), ["0"]);
        assert_eq!(values(&xml, unused), Vec::<&str>::new());
        let line = xml.split("<Line>").nth(1).unwrap();
        assert_eq!(values(line, "TaxCountryRegion"), [filed.tax_region.code()]);
        assert_eq!(values(line, "TaxCode"), [filed.vat_category.code()]);
        assert_eq!(
            values(line, "TaxPercentage"),
            [filed.vat_percent.to_string()]
        );
        // The schema refuses a reason next to a rate that isn't zero.
        assert_eq!(values(line, "TaxExemptionCode"), Vec::<&str>::new());
        assert_eq!(values(line, "TaxPayable"), [vat]);
        assert_eq!(values(line, "NetTotal"), ["0.00"]);
        assert_eq!(values(line, "GrossTotal"), [vat]);
        // TaxBase isn't revenue (4.1.4.19.8), so it doesn't count here either.
        assert_eq!(values(&xml, "TotalDebit"), ["0.00"]);
        assert_eq!(values(&xml, "TotalCredit"), ["0.00"]);
    }
}

#[test]
fn quantity_times_base_times_rate_gives_the_vat_of_every_line() {
    // The formula of the AT, in frequently asked question 2958.
    let quantities = ["1", "3", "0.001", "7.77", "123456789.123", "99999999999"];
    let vats = ["0.01", "0.07", "170", "26.5", "999999999.99"];
    for quantity in quantities {
        for vat in vats {
            for (kind, charged, due) in [
                (InvoiceType::CreditNote, NORMAL, REDUCED),
                (InvoiceType::DebitNote, REDUCED, NORMAL),
                (InvoiceType::CreditNote, NORMAL, EXEMPT),
            ] {
                let file = export_note(kind, &[correction(quantity, charged, due, vat)]).unwrap();
                assert_eq!(problems(&file), Vec::<String>::new());
                let xml = windows_1252(&file);
                let line = xml.split("<Line>").nth(1).unwrap();
                let read = |name| dec(values(line, name)[0]);
                let ours = read("Quantity") * read("TaxBase") * read("TaxPercentage")
                    / Decimal::ONE_HUNDRED;
                let error = (ours - dec(vat)).abs();
                // A thousand lines together are still far from half a cent.
                assert!(error < dec("0.000001"), "{quantity} {vat}: {error}");
            }
        }
    }
}

#[test]
fn a_line_without_cents_to_correct_has_a_base_of_zero() {
    let line = |vat| correction("1", NORMAL, REDUCED, vat);
    let file = export_note(InvoiceType::CreditNote, &[line("0.01"), line("0")]).unwrap();
    assert_eq!(problems(&file), Vec::<String>::new());
    let xml = windows_1252(&file);
    // 0.1666667 x 6% = 0.01, and 0 x 6% = 0.
    assert_eq!(values(&xml, "TaxBase"), ["0.1666667", "0"]);
    assert_eq!(values(&xml, "TaxPayable"), ["0.01"]);
    // They're still two lines at the right rate.
    assert_eq!(
        values(&xml, "TaxPercentage")[..],
        ["23", "6", "0", "0", "6", "6"]
    );
}

#[test]
fn a_note_that_corrects_nothing_does_not_fit() {
    // The totals may come from somewhere else, such as a database, so they don't stop it.
    let nothing = correction("1", NORMAL, REDUCED, "0");
    let one_cent = correction("1", NORMAL, REDUCED, "0.01");
    let document_totals = totals([&one_cent]).unwrap();
    let references = [INVOICE];
    for (lines, accepted) in [
        (&[&nothing][..], false),
        (&[&nothing, &nothing], false),
        (&[&nothing, &one_cent], true),
    ] {
        let lines: Vec<_> = lines
            .iter()
            .map(|line| vat_only(line, &references))
            .collect();
        let note = Invoice {
            kind: InvoiceType::CreditNote,
            ..invoice("NC A/1", &lines, &document_totals)
        };
        let result = note.check();
        assert_eq!(result.is_ok(), accepted, "{result:?}");
        let error = TotalsError::InvalidVatCorrection;
        assert!(accepted || matches!(result, Err(SaftError::Totals(it)) if it == error));
    }
}

#[test]
fn a_note_corrects_something_in_each_invoice() {
    let nothing = correction("1", NORMAL, REDUCED, "0");
    let one_cent = correction("1", NORMAL, REDUCED, "0.01");
    let document_totals = totals([&one_cent, &nothing]).unwrap();
    let other = Reference::Invoice {
        number: "FT A/2",
        reason: Some("Taxa errada"),
    };
    let (first, second) = ([INVOICE], [other]);
    for (lines, accepted) in [
        // Nothing changes in FT A/2, in any order.
        (
            vec![vat_only(&one_cent, &first), vat_only(&nothing, &second)],
            false,
        ),
        (
            vec![vat_only(&nothing, &second), vat_only(&one_cent, &first)],
            false,
        ),
        // Each one has its cent.
        (
            vec![vat_only(&one_cent, &first), vat_only(&one_cent, &second)],
            true,
        ),
        (
            vec![
                vat_only(&one_cent, &first),
                vat_only(&nothing, &first),
                vat_only(&one_cent, &second),
            ],
            true,
        ),
    ] {
        let note = Invoice {
            kind: InvoiceType::CreditNote,
            ..invoice("NC A/1", &lines, &document_totals)
        };
        let result = note.check();
        assert_eq!(result.is_ok(), accepted, "{result:?}");
    }
}

#[test]
fn too_much_vat_goes_in_a_credit_note_and_too_little_in_a_debit_note() {
    // Ofício-Circulado n.º 25131/2026, points 23 and 25.
    let too_much = correction("1", NORMAL, REDUCED, "170");
    let too_little = correction("1", REDUCED, NORMAL, "170");
    for (kind, line, accepted) in [
        (InvoiceType::CreditNote, too_much, true),
        (InvoiceType::CreditNote, too_little, false),
        (InvoiceType::DebitNote, too_little, true),
        (InvoiceType::DebitNote, too_much, false),
        // Only a note can correct an invoice.
        (InvoiceType::Invoice, too_much, false),
        (InvoiceType::Invoice, too_little, false),
        (InvoiceType::InvoiceReceipt, too_little, false),
        (InvoiceType::SimplifiedInvoice, too_little, false),
    ] {
        let result = export_note(kind, &[line]);
        assert_eq!(result.is_ok(), accepted, "{kind:?} {line:?}");
        assert!(accepted || matches!(result, Err(SaftError::InvalidField("TaxBase"))));
    }
}

#[test]
fn a_correction_to_exempt_needs_a_reason() {
    // The document has to give it (Despacho n.º 8632/2014, 3.2.6), even if SAF-T has no room.
    let reason = ExemptionReason::from_code("M31");
    let references = [INVOICE];
    for (due, exemption, accepted) in [
        (EXEMPT, reason, true),
        (EXEMPT, None, false),
        (REDUCED, None, true),
        (REDUCED, reason, false),
    ] {
        let line = correction("1", NORMAL, due, "1");
        let document_totals = totals([&line]).unwrap();
        let lines = [InvoiceLine {
            exemption,
            ..vat_only(&line, &references)
        }];
        let result = Invoice {
            kind: InvoiceType::CreditNote,
            ..invoice("NC A/1", &lines, &document_totals)
        }
        .check();
        assert_eq!(result.is_ok(), accepted, "{due:?} {exemption:?}");
        assert!(accepted || matches!(result, Err(SaftError::InvalidField("TaxExemptionCode"))));
    }
}

#[test]
fn a_vat_only_line_says_which_invoice_it_corrects() {
    // A period is only for volume discounts. AT, frequently asked question 2958: "os documentos
    // retificativos de fatura devem referenciar a fatura implícita".
    let line = correction("1", NORMAL, REDUCED, "170");
    let document_totals = totals([&line]).unwrap();
    let period = Reference::Period("2026");
    for (references, accepted) in [
        (&[INVOICE][..], true),
        (&[period], false),
        (&[INVOICE, period], false),
        (&[], false),
        // The difference is rounded in each invoice, so a line can't be of two.
        (&[INVOICE, INVOICE], false),
    ] {
        let lines = [vat_only(&line, references)];
        let result = Invoice {
            kind: InvoiceType::CreditNote,
            ..invoice("NC A/1", &lines, &document_totals)
        }
        .check();
        assert_eq!(result.is_ok(), accepted, "{references:?}");
        assert!(accepted || matches!(result, Err(SaftError::InvalidField("References"))));
    }
}

#[test]
fn a_note_can_have_vat_only_lines_next_to_others() {
    let sale = line("1", "100", "0", VatCategory::Normal);
    let fix = correction("2", NORMAL, REDUCED, "34");
    let document_totals = totals([AnyLine::Sale(&sale), AnyLine::VatOnly(&fix)]).unwrap();
    let references = [Reference::Invoice {
        number: "FT A/1",
        reason: Some("Devolução e taxa errada"),
    }];
    let lines = [
        InvoiceLine {
            references: &references,
            ..invoice_line(&sale)
        },
        vat_only(&fix, &references),
    ];
    let note = Invoice {
        kind: InvoiceType::CreditNote,
        ..invoice("NC A/1", &lines, &document_totals)
    };
    let cancelled = Invoice {
        number: "NC A/2",
        atcud: "CSDF7T5H-2",
        status: StatusChange {
            status: InvoiceStatus::Cancelled,
            ..note.status
        },
        ..note
    };
    // A cancelled one is exported whole (AT, frequently asked question 2798).
    let file = write(&[note, cancelled]).unwrap();
    assert_eq!(problems(&file), Vec::<String>::new());
    let xml = windows_1252(&file);
    let base = "283.3333333";
    assert_eq!(values(&xml, "TaxBase"), [base, base]);
    assert_eq!(values(&xml, "DebitAmount"), ["100", "0", "100", "0"]);
    assert_eq!(values(&xml, "TaxPayable"), ["57.00", "57.00"]);
    assert_eq!(values(&xml, "NetTotal"), ["100.00", "100.00"]);
    assert_eq!(values(&xml, "TotalDebit"), ["100.00"]);
    assert_eq!(values(&xml, "NumberOfEntries"), ["2"]);
}

#[test]
fn the_rate_of_a_vat_only_line_is_in_the_tax_table() {
    let line = correction("1", NORMAL, REDUCED, "170");
    let references = [INVOICE];
    let document_totals = totals([&line]).unwrap();
    let lines = [vat_only(&line, &references)];
    let note = Invoice {
        kind: InvoiceType::CreditNote,
        ..invoice("NC A/1", &lines, &document_totals)
    };
    // This table only has the rate that was charged, 23%, and the line goes under 6%.
    let result = ready(&SalesSummary::default()).invoice(&note);
    assert!(matches!(result, Err(SaftError::NotInTables("TaxCode"))));
}

const RECEIVED: [ReceiptLine<'static>; 1] = [ReceiptLine {
    document: "FT A/1",
    document_kind: Some(InvoiceType::Invoice),
    document_date: "2026-03-10",
    amount: Decimal::from_parts(12300, 0, 0, false, 2),
}];

fn receipt<'a>(number: &'a str, atcud: &'a str, lines: &'a [ReceiptLine<'a>]) -> Receipt<'a> {
    Receipt {
        number,
        atcud,
        status: StatusChange {
            status: InvoiceStatus::Normal,
            date: "2026-04-02T10:00:00",
            reason: None,
            user: "ana",
        },
        date: "2026-04-02",
        user: "ana",
        system_entry_date: "2026-04-02T10:00:00",
        customer_id: "C1",
        separate_vat: false,
        lines,
        payments: &[],
        withholdings: &[],
    }
}

/// Writes a file without invoices and with these receipts.
fn write_receipts(receipts: &[Receipt<'_>]) -> Result<Vec<u8>, SaftError> {
    let mut summary = ReceiptsSummary::default();
    for receipt in receipts {
        summary.add(receipt)?;
    }
    let mut file = Vec::new();
    let mut saft = SaftWriter::new(&mut file, &HEADER)?;
    saft.customer(&CUSTOMER)?;
    saft.start_invoices(&SalesSummary::default())?;
    saft.start_receipts(&summary)?;
    for receipt in receipts {
        saft.receipt(receipt)?;
    }
    saft.finish()?;
    Ok(file)
}

/// One receipt can pay more than one document, in more than one way. The one that doesn't separate the
/// VAT has none, and both totals are the same (AT, frequently asked questions 2791 and 2794).
#[test]
fn a_receipt_says_what_was_received() {
    let lines = [
        ReceiptLine {
            amount: dec("1230"),
            ..RECEIVED[0]
        },
        ReceiptLine {
            document: "ND A/7",
            document_kind: Some(InvoiceType::DebitNote),
            document_date: "2025-12-30",
            amount: dec("10.5"),
        },
    ];
    let payments = [("TB", "1000", "2026-04-01"), ("NU", "10.50", "2026-04-02")];
    let payments = payments.map(|(mechanism, amount, date)| Payment {
        mechanism,
        amount: dec(amount),
        date,
    });
    let withheld = [Withholding {
        kind: "IRS",
        description: "Artigo 101.º do CIRS",
        amount: dec("230"),
    }];
    let receipt = Receipt {
        payments: &payments,
        withholdings: &withheld,
        ..receipt("RG A/1", "RGDF7T5H-1", &lines)
    };
    let file = write_receipts(&[receipt]).unwrap();
    assert_eq!(problems(&file), Vec::<String>::new());
    let xml = windows_1252(&file);
    for (element, expected) in [
        ("PaymentRefNo", &["RG A/1"][..]),
        ("ATCUD", &["RGDF7T5H-1"]),
        ("TransactionDate", &["2026-04-02"]),
        ("PaymentType", &["RG"]),
        ("PaymentStatus", &["N"]),
        ("SourcePayment", &["P"]),
        ("PaymentMechanism", &["TB", "NU"]),
        ("PaymentAmount", &["1000.00", "10.50"]),
        ("OriginatingON", &["FT A/1", "ND A/7"]),
        ("InvoiceDate", &["2026-03-10", "2025-12-30"]),
        ("CreditAmount", &["1230.00", "10.50"]),
        ("DebitAmount", &[]),
        ("TaxType", &[]),
        ("TaxPayable", &["0.00"]),
        ("NetTotal", &["1240.50"]),
        // What was withheld doesn't change it (4.4.4.15.3).
        ("GrossTotal", &["1240.50"]),
        ("WithholdingTaxAmount", &["230.00"]),
        ("NumberOfEntries", &["0", "1"]),
        ("TotalDebit", &["0.00", "0.00"]),
        ("TotalCredit", &["0.00", "1240.50"]),
    ] {
        assert_eq!(values(&xml, element), expected, "{element}");
    }
}

/// It may be an invoice of another program, or one that nobody knows any more. Then the AT says to write
/// something like `Omisso`, with 1900-01-01 or the date of the receipt (frequently asked question 2790).
#[test]
fn a_receipt_can_be_of_a_document_from_somewhere_else() {
    for (document, document_date) in [
        ("2025/123", "2025-11-30"),
        ("Omisso", "1900-01-01"),
        ("Fatura n.º 7 & anexos", "2026-04-02"),
    ] {
        let lines = [ReceiptLine {
            document,
            document_kind: None,
            document_date,
            ..RECEIVED[0]
        }];
        let file = write_receipts(&[receipt("RG A/1", "RGDF7T5H-1", &lines)]).unwrap();
        assert_eq!(problems(&file), Vec::<String>::new());
        let xml = windows_1252(&file).replace("&amp;", "&");
        assert_eq!(values(&xml, "OriginatingON"), [document]);
        assert_eq!(values(&xml, "InvoiceDate"), [document_date]);
    }
}

/// The AT says that a receipt can have this tax (frequently asked questions 2794 and 2795), but its own
/// schema wants a reason of exemption next to it.
#[test]
fn the_schema_refuses_the_tax_that_the_at_suggests() {
    let good = write_receipts(&[receipt("RG A/1", "RGDF7T5H-1", &RECEIVED)]).unwrap();
    assert_eq!(problems(&good), Vec::<String>::new());
    let tax = "</CreditAmount>\n<Tax><TaxType>NS</TaxType><TaxCountryRegion>PT</TaxCountryRegion>\
        <TaxCode>NA</TaxCode><TaxPercentage>0</TaxPercentage></Tax>";
    let bad = windows_1252(&good).replace("</CreditAmount>", tax);
    assert!(!problems(bad.as_bytes()).is_empty());
}

/// 4.4.1 to 4.4.3.
#[test]
fn cancelled_receipts_count_but_do_not_add_up() {
    let cancelled = Receipt {
        status: StatusChange {
            status: InvoiceStatus::Cancelled,
            date: "2026-04-03T09:00:00",
            reason: Some("Engano no valor"),
            user: "rui",
        },
        ..receipt("RG A/2", "RGDF7T5H-2", &RECEIVED)
    };
    let good = receipt("RG A/1", "RGDF7T5H-1", &RECEIVED);
    let file = write_receipts(&[good, cancelled]).unwrap();
    assert_eq!(problems(&file), Vec::<String>::new());
    let xml = windows_1252(&file);
    assert_eq!(values(&xml, "NumberOfEntries"), ["0", "2"]);
    assert_eq!(values(&xml, "TotalCredit"), ["0.00", "123.00"]);
    assert_eq!(values(&xml, "PaymentStatus"), ["N", "A"]);
    assert_eq!(values(&xml, "Reason"), ["Engano no valor"]);
    assert_eq!(values(&xml, "GrossTotal"), ["123.00", "123.00"]);
}

/// The sum would take it as money that came in. And the summary stays as it was.
#[test]
fn a_negative_receipt_does_not_count() {
    let mut summary = ReceiptsSummary::default();
    let bad = ReceiptLine {
        amount: dec("-1"),
        ..RECEIVED[0]
    };
    let lines = [RECEIVED[0], bad];
    let result = summary.add(&receipt("RG A/1", "RGDF7T5H-1", &lines));
    assert!(matches!(
        result,
        Err(SaftError::InvalidField("CreditAmount"))
    ));
    assert_eq!(summary, ReceiptsSummary::default());
}

/// The schema doesn't ask for the table (`minOccurs="0"`), and the files without receipts stay as they
/// were.
#[test]
fn without_receipts_there_is_no_table_of_them() {
    let file = write(&[]).unwrap();
    let xml = windows_1252(&file);
    assert!(xml.ends_with("</SalesInvoices>\n</SourceDocuments>\n</AuditFile>\n"));
    assert!(!xml.contains("Payments"));
}

#[test]
fn refuses_receipts_that_the_file_can_not_have() {
    let good = receipt("RG A/1", "RGDF7T5H-1", &RECEIVED);
    let line = RECEIVED[0];
    let with = |lines: &[ReceiptLine<'_>]| {
        let receipt = Receipt { lines, ..good };
        assert_eq!(receipt.check().is_ok(), write_receipts(&[receipt]).is_ok());
        receipt.check().map_err(|error| error.to_string())
    };
    assert_eq!(with(&[line]), Ok(()));
    let invalid = |field: &str| Err(format!("{field} isn't valid in SAF-T"));
    assert_eq!(with(&[]), invalid("Line"));
    for (field, bad) in [
        (
            "OriginatingON",
            ReceiptLine {
                document: &"9".repeat(61),
                document_kind: None,
                ..line
            },
        ),
        (
            "OriginatingON",
            ReceiptLine {
                document: "",
                ..line
            },
        ),
        (
            "InvoiceDate",
            ReceiptLine {
                document_date: "2026-02-30",
                ..line
            },
        ),
        (
            "CreditAmount",
            ReceiptLine {
                amount: dec("-1"),
                ..line
            },
        ),
        (
            "CreditAmount",
            ReceiptLine {
                amount: dec("1.005"),
                ..line
            },
        ),
    ] {
        assert_eq!(with(&[line, bad]), invalid(field));
    }
    let payment = Payment {
        mechanism: "TB",
        amount: dec("1"),
        date: "2026-04-01",
    };
    let withholding = Withholding {
        kind: "IRS",
        description: "Retenção",
        amount: dec("1"),
    };
    for (field, bad) in [
        // Decreto-Lei n.º 71/2013, annex, article 6(3).
        (
            "Tax",
            Receipt {
                separate_vat: true,
                ..good
            },
        ),
        (
            "PaymentRefNo",
            Receipt {
                number: "RG/1",
                ..good
            },
        ),
        (
            "ATCUD",
            Receipt {
                atcud: "RGDF7T5H-2",
                ..good
            },
        ),
        ("ATCUD", Receipt { atcud: "0", ..good }),
        (
            "TransactionDate",
            Receipt {
                date: "2026-04-31",
                ..good
            },
        ),
        (
            "SystemEntryDate",
            Receipt {
                system_entry_date: "2026-04-02",
                ..good
            },
        ),
        ("SourceID", Receipt { user: "", ..good }),
        (
            "CustomerID",
            Receipt {
                customer_id: "",
                ..good
            },
        ),
        (
            "PaymentMechanism",
            Receipt {
                payments: &[Payment {
                    mechanism: "XX",
                    ..payment
                }],
                ..good
            },
        ),
        (
            "PaymentAmount",
            Receipt {
                payments: &[Payment {
                    amount: dec("0.001"),
                    ..payment
                }],
                ..good
            },
        ),
        (
            "PaymentDate",
            Receipt {
                payments: &[Payment {
                    date: "ontem",
                    ..payment
                }],
                ..good
            },
        ),
        (
            "WithholdingTaxType",
            Receipt {
                withholdings: &[Withholding {
                    kind: "IVA",
                    ..withholding
                }],
                ..good
            },
        ),
    ] {
        let error = bad.check().unwrap_err().to_string();
        assert_eq!(Err(error), invalid(field));
    }
}

/// The same rules as for the invoices: in order, without gaps, in the period and with its customer.
#[test]
fn receipts_are_whole_and_in_order() {
    let first = receipt("RG A/1", "RGDF7T5H-1", &RECEIVED);
    let other = |number, atcud| Receipt {
        number,
        atcud,
        ..first
    };
    let error = |receipts: &[Receipt<'_>]| write_receipts(receipts).unwrap_err();
    let second = other("RG A/2", "RGDF7T5H-2");
    let third = other("RG A/3", "RGDF7T5H-3");
    assert!(write_receipts(&[first, second, other("RG B/9", "RGDF7T5B-9")]).is_ok());
    assert!(matches!(
        error(&[first, first]),
        SaftError::Repeated("PaymentRefNo")
    ));
    assert!(matches!(
        error(&[second, first]),
        SaftError::Repeated("PaymentRefNo")
    ));
    assert!(matches!(error(&[first, third]), SaftError::MissingDocument(it) if it == "RG A/2"));
    let late = Receipt {
        date: "2027-01-01",
        ..first
    };
    assert!(matches!(error(&[late]), SaftError::OutsidePeriod));
    let stranger = Receipt {
        customer_id: "C2",
        ..first
    };
    assert!(matches!(
        error(&[stranger]),
        SaftError::NotInTables("CustomerID")
    ));
}

/// 4.4.4.1: an internal code is only of one type of document.
#[test]
fn an_invoice_and_a_receipt_can_not_share_a_code() {
    let line = line("1", "100", "0", VatCategory::Normal);
    let document_totals = totals(std::slice::from_ref(&line)).unwrap();
    let lines = [invoice_line(&line)];
    let invoice = invoice("FT A/1", &lines, &document_totals);
    for (number, is_good) in [("RG B/1", true), ("FT B/1", false)] {
        let receipt = receipt(number, "RGDF7T5H-1", &RECEIVED);
        let (mut sales, mut summary) = (SalesSummary::default(), ReceiptsSummary::default());
        sales.add(&invoice).unwrap();
        summary.add(&receipt).unwrap();
        let mut saft = ready(&sales);
        saft.invoice(&invoice).unwrap();
        saft.start_receipts(&summary).unwrap();
        let result = saft.receipt(&receipt);
        match is_good {
            true => assert!(result.is_ok() && saft.finish().is_ok()),
            false => assert!(matches!(
                result,
                Err(SaftError::InvalidField("PaymentType"))
            )),
        }
    }
}

/// A credit note isn't money that came in, and would go to debit (4.4.4.14.4). An invoice-receipt was
/// paid when it was issued, and would count twice. The text of the number doesn't say what it is: each
/// program has its own codes.
#[test]
fn a_receipt_is_of_something_that_can_be_paid() {
    let kinds = [
        (Some(InvoiceType::Invoice), true),
        (Some(InvoiceType::SimplifiedInvoice), true),
        (Some(InvoiceType::DebitNote), true),
        (Some(InvoiceType::CreditNote), false),
        (Some(InvoiceType::InvoiceReceipt), false),
        (None, true),
    ];
    for (document_kind, is_good) in kinds {
        // The number of a document of this program is one that the file can have.
        for (document, is_number) in [("NC A/1", true), ("Omisso", false)] {
            let lines = [
                RECEIVED[0],
                ReceiptLine {
                    document,
                    document_kind,
                    ..RECEIVED[0]
                },
            ];
            let result = receipt("RG A/1", "RGDF7T5H-1", &lines).check();
            if is_good && (is_number || document_kind.is_none()) {
                result.unwrap();
            } else {
                assert!(matches!(
                    result,
                    Err(SaftError::InvalidField("OriginatingON"))
                ));
            }
        }
    }
}

#[test]
fn receipts_come_after_the_invoices_and_match_their_summary() {
    let one = receipt("RG A/1", "RGDF7T5H-1", &RECEIVED);
    let (none, mut summary) = (ReceiptsSummary::default(), ReceiptsSummary::default());
    summary.add(&one).unwrap();
    let sales = SalesSummary::default();

    // Neither table starts twice, and the invoices don't start after the receipts.
    let mut saft = ready(&sales);
    assert!(matches!(
        saft.start_invoices(&sales),
        Err(SaftError::OutOfOrder)
    ));
    let mut saft = ready(&sales);
    saft.start_receipts(&none).unwrap();
    assert!(matches!(
        saft.start_invoices(&sales),
        Err(SaftError::OutOfOrder)
    ));

    // Before the invoices, before their own table, and twice.
    let mut saft = SaftWriter::new(Vec::new(), &HEADER).unwrap();
    assert!(matches!(
        saft.start_receipts(&none),
        Err(SaftError::OutOfOrder)
    ));
    assert!(matches!(
        ready(&sales).receipt(&one),
        Err(SaftError::OutOfOrder)
    ));
    let mut saft = ready(&sales);
    saft.start_receipts(&none).unwrap();
    assert!(matches!(
        saft.start_receipts(&none),
        Err(SaftError::OutOfOrder)
    ));

    // More, fewer, or invoices that are missing.
    let mut saft = ready(&sales);
    saft.start_receipts(&none).unwrap();
    saft.receipt(&one).unwrap();
    assert!(matches!(saft.finish(), Err(SaftError::SummaryMismatch)));
    let mut saft = ready(&sales);
    saft.start_receipts(&summary).unwrap();
    assert!(matches!(saft.finish(), Err(SaftError::SummaryMismatch)));
    with_invoice(|invoice, _| {
        let mut sales = SalesSummary::default();
        sales.add(&invoice).unwrap();
        let mut saft = ready(&sales);
        assert!(matches!(
            saft.start_receipts(&none),
            Err(SaftError::SummaryMismatch)
        ));
        // And none after the receipts start.
        let mut saft = ready(&SalesSummary::default());
        saft.start_receipts(&none).unwrap();
        assert!(matches!(saft.invoice(&invoice), Err(SaftError::OutOfOrder)));
    });
}

/// It was issued when a percentage was worked out in another order. The other amounts of its line are in the file too.
#[test]
fn writes_a_line_that_an_older_version_issued() {
    let issued = line(
        "0.22874199719693",
        "3.378620983206",
        "99.5",
        VatCategory::Exempt,
    );
    let file = write_lines(&[issued]);
    assert!(file.contains("<CreditAmount>0.0038641625573499786630237879</CreditAmount>"));
}
