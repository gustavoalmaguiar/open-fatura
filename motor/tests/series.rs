// SPDX-License-Identifier: Apache-2.0
//! Document numbers and what comes next in a series. `official_saft.rs` checks whole series.
#![allow(clippy::unwrap_used)]

use open_fatura_motor::{
    Clock, DocumentNumber, InvalidNumber, LastDocument, NextDocument, NumberingError, SeriesState,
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

/// 2026-03-10 at 15:00 in Lisbon, in seconds since 1970.
const THREE_PM: i64 = 1_773_154_800;
const HOUR: i64 = 3_600;
const DAY: i64 = 24 * HOUR;

/// A series whose last document is number 7, saved on 10 March at 15:00.
fn state() -> SeriesState<'static> {
    SeriesState {
        first: 1,
        last: Some(LastDocument {
            sequence: 7,
            date: "2026-03-10",
            saved_at: THREE_PM,
        }),
        latest_saved_at_in_any_series: Some(THREE_PM),
    }
}

fn clock(today: &str, now: i64) -> Clock<'_> {
    Clock { today, now }
}

fn next(sequence: u64, warnings: &[Warning]) -> Result<NextDocument, NumberingError> {
    Ok(NextDocument {
        sequence,
        warnings: warnings.to_vec(),
    })
}

#[test]
fn a_new_series_starts_at_its_first_number() {
    let state = SeriesState {
        first: 51,
        last: None,
        latest_saved_at_in_any_series: None,
    };
    assert_eq!(
        state.next("2026-03-10", clock("2026-03-10", THREE_PM)),
        next(51, &[])
    );
}

#[test]
fn numbers_follow_each_other() {
    assert_eq!(
        state().next("2026-03-11", clock("2026-03-11", THREE_PM + DAY)),
        next(8, &[])
    );
}

#[test]
fn two_documents_can_share_the_same_second() {
    assert_eq!(
        state().next("2026-03-10", clock("2026-03-10", THREE_PM)),
        next(8, &[])
    );
}

#[test]
fn the_date_can_be_in_the_past_but_not_before_the_last_document() {
    let clock = clock("2026-03-15", THREE_PM + 5 * DAY);
    assert_eq!(state().next("2026-03-10", clock), next(8, &[]));
    assert_eq!(
        state().next("2026-03-09", clock),
        Err(NumberingError::DateBeforeLast)
    );
}

/// Someone finds the duplicate of an older one later (Despacho n.º 8632/2014, 2.5.6).
#[test]
fn only_the_date_of_a_recovered_document_can_go_back() {
    let now = clock("2026-04-02", THREE_PM + 23 * DAY);
    for date in ["2026-01-05", "2026-03-10", "2026-03-31"] {
        assert_eq!(state().next_recovered(date, now), next(8, &[]), "{date}");
    }
    let wrong = state().next_recovered("2026-02-30", now);
    assert_eq!(wrong, Err(NumberingError::InvalidDate));
    let ahead = state().next_recovered("2026-04-03", now);
    assert_eq!(ahead, next(8, &[Warning::FutureDate]));
    // Nobody can confirm this one. Behind another series, they can (3.4.3).
    let behind = clock("2026-03-10", THREE_PM - 1);
    let refused = state().next_recovered("2026-01-05", behind);
    assert_eq!(refused, Err(NumberingError::ClockBehindLast));
    let first = SeriesState {
        last: None,
        latest_saved_at_in_any_series: Some(THREE_PM),
        ..state()
    };
    let allowed = first.next_recovered("2026-01-05", behind).unwrap();
    assert_eq!(allowed.warnings, [Warning::ClockBehind]);
}

#[test]
fn warns_about_a_date_in_the_future() {
    let clock = clock("2026-03-10", THREE_PM + HOUR);
    assert_eq!(
        state().next("2026-03-11", clock),
        next(8, &[Warning::FutureDate])
    );
}

#[test]
fn after_a_future_date_the_series_does_not_go_back_to_today() {
    let last = LastDocument {
        sequence: 8,
        date: "2026-03-20",
        saved_at: THREE_PM + HOUR,
    };
    let state = SeriesState {
        last: Some(last),
        ..state()
    };
    let clock = clock("2026-03-11", THREE_PM + DAY);
    assert_eq!(
        state.next("2026-03-11", clock),
        Err(NumberingError::DateBeforeLast)
    );
}

#[test]
fn warns_about_a_clock_behind_the_last_document_of_the_series() {
    let clock = clock("2026-03-10", THREE_PM - 1);
    let expected = next(8, &[Warning::ClockBehind]);
    assert_eq!(state().next("2026-03-10", clock), expected);
    // Even if the caller has no other series to report.
    let state = SeriesState {
        latest_saved_at_in_any_series: None,
        ..state()
    };
    assert_eq!(state.next("2026-03-10", clock), expected);
}

#[test]
fn warns_about_a_clock_behind_another_series() {
    let latest = Some(THREE_PM + 2 * DAY);
    let state = SeriesState {
        latest_saved_at_in_any_series: latest,
        ..state()
    };
    let clock = clock("2026-03-11", THREE_PM + DAY);
    assert_eq!(
        state.next("2026-03-11", clock),
        next(8, &[Warning::ClockBehind])
    );
    assert_eq!(
        state.next("2026-03-12", clock),
        next(8, &[Warning::FutureDate, Warning::ClockBehind])
    );
}

#[test]
fn keeps_issuing_when_the_clocks_go_back_in_october() {
    // 01:50 in summer time. Twenty minutes later the clock on the wall says 01:10.
    let saved_at = 1_792_889_400;
    let last = LastDocument {
        sequence: 7,
        date: "2026-10-25",
        saved_at,
    };
    let state = SeriesState {
        last: Some(last),
        latest_saved_at_in_any_series: Some(saved_at),
        ..state()
    };
    let clock = clock("2026-10-25", saved_at + 20 * 60);
    assert_eq!(state.next("2026-10-25", clock), next(8, &[]));
}

#[test]
fn refuses_dates_in_any_other_format() {
    let now = THREE_PM + DAY;
    for (date, today) in [("2026-3-11", "2026-03-11"), ("2026-03-11", "11-03-2026")] {
        assert_eq!(
            state().next(date, clock(today, now)),
            Err(NumberingError::InvalidDate)
        );
    }
    let last = LastDocument {
        date: "yesterday",
        ..state().last.unwrap()
    };
    let broken = SeriesState {
        last: Some(last),
        ..state()
    };
    let clock = clock("2026-03-11", now);
    assert_eq!(
        broken.next("2026-03-11", clock),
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
    let clock = clock("2026-03-11", THREE_PM + DAY);
    assert_eq!(
        state.next("2026-03-11", clock),
        Err(NumberingError::SeriesFull)
    );
}
