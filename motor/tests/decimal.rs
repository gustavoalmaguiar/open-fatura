// SPDX-License-Identifier: Apache-2.0
use open_fatura_motor::{Decimal, parse_decimal};

#[test]
fn reads_plain_decimals_only() {
    assert_eq!(parse_decimal("12.50"), Some(Decimal::new(1250, 2)));
    assert_eq!(parse_decimal("-3"), Some(Decimal::from(-3)));
    for text in [
        "", "-", "1_5", "+5", "5.", ".5", "1,5", "1e3", " 1", "1.2.3", "١",
    ] {
        assert_eq!(parse_decimal(text), None, "{text}");
    }
    // One digit more than a Decimal can hold.
    assert_eq!(parse_decimal("0.12345678901234567890123456789"), None);
}
