// SPDX-License-Identifier: AGPL-3.0-or-later
use crate::{SignRequest, SignResponse, Signer};
use std::fs;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::unix::fs::{FileTypeExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

/// Longer than any valid request.
const LONGEST_REQUEST: usize = 4096;

/// Limits that keep a misbehaving application from using up the program.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// How long a connection can go without a request.
    pub idle: Duration,
    pub connections: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            idle: Duration::from_secs(10),
            connections: 32,
        }
    }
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

/// Answers requests until the program ends. Each connection has its own thread.
///
/// Whoever can open the socket can sign documents, so the permissions of the socket are the
/// access control.
pub fn serve(listener: UnixListener, signer: Signer, limits: Limits) {
    let signer = Arc::new(signer);
    // Every open connection has a copy of this.
    let open = Arc::new(());
    for stream in listener.incoming() {
        if Arc::strong_count(&open) > limits.connections {
            // Dropping the stream closes it.
            log("too many connections");
            continue;
        }
        let started = stream.and_then(|stream| {
            stream.set_read_timeout(Some(limits.idle))?;
            stream.set_write_timeout(Some(limits.idle))?;
            let (signer, open) = (Arc::clone(&signer), Arc::clone(&open));
            thread::Builder::new().spawn(move || {
                // It fails if the other side is gone, idle or not following the protocol.
                let _ = answer(&stream, &signer);
                drop(open);
            })
        });
        if let Err(error) = started {
            log(&format!("can't take a connection: {error}"));
            // It's usually a lack of files or memory. Don't make it worse by trying at once.
            thread::sleep(Duration::from_millis(100));
        }
    }
}

/// Unlike `eprintln`, it doesn't end the program if nobody is reading the log.
fn log(message: &str) {
    let _ = writeln!(io::stderr(), "{message}");
}

fn answer(mut stream: &UnixStream, signer: &Signer) -> io::Result<()> {
    let mut reader = BufReader::new(stream);
    let mut line = Vec::new();
    loop {
        line.clear();
        let mut request = (&mut reader).take(LONGEST_REQUEST as u64);
        request.read_until(b'\n', &mut line)?;
        if line.pop() != Some(b'\n') {
            // The connection ended, or the request is too long.
            return Ok(());
        }
        let response = match serde_json::from_slice::<SignRequest>(&line) {
            Ok(request) => match signer.sign(&request) {
                Ok(signature) => SignResponse::Signed {
                    signature,
                    key_version: signer.key_version(),
                },
                Err(reason) => SignResponse::Refused { reason },
            },
            Err(error) => SignResponse::Refused {
                reason: error.to_string(),
            },
        };
        let mut response = serde_json::to_vec(&response)?;
        response.push(b'\n');
        stream.write_all(&response)?;
    }
}
