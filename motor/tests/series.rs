// SPDX-License-Identifier: Apache-2.0
//! Document numbers and what comes next in a series. `official_saft.rs` checks whole series.
#![allow(clippy::unwrap_used)]

use open_fatura_motor::{
    DocumentNumber, InvalidNumber, LastDocument, NextDocument, NumberingError, SeriesState,
    Warning, is_series_identifier,
};

#[test]
fn splits_a_number_and_puts_it_back_together() {
    let number = DocumentNumber::parse("1N 8/00001").unwrap();
    assert_eq!(
        (number.kind, number.series, number.sequence),
        ("1N", "8", "00001")
    );
    assert_eq!(number.to_string(), "1N 8/00001");
    assert_eq!(DocumentNumber::parse("1N 8"), Err(InvalidNumber));
}

#[test]
fn accepts_the_series_identifiers_the_at_accepts() {
    let longest = "A".repeat(35);
    for series in ["A", "2026", "2026A", "loja-1.2026_B", "A1", "BAT", &longest] {
        assert!(is_series_identifier(series), "{series}");
    }
}

#[test]
fn refuses_the_series_identifiers_the_at_refuses() {
    let too_long = "A".repeat(36);
    for series in [
        "", "Á", "ç", "A B", "A/B", "A;B", "-A", "A-", ".A", "A_", "A--B", "A._B", "AT", "AT2026",
        // The AT treats upper and lower case as the same series.
        "at1", "At1", &too_long,
    ] {
        assert!(!is_series_identifier(series), "{series}");
    }
}

/// A series whose last document is number 7, from 10 March at 15:00.
fn state() -> SeriesState<'static> {
    SeriesState {
        first: 1,
        last: Some(LastDocument {
            sequence: 7,
            date: "2026-03-10",
            system_entry_date: "2026-03-10T15:00:00",
        }),
        latest_entry_in_any_series: Some("2026-03-10T15:00:00"),
    }
}

fn next(sequence: u64, warnings: &[Warning]) -> Result<NextDocument, NumberingError> {
    Ok(NextDocument {
        sequence,
        warnings: warnings.to_vec(),
    })
}

#[test]
fn a_new_series_starts_at_the_number_told_to_the_at() {
    let state = SeriesState {
        first: 51,
        last: None,
        latest_entry_in_any_series: None,
    };
    assert_eq!(
        state.next("2026-03-10", "2026-03-10T15:00:00"),
        next(51, &[])
    );
}

#[test]
fn numbers_follow_each_other() {
    assert_eq!(
        state().next("2026-03-11", "2026-03-11T09:00:00"),
        next(8, &[])
    );
}

#[test]
fn two_documents_can_share_the_same_second() {
    assert_eq!(
        state().next("2026-03-10", "2026-03-10T15:00:00"),
        next(8, &[])
    );
}

#[test]
fn the_date_can_be_in_the_past_but_not_before_the_last_document() {
    let now = "2026-03-15T09:00:00";
    assert_eq!(state().next("2026-03-10", now), next(8, &[]));
    assert_eq!(
        state().next("2026-03-09", now),
        Err(NumberingError::DateBeforeLast)
    );
}

#[test]
fn warns_about_a_date_in_the_future() {
    let now = "2026-03-10T16:00:00";
    assert_eq!(
        state().next("2026-03-11", now),
        next(8, &[Warning::FutureDate])
    );
}

#[test]
fn after_a_future_date_the_series_does_not_go_back_to_today() {
    let last = LastDocument {
        sequence: 8,
        date: "2026-03-20",
        system_entry_date: "2026-03-10T16:00:00",
    };
    let state = SeriesState {
        last: Some(last),
        ..state()
    };
    let now = "2026-03-11T09:00:00";
    assert_eq!(
        state.next("2026-03-11", now),
        Err(NumberingError::DateBeforeLast)
    );
}

#[test]
fn refuses_a_clock_behind_the_last_document_of_the_series() {
    let now = "2026-03-10T14:59:59";
    assert_eq!(
        state().next("2026-03-10", now),
        Err(NumberingError::ClockBeforeLast)
    );
}

#[test]
fn warns_about_a_clock_behind_another_series() {
    let state = SeriesState {
        latest_entry_in_any_series: Some("2026-03-12T10:00:00"),
        ..state()
    };
    let now = "2026-03-11T09:00:00";
    assert_eq!(
        state.next("2026-03-11", now),
        next(8, &[Warning::ClockBehind])
    );
    assert_eq!(
        state.next("2026-03-12", now),
        next(8, &[Warning::FutureDate, Warning::ClockBehind])
    );
}

#[test]
fn refuses_dates_in_any_other_format() {
    for (date, now) in [
        ("2026-3-11", "2026-03-11T09:00:00"),
        ("2026-03-11", "2026-03-11 09:00:00"),
    ] {
        assert_eq!(state().next(date, now), Err(NumberingError::InvalidDate));
    }
    let broken = SeriesState {
        latest_entry_in_any_series: Some("yesterday"),
        ..state()
    };
    assert_eq!(
        broken.next("2026-03-11", "2026-03-11T09:00:00"),
        Err(NumberingError::InvalidDate)
    );
}

#[test]
fn does_not_wrap_around_at_the_largest_number() {
    let last = LastDocument {
        sequence: u64::MAX,
        ..state().last.unwrap()
    };
    let state = SeriesState {
        last: Some(last),
        ..state()
    };
    assert_eq!(
        state.next("2026-03-11", "2026-03-11T09:00:00"),
        Err(NumberingError::SeriesFull)
    );
}
