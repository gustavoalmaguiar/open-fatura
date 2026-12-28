// SPDX-License-Identifier: AGPL-3.0-or-later
use open_fatura_servidor_http::{Config, Database, KeyPlace, recover_keys, start, update};
use std::process::ExitCode;

// One request that panics would end all the others, and maybe a document that is being issued.
#[cfg(all(panic = "abort", not(debug_assertions)))]
compile_error!("build it with `cargo build --profile servidor -p open-fatura-servidor-http`");

/// Whoever installs it reads this, so it's in Portuguese, as is everything that `start` refuses.
const USAGE: &str = "\
Uso:
  open-fatura serve         Responde aos ecrãs
  open-fatura migrate       Cria ou atualiza as tabelas, com a conta open_fatura_owner
  open-fatura recover-keys  Tira da base de dados as chaves públicas que faltam em OPEN_FATURA_KEYS, para
                            alguém as confirmar. Usa a conta open_fatura_checks

Lê a configuração destas variáveis de ambiente:
  OPEN_FATURA_ORIGIN    O endereço que as pessoas abrem, como https://faturas.exemplo.pt.
  OPEN_FATURA_LISTEN    Onde espera pelos pedidos. Se faltar, 127.0.0.1:8080.
  OPEN_FATURA_SCREENS   A pasta com os ecrãs. Se faltar, não os serve.
  OPEN_FATURA_DATABASE  A base de dados, como postgres://localhost/open_fatura. Sem palavras-passe: ficam
                        no ficheiro de palavras-passe do Postgres (PGPASSFILE). Só esta é precisa para
                        o migrate.
  OPEN_FATURA_SIGNING   O socket do programa de assinatura.
  OPEN_FATURA_PRINTING  O programa que faz os PDF, open-fatura-impressao.
  OPEN_FATURA_KEYS      A pasta com as chaves públicas, cada uma com o número da versão, como 1.txt.";

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|it| it.to_string_lossy().into_owned())
        .collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    let result = match arguments[..] {
        ["serve"] => Config::read(std::env::vars_os()).and_then(start),
        ["migrate"] => Database::read(std::env::vars_os()).and_then(update),
        ["recover-keys"] => KeyPlace::read(std::env::vars_os()).and_then(recover_keys),
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(reason) => {
            eprintln!("{reason}");
            ExitCode::FAILURE
        }
    }
}
