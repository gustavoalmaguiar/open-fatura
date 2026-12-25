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

#[test]
fn the_other_documents_end_in_the_previous_signature() {
    // Despacho n.º 8632/2014, 4.6, with a shortened signature.
    let fields = SignedFields {
        date: "2013-07-01",
        system_entry_date: "2013-07-01T11:27:08",
        number: "FS 001/0009",
        gross: Decimal::from(200),
        previous_signature: Some("mYJEv4iGwLcnQbRD7dPs2uD1mX08XjXIKcGg3"),
    };
    assert_eq!(
        fields.message().unwrap(),
        "2013-07-01;2013-07-01T11:27:08;FS 001/0009;200.00;mYJEv4iGwLcnQbRD7dPs2uD1mX08XjXIKcGg3"
    );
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
