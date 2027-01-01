// SPDX-License-Identifier: AGPL-3.0-or-later
//! What whoever installs the program does in a terminal. It reads and writes in Portuguese, as `start`
//! refuses. No password is ever asked for or shown, and a code is only shown in a terminal: anywhere else
//! it could stay in a log.

use crate::config::{Around, Database, Origin};
use crate::databases::{self, Alone, Installation};
use crate::listed;
use crate::producer;
use crate::services::{COMMON, has_copy, owner, owner_of_any, refused_owner};
use open_fatura_servidor::{
    AccessError, COMPANY_KINDS, Code, CompanyDetails, CompanyPeople, Created, Failure,
    FieldProblem, NewSeries, Person, ProblemCode, ReportKeys, Role, SERIES_KINDS, SeriesError,
    check_administrator, check_company, check_kind, check_series, create_company_once,
    create_series, expire_password, invite_administrator, is_hidden, is_likely_company,
    is_odd_kind, open_failures, reset_access, restorations,
};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use sqlx::postgres::PgConnection;
use std::collections::BTreeSet;
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, IsTerminal, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use uuid::Uuid;

mod describe;
mod reopen;
mod restore;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    CreateCompany,
    InviteAdministrator,
    CreateSeries,
    ResetAccess,
    ExpirePassword,
    UseRestoredCopy,
    ListCompanies,
    DescribeStoppedCompany,
    ReopenCompany,
}

impl Command {
    pub fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "create-company" => Self::CreateCompany,
            "invite-administrator" => Self::InviteAdministrator,
            "create-series" => Self::CreateSeries,
            "reset-access" => Self::ResetAccess,
            "expire-password" => Self::ExpirePassword,
            "use-restored-copy" => Self::UseRestoredCopy,
            "list-companies" => Self::ListCompanies,
            "describe-stopped-company" => Self::DescribeStoppedCompany,
            "reopen-company" => Self::ReopenCompany,
            _ => return None,
        })
    }

    fn gives_a_code(self) -> bool {
        match self {
            Self::CreateCompany
            | Self::InviteAdministrator
            | Self::ResetAccess
            | Self::UseRestoredCopy => true,
            Self::CreateSeries
            | Self::ExpirePassword
            | Self::ListCompanies
            | Self::DescribeStoppedCompany
            | Self::ReopenCompany => false,
        }
    }

    /// Nobody has to confirm it.
    fn only_reads(self) -> bool {
        matches!(self, Self::ListCompanies | Self::DescribeStoppedCompany)
    }
}

/// What comes after the name of the command. Whoever writes a script uses these, and everyone else answers
/// the questions.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Options {
    /// The answers, in JSON. They never come in the arguments, which everyone in the machine can see.
    from: Option<PathBuf>,
    /// Nobody will confirm it.
    yes: bool,
    /// Where to leave the code, instead of showing it.
    code_file: Option<PathBuf>,
    /// The list, for a program to read.
    json: bool,
}

/// How a command ends, if nothing failed.
#[derive(Debug, PartialEq, Eq)]
pub enum Ending {
    Done,
    /// What was asked for is already there, and nothing was done. With what to say.
    AlreadyThere(String),
    /// It was done, and then the screen or the file for the code failed. With what to say. Whoever asks again as
    /// if it had failed would undo it, such as with another code.
    DoneBut(String),
    /// This version would stop some company. With what to say.
    DoNotInstall(String),
}

impl Options {
    fn place_for_the_code(&self) -> Option<Result<Kept<'_>, String>> {
        let path = self.code_file.as_deref()?;
        Some(Kept::new(path, FOR_THE_CODE))
    }

    /// `None` if the command doesn't take them, or doesn't exist.
    pub fn parse(command: Command, arguments: &[&str]) -> Option<Self> {
        let mut options = Self::default();
        let mut arguments = arguments.iter();
        while let Some(name) = arguments.next() {
            match *name {
                "--json" if command == Command::ListCompanies && !options.json => {
                    options.json = true;
                }
                // It only shows what there is, so it takes nothing else.
                _ if command == Command::ListCompanies => return None,
                "--from" if options.from.is_none() => options.from = Some(arguments.next()?.into()),
                "--code-file" if options.code_file.is_none() && command.gives_a_code() => {
                    options.code_file = Some(arguments.next()?.into());
                }
                "--yes" if !options.yes && !command.only_reads() => options.yes = true,
                _ => return None,
            }
        }
        Some(options)
    }
}

/// Who is there.
pub(crate) struct Terminal<'a> {
    pub input: &'a mut dyn BufRead,
    pub output: &'a mut dyn Write,
    /// Someone can answer.
    pub answers: bool,
    /// What is written goes to a screen, and not to a file or a log.
    pub is_screen: bool,
    /// Where people open the program, if this computer knows it.
    pub origin: Option<Origin>,
    /// The file that says which companies there should be.
    pub companies: Option<PathBuf>,
    /// The folder with the public keys.
    pub keys: Option<PathBuf>,
    /// The ones of whoever makes the program, for the reports.
    pub reports: ReportKeys,
}

const NOTHING_DONE: &str = "Nada foi feito.";

pub(crate) async fn run(
    command: Command,
    options: Options,
    database: Database,
    around: Around,
) -> Result<Ending, String> {
    let (input, output) = (io::stdin(), io::stdout());
    let (answers, is_screen) = (input.is_terminal(), output.is_terminal());
    let mut terminal = Terminal {
        input: &mut input.lock(),
        output: &mut output.lock(),
        answers,
        is_screen,
        origin: around.origin,
        companies: around.companies,
        keys: around.keys,
        reports: producer::report_keys()?,
    };
    terminal.can_do(command, &options)?;
    // Before any question. Without a connection, the command says why better than this.
    if !command.only_reads()
        && let Ok(mut owner) = owner_of_any(&database.named(COMMON)).await
    {
        let copy = has_copy(&mut owner).await;
        copy.map_err(|why| format!("{why} {NOTHING_DONE}"))?;
    }
    terminal.run(command, &options, &database).await
}

/// The answers for `create-company`. Without one of them, it says so together with the rest.
#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct NewCompany {
    nif: String,
    name: String,
    address: String,
    city: String,
    postal_code: String,
    time_zone: String,
    /// As in `CompanyKind`, in the contract.
    kind: String,
    administrator: Administrator,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Administrator {
    user_code: String,
    name: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct NewAdministrator {
    /// The NIF, or the identifier if there is more than one company with it.
    company: String,
    administrator: Administrator,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Login {
    login: String,
    /// As in [`NewAdministrator`]. Only needed if this name is in more than one.
    company: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct SeriesAnswers {
    /// As in [`NewAdministrator`].
    company: String,
    kind: String,
    code: String,
    cash_vat: bool,
    /// Only in a company that was put back from a copy: nobody ever used the code, not even after the copy was made.
    never_used: bool,
}

impl SeriesAnswers {
    fn series(&self) -> NewSeries<'_> {
        NewSeries {
            kind: &self.kind,
            code: &self.code,
            // No series is communicated to the AT before the certificate, not even for training
            // (docs/duvidas-at.md, 6.2). Until then, nobody can have a code from it.
            validation_code: None,
            cash_vat: self.cash_vat,
            recovers_year: None,
        }
    }

    fn problems(&self) -> Vec<String> {
        let problems = check_series(self.series());
        let explain = |problem: &FieldProblem| match problem.field {
            Some("kind") => "o tipo: tem de ser FT, NC, ND ou RG",
            Some("code") => {
                "o código da série: tem até 35 letras sem acentos ou algarismos, que se podem separar com \
                 . _ ou -, e não começa por AT"
            }
            _ => {
                "o IVA de caixa: ainda não há recibos nesse regime, por isso uma série RG não pode ser dele"
            }
        };
        problems.iter().map(|it| explain(it).to_string()).collect()
    }
}

impl NewCompany {
    fn details(&self) -> CompanyDetails<'_> {
        CompanyDetails {
            name: &self.name,
            address: &self.address,
            city: &self.city,
            postal_code: &self.postal_code,
            time_zone: &self.time_zone,
        }
    }

    fn problems(&self) -> Vec<String> {
        let company = check_company(&self.nif, self.details());
        let company = company.into_iter().chain(check_kind(&self.kind));
        let mut problems: Vec<_> = company.map(|it| explain(&it, false)).collect();
        problems.extend(self.administrator.problems());
        problems
    }
}

impl Administrator {
    fn problems(&self) -> Vec<String> {
        let problems = check_administrator(&self.user_code, &self.name);
        problems.iter().map(|it| explain(it, true)).collect()
    }
}

/// For whoever answers in the terminal.
pub(crate) fn name_of_kind(kind: &str) -> &str {
    match kind {
        "sole_trader" => "Em nome individual, sem sociedade",
        "limited_by_quotas" => "Sociedade por quotas ou unipessoal (Lda.)",
        "limited_by_shares" => "Sociedade anónima (S.A.)",
        "general_partnership" => "Sociedade em nome coletivo",
        "limited_partnership" => "Sociedade em comandita simples",
        "partnership_by_shares" => "Sociedade em comandita por ações",
        "individual_establishment" => "Estabelecimento individual de responsabilidade limitada",
        "cooperative" => "Cooperativa",
        "foreign_branch" => "Sucursal de uma empresa estrangeira",
        "other_entity" => "Outra entidade, como uma associação",
        kind => kind,
    }
}

/// A field, and what is wrong with it.
fn explain(problem: &FieldProblem, of_administrator: bool) -> String {
    let field = problem.field.unwrap_or_default();
    let name = match (field, of_administrator) {
        ("nif", _) => "o NIF",
        ("name", false) => "o nome da empresa",
        ("name", true) => "o nome do administrador",
        ("address", _) => "a morada",
        ("city", _) => "a localidade",
        ("postal_code", _) => "o código postal",
        ("time_zone", _) => "o fuso horário",
        ("kind", _) => "o tipo de empresa",
        ("user_code", _) => "o código de utilizador",
        _ => field,
    };
    let why = match (field, problem.code) {
        (_, ProblemCode::Required) => "falta".into(),
        ("nif", _) => "tem nove algarismos e não começa por zero".into(),
        ("time_zone", _) => "tem de ser Europe/Lisbon, Atlantic/Madeira ou Atlantic/Azores".into(),
        ("kind", _) => format!("tem de ser um destes: {}", COMPANY_KINDS.join(", ")),
        ("postal_code", ProblemCode::TooLong) => "tem até 8 caracteres, como 1000-001".into(),
        ("user_code", _) => {
            "tem entre 1 e 30 letras sem acentos, algarismos ou ._@-, sem espaços".into()
        }
        // No invoice has it.
        ("name", ProblemCode::TooLong) if of_administrator => "tem até 100 caracteres".into(),
        (_, ProblemCode::TooLong) => "é demasiado comprido para uma fatura".into(),
        (_, ProblemCode::CannotPrint) => format!(
            "tem caracteres que o PDF não sabe escrever: {}",
            clean(problem.value.as_deref().unwrap_or_default())
        ),
        _ => "tem caracteres que não se podem usar".into(),
    };
    format!("{name}: {why}")
}

/// Names come from people, and some characters would change what the terminal shows, such as one that turns the
/// rest of the line around. Whoever confirms who someone is has to see that there is one.
fn clean(text: &str) -> String {
    text.chars()
        .map(|it| if is_hidden(it) { '\u{fffd}' } else { it })
        .collect()
}

/// The same JSON, for a terminal too. Whatever reads it gets the same names. Serde already writes the ones of
/// ASCII like this, and nothing else is outside the texts.
fn escaped(json: &str) -> String {
    let mut text = String::with_capacity(json.len());
    for it in json.chars() {
        if it == '\u{7f}' || (!it.is_ascii() && is_hidden(it)) {
            for unit in it.encode_utf16(&mut [0; 2]) {
                text += &format!("\\u{unit:04x}");
            }
        } else {
            text.push(it);
        }
    }
    text
}

/// The same NIF in two databases could have two documents with the same number.
fn has_nif(found: &Installation, nif: &str) -> Result<Option<String>, String> {
    if let Some(there) = found.companies.iter().find(|it| it.nif == nif) {
        return Ok(Some(already_has(there)));
    }
    if found.unread.is_empty() {
        return Ok(None);
    }
    Err(format!(
        "Há bases de dados que não se conseguem ler, e uma delas pode já ser desta empresa. Resolva isso \
         primeiro:\n{}\n{NOTHING_DONE}",
        unread(found)
    ))
}

fn already_has(company: &CompanyPeople) -> String {
    format!(
        "Já existe uma empresa com este NIF, e não foi criada outra:\n  {}, {}\nSe o convite do administrador se \
         perdeu, corra: open-fatura invite-administrator",
        clean(&company.name),
        company.company
    )
}

fn unread(found: &Installation) -> String {
    let lines = found.unread.iter();
    let lines: Vec<_> = lines
        .map(|(name, reason)| format!("  {name}: {reason}"))
        .collect();
    lines.join("\n")
}

/// One that should be there and isn't could have the same NIF, and nobody would know until it comes back. `listed` has
/// to be read before looking for them, or one that someone is creating would seem to be missing.
fn none_missing(found: &Installation, listed: &BTreeSet<Uuid>) -> Result<(), String> {
    let missing = missing(found, listed);
    if missing.is_empty() {
        return Ok(());
    }
    Err(format!(
        "{MISSING}, e uma delas pode já ter este NIF:\n{missing}\n{BRING_THEM}\n{NOTHING_DONE}"
    ))
}

const MISSING: &str =
    "Faltam as bases de dados destas empresas, que estão no ficheiro de OPEN_FATURA_COMPANIES";
const BRING_THEM: &str = "Se ficaram noutro servidor, traga-as primeiro. Se são de outra instalação, use outro \
                          ficheiro para esta. Só se foram apagadas ou postas de lado de propósito, tire as linhas \
                          delas do ficheiro.";

/// One in each line.
fn missing(found: &Installation, listed: &BTreeSet<Uuid>) -> String {
    // One of those could be any of them, and that is already said.
    if !found.unread.is_empty() {
        return String::new();
    }
    let there: BTreeSet<Uuid> = found.companies.iter().map(|it| it.company).collect();
    let missing = (listed - &there).into_iter().map(|it| format!("  {it}"));
    Vec::from_iter(missing).join("\n")
}

/// A database for this company, and what keeps anyone else from creating one until it's done. Or what to say
/// if the company already exists.
async fn room_for(
    database: &Database,
    nif: &str,
) -> Result<Result<(Alone, PgConnection), String>, String> {
    let nothing = |reason| format!("{reason}\n{NOTHING_DONE}");
    let mut alone = databases::alone(database).await.map_err(nothing)?;
    // Again, because someone else may have created it while this one waited.
    let found = databases::find(database).await.map_err(nothing)?;
    if let Some(there) = has_nif(&found, nif)? {
        return Ok(Err(there));
    }
    let halfway = |reason| {
        format!(
            "{reason}\nA empresa não foi criada. Pode ter ficado uma base de dados vazia: depois de resolver \
             isto, corra o mesmo comando, que a aproveita."
        )
    };
    let place = alone.make_room(database, &found).await.map_err(halfway)?;
    Ok(Ok((alone, owner(&place).await.map_err(halfway)?)))
}

/// A sentence, from what the library says.
fn sentence(error: &AccessError) -> String {
    let text = error.to_string();
    let mut letters = text.chars();
    let first = letters.next().into_iter().flat_map(char::to_uppercase);
    first.chain(letters).chain(['.']).collect()
}

/// `again` is what to do if nobody knows whether it was done.
fn failed(error: &AccessError, again: &str) -> String {
    let AccessError::Database(why) = error else {
        return format!("{} {NOTHING_DONE}", sentence(error));
    };
    let code = why.as_database_error().and_then(|it| it.code());
    match code {
        // Postgres said no. With a 57 it was the connection that ended, as without any code.
        Some(code) if !code.starts_with("57") => {
            format!("{} {NOTHING_DONE}", refused_owner(why))
        }
        _ => format!(
            "A ligação ao Postgres falhou, e não se sabe se ficou feito. Corra o comando outra vez. {again}"
        ),
    }
}

/// Everything in the file, or the place of the mistake. It never repeats what is there.
fn read_file<T: DeserializeOwned>(path: &Path) -> Result<T, String> {
    let text = fs::read(path)
        .map_err(|error| format!("Não foi possível ler {}: {}.", path.display(), error.kind()))?;
    serde_json::from_slice(&text).map_err(|error| {
        format!(
            "{} não tem o que é preciso, na linha {}, coluna {}. Veja o exemplo em docs/servidor-http.md.",
            path.display(),
            error.line(),
            error.column()
        )
    })
}

/// The place for a code, which exists before anything is done, or the code could be lost. Or for the description of a
/// company. Nobody else can read it.
struct Kept<'a> {
    path: &'a Path,
    file: File,
}

impl<'a> Kept<'a> {
    /// `what` is what goes there, such as `para o código`.
    fn new(path: &'a Path, what: &str) -> Result<Self, String> {
        let mut options = OpenOptions::new();
        let file = options.write(true).create_new(true).mode(0o600).open(path);
        let file = file.map_err(|error| {
            // Ctrl-C can leave an empty one. Someone else's file never goes away by itself.
            if fs::metadata(path).is_ok_and(|it| it.is_file() && it.len() == 0) {
                return format!(
                    "{} já existe e está vazio, talvez de um comando interrompido. Confirme primeiro que \
                     nenhum outro comando está a correr. Depois, pode apagá-lo e correr este outra vez. {NOTHING_DONE}",
                    path.display()
                );
            }
            format!(
                "Não foi possível criar {} {what}: {}. {NOTHING_DONE}",
                path.display(),
                error.kind()
            )
        })?;
        Ok(Self { path, file })
    }

    /// Half of it is of no use, so then there is no file.
    fn keep(mut self, text: &str) -> Result<&'a Path, io::Error> {
        let kept = writeln!(self.file, "{text}").and_then(|()| self.file.sync_all());
        let path = self.path;
        if kept.is_err() {
            forget(Some(self));
        }
        kept.map(|()| path)
    }
}

/// What to say after something was done that has a code.
struct Given<'a> {
    /// What was done, which nothing after it undoes.
    done: &'a str,
    /// What the code is.
    what: &'a str,
    uses: &'a str,
    /// How to have another one, if this one gets lost here.
    another: &'a str,
}

const FOR_THE_CODE: &str = "para o código";

const USED_AFTER: &str =
    "esta empresa foi reposta de uma cópia, que não sabe que séries se criaram depois dela.";

const INVITE_AGAIN: &str = "Para ter outro, corra open-fatura invite-administrator com o mesmo código de \
                            utilizador. O anterior deixa de servir.";

/// Someone who enters with a name, and every company where that is.
struct Found<'a> {
    login: &'a str,
    places: Vec<(&'a CompanyPeople, &'a Person)>,
}

fn find_login<'a>(companies: &'a [CompanyPeople], login: &str) -> Option<Found<'a>> {
    let login = login.trim().to_lowercase();
    let mut places = Vec::new();
    for company in companies {
        let people = company.people.iter();
        let same = people.filter(|it| it.login.as_ref().is_some_and(|it| *it == login));
        places.extend(same.map(|person| (company, person)));
    }
    let login = places.first()?.1.login.as_deref()?;
    Some(Found { login, places })
}

impl Terminal<'_> {
    /// What can be seen before anything else.
    pub fn can_do(&self, command: Command, options: &Options) -> Result<(), String> {
        if command == Command::ListCompanies {
            return Ok(());
        }
        if options.from.is_none() && !self.answers {
            return Err(
                "Não há um terminal para responder às perguntas. Ponha as respostas num ficheiro e use \
                 --from <ficheiro>."
                    .into(),
            );
        }
        if !options.yes && !self.answers && !command.only_reads() {
            return Err("Não há um terminal para confirmar. Se tem a certeza, use --yes.".into());
        }
        if command.gives_a_code() && options.code_file.is_none() && !self.is_screen {
            return Err(
                "O código só se mostra num terminal, para não ficar guardado nos registos. Use \
                 --code-file <ficheiro>."
                    .into(),
            );
        }
        Ok(())
    }

    pub async fn run(
        &mut self,
        command: Command,
        options: &Options,
        database: &Database,
    ) -> Result<Ending, String> {
        match command {
            Command::CreateCompany => self.create_company(options, database).await,
            Command::CreateSeries => self.create_series(options, database).await,
            Command::InviteAdministrator => self.invite_administrator(options, database).await,
            Command::ResetAccess => self.reset_access(options, database).await,
            Command::ExpirePassword => self.expire(options, database).await,
            Command::UseRestoredCopy => self.use_restored_copy(options, database).await,
            Command::ListCompanies => {
                self.list_companies(options, database).await?;
                Ok(Ending::Done)
            }
            Command::DescribeStoppedCompany => {
                self.describe_stopped_company(options, database).await
            }
            Command::ReopenCompany => self.reopen_company(options, database).await,
        }
    }

    fn write(&mut self, text: &str) -> io::Result<()> {
        writeln!(self.output, "{text}").and_then(|()| self.output.flush())
    }

    /// Only before anything is done. Afterwards, [`Self::say_done`] or [`Self::give`].
    fn say(&mut self, text: &str) -> Result<(), String> {
        let written = self.write(text);
        written.map_err(|error| {
            format!(
                "Não foi possível escrever: {}. {NOTHING_DONE}",
                error.kind()
            )
        })
    }

    /// Each company has its own address, and a code only works there. It never has the code, because addresses stay
    /// in logs.
    fn where_to_use(&self, company: Uuid) -> String {
        let path = format!("/empresas/{company}/codigo");
        match &self.origin {
            Some(origin) => format!("Usa-se em: {}{path}", origin.as_str()),
            None => format!(
                "Usa-se no endereço do programa, seguido de: {path}\nCom OPEN_FATURA_ORIGIN definida, este comando \
                 mostra o endereço completo."
            ),
        }
    }

    /// Nobody can take it for something that wasn't done, even if the screen is gone.
    fn say_done(&mut self, done: &str) -> Ending {
        match self.write(&format!("\n{done}")) {
            Ok(()) => Ending::Done,
            Err(error) => Ending::DoneBut(format!(
                "{done} Só não foi possível escrevê-lo no ecrã: {}.",
                error.kind()
            )),
        }
    }

    fn read(&mut self, question: &str) -> Result<String, String> {
        let asked = write!(self.output, "{question} ").and_then(|()| self.output.flush());
        let mut answer = String::new();
        let read = asked.and_then(|()| self.input.read_line(&mut answer));
        match read {
            Ok(length) if length > 0 => Ok(answer.trim().into()),
            // Ctrl-D, or what isn't text.
            _ => Err(format!("\n{NOTHING_DONE}")),
        }
    }

    /// Asks until there is an answer that is right.
    fn ask(
        &mut self,
        question: &str,
        problems: impl Fn(&str) -> Vec<String>,
    ) -> Result<String, String> {
        loop {
            let answer = self.read(question)?;
            let wrong = problems(&answer);
            if wrong.is_empty() {
                return Ok(answer);
            }
            for problem in wrong {
                self.say(&format!("  Corrija {problem}."))?;
            }
        }
    }

    fn confirm(&mut self, options: &Options) -> Result<(), String> {
        if options.yes {
            return Ok(());
        }
        if self.read("Escreva sim para continuar:")?.to_lowercase() == "sim" {
            Ok(())
        } else {
            Err(NOTHING_DONE.into())
        }
    }

    /// The only time that it's shown. It was already done, so the file comes before the screen: one that is
    /// gone, such as with `| head`, would take the code with it.
    fn give(&mut self, given: &Given<'_>, code: &Code, kept: Option<Kept<'_>>) -> Ending {
        let Given {
            done,
            what,
            uses,
            another,
        } = given;
        let Some(kept) = kept else {
            let shown = self.write(&format!(
                "\n{done}\n\n  {what}: {}\n\nNão volta a aparecer.\n{uses}",
                code.expose()
            ));
            return match shown {
                Ok(()) => Ending::Done,
                Err(error) => Ending::DoneBut(format!(
                    "{done} Mas não foi possível mostrar o código: {}. {another}",
                    error.kind()
                )),
            };
        };
        let path = kept.path.display();
        if let Err(error) = kept.keep(&code.expose()) {
            return Ending::DoneBut(format!(
                "{done} Mas não foi possível guardar o código: {}. {another}",
                error.kind()
            ));
        }
        let place = format!("{what}: está em {path}. Apague o ficheiro depois de o entregar.");
        match self.write(&format!("\n{done}\n{place}\n{uses}")) {
            Ok(()) => Ending::Done,
            Err(error) => Ending::DoneBut(format!(
                "{done} Só não foi possível escrevê-lo no ecrã: {}.\n{place}\n{uses}",
                error.kind()
            )),
        }
    }

    /// The companies that there should be. None if nobody chose a file for them.
    fn listed(&self) -> Result<BTreeSet<Uuid>, String> {
        let Some(path) = &self.companies else {
            return Ok(BTreeSet::new());
        };
        listed::read(path)
    }

    async fn create_company(
        &mut self,
        options: &Options,
        database: &Database,
    ) -> Result<Ending, String> {
        let again = "Se a empresa já existir, o programa di-lo e não cria outra.";
        // Before the questions, so that nobody answers them for nothing.
        databases::can_create(database).await?;
        if let Some(path) = &self.companies {
            listed::can_add(path).map_err(|reason| format!("{reason} {NOTHING_DONE}"))?;
        }
        let listed = self
            .listed()
            .map_err(|reason| format!("{reason} {NOTHING_DONE}"))?;
        let found = databases::find(database).await?;
        let company = match &options.from {
            Some(path) => read_file(path)?,
            None => self.ask_company()?,
        };
        wrong(company.problems())?;
        // Nobody confirms something that can't be done.
        if let Some(there) = has_nif(&found, &company.nif)? {
            return Ok(Ending::AlreadyThere(there));
        }
        none_missing(&found, &listed)?;
        let details = company.details();
        let Administrator { user_code, name } = &company.administrator;
        self.say(&format!(
            "\nEmpresa a criar:\n  NIF              {}\n  Nome             {}\n  Morada           {}\n  \
             Localidade       {} {}\n  Fuso horário     {}\n  Tipo             {}\n  Administrador    {} (código de utilizador {})\n\n\
             O NIF não se corrige depois, nem o código de utilizador. O resto, um administrador pode mudar.\n\
             Esta empresa é só para desenvolver, com dados inventados. Os documentos não são faturas, e \
             nenhuma empresa verdadeira pode usar este programa, nem em formação: não está certificado.",
            company.nif,
            clean(details.name),
            clean(details.address),
            clean(details.postal_code),
            clean(details.city),
            details.time_zone,
            name_of_kind(&company.kind),
            clean(name),
            user_code,
        ))?;
        if is_odd_kind(&company.kind, details.name) {
            self.say(
                "ATENÇÃO: o nome acaba como o de uma sociedade, e o tipo é o de quem trabalha em nome individual. \
                 Confirme-os antes de continuar.",
            )?;
        }
        if !is_likely_company(&company.nif) {
            let warning = "ATENÇÃO: o último algarismo do NIF não é o esperado. Confirme-o antes de continuar.";
            self.say(warning)?;
            if options.yes {
                return Err(format!(
                    "Um NIF que parece enganado tem de ser confirmado por uma pessoa: corra sem --yes. \
                     {NOTHING_DONE}"
                ));
            }
        }
        self.confirm(options)?;
        let kept = options.place_for_the_code().transpose()?;
        let room = room_for(database, &company.nif).await;
        let (alone, mut owner) = match room {
            Ok(Ok(room)) => room,
            Ok(Err(there)) => {
                forget(kept);
                return Ok(Ending::AlreadyThere(there));
            }
            Err(reason) => {
                forget(kept);
                return Err(reason);
            }
        };
        let created = create_company_once(
            &mut owner,
            &company.nif,
            details,
            &company.kind,
            user_code,
            name,
        )
        .await;
        drop(alone);
        match undo_kept(kept, created, again)? {
            (kept, Created::New(id, code)) => {
                let added = self.companies.as_ref().map(|path| listed::add(path, id));
                let uses = format!(
                    "{}\n\n{}\n\nIdentificador da empresa: {id}\n\nPara emitir, ainda falta uma série de formação para \
                     cada tipo de documento: FT para as faturas e NC para as corrigir. Cada uma cria-se com: \
                     open-fatura create-series",
                    self.where_to_use(id),
                    invitation(name)
                );
                let given = Given {
                    done: "A empresa está criada.",
                    what: "Código de convite",
                    uses: &uses,
                    another: INVITE_AGAIN,
                };
                let ending = self.give(&given, &code, kept);
                let Some(Err(error)) = added else {
                    return Ok(ending);
                };
                // The code was already given. Without this line, nobody would notice if the database disappears.
                let missing = format!(
                    "A empresa está criada, mas não foi possível juntá-la ao ficheiro de OPEN_FATURA_COMPANIES: {}. \
                     Acrescente-lhe esta linha:\n{id}",
                    error.kind()
                );
                Ok(Ending::DoneBut(match ending {
                    Ending::DoneBut(before) => format!("{before}\n{missing}"),
                    _ => missing,
                }))
            }
            (kept, Created::AlreadyThere(there)) => {
                forget(kept);
                // Someone wrote it in this database by hand in the meantime.
                Ok(Ending::AlreadyThere(already_has(&there)))
            }
        }
    }

    fn ask_company(&mut self) -> Result<NewCompany, String> {
        self.say(
            "Dados da empresa, que têm de ser inventados. Para desistir, Ctrl-C: nada fica gravado \
             antes de confirmar.",
        )?;
        let empty = CompanyDetails {
            name: "",
            address: "",
            city: "",
            postal_code: "",
            time_zone: "",
        };
        // Only what is wrong in the field that was asked.
        let only = |field: &'static str| {
            move |answer: &str| {
                let details = CompanyDetails {
                    name: answer,
                    address: answer,
                    city: answer,
                    postal_code: answer,
                    ..empty
                };
                let problems = check_company(answer, details);
                let mine = problems.iter().filter(|it| it.field == Some(field));
                mine.map(|it| explain(it, false)).collect::<Vec<_>>()
            }
        };
        Ok(NewCompany {
            nif: self.ask("NIF (não se corrige depois):", only("nif"))?,
            name: self.ask("Nome:", only("name"))?,
            address: self.ask("Morada:", only("address"))?,
            postal_code: self.ask("Código postal, como 1000-001:", only("postal_code"))?,
            city: self.ask("Localidade:", only("city"))?,
            time_zone: self.ask_time_zone()?,
            kind: self.ask_kind()?,
            administrator: self.ask_administrator()?,
        })
    }

    fn ask_time_zone(&mut self) -> Result<String, String> {
        let zone = |answer: &str| match answer {
            "" | "1" => Some("Europe/Lisbon"),
            "2" => Some("Atlantic/Madeira"),
            "3" => Some("Atlantic/Azores"),
            _ => None,
        };
        let answer = self.ask(
            "Onde fica: 1 continente, 2 Madeira, 3 Açores [1]:",
            |answer| match zone(answer) {
                Some(_) => Vec::new(),
                None => vec!["o fuso horário: escreva 1, 2 ou 3".into()],
            },
        )?;
        Ok(zone(&answer).unwrap_or_default().into())
    }

    fn ask_kind(&mut self) -> Result<String, String> {
        let kind = |answer: &str| {
            let place = answer.parse::<usize>().ok()?.checked_sub(1)?;
            COMPANY_KINDS.get(place).copied()
        };
        self.say("\nQue empresa é:")?;
        for (number, kind) in (1..).zip(COMPANY_KINDS) {
            self.say(&format!("  {number:>2}  {}", name_of_kind(kind)))?;
        }
        let last = COMPANY_KINDS.len();
        let answer = self.ask(
            &format!("Escreva o número, de 1 a {last}:"),
            |answer| match kind(answer) {
                Some(_) => Vec::new(),
                None => vec![format!(
                    "o tipo de empresa: escreva um número de 1 a {last}"
                )],
            },
        )?;
        Ok(kind(&answer).unwrap_or_default().into())
    }

    fn ask_administrator(&mut self) -> Result<Administrator, String> {
        self.say(
            "\nPrimeiro administrador. O código de utilizador vai nos documentos que emitir e nunca muda. \
             Com que nome entra, e a palavra-passe, é a própria pessoa que escolhe.",
        )?;
        let only = |field: &'static str| {
            move |answer: &str| {
                let problems = check_administrator(answer, answer);
                let mine = problems.iter().filter(|it| it.field == Some(field));
                mine.map(|it| explain(it, true)).collect::<Vec<_>>()
            }
        };
        Ok(Administrator {
            name: self.ask("Nome da pessoa:", only("name"))?,
            user_code: self.ask("Código de utilizador, como rita:", only("user_code"))?,
        })
    }

    async fn invite_administrator(
        &mut self,
        options: &Options,
        database: &Database,
    ) -> Result<Ending, String> {
        let found = databases::find(database).await?;
        let asked = match &options.from {
            Some(path) => read_file(path)?,
            None => NewAdministrator {
                company: self.ask("NIF ou identificador da empresa:", |answer| {
                    find_company(&found, answer).err().into_iter().collect()
                })?,
                administrator: self.ask_administrator()?,
            },
        };
        let mut problems = asked.administrator.problems();
        let company = find_company(&found, &asked.company);
        problems.splice(0..0, company.as_ref().err().cloned());
        wrong(problems)?;
        let company = company?;
        let Administrator { user_code, name } = &asked.administrator;
        self.say(&format!(
            "\nConvite para administrar:\n  Empresa          {} (NIF {})\n  Pessoa           {} (código de \
             utilizador {})\n\nQuem usar o código fica a mandar na empresa. Um convite anterior para o mesmo \
             código de utilizador deixa de servir.",
            clean(&company.name),
            company.nif,
            clean(name),
            user_code,
        ))?;
        self.confirm(options)?;
        let mut owner = found.owner_of(company).await?;
        let kept = options.place_for_the_code().transpose()?;
        let invited = invite_administrator(&mut owner, company.company, user_code, name).await;
        let again = "O código novo toma o lugar do anterior.";
        let is_taken = matches!(invited, Err(AccessError::UserCodeTaken));
        let (kept, code) = undo_kept(kept, invited, again).map_err(|reason| {
            if is_taken {
                reason
                    + "\nSe é a mesma pessoa e perdeu a palavra-passe, corra: open-fatura reset-access"
            } else {
                reason
            }
        })?;
        let given = Given {
            done: "O convite está feito.",
            what: "Código de convite",
            uses: &format!(
                "{}\n\n{}",
                self.where_to_use(company.company),
                invitation(name)
            ),
            another: INVITE_AGAIN,
        };
        Ok(self.give(&given, &code, kept))
    }

    async fn create_series(
        &mut self,
        options: &Options,
        database: &Database,
    ) -> Result<Ending, String> {
        let found = databases::find(database).await?;
        let asked = match &options.from {
            Some(path) => read_file(path)?,
            None => self.ask_series(&found)?,
        };
        let company = find_company(&found, &asked.company);
        let mut problems = asked.problems();
        problems.splice(0..0, company.as_ref().err().cloned());
        wrong(problems)?;
        let (company, series) = (company?, asked.series());
        let mut owner = found.owner_of(company).await?;
        let times = restorations(&mut owner, company.company).await;
        if times.map_err(|error| refused_owner(&error))? > 0 {
            if options.yes && !asked.never_used {
                return Err(to_correct(&[format!(
                    "never_used: {USED_AFTER} Diga true se o código {} nunca foi usado.",
                    series.code
                )]));
            }
            self.say(&format!(
                "\nATENÇÃO: {USED_AFTER} Se este já foi usado, escolha outro."
            ))?;
        }
        self.say(&format!(
            "\nSérie a criar:\n  Empresa          {} (NIF {})\n  Tipo             {}\n  Código           {}\n  \
             Validação da AT  nenhuma: não se comunica à AT, e leva um código que começa por FORMACAO\n  \
             IVA de caixa     {}\n\n\
             É uma série de FORMAÇÃO: os documentos levam essa indicação e não servem de fatura. Uma série não \
             se apaga nem muda, e o código nunca se repete na mesma empresa para o mesmo tipo.",
            clean(&company.name),
            company.nif,
            series.kind,
            series.code,
            if series.cash_vat { "sim" } else { "não" },
        ))?;
        self.confirm(options)?;
        let created = create_series(&mut owner, company.company, series).await;
        match created {
            Ok(_) => {}
            Err(SeriesError::CodeTaken) => {
                return Ok(Ending::AlreadyThere(format!(
                    "Esta empresa já tem, ou já teve, uma série {} {}. Para outra, escolha outro código. \
                     {NOTHING_DONE}",
                    series.kind, series.code
                )));
            }
            Err(SeriesError::ValidationCodeTaken) => {
                return Err(format!(
                    "O código que o programa ia pôr na série já é de outra. {NOTHING_DONE}"
                ));
            }
            Err(SeriesError::NewerDatabase) => {
                return Err(format!("{}\n{NOTHING_DONE}", crate::services::NEWER));
            }
            Err(SeriesError::Database(error)) => {
                let again = "Se a série já existir, o programa di-lo e não cria outra.";
                return Err(failed(&AccessError::Database(error), again));
            }
        }
        Ok(self.say_done("A série está criada."))
    }

    fn ask_series(&mut self, found: &Installation) -> Result<SeriesAnswers, String> {
        let company = self.ask("NIF ou identificador da empresa:", |answer| {
            find_company(found, answer).err().into_iter().collect()
        })?;
        let mut asked = SeriesAnswers {
            company,
            kind: SERIES_KINDS[0].into(),
            code: "A".into(),
            ..SeriesAnswers::default()
        };
        // Each answer is looked at together with others that are right.
        let with_kind = |answer: &str| SeriesAnswers {
            kind: answer.to_uppercase(),
            code: "A".into(),
            ..SeriesAnswers::default()
        };
        let question = "Tipo: FT fatura, NC nota de crédito, ND nota de débito, RG recibo:";
        asked.kind = self
            .ask(question, |it| with_kind(it).problems())?
            .to_uppercase();
        let with_code = |answer: &str| SeriesAnswers {
            code: answer.into(),
            ..with_kind(SERIES_KINDS[0])
        };
        // The code can't be one that the company uses in another program either (Despacho n.º 8632/2014, 1.8).
        // A made-up company has no other program. The question has to say it when there are real series.
        asked.code = self.ask(
            "Código da série, como FORM2026. Diferente dos que a empresa já tem:",
            |it| with_code(it).problems(),
        )?;
        // There are no receipts in that scheme yet.
        if asked.kind == "RG" {
            return Ok(asked);
        }
        let answer = self.ask(
            "IVA de caixa? Só se a empresa optou por esse regime; na dúvida, pergunte ao contabilista. sim ou não \
             [não]:",
            |it| match it {
                "" | "sim" | "não" | "nao" => Vec::new(),
                _ => vec!["a resposta: escreva sim ou não".into()],
            },
        )?;
        asked.cash_vat = answer == "sim";
        Ok(asked)
    }

    /// The name of someone who signs in, and what is about to happen to them. With a connection to the
    /// database of the company, because the same name in another one is another account.
    async fn person(
        &mut self,
        options: &Options,
        database: &Database,
        what: &str,
    ) -> Result<(String, Uuid, bool, PgConnection), String> {
        let found = databases::find(database).await?;
        let nobody = || format!("o nome de entrada: {}", AccessError::UnknownLogin);
        let Login { login, company } = match &options.from {
            Some(path) => read_file(path)?,
            None => {
                let login = self.ask("Nome de entrada da pessoa:", |answer| {
                    match find_login(&found.companies, answer) {
                        Some(_) => Vec::new(),
                        None => vec![nobody()],
                    }
                })?;
                let places = find_login(&found.companies, &login).map_or(0, |it| it.places.len());
                let company = if places > 1 || !found.unread.is_empty() {
                    self.ask(
                        "Pode entrar em mais do que uma empresa. NIF ou identificador da empresa:",
                        |answer| find_company(&found, answer).err().into_iter().collect(),
                    )?
                } else {
                    String::new()
                };
                Login { login, company }
            }
        };
        // One that can't be read may have someone else with the same name.
        if company.is_empty() && !found.unread.is_empty() {
            return Err(to_correct(&[format!(
                "a empresa: há bases de dados que não se conseguem ler, por isso diga em qual entra, em \
                 company:\n{}",
                unread(&found)
            )]));
        }
        let Some(mut person) = find_login(&found.companies, &login) else {
            wrong(vec![nobody()])?;
            return Err(NOTHING_DONE.into());
        };
        if !company.is_empty() {
            let chosen = find_company(&found, &company);
            let chosen = chosen.map_err(|it| to_correct(&[it]))?;
            person.places.retain(|(it, _)| std::ptr::eq(*it, chosen));
        }
        if person.places.is_empty() {
            wrong(vec![nobody()])?;
        }
        let [(company, who)] = person.places[..] else {
            wrong(vec![
                "a empresa: esta pessoa entra em mais do que uma, por isso diga em qual, em company".into(),
            ])?;
            return Err(NOTHING_DONE.into());
        };
        self.say(&format!(
            "\n{what}:\n  Nome de entrada  {}\n  {}, na empresa {} (NIF {}): {}\n  Só nesta empresa. Noutras, \
             tem outra palavra-passe.",
            clean(person.login),
            clean(&who.name),
            clean(&company.name),
            company.nif,
            ListedRole::of(who).in_portuguese()
        ))?;
        let owner = found.owner_of(company).await?;
        let has_left = matches!(ListedRole::of(who), ListedRole::Left);
        Ok((person.login.into(), company.company, has_left, owner))
    }

    async fn reset_access(
        &mut self,
        options: &Options,
        database: &Database,
    ) -> Result<Ending, String> {
        let (login, company, has_left, mut owner) =
            self.person(options, database, "Acesso a repor").await?;
        self.say(
            "\nA palavra-passe atual deixa já de servir, e as sessões abertas terminam. Os códigos por usar \
             acabam, incluindo os que a pessoa deu a outros. Até usar o código novo, ela não entra.\n\
             Confirme primeiro, por um meio em que confie, que é mesmo ela que o pede. Se quem quer afastar \
             administra a mesma empresa, retire-o antes: podia gerar outro código.",
        )?;
        self.confirm(options)?;
        let kept = options.place_for_the_code().transpose()?;
        let again = "O código novo toma o lugar do anterior.";
        let reset = reset_access(&mut owner, &login).await;
        let (kept, code) = undo_kept(kept, reset, again)?;
        let uses = format!(
            "{}\n\nEntregue-o em mão ou por um meio em que confie. Serve uma vez, durante 24 horas, para {} escolher \
             outra palavra-passe: quem o tiver entra no lugar dela. Se se perder ou passar do prazo, corra este \
             comando outra vez.{}",
            self.where_to_use(company),
            clean(&login),
            if has_left {
                "\n\nEsta pessoa já saiu da empresa, por isso ainda não consegue entrar. Depois de escolher a \
                 palavra-passe, precisa de um convite novo, e usa-o com o mesmo nome de entrada e a palavra-passe \
                 nova. Peça-o a um administrador da empresa, que escolhe o papel. O open-fatura \
                 invite-administrator também dá um, mas ela passa a administrar a empresa."
            } else {
                ""
            }
        );
        let given = Given {
            done: "A palavra-passe anterior já não serve, e está pronto um código para escolher outra.",
            what: "Código para voltar a entrar",
            uses: &uses,
            another: "Para ter outro, corra outra vez: open-fatura reset-access",
        };
        Ok(self.give(&given, &code, kept))
    }

    async fn expire(&mut self, options: &Options, database: &Database) -> Result<Ending, String> {
        let (login, _, _, mut owner) = self
            .person(options, database, "Palavra-passe a mudar")
            .await?;
        self.say(
            "\nAs sessões abertas terminam. Ao entrar, a pessoa escreve a palavra-passe atual e tem de \
             escolher outra. Se alguém mais a puder conhecer, use antes: open-fatura reset-access",
        )?;
        self.confirm(options)?;
        let again = "Fazê-lo duas vezes não muda nada.";
        let expired = expire_password(&mut owner, &login).await;
        expired.map_err(|error| failed(&error, again))?;
        Ok(self.say_done("Está feito."))
    }

    async fn list_companies(
        &mut self,
        options: &Options,
        database: &Database,
    ) -> Result<(), String> {
        // An installation from before this file has to see its companies, to write them there.
        let is_new = |path: &PathBuf| path.try_exists().is_ok_and(|it| !it);
        let should_be = match self.companies.as_ref().is_some_and(is_new) {
            true => Ok(BTreeSet::new()),
            false => self.listed(),
        };
        let should_be = match should_be {
            Err(reason) if options.json => return Err(reason),
            Err(reason) => {
                self.say(&reason)?;
                BTreeSet::new()
            }
            Ok(should_be) => should_be,
        };
        let found = databases::find(database).await?;
        let missing = missing(&found, &should_be);
        let companies = &found.companies;
        let mut listed = Vec::new();
        for company in companies {
            let mut owner = found.owner_of(company).await?;
            let failures = open_failures(&mut owner, company.company).await;
            let failures = failures.map_err(|it| failed(&it, ""))?;
            let place = found.place_of(company).map_or("", Database::name);
            let restored = restorations(&mut owner, company.company).await;
            let restored = restored.map_err(|error| refused_owner(&error))?;
            listed.push(Listed::new(company, place, &failures, restored));
        }
        if options.json {
            let text = serde_json::to_string_pretty(&listed);
            let text = text.map_err(|_| "Não foi possível escrever a lista.".to_string())?;
            if !found.unread.is_empty() {
                // The list would look whole to the program that reads it.
                return Err(format!(
                    "Estas bases de dados não se conseguem ler, por isso a lista não está completa:\n{}",
                    unread(&found)
                ));
            }
            if !missing.is_empty() {
                return Err(format!(
                    "{MISSING}, por isso a lista não está completa:\n{missing}"
                ));
            }
            return self.say(&escaped(&text));
        }
        if !found.unread.is_empty() {
            self.say(&format!(
                "Estas bases de dados não se conseguem ler, e as empresas delas não aparecem aqui:\n{}",
                unread(&found)
            ))?;
        }
        if !missing.is_empty() {
            self.say(&format!("{MISSING}:\n{missing}\n{BRING_THEM}"))?;
        }
        if listed.is_empty() && found.unread.is_empty() && missing.is_empty() {
            return self.say("Ainda não há empresas. Para criar uma: open-fatura create-company");
        }
        for company in &listed {
            self.say(&format!(
                "{}\n  NIF {}, identificador {}\n  Base de dados {}",
                clean(company.name),
                company.nif,
                company.id,
                company.database
            ))?;
            for stop in &company.stopped {
                let place = match &*stop.documents {
                    [] => "nos documentos".to_string(),
                    documents => format!("em {}", documents.join(", ")),
                };
                self.say(&format!(
                    "  PARADA desde {}: foi encontrada uma alteração {}.",
                    stop.since,
                    clean(&place)
                ))?;
            }
            if !company.stopped.is_empty() {
                self.say(
                    "  Não emite nem anula. Não apague nada, guarde uma cópia da base de dados como está e fale \
                     com quem produz o programa. O que lhe entregar escreve-se com: open-fatura \
                     describe-stopped-company\n  O resto está em docs/servidor-http.md, em Se uma empresa parar.",
                )?;
            }
            if company.restored > 0 {
                self.say(&format!(
                    "  Reposta de uma cópia {} vez(es).",
                    company.restored
                ))?;
            }
            if company.people.is_empty() {
                self.say(
                    "  Ninguém entrou ainda. Se o convite se perdeu: open-fatura invite-administrator",
                )?;
            }
            for person in &company.people {
                let login = match person.login {
                    Some(login) => format!("entra como {}", clean(login)),
                    None => "não tem nome de entrada".into(),
                };
                self.say(&format!(
                    "  {} ({}): {}, {login}",
                    clean(person.name),
                    person.user_code,
                    person.role.in_portuguese(),
                ))?;
            }
        }
        Ok(())
    }
}

/// What `list-companies --json` gives. Someone may have a program that reads it, so the names stay.
#[derive(Serialize)]
struct Listed<'a> {
    id: String,
    database: &'a str,
    nif: &'a str,
    name: &'a str,
    /// Empty if it isn't stopped.
    stopped: Vec<Stop>,
    /// How many times a copy of its database was put back.
    restored: i32,
    people: Vec<ListedPerson<'a>>,
}

#[derive(Serialize)]
struct Stop {
    /// The local time of the company, such as `2026-12-28 10:30`.
    since: String,
    /// The numbers of the documents that were changed, if it's known which ones.
    documents: Vec<String>,
}

#[derive(Serialize)]
struct ListedPerson<'a> {
    user_code: &'a str,
    name: &'a str,
    role: ListedRole,
    /// `null` if the person never came in.
    login: Option<&'a str>,
}

#[derive(Serialize, Clone, Copy)]
#[serde(rename_all = "snake_case")]
enum ListedRole {
    Admin,
    Member,
    Reader,
    /// Doesn't work there any more.
    Left,
}

impl<'a> Listed<'a> {
    fn new(
        company: &'a CompanyPeople,
        database: &'a str,
        failures: &[Failure],
        restored: i32,
    ) -> Self {
        let stop = |it: &Failure| Stop {
            since: it.found_at.clone(),
            documents: documents_in(&it.problem),
        };
        let person = |it: &'a Person| ListedPerson {
            user_code: &it.user_code,
            name: &it.name,
            role: ListedRole::of(it),
            login: it.login.as_deref(),
        };
        Self {
            id: company.company.to_string(),
            database,
            nif: &company.nif,
            name: &company.name,
            stopped: failures.iter().map(stop).collect(),
            restored,
            people: company.people.iter().map(person).collect(),
        }
    }
}

impl ListedRole {
    fn of(person: &Person) -> Self {
        match (person.has_left, person.role) {
            (true, _) => Self::Left,
            (false, Role::Admin) => Self::Admin,
            (false, Role::Member) => Self::Member,
            (false, Role::Reader) => Self::Reader,
        }
    }

    fn in_portuguese(self) -> &'static str {
        match self {
            Self::Left => "já saiu",
            Self::Admin => "administra",
            Self::Member => "emite",
            Self::Reader => "só consulta",
        }
    }
}

/// The numbers in what the check wrote, such as `FT A/1`. The rest of it is in English, for whoever makes the
/// program.
fn documents_in(problem: &str) -> Vec<String> {
    let words: Vec<&str> = problem.split_whitespace().collect();
    let pairs = words.windows(2).filter_map(|pair| {
        let (kind, number) = (pair[0], pair[1].trim_end_matches([':', ',']));
        let is_kind = kind.len() == 2 && kind.bytes().all(|it| it.is_ascii_uppercase());
        let (_, last) = number.rsplit_once('/')?;
        let is_number = !last.is_empty() && last.bytes().all(|it| it.is_ascii_digit());
        (is_kind && is_number).then(|| format!("{kind} {number}"))
    });
    pairs.collect()
}

/// What to do with the code of an invitation.
fn invitation(name: &str) -> String {
    format!(
        "Entregue-o a {} por um meio em que confie. Serve uma vez, durante 72 horas, para a pessoa escolher com que nome \
         entra e a palavra-passe: quem o tiver fica com o lugar dela. Se se perder ou passar do \
         prazo, corra open-fatura invite-administrator com o mesmo código de utilizador.",
        clean(name)
    )
}

/// All that has to be corrected, at once.
fn wrong(problems: Vec<String>) -> Result<(), String> {
    if problems.is_empty() {
        return Ok(());
    }
    Err(to_correct(&problems))
}

fn to_correct(problems: &[String]) -> String {
    format!(
        "Há dados por corrigir. {NOTHING_DONE}\n  {}",
        problems.join("\n  ")
    )
}

fn find_company<'a>(found: &'a Installation, asked: &str) -> Result<&'a CompanyPeople, String> {
    let is_it = |it: &&CompanyPeople| {
        let place = found.place_of(it).map(Database::name);
        it.nif == asked || it.company.to_string() == asked || place == Some(asked)
    };
    let mut companies = found.companies.iter().filter(is_it);
    match (companies.next(), companies.next()) {
        (Some(company), None) => Ok(company),
        (None, _) if !found.unread.is_empty() => Err(format!(
            "a empresa: nenhuma das que se conseguem ler tem este NIF ou identificador. Não se leem:\n{}",
            unread(found)
        )),
        (None, _) => Err("a empresa: nenhuma tem este NIF ou identificador".into()),
        _ => Err(
            "a empresa: há mais de uma com este NIF, por isso escreva o identificador ou, se for uma cópia, o \
             nome da base de dados, que estão em open-fatura list-companies"
                .into(),
        ),
    }
}

/// The empty file goes away if there is nothing to put in it.
fn forget(kept: Option<Kept<'_>>) {
    if let Some(kept) = kept {
        let _ = fs::remove_file(kept.path);
    }
}

fn undo_kept<'a, T>(
    kept: Option<Kept<'a>>,
    done: Result<T, AccessError>,
    again: &str,
) -> Result<(Option<Kept<'a>>, T), String> {
    match done {
        Ok(done) => Ok((kept, done)),
        Err(error) => {
            forget(kept);
            Err(failed(&error, again))
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use std::env;

    /// The terminal would show the rest of the line backwards, or something that isn't there.
    #[test]
    fn a_name_shows_only_what_it_has() {
        let odd = [
            "\u{202e}", "\u{2066}", "\u{200b}", "\u{feff}", "\u{ad}", "\u{1b}", "\n", "\u{7f}",
            "\u{9b}",
        ];
        for hidden in odd {
            assert_eq!(clean(&format!("Rita{hidden} Sá")), "Rita\u{fffd} Sá");
        }
        assert_eq!(
            clean("João d'Ávila & Filhos, Lda."),
            "João d'Ávila & Filhos, Lda."
        );
    }

    /// The program that reads it gets the name as it is.
    #[test]
    fn a_name_in_json_shows_what_it_has() {
        let name = "Rita\u{202e}\u{2066}\u{200b}\u{7f}\u{9b}\u{e0041}\u{1b}\" Sá 😀\n";
        let listed = serde_json::to_string_pretty(&[name]).unwrap();
        let text = escaped(&listed);
        assert!(
            text.chars().all(|it| it == '\n' || !is_hidden(it)),
            "{text}"
        );
        assert!(text.contains(r"Rita\u202e\u2066\u200b\u007f\u009b\udb40\udc41\u001b"));
        assert!(text.contains("Sá 😀"));
        assert_eq!(serde_json::from_str::<[String; 1]>(&text).unwrap(), [name]);
    }

    /// Whoever installs the program copies this file.
    #[test]
    fn the_example_of_the_guide_creates_a_company() {
        let guide = include_str!("../../../docs/servidor-http.md");
        let (_, after) = guide.split_once("--from empresa.json").unwrap();
        let (_, file) = after.split_once("```json\n").unwrap();
        let (file, _) = file.split_once("```").unwrap();
        let company: NewCompany = serde_json::from_str(file).unwrap();
        assert_eq!(company.problems(), Vec::<String>::new());
    }

    #[test]
    fn two_companies_with_the_same_nif_are_told_apart() {
        let company = |id, nif: &str| CompanyPeople {
            company: Uuid::from_u128(id),
            name: "Empresa de Exemplo".into(),
            nif: nif.into(),
            people: Vec::new(),
        };
        let companies = [
            company(1, "599999993"),
            company(2, "599999993"),
            company(3, "599999994"),
        ];
        let found = Installation {
            companies: companies.to_vec(),
            ..Installation::default()
        };
        let reason = find_company(&found, "599999993").unwrap_err();
        assert!(reason.contains("há mais de uma com este NIF"));
        for one in &companies {
            let found = find_company(&found, &one.company.to_string());
            assert_eq!(found, Ok(one));
        }
        assert_eq!(find_company(&found, "599999994"), Ok(&companies[2]));
        assert!(find_company(&found, "599999995").is_err());
    }

    /// Such as when the disk is full.
    #[test]
    fn half_a_code_is_never_kept() {
        let path = env::temp_dir().join(format!("open-fatura-{}", Uuid::now_v7()));
        fs::write(&path, "").unwrap();
        let kept = Kept {
            path: &path,
            // Nobody can write in this one.
            file: File::open(&path).unwrap(),
        };
        let mut output = Vec::new();
        let mut terminal = Terminal {
            input: &mut io::empty(),
            output: &mut output,
            answers: true,
            is_screen: true,
            origin: None,
            companies: None,
            keys: None,
            reports: ReportKeys::default(),
        };
        let given = Given {
            done: "Está feito.",
            what: "Código",
            uses: "",
            another: INVITE_AGAIN,
        };
        let code = Code::parse(&"ab".repeat(16)).unwrap();
        let Ending::DoneBut(reason) = terminal.give(&given, &code, Some(kept)) else {
            panic!("it was kept");
        };
        assert!(reason.starts_with("Está feito. Mas não foi possível guardar o código"));
        assert!(reason.ends_with(INVITE_AGAIN));
        assert!(!path.exists());
    }

    #[test]
    fn a_code_is_in_its_file_before_the_screen() {
        let path = env::temp_dir().join(format!("open-fatura-{}", Uuid::now_v7()));
        let code = Code::parse(&"ab".repeat(16)).unwrap();
        for with_file in [true, false] {
            let kept = with_file.then(|| Kept::new(&path, FOR_THE_CODE).ok().unwrap());
            // Nothing fits in this screen.
            let mut nothing = [];
            let mut terminal = Terminal {
                input: &mut io::empty(),
                output: &mut nothing.as_mut_slice(),
                answers: true,
                is_screen: true,
                origin: None,
                companies: None,
                keys: None,
                reports: ReportKeys::default(),
            };
            let given = Given {
                done: "Está feito.",
                what: "Código",
                uses: "",
                another: INVITE_AGAIN,
            };
            let Ending::DoneBut(reason) = terminal.give(&given, &code, kept) else {
                panic!("it was shown");
            };
            assert!(reason.starts_with("Está feito."), "{reason}");
            assert!(!reason.contains(&code.expose()) && !reason.contains(NOTHING_DONE));
            assert_eq!(reason.ends_with(INVITE_AGAIN), !with_file, "{reason}");
            if with_file {
                assert!(reason.contains(path.to_str().unwrap()));
                assert_eq!(fs::read_to_string(&path).unwrap().trim(), code.expose());
                fs::remove_file(&path).unwrap();
            }
        }
    }

    /// Ctrl-C after confirming leaves one. The code of someone else never goes away.
    #[test]
    fn an_empty_file_can_be_deleted() {
        let path = env::temp_dir().join(format!("open-fatura-{}", Uuid::now_v7()));
        for (content, says_so) in [("", true), ("código", false)] {
            fs::write(&path, content).unwrap();
            let reason = Kept::new(&path, FOR_THE_CODE).err().unwrap();
            for told in ["nenhum outro comando está a correr", "pode apagá-lo"] {
                assert_eq!(reason.contains(told), says_so, "{reason}");
            }
            assert!(reason.ends_with(NOTHING_DONE));
            assert_eq!(fs::read_to_string(&path).unwrap(), content);
        }
        fs::remove_file(&path).unwrap();
    }
}
