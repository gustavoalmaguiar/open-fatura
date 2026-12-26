// SPDX-License-Identifier: Apache-2.0
use std::fmt;

/// The number of a document, such as `FT 2026A/1`.
///
/// Law: Portaria n.º 302/2016, annex I, 4.1.4.1. It's the internal code of the document type, a
/// space, the series, a slash and the sequential number.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DocumentNumber<'a> {
    pub kind: &'a str,
    pub series: &'a str,
    /// Kept as text because the ATCUD repeats these digits as they are, zeros included
    /// (Portaria n.º 195/2020, article 3(3)).
    pub sequence: &'a str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InvalidNumber;

impl fmt::Display for InvalidNumber {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("the number must be like FT A/1, with up to 60 characters")
    }
}

impl std::error::Error for InvalidNumber {}

impl<'a> DocumentNumber<'a> {
    /// Accepts what the SAF-T schema accepts in `InvoiceNo` and `DocumentNumber`,
    /// `[^ ]+ [^/^ ]+/[0-9]+`, without control characters. That includes `;`, and the text to sign
    /// stays unambiguous, because no other field can contain one.
    ///
    /// For the series of new documents, use the stricter [`is_series_identifier`].
    pub fn parse(number: &'a str) -> Result<Self, InvalidNumber> {
        let (kind, rest) = number.split_once(' ').ok_or(InvalidNumber)?;
        let (series, sequence) = rest.split_once('/').ok_or(InvalidNumber)?;
        let valid = !kind.is_empty()
            && !series.is_empty()
            && !series.contains([' ', '^'])
            && !sequence.is_empty()
            && sequence.bytes().all(|byte| byte.is_ascii_digit())
            && !number.contains(char::is_control)
            && number.chars().count() <= 60;
        valid
            .then_some(Self {
                kind,
                series,
                sequence,
            })
            .ok_or(InvalidNumber)
    }
}

/// The code isn't one the AT could have given to a series.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InvalidValidationCode;

impl fmt::Display for InvalidValidationCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("the validation code of a series has at least 8 letters and digits")
    }
}

impl std::error::Error for InvalidValidationCode {}

impl DocumentNumber<'_> {
    /// Whether an ATCUD is the one of this document: a code, a hyphen and the same digits.
    pub(crate) fn matches_atcud(&self, atcud: &str) -> bool {
        atcud
            .rsplit_once('-')
            .is_some_and(|(code, sequence)| !code.is_empty() && sequence == self.sequence)
    }

    /// The unique code of the document, such as `CSDF7T5H-0035`. Documents print it as `ATCUD:`
    /// followed by this.
    ///
    /// Law: Portaria n.º 195/2020, articles 3 and 4. The AT gives a code of 8 or more characters
    /// to each series. The ordinance doesn't say which characters. All its examples have
    /// unaccented letters and digits, and others could break the QR code.
    pub fn atcud(&self, validation_code: &str) -> Result<String, InvalidValidationCode> {
        let valid = validation_code.len() >= 8
            && validation_code
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric());
        valid
            .then(|| format!("{validation_code}-{}", self.sequence))
            .ok_or(InvalidValidationCode)
    }
}

impl fmt::Display for DocumentNumber<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {}/{}", self.kind, self.series, self.sequence)
    }
}

/// Whether the AT accepts this identifier for a new series.
///
/// Source: "Comunicação de Séries Documentais - Aspetos Específicos", 1.3.2. Up to 35 unaccented
/// letters and digits, with single `.`, `_` or `-` between them. Identifiers that start with `AT`
/// belong to the AT's own programs. The AT also refuses a series that only differs from another
/// in upper and lower case, which has to be checked against the existing ones.
pub fn is_series_identifier(series: &str) -> bool {
    series.len() <= 35
        && !series
            .get(..2)
            .is_some_and(|start| start.eq_ignore_ascii_case("AT"))
        && series
            .split(['.', '_', '-'])
            .all(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_alphanumeric()))
}
