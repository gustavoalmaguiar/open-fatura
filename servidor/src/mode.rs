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
    /// From the series, and from the number that the program has now. All but training without a certificate is refused.
    ///
    /// Once there is a certificate, only a new document compares the two numbers, because a series never mixes them (2.3.3).
    /// Whatever was already issued goes by the number of its series, and never by the one that the program has by then.
    /// What else has to change is in docs/base-de-dados.md.
    fn of(training: bool, certificate: i16, program: u16) -> Result<Self, IssueError> {
        match (training, certificate, program) {
            (true, 0, 0) => Ok(Self::Training),
            (true, 0, _) => Err(IssueError::SeriesBeforeCertificate),
            _ => Err(IssueError::OnlyTraining),
        }
    }

    /// For a new document. Neither of the two ever changes, so nobody has to lock the series.
    pub async fn of_series(tx: &mut PgConnection, series: Uuid) -> Result<Self, IssueError> {
        let (training, certificate) = sqlx::query_as(
            "select training, certificate from series where company_id = current_company() and id = $1",
        )
        .bind(series)
        .fetch_one(tx)
        .await?;
        Self::of(training, certificate, CERTIFICATE)
    }

    /// Before a new document goes in a series: what it corrects, replaces or settles is of one like it. If not, a note for
    /// training could take something from a real invoice.
    pub async fn check_related(
        tx: &mut PgConnection,
        series: Uuid,
        documents: &[Uuid],
    ) -> Result<(), IssueError> {
        let is_other: bool = sqlx::query_scalar(
            "select exists (
                 select from documents d
                     join series o on o.company_id = d.company_id and o.id = d.series_id
                     join series s on s.company_id = d.company_id and s.id = $1
                 where d.company_id = current_company() and d.id = any($2)
                     and (o.training, o.certificate) <> (s.training, s.certificate)
             )",
        )
        .bind(series)
        .bind(documents)
        .fetch_one(tx)
        .await?;
        if is_other {
            return Err(IssueError::OnlyTraining);
        }
        Ok(())
    }

    /// For one that was already issued. Another series wouldn't help whoever asks for it.
    pub async fn of_issued(tx: &mut PgConnection, series: Uuid) -> Result<Self, IssueError> {
        match Self::of_series(tx, series).await {
            Err(IssueError::SeriesBeforeCertificate) => Err(IssueError::OnlyTraining),
            mode => mode,
        }
    }

    /// For a file with documents of all of them.
    pub async fn of_company(tx: &mut PgConnection) -> Result<Self, IssueError> {
        let all: Vec<(bool, i16)> = sqlx::query_as(
            "select distinct training, certificate from series where company_id = current_company()",
        )
        .fetch_all(tx)
        .await?;
        for (training, certificate) in all {
            Self::of(training, certificate, CERTIFICATE).map_err(|_| IssueError::OnlyTraining)?;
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
                    let found = Mode::of(training, series, program);
                    let is_right = match (training, series, program) {
                        (true, 0, 0) => matches!(found, Ok(Mode::Training)),
                        // Whoever is issuing can create another series.
                        (true, 0, _) => matches!(found, Err(IssueError::SeriesBeforeCertificate)),
                        _ => matches!(found, Err(IssueError::OnlyTraining)),
                    };
                    assert!(is_right, "{training}, {series}, {program}: {found:?}");
                }
            }
        }
        let mode = Mode::of(true, 0, 0).unwrap();
        assert_eq!(mode.certificate(), 0);
        let says = format!("{} {}", mode.notice(), mode.watermark());
        assert!(!says.to_lowercase().contains("certificad"), "{says}");
    }
}
