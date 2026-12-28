// SPDX-License-Identifier: Apache-2.0
//! The message format. `official_saft.rs` checks real signatures.
#![allow(clippy::unwrap_used)]

use open_fatura_motor::{Decimal, PublicKey, SignatureError, SignedFields};

/// First example in Despacho n.º 8632/2014, 7.1.
fn first_example() -> SignedFields<'static> {
    SignedFields {
        date: "2010-05-18",
        system_entry_date: "2010-05-18T11:22:19",
        number: "FAC 001/14",
        gross: Decimal::new(312, 2),
        previous_signature: None,
    }
}

#[test]
fn the_first_document_of_a_series_ends_in_a_semicolon() {
    let message = first_example().message().unwrap();
    assert_eq!(message, "2010-05-18;2010-05-18T11:22:19;FAC 001/14;3.12;");
}

/// The signature of that example. It uses a key the AT doesn't publish, so it can't be verified.
const FIRST_SIGNATURE: &str = concat!(
    "oso2FoOw4V941CwKTrv6xwzUrOtxBWCwU0yLVAqKwf0CNKZHMETG1XZZC4spRSyby1uDXBggplogrl8gHnvevA00UE",
    "oAvGJo9Fa3DOA0MhZNDa9/rNvu71pp+0zHmN2ra5IWpiHcgmUYxm5qamLBk49rkgvl7h1myKCYBKqgu60="
);

/// Second example in the same place. It leaves out the seconds, which are required elsewhere.
fn second_example() -> SignedFields<'static> {
    SignedFields {
        date: "2010-05-18",
        system_entry_date: "2010-05-18T15:25:00",
        number: "FAC 001/15",
        gross: Decimal::new(2562, 2),
        previous_signature: Some(FIRST_SIGNATURE),
    }
}

#[test]
fn the_other_documents_end_in_the_previous_signature() {
    assert_eq!(
        second_example().message().unwrap(),
        format!("2010-05-18;2010-05-18T15:25:00;FAC 001/15;25.62;{FIRST_SIGNATURE}")
    );
}

#[test]
fn refuses_a_previous_signature_that_is_not_whole() {
    let wrapped = format!("{}\n{}", &FIRST_SIGNATURE[..64], &FIRST_SIGNATURE[65..]);
    let not_base64 = FIRST_SIGNATURE.replace('+', ";");
    for previous in [
        "",
        "0",
        "20.00;",
        &FIRST_SIGNATURE[..100],
        &wrapped,
        &not_base64,
    ] {
        let fields = SignedFields {
            previous_signature: Some(previous),
            ..second_example()
        };
        assert_eq!(
            fields.message(),
            Err(SignatureError::MalformedPreviousSignature),
            "{previous:?}"
        );
    }
}

#[test]
fn refuses_numbers_that_do_not_follow_the_official_format() {
    let too_long = format!("FT {}/1", "A".repeat(56));
    for number in [
        "",
        "FT1",
        "FT A",
        "FT A/",
        "FT /1",
        " A/1",
        "FT A/1a",
        "FT  A/1",
        "FT A B/1",
        "FT A/B/1",
        "FT A^/1",
        "FT A/1 ",
        "FT A/1;5.00",
        "FT A\n/1",
        "FT A/١",
        &too_long,
    ] {
        let fields = SignedFields {
            number,
            ..first_example()
        };
        assert_eq!(
            fields.message(),
            Err(SignatureError::InvalidNumber),
            "{number:?}"
        );
    }
}

#[test]
fn accepts_numbers_that_follow_the_official_format() {
    let longest = format!("FT {}/1", "É".repeat(55));
    for number in ["FT A/1", "1N 8/00001", "F/T 2026-A.b/9", &longest] {
        let fields = SignedFields {
            number,
            ..first_example()
        };
        assert!(fields.message().is_ok(), "{number:?}");
    }
}

#[test]
fn the_total_always_has_two_decimal_places() {
    for (gross, expected) in [
        ("1000", ";1000.00;"),
        ("0.1", ";0.10;"),
        ("0", ";0.00;"),
        ("5.500", ";5.50;"),
    ] {
        let gross = Decimal::from_str_exact(gross).unwrap();
        let message = SignedFields {
            gross,
            ..first_example()
        }
        .message()
        .unwrap();
        assert!(message.ends_with(expected), "{message}");
    }
}

#[test]
fn refuses_a_total_that_is_negative_or_was_not_rounded() {
    for gross in [Decimal::new(3125, 3), Decimal::new(-1, 2)] {
        let fields = SignedFields {
            gross,
            ..first_example()
        };
        assert_eq!(
            fields.message(),
            Err(SignatureError::InvalidGross),
            "{gross}"
        );
    }
}

#[test]
fn zero_never_has_a_minus_sign() {
    let fields = SignedFields {
        gross: -Decimal::ZERO,
        ..first_example()
    };
    assert!(fields.message().unwrap().ends_with(";0.00;"));
}

#[test]
fn refuses_dates_in_any_other_format() {
    for date in [
        "2010-5-18",
        "18-05-2010",
        "2010/05/18",
        "2010-05-18 ",
        "2010-13-01",
        "2010-00-10",
        "2010-05-32",
        "2010-02-29",
        "",
    ] {
        let fields = SignedFields {
            date,
            ..first_example()
        };
        assert_eq!(fields.message(), Err(SignatureError::InvalidDate), "{date}");
    }
    // The example in 7.1 leaves out the seconds, but Portaria n.º 302/2016, annex I, 1(j), requires them.
    for system_entry_date in [
        "2010-05-18",
        "2010-05-18T11:22",
        "2010-05-18 11:22:19",
        "2010-05-18T11:22:19Z",
        "2010-05-18T11:22:19.000",
        "2010-05-18T24:00:00",
        "2010-05-18T11:60:00",
        "2010-05-18T11:22:60",
    ] {
        let fields = SignedFields {
            system_entry_date,
            ..first_example()
        };
        assert_eq!(
            fields.message(),
            Err(SignatureError::InvalidDate),
            "{system_entry_date}"
        );
    }
}

#[test]
fn accepts_the_29th_of_february_in_leap_years_only() {
    for (date, valid) in [
        ("2012-02-29", true),
        ("2000-02-29", true),
        ("1900-02-29", false),
    ] {
        let fields = SignedFields {
            date,
            ..first_example()
        };
        assert_eq!(fields.message().is_ok(), valid, "{date}");
    }
}

#[test]
fn refuses_keys_that_do_not_have_1024_bits() {
    let key = "-----BEGIN PUBLIC KEY-----\n\
MIIBIjANBgkqhkiG9w0BAQEFAAOCAQ8AMIIBCgKCAQEAlVb2mUKSRWrbajUZmOPd\n\
TSlBSlPNCLdtD+cm7NUDgBuecVdYleXIpd2XAjRqBnIzXHrEWWsjHYbFV98tWebA\n\
v8ASI8Lt5we/wONo6fFNeTM9Q1YScV9hu5zJk4sfVtL0W9+C2KonWrMrY4TUVMWN\n\
0ll3FtgMfVZ0vCEg3Bl1cw4Io0gbsQqso1lvQ4kcpfuvH4zVJ0sMcnkLEJY3YBCt\n\
7PZgiCXhzkC2Ojj+ExerJAsZBZmVZo7pbF9N0e1xTyce+PgZh0IgirZVNV6e1K3Z\n\
coL3iQfSWR1LCQMKyh3oHibyfitLHaf0ggz2LGZwDp/TJZ4cKXdzYoRISO4FhT2l\n\
ewIDAQAB\n\
-----END PUBLIC KEY-----";
    assert_eq!(
        PublicKey::from_pem(key).err(),
        Some(SignatureError::InvalidKey)
    );
    assert_eq!(
        PublicKey::from_pem("not a key").err(),
        Some(SignatureError::InvalidKey)
    );
}

/// Both have 1024 bits, and their private halves were never written down.
#[test]
fn tells_a_key_with_another_exponent() {
    let common = "-----BEGIN PUBLIC KEY-----\n\
MIGfMA0GCSqGSIb3DQEBAQUAA4GNADCBiQKBgQCvF3kL73dJq+4ZLptShIQYa3Ih\n\
SS1pPVvolnXUeYhIWmyOw5IaOYfLM2VzoJLFgsgBKDdWwA8+1vHgRGFLCT1VZCCK\n\
7G6+JHUt4YEqjjuPgy5wQMuAOca6URObY4O1D0lbqwpJO/T8d/q0uVlkSlZ21YMp\n\
Mz+BrYFvTO+i4MvwtwIDAQAB\n\
-----END PUBLIC KEY-----";
    let other = "-----BEGIN PUBLIC KEY-----\n\
MIGeMA0GCSqGSIb3DQEBAQUAA4GMADCBiAKBgQDPl+4y12xIuOzbPII5MHq22vZq\n\
ucO7qRGJ8jMtJm7+S+hMg7KCw6R9dM2vY2GtxZ7dieOGkbgyWqK+dd4oSo9jYC+2\n\
sE7tvqSZSbrUJFk7wTBAFt4ulNmQwe3Uru49Y5GBOrmRquVuzyZPaPIvvGXPVT6A\n\
Mhco5SkezXEKsAZjeQICAQE=\n\
-----END PUBLIC KEY-----";
    for (key, is_common) in [(common, true), (other, false)] {
        let key = PublicKey::from_pem(key).unwrap();
        assert_eq!(key.has_common_exponent(), is_common);
        // It's the same after the database keeps it.
        let kept = PublicKey::from_der(&key.to_der().unwrap()).unwrap();
        assert_eq!(kept.has_common_exponent(), is_common);
    }
}
