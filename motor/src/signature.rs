// SPDX-License-Identifier: Apache-2.0
//! Document signatures. The private key never comes here: this module builds the text to sign and
//! checks signatures that already exist.

use crate::DocumentNumber;
use crate::dates::{is_date, is_date_time};
use base64ct::{Base64, Encoding};
use rsa::BoxedUint;
use rsa::hazmat::rsa_encrypt;
use rsa::pkcs1v15::{Signature, VerifyingKey};
use rsa::pkcs8::{DecodePublicKey, EncodePublicKey, LineEnding};
use rsa::signature::{SignatureEncoding, Verifier};
use rsa::traits::PublicKeyParts;
use rust_decimal::Decimal;
use sha1::Sha1;
use std::fmt;
use std::iter::repeat_n;

/// 1024 bits (Despacho n.º 8632/2014, 6.2).
const KEY_BYTES: usize = 128;
/// 128 bytes in base64, without line breaks (Despacho n.º 8632/2014, 7.1).
const SIGNATURE_CHARACTERS: usize = 172;

/// What PKCS#1 v1.5 writes before a SHA-1 hash (RFC 8017, 9.2, note 1), which has 20 bytes.
const SHA1_START: [u8; 15] = [
    0x30, 0x21, 0x30, 0x09, 0x06, 0x05, 0x2b, 0x0e, 0x03, 0x02, 0x1a, 0x05, 0x00, 0x04, 0x14,
];
const SHA1_BYTES: usize = 20;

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
    /// It can also be `None` in the first one of a fiscal year (Despacho n.º 8632/2014, 2.1.5).
    pub previous_signature: Option<&'a str>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignatureError {
    /// Not a public key, or not one of 1024 bits.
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
        DocumentNumber::parse(self.number).map_err(|_| SignatureError::InvalidNumber)?;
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

    /// From what [`Self::to_der`] gives.
    pub fn from_der(der: &[u8]) -> Result<Self, SignatureError> {
        rsa::PublicKey::from_public_key_der(der)
            .ok()
            .filter(|key| key.size() == KEY_BYTES)
            .map(|key| Self(VerifyingKey::new(key)))
            .ok_or(SignatureError::InvalidKey)
    }

    /// As in `openssl pkey -pubout`.
    pub fn to_pem(&self) -> Result<String, SignatureError> {
        let pem = self.0.to_public_key_pem(LineEnding::LF);
        pem.map_err(|_| SignatureError::InvalidKey)
    }

    /// The key as it's in `openssl pkey -pubin -outform der`, which is always the same for the same key.
    pub fn to_der(&self) -> Result<Vec<u8>, SignatureError> {
        let der = self.0.to_public_key_der();
        der.map(|it| it.into_vec())
            .map_err(|_| SignatureError::InvalidKey)
    }

    /// Whether it has the public exponent of almost every key, 65537, which is also what OpenSSL uses if nobody
    /// says otherwise. A program can give another one to the keys that aren't for real documents.
    pub fn has_common_exponent(&self) -> bool {
        let key: &rsa::PublicKey = self.0.as_ref();
        *key.e() == BoxedUint::from(65537_u32)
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

    /// Whether this key made the signature, whatever the text was. After [`SignatureError::Mismatch`], it
    /// tells the two reasons apart: if this key made it, the document isn't the one that was signed. If not,
    /// it was another key, or it was never a signature.
    ///
    /// It says nothing about any document, so it never takes the place of [`Self::verify`].
    pub fn made(&self, signature: &str) -> bool {
        let Some(signature) = decode(signature) else {
            return false;
        };
        let key: &rsa::PublicKey = self.0.as_ref();
        let signature = BoxedUint::from_be_slice(&signature.to_bytes(), KEY_BYTES as u32 * 8);
        let Some(signature) = signature.ok().filter(|it| it < key.n().as_ref()) else {
            return false;
        };
        // The public operation gives back what was signed: always the same start, and then the hash.
        rsa_encrypt(key, &signature).is_ok_and(|signed| {
            let signed = signed.to_be_bytes();
            let filler = KEY_BYTES - 3 - SHA1_START.len() - SHA1_BYTES;
            let start = [0, 1].into_iter().chain(repeat_n(0xff, filler)).chain([0]);
            signed
                .iter()
                .copied()
                .take(KEY_BYTES - SHA1_BYTES)
                .eq(start.chain(SHA1_START))
        })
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

/// Characters 1, 11, 21 and 31 of a signature, which go on the printed document and in the QR
/// code. `None` if it isn't a signature.
///
/// Law: Portaria n.º 363/2010, article 6(3)(a).
pub fn printed_characters(signature: &str) -> Option<String> {
    decode(signature)?;
    signature
        .get(..31)
        .map(|start| start.chars().step_by(10).collect())
}
