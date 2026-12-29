// SPDX-License-Identifier: Apache-2.0
//! Recalculates and verifies the documents in the demo SAF-T published by the AT.
//! Run `scripts/fetch-official-files.sh` first.
#![allow(clippy::unwrap_used)]

use open_fatura_motor::{
    Decimal, DocumentNumber, IssuedDocument, Line, PublicKey, SeriesProblem, SeriesVerifier,
    SignatureError, SignedFields, TaxRegion, VatCategory, to_cents, totals,
};
use quick_xml::{Reader, events::Event};
use std::collections::HashMap;

/// Reads a file downloaded by `scripts/fetch-official-files.sh`.
fn official(name: &str) -> String {
    let path = format!("{}/../.cache/at/{name}", env!("CARGO_MANIFEST_DIR"));
    let bytes = std::fs::read(path).expect("run scripts/fetch-official-files.sh first");
    // The demo file is Windows-1252. Only ASCII fields are used, so Latin-1 is enough.
    bytes.into_iter().map(char::from).collect()
}

#[derive(Default)]
struct Document {
    kind: String,
    /// The elements directly under the document, such as `Hash`.
    fields: HashMap<String, String>,
    lines: Vec<HashMap<String, String>>,
    totals: HashMap<String, String>,
}

fn documents() -> Vec<Document> {
    let is_document = |name: &str| matches!(name, "Invoice" | "StockMovement" | "WorkDocument");
    let xml = official("saft-demo.xml");
    let mut reader = Reader::from_str(&xml);
    let (mut found, mut path, mut text) = (Vec::new(), Vec::<String>::new(), String::new());
    loop {
        match reader.read_event().unwrap() {
            Event::Start(tag) => {
                let name = tag.name().as_ref().to_string();
                if is_document(&name) {
                    found.push(Document {
                        kind: name.clone(),
                        ..Document::default()
                    });
                } else if name == "Line" && path.last().is_some_and(|p| is_document(p)) {
                    found.last_mut().unwrap().lines.push(HashMap::new());
                }
                path.push(name);
                text.clear();
            }
            Event::Text(part) => text.push_str(&part),
            Event::End(_) => {
                let name = path.pop().unwrap();
                let Some(at) = path.iter().position(|p| is_document(p)) else {
                    continue;
                };
                let document = found.last_mut().unwrap();
                let value = std::mem::take(&mut text);
                match path.get(at + 1).map(String::as_str) {
                    None => document.fields.insert(name, value),
                    Some("Line") => document.lines.last_mut().unwrap().insert(name, value),
                    Some("DocumentTotals") => document.totals.insert(name, value),
                    _ => None,
                };
            }
            Event::Eof => return found,
            _ => {}
        }
    }
}

fn dec(value: &str) -> Decimal {
    Decimal::from_str_exact(value).unwrap()
}

#[test]
fn matches_every_vat_invoice_in_the_at_demo_file() {
    let mut checked = 0;
    for invoice in documents().iter().filter(|d| d.kind == "Invoice") {
        // Two invoices carry stamp duty (IS) instead of VAT, which `totals` doesn't cover.
        if invoice.lines.iter().any(|l| l["TaxType"] != "IVA") {
            continue;
        }
        // The file rounds UnitPrice, so quantity x price doesn't give back the line amount
        // (5 x 4.6788 is not 23.3938). Start from the line amount.
        let lines: Vec<Line> = invoice
            .lines
            .iter()
            .map(|l| Line {
                quantity: Decimal::ONE,
                unit_price: dec(l.get("CreditAmount").unwrap_or_else(|| &l["DebitAmount"])),
                discount_percent: Decimal::ZERO,
                tax_region: TaxRegion::from_code(&l["TaxCountryRegion"]).unwrap(),
                vat_category: VatCategory::from_code(&l["TaxCode"]).unwrap(),
                vat_percent: dec(&l["TaxPercentage"]),
            })
            .collect();
        let ours = totals(&lines).unwrap();
        let theirs = ["NetTotal", "TaxPayable", "GrossTotal"].map(|k| dec(&invoice.totals[k]));
        assert_eq!(
            // The program that wrote it rounded all three.
            [ours.net, ours.vat, ours.gross].map(to_cents),
            theirs,
            "{}",
            invoice.fields["InvoiceNo"]
        );
        checked += 1;
    }
    assert_eq!(checked, 22);
}

/// The fields of a document, with the signature it carries.
fn signed<'a>(document: &'a Document, previous: Option<&'a str>) -> (SignedFields<'a>, &'a str) {
    let (number, date) = match document.kind.as_str() {
        "Invoice" => ("InvoiceNo", "InvoiceDate"),
        "StockMovement" => ("DocumentNumber", "MovementDate"),
        _ => ("DocumentNumber", "WorkDate"),
    };
    let fields = SignedFields {
        date: &document.fields[date],
        system_entry_date: &document.fields["SystemEntryDate"],
        number: &document.fields[number],
        gross: dec(&document.totals["GrossTotal"]),
        previous_signature: previous,
    };
    (fields, &document.fields["Hash"])
}

#[test]
fn verifies_every_signature_in_the_at_demo_file() {
    let key = PublicKey::from_pem(&official("public-key.txt")).unwrap();
    let documents = documents();
    // The type and the series come before the slash, and each pair has its own chain.
    let mut last_in_series = HashMap::<&str, &str>::new();
    let mut checked = HashMap::<&str, u32>::new();
    for document in &documents {
        let (fields, _) = signed(document, None);
        let series = fields.number.rsplit_once('/').unwrap().0;
        let (fields, signature) = signed(document, last_in_series.get(series).copied());
        assert_eq!(key.verify(&fields, signature), Ok(()), "{}", fields.number);
        last_in_series.insert(series, signature);
        *checked.entry(&document.kind).or_default() += 1;
    }
    let expected = [("Invoice", 24), ("StockMovement", 7), ("WorkDocument", 5)];
    assert_eq!(checked, HashMap::from(expected));
}

#[test]
fn changing_any_signed_field_breaks_the_signature() {
    let key = PublicKey::from_pem(&official("public-key.txt")).unwrap();
    let documents = documents();
    let (_, previous) = signed(&documents[0], None);
    let (good, signature) = signed(&documents[1], Some(previous));
    assert_eq!(key.verify(&good, signature), Ok(()));

    let changes = [
        SignedFields {
            date: "2017-09-17",
            ..good
        },
        SignedFields {
            system_entry_date: "2017-09-16T15:58:11",
            ..good
        },
        SignedFields {
            number: "1T 1/3",
            ..good
        },
        SignedFields {
            gross: good.gross + Decimal::new(1, 2),
            ..good
        },
        SignedFields {
            previous_signature: None,
            ..good
        },
        SignedFields {
            previous_signature: Some(signature),
            ..good
        },
    ];
    for changed in changes {
        assert_eq!(
            key.verify(&changed, signature),
            Err(SignatureError::Mismatch),
            "{changed:?}"
        );
    }
}

#[test]
fn refuses_signatures_that_are_not_172_characters_of_base64() {
    let key = PublicKey::from_pem(&official("public-key.txt")).unwrap();
    let documents = documents();
    let (fields, signature) = signed(&documents[0], None);
    let (start, end) = signature.split_at(64);
    for bad in [
        "",
        "0",
        &signature[..171],
        &format!("{start}\n{end}"),
        &format!("{signature}AAAA"),
    ] {
        assert_eq!(
            key.verify(&fields, bad),
            Err(SignatureError::MalformedSignature),
            "{bad:?}"
        );
    }
}

/// The documents of the file, grouped by type and series, in the order they appear.
fn series(documents: &[Document]) -> Vec<Vec<IssuedDocument<'_>>> {
    let mut groups = Vec::<Vec<IssuedDocument>>::new();
    for document in documents {
        let (fields, signature) = signed(document, None);
        let document = IssuedDocument {
            date: fields.date,
            system_entry_date: fields.system_entry_date,
            number: fields.number,
            gross: fields.gross,
            signature,
        };
        let prefix = |d: &IssuedDocument| d.number.rsplit_once('/').unwrap().0.to_string();
        match groups
            .iter_mut()
            .find(|g| prefix(&g[0]) == prefix(&document))
        {
            Some(group) => group.push(document),
            None => groups.push(vec![document]),
        }
    }
    groups
}

/// Checks a series that should start at 1. Returns the last number, or the first problem.
///
/// None of these documents is unusual, so there should be no notices either.
fn check(documents: &[IssuedDocument<'_>]) -> Result<Option<u64>, (String, SeriesProblem)> {
    let key = PublicKey::from_pem(&official("public-key.txt")).unwrap();
    let number = DocumentNumber::parse(documents[0].number).unwrap();
    let mut verifier = SeriesVerifier::new(number.kind, number.series, 1);
    for document in documents {
        let notices = verifier
            .check(document, &key)
            .map_err(|problem| (document.number.to_string(), problem))?;
        assert_eq!(notices, [], "{}", document.number);
    }
    Ok(verifier.last_sequence())
}

#[test]
fn every_series_in_the_at_demo_file_is_whole() {
    let documents = documents();
    let series = series(&documents);
    assert_eq!(series.len(), 19);
    for group in series {
        assert_eq!(check(&group), Ok(Some(group.len() as u64)));
    }
}

/// The longest series in the file, with six invoices: `1T 1/1` to `1T 1/6`.
fn with_longest_series(test: impl FnOnce(Vec<IssuedDocument<'_>>)) {
    let documents = documents();
    let longest = series(&documents).into_iter().max_by_key(Vec::len).unwrap();
    assert_eq!((longest[0].number, longest.len()), ("1T 1/1", 6));
    test(longest);
}

#[test]
fn finds_a_missing_document() {
    with_longest_series(|mut documents| {
        documents.remove(2);
        let problem = SeriesProblem::UnexpectedSequence { expected: 3 };
        assert_eq!(check(&documents), Err(("1T 1/4".to_string(), problem)));
    });
}

#[test]
fn finds_a_missing_start() {
    with_longest_series(|documents| {
        let problem = SeriesProblem::UnexpectedSequence { expected: 1 };
        assert_eq!(check(&documents[1..]), Err(("1T 1/2".to_string(), problem)));
    });
}

#[test]
fn finds_a_changed_document() {
    with_longest_series(|mut documents| {
        documents[3].gross += Decimal::ONE;
        let problem = SeriesProblem::Signature(SignatureError::Mismatch);
        assert_eq!(check(&documents), Err(("1T 1/4".to_string(), problem)));
    });
}

#[test]
fn finds_a_repeated_document() {
    with_longest_series(|mut documents| {
        documents.insert(1, documents[0]);
        let problem = SeriesProblem::UnexpectedSequence { expected: 2 };
        assert_eq!(check(&documents), Err(("1T 1/1".to_string(), problem)));
    });
}

#[test]
fn finds_a_document_from_another_series() {
    with_longest_series(|mut documents| {
        documents[1].number = "1T 2/2";
        assert_eq!(
            check(&documents),
            Err(("1T 2/2".to_string(), SeriesProblem::OtherSeries))
        );
        documents[1].number = "2T 1/2";
        assert_eq!(
            check(&documents),
            Err(("2T 1/2".to_string(), SeriesProblem::OtherSeries))
        );
    });
}

#[test]
fn documents_missing_from_the_end_only_show_in_the_last_number() {
    with_longest_series(|documents| assert_eq!(check(&documents[..4]), Ok(Some(4))));
}

#[test]
fn a_problem_does_not_move_the_verifier_forward() {
    with_longest_series(|documents| {
        let key = PublicKey::from_pem(&official("public-key.txt")).unwrap();
        let mut verifier = SeriesVerifier::new("1T", "1", 1);
        assert_eq!(verifier.last_sequence(), None);
        assert!(verifier.check(&documents[1], &key).is_err());
        assert_eq!(verifier.last_sequence(), None);
        assert_eq!(verifier.check(&documents[0], &key), Ok(vec![]));
        assert_eq!(verifier.check(&documents[1], &key), Ok(vec![]));
    });
}

#[test]
fn accepts_exactly_the_regions_in_the_official_schema() {
    let schema = official("saft-schema.xsd");
    let field = schema
        .split_once("name=\"TaxCountryRegion\">")
        .expect("no TaxCountryRegion in the schema")
        .1;
    let codes = field
        .split_once("value=\"")
        .unwrap()
        .1
        .split_once('"')
        .unwrap()
        .0;
    let codes: Vec<&str> = codes.split('|').collect();
    assert_eq!(codes.len(), 252);

    let letters = || 'A'..='Z';
    let every_pair = letters().flat_map(|a| letters().map(move |b| format!("{a}{b}")));
    let accepted = every_pair
        .chain(["PT-AC".to_string(), "PT-MA".to_string()])
        .filter(|code| TaxRegion::from_code(code).is_some());
    assert!(accepted.eq(codes.iter().map(|code| code.to_string())));
}
