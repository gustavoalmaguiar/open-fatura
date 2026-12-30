// SPDX-License-Identifier: Apache-2.0
//! Series: what the next document can be, and whether the ones already issued are intact.

use crate::dates::is_date;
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

/// The series isn't intact.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SeriesProblem {
    InvalidNumber,
    /// The type or the series isn't the one being checked.
    OtherSeries,
    /// A document is missing, repeated or out of order.
    UnexpectedSequence {
        expected: u64,
    },
    /// The document, or the previous one, was changed after being signed. Or this isn't the key
    /// that signed it.
    Signature(SignatureError),
}

impl fmt::Display for SeriesProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidNumber => f.write_str("the document number isn't valid"),
            Self::OtherSeries => f.write_str("the document belongs to another series"),
            Self::UnexpectedSequence { expected } => write!(f, "expected number {expected}"),
            Self::Signature(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for SeriesProblem {}

/// The document is intact, but something about it is unusual. The law allows each of these in
/// some cases, and only the caller knows if this is one of them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Notice {
    /// The date is before the previous document's. Normal in a series recovered from paper or
    /// from a backup, which keeps the original dates (Despacho n.º 8632/2014, 2.4.3 and 2.5.6).
    DateWentBack,
    /// The local time is before the previous document's. Normal in the hour that repeats when
    /// the clocks go back in October, or if someone confirmed the clock (3.4.3).
    ClockWentBack,
    /// The signature doesn't include the previous one. Only the first document of a fiscal year
    /// can do this (2.1.5).
    ChainRestarted,
}

/// Checks a series document by document, so that it never has to be in memory as a whole.
///
/// Law: the program has to stop when the data was changed (Decreto-Lei n.º 28/2019, article
/// 11(2)(c)). Numbers are continuous within a series (Despacho n.º 8632/2014, 1.6).
///
/// It can't tell when documents are missing from the end, because nothing signed after them
/// points to them. Compare [`last_sequence`](Self::last_sequence) with a count kept elsewhere.
#[derive(Debug, Clone)]
pub struct SeriesVerifier {
    kind: String,
    series: String,
    first: u64,
    last: Option<LastChecked>,
}

#[derive(Debug, Clone)]
struct LastChecked {
    sequence: u64,
    date: String,
    system_entry_date: String,
    signature: String,
}

impl SeriesVerifier {
    /// `first` is the first number issued in the series. In series that were already in use when
    /// they were communicated, it isn't the number told to the AT, which is the last one used by
    /// then ("Comunicação de Séries Documentais - Aspetos Específicos", `numInicialSeq`).
    pub fn new(kind: &str, series: &str, first: u64) -> Self {
        Self {
            kind: kind.to_string(),
            series: series.to_string(),
            first,
            last: None,
        }
    }

    /// Checks the next document. If there is a problem, the verifier stays where it was.
    ///
    /// `key` is the one this document was signed with. A producer can change keys in the middle
    /// of a series, and each document keeps the version it used (Despacho n.º 8632/2014, 2.1.3
    /// and 2.1.4).
    pub fn check(
        &mut self,
        document: &IssuedDocument<'_>,
        key: &PublicKey,
    ) -> Result<Vec<Notice>, SeriesProblem> {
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

        let mut notices = Vec::new();
        let chained = SignedFields {
            date: document.date,
            system_entry_date: document.system_entry_date,
            number: document.number,
            gross: document.gross,
            previous_signature: last.map(|last| last.signature.as_str()),
        };
        let mut result = key.verify(&chained, document.signature);
        if result == Err(SignatureError::Mismatch) && last.is_some() {
            let restarted = SignedFields {
                previous_signature: None,
                ..chained
            };
            if key.verify(&restarted, document.signature).is_ok() {
                notices.push(Notice::ChainRestarted);
                result = Ok(());
            }
        }
        result.map_err(SeriesProblem::Signature)?;

        // `verify` has checked the format of the dates, so they can be compared as text.
        if last.is_some_and(|last| document.date < last.date.as_str()) {
            notices.push(Notice::DateWentBack);
        }
        if last.is_some_and(|last| document.system_entry_date < last.system_entry_date.as_str()) {
            notices.push(Notice::ClockWentBack);
        }
        self.last = Some(LastChecked {
            sequence: expected,
            date: document.date.to_string(),
            system_entry_date: document.system_entry_date.to_string(),
            signature: document.signature.to_string(),
        });
        Ok(notices)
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
    /// When it was saved, in seconds since 1970 (UTC). The local time that goes in SAF-T isn't
    /// enough: it repeats an hour in October, and the Azores are an hour behind Lisbon.
    pub saved_at: i64,
}

/// What has to be known about a series to issue its next document. Read it and save the new
/// document in the same transaction, with the series locked.
#[derive(Debug, Clone, Copy)]
pub struct SeriesState<'a> {
    /// The first number to issue in the series.
    pub first: u64,
    pub last: Option<LastDocument<'a>>,
    /// When the company last saved a document of any type, in any series.
    pub latest_saved_at_in_any_series: Option<i64>,
}

/// The current time.
#[derive(Debug, Clone, Copy)]
pub struct Clock<'a> {
    /// The local date where the document is issued, as `YYYY-MM-DD`.
    pub today: &'a str,
    /// Seconds since 1970 (UTC).
    pub now: i64,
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
    /// The clock is behind the last document of any series, including this one.
    ClockBehind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NumberingError {
    InvalidDate,
    DateBeforeLast,
    /// The clock is behind the last document of a series of recovered ones.
    ClockBehindLast,
    SeriesFull,
}

impl fmt::Display for NumberingError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidDate => "dates must be YYYY-MM-DD",
            Self::DateBeforeLast => "the date is before the last document of the series",
            Self::ClockBehindLast => "the clock is behind the last document of the series",
            Self::SeriesFull => "the series has no numbers left",
        })
    }
}

impl std::error::Error for NumberingError {}

impl SeriesState<'_> {
    /// The number of a document with this date, saved now.
    ///
    /// Law: Despacho n.º 8632/2014.
    /// - 1.6: documents are issued in time order and numbered without gaps.
    /// - 3.4.2: a date in the future needs a warning. After it, the series can't go back.
    /// - 3.4.3: if the clock is behind the last document of any series, someone has to confirm
    ///   that it's right.
    ///
    /// Open questions:
    /// - 3.2.1 says numbers follow the date and time of issue, so a document saved after a
    ///   confirmation can break that order within its series. We follow 3.4.3, which is explicit:
    ///   it asks for a confirmation, whatever the series.
    /// - 3.4.3 says to compare the clock with the last `SystemEntryDate`, which is local time. We
    ///   compare in UTC instead. Otherwise someone would have to confirm a clock that is right in
    ///   the hour that repeats in October, and whenever a shop in the Azores issues a document
    ///   less than an hour after one in Lisbon.
    ///
    /// The ones recovered from a duplicate go with [`Self::next_recovered`]. The ones from paper (2.4) aren't supported
    /// yet.
    pub fn next(&self, date: &str, clock: Clock<'_>) -> Result<NextDocument, NumberingError> {
        let last_date = self.last.map_or(date, |last| last.date);
        if ![date, clock.today, last_date].into_iter().all(is_date) {
            return Err(NumberingError::InvalidDate);
        }
        if date < last_date {
            return Err(NumberingError::DateBeforeLast);
        }
        let sequence = next_sequence(self.first, self.last.map(|last| last.sequence))
            .ok_or(NumberingError::SeriesFull)?;

        let mut warnings = Vec::new();
        if date > clock.today {
            warnings.push(Warning::FutureDate);
        }
        let last_saved_at = self.last.map(|last| last.saved_at);
        if last_saved_at.max(self.latest_saved_at_in_any_series) > Some(clock.now) {
            warnings.push(Warning::ClockBehind);
        }
        Ok(NextDocument { sequence, warnings })
    }
}

impl SeriesState<'_> {
    /// The number of a document recovered from its duplicate, in a series only for them (Despacho n.º 8632/2014, 2.5).
    /// The date is the one of the duplicate, so it can be before the last one (2.5.6): people find them in any order.
    ///
    /// Our reading: the time when they are saved never goes back, not even with a confirmation, because it's all that
    /// says in which order they were recovered.
    pub fn next_recovered(
        &self,
        date: &str,
        clock: Clock<'_>,
    ) -> Result<NextDocument, NumberingError> {
        if self.last.is_some_and(|last| last.saved_at > clock.now) {
            return Err(NumberingError::ClockBehindLast);
        }
        let state = SeriesState {
            first: self.first,
            last: self.last.map(|last| LastDocument {
                sequence: last.sequence,
                date,
                saved_at: last.saved_at,
            }),
            latest_saved_at_in_any_series: self.latest_saved_at_in_any_series,
        };
        state.next(date, clock)
    }
}

fn next_sequence(first: u64, last: Option<u64>) -> Option<u64> {
    last.map_or(Some(first), |last| last.checked_add(1))
}
