// SPDX-License-Identifier: AGPL-3.0-or-later
//! The commands of whoever installs the program, as someone who types the answers.

use super::common::made_up::made_up;
use super::common::{ADMIN, APP, CHECKS, OTHER_NIF, OWNER, THIRD_NIF};
use super::*;
use crate::commands::{Command as Name, Ending, Options, Terminal, name_of_kind};
use crate::config::Database;
use crate::databases::{can_create, names, update_all};
use crate::services::Patience;
use base64ct::{Base64, Encoding};
use open_fatura_servidor::{
    Access, AccessError, COMPANY_KINDS, Code as OneTime, ReportKeys, SessionLimits, is_migrated,
    list_companies,
};
use sqlx::postgres::PgConnection;
use sqlx::{AssertSqlSafe, Executor};
use std::io::{self, Cursor, Write};
use std::path::{Path, PathBuf};

/// Each one with its own Postgres, because these see every company.
struct Desk {
    postgres: common::Server,
    owner: PgConnection,
    access: Access,
    /// None, as in the program.
    reports: ReportKeys,
}

impl Desk {
    async fn new() -> Self {
        let postgres = common::Server::new().await;
        let pool = postgres.pool(APP).await;
        Self {
            owner: postgres.connect(OWNER).await,
            access: Access::new(pool, SessionLimits::default()).await.unwrap(),
            postgres,
            reports: ReportKeys::default(),
        }
    }

    /// What the command says, and how it ends.
    async fn run(
        &mut self,
        command: Name,
        options: &[&str],
        answers: &str,
    ) -> (Result<Ending, String>, String) {
        let mut output = Vec::new();
        let result = self.run_to(&mut output, command, options, answers).await;
        (result, String::from_utf8(output).unwrap())
    }

    /// Where it writes down the companies.
    fn list(&self) -> PathBuf {
        self.postgres.folder().join("empresas")
    }

    /// Where the public keys are, if the test puts them there.
    fn keys(&self) -> PathBuf {
        self.postgres.folder().join("chaves")
    }

    async fn run_to(
        &mut self,
        output: &mut dyn Write,
        command: Name,
        options: &[&str],
        answers: &str,
    ) -> Result<Ending, String> {
        let options = Options::parse(command, options).unwrap();
        let mut terminal = Terminal {
            input: &mut Cursor::new(answers),
            output,
            answers: true,
            is_screen: true,
            origin: Origin::parse("https://faturas.exemplo.pt").ok(),
            companies: Some(self.list()),
            keys: Some(self.keys()).filter(|it| it.exists()),
            reports: self.reports.clone(),
        };
        terminal.run(command, &options, &self.database()).await
    }

    fn database(&self) -> Database {
        let variables = [(
            "OPEN_FATURA_DATABASE".into(),
            self.postgres.address().into(),
        )];
        Database::read(variables).unwrap()
    }

    async fn databases(&self) -> Vec<String> {
        let mut admin = self.postgres.connect(ADMIN).await;
        let names = "select datname::text from pg_database where datname like 'open%' order by 1";
        sqlx::query_scalar(names)
            .fetch_all(&mut admin)
            .await
            .unwrap()
    }

    /// The database and the NIF of the usual company, and of the other one.
    async fn both(&mut self) -> ((String, String), (String, String)) {
        let (result, said) = self.run(Name::ListCompanies, &["--json"], "").await;
        result.unwrap();
        let listed: serde_json::Value = serde_json::from_str(&said).unwrap();
        let of = |nif: &str| {
            let mut listed = listed.as_array().unwrap().iter();
            let one = listed.find(|it| it["nif"] == nif).unwrap();
            (
                one["database"].as_str().unwrap().to_string(),
                nif.to_string(),
            )
        };
        (of("599999993"), of(OTHER_NIF))
    }

    async fn companies(&mut self) -> usize {
        list_companies(&mut self.owner).await.unwrap().len()
    }

    /// Creates the usual one, and gives the code.
    async fn create(&mut self) -> OneTime {
        let (result, said) = self.run(Name::CreateCompany, &[], ANSWERS).await;
        result.unwrap();
        code_in(&said)
    }

    async fn join(&self, code: &OneTime, login: &str) -> Result<String, AccessError> {
        self.access.join(code, login, made_up("right")).await
    }
}

const ANSWERS: &str =
    "599999993\nEmpresa de Exemplo\nRua Um\n1000-001\nLisboa\n\n2\nRita\nrita\nsim\n";

const FILE: &str = r#"{
    "nif": "599999993", "name": "Empresa de Exemplo", "address": "Rua Um", "city": "Lisboa",
    "postal_code": "1000-001", "time_zone": "Europe/Lisbon", "kind": "limited_by_quotas",
    "administrator": {"user_code": "rita", "name": "Rita"}
}"#;

/// The usual answers, for another company.
fn other(nif: &str) -> String {
    ANSWERS.replace("599999993", nif)
}

/// What it says when there was nothing to do.
fn already(result: Result<Ending, String>) -> String {
    match result {
        Ok(Ending::AlreadyThere(reason)) => reason,
        other => panic!("{other:?}"),
    }
}

/// What it says when it was done and something failed afterwards.
fn done_but(result: Result<Ending, String>) -> String {
    match result {
        Ok(Ending::DoneBut(reason)) => reason,
        other => panic!("{other:?}"),
    }
}

fn code_in(said: &str) -> OneTime {
    let invitation = said.split_once("Código de convite: ");
    let after = invitation.or(said.split_once("Código para voltar a entrar: "));
    let (_, after) = after.unwrap();
    let code = after.lines().next().unwrap();
    // Only once.
    assert_eq!(said.matches(code).count(), 1);
    OneTime::parse(code).unwrap()
}

#[tokio::test]
async fn a_company_is_created_by_answering() {
    let mut desk = Desk::new().await;
    // Each wrong answer is asked again, and says why.
    let answers = "\n12345678\n099999993\n599999993\n\u{200b}\nEmpresa de Exemplo\nRua Um\n1000-001 Lisboa\n\
                   1000-001\nLisboa\n4\n3\n1\n\nRita\nrita silva\nrita\nsim\n";
    let (result, said) = desk.run(Name::CreateCompany, &[], answers).await;
    result.unwrap();
    for (why, times) in [
        ("Corrija o NIF: ", 3),
        ("Corrija o nome da empresa: falta.", 1),
        ("Corrija o código postal: ", 1),
        ("Corrija o fuso horário: ", 1),
        ("Corrija o nome do administrador: falta.", 1),
        ("Corrija o código de utilizador: ", 1),
    ] {
        assert_eq!(said.matches(why).count(), times, "{why}");
    }
    for told in [
        "não se corrige",
        "dados inventados",
        "72 horas",
        "open-fatura create-series",
        "Atlantic/Azores",
    ] {
        assert!(said.contains(told), "{told}");
    }
    // Before anything is saved.
    let warned = said.find("nenhuma empresa verdadeira pode usar este programa");
    assert!(warned.unwrap() < said.find("Escreva sim para continuar").unwrap());
    let code = code_in(&said);
    desk.join(&code, "rita").await.unwrap();
    let session = desk.access.sign_in("rita", made_up("right")).await.unwrap();
    let company = desk.access.companies(&session).await.unwrap()[0].company;
    let card = desk.access.company(company, &session).await.unwrap();
    assert_eq!(card.nif, "599999993");
    assert_eq!(card.name, "Empresa de Exemplo");
    assert_eq!((&*card.postal_code, &*card.city), ("1000-001", "Lisboa"));
    assert_eq!(card.time_zone, "Atlantic/Azores");
    assert_eq!(card.role, open_fatura_servidor::Role::Admin);
    assert!(card.training);
}

/// The AT doesn't accept shared databases (docs/duvidas-at.md, 4.4).
#[tokio::test]
async fn each_company_gets_a_database() {
    let mut desk = Desk::new().await;
    desk.create().await;
    let (result, _) = desk.run(Name::CreateCompany, &[], &other(OTHER_NIF)).await;
    result.unwrap();
    let (first, second) = desk.both().await;
    assert_ne!(first.0, second.0);
    assert!(second.0.starts_with("open_fatura_"), "{second:?}");
    // Nothing of a person or a company is in the name, which everyone in the server can see.
    assert!(!second.0.contains(OTHER_NIF), "{second:?}");
    for (database, nif) in [&first, &second] {
        let mut owner = desk.postgres.connect_to(database, OWNER).await;
        let companies = list_companies(&mut owner).await.unwrap();
        assert_eq!(companies.len(), 1);
        assert_eq!(companies[0].nif, *nif);
    }
    // The same NIF is never in two, whichever has it.
    for answers in [ANSWERS.to_string(), other(OTHER_NIF)] {
        let (result, _) = desk.run(Name::CreateCompany, &[], &answers).await;
        assert!(already(result).contains("Já existe uma empresa com este NIF"));
    }
    assert_eq!(desk.databases().await.len(), 2);
}

/// The code only works in its own company, and never goes in an address.
#[tokio::test]
async fn whoever_gives_a_code_says_where_it_is_used() {
    let mut desk = Desk::new().await;
    let (result, created) = desk.run(Name::CreateCompany, &[], ANSWERS).await;
    result.unwrap();
    let company = list_companies(&mut desk.owner).await.unwrap()[0].company;
    let address = format!("https://faturas.exemplo.pt/empresas/{company}/codigo\n");
    assert!(created.contains(&address), "{created}");
}

/// By default, any account of the server could.
#[tokio::test]
async fn only_our_accounts_go_into_a_new_database() {
    let mut desk = Desk::new().await;
    desk.create().await;
    let (result, _) = desk.run(Name::CreateCompany, &[], &other(OTHER_NIF)).await;
    result.unwrap();
    let (_, (database, _)) = desk.both().await;
    let mut admin = desk.postgres.connect(ADMIN).await;
    admin.execute("create role stranger login").await.unwrap();
    let connect = "select has_database_privilege($1, $2, 'connect')";
    for (who, goes_in) in [
        (OWNER, true),
        (APP, true),
        (CHECKS, true),
        ("stranger", false),
    ] {
        let there = sqlx::query_scalar(connect).bind(who).bind(&database);
        let there: bool = there.fetch_one(&mut admin).await.unwrap();
        assert_eq!(there, goes_in, "{who}");
    }
}

/// Creating one stopped after the database, with or without tables, and before the company.
#[tokio::test]
async fn a_database_left_halfway_is_used() {
    let mut desk = Desk::new().await;
    desk.create().await;
    let half = "open_fatura_00000000000000000000000000000001";
    desk.postgres.another_database(half).await;
    let (result, _) = desk.run(Name::CreateCompany, &[], &other(OTHER_NIF)).await;
    result.unwrap();
    assert_eq!(desk.databases().await, ["open_fatura", half]);
    assert_eq!(desk.both().await.1.0, half);
    // Without even the tables, and open to everyone.
    let mut owner = desk.postgres.connect_to("postgres", OWNER).await;
    let create = "create database open_fatura_00000000000000000000000000000002 template template0";
    owner.execute(create).await.unwrap();
    let (result, _) = desk.run(Name::CreateCompany, &[], &other(THIRD_NIF)).await;
    result.unwrap();
    assert_eq!(desk.databases().await.len(), 3);
    let mut last = desk
        .postgres
        .connect_to("open_fatura_00000000000000000000000000000002", OWNER)
        .await;
    assert_eq!(list_companies(&mut last).await.unwrap()[0].nif, THIRD_NIF);
}

/// With the whole name of one, the program doesn't see the others, and the NIF could be used again.
#[tokio::test]
async fn a_company_is_not_created_with_the_name_of_another() {
    let mut desk = Desk::new().await;
    desk.create().await;
    let (result, _) = desk.run(Name::CreateCompany, &[], &other(OTHER_NIF)).await;
    result.unwrap();
    let (_, (database, _)) = desk.both().await;
    let reason = can_create(&desk.database().named(&database))
        .await
        .unwrap_err();
    assert!(reason.contains("só o começo do nome"), "{reason}");
}

/// Whoever updates an installation runs `setup.sql` again.
#[tokio::test]
async fn without_the_new_right_nobody_answers_for_nothing() {
    let mut desk = Desk::new().await;
    let mut admin = desk.postgres.connect(ADMIN).await;
    admin
        .execute("alter role open_fatura_owner nocreatedb")
        .await
        .unwrap();
    let (result, said) = desk.run(Name::CreateCompany, &[], ANSWERS).await;
    assert!(result.unwrap_err().contains("servidor/setup.sql"));
    assert_eq!(said, "");
}

/// Two people, or the same one who thinks that the first command stopped.
#[tokio::test]
async fn two_commands_at_once_create_a_company_once() {
    let mut desk = Desk::new().await;
    desk.create().await;
    let answers = other(OTHER_NIF);
    let database = desk.database();
    let create = async || {
        let mut output = Vec::new();
        let mut terminal = Terminal {
            input: &mut Cursor::new(&answers),
            output: &mut output,
            answers: true,
            is_screen: true,
            origin: Origin::parse("https://faturas.exemplo.pt").ok(),
            companies: None,
            keys: None,
            reports: ReportKeys::default(),
        };
        let options = Options::parse(Name::CreateCompany, &[]).unwrap();
        let result = terminal.run(Name::CreateCompany, &options, &database).await;
        result.unwrap() == Ending::Done
    };
    let (one, two) = tokio::join!(create(), create());
    assert!(one != two);
    assert_eq!(desk.databases().await.len(), 2);
}

/// It could have the NIF that is about to be used again. The others go on.
#[tokio::test]
async fn a_database_that_cannot_be_read_only_stops_new_companies() {
    let mut desk = Desk::new().await;
    desk.create().await;
    let mut admin = desk.postgres.connect(ADMIN).await;
    let broken =
        "create database open_fatura_00000000000000000000000000000003 owner open_fatura_owner";
    admin.execute(broken).await.unwrap();
    let mut inside = desk
        .postgres
        .connect_to("open_fatura_00000000000000000000000000000003", ADMIN)
        .await;
    inside.execute("create table companies ()").await.unwrap();
    let (result, _) = desk.run(Name::CreateCompany, &[], &other(OTHER_NIF)).await;
    let reason = result.unwrap_err();
    assert!(
        reason.contains("open_fatura_00000000000000000000000000000003"),
        "{reason}"
    );
    assert!(reason.ends_with("Nada foi feito."), "{reason}");
    assert_eq!(desk.databases().await.len(), 2);
    let (result, said) = desk.run(Name::ListCompanies, &[], "").await;
    result.unwrap();
    assert!(
        said.contains("Empresa de Exemplo")
            && said.contains("open_fatura_00000000000000000000000000000003")
    );
    // A program would take it for the whole list.
    let (result, _) = desk.run(Name::ListCompanies, &["--json"], "").await;
    assert!(
        result
            .unwrap_err()
            .contains("open_fatura_00000000000000000000000000000003")
    );
    let answers = "599999993\nFT\nA\n\nsim\n";
    let (result, _) = desk.run(Name::CreateSeries, &[], answers).await;
    result.unwrap();
}

/// What a command does there could be wrong. Nothing is read or changed until its tables are updated.
#[tokio::test]
async fn a_company_with_the_tables_of_another_version_waits_for_the_update() {
    let mut desk = Desk::new().await;
    desk.create().await;
    // As if the last migration didn't run yet. This is how `is_migrated` knows, and it changes with each one.
    let library = include_str!("../../../src/lib.rs");
    let made = library.split_once("const LAST_MADE: &str = \"").unwrap().1;
    let made = made.split_once('"').unwrap().0;
    let mut admin = desk.postgres.connect(ADMIN).await;
    let before = format!("alter function {made} rename to not_made_yet");
    admin.execute(AssertSqlSafe(before)).await.unwrap();
    let (result, said) = desk.run(Name::ListCompanies, &[], "").await;
    result.unwrap();
    assert!(said.contains("open-fatura migrate"), "{said}");
    assert!(!said.contains("Empresa de Exemplo"), "{said}");
    let file = desk.postgres.folder().join("series.json");
    std::fs::write(
        &file,
        r#"{"company": "599999993", "kind": "FT", "code": "A"}"#,
    )
    .unwrap();
    let options = ["--from", file.to_str().unwrap(), "--yes"];
    let (result, _) = desk.run(Name::CreateSeries, &options, "").await;
    let reason = result.unwrap_err();
    assert!(reason.contains("open-fatura migrate"), "{reason}");
    let series = "select count(*) from series";
    let series: i64 = sqlx::query_scalar(series)
        .fetch_one(&mut admin)
        .await
        .unwrap();
    assert_eq!(series, 0);
}

/// Anyone who can create a database can give it any name, and put anything in it.
#[tokio::test]
async fn a_database_of_someone_else_is_never_used() {
    let mut desk = Desk::new().await;
    desk.create().await;
    let mut admin = desk.postgres.connect(ADMIN).await;
    admin
        .execute("create role stranger login createdb")
        .await
        .unwrap();
    let mut stranger = desk.postgres.connect_to("postgres", "stranger").await;
    let theirs = format!("open_fatura_{:032x}", 7);
    for name in [&*theirs, "open_fatura_metrics", "\"open_fatura_x?y=z\""] {
        let create = format!("create database {name}");
        stranger.execute(AssertSqlSafe(create)).await.unwrap();
    }
    let (result, said) = desk.run(Name::ListCompanies, &[], "").await;
    result.unwrap();
    assert!(said.contains("Empresa de Exemplo"));
    assert!(!said.contains("open_fatura_"), "{said}");
    assert!(
        update_all(&desk.database())
            .await
            .unwrap()
            .ends_with(": 1.")
    );
    // Nor can they give it to us.
    let give = format!("alter database {theirs} owner to open_fatura_owner");
    assert!(stranger.execute(AssertSqlSafe(give)).await.is_err());
    let theirs = desk.database().named(&theirs);
    assert!(names(&theirs, Patience::Little).await.unwrap().is_empty());
}

/// Someone else with the same name may be there.
#[tokio::test]
async fn a_person_is_not_chosen_while_a_company_cannot_be_read() {
    let mut desk = Desk::new().await;
    let code = desk.create().await;
    desk.join(&code, "rita").await.unwrap();
    desk.postgres
        .another_database(&format!("open_fatura_{:032x}", 9))
        .await;
    let mut admin = desk.postgres.connect(ADMIN).await;
    let close = format!("alter database open_fatura_{:032x} connection limit 0", 9);
    admin.execute(AssertSqlSafe(close)).await.unwrap();
    let file = desk.postgres.folder().join("login.json");
    let options = ["--from", file.to_str().unwrap(), "--yes"];
    std::fs::write(&file, r#"{"login": "rita"}"#).unwrap();
    let (result, _) = desk.run(Name::ExpirePassword, &options, "").await;
    assert!(result.unwrap_err().contains("diga em qual entra"));
    std::fs::write(&file, r#"{"login": "rita", "company": "599999993"}"#).unwrap();
    let (result, _) = desk.run(Name::ExpirePassword, &options, "").await;
    result.unwrap();
}

/// They are two accounts, with a password each.
#[tokio::test]
async fn the_same_name_in_two_companies_is_two_accounts() {
    let mut desk = Desk::new().await;
    let code = desk.create().await;
    desk.join(&code, "rita").await.unwrap();
    let (result, said) = desk.run(Name::CreateCompany, &[], &other(OTHER_NIF)).await;
    result.unwrap();
    let (_, (database, _)) = desk.both().await;
    let pool = desk.postgres.pool_in(&database, APP).await;
    let there = Access::new(pool, SessionLimits::default()).await.unwrap();
    there
        .join(&code_in(&said), "rita", made_up("other"))
        .await
        .unwrap();
    // Without the company, nobody knows which one.
    let file = desk.postgres.folder().join("login.json");
    std::fs::write(&file, r#"{"login": "rita"}"#).unwrap();
    let options = ["--from", file.to_str().unwrap(), "--yes"];
    let (result, _) = desk.run(Name::ResetAccess, &options, "").await;
    assert!(result.unwrap_err().contains("em mais do que uma"));
    let answers = format!("rita\n{OTHER_NIF}\nsim\n");
    let (result, said) = desk.run(Name::ResetAccess, &[], &answers).await;
    result.unwrap();
    assert!(said.contains("Só nesta empresa"));
    assert!(there.sign_in("rita", made_up("other")).await.is_err());
    desk.access.sign_in("rita", made_up("right")).await.unwrap();
}

/// One that fails says so, and the next ones are updated.
#[tokio::test]
async fn every_company_is_updated() {
    let mut desk = Desk::new().await;
    assert!(
        update_all(&desk.database())
            .await
            .unwrap()
            .ends_with(": 1.")
    );
    desk.create().await;
    let mut admin = desk.postgres.connect(ADMIN).await;
    for name in [
        "open_fatura_00000000000000000000000000000004",
        "open_fatura_00000000000000000000000000000005",
    ] {
        let create = format!("create database {name} owner open_fatura_owner");
        admin.execute(AssertSqlSafe(create)).await.unwrap();
    }
    let mut broken = desk
        .postgres
        .connect_to("open_fatura_00000000000000000000000000000004", ADMIN)
        .await;
    broken.execute("create table companies ()").await.unwrap();
    let reason = update_all(&desk.database()).await.unwrap_err();
    assert!(reason.contains("atualizadas: 2."), "{reason}");
    assert!(
        reason.contains("open_fatura_00000000000000000000000000000004:"),
        "{reason}"
    );
    assert!(
        !reason.contains("open_fatura_00000000000000000000000000000005"),
        "{reason}"
    );
    let mut last = desk
        .postgres
        .connect_to("open_fatura_00000000000000000000000000000005", APP)
        .await;
    assert!(is_migrated(&mut last).await.unwrap());
}

/// The answer to the first one got lost.
#[tokio::test]
async fn asking_again_creates_no_other_company() {
    let mut desk = Desk::new().await;
    let lost = desk.create().await;
    let (result, said) = desk.run(Name::CreateCompany, &[], ANSWERS).await;
    let reason = already(result);
    assert!(reason.contains("Já existe uma empresa com este NIF"));
    // Nobody confirms it for nothing.
    assert!(!said.contains("Escreva sim"));
    assert!(reason.contains("open-fatura invite-administrator"));
    assert!(!said.contains("Código de convite"));
    assert_eq!(desk.companies().await, 1);
    // Another code for the same person takes the place of the lost one, every time.
    let mut before = lost;
    for _ in 0..2 {
        let answers = "599999993\nRita\nrita\nsim\n";
        let (result, said) = desk.run(Name::InviteAdministrator, &[], answers).await;
        result.unwrap();
        let old = desk.join(&before, "rita").await;
        assert!(matches!(old, Err(AccessError::InvalidCode)));
        before = code_in(&said);
    }
    desk.join(&before, "rita").await.unwrap();
    // After that the code of the user has someone.
    let answers = "599999993\nRita\nrita\nsim\n";
    let (result, _) = desk.run(Name::InviteAdministrator, &[], answers).await;
    let reason = result.unwrap_err();
    assert!(reason.starts_with("Esse código de utilizador já foi usado"));
    assert!(reason.contains("Nada foi feito."));
    assert!(reason.ends_with("open-fatura reset-access"));
}

#[tokio::test]
async fn nothing_is_done_without_saying_so() {
    let mut desk = Desk::new().await;
    for answer in ["não\n", "s\n", "\n", ""] {
        let answers = ANSWERS.replace("sim\n", answer);
        let (result, said) = desk.run(Name::CreateCompany, &[], &answers).await;
        assert!(result.unwrap_err().contains("Nada foi feito."));
        assert!(said.contains("Empresa a criar"));
        assert_eq!(desk.companies().await, 0);
    }
    // Leaves half way.
    let (result, _) = desk.run(Name::CreateCompany, &[], "599999993\n").await;
    assert!(result.unwrap_err().contains("Nada foi feito."));
    // A NIF can't be corrected, so the one that looks wrong is asked about again, and never by a script.
    let odd = |text: &str| text.replace("599999993", "599999990");
    let (result, said) = desk.run(Name::CreateCompany, &[], &odd(ANSWERS)).await;
    result.unwrap();
    assert!(said.contains("ATENÇÃO: o último algarismo do NIF"));
    let folder = Folder::new(&[("company.json", &FILE.replace("599999993", "599999994"))]);
    let path = folder.0.join("company.json");
    let options = ["--from", path.to_str().unwrap(), "--yes"];
    let (result, _) = desk.run(Name::CreateCompany, &options, "").await;
    assert!(result.unwrap_err().contains("corra sem --yes"));
    assert_eq!(desk.companies().await, 1);
}

/// It goes on the papers of the company one day, and only whoever creates it is sure to answer.
#[tokio::test]
async fn whoever_creates_a_company_says_what_it_is() {
    let mut desk = Desk::new().await;
    let names = COMPANY_KINDS.map(name_of_kind);
    assert!((0..10).all(|it| names[it] != COMPANY_KINDS[it]));
    let warning = "ATENÇÃO: o nome acaba como o de uma sociedade";
    let odd = ANSWERS.replace("Exemplo\n", "Exemplo, Lda.\n");
    let odd = odd.replace("\n2\nRita", "\n0\n11\nlda\n1\nRita");
    let (result, said) = desk
        .run(Name::CreateCompany, &[], &odd.replace("sim", "não"))
        .await;
    assert!(result.unwrap_err().contains("Nada foi feito."));
    assert!(said.contains(warning));
    assert_eq!(said.matches("escreva um número de 1 a 10").count(), 3);
    for name in names {
        assert!(said.contains(name), "{name}");
    }
    let (result, said) = desk.run(Name::CreateCompany, &[], ANSWERS).await;
    result.unwrap();
    assert!(said.contains("Tipo             Sociedade por quotas ou unipessoal (Lda.)"));
    assert!(!said.contains(warning));
    let kind: String = sqlx::query_scalar("select company_kind from companies")
        .fetch_one(&mut desk.postgres.connect(ADMIN).await)
        .await
        .unwrap();
    assert_eq!(kind, "limited_by_quotas");
}

/// Everything that has to be corrected comes at once, and what was in the file is never repeated.
#[tokio::test]
async fn a_file_has_all_the_answers() {
    let mut desk = Desk::new().await;
    let bad = r#"{"nif": "segredo", "name": "Loja 😀", "city": " ", "postal_code": "1000-001 Lisboa",
                  "time_zone": "Europe/Madrid", "kind": "lda", "administrator": {"user_code": "ã"}}"#;
    let long = "a".repeat(101);
    let long = format!(
        r#"{{"nif": "599999993", "name": "{long}", "address": "Rua Um", "city": "Porto",
            "postal_code": "4000-001", "time_zone": "Europe/Lisbon", "kind": "sole_trader",
            "administrator": {{"user_code": "rita", "name": "{long}"}}}}"#
    );
    let lines = FILE.replace("Empresa de Exemplo", "Empresa\\nde Exemplo");
    let lines = lines.replace("Rua Um", "Rua\\tUm");
    let lines = lines.replace("Lisboa\"", "Lis\u{200b}boa\"");
    let folder = Folder::new(&[
        ("bad.json", bad),
        ("long.json", &long),
        ("lines.json", &lines),
        ("other.json", r#"{"nif": "599999993", "segredo": 1}"#),
        ("broken.json", "{\n\"nif\": segredo"),
        ("company.json", FILE),
    ]);
    let file = |name: &str| folder.0.join(name).to_str().unwrap().to_string();
    let (result, _) = desk
        .run(
            Name::CreateCompany,
            &["--from", &file("bad.json"), "--yes"],
            "",
        )
        .await;
    let reason = result.unwrap_err();
    for wrong in [
        "o NIF: ",
        "o nome da empresa: tem caracteres que o PDF não sabe escrever: 😀",
        "a morada: falta",
        "a localidade: falta",
        "o código postal: ",
        "o fuso horário: ",
        "o tipo de empresa: tem de ser um destes: sole_trader, limited_by_quotas, ",
        "o código de utilizador: ",
        "o nome do administrador: falta",
    ] {
        assert!(reason.contains(wrong), "{wrong}");
    }
    assert!(!reason.contains("segredo"));
    // Each of them goes in one line of the paper, and what nobody sees doesn't go anywhere.
    let options = ["--from", &file("lines.json"), "--yes"];
    let (result, _) = desk.run(Name::CreateCompany, &options, "").await;
    let reason = result.unwrap_err();
    for wrong in ["o nome da empresa: ", "a morada: ", "a localidade: "] {
        let wrong = format!("{wrong}tem caracteres que não se podem usar");
        assert!(reason.contains(&wrong), "{reason}");
    }
    // Only the name of the company goes in an invoice.
    let options = ["--from", &file("long.json"), "--yes"];
    let (result, _) = desk.run(Name::CreateCompany, &options, "").await;
    let reason = result.unwrap_err();
    for wrong in [
        "o nome da empresa: é demasiado comprido para uma fatura",
        "o nome do administrador: tem até 100 caracteres",
    ] {
        assert!(reason.contains(wrong), "{wrong}");
    }
    for (name, place) in [
        ("other.json", "linha 1"),
        ("broken.json", "linha 2"),
        ("nowhere.json", "Não foi possível ler"),
    ] {
        let options = ["--from", &file(name), "--yes"];
        let (result, _) = desk.run(Name::CreateCompany, &options, "").await;
        let reason = result.unwrap_err();
        assert!(reason.contains(place), "{reason}");
        assert!(!reason.contains("segredo"));
    }
    assert_eq!(desk.companies().await, 0);
    let options = ["--from", &file("company.json"), "--yes"];
    let (result, said) = desk.run(Name::CreateCompany, &options, "").await;
    result.unwrap();
    desk.join(&code_in(&said), "rita").await.unwrap();
}

/// For whoever has no terminal. Nobody else reads it, and nothing is done if there is no place for it.
#[tokio::test]
async fn a_code_can_go_to_a_file() {
    let mut desk = Desk::new().await;
    let folder = Folder::new(&[("company.json", FILE), ("taken", "")]);
    let file = |name: &str| folder.0.join(name).to_str().unwrap().to_string();
    let from = file("company.json");
    let options = |code: &str| ["--from", &from, "--yes", "--code-file", code].map(str::to_string);
    for wrong in ["taken", "nowhere/code"] {
        let options = options(&file(wrong));
        let options = options.each_ref().map(String::as_str);
        let (result, _) = desk.run(Name::CreateCompany, &options, "").await;
        assert!(result.unwrap_err().ends_with("Nada foi feito."));
        assert_eq!(desk.companies().await, 0);
    }
    let right = options(&file("code"));
    let right = right.each_ref().map(String::as_str);
    let (result, said) = desk.run(Name::CreateCompany, &right, "").await;
    result.unwrap();
    let mode = fs::metadata(file("code")).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
    let kept = fs::read_to_string(file("code")).unwrap();
    assert!(!said.contains(kept.trim()));
    let code = OneTime::parse(&kept).unwrap();
    desk.join(&code, "rita").await.unwrap();
    // Without a code, there is no file.
    fs::remove_file(file("code")).unwrap();
    let (result, _) = desk.run(Name::CreateCompany, &right, "").await;
    assert!(already(result).contains("Já existe uma empresa com este NIF"));
    assert!(!Path::new(&file("code")).exists());
    let answers = "599999993\nRita\nrita\nsim\n";
    let options = ["--code-file", &file("code")];
    let (result, _) = desk.run(Name::InviteAdministrator, &options, answers).await;
    assert!(result.unwrap_err().contains("já foi usado"));
    assert!(!Path::new(&file("code")).exists());
}

/// A screen that goes away after this many texts, such as with `| head`.
struct Gone(usize);

impl Write for Gone {
    fn write(&mut self, text: &[u8]) -> io::Result<usize> {
        match self.0 {
            0 => Err(io::ErrorKind::BrokenPipe.into()),
            _ => Ok(text.len()),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        self.0 -= 1;
        Ok(())
    }
}

/// It was already done, and with `reset-access` the old password is gone too.
#[tokio::test]
async fn a_screen_that_is_gone_never_takes_the_code() {
    let mut desk = Desk::new().await;
    let folder = Folder::new(&[
        ("company.json", FILE),
        ("rita.json", r#"{"login": "rita"}"#),
        (
            "series.json",
            r#"{"company": "599999993", "kind": "FT", "code": "A"}"#,
        ),
    ]);
    let file = |name: &str| folder.0.join(name).to_str().unwrap().to_string();
    let (company, login, code) = (file("company.json"), file("rita.json"), file("code"));
    let create = ["--from", &company, "--yes", "--code-file", &code];
    let gone = &mut Gone(0);
    let result = desk.run_to(gone, Name::CreateCompany, &create, "").await;
    assert!(result.unwrap_err().ends_with("Nada foi feito."));
    assert_eq!(desk.companies().await, 0);
    assert!(!Path::new(&code).exists());

    // Only the summary comes out.
    let gone = &mut Gone(1);
    let result = desk.run_to(gone, Name::CreateCompany, &create, "").await;
    let reason = done_but(result);
    assert!(reason.starts_with("A empresa está criada."), "{reason}");
    assert!(reason.contains(&code) && !reason.contains("Nada foi feito"));
    let kept = fs::read_to_string(&code).unwrap();
    assert!(!reason.contains(kept.trim()));
    desk.join(&OneTime::parse(&kept).unwrap(), "rita")
        .await
        .unwrap();
    fs::remove_file(&code).unwrap();

    let reset = ["--from", &login, "--yes", "--code-file", &code];
    let gone = &mut Gone(2);
    let result = desk.run_to(gone, Name::ResetAccess, &reset, "").await;
    let reason = done_but(result);
    assert!(
        reason.starts_with("A palavra-passe anterior já não serve"),
        "{reason}"
    );
    let kept = OneTime::parse(&fs::read_to_string(&code).unwrap()).unwrap();
    let recovered = desk.access.recover(&kept, made_up("other")).await;
    recovered.unwrap();

    // Without a file there is no code, and it says how to have another one.
    let gone = &mut Gone(2);
    let result = desk.run_to(gone, Name::ResetAccess, &reset[..3], "").await;
    let reason = done_but(result);
    assert!(
        reason.contains("não foi possível mostrar o código"),
        "{reason}"
    );
    assert!(reason.ends_with("open-fatura reset-access"), "{reason}");
    let series = file("series.json");
    for (command, from, texts, done) in [
        (Name::CreateSeries, &series, 1, "A série está criada."),
        (Name::ExpirePassword, &login, 2, "Está feito."),
    ] {
        let options = ["--from", from, "--yes"];
        let result = desk.run_to(&mut Gone(texts), command, &options, "").await;
        assert!(done_but(result).starts_with(done), "{command:?}");
    }
}

/// What is written there can stay in a log for ever.
#[test]
fn a_code_is_only_shown_in_a_terminal() {
    let can_do = |command, options: &[&str], answers, is_screen| {
        let terminal = Terminal {
            input: &mut Cursor::new(""),
            output: &mut Vec::new(),
            answers,
            is_screen,
            origin: None,
            companies: None,
            keys: None,
            reports: ReportKeys::default(),
        };
        terminal.can_do(command, &Options::parse(command, options).unwrap())
    };
    let alone = ["--from", "a", "--yes"];
    let kept = ["--from", "a", "--yes", "--code-file", "b"];
    for command in [
        Name::CreateCompany,
        Name::InviteAdministrator,
        Name::ResetAccess,
    ] {
        assert!(can_do(command, &[], true, true).is_ok());
        let reason = can_do(command, &[], true, false).unwrap_err();
        assert!(reason.contains("--code-file"));
        let reason = can_do(command, &alone, false, false).unwrap_err();
        assert!(reason.contains("--code-file"));
        assert!(can_do(command, &kept, false, false).is_ok());
    }
    let command = Name::ExpirePassword;
    assert!(can_do(command, &alone, false, false).is_ok());
    let reason = can_do(command, &[], false, true).unwrap_err();
    assert!(reason.contains("--from"));
    let reason = can_do(command, &alone[..2], false, true).unwrap_err();
    assert!(reason.contains("--yes"));
    assert!(can_do(Name::ListCompanies, &[], false, false).is_ok());
    // Nothing else goes in the arguments, where everyone in the machine sees it.
    for (command, options) in [
        (Name::ExpirePassword, &["--code-file", "a"][..]),
        (Name::ListCompanies, &["--yes"]),
        (Name::DescribeStoppedCompany, &["--from", "a", "--yes"]),
        (Name::ListCompanies, &["--json", "--json"]),
        (Name::CreateCompany, &["--json"]),
        (Name::ResetAccess, &["rita"]),
        (Name::ResetAccess, &["--password", "a"]),
        (Name::ResetAccess, &["--from"]),
        (Name::ResetAccess, &["--yes", "--yes"]),
    ] {
        assert_eq!(Options::parse(command, options), None, "{options:?}");
    }
}

#[tokio::test]
async fn whoever_lost_the_access_gets_it_back() {
    let mut desk = Desk::new().await;
    let code = desk.create().await;
    desk.join(&code, "rita").await.unwrap();
    let session = desk.access.sign_in("rita", made_up("right")).await.unwrap();
    // It shows who it is first.
    let (result, said) = desk
        .run(Name::ResetAccess, &[], "ninguem\nRITA\nnão\n")
        .await;
    assert_eq!(result.unwrap_err(), "Nada foi feito.");
    assert!(said.contains("Corrija o nome de entrada: ninguém entra com esse nome."));
    assert!(said.contains("Rita, na empresa Empresa de Exemplo (NIF 599999993): administra"));
    assert!(desk.access.session(&session).await.is_ok());
    // Twice, because the first answer may have been lost.
    let mut codes = Vec::new();
    for _ in 0..2 {
        let (result, said) = desk.run(Name::ResetAccess, &[], "rita\nsim\n").await;
        result.unwrap();
        assert!(said.contains("24 horas"));
        codes.push(code_in(&said));
    }
    let ended = desk.access.session(&session).await;
    assert!(matches!(ended, Err(AccessError::SignedOut)));
    let old = desk.access.sign_in("rita", made_up("right")).await;
    assert!(matches!(old, Err(AccessError::WrongCredentials)));
    let lost = desk.access.recover(&codes[0], made_up("other")).await;
    assert!(matches!(lost, Err(AccessError::InvalidCode)));
    desk.access
        .recover(&codes[1], made_up("other"))
        .await
        .unwrap();
    let session = desk.access.sign_in("rita", made_up("other")).await.unwrap();

    let folder = Folder::new(&[
        ("rita.json", r#"{"login": "rita"}"#),
        ("nobody.json", r#"{"login": "ninguem"}"#),
    ]);
    let run = async |desk: &mut Desk, name: &str| {
        let path = folder.0.join(name);
        let options = ["--from", path.to_str().unwrap(), "--yes"];
        desk.run(Name::ExpirePassword, &options, "").await.0
    };
    assert!(
        run(&mut desk, "nobody.json")
            .await
            .unwrap_err()
            .contains("ninguém entra")
    );
    assert!(desk.access.session(&session).await.is_ok());
    run(&mut desk, "rita.json").await.unwrap();
    let ended = desk.access.session(&session).await;
    assert!(matches!(ended, Err(AccessError::SignedOut)));
    let session = desk.access.sign_in("rita", made_up("other")).await.unwrap();
    assert!(
        desk.access
            .session(&session)
            .await
            .unwrap()
            .must_change_password
    );
}

#[tokio::test]
async fn the_companies_and_what_stopped_them_can_be_seen() {
    let mut desk = Desk::new().await;
    let (_, said) = desk.run(Name::ListCompanies, &[], "").await;
    assert!(said.contains("Ainda não há empresas"));
    let code = desk.create().await;
    let (_, said) = desk.run(Name::ListCompanies, &[], "").await;
    assert!(said.contains("Ninguém entrou ainda"));
    desk.join(&code, "rita").await.unwrap();
    let mut admin = desk.postgres.connect(ADMIN).await;
    let company = list_companies(&mut desk.owner).await.unwrap()[0].company;
    let stop = format!(
        "insert into integrity_failures (company_id, problem) values ('{company}', 'FT A/1: changed');
         insert into integrity_failures (company_id, problem, report, closed_at)
             values ('{company}', 'FT A/0: changed', 'a report', now());
         update companies set name = E'Empresa\\x1b[2J'"
    );
    admin.execute(AssertSqlSafe(stop)).await.unwrap();
    let (result, said) = desk.run(Name::ListCompanies, &[], "").await;
    result.unwrap();
    assert!(said.contains("Rita (rita): administra, entra como rita"));
    assert!(said.contains(&company.to_string()));
    assert!(said.contains("PARADA desde 20"));
    assert!(
        said.contains("foi encontrada uma alteração em FT A/1."),
        "{said}"
    );
    assert!(said.contains("fale com quem produz o programa"));
    assert!(!said.contains("FT A/0") && !said.contains("changed"));
    // A name can't change what the terminal shows.
    assert!(!said.contains('\u{1b}'));
    let (result, said) = desk.run(Name::ListCompanies, &["--json"], "").await;
    result.unwrap();
    assert!(!said.contains('\u{1b}'));
    let mut listed: Value = serde_json::from_str(&said).unwrap();
    assert!(listed[0]["stopped"][0]["since"].take().is_string());
    assert_eq!(
        listed,
        json!([{
            "id": company, "nif": "599999993", "name": "Empresa\u{1b}[2J",
            "database": "open_fatura",
            "stopped": [{"since": null, "documents": ["FT A/1"]}],
            "restored": 0,
            "people": [{"user_code": "rita", "name": "Rita", "role": "admin", "login": "rita"}],
        }])
    );
}

/// Whoever makes the program has to say what happened, and has nothing but this.
#[tokio::test]
async fn a_stopped_company_is_described_in_a_file() {
    let mut desk = Desk::new().await;
    desk.create().await;
    let folder = Folder::new(&[("taken", "de outra pessoa"), ("bad.json", "{}")]);
    let file = |name: &str| folder.0.join(name).to_str().unwrap().to_string();
    let answers = |name: &str| format!("599999993\n{}\n", file(name));
    let describe = Name::DescribeStoppedCompany;
    let (result, _) = desk.run(describe, &[], &answers("report")).await;
    let reason = result.unwrap_err();
    assert!(reason.contains("Falta OPEN_FATURA_KEYS"), "{reason}");
    let signing = common::Signing::start(&desk.postgres);
    fs::create_dir(desk.keys()).unwrap();
    fs::copy(signing.keys().join("1.txt"), desk.keys().join("1.txt")).unwrap();
    let (result, _) = desk.run(describe, &[], &answers("report")).await;
    assert!(already(result).starts_with("Esta empresa não está parada"));
    assert!(!Path::new(&file("report")).exists());

    let mut admin = desk.postgres.connect(ADMIN).await;
    let company = list_companies(&mut desk.owner).await.unwrap()[0].company;
    let stop = format!(
        "insert into integrity_failures (company_id, problem) values
             ('{company}', 'FT A/1: its sheet isn''t the one that was issued'),
             ('{company}', 'FT A/1: Cliente de Exemplo');
         insert into series (company_id, kind, code, validation_code, training)
             values ('{company}', 'FT', 'A', 'FORMACAOFT1', true);
         insert into audit_log (company_id, action, details)
             select company_id, 'created a series', jsonb_build_object('series_id', id, 'kind', kind, 'code', code)
             from series where company_id = '{company}'"
    );
    admin.execute(AssertSqlSafe(stop)).await.unwrap();
    let (result, _) = desk.run(describe, &[], &answers("taken")).await;
    let reason = result.unwrap_err();
    assert!(reason.contains("Não foi possível criar") && reason.contains("para a descrição"));
    assert_eq!(
        fs::read_to_string(file("taken")).unwrap(),
        "de outra pessoa"
    );
    let (result, _) = desk.run(describe, &["--from", &file("bad.json")], "").await;
    let reason = result.unwrap_err();
    assert!(reason.contains("o ficheiro: falta") && reason.contains("a empresa: "));

    // Someone reads who can have it before there is anything to send, and again at the end.
    let (result, said) = desk.run(describe, &[], &answers("report")).await;
    assert_eq!(result, Ok(Ending::Done));
    let warning = "O NIF de quem trabalha em nome individual é um dado dessa pessoa";
    assert_eq!(said.matches(warning).count(), 2, "{said}");
    assert!(said.find(warning).unwrap() < said.find("A descrição está em").unwrap());
    assert_eq!(said.matches("nunca o ponha num issue").count(), 2);
    // It isn't what the law asks for, and the company is as it was.
    for told in [
        "A EMPRESA CONTINUA PARADA",
        "não é esse relato",
        "Portal das Finanças",
        "falta a AT confirmá-la",
    ] {
        assert!(said.contains(told), "{said}");
    }
    assert!(!said.contains("uma versão mais nova"), "{said}");
    // The first one that was written by hand is told as what isn't known, and the document that it names isn't there.
    assert!(said.contains("Paragens por resolver: 2."), "{said}");
    assert!(!said.contains("Cliente de Exemplo"));
    let text = fs::read_to_string(file("report")).unwrap();
    assert!(!text.contains("Cliente de Exemplo") && !text.contains("Empresa de Exemplo"));
    let told: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(told["format"], 1);
    assert_eq!(
        (&told["nif"], &told["company"]),
        (&json!("599999993"), &json!(company))
    );
    let found: Vec<_> = told["open"]
        .as_array()
        .unwrap()
        .iter()
        .map(|it| &it["text"])
        .collect();
    assert_eq!(
        found,
        [
            &json!("FT A/1: its sheet isn't the one that was issued"),
            &Value::Null
        ]
    );
    let mode = fs::metadata(file("report")).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
    let failures: i64 = sqlx::query_scalar("select count(*) from integrity_failures")
        .fetch_one(&mut admin)
        .await
        .unwrap();
    assert_eq!(failures, 2);

    // Whoever has an older program hears it there, before sending anything.
    let newer =
        "insert into _sqlx_migrations (version, description, success, checksum, execution_time)
        values (9000, 'newer', true, '', 0)";
    admin.execute(newer).await.unwrap();
    let (result, said) = desk.run(describe, &[], &answers("newer")).await;
    assert_eq!(result, Ok(Ending::Done));
    let known = told["known_tables"].as_i64().unwrap();
    assert_eq!(told["tables"], known);
    let warning = format!("até à migração 9000, e esta só conhece até à {known}");
    assert!(said.contains(&warning), "{said}");

    // Whatever can't be read is only one part of it.
    assert!(!said.contains("não se conseguiu ler"), "{said}");
    let broken = "create function broken() returns boolean language plpgsql stable as $$
            begin raise exception 'broken' using errcode = 'XX001'; end $$;
        alter table restorations rename to before;
        create view restorations as select * from before where broken();
        grant select on restorations to open_fatura_checks";
    admin.execute(sqlx::raw_sql(broken)).await.unwrap();
    let (result, said) = desk.run(describe, &[], &answers("broken")).await;
    assert_eq!(result, Ok(Ending::Done));
    assert!(
        said.contains("Parte da base de dados não se conseguiu ler"),
        "{said}"
    );
    let told = fs::read_to_string(file("broken")).unwrap();
    assert!(told.contains("restorations"));
}

/// Nobody can tell, so it says what to do.
#[tokio::test]
async fn a_lost_connection_says_to_ask_again() {
    let mut desk = Desk::new().await;
    let mut admin = desk.postgres.connect(ADMIN).await;
    let lock = "begin; lock table audit_log in access exclusive mode";
    admin.execute(lock).await.unwrap();
    let cut = async {
        until_they_wait(&mut admin, 1).await;
        let cut = "select pg_terminate_backend(pid) from pg_stat_activity
            where usename = 'open_fatura_owner'";
        admin.execute(cut).await.unwrap();
        admin.execute("rollback").await.unwrap();
    };
    // With the answers in a file, so that it's lost while the company is being created.
    let file = desk.postgres.folder().join("company.json");
    let answers = r#"{"nif": "599999993", "name": "Empresa", "address": "Rua", "city": "Lisboa",
        "postal_code": "1000-001", "time_zone": "Europe/Lisbon", "kind": "sole_trader",
        "administrator": {"user_code": "rita", "name": "Rita"}}"#;
    fs::write(&file, answers).unwrap();
    let options = ["--from", file.to_str().unwrap(), "--yes"];
    let ((result, _), ()) = tokio::join!(desk.run(Name::CreateCompany, &options, ""), cut);
    let reason = result.unwrap_err();
    assert!(reason.contains("não se sabe se ficou feito"), "{reason}");
    assert!(reason.contains("não cria outra"), "{reason}");
    desk.owner = desk.postgres.connect(OWNER).await;
    desk.create().await;
    assert_eq!(desk.companies().await, 1);
}

#[tokio::test]
async fn a_series_for_training_is_created() {
    let mut desk = Desk::new().await;
    desk.create().await;
    let answers = "000000000\n599999993\nFS\nft\nAT2026\n2026 A\n2026A\ntalvez\n\nsim\n";
    let (result, said) = desk.run(Name::CreateSeries, &[], answers).await;
    result.unwrap();
    for (why, times) in [
        ("Corrija a empresa: ", 1),
        ("Corrija o tipo: ", 1),
        ("Corrija o código da série: ", 2),
        ("Corrija a resposta: ", 1),
    ] {
        assert_eq!(said.matches(why).count(), times, "{why}");
    }
    assert!(said.contains("É uma série de FORMAÇÃO"));
    assert!(said.contains("Diferente dos que a empresa já tem"));
    assert!(said.contains("não se comunica à AT"));
    // Again, because the answer got lost, and with other letters.
    for code in ["2026A", "2026a"] {
        let again = format!("599999993\nFT\n{code}\n\nsim\n");
        let (result, _) = desk.run(Name::CreateSeries, &[], &again).await;
        assert!(already(result).contains("já tem, ou já teve, uma série FT"));
    }
    // Receipts, without asking about a scheme that they can't be in yet.
    let receipts = "599999993\nRG\nR\nsim\n";
    let (result, _) = desk.run(Name::CreateSeries, &[], receipts).await;
    result.unwrap();
    // The same code is for another type of document.
    let file = r#"{"company": "599999993", "kind": "NC", "code": "2026A", "cash_vat": true}"#;
    let folder = Folder::new(&[
        ("series.json", file),
        // Nobody has one from the AT before the certificate.
        (
            "given.json",
            r#"{"company": "599999993", "kind": "NC", "code": "B", "validation_code": "ABCD1234"}"#,
        ),
        ("bad.json", r#"{"company": "1", "kind": "XX"}"#),
        (
            "cash.json",
            r#"{"company": "599999993", "kind": "RG", "code": "C", "cash_vat": true}"#,
        ),
    ]);
    let run = async |desk: &mut Desk, name: &str| {
        let path = folder.0.join(name);
        let options = ["--from", path.to_str().unwrap(), "--yes"];
        desk.run(Name::CreateSeries, &options, "").await.0
    };
    run(&mut desk, "series.json").await.unwrap();
    let again = already(run(&mut desk, "series.json").await);
    assert!(again.contains("já tem, ou já teve, uma série NC 2026A"));
    let reason = run(&mut desk, "given.json").await.unwrap_err();
    assert!(reason.contains("não tem o que é preciso"), "{reason}");
    let reason = run(&mut desk, "cash.json").await.unwrap_err();
    assert!(reason.contains("ainda não há recibos nesse regime"));
    let reason = run(&mut desk, "bad.json").await.unwrap_err();
    for wrong in ["a empresa: ", "o tipo: ", "o código da série: "] {
        assert!(reason.contains(wrong), "{wrong}");
    }
    let mut admin = desk.postgres.connect(ADMIN).await;
    let series =
        "select string_agg(concat_ws(' ', kind, code, validation_code, cash_vat, training), ', '
        order by id) from series";
    let series: String = sqlx::query_scalar(series)
        .fetch_one(&mut admin)
        .await
        .unwrap();
    // Whatever comes after the kind is at random.
    let expected = [
        ("FT 2026A FORMACAOFT", " f t"),
        ("RG R FORMACAORG", " f t"),
        ("NC 2026A FORMACAONC", " t t"),
    ];
    let series: Vec<&str> = series.split(", ").collect();
    assert_eq!(series.len(), expected.len(), "{series:?}");
    for (series, (start, end)) in series.iter().zip(expected) {
        let code = series
            .strip_prefix(start)
            .and_then(|it| it.strip_suffix(end));
        assert!(code.is_some_and(|it| it.len() == 12), "{series}");
    }
    let logged = "select count(*) from audit_log where action = 'created a series'";
    let logged: i64 = sqlx::query_scalar(logged)
        .fetch_one(&mut admin)
        .await
        .unwrap();
    assert_eq!(logged, 3);
}

/// Without it, nobody would notice if its database disappeared.
#[tokio::test]
async fn a_new_company_is_written_down_outside_of_postgres() {
    let mut desk = Desk::new().await;
    let written = |desk: &Desk| crate::listed::read(&desk.list());
    // Before the questions, and before there is a company.
    fs::create_dir(desk.list()).unwrap();
    let (result, _) = desk.run(Name::CreateCompany, &[], ANSWERS).await;
    let reason = result.unwrap_err();
    assert!(
        reason.contains("OPEN_FATURA_COMPANIES") && reason.contains("Nada foi feito"),
        "{reason}"
    );
    fs::remove_dir(desk.list()).unwrap();
    assert_eq!(desk.databases().await.len(), 1);

    // Nobody confirms it, so there is nothing to write.
    let (result, _) = desk
        .run(Name::CreateCompany, &[], &ANSWERS.replace("sim", "não"))
        .await;
    assert!(result.is_err());
    assert!(written(&desk).unwrap().is_empty());
    let (result, said) = desk.run(Name::CreateCompany, &[], ANSWERS).await;
    assert_eq!(result.unwrap(), Ending::Done);
    let first = written(&desk).unwrap();
    assert!(first.len() == 1 && said.contains(&first.first().unwrap().to_string()));
    // Again is the same company.
    already(desk.run(Name::CreateCompany, &[], ANSWERS).await.0);
    assert_eq!(written(&desk).unwrap(), first);
    let (result, _) = desk.run(Name::CreateCompany, &[], &other(OTHER_NIF)).await;
    result.unwrap();
    assert!(written(&desk).unwrap().is_superset(&first));
    assert_eq!(written(&desk).unwrap().len(), 2);
}

/// The disk can fail after the company is there. The code can't be lost with it.
#[tokio::test]
async fn a_company_that_was_not_written_down_says_so() {
    /// Takes the file away as soon as there is a question.
    struct Taken<'a>(Cursor<&'a str>, PathBuf);
    impl io::Read for Taken<'_> {
        fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
            io::Read::read(&mut self.0, into)
        }
    }
    impl io::BufRead for Taken<'_> {
        fn fill_buf(&mut self) -> io::Result<&[u8]> {
            if self.1.is_file() {
                fs::remove_file(&self.1)?;
                fs::create_dir(&self.1)?;
            }
            self.0.fill_buf()
        }
        fn consume(&mut self, length: usize) {
            self.0.consume(length);
        }
    }
    let desk = Desk::new().await;
    let mut output = Vec::new();
    let mut terminal = Terminal {
        input: &mut Taken(Cursor::new(ANSWERS), desk.list()),
        output: &mut output,
        answers: true,
        is_screen: true,
        origin: None,
        companies: Some(desk.list()),
        keys: None,
        reports: ReportKeys::default(),
    };
    let options = Options::parse(Name::CreateCompany, &[]).unwrap();
    let result = terminal
        .run(Name::CreateCompany, &options, &desk.database())
        .await;
    let reason = done_but(result);
    let said = String::from_utf8(output).unwrap();
    let id = said.split("Identificador da empresa: ").nth(1).unwrap();
    let id = id.lines().next().unwrap();
    assert!(
        reason.contains("Acrescente-lhe esta linha") && reason.contains(id),
        "{reason}"
    );
    desk.join(&code_in(&said), "rita").await.unwrap();
}

/// One that is missing could have this NIF, and then neither would open when it comes back.
#[tokio::test]
async fn no_company_is_created_while_one_is_missing() {
    let mut desk = Desk::new().await;
    desk.create().await;
    let lost = Uuid::from_u128(7);
    crate::listed::add(&desk.list(), lost).unwrap();
    let (result, _) = desk.run(Name::CreateCompany, &[], &other(OTHER_NIF)).await;
    let reason = result.unwrap_err();
    assert!(
        reason.contains(&lost.to_string()) && reason.contains("Nada foi feito"),
        "{reason}"
    );
    assert_eq!(desk.databases().await.len(), 1);
    // Nobody takes the list for whole.
    let (result, said) = desk.run(Name::ListCompanies, &[], "").await;
    result.unwrap();
    assert!(
        said.contains(&lost.to_string()) && said.contains("599999993"),
        "{said}"
    );
    let (result, said) = desk.run(Name::ListCompanies, &["--json"], "").await;
    assert!(result.unwrap_err().contains(&lost.to_string()) && said.is_empty());
    // Half a line could be of one that is missing.
    fs::write(desk.list(), "0123").unwrap();
    let (result, _) = desk.run(Name::ListCompanies, &["--json"], "").await;
    assert!(result.unwrap_err().contains("linha 1"));
    let (result, said) = desk.run(Name::ListCompanies, &[], "").await;
    result.unwrap();
    assert!(
        said.contains("linha 1") && said.contains("599999993"),
        "{said}"
    );
    // An installation from before the file still sees its companies.
    fs::remove_file(desk.list()).unwrap();
    desk.run(Name::ListCompanies, &["--json"], "")
        .await
        .0
        .unwrap();
}

/// What whoever makes the program writes, from the description that the command gives.
async fn described(desk: &mut Desk, file: &str) -> Value {
    let answers = format!("599999993\n{file}\n");
    let (result, _) = desk.run(Name::DescribeStoppedCompany, &[], &answers).await;
    result.unwrap();
    let described: Value = serde_json::from_str(&fs::read_to_string(file).unwrap()).unwrap();
    let series = described["series"].as_array().unwrap().iter().map(|it| {
        json!({"id": it["id"], "last_number": it["last_number"], "last_signature": it["last_signature"]})
    });
    json!({
        "format": 1, "company": described["company"], "nif": described["nif"],
        "failures": [described["open"][0]["id"]], "series": series.collect::<Vec<_>>(), "restorations": 0,
        "program": described["program"], "cause": "mistake_of_the_program", "sent_as": "1-2026",
        "report_hash": "0".repeat(64),
    })
}

/// A stopped company, from the description of the program to the first series that comes after.
#[tokio::test]
async fn a_signed_report_opens_a_stopped_company() {
    let mut desk = Desk::new().await;
    desk.create().await;
    let folder = Folder::new(&[("other", "")]);
    let file = |name: &str| folder.0.join(name).to_str().unwrap().to_string();
    let signing = common::Signing::start(&desk.postgres);
    fs::create_dir(desk.keys()).unwrap();
    fs::copy(signing.keys().join("1.txt"), desk.keys().join("1.txt")).unwrap();
    let series = "599999993\nFT\nA\n\nsim\n";
    let (result, said) = desk.run(Name::CreateSeries, &[], series).await;
    assert_eq!(result, Ok(Ending::Done), "{said}");
    let mut admin = desk.postgres.connect(ADMIN).await;
    let stop = "insert into integrity_failures (company_id, problem)
        select id, 'FT A/1: its sheet isn''t the one that was issued' from companies";
    admin.execute(stop).await.unwrap();
    let statement = described(&mut desk, &file("description")).await;
    let signer = open_fatura_testes::ReportSigner::new().unwrap();
    let write = |name: &str, statements: &[&Value]| {
        let statements: Vec<_> = statements
            .iter()
            .map(|it| {
                let text = it.to_string();
                let signature = Base64::encode_string(&signer.sign(&text).unwrap());
                json!({"statement": text, "signature": signature})
            })
            .collect();
        let text = json!({"format": 1, "statements": statements}).to_string();
        fs::write(file(name), text).unwrap();
    };
    let mut other = statement.clone();
    other["company"] = json!(Uuid::now_v7());
    other["nif"] = json!(OTHER_NIF);
    let mut unknown = statement.clone();
    unknown["format"] = json!(2);
    let mut wrong = statement.clone();
    wrong["series"] = json!([]);
    write("report", &[&other, &statement]);
    write("other", &[&other]);
    write("unknown", &[&unknown]);
    write("wrong", &[&wrong]);
    let changed = fs::read_to_string(file("report")).unwrap();
    fs::write(file("changed"), changed.replace("1-2026", "9-2026")).unwrap();
    let answers = |name: &str| format!("599999993\n{}\nQuem instala\nsim\n", file(name));

    // The program has no key yet, and says it before any question.
    desk.reports = crate::producer::report_keys().unwrap();
    let (result, said) = desk.run(Name::ReopenCompany, &[], "").await;
    let reason = result.unwrap_err();
    assert!(reason.contains("ainda não aceita relatos"), "{reason}");
    assert!(said.is_empty(), "{said}");

    desk.reports = ReportKeys::made_up(&[&signer.public_key().unwrap()]).unwrap();
    for (name, expected) in [
        ("other", "não é desta empresa"),
        ("changed", "não está assinado por quem produz o programa"),
        ("unknown", "não sabe ler o relato"),
        ("wrong", "já não está como o relato diz"),
    ] {
        let (result, _) = desk.run(Name::ReopenCompany, &[], &answers(name)).await;
        let reason = result.unwrap_err();
        assert!(reason.contains(expected), "{reason}");
        assert!(reason.contains("Nada foi feito."), "{reason}");
    }
    // Someone changed the name of the series, which is one of the things that the check finds.
    let change = "set session_replication_role = replica; update series set code = 'Z'";
    admin.execute(sqlx::raw_sql(change)).await.unwrap();
    let (result, _) = desk.run(Name::ReopenCompany, &[], &answers("report")).await;
    let reason = result.unwrap_err();
    for told in [
        "Ainda há diferenças",
        "Corra outra vez open-fatura describe-stopped-company",
    ] {
        assert!(reason.contains(told), "{reason}");
    }
    let back = "update series set code = 'A'; set session_replication_role = origin";
    admin.execute(sqlx::raw_sql(back)).await.unwrap();
    let no = answers("report").replace("\nsim\n", "\nnão\n");
    let (result, _) = desk.run(Name::ReopenCompany, &[], &no).await;
    assert_eq!(result, Err("Nada foi feito.".into()));

    let (result, said) = desk.run(Name::ReopenCompany, &[], &answers("report")).await;
    assert_eq!(result, Ok(Ending::Done), "{said}");
    for told in [
        "Paragens por resolver: 1. O relato responde a 1.",
        "o programa enganou-se, e nenhum documento mudou",
        "Número do envio à AT: 1-2026",
        "FT A: último número 0",
        "já pode voltar a emitir, em séries novas",
        "open-fatura create-series",
        "com números novos, e que as faturas antigas continuam a valer",
    ] {
        assert!(said.contains(told), "{told} in {said}");
    }
    let (result, _) = desk.run(Name::ReopenCompany, &[], &answers("report")).await;
    assert!(already(result).contains("já está guardado"));
    // One about something that this company never had. It isn't stopped, so nobody says that it is.
    let mut strange = statement.clone();
    strange["failures"] = json!([Uuid::now_v7()]);
    write("strange", &[&strange]);
    let (result, said) = desk
        .run(Name::ReopenCompany, &[], &answers("strange"))
        .await;
    let reason = result.unwrap_err();
    assert!(reason.contains("A empresa não está parada"), "{reason}");
    assert!(!reason.contains("continua parada"), "{reason}");
    assert!(said.contains("Paragens por resolver: 0."), "{said}");
    assert!(!said.contains("que se encerram"), "{said}");
    let series = "599999993\nFT\nC\n\nsim\n";
    let (result, said) = desk.run(Name::CreateSeries, &[], series).await;
    assert_eq!(result, Ok(Ending::Done), "{said}");

    // The daily check finds something else while this one is being closed.
    admin.execute(stop).await.unwrap();
    write(
        "again",
        &[&described(&mut desk, &file("description again")).await],
    );
    let meanwhile = "create function meanwhile() returns trigger language plpgsql as $$ begin
            insert into integrity_failures (company_id, problem) values (new.company_id, 'FT A/1: it is there twice');
            return null; end $$;
        create trigger meanwhile after insert on failure_reports for each row execute function meanwhile()";
    admin.execute(sqlx::raw_sql(meanwhile)).await.unwrap();
    let (result, _) = desk.run(Name::ReopenCompany, &[], &answers("again")).await;
    let reason = done_but(result);
    assert!(reason.contains("CONTINUA PARADA"), "{reason}");
    assert!(reason.contains("encerraram-se estas séries"), "{reason}");
    assert!(!reason.contains("já pode voltar a emitir"), "{reason}");

    // Another report about the first ones, which are already closed. The company is stopped for something else.
    let mut more = statement.clone();
    more["sent_as"] = json!("2-2026");
    write("more", &[&more]);
    let (result, said) = desk.run(Name::ReopenCompany, &[], &answers("more")).await;
    let expected = "Paragens por resolver: 1. O relato não responde a nenhuma por resolver";
    assert!(said.contains(expected), "{said}");
    let reason = done_but(result);
    assert!(reason.contains("já estavam resolvidas"), "{reason}");
    assert!(reason.contains("CONTINUA PARADA"), "{reason}");
}

/// Whoever adds one has to have made it for this. None of the tests can be there.
#[test]
fn the_program_takes_no_report_yet() {
    assert!(crate::producer::report_keys().unwrap().is_empty());
    let made_up = open_fatura_testes::ReportSigner::new().unwrap();
    let made_up = made_up.public_key().unwrap();
    assert!(ReportKeys::new(&[&made_up]).is_err());
}
