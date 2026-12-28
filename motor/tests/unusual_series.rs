// SPDX-License-Identifier: Apache-2.0
//! Series that are intact but unusual. The AT demo file has none, so these are signed with keys
//! made up on the spot.
#![allow(clippy::unwrap_used)]

use base64ct::{Base64, Encoding};
use getrandom::SysRng;
use open_fatura_motor::{
    Decimal, IssuedDocument, Notice, PublicKey, SeriesProblem, SeriesVerifier, SignatureError,
    SignedFields,
};
use rsa::pkcs1v15::SigningKey;
use rsa::pkcs8::{EncodePublicKey, LineEnding};
use rsa::signature::{SignatureEncoding, Signer};
use rsa::traits::PublicKeyParts;
use sha1::Sha1;

struct TestKey {
    private: SigningKey<Sha1>,
    public: PublicKey,
}

impl TestKey {
    fn new() -> Self {
        let private = rsa::PrivateKey::new(&mut SysRng, 1024).unwrap();
        let pem = private
            .to_public_key()
            .to_public_key_pem(LineEnding::LF)
            .unwrap();
        Self {
            private: SigningKey::new(private),
            public: PublicKey::from_pem(&pem).unwrap(),
        }
    }

    fn sign(&self, (number, date, entry): Row, previous_signature: Option<&str>) -> String {
        let fields = SignedFields {
            date,
            system_entry_date: entry,
            number,
            gross: Decimal::ONE,
            previous_signature,
        };
        let signature = self.private.sign(fields.message().unwrap().as_bytes());
        Base64::encode_string(&signature.to_vec())
    }
}

/// Number, date and system entry date.
type Row = (&'static str, &'static str, &'static str);

fn issued<'a>((number, date, system_entry_date): Row, signature: &'a str) -> IssuedDocument<'a> {
    IssuedDocument {
        date,
        system_entry_date,
        number,
        gross: Decimal::ONE,
        signature,
    }
}

/// Signs both documents, the second one chained to the first, and returns what the verifier says
/// about the second.
fn check_second(first: Row, second: Row) -> Result<Vec<Notice>, SeriesProblem> {
    let key = TestKey::new();
    let first_signature = key.sign(first, None);
    let second_signature = key.sign(second, Some(&first_signature));
    let mut verifier = SeriesVerifier::new("FT", "A", 1);
    assert_eq!(
        verifier.check(&issued(first, &first_signature), &key.public),
        Ok(vec![])
    );
    let result = verifier.check(&issued(second, &second_signature), &key.public);
    assert_eq!(
        verifier.last_sequence(),
        Some(if result.is_ok() { 2 } else { 1 })
    );
    result
}

#[test]
fn notices_a_clock_that_went_back() {
    let result = check_second(
        ("FT A/1", "2026-10-25", "2026-10-25T01:50:00"),
        ("FT A/2", "2026-10-25", "2026-10-25T01:10:00"),
    );
    assert_eq!(result, Ok(vec![Notice::ClockWentBack]));
}

#[test]
fn notices_a_date_that_went_back() {
    let result = check_second(
        ("FT A/1", "2026-03-20", "2026-03-20T10:00:00"),
        ("FT A/2", "2026-03-05", "2026-03-20T11:00:00"),
    );
    assert_eq!(result, Ok(vec![Notice::DateWentBack]));
}

#[test]
fn an_ordinary_document_has_no_notices() {
    let result = check_second(
        ("FT A/1", "2026-03-20", "2026-03-20T10:00:00"),
        ("FT A/2", "2026-03-20", "2026-03-20T10:00:00"),
    );
    assert_eq!(result, Ok(vec![]));
}

#[test]
fn notices_a_chain_that_starts_again() {
    let key = TestKey::new();
    let rows: [Row; 3] = [
        ("FT A/1", "2026-12-30", "2026-12-30T10:00:00"),
        ("FT A/2", "2027-01-02", "2027-01-02T10:00:00"),
        ("FT A/3", "2027-01-02", "2027-01-02T11:00:00"),
    ];
    let first = key.sign(rows[0], None);
    let second = key.sign(rows[1], None);
    let third = key.sign(rows[2], Some(&second));
    let mut verifier = SeriesVerifier::new("FT", "A", 1);
    let mut check = |row, signature: &str| verifier.check(&issued(row, signature), &key.public);
    assert_eq!(check(rows[0], &first), Ok(vec![]));
    assert_eq!(check(rows[1], &second), Ok(vec![Notice::ChainRestarted]));
    assert_eq!(check(rows[2], &third), Ok(vec![]));
}

#[test]
fn a_chain_goes_on_when_the_key_changes() {
    let (old, new) = (TestKey::new(), TestKey::new());
    let first: Row = ("FT A/1", "2026-03-20", "2026-03-20T10:00:00");
    let second: Row = ("FT A/2", "2026-03-21", "2026-03-21T10:00:00");
    let first_signature = old.sign(first, None);
    let second_signature = new.sign(second, Some(&first_signature));
    let mut verifier = SeriesVerifier::new("FT", "A", 1);
    assert_eq!(
        verifier.check(&issued(first, &first_signature), &old.public),
        Ok(vec![])
    );
    let second = issued(second, &second_signature);
    let mismatch = SeriesProblem::Signature(SignatureError::Mismatch);
    assert_eq!(verifier.check(&second, &old.public), Err(mismatch));
    assert_eq!(verifier.check(&second, &new.public), Ok(vec![]));
}

#[test]
fn a_signature_chained_to_another_document_is_a_problem() {
    let key = TestKey::new();
    let first: Row = ("FT A/1", "2026-03-20", "2026-03-20T10:00:00");
    let second: Row = ("FT A/2", "2026-03-21", "2026-03-21T10:00:00");
    let first_signature = key.sign(first, None);
    let elsewhere = key.sign(("FT B/1", "2026-03-20", "2026-03-20T10:00:00"), None);
    let second_signature = key.sign(second, Some(&elsewhere));
    let mut verifier = SeriesVerifier::new("FT", "A", 1);
    assert_eq!(
        verifier.check(&issued(first, &first_signature), &key.public),
        Ok(vec![])
    );
    assert_eq!(
        verifier.check(&issued(second, &second_signature), &key.public),
        Err(SeriesProblem::Signature(SignatureError::Mismatch))
    );
}

/// It says who made a signature, and never what it was for.
#[test]
fn a_key_knows_its_signatures() {
    let (key, other) = (TestKey::new(), TestKey::new());
    let row = ("FT A/1", "2026-01-02", "2026-01-02T10:00:00");
    let signature = key.sign(row, None);
    assert!(key.public.made(&signature));
    assert!(!other.public.made(&signature));
    // Whatever it was for, and it says nothing about that.
    let another = key.sign(("FT B/9", row.1, row.2), Some(&signature));
    assert!(key.public.made(&another));
    let changed = match signature.strip_prefix('b') {
        Some(rest) => format!("c{rest}"),
        None => format!("b{}", &signature[1..]),
    };
    // Zero and one stay the same with any key.
    let number = |last: u8| Base64::encode_string(&[[0; 127].as_slice(), &[last]].concat());
    for wrong in [&changed, &number(0), &number(1), "", &signature[1..]] {
        assert!(!key.public.made(wrong), "{wrong}");
    }
}

/// The same signature plus the number of the key would also give back the right text. RFC 8017, 5.2.2, only
/// takes numbers below the one of the key, so that each signature is written in one way.
#[test]
fn a_signature_is_only_written_in_one_way() {
    // The sum has to fit in 128 bytes, which depends on the key.
    let (public, signature, sum) = loop {
        let private = rsa::PrivateKey::new(&mut SysRng, 1024).unwrap();
        let pem = private.to_public_key().to_public_key_pem(LineEnding::LF);
        let number = private.n().to_be_bytes();
        let signature = SigningKey::<Sha1>::new(private).sign(b"a text").to_vec();
        let mut carry = 0;
        let mut sum: Vec<u8> = Vec::new();
        for (one, two) in signature.iter().zip(&*number).rev() {
            let digit = u16::from(*one) + u16::from(*two) + carry;
            sum.insert(0, digit.to_le_bytes()[0]);
            carry = digit >> 8;
        }
        if carry == 0 {
            break (PublicKey::from_pem(&pem.unwrap()).unwrap(), signature, sum);
        }
    };
    assert!(public.made(&Base64::encode_string(&signature)));
    assert!(!public.made(&Base64::encode_string(&sum)));
}

/// The same key is always the same bytes, however its file was written.
#[test]
fn a_key_comes_back_from_what_it_gives() {
    let private = rsa::PrivateKey::new(&mut SysRng, 1024).unwrap();
    let [unix, windows] = [LineEnding::LF, LineEnding::CRLF].map(|ending| {
        let pem = private.to_public_key().to_public_key_pem(ending).unwrap();
        (PublicKey::from_pem(&pem).unwrap(), pem)
    });
    let der = unix.0.to_der().unwrap();
    assert_eq!(windows.0.to_der().unwrap(), der);
    let back = PublicKey::from_der(&der).unwrap();
    assert_eq!(
        (back.to_der().unwrap(), back.to_pem().unwrap()),
        (der.clone(), unix.1)
    );
    // As when the file is read, only the ones that the law asks for.
    let long = rsa::PrivateKey::new(&mut SysRng, 2048).unwrap();
    let long = long.to_public_key().to_public_key_der().unwrap();
    for wrong in [long.as_bytes(), &der[1..], &[]] {
        let result = PublicKey::from_der(wrong);
        assert!(matches!(result, Err(SignatureError::InvalidKey)));
    }
}
