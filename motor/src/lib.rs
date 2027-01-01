// SPDX-License-Identifier: Apache-2.0
//! Portuguese invoicing rules. Every rule cites the law it comes from.

mod dates;
mod decimal;
mod exemption;
mod nif;
mod number;
mod qr;
mod rates;
pub mod saft;
mod series;
mod signature;
mod tax;
mod totals;

pub use dates::is_date;
pub use decimal::parse_decimal;
pub use exemption::{Buyer, ExemptionReason};
pub use nif::is_likely_nif;
pub use number::{DocumentNumber, InvalidNumber, InvalidValidationCode, is_series_identifier};
pub use qr::{Amounts, QrError, QrFields};
pub use rates::{vat_rate, vat_rates};
pub use rust_decimal::{Decimal, RoundingStrategy};
pub use series::{
    Clock, IssuedDocument, LastDocument, NextDocument, Notice, NumberingError, SeriesProblem,
    SeriesState, SeriesVerifier, Warning,
};
pub use signature::{PublicKey, SignatureError, SignedFields, printed_characters};
pub use tax::{TaxRegion, VatCategory};
pub use totals::{
    AnyLine, Credited, Left, Line, LineTax, TaxSummary, Totals, TotalsError, VatOnlyLine,
    credit_note_alone, credit_note_totals, line_net, older_credit_note_alone, shortened, to_cents,
    total_after, totals, vat_left_out,
};
