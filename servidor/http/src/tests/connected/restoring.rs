// SPDX-License-Identifier: AGPL-3.0-or-later
//! Putting back a copy, as whoever runs the program does it: with the programs of Postgres, and then a command.

use super::*;
use crate::Database;
use crate::commands::{Command as Name, Ending, Options, Terminal};
use crate::companies::NoCompany;
use crate::services::Patience;
use common::OTHER_NIF;
use open_fatura_servidor::{AccessError, create_company};
use std::collections::BTreeSet;
use std::io::Cursor;
use std::path::{Path, PathBuf};

pub(super) struct Machine {
    pub(super) server: Connected,
    login: String,
    /// Someone with a password of their own, the first of the made-up ones.
    rita: String,
    /// The file with the companies that there should be.
    list: PathBuf,
}

const MAIN: &str = "open_fatura";

impl Machine {
    pub(super) async fn new() -> Self {
        let place = Arc::new(Place::new().await);
        let server = Connected::start_in(place, Limits::default(), Screens::default()).await;
        let mut machine = Self {
            login: format!("chefe-{}", server.company.id),
            list: server.place.postgres.folder().join("empresas"),
            rita: person(&server, "rita").await,
            server,
        };
        crate::listed::add(&machine.list, machine.server.company.id).unwrap();
        // As the migrations leave it: most tests let companies share the tables.
        let mut admin = machine.server.place.postgres.connect(ADMIN).await;
        let only = "drop index only_one_company; create unique index only_one_company on companies ((true))";
        admin.execute(only).await.unwrap();
        machine.issue().await;
        machine
    }

    async fn issue(&mut self) {
        Issuing::new(&self.server).await.issue().await;
    }

    fn postgres(&self, program: &str, arguments: &[&str]) {
        let folder = self.server.place.postgres.folder();
        let mut command = std::process::Command::new(program);
        command
            .args(["--host", folder.to_str().unwrap(), "--username", ADMIN])
            .args(arguments);
        let output = command.output().unwrap();
        let said = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{program}: {said}");
    }

    pub(super) fn copy(&self) -> PathBuf {
        let file = self.server.place.postgres.folder().join("copy");
        let to = file.to_str().unwrap();
        self.postgres("pg_dump", &["-Fc", "-f", to, MAIN]);
        file
    }

    pub(super) async fn admin(&self, sql: &str) {
        let mut admin = self
            .server
            .place
            .postgres
            .connect_to("postgres", ADMIN)
            .await;
        admin.execute(AssertSqlSafe(sql.to_string())).await.unwrap();
    }

    /// In another database, and with the broken one put aside.
    pub(super) async fn put_back(&self, file: &Path, name: &str) {
        self.admin(&format!("create database {name} owner {OWNER}"))
            .await;
        self.postgres("pg_restore", &["--dbname", name, file.to_str().unwrap()]);
    }

    /// Until nobody is in it.
    pub(super) async fn empty(&self, name: &str) {
        let away = format!(
            "select pg_terminate_backend(pid, 60000) from pg_stat_activity where datname = '{name}'"
        );
        self.admin(&away).await;
    }

    async fn put_aside(&self) {
        self.empty(MAIN).await;
        self.admin("alter database open_fatura rename to broken")
            .await;
    }

    async fn run(&self, options: &[&str], answers: &str) -> (Result<Ending, String>, String) {
        self.run_in(&self.server.place.outside.database, options, answers)
            .await
    }

    async fn run_in(
        &self,
        database: &Database,
        options: &[&str],
        answers: &str,
    ) -> (Result<Ending, String>, String) {
        let mut output = Vec::new();
        let options = Options::parse(Name::UseRestoredCopy, options).unwrap();
        let mut terminal = Terminal {
            input: &mut Cursor::new(answers),
            output: &mut output,
            answers: true,
            is_screen: true,
            origin: None,
            companies: Some(self.list.clone()),
            keys: Some(self.server.place.outside.keys.clone()),
            reports: open_fatura_servidor::ReportKeys::default(),
        };
        let result = terminal
            .run(Name::UseRestoredCopy, &options, database)
            .await;
        (result, String::from_utf8(output).unwrap())
    }

    fn answers(&self, name: &str) -> String {
        format!("{name}\n{}", self.rest())
    }

    /// The same, when the broken one is still in the server.
    fn answers_aside(&self, name: &str) -> String {
        format!("{name}\nsim\n{}", self.rest())
    }

    fn rest(&self) -> String {
        format!("não\n{}\nQuem gere\n599999993\n", self.login)
    }

    async fn ours(&self) -> Vec<String> {
        let mut admin = self
            .server
            .place
            .postgres
            .connect_to("postgres", ADMIN)
            .await;
        let names = "select datname::text from pg_database where datname like 'open%'";
        sqlx::query_scalar(names)
            .fetch_all(&mut admin)
            .await
            .unwrap()
    }
}

#[tokio::test]
async fn a_copy_is_used_with_new_series_and_a_new_password() {
    let mut machine = Machine::new().await;
    let file = machine.copy();
    machine.issue().await;
    machine.put_back(&file, "reposta").await;

    // The other one is still there.
    let (result, _) = machine.run(&[], &machine.answers("reposta")).await;
    assert!(result.unwrap_err().contains("também está em open_fatura"));
    machine.put_aside().await;
    // Nobody sees it before it's ready.
    assert!(machine.ours().await.is_empty());

    let (result, said) = machine.run(&[], &machine.answers_aside("reposta")).await;
    assert_eq!(result.unwrap(), Ending::Done, "{said}");
    for part in [
        "FT A: último número 1",
        "599999993",
        "Anule outra vez",
        "Reposições desta empresa: 1",
    ] {
        assert!(said.contains(part), "{part}: {said}");
    }
    let company = machine.server.company.id;
    assert_eq!(crate::listed::restored(&machine.list, company), Ok(1));
    let ours = machine.ours().await;
    assert!(
        ours.len() == 1 && ours[0].starts_with("open_fatura_"),
        "{ours:?}"
    );

    // It opens, the old password is gone, and the code gives another one.
    machine
        .server
        .companies
        .look(Patience::Little)
        .await
        .unwrap();
    let services = machine.server.companies.of(company).await.unwrap();
    let old = services
        .access
        .sign_in(&machine.rita, made_up("right"))
        .await;
    assert!(matches!(old, Err(AccessError::WrongCredentials)), "{old:?}");
    let code = said.split("voltar a entrar: ").nth(1).unwrap();
    let code = open_fatura_servidor::Code::parse(code.lines().next().unwrap()).unwrap();
    services
        .access
        .recover(&code, made_up("other"))
        .await
        .unwrap();
    let session = services
        .access
        .sign_in(&machine.login, made_up("other"))
        .await;
    session.unwrap();

    // Asking again only says what is left to do, and doesn't count.
    let (result, said) = machine.run(&[], &format!("{}\n", ours[0])).await;
    assert_eq!(result.unwrap(), Ending::Done);
    assert!(
        said.contains("reset-access") && said.contains("ADMINISTRADOR"),
        "{said}"
    );
    assert_eq!(crate::listed::restored(&machine.list, company), Ok(1));
}

/// Over the same database, with the program running. It closes, and says what to do.
#[tokio::test]
async fn a_company_does_not_open_from_a_copy_that_nobody_said() {
    let machine = Machine::new().await;
    let file = machine.copy();
    let company = machine.server.company.id;
    let companies = &machine.server.companies;
    companies.look(Patience::Little).await.unwrap();
    assert!(companies.of(company).await.is_ok());
    machine.postgres(
        "pg_restore",
        &["--clean", "--dbname", MAIN, file.to_str().unwrap()],
    );
    // Without anyone telling it: whoever left would come in with what the copy brought back.
    let mut browser = Browser::with(&machine.server, &machine.server.company.ana);
    let got = browser.ask(Request::GetCompany, Value::Null).await;
    got.refuses(Request::GetCompany, Code::SignedOut);
    let mut nobody = Browser::new(&machine.server);
    let body = json!({"login": machine.rita, "password": made_up("right")});
    let got = nobody.ask(Request::SignIn, body).await;
    got.refuses(Request::SignIn, Code::CompanyUnavailable);
    companies.look(Patience::Little).await.unwrap();
    assert_eq!(companies.of(company).await.err(), Some(NoCompany::Broken));

    // The file remembers more times than the copy.
    crate::listed::add_restored(&machine.list, company, 4).unwrap();
    let (result, said) = machine.run(&[], &machine.answers(MAIN)).await;
    assert_eq!(result.unwrap(), Ending::Done, "{said}");
    assert!(said.contains("Reposições desta empresa: 5"), "{said}");
    companies.look(Patience::Little).await.unwrap();
    assert!(companies.of(company).await.is_ok());
}

#[tokio::test]
async fn a_copy_is_not_used_when_something_is_wrong() {
    let machine = Machine::new().await;
    let file = machine.copy();
    machine.put_back(&file, "reposta").await;
    machine.put_aside().await;
    let nothing = |result: Result<Ending, String>, why: &str| {
        let reason = result.unwrap_err();
        assert!(
            reason.contains(why) && reason.contains("Nada foi feito"),
            "{reason}"
        );
    };
    let answers = machine.answers_aside("reposta");
    nothing(
        machine.run(&[], &machine.answers_aside("nenhuma")).await.0,
        "Não há nenhuma base",
    );
    let stopped = answers.replace("\nnão\n", "\nsim\n");
    nothing(machine.run(&[], &stopped).await.0, "parada");
    // Another company, or nobody who confirms.
    let (result, _) = machine
        .run(&[], &answers.replace("599999993", common::OTHER_NIF))
        .await;
    assert!(result.unwrap_err().contains("Nada foi feito"));

    // In a file, everything that is wrong comes at once.
    let from = machine.server.place.postgres.folder().join("answers.json");
    let path = from.to_str().unwrap();
    fs::write(
        &from,
        r#"{"database": "reposta", "nif": "1", "administrator": "x"}"#,
    )
    .unwrap();
    let (result, _) = machine.run(&["--from", path, "--yes"], "").await;
    let reason = result.unwrap_err();
    for part in [
        "o NIF",
        "o administrador",
        "quem está a fazer",
        "was_stopped",
    ] {
        assert!(reason.contains(part), "{part}: {reason}");
    }

    // Half of it is missing, as when `pg_restore` went on after an error.
    let mut admin = machine
        .server
        .place
        .postgres
        .connect_to("reposta", ADMIN)
        .await;
    let half = "set session_replication_role = replica; delete from document_lines";
    admin.execute(half).await.unwrap();
    drop(admin);
    let (result, _) = machine.run(&[], &answers).await;
    let reason = result.unwrap_err();
    assert!(
        reason.contains("não está inteira") && reason.contains("nenhuma série foi encerrada"),
        "{reason}"
    );
    // It isn't stopped for that. Another copy is all that is missing.
    let (result, _) = machine.run(&[], &answers).await;
    assert!(result.unwrap_err().contains("não está inteira"));
    assert!(machine.ours().await.is_empty());
    assert_eq!(
        crate::listed::restored(&machine.list, machine.server.company.id),
        Ok(0)
    );
}

/// It can stop after closing the series, and before the name.
#[tokio::test]
async fn asking_again_only_does_what_is_missing() {
    let machine = Machine::new().await;
    let file = machine.copy();
    machine.put_back(&file, "reposta").await;
    machine.put_aside().await;
    // Someone is connected to it, so it can't have another name.
    let held = machine
        .server
        .place
        .postgres
        .connect_to("reposta", ADMIN)
        .await;
    let (result, said) = machine.run(&[], &machine.answers_aside("reposta")).await;
    let Ok(Ending::DoneBut(reason)) = result else {
        panic!("{result:?}");
    };
    assert!(reason.contains("alguém ligado"), "{reason}");
    assert!(said.contains("Código para o administrador"), "{said}");
    assert!(machine.ours().await.is_empty());
    drop(held);
    let (result, _) = machine.run(&[], "reposta\n").await;
    assert_eq!(result.unwrap(), Ending::Done);
    assert_eq!(machine.ours().await.len(), 1);
    let company = machine.server.company.id;
    assert_eq!(crate::listed::restored(&machine.list, company), Ok(1));
}

/// At three in the morning, with two databases put aside, someone writes the name of the broken one.
#[tokio::test]
async fn the_database_from_before_is_not_a_copy() {
    let machine = Machine::new().await;
    let file = machine.copy();
    machine.put_back(&file, "reposta").await;
    machine.put_aside().await;
    let (result, said) = machine.run(&[], "broken\nnão\n").await;
    let Ok(Ending::AlreadyThere(reason)) = result else {
        panic!("{result:?} {said}");
    };
    assert!(reason.contains("não é uma cópia"), "{reason}");
    assert!(machine.ours().await.is_empty());

    // Once a copy took its place, it can't come back as if nothing had happened.
    let (result, said) = machine.run(&[], &machine.answers_aside("reposta")).await;
    assert_eq!(result.unwrap(), Ending::Done, "{said}");
    let ours = machine.ours().await.remove(0);
    machine
        .admin(&format!("alter database {ours} rename to aside"))
        .await;
    machine
        .admin("alter database broken rename to open_fatura")
        .await;
    let outside = Outside {
        companies: Some(machine.list.clone()),
        ..machine.server.place.outside.clone()
    };
    let refused = Companies::open(&outside, common::producer()).await;
    let reason = refused.err().unwrap();
    assert!(
        reason.contains("Foi mesmo esta a que se repôs?"),
        "{reason}"
    );
    // Whoever only follows the last thing that it says still has to want it.
    let (result, said) = machine.run(&[], &format!("{MAIN}\nnão\n")).await;
    assert!(matches!(result, Ok(Ending::AlreadyThere(_))), "{result:?}");
    assert!(said.contains("restored=1"), "{said}");
    // It counts as another copy, if that is the one to use.
    let answers = format!("{MAIN}\nsim\nsim\n{}", machine.rest());
    let (result, said) = machine.run(&[], &answers).await;
    assert_eq!(result.unwrap(), Ending::Done, "{said}");
    assert!(said.contains("Reposições desta empresa: 2"), "{said}");
    let companies = Companies::open(&outside, common::producer()).await.unwrap();
    assert!(companies.of(machine.server.company.id).await.is_ok());
}

/// Nothing shows an image of the whole disk, and whoever put it back still has to close the series.
#[tokio::test]
async fn whoever_knows_that_it_is_a_copy_can_say_it() {
    let machine = Machine::new().await;
    let answers = format!(
        "{MAIN}\nsim\nnão\n{}\nQuem gere\n599 999 993\n",
        machine.login
    );
    let (result, said) = machine.run(&[], &answers).await;
    assert_eq!(result.unwrap(), Ending::Done, "{said}");
    let mut owner = machine.server.place.postgres.connect(OWNER).await;
    let company = machine.server.company.id;
    let left = open_fatura_servidor::series_in_use(&mut owner, company).await;
    assert!(left.unwrap().is_empty());
}

/// `pg_restore` can leave out what comes last, which is what protects the documents.
#[tokio::test]
async fn a_copy_without_its_protections_is_not_used() {
    let machine = Machine::new().await;
    let file = machine.copy();
    let name = "reposta";
    machine
        .admin(&format!("create database {name} owner {OWNER}"))
        .await;
    let whole = file.clone();
    let file = file.to_str().unwrap();
    for section in ["pre-data", "data"] {
        let section = format!("--section={section}");
        machine.postgres("pg_restore", &[&section, "--dbname", name, file]);
    }
    machine.put_aside().await;
    let (result, _) = machine.run(&[], &machine.answers_aside(name)).await;
    let reason = result.unwrap_err();
    assert!(reason.contains("faltam proteções"), "{reason}");

    // Whole, but for a row that every database has.
    machine.put_back(&whole, "quase").await;
    let postgres = &machine.server.place.postgres;
    let mut admin = postgres.connect_to("quase", ADMIN).await;
    admin.execute("delete from made_up_salts").await.unwrap();
    let answers = format!("quase\nsim\nsim\n{}", machine.rest());
    let (result, _) = machine.run(&[], &answers).await;
    let reason = result.unwrap_err();
    assert!(reason.contains("as linhas que todas"), "{reason}");
    assert!(machine.ours().await.is_empty());
    // The empty database to compare with is gone.
    let postgres = &machine.server.place.postgres;
    let mut admin = postgres.connect_to("postgres", ADMIN).await;
    let left = "select count(*) from pg_database where datname like 'conferir%'";
    let left: i64 = sqlx::query_scalar(left)
        .fetch_one(&mut admin)
        .await
        .unwrap();
    assert_eq!(left, 0);
}

/// From before the database knew itself, and with one of our names. Whoever only wrote the name changed nothing.
#[tokio::test]
async fn a_good_company_is_not_closed_by_its_name() {
    let machine = Machine::new().await;
    let postgres = &machine.server.place.postgres;
    let mut admin = postgres.connect(ADMIN).await;
    let shape = "select string_agg(relname, ' ' order by relname) from pg_class
        where relnamespace = 'public'::regnamespace";
    let before = "drop function is_same_database cascade; drop table this_database cascade;
        drop table restorations; drop function start_access_again; drop function know_this_database;
        drop function keep_lower_timeline; drop function current_timeline; drop function has_first_rows;
        drop function refuse_in_a_copy cascade; alter table drafts drop column is_from_a_copy;
        drop function is_still_same_database;
        delete from _sqlx_migrations where description in ('restored copies', 'ask once')";
    admin.execute(before).await.unwrap();
    let was: String = sqlx::query_scalar(shape)
        .fetch_one(&mut admin)
        .await
        .unwrap();
    // Ctrl-D at the first question after its name.
    let (result, said) = machine.run(&[], &format!("{MAIN}\n")).await;
    assert!(result.unwrap_err().contains("Nada foi feito"));
    assert!(said.contains("open-fatura migrate"), "{said}");
    let is_there = "select to_regprocedure('is_same_database()') is null";
    let is_there: bool = sqlx::query_scalar(is_there)
        .fetch_one(&mut admin)
        .await
        .unwrap();
    assert!(is_there);
    let now: String = sqlx::query_scalar(shape)
        .fetch_one(&mut admin)
        .await
        .unwrap();
    assert_eq!(was, now);
    // It goes on working after the update that it needed.
    crate::services::update(&machine.server.place.outside.database)
        .await
        .unwrap();
    let is_same = "select is_same_database()";
    let is_same: bool = sqlx::query_scalar(is_same)
        .fetch_one(&mut admin)
        .await
        .unwrap();
    assert!(is_same);
}

/// A copy from the version before the first one that changed the table of the companies again, made with the programs of
/// Postgres, and in the place where someone puts it back.
async fn copy_of_an_older_version(machine: &Machine) -> String {
    let postgres = &machine.server.place.postgres;
    postgres
        .older_database("antiga", "0041_company_email.sql")
        .await;
    let mut owner = postgres.connect_to("antiga", OWNER).await;
    let created = create_company(&mut owner, OTHER_NIF, DETAILS, "chefe", "Chefe").await;
    let (company, code) = created.unwrap();
    let login = format!("chefe-{company}");
    let mut app = postgres.connect_to("antiga", APP).await;
    common::come_in(&mut app, &code, &login).await;
    for connection in [owner, app] {
        sqlx::Connection::close(connection).await.unwrap();
    }
    let file = postgres.folder().join("older");
    machine.postgres("pg_dump", &["-Fc", "-f", file.to_str().unwrap(), "antiga"]);
    machine.admin("drop database antiga").await;
    machine.put_back(&file, "reposta").await;
    format!("reposta\nnão\n{login}\nQuem gere\n{OTHER_NIF}\n")
}

/// The command looks at the company in one connection, and updates the tables in another. If the first one still held the
/// table of the companies, it would wait for itself forever.
#[tokio::test]
async fn a_copy_of_an_older_version_is_updated_and_used() {
    let machine = Machine::new().await;
    let answers = copy_of_an_older_version(&machine).await;
    let using = timeout(LONG, machine.run(&[], &answers));
    let (result, said) = using.await.expect("it waits for itself");
    assert_eq!(result.unwrap(), Ending::Done, "{said}");
}

#[tokio::test]
async fn whoever_forgot_a_connection_to_the_copy_finds_out() {
    let machine = Machine::new().await;
    let answers = copy_of_an_older_version(&machine).await;
    let postgres = &machine.server.place.postgres;
    let mut forgotten = postgres.connect_to("reposta", ADMIN).await;
    let looking = "begin; select count(*) from companies";
    forgotten.execute(looking).await.unwrap();
    let using = timeout(LONG, machine.run(&[], &answers));
    let (result, _) = using.await.expect("it waits for them forever");
    let reason = result.unwrap_err();
    for expected in [
        "Não se perdeu nada",
        "reposta",
        "pg_terminate_backend",
        "nenhuma série foi encerrada",
    ] {
        assert!(reason.contains(expected), "{reason}");
    }
    forgotten.execute("rollback").await.unwrap();
    sqlx::Connection::close(forgotten).await.unwrap();
    let (result, said) = machine.run(&[], &answers).await;
    assert_eq!(result.unwrap(), Ending::Done, "{said}");
}

/// The copy doesn't know the series that came after it, so it can't refuse their codes.
#[tokio::test]
async fn a_new_series_after_a_copy_asks_about_its_code() {
    let machine = Machine::new().await;
    let file = machine.copy();
    machine.put_back(&file, "reposta").await;
    machine.put_aside().await;
    let (result, said) = machine.run(&[], &machine.answers_aside("reposta")).await;
    assert_eq!(result.unwrap(), Ending::Done, "{said}");
    let from = machine.server.place.postgres.folder().join("series.json");
    let path = from.to_str().unwrap();
    let database = &machine.server.place.outside.database;
    let run = async |answers: &str| {
        fs::write(&from, answers).unwrap();
        let options = Options::parse(Name::CreateSeries, &["--from", path, "--yes"]).unwrap();
        let mut output = Vec::new();
        let mut terminal = Terminal {
            input: &mut Cursor::new(""),
            output: &mut output,
            answers: false,
            is_screen: false,
            origin: None,
            companies: None,
            keys: None,
            reports: open_fatura_servidor::ReportKeys::default(),
        };
        let result = terminal.run(Name::CreateSeries, &options, database).await;
        (result, String::from_utf8(output).unwrap())
    };
    let series = r#"{"company": "599999993", "kind": "FT", "code": "NOVA"}"#;
    assert!(run(series).await.0.unwrap_err().contains("never_used"));
    let series = series.replace('}', r#", "never_used": true}"#);
    let (result, said) = run(&series).await;
    assert_eq!(result.unwrap(), Ending::Done);
    assert!(said.contains("reposta de uma cópia"), "{said}");
}

/// Someone tries it out with another beginning of the name, and forgets that the file is the same.
#[tokio::test]
async fn trying_it_out_does_not_close_the_company() {
    let mut machine = Machine::new().await;
    let file = machine.copy();
    machine.put_back(&file, "reposta").await;
    let company = machine.server.company.id;
    let outside = Outside {
        companies: Some(machine.list.clone()),
        ..machine.server.place.outside.clone()
    };
    let companies = Companies::open(&outside, common::producer()).await.unwrap();
    let trial = outside.database.named("ensaio");
    let written = fs::read_to_string(&machine.list).unwrap();

    let answers = format!("reposta\nnão\n{}", machine.rest());
    let (result, said) = machine.run_in(&trial, &[], &answers).await;
    let reason = result.unwrap_err();
    assert!(
        said.contains("open_fatura também é desta empresa"),
        "{said}"
    );
    assert!(reason.contains("Nada foi feito"), "{reason}");
    assert_eq!(fs::read_to_string(&machine.list).unwrap(), written);
    // And without anyone to answer.
    let from = machine.server.place.postgres.folder().join("trial.json");
    let answers = json!({
        "database": "reposta", "nif": "599999993", "administrator": machine.login,
        "done_by": "Quem gere", "was_stopped": false,
    });
    fs::write(&from, answers.to_string()).unwrap();
    let options = ["--from", from.to_str().unwrap(), "--yes"];
    let (result, _) = machine.run_in(&trial, &options, "").await;
    assert!(result.unwrap_err().contains("put_aside"));
    companies.look(Patience::Little).await.unwrap();
    assert!(companies.of(company).await.is_ok());

    // Whoever says that the good one was put aside closes it, and it says what to do. Nothing changed in it.
    let answers = format!("reposta\nsim\n{}", machine.rest());
    let (result, said) = machine.run_in(&trial, &[], &answers).await;
    assert_eq!(result.unwrap(), Ending::Done, "{said}");
    companies.look(Patience::Little).await.unwrap();
    assert_eq!(companies.of(company).await.err(), Some(NoCompany::Broken));
    let reason = Companies::open(&outside, common::producer())
        .await
        .err()
        .unwrap();
    let line = format!("{company} restored=1");
    assert!(
        reason.contains(&line) && reason.contains("tire essa linha"),
        "{reason}"
    );
    fs::write(&machine.list, written).unwrap();
    companies.look(Patience::Little).await.unwrap();
    assert!(companies.of(company).await.is_ok());
    machine.issue().await;
}

/// The extension for searching belongs to the server, and a copy may have the one of another version, or none.
#[tokio::test]
async fn a_copy_can_come_with_another_extension() {
    let machine = Machine::new().await;
    let place = &machine.server.place;
    let database = &place.outside.database;
    machine.put_back(&machine.copy(), "reposta").await;
    let mut admin = place.postgres.connect_to("reposta", ADMIN).await;
    let more = "create extension if not exists fuzzystrmatch schema public;
        create function public.levenshtein(text) returns integer language sql return 1;
        alter extension fuzzystrmatch add function public.levenshtein(text)";
    admin.execute(more).await.unwrap();
    let copy = database.named("reposta");
    let found = crate::databases::differences(database, &copy).await;
    assert_eq!(found, Ok(BTreeSet::new()));
    admin.execute("drop extension fuzzystrmatch").await.unwrap();
    let found = crate::databases::differences(database, &copy).await;
    assert_eq!(found, Ok(BTreeSet::new()));
    // Nobody can be connected to it.
    sqlx::Connection::close(admin).await.unwrap();
    machine.put_aside().await;
    let (result, said) = machine.run(&[], &machine.answers_aside("reposta")).await;
    assert_eq!(result.unwrap(), Ending::Done, "{said}");
}

/// A company would be closed for nothing if a good copy looked wrong. Whoever makes a migration finds out here.
#[tokio::test]
async fn a_good_copy_has_no_differences() {
    let machine = Machine::new().await;
    let place = &machine.server.place;
    let database = &place.outside.database;
    let compare = async |file: &Path, name: &str| {
        machine.put_back(file, name).await;
        crate::databases::differences(database, &database.named(name)).await
    };
    let found = compare(&machine.copy(), "igual").await.unwrap();
    assert!(
        found.is_empty(),
        "after pg_dump and pg_restore, Postgres writes these in another way: {found:?}. Make them again in the new \
         migration, or leave out of `SHAPE` what only looks different."
    );

    // A function from before this column doesn't have it in what it wrote, and the one of the copy does.
    let mut admin = place.postgres.connect(ADMIN).await;
    let column = "alter table documents add column one_more integer";
    admin.execute(column).await.unwrap();
    let text = "select pg_get_functiondef('has_later_notes(uuid)'::regprocedure)";
    let old: String = sqlx::query_scalar(text)
        .fetch_one(&mut admin)
        .await
        .unwrap();
    let found = compare(&machine.copy(), "coluna").await.unwrap();
    let mut copied = place.postgres.connect_to("coluna", ADMIN).await;
    let new: String = sqlx::query_scalar(text)
        .fetch_one(&mut copied)
        .await
        .unwrap();
    assert!(!old.contains("one_more") && new.contains("one_more"));
    assert!(found.is_empty(), "{found:?}");
    let still: String = sqlx::query_scalar(text)
        .fetch_one(&mut admin)
        .await
        .unwrap();
    assert_eq!(still, old);

    // What it does still counts, and whose it is.
    let other = new.replace("n.id <> d.id", "n.id = d.id");
    assert_ne!(other, new);
    let change = |sql: &str| AssertSqlSafe(sql.to_string());
    copied.execute(change(&other)).await.unwrap();
    let database_of = database.named("coluna");
    let found = crate::databases::differences(database, &database_of).await;
    assert_eq!(
        Vec::from_iter(found.unwrap()),
        ["a função public.has_later_notes(uuid)"]
    );
    copied.execute(change(&new)).await.unwrap();
    for sql in [
        "alter function has_later_notes(uuid) security definer",
        "alter function has_later_notes(uuid) owner to postgres",
        "grant execute on function has_later_notes(uuid) to open_fatura_checks",
    ] {
        copied.execute(sql).await.unwrap();
        let found = crate::databases::differences(database, &database_of).await;
        assert_eq!(found.unwrap().len(), 1, "{sql}");
        let back = "alter function has_later_notes(uuid) security invoker;
            alter function has_later_notes(uuid) owner to open_fatura_owner;
            revoke execute on function has_later_notes(uuid) from open_fatura_checks";
        copied.execute(back).await.unwrap();
    }
}

/// Two databases are compared by what is in `public`, whatever other schemas there are.
#[tokio::test]
async fn only_public_counts() {
    let machine = Machine::new().await;
    let place = &machine.server.place;
    let database = &place.outside.database;
    machine.put_back(&machine.copy(), "outra").await;
    let mut admin = place.postgres.connect_to("outra", ADMIN).await;
    let other = "create schema open_fatura_owner;
        create function open_fatura_owner.concat_ws(text, name, \"char\", boolean, boolean, text) returns text
            language sql return pg_catalog.concat_ws($1, $2, $3, true, true, $6);
        grant usage on schema open_fatura_owner to public;
        alter table documents disable row level security";
    admin.execute(other).await.unwrap();
    let found = crate::databases::differences(database, &database.named("outra")).await;
    let expected = ["a tabela documents", "o esquema open_fatura_owner"];
    assert_eq!(Vec::from_iter(found.unwrap()), expected);
    // Someone else's tables, such as the ones that watch the server.
    let theirs = "drop schema open_fatura_owner cascade; alter table documents enable row level security;
        create schema monitor; create table monitor.days (day date primary key) partition by range (day);
        create table monitor.today partition of monitor.days default";
    admin.execute(theirs).await.unwrap();
    let found = crate::databases::differences(database, &database.named("outra")).await;
    assert_eq!(found, Ok(BTreeSet::new()));
    let more = "create aggregate newest(text) (sfunc = textcat, stype = text);
        create operator === (leftarg = uuid, rightarg = uuid, function = uuid_eq);
        create rule quiet as on update to series do instead nothing;
        create schema more; create table more.series () inherits (public.series);
        alter table deleted_drafts set unlogged";
    admin.execute(more).await.unwrap();
    let found = crate::databases::differences(database, &database.named("outra")).await;
    let expected = [
        "a função public.newest(text)",
        "a regra quiet de series",
        "a tabela deleted_drafts",
        "a tabela public.series, com as linhas de more.series",
        "o operador public.===(uuid,uuid)",
    ];
    assert_eq!(Vec::from_iter(found.unwrap()), expected);
    for account in [OWNER, common::APP, common::CHECKS] {
        let place = database.named("outra");
        let mut connection = crate::services::connect(&place, account, Patience::Little)
            .await
            .unwrap();
        let path: String = sqlx::query_scalar("show search_path")
            .fetch_one(&mut connection)
            .await
            .unwrap();
        assert_eq!(path.replace(' ', ""), "public,pg_temp");
        connection
            .execute("create temporary table documents (id integer)")
            .await
            .unwrap();
        let first = "select 'documents'::regclass = 'public.documents'::regclass";
        let is_ours: bool = sqlx::query_scalar(first)
            .fetch_one(&mut connection)
            .await
            .unwrap();
        assert!(is_ours);
    }
}
