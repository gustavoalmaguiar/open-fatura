// SPDX-License-Identifier: AGPL-3.0-or-later
//! What the requests use, and what runs without anyone asking. The reasons why the program doesn't start
//! are in Portuguese, with what to do. Nothing that Postgres says goes in them.

use crate::config::{Database, Outside};
use crate::databases;
use crate::exports;
use crate::keys::{NOTHING_TO_COMPARE, TO_CONFIRM};
use crate::log::{self, Cause};
use crate::people::cause;
use crate::producer;
use crate::serve::Limits;
use open_fatura_motor::PublicKey;
use open_fatura_servidor::{
    Access, Checker, IssueError, Issuer, Keys, PrintingProgram, Producer, SessionLimits,
    SigningProgram, WrongKey, is_migrated, migrate,
};
use sqlx::migrate::MigrateError;
use sqlx::postgres::{PgConnectOptions, PgConnection, PgPool, PgPoolOptions};
use sqlx::{Connection, Error};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::time::{Duration, Instant};
use tokio::select;
use tokio::time::{sleep, timeout};

/// The accounts that `servidor/setup.sql` makes.
pub(crate) const OWNER: &str = "open_fatura_owner";
/// The database that every server of Postgres has. We only ask there which others exist. Other people can use it
/// too, so nothing of theirs is looked for.
pub(crate) const COMMON: &str = "postgres";
const APP: &str = "open_fatura_app";
pub(crate) const CHECKS: &str = "open_fatura_checks";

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

/// When the documents are checked, and how often to see if Postgres is still there meanwhile.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Rhythm {
    pub day: Duration,
    pub soon: Duration,
    pub pulse: Duration,
}

impl Default for Rhythm {
    fn default() -> Self {
        Self {
            day: DAY,
            soon: SOON,
            pulse: Duration::from_secs(60),
        }
    }
}

pub(crate) struct Services {
    pub access: Access,
    pub issuer: Issuer,
    pub printing: PrintingProgram,
    /// Where a file waits until it leaves.
    pub temporary: PathBuf,
    checker: Checker,
    /// To see if Postgres is still there, without the connection that is checking.
    pulse: PgConnectOptions,
}

impl Services {
    /// Waits for Postgres, if it isn't there yet, and refuses to start if something else is wrong.
    pub async fn open(outside: &Outside, producer: Producer) -> Result<Self, String> {
        let keys = read_keys(&outside.keys)?;
        let printing = printing_program(&outside.printing)?;
        let outside = &Outside {
            database: databases::to_serve(&outside.database, Patience::Forever).await?,
            ..outside.clone()
        };
        ready(&outside.database).await?;
        let app = pool(&outside.database, APP, CONNECTIONS).await?;
        let limits = SessionLimits::default();
        let access = Access::new(app.clone(), limits).await;
        let access = access.map_err(|error| refused(&error, APP))?;
        let signer = SigningProgram::new(&outside.signing);
        let issuer = Issuer::new(app, keys.clone(), signer, producer.clone()).await;
        let checks = pool(&outside.database, CHECKS, CONNECTIONS_TO_CHECK).await?;
        let checker = Checker::new(checks, keys.clone()).await;
        let services = Self {
            access,
            issuer: issuer.map_err(|error| refused(&error, APP))?,
            printing,
            temporary: outside.temporary.clone(),
            checker: checker.map_err(|error| refused(&error, CHECKS))?,
            pulse: options(&outside.database, CHECKS)?,
        };
        services.check_keys().await?;
        let before = services.checker.producers().await;
        let before = before.map_err(|error| refused(&error, CHECKS))?;
        producer::check(&before, &producer, &keys)?;
        Ok(services)
    }

    /// With a wrong key nothing can be issued, and no document can be shown.
    async fn check_keys(&self) -> Result<(), String> {
        let wrong = self.checker.wrong_keys().await;
        let wrong = wrong.map_err(|error| refused(&error, CHECKS))?;
        if wrong.is_empty() {
            self.say_unproved_keys().await;
            return Ok(());
        }
        let mut said = vec![
            "As chaves públicas em OPEN_FATURA_KEYS não estão certas. Nenhuma empresa foi parada."
                .to_string(),
        ];
        said.extend(wrong.iter().map(|(version, why)| match why {
            WrongKey::Missing => format!(
                "Falta a versão {version}, que já assinou documentos. Reponha {version}.txt de uma cópia ou a \
                 partir da chave privada. Se não tiver nenhuma, corra: open-fatura recover-keys"
            ),
            WrongKey::Another => format!(
                "{version}.txt não é a chave que a base de dados conhece como a versão {version}. Se pôs lá uma \
                 chave nova, dê-lhe um número novo e reponha a antiga. Se não mexeu nas chaves, não as troque: \
                 veja em docs/servidor-http.md como as confirmar."
            ),
            WrongKey::Unproved => format!(
                "A versão {version} falta, ou não é a que assinou os documentos. Se for a certa, foram os \
                 documentos que alguém alterou: veja docs/base-de-dados.md."
            ),
        }));
        Err(said.join("\n"))
    }

    /// Checks every document when the program starts and once a day (docs/base-de-dados.md), and forgets
    /// what is too old or was left behind. Never ends. A company with a document that was changed stops, and
    /// that is in the database: the log only helps to find it sooner.
    pub async fn watch(&self, rhythm: Rhythm) {
        loop {
            let is_whole = self.check_all(rhythm.pulse).await;
            sleep(if is_whole { rhythm.day } else { rhythm.soon }).await;
            // The program before this one could still be running when this one started.
            exports::delete_left_over(&self.temporary);
        }
    }

    /// Whether everything got to the end. How long that takes depends on how many documents there are, so
    /// it has no time limit: it only gives up if Postgres is gone.
    pub async fn check_all(&self, pulse: Duration) -> bool {
        let has_forgotten = self.forget().await;
        select! {
            is_whole = self.check_documents() => is_whole && has_forgotten,
            () = self.gone(pulse) => {
                log::note("Postgres is gone, and the documents weren't checked");
                false
            }
        }
    }

    /// Ends if nobody finds the connection that is checking, three times in a row. When a machine
    /// disappears, or starts again, whoever waits for its answer never hears about it.
    async fn gone(&self, pulse: Duration) {
        let mut missed = 0;
        while missed < 3 {
            sleep(pulse).await;
            let is_there = timeout(pulse.min(WAIT_FOR_CONNECTION), self.is_there()).await;
            missed = match is_there {
                Ok(Ok(true)) => 0,
                _ => missed + 1,
            };
        }
    }

    async fn is_there(&self) -> Result<bool, Error> {
        let mut connection = PgConnection::connect_with(&self.pulse).await?;
        let is_there = sqlx::query_scalar(
            "select exists (
                 select from pg_stat_activity
                 where usename = current_user and pid <> pg_backend_pid() and state <> 'idle'
             )",
        );
        let is_there = is_there.fetch_one(&mut connection).await?;
        connection.close().await?;
        Ok(is_there)
    }

    async fn forget(&self) -> bool {
        // It's what one day left, and not everything there is.
        let forgotten = timeout(Limits::default().longest, self.access.forget_old()).await;
        let cause = match forgotten {
            Ok(Ok(())) => return true,
            Ok(Err(error)) => cause(&error),
            Err(_) => "it took too long".into(),
        };
        log::note_why("the old sessions weren't deleted", &cause);
        false
    }

    async fn check_documents(&self) -> bool {
        let mut is_whole = true;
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
        self.say_unproved_keys().await;
        is_whole
    }

    /// The program works, but whoever tries to issue with one of these can't.
    async fn say_unproved_keys(&self) {
        match self.checker.unproved_keys().await {
            Ok(versions) => versions.into_iter().for_each(log::unproved_key),
            Err(error) => log::note_why("the keys weren't read", &Cause::from(&error)),
        }
    }

    pub async fn close(&self) {
        self.access.close().await;
        self.checker.close().await;
    }
}

/// The account that owns the tables, for the commands of whoever installs the program.
pub(crate) async fn owner(database: &Database) -> Result<PgConnection, String> {
    let mut owner = connect(database, OWNER, Patience::Little).await?;
    are_ready(&mut owner, OWNER).await?;
    Ok(owner)
}

pub(crate) fn refused_owner(error: &Error) -> String {
    refused(error, OWNER)
}

/// Creates or updates the tables, with the account that owns them.
pub(crate) async fn update(database: &Database) -> Result<(), String> {
    let mut owner = connect(database, OWNER, Patience::Little).await?;
    check_encoding(&mut owner, OWNER).await?;
    migrate(&mut owner).await.map_err(|error| {
        if let MigrateError::ExecuteMigration(why, _) = &error {
            let rule = why.as_database_error().and_then(|it| it.constraint());
            if rule == Some("only_one_company") {
                return "Esta base de dados tem mais do que uma empresa, e agora cada uma precisa da sua. Nada se \
                        apagou, mas esta versão não a consegue usar. Como os dados são inventados, mude-lhe o \
                        nome, como administrador, para um que não comece igual aos outros, como em alter \
                        database open_fatura rename to antiga. Depois crie cada empresa outra vez, com \
                        open-fatura create-company."
                    .into();
            }
            if rule == Some("receipts_are_signed") {
                return "Esta base de dados tem recibos de antes de serem assinados, e um recibo emitido não se \
                        altera. Nada se apagou, mas esta versão não a consegue usar. Como os dados são \
                        inventados, mude-lhe o nome, como administrador, para um que não comece igual aos \
                        outros, como em alter database open_fatura rename to antiga. Depois crie a empresa \
                        outra vez, com open-fatura create-company."
                    .into();
            }
        }
        // What a migration says is written in it, and nobody is using the program yet.
        format!("Não foi possível atualizar a base de dados: {error}")
    })
}

fn options(database: &Database, account: &str) -> Result<PgConnectOptions, String> {
    // The password comes from the password file of Postgres, which has one for each account.
    let options = PgConnectOptions::from_str(&database.address_for(account));
    let options = options.map_err(|_| Database::WRONG.to_string())?;
    // If this machine disappears, Postgres ends what it was doing after a minute and a half, instead of two
    // hours, and gives back what it had locked.
    let options = options.options([
        ("tcp_keepalives_idle", "60"),
        ("tcp_keepalives_interval", "10"),
        ("tcp_keepalives_count", "3"),
    ]);
    let options = match database.name() {
        COMMON => options.options([("search_path", "pg_catalog")]),
        _ => options,
    };
    Ok(options.application_name("open-fatura"))
}

/// How long to wait for Postgres.
#[derive(Clone, Copy)]
pub(crate) enum Patience {
    /// Someone is looking, and has to know what is wrong.
    Little,
    /// The machine can be still starting, and nobody would start the program again.
    Forever,
}

/// Without the address, which can have more than it should.
const NOBODY_THERE: &str = "Nada responde no endereço em OPEN_FATURA_DATABASE. Confirme se o Postgres está a \
    correr, e se a máquina e a porta são as dele.";

const NOT_READY: &str =
    "Ele responde, mas não aceita ligações. Pode estar a arrancar, a parar ou cheio.";

pub(crate) async fn connect(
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
        let reason = match error {
            Error::Database(_) => NOT_READY,
            _ => NOBODY_THERE,
        };
        if matches!(patience, Patience::Little) && started.elapsed() > LITTLE {
            return Err(reason.into());
        }
        if said.is_none_or(|said| said.elapsed() > SAY_AGAIN) {
            said = Some(Instant::now());
            log::waiting(reason);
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

/// Only in UTF-8 can Postgres look for a name without its accents.
async fn check_encoding(connection: &mut PgConnection, account: &str) -> Result<(), String> {
    let encoding: Result<String, _> = sqlx::query_scalar("show server_encoding")
        .fetch_one(connection)
        .await;
    match encoding.map_err(|error| refused(&error, account))?.as_str() {
        "UTF8" => Ok(()),
        _ => Err(format!(
            "A base de dados tem de estar em UTF-8, e esta não está. Crie outra, com: \
             createdb -E UTF8 -T template0 -O {OWNER} <nome da base em OPEN_FATURA_DATABASE>"
        )),
    }
}

/// Whether the tables are the ones of this version.
async fn ready(database: &Database) -> Result<(), String> {
    let mut app = connect(database, APP, Patience::Forever).await?;
    are_ready(&mut app, APP).await
}

/// The account that reads which keys there are.
pub(crate) async fn for_checks(database: &Database) -> Result<PgConnection, String> {
    let mut checks = connect(database, CHECKS, Patience::Little).await?;
    are_ready(&mut checks, CHECKS).await?;
    Ok(checks)
}

async fn are_ready(connection: &mut PgConnection, account: &str) -> Result<(), String> {
    check_encoding(connection, account).await?;
    let are_ready = is_migrated(connection).await;
    if are_ready.map_err(|error| refused(&error, account))? {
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
        // The pool also asks, but waits for ever. After something was given up because the machine is gone,
        // its place in the pool would never come back.
        .after_release(|connection, _| {
            Box::pin(async move {
                match timeout(WAIT_FOR_CONNECTION, connection.ping()).await {
                    Ok(Ok(())) => Ok(true),
                    // With an error, the pool forgets it without saying goodbye.
                    _ => Err(Error::PoolTimedOut),
                }
            })
        })
        .connect_lazy_with(options(database, account)?))
}

pub(crate) const SETUP: &str = "psql -d postgres -f servidor/setup.sql";

/// What to do about it.
pub(crate) fn refused(error: &Error, account: &str) -> String {
    let code = error.as_database_error().and_then(|error| error.code());
    match (error, code.as_deref()) {
        // The library refuses an account that gets around the protections.
        (Error::Configuration(_), _) => format!(
            "A conta {account} tem privilégios a mais, e contornava as proteções da base de dados. Tire-lhe \
             os que não vêm do servidor/setup.sql."
        ),
        (_, Some("28000" | "28P01")) => format!(
            "O Postgres não deixou entrar a conta {account}. Veja por esta ordem:\n  \
             - A conta existe? Cria-se como administrador, com: {SETUP}\n  \
             - Já lhe escolheu uma palavra-passe? Se não, abra o psql como administrador e escreva: \
             \\password {account}\n  \
             - A mesma palavra-passe está no ficheiro de palavras-passe do Postgres (PGPASSFILE), numa linha \
             com esta conta, com a máquina e a porta de OPEN_FATURA_DATABASE, e com * no lugar da base de \
             dados? Só o dono o pode ler: chmod 600.\n  \
             - Está a ligar por um socket? O Postgres pode não aceitar aí palavras-passe. Use \
             postgres://localhost/open_fatura"
        ),
        (_, Some("3D000")) => {
            "Essa base de dados não existe. A de cada empresa cria-se com: open-fatura create-company".into()
        }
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
        if let Some(version) = name.strip_suffix(TO_CONFIRM) {
            // Changing its name would put it in the place of one that is already right.
            if folder.join(format!("{version}.txt")).exists() {
                return Err(format!(
                    "Em OPEN_FATURA_KEYS já está {version}.txt. Tire de lá {name}, que veio da base de dados e \
                     ninguém confirmou."
                ));
            }
            return Err(format!(
                "{name}, em OPEN_FATURA_KEYS, veio da base de dados e ninguém a confirmou. É preciso compará-la \
                 com a chave privada, porque quem altere a base de dados também pode trocar lá a chave. Se for a \
                 certa, troque-lhe {TO_CONFIRM} por .txt no nome. {NOTHING_TO_COMPARE}"
            ));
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
                    programa de assinatura, com o nome 1.txt. Se já emitiu documentos e perdeu a pasta, \
                    corra: open-fatura recover-keys"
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
        Err("OPEN_FATURA_PRINTING não é um programa. É o caminho do que faz os PDF.".into())
    }
}
