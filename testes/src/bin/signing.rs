// SPDX-License-Identifier: AGPL-3.0-or-later
//! Signs with a key that it makes when it starts and that is never written down. There is no way to give it
//! another.
use open_fatura_motor::PublicKey;
use open_fatura_servidor_protocol::signing::listen;
use open_fatura_testes::{Signer, only_to_develop, serve};
use std::error::Error;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::Path;
use std::process::ExitCode;

only_to_develop!();

const USAGE: &str = "\
Assina com uma chave que faz ao arrancar e que só existe enquanto corre. Nada do que assina tem valor.

Utilização:
  open-fatura-assinatura-de-teste <pasta-das-chaves-públicas> <socket>";

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let [keys, socket] = &arguments[..] else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    match start(Path::new(keys), Path::new(socket)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

fn start(keys: &Path, socket: &Path) -> Result<(), Box<dyn Error>> {
    let version = next_version(keys)?;
    let signer = Signer::new(version)?;
    let listener = listen(socket)?;
    // It never replaces one: the documents that it signed still need it.
    let mut public = File::create_new(keys.join(format!("{version}.txt")))?;
    public.write_all(signer.public_key()?.as_bytes())?;
    // Whoever starts it may not be reading.
    let _ = writeln!(
        io::stdout(),
        "Assinante de testes: nada do que assina tem valor. A chave {version} acaba com ele. \
         À espera em {}",
        socket.display()
    );
    serve(listener, signer);
    Ok(())
}

/// The number of a key is never used again. A folder with any other key is of an installation that wouldn't start
/// with one of these next to its own.
fn next_version(keys: &Path) -> Result<u32, Box<dyn Error>> {
    let mut last = 0;
    for file in fs::read_dir(keys)? {
        let file = file?.path();
        let name = file.file_name().unwrap_or_default().to_string_lossy();
        if name.starts_with('.') {
            continue;
        }
        let key = fs::read_to_string(&file).unwrap_or_default();
        let is_for_tests = PublicKey::from_pem(&key).is_ok_and(|key| !key.has_common_exponent());
        if !is_for_tests {
            return Err(format!(
                "{name} não é uma chave só para testes. Usa outra pasta: este programa não junta as suas às de uma \
                 instalação verdadeira."
            )
            .into());
        }
        let version = file.file_stem().and_then(|it| it.to_str()?.parse().ok());
        last = last.max(version.unwrap_or(0));
    }
    Ok(last + 1)
}
