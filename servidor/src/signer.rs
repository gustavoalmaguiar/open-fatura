// SPDX-License-Identifier: AGPL-3.0-or-later
//! Asks the signing program for signatures. The private key never comes here.

use open_fatura_motor::SignedFields;
use open_fatura_servidor_protocol::signing::{
    CONNECTIONS, LONGEST_ANSWER, PATIENCE, SignRequest, SignResponse,
};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use std::{error, fmt, io};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixStream;
use tokio::sync::Semaphore;
use tokio::time::timeout;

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
#[derive(Debug, Clone)]
pub struct SigningProgram {
    socket: PathBuf,
    patience: Duration,
    /// The copies share it: it's how many the program takes, whoever asks.
    connections: Arc<Semaphore>,
}

impl SigningProgram {
    pub fn new(socket: impl Into<PathBuf>) -> Self {
        Self {
            socket: socket.into(),
            patience: PATIENCE,
            connections: Arc::new(Semaphore::new(CONNECTIONS)),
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
        let request = SignRequest {
            date: fields.date.into(),
            system_entry_date: fields.system_entry_date.into(),
            number: fields.number.into(),
            gross: fields.gross.to_string(),
            previous_signature: fields.previous_signature.map(Into::into),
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
            Ok(SignResponse::Signed {
                signature,
                key_version,
            }) => Ok((signature, key_version)),
            Ok(SignResponse::Refused { reason }) => Err(SignerError::Refused(reason)),
            Err(_) => Err(SignerError::BadAnswer),
        }
    }
}
