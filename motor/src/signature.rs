// SPDX-License-Identifier: Apache-2.0
//! Document signatures. The private key never comes here: this module builds the text to sign and
//! checks signatures that already exist.

use base64ct::{Base64, Encoding};
use rsa::pkcs1v15::{Signature, VerifyingKey};
use rsa::pkcs8::DecodePublicKey;
use rsa::signature::Verifier;
use rsa::traits::PublicKeyParts;
use rust_decimal::Decimal;
use sha1::Sha1;
use std::fmt;

/// 1024 bits (Despacho n.º 8632/2014, 6.2).
const KEY_BYTES: usize = 128;
/// 128 bytes in base64, without line breaks (Despacho n.º 8632/2014, 7.1).
const SIGNATURE_CHARACTERS: usize = 172;

/// What the signature of a document covers.
///
/// Law: Portaria n.º 363/2010, article 6(1) for sales documents and article 7(2) for transport
/// and working documents.
#[derive(Debug, Clone, Copy)]
pub struct SignedFields<'a> {
    /// `YYYY-MM-DD`. `InvoiceDate`, `MovementDate` or `WorkDate` in SAF-T.
    pub date: &'a str,
    /// `YYYY-MM-DDThh:mm:ss`. When the document was saved.
    pub system_entry_date: &'a str,
    /// The whole number, such as `FT A/1`.
    pub number: &'a str,
    /// The total with taxes, in euros and rounded to cents.
    pub gross: Decimal,
    /// The signature of the previous document of the same type and series. `None` in the first one.
    pub previous_signature: Option<&'a str>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignatureError {
    /// Not a public key in PEM, or not one of 1024 bits.
    InvalidKey,
    InvalidDate,
    InvalidNumber,
    InvalidGross,
    /// Not 172 characters of base64.
    MalformedSignature,
    /// The previous signature isn't 172 characters of base64.
    MalformedPreviousSignature,
    /// The signature belongs to another key or to other values.
    Mismatch,
}

impl fmt::Display for SignatureError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidKey => "the public key must be a 1024-bit RSA key in PEM",
            Self::InvalidDate => "dates must be YYYY-MM-DD or YYYY-MM-DDThh:mm:ss",
            Self::InvalidNumber => "the number must be like FT A/1, with up to 60 characters",
            Self::InvalidGross => "the total must be zero or more, rounded to two decimal places",
            Self::MalformedSignature => "the signature must be 172 characters of base64",
            Self::MalformedPreviousSignature => {
                "the previous signature must be 172 characters of base64"
            }
            Self::Mismatch => "the signature doesn't match the document",
        })
    }
}

impl std::error::Error for SignatureError {}

impl SignedFields<'_> {
    /// The text to sign, with the fields separated by `;`.
    ///
    /// Law:
    /// - Despacho n.º 8632/2014, 4.4 and 7.1: the format. The first document of a series has no
    ///   previous signature and keeps the last `;`.
    /// - Despacho n.º 8632/2014, 2.6.7: the total has two decimal places.
    /// - Portaria n.º 302/2016, annex I, 4.1.4.1: how a document number is made up.
    /// - Portaria n.º 302/2016, annex I, 1(j): dates have no time zone and no milliseconds.
    pub fn message(&self) -> Result<String, SignatureError> {
        if !is_date(self.date) || !is_date_time(self.system_entry_date) {
            return Err(SignatureError::InvalidDate);
        }
        if !is_document_number(self.number) {
            return Err(SignatureError::InvalidNumber);
        }
        if self
            .previous_signature
            .is_some_and(|previous| decode(previous).is_none())
        {
            return Err(SignatureError::MalformedPreviousSignature);
        }
        let mut gross = self.gross.normalize();
        if gross.scale() > 2 || gross < Decimal::ZERO {
            return Err(SignatureError::InvalidGross);
        }
        gross.rescale(2);
        Ok(format!(
            "{};{};{};{gross};{}",
            self.date,
            self.system_entry_date,
            self.number,
            self.previous_signature.unwrap_or_default()
        ))
    }
}

/// The public half of the key that signs documents.
///
/// The law requires RSA with 1024 bits, SHA-1 and PKCS#1 v1.5 (Despacho n.º 8632/2014, 6.2). They
/// are too weak for new uses.
#[derive(Debug, Clone)]
pub struct PublicKey(VerifyingKey<Sha1>);

impl PublicKey {
    pub fn from_pem(pem: &str) -> Result<Self, SignatureError> {
        rsa::PublicKey::from_public_key_pem(pem)
            .ok()
            .filter(|key| key.size() == KEY_BYTES)
            .map(|key| Self(VerifyingKey::new(key)))
            .ok_or(SignatureError::InvalidKey)
    }

    /// Checks the signature of one document. To check a series, pass each signature on as the
    /// `previous_signature` of the next document.
    pub fn verify(&self, fields: &SignedFields<'_>, signature: &str) -> Result<(), SignatureError> {
        let message = fields.message()?;
        let signature = decode(signature).ok_or(SignatureError::MalformedSignature)?;
        self.0
            .verify(message.as_bytes(), &signature)
            .map_err(|_| SignatureError::Mismatch)
    }
}

/// Reads a signature in base64. The length is checked first because it's fixed by law.
fn decode(signature: &str) -> Option<Signature> {
    if signature.len() != SIGNATURE_CHARACTERS {
        return None;
    }
    let bytes = Base64::decode_vec(signature).ok()?;
    Signature::try_from(bytes.as_slice()).ok()
}

/// Type, space, series, slash and sequential number, as in `FT A/1`. This is the pattern of
/// `InvoiceNo` and `DocumentNumber` in the SAF-T schema, `[^ ]+ [^/^ ]+/[0-9]+`, without control
/// characters. The schema allows `;` in a series, and so do we: the text to sign stays
/// unambiguous, because no other field can contain one.
fn is_document_number(number: &str) -> bool {
    let Some((kind, rest)) = number.split_once(' ') else {
        return false;
    };
    let Some((series, sequence)) = rest.split_once('/') else {
        return false;
    };
    !kind.is_empty()
        && !series.is_empty()
        && !series.contains([' ', '^'])
        && !sequence.is_empty()
        && sequence.bytes().all(|byte| byte.is_ascii_digit())
        && !number.contains(char::is_control)
        && number.chars().count() <= 60
}

fn is_date(text: &str) -> bool {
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

fn is_date_time(text: &str) -> bool {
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
