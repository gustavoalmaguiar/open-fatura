// SPDX-License-Identifier: AGPL-3.0-or-later
//! The keys are made up on the spot. No key is ever kept in the repository.
#![allow(clippy::unwrap_used)]

use open_fatura_assinatura::{
    KeyError, Limits, SignRequest, SignResponse, Signer, generate_key, listen, serve,
};
use open_fatura_motor::PublicKey;
use open_fatura_servidor_protocol::checks::signing_program;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::fs::{PermissionsExt, symlink};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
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

fn signer(folder: &Folder) -> Signer {
    generate_key(&folder.0).unwrap();
    Signer::load(&folder.0.join("private-key.pem"), 1).unwrap()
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

/// The program itself, as whoever installs it runs it. It ends with the test.
struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn does_what_the_server_needs() {
    let folder = Folder::new();
    let program = env!("CARGO_BIN_EXE_open-fatura-assinatura");
    let mut generate = Command::new(program);
    generate.arg("generate-key").arg(&folder.0);
    assert!(generate.status().unwrap().success());
    let (key, socket) = (folder.0.join("private-key.pem"), folder.0.join("s"));
    let mut serve = Command::new(program);
    serve.arg("serve").arg(key).arg("7").arg(&socket);
    let mut running = Running(serve.stdout(Stdio::piped()).spawn().unwrap());
    let mut started = String::new();
    let output = running.0.stdout.take().unwrap();
    BufReader::new(output).read_line(&mut started).unwrap();
    assert!(started.starts_with("Signing with version 7 "), "{started}");
    let key = fs::read_to_string(folder.0.join("public-key.txt")).unwrap();
    signing_program(&socket, &PublicKey::from_pem(&key).unwrap(), 7);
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

/// Whoever has the public half can also tell them apart.
#[test]
fn refuses_a_key_that_is_only_for_tests() {
    let folder = Folder::new();
    let key = folder.0.join("private-key.pem");
    fs::write(&key, open_fatura_testes::key_to_keep().unwrap()).unwrap();
    fs::set_permissions(&key, fs::Permissions::from_mode(0o600)).unwrap();
    assert!(matches!(Signer::load(&key, 1), Err(KeyError::ForTests)));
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
    let signer = signer(&folder);
    assert_eq!(format!("{signer:?}"), "Signer { key_version: 1, .. }");
}

fn start(folder: &Folder, limits: Limits) {
    let signer = signer(folder);
    let listener = listen(&folder.0.join("s")).unwrap();
    std::thread::spawn(move || serve(listener, signer, limits));
}

fn connect(folder: &Folder) -> UnixStream {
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
    assert!(is_closed(&connect(&folder)));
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
    let mut first = connect(&folder);
    assert!(matches!(
        ask(&mut first, &line),
        SignResponse::Signed { .. }
    ));
    assert!(is_closed(&connect(&folder)));
    // There's room again once the first one ends.
    drop(first);
    let works_again = (0..100).any(|_| {
        std::thread::sleep(Duration::from_millis(20));
        let mut stream = connect(&folder);
        writeln!(stream, "{line}").is_ok() && matches!(stream.read(&mut [0]), Ok(1))
    });
    assert!(works_again);
}
