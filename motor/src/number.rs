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
