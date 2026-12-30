// SPDX-License-Identifier: AGPL-3.0-or-later
//! What the documents of a series are, which decides what they say of themselves.
use crate::issue::{IssueError, Producer};
use sqlx::PgConnection;
use uuid::Uuid;

/// The number that the AT gives to a certified program. This one isn't (docs/duvidas-at.md, 6.6).
pub(crate) const CERTIFICATE: u16 = 0;

/// Each series keeps the one that it was created with, so that a document says the same for good, also in a second copy
/// (Despacho n.º 8632/2014, 2.2.15). Nothing else in the program decides it.
///
/// There is only one while the program has no certificate. Another one can't come from the database alone: every place
/// that asks would have to say what to do with it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mode {
    /// In series only for that, with whoever makes the program in the header (1.5).
    Training,
}

impl Mode {
    /// From what the series says, and what the program has. All but training without a certificate is refused. So a program
    /// that gets one starts by refusing its older series: a series never mixes both (2.3.3), and it may not be allowed to
    /// print again what came before (2.3.4, docs/duvidas-at.md, 6.6).
    fn of(training: bool, certificate: i16, program: u16) -> Result<Self, IssueError> {
        match (training, certificate, program) {
            (true, 0, 0) => Ok(Self::Training),
            _ => Err(IssueError::OnlyTraining),
        }
    }

    /// Neither of the two ever changes, so nobody has to lock the series.
    pub async fn of_series(tx: &mut PgConnection, series: Uuid) -> Result<Self, IssueError> {
        let (training, certificate) = sqlx::query_as(
            "select training, certificate from series where company_id = current_company() and id = $1",
        )
        .bind(series)
        .fetch_one(tx)
        .await?;
        Self::of(training, certificate, CERTIFICATE)
    }

    /// For a file with documents of all of them.
    pub async fn of_company(tx: &mut PgConnection) -> Result<Self, IssueError> {
        let all: Vec<(bool, i16)> = sqlx::query_as(
            "select distinct training, certificate from series where company_id = current_company()",
        )
        .fetch_all(tx)
        .await?;
        for (training, certificate) in all {
            Self::of(training, certificate, CERTIFICATE)?;
        }
        Ok(Self::Training)
    }

    /// For the QR code (Portaria n.º 195/2020) and SAF-T.
    pub fn certificate(self) -> u16 {
        match self {
            Self::Training => 0,
        }
    }

    /// What the paper has to say.
    pub fn notice(self) -> &'static str {
        match self {
            Self::Training => "Documento emitido para fins de Formação",
        }
    }

    pub fn watermark(self) -> &'static str {
        match self {
            Self::Training => "FORMAÇÃO",
        }
    }

    /// Whose data go in the header.
    pub fn issuer(self, producer: &Producer) -> &Producer {
        match self {
            Self::Training => producer,
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    /// The numbers are only examples.
    #[test]
    fn there_is_only_training_without_a_certificate() {
        assert_eq!(CERTIFICATE, 0);
        for training in [true, false] {
            for series in [0, 1, 9999] {
                for program in [0, 1, 9999] {
                    let expected = training && series == 0 && program == 0;
                    let found = Mode::of(training, series, program);
                    assert_eq!(found.is_ok(), expected, "{training}, {series}, {program}");
                }
            }
        }
        let mode = Mode::of(true, 0, 0).unwrap();
        assert_eq!(mode.certificate(), 0);
        let says = format!("{} {}", mode.notice(), mode.watermark());
        assert!(!says.to_lowercase().contains("certificad"), "{says}");
    }
}
