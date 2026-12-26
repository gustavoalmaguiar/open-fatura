// SPDX-License-Identifier: Apache-2.0
//! Validates what `SaftWriter` writes with the official schema, XSD 1.1 assertions included.
//! Run `scripts/fetch-official-files.sh` first.
#![allow(clippy::unwrap_used)]

use open_fatura_motor::saft::{
    Address, Customer, Header, Invoice, InvoiceLine, InvoiceStatus, InvoiceType, Payment, Product,
    ProductType, Reference, SaftError, SaftWriter, SalesSummary, StatusChange, TaxTableEntry,
    Withholding,
};
use open_fatura_motor::{Decimal, ExemptionReason, Line, TaxRegion, Totals, VatCategory, totals};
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
};

const CUSTOMER: Customer<'static> = Customer {
    id: "C1",
    tax_id: "999999990",
    name: "Consumidor final",
    address: Address::UNKNOWN,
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
        line,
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
    let mut summary = SalesSummary::default();
    for invoice in invoices {
        summary.add(invoice)?;
    }
    let mut file = Vec::new();
    let mut saft = SaftWriter::new(&mut file, &HEADER)?;
    saft.customer(&CUSTOMER)?;
    saft.product(&PRODUCT)?;
    for (vat_category, percent) in [
        (VatCategory::Normal, "23"),
        (VatCategory::Exempt, "0"),
        (VatCategory::NotSubject, "0"),
    ] {
        saft.tax(&TaxTableEntry {
            tax_region: TaxRegion::MAINLAND,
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
    assert_eq!(values(&xml, "TaxPayable"), ["24.78"]);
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
    let references = [Reference {
        number: Some("FT A/1"),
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

#[test]
fn cancelled_documents_count_but_do_not_add_up() {
    let line = line("1", "100", "0", VatCategory::Normal);
    let document_totals = totals(std::slice::from_ref(&line)).unwrap();
    let lines = [invoice_line(&line)];
    let good = invoice("FT A/1", &lines, &document_totals);
    let cancelled = Invoice {
        number: "FT A/2",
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
    let file = write(&[receipt]).unwrap();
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
        field(write(&[Invoice {
            signature: Some(("AAAA", 1)),
            ..good
        }])),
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
            ..good_line.line.clone()
        };
        let lines = [InvoiceLine {
            line: &azores,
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
fn refuses_repeated_records() {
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
        for (first, second, accepted) in [
            ("FT A/1", "FT A/1", false),
            ("FT A/2", "FT A/1", false),
            ("FT A/1", "FT A/2", true),
            ("FT A/1", "FT B/1", true),
        ] {
            let mut saft = ready(&SalesSummary::default());
            saft.invoice(&Invoice {
                number: first,
                ..good
            })
            .unwrap();
            let result = saft.invoice(&Invoice {
                number: second,
                ..good
            });
            assert_eq!(result.is_ok(), accepted, "{first} {second}");
            assert!(accepted || matches!(result, Err(SaftError::Repeated("InvoiceNo"))));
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
        for kind in [InvoiceType::CreditNote, InvoiceType::DebitNote] {
            let export = |references: &[Reference<'_>]| {
                let lines = [InvoiceLine {
                    references,
                    ..good_line
                }];
                write(&[Invoice {
                    kind,
                    number: "N A/1",
                    lines: &lines,
                    ..good
                }])
            };
            for bad in [
                &[][..],
                &[Reference {
                    number: None,
                    reason: None,
                }],
            ] {
                let result = export(bad);
                assert!(matches!(result, Err(SaftError::InvalidField("References"))));
            }
            // A discount on a period corrects no invoice in particular, as in 2T A/2 in the AT
            // demo file.
            let period = Reference {
                number: None,
                reason: Some("2026-01-01 / 2026-03-31"),
            };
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
