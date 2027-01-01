// SPDX-License-Identifier: AGPL-3.0-or-later
//! What the requests use, and what runs without anyone asking. The reasons why the program doesn't start
//! are in Portuguese, with what to do. Nothing that Postgres says goes in them.

use crate::answer::{Failure, busy};
use crate::companies::{Said, Wrong};
use crate::config::{Database, Outside};
use crate::databases::is_one_of_ours;
use crate::keys::{NOTHING_TO_COMPARE, TO_CONFIRM};
use crate::log::{self, Cause};
use crate::people::cause;
use crate::producer;
use crate::serve::Limits;
use open_fatura_motor::{PublicKey, SignatureError};
use open_fatura_servidor::{
    Access, CheckError, Checker, CompanyPeople, Description, IssueError, Issuer, Keys, Passwords,
    PrintingProgram, Producer, ProvedStatement, ReopenError, Reopened, SecondCopy, SessionLimits,
    SigningProgram, WrongKey, finds_mistakes, has_signed, is_migrated, is_newer, migrate,
    migrate_copy, registered_keys, restorations, second_copy,
};
use open_fatura_servidor_contract::Code;
use sqlx::migrate::MigrateError;
use sqlx::postgres::{PgConnectOptions, PgConnection, PgPool, PgPoolOptions};
use sqlx::{Connection, Error};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::{Arc, Once};
use std::time::{Duration, Instant};
use tokio::select;
use tokio::sync::{Semaphore, SemaphorePermit};
use tokio::time::{sleep, timeout};
use uuid::Uuid;

/// The accounts that `servidor/setup.sql` makes.
pub(crate) const OWNER: &str = "open_fatura_owner";
/// The database that every server of Postgres has. We only ask there which others exist. Other people can use it
/// too, so nothing of theirs is looked for.
pub(crate) const COMMON: &str = "postgres";
pub(crate) const APP: &str = "open_fatura_app";
pub(crate) const CHECKS: &str = "open_fatura_checks";

/// Of each company that is open, and `companies.rs` says how many can be.
pub(crate) const CONNECTIONS: u32 = 4;
/// The daily check reads one company at a time, with one for the documents and one for the old sessions.
const CONNECTIONS_TO_CHECK: u32 = 1;
/// Then nobody is using that company.
const IDLE: Duration = Duration::from_secs(60);
/// How long a request waits for a connection. With Postgres down, all of them wait this long.
const WAIT_FOR_CONNECTION: Duration = Duration::from_secs(5);
/// After a glance is given up, how long until its connection is closed here.
const GLANCE_ENDS: Duration = Duration::from_millis(500);
/// And until Postgres also closed it, a second after that.
pub(crate) const GLANCE_IS_GONE: Duration = Duration::from_secs(2);
pub(crate) const TOO_SLOW: &str =
    "Ela demora demasiado a responder. O programa volta a tentar sozinho.";
/// What it takes to see whether a database can be used. Nobody waits for it in a request.
const CHECK_TAKES: Duration = Duration::from_secs(30);
const BETWEEN_ATTEMPTS: Duration = Duration::from_secs(1);
/// How long something that is being saved waits for another machine that isn't there.
const WAIT_FOR_COPY: Duration = Duration::from_secs(10);
pub(crate) const LITTLE: Duration = Duration::from_secs(10);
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
    /// How long the check waits for something that is locked.
    pub lock: Duration,
    /// How often to look for companies that weren't there before.
    pub look: Duration,
}

impl Default for Rhythm {
    fn default() -> Self {
        Self {
            day: DAY,
            soon: SOON,
            pulse: Duration::from_secs(60),
            lock: Duration::from_secs(60),
            look: Duration::from_secs(60),
        }
    }
}

/// What doesn't change from company to company.
pub(crate) struct Common {
    keys: Keys,
    /// It only runs some at a time, in all the companies together.
    printing: Arc<PrintingProgram>,
    signing: SigningProgram,
    producer: Producer,
    /// Where a file waits until it leaves.
    temporary: PathBuf,
    /// Each version, as the databases keep it.
    known: BTreeMap<u32, Vec<u8>>,
    pub passwords: Passwords,
}

impl Common {
    pub fn temporary(&self) -> &Path {
        &self.temporary
    }

    pub fn new(outside: &Outside, producer: Producer) -> Result<Self, String> {
        let keys = read_keys(&outside.keys)?;
        let known = keys
            .iter()
            .map(|(version, key)| Ok((version, key.to_der()?)));
        let known: Result<_, SignatureError> = known.collect();
        Ok(Self {
            known: known.map_err(|_| "Uma das chaves em OPEN_FATURA_KEYS não se consegue ler.")?,
            keys,
            printing: Arc::new(printing_program(&outside.printing)?),
            signing: SigningProgram::new(&outside.signing),
            producer,
            temporary: outside.temporary.clone(),
            passwords: Passwords::default(),
        })
    }

    /// Whether the program can work with this database, for one that nobody checked since the program started. Then
    /// what it says about itself, also if the program can't work with it. Each half has a limit of time, or one
    /// database would keep the program from seeing the others.
    pub async fn check(
        &self,
        place: &Database,
        patience: Patience,
    ) -> (Result<(), Wrong>, Option<Said>) {
        // The program waits for Postgres when it starts, but not for ever for one of the databases.
        let patience = match patience {
            Patience::Forever => Patience::Little,
            patience => patience,
        };
        let works = timeout(CHECK_TAKES, self.try_out(place, patience)).await;
        let works = works.unwrap_or_else(|_| Err(TOO_SLOW.into()));
        let works = works.map_err(|reason| Wrong {
            passes: [NOBODY_THERE, TOO_SLOW].contains(&&*reason) || reason.starts_with(NOT_READY),
            reason,
        });
        (works, self.said(place).await)
    }

    async fn try_out(&self, place: &Database, patience: Patience) -> Result<(), String> {
        let mut app = connect(place, APP, patience).await?;
        are_ready(&mut app, APP).await?;
        say_what_is_missing(&mut app, place).await;
        let _ = app.close().await;
        Services::open(self, place).await?.close().await;
        let check = Check::open(self, place, CHECK_TAKES).await?;
        let works = check.keys_and_producer(self).await;
        check.close().await;
        works
    }

    /// Whose this database is, and which keys it knows. An old one only has the first of these functions.
    pub async fn said(&self, place: &Database) -> Option<Said> {
        let asking = async {
            let mut checks = connect(place, CHECKS, Patience::None).await.ok()?;
            let companies = sqlx::query_as("select id, nif from company_here()");
            let companies = match companies.fetch_all(&mut checks).await {
                Ok(companies) => companies,
                Err(_) => sqlx::query_as("select id, null::text from companies_to_check() as id")
                    .fetch_all(&mut checks)
                    .await
                    .ok()?,
            };
            let companies: Vec<(Uuid, Option<String>)> = companies;
            let keys = registered_keys(&mut checks).await.unwrap_or_default();
            let keys = keys.into_iter();
            let keys: BTreeMap<u32, Vec<u8>> = keys
                .filter_map(|(version, key)| Some((version, key?)))
                .collect();
            let mut denies = BTreeSet::new();
            for (version, key) in &keys {
                if self.known.get(version).is_none_or(|ours| ours == key) {
                    continue;
                }
                for (company, _) in &companies {
                    let signed = has_signed(&mut checks, *company, *version, key).await;
                    if signed.unwrap_or(false) {
                        denies.insert(*version);
                    }
                }
            }
            let mut times = 0;
            for (company, _) in &companies {
                times = times.max(restorations(&mut checks, *company).await.unwrap_or(0));
            }
            let _ = checks.close().await;
            Some(Said {
                companies,
                keys,
                denies,
                restored: times,
            })
        };
        timeout(CHECK_TAKES, asking).await.ok()?
    }

    /// The versions of our keys that this company also has.
    pub fn proved_by(&self, said: Option<&Said>) -> BTreeSet<u32> {
        let ours = self.known.iter();
        let ours =
            ours.filter(|(version, key)| said.is_some_and(|it| it.keys.get(version) == Some(key)));
        ours.map(|(version, _)| *version).collect()
    }

    /// The versions of our keys that this company can still use for the first time. After a newer one, nobody goes
    /// back.
    pub fn unproved_by(&self, said: Option<&Said>) -> BTreeSet<u32> {
        let last = said.and_then(|it| it.keys.keys().next_back().copied());
        let knows = |version: &&u32| last.is_some_and(|last| **version <= last);
        self.known.keys().filter(|it| !knows(it)).copied().collect()
    }
}

/// Whether Postgres takes connections, in the database that isn't of any company.
pub(crate) async fn connect_to_all(prefix: &Database) -> bool {
    match connect(&prefix.named(COMMON), CHECKS, Patience::None).await {
        Ok(connection) => connection.close().await.is_ok(),
        Err(_) => false,
    }
}

/// What the requests of a company use.
pub(crate) struct Services {
    pub access: Access,
    /// All the connections but one, or whoever saves could leave none to whoever only looks.
    writing: Semaphore,
    pub issuer: Issuer,
    pub printing: Arc<PrintingProgram>,
    pub temporary: PathBuf,
}

impl Services {
    pub async fn open(common: &Common, place: &Database) -> Result<Self, String> {
        let app = pool(place, APP, CONNECTIONS)?;
        let access = Access::new(app.clone(), SessionLimits::default()).await;
        let access = access.map_err(|error| refused(&error, APP))?;
        let signer = common.signing.clone();
        let issuer = Issuer::new(app, common.keys.clone(), signer, common.producer.clone()).await;
        Ok(Self {
            access: access.sharing(&common.passwords),
            writing: Semaphore::new(CONNECTIONS as usize - 1),
            issuer: issuer.map_err(|error| refused(&error, APP))?,
            printing: Arc::clone(&common.printing),
            temporary: common.temporary.clone(),
        })
    }

    pub async fn close(&self) {
        self.access.close().await;
    }

    /// Whether what is saved waits for another machine, or a refusal if that one isn't there.
    async fn waits_for_a_copy(&self) -> Result<bool, Failure> {
        match self.access.second_copy().await {
            Ok(SecondCopy::There) => Ok(true),
            Ok(SecondCopy::Stopped) => Err(Failure::from(Code::SecondCopyStopped)
                .because("Postgres waits for another machine, and it isn't there")),
            // If nobody can tell, saving finds out.
            Ok(SecondCopy::NotNeeded) | Err(_) => Ok(false),
        }
    }

    async fn place_to_save(&self) -> Result<SemaphorePermit<'_>, Failure> {
        let place = timeout(WAIT_FOR_CONNECTION, self.writing.acquire()).await;
        let Ok(Ok(place)) = place else {
            return Err(busy().because("others are saving in this company"));
        };
        Ok(place)
    }

    /// For whoever knows better than `save` when it needs one: a message that left still has something to save, and printing
    /// needs none while it draws. Only when `save` would also ask for one.
    pub async fn keep_a_place(&self) -> Result<Option<SemaphorePermit<'_>>, Failure> {
        if self.waits_for_a_copy().await? {
            return self.place_to_save().await.map(Some);
        }
        Ok(None)
    }

    /// Does something that saves. If Postgres waits for another machine, and it stops, never for long: only some companies
    /// can be open, and the others need the place. Postgres still waits, and ends it when that machine comes back.
    ///
    /// Then what `holds` a connection until the end leaves one for whoever only looks. Printing holds none while it draws, so
    /// it asks for its own places (`keep_a_place`).
    pub async fn save<T>(
        &self,
        holds: bool,
        saving: impl Future<Output = Result<T, Failure>>,
    ) -> Result<T, Failure> {
        if !self.waits_for_a_copy().await? {
            return saving.await;
        }
        let _place = if holds {
            Some(self.place_to_save().await?)
        } else {
            None
        };
        let stopped = async {
            loop {
                sleep(WAIT_FOR_COPY).await;
                if matches!(self.access.second_copy().await, Ok(SecondCopy::Stopped)) {
                    break;
                }
            }
        };
        select! {
            biased;
            saved = saving => saved,
            // It can still be saved later, so nobody can say that it wasn't.
            () = stopped => Err(Failure::internal(
                "Postgres waits for another machine, which stopped, and may save it when that one comes back",
            )),
        }
    }
}

/// To ask one thing.
pub(crate) async fn glance(place: &Database) -> Result<Access, String> {
    let app = pool_with(options(place, APP)?, 1, GLANCE_ENDS);
    let access = Access::new(app, SessionLimits::default()).await;
    access.map_err(|error| refused(&error, APP))
}

/// What looks at the documents of a company, when the program starts and once a day.
pub(crate) struct Check {
    access: Access,
    checker: Checker,
    /// To see if Postgres is still there, without the connection that is checking.
    pulse: PgConnectOptions,
}

/// How a check ended.
#[derive(Default)]
pub(crate) struct Done {
    /// Whether everything got to the end.
    pub is_whole: bool,
    /// How many were checked.
    pub companies: usize,
    /// Why nobody can use the company any more.
    pub wrong: Option<String>,
}

pub(crate) const NEWER: &str = "Este programa é mais antigo do que a base de dados: alguém já a atualizou. Nada se perdeu, e \
                     nenhuma empresa ficou parada por isto. Instale a versão que a atualizou, ou uma mais recente, \
                     e a empresa volta a abrir.";
const RESTORED: &str = "Foi reposta de uma cópia, e não sabe o que se emitiu depois dela. Enquanto não a puser a uso, não \
                        emite nada, para nenhum número se repetir. Corra: open-fatura use-restored-copy";
/// Its people only find it by what the program already knew, because the database doesn't say whose it is.
const LOST_COMPANY: &str = "Tem documentos, mas falta a empresa deles. Não apague nada, guarde uma cópia dela \
                            como está e avise quem produz o programa.";

impl Check {
    /// `lock` is how long it waits for something that someone else locked. Then the next company has its turn.
    pub async fn open(common: &Common, place: &Database, lock: Duration) -> Result<Self, String> {
        let limit = [("lock_timeout", format!("{}ms", lock.as_millis()))];
        let app = pool_with(
            options(place, APP)?.options(limit.clone()),
            CONNECTIONS_TO_CHECK,
            WAIT_FOR_CONNECTION,
        );
        let access = Access::new(app, SessionLimits::default()).await;
        let checks = pool_with(
            options(place, CHECKS)?.options(limit),
            CONNECTIONS_TO_CHECK,
            WAIT_FOR_CONNECTION,
        );
        let checker = Checker::new(checks, common.keys.clone()).await;
        Ok(Self {
            access: access.map_err(|error| refused(&error, APP))?,
            checker: checker.map_err(|error| refused(&error, CHECKS))?,
            pulse: options(place, CHECKS)?,
        })
    }

    async fn keys_and_producer(&self, common: &Common) -> Result<(), String> {
        self.check_company_and_keys().await?;
        made_by(&self.checker, &common.producer, &common.keys).await
    }

    async fn check_company_and_keys(&self) -> Result<(), String> {
        let wrong = what_is_wrong(&self.checker, false).await;
        if let Some(reason) = wrong.map_err(|error| refused(&error, CHECKS))? {
            return Err(reason);
        }
        self.say_unproved_keys().await;
        Ok(())
    }

    /// Whether everything got to the end, and how many companies were checked. How long that takes depends on how many documents there are, so
    /// it has no time limit: it only gives up if Postgres is gone.
    pub async fn check_all(&self, pulse: Duration) -> Done {
        let has_forgotten = self.forget().await;
        let mut done = select! {
            done = self.check_everything() => done,
            () = self.gone(pulse) => {
                log::note("Postgres is gone, and the documents weren't checked");
                Done::default()
            }
        };
        done.is_whole &= has_forgotten;
        done
    }

    async fn check_everything(&self) -> Done {
        let (mut is_whole, companies) = self.check_documents().await;
        // The database can know more than when the company opened.
        let wrong = what_is_wrong(&self.checker, false)
            .await
            .unwrap_or_else(|error| {
                log::note_why("the keys weren't compared", &Cause::from(&error));
                is_whole = false;
                None
            });
        if wrong.is_none() {
            self.say_unproved_keys().await;
        }
        Done {
            is_whole,
            companies,
            wrong,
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
                 where usename = current_user and datname = current_database()
                     and pid <> pg_backend_pid() and state <> 'idle'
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

    async fn check_documents(&self) -> (bool, usize) {
        let mut is_whole = true;
        let companies = match self.checker.verify_all().await {
            Ok(companies) => companies,
            Err(CheckError::Database(error)) => {
                log::note_why("the documents weren't checked", &Cause::from(&error));
                return (false, 0);
            }
            // `what_is_wrong` says it.
            Err(CheckError::NoCompany) => return (true, 0),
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
                // What is wrong with the company says it.
                Err(IssueError::NewerDatabase) => log::not_checked(
                    company.company,
                    &"the tables are of a newer version of the program".into(),
                ),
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
        (is_whole, checked)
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

/// Before whatever saves something without a person of a company. If nobody can tell, saving finds out.
pub(crate) async fn has_copy(owner: &mut PgConnection) -> Result<(), String> {
    match second_copy(owner).await {
        Ok(SecondCopy::Stopped) => Err("A cópia noutra máquina parou, e o Postgres não grava nada sem ela. Ligue-a, ou veja em \
             docs/servidor-http.md como gravar sem ela."
            .into()),
        _ => Ok(()),
    }
}

/// Which database of this installation a command of ours is waiting in, and for which process of Postgres. Someone else holds
/// what it needs. The account of the tables only sees its own commands, and who they wait for. The commands of other
/// installations in the same server use the same account.
async fn waits_for(owner: &mut PgConnection, database: &Database) -> Option<(String, i32)> {
    let waiting = "select a.datname, b.pid
        from pg_stat_activity a cross join unnest(pg_blocking_pids(a.pid)) b(pid)
        where a.usename = current_user and a.datname is not null order by 1, 2";
    let waiting: Vec<(String, i32)> = sqlx::query_as(waiting).fetch_all(owner).await.ok()?;
    let mut waiting = waiting.into_iter();
    waiting.find(|(name, _)| is_one_of_ours(database, &database.named(name)))
}

/// How to see who holds something in a database, and what to do about each one. The program can be in the middle of an update,
/// so nobody is told to end its connection.
fn who_it_is(name: &str, which: &str, process: &str) -> String {
    format!(
        "Como administrador do Postgres, veja quem é e desde quando:\n  \
         psql -d {name} -c \"select pid, application_name, backend_start, state from pg_stat_activity where {which}\"\n\
         Se for open-fatura, nunca acabe com a ligação: se for outro comando a trabalhar, espere que acabe, e se for o \
         serve, que ficou por parar, pare o programa. Se for uma cópia de segurança a correr, como o pg_dump, espere que \
         acabe. Se for uma ligação esquecida, como um psql, feche-a, ou acabe só com essa: \
         select pg_terminate_backend({process})."
    )
}

/// Does something for whoever installs the program, and says it if it waits for someone, or if the other machine stops half
/// way: Postgres waits too, and they would see nothing.
pub(crate) async fn tell_if_stuck<T>(
    database: &Database,
    every: Duration,
    doing: impl Future<Output = T>,
    tell: impl Fn(&str),
) -> T {
    let watching = async {
        let mut said = None;
        loop {
            sleep(every).await;
            let Ok(mut owner) = owner_of_any(&database.named(COMMON)).await else {
                continue;
            };
            if has_copy(&mut owner).await.is_err() {
                break;
            }
            let waiting = waits_for(&mut owner, database).await;
            if let Some((name, process)) = waiting.filter(|it| said.as_ref() != Some(it)) {
                tell(&format!(
                    "À espera de outra ligação à base de dados {name}. Quando ela acabar, este comando continua sozinho. {}",
                    who_it_is(&name, &format!("pid = {process}"), &process.to_string())
                ));
                said = Some((name, process));
            }
        }
        tell(
            "A cópia noutra máquina parou, e o Postgres está à espera dela. Ligue-a, e este comando continua sozinho. \
             Não o interrompa: o que já mandou gravar pode ficar feito.",
        );
        std::future::pending::<()>().await;
    };
    select! {
        biased;
        done = doing => done,
        () = watching => unreachable!("it never ends"),
    }
}

/// Creates or updates the tables, with the account that owns them. Gives whether they already were of this version.
pub(crate) async fn update(database: &Database) -> Result<bool, String> {
    let mut owner = connect(database, OWNER, Patience::Little).await?;
    has_copy(&mut owner).await?;
    check_encoding(&mut owner, OWNER).await?;
    let already = is_migrated(&mut owner).await;
    let already = already.map_err(|error| refused(&error, OWNER))?;
    not_updated(migrate(&mut owner).await)?;
    say_what_is_missing(&mut owner, database).await;
    Ok(already)
}

/// Without asking if the tables are of this version: a copy can be older.
pub(crate) async fn owner_of_any(database: &Database) -> Result<PgConnection, String> {
    connect(database, OWNER, Patience::Little).await
}

/// The same, for a copy that is being put back.
pub(crate) async fn update_copy(copy: &Database) -> Result<(), String> {
    let mut owner = connect(copy, OWNER, Patience::Little).await?;
    let updated = update_copy_in(&mut owner, copy).await;
    updated.map_err(|error| match error {
        NotUpdated::Migration(_, _, reason) | NotUpdated::Other(reason) => reason,
    })?;
    // Only here. Whoever tries a version would be told to update, and that would be the real ones.
    say_what_is_missing(&mut owner, copy).await;
    Ok(())
}

/// Why the tables weren't updated.
pub(crate) enum NotUpdated {
    /// This migration doesn't work with what is there, with the code of Postgres and what to say.
    Migration(i64, String, String),
    /// Nobody knows yet if it does, because of something around it.
    Other(String),
}

/// With the connection of whoever already looked at what is there.
pub(crate) async fn update_copy_in(
    owner: &mut PgConnection,
    copy: &Database,
) -> Result<(), NotUpdated> {
    let encoding = check_encoding(owner, OWNER).await;
    encoding.map_err(NotUpdated::Other)?;
    // Nobody works in a copy before this, so whoever holds a table forgot that they are there, and could be there for days.
    let set = sqlx::query("set lock_timeout = '5s'").execute(&mut *owner);
    set.await
        .map_err(|error| NotUpdated::Other(refused(&error, OWNER)))?;
    let result = migrate_copy(owner).await;
    if let Err(MigrateError::Execute(why) | MigrateError::ExecuteMigration(why, _)) = &result
        && why.as_database_error().and_then(|it| it.code()).as_deref() == Some("55P03")
    {
        let name = copy.name();
        return Err(NotUpdated::Other(format!(
            "Não se perdeu nada. Há alguém ligado à cópia {name}, que não deixa mudar uma tabela. {}\n\
             Depois corra este comando outra vez.",
            who_it_is(
                name,
                &format!("datname = '{name}' and pid <> pg_backend_pid()"),
                "<pid>"
            )
        )));
    }
    let of_the_migration = match &result {
        Err(MigrateError::ExecuteMigration(Error::Database(error), number)) => {
            // No room, no memory, someone who stopped Postgres, or a machine that is gone.
            let code = error.code().unwrap_or_default();
            let is_around = ["53", "57", "58", "08"];
            let is_around = is_around.iter().any(|it| code.starts_with(it));
            (!is_around).then(|| (*number, code.into_owned()))
        }
        _ => None,
    };
    not_updated(result).map_err(|reason| match of_the_migration {
        Some((number, code)) => NotUpdated::Migration(number, code, reason),
        None => NotUpdated::Other(reason),
    })
}

/// Whether every document of a copy is as it was issued. What puts it back goes on after an error, and can leave half
/// of it out.
pub(crate) async fn check_whole(copy: &Database, keys: &Path, company: Uuid) -> Result<(), String> {
    let problems = problems_in(copy, keys, company).await?;
    if problems.is_empty() {
        return Ok(());
    }
    Err(format!(
        "A cópia não está inteira, ou alguém a alterou:\n  {}\nReponha outra, noutra base de dados, e veja se o \
         pg_restore disse algum erro.",
        problems.join("\n  ")
    ))
}

/// With a wrong key nothing can be issued, and no document can be shown. Gives the reason, if there is one.
async fn wrong_keys(checker: &Checker) -> Result<Option<String>, Error> {
    let wrong = checker.wrong_keys().await?;
    if wrong.is_empty() {
        return Ok(None);
    }
    let mut said = vec![
        "As chaves públicas em OPEN_FATURA_KEYS não estão certas para esta empresa. Ela não abre, mas não ficou \
         marcada como parada."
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
    said.push("Depois de mexer nas chaves, reinicie o programa: só as lê ao arrancar.".into());
    Ok(Some(said.join("\n")))
}

/// Why nobody can use this company, if there is a reason. It's the same when it opens and when its documents
/// are checked. `is_a_copy` is for whoever already knows that it is, and asks about everything else.
async fn what_is_wrong(checker: &Checker, is_a_copy: bool) -> Result<Option<String>, Error> {
    // First, because this version may not understand the rest.
    if checker.is_newer().await? {
        return Ok(Some(NEWER.into()));
    }
    if checker.has_lost_its_company().await? {
        return Ok(Some(LOST_COMPANY.into()));
    }
    // After `pg_upgrade` this also writes down where it starts again, or the next copy could look right.
    if !is_a_copy && !checker.knows_its_database().await? {
        return Ok(Some(RESTORED.into()));
    }
    wrong_keys(checker).await
}

/// Whether the documents that are there can be of this version, with these keys.
async fn made_by(checker: &Checker, producer: &Producer, keys: &Keys) -> Result<(), String> {
    let before = checker.producers().await;
    let before = before.map_err(|error| refused(&error, CHECKS))?;
    producer::check(&before, producer, keys)
}

/// The same as [`refused`], for a copy. To update is the last thing to do then: whoever obeyed would update the real ones.
pub(crate) fn refused_in_copy(error: &Error, account: &str) -> String {
    match code_of(error).as_deref() {
        Some("42501") => format!(
            "A conta {account} não tem os direitos de que precisa nesta cópia. Reponha-a outra vez, sem --no-privileges nem \
             --no-owner: veja docs/servidor-http.md."
        ),
        _ => refused(error, account),
    }
}

const OTHER_BUILD: &str = "Os documentos são de um produtor fictício e esta compilação não, ou ao contrário. Compile esta versão como a \
                           que tem instalada: se foi com --features example-producer, para emitir faturas de formação, esta também.";

/// Why `serve` wouldn't open this copy once it was in use. It asks what [`Check::keys_and_producer`] asks.
pub(crate) async fn would_open(
    copy: &Database,
    keys: &Path,
    producer: &Producer,
) -> Result<(), String> {
    let pool = pool_with(
        options(copy, CHECKS)?,
        CONNECTIONS_TO_CHECK,
        WAIT_FOR_CONNECTION,
    );
    let failed = |error| refused_in_copy(&error, CHECKS);
    let keys = read_keys(keys)?;
    let checker = Checker::new(pool, keys.clone()).await.map_err(failed)?;
    let asking = async {
        match what_is_wrong(&checker, true).await.map_err(failed)? {
            Some(reason) => Err(reason),
            None => {
                // `serve` tells to begin somewhere else, and here it's only the wrong build.
                let before = checker.producers().await.map_err(failed)?;
                if producer::is_of_another_kind(&before, producer) {
                    return Err(OTHER_BUILD.into());
                }
                producer::check(&before, producer, &keys)
            }
        }
    };
    let result = asking.await;
    checker.close().await;
    result
}

/// What this version would stop the company for. Nothing is written there.
pub(crate) async fn problems_in(
    copy: &Database,
    keys: &Path,
    company: Uuid,
) -> Result<Vec<String>, String> {
    let options = options(copy, CHECKS)?;
    let pool = pool_with(options, CONNECTIONS_TO_CHECK, WAIT_FOR_CONNECTION);
    let failed = |error| refused_in_copy(&error, CHECKS);
    let checker = Checker::new(pool, read_keys(keys)?).await.map_err(failed)?;
    let result = checker.verify_copy(company).await;
    checker.close().await;
    match result {
        Ok(problems) => Ok(problems),
        Err(IssueError::UnknownKey(version)) => Err(format!(
            "Falta em OPEN_FATURA_KEYS a chave pública da versão {version}, ou não é a certa, e sem ela não se pode \
             conferir a cópia."
        )),
        Err(IssueError::Database(error)) => Err(refused_in_copy(&error, CHECKS)),
        Err(_) => Err("Não foi possível conferir a cópia.".into()),
    }
}

/// Checking 100,000 documents takes some seconds. After this, something is wrong, and the company is let go of.
const REOPENING_TAKES: Duration = Duration::from_secs(30 * 60);

/// The documents are checked by the account that always does it, and the rest is of `owner`.
pub(crate) async fn reopen(
    place: &Database,
    keys: &Path,
    owner: &mut PgConnection,
    proved: &ProvedStatement,
    company: &CompanyPeople,
    done_by: &str,
) -> Result<Result<Reopened, ReopenError>, String> {
    let pool = pool_with(
        options(place, CHECKS)?,
        CONNECTIONS_TO_CHECK,
        WAIT_FOR_CONNECTION,
    );
    let checker = Checker::new(pool, read_keys(keys)?).await;
    let checker = checker.map_err(|error| refused(&error, CHECKS))?;
    let company = (company.company, &*company.nif);
    let done =
        open_fatura_servidor::reopen(owner, &checker, proved, company, done_by, REOPENING_TAKES)
            .await;
    checker.close().await;
    Ok(done)
}

/// `None` if the company isn't stopped. It writes nothing.
pub(crate) async fn describe(
    place: &Database,
    keys: &Path,
    company: &CompanyPeople,
    tables: i64,
) -> Result<Option<Description>, String> {
    let pool = pool_with(
        options(place, CHECKS)?,
        CONNECTIONS_TO_CHECK,
        WAIT_FOR_CONNECTION,
    );
    let failed = |error| refused(&error, CHECKS);
    let checker = Checker::new(pool, read_keys(keys)?).await.map_err(failed)?;
    let described = checker
        .describe(company.company, &company.nif, tables)
        .await;
    checker.close().await;
    described.map_err(failed)
}

fn not_updated(result: Result<(), MigrateError>) -> Result<(), String> {
    result.map_err(|error| {
        // One that ran, and that this version doesn't have.
        if let MigrateError::VersionMissing(_) = &error {
            return NEWER.into();
        }
        if let MigrateError::ExecuteMigration(why, _) = &error {
            let rule = why.as_database_error().and_then(|it| it.constraint());
            if rule == Some("only_one_company") {
                return "Esta base de dados tem mais do que uma empresa, e agora cada uma precisa da sua. Nada se \
                        apagou, mas esta versão não a consegue usar. Como os dados são inventados, mude-lhe o \
                        nome, como administrador, para um que não comece igual aos outros, como em alter \
                        database <nome> rename to antiga. Depois crie cada empresa outra vez, com \
                        open-fatura create-company."
                    .into();
            }
            if rule == Some("receipts_are_signed") {
                return "Esta base de dados tem recibos de antes de serem assinados, e um recibo emitido não se \
                        altera. Nada se apagou, mas esta versão não a consegue usar. Como os dados são \
                        inventados, mude-lhe o nome, como administrador, para um que não comece igual aos \
                        outros, como em alter database <nome> rename to antiga. Depois crie a empresa \
                        outra vez, com open-fatura create-company."
                    .into();
            }
            if rule == Some("withholdings_have_a_document") {
                return "Esta base de dados tem recibos com retenção que não dizem de que fatura ela é, e um \
                        recibo emitido não se altera. Nada se apagou, mas esta versão não a consegue usar. Como \
                        os dados são inventados, mude-lhe o nome, como administrador, para um que não comece \
                        igual aos outros, como em alter database <nome> rename to antiga. Depois crie a \
                        empresa outra vez, com open-fatura create-company."
                    .into();
            }
        }
        // What a migration says is written in it, and nobody is using the program yet.
        format!("Não foi possível atualizar a base de dados: {error}")
    })
}

/// Everything else works without it, so it's only said, and once: it names the first database where it's missing.
async fn say_what_is_missing(connection: &mut PgConnection, database: &Database) {
    static SAID: Once = Once::new();
    if let Ok(false) = finds_mistakes(connection).await {
        SAID.call_once(|| log::mistakes_not_found(database.name()));
    }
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
        // The same for a request that we gave up. Behind something that is locked, it would keep its place until that
        // ends, and each new attempt would take one more.
        ("client_connection_check_interval", "1s"),
    ]);
    // Postgres looks in `pg_temp` first, unless it's written last.
    let looks_in = match database.name() {
        COMMON => "pg_catalog,pg_temp",
        _ => "public,pg_temp",
    };
    let options = options.options([("search_path", looks_in)]);
    Ok(options.application_name("open-fatura"))
}

/// How long to wait for Postgres.
#[derive(Clone, Copy)]
pub(crate) enum Patience {
    /// Someone else waits behind.
    None,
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

/// The code of an error, as Postgres writes them: five digits or capital letters. Something else that answers in its place can
/// send any text there, and then there is no code.
fn code_of(error: &Error) -> Option<String> {
    let code = error.as_database_error()?.code()?;
    let is_right = |byte: u8| byte.is_ascii_digit() || byte.is_ascii_uppercase();
    (code.len() == 5 && code.bytes().all(is_right)).then(|| code.into_owned())
}

/// With the code of the error, and where to read the rest: its text can have what is in the tables. By the time, because the
/// log of Postgres only has the code if someone asked for it.
fn not_ready(error: &Error) -> String {
    code_of(error).map_or_else(
        || NOT_READY.into(),
        |code| format!("{NOT_READY} Veja porquê nos registos do Postgres, a esta hora. O código do erro é {code}."),
    )
}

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
            Error::Database(_) => not_ready(&error),
            _ => NOBODY_THERE.into(),
        };
        let is_enough = match patience {
            Patience::None => true,
            Patience::Little => started.elapsed() > LITTLE,
            Patience::Forever => false,
        };
        if is_enough {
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
        let is_newer = is_newer(connection).await;
        return match is_newer.map_err(|error| refused(&error, account))? {
            true => Err(NEWER.into()),
            false => Ok(()),
        };
    }
    Err(
        "A base de dados não tem as tabelas desta versão. Faça uma cópia de segurança e corra: \
         open-fatura migrate"
            .into(),
    )
}

fn pool(database: &Database, account: &str, connections: u32) -> Result<PgPool, String> {
    let options = options(database, account)?;
    Ok(pool_with(options, connections, WAIT_FOR_CONNECTION))
}

/// `ends` is how long a connection that was given up can still take to answer, before it's closed.
fn pool_with(options: PgConnectOptions, connections: u32, ends: Duration) -> PgPool {
    PgPoolOptions::new()
        .max_connections(connections)
        .acquire_timeout(WAIT_FOR_CONNECTION)
        .idle_timeout(IDLE)
        // The pool also asks, but waits for ever. After something was given up because the machine is gone,
        // its place in the pool would never come back.
        .after_release(move |connection, _| {
            Box::pin(async move {
                match timeout(ends, connection.ping()).await {
                    Ok(Ok(())) => Ok(true),
                    // With an error, the pool forgets it without saying goodbye.
                    _ => Err(Error::PoolTimedOut),
                }
            })
        })
        .connect_lazy_with(options)
}

pub(crate) const SETUP: &str = "psql -d postgres -f servidor/setup.sql";

/// What to do about it.
pub(crate) fn refused(error: &Error, account: &str) -> String {
    match (error, code_of(error).as_deref()) {
        (error, _) if may_come_back(error) => not_ready(error),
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
        (_, Some(code)) => {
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
