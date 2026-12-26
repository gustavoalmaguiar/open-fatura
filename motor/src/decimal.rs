// SPDX-License-Identifier: Apache-2.0
use rust_decimal::Decimal;

/// Reads an exact decimal written as `12`, `-12` or `12.5`, and nothing else.
/// `Decimal::from_str_exact` alone would also read `1_5` as 15.
pub fn parse_decimal(text: &str) -> Option<Decimal> {
    let digits = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
    let unsigned = text.strip_prefix('-').unwrap_or(text);
    let plain = match unsigned.split_once('.') {
        Some((whole, fraction)) => digits(whole) && digits(fraction),
        None => digits(unsigned),
    };
    plain.then(|| Decimal::from_str_exact(text).ok()).flatten()
}
