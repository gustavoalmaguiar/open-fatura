// SPDX-License-Identifier: AGPL-3.0-or-later
//! Signs the reports of stopped companies, only for the tests. The real key is never in a program.

use crate::signing::{Failed, TEST_EXPONENT};
use getrandom::SysRng;
use rsa::PrivateKey;
use rsa::pkcs1v15::SigningKey;
use rsa::pkcs8::{EncodePublicKey, LineEnding};
use rsa::signature::{Keypair, RandomizedSigner, SignatureEncoding};
use sha2::Sha256;

const KEY_BITS: usize = 3072;

/// With a key that ends with it.
pub struct ReportSigner(SigningKey<Sha256>);

impl ReportSigner {
    pub fn new() -> Result<Self, Failed> {
        let private = PrivateKey::new_with_exp(&mut SysRng, KEY_BITS, TEST_EXPONENT.into());
        let private = private.map_err(|_| "no key was made")?;
        Ok(Self(SigningKey::new(private)))
    }

    /// In PEM, as the server reads it.
    pub fn public_key(&self) -> Result<String, Failed> {
        let pem = self.0.verifying_key().to_public_key_pem(LineEnding::LF);
        pem.map_err(|_| "the public key can't be written")
    }

    pub fn sign(&self, text: &str) -> Result<Vec<u8>, Failed> {
        let signature = self.0.try_sign_with_rng(&mut SysRng, text.as_bytes());
        signature
            .map(|it| it.to_vec())
            .map_err(|_| "it can't be signed")
    }
}
