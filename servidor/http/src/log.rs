// SPDX-License-Identifier: AGPL-3.0-or-later
//! The log goes to the error output, without the time, which whoever keeps it adds.
//!
//! What came in a request never goes there: not the body, a cookie, or the address, where someone can
//! have written anything. The functions only take what the program itself wrote, or what is in its
//! configuration, so that this can't be forgotten. No library writes here either, because nothing
//! collects what they say.
//!
//! Whoever reads the log can stop doing it, and then writing takes forever. So the lines wait in a queue
//! for a thread that does nothing else, and nobody else ever waits for them.

use crate::config::Origin;
use open_fatura_servidor_contract::{Code, Spec};
use std::collections::VecDeque;
use std::io::{self, Write};
use std::net::SocketAddr;
use std::panic::{self, Location};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};
use uuid::Uuid;

/// Lines that can be waiting. The next ones are lost, and only counted.
const MOST_LINES: usize = 10_000;

static LOG: Queue = Queue::new();

struct Queue {
    waiting: Mutex<Waiting>,
    changed: Condvar,
}

struct Waiting {
    lines: VecDeque<String>,
    lost: u64,
    /// The thread took some lines, and is still writing them.
    writing: bool,
}

impl Queue {
    const fn new() -> Self {
        Self {
            waiting: Mutex::new(Waiting {
                lines: VecDeque::new(),
                lost: 0,
                writing: false,
            }),
            changed: Condvar::new(),
        }
    }

    fn waiting(&self) -> MutexGuard<'_, Waiting> {
        self.waiting.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn add(&self, line: String) {
        let mut waiting = self.waiting();
        if waiting.lines.len() < MOST_LINES {
            waiting.lines.push_back(line);
        } else {
            waiting.lost += 1;
        }
        self.changed.notify_all();
    }

    /// Writes the lines, forever.
    fn write_to(&self, mut output: impl Write) {
        let mut waiting = self.waiting();
        loop {
            let is_empty = |it: &mut Waiting| it.lines.is_empty() && it.lost == 0;
            waiting = self
                .changed
                .wait_while(waiting, is_empty)
                .unwrap_or_else(PoisonError::into_inner);
            let lines = std::mem::take(&mut waiting.lines);
            let lost = std::mem::take(&mut waiting.lost);
            waiting.writing = true;
            drop(waiting);
            // If there is nobody on the other side, there is nobody to tell.
            for line in lines {
                let _ = writeln!(output, "{line}");
            }
            if lost > 0 {
                let _ = writeln!(output, "{lost} lines were lost here");
            }
            waiting = self.waiting();
            waiting.writing = false;
            self.changed.notify_all();
        }
    }

    /// Waits until everything is written, but no longer than this.
    fn finish(&self, limit: Duration) {
        let is_busy = |it: &mut Waiting| it.writing || it.lost > 0 || !it.lines.is_empty();
        let _ = self
            .changed
            .wait_timeout_while(self.waiting(), limit, is_busy);
    }
}

#[cfg(test)]
thread_local! {
    /// By this thread, which is all of a test with only one.
    pub(crate) static WRITTEN: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

fn write(line: String) {
    // Only shows if the test fails.
    #[cfg(test)]
    {
        eprintln!("{line}");
        WRITTEN.with_borrow_mut(|it| it.push(line));
    }
    #[cfg(not(test))]
    LOG.add(line);
}

/// Without this, the lines only wait.
pub(crate) fn start() -> io::Result<()> {
    let name = "log".to_string();
    let run = || LOG.write_to(io::stderr());
    thread::Builder::new().name(name).spawn(run).map(drop)
}

/// Gives the last lines some time to leave. Call it just before the program ends.
pub(crate) fn finish() {
    LOG.finish(Duration::from_secs(1));
}

pub(crate) fn note(what: &'static str) {
    write(what.into());
}

/// Where it waits for requests, which isn't always what was asked: port 0 is any that is free.
pub(crate) fn ready(address: SocketAddr) {
    write(format!("ready at {address}"));
}

/// Only the kind of error, which is one of a few names.
pub(crate) fn failure(what: &'static str, error: &io::Error) {
    write(format!("{what}: {}", error.kind()));
}

/// By default, Rust writes the message of a panic, which can have a value that nobody expected. The
/// place is enough to find it.
pub(crate) fn hide_panic_messages() {
    panic::set_hook(Box::new(|panic| {
        let place = panic.location().map_or("?", Location::file);
        let line = panic.location().map_or(0, Location::line);
        write(format!("panic at {place}:{line}"));
    }));
}

/// Why something failed, in words that are safe to keep.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Cause(String);

impl From<&'static str> for Cause {
    fn from(what: &'static str) -> Self {
        Self(what.into())
    }
}

impl From<&sqlx::Error> for Cause {
    /// Only the code of the error and the name of the rule that refused it, which come from the tables and
    /// not from what is in them. Everything else that Postgres says can have the row that failed.
    fn from(error: &sqlx::Error) -> Self {
        let is_name = |text: &str| {
            let right = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'_';
            text.len() <= 63 && text.bytes().all(right)
        };
        let name = |text: Option<&str>| text.filter(|it| is_name(it)).unwrap_or("?").to_string();
        Self(match error {
            sqlx::Error::Database(error) => {
                let (code, rule) = (error.code(), error.constraint());
                let rule = rule.map(|rule| format!(", {}", name(Some(rule))));
                format!(
                    "Postgres {}{}",
                    name(code.as_deref()),
                    rule.unwrap_or_default()
                )
            }
            sqlx::Error::Io(error) => format!("the connection to Postgres: {}", error.kind()),
            sqlx::Error::PoolTimedOut => "no connection to Postgres in time".into(),
            sqlx::Error::PoolClosed => "the program is stopping".into(),
            sqlx::Error::Configuration(_) => "the configuration of Postgres".into(),
            _ => "an answer from Postgres that nobody expected".into(),
        })
    }
}

/// The same as [`note`], with why.
pub(crate) fn note_why(what: &'static str, cause: &Cause) {
    write(format!("{what}: {}", cause.0));
}

/// Every minute, or whoever looks at the log wouldn't know that it still waits. In Portuguese, as every reason
/// why the program doesn't start.
pub(crate) fn waiting(reason: &'static str) {
    write(format!("À espera do Postgres. {reason}"));
}

/// A document of this company was changed. The identifier comes from the database, and says nothing about
/// whose it is.
pub(crate) fn stopped(company: Uuid, problems: usize) {
    write(format!(
        "company {company} is stopped: {problems} problems in its documents, in integrity_failures. \
         To describe them to whoever maintains the program: open-fatura describe-stopped-company"
    ));
}

/// Its database can't be used, and the others go on. The name says nothing about whose it is, and the reason is one of
/// ours, in Portuguese.
pub(crate) fn company_wrong(database: &str, reason: &str) {
    write(format!(
        "A base de dados {database} não se pode usar. {reason}"
    ));
}

/// The name of the database says nothing about whose it is. The others can be missing it too.
pub(crate) fn mistakes_not_found(database: &str) {
    write(format!(
        "a search with a spelling mistake finds nothing in the database {database}, because fuzzystrmatch isn't in its \
         schema public. If it isn't installed, install the package with the extensions of Postgres \
         (postgresql-contrib, in some systems) and run open-fatura migrate again. If Postgres still refuses it, an \
         administrator can run in the database {database}, and in the one of each other company: create extension \
         fuzzystrmatch schema public. If it's in another schema: alter extension fuzzystrmatch set schema public"
    ));
}

/// Nobody deletes the database of a company by accident without this.
pub(crate) fn company_gone(company: Uuid) {
    write(format!("company {company} has no database any more"));
}

/// The file that says which companies there should be can't be used, or there is none.
pub(crate) fn nobody_counts(reason: &str) {
    write(format!(
        "Se a base de dados de uma empresa desaparecer com o programa parado, ninguém dá por isso. {reason}"
    ));
}

/// It should be there, and it was not found. Someone deleted its database, gave it another name or didn't bring it
/// from another server. Or it's one that can't be read, and then an old copy would only make it worse.
pub(crate) fn company_lost(company: Uuid, is_there_unread: bool) {
    let what_to_do = match is_there_unread {
        true => {
            "Pode ser uma das que não se conseguem ler: veja primeiro essas, e não reponha nenhuma cópia até saber."
        }
        false => {
            "Se mudou de nome ou ficou noutro servidor, traga essa. Se só houver uma cópia, reponha-a e corra: \
             open-fatura use-restored-copy. Só se foi apagada ou posta de lado de propósito, tire a linha dela do ficheiro. Está em \
             docs/servidor-http.md, em Uma empresa que desaparece."
        }
    };
    write(format!(
        "Falta a base de dados da empresa {company}, que está no ficheiro de OPEN_FATURA_COMPANIES. {what_to_do}"
    ));
}

pub(crate) fn company_back(company: Uuid) {
    write(format!(
        "A base de dados da empresa {company} já não falta."
    ));
}

/// It works as the others, but nobody would notice if it disappeared.
pub(crate) fn company_not_listed(company: Uuid) {
    write(format!(
        "A empresa {company} não está no ficheiro de OPEN_FATURA_COMPANIES. Acrescente-lhe uma linha com este \
         identificador, ou ninguém dá por ela se a base de dados desaparecer."
    ));
}

pub(crate) fn not_checked(company: Uuid, cause: &Cause) {
    write(format!("company {company} wasn't checked: {}", cause.0));
}

pub(crate) fn unproved_key(version: u32) {
    write(format!(
        "no document proved yet which key version {version} is: nothing is issued with it"
    ));
}

pub(crate) fn checked(companies: usize) {
    write(format!("checked the documents of {companies} companies"));
}

/// One request, from the moment it gets here.
#[derive(Debug, Clone)]
pub(crate) struct Entry {
    spec: Spec,
    started: Instant,
    here: Origin,
    /// The `support_id` of an internal error.
    pub id: Uuid,
    /// The same for every copy: whoever does it and whoever waits for it can both give up.
    given_up: Arc<AtomicBool>,
}

impl Entry {
    pub fn new(spec: Spec, here: &Origin) -> Self {
        Self {
            spec,
            started: Instant::now(),
            here: here.clone(),
            id: Uuid::new_v4(),
            given_up: Arc::default(),
        }
    }

    /// Whether this is the first one to give up. The other doesn't say it again, whichever clock was late.
    pub fn is_first_to_give_up(&self) -> bool {
        !self.given_up.swap(true, Ordering::Relaxed)
    }

    /// The address is the one in the table, with the names of the parameters and not their values.
    pub fn end(&self, status: u16, code: Option<Code>, cause: Option<&Cause>) {
        let (method, path) = (self.spec.method.name(), self.spec.path);
        let time = self.started.elapsed().as_millis();
        let id = self.id;
        let mut line = format!("{id} {method} {path} {status}");
        if let Some(code) = code {
            line += &format!(" {code:?}");
        }
        line += &format!(" {time} ms");
        if code == Some(Code::OtherSite) {
            // If nobody can use the program, this is the configuration to correct. It never says where the
            // request came from.
            line += &format!(": expected {}", self.here.as_str());
        }
        if let Some(Cause(cause)) = cause {
            line += &format!(": {cause}");
        }
        write(line);
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use std::sync::mpsc::{Receiver, Sender, channel};

    const LONG: Duration = Duration::from_secs(20);

    /// Says when something is being written, and only goes on when the test lets it.
    struct Slow {
        started: Sender<()>,
        go_on: Receiver<()>,
        written: Sender<String>,
    }

    impl Write for Slow {
        fn write(&mut self, part: &[u8]) -> io::Result<usize> {
            let _ = self.started.send(());
            let _ = self.go_on.recv();
            let _ = self.written.send(String::from_utf8_lossy(part).into());
            Ok(part.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn a_full_queue_loses_lines_and_says_how_many() {
        static QUEUE: Queue = Queue::new();
        let (started, has_started) = channel();
        let (go_on, wait) = channel();
        let (written, read) = channel();
        let output = Slow {
            started,
            go_on: wait,
            written,
        };
        thread::spawn(|| QUEUE.write_to(output));
        QUEUE.add("first".into());
        has_started.recv_timeout(LONG).unwrap();
        for _ in 0..MOST_LINES + 5 {
            QUEUE.add("other".into());
        }
        assert_eq!(QUEUE.waiting().lines.len(), MOST_LINES);
        // Whoever ends the program waits a little, and no longer.
        let start = Instant::now();
        QUEUE.finish(Duration::from_millis(50));
        assert!(start.elapsed() < LONG / 2);
        // Now everything goes out.
        drop(go_on);
        QUEUE.finish(LONG);
        let written: String = read.try_iter().collect();
        assert!(written.starts_with("first\nother\n"));
        assert_eq!(written.matches("other\n").count(), MOST_LINES);
        assert!(written.ends_with("other\n5 lines were lost here\n"));
    }
}
