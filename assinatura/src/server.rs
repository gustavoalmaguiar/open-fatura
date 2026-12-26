// SPDX-License-Identifier: AGPL-3.0-or-later
use crate::{SignRequest, SignResponse, Signer};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

/// Longer than any valid request.
const LONGEST_REQUEST: usize = 4096;

/// Answers requests until the program ends. Each connection has its own thread.
///
/// Whoever can open the socket can sign documents, so the permissions of the socket are the
/// access control.
pub fn serve(listener: UnixListener, signer: Signer) {
    let signer = Arc::new(signer);
    for stream in listener.incoming() {
        let started = stream.and_then(|stream| {
            let signer = Arc::clone(&signer);
            thread::Builder::new().spawn(move || {
                // The other side is gone or isn't following the protocol.
                let _ = answer(&stream, &signer);
            })
        });
        if let Err(error) = started {
            eprintln!("can't take a connection: {error}");
            // It's usually a lack of files or memory. Don't make it worse by trying at once.
            thread::sleep(Duration::from_millis(100));
        }
    }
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
