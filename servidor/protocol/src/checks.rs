// SPDX-License-Identifier: AGPL-3.0-or-later
//! What a program has to do for the server to work with it, whoever wrote it. Every signing program and
//! every printing program runs these in its own tests, so the ones that are only for tests can't say
//! something that the others don't.
//!
//! They talk to the program as the server does, from outside, and stop at the first thing that is wrong.
//! What only one program does, such as how it keeps the key, isn't here.
#![allow(clippy::unwrap_used)]

mod printing;
mod signing;

pub use printing::{QrCode, printing_program};
pub use signing::signing_program;
