// SPDX-License-Identifier: AGPL-3.0-or-later
//! Reads a [`Sheet`] in JSON and writes its PDF.
use open_fatura_impressao::{Sheet, print};
use std::error::Error;
use std::io::{self, Read, Write};
use std::process::ExitCode;

/// No document gets near this. The longest that the server issues has 2000 lines.
const LARGEST_INPUT: u64 = 64 * 1024 * 1024;

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            let _ = writeln!(io::stderr(), "{error}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), Box<dyn Error>> {
    let mut input = Vec::new();
    io::stdin().take(LARGEST_INPUT).read_to_end(&mut input)?;
    let sheet: Sheet = serde_json::from_slice(&input)?;
    // All of it or nothing, so that half a file never looks like a document.
    let pdf = print(&sheet)?;
    io::stdout().write_all(&pdf)?;
    Ok(())
}
