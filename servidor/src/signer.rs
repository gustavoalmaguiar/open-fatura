// SPDX-License-Identifier: AGPL-3.0-or-later
//! Asks the signing program for signatures. The private key never comes here.

use open_fatura_motor::SignedFields;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::time::Duration;
use std::{error, fmt, io};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixStream;
use tokio::sync::Semaphore;
use tokio::time::timeout;

/// Longer than any valid answer.
const LONGEST_ANSWER: u64 = 4096;
/// The program takes 32 connections. It may take a moment to notice that one has ended.
const CONNECTIONS: usize = 16;
/// The series stays locked during this time, so everyone who issues in it waits too.
const PATIENCE: Duration = Duration::from_secs(5);

#[derive(Debug)]
pub enum SignerError {
    /// The program isn't running, or stopped before it answered.
    Unavailable(io::Error),
    TimedOut,
    /// The program can't sign the document, for this reason.
    Refused(String),
    /// Not an answer, or not the signature of the document.
    BadAnswer,
    /// There is no public key with this version to check the signature.
    UnknownKey(u32),
}

impl fmt::Display for SignerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unavailable(error) => write!(f, "the signing program isn't available: {error}"),
            Self::TimedOut => f.write_str("the signing program took too long"),
            Self::Refused(reason) => write!(f, "the signing program refused: {reason}"),
            Self::BadAnswer => f.write_str("the signing program gave a wrong answer"),
            Self::UnknownKey(version) => write!(f, "there is no public key with version {version}"),
        }
    }
}

impl error::Error for SignerError {}

/// Where the signing program is.
#[derive(Debug)]
pub struct SigningProgram {
    socket: PathBuf,
    patience: Duration,
    connections: Semaphore,
}

/// The same as `SignRequest` in the signing program. That crate can read the private key, so this
/// one doesn't depend on it.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Request<'a> {
    date: &'a str,
    system_entry_date: &'a str,
    number: &'a str,
    gross: String,
    previous_signature: Option<&'a str>,
}

#[derive(Deserialize)]
#[serde(
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    tag = "result"
)]
enum Answer {
    Signed { signature: String, key_version: u32 },
    Refused { reason: String },
}

impl SigningProgram {
    pub fn new(socket: impl Into<PathBuf>) -> Self {
        Self {
            socket: socket.into(),
            patience: PATIENCE,
            connections: Semaphore::new(CONNECTIONS),
        }
    }

    /// Changes how long to wait for a signature.
    #[must_use]
    pub fn with_patience(self, patience: Duration) -> Self {
        Self { patience, ..self }
    }

    /// The signature and the version of the key. It isn't checked yet.
    pub(crate) async fn sign(
        &self,
        fields: &SignedFields<'_>,
    ) -> Result<(String, u32), SignerError> {
        timeout(self.patience, self.ask(fields))
            .await
            .unwrap_or(Err(SignerError::TimedOut))
    }

    /// Each signature has its own connection. One that was kept could be closed by now, or still
    /// have the late answer to another document.
    async fn ask(&self, fields: &SignedFields<'_>) -> Result<(String, u32), SignerError> {
        let request = Request {
            date: fields.date,
            system_entry_date: fields.system_entry_date,
            number: fields.number,
            gross: fields.gross.to_string(),
            previous_signature: fields.previous_signature,
        };
        let mut request = serde_json::to_vec(&request).map_err(|_| SignerError::BadAnswer)?;
        request.push(b'\n');

        // It only fails if the semaphore is closed, and nothing closes it.
        let _permit = self.connections.acquire().await;
        let mut answer = Vec::new();
        let mut stream = UnixStream::connect(&self.socket)
            .await
            .map_err(SignerError::Unavailable)?;
        stream
            .write_all(&request)
            .await
            .map_err(SignerError::Unavailable)?;
        BufReader::new(stream)
            .take(LONGEST_ANSWER)
            .read_until(b'\n', &mut answer)
            .await
            .map_err(SignerError::Unavailable)?;
        if answer.is_empty() {
            let error = io::Error::from(io::ErrorKind::UnexpectedEof);
            return Err(SignerError::Unavailable(error));
        }
        match serde_json::from_slice(&answer) {
            Ok(Answer::Signed {
                signature,
                key_version,
            }) => Ok((signature, key_version)),
            Ok(Answer::Refused { reason }) => Err(SignerError::Refused(reason)),
            Err(_) => Err(SignerError::BadAnswer),
        }
    }
}
