// SPDX-License-Identifier: Apache-2.0
//! Series: what the next document can be, and whether the ones already issued are intact.

use crate::dates::{is_date, is_date_time};
use crate::{DocumentNumber, PublicKey, SignatureError, SignedFields};
use rust_decimal::Decimal;
use std::fmt;

/// A document that has been signed. The fields are the ones in [`SignedFields`].
#[derive(Debug, Clone, Copy)]
pub struct IssuedDocument<'a> {
    pub date: &'a str,
    pub system_entry_date: &'a str,
    pub number: &'a str,
    pub gross: Decimal,
    pub signature: &'a str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SeriesProblem {
    InvalidNumber,
    /// The type or the series isn't the one being checked.
    OtherSeries,
    /// A document is missing, repeated or out of order.
    UnexpectedSequence {
        expected: u64,
    },
    /// The document was saved before the previous one.
    ClockWentBack,
    /// The document, or the previous one, was changed after being signed.
    Signature(SignatureError),
}

impl fmt::Display for SeriesProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidNumber => f.write_str("the document number isn't valid"),
            Self::OtherSeries => f.write_str("the document belongs to another series"),
            Self::UnexpectedSequence { expected } => write!(f, "expected number {expected}"),
            Self::ClockWentBack => f.write_str("the document was saved before the previous one"),
            Self::Signature(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for SeriesProblem {}

/// Checks a series document by document, so that it never has to be in memory as a whole.
///
/// Law: the program has to stop when the data was changed (Decreto-Lei n.º 28/2019, article
/// 11(2)(c)). Numbers are continuous within a series (Despacho n.º 8632/2014, 1.6) and follow the
/// date and time of issue (3.2.1).
///
/// It can't tell when documents are missing from the end, because nothing signed after them
/// points to them. Compare [`last_sequence`](Self::last_sequence) with a count kept elsewhere.
#[derive(Debug, Clone)]
pub struct SeriesVerifier<'k> {
    key: &'k PublicKey,
    kind: String,
    series: String,
    first: u64,
    last: Option<LastChecked>,
}

#[derive(Debug, Clone)]
struct LastChecked {
    sequence: u64,
    system_entry_date: String,
    signature: String,
}

impl<'k> SeriesVerifier<'k> {
    /// `first` is the first number of the series, the one told to the AT.
    pub fn new(key: &'k PublicKey, kind: &str, series: &str, first: u64) -> Self {
        Self {
            key,
            kind: kind.to_string(),
            series: series.to_string(),
            first,
            last: None,
        }
    }

    /// Checks the next document. If there is a problem, the verifier stays where it was.
    pub fn check(&mut self, document: &IssuedDocument<'_>) -> Result<(), SeriesProblem> {
        let number =
            DocumentNumber::parse(document.number).map_err(|_| SeriesProblem::InvalidNumber)?;
        if number.kind != self.kind || number.series != self.series {
            return Err(SeriesProblem::OtherSeries);
        }
        let last = self.last.as_ref();
        let expected = next_sequence(self.first, last.map(|last| last.sequence))
            .ok_or(SeriesProblem::InvalidNumber)?;
        if number.sequence.parse() != Ok(expected) {
            return Err(SeriesProblem::UnexpectedSequence { expected });
        }
        if !is_date_time(document.system_entry_date) {
            return Err(SeriesProblem::Signature(SignatureError::InvalidDate));
        }
        if last.is_some_and(|last| document.system_entry_date < last.system_entry_date.as_str()) {
            return Err(SeriesProblem::ClockWentBack);
        }
        let fields = SignedFields {
            date: document.date,
            system_entry_date: document.system_entry_date,
            number: document.number,
            gross: document.gross,
            previous_signature: last.map(|last| last.signature.as_str()),
        };
        self.key
            .verify(&fields, document.signature)
            .map_err(SeriesProblem::Signature)?;
        self.last = Some(LastChecked {
            sequence: expected,
            system_entry_date: document.system_entry_date.to_string(),
            signature: document.signature.to_string(),
        });
        Ok(())
    }

    /// The number of the last document that passed. `None` before the first one.
    pub fn last_sequence(&self) -> Option<u64> {
        self.last.as_ref().map(|last| last.sequence)
    }
}

/// The last document issued in a series.
#[derive(Debug, Clone, Copy)]
pub struct LastDocument<'a> {
    pub sequence: u64,
    pub date: &'a str,
    pub system_entry_date: &'a str,
}

/// What has to be known about a series to issue its next document. Read it and save the new
/// document in the same transaction, with the series locked.
#[derive(Debug, Clone, Copy)]
pub struct SeriesState<'a> {
    /// The first number of the series, the one told to the AT.
    pub first: u64,
    pub last: Option<LastDocument<'a>>,
    /// When the company last saved a document of any type, in any series.
    pub latest_entry_in_any_series: Option<&'a str>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NextDocument {
    pub sequence: u64,
    /// Someone has to confirm each of these before the document is issued.
    pub warnings: Vec<Warning>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Warning {
    /// The date is after today. Once issued, the series can't go back to an earlier date.
    FutureDate,
    /// The clock is behind the last document of another series.
    ClockBehind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NumberingError {
    InvalidDate,
    DateBeforeLast,
    ClockBeforeLast,
    SeriesFull,
}

impl fmt::Display for NumberingError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidDate => "dates must be YYYY-MM-DD or YYYY-MM-DDThh:mm:ss",
            Self::DateBeforeLast => "the date is before the last document of the series",
            Self::ClockBeforeLast => "the clock is behind the last document of the series",
            Self::SeriesFull => "the series has no numbers left",
        })
    }
}

impl std::error::Error for NumberingError {}

impl SeriesState<'_> {
    /// The number of a document dated `date` and saved at `now`.
    ///
    /// Law: Despacho n.º 8632/2014.
    /// - 1.6: documents are issued in time order and numbered without gaps.
    /// - 3.4.2: a date in the future needs a warning. After it, the series can't go back.
    /// - 3.4.3: if the clock is behind the last document of any series, someone has to confirm
    ///   that it's right.
    ///
    /// Open question: 3.4.3 lets someone confirm a clock that is behind, but 3.2.1 says numbers
    /// follow the date and time of issue. We refuse it within the same series and ask for
    /// confirmation between series.
    ///
    /// Documents recovered from paper or from a backup (2.4 and 2.5) keep their original date, so
    /// these rules don't fit them. They aren't supported yet.
    pub fn next(&self, date: &str, now: &str) -> Result<NextDocument, NumberingError> {
        let known_dates = self.last.iter().map(|last| last.date).chain([date]);
        let known_times = self
            .last
            .iter()
            .map(|last| last.system_entry_date)
            .chain(self.latest_entry_in_any_series)
            .chain([now]);
        if !known_dates.into_iter().all(is_date) || !known_times.into_iter().all(is_date_time) {
            return Err(NumberingError::InvalidDate);
        }
        if let Some(last) = self.last {
            if now < last.system_entry_date {
                return Err(NumberingError::ClockBeforeLast);
            }
            if date < last.date {
                return Err(NumberingError::DateBeforeLast);
            }
        }
        let sequence = next_sequence(self.first, self.last.map(|last| last.sequence))
            .ok_or(NumberingError::SeriesFull)?;

        let mut warnings = Vec::new();
        if now.split_once('T').is_some_and(|(today, _)| date > today) {
            warnings.push(Warning::FutureDate);
        }
        if self
            .latest_entry_in_any_series
            .is_some_and(|latest| now < latest)
        {
            warnings.push(Warning::ClockBehind);
        }
        Ok(NextDocument { sequence, warnings })
    }
}

fn next_sequence(first: u64, last: Option<u64>) -> Option<u64> {
    last.map_or(Some(first), |last| last.checked_add(1))
}
