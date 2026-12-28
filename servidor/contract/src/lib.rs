// SPDX-License-Identifier: AGPL-3.0-or-later
//! What the server and the screens say to each other: the requests, their types and their errors.
//! `web/src/contract/` is made from here. How to change it is in docs/contrato.md.
//!
//! These types aren't the ones of the database. The hash of a document and the fingerprint of a
//! draft depend on the names in there, which can never change to please a screen.

mod problem;
mod requests;
#[cfg(test)]
mod tests;
mod types;
mod values;

pub use problem::{Code, FieldCode, FieldProblem, Problem, read};
pub use requests::{COMMON_ERRORS, Effect, Method, Request, Spec};
pub use types::*;
pub use values::{Day, Decimal, NewSecret, Secret};
