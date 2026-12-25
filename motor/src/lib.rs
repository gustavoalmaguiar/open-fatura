// SPDX-License-Identifier: Apache-2.0
//! Portuguese invoicing rules. Every rule cites the law it comes from.

mod signature;
mod totals;

pub use rust_decimal::Decimal;
pub use signature::{PublicKey, SignatureError, SignedFields};
pub use totals::{Line, Totals, TotalsError, VatSummary, totals};
