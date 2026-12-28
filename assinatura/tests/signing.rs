// SPDX-License-Identifier: AGPL-3.0-or-later
//! The keys are made up on the spot. No key is ever kept in the repository.
#![allow(clippy::unwrap_used)]

use open_fatura_assinatura::{
    KeyError, Limits, SignRequest, SignResponse, Signer, generate_key, listen, serve,
};
use open_fatura_motor::{Decimal, PublicKey, SignedFields};
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::fs::{PermissionsExt, symlink};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

/// A folder that goes away at the end of the test.
struct Folder(PathBuf);

impl Folder {
    fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        // Socket paths have to be short, about 100 characters.
        let path = Path::new("/tmp").join(format!("of-{}-{number}", std::process::id()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn signer(folder: &Folder) -> (Signer, PublicKey) {
    generate_key(&folder.0).unwrap();
    let signer = Signer::load(&folder.0.join("private-key.pem"), 1).unwrap();
    let public = fs::read_to_string(folder.0.join("public-key.txt")).unwrap();
    (signer, PublicKey::from_pem(&public).unwrap())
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

fn verify(key: &PublicKey, request: &SignRequest, signature: &str) {
    let fields = SignedFields {
        date: &request.date,
        system_entry_date: &request.system_entry_date,
        number: &request.number,
        gross: Decimal::from_str_exact(&request.gross).unwrap(),
        previous_signature: request.previous_signature.as_deref(),
    };
    assert_eq!(key.verify(&fields, signature), Ok(()));
}

#[test]
fn signs_a_chain_the_engine_accepts() {
    let folder = Folder::new();
    let (signer, key) = signer(&folder);
    let first = request();
    let first_signature = signer.sign(&first).unwrap();
    verify(&key, &first, &first_signature);

    let second = SignRequest {
        number: "FT A/2".into(),
        previous_signature: Some(first_signature),
        ..request()
    };
    verify(&key, &second, &signer.sign(&second).unwrap());
}

#[test]
fn refuses_to_sign_what_the_engine_refuses() {
    let folder = Folder::new();
    let (signer, _) = signer(&folder);
    for bad in [
        SignRequest {
            date: "10-03-2026".into(),
            ..request()
        },
        SignRequest {
            number: "FT1".into(),
            ..request()
        },
        SignRequest {
            gross: "12.305".into(),
            ..request()
        },
        SignRequest {
            gross: "-1".into(),
            ..request()
        },
        SignRequest {
            gross: "1_0".into(),
            ..request()
        },
        SignRequest {
            gross: "abc".into(),
            ..request()
        },
        SignRequest {
            previous_signature: Some("abc".into()),
            ..request()
        },
    ] {
        assert!(signer.sign(&bad).is_err(), "{bad:?}");
    }
}

#[test]
fn the_private_key_is_only_readable_by_its_owner() {
    let folder = Folder::new();
    generate_key(&folder.0).unwrap();
    let path = folder.0.join("private-key.pem");
    assert_eq!(
        fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o600
    );
    for mode in [0o640, 0o604, 0o620] {
        fs::set_permissions(&path, fs::Permissions::from_mode(mode)).unwrap();
        assert!(
            matches!(Signer::load(&path, 1), Err(KeyError::OpenToOthers)),
            "{mode:o}"
        );
    }
}

#[test]
fn never_replaces_a_key() {
    let folder = Folder::new();
    generate_key(&folder.0).unwrap();
    let before = fs::read(folder.0.join("private-key.pem")).unwrap();
    assert!(generate_key(&folder.0).is_err());
    assert_eq!(fs::read(folder.0.join("private-key.pem")).unwrap(), before);
}

/// There, one `git add` would send it to everyone, and it stays in the history for ever.
#[test]
fn never_makes_a_key_inside_a_git_repository() {
    let place = Folder::new();
    let folder = |name: &str| {
        let folder = place.0.join(name);
        fs::create_dir_all(&folder).unwrap();
        folder
    };
    folder("cloned/.git");
    // Of a worktree or a submodule.
    fs::write(folder("worktree").join(".git"), "gitdir: ../cloned/.git").unwrap();
    symlink(folder("cloned/keys"), place.0.join("link")).unwrap();
    for name in [
        "cloned",
        "cloned/keys",
        "cloned/.git",
        "worktree",
        "worktree/a/b",
        "link",
    ] {
        let inside = folder(name);
        let result = generate_key(&inside);
        assert!(matches!(result, Err(KeyError::InRepository(_))), "{name}");
        assert!(!inside.join("private-key.pem").exists());
        assert!(!inside.join("public-key.txt").exists());
    }
    // A repository next to it changes nothing.
    generate_key(&folder("keys")).unwrap();
}

#[test]
fn refuses_files_that_are_not_a_private_key() {
    let folder = Folder::new();
    let path = folder.0.join("key.pem");
    fs::write(&path, "not a key").unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
    assert!(matches!(Signer::load(&path, 1), Err(KeyError::Invalid)));
    assert!(matches!(
        Signer::load(&folder.0.join("missing"), 1),
        Err(KeyError::Io(_))
    ));
}

#[test]
fn refuses_a_key_version_of_zero() {
    // SAF-T uses 0 for documents of a program without a certificate.
    let folder = Folder::new();
    generate_key(&folder.0).unwrap();
    let key = folder.0.join("private-key.pem");
    assert!(matches!(
        Signer::load(&key, 0),
        Err(KeyError::InvalidVersion)
    ));
}

#[test]
fn never_shows_the_private_key() {
    let folder = Folder::new();
    let (signer, _) = signer(&folder);
    assert_eq!(format!("{signer:?}"), "Signer { key_version: 1, .. }");
}

/// Starts a server in the background and connects to it.
fn connect(folder: &Folder) -> (UnixStream, PublicKey) {
    let key = start(folder, Limits::default());
    (connect_again(folder), key)
}

fn start(folder: &Folder, limits: Limits) -> PublicKey {
    let (signer, key) = signer(folder);
    let listener = listen(&folder.0.join("s")).unwrap();
    std::thread::spawn(move || serve(listener, signer, limits));
    key
}

fn connect_again(folder: &Folder) -> UnixStream {
    let stream = UnixStream::connect(folder.0.join("s")).unwrap();
    let timeout = Some(Duration::from_secs(5));
    stream.set_read_timeout(timeout).unwrap();
    stream
}

/// Whether the server closes the connection without being asked anything.
fn is_closed(mut stream: &UnixStream) -> bool {
    matches!(stream.read(&mut [0]), Ok(0))
}

fn ask(stream: &mut UnixStream, line: &str) -> SignResponse {
    writeln!(stream, "{line}").unwrap();
    let mut answer = String::new();
    BufReader::new(stream).read_line(&mut answer).unwrap();
    serde_json::from_str(&answer).unwrap()
}

#[test]
fn answers_several_requests_on_one_connection() {
    let folder = Folder::new();
    let (mut stream, key) = connect(&folder);
    let request = request();
    let line = serde_json::to_string(&request).unwrap();
    for _ in 0..2 {
        match ask(&mut stream, &line) {
            SignResponse::Signed {
                signature,
                key_version,
            } => {
                assert_eq!(key_version, 1);
                verify(&key, &request, &signature);
            }
            other => panic!("{other:?}"),
        }
    }
}

#[test]
fn a_bad_request_gets_an_error_and_the_next_one_still_works() {
    let folder = Folder::new();
    let (mut stream, _) = connect(&folder);
    // Leaving out the previous signature could break the chain of a series without a warning.
    let no_previous = r#"{"date":"2026-03-10","systemEntryDate":"2026-03-10T15:00:00","number":"FT A/2","gross":"12.30"}"#;
    let not_a_document = r#"{"message": "sign this text"}"#;
    for bad in ["{}", "nonsense", not_a_document, no_previous] {
        assert!(
            matches!(ask(&mut stream, bad), SignResponse::Refused { .. }),
            "{bad}"
        );
    }
    let line = serde_json::to_string(&request()).unwrap();
    assert!(matches!(
        ask(&mut stream, &line),
        SignResponse::Signed { .. }
    ));
}

#[test]
fn closes_the_connection_when_a_request_is_too_long() {
    let folder = Folder::new();
    let (mut stream, _) = connect(&folder);
    // The server may close it before everything is written.
    let _ = stream.write_all(&vec![b'a'; 100_000]);
    let mut answer = Vec::new();
    let _ = stream.read_to_end(&mut answer);
    assert!(answer.is_empty());
}

#[test]
fn only_replaces_a_socket_that_nobody_is_using() {
    let folder = Folder::new();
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

#[test]
fn never_deletes_a_file_that_is_not_a_socket() {
    let folder = Folder::new();
    generate_key(&folder.0).unwrap();
    let key = folder.0.join("private-key.pem");
    let before = fs::read(&key).unwrap();
    assert!(listen(&key).is_err());
    assert_eq!(fs::read(&key).unwrap(), before);
}

#[test]
fn closes_connections_that_ask_for_nothing() {
    let folder = Folder::new();
    let idle = Duration::from_millis(50);
    start(
        &folder,
        Limits {
            idle,
            ..Limits::default()
        },
    );
    assert!(is_closed(&connect_again(&folder)));
}

#[test]
fn limits_how_many_connections_are_open() {
    let folder = Folder::new();
    let connections = 1;
    start(
        &folder,
        Limits {
            connections,
            ..Limits::default()
        },
    );
    let line = serde_json::to_string(&request()).unwrap();
    let mut first = connect_again(&folder);
    assert!(matches!(
        ask(&mut first, &line),
        SignResponse::Signed { .. }
    ));
    assert!(is_closed(&connect_again(&folder)));
    // There's room again once the first one ends.
    drop(first);
    let works_again = (0..100).any(|_| {
        std::thread::sleep(Duration::from_millis(20));
        let mut stream = connect_again(&folder);
        writeln!(stream, "{line}").is_ok() && matches!(stream.read(&mut [0]), Ok(1))
    });
    assert!(works_again);
}
