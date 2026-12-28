// SPDX-License-Identifier: Apache-2.0
use open_fatura_motor::is_likely_nif;

/// No NIF of a real person or company: the example, the one of final consumers (Portaria n.º
/// 302/2016, annex I, 2.2.3) and sums that end in each special case.
#[test]
fn finds_typing_mistakes_in_a_nif() {
    // The sums are 360, 396, 352 and 23. Divided by 11 they leave 8, 0, 0 and 1.
    for right in ["599999993", "999999990", "888888880", "100000070"] {
        assert!(is_likely_nif(right), "{right}");
    }
    for wrong in [
        "599999992",
        // Two digits swapped.
        "959999993",
        "",
        "5",
        "59999999",
        "5999999930",
        "PT599999993",
        "59999999A",
        "599 999 993",
        "５９９９９９９９３",
    ] {
        assert!(!is_likely_nif(wrong), "{wrong}");
    }
}

#[test]
fn a_wrong_check_digit_is_never_right() {
    for check in 0..=9 {
        assert_eq!(is_likely_nif(&format!("59999999{check}")), check == 3);
    }
}
