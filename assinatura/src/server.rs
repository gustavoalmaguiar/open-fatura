// SPDX-License-Identifier: AGPL-3.0-or-later
use crate::{SignRequest, SignResponse, Signer};
use open_fatura_servidor_protocol::signing::answer;
use std::io::{self, Write};
use std::os::unix::net::UnixListener;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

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
                let _ = answer(&stream, |request| reply(&signer, request));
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

fn reply(signer: &Signer, request: &SignRequest) -> SignResponse {
    match signer.sign(request) {
        Ok(signature) => SignResponse::Signed {
            signature,
            key_version: signer.key_version(),
        },
        Err(reason) => SignResponse::Refused { reason },
    }
}
