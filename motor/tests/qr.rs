// SPDX-License-Identifier: Apache-2.0
//! The seven examples in "Especificações Técnicas - Código de Barras Bidimensional", section 5,
//! and the rules in sections 3 and 4.
#![allow(clippy::unwrap_used)]

use open_fatura_motor::{
    Amounts, Decimal, DocumentNumber, InvalidValidationCode, LineTax, QrError, QrFields, TaxRegion,
    TaxSummary, VatCategory, VatOnlyLine, printed_characters, totals,
};

fn dec(value: &str) -> Decimal {
    Decimal::from_str_exact(value).unwrap()
}

/// A signature that only has the four printed characters right. The examples don't give the rest.
fn signature(printed: &str) -> String {
    let mut signature = vec![b'A'; 171];
    for (position, byte) in [0, 10, 20, 30].into_iter().zip(printed.bytes()) {
        signature[position] = byte;
    }
    String::from_utf8(signature).unwrap() + "="
}

fn tax(region: &str, code: &str, base: &str, vat: &str) -> TaxSummary {
    TaxSummary {
        tax_region: TaxRegion::from_code(region).unwrap(),
        vat_category: VatCategory::from_code(code).unwrap(),
        // The rate isn't part of the message.
        vat_percent: Decimal::ZERO,
        base: dec(base),
        vat: dec(vat),
    }
}

/// Fields that every test changes as needed.
fn fields<'a>(taxes: &'a [TaxSummary], signature: &'a str) -> QrFields<'a> {
    QrFields {
        issuer_nif: "123456789",
        customer_tax_id: "999999990",
        customer_country: "PT",
        document_type: "FT",
        status: "N",
        date: "2019-12-31",
        number: "FT AB2019/0035",
        atcud: "CSDF7T5H-0035",
        amounts: Amounts::ByTax(taxes),
        stamp_duty: Decimal::ZERO,
        withheld: Decimal::ZERO,
        signature: Some(signature),
        certificate: 9999,
        other: None,
    }
}

/// A document that shows no amounts.
fn no_values(signature: &str) -> QrFields<'_> {
    QrFields {
        amounts: Amounts::WithoutVat(Decimal::ZERO),
        ..fields(&[], signature)
    }
}

#[test]
fn example_1_invoice_with_three_regions() {
    let taxes = [
        tax("PT", "ISE", "12000", "0"),
        tax("PT", "RED", "15000", "900"),
        tax("PT", "INT", "50000", "6500"),
        tax("PT", "NOR", "80000", "18400"),
        tax("PT", "NS", "100", "0"),
        tax("PT-AC", "ISE", "10000", "0"),
        tax("PT-AC", "RED", "25000.56", "1000.02"),
        tax("PT-AC", "INT", "75000", "6750"),
        tax("PT-AC", "NOR", "100000", "18000"),
        tax("PT-MA", "ISE", "5000", "0"),
        tax("PT-MA", "RED", "12500", "625"),
        tax("PT-MA", "INT", "25000", "3000"),
        tax("PT-MA", "NOR", "40000", "8800"),
    ];
    let signature = signature("kLp0");
    let fields = QrFields {
        stamp_duty: dec("25"),
        withheld: dec("100"),
        other: Some("TB;PT00000000000000000000000;513500.58"),
        ..fields(&taxes, &signature)
    };
    let message = fields.message().unwrap();
    assert_eq!(
        message,
        "A:123456789*B:999999990*C:PT*D:FT*E:N*F:20191231*G:FT AB2019/0035*H:CSDF7T5H-0035\
         *I1:PT*I2:12000.00*I3:15000.00*I4:900.00*I5:50000.00*I6:6500.00*I7:80000.00*I8:18400.00\
         *J1:PT-AC*J2:10000.00*J3:25000.56*J4:1000.02*J5:75000.00*J6:6750.00*J7:100000.00\
         *J8:18000.00*K1:PT-MA*K2:5000.00*K3:12500.00*K4:625.00*K5:25000.00*K6:3000.00\
         *K7:40000.00*K8:8800.00*L:100.00*M:25.00*N:64000.02*O:513600.58*P:100.00*Q:kLp0*R:9999\
         *S:TB;PT00000000000000000000000;513500.58"
    );
    assert_eq!(message.len(), 452);
}

#[test]
fn example_2_simplified_invoice() {
    let taxes = [tax("PT", "NOR", "0.65", "0.15")];
    let signature = signature("YhGV");
    let fields = QrFields {
        document_type: "FS",
        date: "2019-08-12",
        number: "FS CDVF/12345",
        atcud: "CDF7T5HD-12345",
        other: Some("NU;0.80"),
        ..fields(&taxes, &signature)
    };
    let message = fields.message().unwrap();
    assert_eq!(
        message,
        "A:123456789*B:999999990*C:PT*D:FS*E:N*F:20190812*G:FS CDVF/12345*H:CDF7T5HD-12345\
         *I1:PT*I7:0.65*I8:0.15*N:0.15*O:0.80*Q:YhGV*R:9999*S:NU;0.80"
    );
    assert_eq!(message.len(), 141);
}

#[test]
fn example_3_pro_forma_invoice() {
    let taxes = [
        tax("PT", "ISE", "12345.34", "0"),
        tax("PT", "RED", "12532.65", "751.96"),
        tax("PT", "INT", "52789", "6862.57"),
        tax("PT", "NOR", "32425.69", "7457.91"),
    ];
    let signature = signature("r/fY");
    let fields = QrFields {
        issuer_nif: "500000000",
        customer_tax_id: "123456789",
        document_type: "PF",
        date: "2019-01-23",
        number: "PF G2019CB/145789",
        atcud: "HB6FT7RV-145789",
        ..fields(&taxes, &signature)
    };
    let message = fields.message().unwrap();
    assert_eq!(
        message,
        "A:500000000*B:123456789*C:PT*D:PF*E:N*F:20190123*G:PF G2019CB/145789*H:HB6FT7RV-145789\
         *I1:PT*I2:12345.34*I3:12532.65*I4:751.96*I5:52789.00*I6:6862.57*I7:32425.69*I8:7457.91\
         *N:15072.44*O:125165.12*Q:r/fY*R:9999"
    );
    assert_eq!(message.len(), 209);
}

#[test]
fn example_4_transport_document_without_values() {
    let signature = signature("5uIg");
    let fields = QrFields {
        issuer_nif: "500000000",
        customer_tax_id: "123456789",
        document_type: "GT",
        date: "2019-07-20",
        number: "GT G234CB/50987",
        atcud: "GTVX4Y8B-50987",
        ..no_values(&signature)
    };
    let message = fields.message().unwrap();
    assert_eq!(
        message,
        "A:500000000*B:123456789*C:PT*D:GT*E:N*F:20190720*G:GT G234CB/50987*H:GTVX4Y8B-50987\
         *I1:0*N:0.00*O:0.00*Q:5uIg*R:9999"
    );
    assert_eq!(message.len(), 116);
}

#[test]
fn example_5_foreign_vat() {
    let taxes = [tax("FR", "NOR", "100", "20")];
    let signature = signature("YJRE");
    let fields = QrFields {
        customer_tax_id: "4443332215",
        customer_country: "FR",
        date: "2019-05-26",
        number: "ABC BNH/4561",
        atcud: "DK5ZJ2HN-4561",
        ..fields(&taxes, &signature)
    };
    let message = fields.message().unwrap();
    assert_eq!(
        message,
        "A:123456789*B:4443332215*C:FR*D:FT*E:N*F:20190526*G:ABC BNH/4561*H:DK5ZJ2HN-4561\
         *I1:FR*I7:100.00*I8:20.00*N:20.00*O:120.00*Q:YJRE*R:9999"
    );
    assert_eq!(message.len(), 136);
}

#[test]
fn example_6_debit_note_with_vat_only() {
    let taxes = [tax("PT-MA", "INT", "0", "26.50")];
    let signature = signature("h1rB");
    let fields = QrFields {
        customer_tax_id: "500000000",
        document_type: "ND",
        date: "2019-02-16",
        number: "M1F KLG/6145",
        atcud: "RQD8L6DG-6145",
        ..fields(&taxes, &signature)
    };
    // The AT prints this example with a space after "G:" and "H:", and counts 129 characters.
    // Rule 3 a) says there are none.
    assert_eq!(
        fields.message().unwrap(),
        "A:123456789*B:500000000*C:PT*D:ND*E:N*F:20190216*G:M1F KLG/6145*H:RQD8L6DG-6145\
         *I1:PT-MA*I6:26.50*N:26.50*O:26.50*Q:h1rB*R:9999"
    );
}

#[test]
fn a_vat_only_line_gives_the_summary_of_example_6() {
    // 331.25 euros charged at 4% instead of 12% are 26.50 euros short.
    let madeira = |vat_category, vat_percent| LineTax {
        tax_region: TaxRegion::MADEIRA,
        vat_category,
        vat_percent,
    };
    let line = VatOnlyLine {
        quantity: Decimal::ONE,
        charged: madeira(VatCategory::Reduced, Decimal::from(4)),
        due: madeira(VatCategory::Intermediate, Decimal::from(12)),
        vat: Decimal::new(2650, 2),
    };
    let taxes = totals([&line]).unwrap().taxes;
    let signature = signature("h1rB");
    let message = fields(&taxes, &signature).message().unwrap();
    let amounts: Vec<&str> = message
        .split('*')
        .filter(|field| field.starts_with(['I', 'N', 'O']))
        .collect();
    assert_eq!(amounts, ["I1:PT-MA", "I6:26.50", "N:26.50", "O:26.50"]);
}

#[test]
fn example_7_margin_scheme() {
    let taxes = [
        tax("PT-AC", "NOR", "50", "9"),
        tax("PT-AC", "NS", "1000", "0"),
    ];
    let signature = signature("d8/K");
    let fields = QrFields {
        issuer_nif: "500000000",
        customer_tax_id: "123456789",
        date: "2019-11-24",
        number: "NF 19A/789145",
        atcud: "JL9DS4TT-789145",
        ..fields(&taxes, &signature)
    };
    // As in example 6, the AT prints and counts spaces that its own rule forbids.
    assert_eq!(
        fields.message().unwrap(),
        "A:500000000*B:123456789*C:PT*D:FT*E:N*F:20191124*G:NF 19A/789145*H:JL9DS4TT-789145\
         *I1:PT-AC*I7:50.00*I8:9.00*L:1000.00*N:9.00*O:1059.00*Q:d8/K*R:9999"
    );
}

/// The part of the message between the ATCUD and the signature.
fn amounts(taxes: &[TaxSummary]) -> String {
    let message = fields(taxes, &signature("AAAA")).message().unwrap();
    let start = message.find("*I1:").unwrap() + 1;
    message[start..message.find("*Q:").unwrap()].to_string()
}

#[test]
fn rates_of_the_same_kind_are_added_together() {
    // A document can have the old and the new rate when a rate changes.
    let taxes = [tax("PT", "RED", "100", "5"), tax("PT", "RED", "100", "4")];
    assert_eq!(amounts(&taxes), "I1:PT*I3:200.00*I4:9.00*N:9.00*O:209.00");
}

#[test]
fn a_line_given_for_free_still_shows_its_rate() {
    let taxes = [tax("PT", "NOR", "0", "0")];
    assert_eq!(amounts(&taxes), "I1:PT*I7:0.00*I8:0.00*N:0.00*O:0.00");
}

#[test]
fn a_document_not_subject_to_vat_still_has_a_region() {
    let taxes = [tax("PT-AC", "NS", "100", "0")];
    assert_eq!(amounts(&taxes), "I1:PT-AC*L:100.00*N:0.00*O:100.00");
}

#[test]
fn lines_not_subject_to_vat_do_not_add_a_region() {
    let taxes = [tax("PT", "NS", "5", "0"), tax("PT-MA", "NOR", "100", "22")];
    assert_eq!(
        amounts(&taxes),
        "I1:PT-MA*I7:100.00*I8:22.00*L:5.00*N:22.00*O:127.00"
    );
}

#[test]
fn refuses_more_than_three_regions() {
    let taxes = ["ES", "FR", "PT", "PT-AC"].map(|region| tax(region, "NOR", "1", "0.20"));
    let signature = signature("AAAA");
    assert_eq!(
        fields(&taxes, &signature).message(),
        Err(QrError::TooManyRegions)
    );
}

#[test]
fn refuses_fields_that_break_the_message() {
    let signature = signature("AAAA");
    let good = no_values(&signature);
    assert!(good.message().is_ok());
    let long = "1".repeat(31);
    let long_other = "1".repeat(66);
    let cases = [
        (
            "A",
            QrFields {
                issuer_nif: "PT123456789",
                ..good
            },
        ),
        (
            "A",
            QrFields {
                issuer_nif: "12345678",
                ..good
            },
        ),
        (
            "B",
            QrFields {
                customer_tax_id: "",
                ..good
            },
        ),
        (
            "B",
            QrFields {
                customer_tax_id: "1*2",
                ..good
            },
        ),
        (
            "B",
            QrFields {
                customer_tax_id: "12 34",
                ..good
            },
        ),
        (
            "B",
            QrFields {
                customer_tax_id: &long,
                ..good
            },
        ),
        (
            "C",
            QrFields {
                customer_country: "Portugal",
                ..good
            },
        ),
        (
            "D",
            QrFields {
                document_type: "FTX",
                ..good
            },
        ),
        (
            "E",
            QrFields {
                status: "NN",
                ..good
            },
        ),
        (
            "F",
            QrFields {
                date: "20191231",
                ..good
            },
        ),
        (
            "G",
            QrFields {
                number: "FT A*B/1",
                ..good
            },
        ),
        (
            "G",
            QrFields {
                number: "FT 1",
                ..good
            },
        ),
        ("H", QrFields { atcud: "", ..good }),
        (
            "H",
            QrFields {
                atcud: "CSDF7T5H-36",
                ..good
            },
        ),
        (
            "Q",
            QrFields {
                signature: Some("AAAA"),
                ..good
            },
        ),
        (
            "R",
            QrFields {
                certificate: 10_000,
                ..good
            },
        ),
        (
            "S",
            QrFields {
                other: Some("a*b"),
                ..good
            },
        ),
        (
            "S",
            QrFields {
                other: Some("a\nb"),
                ..good
            },
        ),
        (
            "S",
            QrFields {
                other: Some(""),
                ..good
            },
        ),
        (
            "S",
            QrFields {
                other: Some(&long_other),
                ..good
            },
        ),
    ];
    for (code, fields) in cases {
        assert_eq!(
            fields.message(),
            Err(QrError::InvalidField(code)),
            "{fields:?}"
        );
    }
}

#[test]
fn accepts_an_unknown_country() {
    let signature = signature("AAAA");
    let fields = QrFields {
        customer_country: "Desconhecido",
        ..no_values(&signature)
    };
    assert!(fields.message().unwrap().contains("*C:Desconhecido*"));
}

#[test]
fn refuses_amounts_that_are_negative_or_should_be_in_cents() {
    let signature = signature("AAAA");
    for (base, vat) in [("-1", "0"), ("1", "-0.23"), ("0.001", "-0.001")] {
        let taxes = [tax("PT", "NOR", base, vat)];
        assert_eq!(
            fields(&taxes, &signature).message(),
            Err(QrError::InvalidField("I")),
            "{base} {vat}"
        );
    }
    let bad = QrFields {
        stamp_duty: dec("-1"),
        ..no_values(&signature)
    };
    assert_eq!(bad.message(), Err(QrError::InvalidField("M")));
    let bad = QrFields {
        withheld: dec("0.001"),
        ..no_values(&signature)
    };
    assert_eq!(bad.message(), Err(QrError::InvalidField("P")));
}

/// Especificações técnicas do código QR, 3 c). The total is rounded once: 3.38 and 0.14 would be 3.52.
#[test]
fn amounts_have_two_places_whatever_the_document_has() {
    let signature = signature("AAAA");
    let taxes = [tax("PT", "INT", "3.375", "0.135")];
    let message = fields(&taxes, &signature).message().unwrap();
    assert!(
        message.contains("*I5:3.38*I6:0.14*N:0.14*O:3.51*"),
        "{message}"
    );
}

#[test]
fn the_atcud_joins_the_validation_code_and_the_sequence() {
    // Zeros on the left stay (Portaria n.º 195/2020, article 3(3)).
    let number = DocumentNumber::parse("FT AB2019/0035").unwrap();
    assert_eq!(number.atcud("CSDF7T5H"), Ok("CSDF7T5H-0035".to_string()));
    for code in [
        "",
        "CSDF7T5",
        "CSDF-7T5H",
        "CSDF*7T5H",
        "CSDF 7T5H",
        "ÇSDF7T5HX",
    ] {
        assert_eq!(number.atcud(code), Err(InvalidValidationCode), "{code}");
    }
}

#[test]
fn prints_characters_1_11_21_and_31_of_the_signature() {
    assert_eq!(
        printed_characters(&signature("kLp0")),
        Some("kLp0".to_string())
    );
    assert_eq!(printed_characters("0"), None);
    assert_eq!(printed_characters(&"é".repeat(86)), None);
}

#[test]
fn a_total_without_vat_details_has_no_region() {
    let signature = signature("AAAA");
    let fields = QrFields {
        amounts: Amounts::WithoutVat(dec("100")),
        ..no_values(&signature)
    };
    let message = fields.message().unwrap();
    assert!(message.contains("*I1:0*L:100.00*N:0.00*O:100.00*Q:"));
}

#[test]
fn receipts_have_no_signature_to_show() {
    for document_type in ["RC", "RG"] {
        let fields = QrFields {
            document_type,
            signature: None,
            ..no_values("")
        };
        assert!(
            fields.message().unwrap().ends_with("*Q:0*R:9999"),
            "{document_type}"
        );
    }
    let invoice = QrFields {
        signature: None,
        ..no_values("")
    };
    assert_eq!(invoice.message(), Err(QrError::InvalidField("Q")));
}

#[test]
fn shows_the_status_the_document_was_created_with() {
    let signature = signature("AAAA");
    for status in ["N", "S", "R", "T"] {
        assert!(
            QrFields {
                status,
                ..no_values(&signature)
            }
            .message()
            .is_ok(),
            "{status}"
        );
    }
    // Cancelled and invoiced come later, and a reprint can't change the code.
    for status in ["A", "F", "X", "n", ""] {
        let fields = QrFields {
            status,
            ..no_values(&signature)
        };
        assert_eq!(
            fields.message(),
            Err(QrError::InvalidField("E")),
            "{status}"
        );
    }
}

#[test]
fn refuses_vat_in_groups_that_do_not_show_it() {
    let signature = signature("AAAA");
    for code in ["ISE", "NS"] {
        let taxes = [tax("PT", code, "1000", "187")];
        assert_eq!(
            fields(&taxes, &signature).message(),
            Err(QrError::InvalidField("I")),
            "{code}"
        );
    }
}

#[test]
fn zero_never_has_a_minus_sign() {
    let zero = -Decimal::ZERO;
    let taxes = [TaxSummary {
        base: zero,
        vat: zero,
        ..tax("PT", "NOR", "0", "0")
    }];
    let signature = signature("AAAA");
    let fields = QrFields {
        stamp_duty: zero,
        withheld: zero,
        ..fields(&taxes, &signature)
    };
    let message = fields.message().unwrap();
    assert!(message.contains("*I1:PT*I7:0.00*I8:0.00*N:0.00*O:0.00*Q:"));
}

#[test]
fn refuses_an_empty_list_of_taxes() {
    let signature = signature("AAAA");
    assert_eq!(
        fields(&[], &signature).message(),
        Err(QrError::InvalidField("I"))
    );
}
