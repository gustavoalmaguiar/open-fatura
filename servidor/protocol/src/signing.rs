// SPDX-License-Identifier: AGPL-3.0-or-later
//! One line of JSON for each document to sign, by a socket, and one line back.
//!
//! Whoever can open the socket can sign documents, so its permissions are the access control. The
//! program never signs a text it's given: it gets the fields of a document and writes the text itself
//! (Portaria n.º 363/2010, article 6).

use serde::{Deserialize, Serialize};
use std::fs;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::unix::fs::{FileTypeExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::time::Duration;

/// Longer than any valid request, with the end of the line.
pub const LONGEST_REQUEST: u64 = 4096;
/// Longer than any valid answer, with the end of the line.
pub const LONGEST_ANSWER: u64 = 4096;
/// How many the server opens at once, each one for a single document. The program has to take some more,
/// because it may take a moment to notice that one has ended. The one that signs real documents takes 32.
pub const CONNECTIONS: usize = 16;
/// How long the server waits for a signature. The series stays locked during this time, so everyone who
/// issues in it waits too.
pub const PATIENCE: Duration = Duration::from_secs(5);

/// The fields are the ones in `SignedFields`, in the engine.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SignRequest {
    pub date: String,
    pub system_entry_date: String,
    pub number: String,
    /// The total with taxes, as text, such as `12.30`.
    pub gross: String,
    /// `null` in the first document of a series. It can't be left out, because the document would
    /// be signed outside the chain without a warning.
    #[serde(deserialize_with = "Option::deserialize")]
    pub previous_signature: Option<String>,
}

/// One for each request, in the same order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    tag = "result"
)]
pub enum SignResponse {
    /// In base64, and which key made it. Versions start at 1.
    Signed { signature: String, key_version: u32 },
    /// It would be the same if it was asked again.
    Refused { reason: String },
}

/// Opens the socket for the owner and the group. Put it in a folder that only they can enter,
/// because the permissions are set just after it's made.
pub fn listen(socket: &Path) -> io::Result<UnixListener> {
    // A socket stays behind when the program is killed. Only remove it if it's one, because Linux
    // also refuses connections to ordinary files, and if nobody answers.
    let is_socket = fs::symlink_metadata(socket).is_ok_and(|file| file.file_type().is_socket());
    if is_socket
        && let Err(error) = UnixStream::connect(socket)
        && error.kind() == io::ErrorKind::ConnectionRefused
    {
        fs::remove_file(socket)?;
    }
    let listener = UnixListener::bind(socket)?;
    fs::set_permissions(socket, fs::Permissions::from_mode(0o660))?;
    Ok(listener)
}

/// Answers every request of a connection, until it ends. It fails if the other side is gone, or is idle for
/// longer than the stream allows.
pub fn answer(
    mut stream: &UnixStream,
    sign: impl Fn(&SignRequest) -> SignResponse,
) -> io::Result<()> {
    let mut reader = BufReader::new(stream);
    let mut line = Vec::new();
    loop {
        line.clear();
        let mut request = (&mut reader).take(LONGEST_REQUEST);
        request.read_until(b'\n', &mut line)?;
        if line.pop() != Some(b'\n') {
            // The connection ended, or the request is too long.
            return Ok(());
        }
        let response = match serde_json::from_slice(&line) {
            Ok(request) => sign(&request),
            Err(error) => SignResponse::Refused {
                reason: error.to_string(),
            },
        };
        let mut response = serde_json::to_vec(&response)?;
        response.push(b'\n');
        stream.write_all(&response)?;
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    /// A folder that goes away at the end of the test.
    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            // Socket paths have to be short, about 100 characters.
            let path = Path::new("/tmp").join(format!("ofp-{}-{name}", std::process::id()));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn only_replaces_a_socket_that_nobody_is_using() {
        let folder = Folder::new("replaces");
        let path = folder.0.join("s");
        let first = listen(&path).unwrap();
        let mode = fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o660);
        assert!(listen(&path).is_err());
        // The file of a socket stays behind when its program ends.
        drop(first);
        assert!(path.exists());
        listen(&path).unwrap();
    }

    /// Such as the private key, if someone gets the order of the arguments wrong.
    #[test]
    fn never_deletes_a_file_that_is_not_a_socket() {
        let folder = Folder::new("deletes");
        let file = folder.0.join("file");
        fs::write(&file, "mine").unwrap();
        assert!(listen(&file).is_err());
        assert_eq!(fs::read(&file).unwrap(), b"mine");
    }
}
