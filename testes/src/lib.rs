// SPDX-License-Identifier: AGPL-3.0-or-later
//! Stand-ins for the programs that sign and print, for the tests and for whoever develops open-fatura.
//! They talk to the server in the same way (`servidor/protocol/`), and nothing that comes out of them is
//! an invoice.

mod printing;
mod reporting;
mod signing;

pub use printing::{WARNING, print};
pub use reporting::ReportSigner;
pub use signing::{Signer, key_to_keep, serve};

/// The programs are only for whoever develops open-fatura, as the version of the server with a made-up
/// producer. The tests can still use what is here in a version made for speed.
#[macro_export]
macro_rules! only_to_develop {
    () => {
        const _: () = assert!(
            cfg!(debug_assertions),
            "no version for others can have the programs that are only for tests"
        );
    };
}
