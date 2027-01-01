// SPDX-License-Identifier: AGPL-3.0-or-later
//! What has to happen before a copy that was put back can issue again. It doesn't know what was issued after it was
//! made, so every series in use is closed (Despacho n.º 8632/2014, 2.5.1) and the program keeps how many times this
//! happened (3.1.3). Closing also the ones that look unused is our choice: the copy can't tell.
//!
//! Everything here connects with the account `open_fatura_owner`.

use crate::access::{AccessError, Code};
use sqlx::migrate::MigrateError;
use sqlx::postgres::PgConnection;
use sqlx::types::Json;
use sqlx::{Connection, Row};
use uuid::Uuid;

/// Whether this is the database where its last documents were issued, and not a copy of it. A copy refuses to issue
/// until [`use_restored_copy`]. A copy of the files of the whole server, that starts as if nothing happened, looks
/// the same.
pub async fn is_same_database(connection: &mut PgConnection) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar("select is_same_database()")
        .fetch_one(connection)
        .await
}

/// Whether the tables are of a version where a database can say if it's a copy.
pub async fn knows_itself(connection: &mut PgConnection) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar("select to_regprocedure('is_same_database()') is not null")
        .fetch_one(connection)
        .await
}

/// The same as [`migrate`](crate::migrate), for a copy that is being put back. Otherwise one from before the database
/// knew itself would look right.
pub async fn migrate_copy(owner: &mut PgConnection) -> Result<(), MigrateError> {
    let set = "select set_config('open_fatura.is_a_copy', $1, false)";
    sqlx::query(set).bind("yes").execute(&mut *owner).await?;
    let result = crate::migrate(owner).await;
    sqlx::query(set).bind("").execute(owner).await?;
    result
}

/// A series that still takes documents, with what this database knows about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeriesInUse {
    pub kind: String,
    pub code: String,
    pub last_number: i64,
    /// When that one was saved, in the time of the company, such as `2026-12-29 10:30`.
    pub last_at: Option<String>,
}

pub(crate) const IN_USE: &str = "select s.kind, s.code, s.last_number,
        to_char(s.last_saved_at at time zone c.time_zone, 'YYYY-MM-DD HH24:MI') as last_at
    from series s join companies c on c.id = s.company_id
    where s.company_id = current_company() and s.closed_at is null
    order by s.kind, s.code";

pub(crate) fn in_use(row: &sqlx::postgres::PgRow) -> SeriesInUse {
    SeriesInUse {
        kind: row.get("kind"),
        code: row.get("code"),
        last_number: row.get("last_number"),
        last_at: row.get("last_at"),
    }
}

/// For whoever is about to close them.
pub async fn series_in_use(
    owner: &mut PgConnection,
    company: Uuid,
) -> Result<Vec<SeriesInUse>, sqlx::Error> {
    let rows = read_alone(owner, company, async |tx| {
        sqlx::query(IN_USE).fetch_all(tx).await
    });
    Ok(rows.await?.iter().map(in_use).collect())
}

/// How many times a copy of this company was put back, as far as this database knows.
pub async fn restorations(owner: &mut PgConnection, company: Uuid) -> Result<i32, sqlx::Error> {
    read_alone(owner, company, count).await
}

/// Reads something of a company in a transaction that ends here, also if it fails. When one is only let go of, it ends
/// the next time that someone uses the connection. Until then, nobody can change a table that it read, not even whoever
/// is waiting in another connection of this same program.
pub(crate) async fn read_alone<T>(
    connection: &mut PgConnection,
    company: Uuid,
    read: impl AsyncFnOnce(&mut PgConnection) -> Result<T, sqlx::Error>,
) -> Result<T, sqlx::Error> {
    let mut tx = connection.begin().await?;
    let result = match set_company(&mut tx, company).await {
        Ok(()) => read(&mut tx).await,
        Err(error) => Err(error),
    };
    tx.rollback().await?;
    result
}

async fn count(tx: &mut PgConnection) -> Result<i32, sqlx::Error> {
    sqlx::query_scalar(
        "select coalesce(max(number), 0) from restorations where company_id = current_company()",
    )
    .fetch_one(tx)
    .await
}

pub(crate) async fn set_company(tx: &mut PgConnection, company: Uuid) -> Result<(), sqlx::Error> {
    sqlx::query("select set_config('open_fatura.company_id', $1, true)")
        .bind(company.to_string())
        .execute(tx)
        .await?;
    Ok(())
}

#[derive(Debug, Clone, Copy)]
pub struct RestoredCopy<'a> {
    pub company: Uuid,
    /// Who is doing it, as they want to be known.
    pub done_by: &'a str,
    /// The name to sign in with of the administrator who gets the code.
    pub administrator: &'a str,
    /// How many times it already happened, as someone kept outside of the database. An older copy forgets.
    pub before: i32,
    /// Nothing in the database shows that it's a copy, and someone who knows says that it is, such as after putting
    /// back an image of the whole disk.
    pub looks_original: bool,
}

#[derive(Debug)]
pub struct Restored {
    /// How many times, with this one.
    pub number: i32,
    pub code: Code,
    /// The ones that were closed. The last number may not be the last one that was issued.
    pub closed: Vec<SeriesInUse>,
}

/// Lets a copy be used again. `None` if it isn't a copy, or this was already done, and then nothing changed. The
/// original is also one, if `before` says that a copy took its place.
///
/// Nobody comes in with an old password, every draft waits for someone to say that it wasn't issued meanwhile, and
/// what was issued counts as having its original out. All of it happens, or nothing does.
pub async fn use_restored_copy(
    owner: &mut PgConnection,
    copy: RestoredCopy<'_>,
) -> Result<Option<Restored>, AccessError> {
    let code = Code::new()?;
    let mut tx = owner
        .begin_with("begin isolation level read committed")
        .await?;
    set_company(&mut tx, copy.company).await?;
    // Two at the same time would count twice. Issuing waits for the series, and then finds them closed.
    sqlx::query("select from companies where id = current_company() for update")
        .execute(&mut *tx)
        .await?;
    let known = count(&mut tx).await?;
    // The original also knows itself, if someone brings it back after a copy took its place.
    if is_same_database(&mut tx).await? && known >= copy.before && !copy.looks_original {
        tx.rollback().await?;
        return Ok(None);
    }
    sqlx::query("select from series where company_id = current_company() order by id for update")
        .execute(&mut *tx)
        .await?;
    let closed = sqlx::query(IN_USE).fetch_all(&mut *tx).await?;
    let closed: Vec<_> = closed.iter().map(in_use).collect();
    let series: Vec<_> = closed
        .iter()
        .map(|it| serde_json::json!({ "kind": it.kind, "code": it.code, "last_number": it.last_number }))
        .collect();
    let number = known.max(copy.before) + 1;
    // Compared with everything that the copy says. If it's from later than now, the clock is behind, and the time of this says
    // nothing about what the database that was lost did (`codes_after_a_copy` in the database).
    let clock_is_right: bool = sqlx::query_scalar(
        "select clock_timestamp() >= greatest(
             (select max(at) from audit_log where company_id = current_company()),
             (select max(saved_at) from documents where company_id = current_company()),
             (select max(saved_at) from receipts where company_id = current_company()),
             (select max(at) from restorations where company_id = current_company()),
             '-infinity'::timestamptz
         )",
    )
    .fetch_one(&mut *tx)
    .await?;
    sqlx::query(
        "insert into restorations (company_id, number, done_by, series)
         values (current_company(), $1, $2, $3)",
    )
    .bind(number)
    .bind(copy.done_by)
    .bind(Json(&series))
    .execute(&mut *tx)
    .await?;
    for change in [
        "update series set closed_at = now()
         where company_id = current_company() and closed_at is null",
        "update drafts set is_from_a_copy = true where company_id = current_company()",
        // Whoever prints it now gets a second copy, because the first one may be out.
        "insert into audit_log (company_id, action, details)
             select company_id, 'printed the original',
                 jsonb_build_object('document_id', id, 'from_a_copy', true) from documents d
             where company_id = current_company() and not exists (
                 select from audit_log a where a.company_id = d.company_id
                     and a.document_id = d.id and a.action = 'printed the original'
             )",
        "insert into audit_log (company_id, action, details)
             select company_id, 'printed the original receipt',
                 jsonb_build_object('document_id', id, 'from_a_copy', true)
             from receipts r
             where company_id = current_company() and not exists (
                 select from audit_log a where a.company_id = r.company_id
                     and a.document_id = r.id and a.action = 'printed the original receipt'
             )",
    ] {
        sqlx::query(change).execute(&mut *tx).await?;
    }
    sqlx::query(
        "insert into audit_log (company_id, action, details) values (
             current_company(), 'put back a copy',
             jsonb_build_object('number', $1, 'done_by', $2, 'series', $3, 'clock_is_right', $4)
         )",
    )
    .bind(number)
    .bind(copy.done_by)
    .bind(Json(&series))
    .bind(clock_is_right)
    .execute(&mut *tx)
    .await?;
    sqlx::query("select know_this_database()")
        .execute(&mut *tx)
        .await?;
    sqlx::query("select start_access_again(current_company(), $1, $2)")
        .bind(copy.administrator.trim())
        .bind(&code.hash()[..])
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(Some(Restored {
        number,
        code,
        closed,
    }))
}
