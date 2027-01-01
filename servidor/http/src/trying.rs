// SPDX-License-Identifier: AGPL-3.0-or-later
//! `try-update`: what this version of the program says of the documents that another one issued, before anyone installs
//! it. A rule that refuses what was right before would stop every company at the same time.
//!
//! It only works in copies, because it has to update their tables. Whatever isn't surely a copy is left alone, and then
//! nothing changes in any of the others either: a wrong name in `OPEN_FATURA_DATABASE` could be the one of the real ones.

use crate::commands::Ending;
use crate::config::{Database, KeyPlace};
use crate::databases;
use crate::services::{
    APP, CHECKS, NotUpdated, OWNER, Patience, SETUP, owner_of_any, problems_in, refused_in_copy,
    update_copy_in, would_open,
};
use open_fatura_servidor::{
    AccessError, Producer, count_issued, gets_around, list_companies, open_failures, without_names,
};
use sqlx::postgres::PgConnection;
use sqlx::{Connection, Error};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, Write};
use std::path::Path;
use std::time::Duration;
use tokio::time::sleep;

const NO_COPIES: &str = "Não há nenhuma cópia com este começo de nome. Reponha uma de cada empresa noutra base de dados, e \
                         ponha em OPEN_FATURA_DATABASE o começo de nome delas, diferente do da instalação.";
/// Nobody signs in with it.
const ACCESS: &str = "open_fatura_access";
/// For two seconds.
const TIMES_TO_LOOK: usize = 20;
const NOTHING_CHANGED: &str =
    "Nada mudou em nenhuma. Este comando atualiza as tabelas, e por isso só trabalha em cópias.";
const DO_NOT_INSTALL: &str = "NÃO INSTALE ESTA VERSÃO: parava empresas, talvez sem razão, ou não consegue atualizar as tabelas. A que \
                              tem instalada continua a servir.";
/// The page is private, and an issue isn't.
const WHERE_TO_SEND: &str =
    "https://github.com/gustavoalmaguiar/open-fatura/security/advisories/new";
const NOT_PROVED: &str = "O QUE ISTO NÃO PROVA:\n  \
     - só se leram e conferiram os documentos. Esta versão não emitiu, não imprimiu nem exportou nada;\n  \
     - as cópias são de quando foram feitas, e não têm o que se emitiu depois;\n  \
     - antes de atualizar a sério, faça outra cópia de segurança.";

/// What makes a database a copy, or why nobody can be sure. The connection is of the database and not of its name: while
/// it's open, Postgres lets nobody rename it, nor put another one in its place.
async fn connect_to_copy(place: &Database) -> Result<PgConnection, String> {
    let mut owner = owner_of_any(place).await?;
    let why = why_not(&mut owner, place).await;
    match why.map_err(|error| refused_in_copy(&error, OWNER))? {
        Some(why) => Err(why.into()),
        None => Ok(owner),
    }
}

/// The migrations give rights to all of them. One that is missing would look like a mistake of this version.
async fn accounts_are_there(owner: &mut PgConnection) -> Result<(), String> {
    let missing: Vec<String> = sqlx::query_scalar(
        "select account from unnest($1::text[]) account
         where not exists (select from pg_roles where rolname = account)",
    )
    .bind([APP, CHECKS, ACCESS])
    .fetch_all(owner)
    .await
    .map_err(|error| refused_in_copy(&error, OWNER))?;
    match missing.is_empty() {
        true => Ok(()),
        false => Err(format!(
            "faltam contas neste Postgres: {}. Criam-se como administrador, com: {SETUP}",
            missing.join(", ")
        )),
    }
}

async fn why_not(
    owner: &mut PgConnection,
    place: &Database,
) -> Result<Option<&'static str>, sqlx::Error> {
    wait_for_others(owner, place).await?;
    // Only after waiting: someone can have put it to use meanwhile.
    why_not_now(owner, place).await
}

/// Postgres takes a moment to forget a connection that ended, such as the ones of this command the last time.
async fn wait_for_others(owner: &mut PgConnection, place: &Database) -> Result<(), sqlx::Error> {
    for _ in 0..TIMES_TO_LOOK {
        if !is_in_use(owner, place).await? {
            break;
        }
        sleep(Duration::from_millis(100)).await;
    }
    Ok(())
}

/// Any connection, and not only the ones of the program: whoever is there can be putting it to use, or making a copy of it.
///
/// The account of the tables can't see what the ones of others are. What Postgres runs by itself has no account.
async fn is_in_use(owner: &mut PgConnection, place: &Database) -> Result<bool, sqlx::Error> {
    // In a transaction, Postgres would say again what it said before.
    sqlx::query("select pg_stat_clear_snapshot()")
        .execute(&mut *owner)
        .await?;
    sqlx::query_scalar(
        "select exists (
             select from pg_stat_activity
             where datname = $1 and pid <> pg_backend_pid() and usename is not null
         )",
    )
    .bind(place.name())
    .fetch_one(owner)
    .await
}

async fn why_not_now(
    owner: &mut PgConnection,
    place: &Database,
) -> Result<Option<&'static str>, sqlx::Error> {
    // Postgres only keeps all of it or nothing, with `--single-transaction`.
    let has_any = "select exists (select from pg_class where relnamespace = 'public'::regnamespace and relkind in ('r', 'p'))";
    if !sqlx::query_scalar(has_any).fetch_one(&mut *owner).await? {
        return Ok(Some(
            "não tem tabelas: o pg_restore não chegou ao fim, ou ainda está a correr. Veja Experimentar uma versão, em \
             docs/servidor-http.md",
        ));
    }
    // Something else, or a real one that someone changed.
    let is_ours = "select to_regclass('public.companies') is not null";
    if !sqlx::query_scalar(is_ours).fetch_one(&mut *owner).await? {
        return Ok(Some(
            "não há a certeza do que é, porque lhe falta a tabela companies. Não mexa nela",
        ));
    }
    let knows = "select to_regclass('public.this_database') is not null";
    if !sqlx::query_scalar(knows).fetch_one(&mut *owner).await? {
        return Ok(Some(
            "não sabe dizer se é uma cópia, porque é de uma versão muito antiga, e não se consegue experimentar",
        ));
    }
    // `is_same_database` also says no after the files of a whole server were recovered, or after another machine took its
    // place. That may be the real one, so here only one that was written again, or made from another, is a copy.
    let was_written_again: Option<bool> = sqlx::query_scalar(
        "select t.xmin <> t.written_by or t.itself <> 'public.this_database'::regclass
             or t.database <> (select oid from pg_database where datname = current_database())
         from this_database t",
    )
    .fetch_optional(&mut *owner)
    .await?;
    if was_written_again != Some(true) {
        return Ok(Some(
            "é a base de dados verdadeira, ou não há a certeza de que não seja",
        ));
    }
    Ok(is_in_use(owner, place).await?.then_some(
        "há uma ligação aberta a ela, de alguém ou do programa. Feche-a e corra outra vez",
    ))
}

/// Updates it only if it's still a copy, and nobody can put it to use before the end: whoever tries has to write in the table
/// that is locked here. All of it is one transaction, so it either has everything or stays as it was.
async fn update_if_copy(owner: &mut PgConnection, place: &Database) -> Result<(), NotUpdated> {
    let failed = |error| NotUpdated::Other(refused_in_copy(&error, OWNER));
    wait_for_others(owner, place).await.map_err(failed)?;
    let mut tx = owner.begin().await.map_err(failed)?;
    for sql in [
        "set local lock_timeout = '5s'",
        // Someone who is putting it to use ends first, and then the next question sees it.
        "lock table this_database in access exclusive mode",
        // As between two migrations, which have a transaction each. Postgres changes no table with something to check.
        "set constraints all immediate",
    ] {
        sqlx::query(sql).execute(&mut *tx).await.map_err(failed)?;
    }
    if let Some(why) = why_not_now(&mut tx, place).await.map_err(failed)? {
        return Err(NotUpdated::Other(why.into()));
    }
    update_copy_in(&mut tx, place).await?;
    tx.commit().await.map_err(failed)
}

/// Why this version can't be installed yet.
enum Wrong {
    /// It would stop a company, or it can't update the tables.
    Version {
        /// With the names and the numbers, for whoever runs the command.
        mine: String,
        /// The same causes, for someone else.
        send: BTreeSet<String>,
    },
    /// The copy, or what the command was told. Whoever runs it can put it right and try again.
    Copy(String),
}

/// What to say of a copy where nothing is new.
struct Right {
    said: String,
    /// The version that is installed already stopped it.
    was_stopped: bool,
}

/// Such as `1 documento e 3 recibos`.
fn how_many((documents, receipts): (i64, i64)) -> String {
    let count = |many: i64, one: &str| match many {
        1 => format!("1 {one}"),
        many => format!("{many} {one}s"),
    };
    let both = format!(
        "{} e {}",
        count(documents, "documento"),
        count(receipts, "recibo")
    );
    match documents + receipts {
        0 => format!("{both}. Não prova nada: se a empresa já emitiu, a cópia não está inteira"),
        _ => both,
    }
}

/// Updates one of them, and gives what to say of it.
async fn try_in(place: &Database, keys: &Path, producer: &Producer) -> Result<Right, Wrong> {
    // Someone may have changed the names since the first look, so whoever updates it looks again.
    let mut owner = owner_of_any(place).await.map_err(Wrong::Copy)?;
    accounts_are_there(&mut owner).await.map_err(Wrong::Copy)?;
    let updated = update_if_copy(&mut owner, place).await;
    updated.map_err(|error| match error {
        // The error of Postgres can have what is in a row.
        NotUpdated::Migration(number, code, reason) => Wrong::Version {
            mine: format!("não se atualizou\n    {reason}"),
            send: [format!(
                "a migração {number} falhou, com o código {code} do Postgres"
            )]
            .into(),
        },
        NotUpdated::Other(reason) => Wrong::Copy(reason),
    })?;
    let failed = |error: AccessError| {
        Wrong::Copy(match error {
            AccessError::Database(error) => refused_in_copy(&error, OWNER),
            other => other.to_string(),
        })
    };
    let companies = list_companies(&mut owner).await.map_err(failed)?;
    if companies.is_empty() {
        let none = "não tem nenhuma empresa. Veja se o pg_restore disse algum erro";
        return Err(Wrong::Copy(none.into()));
    }
    let (mut said, mut was_stopped) = (Vec::new(), false);
    for company in companies {
        let known = open_failures(&mut owner, company.company)
            .await
            .map_err(failed)?;
        let found = problems_in(place, keys, company.company).await;
        let new: Vec<_> = found
            .map_err(Wrong::Copy)?
            .into_iter()
            .filter(|it| !known.iter().any(|known| known.problem == *it))
            .collect();
        if !new.is_empty() {
            // What someone can send to another person: only what this program writes, and not what it read from the tables.
            let sent = without_names(&mut owner, company.company, &new).await;
            let sent = sent.map_err(|error| Wrong::Copy(refused_in_copy(&error, OWNER)))?;
            let other = || "outra causa".to_string();
            return Err(Wrong::Version {
                mine: format!("{}\n    {}", company.nif, new.join("\n    ")),
                send: sent
                    .into_iter()
                    .map(|it| it.unwrap_or_else(other))
                    .collect(),
            });
        }
        // This version changes nothing about it.
        was_stopped |= !known.is_empty();
        let issued = count_issued(&mut owner, company.company).await;
        let issued = how_many(issued.map_err(failed)?);
        said.push(format!("{}, com {issued}", company.nif));
    }
    // `serve` refuses it. Here nobody needs its password to know.
    let around = gets_around(&mut owner, Some(APP)).await;
    if around.map_err(|error| Wrong::Copy(refused_in_copy(&error, OWNER)))? {
        let refusal = Error::Configuration("too many privileges".into());
        return Err(Wrong::Copy(refused_in_copy(&refusal, APP)));
    }
    let _ = owner.close().await;
    // Last, because a document that was changed can also look like a wrong key.
    let opens = would_open(place, keys, producer).await;
    opens.map_err(|why| Wrong::Copy(format!("esta versão não abria a empresa. {why}")))?;
    Ok(Right {
        said: said.join(", "),
        was_stopped,
    })
}

/// Each cause once, with how many copies have it.
fn causes<'a>(wrong: impl Iterator<Item = &'a BTreeSet<String>>) -> String {
    let mut found = BTreeMap::<&str, usize>::new();
    for cause in wrong.flatten() {
        *found.entry(cause).or_default() += 1;
    }
    let lines = found.iter().map(|(cause, copies)| {
        let copies = match copies {
            1 => "1 cópia".into(),
            many => format!("{many} cópias"),
        };
        format!("  {copies}: {cause}")
    });
    lines.collect::<Vec<_>>().join("\n")
}

/// What came out of it, with what to say. An error is something to put right before trying again.
#[derive(Debug)]
pub(crate) enum Tried {
    Install(String),
    DoNotInstall(String),
}

/// The same, already said if it can be installed.
pub(crate) async fn try_all(place: &KeyPlace, producer: &Producer) -> Result<Ending, String> {
    match try_each(place, producer).await? {
        Tried::DoNotInstall(said) => Ok(Ending::DoNotInstall(said)),
        Tried::Install(said) => {
            let written = writeln!(io::stdout(), "{said}");
            written.map_err(|error| format!("Não foi possível escrever: {}.", error.kind()))?;
            Ok(Ending::Done)
        }
    }
}

/// Tries this version in every copy with this name. One that fails doesn't keep the next ones from being tried.
pub(crate) async fn try_each(place: &KeyPlace, producer: &Producer) -> Result<Tried, String> {
    let places = databases::names_for(&place.database, OWNER, Patience::Little).await?;
    let left_out = databases::left_out(&place.database).await?;
    if places.is_empty() {
        let there = match left_out.is_empty() {
            true => String::new(),
            false => format!(
                "\nHá estas, com outro nome ou de outra conta: {}.",
                left_out.join(", ")
            ),
        };
        return Err(format!("{NO_COPIES}{there}"));
    }
    let mut others = Vec::new();
    for copy in &places {
        match connect_to_copy(copy).await {
            Ok(owner) => drop(owner.close().await),
            Err(why) => others.push(format!("  {}: {}.", copy.name(), why.trim_end_matches('.'))),
        }
    }
    if !others.is_empty() {
        return Err(format!("{}\n{NOTHING_CHANGED}", others.join("\n")));
    }
    let (mut right, mut stopped) = (Vec::new(), Vec::new());
    let (mut wrong, mut unknown) = (Vec::new(), Vec::new());
    for copy in &places {
        let name = copy.name();
        match try_in(copy, &place.keys, producer).await {
            Ok(it) => match it.was_stopped {
                true => stopped.push(format!("  {name}: {}", it.said)),
                false => right.push(format!("  {name}: {}", it.said)),
            },
            Err(Wrong::Version { mine, send }) => wrong.push((format!("  {name}: {mine}"), send)),
            Err(Wrong::Copy(why)) => unknown.push(format!("  {name}: {why}")),
        }
    }
    unknown.extend(left_out.iter().map(|name| {
        format!(
            "  {name}: não se experimentou. O nome tem de ser {0}, ou {0}_ com os 32 algarismos e letras da base \
             verdadeira, e a dona open_fatura_owner",
            place.database.name()
        )
    }));
    let mut said = Vec::new();
    if !wrong.is_empty() {
        said.push(format!(
            "{DO_NOT_INSTALL}\n\nPARA ENVIAR, em privado, a quem produz o programa: {WHERE_TO_SEND}\n  open-fatura {}, em {} \
             de {} cópias\n{}",
            env!("CARGO_PKG_VERSION"),
            wrong.len(),
            places.len(),
            causes(wrong.iter().map(|(_, send)| send)),
        ));
        let mine: Vec<_> = wrong.iter().map(|(mine, _)| mine.as_str()).collect();
        let mine = mine.join("\n");
        said.push(format!(
            "SÓ PARA SI, com o NIF e os documentos. Não envie nem publique:\n{mine}"
        ));
    }
    if !unknown.is_empty() {
        said.push(format!(
            "AINDA NÃO A INSTALE: nestas não se conseguiu experimentar, ou ela não as abria. Corrija e corra outra vez:\n{}",
            unknown.join("\n")
        ));
    }
    if !right.is_empty() {
        said.push(format!(
            "Esta versão lê todos os documentos destas {}. Confirme com o list-companies do programa que tem \
             instalado, e não com o desta versão, que não falta nenhuma empresa:\n{}",
            right.len(),
            right.join("\n")
        ));
    }
    if !stopped.is_empty() {
        said.push(format!(
            "JÁ ESTAVAM PARADAS, com a versão que tem. Esta não encontra nada de novo, mas prova menos: em cada série, a \
             conferência fica na primeira diferença, e não diz o que há depois dela:\n{}",
            stopped.join("\n")
        ));
    }
    said.push(NOT_PROVED.into());
    // Now, and not when it started: meanwhile someone can have put one of them to use.
    let (mut copies, mut others) = (Vec::new(), Vec::new());
    for copy in &places {
        match connect_to_copy(copy).await {
            Ok(owner) => {
                let _ = owner.close().await;
                copies.push(copy.name());
            }
            Err(why) => others.push(format!("  {}: {}.", copy.name(), why.trim_end_matches('.'))),
        }
    }
    if !others.is_empty() {
        said.push(format!(
            "NÃO APAGUE ESTAS sem saber o que são: já não é certo que sejam cópias, ou alguém as está a usar:\n{}",
            others.join("\n")
        ));
    }
    // Never how to delete them. This doesn't know where whoever reads it is going to write, and the real ones can have the same
    // names in another server.
    if !copies.is_empty() {
        said.push(format!(
            "As cópias que experimentou ainda lá estão, {}, com dados de clientes: {}. Quando já não precisar delas, veja em \
             docs/servidor-http.md, em Experimentar uma versão, como confirmar que ainda são cópias e como as apagar.",
            place.database.server(),
            copies.join(", ")
        ));
    }
    let said = said.join("\n\n");
    match (wrong.is_empty(), unknown.is_empty()) {
        (false, _) => Ok(Tried::DoNotInstall(said)),
        (true, false) => Err(said),
        (true, true) => Ok(Tried::Install(said)),
    }
}
