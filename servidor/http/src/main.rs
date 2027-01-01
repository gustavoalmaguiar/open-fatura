// SPDX-License-Identifier: AGPL-3.0-or-later
use open_fatura_servidor_http::{
    Around, Command, Config, Database, Ending, KeyPlace, Options, command as run_command,
    recover_keys, start, try_update, update,
};
use std::io::{self, Write};
use std::process::ExitCode;

// One request that panics would end all the others, and maybe a document that is being issued.
#[cfg(all(panic = "abort", not(debug_assertions)))]
compile_error!("build it with `cargo build --profile servidor -p open-fatura-servidor-http`");

/// Whoever installs it reads this, so it's in Portuguese, as is everything that `start` refuses.
const USAGE: &str = "\
Uso:
  open-fatura serve                 Responde aos ecrãs
  open-fatura migrate               Atualiza as tabelas de todas as empresas
  open-fatura try-update            Experimenta esta versão em cópias das empresas, antes de a instalar
  open-fatura recover-keys          Tira da base de dados as chaves públicas que faltam em OPEN_FATURA_KEYS,
                                    para alguém as confirmar

  open-fatura create-company        Cria uma empresa, com uma base de dados só para ela, e dá o código do
                                    primeiro administrador
  open-fatura invite-administrator  Dá o código de outro administrador, ou outro se o primeiro se perdeu
  open-fatura create-series         Cria uma série de formação, sem a qual não se emite nada
  open-fatura reset-access          Repõe o acesso de quem perdeu a palavra-passe, ou se outra pessoa a sabe
  open-fatura expire-password       Obriga alguém a mudar a palavra-passe quando entrar
  open-fatura use-restored-copy     Põe a uso uma base de dados reposta de uma cópia, com séries novas
  open-fatura list-companies        Mostra as empresas, quem lá trabalha e as que estão paradas
  open-fatura describe-stopped-company
                                    Escreve num ficheiro o que se encontrou numa empresa parada, para quem
                                    produz o programa. Só lê
  open-fatura reopen-company        Deixa uma empresa parada voltar a emitir, em séries novas, com o relato
                                    assinado por quem produz o programa

O serve usa as contas open_fatura_app e open_fatura_checks, e o recover-keys só a segunda. Todos os outros
usam open_fatura_owner. O use-restored-copy, o describe-stopped-company e o reopen-company também usam
open_fatura_checks.

Os que mudam alguma coisa fazem perguntas e pedem confirmação. Para os usar sem ninguém:
  --from <ficheiro>       As respostas, em JSON
  --yes                   Não pede confirmação
  --code-file <ficheiro>  Guarda o código num ficheiro novo, que só o dono lê, em vez de o mostrar
Com --json, o list-companies escreve a lista em JSON.

Acabam com 0 se ficou feito, 1 se falhou, 2 se o comando está mal escrito e 3 se a empresa ou a série já
existe, e então não fazem nada.

Lê a configuração destas variáveis de ambiente:
  OPEN_FATURA_ORIGIN    O endereço que as pessoas abrem, como https://faturas.exemplo.pt.
  OPEN_FATURA_LISTEN    Onde espera pelos pedidos. Se faltar, 127.0.0.1:8080.
  OPEN_FATURA_SCREENS   A pasta com os ecrãs. Se faltar, não os serve.
  OPEN_FATURA_DATABASE  A base de dados, como postgres://localhost/open_fatura. Sem palavras-passe: ficam
                        no ficheiro de palavras-passe do Postgres (PGPASSFILE). O recover-keys, o
                        use-restored-copy, o describe-stopped-company e o reopen-company também
                        precisam de OPEN_FATURA_KEYS. Com a OPEN_FATURA_ORIGIN, os comandos que dão um código dizem onde se usa.
  OPEN_FATURA_SIGNING   O socket do programa de assinatura.
  OPEN_FATURA_PRINTING  O programa que faz os PDF.
  OPEN_FATURA_KEYS      A pasta com as chaves públicas, cada uma com o número da versão, como 1.txt.
  OPEN_FATURA_COMPANIES O ficheiro com o identificador de cada empresa. O create-company junta-as, e o
                        serve avisa nos registos se faltar a base de dados de alguma. Sem esta
                        variável, ninguém dá por isso.
  OPEN_FATURA_CONTACT_NAME, OPEN_FATURA_CONTACT_EMAIL e OPEN_FATURA_CONTACT_PHONE
                        Com quem falar quando o programa não chega. São facultativas, e qualquer
                        pessoa que abra o endereço as vê.";

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|it| it.to_string_lossy().into_owned())
        .collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    let result = match arguments[..] {
        ["serve"] => Config::read(std::env::vars_os()).and_then(start).map(done),
        ["migrate"] => Database::read(std::env::vars_os())
            .and_then(update)
            .map(|said| {
                println!("{said}");
                Ending::Done
            }),
        ["try-update"] => KeyPlace::read_for_copies(std::env::vars_os()).and_then(try_update),
        ["recover-keys"] => KeyPlace::read(std::env::vars_os())
            .and_then(recover_keys)
            .map(done),
        [name, ref options @ ..] if let Some((command, options)) = parse(name, options) => {
            Database::read(std::env::vars_os()).and_then(|database| {
                let around = Around::read(std::env::vars_os())?;
                run_command(command, options, database, around)
            })
        }
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(Ending::Done) => ExitCode::SUCCESS,
        Ok(Ending::AlreadyThere(reason)) => {
            say(&reason);
            ExitCode::from(3)
        }
        Ok(Ending::DoneBut(reason)) => {
            say(&reason);
            ExitCode::from(4)
        }
        Ok(Ending::DoNotInstall(reason)) => {
            say(&reason);
            ExitCode::from(5)
        }
        Err(reason) => {
            say(&reason);
            ExitCode::FAILURE
        }
    }
}

/// `eprintln!` panics if nobody reads it any more, and then the code of the exit would say something else.
fn say(reason: &str) {
    let _ = writeln!(io::stderr(), "{reason}");
}

fn done(_: ()) -> Ending {
    Ending::Done
}

fn parse(name: &str, options: &[&str]) -> Option<(Command, Options)> {
    let command = Command::parse(name)?;
    Some((command, Options::parse(command, options)?))
}
