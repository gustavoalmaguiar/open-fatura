// SPDX-License-Identifier: AGPL-3.0-or-later
use open_fatura_assinatura::{Limits, Signer, generate_key, listen, serve};
use std::error::Error;
use std::io::{self, Write};
use std::path::Path;
use std::process::ExitCode;

const USAGE: &str = "\
Usage:
  open-fatura-assinatura generate-key <folder>
  open-fatura-assinatura serve <private-key> <key-version> <socket>";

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
        "Signing with version {version} of the key at {}",
        socket.display()
    );
    serve(listener, signer, Limits::default());
    Ok(())
}
