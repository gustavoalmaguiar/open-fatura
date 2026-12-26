// SPDX-License-Identifier: Apache-2.0
use crate::dates::is_date;
use crate::tax::is_country;
use crate::{DocumentNumber, TaxRegion, TaxSummary, VatCategory, printed_characters};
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
    /// E. The SAF-T status, such as `N`.
    pub status: &'a str,
    /// F. `YYYY-MM-DD`.
    pub date: &'a str,
    /// G. The whole number, such as `FT A/1`.
    pub number: &'a str,
    /// H. From [`DocumentNumber::atcud`].
    pub atcud: &'a str,
    /// I to L. Empty if the document doesn't show amounts, as in some transport documents.
    pub taxes: &'a [TaxSummary],
    /// M.
    pub stamp_duty: Decimal,
    /// P.
    pub withheld: Decimal,
    /// Q takes four characters from here.
    pub signature: &'a str,
    /// R. The number of the certificate given by the AT.
    pub certificate: u16,
    /// S. Free text, such as payment details.
    pub other: Option<&'a str>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QrError {
    /// The code of the field that isn't valid. `I` stands for all the VAT fields.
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
        let sequence = number.map_or("", |number| number.sequence);
        let atcud_matches = self
            .atcud
            .rsplit_once('-')
            .is_some_and(|(code, end)| !code.is_empty() && end == sequence);
        let printed = printed_characters(self.signature).unwrap_or_default();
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
            self.status.len() == 1 && is_letters(self.status),
        )?;
        message.text("F", &self.date.replace('-', ""), is_date(self.date))?;
        message.text("G", self.number, number.is_some())?;
        message.text("H", self.atcud, atcud_matches && fits(self.atcud, 70))?;

        let vat = self.write_taxes(&mut message)?;
        if !self.stamp_duty.is_zero() {
            message.amount("M", "M", self.stamp_duty)?;
        }
        let taxes = sum([vat.tax, self.stamp_duty], "N")?;
        message.amount("N", "N", taxes)?;
        message.amount("O", "O", sum([vat.base, taxes], "O")?)?;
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

    /// Writes the fields I1 to L and returns the sums they add up to.
    fn write_taxes(&self, message: &mut Message) -> Result<Sums, QrError> {
        let taxed = |tax: &&TaxSummary| tax.vat_category != VatCategory::NotSubject;
        let mut regions: Vec<TaxRegion> = self
            .taxes
            .iter()
            .filter(taxed)
            .map(|t| t.tax_region)
            .collect();
        regions.sort();
        regions.dedup();
        if regions.is_empty() {
            // There has to be a region, even if nothing in the document is subject to VAT.
            regions.extend(self.taxes.first().map(|tax| tax.tax_region));
        }
        if regions.is_empty() {
            message.text("I1", "0", true)?;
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
                let Some(sums) =
                    self.sums(|tax| tax.tax_region == region && tax.vat_category == category)?
                else {
                    continue;
                };
                // A debit note can correct only the tax. It has no base to show.
                if !sums.base.is_zero() || sums.tax.is_zero() {
                    message.amount(&format!("{letter}{base_code}"), "I", sums.base)?;
                }
                if let Some(vat_code) = vat_code {
                    message.amount(&format!("{letter}{vat_code}"), "I", sums.tax)?;
                }
            }
        }
        if let Some(sums) = self.sums(|tax| tax.vat_category == VatCategory::NotSubject)? {
            message.amount("L", "I", sums.base)?;
        }
        Ok(self.sums(|_| true)?.unwrap_or_default())
    }

    /// Adds up the groups that match. `None` if there aren't any.
    fn sums(&self, matches: impl Fn(&TaxSummary) -> bool) -> Result<Option<Sums>, QrError> {
        let mut total = None::<Sums>;
        for tax in self.taxes.iter().filter(|tax| matches(tax)) {
            if !in_cents(tax.base) || !in_cents(tax.vat) {
                return Err(QrError::InvalidField("I"));
            }
            let sums = total.get_or_insert_default();
            sums.base = sum([sums.base, tax.base], "I")?;
            sums.tax = sum([sums.tax, tax.vat], "I")?;
        }
        Ok(total)
    }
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

    fn amount(
        &mut self,
        code: &str,
        name: &'static str,
        mut value: Decimal,
    ) -> Result<(), QrError> {
        if !in_cents(value) {
            return Err(QrError::InvalidField(name));
        }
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
