// SPDX-License-Identifier: AGPL-3.0-or-later
//! Stands between the program and Postgres, and knows which connections the program has. Postgres can't say it: it still
//! shows a connection for a while after the program closed it.

use super::{Config, Outside};
use crate::config::Database;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{ErrorKind, Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{JoinHandle, sleep, spawn};
use std::time::Duration;

const SOCKET: &str = ".s.PGSQL.5432";

pub(super) struct Through {
    database: Database,
    seen: Arc<Mutex<Vec<Event>>>,
    ends: Arc<AtomicBool>,
    passing: Option<JoinHandle<()>>,
}

/// Which connection it is, and its account and its database when it starts. When the program closes it, `None`.
type Event = (usize, Option<(String, String)>);

impl Through {
    /// In a folder with this name, next to the one of Postgres.
    pub fn new(postgres: &Path, outside: &Outside, name: &str) -> Self {
        let folder = postgres.join(name);
        fs::create_dir(&folder).unwrap();
        let listener = UnixListener::bind(folder.join(SOCKET)).unwrap();
        listener.set_nonblocking(true).unwrap();
        let (seen, ends) = (Arc::default(), Arc::default());
        let all = All {
            listener,
            postgres: postgres.join(SOCKET),
            links: Vec::new(),
            next: 0,
            seen: Arc::clone(&seen),
        };
        let passing = spawn({
            let ends = Arc::clone(&ends);
            move || all.pass_until(&ends)
        });
        let folder = folder.to_str().unwrap().replace('/', "%2F");
        let variables = [
            ("ORIGIN", super::HERE.into()),
            (
                "DATABASE",
                format!("postgres://{folder}/open_fatura").into(),
            ),
            ("SIGNING", outside.signing.clone().into_os_string()),
            ("PRINTING", outside.printing.clone().into_os_string()),
            ("KEYS", outside.keys.clone().into_os_string()),
        ];
        let variables =
            variables.map(|(name, value)| (format!("OPEN_FATURA_{name}").into(), value));
        Self {
            database: Config::read(variables).unwrap().outside.database,
            seen,
            ends,
            passing: Some(passing),
        }
    }

    /// For the program to come through here.
    pub fn database(&self) -> Database {
        self.database.clone()
    }

    /// To ask later for what came after this.
    pub fn now(&self) -> usize {
        self.seen.lock().unwrap().len()
    }

    /// The most companies that had connections at the same time with one of these accounts, since `from`. A connection
    /// that nobody uses also counts, until the program closes it.
    pub fn most(&self, accounts: &[&str], from: usize) -> usize {
        let seen = self.seen.lock().unwrap();
        let (mut open, mut most) = (BTreeMap::new(), 0);
        for (place, (link, who)) in seen.iter().enumerate() {
            match who {
                Some((account, database))
                    if accounts.contains(&&**account) && database.starts_with("open_fatura") =>
                {
                    open.insert(*link, database);
                }
                _ => {
                    open.remove(link);
                }
            }
            if place >= from {
                most = most.max(BTreeSet::from_iter(open.values()).len());
            }
        }
        most
    }
}

impl Drop for Through {
    fn drop(&mut self) {
        self.ends.store(true, Ordering::Relaxed);
        if let Some(passing) = self.passing.take() {
            let _ = passing.join();
        }
    }
}

struct All {
    listener: UnixListener,
    postgres: PathBuf,
    links: Vec<Link>,
    next: usize,
    seen: Arc<Mutex<Vec<Event>>>,
}

struct Link {
    number: usize,
    program: UnixStream,
    postgres: UnixStream,
    to_postgres: Vec<u8>,
    to_program: Vec<u8>,
    /// The first message, until it's all here.
    start: Option<Vec<u8>>,
}

impl All {
    fn pass_until(mut self, ends: &AtomicBool) {
        while !ends.load(Ordering::Relaxed) {
            // What the program closed before it opens another one is already here, and stops counting first.
            let new = self.listener.accept();
            let mut has_moved = new.is_ok();
            self.links.retain_mut(|link| {
                let moved = link.pass(&self.seen);
                has_moved |= moved != Some(false);
                moved.is_some()
            });
            if let Ok((program, _)) = new {
                let postgres = UnixStream::connect(&self.postgres).unwrap();
                program.set_nonblocking(true).unwrap();
                postgres.set_nonblocking(true).unwrap();
                self.links.push(Link {
                    number: self.next,
                    program,
                    postgres,
                    to_postgres: Vec::new(),
                    to_program: Vec::new(),
                    start: Some(Vec::new()),
                });
                self.next += 1;
            }
            if !has_moved {
                sleep(Duration::from_micros(100));
            }
        }
    }
}

impl Link {
    /// Whether something moved. `None` if one of them closed it.
    fn pass(&mut self, seen: &Mutex<Vec<Event>>) -> Option<bool> {
        let before = self.to_postgres.len();
        let is_there = take(&mut self.program, &mut self.to_postgres);
        if let Some(start) = &mut self.start {
            start.extend(&self.to_postgres[before..]);
            if let Some(who) = who_starts(start) {
                self.start = None;
                seen.lock().unwrap().push((self.number, who));
            }
        }
        let answers = take(&mut self.postgres, &mut self.to_program);
        let moved = !self.to_postgres.is_empty() || !self.to_program.is_empty();
        let gives = give(&mut self.postgres, &mut self.to_postgres);
        let is_given = give(&mut self.program, &mut self.to_program);
        if is_there && answers && gives && is_given {
            return Some(moved);
        }
        seen.lock().unwrap().push((self.number, None));
        None
    }
}

/// The account and the database of the first message, once it's all here
/// (<https://www.postgresql.org/docs/18/protocol-message-formats.html>, `StartupMessage`). The first `None` is for one that
/// isn't, and the second for one that asks for something else.
fn who_starts(start: &[u8]) -> Option<Option<(String, String)>> {
    let long = u32::from_be_bytes(start.get(..4)?.try_into().unwrap()) as usize;
    let mut texts = start
        .get(8..long)?
        .split(|it| *it == 0)
        .map(|it| String::from_utf8_lossy(it).into_owned());
    let mut said = BTreeMap::new();
    while let (Some(name), Some(value)) = (texts.next(), texts.next()) {
        said.insert(name, value);
    }
    Some(said.remove("user").zip(said.remove("database")))
}

/// Everything that is there by now. `false` if the other side closed it.
fn take(from: &mut UnixStream, to: &mut Vec<u8>) -> bool {
    let mut part = [0; 16 * 1024];
    loop {
        match from.read(&mut part) {
            Ok(0) => return false,
            Ok(size) => to.extend(&part[..size]),
            Err(error) if error.kind() == ErrorKind::WouldBlock => return true,
            Err(error) if error.kind() == ErrorKind::Interrupted => {}
            Err(_) => return false,
        }
    }
}

/// What it takes by now. `false` if nobody is there.
fn give(to: &mut UnixStream, from: &mut Vec<u8>) -> bool {
    while !from.is_empty() {
        match to.write(from) {
            Ok(size) => drop(from.drain(..size)),
            Err(error) if error.kind() == ErrorKind::WouldBlock => return true,
            Err(error) if error.kind() == ErrorKind::Interrupted => {}
            Err(_) => return false,
        }
    }
    true
}
