// SPDX-License-Identifier: AGPL-3.0-or-later
//! A Postgres server for each test, made on the spot. It needs the Postgres 18 programs in PATH.

use sqlx::postgres::{PgConnectOptions, PgConnection};
use sqlx::{AssertSqlSafe, Connection, Executor};
use std::fs;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

pub const ADMIN: &str = "postgres";
pub const OWNER: &str = "open_fatura_owner";
pub const APP: &str = "open_fatura_app";

/// Stops and goes away at the end of the test.
pub struct Server {
    folder: PathBuf,
    process: Child,
}

impl Server {
    /// A server with the accounts and an empty database.
    pub async fn empty() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        // Socket paths have to be short, about 100 characters.
        let folder = Path::new("/tmp").join(format!("ofs-{}-{number}", std::process::id()));
        // Whoever gets to the socket can run programs as whoever runs the tests.
        fs::DirBuilder::new().mode(0o700).create(&folder).unwrap();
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
            process: run(&folder),
            folder,
        };
        let mut admin = server.connect_to("postgres", ADMIN).await;
        let accounts = sqlx::raw_sql(include_str!("../../setup.sql"));
        admin.execute(accounts).await.unwrap();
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

    pub async fn connect(&self, account: &str) -> PgConnection {
        self.connect_to("open_fatura", account).await
    }

    async fn connect_to(&self, database: &str, account: &str) -> PgConnection {
        let options = PgConnectOptions::new_without_pgpass()
            .socket(&self.folder)
            .username(account)
            .database(database);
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
        // SIGQUIT: stop at once. What's in the folder doesn't matter any more.
        let _ = Command::new("kill")
            .args(["-QUIT", &self.process.id().to_string()])
            .status();
        let _ = self.process.wait();
        let _ = fs::remove_dir_all(&self.folder);
    }
}

fn run(folder: &Path) -> Child {
    Command::new("postgres")
        .arg("-D")
        .arg(folder.join("data"))
        .arg("-k")
        .arg(folder)
        .args(["-c", "listen_addresses=", "-c", "shared_buffers=16MB"])
        .stdout(Stdio::null())
        .stderr(fs::File::create(folder.join("log")).unwrap())
        .spawn()
        .unwrap()
}
