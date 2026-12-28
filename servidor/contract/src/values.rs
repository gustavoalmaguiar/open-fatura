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

/// A password or a code that is used once, in what someone sends. It never shows in a log, and no answer can
/// have one: the only thing that an answer gives like this is a [`NewSecret`].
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

/// A code that was just made. Only the answer to whoever asked for it has it, and nobody can read it again. As
/// with a [`Secret`], it never shows in a log.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct NewSecret(String);

impl NewSecret {
    pub fn new(text: String) -> Self {
        Self(text)
    }
}

impl fmt::Debug for NewSecret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("NewSecret")
    }
}

/// Reads a field that can be `null`. By itself, Serde takes a missing one for `null` too.
pub(crate) fn nullable<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    deserializer: D,
) -> Result<Option<T>, D::Error> {
    Option::deserialize(deserializer)
}
