// SPDX-License-Identifier: AGPL-3.0-or-later
//! Finds documents and cancellations that were changed after they were saved.

use crate::cancel::Cancellation;
use crate::document::{Document, Issued};
use crate::issue::{IssueError, Series, begin, begin_as, refuse_privileges, stop};
use crate::receipt::{RECEIPT, changed_receipts};
use crate::rows::Rows;
use open_fatura_motor::{
    DocumentNumber, Notice, PublicKey, SeriesProblem, SeriesVerifier, SignatureError, SignedFields,
};
use serde::Deserialize;
use serde_json::Value;
use sqlx::postgres::{PgConnection, PgPool};
use sqlx::types::Json;
use sqlx::{AssertSqlSafe, Connection, PgExecutor, Postgres, Row, Transaction};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use uuid::Uuid;

/// The public keys, by version. Each document keeps the version it was signed with.
///
/// A key in the wrong place makes every document look changed. So a signature that doesn't match only says
/// that the document was changed if some key here made it, or if the key of that version already proved to be
/// the right one, with any document. Until then, the key is unknown. The copies of this share what they
/// found, so give the same one to everything.
#[derive(Debug, Clone, Default)]
pub struct Keys {
    keys: BTreeMap<u32, PublicKey>,
    /// The versions that made the signature of a document that says so.
    right: Arc<Mutex<BTreeSet<u32>>>,
}

impl<const N: usize> From<[(u32, PublicKey); N]> for Keys {
    fn from(keys: [(u32, PublicKey); N]) -> Self {
        Self {
            keys: keys.into(),
            right: Arc::default(),
        }
    }
}

impl Keys {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn insert(&mut self, version: u32, key: PublicKey) {
        self.keys.insert(version, key);
    }

    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = (u32, &PublicKey)> {
        self.keys.iter().map(|(version, key)| (*version, key))
    }

    pub(crate) fn get(&self, version: &u32) -> Option<&PublicKey> {
        self.keys.get(version)
    }

    fn right(&self) -> MutexGuard<'_, BTreeSet<u32>> {
        self.right.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether it's the document that is wrong, when its signature doesn't match. If not, it can be the key.
    fn blames_document(&self, version: u32, signature: &str) -> bool {
        if self.get(&version).is_some_and(|key| key.made(signature)) {
            self.right().insert(version);
        }
        let right = self.right();
        // The last ones find a version that was changed. Two keys in the place of each other aren't right.
        right.contains(&version)
            || right
                .iter()
                .filter_map(|version| self.get(version))
                .any(|key| key.made(signature))
    }

    fn mismatch(&self, document: &Document, why: &str) -> Problem {
        self.blame(
            &document.document_number,
            document.key_version,
            &document.signature,
            why,
        )
    }

    fn blame(&self, name: &str, version: u32, signature: &str, why: &str) -> Problem {
        if self.blames_document(version, signature) {
            Problem::Changed(format!("{name}: {why}"))
        } else {
            Problem::UnknownKey(version)
        }
    }

    /// Whether the key of this version made the signature of this document. With `None`, what it covers makes
    /// no sense.
    pub(crate) fn check(
        &self,
        name: &str,
        version: u32,
        fields: Option<SignedFields<'_>>,
        signature: &str,
    ) -> Result<(), Problem> {
        let mut fields = fields.into_iter();
        let is_right = |key: &PublicKey| fields.any(|it| key.verify(&it, signature).is_ok());
        if self.get(&version).is_some_and(is_right) {
            self.right().insert(version);
            Ok(())
        } else {
            Err(self.blame(name, version, signature, MISMATCH))
        }
    }
}

const MISMATCH: &str = "the signature doesn't match the document";

/// Whether something of this company was signed with this key, as this version. Without it, the key that the database
/// knows is only something that someone wrote there. Connect with the account of the checks.
pub async fn has_signed(
    checks: &mut PgConnection,
    company: Uuid,
    version: u32,
    key: &[u8],
) -> Result<bool, sqlx::Error> {
    let (Ok(key), Ok(version)) = (PublicKey::from_der(key), i32::try_from(version)) else {
        return Ok(false);
    };
    let mut tx = checks.begin().await?;
    sqlx::query("select set_config('open_fatura.company_id', $1, true)")
        .bind(company.to_string())
        .execute(&mut *tx)
        .await?;
    let mut signed = false;
    // Apart, because the receipts of an older version have no signature, and then only the documents say it.
    for table in ["documents", "receipts"] {
        let ask = format!(
            "select signature from {table} where company_id = current_company() and key_version = $1 limit 5"
        );
        let signatures: Result<Vec<String>, _> = sqlx::query_scalar(AssertSqlSafe(ask))
            .bind(version)
            .fetch_all(&mut *tx)
            .await;
        match signatures {
            Ok(signatures) => signed |= signatures.iter().any(|it| key.made(it)),
            Err(sqlx::Error::Database(why)) if why.code().as_deref() == Some("42703") => break,
            Err(error) => return Err(error),
        }
    }
    tx.rollback().await?;
    Ok(signed)
}

/// The key of each version that already signed a document, in DER. `None` if no document proved it yet.
pub async fn registered_keys(
    checks: impl PgExecutor<'_>,
) -> Result<BTreeMap<u32, Option<Vec<u8>>>, sqlx::Error> {
    let versions: Vec<(i32, Option<Vec<u8>>)> =
        sqlx::query_as("select version, public_key from signing_keys")
            .fetch_all(checks)
            .await?;
    let versions = versions.into_iter();
    Ok(versions
        .map(|(version, key)| (version.unsigned_abs(), key))
        .collect())
}

/// Why nothing can be checked with the key of a version.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WrongKey {
    /// The database knows it, and it isn't in the configuration.
    Missing,
    /// The database knows it, and the one in the configuration is another.
    Another,
    /// No document proved yet which one it is, and the first documents that it signed don't match the one in
    /// the configuration, if there is one. It can be the key or the documents.
    Unproved,
}

/// How many documents, or cancellations, each query reads. Only one document is in memory at a time.
const PAGE: i64 = 1000;

pub(crate) enum Problem {
    /// What was changed. It goes in the database, so it has no personal data.
    Changed(String),
    UnknownKey(u32),
}

/// Something that was changed is what matters, and it can't wait: an error in the next query would hide it. A key
/// that isn't here can, and stays in `doubt`.
pub(crate) fn unless_changed(
    doubt: &mut Option<Problem>,
    checked: Result<(), Problem>,
) -> Result<(), Problem> {
    match checked {
        Err(problem @ Problem::UnknownKey(_)) => *doubt = Some(problem),
        checked => checked?,
    }
    Ok(())
}

impl Series {
    /// The last document, if it's the one the series says and is as it was signed.
    ///
    /// A series of receipts has no documents, and nothing is missing from it.
    pub(crate) fn check_last(&self, keys: &Keys) -> Result<Option<Document>, Problem> {
        if self.kind == RECEIPT {
            return Ok(None);
        }
        let last = self
            .last_document
            .as_ref()
            .map(|Json(last)| check(last, self.signature_before_last.as_deref(), keys))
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

/// A document with its cancellation, as `issued_json` gives them.
#[derive(Deserialize)]
pub(crate) struct Stored {
    document: Value,
    previous_signature: Option<String>,
    cancellation: Option<Value>,
    logged_cancellation: Option<String>,
}

impl Stored {
    /// Whether both are as they were saved.
    pub fn check(self, keys: &Keys) -> Result<Issued, Problem> {
        let document = check(&self.document, self.previous_signature.as_deref(), keys)?;
        let cancellation = check_cancellation(self.cancellation, self.logged_cancellation)
            .map_err(|why| changed(&document, why))?;
        Ok(Issued {
            document,
            cancellation,
        })
    }
}

/// Reads the cancellation of a document, if it's the one that was saved. `logged` is the hash that
/// the log has for it, from `logged_cancellation`.
fn check_cancellation(
    cancellation: Option<Value>,
    logged: Option<String>,
) -> Result<Option<Cancellation>, &'static str> {
    let Some(cancellation) = cancellation else {
        return match logged {
            Some(_) => Err("the cancellation is gone"),
            None => Ok(None),
        };
    };
    Cancellation::deserialize(cancellation)
        .ok()
        .filter(|it| it.hash() == it.content_hash && logged.as_ref() == Some(&it.content_hash))
        .map(Some)
        .ok_or("the cancellation isn't the one that was saved")
}

/// Reads a document from the database, if it's as it was issued. `previous` is the signature of the
/// one before it in the series.
fn check(document: &Value, previous: Option<&str>, keys: &Keys) -> Result<Document, Problem> {
    let document = read(document).map_err(Problem::Changed)?;
    let fields = document.signed().map(|signed| SignedFields {
        date: signed.date,
        system_entry_date: signed.system_entry_date,
        number: signed.number,
        gross: signed.gross,
        previous_signature: previous,
    });
    keys.check(
        &document.document_number,
        document.key_version,
        fields,
        &document.signature,
    )?;
    Ok(document)
}

/// Reads a document from the database, if its content is the one that was issued. One that was
/// changed may not even have the shape of a document.
fn read(document: &Value) -> Result<Document, String> {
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

/// What was found so far in a company.
#[derive(Default)]
pub(crate) struct Found {
    pub problems: Vec<String>,
    /// Every version that isn't here, or that nothing proves yet, with the first of each series that has it.
    pub unknown_keys: Vec<(u32, String)>,
    /// What kept the rest from being checked.
    ended: Option<sqlx::Error>,
}

impl Found {
    /// Whatever has a version that isn't one of these is a problem, and no key is missing here because of it. The
    /// first document of a version registers it, in the same transaction.
    fn blame_unregistered(&mut self, registered: &[i32]) {
        for (version, name) in std::mem::take(&mut self.unknown_keys) {
            if i32::try_from(version).is_ok_and(|it| registered.contains(&it)) {
                self.unknown_keys.push((version, name));
            } else {
                let problem = format!("{name}: its key never signed anything");
                self.problems.push(problem);
            }
        }
    }

    /// Stops the company and gives the problems. `tx` can't be the one that found them, because it
    /// only reads.
    pub async fn stop(
        self,
        mut tx: Transaction<'static, Postgres>,
        company: Uuid,
    ) -> Result<Vec<String>, IssueError> {
        for problem in &self.problems {
            stop(&mut tx, company, problem).await?;
        }
        tx.commit().await?;
        // Only now, so that an error half way doesn't hide what was already found.
        self.answer()
    }

    /// The problems, unless something wasn't checked.
    fn answer(self) -> Result<Vec<String>, IssueError> {
        if let Some(error) = self.ended {
            return Err(error.into());
        }
        match self.unknown_keys.first() {
            Some((version, _)) => Err(IssueError::UnknownKey(*version)),
            None => Ok(self.problems),
        }
    }
}

/// A company that was checked, and what [`Checker::verify`] said.
#[derive(Debug)]
pub struct Checked {
    pub company: Uuid,
    pub result: Result<Vec<String>, IssueError>,
}

/// Checks the companies, without anyone being signed in. It can't issue anything.
#[derive(Debug)]
pub struct Checker {
    pool: PgPool,
    keys: Keys,
}

impl Checker {
    /// The pool has to use the account `open_fatura_checks`, with connections that no request from
    /// outside can use: it reads the documents of every company. The keys are the ones of
    /// [`Issuer::new`](crate::Issuer::new).
    pub async fn new(pool: PgPool, keys: Keys) -> Result<Self, sqlx::Error> {
        refuse_privileges(&pool).await?;
        Ok(Self { pool, keys })
    }

    /// The versions of the keys that aren't here, or that are the wrong ones. [`Self::verify`] doesn't
    /// stop a company because of them, but nothing can be issued either, so ask this before anything else.
    ///
    /// The database knows which key each version is, since the first document that it signed. Only the
    /// versions from before that have to be proved by a document. Until then, a company that is the only one
    /// with a doubt isn't enough, unless there are no others: its documents may have been changed, and the
    /// others have to go on working.
    pub async fn wrong_keys(&self) -> Result<BTreeMap<u32, WrongKey>, sqlx::Error> {
        let mut wrong = BTreeMap::new();
        let mut unproved = BTreeSet::new();
        for (version, known) in registered_keys(&self.pool).await? {
            let ours = self.keys.get(&version);
            let Some(known) = known else {
                unproved.insert(version);
                continue;
            };
            match ours.map(PublicKey::to_der) {
                None => {
                    wrong.insert(version, WrongKey::Missing);
                }
                Some(Ok(ours)) if ours == known => {
                    self.keys.right().insert(version);
                }
                Some(_) => {
                    wrong.insert(version, WrongKey::Another);
                }
            }
        }
        if !unproved.is_empty() {
            let doubts = self.look_for_proof().await?;
            let doubts = doubts.intersection(&unproved);
            wrong.extend(doubts.map(|version| (*version, WrongKey::Unproved)));
            self.prove().await?;
        }
        Ok(wrong)
    }

    /// The versions that nothing can be issued with yet, because no document proved which key each one is.
    pub async fn unproved_keys(&self) -> Result<Vec<u32>, sqlx::Error> {
        let versions = registered_keys(&self.pool).await?.into_iter();
        Ok(versions
            .filter(|(_, key)| key.is_none())
            .map(|(version, _)| version)
            .collect())
    }

    /// Looks at the first and the last document of each series, and not at all of them, because the program
    /// waits for it. Gives the versions that are still in doubt.
    async fn look_for_proof(&self) -> Result<BTreeSet<u32>, sqlx::Error> {
        let companies = self.companies().await?;
        let mut doubts = Vec::new();
        for company in &companies {
            self.ends_of_series(*company, |document, previous| {
                if let Err(Problem::UnknownKey(version)) = check(document, previous, &self.keys) {
                    let signature = document["signature"].as_str().unwrap_or_default();
                    doubts.push((version, *company, signature.to_string()));
                }
            })
            .await?;
        }
        let mut wrong = BTreeMap::<u32, BTreeSet<Uuid>>::new();
        for (version, company, signature) in doubts {
            // A later one may have proved that the key is right.
            if !self.keys.blames_document(version, &signature) {
                wrong.entry(version).or_default().insert(company);
            }
        }
        wrong.retain(|_, theirs| theirs.len() > 1 || companies.len() == 1);
        Ok(wrong.into_keys().collect())
    }

    /// Goes through the first and the last document of each series of a company, each with the signature of
    /// the one before.
    async fn ends_of_series(
        &self,
        company: Uuid,
        mut then: impl FnMut(&Value, Option<&str>),
    ) -> Result<(), sqlx::Error> {
        let mut tx = snapshot(&self.pool, company).await?;
        let ends = sqlx::query_as(
            "select document_json(d), p.signature
             from series s
                 join documents d on d.company_id = current_company() and d.series_id = s.id
                     and d.number in (1, s.last_number)
                 left join documents p on p.company_id = current_company()
                     and p.series_id = s.id and p.number = d.number - 1
             where s.company_id = current_company()",
        )
        .fetch(&mut *tx);
        let mut ends = Rows::new(ends);
        while let Some((Json(document), previous)) = ends.next().await? {
            let previous: Option<String> = previous;
            then(&document, previous.as_deref());
        }
        Ok(())
    }

    /// The NIFs of whoever made the program that issued the first and the last document of each series. With
    /// another producer in the same database, a SAF-T file would have the wrong one for some documents. The
    /// ones that aren't as they were issued don't count: they say nothing about who issued them.
    pub async fn producers(&self) -> Result<BTreeSet<String>, sqlx::Error> {
        let mut producers = BTreeSet::new();
        for company in self.companies().await? {
            self.ends_of_series(company, |document, previous| {
                if let Ok(document) = check(document, previous, &self.keys) {
                    producers.insert(document.issuer_nif);
                }
            })
            .await?;
        }
        Ok(producers)
    }

    /// Says to the database which keys the old versions are, once a document proved it. Nothing changes in
    /// the ones that it already knows.
    async fn prove(&self) -> Result<(), sqlx::Error> {
        let proved: Vec<_> = self.keys.right().iter().copied().collect();
        for version in proved {
            let key = self.keys.get(&version).and_then(|key| key.to_der().ok());
            if let (Ok(number), Some(key)) = (i32::try_from(version), key) {
                sqlx::query("select prove_key($1, $2)")
                    .bind(number)
                    .bind(key)
                    .execute(&self.pool)
                    .await?;
            }
        }
        Ok(())
    }

    /// Ends the connections, after the ones that are being used. Nothing works afterwards.
    pub async fn close(&self) {
        self.pool.close().await;
    }

    async fn companies(&self) -> Result<Vec<Uuid>, sqlx::Error> {
        sqlx::query_scalar("select companies_to_check()")
            .fetch_all(&self.pool)
            .await
    }

    /// Checks every company, as [`Self::verify`] does. This has to run when the application starts and
    /// once a day. An error in a company doesn't keep the next ones from being checked.
    pub async fn verify_all(&self) -> Result<Vec<Checked>, sqlx::Error> {
        let mut checked = Vec::new();
        for company in self.companies().await? {
            let result = self.verify(company).await;
            checked.push(Checked { company, result });
        }
        // The documents of another company may have proved in the meantime that the key is right.
        for doubt in &mut checked {
            if let Err(IssueError::UnknownKey(_)) = doubt.result {
                doubt.result = self.verify(doubt.company).await;
            }
        }
        // A key may have signed only in the middle of a series.
        self.prove().await?;
        Ok(checked)
    }

    /// Checks every document and every cancellation of a company, and stops the company if one was
    /// changed. Issuing only checks the last one of the series, and what a note corrects. Exporting
    /// SAF-T also does this, except for what needs `signing_keys`.
    ///
    /// Gives the first problem of each series, the keys that never signed anything, and the first problem of the
    /// cancellations. It's empty if
    /// everything is intact.
    pub async fn verify(&self, company: Uuid) -> Result<Vec<String>, IssueError> {
        let tx = snapshot(&self.pool, company).await?;
        let Err(mut found) = check_snapshot(&self.keys, tx).await else {
            return Ok(Vec::new());
        };
        // Apart from that transaction, because after an error Postgres answers nothing more in it.
        let registered = sqlx::query_scalar("select version from signing_keys")
            .fetch_all(&self.pool)
            .await;
        match registered {
            Ok(registered) => found.blame_unregistered(&registered),
            Err(error) => found.ended = found.ended.or(Some(error)),
        }
        if found.problems.is_empty() {
            return found.answer();
        }
        found.stop(begin(&self.pool, company).await?, company).await
    }
}

/// Checks the company as this transaction sees it. If it's intact, gives the transaction back, to go
/// on reading the same. If not, gives what [`Found::stop`] needs.
pub(crate) async fn check_snapshot(
    keys: &Keys,
    mut tx: Transaction<'static, Postgres>,
) -> Result<Transaction<'static, Postgres>, Found> {
    let mut found = Found::default();
    found.ended = check_everything(keys, &mut tx, &mut found).await.err();
    let is_intact = found.problems.is_empty() && found.unknown_keys.is_empty();
    match is_intact && found.ended.is_none() {
        true => Ok(tx),
        // Nothing was written, and the connection may be gone.
        false => Err(found),
    }
}

async fn check_everything(
    keys: &Keys,
    tx: &mut PgConnection,
    found: &mut Found,
) -> Result<(), sqlx::Error> {
    let series = sqlx::query(
        "select id, kind, code, last_number, (
             select coalesce(max(number), 0) from documents
             where company_id = current_company() and series_id = series.id
         ) as last_document, last_saved_at is not distinct from (
             select saved_at from documents
             where company_id = current_company() and series_id = series.id
                 and number = series.last_number
         ) as same_time
         from series where company_id = current_company() and kind <> 'RG' order by id",
    )
    .fetch_all(&mut *tx)
    .await?;
    let without_series: i64 = sqlx::query_scalar(
        "select count(*) from documents d
         where d.company_id = current_company() and not exists (
             select from series s
             where s.company_id = current_company() and s.id = d.series_id and s.kind <> 'RG'
         )",
    )
    .fetch_one(&mut *tx)
    .await?;
    if without_series > 0 {
        let problem = format!("documents without a series: {without_series}");
        found.problems.push(problem);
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
        let (mut after, mut unknown, mut previous) = (0, BTreeSet::new(), None);
        while after < last_number && result.is_ok() {
            // By number and not by how many, which would sort the rest of the series each time and leave out what
            // is there twice. For `limit all`, see `Rows`.
            let page = sqlx::query_scalar(
                "select document_json(d) from documents d
                 where d.company_id = current_company() and d.series_id = $1
                     and d.number > $2 and d.number <= $2 + $3
                 order by d.number limit all",
            )
            .bind(id)
            .bind(after)
            .bind(PAGE)
            .fetch(&mut *tx);
            let mut page = Rows::new(page);
            let mut is_empty = true;
            while let Some(Json(document)) = page.next().await? {
                is_empty = false;
                let checked = match unknown.is_empty() {
                    true => check_next(keys, &mut verifier, &document),
                    // The chain can't go on, but each one still says if the one before was changed.
                    false => check(&document, previous.as_deref(), keys).map(drop),
                };
                previous = document["signature"].as_str().map(str::to_string);
                match checked {
                    Ok(()) => {}
                    Err(Problem::UnknownKey(version)) => {
                        if unknown.insert(version) {
                            let name = document["document_number"].as_str().unwrap_or_default();
                            found.unknown_keys.push((version, name.into()));
                        }
                    }
                    Err(changed) => {
                        result = Err(changed);
                        break;
                    }
                }
            }
            if is_empty {
                result = Err(Problem::Changed(format!(
                    "the series {kind} {code} has documents missing after {after}"
                )));
            }
            after += PAGE;
        }
        // Whoever issues next compares the clock with this time.
        if result.is_ok() && !series.try_get::<bool, _>("same_time")? {
            result = Err(Problem::Changed(format!(
                "the series {kind} {code} doesn't have the time of its last document"
            )));
        }
        match result {
            Ok(()) => {}
            Err(Problem::Changed(what)) => found.problems.push(what),
            // It was noted above.
            Err(Problem::UnknownKey(_)) => {}
        }
    }
    found.problems.extend(first_changed_cancellation(tx).await?);
    found.problems.extend(first_line_left_behind(tx).await?);
    changed_receipts(keys, tx, found).await?;
    Ok(())
}

fn check_next(keys: &Keys, verifier: &mut SeriesVerifier, document: &Value) -> Result<(), Problem> {
    let document = &read(document).map_err(Problem::Changed)?;
    let Some(key) = keys.get(&document.key_version) else {
        return Err(keys.mismatch(document, MISMATCH));
    };
    let signed = document
        .signed()
        .ok_or_else(|| changed(document, "the total isn't a number"))?;
    let notices = verifier
        .check(&signed, key)
        .map_err(|problem| match problem {
            SeriesProblem::Signature(SignatureError::Mismatch) => {
                keys.mismatch(document, &problem.to_string())
            }
            problem => changed(document, &problem.to_string()),
        })?;
    keys.right().insert(document.key_version);
    // The other notices are normal, but nothing here starts a chain again.
    if notices.contains(&Notice::ChainRestarted) {
        return Err(changed(document, "the chain of signatures is broken"));
    }
    Ok(())
}

/// A transaction that sees the company as it is now, even if others go on issuing.
pub(crate) async fn snapshot(
    pool: &PgPool,
    company: Uuid,
) -> Result<Transaction<'static, Postgres>, sqlx::Error> {
    begin_as(pool, "repeatable read read only", company).await
}

/// Looks for lines whose document is gone, and for notes whose invoice is. If they were the last ones
/// of their series, the chain doesn't show it.
async fn first_line_left_behind(tx: &mut PgConnection) -> Result<Option<String>, sqlx::Error> {
    let row = sqlx::query(
        "select l.document_id, n.document_number as note, l.corrects_document_number as invoice
         from document_lines l
             left join documents n on n.company_id = current_company() and n.id = l.document_id
             left join documents i
                 on i.company_id = current_company() and i.id = l.corrects_document_id
         where l.company_id = current_company()
             and (n.id is null or (l.corrects_document_id is not null and i.id is null))
         limit 1",
    )
    .fetch_optional(tx)
    .await?;
    let Some(row) = row else {
        return Ok(None);
    };
    let document: Uuid = row.try_get("document_id")?;
    let note: Option<String> = row.try_get("note")?;
    let invoice: Option<String> = row.try_get("invoice")?;
    Ok(Some(match note {
        Some(note) => {
            let invoice = invoice.unwrap_or_default();
            format!("the invoice {invoice}, which {note} corrects, is gone")
        }
        None => format!("the document {document} is gone, but not its lines"),
    }))
}

/// Goes through everything that was cancelled, according to the cancellations or to the log.
async fn first_changed_cancellation(tx: &mut PgConnection) -> Result<Option<String>, sqlx::Error> {
    sqlx::query(
        "declare cancelled no scroll cursor for
         with cancelled as (
             select document_id from cancellations where company_id = current_company()
             union
             select document_id from audit_log
             where company_id = current_company() and action = 'cancelled a document'
         )
         select cancelled.document_id, d.document_number, cancellation_json(c) as cancellation,
             logged_cancellation(cancelled.document_id) as logged
         from cancelled
             left join documents d
                 on d.company_id = current_company() and d.id = cancelled.document_id
             left join cancellations c
                 on c.company_id = current_company() and c.document_id = cancelled.document_id",
    )
    .execute(&mut *tx)
    .await?;
    loop {
        // Safe, because the size of the page is always the same.
        let page = sqlx::query(AssertSqlSafe(format!("fetch {PAGE} from cancelled")))
            .fetch_all(&mut *tx)
            .await?;
        if page.is_empty() {
            return Ok(None);
        }
        for row in page {
            let Some(number) = row.try_get::<Option<String>, _>("document_number")? else {
                let document: Option<Uuid> = row.try_get("document_id")?;
                let document = document.unwrap_or_default();
                return Ok(Some(format!("the cancelled document {document} is gone")));
            };
            let cancellation: Option<Json<Value>> = row.try_get("cancellation")?;
            let cancellation = cancellation.map(|Json(cancellation)| cancellation);
            if let Err(why) = check_cancellation(cancellation, row.try_get("logged")?) {
                return Ok(Some(format!("{number}: {why}")));
            }
        }
    }
}
