// SPDX-License-Identifier: Apache-2.0
//! Recalculates the invoices in the demo SAF-T published by the AT.
//! Run `scripts/fetch-official-files.sh` first.
#![allow(clippy::unwrap_used)]

use open_fatura_motor::{Decimal, Line, totals};
use quick_xml::{Reader, events::Event};
use std::collections::HashMap;

const DEMO: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../.cache/at/saft-demo.xml");

#[derive(Default)]
struct Invoice {
    number: String,
    lines: Vec<HashMap<String, String>>,
    totals: HashMap<String, String>,
}

fn invoices(xml: &str) -> Vec<Invoice> {
    let mut reader = Reader::from_str(xml);
    let (mut found, mut path, mut text) = (Vec::new(), Vec::<String>::new(), String::new());
    loop {
        match reader.read_event().unwrap() {
            Event::Start(tag) => {
                let name = tag.name().as_ref().to_string();
                match name.as_str() {
                    "Invoice" => found.push(Invoice::default()),
                    "Line" if path.last().is_some_and(|p| p == "Invoice") => {
                        found.last_mut().unwrap().lines.push(HashMap::new());
                    }
                    _ => {}
                }
                path.push(name);
                text.clear();
            }
            Event::Text(part) => text.push_str(&part),
            Event::End(_) => {
                let name = path.pop().unwrap();
                let Some(at) = path.iter().position(|p| p == "Invoice") else {
                    continue;
                };
                let invoice = found.last_mut().unwrap();
                let value = std::mem::take(&mut text);
                match path.get(at + 1).map(String::as_str) {
                    None if name == "InvoiceNo" => invoice.number = value,
                    Some("Line") => {
                        invoice.lines.last_mut().unwrap().insert(name, value);
                    }
                    Some("DocumentTotals") => {
                        invoice.totals.insert(name, value);
                    }
                    _ => {}
                }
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
    let bytes = std::fs::read(DEMO).expect("run scripts/fetch-official-files.sh first");
    // The file is Windows-1252. Only ASCII fields are compared, so Latin-1 is enough.
    let xml: String = bytes.into_iter().map(char::from).collect();

    let mut checked = 0;
    for invoice in invoices(&xml) {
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
                vat_percent: dec(&l["TaxPercentage"]),
            })
            .collect();
        let ours = totals(&lines).unwrap();
        let theirs = ["NetTotal", "TaxPayable", "GrossTotal"].map(|k| dec(&invoice.totals[k]));
        assert_eq!(
            [ours.net, ours.vat, ours.gross],
            theirs,
            "{}",
            invoice.number
        );
        checked += 1;
    }
    assert_eq!(checked, 22);
}
