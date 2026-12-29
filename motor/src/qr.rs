// SPDX-License-Identifier: Apache-2.0
use crate::dates::is_date;
use crate::tax::is_country;
use crate::{DocumentNumber, TaxSummary, VatCategory, printed_characters, to_cents};
use rust_decimal::Decimal;
use std::fmt::{self, Write};

/// What goes in the QR code of a document. The letters are the field codes in the message.
#[derive(Debug, Clone, Copy)]
pub struct QrFields<'a> {
    /// A. Nine digits, without the country.
    pub issuer_nif: &'a str,
    /// B. Without the country. `999999990` for a final consumer.
    pub customer_tax_id: &'a str,
    /// C. A country code, or `Desconhecido`.
    pub customer_country: &'a str,
    /// D. The SAF-T type, such as `FT`. It isn't always the code in the number.
    pub document_type: &'a str,
    /// E. The SAF-T status the document was created with, such as `N`. It never becomes `A` or
    /// `F`, because the code can't change in a reprint (AT, frequently asked question 4443).
    pub status: &'a str,
    /// F. `YYYY-MM-DD`.
    pub date: &'a str,
    /// G. The whole number, such as `FT A/1`.
    pub number: &'a str,
    /// H. From [`DocumentNumber::atcud`].
    pub atcud: &'a str,
    /// I to L.
    pub amounts: Amounts<'a>,
    /// M.
    pub stamp_duty: Decimal,
    /// P.
    pub withheld: Decimal,
    /// Q takes four characters from here. Receipts (`RC` and `RG`) are signed too since the AT answered so, on
    /// 28 December 2026 (docs/duvidas-at.md, 5.6). An older one can have none.
    pub signature: Option<&'a str>,
    /// R. The number of the certificate given by the AT.
    pub certificate: u16,
    /// S. Free text, such as payment details.
    pub other: Option<&'a str>,
}

/// What the document shows about its value.
#[derive(Debug, Clone, Copy)]
pub enum Amounts<'a> {
    ByTax(&'a [TaxSummary]),
    /// A total without the VAT in it, as in general receipts. Zero if the document shows no
    /// values, as in some transport documents.
    WithoutVat(Decimal),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QrError {
    /// The code of the field that isn't valid. `I` stands for all the fields in
    /// [`Amounts::ByTax`].
    InvalidField(&'static str),
    TooManyRegions,
}

impl fmt::Display for QrError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidField(code) => write!(f, "field {code} of the QR code isn't valid"),
            Self::TooManyRegions => f.write_str("a QR code has room for three tax regions"),
        }
    }
}

impl std::error::Error for QrError {}

impl QrFields<'_> {
    /// The text to put in the QR code.
    ///
    /// Source: "Especificações Técnicas - Código de Barras Bidimensional - Código QR", which
    /// Portaria n.º 195/2020, article 5, refers to. Sections 3 and 4 have the rules, and section 2
    /// says how to draw the code: error correction M, byte mode, version 9 or more, and at least
    /// 30 x 30 mm.
    pub fn message(&self) -> Result<String, QrError> {
        let number = DocumentNumber::parse(self.number).ok();
        let atcud_matches = number.is_some_and(|number| number.matches_atcud(self.atcud));
        let is_receipt = matches!(self.document_type, "RC" | "RG");
        let printed = match self.signature {
            Some(signature) => printed_characters(signature).unwrap_or_default(),
            // Nothing says what goes here. This is what SAF-T has in place of a missing signature.
            None if is_receipt => "0".to_string(),
            None => String::new(),
        };
        let is_letters = |text: &str| text.bytes().all(|byte| byte.is_ascii_uppercase());

        let mut message = Message::default();
        message.text(
            "A",
            self.issuer_nif,
            self.issuer_nif.len() == 9 && self.issuer_nif.bytes().all(|b| b.is_ascii_digit()),
        )?;
        let one_word = !self.customer_tax_id.contains(char::is_whitespace);
        message.text(
            "B",
            self.customer_tax_id,
            one_word && fits(self.customer_tax_id, 30),
        )?;
        let country = self.customer_country;
        message.text(
            "C",
            country,
            is_country(country) || country == "Desconhecido",
        )?;
        let document_type = self.document_type;
        message.text(
            "D",
            document_type,
            document_type.len() == 2 && is_letters(document_type),
        )?;
        message.text(
            "E",
            self.status,
            matches!(self.status, "N" | "S" | "R" | "T"),
        )?;
        message.text("F", &self.date.replace('-', ""), is_date(self.date))?;
        message.text("G", self.number, number.is_some())?;
        message.text("H", self.atcud, atcud_matches && fits(self.atcud, 70))?;

        let sums = match self.amounts {
            Amounts::ByTax(taxes) => write_taxes(taxes, &mut message)?,
            Amounts::WithoutVat(total) => {
                message.text("I1", "0", true)?;
                if !total.is_zero() {
                    message.amount("L", "L", total)?;
                }
                Sums {
                    base: total,
                    tax: Decimal::ZERO,
                }
            }
        };
        if !self.stamp_duty.is_zero() {
            message.amount("M", "M", self.stamp_duty)?;
        }
        let taxes = sum([sums.tax, self.stamp_duty], "N")?;
        // Always two decimal places, whatever the database and SAF-T have (Especificações técnicas do código QR, 3 c).
        // The total is the one of the document, and the others may not add up to it at a glance.
        message.amount("N", "N", to_cents(taxes))?;
        message.amount("O", "O", to_cents(sum([sums.base, taxes], "O")?))?;
        if !self.withheld.is_zero() {
            message.amount("P", "P", self.withheld)?;
        }
        message.text("Q", &printed, !printed.is_empty())?;
        message.text("R", &self.certificate.to_string(), self.certificate <= 9999)?;
        if let Some(other) = self.other {
            message.text("S", other, fits(other, 65))?;
        }
        Ok(message.0)
    }
}

/// Writes the fields I1 to L and returns the sums they add up to.
fn write_taxes(taxes: &[TaxSummary], message: &mut Message) -> Result<Sums, QrError> {
    let taxed = |tax: &&TaxSummary| tax.vat_category != VatCategory::NotSubject;
    let mut regions: Vec<_> = taxes
        .iter()
        .filter(taxed)
        .map(|tax| tax.tax_region)
        .collect();
    regions.sort();
    regions.dedup();
    if regions.is_empty() {
        // There has to be a region, even if nothing in the document is subject to VAT.
        let region = taxes.first().ok_or(QrError::InvalidField("I"))?.tax_region;
        regions.push(region);
    }
    if regions.len() > 3 {
        return Err(QrError::TooManyRegions);
    }

    for (region, letter) in regions.into_iter().zip(["I", "J", "K"]) {
        message.text(&format!("{letter}1"), region.code(), true)?;
        for (category, base_code, vat_code) in [
            (VatCategory::Exempt, 2, None),
            (VatCategory::Reduced, 3, Some(4)),
            (VatCategory::Intermediate, 5, Some(6)),
            (VatCategory::Normal, 7, Some(8)),
        ] {
            let matches =
                |tax: &TaxSummary| tax.tax_region == region && tax.vat_category == category;
            let Some(sums) = add_up(taxes, matches)? else {
                continue;
            };
            // A note can have only tax, and then there is no base to show (Especificações técnicas do código QR,
            // 3 f and example 6).
            if !sums.base.is_zero() || sums.tax.is_zero() {
                message.amount(&format!("{letter}{base_code}"), "I", to_cents(sums.base))?;
            }
            if let Some(vat_code) = vat_code {
                message.amount(&format!("{letter}{vat_code}"), "I", to_cents(sums.tax))?;
            }
        }
    }
    if let Some(sums) = add_up(taxes, |tax| tax.vat_category == VatCategory::NotSubject)? {
        message.amount("L", "I", to_cents(sums.base))?;
    }
    Ok(add_up(taxes, |_| true)?.unwrap_or_default())
}

/// Adds up the groups that match. `None` if there aren't any.
fn add_up(
    taxes: &[TaxSummary],
    matches: impl Fn(&TaxSummary) -> bool,
) -> Result<Option<Sums>, QrError> {
    let mut total = None::<Sums>;
    for tax in taxes.iter().filter(|tax| matches(tax)) {
        // The code has nowhere to show VAT of these, such as the one in a profit margin.
        let hidden_vat = !tax.vat_category.is_taxed() && !tax.vat.is_zero();
        if hidden_vat || tax.base < Decimal::ZERO || tax.vat < Decimal::ZERO {
            return Err(QrError::InvalidField("I"));
        }
        let sums = total.get_or_insert_default();
        sums.base = sum([sums.base, tax.base], "I")?;
        sums.tax = sum([sums.tax, tax.vat], "I")?;
    }
    Ok(total)
}

#[derive(Default)]
struct Sums {
    base: Decimal,
    tax: Decimal,
}

/// The fields written so far, separated by `*`.
#[derive(Default)]
struct Message(String);

impl Message {
    /// Writes a field, or fails if it isn't valid or has a character that breaks the message.
    fn text(&mut self, code: &str, value: &str, valid: bool) -> Result<(), QrError> {
        if !valid || value.contains(|c: char| c == '*' || c.is_control()) {
            return Err(QrError::InvalidField(field_name(code)));
        }
        let separator = if self.0.is_empty() { "" } else { "*" };
        // Writing to a `String` can't fail.
        let _ = write!(self.0, "{separator}{code}:{value}");
        Ok(())
    }

    fn amount(&mut self, code: &str, name: &'static str, value: Decimal) -> Result<(), QrError> {
        if !in_cents(value) {
            return Err(QrError::InvalidField(name));
        }
        // This also takes the sign out of a negative zero.
        let mut value = value.normalize();
        value.rescale(2);
        let value = value.to_string();
        if value.len() > 16 {
            return Err(QrError::InvalidField(name));
        }
        self.text(code, &value, true)
    }
}

/// The names used in [`QrError::InvalidField`].
fn field_name(code: &str) -> &'static str {
    ["A", "B", "C", "D", "E", "F", "G", "H", "Q", "R", "S"]
        .into_iter()
        .find(|name| *name == code)
        .unwrap_or("I")
}

fn fits(text: &str, longest: usize) -> bool {
    (1..=longest).contains(&text.chars().count())
}

fn in_cents(value: Decimal) -> bool {
    value >= Decimal::ZERO && value.normalize().scale() <= 2
}

fn sum(values: [Decimal; 2], name: &'static str) -> Result<Decimal, QrError> {
    values[0]
        .checked_add(values[1])
        .ok_or(QrError::InvalidField(name))
}
