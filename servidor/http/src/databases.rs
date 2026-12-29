// SPDX-License-Identifier: AGPL-3.0-or-later
//! The databases of the installation, one for each company (docs/duvidas-at.md, 4.4). Their names say nothing
//! about whose they are: that is only inside each one, so there is no list that the companies share.
//!
//! One that can't be read never keeps the others from working, except to create a company: its NIF could be
//! the one that is about to be used again.

use crate::config::Database;
use crate::services::{
    CHECKS, COMMON, LITTLE, OWNER, Patience, SETUP, TOO_SLOW, connect, owner, refused, update,
};
use open_fatura_servidor::{AccessError, CompanyPeople, list_companies};
use sqlx::postgres::PgConnection;
use sqlx::{AssertSqlSafe, Connection, Executor};
use tokio::time::timeout;
use uuid::Uuid;

/// What there is in the databases, when someone looked.
#[derive(Debug, Default)]
pub(crate) struct Installation {
    pub companies: Vec<CompanyPeople>,
    /// Where each company is, in the same order. A copy of a database has the same company in another place.
    pub places: Vec<Database>,
    /// The ones without a company, and maybe without tables, such as when creating one stopped halfway.
    pub empty: Vec<Database>,
    /// The ones that couldn't be read, by name, and why.
    pub unread: Vec<(String, String)>,
}

impl Installation {
    /// Connects to the database of one of the companies, with the account that owns the tables.
    pub async fn owner_of(&self, company: &CompanyPeople) -> Result<PgConnection, String> {
        let place = self.place_of(company);
        owner(place.ok_or("Essa empresa já não está em nenhuma base de dados.")?).await
    }

    /// `company` has to be one of these, and not only equal to one.
    pub fn place_of(&self, company: &CompanyPeople) -> Option<&Database> {
        let mut places = self.companies.iter().zip(&self.places);
        let place = places.find(|(it, _)| std::ptr::eq(*it, company));
        place.map(|(_, place)| place)
    }
}

pub(crate) const NONE: &str =
    "Ainda não há nenhuma base de dados. Para criar a primeira empresa: open-fatura create-company";

/// Whether a database is of this installation: the one with exactly this name, or one that
/// [`Alone::make_room`] made. Others in the same server can start in the same way.
fn is_ours(prefix: &str, name: &str) -> bool {
    let is_digit = |it: u8| it.is_ascii_digit() || (b'a'..=b'f').contains(&it);
    name == prefix
        || name
            .strip_prefix(prefix)
            .and_then(|rest| rest.strip_prefix('_'))
            .is_some_and(|id| id.len() == 32 && id.bytes().all(is_digit))
}

/// The ones of this installation, by name. Anyone who can create a database can give it any name and put
/// anything in it, and whoever goes in could run it. So this looks at whose it is from outside, before anything
/// else: only the account of the tables can own one of ours, and nobody can give it theirs.
pub(crate) async fn names_for(
    database: &Database,
    account: &'static str,
    patience: Patience,
) -> Result<Vec<Database>, String> {
    let mut common = connect(&database.named(COMMON), account, patience).await?;
    let names = sqlx::query_scalar(
        "select d.datname::text from pg_database d join pg_roles r on r.oid = d.datdba
         where r.rolname = 'open_fatura_owner' order by d.datname",
    )
    .fetch_all(&mut common);
    // The machine can disappear after connecting, and then nobody would ever look again.
    let names = timeout(LITTLE, names).await.map_err(|_| TOO_SLOW)?;
    let names: Result<Vec<String>, _> = names;
    let names = names.map_err(|error| refused(&error, account))?;
    let _ = common.close().await;
    let ours = names.iter().filter(|name| is_ours(database.name(), name));
    Ok(ours.map(|name| database.named(name)).collect())
}

/// The same, for the program that answers the requests.
pub(crate) async fn names(
    database: &Database,
    patience: Patience,
) -> Result<Vec<Database>, String> {
    names_for(database, CHECKS, patience).await
}

/// Whether creating a company stopped before there was a table for it. Then no company can be there.
async fn is_halfway(place: &Database) -> bool {
    let Ok(mut owner) = connect(place, OWNER, Patience::Little).await else {
        return false;
    };
    let halfway = sqlx::query_scalar("select to_regclass('public.companies') is null")
        .fetch_one(&mut owner)
        .await;
    let _ = owner.close().await;
    halfway.unwrap_or(false)
}

/// Reads one at a time, so that many companies don't need many connections.
pub(crate) async fn find(database: &Database) -> Result<Installation, String> {
    let mut found = Installation::default();
    for place in names_for(database, OWNER, Patience::Little).await? {
        let companies = async {
            let mut owner = owner(&place).await?;
            let companies = list_companies(&mut owner).await;
            let _ = owner.close().await;
            companies.map_err(|error| match error {
                AccessError::Database(error) => refused(&error, OWNER),
                other => other.to_string(),
            })
        };
        match companies.await {
            Ok(companies) if companies.is_empty() => found.empty.push(place),
            Ok(companies) => {
                for company in companies {
                    found.companies.push(company);
                    found.places.push(place.clone());
                }
            }
            Err(_) if is_halfway(&place).await => found.empty.push(place),
            Err(reason) => found.unread.push((place.name().into(), reason)),
        }
    }
    Ok(found)
}

/// Updates the tables of every company. One that fails doesn't keep the next ones from being updated.
pub(crate) async fn update_all(database: &Database) -> Result<String, String> {
    let places = names_for(database, OWNER, Patience::Little).await?;
    if places.is_empty() {
        // A script that updates everything would take it for done.
        return Err(NONE.into());
    }
    let mut failed = Vec::new();
    for place in &places {
        if let Err(reason) = update(place).await {
            failed.push(format!("{}: {reason}", place.name()));
        }
    }
    let done = places.len() - failed.len();
    if failed.is_empty() {
        return Ok(format!("Bases de dados atualizadas: {done}."));
    }
    Err(format!(
        "Bases de dados atualizadas: {done}. Estas não, e as empresas delas não podem trabalhar com esta \
         versão:\n{}",
        failed.join("\n")
    ))
}

/// While it exists, nobody else creates a company in this server. It goes away with the connection.
pub(crate) struct Alone(PgConnection);

/// Whether this account can come in, before anyone answers questions for nothing.
pub(crate) async fn can_create(database: &Database) -> Result<(), String> {
    // A name in Postgres has up to 63 characters, and the one of a company has 33 more than this. It's also
    // what keeps someone from creating a company with the whole name of the database of another, where the
    // program wouldn't see that the NIF is already used.
    if database.name().len() > 30 {
        return Err(
            "Para criar uma empresa, OPEN_FATURA_DATABASE tem de ter só o começo do nome das bases de dados, \
             com 30 caracteres no máximo, como postgres://localhost/open_fatura. Com o nome completo \
             de uma, o programa não vê as outras."
                .into(),
        );
    }
    let mut owner = connect(&database.named(COMMON), OWNER, Patience::Little).await?;
    let can = "select rolcreatedb from pg_roles where rolname = current_user";
    let can = sqlx::query_scalar(can).fetch_one(&mut owner).await;
    let _ = owner.close().await;
    match can.map_err(|error| refused(&error, OWNER))? {
        true => Ok(()),
        false => Err(format!(
            "A conta {OWNER} ainda não pode criar bases de dados. Corra outra vez, como administrador: {SETUP}"
        )),
    }
}

pub(crate) async fn alone(database: &Database) -> Result<Alone, String> {
    let mut owner = connect(&database.named(COMMON), OWNER, Patience::Little).await?;
    sqlx::query("select pg_advisory_lock(hashtext('open-fatura create-company'))")
        .execute(&mut owner)
        .await
        .map_err(|error| refused(&error, OWNER))?;
    Ok(Alone(owner))
}

impl Alone {
    /// A database with the tables and no company. One that was left halfway comes first.
    pub async fn make_room(
        &mut self,
        database: &Database,
        found: &Installation,
    ) -> Result<Database, String> {
        let to_failure = |error: sqlx::Error| refused(&error, OWNER);
        let place = match found.empty.first() {
            Some(place) => place.clone(),
            None => {
                let new = format!("{}_{}", database.name(), Uuid::new_v4().simple());
                // The name only has letters, digits and `_`: `Database` refuses any other.
                let create = format!("create database {new} template template0 encoding 'UTF8'");
                let created = self.0.execute(AssertSqlSafe(create)).await;
                created.map_err(to_failure)?;
                database.named(&new)
            }
        };
        // By default, any account of the server could connect. Again if it stopped halfway, which changes nothing.
        // The name came from `names` or from here, so it only has letters, digits and `_`.
        let name = place.name();
        let rights = format!(
            "revoke connect, temporary on database {name} from public;
             grant connect, temporary on database {name} to open_fatura_app, open_fatura_checks"
        );
        let given = self.0.execute(AssertSqlSafe(rights)).await;
        given.map_err(to_failure)?;
        update(&place).await?;
        Ok(place)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_our_names_are_ours() {
        let id = "0123456789abcdef0123456789abcdef";
        assert!(is_ours("open_fatura", "open_fatura"));
        assert!(is_ours("open_fatura", &format!("open_fatura_{id}")));
        for other in [
            "open_fatura_".to_string(),
            "open_fatura2".into(),
            "open_fatura_metrics".into(),
            format!("open_fatura{id}"),
            format!("open_fatura_{id}0"),
            format!("open_fatura_{}", id.to_uppercase()),
            format!("open_fatura_{}?", &id[1..]),
            format!("open_fatura_{id}/x"),
            format!("other_{id}"),
        ] {
            assert!(!is_ours("open_fatura", &other), "{other}");
        }
    }
}
