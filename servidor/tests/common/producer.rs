// SPDX-License-Identifier: AGPL-3.0-or-later
//! Something that signs for a producer that isn't made up, whose documents no key for tests can sign. Its key is
//! made here, and only this process ever has it.

use base64ct::{Base64, Encoding};
use getrandom::SysRng;
use open_fatura_motor::{SignedFields, parse_decimal};
use open_fatura_servidor_protocol::signing::{SignRequest, SignResponse, answer};
use rsa::PrivateKey;
use rsa::pkcs1v15::SigningKey;
use rsa::pkcs8::{EncodePublicKey, LineEnding};
use rsa::signature::{RandomizedSigner, SignatureEncoding};
use sha1::Sha1;
use std::os::unix::net::UnixListener;

/// Signs in the background until the tests end, and gives the public key.
pub fn sign_as_a_producer(listener: UnixListener) -> String {
    let private = PrivateKey::new(&mut SysRng, 1024).unwrap();
    let public = private.to_public_key().to_public_key_pem(LineEnding::LF);
    let key = SigningKey::<Sha1>::new(private);
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let _ = answer(&stream.unwrap(), |request| SignResponse::Signed {
                signature: sign(&key, request),
                key_version: 1,
            });
        }
    });
    public.unwrap()
}

fn sign(key: &SigningKey<Sha1>, request: &SignRequest) -> String {
    let fields = SignedFields {
        date: &request.date,
        system_entry_date: &request.system_entry_date,
        number: &request.number,
        gross: parse_decimal(&request.gross).unwrap(),
        previous_signature: request.previous_signature.as_deref(),
    };
    let message = fields.message().unwrap();
    let signature = key.try_sign_with_rng(&mut SysRng, message.as_bytes());
    Base64::encode_string(&signature.unwrap().to_vec())
}
