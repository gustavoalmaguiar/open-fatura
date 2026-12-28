// SPDX-License-Identifier: AGPL-3.0-or-later
use crate::SignRequest;
use base64ct::{Base64, Encoding};
use getrandom::SysRng;
use open_fatura_motor::{PublicKey, SignedFields, parse_decimal};
use rsa::pkcs1::DecodeRsaPrivateKey;
use rsa::pkcs1v15::SigningKey;
use rsa::pkcs8::{DecodePrivateKey, EncodePrivateKey, EncodePublicKey, LineEnding};
use rsa::signature::{RandomizedSigner, SignatureEncoding};
use rsa::traits::PublicKeyParts;
use rsa::{BoxedUint, PrivateKey};
use sha1::Sha1;
use std::fs::{self, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::{error, fmt};
use zeroize::Zeroizing;

const PRIVATE_KEY_FILE: &str = "private-key.pem";
/// The AT takes the public key in a file that ends in `.txt` (Despacho n.º 8632/2014, 4.2).
const PUBLIC_KEY_FILE: &str = "public-key.txt";
/// Despacho n.º 8632/2014, 6.2.
const KEY_BITS: usize = 1024;
/// The public one, which every program that makes keys uses, unless it's told otherwise. The ones that are
/// only for tests have another.
const EXPONENT: u64 = 65537;

#[derive(Debug)]
pub enum KeyError {
    /// Someone other than the owner can use the file.
    OpenToOthers,
    /// Not a private key in PEM, or not one of 1024 bits.
    Invalid,
    /// Of the program in `testes/`, whose documents are never invoices.
    ForTests,
    /// Versions start at 1.
    InvalidVersion,
    /// The folder is inside this Git repository, from where the key could go to everyone.
    InRepository(PathBuf),
    /// A key can't be made or used, for reasons of the machine.
    Failed,
    Io(io::Error),
}

impl fmt::Display for KeyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::OpenToOthers => f.write_str("only the owner can have access to the private key"),
            Self::Invalid => f.write_str("the private key must be a 1024-bit RSA key in PEM"),
            Self::ForTests => {
                f.write_str("this key was made for tests, and never signs a real document")
            }
            Self::InvalidVersion => f.write_str("the version of the key starts at 1"),
            Self::InRepository(place) => write!(
                f,
                "{} is a Git repository, and a private key never goes in one: choose a folder outside of it",
                place.display()
            ),
            Self::Failed => f.write_str("the key couldn't be made or used"),
            Self::Io(error) => error.fmt(f),
        }
    }
}

impl error::Error for KeyError {}

impl From<io::Error> for KeyError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

/// The private key, and nothing that lets it out. It's cleared from memory at the end.
pub struct Signer {
    private: SigningKey<Sha1>,
    public: PublicKey,
    key_version: u32,
}

impl fmt::Debug for Signer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Signer")
            .field("key_version", &self.key_version)
            .finish_non_exhaustive()
    }
}

impl Signer {
    /// Reads a private key in PEM, either PKCS#8 or PKCS#1.
    ///
    /// `key_version` goes in every document. It starts at 1 and goes up when the AT gets a new key
    /// (Despacho n.º 8632/2014, 2.1.3 and 2.1.4).
    pub fn load(path: &Path, key_version: u32) -> Result<Self, KeyError> {
        if key_version == 0 {
            return Err(KeyError::InvalidVersion);
        }
        let mut file = fs::File::open(path)?;
        if file.metadata()?.permissions().mode() & 0o077 != 0 {
            return Err(KeyError::OpenToOthers);
        }
        let mut pem = Zeroizing::new(String::new());
        file.read_to_string(&mut pem)
            .map_err(|error| match error.kind() {
                io::ErrorKind::InvalidData => KeyError::Invalid,
                _ => KeyError::Io(error),
            })?;
        let private = PrivateKey::from_pkcs8_pem(&pem)
            .or_else(|_| PrivateKey::from_pkcs1_pem(&pem))
            .map_err(|_| KeyError::Invalid)?;
        if *private.e() != BoxedUint::from(EXPONENT) {
            return Err(KeyError::ForTests);
        }
        // This also refuses keys that don't have 1024 bits.
        let public = public_pem(&private)?;
        let public = PublicKey::from_pem(&public).map_err(|_| KeyError::Invalid)?;
        Ok(Self {
            private: SigningKey::new(private),
            public,
            key_version,
        })
    }

    pub fn key_version(&self) -> u32 {
        self.key_version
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
        // The random numbers only hide how long the calculation takes. The signature is always
        // the same for the same document.
        let signature = self
            .private
            .try_sign_with_rng(&mut SysRng, message.as_bytes())
            .map_err(|_| "the signature failed")?;
        let signature = Base64::encode_string(&signature.to_vec());
        // A calculation that goes wrong can give the key away, so nothing leaves unchecked.
        self.public
            .verify(&fields, &signature)
            .map_err(|_| "the signature failed")?;
        Ok(signature)
    }
}

/// Makes a key pair in a folder: `private-key.pem`, which never leaves the machine, and
/// `public-key.txt`, for the AT. It never replaces files that exist, nor makes a key inside a Git repository.
pub fn generate_key(folder: &Path) -> Result<(), KeyError> {
    // The real place, which a link or a `..` can hide. The files go there, so changing the link in the
    // meantime changes nothing.
    let folder = &folder.canonicalize()?;
    if let Some(repository) = repository_of(folder)? {
        return Err(KeyError::InRepository(repository));
    }
    let public_path = folder.join(PUBLIC_KEY_FILE);
    if public_path.try_exists()? {
        return Err(io::Error::from(io::ErrorKind::AlreadyExists).into());
    }
    let mut private_file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(folder.join(PRIVATE_KEY_FILE))?;
    let private = PrivateKey::new(&mut SysRng, KEY_BITS).map_err(|_| KeyError::Failed)?;
    let pem = private
        .to_pkcs8_pem(LineEnding::LF)
        .map_err(|_| KeyError::Failed)?;
    private_file.write_all(pem.as_bytes())?;
    private_file.sync_all()?;
    Ok(fs::write(public_path, public_pem(&private)?)?)
}

/// Even if Git ignores the folder, because that can change later. It doesn't see a repository that is only in
/// `GIT_DIR` and `GIT_WORK_TREE`, as some people do with the files of their home, because nothing in the folder
/// says so.
fn repository_of(folder: &Path) -> io::Result<Option<PathBuf>> {
    for place in folder.ancestors() {
        // A folder, or a file in worktrees and submodules.
        match fs::symlink_metadata(place.join(".git")) {
            Ok(_) => return Ok(Some(place.into())),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
    }
    Ok(None)
}

fn public_pem(private: &PrivateKey) -> Result<String, KeyError> {
    private
        .to_public_key()
        .to_public_key_pem(LineEnding::LF)
        .map_err(|_| KeyError::Failed)
}
