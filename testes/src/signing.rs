// SPDX-License-Identifier: AGPL-3.0-or-later
use base64ct::{Base64, Encoding};
use getrandom::SysRng;
use open_fatura_motor::{SignedFields, parse_decimal};
use open_fatura_servidor_protocol::signing::{SignRequest, SignResponse, answer};
use rsa::pkcs1v15::SigningKey;
use rsa::pkcs8::{DecodePrivateKey, EncodePrivateKey, EncodePublicKey, LineEnding};
use rsa::signature::{Keypair, RandomizedSigner, SignatureEncoding};
use rsa::traits::PublicKeyParts;
use rsa::{BoxedUint, PrivateKey};
use sha1::Sha1;
use std::os::unix::net::UnixListener;
use std::sync::Arc;
use std::thread;

/// Despacho n.º 8632/2014, 6.2.
const KEY_BITS: usize = 1024;
/// What tells the keys made here from any other: the public exponent, which the public half also has. The
/// server only takes them with the made-up producer.
const TEST_EXPONENT: u64 = 257;

type Failed = &'static str;

/// Signs with a key that is made when it starts, and that ends with it.
pub struct Signer {
    private: SigningKey<Sha1>,
    key_version: u32,
}

impl Signer {
    /// With a new key, that nobody else has.
    pub fn new(key_version: u32) -> Result<Self, Failed> {
        Self::kept(&key_to_keep()?, key_version)
    }

    /// With a key from [`key_to_keep`], and no other.
    pub fn kept(key: &str, key_version: u32) -> Result<Self, Failed> {
        let private = PrivateKey::from_pkcs8_pem(key).map_err(|_| "it isn't a private key")?;
        if *private.e() != BoxedUint::from(TEST_EXPONENT) {
            return Err("only the keys for tests, which are made here, can be used");
        }
        Self::with(private, key_version)
    }

    /// To see what the server does with the documents of a producer that isn't made up. The key is also new, and
    /// there is no way to keep it or to use another.
    pub fn of_a_producer(key_version: u32) -> Result<Self, Failed> {
        let private = PrivateKey::new(&mut SysRng, KEY_BITS).map_err(|_| "no key was made")?;
        Self::with(private, key_version)
    }

    fn with(private: PrivateKey, key_version: u32) -> Result<Self, Failed> {
        if key_version == 0 {
            return Err("the version of the key starts at 1");
        }
        Ok(Self {
            private: SigningKey::new(private),
            key_version,
        })
    }

    /// In PEM, as the server reads it.
    pub fn public_key(&self) -> Result<String, Failed> {
        let public = self.private.verifying_key();
        let pem = public.to_public_key_pem(LineEnding::LF);
        pem.map_err(|_| "the public key can't be written")
    }

    /// Signs a document, or says why it can't.
    pub fn sign(&self, request: &SignRequest) -> Result<String, String> {
        let fields = SignedFields {
            date: &request.date,
            system_entry_date: &request.system_entry_date,
            number: &request.number,
            gross: parse_decimal(&request.gross).ok_or("the total isn't a decimal number")?,
            previous_signature: request.previous_signature.as_deref(),
        };
        let message = fields.message().map_err(|error| error.to_string())?;
        let signature = self
            .private
            .try_sign_with_rng(&mut SysRng, message.as_bytes())
            .map_err(|error| error.to_string())?;
        Ok(Base64::encode_string(&signature.to_vec()))
    }
}

/// A key for the tests that stop whoever signs and start it again, or that sign the same documents from
/// another place. The program doesn't take it.
pub fn key_to_keep() -> Result<String, Failed> {
    let private = PrivateKey::new_with_exp(&mut SysRng, KEY_BITS, TEST_EXPONENT.into());
    let private = private.map_err(|_| "no key was made")?;
    let pem = private.to_pkcs8_pem(LineEnding::LF);
    pem.map(|it| it.to_string())
        .map_err(|_| "the key can't be written")
}

/// Answers requests until the program ends. Each connection has its own thread.
pub fn serve(listener: UnixListener, signer: Signer) {
    let signer = Arc::new(signer);
    for stream in listener.incoming().flatten() {
        let signer = Arc::clone(&signer);
        thread::spawn(move || {
            // It fails if the other side is gone.
            let _ = answer(&stream, |request| match signer.sign(request) {
                Ok(signature) => SignResponse::Signed {
                    signature,
                    key_version: signer.key_version,
                },
                Err(reason) => SignResponse::Refused { reason },
            });
        });
    }
}
