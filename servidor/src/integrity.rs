// SPDX-License-Identifier: AGPL-3.0-or-later
//! Finds documents that were changed after they were issued.

use crate::document::Document;
use crate::issue::{IssueError, Issuer, Series, begin, stop};
use crate::signer::SignerError;
use open_fatura_motor::{DocumentNumber, Notice, PublicKey, SeriesVerifier, SignedFields};
use serde::Deserialize;
use serde_json::Value;
use sqlx::Row;
use sqlx::types::Json;
use std::collections::BTreeMap;
use uuid::Uuid;

/// The public keys, by version. Each document keeps the version it was signed with.
pub type Keys = BTreeMap<u32, PublicKey>;

/// How many documents are in memory at a time.
const PAGE: i64 = 1000;

pub(crate) enum Problem {
    /// What was changed. It goes in the database, so it has no personal data.
    Changed(String),
    UnknownKey(u32),
}

impl Series {
    /// The last document, if it's the one the series says and is as it was signed.
    pub(crate) fn check_last(&self, keys: &Keys) -> Result<Option<Document>, Problem> {
        let last = self
            .last_document
            .as_ref()
            .map(|last| check(last, self.signature_before_last.as_deref(), keys))
            .transpose()?;
        // The number as it was signed, so this also finds a document of another series.
        let number = last.as_ref().map_or("none", |last| &last.document_number);
        let expected = match self.last_number {
            0 => "none".to_string(),
            last => format!("{} {}/{last}", self.kind, self.code),
        };
        if number == expected {
            return Ok(last);
        }
        Err(Problem::Changed(format!(
            "the last document should be {expected}, but it's {number}"
        )))
    }
}

/// Reads a document from the database, if it's as it was issued. `previous` is the signature of the
/// one before it in the series.
pub(crate) fn check(
    document: &Json<Value>,
    previous: Option<&str>,
    keys: &Keys,
) -> Result<Document, Problem> {
    let document = read(document).map_err(Problem::Changed)?;
    let key = keys
        .get(&document.key_version)
        .ok_or(Problem::UnknownKey(document.key_version))?;
    let intact = document.signed().is_some_and(|signed| {
        let fields = SignedFields {
            date: signed.date,
            system_entry_date: signed.system_entry_date,
            number: signed.number,
            gross: signed.gross,
            previous_signature: previous,
        };
        key.verify(&fields, signed.signature).is_ok()
    });
    if intact {
        Ok(document)
    } else {
        Err(changed(
            &document,
            "the signature doesn't match the document",
        ))
    }
}

/// Reads a document from the database, if its content is the one that was issued. One that was
/// changed may not even have the shape of a document.
fn read(Json(document): &Json<Value>) -> Result<Document, String> {
    let name = document["document_number"].as_str().unwrap_or_default();
    let Ok(document) = Document::deserialize(document) else {
        return Err(format!("{name}: it isn't a complete document any more"));
    };
    if document.hash() != document.content_hash {
        return Err(format!("{name}: the content isn't the one that was issued"));
    }
    // The signature covers the number as text, and everything else here uses the other one.
    let signed = DocumentNumber::parse(name).map(|number| number.sequence);
    if signed != Ok(document.number.to_string().as_str()) {
        return Err(format!("{name}: the number isn't the one that was signed"));
    }
    Ok(document)
}

fn changed(document: &Document, why: &str) -> Problem {
    Problem::Changed(format!("{}: {why}", document.document_number))
}

impl Issuer {
    /// Checks every document of a company, and stops the company if one was changed. Issuing only
    /// checks the last one of the series, so this has to run when the application starts, once a
    /// day and before exporting SAF-T.
    ///
    /// Gives the first problem of each series. It's empty if everything is intact.
    pub async fn verify(&self, company: Uuid) -> Result<Vec<String>, IssueError> {
        let mut tx = begin(&self.pool, company).await?;
        // Everything as it was at this moment, even if others go on issuing.
        sqlx::query("set transaction isolation level repeatable read read only")
            .execute(&mut *tx)
            .await?;
        let series = sqlx::query(
            "select id, kind, code, last_number, (
                 select coalesce(max(number), 0) from documents
                 where company_id = current_company() and series_id = series.id
             ) as last_document
             from series where company_id = current_company() order by id",
        )
        .fetch_all(&mut *tx)
        .await?;
        let mut problems = Vec::new();
        let mut unknown_key = None;
        let without_series: i64 = sqlx::query_scalar(
            "select count(*) from documents d
             where d.company_id = current_company() and not exists (
                 select from series s
                 where s.company_id = current_company() and s.id = d.series_id
             )",
        )
        .fetch_one(&mut *tx)
        .await?;
        if without_series > 0 {
            problems.push(format!("documents without a series: {without_series}"));
        }
        for series in &series {
            let id: Uuid = series.try_get("id")?;
            let kind: &str = series.try_get("kind")?;
            let code: &str = series.try_get("code")?;
            let last_number: i64 = series.try_get("last_number")?;
            let mut verifier = SeriesVerifier::new(kind, code, 1);
            let last_document: i64 = series.try_get("last_document")?;
            // This also finds documents missing from the end, which leave no trace in the chain.
            let mut result = if last_document == last_number {
                Ok(())
            } else {
                Err(Problem::Changed(format!(
                    "the series {kind} {code} is at {last_number}, but its last document is \
                     {last_document}"
                )))
            };
            let mut after = 0;
            while after < last_number && result.is_ok() {
                // By number instead of `limit`, which would sort the rest of the series each time.
                let page: Vec<Json<Value>> = sqlx::query_scalar(
                    "select document_json(d) from documents d
                     where d.company_id = current_company() and d.series_id = $1
                         and d.number > $2 and d.number <= $2 + $3
                     order by d.number",
                )
                .bind(id)
                .bind(after)
                .bind(PAGE)
                .fetch_all(&mut *tx)
                .await?;
                if page.is_empty() {
                    result = Err(Problem::Changed(format!(
                        "the series {kind} {code} has documents missing after {after}"
                    )));
                    break;
                }
                after += PAGE;
                result = page
                    .iter()
                    .try_for_each(|document| self.check_next(&mut verifier, document));
            }
            match result {
                Ok(()) => {}
                Err(Problem::Changed(what)) => problems.push(what),
                Err(Problem::UnknownKey(version)) => unknown_key = Some(version),
            }
        }
        tx.commit().await?;
        if !problems.is_empty() {
            let mut tx = begin(&self.pool, company).await?;
            for problem in &problems {
                stop(&mut tx, company, problem).await?;
            }
            tx.commit().await?;
        }
        // Only now, so that what was found in the other series isn't lost.
        match unknown_key {
            Some(version) => Err(IssueError::Signer(SignerError::UnknownKey(version))),
            None => Ok(problems),
        }
    }

    fn check_next(
        &self,
        verifier: &mut SeriesVerifier,
        document: &Json<Value>,
    ) -> Result<(), Problem> {
        let document = &read(document).map_err(Problem::Changed)?;
        let key = self
            .keys
            .get(&document.key_version)
            .ok_or(Problem::UnknownKey(document.key_version))?;
        let signed = document
            .signed()
            .ok_or_else(|| changed(document, "the total isn't a number"))?;
        let notices = verifier
            .check(&signed, key)
            .map_err(|problem| changed(document, &problem.to_string()))?;
        // The other notices are normal, but nothing here starts a chain again.
        if notices.contains(&Notice::ChainRestarted) {
            return Err(changed(document, "the chain of signatures is broken"));
        }
        Ok(())
    }
}
