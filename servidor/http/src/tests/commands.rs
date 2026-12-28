// SPDX-License-Identifier: AGPL-3.0-or-later
//! The commands of whoever installs the program, as someone who types the answers.

use super::common::made_up::made_up;
use super::common::{ADMIN, APP, OWNER};
use super::*;
use crate::commands::{Command as Name, Ending, Options, Terminal};
use open_fatura_servidor::{Access, AccessError, Code as OneTime, SessionLimits, list_companies};
use sqlx::postgres::PgConnection;
use sqlx::{AssertSqlSafe, Executor};
use std::io::{self, Cursor, Write};
use std::path::Path;

/// Each one with its own Postgres, because these see every company.
struct Desk {
    postgres: common::Server,
    owner: PgConnection,
    access: Access,
}

impl Desk {
    async fn new() -> Self {
        let postgres = common::Server::new().await;
        let pool = postgres.pool(APP).await;
        Self {
            owner: postgres.connect(OWNER).await,
            access: Access::new(pool, SessionLimits::default()).await.unwrap(),
            postgres,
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
        };
        terminal.run(command, &options, &mut self.owner).await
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
    "599999993\nEmpresa de Exemplo\nRua Um\n1000-001\nLisboa\n\nRita\nrita\nsim\n";

const FILE: &str = r#"{
    "nif": "599999993", "name": "Empresa de Exemplo", "address": "Rua Um", "city": "Lisboa",
    "postal_code": "1000-001", "time_zone": "Europe/Lisbon",
    "administrator": {"user_code": "rita", "name": "Rita"}
}"#;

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
                   1000-001\nLisboa\n4\n3\n\nRita\nrita silva\nrita\nsim\n";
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

/// Whoever writes a script can tell this from a company that was already created.
#[tokio::test]
async fn another_company_needs_another_database() {
    let mut desk = Desk::new().await;
    desk.create().await;
    let file = desk.postgres.folder().join("other.json");
    let other = |nif: &str| {
        format!(
            r#"{{"nif": "{nif}", "name": "Outra", "address": "Rua", "city": "Lisboa", "postal_code": "1000-001",
                "time_zone": "Europe/Lisbon", "administrator": {{"user_code": "rui", "name": "Rui"}}}}"#
        )
    };
    let options = ["--from", file.to_str().unwrap(), "--yes"];
    std::fs::write(&file, other("599999985")).unwrap();
    let (result, _) = desk.run(Name::CreateCompany, &options, "").await;
    let reason = result.unwrap_err();
    assert!(reason.contains("OPEN_FATURA_DATABASE"), "{reason}");
    assert!(reason.contains("599999993"), "{reason}");
    assert!(reason.contains("Nada foi feito"), "{reason}");
    std::fs::write(&file, other("599999993")).unwrap();
    let (result, _) = desk.run(Name::CreateCompany, &options, "").await;
    assert!(already(result).contains("invite-administrator"));
    assert_eq!(desk.companies().await, 1);
}

/// The answer to the first one got lost.
#[tokio::test]
async fn asking_again_creates_no_other_company() {
    let mut desk = Desk::new().await;
    let lost = desk.create().await;
    let (result, said) = desk.run(Name::CreateCompany, &[], ANSWERS).await;
    let reason = already(result);
    assert!(reason.contains("já tem uma empresa"));
    // Nobody answers the questions for nothing.
    assert_eq!(said, "");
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

/// Everything that has to be corrected comes at once, and what was in the file is never repeated.
#[tokio::test]
async fn a_file_has_all_the_answers() {
    let mut desk = Desk::new().await;
    let bad = r#"{"nif": "segredo", "name": "Loja 😀", "city": " ", "postal_code": "1000-001 Lisboa",
                  "time_zone": "Europe/Madrid", "administrator": {"user_code": "ã"}}"#;
    let long = "a".repeat(101);
    let long = format!(
        r#"{{"nif": "599999993", "name": "{long}", "address": "Rua Um", "city": "Porto",
            "postal_code": "4000-001", "time_zone": "Europe/Lisbon",
            "administrator": {{"user_code": "rita", "name": "{long}"}}}}"#
    );
    let folder = Folder::new(&[
        ("bad.json", bad),
        ("long.json", &long),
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
        "o código de utilizador: ",
        "o nome do administrador: falta",
    ] {
        assert!(reason.contains(wrong), "{wrong}");
    }
    assert!(!reason.contains("segredo"));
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
    assert!(already(result).contains("já tem uma empresa"));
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
    assert!(reason.starts_with("O acesso está reposto"), "{reason}");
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
            "stopped": [{"since": null, "documents": ["FT A/1"]}],
            "people": [{"user_code": "rita", "name": "Rita", "role": "admin", "login": "rita"}],
        }])
    );
}

/// Nobody can tell, so it says what to do.
#[tokio::test]
async fn a_lost_connection_says_to_ask_again() {
    let mut desk = Desk::new().await;
    let mut admin = desk.postgres.connect(ADMIN).await;
    let lock = "begin; lock table companies in access exclusive mode";
    admin.execute(lock).await.unwrap();
    let cut = async {
        sleep(5 * SHORT).await;
        let cut = "select pg_terminate_backend(pid) from pg_stat_activity
            where usename = 'open_fatura_owner'";
        admin.execute(cut).await.unwrap();
        admin.execute("rollback").await.unwrap();
    };
    // With the answers in a file, so that it's lost while the company is being created.
    let file = desk.postgres.folder().join("company.json");
    let answers = r#"{"nif": "599999993", "name": "Empresa", "address": "Rua", "city": "Lisboa",
        "postal_code": "1000-001", "time_zone": "Europe/Lisbon",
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
    assert_eq!(
        series,
        "FT 2026A FORMACAOFT1 f t, RG R FORMACAORG2 f t, NC 2026A FORMACAONC3 t t"
    );
    let logged = "select count(*) from audit_log where action = 'created a series'";
    let logged: i64 = sqlx::query_scalar(logged)
        .fetch_one(&mut admin)
        .await
        .unwrap();
    assert_eq!(logged, 3);
}
