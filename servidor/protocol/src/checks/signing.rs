// SPDX-License-Identifier: AGPL-3.0-or-later
use crate::signing::{
    CONNECTIONS, LONGEST_ANSWER, LONGEST_REQUEST, PATIENCE, SignRequest, SignResponse,
};
use open_fatura_motor::{PublicKey, SignedFields, parse_decimal};
use std::fs;
use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
use std::os::unix::fs::{FileTypeExt, PermissionsExt};
use std::os::unix::net::UnixStream;
use std::path::Path;

/// Checks a signing program that is running, with the public half of its key.
pub fn signing_program(socket: &Path, key: &PublicKey, key_version: u32) {
    let program = Program {
        socket,
        key,
        key_version,
    };
    program.is_only_open_to_the_owner_and_the_group();
    program.signs_a_chain();
    program.refuses_what_is_not_a_document();
    program.closes_the_connection_if_a_request_is_too_long();
    program.takes_as_many_connections_as_the_server_opens();
}

struct Program<'a> {
    socket: &'a Path,
    key: &'a PublicKey,
    key_version: u32,
}

fn request() -> SignRequest {
    SignRequest {
        date: "2026-03-10".into(),
        system_entry_date: "2026-03-10T15:00:00".into(),
        number: "FT A/1".into(),
        gross: "12.30".into(),
        previous_signature: None,
    }
}

impl Program<'_> {
    fn connect(&self) -> UnixStream {
        let stream = UnixStream::connect(self.socket).unwrap();
        stream.set_read_timeout(Some(PATIENCE)).unwrap();
        stream.set_write_timeout(Some(PATIENCE)).unwrap();
        stream
    }

    fn check(&self, request: &SignRequest, response: &SignResponse) -> String {
        let SignResponse::Signed {
            signature,
            key_version,
        } = response
        else {
            panic!("it didn't sign {request:?}: {response:?}");
        };
        assert_eq!(*key_version, self.key_version);
        let fields = SignedFields {
            date: &request.date,
            system_entry_date: &request.system_entry_date,
            number: &request.number,
            gross: parse_decimal(&request.gross).unwrap(),
            previous_signature: request.previous_signature.as_deref(),
        };
        assert_eq!(self.key.verify(&fields, signature), Ok(()), "{request:?}");
        signature.clone()
    }

    /// Whoever can open it can sign.
    fn is_only_open_to_the_owner_and_the_group(&self) {
        let socket = fs::metadata(self.socket).unwrap();
        assert!(socket.file_type().is_socket());
        let mode = socket.permissions().mode();
        assert_eq!(mode & 0o007, 0, "everyone can ask for signatures: {mode:o}");
    }

    /// Several documents on one connection, each one with the signature of the one before.
    fn signs_a_chain(&self) {
        let stream = &self.connect();
        let first = request();
        let signature = self.check(&first, &ask(stream, &json(&first)));
        // Whoever asks again gets the same.
        assert_eq!(self.check(&first, &ask(stream, &json(&first))), signature);
        let second = SignRequest {
            number: "FT A/2".into(),
            gross: "0.00".into(),
            previous_signature: Some(signature),
            ..request()
        };
        self.check(&second, &ask(stream, &json(&second)));
        // The longest number and a total larger than any that the server issues, on a document of another
        // type.
        let longest = SignRequest {
            number: format!("RG {}/{}", "R".repeat(46), "1".repeat(10)),
            gross: "999999999999999.99".into(),
            ..second
        };
        self.check(&longest, &ask(stream, &json(&longest)));
    }

    /// It says why, and the next one still works.
    fn refuses_what_is_not_a_document(&self) {
        let stream = &self.connect();
        let change = |change: &dyn Fn(&mut SignRequest)| {
            let mut request = request();
            change(&mut request);
            json(&request)
        };
        for bad in [
            // The engine refuses these.
            change(&|it| it.date = "10-03-2026".into()),
            change(&|it| it.system_entry_date = "2026-03-10".into()),
            change(&|it| it.number = "FT1".into()),
            change(&|it| it.gross = "12.305".into()),
            change(&|it| it.gross = "-1".into()),
            change(&|it| it.gross = "1_0".into()),
            change(&|it| it.gross = "abc".into()),
            change(&|it| it.previous_signature = Some("abc".into())),
            // Not a request.
            String::new(),
            "{}".into(),
            "nonsense".into(),
            // It never signs a text.
            r#"{"message": "sign this text"}"#.into(),
            json(&request()).replacen('{', r#"{"message": "and this","#, 1),
            // Leaving out the previous signature could break the chain of a series without a warning.
            json(&request()).replace(r#","previousSignature":null"#, ""),
        ] {
            let response = ask(stream, &bad);
            assert!(
                matches!(&response, SignResponse::Refused { reason } if !reason.is_empty()),
                "{bad}: {response:?}"
            );
        }
        self.check(&request(), &ask(stream, &json(&request())));
    }

    fn closes_the_connection_if_a_request_is_too_long(&self) {
        // The longest one, without the end of the line. Spaces mean nothing in JSON.
        let longest = usize::try_from(LONGEST_REQUEST).unwrap() - 1;
        let line = format!("{:longest$}", json(&request()));
        self.check(&request(), &ask(&self.connect(), &line));

        let mut stream = self.connect();
        stream.write_all(&vec![b' '; longest + 2]).unwrap();
        let mut answer = Vec::new();
        if let Err(error) = stream.read_to_end(&mut answer) {
            // What was left to read also ends it with an error. This one is that it's still open.
            let is_open = matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut);
            assert!(!is_open, "it waits for the rest");
        }
        assert!(answer.is_empty());
    }

    /// All of them open at the same time.
    fn takes_as_many_connections_as_the_server_opens(&self) {
        let streams: Vec<_> = (0..CONNECTIONS).map(|_| self.connect()).collect();
        for stream in &streams {
            self.check(&request(), &ask(stream, &json(&request())));
        }
    }
}

fn json(request: &SignRequest) -> String {
    serde_json::to_string(request).unwrap()
}

/// One line for another, and nothing more.
fn ask(mut stream: &UnixStream, line: &str) -> SignResponse {
    stream.write_all(format!("{line}\n").as_bytes()).unwrap();
    let mut answer = String::new();
    let mut reader = BufReader::new(stream).take(LONGEST_ANSWER);
    reader.read_line(&mut answer).unwrap();
    assert!(answer.ends_with('\n'), "half an answer: {answer}");
    serde_json::from_str(&answer).unwrap()
}
