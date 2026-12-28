// SPDX-License-Identifier: AGPL-3.0-or-later
//! They do what the server needs, as the ones that they stand in for, and nobody can take them for those.
#![allow(clippy::unwrap_used)]

use getrandom::SysRng;
use open_fatura_motor::PublicKey;
use open_fatura_servidor_protocol::checks;
use open_fatura_servidor_protocol::printing::{Row, Sheet};
use open_fatura_testes::{Signer, WARNING, generate_key, print};
use rsa::pkcs8::{EncodePrivateKey, LineEnding};
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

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

#[test]
fn signing_does_what_the_server_needs() {
    let folder = Folder::new("sign");
    let program = env!("CARGO_BIN_EXE_open-fatura-assinatura-de-teste");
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
    assert!(
        started.contains("nada do que assina é uma fatura"),
        "{started}"
    );
    let key = fs::read_to_string(folder.0.join("public-key.txt")).unwrap();
    checks::signing_program(&socket, &PublicKey::from_pem(&key).unwrap(), 7);
}

#[test]
fn printing_does_what_the_server_needs() {
    let program = env!("CARGO_BIN_EXE_open-fatura-impressao-de-teste");
    checks::printing_program(Path::new(program), checks::QrCode::Written);
}

/// One with the exponent that everyone else uses. If this program took it, someone could put the real key
/// here, or take a document signed here for one that was signed with it.
#[test]
fn only_signs_with_a_key_for_tests() {
    let folder = Folder::new("real");
    let path = folder.0.join("private-key.pem");
    let real = rsa::PrivateKey::new(&mut SysRng, 1024).unwrap();
    fs::write(&path, real.to_pkcs8_pem(LineEnding::LF).unwrap()).unwrap();
    let why = Signer::load(&path, 1).err().unwrap().to_string();
    assert!(why.contains("for tests"), "{why}");
    assert!(generate_key(&folder.0).is_err(), "it replaced a key");
    assert!(Signer::load(&path, 1).is_err(), "it replaced a key");

    let other = Folder::new("made");
    generate_key(&other.0).unwrap();
    let path = other.0.join("private-key.pem");
    assert!(Signer::load(&path, 1).is_ok());
    // SAF-T uses 0 for documents of a program without a certificate.
    assert!(Signer::load(&path, 0).is_err());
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
fn every_page_says_that_it_is_not_an_invoice() {
    let pages = pages(&sheet(100));
    assert!(pages.len() > 2);
    for page in pages {
        assert!(page.contains(WARNING), "{page}");
    }
}

/// Courier has fewer letters than the font of the invoices. Nothing goes missing without a sign.
#[test]
fn a_letter_that_it_does_not_have_goes_as_its_number() {
    let page = pages(&sheet(1)).concat();
    assert!(page.contains("[U+0416][U+0430]"), "{page}");
    assert!(page.contains("QR: A:599999993*B:999999990"), "{page}");
}
