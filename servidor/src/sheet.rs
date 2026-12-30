// SPDX-License-Identifier: AGPL-3.0-or-later
//! What the paper of a document says, as it's kept when it's issued. The original and every second copy come from here,
//! so they have the same content whatever the program says by then (Despacho n.º 8632/2014, 2.2.15).

use crate::document::{Document, DocumentLine, DocumentTax};
use crate::issue::{FINAL_CONSUMER_NIF, IssueError};
use crate::mode::Mode;
use crate::receipt::{Receipt, sum};
use open_fatura_motor::saft::SaftError;
use open_fatura_motor::{Decimal, VatCategory, parse_decimal, printed_characters};
use open_fatura_servidor_protocol::letters::{can_print, on_paper};
use open_fatura_servidor_protocol::printing::{Row, Sheet};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

/// How the ones of now are written. Every one that was ever used has to be read for good, so whoever changes what a
/// sheet has makes another, and keeps reading this one.
const FORMAT: u32 = 1;

#[derive(Serialize, Deserialize)]
struct Kept {
    format: u32,
    sheet: Sheet,
}

/// What every format has in the same place, so that an older program can still compare it. Whoever makes another one keeps it.
#[derive(Deserialize)]
struct OfAnyFormat {
    format: u32,
    sheet: Code,
}

#[derive(Deserialize)]
struct Code {
    qr: String,
}

/// What the documents of a series are.
#[derive(Debug, Clone, Copy)]
pub(crate) struct OfSeries {
    pub is_training: bool,
    pub certificate: i32,
}

impl From<Mode> for OfSeries {
    fn from(mode: Mode) -> Self {
        Self {
            is_training: match mode {
                Mode::Training => true,
            },
            certificate: mode.certificate().into(),
        }
    }
}

/// What a document has and its sheet also says. The paper only comes out if the two are the same.
#[derive(Debug, Clone)]
pub(crate) struct Facts<'a> {
    of: OfSeries,
    number: &'a str,
    date: &'a str,
    atcud: &'a str,
    signature: &'a str,
    issuer_nif: &'a str,
    customer_nif: &'a str,
    customer_country: &'a str,
    /// In the order of the sheet. The last one is the total.
    totals: Vec<&'a str>,
    vat: &'a str,
    withheld: Option<Decimal>,
    /// The value of each line.
    lines: Vec<Option<Decimal>>,
    /// The rate, the base and the VAT.
    taxes: Vec<[&'a str; 3]>,
    /// `None` if it isn't of a document.
    rates: Option<Rates<'a>>,
}

/// What the QR code has of each region: the number of each field, and its amount.
#[derive(Debug, Clone, Default)]
struct Rates<'a> {
    regions: BTreeMap<&'a str, [Decimal; 9]>,
    /// The field `L`.
    not_subject: Decimal,
}

impl<'a> Rates<'a> {
    fn of(taxes: &'a [DocumentTax]) -> Option<Self> {
        let mut rates = Self::default();
        for tax in taxes {
            let (base, vat) = (parse_decimal(&tax.base)?, parse_decimal(&tax.vat)?);
            let place = match VatCategory::from_code(&tax.vat_category)? {
                VatCategory::Exempt => 2,
                VatCategory::Reduced => 3,
                VatCategory::Intermediate => 5,
                VatCategory::Normal => 7,
                VatCategory::NotSubject => {
                    rates.not_subject = rates.not_subject.checked_add(base)?;
                    continue;
                }
            };
            let region = rates.regions.entry(&tax.tax_region).or_default();
            region[place] = region[place].checked_add(base)?;
            if place > 2 {
                region[place + 1] = region[place + 1].checked_add(vat)?;
            }
        }
        // There has to be a region.
        if rates.regions.is_empty() {
            let region = &*taxes.first()?.tax_region;
            rates.regions.insert(region, Default::default());
        }
        Some(rates)
    }

    /// The letters of the regions can be in any order.
    fn are_in(&self, fields: &BTreeMap<&str, &str>) -> bool {
        const LETTERS: [[&str; 9]; 3] = [
            ["", "I1", "I2", "I3", "I4", "I5", "I6", "I7", "I8"],
            ["", "J1", "J2", "J3", "J4", "J5", "J6", "J7", "J8"],
            ["", "K1", "K2", "K3", "K4", "K5", "K6", "K7", "K8"],
        ];
        // One that isn't there is zero.
        let is = |code: &str, amount: Decimal| {
            let shown = fields.get(code).copied().unwrap_or("0");
            parse_decimal(shown).is_some_and(|it| is_near(it, amount))
        };
        let mut left = self.regions.clone();
        let all = LETTERS.iter().all(|codes| {
            let amounts = match fields.get(codes[1]) {
                Some(region) => left.remove(region),
                None => Some(Default::default()),
            };
            amounts.is_some_and(|it| (2..=8).all(|place| is(codes[place], it[place])))
        });
        all && left.is_empty() && is("L", self.not_subject)
    }
}

impl<'a> Facts<'a> {
    pub fn of_document(document: &'a Document, of: impl Into<OfSeries>) -> Self {
        let taxes = document.taxes.iter();
        Self {
            of: of.into(),
            number: &document.document_number,
            date: &document.date,
            atcud: &document.atcud,
            signature: &document.signature,
            issuer_nif: &document.issuer_nif,
            customer_nif: &document.customer_nif,
            customer_country: &document.customer_country,
            totals: vec![&document.net, &document.vat, &document.gross],
            vat: &document.vat,
            withheld: sum(document.withholdings.iter().map(|it| &it.amount)),
            lines: document.lines.iter().map(DocumentLine::amount).collect(),
            taxes: taxes
                .map(|it| [&*it.vat_percent, &*it.base, &*it.vat])
                .collect(),
            rates: Rates::of(&document.taxes),
        }
    }

    pub fn of_receipt(receipt: &'a Receipt, of: impl Into<OfSeries>) -> Self {
        // It doesn't separate the VAT, and the code says so with this region (docs/duvidas-at.md, 5.7).
        let rates = parse_decimal(&receipt.total).map(|total| Rates {
            regions: BTreeMap::from([("0", Default::default())]),
            not_subject: total,
        });
        let lines = receipt.lines.iter();
        Self {
            of: of.into(),
            number: &receipt.document_number,
            date: &receipt.date,
            atcud: &receipt.atcud,
            signature: &receipt.signature,
            issuer_nif: &receipt.issuer_nif,
            customer_nif: &receipt.customer_nif,
            customer_country: &receipt.customer_country,
            totals: vec![&receipt.total],
            vat: "0",
            withheld: sum(receipt.withholdings.iter().map(|it| &it.amount)),
            lines: lines.map(|it| parse_decimal(&it.amount)).collect(),
            taxes: Vec::new(),
            rates,
        }
    }

    fn are_on(&self, sheet: &Sheet) -> bool {
        sheet.number == self.number
            && sheet.date == self.date
            && sheet.atcud == format!("ATCUD:{}", self.atcud)
            && printed_characters(self.signature).as_deref() == Some(&*sheet.signature)
            && self.has_people(sheet)
            && self.has_amounts(sheet)
            && self.is_for_training(sheet)
            && self.has_code(&sheet.qr)
    }

    fn has_people(&self, sheet: &Sheet) -> bool {
        let customer = sheet.customer.last().map_or("", |it| last_word(it));
        let is_customer = match self.customer_nif {
            FINAL_CONSUMER_NIF => !customer.contains(|it: char| it.is_ascii_digit()),
            nif => is_nif(customer, nif),
        };
        is_customer
            && sheet
                .issuer
                .iter()
                .any(|it| last_word(it) == self.issuer_nif)
    }

    fn has_amounts(&self, sheet: &Sheet) -> bool {
        let mut totals = self.totals.iter().zip(&sheet.totals);
        let mut lines = self.lines.iter().zip(&sheet.rows);
        // The first row has the titles.
        let mut taxes = self.taxes.iter().zip(sheet.taxes.iter().skip(1));
        let is_line = |(amount, row): (&Option<Decimal>, &Row)| {
            let shown = row.cells.last().map_or("", |it| it);
            match amount {
                Some(amount) => amount_in(shown).is_some_and(|it| is_near(it, *amount)),
                None => shown.is_empty(),
            }
        };
        let is_tax = |([rate, base, vat], shown): (&[&str; 3], &Vec<String>)| match &shown[..] {
            [name, in_base, in_vat] => {
                let percent = name.split_once('%').map(|(it, _)| it.replace(',', "."));
                percent.and_then(|it| parse_decimal(&it)) == parse_decimal(rate)
                    && shows(in_base, base)
                    && shows(in_vat, vat)
            }
            _ => false,
        };
        self.totals.len() == sheet.totals.len()
            && totals.all(|(amount, (_, shown))| shows(shown, amount))
            && self.lines.len() == sheet.rows.len()
            && lines.all(is_line)
            && self.taxes.len() == sheet.taxes.len().saturating_sub(1)
            && taxes.all(is_tax)
    }

    /// Despacho n.º 8632/2014, 1.5.
    fn is_for_training(&self, sheet: &Sheet) -> bool {
        let mut notices = sheet.notices.iter().map(|it| it.to_lowercase());
        notices.any(|it| it.contains("formação")) == self.of.is_training
    }

    /// The fields of a code (Especificações Técnicas - Código QR).
    fn has_code(&self, code: &str) -> bool {
        const FIELDS: [&str; 38] = [
            "A", "B", "C", "D", "E", "F", "G", "H", "I1", "I2", "I3", "I4", "I5", "I6", "I7", "I8",
            "J1", "J2", "J3", "J4", "J5", "J6", "J7", "J8", "K1", "K2", "K3", "K4", "K5", "K6",
            "K7", "K8", "L", "N", "O", "P", "Q", "R",
        ];
        let Some(fields) = fields_of(code).filter(|_| self.has_signed(code)) else {
            return false;
        };
        let has = |code, value: &str| fields.get(code) == Some(&value);
        let amount = |code| fields.get(code).and_then(|it| parse_decimal(it));
        let withheld = self.withheld.filter(|it| !it.is_zero());
        fields.keys().all(|it| FIELDS.contains(it))
            && has("C", self.customer_country)
            && has("D", self.number.split(' ').next().unwrap_or_default())
            && has("E", "N")
            && self.rates.as_ref().is_some_and(|it| it.are_in(&fields))
            && fields.get("N").is_some_and(|it| shows(it, self.vat))
            && amount("P") == withheld
            && fields.contains_key("P") == withheld.is_some()
            && has("R", &self.of.certificate.to_string())
    }

    /// What the code has in any format.
    fn has_signed(&self, code: &str) -> bool {
        let Some(fields) = fields_of(code) else {
            return false;
        };
        let has = |code, value: &str| fields.get(code) == Some(&value);
        let total = fields.get("O").and_then(|it| parse_decimal(it));
        has("A", self.issuer_nif)
            && fields
                .get("B")
                .is_some_and(|it| is_nif(it, self.customer_nif))
            && has("F", &self.date.replace('-', ""))
            && has("G", self.number)
            && has("H", self.atcud)
            && total.is_some()
            && total == self.totals.last().and_then(|it| parse_decimal(it))
            && printed_characters(self.signature).is_some_and(|it| has("Q", &it))
    }
}

/// `None` if one of them is there twice, because whoever reads the code could see the other.
fn fields_of(code: &str) -> Option<BTreeMap<&str, &str>> {
    let fields = code.split('*').map(|it| it.split_once(':'));
    let fields = fields.collect::<Option<Vec<_>>>()?;
    let by_code: BTreeMap<_, _> = fields.iter().copied().collect();
    (by_code.len() == fields.len()).then_some(by_code)
}

fn last_word(line: &str) -> &str {
    line.rsplit(' ').next().unwrap_or_default()
}

/// Whether what is on the paper is this one. The letters of a paper can be other ones (`on_paper`), and the ones of any NIF
/// with only these stay.
fn is_nif(shown: &str, nif: &str) -> bool {
    !nif.is_ascii() || shown == nif
}

/// An amount of a paper, such as `1 234,50 €`.
fn amount_in(shown: &str) -> Option<Decimal> {
    let shown = shown.strip_suffix('€')?.replace(char::is_whitespace, "");
    parse_decimal(&shown.replace(',', "."))
}

/// Whether an amount in cents is this one.
fn shows(shown: &str, amount: &str) -> bool {
    let shown = parse_decimal(shown).or_else(|| amount_in(shown));
    let both = shown.zip(parse_decimal(amount));
    both.is_some_and(|(shown, amount)| is_near(shown, amount))
}

/// How an amount is rounded can change, and what is already on a paper can't. So less than a cent apart is the same.
fn is_near(shown: Decimal, amount: Decimal) -> bool {
    let apart = shown.checked_sub(amount);
    apart.is_some_and(|apart| apart.abs() < Decimal::new(1, 2))
}

/// A sheet as the database has it, and the hash that its document has of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct KeptSheet {
    pub text: String,
    pub hash: String,
}

/// Why the sheet of a document can't be printed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SheetProblem {
    /// It isn't the one that the document was issued with.
    Changed,
    /// A newer version of the program wrote it. Nobody changed anything.
    Newer,
}

impl KeptSheet {
    /// Of a new document, with the notices that it has from the start.
    pub fn new(sheet: Sheet, facts: &Facts<'_>) -> Result<Self, IssueError> {
        // One that no program draws would never have a PDF.
        sheet.check().map_err(SaftError::InvalidField)?;
        let failed = |_| SaftError::InvalidField("sheet");
        let format = FORMAT;
        let mut kept = serde_json::to_value(Kept { format, sheet }).map_err(failed)?;
        // Whoever draws does it too, with its own font. Another font can't change what the paper says.
        clean(&mut kept);
        let text = kept.to_string();
        // One that this doesn't take would stop the company later.
        match read(&text, facts) {
            Ok(_) => Ok(Self::of(text)),
            Err(_) => Err(SaftError::InvalidField("sheet").into()),
        }
    }

    /// Whatever hash its document has.
    fn of(text: String) -> Self {
        let hash = hash_of(&text);
        Self { text, hash }
    }

    /// The sheet of the document that has these, if it still is.
    pub fn read(&self, facts: &Facts<'_>) -> Result<Sheet, SheetProblem> {
        match hash_of(&self.text) == self.hash {
            true => read(&self.text, facts),
            false => Err(SheetProblem::Changed),
        }
    }
}

/// What it says, whatever its hash is. Whoever checks a whole company asks the database for the hashes of them all.
pub(crate) fn read(text: &str, facts: &Facts<'_>) -> Result<Sheet, SheetProblem> {
    let kept = match serde_json::from_str::<Kept>(text) {
        Ok(kept) => kept,
        Err(_) => return Err(newer(text, facts)),
    };
    if kept.format > FORMAT {
        return Err(newer(text, facts));
    }
    match facts.are_on(&kept.sheet) {
        true => Ok(kept.sheet),
        false => Err(SheetProblem::Changed),
    }
}

/// Why this program can't read it. Whatever the format is, it's still of this document.
fn newer(text: &str, facts: &Facts<'_>) -> SheetProblem {
    match serde_json::from_str::<OfAnyFormat>(text) {
        Ok(it) if it.format > FORMAT && facts.has_signed(&it.sheet.qr) => SheetProblem::Newer,
        _ => SheetProblem::Changed,
    }
}

fn hash_of(text: &str) -> String {
    let hash = Sha256::digest(text);
    hash.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// In every text of it, however deep.
fn clean(kept: &mut Value) {
    let mut left = vec![kept];
    while let Some(next) = left.pop() {
        match next {
            Value::String(text) => *text = on_paper(text, can_print),
            Value::Array(all) => left.extend(all),
            Value::Object(all) => left.extend(all.values_mut()),
            Value::Null | Value::Bool(_) | Value::Number(_) => {}
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    /// As the first ones were written. Nobody changes it: whatever is kept like this has to be read for good.
    const FIRST: &str = include_str!("sheet-1.json");

    fn signature() -> String {
        let start = ["A", "b", "C", "d"].join(&"x".repeat(9));
        format!("{start:A<171}=")
    }

    /// Of the receipt that has it.
    fn facts(signature: &str) -> Facts<'_> {
        Facts {
            of: Mode::Training.into(),
            number: "RG R/1",
            date: "2026-12-29",
            atcud: "RGR000000-1",
            signature,
            issuer_nif: "599999993",
            customer_nif: "599999993",
            customer_country: "PT",
            totals: vec!["123.00"],
            vat: "0",
            withheld: parse_decimal("23.00"),
            lines: vec![parse_decimal("123.00")],
            taxes: vec![["23", "100.00", "23.00"]],
            rates: Some(Rates {
                regions: BTreeMap::from([("0", Default::default())]),
                not_subject: Decimal::new(123, 0),
            }),
        }
    }

    fn first() -> Sheet {
        KeptSheet::of(FIRST.into())
            .read(&facts(&signature()))
            .unwrap()
    }

    #[test]
    fn the_first_format_is_always_read() {
        let sheet = first();
        assert_eq!(sheet.check(), Ok(()));
        assert_eq!((&*sheet.title, &*sheet.number), ("Recibo", "RG R/1"));
        assert_eq!(sheet.rows[0].carried, "123,00\u{a0}€");
        // And it's still how they're written. If not, it's another format.
        assert_eq!(
            KeptSheet::new(sheet, &facts(&signature())).unwrap().text,
            FIRST
        );
    }

    /// The program that draws can have another font by then, and the paper has to say the same.
    #[test]
    fn keeps_what_goes_on_the_paper() {
        let mut sheet = first();
        sheet.rows[0].cells[0] = "Con\u{fb01}ança\u{200b}\tde 北".into();
        let signature = signature();
        let facts = facts(&signature);
        let kept = KeptSheet::new(sheet, &facts).unwrap();
        let kept = kept.read(&facts).unwrap();
        assert_eq!(kept.rows[0].cells[0], "Confiança de □");
    }

    #[test]
    fn what_no_program_draws_is_never_kept() {
        let mut sheet = first();
        sheet.rows.clear();
        let error = KeptSheet::new(sheet, &facts(&signature())).unwrap_err();
        assert!(
            matches!(error, IssueError::Invalid(SaftError::InvalidField("rows"))),
            "{error:?}"
        );
    }

    #[test]
    fn a_newer_one_is_not_a_changed_one() {
        let signature = signature();
        let facts = facts(&signature);
        let read = |text: &str| KeptSheet::of(text.into()).read(&facts);
        let code = first().qr;
        let newer = format!(r#"{{"format":2,"sheet":{{"qr":"{code}*Z:1","anything":[1]}}}}"#);
        assert_eq!(read(&newer), Err(SheetProblem::Newer));
        let same = FIRST.replacen("1", "2", 1);
        assert_eq!(read(&same), Err(SheetProblem::Newer));
        // Whatever the format is, it's of the same document.
        for (from, to) in [
            ("A:599999993", "A:999999990"),
            ("B:599999993", "B:999999990"),
            ("F:20261229", "F:20261230"),
            ("G:RG R/1", "G:RG R/2"),
            ("H:RGR000000-1", "H:RGR000000-2"),
            ("O:123.00", "O:123.01"),
            ("*O:123.00", ""),
            ("Q:AbCd", "Q:AbCe"),
            ("A:", "A:1*A:"),
            ("\"qr\"", "\"code\""),
        ] {
            for text in [&newer, &same] {
                let other = text.replacen(from, to, 1);
                assert_ne!(&other, text, "{from}");
                assert_eq!(read(&other), Err(SheetProblem::Changed), "{from} {to}");
            }
        }
        for changed in [
            "",
            "{}",
            "[]",
            r#"{"format":1}"#,
            r#"{"format":2}"#,
            r#"{"format":2,"anything":[1]}"#,
            r#"{"format":0,"sheet":{}}"#,
        ] {
            assert_eq!(read(changed), Err(SheetProblem::Changed), "{changed}");
        }
        let (text, hash) = (newer, hash_of(FIRST));
        assert_eq!(
            KeptSheet { text, hash }.read(&facts),
            Err(SheetProblem::Changed)
        );
    }

    /// Despacho n.º 8632/2014, 2.2.15. Whoever can write in the tables can also work out the hashes again.
    #[test]
    fn it_has_to_say_what_its_document_says() {
        let signature = signature();
        let facts = facts(&signature);
        let read = |text: String| KeptSheet::of(text).read(&facts);
        assert!(read(FIRST.into()).is_ok());
        for (from, to) in [
            (r#""number":"RG R/1""#, r#""number":"RG R/2""#),
            (r#""date":"2026-12-29""#, r#""date":"2026-12-30""#),
            (
                r#""atcud":"ATCUD:RGR000000-1""#,
                r#""atcud":"ATCUD:RGR000000-2""#,
            ),
            (r#""signature":"AbCd""#, r#""signature":"AbCe""#),
            (r#"["Total","123,00"#, r#"["Total","123,01"#),
            (r#"["Total","123,00"#, r#"["Total","1123,00"#),
            (r#"["Total","123,00"#, r#"["Total","-123,00"#),
            (r#"["Total","123,00"#, r#"["Total","?"#),
            (r#""totals":["#, r#""totals":[["Total","123,00 €"],"#),
            ("qr\":\"A:", "qr\":\"A:599999993*A:"),
            ("A:599999993", "A:999999990"),
            ("B:599999993", "B:999999990"),
            ("C:PT", "C:ES"),
            ("D:RG", "D:FT"),
            ("E:N", "E:A"),
            ("F:20261229", "F:20261230"),
            ("G:RG R/1", "G:RG R/2"),
            ("H:RGR000000-1", "H:RGR000000-2"),
            ("N:0.00", "N:0.01"),
            ("O:123.00", "O:123.01"),
            ("*O:123.00", ""),
            ("P:23.00", "P:23.01"),
            ("*P:23.00", ""),
            ("Q:AbCd", "Q:AbCe"),
            ("Q:AbCd", "Q"),
            ("R:0", "R:1"),
            ("*R:0", ""),
            ("R:0", "R:0*S:1"),
            ("I1:0", "I1:PT"),
            ("I1:0", "I1:0*I2:1.00"),
            ("I1:0", "I1:0*J1:0"),
            ("I1:0", "I1:0*J7:1.00"),
            ("*I1:0", ""),
            ("L:123.00", "L:122.00"),
            ("*L:123.00", ""),
            ("Porto\",\"NIF 599999993", "Porto\",\"NIF 999999990"),
            (
                ",\"NIF 599999993\"],\"date",
                ",\"Consumidor final\"],\"date",
            ),
            ("Braga\",\"NIF 599999993", "Braga\",\"NIF 999999990"),
            ("\"2026-12-28\",\"123,00", "\"2026-12-28\",\"124,00"),
            ("\"2026-12-28\",\"123,00\u{a0}€\"", "\"2026-12-28\",\"\""),
            ("\"23%\"", "\"6%\""),
            ("\"100,00\u{a0}€\",\"23,00", "\"101,00\u{a0}€\",\"23,00"),
            ("\"100,00\u{a0}€\",\"23,00", "\"100,00\u{a0}€\",\"24,00"),
            ("fins de Formação", "outros fins"),
            (
                "123,00\u{a0}€\"]}]",
                "123,00\u{a0}€\"]},{\"carried\":\"\",\"cells\":[\"1,00 €\"]}]",
            ),
            (
                "23,00\u{a0}€\"]]",
                "23,00\u{a0}€\"],[\"6%\",\"1,00 €\",\"0,06 €\"]]",
            ),
        ] {
            let other = FIRST.replacen(from, to, 1);
            assert_ne!(other, FIRST, "{from}");
            assert_eq!(read(other), Err(SheetProblem::Changed), "{from} {to}");
        }
        // The words are the ones of who wrote it.
        let words = FIRST.replace(r#"["Total","#, r#"["Soma","#);
        assert_ne!(words, FIRST);
        assert!(read(words).is_ok());
        // Nobody issues with one that wouldn't be read.
        let mut sheet = first();
        sheet.totals[0].1 = "1,00 €".into();
        let error = KeptSheet::new(sheet, &facts).unwrap_err();
        assert!(
            matches!(error, IssueError::Invalid(SaftError::InvalidField("sheet"))),
            "{error:?}"
        );
    }

    #[test]
    fn a_final_consumer_has_no_nif_on_the_paper() {
        let signature = signature();
        let mut facts = facts(&signature);
        facts.customer_nif = FINAL_CONSUMER_NIF;
        let of = |customer: &str| {
            let text = FIRST.replace("B:599999993", "B:999999990");
            let text = text.replace("Porto\",\"NIF 599999993", &format!("Porto\",\"{customer}"));
            read(&text, &facts).is_ok()
        };
        assert!(of("Consumidor final"));
        assert!(!of("NIF 599999993"));
    }

    /// A paper for training says so, and no other does (Despacho n.º 8632/2014, 1.5).
    #[test]
    fn only_a_series_for_training_has_its_notice() {
        let signature = signature();
        let mut facts = facts(&signature);
        facts.of.is_training = false;
        assert!(read(FIRST, &facts).is_err());
        assert!(read(&FIRST.replace("fins de Formação", "outros fins"), &facts).is_ok());
    }

    /// Without a withholding there is no `P`, and one that says it is of something else.
    #[test]
    fn nothing_withheld_is_nothing_on_the_paper() {
        let signature = signature();
        let mut facts = facts(&signature);
        facts.withheld = Some(Decimal::ZERO);
        let of = |text: String| KeptSheet::of(text).read(&facts);
        assert_eq!(of(FIRST.into()), Err(SheetProblem::Changed));
        assert_eq!(
            of(FIRST.replace("P:23.00", "P:?")),
            Err(SheetProblem::Changed)
        );
        assert!(of(FIRST.replace("*P:23.00", "")).is_ok());
    }

    /// Another way to round moves less than a cent.
    #[test]
    fn an_amount_can_be_rounded_in_another_way() {
        for (shown, amount, is_right) in [
            ("1\u{a0}234,50 €", "1234.50", true),
            ("1\u{a0}234,50\u{a0}€", "1234.5049999999", true),
            ("0,12 €", "0.125", true),
            ("0,13 €", "0.125", true),
            ("0,12 €", "0.13", false),
            ("0.13", "0.125", true),
            ("0.14", "0.125", false),
            ("0,12", "0.12", false),
            ("", "0", false),
            ("1,00 €", "", false),
        ] {
            assert_eq!(shows(shown, amount), is_right, "{shown} {amount}");
        }
    }
}
