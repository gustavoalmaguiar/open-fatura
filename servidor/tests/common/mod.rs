// SPDX-License-Identifier: AGPL-3.0-or-later
//! A Postgres server for each test, made on the spot. It needs the Postgres 18 programs in PATH.
// Each file of tests uses a different part of this.
#![allow(dead_code)]

pub mod made_up;
mod producer;

use open_fatura_motor::{Decimal, IssuedDocument, PublicKey, SeriesVerifier, parse_decimal};
use open_fatura_servidor::{
    CancelRequest, Cancellation, Checker, Code, CompanyDetails, Document,
    DocumentWarning as Warning, InvoiceAfter, IssueError, IssueRequest, IssuedReceipt, Issuer,
    Keys, Producer, Receipt, ReceiptError, ReceiptRequest, Session, SigningProgram, create_company,
};
use open_fatura_servidor_protocol::signing::{SignRequest, listen};
use open_fatura_testes::{Signer, key_to_keep, serve};
use sha2::{Digest, Sha256};
use sqlx::migrate::{Migration, MigrationType, Migrator};
use sqlx::postgres::{PgConnectOptions, PgConnection, PgPool, PgPoolOptions};
use sqlx::types::Json;
use sqlx::{AssertSqlSafe, Connection, Executor, Row, SqlSafeStr};
use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::fs;
use std::io::{self, Read, Write};
use std::os::unix::fs::DirBuilderExt;
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};
use tokio::task::JoinHandle;
use uuid::Uuid;

pub const ADMIN: &str = "postgres";
pub const OWNER: &str = "open_fatura_owner";
pub const APP: &str = "open_fatura_app";
pub const CHECKS: &str = "open_fatura_checks";

/// Postgres counts what a connection read some seconds later. After this, it's counted before the answer comes.
pub const TELL_WHAT_IT_READ: &str = "select pg_stat_force_next_flush()";

/// What a failed test also says when its Postgres ended without anyone asking, as when the computer has no room
/// for it. scripts/sabotage.py looks for this line, so the program can never write it.
const ENDED: &str = "the Postgres of this test ended by itself";

/// Stops and goes away at the end of the test.
pub struct Server {
    folder: PathBuf,
    process: Child,
    /// The test did it.
    was_stopped: bool,
}

impl Server {
    /// A server with the accounts and an empty database.
    pub async fn empty() -> Self {
        guard();
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        // Socket paths have to be short, about 100 characters.
        let folder = Path::new("/tmp").join(format!("ofs-{}-{number}", std::process::id()));
        // From a process that was killed and had the same number.
        let _ = fs::remove_dir_all(&folder);
        // Whoever gets to the socket can run programs as whoever runs the tests.
        fs::DirBuilder::new().mode(0o700).create(&folder).unwrap();
        make_apart(&folder);
        let made = Command::new("initdb")
            .args([
                "--no-sync",
                "--auth=trust",
                "--encoding=UTF8",
                "--no-locale",
            ])
            .arg(format!("--username={ADMIN}"))
            .arg("--pgdata")
            .arg(folder.join("data"))
            .stdout(Stdio::null())
            .status()
            .expect("the Postgres 18 programs must be in PATH");
        assert!(made.success());
        let server = Self {
            process: run(&folder).unwrap(),
            was_stopped: false,
            folder,
        };
        let mut admin = server.connect_to("postgres", ADMIN).await;
        let setup = sqlx::raw_sql(include_str!("../../setup.sql"));
        admin.execute(setup).await.unwrap();
        let database = format!("create database open_fatura owner {OWNER}");
        admin.execute(AssertSqlSafe(database)).await.unwrap();
        server
    }

    /// A server with the tables.
    pub async fn new() -> Self {
        let server = Self::empty().await;
        let mut owner = server.connect(OWNER).await;
        open_fatura_servidor::migrate(&mut owner).await.unwrap();
        server
    }

    /// Lets several companies into the same tables, as if the program had connected to the wrong database.
    /// Then only the rules by `company_id` keep them apart.
    pub async fn let_companies_share(&self) {
        let mut admin = self.connect(ADMIN).await;
        // The name stays, because the program looks for it to know that the tables are ready.
        // Only the first time, because the others may already be working.
        let index = "do $$ begin
            if (select indisunique from pg_index where indexrelid = 'only_one_company'::regclass) then
                drop index only_one_company;
                create index only_one_company on companies ((true));
            end if;
        end $$";
        admin.execute(index).await.unwrap();
    }

    /// Another database in the same server, with the tables.
    pub async fn another_database(&self, name: &str) {
        let mut owner = self.empty_database(name).await;
        open_fatura_servidor::migrate(&mut owner).await.unwrap();
    }

    /// The same, with the tables of a version from before this migration.
    pub async fn older_database(&self, name: &str, migration: &str) {
        let mut owner = self.empty_database(name).await;
        migrate_before(&mut owner, migration).await;
    }

    async fn empty_database(&self, name: &str) -> PgConnection {
        let mut admin = self.connect_to("postgres", ADMIN).await;
        let database = format!("create database {name} owner {OWNER}");
        admin.execute(AssertSqlSafe(database)).await.unwrap();
        self.connect_to(name, OWNER).await
    }

    /// Where it is, as the configuration of the program says it.
    pub fn address(&self) -> String {
        let folder = self.folder.to_str().unwrap().replace('/', "%2F");
        format!("postgres://{folder}/open_fatura")
    }

    pub async fn connect(&self, role: &str) -> PgConnection {
        self.connect_to("open_fatura", role).await
    }

    pub async fn pool(&self, role: &str) -> PgPool {
        self.pool_of(role, 10).await
    }

    pub async fn pool_of(&self, role: &str, connections: u32) -> PgPool {
        let options = self.options("open_fatura", role);
        let pool = PgPoolOptions::new().max_connections(connections);
        pool.connect_with(options).await.unwrap()
    }

    pub async fn pool_in(&self, database: &str, role: &str) -> PgPool {
        let pool = PgPoolOptions::new().max_connections(4);
        pool.connect_with(self.options(database, role))
            .await
            .unwrap()
    }

    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// The shared memory of this server. Postgres writes which one it is next to the data.
    pub fn memory(&self) -> Option<String> {
        let file = fs::read_to_string(self.folder.join("data/postmaster.pid")).ok()?;
        let line = file.lines().nth(6)?;
        line.split_whitespace().nth(1).map(Into::into)
    }

    /// Kills every process of the server at once. What was in memory is lost.
    pub fn crash(&mut self) {
        self.crash_while(|| {});
    }

    /// The same, with something that happens after listing the processes.
    ///
    /// The server stops before that, or it could still make another process. If that one waited for a lock that a
    /// dead one had, it would never end, and Postgres doesn't start while anyone has the memory of the old server.
    pub fn crash_while(&mut self, meanwhile: impl FnOnce()) {
        let id = self.process.id().to_string();
        signal("-STOP", [&id]);
        // The signal only counts after what it was doing, which can be making a process.
        let is_stopped = || output("ps", &["-o", "state=", "-p", &id]).starts_with('T');
        let start = Instant::now();
        while !is_stopped() {
            assert!(start.elapsed().as_secs() < 10, "Postgres doesn't stop");
        }
        let children = self.children();
        meanwhile();
        self.was_stopped = true;
        // Some may have ended by themselves in the meantime.
        signal("-KILL", [&id].into_iter().chain(&children));
        self.process.wait().unwrap();
        let start = Instant::now();
        loop {
            let left = self.processes();
            if left.is_empty() {
                return;
            }
            if start.elapsed().as_secs() >= 10 {
                // Or it would keep the memory after the test.
                let ids = left.iter().filter_map(|it| it.split_whitespace().next());
                signal("-KILL", ids);
                panic!("it wasn't killed: {left:#?}");
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// Only the first process. The others see that it's gone and end by themselves, unless they are waiting for
    /// something.
    pub fn kill_alone(&mut self) {
        self.was_stopped = true;
        signal("-KILL", [self.id().to_string()]);
        self.process.wait().unwrap();
    }

    /// Kills the server and the processes that it made. What another one left stays there. It may end by itself
    /// meanwhile.
    fn kill(&mut self) {
        self.was_stopped = true;
        let id = self.id().to_string();
        // As in `crash_while`, or it could still make another process.
        signal("-STOP", [&id]);
        let start = Instant::now();
        while start.elapsed().as_secs() < 10 {
            let state = output("ps", &["-o", "state=", "-p", &id]);
            if state.trim().is_empty() || state.starts_with(['T', 'Z']) {
                break;
            }
        }
        let children = self.children();
        signal("-KILL", [&id].into_iter().chain(&children));
        let _ = self.process.wait();
    }

    /// Whether it's gone, and no test stopped it.
    pub fn ended_by_itself(&mut self) -> bool {
        !self.was_stopped && matches!(self.process.try_wait(), Ok(Some(_)))
    }

    /// The numbers of the processes that the server made.
    pub fn children(&self) -> Vec<String> {
        children_of(self.id())
    }

    pub fn id(&self) -> u32 {
        self.process.id()
    }

    /// Every process of this server that is still there, or of one that was in the same folder. [`run`] gives them the
    /// name of the folder. One that was just made still has the command of the server, with its data.
    pub fn processes(&self) -> Vec<String> {
        let names = [
            format!("postgres: {}: ", name_of(&self.folder)),
            format!("postgres -D {}/data ", self.folder.display()),
        ];
        let all = output("ps", &["-axo", "pid=,ppid=,state=,command="]);
        let is_here = |line: &&str| {
            // One that ended and is still in the list has no memory.
            let is_dead = line
                .split_whitespace()
                .nth(2)
                .is_some_and(|it| it.starts_with('Z'));
            names.iter().any(|name| line.contains(name)) && !is_dead
        };
        all.lines().filter(is_here).map(Into::into).collect()
    }

    /// As an administrator stops it. It takes its socket away, which `crash` leaves there.
    pub fn stop(&mut self) {
        self.was_stopped = true;
        let mut stop = Command::new("kill");
        stop.args(["-INT", &self.process.id().to_string()]);
        assert!(stop.status().unwrap().success());
        self.ends().unwrap_or_else(|why| panic!("{why}"));
    }

    /// Waits for it after a signal, which may be lost if it gets there before Postgres can hear it. `run` says when
    /// that happened.
    fn ends(&mut self) -> Result<(), String> {
        let start = Instant::now();
        while self.process.try_wait().unwrap().is_none() {
            if start.elapsed().as_secs() >= 20 {
                let left = self.processes();
                let log = fs::read_to_string(self.folder.join("log"));
                return Err(format!(
                    "Postgres didn't stop in 20 s. It said: {log:?}. What is still there: {left:#?}"
                ));
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        Ok(())
    }

    /// Puts another program in the place of the server, which is gone.
    pub fn put(&mut self, process: Child) {
        self.process = process;
        self.was_stopped = false;
    }

    /// Postgres refuses to start while a process of the old server is still dying, so this insists,
    /// like the programs that keep services running.
    pub fn restart(&mut self) {
        let result = self.restart_in(Duration::from_secs(10));
        result.unwrap_or_else(|why| panic!("{why}"));
    }

    /// If it doesn't start in this time, says why: each attempt deletes the log of the one before it.
    pub fn restart_in(&mut self, limit: Duration) -> Result<(), String> {
        let start = Instant::now();
        let mut said = BTreeMap::<String, u32>::new();
        self.process = run(&self.folder).unwrap();
        self.was_stopped = false;
        loop {
            let ended = self.process.try_wait().unwrap();
            if ended.is_none() && self.has_started() {
                return Ok(());
            }
            let log = fs::read_to_string(self.folder.join("log")).unwrap();
            let is_late = start.elapsed() >= limit;
            if ended.is_some() || is_late {
                let how = ended.map_or("still starting".into(), |it| it.to_string());
                // Without the time and the number of the process, which are never the same.
                let lines = log
                    .lines()
                    .map(|it| it.split_once("] ").map_or(it, |(_, what)| what));
                let what: Vec<_> = lines.collect();
                *said
                    .entry(format!("{how}: {}", what.join(" / ")))
                    .or_default() += 1;
            }
            if is_late {
                if ended.is_none() {
                    // It could still start, and the next one would find it there, with the data.
                    self.give_up().unwrap_or_else(|why| panic!("{why}"));
                }
                let left = self.processes();
                return Err(format!(
                    "Postgres didn't start in {limit:?}. What each attempt said, and how many did: {said:#?}. \
                     The processes that are still there: {left:#?}"
                ));
            }
            if ended.is_some() {
                self.process = run(&self.folder).unwrap();
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// It only gets to say this after it takes the place of the old one.
    fn has_started(&self) -> bool {
        let log = fs::read_to_string(self.folder.join("log"));
        log.is_ok_and(|log| log.contains("database system was"))
    }

    /// Ends the last attempt, which is still starting. Killed half way, it can leave memory that nobody finds any more,
    /// or an empty lock file, and then no other server starts there. So it starts first, or ends by itself.
    fn give_up(&mut self) -> Result<(), String> {
        self.was_stopped = true;
        let start = Instant::now();
        while start.elapsed().as_secs() < 10 && !self.has_started() {
            if self.process.try_wait().unwrap().is_some() {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        self.quit()
    }

    /// Whether another server took the place of the one that was killed, or why that one didn't stop. A test may be
    /// failing already, so this can't panic.
    fn take_back(&mut self) -> Result<bool, String> {
        let start = Instant::now();
        while start.elapsed().as_secs() < 10 {
            // A process of the old one may still be dying, and then this one ends by itself.
            if let Ok(Some(_)) = self.process.try_wait() {
                let Ok(process) = run(&self.folder) else {
                    return Ok(false);
                };
                self.process = process;
            }
            if self.has_started() {
                return self.quit().map(|()| true);
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        self.quit().map(|()| false)
    }

    /// If it doesn't stop, says why, and it's killed.
    fn quit(&mut self) -> Result<(), String> {
        // SIGQUIT: stop at once. What's in the folder doesn't matter any more.
        // If `crash_while` failed half way, it's still stopped, and only hears that after going on.
        for which in ["-QUIT", "-CONT"] {
            let mut kill = Command::new("kill");
            let _ = kill.args([which, &self.id().to_string()]).status();
        }
        let ended = self.ends();
        if ended.is_err() {
            // Or it would keep the memory after the test.
            self.kill();
        }
        ended
    }

    fn options(&self, database: &str, role: &str) -> PgConnectOptions {
        PgConnectOptions::new_without_pgpass()
            .socket(&self.folder)
            .username(role)
            .database(database)
    }

    pub async fn connect_to(&self, database: &str, role: &str) -> PgConnection {
        let options = self.options(database, role);
        for _ in 0..500 {
            if let Ok(connection) = PgConnection::connect_with(&options).await {
                return connection;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("Postgres doesn't answer");
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        if self.ended_by_itself() {
            eprintln!("{ENDED}");
        }
        let was_gone = matches!(self.process.try_wait(), Ok(Some(_)));
        let mut stopped = if was_gone { Ok(()) } else { self.quit() };
        // After `crash`, only another server in the same folder gives back the memory and, on a Mac, the semaphores.
        if (was_gone || stopped.is_err())
            && let Some(memory) = self.memory()
        {
            let taken = self.take_back();
            if !matches!(taken, Ok(true)) {
                eprintln!("a killed Postgres left its semaphores behind");
                let _ = Command::new("ipcrm").args(["-m", &memory]).status();
            }
            stopped = stopped.and(taken.map(drop));
        }
        let _ = fs::remove_dir_all(&self.folder);
        match stopped {
            // Another panic would end all the tests, and hide why this one failed.
            Err(why) if std::thread::panicking() => eprintln!("{why}"),
            Err(why) => panic!("{why}"),
            Ok(()) => {}
        }
    }
}

/// Makes the folder of the data. On a Mac, a server numbers its semaphores from the number of this folder, one
/// after the other, and skips the ones of a server that is running. Far from the others, a server always finds
/// the ones of the server that was there before it.
fn make_apart(folder: &Path) {
    // Until the end of this function, and also for the tests that run in other programs.
    let everyone = fs::File::open("/tmp").unwrap();
    everyone.lock().unwrap();
    let apart = folder.join("apart");
    fs::create_dir(&apart).unwrap();
    fs::DirBuilder::new()
        .mode(0o700)
        .create(folder.join("data"))
        .unwrap();
    for number in 0..32 {
        fs::File::create(apart.join(number.to_string())).unwrap();
    }
}

fn name_of(folder: &Path) -> &str {
    folder.file_name().unwrap().to_str().unwrap()
}

/// What another program says. If it finds nothing, it's empty.
fn output(program: &str, arguments: &[&str]) -> String {
    let output = Command::new(program).args(arguments).output().unwrap();
    String::from_utf8_lossy(&output.stdout).into_owned()
}

pub fn children_of(process: u32) -> Vec<String> {
    let found = output("pgrep", &["-P", &process.to_string()]);
    found.split_whitespace().map(Into::into).collect()
}

/// To some processes, which may not be there any more.
pub fn signal(which: &str, processes: impl IntoIterator<Item = impl AsRef<OsStr>>) {
    let mut kill = Command::new("kill");
    kill.arg(which).args(processes).stderr(Stdio::null());
    kill.status().unwrap();
}

/// Starts what ends everything if these tests are killed, once for all of them. `Drop` doesn't run then, and what they
/// started would go on for ever: a server takes one of the few places that a Mac has.
///
/// It knows what is theirs by the folder, which is in each command. The program that `servidor/http/tests/program.rs`
/// runs doesn't say it there, so that one still goes on.
fn guard() {
    static GUARDIAN: OnceLock<Child> = OnceLock::new();
    GUARDIAN.get_or_init(|| {
        this_program("guardian")
            .env(GUARDED, std::process::id().to_string())
            // Only this process has the other end. The system closes it, however this one ends.
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            // Whoever stops the tests in a terminal stops everything that is in their group.
            .process_group(0)
            .spawn()
            .unwrap()
    });
}

/// The number of the process that [`guardian`] waits for.
pub const GUARDED: &str = "OPEN_FATURA_TEST_GUARDED";

/// This same program, to run only something of this file that isn't a test.
fn this_program(what: &str) -> Command {
    // In the tests of servidor/http, this file is inside another module.
    let (_, here) = module_path!().split_once("::").unwrap();
    let mut program = Command::new(std::env::current_exe().unwrap());
    program.args(["--ignored", "--exact"]);
    program.arg(format!("{here}::{what}"));
    program
}

/// Not a test. [`guard`] runs it, and it waits for the end of the one that did.
#[test]
#[ignore = "only runs inside other tests"]
fn guardian() {
    let Ok(maker) = std::env::var(GUARDED) else {
        return;
    };
    let maker: u32 = maker.parse().unwrap();
    let _ = io::stdin().read_to_end(&mut Vec::new());
    // With the last `-`, or 984 would also take what is of 98444.
    let folders = format!("/tmp/ofs-{maker}-");
    // What signs is this program or the other one, which has the folder in its command too.
    let itself = std::env::current_exe().unwrap().display().to_string();
    let signing = std::env::var(OTHER_PROGRAM).unwrap_or(itself);
    let left = |programs: &[&str]| -> Vec<String> {
        let all = output("ps", &["-axww", "-o", "pid=,command="]);
        let lines = all.lines().filter_map(|it| it.trim().split_once(' '));
        let of_it = lines.filter(|(_, command)| {
            command.contains(&folders) && programs.iter().any(|it| command.starts_with(it))
        });
        of_it.map(|(id, _)| id.into()).collect()
    };
    let gone = |program: &str| {
        let start = Instant::now();
        while !left(&[program]).is_empty() && start.elapsed().as_secs() < 20 {
            std::thread::sleep(Duration::from_millis(50));
        }
    };
    // It ends by itself. Without its folder it would fail, and leave the memory of the server that it uses.
    gone("initdb ");
    signal("-KILL", left(&["pg_receivewal ", &signing]));
    // As `quit` does, so that they give back their memory. One that was stopped only hears it after going on.
    let servers = left(&["postgres -D "]);
    signal("-QUIT", &servers);
    signal("-CONT", &servers);
    gone("postgres -D ");
    for folder in fs::read_dir("/tmp").unwrap().flatten() {
        let path = folder.path().to_string_lossy().into_owned();
        let number = path.strip_prefix(&folders);
        if number.is_some_and(|it| !it.is_empty() && it.bytes().all(|it| it.is_ascii_digit())) {
            let _ = fs::remove_dir_all(path);
        }
    }
}

fn run(folder: &Path) -> io::Result<Child> {
    let log = folder.join("log");
    // A new one each time. After `kill_alone`, a process of the old server can still be writing in its own, and
    // `restart` would take those words for the ones of this server. It would come back before this server can hear a
    // signal, and one that whoever runs the tests ignores, as a shell does after `&`, would be lost.
    if let Err(error) = fs::remove_file(&log)
        && error.kind() != io::ErrorKind::NotFound
    {
        return Err(error);
    }
    Command::new("postgres")
        .arg("-D")
        .arg(folder.join("data"))
        .arg("-k")
        .arg(folder)
        .args(["-c", "listen_addresses=", "-c", "shared_buffers=16MB"])
        // `restart` reads the log.
        .args(["-c", "logging_collector=off"])
        // In the name of each process, for `processes`.
        .args(["-c", &format!("cluster_name={}", name_of(folder))])
        .stdout(Stdio::null())
        .stderr(fs::File::create(log)?)
        .spawn()
}

/// The program of Postgres that keeps a copy in another machine. Here it's another folder.
pub struct Receiver(Child);

impl Receiver {
    /// Its name is `other`, and what it doesn't have yet stays in the server.
    pub async fn start(server: &Server) -> Self {
        let wal = server.folder().join("wal");
        if !wal.exists() {
            let slot = "select pg_create_physical_replication_slot('other', true)";
            server.connect(ADMIN).await.execute(slot).await.unwrap();
        }
        Self::named(server, "other", &wal, &["--slot=other"]).await
    }

    pub async fn named(server: &Server, name: &str, wal: &Path, options: &[&str]) -> Self {
        fs::create_dir_all(wal).unwrap();
        let connection = format!(
            "host={} user={ADMIN} application_name='{name}'",
            server.folder().display()
        );
        let mut receive = Command::new("pg_receivewal");
        receive
            .args(["--synchronous", "--dbname", &connection])
            .args(options)
            .arg("--directory")
            .arg(wal);
        let it = Self(receive.stderr(Stdio::null()).spawn().unwrap());
        let mut admin = server.connect(ADMIN).await;
        let there = "select exists (select from pg_stat_replication where state = 'streaming')";
        let start = Instant::now();
        loop {
            let there: bool = sqlx::query_scalar(there)
                .fetch_one(&mut admin)
                .await
                .unwrap();
            if there {
                return it;
            }
            assert!(start.elapsed().as_secs() < 20, "it never connected");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }
}

impl Drop for Receiver {
    fn drop(&mut self) {
        // At once, as when a machine loses power.
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// The signing program, in a process of its own, with a key made on the spot.
pub struct Signing {
    folder: PathBuf,
    process: Option<Child>,
}

impl Signing {
    pub fn start(server: &Server) -> Self {
        Self::with_version(server, 1)
    }

    pub fn with_version(server: &Server, key_version: u32) -> Self {
        Self::in_folder(server, &format!("signing{key_version}"), key_version)
    }

    /// Another key with the same version needs another folder.
    pub fn in_folder(server: &Server, name: &str, key_version: u32) -> Self {
        let folder = server.folder.join(name);
        fs::create_dir(&folder).unwrap();
        fs::write(folder.join("version"), key_version.to_string()).unwrap();
        if let Some(other) = std::env::var_os(OTHER_PROGRAM) {
            let made = Command::new(other)
                .arg("generate-key")
                .arg(&folder)
                .status();
            assert!(made.unwrap().success());
        } else {
            // In a folder where only this user can enter, and that goes away with the test.
            fs::write(folder.join("key"), key_to_keep().unwrap()).unwrap();
            let public = kept_in(&folder).public_key().unwrap();
            fs::write(folder.join("public-key.txt"), public).unwrap();
        }
        Self {
            process: Some(sign_in(&folder)),
            folder,
        }
    }

    /// For [`real_producer`], which takes no key for tests. It's in this process, and can't be killed.
    pub fn of_a_producer(server: &Server) -> Self {
        let folder = server.folder.join("producer");
        fs::create_dir(&folder).unwrap();
        let public = producer::sign_as_a_producer(listen(&folder.join("s")).unwrap());
        fs::write(folder.join("version"), "1").unwrap();
        fs::write(folder.join("public-key.txt"), public).unwrap();
        Self {
            process: None,
            folder,
        }
    }

    pub fn program(&self) -> SigningProgram {
        SigningProgram::new(self.folder.join("s"))
    }

    pub fn key(&self) -> PublicKey {
        let key = fs::read_to_string(self.folder.join("public-key.txt")).unwrap();
        PublicKey::from_pem(&key).unwrap()
    }

    /// What the database keeps of it, as `\x...`.
    pub fn key_text(&self) -> String {
        let der = self.key().to_der().unwrap();
        let digits: String = der.iter().map(|byte| format!("{byte:02x}")).collect();
        format!("\\x{digits}")
    }

    /// The folder of public keys that the program takes, with only this one.
    pub fn keys(&self) -> PathBuf {
        let keys = self.folder.join("keys");
        let version = fs::read_to_string(self.folder.join("version")).unwrap();
        fs::create_dir_all(&keys).unwrap();
        let key = keys.join(format!("{version}.txt"));
        fs::copy(self.folder.join("public-key.txt"), key).unwrap();
        keys
    }

    pub fn socket(&self) -> PathBuf {
        self.folder.join("s")
    }

    /// Signs with the same key, whatever it's asked.
    pub fn signer(&self) -> Signer {
        kept_in(&self.folder)
    }

    /// Without any warning, as when the machine runs out of memory.
    pub fn kill(&mut self) {
        let process = self.process.as_mut().unwrap();
        process.kill().unwrap();
        process.wait().unwrap();
    }

    pub fn restart(&mut self) {
        self.process = Some(sign_in(&self.folder));
    }
}

impl Drop for Signing {
    fn drop(&mut self) {
        if let Some(process) = &mut self.process {
            let _ = process.kill();
            let _ = process.wait();
        }
    }
}

fn kept_in(folder: &Path) -> Signer {
    let read = |name| fs::read_to_string(folder.join(name)).unwrap();
    Signer::kept(&read("key"), read("version").parse().unwrap()).unwrap()
}

/// Another signing program, to take the place of the one for tests in the tests that don't use
/// [`Signing::signer`]. With the one that signs real documents, `a_real_producer_takes_no_key_for_tests` fails,
/// as it should: its keys aren't for tests.
const OTHER_PROGRAM: &str = "OPEN_FATURA_TEST_SIGNING";
const SIGNING_FOLDER: &str = "OPEN_FATURA_TEST_SIGNING_FOLDER";

/// Runs [`signing_program`] in another process.
fn sign_in(folder: &Path) -> Child {
    let mut program = if let Some(other) = std::env::var_os(OTHER_PROGRAM) {
        let mut program = Command::new(other);
        program.arg("serve").arg(folder.join("private-key.pem"));
        program.arg(fs::read_to_string(folder.join("version")).unwrap());
        program.arg(folder.join("s"));
        program
    } else {
        let mut program = this_program("signing_program");
        // No test has this name. It's for `guardian` to know whose it is.
        program.arg(folder);
        program
    };
    let process = program
        .env(SIGNING_FOLDER, folder)
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let mut stream = loop {
        match UnixStream::connect(folder.join("s")) {
            Ok(stream) => break stream,
            Err(_) => std::thread::sleep(Duration::from_millis(5)),
        }
    };
    // It refuses this. On a Mac, it complains if whoever connected is gone too soon.
    stream.write_all(b"\n").unwrap();
    stream.read_exact(&mut [0]).unwrap();
    process
}

/// Not a test. [`Signing`] runs it to have the signing program in a process that it can kill.
#[test]
#[ignore = "only runs inside other tests"]
fn signing_program() {
    let Some(folder) = std::env::var_os(SIGNING_FOLDER) else {
        return;
    };
    let folder = Path::new(&folder);
    serve(listen(&folder.join("s")).unwrap(), kept_in(folder));
}

pub const DETAILS: CompanyDetails = CompanyDetails {
    name: "Empresa de Exemplo",
    address: "Rua",
    city: "Lisboa",
    postal_code: "1000-001",
    time_zone: "Europe/Lisbon",
};

fn new_session() -> Session {
    let random = [Uuid::new_v4(), Uuid::new_v4()].map(|it| it.simple().to_string());
    Session::parse(&random.concat()).unwrap()
}

pub fn new_code() -> Code {
    Code::parse(&Uuid::new_v4().to_string()).unwrap()
}

/// What the database knows about a session or a code, in hexadecimal.
pub fn hash_of(secret: &str) -> String {
    let digits: Vec<u8> = secret.bytes().filter(|it| *it != b'-').collect();
    let bytes: Vec<u8> = digits
        .chunks(2)
        .map(|it| u8::from_str_radix(std::str::from_utf8(it).unwrap(), 16).unwrap())
        .collect();
    let hash = Sha256::digest(bytes);
    hash.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The migrations before this one, such as `0040_sheets.sql`.
pub async fn migrate_before(owner: &mut PgConnection, migration: &str) {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR"));
    // The tests of the program that answers the screens also use this.
    let folder = [folder.join("migrations"), folder.join("../migrations")];
    let folder = folder.iter().find(|it| it.is_dir()).unwrap();
    let files = fs::read_dir(folder).unwrap();
    let mut files: Vec<_> = files.map(|file| file.unwrap().path()).collect();
    files.sort();
    let before = files.iter().position(|it| it.ends_with(migration)).unwrap();
    let migrations = (1..).zip(&files[..before]).map(|(version, file)| {
        let sql = AssertSqlSafe(fs::read_to_string(file).unwrap()).into_sql_str();
        Migration::new(version, "".into(), MigrationType::Simple, sql, false)
    });
    let migrator = Migrator::with_migrations(migrations.collect());
    migrator.run(owner).await.unwrap();
}

/// Uses an invitation and signs in, without working out Argon2id, which is slow in the tests. The
/// database doesn't know the difference.
pub async fn come_in(app: &mut PgConnection, code: &Code, login: &str) -> Session {
    let session = new_session();
    let sql = format!(
        "select join_company('\\x{}', '{login}', substring(sha256('{login}') for 16), 19456, 2, 1,
             sha256('{login}'));
         select sign_in(sha256('{login}'), sha256('{login}'), '\\x{}', '12 hours', '60 minutes')",
        hash_of(&code.expose()),
        hash_of(&session.expose())
    );
    app.execute(AssertSqlSafe(sql)).await.unwrap();
    session
}

/// AGENTS.md only has one NIF for examples, and two companies can't have the same. These have the right check digit,
/// and nobody knows if they belong to someone. They are only here, so that they are easy to change.
pub const OTHER_NIF: &str = "599999985";
pub const THIRD_NIF: &str = "599999977";

/// Of a person: theirs start with 1, 2, 3 or 4 (Decreto-Lei n.º 14/2013, article 4(2)). It's the one of the customer in
/// the examples of the AT for the QR code ("Especificações técnicas do código QR", example 3).
pub const PERSON_NIF: &str = "123456789";

/// Turns the customer of the company into someone who only gave their NIF, which is [`PERSON_NIF`].
pub const NAMELESS: &str = "update customers set nif = '123456789', name = 'Omisso', is_taxable_person = false,
    address = 'Desconhecido', city = 'Desconhecido', postal_code = 'Desconhecido', country = 'Desconhecido'";

/// Many more, all different from those.
pub fn made_up_nif(number: u32) -> String {
    let start = format!("5999{number:04}");
    let digits = start.bytes().map(|it| u32::from(it - b'0'));
    let sum: u32 = digits
        .zip((2..=9).rev())
        .map(|(digit, weight)| digit * weight)
        .sum();
    let check = match 11 - sum % 11 {
        10 | 11 => 0,
        check => check,
    };
    format!("{start}{check}")
}

/// A company with a customer, a product and some series, and what's needed to issue for it.
#[derive(Debug, Clone)]
pub struct Company {
    pub id: Uuid,
    pub user: Uuid,
    /// Whoever can cancel documents.
    pub admin: Uuid,
    /// The session of the user, whose code is `ana`.
    pub ana: Session,
    /// The session of the administrator, whose code is `chefe`.
    pub chefe: Session,
    pub customer: Uuid,
    pub product: Uuid,
    /// Invoices in series `A`, `B`, and so on.
    pub series: Vec<Uuid>,
    /// How the owner of the tables gets in.
    pub owner: PgConnectOptions,
}

impl Company {
    pub async fn new(server: &Server, series: usize) -> Self {
        let mut owner = server.connect(OWNER).await;
        let app = &mut server.connect(APP).await;
        let created = create_company(&mut owner, "599999993", DETAILS, "chefe", "Chefe").await;
        let (id, code) = created.unwrap();
        let mut company = Self::without_people(server, id, series);
        company.chefe = come_in(app, &code, &format!("chefe-{id}")).await;
        company.ana = company.invite(app, "ana", "member").await;
        let user = |code: &str| format!("select user_id from memberships where code = '{code}'");
        company.user = company.get(app, &user("ana")).await;
        company.admin = company.get(app, &user("chefe")).await;
        company.add_records(app).await;
        company
    }

    /// One more in the same tables. See [`Server::let_companies_share`].
    pub async fn another(server: &Server, series: usize) -> Self {
        server.let_companies_share().await;
        Self::new(server, series).await
    }

    /// Someone else in the company, who already signed in.
    pub async fn invite(&self, app: &mut PgConnection, user_code: &str, role: &str) -> Session {
        let code = new_code();
        let invite = format!(
            "select invite('\\x{}', '{user_code}', 'Pessoa', '{role}')",
            hash_of(&code.expose())
        );
        self.run_as(&self.chefe, app, &invite).await.unwrap();
        come_in(app, &code, &format!("{user_code}-{}", self.id)).await
    }

    /// A company as they were before people could sign in. The application could write everything.
    pub async fn before_access(server: &Server, app: &mut PgConnection, series: usize) -> Self {
        let company = Self::without_people(server, Uuid::now_v7(), series);
        let Self {
            id, user, admin, ..
        } = &company;
        let sql = format!(
            "insert into companies (id, nif, name, address, city, postal_code)
                 values ('{id}', '599999993', 'Empresa de Exemplo', 'Rua', 'Lisboa', '1000-001');
             insert into users values ('{user}'), ('{admin}');
             insert into memberships values ('{id}', '{user}', 'ana', 'Ana', 'member'),
                 ('{id}', '{admin}', 'chefe', 'Chefe', 'admin');"
        );
        company.run(app, &sql).await.unwrap();
        company.add_records(app).await;
        company
    }

    /// Gives a session to the people of [`Self::before_access`], after the migrations.
    pub async fn let_in(&self, server: &Server) {
        let mut admin = server.connect(ADMIN).await;
        for (user, session) in [(self.user, &self.ana), (self.admin, &self.chefe)] {
            let sql = format!(
                "insert into sign_ins values
                     ('{user}', 'old-{user}', sha256('old-{user}'), substring(sha256('') for 16), 19456, 2, 1, sha256(''));
                 select add_session('{user}', '\\x{}', '12 hours', '60 minutes')",
                hash_of(&session.expose())
            );
            admin.execute(AssertSqlSafe(sql)).await.unwrap();
        }
    }

    fn without_people(server: &Server, id: Uuid, series: usize) -> Self {
        Self {
            id,
            user: Uuid::now_v7(),
            admin: Uuid::now_v7(),
            ana: new_session(),
            chefe: new_session(),
            customer: Uuid::now_v7(),
            product: Uuid::now_v7(),
            series: (0..series).map(|_| Uuid::now_v7()).collect(),
            owner: server.options("open_fatura", OWNER),
        }
    }

    async fn add_records(&self, app: &mut PgConnection) {
        let Self {
            id,
            customer,
            product,
            ..
        } = self;
        let sql = format!(
            "insert into customers (company_id, id, code, nif, name, address, city, postal_code,
                     country)
                 values ('{id}', '{customer}', 'C1', '599999993', 'Cliente de Exemplo', 'Rua Um',
                     'Porto', '4000-001', 'PT');
             insert into products (company_id, id, code, kind, description, unit)
                 values ('{id}', '{product}', 'P1', 'S', 'Consultoria', 'h');"
        );
        self.run(app, &sql).await.unwrap();
        for (series, code) in self.series.iter().zip('A'..) {
            let sql = format!(
                "insert into series (company_id, id, kind, code, validation_code)
                     values ('{id}', '{series}', 'FT', '{code}', 'AAAA{code}{code}{code}{code}')"
            );
            self.by_owner(&sql).await.unwrap();
        }
    }

    /// A series of another type. The connection isn't used: the application doesn't write in the table.
    pub async fn add_series(&self, _: &mut PgConnection, kind: &str, code: &str) -> Uuid {
        let (id, series) = (self.id, Uuid::now_v7());
        let sql = format!(
            "insert into series (company_id, id, kind, code, validation_code)
                 values ('{id}', '{series}', '{kind}', '{code}', '{kind}{code}000000')"
        );
        self.by_owner(&sql).await.unwrap();
        series
    }

    /// A credit or debit note. Each line has the line of the invoice, a quantity and a price. In
    /// credit notes, the customer gave the units back.
    pub async fn note(
        &self,
        app: &mut PgConnection,
        series: Uuid,
        invoice: Uuid,
        lines: &[(u16, &str, &str)],
    ) -> Uuid {
        let (id, draft) = (self.id, Uuid::now_v7());
        let mut sql = format!(
            "insert into drafts (company_id, id, series_id, corrects_document_id, correction_reason)
                 values ('{id}', '{draft}', '{series}', '{invoice}', 'Devolução');"
        );
        for (number, (line, quantity, price)) in (1..).zip(lines) {
            sql += &format!(
                "insert into draft_lines (company_id, draft_id, line_number, corrects_line, quantity,
                         unit_price, units_returned)
                     select '{id}', '{draft}', {number}, {line}, {quantity}, {price},
                         case when kind = 'NC' then true end
                     from series where id = '{series}';"
            );
        }
        self.run(app, &sql).await.unwrap();
        draft
    }

    /// Issues a draft as it is now, or gives the document if it was already issued.
    pub async fn issue(&self, issuer: &Issuer, draft: Uuid) -> Result<Document, IssueError> {
        self.issue_confirming(issuer, draft, &[]).await
    }

    /// The same, for someone who accepted some warnings. At midnight a draft without a date has to be
    /// seen again, and that isn't what the tests are about.
    pub async fn issue_confirming(
        &self,
        issuer: &Issuer,
        draft: Uuid,
        confirmed: &[Warning],
    ) -> Result<Document, IssueError> {
        let mut first_day = None;
        loop {
            let (seen, today) = match issuer.draft(self.id, &self.ana, draft).await {
                Ok(draft) => (draft.fingerprint(), draft.today),
                Err(IssueError::NotFound) => Default::default(),
                Err(error) => return Err(error),
            };
            let request = IssueRequest {
                confirmed,
                ..self.request(draft, &seen)
            };
            match issuer.issue(request).await {
                Err(IssueError::DraftChanged)
                    if first_day.is_none() && self.day_changed(issuer, draft, &today).await =>
                {
                    first_day = today;
                }
                result => return Ok(result?.document),
            }
        }
    }

    async fn day_changed(&self, issuer: &Issuer, draft: Uuid, before: &Option<String>) -> bool {
        let now = issuer.draft(self.id, &self.ana, draft).await;
        before.is_some() && now.is_ok_and(|now| now.today.is_some() && now.today != *before)
    }

    /// Someone takes the original of a document.
    pub fn takes_original(&self, id: Uuid) -> String {
        self.takes("printed the original", id)
    }

    /// The same, of a receipt.
    pub fn takes_receipt(&self, id: Uuid) -> String {
        self.takes("printed the original receipt", id)
    }

    fn takes(&self, action: &str, id: Uuid) -> String {
        format!(
            "insert into audit_log (company_id, user_code, action, details)
             values ('{}', 'ana', '{action}', jsonb_build_object('document_id', '{id}'))",
            self.id
        )
    }

    /// Cancels a document as an administrator, who has the original.
    pub async fn cancel(
        &self,
        issuer: &Issuer,
        document: Uuid,
        reason: &str,
    ) -> Result<Cancellation, IssueError> {
        issuer.cancel(self.cancel_request(document, reason)).await
    }

    pub fn cancel_request<'a>(&'a self, document: Uuid, reason: &'a str) -> CancelRequest<'a> {
        CancelRequest {
            company: self.id,
            session: &self.chefe,
            document,
            reason,
            original_printed: false,
            original_recovered: false,
            confirmed: &[],
        }
    }

    pub fn request<'a>(&'a self, draft: Uuid, seen: &'a str) -> IssueRequest<'a> {
        IssueRequest {
            company: self.id,
            session: &self.ana,
            draft,
            seen,
            confirmed: &[],
        }
    }

    /// Runs statements in one transaction of this company, with the account that owns the tables. Only it writes in the
    /// series: the application has a function.
    pub async fn by_owner(&self, sql: &str) -> Result<u64, sqlx::Error> {
        let mut owner = PgConnection::connect_with(&self.owner).await?;
        let begin = format!("begin; set local open_fatura.company_id = '{}'", self.id);
        owner.execute(AssertSqlSafe(begin)).await?;
        // Without the commit, everything goes away with the connection.
        let done = owner.execute(AssertSqlSafe(sql.to_string())).await?;
        owner.execute("commit").await?;
        owner.close().await?;
        Ok(done.rows_affected())
    }

    /// Runs statements in one transaction of this company, as `ana`.
    pub async fn run(&self, connection: &mut PgConnection, sql: &str) -> Result<u64, sqlx::Error> {
        self.run_as(&self.ana, connection, sql).await
    }

    pub async fn run_as(
        &self,
        session: &Session,
        connection: &mut PgConnection,
        sql: &str,
    ) -> Result<u64, sqlx::Error> {
        connection
            .execute(AssertSqlSafe(self.begin_as(session)))
            .await?;
        let result = connection.execute(AssertSqlSafe(sql.to_string())).await;
        let end = if result.is_ok() { "commit" } else { "rollback" };
        connection.execute(end).await?;
        Ok(result?.rows_affected())
    }

    /// Starts a transaction of this company, as `ana`.
    pub fn begin(&self) -> String {
        self.begin_as(&self.ana)
    }

    pub fn begin_as(&self, session: &Session) -> String {
        format!(
            "begin; set local open_fatura.company_id = '{}'; set local open_fatura.session = '{}'",
            self.id,
            hash_of(&session.expose())
        )
    }

    /// The first column of the only row that comes out of a query.
    pub async fn get<T>(&self, connection: &mut PgConnection, sql: &str) -> T
    where
        T: for<'r> sqlx::Decode<'r, sqlx::Postgres> + sqlx::Type<sqlx::Postgres>,
    {
        let begin = AssertSqlSafe(self.begin());
        connection.execute(begin).await.unwrap();
        let sql = AssertSqlSafe(sql.to_string());
        let row = sqlx::query(sql).fetch_one(&mut *connection).await.unwrap();
        connection.execute("commit").await.unwrap();
        row.get(0)
    }

    /// A draft with two lines, 1.5 h at 10.01 and 2 h at 50 with a discount of 10%, in the first
    /// series. The total is 105.02 without VAT and 129.17 with it.
    pub async fn draft(&self, app: &mut PgConnection) -> Uuid {
        self.draft_in(app, 0).await
    }

    pub async fn draft_in(&self, app: &mut PgConnection, series: usize) -> Uuid {
        let draft = Uuid::now_v7();
        let (id, product) = (self.id, self.product);
        let sql = format!(
            "insert into drafts (company_id, id, series_id, customer_id)
                 values ('{id}', '{draft}', '{}', '{}');
             insert into draft_lines (company_id, draft_id, line_number, product_id, description,
                     quantity, unit_price, discount_percent, vat_category, vat_percent)
                 values ('{id}', '{draft}', 1, '{product}', null, 1.50, 10.01, 0, 'NOR', 23),
                     ('{id}', '{draft}', 3, '{product}', 'Reuniões', 2, 50, 10, 'NOR', 23)",
            self.series[series], self.customer
        );
        self.run(app, &sql).await.unwrap();
        draft
    }
}

pub async fn issuer(server: &Server, key: PublicKey, signer: SigningProgram) -> Issuer {
    issuer_by(producer(), server, key, signer).await
}

/// Of a version made by this producer.
pub async fn issuer_by(
    producer: Producer,
    server: &Server,
    key: PublicKey,
    signer: SigningProgram,
) -> Issuer {
    let keys = Keys::from([(1, key)]);
    let pool = server.pool(APP).await;
    Issuer::new(pool, keys, signer, producer).await.unwrap()
}

/// What checks the companies, with a connection of its own.
pub async fn checker(server: &Server, key: PublicKey) -> Checker {
    let pool = server.pool(CHECKS).await;
    Checker::new(pool, Keys::from([(1, key)])).await.unwrap()
}

/// Not the one of the examples, whose documents the program refuses. The check digit is wrong, so nobody has
/// this NIF.
pub fn real_producer() -> Producer {
    Producer {
        nif: "500000001".into(),
        ..producer()
    }
}

pub fn producer() -> Producer {
    Producer {
        nif: "599999993".into(),
        name: "Produtor de Exemplo".into(),
        address: "Rua do Exemplo".into(),
        city: "Lisboa".into(),
        postal_code: "1000-001".into(),
    }
}

/// Every series of every company has all its numbers and an intact chain, there are this many
/// documents in total, and none is missing its lines.
pub async fn assert_intact(server: &Server, signing: &Signing, documents: i64) {
    let mut admin = server.connect(ADMIN).await;
    let rows = sqlx::query(
        "select s.kind, s.code, s.last_number, d.document_number, d.date::text,
             to_char(d.system_entry_date, 'YYYY-MM-DD\"T\"HH24:MI:SS') as system_entry_date,
             d.gross::text, d.signature,
             (select count(*) from document_lines l
              where l.company_id = d.company_id and l.document_id = d.id) as lines
         from documents d join series s on s.company_id = d.company_id and s.id = d.series_id
         order by d.company_id, d.series_id, d.number",
    )
    .fetch_all(&mut admin)
    .await
    .unwrap();
    assert_eq!(i64::try_from(rows.len()).unwrap(), documents);
    let key = signing.key();
    let mut verifier: Option<SeriesVerifier> = None;
    let mut last_number = 0;
    for row in &rows {
        let (kind, code): (&str, &str) = (row.get("kind"), row.get("code"));
        let number: &str = row.get("document_number");
        if number.ends_with("/1") {
            assert_eq!(
                verifier.and_then(|it| it.last_sequence()).unwrap_or(0),
                last_number
            );
            verifier = Some(SeriesVerifier::new(kind, code, 1));
        }
        let document = IssuedDocument {
            date: row.get("date"),
            system_entry_date: row.get("system_entry_date"),
            number,
            gross: parse_decimal(row.get("gross")).unwrap(),
            signature: row.get("signature"),
        };
        let result = verifier.as_mut().unwrap().check(&document, &key);
        assert!(result.is_ok_and(|notices| notices.is_empty()), "{number}");
        // The invoices of the tests have two, and the notes may have only one.
        let lines = row.get::<i64, _>("lines");
        assert!(lines == 2 || (kind != "FT" && lines == 1), "{number}");
        last_number = u64::try_from(row.get::<i64, _>("last_number")).unwrap();
    }
    assert_eq!(
        verifier.and_then(|it| it.last_sequence()).unwrap_or(0),
        last_number
    );
    read_as_before(server).await;
}

/// Someone who stopped in the middle of what they asked, as [`Server::hold_the_first`] says.
pub struct Held {
    function: &'static str,
    owner: PgConnection,
}

impl Server {
    /// Makes the first one that calls this function, with this parameter and this answer, stop right after it, until the
    /// test lets go. So whatever the test does in between is between two things that they read, every time.
    ///
    /// The first lock says that someone already called it, and stays with their connection: whoever only reads can't
    /// write that anywhere. The test has the second one.
    pub async fn hold_the_first(
        &self,
        function: &'static str,
        (parameter, returns): (&str, &str),
    ) -> Held {
        let answer = if returns == "void" {
            ""
        } else {
            " answer::jsonb"
        };
        let change = format!(
            "alter function {function}({parameter}) rename to {function}_now;
             create function {function}(p_what {parameter}) returns {returns} language plpgsql volatile as $$
             declare
                 answer text := {function}_now(p_what)::text;
             begin
                 if not exists (select from pg_locks where locktype = 'advisory' and objid = 1) then
                     perform pg_advisory_lock(1);
                     perform pg_advisory_xact_lock(2);
                 end if;
                 return{answer};
             end $$"
        );
        let mut owner = self.connect(OWNER).await;
        owner.execute(AssertSqlSafe(change)).await.unwrap();
        owner.execute("select pg_advisory_lock(2)").await.unwrap();
        Held { function, owner }
    }
}

impl Held {
    /// Waits until they stop there.
    pub async fn until_it_came<T>(mut self, asking: &JoinHandle<T>) -> Self {
        let waits = "select exists (
            select from pg_locks where locktype = 'advisory' and objid = 2 and not granted
        )";
        let start = Instant::now();
        while !sqlx::query_scalar::<_, bool>(waits)
            .fetch_one(&mut self.owner)
            .await
            .unwrap()
        {
            let function = self.function;
            assert!(!asking.is_finished(), "{function}: it never stopped");
            assert!(start.elapsed().as_secs() < 20, "{function}: it never came");
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        self
    }

    pub async fn let_go(mut self) {
        let unlock = "select pg_advisory_unlock(2)";
        self.owner.execute(unlock).await.unwrap();
    }
}

pub struct Setup {
    pub server: Server,
    pub signing: Signing,
    pub issuer: Arc<Issuer>,
    pub checker: Arc<Checker>,
    pub app: PgConnection,
    pub company: Company,
}

/// A company with two series and nothing issued.
pub async fn setup() -> Setup {
    let server = Server::new().await;
    let signing = Signing::start(&server);
    let issuer = Arc::new(issuer(&server, signing.key(), signing.program()).await);
    let checker = Arc::new(checker(&server, signing.key()).await);
    let app = server.connect(APP).await;
    let company = Company::new(&server, 2).await;
    Setup {
        server,
        signing,
        issuer,
        checker,
        app,
        company,
    }
}

impl Setup {
    pub async fn issue(&mut self) -> Document {
        self.issue_in(0).await
    }

    pub async fn issue_in(&mut self, series: usize) -> Document {
        let draft = self.company.draft_in(&mut self.app, series).await;
        self.try_issue(draft).await.unwrap()
    }

    pub async fn try_issue(&self, draft: Uuid) -> Result<Document, IssueError> {
        self.try_issue_confirming(draft, &[]).await
    }

    /// What anyone reads of an invoice and of the notes that still count.
    pub async fn invoice_as_read(&self, invoice: Uuid) -> InvoiceAfter {
        let (issuer, company) = (&self.issuer, &self.company);
        let read = async |id| {
            let document = issuer.document(company.id, &company.ana, id);
            document.await.unwrap()
        };
        let amount = |it: &str| parse_decimal(it).unwrap();
        let found = read(invoice).await;
        let mut total = amount(&found.issued.document.gross);
        let mut debits = Decimal::new(0, 2);
        let notes = issuer.correctable(company.id, &company.ana, invoice);
        for note in notes.await.unwrap().notes {
            let note = read(note.id).await;
            let gross = amount(&note.issued.document.gross);
            if note.issued.document.document_number.starts_with("NC ") {
                total -= gross;
            } else {
                total += gross;
                debits += amount(&note.outstanding.unwrap());
            }
        }
        let owed = [&found.outstanding, &found.to_return].map(|it| amount(it.as_ref().unwrap()));
        assert!(owed.contains(&Decimal::ZERO), "{owed:?}");
        // The invoice says it by itself, so that nobody has to add them up.
        let debits = debits.to_string();
        assert_eq!(found.outstanding_in_debit_notes, Some(debits.clone()));
        InvoiceAfter {
            total: total.to_string(),
            outstanding: found.outstanding.unwrap(),
            to_return: found.to_return.unwrap(),
            withheld: found.withheld,
            outstanding_in_debit_notes: debits,
        }
    }

    pub async fn try_issue_confirming(
        &self,
        draft: Uuid,
        confirmed: &[Warning],
    ) -> Result<Document, IssueError> {
        self.company
            .issue_confirming(&self.issuer, draft, confirmed)
            .await
    }

    /// The price and the VAT of a product follow the same rules as a proposal. So if only this customer ever bought it,
    /// and its record says nothing, they are the ones of their last sale.
    pub async fn product_agrees_with_last_sale(&self, customer: Uuid) {
        let product = self.company.product;
        let mut admin = self.server.connect(ADMIN).await;
        let begin = self.company.begin();
        let empty = "set local session_replication_role = replica;
            update products set usual_price = null, usual_vat_category = null, usual_exemption_code = null";
        admin.execute(AssertSqlSafe(begin)).await.unwrap();
        admin.execute(empty).await.unwrap();
        // The reasons that are about who buys are the only difference, so here nobody says which ones they are.
        let both = format!(
            "select format('%s %s, %s %s', v.vat_category, v.sold_on, trim_scale(p.unit_price), p.sold_on),
                 format('%s %s, %s %s', sv.vat_category, sv.document_date, trim_scale(sp.unit_price),
                     sp.document_date)
             from products r
                 join vat_of_products(array['{product}'::uuid], '{{}}') v on v.product_id = r.id
                 join price_of_products(array['{product}'::uuid]) p on p.product_id = r.id
                 left join last_sale(r.id, '{customer}', false, '{{}}') sv on true
                 left join last_sale(r.id, '{customer}', true, '{{}}') sp on sp.unit = r.unit"
        );
        let (now, last): (String, String) = sqlx::query_as(AssertSqlSafe(both))
            .fetch_one(&mut admin)
            .await
            .unwrap();
        admin.execute("rollback").await.unwrap();
        assert_eq!(now, last);
    }

    /// Changes rows as someone with full access to the server would, without the protections.
    pub async fn tamper(&self, sql: &str) {
        let mut admin = self.server.connect(ADMIN).await;
        let set = "set session_replication_role = replica; set role open_fatura_owner";
        admin.execute(set).await.unwrap();
        assert_eq!(self.company.run(&mut admin, sql).await.unwrap(), 1, "{sql}");
    }

    /// Puts the right hash in a document or in a receipt that was changed, as someone who knows this code would. `one` is
    /// `document` or `receipt`.
    pub async fn hash_again(&self, admin: &mut PgConnection, one: &str, name: &str) {
        let company = format!("set open_fatura.company_id = '{}'", self.company.id);
        admin.execute(AssertSqlSafe(company)).await.unwrap();
        let read = match one {
            "document" => {
                "select issued_json(id) -> 'document' from documents where document_number = $1"
            }
            _ => {
                "select issued_receipt_json(id) -> 'receipt' from receipts where document_number = $1"
            }
        };
        let read = sqlx::query_scalar(read).bind(name).fetch_one(&mut *admin);
        let Json(content): Json<serde_json::Value> = read.await.unwrap();
        let hash = match one {
            "document" => document_hash(&serde_json::from_value(content).unwrap()),
            _ => receipt_hash(&serde_json::from_value(content).unwrap()),
        };
        let write = format!(
            "update {one}s set content_hash = '\\x{hash}' where document_number = '{name}';
             update audit_log set details = details || '{{\"content_hash\": \"{hash}\"}}'
                 where document_id = (select id from {one}s where document_number = '{name}')
                     and details ? 'content_hash'"
        );
        let write = sqlx::raw_sql(AssertSqlSafe(write));
        admin.execute(write).await.unwrap();
    }

    /// As if a document or a receipt was issued before there were sheets.
    pub async fn is_from_before_sheets(&self, admin: &mut PgConnection, one: &str, name: &str) {
        let id = format!("(select id from {one}s where document_number = '{name}')");
        let gone = format!(
            "delete from {one}_sheets where {one}_id = {id};
             update {one}s set sheet_hash = null where id = {id};
             insert into series_before_sheets
                 select company_id, series_id, number from {one}s where id = {id}
                 on conflict (company_id, series_id) do update set last_number = excluded.last_number"
        );
        let gone = sqlx::raw_sql(AssertSqlSafe(gone));
        admin.execute(gone).await.unwrap();
        self.hash_again(admin, one, name).await;
    }

    /// As if the series only had them after this document.
    pub async fn had_no_sheets(&self, document: &Document) {
        self.tamper(&format!(
            "insert into series_before_sheets values ('{}', '{}', {})
             on conflict (company_id, series_id) do update set last_number = excluded.last_number",
            document.company_id, document.series_id, document.number
        ))
        .await;
    }

    /// Changes a document and works out its new hash, as someone who knows this code would.
    pub async fn replace(&self, document: &mut Document) {
        // As one from before this existed, which has no sheet either. A new one can't be like that.
        if document.exact_amounts.is_none() && document.sheet_hash.take().is_some() {
            let gone = format!(
                "delete from document_sheets where document_id = '{}'",
                document.id
            );
            self.tamper(&gone).await;
            self.had_no_sheets(document).await;
        }
        document.content_hash = String::new();
        let hash = Sha256::digest(serde_json::to_vec(document).unwrap());
        document.content_hash = hash.iter().map(|byte| format!("{byte:02x}")).collect();
        let Document {
            id,
            net,
            vat,
            gross,
            taxes,
            exact_amounts,
            sheet_hash,
            signature,
            key_version,
            content_hash,
            ..
        } = document;
        let taxes = serde_json::to_string(taxes).unwrap();
        let exact = match exact_amounts {
            Some(exact) => exact.to_string(),
            None => {
                let mut admin = self.server.connect(ADMIN).await;
                let drop = "alter table documents drop constraint if exists documents_are_exact";
                admin.execute(drop).await.unwrap();
                "null".into()
            }
        };
        let sheet = match sheet_hash {
            Some(hash) => format!("'{hash}'"),
            None => "null".into(),
        };
        self.tamper(&format!(
            "update documents set net = {net}, vat = {vat}, gross = {gross}, taxes = '{taxes}',
                 exact_amounts = {exact}, sheet_hash = {sheet},
                 signature = '{signature}',
                 key_version = {key_version},
                 content_hash = '\\x{content_hash}'
             where id = '{id}'"
        ))
        .await;
    }

    /// Changes rows as whoever runs the installation. The application can't write in every table, and this
    /// account can't see every one: without rows to change, the test would prove nothing.
    pub async fn as_owner(&self, sql: &str) {
        let mut owner = self.server.connect(OWNER).await;
        assert!(
            self.company.run(&mut owner, sql).await.unwrap() > 0,
            "{sql}"
        );
    }

    /// Calls the function of the database directly, some seconds away from now.
    pub async fn save(&mut self, document: &Document, seconds: i64) -> Result<u64, String> {
        let result = self
            .company
            .run(&mut self.app, &saving(document, seconds, &self.signing))
            .await;
        result.map_err(message)
    }

    /// Saves an invoice as the versions without a limit of lines or of letters did. Each line is one unit
    /// at 1 euro. It comes after another one of the first series, with the same date.
    pub async fn old_invoice(&mut self, lines: u16, letters: &str) -> Document {
        let draft = self.company.draft(&mut self.app).await;
        // The database compares them with the records.
        let odd = format!(
            "update customers set name = name || '{letters}' where id = '{}';
             update products set unit = unit || '{letters}' where id = '{}'",
            self.company.customer, self.company.product
        );
        self.company.run(&mut self.app, &odd).await.unwrap();
        let shown = self
            .issuer
            .draft(self.company.id, &self.company.ana, draft)
            .await
            .unwrap();
        let last = "select issued_json(id) -> 'document' from documents
            where document_number like 'FT A/%' order by number desc limit 1";
        let last: sqlx::types::Json<Document> = self.company.get(&mut self.app, last).await;
        let mut document = last.0;
        let previous_signature = Some(document.signature.clone());
        // They have no sheet either.
        let mut admin = self.server.connect(ADMIN).await;
        let before = "alter table documents disable trigger has_its_sheet";
        admin.execute(before).await.unwrap();
        document.sheet_hash = None;
        let begin = AssertSqlSafe(self.company.begin());
        self.app.execute(begin).await.unwrap();
        let now = "select to_char(now() at time zone 'Europe/Lisbon', 'YYYY-MM-DD\"T\"HH24:MI:SS'),
            floor(extract(epoch from now()))::bigint";
        let now = self.app.fetch_one(now).await.unwrap();
        document.id = draft;
        document.number += 1;
        document.document_number = format!("FT A/{}", document.number);
        document.atcud = format!("AAAAAAAA-{}", document.number);
        document.system_entry_date = now.get(0);
        document.saved_at = now.get(1);
        let customer = shown.customer.unwrap();
        document.customer_id = Some(customer.id);
        document.customer_code = customer.code;
        document.customer_nif = customer.nif.unwrap_or("999999990".into());
        document.customer_name = customer.name;
        document.customer_address = customer.address;
        document.customer_city = customer.city;
        document.customer_postal_code = customer.postal_code;
        document.customer_country = customer.country;
        let cents = |amount: u32| format!("{}.{:02}", amount / 100, amount % 100);
        let net = u32::from(lines) * 100;
        let vat = u32::from(lines) * 23;
        document.net = cents(net);
        document.vat = cents(vat);
        document.gross = cents(net + vat);
        document.taxes.truncate(1);
        document.taxes[0].vat_category = "NOR".into();
        document.taxes[0].vat_percent = "23".into();
        document.taxes[0].base = cents(net);
        document.taxes[0].vat = cents(vat);
        document.lines.truncate(1);
        let mut line = document.lines.remove(0);
        line.quantity = "1".into();
        line.unit_price = "1".into();
        line.discount_percent = "0".into();
        line.tax_point_date = document.date.clone();
        line.vat_category = "NOR".into();
        line.vat_percent = "23".into();
        line.exemption_code = None;
        line.exemption_mention = None;
        line.unit += letters;
        line.description += letters;
        document.lines = vec![line; lines.into()];
        for (number, line) in (1..).zip(&mut document.lines) {
            line.line_number = number;
        }
        let signer = self.signing.signer();
        let signed = signer.sign(&SignRequest {
            date: document.date.clone(),
            system_entry_date: document.system_entry_date.clone(),
            number: document.document_number.clone(),
            gross: document.gross.clone(),
            previous_signature,
        });
        document.signature = signed.unwrap();
        document.content_hash = String::new();
        let hash = Sha256::digest(serde_json::to_vec(&document).unwrap());
        document.content_hash = hash.iter().map(|byte| format!("{byte:02x}")).collect();
        self.had_no_sheets(&document).await;
        sqlx::query("select issue_document_with_sheet($1, $2::bytea, null)")
            .bind(sqlx::types::Json(&document))
            .bind(self.signing.key_text())
            .execute(&mut self.app)
            .await
            .unwrap();
        self.app.execute("commit").await.unwrap();
        let after = "alter table documents enable trigger has_its_sheet";
        admin.execute(after).await.unwrap();
        let right = format!(
            "update customers set name = replace(name, '{letters}', '') where id = '{}';
             update products set unit = replace(unit, '{letters}', '') where id = '{}'",
            self.company.customer, self.company.product
        );
        self.company.run(&mut self.app, &right).await.unwrap();
        document
    }

    /// How many rows were read since the server started, with all that the only connection of this pool read until now.
    /// Without the ones that say who is asking: those are read more than once in each query, but they are always the same
    /// few. The other connections may still add a few of their own.
    pub async fn rows_read_by(&self, readers: &PgPool) -> i64 {
        readers.execute(TELL_WHAT_IT_READ).await.unwrap();
        self.rows_counted().await
    }

    /// The same, with what each connection already said with [`TELL_WHAT_IT_READ`], or when it ended.
    pub async fn rows_counted(&self) -> i64 {
        let mut admin = self.server.connect(ADMIN).await;
        let read = "select sum(coalesce(seq_tup_read, 0) + coalesce(idx_tup_fetch, 0))::bigint
            from pg_stat_user_tables
            where relname not in ('sessions', 'sign_ins', 'memberships')";
        self.company.get(&mut admin, read).await
    }

    pub async fn is_stopped(&self) -> bool {
        // In the second series, where nothing was changed.
        let mut app = self.server.connect(APP).await;
        let draft = self.company.draft_in(&mut app, 1).await;
        matches!(self.try_issue(draft).await, Err(IssueError::Stopped))
    }
}

/// Saves a document without the application, some seconds away from now, with the sheet that it had.
pub fn saving(document: &Document, seconds: i64, signing: &Signing) -> String {
    let json = serde_json::to_string(document).unwrap();
    let key = signing.key_text();
    format!(
        "select issue_document_with_sheet(jsonb_set('{json}', '{{saved_at}}',
             to_jsonb(floor(extract(epoch from now()))::bigint + {seconds})), '{key}', (
                 select sheet from document_sheets where sheet_hash_of(sheet) = '{}' limit 1
             ))",
        document.sheet_hash.as_deref().unwrap_or_default()
    )
}

/// Whether it makes sense to ask again after Postgres or the signing program died, or because someone
/// else was faster.
pub fn may_pass(error: &IssueError) -> bool {
    match error {
        IssueError::Busy | IssueError::DraftChanged | IssueError::Signer(_) => true,
        // Class 57 is a server that is stopping or starting.
        IssueError::Database(error) => error
            .as_database_error()
            .is_none_or(|error| error.code().is_some_and(|code| code.starts_with("57"))),
        _ => false,
    }
}

pub fn message(error: sqlx::Error) -> String {
    error.as_database_error().unwrap().message().to_string()
}

/// The hash of a document, as someone who knows this code would work it out.
pub fn document_hash(document: &Document) -> String {
    let content = Document {
        content_hash: String::new(),
        ..document.clone()
    };
    let hash = Sha256::digest(serde_json::to_vec(&content).unwrap());
    hash.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The same for a receipt.
fn receipt_hash(receipt: &Receipt) -> String {
    let content = Receipt {
        content_hash: String::new(),
        ..receipt.clone()
    };
    let hash = Sha256::digest(serde_json::to_vec(&content).unwrap());
    hash.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The hash of a cancellation, as someone who knows this code would work it out.
pub fn cancellation_hash(cancellation: &Cancellation) -> String {
    let content = Cancellation {
        content_hash: String::new(),
        ..cancellation.clone()
    };
    let hash = Sha256::digest(serde_json::to_vec(&content).unwrap());
    hash.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Most tests aren't about what someone saw before issuing a receipt.
pub trait IssueAsSeen {
    /// Issues it as if they had seen what there is now.
    async fn issue_as_seen(
        &self,
        request: ReceiptRequest<'_>,
    ) -> Result<IssuedReceipt, ReceiptError>;
}

impl IssueAsSeen for Issuer {
    async fn issue_as_seen(
        &self,
        request: ReceiptRequest<'_>,
    ) -> Result<IssuedReceipt, ReceiptError> {
        let with = |seen| ReceiptRequest {
            seen: Some(seen),
            ..request
        };
        // Asking also finds what was changed, and stops the company. So it only asks if that is all that is missing, or
        // nothing would prove that issuing finds it too.
        match self.issue_receipt(with("")).await {
            Err(ReceiptError::Changed) => {}
            result => return result,
        }
        let ReceiptRequest {
            company,
            session,
            receipt,
            content,
            ..
        } = request;
        let check = self.check_receipt(company, session, receipt, content).await;
        // Someone else may have issued it in the meantime.
        let seen = check.map(|it| it.fingerprint).unwrap_or_default();
        self.issue_receipt(with(&seen)).await
    }
}

/// Of these notes, the ones with a total of zero and the first of the others. Without them, what is left of the total of
/// the invoice has no room for all the VAT that is left.
pub fn worth_nothing_and_one_more(notes: &[Document]) -> Vec<Uuid> {
    let (nothing, others): (Vec<_>, Vec<_>) = notes.iter().partition(|it| it.gross == "0.00");
    let found = nothing.into_iter().chain(others.into_iter().take(1));
    found.map(|it| it.id).collect()
}

/// One of the programs of Postgres that whoever keeps copies uses.
fn postgres(program: &str, folder: &Path, arguments: &[&str]) {
    let mut command = Command::new(program);
    command
        .args(["--host", folder.to_str().unwrap(), "--username", ADMIN])
        .args(arguments);
    let output = command.output().unwrap();
    let said = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{program}: {said}");
}

/// A copy of the whole database, as whoever keeps them makes it.
pub fn dump(it: &Setup, name: &str) -> PathBuf {
    let file = it.server.folder().join(name);
    let to = file.to_str().unwrap();
    postgres(
        "pg_dump",
        it.server.folder(),
        &["-Fc", "-f", to, "open_fatura"],
    );
    file
}

pub fn put_back(it: &Setup, file: &Path, options: &[&str]) {
    let mut arguments = options.to_vec();
    arguments.push(file.to_str().unwrap());
    postgres("pg_restore", it.server.folder(), &arguments);
}

/// Compares every document, as it's read now, with the text that the function of 0034 gave. The hash of each one comes
/// from this text, so a single letter would stop every company. Gives how many there are.
///
/// Whoever adds something to a document changes `document_read`, and says here what is new.
pub async fn read_as_before(server: &Server) -> i64 {
    let migration = include_str!("../../migrations/0034_invoice_receipts.sql");
    let start = "create or replace function document_json(";
    let from = &migration[migration.find(start).unwrap() + start.len()..];
    let old = &from[..from.find(");\n\n").unwrap() + 2];
    let mut admin = server.connect(ADMIN).await;
    let made = format!("create function as_in_0034({old}");
    admin.execute(AssertSqlSafe(made)).await.unwrap();
    let companies: Vec<Uuid> = sqlx::query_scalar("select id from companies")
        .fetch_all(&mut admin)
        .await
        .unwrap();
    let mut all = 0;
    for company in companies {
        let set = format!("set open_fatura.company_id = '{company}'");
        admin.execute(AssertSqlSafe(set)).await.unwrap();
        let read = "select document_number, as_in_0034(d)::text, document_json(d)::text,
                (select document from document_read(d))::text
            from documents d where company_id = current_company()";
        let read: Vec<(String, String, String, String)> =
            sqlx::query_as(read).fetch_all(&mut admin).await.unwrap();
        for (number, before, one, many) in read {
            assert_eq!(one, before, "{number}");
            assert_eq!(many, before, "{number}");
            all += 1;
        }
    }
    // Some tests look at every function that there is.
    let gone = "drop function as_in_0034(documents)";
    admin.execute(gone).await.unwrap();
    all
}
