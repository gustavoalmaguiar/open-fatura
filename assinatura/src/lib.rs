// SPDX-License-Identifier: AGPL-3.0-or-later
//! The signing program. It's apart from the rest so that no other program can read the private
//! key.
//!
//! It never signs a text it's given. It gets the fields of a document, and the engine checks them
//! and writes the text (Portaria n.º 363/2010, article 6). What it says to the server is in
//! `servidor/protocol/`.

mod key;
mod server;

pub use key::{KeyError, Signer, generate_key};
pub use open_fatura_servidor_protocol::signing::{SignRequest, SignResponse, listen};
pub use server::{Limits, serve};
