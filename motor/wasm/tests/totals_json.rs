// SPDX-License-Identifier: Apache-2.0
use open_fatura_motor_wasm::totals_json;

#[test]
fn takes_and_returns_money_as_text() {
    let lines = r#"[
        {"quantity": "2", "unitPrice": "10.5", "discountPercent": "0", "taxRegion": "PT", "vatCode": "NOR", "vatPercent": "23"},
        {"quantity": "1", "unitPrice": "3.333", "discountPercent": "10", "taxRegion": "PT-AC", "vatCode": "RED", "vatPercent": "4"}
    ]"#;
    // 3.333 less 10% are 2.9997, and only the total is rounded: 28.949688.
    let expected = concat!(
        r#"{"taxes":[{"taxRegion":"PT","vatCode":"NOR","vatPercent":"23","base":"21.00","vat":"4.83"},"#,
        r#"{"taxRegion":"PT-AC","vatCode":"RED","vatPercent":"4","base":"2.9997","vat":"0.119988"}],"#,
        r#""net":"23.9997","vat":"4.949988","gross":"28.95"}"#
    );
    assert_eq!(totals_json(lines), Ok(expected.to_string()));
}

#[test]
fn rejects_json_numbers_because_they_are_floats_in_javascript() {
    let lines = r#"[{"quantity": 2, "unitPrice": "10", "discountPercent": "0", "taxRegion": "PT", "vatCode": "NOR", "vatPercent": "23"}]"#;
    let error = totals_json(lines).expect_err("a number was accepted");
    assert!(error.contains("expected a string"), "{error}");
}

#[test]
fn rejects_text_that_is_not_an_exact_decimal() {
    // The last one has more decimal places than a Decimal can hold.
    for price in [
        "",
        "-",
        ".",
        "1,5",
        "1e3",
        "abc",
        " 1",
        "1_5",
        "1_",
        "+5",
        "5.",
        ".5",
        "1.2.3",
        "1.-2",
        "--1",
        "١",
        "0.12345678901234567890123456789",
    ] {
        let lines = format!(
            r#"[{{"quantity": "1", "unitPrice": "{price}", "discountPercent": "0", "taxRegion": "PT", "vatCode": "NOR", "vatPercent": "23"}}]"#
        );
        let error = totals_json(&lines).expect_err(price);
        assert!(error.contains("not a decimal"), "{price}: {error}");
    }
}

#[test]
fn passes_on_the_reason_a_line_is_refused() {
    let lines = r#"[{"quantity": "-1", "unitPrice": "10", "discountPercent": "0", "taxRegion": "PT", "vatCode": "NOR", "vatPercent": "23"}]"#;
    let error = totals_json(lines).expect_err("a negative quantity was accepted");
    assert!(error.contains("negative"), "{error}");
}

#[test]
fn rejects_unknown_regions_and_codes() {
    for (region, code, reason) in [("PT-XX", "NOR", "tax region"), ("PT", "OUT", "VAT code")] {
        let lines = format!(
            r#"[{{"quantity": "1", "unitPrice": "1", "discountPercent": "0", "taxRegion": "{region}", "vatCode": "{code}", "vatPercent": "23"}}]"#
        );
        let error = totals_json(&lines).expect_err("accepted");
        assert!(error.contains(reason), "{error}");
    }
}
