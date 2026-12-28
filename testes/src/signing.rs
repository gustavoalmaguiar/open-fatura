// SPDX-License-Identifier: AGPL-3.0-or-later
use base64ct::{Base64, Encoding};
use getrandom::SysRng;
use open_fatura_motor::{SignedFields, parse_decimal};
use open_fatura_servidor_protocol::signing::{SignRequest, SignResponse, answer};
use rsa::pkcs1v15::SigningKey;
use rsa::pkcs8::{DecodePrivateKey, EncodePrivateKey, EncodePublicKey, LineEnding};
use rsa::signature::{RandomizedSigner, SignatureEncoding};
use rsa::traits::PublicKeyParts;
use rsa::{BoxedUint, PrivateKey};
use sha1::Sha1;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::net::UnixListener;
use std::path::Path;
use std::sync::Arc;
use std::thread;

/// Despacho n.º 8632/2014, 6.2.
const KEY_BITS: usize = 1024;
/// What tells the keys made here from any other: the public exponent, which the public half also has.
/// OpenSSL and the program that signs real documents use 65537, and that program refuses this one.
const TEST_EXPONENT: u64 = 257;

/// Signs with a key that only serves for tests.
pub struct Signer {
    private: SigningKey<Sha1>,
    key_version: u32,
}

impl Signer {
    /// Reads a key that [`generate_key`] made, and refuses any other: a real one has no business here.
    pub fn load(path: &Path, key_version: u32) -> io::Result<Self> {
        let refuse = |why| Err(io::Error::new(io::ErrorKind::InvalidInput, why));
        if key_version == 0 {
            return refuse("the version of the key starts at 1");
        }
        let Ok(private) = PrivateKey::from_pkcs8_pem(&fs::read_to_string(path)?) else {
            return refuse("it isn't a private key");
        };
        if *private.e() != BoxedUint::from(TEST_EXPONENT) {
            return refuse(
                "this program only signs with the keys that it makes, which are for tests",
            );
        }
        Ok(Self {
            private: SigningKey::new(private),
            key_version,
        })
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

/// Makes a key pair in a folder: `private-key.pem` and `public-key.txt`. It never replaces files that exist.
pub fn generate_key(folder: &Path) -> io::Result<()> {
    let failed = |_| io::Error::other("the key couldn't be made");
    let private = PrivateKey::new_with_exp(&mut SysRng, KEY_BITS, TEST_EXPONENT.into());
    let private = private.map_err(failed)?;
    let pem = private
        .to_pkcs8_pem(LineEnding::LF)
        .map_err(|_| io::Error::other("the key couldn't be written"))?;
    let public = private
        .to_public_key()
        .to_public_key_pem(LineEnding::LF)
        .map_err(|_| io::Error::other("the key couldn't be written"))?;
    let mut create = OpenOptions::new();
    create.write(true).create_new(true);
    let mut public_file = create.open(folder.join("public-key.txt"))?;
    let mut private_file = create.mode(0o600).open(folder.join("private-key.pem"))?;
    private_file.write_all(pem.as_bytes())?;
    public_file.write_all(public.as_bytes())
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
