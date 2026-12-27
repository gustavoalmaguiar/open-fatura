// SPDX-License-Identifier: AGPL-3.0-or-later
use open_fatura_servidor_http::{Config, start};
use std::process::ExitCode;

// One request that panics would end all the others, and maybe a document that is being issued.
#[cfg(all(panic = "abort", not(debug_assertions)))]
compile_error!("build it with `cargo build --profile servidor -p open-fatura-servidor-http`");

/// Whoever installs it reads this, so it's in Portuguese, as is everything that `start` refuses.
const USAGE: &str = "\
Uso:
  open-fatura serve

Lê a configuração destas variáveis de ambiente:
  OPEN_FATURA_ORIGIN   O endereço que as pessoas abrem, como https://faturas.exemplo.pt. Obrigatório.
  OPEN_FATURA_LISTEN   Onde espera pelos pedidos. Se faltar, 127.0.0.1:8080.
  OPEN_FATURA_SCREENS  A pasta com os ecrãs. Se faltar, não os serve.";

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|it| it.to_string_lossy().into_owned())
        .collect();
    if arguments != ["serve"] {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    }
    match Config::read(std::env::vars_os()).and_then(start) {
        Ok(()) => ExitCode::SUCCESS,
        Err(reason) => {
            eprintln!("{reason}");
            ExitCode::FAILURE
        }
    }
}
