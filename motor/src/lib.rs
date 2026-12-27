// SPDX-License-Identifier: Apache-2.0
//! Portuguese invoicing rules. Every rule cites the law it comes from.

mod dates;
mod decimal;
mod exemption;
mod number;
mod qr;
mod rates;
pub mod saft;
mod series;
mod signature;
mod tax;
mod totals;

pub use decimal::parse_decimal;
pub use exemption::ExemptionReason;
pub use number::{DocumentNumber, InvalidNumber, InvalidValidationCode, is_series_identifier};
pub use qr::{Amounts, QrError, QrFields};
pub use rates::vat_rate;
pub use rust_decimal::{Decimal, RoundingStrategy};
pub use series::{
    Clock, IssuedDocument, LastDocument, NextDocument, Notice, NumberingError, SeriesProblem,
    SeriesState, SeriesVerifier, Warning,
};
pub use signature::{PublicKey, SignatureError, SignedFields, printed_characters};
pub use tax::{TaxRegion, VatCategory};
pub use totals::{AnyLine, Line, LineTax, TaxSummary, Totals, TotalsError, VatOnlyLine, totals};
