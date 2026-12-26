// SPDX-License-Identifier: Apache-2.0
//! Dates as SAF-T writes them: no time zone and no milliseconds (Portaria n.º 302/2016, annex I,
//! 1(j)).

/// `YYYY-MM-DD`, and a day that exists.
pub(crate) fn is_date(text: &str) -> bool {
    let Some([year, month, day]) = numbers(text, "0000-00-00") else {
        return false;
    };
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let last_day = match month {
        2 if leap => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    };
    (1..=12).contains(&month) && (1..=last_day).contains(&day)
}

/// `YYYY-MM-DDThh:mm:ss`, in local time. An hour repeats when the clocks go back in October, so
/// comparing two of these doesn't always tell which came first.
pub(crate) fn is_date_time(text: &str) -> bool {
    text.split_once('T').is_some_and(|(date, time)| {
        is_date(date)
            && numbers(time, "00:00:00")
                .is_some_and(|[hour, minute, second]| hour < 24 && minute < 60 && second < 60)
    })
}

/// Reads the three numbers of a text that follows `pattern`, where `0` stands for any digit.
fn numbers(text: &str, pattern: &str) -> Option<[u32; 3]> {
    let follows = text.len() == pattern.len()
        && text.bytes().zip(pattern.bytes()).all(|(byte, expected)| {
            if expected == b'0' {
                byte.is_ascii_digit()
            } else {
                byte == expected
            }
        });
    let mut parts = text.split(['-', ':']).map(str::parse);
    match (follows, parts.next(), parts.next(), parts.next()) {
        (true, Some(Ok(a)), Some(Ok(b)), Some(Ok(c))) => Some([a, b, c]),
        _ => None,
    }
}
