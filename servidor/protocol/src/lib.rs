// SPDX-License-Identifier: AGPL-3.0-or-later
//! What the server says to the two programs that it doesn't do the work of: the one that signs and the one
//! that makes the PDF. Both sides use these types, so neither can change alone. How to write another
//! program is in docs/assinar-e-imprimir.md.
//!
//! There is no key here, and nothing that decides how a page looks.

#[cfg(feature = "checks")]
pub mod checks;
pub mod letters;
pub mod printing;
pub mod signing;
