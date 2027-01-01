// SPDX-License-Identifier: AGPL-3.0-or-later
//! Finds documents and cancellations that were changed after they were saved.

use crate::cancel::Cancellation;
use crate::describe::KeyState;
use crate::document::{Document, Issued};
use crate::issue::{IssueError, Series, begin, begin_as, refuse_privileges, stop};
use crate::receipt::{RECEIPT, changed_receipts};
use crate::restored::read_alone;
use crate::rows::Rows;
use crate::sheet::{self, Facts, OfSeries, SheetProblem};
use open_fatura_motor::{
    DocumentNumber, Notice, PublicKey, SeriesProblem, SeriesVerifier, SignatureError, SignedFields,
};
use serde::Deserialize;
use serde_json::Value;
use sqlx::postgres::{PgConnection, PgPool, PgRow};
use sqlx::types::Json;
use sqlx::{AssertSqlSafe, Executor, PgExecutor, Postgres, Row, Transaction};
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

/// What is said of a sheet that isn't the one of its document, or that isn't there.
pub(crate) const OTHER_SHEET: &str = "its sheet isn't the one that was issued";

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
    read_alone(checks, company, async |tx| {
        let mut signed = false;
        // Apart, because the receipts of an older version have no signature, and then only the documents say it.
        for table in ["documents", "receipts"] {
            let ask = format!(
                "select signature from {table}
                 where company_id = current_company() and key_version = $1 limit 5"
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
        Ok(signed)
    })
    .await
}

/// The key of each version that already signed a document, in DER. `None` if no document proved it yet.
pub async fn registered_keys(
    checks: impl PgExecutor<'_>,
) -> Result<BTreeMap<u32, Option<Vec<u8>>>, sqlx::Error> {
    // Any other, which the tables don't take, is of no key. It can't keep the others from being compared.
    let versions: Vec<(i32, Option<Vec<u8>>)> =
        sqlx::query_as("select version, public_key from signing_keys where version > 0")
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
    let fields = document.signed_after(previous);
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
    // The total is signed, and how it was paid isn't. Someone who knows this code could work out the hash again.
    if !document.is_paid_as_it_says() {
        return Err(format!("{name}: what was paid isn't its total"));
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
    /// The parts that the tables couldn't give to the end. Each one is also a problem.
    pub unread: Vec<String>,
    /// What kept the rest from being checked.
    ended: Option<sqlx::Error>,
}

impl Found {
    /// After each part of the check. One that can't get to the end because of what is in the tables is one more
    /// problem, and the next ones are still checked.
    pub async fn go_on(
        &mut self,
        tx: &mut PgConnection,
        what: &str,
        read: Result<(), sqlx::Error>,
    ) -> Result<(), sqlx::Error> {
        let Err(error) = read else {
            return Ok(());
        };
        self.note(what, error)?;
        // After an error, Postgres only goes on from here.
        tx.execute("rollback to savepoint checking").await?;
        Ok(())
    }

    /// An error that only what is in the tables can give is a problem. Gives back any other.
    fn note(&mut self, what: &str, error: sqlx::Error) -> Result<(), sqlx::Error> {
        if !comes_from_the_tables(&error) {
            return Err(error);
        }
        // Nothing else of the error, which can have what is in the row.
        let why = match &error {
            sqlx::Error::ColumnDecode { index, .. } => index.trim_matches('"'),
            sqlx::Error::Database(error) => &error.code().unwrap_or_default(),
            _ => "?",
        };
        let problem = format!("{what}: can't be read to the end ({why})");
        self.problems.push(problem);
        self.unread.push(what.into());
        Ok(())
    }

    /// The same as [`Self::go_on`], for what gives the first problem that it finds.
    pub async fn add(
        &mut self,
        tx: &mut PgConnection,
        what: &str,
        looked: Result<Option<String>, sqlx::Error>,
    ) -> Result<(), sqlx::Error> {
        let read = looked.map(|problem| self.problems.extend(problem));
        self.go_on(tx, what, read).await
    }

    /// Whatever has a version that isn't one of these is a problem, and no key is missing here because of it. The
    /// first document of a version registers it, in the same transaction.
    fn blame_unregistered(&mut self, registered: &[Option<i32>]) {
        for (version, name) in std::mem::take(&mut self.unknown_keys) {
            if i32::try_from(version).is_ok_and(|it| registered.contains(&Some(it))) {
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
            if !stop(&mut tx, company, problem).await? {
                return Err(IssueError::NewerDatabase);
            }
        }
        tx.commit().await?;
        // Only now, so that an error half way doesn't hide what was already found.
        self.answer()
    }

    /// Whether there is nothing else to look at, except for what needs a key that isn't here.
    pub fn is_whole(&self) -> bool {
        self.ended.is_none() && self.unread.is_empty()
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

/// Why nothing was checked.
#[derive(Debug)]
pub enum CheckError {
    Database(sqlx::Error),
    /// There is something in the tables, and no company that it could be of. Nobody can sign in either.
    NoCompany,
}

impl From<sqlx::Error> for CheckError {
    fn from(error: sqlx::Error) -> Self {
        Self::Database(error)
    }
}

/// Checks the companies, without anyone being signed in. It can't issue anything.
#[derive(Debug)]
pub struct Checker {
    pool: PgPool,
    pub(crate) keys: Keys,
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

    /// Whether this is the database where the last documents were issued, and not a copy of it
    /// ([`use_restored_copy`](crate::use_restored_copy)). Creating the company is what writes it down, so before that
    /// there is nothing to know.
    pub async fn knows_its_database(&self) -> Result<bool, sqlx::Error> {
        if self.companies().await?.is_empty() {
            return Ok(true);
        }
        sqlx::query_scalar("select keep_lower_timeline()")
            .fetch_one(&self.pool)
            .await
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
        let companies: Vec<Option<Uuid>> = sqlx::query_scalar("select companies_to_check()")
            .fetch_all(&self.pool)
            .await?;
        Ok(companies.into_iter().flatten().collect())
    }

    /// Whether the tables are of a newer version, as [`is_newer`](crate::is_newer) says.
    pub async fn is_newer(&self) -> Result<bool, sqlx::Error> {
        crate::is_newer(&mut *self.pool.acquire().await?).await
    }

    /// Whether there is something in the tables, and not the company that it is of.
    pub async fn has_lost_its_company(&self) -> Result<bool, sqlx::Error> {
        let companies = self.companies().await?;
        Ok(companies.is_empty() && !others(&mut *self.pool.acquire().await?).await?.is_empty())
    }

    /// Checks every company, as [`Self::verify`] does. This has to run when the application starts and
    /// once a day. An error in a company doesn't keep the next ones from being checked.
    pub async fn verify_all(&self) -> Result<Vec<Checked>, CheckError> {
        let mut checked = Vec::new();
        if self.has_lost_its_company().await? {
            return Err(CheckError::NoCompany);
        }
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

    /// Checks everything that a company issued and cancelled, and stops the company if something was changed.
    /// Issuing only checks the last one of the series, and what a note corrects. Exporting SAF-T also does
    /// this, except for the rows of other companies and for what needs `signing_keys`.
    ///
    /// Gives the first problem of each series, the keys that never signed anything, and the first problem of each
    /// of the other things that are checked. It's empty if everything is intact.
    pub async fn verify(&self, company: Uuid) -> Result<Vec<String>, IssueError> {
        let Some(found) = self.look_over(company).await? else {
            return Ok(Vec::new());
        };
        if found.problems.is_empty() {
            return found.answer();
        }
        found.stop(begin(&self.pool, company).await?, company).await
    }

    /// The same, for a copy that isn't used yet. Nothing is written in it: with half of it missing, whoever puts it
    /// back needs another copy, and not a stopped company.
    pub async fn verify_copy(&self, company: Uuid) -> Result<Vec<String>, IssueError> {
        match self.look_over(company).await? {
            Some(found) => found.answer(),
            None => Ok(Vec::new()),
        }
    }

    /// The same, in a transaction that goes on afterwards. It only reads.
    pub(crate) async fn look_at(&self, tx: &mut PgConnection) -> Result<Found, sqlx::Error> {
        let mut found = Found::default();
        found.ended = check_everything(&self.keys, tx, &mut found, Reach::Database)
            .await
            .err();
        // After an error, Postgres only goes on from here. Without the connection, this one fails too.
        sqlx::query("rollback to savepoint checking")
            .execute(&mut *tx)
            .await?;
        let read = sqlx::query_scalar("select version from signing_keys")
            .fetch_all(&mut *tx)
            .await;
        let registered: Vec<Option<i32>> = match read {
            Ok(registered) => registered,
            Err(error) => {
                found.go_on(tx, "the registered keys", Err(error)).await?;
                return Ok(found);
            }
        };
        found.blame_unregistered(&registered);
        Ok(found)
    }

    pub(crate) async fn snapshot(
        &self,
        company: Uuid,
    ) -> Result<Transaction<'static, Postgres>, sqlx::Error> {
        snapshot(&self.pool, company).await
    }

    /// Whether the key that is here is the one that the database knows, if it knows it.
    pub(crate) fn state_of(&self, version: u32, known: Option<Vec<u8>>) -> KeyState {
        let ours = self.keys.get(&version).map(PublicKey::to_der);
        match (ours, known) {
            (None, _) => KeyState::Missing,
            (_, None) => KeyState::Unproved,
            (Some(Ok(ours)), Some(known)) if ours == known => KeyState::Right,
            _ => KeyState::Another,
        }
    }

    async fn look_over(&self, company: Uuid) -> Result<Option<Found>, IssueError> {
        let tx = snapshot(&self.pool, company).await?;
        let Err(mut found) = check_snapshot(&self.keys, tx, Reach::Database).await else {
            return Ok(None);
        };
        // Apart from that transaction, because after an error Postgres answers nothing more in it.
        let registered = sqlx::query_scalar("select version from signing_keys")
            .fetch_all(&self.pool)
            .await;
        match registered {
            Ok(registered) => found.blame_unregistered(&registered),
            Err(error) => {
                if let Err(error) = found.note("the registered keys", error) {
                    found.ended = found.ended.or(Some(error));
                }
            }
        }
        Ok(Some(found))
    }
}

/// What is in the tables and isn't of this company. Each one has a database of its own.
async fn others(tx: &mut PgConnection) -> Result<Vec<String>, sqlx::Error> {
    let sql = "select table_name || ': ' || how_many || ' rows aren''t of this company'
        from rows_of_other_companies()";
    sqlx::query_scalar(sql).fetch_all(tx).await
}

/// What to look at. Whoever exports only sees their own company.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Reach {
    Company,
    Database,
}

/// Checks everything in `tx`, and gives it back if nothing was changed.
pub(crate) async fn check_snapshot(
    keys: &Keys,
    mut tx: Transaction<'static, Postgres>,
    reach: Reach,
) -> Result<Transaction<'static, Postgres>, Found> {
    let mut found = Found::default();
    found.ended = check_everything(keys, &mut tx, &mut found, reach)
        .await
        .err();
    let is_intact = found.problems.is_empty() && found.unknown_keys.is_empty();
    match is_intact && found.ended.is_none() {
        true => Ok(tx),
        // Nothing was written, and the connection may be gone.
        false => Err(found),
    }
}

/// Whether only what is in the tables can give this error. The program never writes it, and the tables don't take
/// it, so someone changed them. The other errors come from the connection, from the machine, or from a query that
/// can't run, and say nothing about the documents.
pub(crate) fn comes_from_the_tables(error: &sqlx::Error) -> bool {
    match error {
        // It isn't of the type that it has to be, such as null in a column that never is.
        sqlx::Error::ColumnDecode { .. } | sqlx::Error::Decode(_) => true,
        sqlx::Error::Database(error) => error.code().is_some_and(|code| {
            // Two rows where there is only one (`cardinality_violation`), and a value that can't be read
            // (`data_exception`), that is too big (`program_limit_exceeded`), or that the disk doesn't have as it
            // was written (`data_corrupted` and `index_corrupted`).
            let code = &*code;
            code.starts_with("21")
                || code.starts_with("22")
                || matches!(code, "54000" | "XX001" | "XX002")
        }),
        _ => false,
    }
}

async fn check_everything(
    keys: &Keys,
    tx: &mut PgConnection,
    found: &mut Found,
    reach: Reach,
) -> Result<(), sqlx::Error> {
    tx.execute("savepoint checking").await?;
    let read = check_series(keys, tx, found).await;
    found.go_on(tx, "the series", read).await?;
    let looked = first_changed_cancellation(tx).await;
    found.add(tx, "the cancellations", looked).await?;
    let looked = first_line_left_behind(tx).await;
    found.add(tx, "the lines", looked).await?;
    let looked = first_there_twice(tx).await;
    found.add(tx, "what is there twice", looked).await?;
    for (what, sql) in LOGGED {
        let looked = sqlx::query_scalar(sql).fetch_optional(&mut *tx).await;
        found.add(tx, what, looked).await?;
    }
    changed_receipts(keys, tx, found).await?;
    if reach == Reach::Database {
        let read = others(tx).await.map(|it| found.problems.extend(it));
        found.go_on(tx, "every table", read).await?;
    }
    Ok(())
}

/// What the log says that there is, and isn't there. It's the only place that knows about the last document of a
/// series, if the series also forgot it. And what was issued in a series that was closed.
const LOGGED: [(&str, &str); 6] = [
    (
        "the log of the documents",
        "select 'the document ' || coalesce(min(a.document_id::text), '?')
             || ' was issued, and is gone. In all: ' || count(*)
         from audit_log a
         where a.company_id = current_company() and a.action = 'issued a document'
             and not exists (
                 select from documents d
                 where d.company_id = current_company() and d.id = a.document_id
             )
         having count(*) > 0",
    ),
    (
        "the log of the series",
        "select 'the series ' || coalesce(a.details ->> 'kind', '?') || ' '
             || coalesce(a.details ->> 'code', '?') || ' isn''t as it was created'
         from audit_log a
         where a.company_id = current_company() and a.action = 'created a series'
             and not exists (
                 select from series s
                 where s.company_id = current_company() and s.id::text = a.details ->> 'series_id'
                     -- The older ones don't say it, and then there was none.
                     and to_jsonb(s) @> (jsonb_build_object('certificate', 0) || a.details - 'series_id')
             )
         order by 1 limit 1",
    ),
    (
        "the log of the replacements",
        "select coalesce(d.document_number, (
             select n.document_number from documents n
             where n.company_id = current_company() and n.id::text = l.replacement
         ), l.replacement, '?') || ': the log says something else of the invoice that it replaces'
         from (
             select id, document_number, replaces_document_id from documents
             where company_id = current_company() and replaces_document_id is not null
         ) d
             full join (
                 select document_id, details ->> 'replacement' as replacement from audit_log
                 where company_id = current_company() and action = 'replaced an invoice'
             ) l on l.document_id = d.replaces_document_id and l.replacement = d.id::text
         where d.id is null or l.document_id is null
         order by 1 limit 1",
    ),
    (
        "the recovered documents",
        "select 'the document ' || d.document_number || ' has the same original as ' || o.document_number
         from recovered_already() d join recovered_already() o
             on o.id <> d.id and lower(o.recovers_number) = lower(d.recovers_number)
         union all
         select 'the document ' || d.document_number || ' has the same original as ' || o.document_number
         from recovered_already() d join recovered_already() o
             on o.id <> d.id and lower(o.recovers_atcud) = lower(d.recovers_atcud)
         union all
         select 'the document ' || d.document_number || ' recovers ' || o.document_number || ', which is here'
         from recovered_already() d join documents o
             on o.company_id = current_company() and o.document_number = d.recovers_number
         order by 1 limit 1",
    ),
    (
        "the sheets",
        // Also one that was left without its document, which has the customer.
        "select coalesce(i.document_number, 'the document ' || i.id, '?')
             || ': its sheet isn''t the one that was issued'
         from (
             select d.document_number, coalesce(d.id, s.document_id) as id, d.sheet_hash, s.sheet,
                 d.sheet_hash is null and not is_from_before_sheets(d.series_id, d.number)
                     and not is_document_about_a_recovered_one(d.id) as needs_one
             from (select * from documents where company_id = current_company()) d
                 full join (select * from document_sheets where company_id = current_company()) s
                     on s.document_id = d.id
             union all
             select r.document_number, coalesce(r.id, s.receipt_id), r.sheet_hash, s.sheet,
                 r.sheet_hash is null and not is_from_before_sheets(r.series_id, r.number)
                     and not is_receipt_about_a_recovered_one(r.id)
             from (select * from receipts where company_id = current_company()) r
                 full join (select * from receipt_sheets where company_id = current_company()) s
                     on s.receipt_id = r.id
         ) i
         where i.sheet_hash is distinct from sheet_hash_of(i.sheet) or i.needs_one
         order by 1 limit 1",
    ),
    (
        "the closed series",
        "select 'the document ' || i.document_number || ' was issued after its series was closed'
         from series s join (
             select series_id, document_number, saved_at from documents
                 where company_id = current_company()
             union all
             select series_id, document_number, saved_at from receipts
                 where company_id = current_company()
         ) i on i.series_id = s.id
         where s.company_id = current_company() and i.saved_at > s.closed_at
         order by i.saved_at limit 1",
    ),
];

/// Goes through every document of every series.
async fn check_series(
    keys: &Keys,
    tx: &mut PgConnection,
    found: &mut Found,
) -> Result<(), sqlx::Error> {
    // Neither the code of the AT nor the scheme for VAT is signed, but every document has them.
    let series = sqlx::query(
        "select s.id, s.kind, s.code, s.training, s.certificate, s.last_number, d.last_document, d.documents, d.of_another,
             s.last_saved_at is not distinct from d.last_saved_at as same_time
         from series s cross join lateral (
             select coalesce(max(number), 0) as last_document, count(*) as documents,
                 max(saved_at) filter (where number = s.last_number) as last_saved_at,
                 count(*) filter (
                     where atcud is distinct from s.validation_code || '-' || number
                         or cash_vat is distinct from s.cash_vat
                         or (recovers_number is null) <> (s.recovers is null)
                         or extract(year from date) <> s.recovers_year
                 ) as of_another
             from documents where company_id = current_company() and series_id = s.id
         ) d
         where s.company_id = current_company() and s.kind is distinct from 'RG'
         order by s.id",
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
        let name = name_of(series);
        let looked = changed_document(keys, tx, found, series).await;
        found.add(tx, &name, looked).await?;
    }
    Ok(())
}

/// Such as `the series FT A`, whatever it has there.
pub(crate) fn name_of(series: &PgRow) -> String {
    let text = |column| series.try_get(column).ok().flatten().unwrap_or("?");
    format!("the series {} {}", text("kind"), text("code"))
}

pub(crate) fn of_series(series: &PgRow) -> Result<OfSeries, sqlx::Error> {
    let certificate: i16 = series.try_get("certificate")?;
    Ok(OfSeries {
        is_training: series.try_get("training")?,
        certificate: certificate.into(),
    })
}

/// The first document of a series that was changed, or that is missing.
async fn changed_document(
    keys: &Keys,
    tx: &mut PgConnection,
    found: &mut Found,
    series: &PgRow,
) -> Result<Option<String>, sqlx::Error> {
    let id: Uuid = series.try_get("id")?;
    let kind: &str = series.try_get("kind")?;
    let code: &str = series.try_get("code")?;
    let last_number: i64 = series.try_get("last_number")?;
    let last_document: i64 = series.try_get("last_document")?;
    // This also finds documents missing from the end, which leave no trace in the chain.
    if last_document != last_number {
        return Ok(Some(format!(
            "the series {kind} {code} is at {last_number}, but its last document is {last_document}"
        )));
    }
    let of = of_series(series)?;
    let mut verifier = SeriesVerifier::new(kind, code, 1);
    let (mut after, mut unknown, mut previous) = (0, BTreeSet::new(), None);
    while after < last_number {
        // By number and not by how many, which would sort the rest of the series each time and leave out what
        // is there twice. For `limit all`, see `Rows`.
        let page = sqlx::query_as(
            "select (select document from document_read(d)), s.sheet from documents d
                 left join document_sheets s
                     on s.company_id = current_company() and s.document_id = d.id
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
        while let Some((Json(document), sheet)) = page.next().await? {
            let sheet: Option<String> = sheet;
            is_empty = false;
            let checked = match unknown.is_empty() {
                true => check_next(keys, &mut verifier, &document),
                // The chain can't go on, but each one still says if the one before was changed.
                false => check(&document, previous.as_deref(), keys),
            };
            previous = document["signature"].as_str().map(str::to_string);
            match checked {
                Ok(document) => {
                    let name = &document.document_number;
                    let facts = Facts::of_document(&document, of);
                    if let Some(why) = wrong_sheet(name, sheet, &facts) {
                        return Ok(Some(why));
                    }
                }
                Err(Problem::UnknownKey(version)) => {
                    if unknown.insert(version) {
                        let name = document["document_number"].as_str().unwrap_or_default();
                        found.unknown_keys.push((version, name.into()));
                    }
                }
                Err(Problem::Changed(what)) => return Ok(Some(what)),
            }
        }
        if is_empty {
            return Ok(Some(format!(
                "the series {kind} {code} has documents missing after {after}"
            )));
        }
        after += PAGE;
    }
    // As many as the last number, so the series has nothing besides the ones that were read.
    let documents: i64 = series.try_get("documents")?;
    if documents != last_number {
        return Ok(Some(format!(
            "the series {kind} {code} is at {last_number}, but it has {documents} documents"
        )));
    }
    let of_another: i64 = series.try_get("of_another")?;
    if of_another > 0 {
        return Ok(Some(format!(
            "{of_another} documents of the series {kind} {code} don't have its code from the AT, its scheme for VAT, \
             or what it recovers"
        )));
    }
    // Whoever issues next compares the clock with this time.
    let same_time: bool = series.try_get("same_time")?;
    Ok((!same_time)
        .then(|| format!("the series {kind} {code} doesn't have the time of its last document")))
}

/// What is wrong with a sheet that is the one that its document says, but that nobody could have issued with it.
pub(crate) fn wrong_sheet(name: &str, sheet: Option<String>, facts: &Facts<'_>) -> Option<String> {
    let read = sheet::read(&sheet?, facts);
    // The hash is something else to find ("the sheets"), and an older program can't read a newer one.
    matches!(read, Err(SheetProblem::Changed)).then(|| format!("{name}: {OTHER_SHEET}"))
}

fn check_next(
    keys: &Keys,
    verifier: &mut SeriesVerifier,
    document: &Value,
) -> Result<Document, Problem> {
    let document = read(document).map_err(Problem::Changed)?;
    let Some(key) = keys.get(&document.key_version) else {
        return Err(keys.mismatch(&document, MISMATCH));
    };
    let signed = document
        .signed()
        .ok_or_else(|| changed(&document, "the total isn't a number"))?;
    let notices = verifier
        .check(&signed, key)
        .map_err(|problem| match problem {
            SeriesProblem::Signature(SignatureError::Mismatch) => {
                keys.mismatch(&document, &problem.to_string())
            }
            problem => changed(&document, &problem.to_string()),
        })?;
    keys.right().insert(document.key_version);
    // The other notices are normal, but nothing here starts a chain again.
    if notices.contains(&Notice::ChainRestarted) {
        return Err(changed(&document, "the chain of signatures is broken"));
    }
    Ok(document)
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
    .fetch_optional(&mut *tx)
    .await?;
    let Some(row) = row else {
        return first_payment_left_behind(tx).await;
    };
    let document: Option<Uuid> = row.try_get("document_id")?;
    let document = document.unwrap_or_default();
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

/// The same for how an invoice-receipt was paid.
async fn first_payment_left_behind(tx: &mut PgConnection) -> Result<Option<String>, sqlx::Error> {
    let document: Option<Option<Uuid>> = sqlx::query_scalar(
        "select p.document_id from (
             select document_id from document_payments where company_id = current_company()
             union all
             select document_id from document_withholdings where company_id = current_company()
         ) p
         where not exists (
             select from documents d where d.company_id = current_company() and d.id = p.document_id
         )
         limit 1",
    )
    .fetch_optional(tx)
    .await?;
    let document = document.map(Option::unwrap_or_default);
    Ok(document.map(|it| format!("the document {it} is gone, but not how it was paid")))
}

/// Looks for what each document or receipt can only have once, and for one that is there twice, or a series.
async fn first_there_twice(tx: &mut PgConnection) -> Result<Option<String>, sqlx::Error> {
    sqlx::query_scalar(
        "select coalesce(
             (select min(document_number) from documents where company_id = current_company() and id = of),
             (select min(document_number) from receipts where company_id = current_company() and id = of),
             (select min('the series ' || kind || ' ' || code) from series
              where company_id = current_company() and id = of),
             of::text
         ) || ': ' || what
         from (
             select document_id as of, 'its cancellation is there twice' as what
             from cancellations where company_id = current_company()
             group by document_id having count(*) > 1
             union all
             select receipt_id, 'its cancellation is there twice'
             from receipt_cancellations where company_id = current_company()
             group by receipt_id having count(*) > 1
             union all
             select id, 'it is there twice'
             from series where company_id = current_company()
             group by id having count(*) > 1
             union all
             select id, 'it is there twice'
             from documents where company_id = current_company()
             group by id having count(*) > 1
             union all
             select id, 'it is there twice'
             from receipts where company_id = current_company()
             group by id having count(*) > 1
             union all
             select document_id, 'the log has twice that somebody ' || action
             from audit_log
             where company_id = current_company() and document_id is not null
                 and action in (
                     'issued a document', 'cancelled a document', 'issued a receipt', 'cancelled a receipt'
                 )
             group by document_id, action having count(*) > 1
         ) as twice
         order by 1 limit 1",
    )
    .fetch_optional(tx)
    .await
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
