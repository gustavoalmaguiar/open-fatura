// SPDX-License-Identifier: AGPL-3.0-or-later
//! Reads a `Sheet` in JSON and writes its PDF.
use open_fatura_impressao::print;
use open_fatura_servidor_protocol::printing::run;
use std::process::ExitCode;

fn main() -> ExitCode {
    run(print)
}
