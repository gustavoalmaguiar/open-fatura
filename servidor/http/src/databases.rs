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
use std::collections::BTreeSet;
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
    let mut places = of_the_owner(database, account, patience).await?;
    places.retain(|it| is_one_of_ours(database, it));
    Ok(places)
}

/// The ones whose name starts in the same way, and that aren't ours: with something else after it, or of another account.
/// Whoever put them there may think that they are.
pub(crate) async fn left_out(database: &Database) -> Result<Vec<String>, String> {
    let ours = names_for(database, OWNER, Patience::Little).await?;
    let mut common = connect(&database.named(COMMON), OWNER, Patience::Little).await?;
    let names = sqlx::query_scalar(
        "select datname::text from pg_database where starts_with(datname, $1) order by datname",
    )
    .bind(database.name())
    .fetch_all(&mut common)
    .await;
    let _ = common.close().await;
    let mut names: Vec<String> = names.map_err(|error| refused(&error, OWNER))?;
    names.retain(|name| !ours.iter().any(|it| it.name() == name));
    Ok(names)
}

/// Whatever their name.
async fn of_the_owner(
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
    Ok(names.iter().map(|name| database.named(name)).collect())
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
    let mut already = 0;
    for place in &places {
        match update(place).await {
            Ok(had_the_tables) => already += usize::from(had_the_tables),
            Err(reason) => failed.push(format!("{}: {reason}", place.name())),
        }
    }
    let done = places.len() - failed.len();
    if failed.is_empty() {
        // Whoever ran the older program by mistake finds out that nothing changed.
        let already = match already {
            0 => String::new(),
            _ => format!(" Já tinham as tabelas desta versão: {already}."),
        };
        return Ok(format!("Bases de dados atualizadas: {done}.{already}"));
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

/// By default, any account of the server could connect.
async fn give_rights(owner: &mut PgConnection, place: &Database) -> Result<(), String> {
    // `Database` refuses any name with something else than letters, digits and `_`.
    let name = place.name();
    let rights = format!(
        "revoke connect, temporary on database {name} from public;
         grant connect, temporary on database {name} to open_fatura_app, open_fatura_checks"
    );
    let given = owner.execute(AssertSqlSafe(rights)).await;
    given.map(drop).map_err(|error| refused(&error, OWNER))
}

/// The same, for a copy that someone put back: no copy of one database has its rights.
pub(crate) async fn let_in(copy: &Database) -> Result<(), String> {
    let mut owner = connect(&copy.named(COMMON), OWNER, Patience::Little).await?;
    give_rights(&mut owner, copy).await
}

pub(crate) fn is_one_of_ours(database: &Database, place: &Database) -> bool {
    is_ours(database.name(), place.name())
}

/// Seen from outside, as in [`names_for`].
pub(crate) async fn is_of_the_owner(copy: &Database) -> Result<(), String> {
    let mut common = connect(&copy.named(COMMON), OWNER, Patience::Little).await?;
    let whose = "select pg_get_userbyid(datdba) = current_user from pg_database where datname = $1";
    let whose = sqlx::query_scalar(whose).bind(copy.name());
    let whose: Option<bool> = whose
        .fetch_optional(&mut common)
        .await
        .map_err(|error| refused(&error, OWNER))?;
    match whose {
        Some(true) => Ok(()),
        Some(false) => Err(format!(
            "A base de dados {name} é de outra conta. Se foi mesmo quem gere a máquina que a repôs, corra como \
             administrador: alter database {name} owner to {OWNER}",
            name = copy.name()
        )),
        None => Err(format!(
            "Não há nenhuma base de dados com o nome {}.",
            copy.name()
        )),
    }
}

/// The same company, or the same NIF, can't be in two databases.
pub(crate) async fn is_alone(
    database: &Database,
    copy: &Database,
    company: &CompanyPeople,
) -> Result<(), String> {
    let found = find(database).await?;
    let mut unread = found.unread.iter().filter(|(name, _)| name != copy.name());
    if let Some((name, reason)) = unread.next() {
        return Err(format!(
            "A base de dados {name} não se consegue ler, e pode já ser desta empresa. Resolva isso primeiro: {reason}"
        ));
    }
    let mut places = found.companies.iter().zip(&found.places);
    let other = places.find(|(it, place)| {
        place.name() != copy.name() && (it.company == company.company || it.nif == company.nif)
    });
    match other {
        None => Ok(()),
        Some((_, place)) => Err(format!(
            "Esta empresa também está em {}, com o mesmo identificador ou o mesmo NIF. Se é essa que está estragada, \
             guarde-a como está e mude-lhe o nome, para um que não comece igual aos outros.",
            place.name()
        )),
    }
}

/// The databases of the same account that this installation doesn't look at, and that have this company or can't be
/// read. It's the broken one that was put aside, or the one of another installation, where people may be working.
pub(crate) async fn put_aside(
    database: &Database,
    copy: &Database,
    company: &CompanyPeople,
) -> Result<Vec<(Database, bool)>, String> {
    let mut found = Vec::new();
    for place in of_the_owner(database, OWNER, Patience::Little).await? {
        if place.name() == copy.name() || is_one_of_ours(database, &place) {
            continue;
        }
        let companies = async {
            let mut owner = connect(&place, OWNER, Patience::Little).await.ok()?;
            let companies = list_companies(&mut owner).await.ok();
            let _ = owner.close().await;
            companies
        };
        match companies.await {
            Some(companies) => {
                let is_same =
                    |it: &CompanyPeople| it.company == company.company || it.nif == company.nif;
                if companies.iter().any(is_same) {
                    found.push((place, true));
                }
            }
            // It has nothing of ours.
            None if is_halfway(&place).await => {}
            None => found.push((place, false)),
        }
    }
    Ok(found)
}

/// Everything in the tables that isn't a row, as text. Whoever puts back a copy can leave a part of it out, and without
/// the triggers or the rules nothing would keep the documents from changing. Postgres writes some rules with other
/// parentheses after a copy, so they don't count. What comes from an extension is of the server, and can be missing.
const SHAPE: &str = "
    select 'a tabela ' || c.relname || ': ' || concat_ws(' ', pg_get_userbyid(c.relowner), c.relkind,
            c.relpersistence, c.relrowsecurity, c.relforcerowsecurity, (
                select string_agg(concat_ws(' ', x.grantee, x.privilege_type), ',' order by x.grantee, x.privilege_type)
                from aclexplode(coalesce(c.relacl, acldefault('r', c.relowner))) x))
        from pg_class c where c.relnamespace = 'public'::regnamespace and c.relkind in ('r', 'v')
    union all
    select 'a tabela ' || inhparent::regclass::text || ', com as linhas de ' || inhrelid::regclass::text
        from pg_inherits i join pg_class p on p.oid = i.inhparent join pg_class c on c.oid = i.inhrelid
        where 'public'::regnamespace in (p.relnamespace, c.relnamespace)
    union all
    select 'a coluna ' || c.relname || '.' || a.attname || ': ' || concat_ws(' ',
            format_type(a.atttypid, a.atttypmod), a.attnotnull, a.attgenerated, pg_get_expr(d.adbin, d.adrelid), (
                select string_agg(concat_ws(' ', x.grantee, x.privilege_type), ',' order by x.grantee, x.privilege_type)
                from aclexplode(a.attacl) x))
        from pg_class c join pg_attribute a on a.attrelid = c.oid and a.attnum > 0 and not a.attisdropped
            left join pg_attrdef d on d.adrelid = c.oid and d.adnum = a.attnum
        where c.relnamespace = 'public'::regnamespace and c.relkind in ('r', 'v')
    union all
    select 'a regra ' || conname || ' de ' || conrelid::regclass::text || ': '
            || concat_ws(' ', translate(pg_get_constraintdef(oid), '() ', ''), convalidated)
        from pg_constraint where connamespace = 'public'::regnamespace and conrelid <> 0
    union all
    select 'o índice ' || c.relname || ': ' || concat_ws(' ', pg_get_indexdef(c.oid), i.indisvalid)
        from pg_class c join pg_index i on i.indexrelid = c.oid
        where c.relnamespace = 'public'::regnamespace
    union all
    select 'o trigger ' || t.tgname || ' de ' || c.relname || ': ' || concat_ws(' ', pg_get_triggerdef(t.oid), t.tgenabled)
        from pg_trigger t join pg_class c on c.oid = t.tgrelid
        where c.relnamespace = 'public'::regnamespace and not t.tgisinternal
    union all
    select 'a política ' || policyname || ' de ' || tablename || ': '
            || concat_ws(' ', permissive, roles, cmd, qual, with_check)
        from pg_policies where schemaname = 'public'
    union all
    select 'a função ' || p.oid::regprocedure::text || ': ' || concat_ws(' ',
            case when p.prosqlbody is null then md5(pg_get_functiondef(p.oid)) end,
            pg_get_userbyid(p.proowner), (
                select string_agg(concat_ws(' ', x.grantee, x.privilege_type), ',' order by x.grantee, x.privilege_type)
                from aclexplode(coalesce(p.proacl, acldefault('f', p.proowner))) x))
        from pg_proc p where p.pronamespace = 'public'::regnamespace and p.prokind = 'f'
            and not exists (select from pg_depend d
                where d.classid = 'pg_proc'::regclass and d.objid = p.oid and d.deptype = 'e')
    union all
    select 'a função ' || p.oid::regprocedure::text from pg_proc p
        where p.pronamespace = 'public'::regnamespace and p.prokind <> 'f'
    union all
    select 'o operador ' || o.oid::regoperator::text from pg_operator o
        where o.oprnamespace = 'public'::regnamespace
    union all
    select 'a regra ' || rulename || ' de ' || tablename || ': ' || definition from pg_rules
        where schemaname = 'public'
    union all
    select 'as linhas que todas as bases de dados têm: ' || public.has_first_rows()
    union all
    select 'o esquema ' || nspname from pg_namespace where nspname like 'open\\_fatura%'";

/// The functions that Postgres keeps already read, and writes from that. They aren't in [`SHAPE`]: in the ones that read
/// every column of a table, a column added later is only written after a copy, which reads them again.
const READ_FUNCTIONS: &str = "
    select p.oid::regprocedure::text, pg_get_userbyid(p.proowner)::text, pg_get_functiondef(p.oid)
        from pg_proc p where p.pronamespace = 'public'::regnamespace and p.prosqlbody is not null
            and not exists (select from pg_depend d
                where d.classid = 'pg_proc'::regclass and d.objid = p.oid and d.deptype = 'e')
        order by 1";

/// Its name, whose it is and how it's written.
type Function = (String, String, String);

/// What isn't the same in two databases, without what only looks different. `empty` is changed and put back.
pub(crate) async fn differences(
    empty: &Database,
    copy: &Database,
) -> Result<BTreeSet<String>, String> {
    let (right, there) = (shape_of(empty).await?, shape_of(copy).await?);
    let name = |it: &String| {
        it.split_once(": ")
            .map_or(it.clone(), |(name, _)| name.into())
    };
    let wrong: BTreeSet<String> = right.symmetric_difference(&there).map(name).collect();
    if !wrong.is_empty() {
        return Ok(wrong);
    }
    // With the same tables, and functions with the same names and owners, both can be read in the same place.
    let mut owner = connect_to_compare(copy).await?;
    let there: Result<Vec<Function>, _> =
        sqlx::query_as(READ_FUNCTIONS).fetch_all(&mut owner).await;
    let _ = owner.close().await;
    let there = there.map_err(|error| refused(&error, OWNER))?;
    let mut owner = connect_to_compare(empty).await?;
    let right: Result<Vec<Function>, _> =
        sqlx::query_as(READ_FUNCTIONS).fetch_all(&mut owner).await;
    let right = right.map_err(|error| refused(&error, OWNER))?;
    let mut wrong = BTreeSet::new();
    for (right, there) in right.iter().zip(&there) {
        if right != there
            && read_again(&mut owner, right).await? != read_again(&mut owner, there).await?
        {
            wrong.insert(format!("a função {}", right.0));
        }
    }
    let _ = owner.close().await;
    Ok(wrong)
}

/// How Postgres writes a function after reading it now. `None` if it can't be there. Nothing calls it.
async fn read_again(
    owner: &mut PgConnection,
    (name, whose, text): &Function,
) -> Result<Option<String>, String> {
    let failed = |error: sqlx::Error| refused(&error, OWNER);
    let mut tx = owner.begin().await.map_err(failed)?;
    // Only its owner can change it. All of this goes away with the transaction.
    let grant = "grant create on schema public to open_fatura_access";
    tx.execute(grant).await.map_err(failed)?;
    let role = "select set_config('role', $1, true)";
    let role = sqlx::query(role).bind(whose).execute(&mut *tx).await;
    role.map_err(failed)?;
    // As a prepared one, it can only be one command.
    let changed = sqlx::query(AssertSqlSafe(text.clone()))
        .execute(&mut *tx)
        .await;
    let read = "select pg_get_functiondef($1::regprocedure)";
    let read = match changed {
        Ok(_) => sqlx::query_scalar(read)
            .bind(name)
            .fetch_one(&mut *tx)
            .await
            .map(Some),
        Err(_) => Ok(None),
    };
    // Now, and not when someone uses this connection again: until then the function would stay locked.
    tx.rollback().await.map_err(failed)?;
    read.map_err(failed)
}

/// With the names whole, as in the functions that Postgres writes.
async fn connect_to_compare(place: &Database) -> Result<PgConnection, String> {
    let mut owner = connect(place, OWNER, Patience::Little).await?;
    let path = owner.execute("set search_path = pg_catalog, pg_temp").await;
    path.map_err(|error| refused(&error, OWNER))?;
    Ok(owner)
}

async fn shape_of(place: &Database) -> Result<BTreeSet<String>, String> {
    let mut owner = connect_to_compare(place).await?;
    let shape: Result<Vec<String>, _> = sqlx::query_scalar(SHAPE).fetch_all(&mut owner).await;
    let _ = owner.close().await;
    Ok(shape
        .map_err(|error| refused(&error, OWNER))?
        .into_iter()
        .collect())
}

/// Whether a copy, already updated, has everything that this version makes. It's compared with an empty database made
/// now, which goes away in the end.
pub(crate) async fn has_protections(database: &Database, copy: &Database) -> Result<(), String> {
    let mut common = connect(&database.named(COMMON), OWNER, Patience::Little).await?;
    // Not one of our names, so nobody takes it for a company.
    let empty = database.named(&format!("conferir_{}", Uuid::new_v4().simple()));
    let create = format!(
        "create database {} template template0 encoding 'UTF8'",
        empty.name()
    );
    let created = common.execute(AssertSqlSafe(create)).await;
    created.map_err(|error| refused(&error, OWNER))?;
    let compared = async {
        update(&empty).await?;
        differences(&empty, copy).await
    };
    let compared = compared.await;
    let drop = format!("drop database {} with (force)", empty.name());
    let dropped = common.execute(AssertSqlSafe(drop)).await;
    let wrong = compared?;
    dropped.map_err(|error| refused(&error, OWNER))?;
    if wrong.is_empty() {
        return Ok(());
    }
    let some: Vec<_> = wrong.iter().take(5).map(|it| format!("  {it}")).collect();
    Err(format!(
        "A esta cópia faltam proteções, ou não são as desta versão. Reponha-a outra vez, inteira e noutra base de \
         dados, com pg_restore --single-transaction. São {}, como:\n{}",
        wrong.len(),
        some.join("\n")
    ))
}

/// Gives it a name that `serve` looks for. Nobody can be connected to it.
pub(crate) async fn make_ours(
    database: &Database,
    copy: &Database,
    company: &CompanyPeople,
) -> Result<(), String> {
    let mut alone = alone(database).await?;
    // Again, because someone else may have put to use another copy, or created the company, while this one waited.
    is_alone(database, copy, company).await?;
    let new = format!("{}_{}", database.name(), Uuid::new_v4().simple());
    let rename = format!("alter database {} rename to {new}", copy.name());
    let renamed = alone.0.execute(AssertSqlSafe(rename)).await;
    renamed.map(drop).map_err(|error| {
        let code = error.as_database_error().and_then(|it| it.code());
        match code.as_deref() {
            Some("55006") => format!(
                "Há alguém ligado à base de dados {}: feche essa ligação.",
                copy.name()
            ),
            _ => refused(&error, OWNER),
        }
    })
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
        // Again if it stopped halfway, which changes nothing.
        give_rights(&mut self.0, &place).await?;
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
