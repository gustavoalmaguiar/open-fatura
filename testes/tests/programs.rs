// SPDX-License-Identifier: AGPL-3.0-or-later
//! They do what the server needs, as the ones that they stand in for, and nobody can take them for those.
#![allow(clippy::unwrap_used)]

use getrandom::SysRng;
use open_fatura_motor::PublicKey;
use open_fatura_servidor_protocol::checks;
use open_fatura_servidor_protocol::printing::{Row, Sheet};
use open_fatura_testes::{Signer, WARNING, key_to_keep, print};
use rsa::pkcs8::{EncodePrivateKey, EncodePublicKey, LineEnding};
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

/// A folder that goes away at the end of the test.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        // Socket paths have to be short, about 100 characters.
        let path = Path::new("/tmp").join(format!("oft-{}-{name}", std::process::id()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Ends with the test.
struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Starts the one that signs, and waits until it says that it's ready.
fn sign(folder: &Folder) -> Running {
    let mut serve = Command::new(env!("CARGO_BIN_EXE_open-fatura-assinatura-de-teste"));
    serve.arg(folder.0.join("keys")).arg(folder.0.join("s"));
    let mut running = Running(serve.stdout(Stdio::piped()).spawn().unwrap());
    let mut started = String::new();
    let output = running.0.stdout.take().unwrap();
    BufReader::new(output).read_line(&mut started).unwrap();
    assert!(
        started.contains("nada do que assina tem valor"),
        "{started}"
    );
    running
}

/// The public half of each key is there, and nothing else is. A number is never used again.
#[test]
fn signing_does_what_the_server_needs() {
    let folder = Folder::new("sign");
    let keys = folder.0.join("keys");
    fs::create_dir(&keys).unwrap();
    // From the database, to be confirmed.
    let before = Signer::new(6).unwrap().public_key().unwrap();
    fs::write(keys.join("6.por-confirmar"), before).unwrap();
    let key = |version: u32| {
        let key = fs::read_to_string(keys.join(format!("{version}.txt"))).unwrap();
        PublicKey::from_pem(&key).unwrap()
    };
    for version in [7, 8] {
        let _running = sign(&folder);
        assert!(!key(version).has_common_exponent());
        checks::signing_program(&folder.0.join("s"), &key(version), version);
    }
    assert_ne!(key(7).to_der(), key(8).to_der());
    let names = |folder: &Path| {
        let files = fs::read_dir(folder).unwrap();
        let mut names: Vec<_> = files.map(|it| it.unwrap().file_name()).collect();
        names.sort();
        names
    };
    assert_eq!(names(&keys), ["6.por-confirmar", "7.txt", "8.txt"]);
    assert_eq!(names(&folder.0), ["keys", "s"]);
}

/// Someone gives it the folder of a real installation, which wouldn't start with another key in there.
#[test]
fn never_puts_its_key_next_to_a_real_one() {
    let real = rsa::PrivateKey::new(&mut SysRng, 1024).unwrap();
    let real = real.to_public_key().to_public_key_pem(LineEnding::LF);
    for (name, content) in [("real", &*real.unwrap()), ("other", "not a key")] {
        let folder = Folder::new(name);
        let keys = folder.0.join("keys");
        fs::create_dir(&keys).unwrap();
        fs::write(keys.join("1.txt"), content).unwrap();
        let mut program = Command::new(env!("CARGO_BIN_EXE_open-fatura-assinatura-de-teste"));
        program.arg(&keys).arg(folder.0.join("s"));
        // If it took the folder it would never end, so this only waits for what it says first.
        let program = program.stdout(Stdio::null()).stderr(Stdio::piped());
        let mut running = Running(program.spawn().unwrap());
        let mut why = String::new();
        let mut errors = BufReader::new(running.0.stderr.take().unwrap());
        let limit = Instant::now() + Duration::from_secs(20);
        while running.0.try_wait().unwrap().is_none() && !folder.0.join("s").exists() {
            assert!(Instant::now() < limit, "it neither ends nor starts");
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(!folder.0.join("s").exists(), "it took the folder");
        errors.read_line(&mut why).unwrap();
        assert!(!running.0.wait().unwrap().success());
        assert!(
            why.starts_with("1.txt não é uma chave só para testes"),
            "{why}"
        );
        assert_eq!(fs::read_dir(&keys).unwrap().count(), 1);
    }
}

#[test]
fn printing_does_what_the_server_needs() {
    let program = env!("CARGO_BIN_EXE_open-fatura-impressao-de-teste");
    checks::printing_program(Path::new(program), checks::QrCode::Written);
}

/// Not even the tests can sign with a key that comes from somewhere else.
#[test]
fn only_signs_with_the_keys_that_it_makes() {
    let other = rsa::PrivateKey::new(&mut SysRng, 1024).unwrap();
    let other = other.to_pkcs8_pem(LineEnding::LF).unwrap();
    let why = Signer::kept(&other, 1).err().unwrap();
    assert!(why.contains("for tests"), "{why}");
    let kept = key_to_keep().unwrap();
    let same = |signer: Signer| signer.public_key().unwrap();
    let first = same(Signer::kept(&kept, 1).unwrap());
    assert_eq!(first, same(Signer::kept(&kept, 2).unwrap()));
    assert_ne!(first, same(Signer::new(1).unwrap()));
    // SAF-T uses 0 for documents of a program without a certificate.
    assert!(Signer::new(0).is_err());
}

fn sheet(lines: usize) -> Sheet {
    let texts = |it: &[&str]| it.iter().map(|it| (*it).into()).collect::<Vec<String>>();
    let row = Row {
        cells: texts(&["Consultoria", "10,00 €"]),
        carried: "10,00 €".into(),
    };
    Sheet {
        title: "Fatura".into(),
        number: "FT FORM/1".into(),
        date: "2026-12-27".into(),
        issuer: texts(&["Produtor de Exemplo"]),
        notices: texts(&["Documento emitido para fins de Formação"]),
        watermark: "FORMAÇÃO".into(),
        customer: texts(&["Жанна Ελλάς"]),
        details: vec![],
        columns: texts(&["Descrição", "Valor"]),
        rows: vec![row; lines],
        nothing_carried: "0,00 €".into(),
        taxes: vec![],
        reasons: vec![],
        totals: vec![("Total".into(), "10,00 €".into())],
        after_total: vec![],
        in_full: None,
        payments: vec![],
        signature: "AbCd".into(),
        atcud: "ATCUD:FORM0001-1".into(),
        qr: "A:599999993*B:999999990".into(),
    }
}

fn pages(sheet: &Sheet) -> Vec<String> {
    let pdf = print(sheet).unwrap();
    pdf_extract::extract_text_from_mem_by_pages(&pdf).unwrap()
}

#[test]
fn every_page_says_that_it_has_no_value() {
    let pages = pages(&sheet(100));
    assert!(pages.len() > 2);
    for page in &pages {
        assert!(page.contains(WARNING), "{page}");
    }
    // Whoever cuts the first line would have to cut the total too.
    let last = pages.last().unwrap();
    assert!(last.contains("Total 10,00 € (sem valor)"), "{last}");
}

/// Courier has fewer letters than the font of the invoices. Nothing goes missing without a sign.
#[test]
fn a_letter_that_it_does_not_have_goes_as_its_number() {
    let page = pages(&sheet(1)).concat();
    assert!(page.contains("[U+0416][U+0430]"), "{page}");
    assert!(page.contains("QR: A:599999993*B:999999990"), "{page}");
}
