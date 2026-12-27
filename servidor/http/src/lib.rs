// SPDX-License-Identifier: AGPL-3.0-or-later
//! Answers the screens, as docs/contrato.md says. How it works, and what is still missing, is in
//! docs/servidor-http.md.

mod answer;
mod app;
mod asked;
mod config;
mod log;
mod screens;
mod serve;
mod session;
mod stream;
#[cfg(test)]
mod tests;
mod work;

pub use config::{Config, Origin};

use screens::Screens;
use serve::{Limits, serve};
use std::sync::Arc;
use tokio::select;
use tokio::signal::unix::{SignalKind, signal};
use work::Work;

/// Runs until someone asks it to stop, with Ctrl-C or SIGTERM. The reason why it can't is in Portuguese.
#[tokio::main]
pub async fn start(config: Config) -> Result<(), String> {
    log::hide_panic_messages();
    let result = run(config).await;
    log::finish();
    result
}

async fn run(config: Config) -> Result<(), String> {
    log::start().map_err(|error| format!("Não foi possível abrir os registos: {error}."))?;
    let screens = match &config.screens {
        Some(folder) => Screens::load(folder)?,
        None => Screens::default(),
    };
    // Before it takes anything, or a signal at the wrong time would end it at once.
    let failed = |error| format!("Não foi possível preparar o programa para parar: {error}.");
    let mut terminate = signal(SignalKind::terminate()).map_err(failed)?;
    let mut interrupt = signal(SignalKind::interrupt()).map_err(failed)?;
    let failed = |error| format!("Não foi possível usar {}: {error}.", config.listen);
    let listener = stream::listen(config.listen).map_err(failed)?;
    log::ready(listener.local_addr().map_err(failed)?);
    let limits = Limits::default();
    let work = Arc::new(Work::new(limits.requests, limits.answer));
    let router = app::router(config.origin, screens, limits, Arc::clone(&work));
    let stop = async {
        select! {
            _ = terminate.recv() => {}
            _ = interrupt.recv() => {}
        }
    };
    serve(listener, router, work, limits, stop).await;
    Ok(())
}
