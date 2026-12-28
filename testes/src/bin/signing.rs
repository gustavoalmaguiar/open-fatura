// SPDX-License-Identifier: AGPL-3.0-or-later
//! The same commands as the program that signs real documents.
use open_fatura_servidor_protocol::signing::listen;
use open_fatura_testes::{Signer, generate_key, only_to_develop, serve};
use std::error::Error;
use std::io::{self, Write};
use std::path::Path;
use std::process::ExitCode;

only_to_develop!();

const USAGE: &str = "\
Assina com uma chave que só serve para testes. Nenhum documento assinado assim é uma fatura.

Utilização:
  open-fatura-assinatura-de-teste generate-key <pasta>
  open-fatura-assinatura-de-teste serve <chave-privada> <versão-da-chave> <socket>";

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    let result = match arguments[..] {
        ["generate-key", folder] => generate_key(Path::new(folder)).map_err(Into::into),
        ["serve", key, version, socket] => start(key, version, Path::new(socket)),
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

fn start(key: &str, version: &str, socket: &Path) -> Result<(), Box<dyn Error>> {
    let signer = Signer::load(Path::new(key), version.parse()?)?;
    let listener = listen(socket)?;
    // Whoever starts it may not be reading.
    let _ = writeln!(
        io::stdout(),
        "Assinante de testes: nada do que assina é uma fatura. À espera em {}, com a chave {version}",
        socket.display()
    );
    serve(listener, signer);
    Ok(())
}
