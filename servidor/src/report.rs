// SPDX-License-Identifier: AGPL-3.0-or-later
//! The technical report that lets a stopped company issue again (Decreto-Lei n.º 28/2019, article 11(2)(c)). Only whoever
//! makes the program can write it, so the program only takes one that they signed, with a key that signs nothing else.
//!
//! What is signed here isn't the report itself, which goes to the AT. It says which one it is, and what it's about.

use rsa::pkcs1v15::{Signature, VerifyingKey};
use rsa::pkcs8::{DecodePublicKey, EncodePublicKey};
use rsa::signature::Verifier;
use rsa::traits::PublicKeyParts;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

/// Of [`Statement`].
pub const STATEMENT_FORMAT: u32 = 1;

/// 3072 bits.
const KEY_BYTES: usize = 384;

/// The public keys of whoever makes the program, only for this. There can be more than one, for when the first is lost.
#[derive(Debug, Clone, Default)]
pub struct ReportKeys(Vec<ReportKey>);

#[derive(Debug, Clone)]
struct ReportKey {
    key: VerifyingKey<Sha256>,
    hash: String,
}

/// It isn't a public key of RSA with 3072 bits, or it's one of the tests.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NotAReportKey;

impl ReportKeys {
    /// In PEM. The ones in `testes/` have another exponent, and never go here.
    pub fn new(keys: &[&str]) -> Result<Self, NotAReportKey> {
        Self::read(keys, true)
    }

    /// Only the ones of the tests. A version for others doesn't have this.
    #[cfg(debug_assertions)]
    pub fn made_up(keys: &[&str]) -> Result<Self, NotAReportKey> {
        Self::read(keys, false)
    }

    fn read(keys: &[&str], is_real: bool) -> Result<Self, NotAReportKey> {
        let read = |pem: &&str| {
            let key = rsa::PublicKey::from_public_key_pem(pem).map_err(|_| NotAReportKey)?;
            let has_common_exponent = *key.e() == rsa::BoxedUint::from(65537_u32);
            if key.size() != KEY_BYTES || has_common_exponent != is_real {
                return Err(NotAReportKey);
            }
            let der = key.to_public_key_der().map_err(|_| NotAReportKey)?;
            Ok(ReportKey {
                hash: hexadecimal(der.as_bytes()),
                key: VerifyingKey::new(key),
            })
        };
        keys.iter().map(read).collect::<Result<_, _>>().map(Self)
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The SHA-256 of the key that made this signature, if it's one of these.
    fn who_signed(&self, text: &str, signature: &[u8]) -> Option<&str> {
        let signature = Signature::try_from(signature).ok()?;
        let mut keys = self.0.iter();
        let key = keys.find(|it| it.key.verify(text.as_bytes(), &signature).is_ok());
        key.map(|it| &*it.hash)
    }
}

fn hexadecimal(bytes: &[u8]) -> String {
    let hash = Sha256::digest(bytes);
    hash.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Of one company, and signed for it alone: its database keeps the text, and can't have the NIF of another one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Statement {
    pub format: u32,
    pub company: Uuid,
    pub nif: String,
    /// The ones that it answers.
    pub failures: Vec<Uuid>,
    /// All of them, as the description of the company had them (`describe.rs`).
    pub series: Vec<StatedSeries>,
    /// The number of the last copy that was put back, or zero.
    pub restorations: i64,
    /// The version of the program that described the company.
    pub program: String,
    pub cause: Cause,
    /// The number that the AT gave to the report.
    pub sent_as: String,
    /// The SHA-256 of the report that was sent.
    pub report_hash: String,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StatedSeries {
    pub id: Uuid,
    pub last_number: i64,
    /// `None` if it has no documents.
    pub last_signature: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Cause {
    /// Nothing changed in the documents, and the program said that it did.
    MistakeOfTheProgram,
    /// Something changed, and is as it was again.
    ChangedAndPutBack,
}

/// A statement, as it came.
#[derive(Debug, Clone)]
pub struct SignedStatement {
    pub text: String,
    pub signature: Vec<u8>,
}

/// One that whoever makes the program signed.
#[derive(Debug, Clone)]
pub struct ProvedStatement {
    pub(crate) signed: SignedStatement,
    pub(crate) key_hash: String,
    pub statement: Statement,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatementError {
    /// No key that this program knows made the signature.
    NotSigned,
    /// It's signed, and this version can't read it.
    NotReadable,
}

impl SignedStatement {
    /// The signature comes first: what isn't signed isn't read.
    pub fn prove(self, keys: &ReportKeys) -> Result<ProvedStatement, StatementError> {
        let key_hash = keys
            .who_signed(&self.text, &self.signature)
            .ok_or(StatementError::NotSigned)?
            .to_string();
        let statement: Statement =
            serde_json::from_str(&self.text).map_err(|_| StatementError::NotReadable)?;
        let is_hash = |it: &str| {
            it.len() == 64
                && it
                    .bytes()
                    .all(|it| it.is_ascii_digit() || (b'a'..=b'f').contains(&it))
        };
        let is_right = statement.format == STATEMENT_FORMAT
            && !statement.failures.is_empty()
            && !statement.sent_as.trim().is_empty()
            && is_hash(&statement.report_hash);
        if !is_right {
            return Err(StatementError::NotReadable);
        }
        Ok(ProvedStatement {
            signed: self,
            key_hash,
            statement,
        })
    }
}
