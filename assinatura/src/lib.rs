// SPDX-License-Identifier: AGPL-3.0-or-later
//! The signing program. It's apart from the rest so that no other program can read the private
//! key.
//!
//! It never signs a text it's given. It gets the fields of a document, and the engine checks them
//! and writes the text (Portaria n.º 363/2010, article 6).

mod key;
mod server;

pub use key::{KeyError, Signer, generate_key};
pub use server::serve;

use serde::{Deserialize, Serialize};

/// One line of JSON for each document to sign. The fields are the ones in
/// [`open_fatura_motor::SignedFields`].
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SignRequest {
    pub date: String,
    pub system_entry_date: String,
    pub number: String,
    /// The total with taxes, as text, such as `12.30`.
    pub gross: String,
    pub previous_signature: Option<String>,
}

/// One line of JSON for each request, in the same order.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    tag = "result"
)]
pub enum SignResponse {
    Signed { signature: String, key_version: u32 },
    Refused { reason: String },
}
