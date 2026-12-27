// SPDX-License-Identifier: AGPL-3.0-or-later
use serde::{Deserialize, Deserializer, Serialize};
use std::fmt;

/// An exact amount, quantity or percentage, such as `12.50`. It's always text: as a number, a
/// browser would round it.
///
/// It takes any text. The server says which ones it can't save or issue, with the line and the field
/// of each one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Decimal(pub String);

/// A day, as `YYYY-MM-DD`. Also any text, for the same reason as in `Decimal`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Day(pub String);

/// A password or a code that is used once. It never shows in a log, and no answer can have one.
#[derive(Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(test, derive(Serialize, ts_rs::TS))]
pub struct Secret(String);

impl Secret {
    /// The text itself. Never log it.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret")
    }
}

/// Reads a field that can be `null`. By itself, Serde takes a missing one for `null` too.
pub(crate) fn nullable<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    deserializer: D,
) -> Result<Option<T>, D::Error> {
    Option::deserialize(deserializer)
}
