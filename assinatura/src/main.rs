// SPDX-License-Identifier: AGPL-3.0-or-later
use open_fatura_assinatura::{Signer, generate_key, serve};
use std::error::Error;
use std::fs;
use std::io::ErrorKind;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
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
    println!(
        "Signing with version {version} of the key at {}",
        socket.display()
    );
    serve(listener, signer);
    Ok(())
}

/// Opens the socket for the owner and the group. Put it in a folder that only they can enter,
/// because the permissions are set just after it's made.
fn listen(socket: &Path) -> Result<UnixListener, Box<dyn Error>> {
    // A socket stays behind when the program is killed. Only remove it if nobody answers.
    if let Err(error) = UnixStream::connect(socket)
        && error.kind() == ErrorKind::ConnectionRefused
    {
        fs::remove_file(socket)?;
    }
    let listener = UnixListener::bind(socket)?;
    fs::set_permissions(socket, fs::Permissions::from_mode(0o660))?;
    Ok(listener)
}
