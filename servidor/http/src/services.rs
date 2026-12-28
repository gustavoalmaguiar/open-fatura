// SPDX-License-Identifier: AGPL-3.0-or-later
//! What the requests use, and what runs without anyone asking. The reasons why the program doesn't start
//! are in Portuguese, with what to do. Nothing that Postgres says goes in them.

use crate::config::{Database, Outside};
use crate::log::{self, Cause};
use crate::people::cause;
use open_fatura_motor::PublicKey;
use open_fatura_servidor::{
    Access, Checker, IssueError, Issuer, Keys, PrintingProgram, Producer, SessionLimits,
    SigningProgram, is_migrated, migrate,
};
use sqlx::postgres::{PgConnectOptions, PgConnection, PgPool, PgPoolOptions};
use sqlx::{Connection, Error};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::str::FromStr;
use std::time::{Duration, Instant};
use tokio::time::{sleep, timeout};

/// The accounts that `servidor/setup.sql` makes.
const OWNER: &str = "open_fatura_owner";
const APP: &str = "open_fatura_app";
const CHECKS: &str = "open_fatura_checks";

/// Postgres takes 100 in all, unless someone changes it. A new version runs at the same time as the old
/// one for a moment, and whoever looks after the server also needs some.
const CONNECTIONS: u32 = 20;
/// The daily check reads one company at a time.
const CONNECTIONS_TO_CHECK: u32 = 1;
/// How long a request waits for a connection. With Postgres down, all of them wait this long.
const WAIT_FOR_CONNECTION: Duration = Duration::from_secs(5);
const BETWEEN_ATTEMPTS: Duration = Duration::from_secs(1);
const LITTLE: Duration = Duration::from_secs(10);
const SAY_AGAIN: Duration = Duration::from_secs(60);

const DAY: Duration = Duration::from_secs(24 * 60 * 60);
/// After a check that couldn't get to the end. It reads every document, so not all the time.
const SOON: Duration = Duration::from_secs(15 * 60);

pub(crate) struct Services {
    pub access: Access,
    pub issuer: Issuer,
    pub printing: PrintingProgram,
    checker: Checker,
}

/// Who makes the program, for the header of training documents (Despacho n.º 8632/2014, 1.5). It isn't in
/// the configuration, because whoever installs the program can't put their own company there: it's put
/// in each version when it's published. It isn't here either, or a changed version would have our name. There
/// is none yet, and then nothing can be issued, because the header would be blank.
fn producer() -> Producer {
    Producer {
        nif: String::new(),
        name: String::new(),
        address: String::new(),
        city: String::new(),
        postal_code: String::new(),
    }
}

impl Services {
    /// Waits for Postgres, if it isn't there yet, and refuses to start if something else is wrong.
    pub async fn open(outside: &Outside) -> Result<Self, String> {
        let keys = read_keys(&outside.keys)?;
        let printing = printing_program(&outside.printing)?;
        ready(&outside.database).await?;
        let app = pool(&outside.database, APP, CONNECTIONS).await?;
        let limits = SessionLimits::default();
        let access = Access::new(app.clone(), limits).await;
        let access = access.map_err(|error| refused(&error, APP))?;
        let signer = SigningProgram::new(&outside.signing);
        let issuer = Issuer::new(app, keys.clone(), signer, producer()).await;
        let checks = pool(&outside.database, CHECKS, CONNECTIONS_TO_CHECK).await?;
        let checker = Checker::new(checks, keys).await;
        let services = Self {
            access,
            issuer: issuer.map_err(|error| refused(&error, APP))?,
            printing,
            checker: checker.map_err(|error| refused(&error, CHECKS))?,
        };
        services.check_keys().await?;
        Ok(services)
    }

    /// With a wrong key nothing can be issued, and no document can be shown.
    async fn check_keys(&self) -> Result<(), String> {
        let wrong = self.checker.wrong_keys().await;
        let wrong = wrong.map_err(|error| refused(&error, CHECKS))?;
        if wrong.is_empty() {
            return Ok(());
        }
        let versions: Vec<_> = wrong.iter().map(u32::to_string).collect();
        Err(format!(
            "As chaves públicas em OPEN_FATURA_KEYS não são as que assinaram os documentos. Faltam ou estão \
             trocadas as da versão {}. Nenhuma empresa foi parada. Se as chaves forem as certas, foram os \
             documentos que alguém alterou: veja docs/base-de-dados.md.",
            versions.join(", ")
        ))
    }

    /// Checks every document when the program starts and once a day (docs/base-de-dados.md), and forgets
    /// what is too old. Never ends. A company with a document that was changed stops, and that is in the
    /// database: the log only helps to find it sooner.
    pub async fn watch(&self) {
        loop {
            sleep(if self.check_all().await { DAY } else { SOON }).await;
        }
    }

    /// Whether everything got to the end.
    pub async fn check_all(&self) -> bool {
        let mut is_whole = true;
        if let Err(error) = self.access.forget_old().await {
            is_whole = false;
            log::note_why("the old sessions weren't deleted", &cause(&error));
        }
        let companies = match self.checker.verify_all().await {
            Ok(companies) => companies,
            Err(error) => {
                log::note_why("the documents weren't checked", &Cause::from(&error));
                return false;
            }
        };
        let mut checked = 0;
        for company in companies {
            match company.result {
                Ok(problems) => {
                    checked += 1;
                    if !problems.is_empty() {
                        log::stopped(company.company, problems.len());
                    }
                }
                // Asking again soon changes nothing.
                Err(IssueError::UnknownKey(_)) => log::not_checked(
                    company.company,
                    &"a key is missing or wrong in OPEN_FATURA_KEYS, or a signature was changed"
                        .into(),
                ),
                Err(error) => {
                    is_whole = false;
                    let cause = match &error {
                        IssueError::Database(error) => Cause::from(error),
                        _ => "an error that isn't of Postgres".into(),
                    };
                    log::not_checked(company.company, &cause);
                }
            }
        }
        log::checked(checked);
        is_whole
    }

    pub async fn close(&self) {
        self.access.close().await;
        self.checker.close().await;
    }
}

/// Creates or updates the tables, with the account that owns them.
pub(crate) async fn update(database: &Database) -> Result<(), String> {
    let mut owner = connect(database, OWNER, Patience::Little).await?;
    migrate(&mut owner).await.map_err(|error| {
        // What a migration says is written in it, and nobody is using the program yet.
        format!("Não foi possível atualizar a base de dados: {error}")
    })
}

fn options(database: &Database, account: &str) -> Result<PgConnectOptions, String> {
    // The password comes from the password file of Postgres, which has one for each account.
    let options = PgConnectOptions::from_str(&database.address_for(account));
    let options = options.map_err(|_| Database::WRONG.to_string())?;
    Ok(options.application_name("open-fatura"))
}

/// How long to wait for Postgres.
#[derive(Clone, Copy)]
enum Patience {
    /// Someone is looking, and has to know what is wrong.
    Little,
    /// The machine can be still starting, and nobody would start the program again.
    Forever,
}

/// Without the address, which can have more than it should.
const NOBODY_THERE: &str = "Nada responde no endereço em OPEN_FATURA_DATABASE. Confirme se o Postgres está a \
    correr, e se a máquina e a porta são as dele.";

async fn connect(
    database: &Database,
    account: &'static str,
    patience: Patience,
) -> Result<PgConnection, String> {
    let options = options(database, account)?;
    let started = Instant::now();
    let mut said: Option<Instant> = None;
    loop {
        let attempt = timeout(WAIT_FOR_CONNECTION, PgConnection::connect_with(&options));
        let error = match attempt.await {
            Ok(Ok(connection)) => return Ok(connection),
            Ok(Err(error)) => error,
            Err(_) => Error::PoolTimedOut,
        };
        if !may_come_back(&error) {
            return Err(refused(&error, account));
        }
        // One that is starting or stopping answers, and says so with a code.
        let reason = match error {
            Error::Database(_) => refused(&error, account),
            _ => NOBODY_THERE.to_string(),
        };
        if matches!(patience, Patience::Little) && started.elapsed() > LITTLE {
            return Err(reason);
        }
        if said.is_none_or(|said| said.elapsed() > SAY_AGAIN) {
            said = Some(Instant::now());
            log::waiting(&reason);
        }
        sleep(BETWEEN_ATTEMPTS).await;
    }
}

/// Whether Postgres can be starting, stopping or too busy. The rest is wrong in the configuration.
fn may_come_back(error: &Error) -> bool {
    match error {
        Error::Io(_) | Error::PoolTimedOut => true,
        Error::Database(error) => error
            .code()
            .is_some_and(|code| code.starts_with("57") || code.starts_with("53")),
        _ => false,
    }
}

/// Whether the tables are the ones of this version.
async fn ready(database: &Database) -> Result<(), String> {
    let mut app = connect(database, APP, Patience::Forever).await?;
    let is_ready = is_migrated(&mut app).await;
    if is_ready.map_err(|error| refused(&error, APP))? {
        return Ok(());
    }
    Err(
        "A base de dados não tem as tabelas desta versão. Faça uma cópia de segurança e corra: \
         open-fatura migrate"
            .into(),
    )
}

async fn pool(
    database: &Database,
    account: &'static str,
    connections: u32,
) -> Result<PgPool, String> {
    // First by itself, which says what is wrong. The pool would only say that it took too long.
    let first = connect(database, account, Patience::Forever).await?;
    let _ = first.close().await;
    Ok(PgPoolOptions::new()
        .max_connections(connections)
        .acquire_timeout(WAIT_FOR_CONNECTION)
        .connect_lazy_with(options(database, account)?))
}

const SETUP: &str = "psql -d postgres -f servidor/setup.sql";

/// What to do about it.
fn refused(error: &Error, account: &str) -> String {
    let code = error.as_database_error().and_then(|error| error.code());
    match (error, code.as_deref()) {
        // The library refuses an account that gets around the protections.
        (Error::Configuration(_), _) => format!(
            "A conta {account} tem privilégios a mais, e contornava as proteções da base de dados. Tire-lhe \
             os que não vêm do servidor/setup.sql."
        ),
        (_, Some("28000" | "28P01")) => format!(
            "O Postgres não deixou entrar a conta {account}. Corra como administrador: {SETUP}. Ele cria a \
             conta sem palavra-passe. Para lhe dar uma, abra o psql e escreva: \\password {account}. \
             Depois escreva a mesma no ficheiro de palavras-passe do Postgres (PGPASSFILE), que só o dono \
             pode ler: chmod 600."
        ),
        (_, Some("3D000")) => format!(
            "Essa base de dados não existe. Corra como administrador {SETUP} e depois: \
             createdb -O {OWNER} open_fatura"
        ),
        (_, Some("42501")) => format!(
            "A conta {account} não tem os direitos de que precisa. Corra: open-fatura migrate"
        ),
        (_, Some(code)) if code.bytes().all(|byte| byte.is_ascii_alphanumeric()) => {
            format!("O Postgres recusou a ligação da conta {account}, com o código {code}.")
        }
        _ => format!("Não foi possível usar o Postgres com a conta {account}."),
    }
}

/// One file for each version, such as `1.txt`, with what the signing program wrote in `public-key.txt`.
fn read_keys(folder: &Path) -> Result<Keys, String> {
    let unread = |error: std::io::Error| {
        format!(
            "Não foi possível ler a pasta em OPEN_FATURA_KEYS: {}.",
            error.kind()
        )
    };
    let mut keys = Keys::new();
    for entry in fs::read_dir(folder).map_err(unread)? {
        let name = entry.map_err(unread)?.file_name();
        let name = name.to_string_lossy();
        if name.starts_with('.') {
            continue;
        }
        let version = name.strip_suffix(".txt").and_then(|it| it.parse().ok());
        let version: u32 = version
            .filter(|version| *version > 0 && name == format!("{version}.txt"))
            .ok_or(
                "A pasta em OPEN_FATURA_KEYS só pode ter as chaves públicas, cada uma com o número da sua \
                 versão no nome, como 1.txt.",
            )?;
        let text = fs::read_to_string(folder.join(&*name)).map_err(unread)?;
        // Without repeating it, because it can be the private one.
        let key = PublicKey::from_pem(&text)
            .map_err(|_| format!("{version}.txt, em OPEN_FATURA_KEYS, não é uma chave pública."))?;
        keys.insert(version, key);
    }
    if keys.is_empty() {
        return Err(
            "A pasta em OPEN_FATURA_KEYS não tem chaves. Copie para lá o public-key.txt do \
                    programa de assinatura, com o nome 1.txt."
                .into(),
        );
    }
    Ok(keys)
}

fn printing_program(path: &Path) -> Result<PrintingProgram, String> {
    let is_program = fs::metadata(path)
        .is_ok_and(|file| file.is_file() && file.permissions().mode() & 0o111 != 0);
    if is_program {
        Ok(PrintingProgram::new(path))
    } else {
        Err("OPEN_FATURA_PRINTING não é um programa. É o caminho do open-fatura-impressao.".into())
    }
}
