// SPDX-License-Identifier: AGPL-3.0-or-later
//! Reads a `Sheet` in JSON and writes a PDF that nobody takes for an invoice.
use open_fatura_servidor_protocol::printing::run;
use open_fatura_testes::{only_to_develop, print};
use std::process::ExitCode;

only_to_develop!();

fn main() -> ExitCode {
    run(print)
}
