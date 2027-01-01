// SPDX-License-Identifier: AGPL-3.0-or-later
//! What was found in a company that is stopped, for whoever makes the program to say what happened (Decreto-Lei
//! n.º 28/2019, article 11(2)(c)). It only reads, and has nothing of a customer, of a sale or of who works there: what
//! was written by hand in the tables only goes there if it has the shape of what the program writes.

use crate::document::Document;
use crate::installing::SERIES_KINDS;
use crate::integrity::{Checker, Keys, comes_from_the_tables, registered_keys};
use crate::receipt::{RECEIPT, Receipt};
use crate::restored::read_alone;
use open_fatura_motor::{DocumentNumber, SignedFields, is_date, is_series_identifier};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::types::Json;
use sqlx::{Executor, PgConnection, Row};
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

/// Of [`Description`]. Another program reads it, so whatever changes there needs another number.
const FORMAT: u32 = 1;

/// The amounts, the names and the texts of the documents never go here, nor what could show that a document is of
/// someone, such as its hash.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Description {
    pub format: u32,
    /// The version of this program, and the last migration of the tables.
    pub program: &'static str,
    /// `None` if it isn't the number of a migration.
    pub tables: Option<i64>,
    /// The last migration that this program knows. With newer tables, what looks changed to it may be right.
    pub known_tables: i64,
    /// UTC, as every other time here, except the ones of the documents.
    pub at: String,
    pub company: Uuid,
    pub nif: String,
    /// What keeps the company from issuing.
    pub open: Vec<OpenFailure>,
    pub closed: Vec<ClosedFailure>,
    /// What this version finds now, which was not recorded.
    pub check: Check,
    /// The ones that the failures and the check name.
    pub documents: Vec<NamedDocument>,
    pub series: Vec<SeriesState>,
    pub keys: BTreeMap<u32, KeyState>,
    pub restorations: Vec<Restoration>,
    /// What the database couldn't give: tables, such as `document_lines`, and parts of the check, such as `the lines`. What
    /// was there may be missing from the rest of this, and then the check isn't whole.
    pub unread: BTreeSet<String>,
    /// The tables that nobody looked at, because the account that checks the documents can't see them, such as `customers`.
    /// `is_whole` says nothing about them.
    pub not_seen: BTreeSet<String>,
    /// The ones that this program didn't make.
    pub other_tables: OtherTables,
}

/// Only how many: whoever made them chose their names, which can say anything.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct OtherTables {
    pub unread: usize,
    pub not_seen: usize,
}

/// What the check wrote, or writes now. `text` is `None` if it has something that the program never writes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Said {
    pub text: Option<String>,
    /// The numbers of the documents and receipts that it names.
    pub documents: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OpenFailure {
    pub id: Uuid,
    pub found_at: String,
    #[serde(flatten)]
    pub said: Said,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ClosedFailure {
    pub id: Uuid,
    pub found_at: String,
    pub closed_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Check {
    /// It got to the end, and everything could be read. Otherwise, there can be more to find.
    pub is_whole: bool,
    /// The versions of the keys without which something wasn't checked.
    pub without_keys: Vec<u32>,
    /// Only the first one of each series, and of each of the other things that are checked.
    pub problems: Vec<Finding>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Finding {
    /// Whether it's one of the failures that are open.
    pub is_recorded: bool,
    #[serde(flatten)]
    pub said: Said,
}

/// A document or a receipt. What can't be read is `None`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
pub struct NamedDocument {
    pub number: String,
    pub is_there: bool,
    pub date: Option<String>,
    /// Local time.
    pub issued_at: Option<String>,
    pub key_version: Option<u32>,
    /// Whether this version finds in it everything that a document has.
    pub is_complete: bool,
    /// How many things it has that this version doesn't know. A newer version may have issued it. Their names aren't
    /// here: this version can't say what they are.
    pub unknown_fields: usize,
}

/// `None` is for what isn't as the log says that the series was created, or can't be of a series.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SeriesState {
    pub id: Option<Uuid>,
    pub kind: Option<String>,
    pub code: Option<String>,
    pub closed_at: Option<String>,
    pub last_number: Option<i64>,
    /// How many are there. `None` if they can't be counted.
    pub documents: Option<i64>,
    /// Of the one with the last number, if its key made it for what is there.
    pub last_signature: Option<String>,
    /// `None` if there is no document with the last number.
    pub last_signature_state: Option<SignatureState>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SignatureState {
    Right,
    /// It doesn't match what is there. That can be because of the document, of the one before it, or of the key.
    NoMatch,
    /// Nobody can tell, because the key of its version isn't here.
    WithoutKey,
    /// Nobody can tell, because the document can't be read, or isn't complete.
    Unread,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum KeyState {
    /// The one that the database knows.
    Right,
    Missing,
    Another,
    /// The database doesn't know which one it is.
    Unproved,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Restoration {
    pub number: Option<i64>,
    pub at: String,
}

/// The last migration of the tables. Connect with the account `open_fatura_owner`.
pub async fn last_migration(owner: &mut PgConnection) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar("select coalesce(max(version), 0) from _sqlx_migrations where success")
        .fetch_one(owner)
        .await
}

/// Their files start with four digits.
const LAST_POSSIBLE_MIGRATION: i64 = 9999;

const UTC: &str = "'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"'";

impl Checker {
    /// Everything is of the same moment, and nothing is written. `None` if the company isn't stopped. `tables` is what
    /// [`last_migration`] gave.
    pub async fn describe(
        &self,
        company: Uuid,
        nif: &str,
        tables: i64,
    ) -> Result<Option<Description>, sqlx::Error> {
        let mut tx = self.snapshot(company).await?;
        let at = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "select to_char(now() at time zone 'UTC', {UTC})"
        )));
        let at = at.fetch_one(&mut *tx).await?;
        let (recorded, closed) = failures(&mut tx).await?;
        if recorded.is_empty() {
            return Ok(None);
        }
        // Each part is read by itself, because the ones that can't be read are why some companies stop.
        tx.execute("savepoint checking").await?;
        let mut unread = Unread::default();
        let read = Known::read(&mut tx).await;
        let known = unread.or_none(&mut tx, "audit_log", read).await?;
        let known = known.unwrap_or_default();
        let series = series(&mut tx, &self.keys, &known, &mut unread).await?;
        let read = restorations(&mut tx).await;
        let restorations = unread.or_none(&mut tx, "restorations", read).await?;
        let read = registered_keys(&mut *tx).await;
        let registered = unread.or_none(&mut tx, "signing_keys", read).await?;
        let keys = registered
            .unwrap_or_default()
            .into_iter()
            .filter(|(version, _)| short(i64::from(*version)).is_some())
            .map(|(version, key)| (version, self.state_of(version, key)))
            .collect();
        let found = self.look_at(&mut tx).await?;
        let problems = found.problems.iter().map(|problem| Finding {
            is_recorded: recorded.iter().any(|it| it.problem == *problem),
            said: known.say(problem),
        });
        let mut check = Check {
            is_whole: found.is_whole(),
            without_keys: found
                .unknown_keys
                .iter()
                .map(|(it, _)| *it)
                .filter(|it| short(i64::from(*it)).is_some())
                .collect(),
            problems: problems.collect(),
        };
        let open: Vec<_> = recorded
            .into_iter()
            .map(|it| OpenFailure {
                id: it.id,
                found_at: it.found_at,
                said: known.say(&it.problem),
            })
            .collect();
        let named = open.iter().map(|it| &it.said);
        let named = named.chain(check.problems.iter().map(|it| &it.said));
        let named: BTreeSet<_> = named.flat_map(|it| it.documents.clone()).collect();
        let mut documents = Vec::new();
        for number in named {
            documents.push(document(&mut tx, number, &mut unread).await?);
        }
        let (not_seen, other_tables) = unread.look_at_tables(&mut tx).await?;
        unread
            .0
            .extend(found.unread.iter().map(|it| known.part(it)));
        check.is_whole &= unread.0.is_empty() && other_tables.unread == 0;
        tx.rollback().await?;
        Ok(Some(Description {
            format: FORMAT,
            program: env!("CARGO_PKG_VERSION"),
            tables: Some(tables).filter(|it| (1..=LAST_POSSIBLE_MIGRATION).contains(it)),
            known_tables: crate::last_known_migration(),
            at,
            company,
            nif: nif.into(),
            open,
            closed,
            check,
            documents,
            series,
            keys,
            restorations: restorations.unwrap_or_default(),
            unread: unread.0,
            not_seen,
            other_tables,
        }))
    }
}

/// After an error, Postgres only goes on from the last savepoint.
async fn go_on(tx: &mut PgConnection) -> Result<(), sqlx::Error> {
    tx.execute("rollback to savepoint checking").await?;
    Ok(())
}

/// What the tables couldn't give. Whatever is read here goes through it, or the description would look complete.
#[derive(Default)]
struct Unread(BTreeSet<String>);

impl Unread {
    /// What was read. If the tables can't give it, there is nothing, and `what` stays here.
    async fn or_none<T>(
        &mut self,
        tx: &mut PgConnection,
        what: &str,
        read: Result<T, sqlx::Error>,
    ) -> Result<Option<T>, sqlx::Error> {
        match read {
            Err(error) if comes_from_the_tables(&error) => {
                go_on(tx).await?;
                self.0.insert(what.into());
                Ok(None)
            }
            read => read.map(Some),
        }
    }

    /// Reads every row of every table that this account sees, whatever it's for. The rest only says which part of the check
    /// didn't end, and nothing else reads what it doesn't need. Gives the tables that it can't see, and
    /// how many others there are.
    async fn look_at_tables(
        &mut self,
        tx: &mut PgConnection,
    ) -> Result<(BTreeSet<String>, OtherTables), sqlx::Error> {
        let tables: Vec<(String, Option<String>)> = sqlx::query_as(
            "select c.relname::text,
                 'select count(row(' || string_agg(quote_ident(a.attname), ', ' order by a.attnum)
                     filter (where has_column_privilege(c.oid, a.attnum, 'select'))
                     || ')::text) from ' || quote_ident(c.relname)
             from pg_class c join pg_attribute a on a.attrelid = c.oid
             where c.relnamespace = 'public'::regnamespace and c.relkind in ('r', 'p', 'v')
                 and a.attnum > 0 and not a.attisdropped
             group by c.relname order by c.relname",
        )
        .fetch_all(&mut *tx)
        .await?;
        let own: BTreeSet<_> = crate::own_tables().collect();
        let (mut not_seen, mut others) = (BTreeSet::new(), OtherTables::default());
        for (table, all) in tables {
            let is_own = own.contains(&*table);
            let Some(all) = all else {
                if is_own {
                    not_seen.insert(table);
                } else {
                    others.not_seen += 1;
                }
                continue;
            };
            // An index can answer without opening the pages. Each time, because going on after an error forgets it.
            let pages = "set local enable_indexscan = off; set local enable_bitmapscan = off;
                set local enable_indexonlyscan = off";
            tx.execute(sqlx::raw_sql(pages)).await?;
            let read: Result<i64, _> = sqlx::query_scalar(sqlx::AssertSqlSafe(all))
                .fetch_one(&mut *tx)
                .await;
            if is_own {
                self.or_none(tx, &table, read).await?;
            } else {
                let read = Self::default().or_none(tx, "", read).await?;
                others.unread += usize::from(read.is_none());
            }
        }
        Ok((not_seen, others))
    }
}

struct Recorded {
    id: Uuid,
    found_at: String,
    problem: String,
}

async fn failures(
    tx: &mut PgConnection,
) -> Result<(Vec<Recorded>, Vec<ClosedFailure>), sqlx::Error> {
    let sql = format!(
        "select id, to_char(found_at at time zone 'UTC', {UTC}) as found_at, problem,
             to_char(closed_at at time zone 'UTC', {UTC}) as closed_at
         from integrity_failures where company_id = current_company() order by integrity_failures.found_at, id"
    );
    let rows = sqlx::query(sqlx::AssertSqlSafe(sql)).fetch_all(tx).await?;
    let (mut open, mut closed) = (Vec::new(), Vec::new());
    for row in rows {
        let (id, found_at) = (row.try_get("id")?, row.try_get("found_at")?);
        match row.try_get("closed_at")? {
            Some(closed_at) => closed.push(ClosedFailure {
                id,
                found_at,
                closed_at,
            }),
            None => open.push(Recorded {
                id,
                found_at,
                problem: row.try_get("problem")?,
            }),
        }
    }
    Ok((open, closed))
}

async fn series(
    tx: &mut PgConnection,
    keys: &Keys,
    known: &Known,
    unread: &mut Unread,
) -> Result<Vec<SeriesState>, sqlx::Error> {
    type Row = (
        Option<Uuid>,
        Option<String>,
        Option<String>,
        Option<i64>,
        Option<String>,
    );
    let sql = format!(
        "select id, kind, code, last_number, to_char(closed_at at time zone 'UTC', {UTC}) from series
         where company_id = current_company() order by kind, code, id"
    );
    let read = sqlx::query_as(sqlx::AssertSqlSafe(sql))
        .fetch_all(&mut *tx)
        .await;
    let rows: Option<Vec<Row>> = unread.or_none(tx, "series", read).await?;
    let mut all = Vec::new();
    for (id, kind, code, last_number, closed_at) in rows.unwrap_or_default() {
        let mut documents = Some(0);
        for table in ["documents", "receipts"] {
            let count = format!(
                "select count(*) from {table} where company_id = current_company() and series_id = $1"
            );
            let count: Result<i64, _> = sqlx::query_scalar(sqlx::AssertSqlSafe(count))
                .bind(id)
                .fetch_one(&mut *tx)
                .await;
            let count = unread.or_none(tx, table, count).await?;
            documents = documents.zip(count).map(|(all, more)| all + more);
        }
        let (last_signature, last_signature_state) =
            last_signature(tx, keys, id, last_number, unread).await?;
        all.push(SeriesState {
            id,
            kind: kind.filter(|it| is_kind(it) && known.is_as_created(id, |(kind, _)| kind == it)),
            code: code.filter(|it| {
                is_series_identifier(it) && known.is_as_created(id, |(_, code)| code == it)
            }),
            closed_at,
            last_number: last_number.and_then(short),
            documents,
            last_signature,
            last_signature_state,
        });
    }
    Ok(all)
}

async fn restorations(tx: &mut PgConnection) -> Result<Vec<Restoration>, sqlx::Error> {
    let sql = format!(
        "select number::bigint, to_char(at at time zone 'UTC', {UTC}) from restorations
         where company_id = current_company() order by number"
    );
    let rows: Vec<(i64, String)> = sqlx::query_as(sqlx::AssertSqlSafe(sql))
        .fetch_all(tx)
        .await?;
    let rows = rows.into_iter();
    Ok(rows
        .map(|(number, at)| Restoration {
            number: short(number),
            at,
        })
        .collect())
}

fn is_kind(kind: &str) -> bool {
    SERIES_KINDS.contains(&kind)
}

/// The signature of the last document or receipt of a series, if the key of its version made it for what is there.
async fn last_signature(
    tx: &mut PgConnection,
    keys: &Keys,
    series: Option<Uuid>,
    number: Option<i64>,
    unread: &mut Unread,
) -> Result<(Option<String>, Option<SignatureState>), sqlx::Error> {
    let last = |table: &str, read: &str| {
        format!(
            "select {read}(it), (
                 select min(p.signature) from {table} p
                 where p.company_id = current_company() and p.series_id = $1 and p.number = $2 - 1
             ) from {table} it
             where it.company_id = current_company() and it.series_id = $1 and it.number = $2 order by it.id limit 1"
        )
    };
    let nobody_knows = (None, Some(SignatureState::Unread));
    for (table, read) in [("documents", "document_json"), ("receipts", "receipt_json")] {
        let row = sqlx::query_as(sqlx::AssertSqlSafe(last(table, read)))
            .bind(series)
            .bind(number)
            .fetch_optional(&mut *tx)
            .await;
        let row: Option<Option<(Json<Value>, Option<String>)>> =
            unread.or_none(tx, table, row).await?;
        let Some(row) = row else {
            return Ok(nobody_knows);
        };
        let Some((Json(stored), previous)) = row else {
            continue;
        };
        let previous = previous.as_deref();
        return Ok(match table {
            "receipts" => match Receipt::deserialize(&stored) {
                Ok(it) => proved(keys, it.key_version, it.signed(previous), &it.signature),
                Err(_) => nobody_knows,
            },
            _ => match Document::deserialize(&stored) {
                Ok(it) => proved(
                    keys,
                    it.key_version,
                    it.signed_after(previous),
                    &it.signature,
                ),
                Err(_) => nobody_knows,
            },
        });
    }
    Ok((None, None))
}

fn proved(
    keys: &Keys,
    version: u32,
    fields: Option<SignedFields<'_>>,
    signature: &str,
) -> (Option<String>, Option<SignatureState>) {
    let Some(key) = keys.get(&version) else {
        return (None, Some(SignatureState::WithoutKey));
    };
    match fields.is_some_and(|it| key.verify(&it, signature).is_ok()) {
        true => (Some(signature.into()), Some(SignatureState::Right)),
        false => (None, Some(SignatureState::NoMatch)),
    }
}

/// The document or the receipt with this number, which is of a series that is here.
async fn document(
    tx: &mut PgConnection,
    number: String,
    unread: &mut Unread,
) -> Result<NamedDocument, sqlx::Error> {
    let is_receipt = number.starts_with(&format!("{RECEIPT} "));
    let sql = match is_receipt {
        true => {
            "select receipt_json(r) from receipts r where company_id = current_company() and document_number = $1
             order by id limit 1"
        }
        false => {
            "select document_json(d) from documents d where company_id = current_company() and document_number = $1
             order by id limit 1"
        }
    };
    let read = sqlx::query_scalar(sql)
        .bind(&number)
        .fetch_optional(&mut *tx)
        .await;
    let table = if is_receipt { "receipts" } else { "documents" };
    let stored: Option<Option<Json<Value>>> = unread.or_none(tx, table, read).await?;
    let Some(stored) = stored else {
        return Ok(NamedDocument {
            number,
            is_there: true,
            ..NamedDocument::default()
        });
    };
    let Some(Json(stored)) = stored else {
        return Ok(NamedDocument {
            number,
            ..NamedDocument::default()
        });
    };
    let read = |name: &str, is_right: fn(&str) -> bool| {
        let text = stored[name].as_str().filter(|it| is_right(it));
        text.map(str::to_string)
    };
    let version = stored["key_version"].as_i64().and_then(short);
    let unknown = match is_receipt {
        true => unknown_fields::<Receipt>(&stored),
        false => unknown_fields::<Document>(&stored),
    };
    Ok(NamedDocument {
        is_there: true,
        date: read("date", is_date),
        issued_at: read("system_entry_date", is_date_time),
        key_version: version.and_then(|it| u32::try_from(it).ok()),
        is_complete: unknown.is_some(),
        unknown_fields: unknown.unwrap_or_default(),
        number,
    })
}

/// What each line has in the tables besides what was issued, and that no hash covers.
const NOT_ISSUED: [&str; 4] = ["company_id", "document_id", "receipt_id", "line_number"];

/// How many different things are in `stored` and not in a `T`, or `None` if it isn't one.
fn unknown_fields<T: Serialize + DeserializeOwned>(stored: &Value) -> Option<usize> {
    let known = serde_json::to_value(T::deserialize(stored).ok()?).ok()?;
    let mut unknown = BTreeSet::new();
    compare(stored, &known, "", &mut unknown);
    Some(unknown.len())
}

fn compare(stored: &Value, known: &Value, place: &str, unknown: &mut BTreeSet<String>) {
    match (stored, known) {
        (Value::Object(stored), Value::Object(known)) => {
            for (name, value) in stored {
                let is_nothing = value.is_null() || value.as_array().is_some_and(Vec::is_empty);
                let place = format!("{place}{name}");
                match known.get(name) {
                    Some(known) => compare(value, known, &format!("{place}."), unknown),
                    // The documents that don't have it don't say so.
                    None if is_nothing => {}
                    None if place != *name && NOT_ISSUED.contains(&&**name) => {}
                    None => {
                        unknown.insert(place);
                    }
                }
            }
        }
        (Value::Array(stored), Value::Array(known)) => {
            for (stored, known) in stored.iter().zip(known) {
                compare(stored, known, place, unknown);
            }
        }
        _ => {}
    }
}

/// Each problem that the check found, as the program writes it for any company: with `…` for the names, the numbers and the codes,
/// which can have anything. `None` for what it never writes.
pub async fn without_names(
    owner: &mut PgConnection,
    company: Uuid,
    problems: &[String],
) -> Result<Vec<Option<String>>, sqlx::Error> {
    let known = read_alone(owner, company, Known::read).await?;
    Ok(problems.iter().map(|it| known.without_names(it)).collect())
}

/// What a text can name to go in the description.
#[derive(Default)]
struct Known {
    /// The kind and the code of each series, by its identifier, as the log says that they were created.
    created: BTreeMap<String, Vec<(String, String)>>,
    /// Such as `FT A`, as the log says that they were created.
    series: BTreeSet<String>,
}

impl Known {
    async fn read(tx: &mut PgConnection) -> Result<Self, sqlx::Error> {
        type Row = (Option<String>, Option<String>, Option<String>);
        let rows: Vec<Row> = sqlx::query_as(
            "select details ->> 'series_id', details ->> 'kind', details ->> 'code' from audit_log
             where company_id = current_company() and action = 'created a series'",
        )
        .fetch_all(tx)
        .await?;
        let mut series = BTreeSet::new();
        let mut created: BTreeMap<String, Vec<_>> = BTreeMap::new();
        for (id, kind, code) in rows {
            let (kind, code) = (kind.unwrap_or_default(), code.unwrap_or_default());
            if is_kind(&kind) && is_series_identifier(&code) {
                series.insert(format!("{kind} {code}"));
            }
            created
                .entry(id.unwrap_or_default())
                .or_default()
                .push((kind, code));
        }
        Ok(Self { created, series })
    }

    /// If the log has the series, and says this of it each time.
    fn is_as_created(
        &self,
        series: Option<Uuid>,
        is_this: impl Fn(&(String, String)) -> bool,
    ) -> bool {
        let created = series.and_then(|it| self.created.get(&it.to_string()));
        created.is_some_and(|it| it.iter().all(is_this))
    }

    /// The whole text has to be one that the check writes, or it's left out. The documents that it names stay.
    fn say(&self, problem: &str) -> Said {
        let words: Vec<_> = problem.split_whitespace().collect();
        let (sentence, documents) = self.sentence(&words);
        Said {
            text: sentence.map(|_| words.join(" ")),
            documents,
        }
    }

    fn without_names(&self, problem: &str) -> Option<String> {
        let words: Vec<_> = problem.split_whitespace().collect();
        let mut sentence = self.sentence(&words).0?.to_string();
        for place in ["{d}", "{s}", "{u}", "{n}", "{c}"] {
            sentence = sentence.replace(place, "…");
        }
        Some(sentence)
    }

    /// The one of the program that these words are, and the documents that they name.
    fn sentence(&self, words: &[&str]) -> (Option<&'static str>, Vec<String>) {
        let (mut place, mut shape, mut documents) = (0, Vec::new(), Vec::new());
        while let Some(word) = words.get(place) {
            place += 1;
            let (core, end) = without_end(word);
            let next = words.get(place).filter(|_| is_kind(word) || *word == "?");
            let next = next.map(|it| without_end(it));
            let named = next.map(|(it, end)| (format!("{word} {it}"), end));
            match named {
                Some((named, end)) if self.is_series(&named) => {
                    place += 1;
                    shape.push(format!("{{s}}{end}"));
                }
                Some((named, end)) if self.is_document(&named) => {
                    place += 1;
                    shape.push(format!("{{d}}{end}"));
                    if !documents.contains(&named) {
                        documents.push(named);
                    }
                }
                _ if is_short(core) => shape.push(format!("{{n}}{end}")),
                _ if core.len() == 36 && Uuid::try_parse(core).is_ok() => {
                    shape.push(format!("{{u}}{end}"));
                }
                _ if is_unread(word) => shape.push("({c})".into()),
                _ => shape.push((*word).into()),
            }
        }
        let shape = shape.join(" ");
        let known = SENTENCES.iter().copied().find(|it| *it == shape);
        let of_another = || {
            self.is_of_another_company(words)
                .then_some(OF_ANOTHER_COMPANY)
        };
        (known.or_else(of_another), documents)
    }

    /// A part of the check, as it says it. The name of a series can have anything.
    fn part(&self, name: &str) -> String {
        let said = self.say(&format!("{name}: can't be read to the end (?)"));
        said.text
            .map_or("a part of the check".into(), |_| name.into())
    }

    fn is_of_another_company(&self, words: &[&str]) -> bool {
        let [table, number, rest @ ..] = words else {
            return false;
        };
        let table = table.strip_suffix(':').unwrap_or_default();
        crate::own_tables().any(|it| it == table)
            && is_short(number)
            && rest.join(" ") == OF_ANOTHER_COMPANY
    }

    /// The check writes `?` for what isn't there.
    fn is_series(&self, name: &str) -> bool {
        self.series.contains(name)
            || match name.split_once(' ') {
                Some(("?", code)) => self
                    .series
                    .iter()
                    .any(|it| it.ends_with(&format!(" {code}"))),
                Some((_, code)) => code == "?",
                None => false,
            }
    }

    fn is_document(&self, number: &str) -> bool {
        DocumentNumber::parse(number).is_ok_and(|it| {
            is_short(it.sequence) && self.series.contains(&format!("{} {}", it.kind, it.series))
        })
    }
}

/// Such as `2026-12-30T10:00:00`.
fn is_date_time(text: &str) -> bool {
    let Some((date, time)) = text.split_once('T') else {
        return false;
    };
    let parts: Vec<_> = time.split(':').collect();
    let is_part = |it: &&str| it.len() == 2 && it.bytes().all(|it| it.is_ascii_digit());
    is_date(date) && parts.len() == 3 && parts.iter().all(is_part)
}

/// A word, and the punctuation after it.
fn without_end(word: &str) -> (&str, &str) {
    word.split_at(word.trim_end_matches([':', ',', '.']).len())
}

/// Such as `(22P02)`, or the column that it was reading.
fn is_unread(word: &str) -> bool {
    let inside = word.strip_prefix('(').and_then(|it| it.strip_suffix(')'));
    inside.is_some_and(|it| {
        it == "?"
            || is_short(it)
            || is_state(it)
            || COLUMNS.split_whitespace().any(|column| column == it)
    })
}

/// How many there are, or a position. A NIF or a phone number is longer.
fn is_short(number: &str) -> bool {
    (1..=8).contains(&number.len()) && number.bytes().all(|it| it.is_ascii_digit())
}

/// The same for one that comes from a column.
fn short(number: i64) -> Option<i64> {
    (0..100_000_000).contains(&number).then_some(number)
}

/// The code of an error that only the tables give.
fn is_state(word: &str) -> bool {
    let is_of_the_tables = ["21", "22", "54", "XX"]
        .iter()
        .any(|it| word.starts_with(it));
    let is_letter = |it: u8| it.is_ascii_digit() || it.is_ascii_uppercase();
    word.len() == 5 && is_of_the_tables && word.bytes().all(is_letter)
}

/// Everything that the check says. `{d}` is a document or a receipt, `{s}` a series, `{u}` an identifier, `{n}` a number and
/// `{c}` what couldn't be read. The one of [`OF_ANOTHER_COMPANY`] is apart.
const SENTENCES: &[&str] = &[
    ": it isn't a complete document any more",
    "?: its sheet isn't the one that was issued",
    "?: the log says something else of the invoice that it replaces",
    "documents that receipts settle and that are gone, or have more than their total: {n}",
    "documents that receipts settle and that are gone, or have more than their total: can't be read to the end ({c})",
    "documents without a series: {n}",
    "{d} should be there, but it's {d}",
    "{d}: dates must be YYYY-MM-DD or YYYY-MM-DDThh:mm:ss",
    "{d}: expected number {n}",
    "{d}: it doesn't add up",
    "{d}: it is there twice",
    "{d}: it isn't a complete document any more",
    "{d}: its cancellation is there twice",
    "{d}: its key never signed anything",
    "{d}: its sheet isn't the one that was issued",
    "{d}: the cancellation is gone",
    "{d}: the cancellation isn't the one that was saved",
    "{d}: the chain of signatures is broken",
    "{d}: the content isn't the one that was issued",
    "{d}: the document belongs to another series",
    "{d}: the document number isn't valid",
    "{d}: the log has twice that somebody cancelled a document",
    "{d}: the log has twice that somebody cancelled a receipt",
    "{d}: the log has twice that somebody issued a document",
    "{d}: the log has twice that somebody issued a receipt",
    "{d}: the log says something else of the invoice that it replaces",
    "{d}: the number isn't the one that was signed",
    "{d}: the number must be like FT A/1, with up to {n} characters",
    "{d}: the number must be like {d}, with up to {n} characters",
    "{d}: the previous signature must be {n} characters of base64",
    "{d}: the public key must be a 1024-bit RSA key in PEM",
    "{d}: the receipt isn't the one that was issued",
    "{d}: the signature doesn't match the document",
    "{d}: the signature must be {n} characters of base64",
    "{d}: the total isn't a number",
    "{d}: the total must be zero or more, rounded to two decimal places",
    "{d}: what was paid isn't its total",
    "every table: can't be read to the end ({c})",
    "{n} documents of the series {s} don't have its code from the AT, its scheme for VAT, or what it recovers",
    "{n} receipts of the series {s} don't have its code from the AT",
    "receipts that are gone, or without a series: can't be read to the end ({c})",
    "receipts that are gone, or without a series: {n}",
    "the cancellations: can't be read to the end ({c})",
    "the cancelled document {u} is gone",
    "the closed series: can't be read to the end ({c})",
    "the document ? was issued, and is gone. In all: {n}",
    "the document {d} has the same original as {d}",
    "the document {d} recovers {d}, which is here",
    "the document {d} was issued after its series was closed",
    "the document {u} is gone",
    "the document {u} is gone, but not how it was paid",
    "the document {u} is gone, but not its lines",
    "the document {u} replaces another",
    "the document {u} was issued, and is gone. In all: {n}",
    "the document {u}: its sheet isn't the one that was issued",
    "the invoice {d}, which {d} corrects, is gone",
    "the last document should be none, but it's {d}",
    "the last document should be {d}, but it's none",
    "the last document should be {d}, but it's {d}",
    "the last receipt should be none, but it's {d}",
    "the last receipt should be {d}, but it's none",
    "the last receipt should be {d}, but it's {d}",
    "the lines: can't be read to the end ({c})",
    "the log of the documents: can't be read to the end ({c})",
    "the log of the replacements: can't be read to the end ({c})",
    "the log of the series: can't be read to the end ({c})",
    "the receipt {u} is gone",
    "the recovered documents: can't be read to the end ({c})",
    "the registered keys: can't be read to the end ({c})",
    "the series of receipts: can't be read to the end ({c})",
    "the series {s} doesn't have the time of its last document",
    "the series {s} doesn't have the time of its last receipt",
    "the series {s} has documents missing after {n}",
    "the series {s} has receipts missing after {n}",
    "the series {s} is at {n}, but it has {n} documents",
    "the series {s} is at {n}, but it has {n} receipts",
    "the series {s} is at {n}, but its last document is {n}",
    "the series {s} is at {n}, but its last receipt is {n}",
    "the series {s} isn't as it was created",
    "the series {s}: can't be read to the end ({c})",
    "the series {s}: it is there twice",
    "the series: can't be read to the end ({c})",
    "the sheets: can't be read to the end ({c})",
    "{u}: it is there twice",
    "{u}: its cancellation is there twice",
    "{u}: the log has twice that somebody cancelled a document",
    "{u}: the log has twice that somebody cancelled a receipt",
    "{u}: the log has twice that somebody issued a document",
    "{u}: the log has twice that somebody issued a receipt",
    "{u}: the log says something else of the invoice that it replaces",
    "what is there twice: can't be read to the end ({c})",
];

/// After the name of a table and how many there are.
const OF_ANOTHER_COMPANY: &str = "rows aren't of this company";

/// What the check asks the database for, and can find something else in its place.
const COLUMNS: &str = "cancellation certificate code document_id document_number documents id invoice kind last_document \
    last_number last_receipt logged note of_another receipts same_time table_name training version";

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use serde_json::json;

    fn known() -> Known {
        let series = ["FT A", "NC A", "RG A"];
        Known {
            created: BTreeMap::new(),
            series: series.map(str::to_string).into(),
        }
    }

    /// What `integrity.rs`, `receipt.rs`, `issue.rs` and the engine can say. A new sentence goes here, and in
    /// [`SENTENCES`], or whoever makes the program only reads that there is one.
    #[test]
    fn every_sentence_of_the_check_is_known() {
        for sentence in [
            "FT A/1: the content isn't the one that was issued",
            "FT A/1: it isn't a complete document any more",
            ": it isn't a complete document any more",
            "FT A/1: the number isn't the one that was signed",
            "FT A/1: what was paid isn't its total",
            "FT A/1: the signature doesn't match the document",
            "FT A/1: its sheet isn't the one that was issued",
            "FT A/1: the total isn't a number",
            "FT A/1: the chain of signatures is broken",
            "FT A/1: the document number isn't valid",
            "FT A/1: the document belongs to another series",
            "FT A/1: expected number 2",
            "FT A/1: the public key must be a 1024-bit RSA key in PEM",
            "FT A/1: dates must be YYYY-MM-DD or YYYY-MM-DDThh:mm:ss",
            "FT A/1: the number must be like FT A/1, with up to 60 characters",
            "FT A/1: the total must be zero or more, rounded to two decimal places",
            "FT A/1: the signature must be 172 characters of base64",
            "FT A/1: the previous signature must be 172 characters of base64",
            "FT A/1: its key never signed anything",
            "FT A/1: the cancellation is gone",
            "FT A/1: the cancellation isn't the one that was saved",
            "FT A/1: its cancellation is there twice",
            "FT A/1: it is there twice",
            "the series FT A: it is there twice",
            "FT A/1: the log has twice that somebody issued a document",
            "FT A/1: the log has twice that somebody cancelled a document",
            "FT A/1: the log says something else of the invoice that it replaces",
            "the last document should be FT A/2, but it's none",
            "the last receipt should be RG A/2, but it's RG A/1",
            "the document 01980000-0000-7000-8000-000000000001 is gone",
            "the document 01980000-0000-7000-8000-000000000001 is gone, but not its lines",
            "the document 01980000-0000-7000-8000-000000000001 is gone, but not how it was paid",
            "the document 01980000-0000-7000-8000-000000000001 replaces another",
            "the cancelled document 01980000-0000-7000-8000-000000000001 is gone",
            "the invoice FT A/1, which NC A/1 corrects, is gone",
            "the document 01980000-0000-7000-8000-000000000001 was issued, and is gone. In all: 2",
            "the document ? was issued, and is gone. In all: 2",
            "the document 01980000-0000-7000-8000-000000000001: its sheet isn't the one that was issued",
            "the series FT A isn't as it was created",
            "the document FT A/1 has the same original as FT A/2",
            "the document FT A/2 recovers FT A/1, which is here",
            "the document FT A/1 was issued after its series was closed",
            "documents without a series: 3",
            "the series FT A is at 5, but its last document is 4",
            "the series FT A has documents missing after 0",
            "the series FT A is at 5, but it has 6 documents",
            "3 documents of the series FT A don't have its code from the AT, its scheme for VAT, or what it recovers",
            "the series FT A doesn't have the time of its last document",
            "the series RG A is at 5, but its last receipt is 4",
            "the series RG A has receipts missing after 0",
            "the series RG A is at 5, but it has 6 receipts",
            "3 receipts of the series RG A don't have its code from the AT",
            "the series RG A doesn't have the time of its last receipt",
            "RG A/1: the receipt isn't the one that was issued",
            "RG A/2 should be there, but it's RG A/1",
            "RG A/1: it doesn't add up",
            "the receipt 01980000-0000-7000-8000-000000000001 is gone",
            "receipts that are gone, or without a series: 1",
            "documents that receipts settle and that are gone, or have more than their total: 1",
            "document_lines: 3 rows aren't of this company",
            "the series: can't be read to the end (22P02)",
            "the cancellations: can't be read to the end (cancellation)",
            "the lines: can't be read to the end (document_id)",
            "what is there twice: can't be read to the end (0)",
            "the log of the documents: can't be read to the end (21000)",
            "the log of the series: can't be read to the end (XX001)",
            "the log of the replacements: can't be read to the end (54000)",
            "the recovered documents: can't be read to the end (22P02)",
            "the sheets: can't be read to the end (22P02)",
            "the closed series: can't be read to the end (?)",
            "the series of receipts: can't be read to the end (last_number)",
            "the series FT A: can't be read to the end (22P02)",
            "the series ? A: can't be read to the end (kind)",
            "the series FT ?: can't be read to the end (code)",
            "every table: can't be read to the end (table_name)",
            "the registered keys: can't be read to the end (version)",
            "receipts that are gone, or without a series: can't be read to the end (XX001)",
            "documents that receipts settle and that are gone, or have more than their total: can't be read to the end (XX001)",
        ] {
            let said = known().say(sentence);
            assert_eq!(said.text.as_deref(), Some(sentence));
        }
        let said = known().say("the last document should be FT A/2, but it's FT A/1");
        assert_eq!(said.documents, ["FT A/2", "FT A/1"]);
    }

    /// Someone can write anything in the tables, and it can be of a customer.
    #[test]
    fn a_text_with_anything_else_is_left_out() {
        for (text, documents) in [
            ("FT A/1: Rita Exemplo", vec!["FT A/1"]),
            (
                "FT Rita/1: the content isn't the one that was issued",
                vec![],
            ),
            ("FT B/1: the content isn't the one that was issued", vec![]),
            ("the series FT Rita isn't as it was created", vec![]),
            ("the series ? Rita: can't be read to the end (kind)", vec![]),
            ("the document 599999993 is gone", vec![]),
            ("FT A/599999993: it is there twice", vec![]),
            ("documents without a series: 599999993", vec![]),
            ("the document 123.45 is gone", vec![]),
            ("rita@exemplo.pt", vec![]),
            ("clientes: 3 rows aren't of this company", vec![]),
            ("the series: can't be read to the end (Rita)", vec![]),
            // Each word alone is one that the check writes.
            ("599 999 985", vec![]),
            ("912 345 678", vec![]),
            ("FT A/1: 912 345 678", vec!["FT A/1"]),
            ("the document 912 345 678 is gone", vec![]),
            ("documents without a series: 912 345 678", vec![]),
            ("the document has what is gone", vec![]),
            (
                "document_lines: 912 345 rows aren't of this company",
                vec![],
            ),
            ("rita: 3 rows aren't of this company", vec![]),
        ] {
            let said = known().say(text);
            assert_eq!(
                (said.text, said.documents),
                (None, documents.iter().map(ToString::to_string).collect()),
                "{text}"
            );
        }
    }

    /// Someone can send it to another person. Whoever changes the tables can write anything in them.
    #[test]
    fn a_sentence_without_names_has_nothing_that_was_read() {
        for (problem, sent) in [
            (
                "FT A/12: its sheet isn't the one that was issued",
                Some("…: its sheet isn't the one that was issued"),
            ),
            (
                "the series FT A is at 3, but its last receipt is 2",
                Some("the series … is at …, but its last receipt is …"),
            ),
            (
                "the series FT A: can't be read to the end (22P02)",
                Some("the series …: can't be read to the end (…)"),
            ),
            (
                "document_lines: 2 rows aren't of this company",
                Some("rows aren't of this company"),
            ),
            // A series, a document or a table that nobody made.
            (
                "FT PADARIA/12: its sheet isn't the one that was issued",
                None,
            ),
            ("FT A: Padaria Silva", None),
            ("FT A/1: Padaria Silva", None),
            (
                "Ana Maria: 599999993: its sheet isn't the one that was issued",
                None,
            ),
            ("padaria: 2 rows aren't of this company", None),
            ("something new about PADARIA", None),
        ] {
            assert_eq!(known().without_names(problem).as_deref(), sent, "{problem}");
        }
    }

    #[test]
    fn what_is_not_known_is_only_counted() {
        #[derive(Serialize, serde::Deserialize)]
        struct Line {
            quantity: String,
        }
        #[derive(Serialize, serde::Deserialize)]
        struct Paper {
            number: u32,
            lines: Vec<Line>,
        }
        let of = |stored: Value| unknown_fields::<Paper>(&stored);
        let line = json!({"quantity": "1", "line_number": 1, "document_id": "x"});
        let intact = json!({"number": 1, "color": null, "tags": [], "lines": [line]});
        assert_eq!(of(intact), Some(0));
        let mut colored = line.clone();
        colored["color"] = json!("Rita");
        let newer =
            json!({"number": 1, "tip": "5.00", "Rita Exemplo": 1, "lines": [line, colored]});
        assert_eq!(of(newer), Some(3));
        assert_eq!(of(json!({"number": 1})), None);
    }
}
