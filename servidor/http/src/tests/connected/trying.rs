// SPDX-License-Identifier: AGPL-3.0-or-later
//! `try-update`, in copies and in what only looks like one. The most that it can do wrong is to update the real ones.

use super::restoring::Machine;
use super::*;
use crate::config::KeyPlace;
use crate::services::CHECKS;
use crate::trying::{Tried, try_each};
use sqlx::{AssertSqlSafe, Connection, Executor};

const REAL: &str = "open_fatura";
const COPY: &str = "ensaio";

/// As a version left them from before they said which one they are of. Only whoever updates them makes the function again.
const OLDER: &str = "drop function tables_version;
    delete from _sqlx_migrations where description = 'tables version'";

struct Trying {
    machine: Machine,
}

impl Trying {
    /// The company, in tables of the version before.
    async fn new() -> Self {
        let it = Self {
            machine: Machine::new().await,
        };
        it.change(REAL, OLDER).await;
        it
    }

    async fn change(&self, name: &str, sql: &str) {
        let postgres = &self.machine.server.place.postgres;
        let mut admin = postgres.connect_to(name, ADMIN).await;
        let sql = format!("set session_replication_role = replica; {sql}");
        admin.execute(AssertSqlSafe(sql)).await.unwrap();
    }

    async fn copy_to(&self, name: &str) {
        let file = self.machine.copy();
        self.machine.put_back(&file, name).await;
    }

    async fn run(&self, prefix: &str) -> Result<Tried, String> {
        self.run_by(&common::producer(), prefix).await
    }

    /// With a version made by someone else.
    async fn run_by(&self, producer: &Producer, prefix: &str) -> Result<Tried, String> {
        let outside = &self.machine.server.place.outside;
        let place = KeyPlace {
            database: outside.database.named(prefix),
            keys: outside.keys.clone(),
        };
        let result = try_each(&place, producer).await;
        let (Ok(Tried::Install(said) | Tried::DoNotInstall(said)) | Err(said)) = &result;
        // Whoever reads it can be in another server, where the same name is the real one.
        for command in ["dropdb", "drop database", "delete from", "rm ", "apague-a"] {
            assert!(!said.to_lowercase().contains(command), "{said}");
        }
        result
    }

    async fn get<T>(&self, name: &str, sql: &'static str) -> T
    where
        T: Send + Unpin + for<'r> sqlx::Decode<'r, sqlx::Postgres> + sqlx::Type<sqlx::Postgres>,
    {
        let postgres = &self.machine.server.place.postgres;
        let mut admin = postgres.connect_to(name, ADMIN).await;
        sqlx::query_scalar(sql).fetch_one(&mut admin).await.unwrap()
    }

    async fn is_updated(&self, name: &str) -> bool {
        let made = "select to_regprocedure('tables_version()') is not null";
        self.get(name, made).await
    }

    async fn stopped(&self, name: &str) -> i64 {
        let failures = "select count(*) from integrity_failures";
        self.get(name, failures).await
    }

    async fn installs(&self, prefix: &str) -> String {
        match self.run(prefix).await {
            Ok(Tried::Install(said)) => said,
            other => panic!("{other:?}"),
        }
    }

    /// Where the copies are, as the command says it.
    fn server(&self) -> String {
        self.machine.server.place.outside.database.server()
    }

    /// The next update of this one waits where it changes something, until [`Self::lets_go`]. Without a connection there,
    /// because then it isn't tried.
    async fn holds(&self, name: &str) {
        self.machine.admin("create role held").await;
        let hold = "create function wait_here() returns event_trigger language plpgsql as $$ begin
                while exists (select from pg_roles where rolname = 'held') loop
                    perform pg_sleep(0.02);
                end loop;
            end $$;
            create event trigger wait_here on ddl_command_start execute function wait_here()";
        self.change(name, hold).await;
        self.machine.empty(name).await;
    }

    async fn is_held(&self) {
        let waiting = "select exists (select from pg_stat_activity
            where usename = 'open_fatura_owner' and wait_event = 'PgSleep')";
        while !self.get::<bool>("postgres", waiting).await {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    async fn lets_go(&self) {
        self.machine.admin("drop role held").await;
    }

    async fn refuses(&self, prefix: &str, why: &str) {
        let reason = self.run(prefix).await.unwrap_err();
        assert!(reason.contains(why), "{reason}");
        assert!(reason.contains("Nada mudou em nenhuma"), "{reason}");
    }
}

#[tokio::test]
async fn a_version_is_tried_in_a_copy() {
    let it = Trying::new().await;
    it.copy_to(COPY).await;
    // Of a copy, and one made inside of Postgres.
    it.machine
        .admin("create database segunda template ensaio owner open_fatura_owner")
        .await;
    let real = "create database terceira template open_fatura owner open_fatura_owner";
    it.machine.empty(REAL).await;
    it.machine.admin(real).await;
    for name in [COPY, "segunda", "terceira"] {
        // Again changes nothing.
        for _ in 0..2 {
            let said = it.installs(name).await;
            let read = format!("{name}: 599999993, com 1 documento e 0 recibos");
            assert!(said.contains(&read), "{said}");
            for part in [
                "O QUE ISTO NÃO PROVA",
                "não emitiu",
                &format!(
                    "ainda lá estão, {}, com dados de clientes: {name}.",
                    it.server()
                ),
            ] {
                assert!(said.contains(part), "{part}: {said}");
            }
        }
        assert!(it.is_updated(name).await, "{name}");
    }
    assert!(!it.is_updated(REAL).await);
}

/// Whatever isn't surely a copy is left as it was.
#[tokio::test]
async fn the_real_one_is_never_updated() {
    let it = Trying::new().await;
    // With the program using it, as it is now, and without anyone there.
    for _ in 0..2 {
        it.refuses(REAL, "é a base de dados verdadeira").await;
        it.machine.empty(REAL).await;
    }
    // The files of the whole server were recovered, or another machine took its place. The row is as it was.
    let recovered = "update this_database set timeline = 0, written_by = pg_current_xact_id()::xid";
    it.change(REAL, recovered).await;
    assert!(!it.get::<bool>(REAL, "select is_same_database()").await);
    assert!(!it.get::<bool>(REAL, asked_before_deleting()).await);
    it.refuses(REAL, "é a base de dados verdadeira").await;
    it.change(REAL, "delete from this_database").await;
    it.refuses(REAL, "é a base de dados verdadeira").await;
    it.change(REAL, "alter table companies rename to others")
        .await;
    it.refuses(REAL, "não há a certeza do que é").await;
    it.change(REAL, "alter table others rename to companies")
        .await;
    it.change(REAL, "alter table this_database rename to another")
        .await;
    it.refuses(REAL, "não sabe dizer se é uma cópia").await;
    assert!(!it.is_updated(REAL).await);
}

/// The name of the real ones, with a copy among them. The copy isn't touched either.
#[tokio::test]
async fn a_wrong_name_changes_nothing() {
    let it = Trying::new().await;
    let copy = format!("{REAL}_{:032x}", 7);
    it.copy_to(&copy).await;
    it.refuses(REAL, "open_fatura: é a base de dados verdadeira")
        .await;
    assert!(!it.is_updated(REAL).await);
    assert!(!it.is_updated(&copy).await);
    let reason = it.run("nenhuma").await.unwrap_err();
    assert!(reason.contains("Não há nenhuma cópia"), "{reason}");
}

/// Someone already put it to use, or is about to.
#[tokio::test]
async fn a_copy_where_the_program_is_isnt_tried() {
    let it = Trying::new().await;
    it.copy_to(COPY).await;
    let postgres = &it.machine.server.place.postgres;
    // Also whoever is in a terminal, or making a copy of it.
    for account in [common::APP, CHECKS, OWNER, ADMIN] {
        let there = postgres.connect_to(COPY, account).await;
        it.refuses(COPY, "há uma ligação aberta a ela").await;
        drop(there);
        it.machine.empty(COPY).await;
    }
    it.change(COPY, "select know_this_database()").await;
    it.refuses(COPY, "é a base de dados verdadeira").await;
    assert!(!it.is_updated(COPY).await);
}

/// It says which ones, tries the others, and stops nobody.
#[tokio::test]
async fn what_this_version_would_stop_is_said_before() {
    let it = Trying::new().await;
    // As the program leaves it for every series.
    let created = "insert into audit_log (company_id, action, details)
        select company_id, 'created a series', jsonb_build_object('series_id', id, 'kind', kind, 'code', code)
        from series";
    it.change(REAL, created).await;
    it.copy_to(COPY).await;
    let other = format!("{COPY}_{:032x}", 7);
    it.copy_to(&other).await;
    let change = "update documents set customer_name = 'Outro'";
    it.change(&other, change).await;
    let Ok(Tried::DoNotInstall(said)) = it.run(COPY).await else {
        panic!("it can be installed");
    };
    let (send, mine) = said.split_once("SÓ PARA SI").unwrap();
    for part in [
        "NÃO INSTALE ESTA VERSÃO",
        "continua a servir",
        "1 de 2 cópias",
        "1 cópia: …: the content isn't the one that was issued",
    ] {
        assert!(send.contains(part), "{part}: {said}");
    }
    // Someone may put this where everybody sees it.
    for part in ["599999993", "FT A/", &other] {
        assert!(!send.contains(part), "{part}: {said}");
    }
    for part in [
        format!("{other}: 599999993\n    FT A/1: the content"),
        format!("{COPY}: 599999993"),
        "O QUE ISTO NÃO PROVA".into(),
    ] {
        assert!(mine.contains(&part), "{part}: {said}");
    }
    assert_eq!(it.stopped(&other).await, 0);
    // One that was already stopped for that keeps nobody from installing it.
    let known = "insert into integrity_failures (company_id, problem)
        select company_id, document_number || ': the content isn''t the one that was issued' from documents";
    it.change(&other, known).await;
    let said = it.installs(COPY).await;
    let (_, stopped) = said.split_once("JÁ ESTAVAM PARADAS").unwrap();
    let stopped = stopped.split_once("O QUE ISTO NÃO PROVA").unwrap().0;
    assert!(stopped.contains(&format!("{other}: 599999993")), "{said}");
    assert!(!stopped.contains(&format!("{COPY}: ")), "{said}");
    // The name of someone in the place of a code isn't sent.
    let written = "alter table series drop constraint series_code_check;
        update series set code = 'A: Padaria Silva' where code = 'A'";
    it.change(&other, written).await;
    let Ok(Tried::DoNotInstall(said)) = it.run(COPY).await else {
        panic!("it can be installed");
    };
    let (send, _) = said.split_once("SÓ PARA SI").unwrap();
    assert!(
        send.contains("the series … isn't as it was created"),
        "{said}"
    );
    assert!(!send.contains("Padaria"), "{said}");
}

/// The documents may be right, but nobody could work with this version.
#[tokio::test]
async fn a_migration_that_fails_keeps_the_version_out() {
    let it = Trying::new().await;
    it.copy_to(COPY).await;
    // The error of Postgres has the name of a customer, as when a row doesn't fit in a new rule.
    let in_the_way = "create function in_the_way() returns event_trigger language plpgsql
            as 'begin raise exception ''Padaria da Ana'' using errcode = ''check_violation''; end';
        create event trigger in_the_way on ddl_command_start when tag in ('CREATE FUNCTION')
            execute function in_the_way();
        alter event trigger in_the_way enable always";
    it.change(COPY, in_the_way).await;
    let tried = it.run(COPY).await;
    let Ok(Tried::DoNotInstall(said)) = tried else {
        panic!("{tried:?}");
    };
    assert!(
        said.contains("Não foi possível atualizar a base de dados"),
        "{said}"
    );
    assert!(
        said.contains(&format!("{COPY}: não se atualizou")),
        "{said}"
    );
    let (send, mine) = said.split_once("SÓ PARA SI").unwrap();
    let cause = "falhou, com o código 23514 do Postgres";
    assert!(
        send.contains("a migração ") && send.contains(cause),
        "{said}"
    );
    assert!(!send.contains("Padaria"), "{said}");
    assert!(mine.contains("Padaria"), "{said}");
}

/// Nobody knows yet if the version is right, and it's whoever runs the command that can put it right.
#[tokio::test]
async fn what_is_around_the_version_does_not_blame_it() {
    let it = Trying::new().await;
    it.copy_to(COPY).await;
    let explained = async |why: &str| {
        let reason = it.run(COPY).await.unwrap_err();
        assert!(reason.contains("AINDA NÃO A INSTALE"), "{reason}");
        assert!(reason.contains(why), "{reason}");
        assert!(!reason.contains("NÃO INSTALE"), "{reason}");
    };
    // With other names, or of another account, whoever reads that all is well has a company less.
    for (name, owner) in [
        (format!("{COPY}_empresa2"), OWNER),
        (format!("{COPY}2"), OWNER),
        (format!("{COPY}_{:032x}", 7), ADMIN),
    ] {
        let make = format!("create database {name} owner {owner}");
        it.machine.admin(&make).await;
        explained(&format!("{name}: não se experimentou")).await;
        it.machine.admin(&format!("drop database {name}")).await;
    }
    let rename = async |from: &str, to: &str| {
        let rename = format!("alter role {from} rename to {to}");
        it.machine.admin(&rename).await;
    };
    rename(CHECKS, "outra").await;
    explained("faltam contas neste Postgres: open_fatura_checks").await;
    rename("outra", CHECKS).await;
    it.installs(COPY).await;
    it.change(COPY, "delete from companies").await;
    explained("não tem nenhuma empresa").await;
    // Only another name.
    let reason = it.run("ensai").await.unwrap_err();
    assert!(
        reason.contains("com outro nome ou de outra conta: ensaio"),
        "{reason}"
    );
}

/// `serve` of this same version wouldn't open it. The documents are right, so nothing else says it.
#[tokio::test]
async fn a_version_of_someone_else_is_not_right() {
    let it = Trying::new().await;
    it.copy_to(COPY).await;
    let reason = it.run_by(&common::real_producer(), COPY).await.unwrap_err();
    for part in [
        "AINDA NÃO A INSTALE",
        "não abria a empresa",
        "Compile esta versão como a que tem instalada",
    ] {
        assert!(reason.contains(part), "{part}: {reason}");
    }
    assert!(!reason.contains("lê todos os documentos"), "{reason}");
}

/// Everything is as it was issued, because there is nothing.
#[tokio::test]
async fn a_copy_without_documents_proves_nothing() {
    let it = Trying::new().await;
    it.copy_to(COPY).await;
    let gone = "truncate documents, receipts, series, audit_log cascade";
    it.change(COPY, gone).await;
    let said = it.installs(COPY).await;
    assert!(
        said.contains("com 0 documentos e 0 recibos. Não prova nada"),
        "{said}"
    );
}

/// Someone leaves it, and by then it's the real one. To update that one is as bad as to delete it.
#[tokio::test]
async fn a_copy_that_is_put_to_use_while_it_waits_is_not_updated() {
    let it = Trying::new().await;
    it.copy_to(COPY).await;
    let postgres = &it.machine.server.place.postgres;
    let mut there = postgres.connect_to(COPY, ADMIN).await;
    let change = async {
        let looking = "select exists (select from pg_stat_activity
            where datname = 'ensaio' and usename = 'open_fatura_owner')";
        while !it.get::<bool>("postgres", looking).await {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        tokio::time::sleep(Duration::from_millis(300)).await;
        let use_it = "select know_this_database()";
        there.execute(use_it).await.unwrap();
        there.close().await.unwrap();
    };
    let (result, ()) = tokio::join!(it.run(COPY), change);
    let reason = result.unwrap_err();
    assert!(reason.contains("é a base de dados verdadeira"), "{reason}");
    assert!(!it.is_updated(COPY).await);
}

/// The first one takes long. The second was a copy when all of them were looked at, and isn't when its turn comes.
#[tokio::test]
async fn a_copy_that_is_put_to_use_before_its_turn_is_not_updated() {
    let it = Trying::new().await;
    let second = format!("{COPY}_{:032x}", 7);
    it.copy_to(COPY).await;
    it.copy_to(&second).await;
    it.holds(COPY).await;
    let change = async {
        it.is_held().await;
        it.change(&second, "select know_this_database()").await;
        it.lets_go().await;
    };
    let (result, ()) = tokio::join!(it.run(COPY), change);
    let reason = result.unwrap_err();
    let expected = format!("{second}: é a base de dados verdadeira");
    assert!(reason.contains(&expected), "{reason}");
    assert!(it.is_updated(COPY).await && !it.is_updated(&second).await);
}

/// By the end, the first one is the real one. Whoever believed this would delete a company.
#[tokio::test]
async fn a_copy_that_is_put_to_use_afterwards_is_no_longer_called_one() {
    let it = Trying::new().await;
    let second = format!("{COPY}_{:032x}", 7);
    it.copy_to(COPY).await;
    it.copy_to(&second).await;
    it.holds(&second).await;
    let change = async {
        it.is_held().await;
        it.change(COPY, "select know_this_database()").await;
        it.lets_go().await;
    };
    let (result, ()) = tokio::join!(it.run(COPY), change);
    let Ok(Tried::Install(said)) = result else {
        panic!("{result:?}");
    };
    let (_, last) = said.split_once("NÃO APAGUE ESTAS").unwrap();
    let (kept, copies) = last.split_once("ainda lá estão").unwrap();
    assert!(
        kept.contains(&format!("{COPY}: é a base de dados verdadeira")),
        "{said}"
    );
    assert!(
        copies.contains(&format!("com dados de clientes: {second}.")),
        "{said}"
    );
}

/// Nor while it's being updated.
#[tokio::test]
async fn nobody_puts_a_copy_to_use_while_it_is_updated() {
    let it = Trying::new().await;
    it.copy_to(COPY).await;
    it.holds(COPY).await;
    let postgres = &it.machine.server.place.postgres;
    let change = async {
        it.is_held().await;
        let mut someone = postgres.connect_to(COPY, ADMIN).await;
        let use_it = "set lock_timeout = '200ms'; select know_this_database()";
        let refused = someone.execute(sqlx::raw_sql(use_it)).await.unwrap_err();
        let code = refused
            .as_database_error()
            .and_then(|it| it.code())
            .unwrap()
            .into_owned();
        assert_eq!(code, "55P03", "{refused}");
        someone.close().await.unwrap();
        it.lets_go().await;
    };
    let (result, ()) = tokio::join!(it.run(COPY), change);
    assert!(matches!(result, Ok(Tried::Install(_))), "{result:?}");
    assert!(it.is_updated(COPY).await);
}

/// Without it nothing else changes, and all of the update is one transaction.
#[tokio::test]
async fn an_extension_that_is_refused_undoes_nothing() {
    let it = Trying::new().await;
    it.copy_to(COPY).await;
    let refuse = "create function refuse_it() returns event_trigger language plpgsql as $$ begin
            raise exception 'not here';
        end $$;
        create event trigger refuse_it on ddl_command_start when tag in ('CREATE EXTENSION') execute function refuse_it()";
    it.change(COPY, refuse).await;
    it.installs(COPY).await;
    assert!(it.is_updated(COPY).await);
}

/// The disk was full, for instance. Whoever heard that it's very old would go on without trying anything.
#[tokio::test]
async fn a_copy_that_was_not_put_back_is_not_an_old_one() {
    let it = Trying::new().await;
    let empty = format!("create database {COPY} owner {OWNER}");
    it.machine.admin(&empty).await;
    let reason = it.run(COPY).await.unwrap_err();
    assert!(reason.contains("não tem tabelas: o pg_restore"), "{reason}");
    assert!(!reason.contains("muito antiga"), "{reason}");
}

/// What the guide asks before someone deletes one.
fn asked_before_deleting() -> &'static str {
    let guide = include_str!("../../../../../docs/servidor-http.md");
    let (_, here) = guide.split_once("### Experimentar uma versão").unwrap();
    let (_, sql) = here.split_once("-d <cópia> -Atc \"").unwrap();
    sql.split_once('"').unwrap().0
}

#[tokio::test]
async fn the_guide_only_deletes_what_is_still_a_copy() {
    let it = Trying::new().await;
    it.copy_to(COPY).await;
    assert!(it.get::<bool>(COPY, asked_before_deleting()).await);
    assert!(!it.get::<bool>(REAL, asked_before_deleting()).await);
    it.change(COPY, "select know_this_database()").await;
    assert!(!it.get::<bool>(COPY, asked_before_deleting()).await);
}

/// As with `--no-privileges`. Elsewhere the answer is to update, and here that would be the real ones.
#[tokio::test]
async fn a_copy_without_its_rights_is_put_back_and_not_updated() {
    let it = Trying::new().await;
    it.copy_to(COPY).await;
    it.change(
        COPY,
        "revoke all on all tables in schema public from open_fatura_checks",
    )
    .await;
    let reason = it.run(COPY).await.unwrap_err();
    assert!(
        reason.contains("nesta cópia. Reponha-a outra vez"),
        "{reason}"
    );
    assert!(!reason.contains("open-fatura migrate"), "{reason}");
}

/// `serve` refuses it, and this has no password to try it with.
#[tokio::test]
async fn an_account_with_too_many_privileges_is_not_right() {
    let it = Trying::new().await;
    it.copy_to(COPY).await;
    it.installs(COPY).await;
    it.machine
        .admin("alter role open_fatura_app bypassrls")
        .await;
    let reason = it.run(COPY).await.unwrap_err();
    assert!(
        reason.contains("open_fatura_app tem privilégios a mais"),
        "{reason}"
    );
}

/// The first copy takes long, and meanwhile someone gives the name of the second one to the real one.
#[tokio::test]
async fn a_name_that_changes_meanwhile_is_not_followed() {
    let it = Trying::new().await;
    let second = format!("{COPY}_{:032x}", 7);
    it.copy_to(COPY).await;
    it.copy_to(&second).await;
    it.machine.empty(REAL).await;
    it.holds(COPY).await;
    let change = async {
        it.is_held().await;
        for (from, to) in [(&*second, "de_lado"), (REAL, &second)] {
            it.machine.empty(from).await;
            let rename = format!("alter database {from} rename to {to}");
            it.machine.admin(&rename).await;
        }
        it.lets_go().await;
    };
    let (result, ()) = tokio::join!(it.run(COPY), change);
    let reason = result.unwrap_err();
    assert!(
        reason.contains(&format!("{second}: é a base de dados verdadeira")),
        "{reason}"
    );
    assert!(!it.is_updated(&second).await);
    assert!(it.is_updated(COPY).await);
}

/// The file of the companies is of the real ones.
#[test]
fn the_variables_of_the_installation_are_refused() {
    let of = |names: &[&str]| {
        let named = names.iter().map(|it| ((*it).into(), "ensaio".into()));
        KeyPlace::read_for_copies(named.collect::<Vec<_>>())
    };
    let reason = of(&["OPEN_FATURA_COMPANIES", "OPEN_FATURA_KEYS"]).unwrap_err();
    assert!(reason.contains("só trabalha em cópias"), "{reason}");
    assert!(
        of(&["OPEN_FATURA_KEYS"])
            .unwrap_err()
            .contains("OPEN_FATURA_DATABASE")
    );
}
