// SPDX-License-Identifier: AGPL-3.0-or-later
//! Answers the screens, as docs/contrato.md says. How it works, and what is still missing, is in
//! docs/servidor-http.md.

mod answer;
mod app;
mod asked;
mod commands;
mod companies;
mod company;
mod config;
mod contact;
mod databases;
mod documents;
mod drafts;
mod emails;
#[cfg(any(test, feature = "example-producer"))]
mod example_mailer;
mod exports;
mod keys;
mod listed;
mod log;
mod people;
mod producer;
mod proposals;
mod receipts;
mod records;
mod refusals;
mod replacements;
mod screens;
mod sending;
mod serve;
mod services;
mod session;
mod stream;
#[cfg(test)]
mod tests;
mod trying;
mod work;

pub use commands::{Command, Ending, Options};
pub use config::{Around, Config, Database, KeyPlace, Origin, Outside};

use companies::Companies;
use screens::Screens;
use serve::{Limits, serve};
use services::{Rhythm, tell_if_stuck};
use std::io::Write;
use std::sync::Arc;
use std::time::Duration;
use tokio::select;
use tokio::signal::unix::{Signal, SignalKind, signal};
use tokio::task::JoinHandle;
use tokio::time::timeout;
use work::Work;

/// Runs until someone asks it to stop, with Ctrl-C or SIGTERM. The reason why it can't is in Portuguese.
#[tokio::main]
pub async fn start(config: Config) -> Result<(), String> {
    log::hide_panic_messages();
    let result = run(config).await;
    log::finish();
    result
}

/// Creates or updates the tables, and ends. The reason why it can't is in Portuguese.
#[tokio::main]
pub async fn update(database: Database) -> Result<String, String> {
    log::hide_panic_messages();
    log::start().map_err(no_log)?;
    let doing = databases::update_all(&database);
    let result = tell_if_stuck(&database, STUCK, doing, tell).await;
    log::finish();
    result
}

/// One command, and ends. The reason why it can't is in Portuguese.
#[tokio::main(flavor = "current_thread")]
pub async fn command(
    command: Command,
    options: Options,
    database: Database,
    around: Around,
) -> Result<Ending, String> {
    log::hide_panic_messages();
    log::start().map_err(no_log)?;
    let place = database.clone();
    let doing = commands::run(command, options, database, around);
    let result = tell_if_stuck(&place, STUCK, doing, tell).await;
    log::finish();
    result
}

/// Tries this version in copies of the companies, and says if it can be installed. The reason why it can't is in Portuguese.
#[tokio::main]
pub async fn try_update(place: KeyPlace) -> Result<Ending, String> {
    log::hide_panic_messages();
    log::start().map_err(no_log)?;
    let producer = producer::producer();
    let doing = trying::try_all(&place, &producer);
    let result = tell_if_stuck(&place.database, STUCK, doing, tell).await;
    log::finish();
    result
}

/// Gets the public keys back from the database, for someone to confirm, and says what to do with them. The
/// reason why it can't is in Portuguese.
#[tokio::main]
pub async fn recover_keys(place: KeyPlace) -> Result<(), String> {
    log::hide_panic_messages();
    log::start().map_err(no_log)?;
    let result = keys::recover(&place).await;
    log::finish();
    let written = writeln!(std::io::stdout(), "{}", result?);
    written.map_err(|error| format!("Não foi possível escrever: {}.", error.kind()))
}

/// How long before asking if the other machine stopped.
const STUCK: Duration = Duration::from_secs(10);

fn tell(what: &str) {
    let _ = writeln!(std::io::stderr(), "{what}");
}

fn no_log(error: std::io::Error) -> String {
    format!("Não foi possível abrir os registos: {error}.")
}

async fn run(config: Config) -> Result<(), String> {
    log::start().map_err(no_log)?;
    // Before Postgres, which may not start with the disk full.
    exports::delete_left_over(&config.outside.temporary);
    let screens = match &config.screens {
        Some(folder) => Screens::load(folder)?,
        None => Screens::default(),
    };
    // Before it takes anything, or a signal at the wrong time would end it at once.
    let mut stop = Stop::new()?;
    let companies = select! {
        biased;
        () = stop.asked() => return Ok(()),
        companies = Companies::open(&config.outside, producer::producer()) => companies?,
    };
    #[cfg(feature = "example-producer")]
    let companies = if config.example_emails {
        log::note(
            "EMAILS A FINGIR: nenhum sai deste computador. O endereço diz o que o programa responde.",
        );
        companies.sending_by(Arc::new(example_mailer::ExampleMailer))
    } else {
        companies
    };
    let companies = Arc::new(companies);
    let failed = |error| format!("Não foi possível usar {}: {error}.", config.listen);
    let listener = stream::listen(config.listen).map_err(failed)?;
    log::ready(listener.local_addr().map_err(failed)?);
    // The first check can take long, and nobody has to wait for it: issuing checks what it depends on.
    let watching = tokio::spawn({
        let companies = Arc::clone(&companies);
        async move { companies.watch(Rhythm::default()).await }
    });
    let limits = Limits::default();
    let work = Arc::new(Work::new(limits.requests, limits.longest));
    let router = app::router(
        config.origin,
        screens,
        config.contact,
        limits,
        Arc::clone(&work),
        Arc::clone(&companies),
    );
    serve(listener, router, work, limits, stop.asked()).await;
    wind_down(watching, companies.close(), limits.goodbye).await;
    Ok(())
}

/// Ends the check, which the next start does again, and lets go of Postgres. Only then says that it stopped,
/// because whoever reads the log takes that as the end.
///
/// A task that was aborted goes on until the next time it waits, and can still write. For the check, that is
/// at most one page of documents.
async fn wind_down(watching: JoinHandle<()>, close: impl Future<Output = ()>, limit: Duration) {
    watching.abort();
    let ending = async {
        let _ = watching.await;
        close.await;
    };
    let _ = timeout(limit, ending).await;
    log::note("stopped");
}

/// Ctrl-C and SIGTERM.
struct Stop {
    terminate: Signal,
    interrupt: Signal,
}

impl Stop {
    fn new() -> Result<Self, String> {
        let failed = |error| format!("Não foi possível preparar o programa para parar: {error}.");
        Ok(Self {
            terminate: signal(SignalKind::terminate()).map_err(failed)?,
            interrupt: signal(SignalKind::interrupt()).map_err(failed)?,
        })
    }

    async fn asked(&mut self) {
        select! {
            _ = self.terminate.recv() => {}
            _ = self.interrupt.recv() => {}
        }
    }
}
