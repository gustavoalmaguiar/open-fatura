// SPDX-License-Identifier: AGPL-3.0-or-later
//! `reopen-company`: a stopped company issues again, with the report that whoever makes the program signed.

use super::{
    Ending, NOTHING_DONE, Options, Terminal, clean, failed, find_company, read_file, wrong,
};
use crate::config::Database;
use crate::databases;
use crate::services::{refused_owner, reopen};
use base64ct::{Base64, Encoding};
use open_fatura_servidor::{
    AccessError, Cause, ProvedStatement, ReopenError, Reopened, SeriesInUse, SignedStatement,
    StatementError, open_failures, series_in_use,
};
use serde::Deserialize;
use std::path::{Path, PathBuf};
use uuid::Uuid;

/// The answers. Without one of them, it says so together with the rest.
#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Answers {
    /// The NIF, or the identifier if there is more than one company with it.
    company: String,
    /// What whoever makes the program sent.
    report: PathBuf,
    /// Whoever is doing it.
    done_by: String,
}

/// What whoever makes the program sends. One report can be about many companies, and each one has a statement of its own.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    format: u32,
    statements: Vec<Signed>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Signed {
    /// JSON, as it was signed.
    statement: String,
    /// In base64.
    signature: String,
}

const FORMAT: u32 = 1;
const NO_KEYS: &str = "Esta versão do programa ainda não aceita relatos, porque não tem a chave de quem o produz. A empresa \
                       continua parada.";
const DONE_BY: &str = "quem está a fazer isto: escreva um nome, até 100 caracteres";
const ASK_AGAIN: &str = "Se já estiver feito, o comando di-lo.";
const STILL_STOPPED: &str = "Mas a empresa CONTINUA PARADA, por outra diferença. Corra outra vez open-fatura \
                             describe-stopped-company e envie o ficheiro a quem produz o programa.";
const NEXT: &str = "Falta criar séries novas, com open-fatura create-series: as antigas não voltam a abrir. Antes do \
                    certificado não se comunica nenhuma série à AT, nem o fim das antigas.\n\
                    Depois, diga à empresa que já pode emitir, com números novos, e que as faturas antigas continuam a \
                    valer.\n\
                    Guarde o relato, com a cópia da base de dados de quando a empresa parou.";

impl Terminal<'_> {
    pub(super) async fn reopen_company(
        &mut self,
        options: &Options,
        database: &Database,
    ) -> Result<Ending, String> {
        let nothing = |reason: &str| format!("{reason} {NOTHING_DONE}");
        if self.reports.is_empty() {
            return Err(nothing(NO_KEYS));
        }
        let keys = self.keys.clone().ok_or_else(|| {
            nothing("Falta OPEN_FATURA_KEYS, a pasta com as chaves públicas, para conferir os documentos.")
        })?;
        let found = databases::find(database).await?;
        let answers = match &options.from {
            Some(path) => read_file(path)?,
            None => Answers {
                company: self.ask("NIF ou identificador da empresa:", |answer| {
                    find_company(&found, answer).err().into_iter().collect()
                })?,
                report: self
                    .ask("Ficheiro com o relato assinado:", |answer| {
                        let is_missing = answer.is_empty();
                        is_missing.then(|| MISSING.into()).into_iter().collect()
                    })?
                    .into(),
                done_by: self.ask("Quem está a fazer isto:", |answer| {
                    let is_wrong = !is_name(answer);
                    is_wrong.then(|| DONE_BY.into()).into_iter().collect()
                })?,
            },
        };
        let company = find_company(&found, &answers.company);
        let mut problems: Vec<_> = company.clone().err().into_iter().collect();
        if answers.report.as_os_str().is_empty() {
            problems.push(MISSING.into());
        }
        if !is_name(&answers.done_by) {
            problems.push(DONE_BY.into());
        }
        wrong(problems)?;
        let company = company?;
        let place = found.place_of(company);
        let place = place.ok_or("Essa empresa já não está em nenhuma base de dados.")?;
        let proved = self.statement_for(&answers.report, company.company)?;
        let mut owner = found.owner_of(company).await?;
        let refused = |error: sqlx::Error| nothing(&refused_owner(&error));
        let open = open_failures(&mut owner, company.company).await;
        let open = open.map_err(|error| failed(&error, ""))?;
        let series = series_in_use(&mut owner, company.company).await;
        let series = series.map_err(refused)?;
        let statement = &proved.statement;
        let answered = open.iter().filter(|it| statement.failures.contains(&it.id));
        let what_it_does = match answered.count() {
            0 => "O relato não responde a nenhuma por resolver: não reabre a empresa nem encerra séries.".into(),
            some => format!(
                "O relato responde a {some}.\n\nSéries em uso, que se encerram:\n{}\n\nSó volta a emitir se a conferência \
                 não encontrar nenhuma diferença.",
                shown(&series)
            ),
        };
        self.say(&format!(
            "\nEmpresa:\n  NIF    {}\n  Nome   {}\n\nCausa, segundo quem produz o programa: {}.\nNúmero \
             do envio à AT: {}\n\nParagens por resolver: {}. {what_it_does}",
            company.nif,
            clean(&company.name),
            cause(statement.cause),
            clean(&statement.sent_as),
            open.len()
        ))?;
        self.confirm(options)?;
        self.say("A conferir todos os documentos. Numa empresa grande, demora uns minutos.")?;
        let done_by = answers.done_by.trim();
        let done = reopen(place, &keys, &mut owner, &proved, company, done_by).await?;
        // The company can have stopped for something else, which isn't in this report.
        let still = open_failures(&mut owner, company.company).await;
        let still = still.map(|open| !open.is_empty());
        let mut solved = |done: String| match still {
            Ok(false) => Ok(self.say_done(&done)),
            Ok(true) => Ok(Ending::DoneBut(format!("{done}\n\n{STILL_STOPPED}"))),
            Err(_) => Ok(Ending::DoneBut(format!(
                "{done}\n\nNão foi possível ver se a empresa ainda está parada. Corra: open-fatura list-companies"
            ))),
        };
        match done {
            Ok(Reopened::Open(closed)) => solved(match still {
                Ok(false) => format!(
                    "A empresa já pode voltar a emitir, em séries novas. Encerraram-se estas:\n{}\n\n{NEXT}",
                    shown(&closed)
                ),
                _ => format!(
                    "As paragens deste relato ficaram resolvidas, e encerraram-se estas séries:\n{}",
                    shown(&closed)
                ),
            }),
            Ok(Reopened::Added) => solved(
                "As paragens deste relato já estavam resolvidas. Ficou guardado com elas, e nada mais mudou.".into(),
            ),
            Ok(Reopened::AlreadyThere) => Ok(Ending::AlreadyThere(nothing(
                "Este relato já está guardado, e a empresa não está parada.",
            ))),
            Err(error) => Err(why(error, still.unwrap_or(!open.is_empty()))),
        }
    }

    /// The one that is signed and that is of this company.
    fn statement_for(&self, path: &Path, company: Uuid) -> Result<ProvedStatement, String> {
        let nothing = |reason: &str| format!("{reason} {NOTHING_DONE}");
        let file: File = read_file(path)?;
        if file.format != FORMAT {
            return Err(nothing(
                "O ficheiro do relato é de outra versão do programa. Use a que quem o produz indicar.",
            ));
        }
        let mut is_unreadable = false;
        let mut is_unsigned = false;
        for it in file.statements {
            let signature = Base64::decode_vec(&it.signature).unwrap_or_default();
            let signed = SignedStatement {
                text: it.statement,
                signature,
            };
            match signed.prove(&self.reports) {
                Ok(proved) if proved.statement.company == company => return Ok(proved),
                Ok(_) => {}
                Err(StatementError::NotReadable) => is_unreadable = true,
                Err(StatementError::NotSigned) => is_unsigned = true,
            }
        }
        Err(nothing(match (is_unsigned, is_unreadable) {
            (true, _) => {
                "O relato não está assinado por quem produz o programa, ou o ficheiro mudou depois de assinado."
            }
            (_, true) => {
                "Esta versão do programa não sabe ler o relato. Use a que quem o produz indicar."
            }
            _ => "O relato não é desta empresa.",
        }))
    }
}

const MISSING: &str = "o ficheiro do relato: falta";

fn is_name(text: &str) -> bool {
    !text.trim().is_empty() && text.trim().chars().count() <= 100
}

fn cause(cause: Cause) -> &'static str {
    match cause {
        Cause::MistakeOfTheProgram => "o programa enganou-se, e nenhum documento mudou",
        Cause::ChangedAndPutBack => "um documento mudou, e já está como foi emitido",
    }
}

fn shown(series: &[SeriesInUse]) -> String {
    let line = |it: &SeriesInUse| {
        format!(
            "  {} {}: último número {}",
            it.kind, it.code, it.last_number
        )
    };
    let lines: Vec<_> = series.iter().map(line).collect();
    match lines.is_empty() {
        true => "  nenhuma".into(),
        false => lines.join("\n"),
    }
}

/// Why nothing was done.
fn why(error: ReopenError, is_stopped: bool) -> String {
    let reason = match error {
        ReopenError::Database(why) => {
            let code = why.as_database_error().and_then(|it| it.code());
            // Someone changed it after this looked, or doesn't let go of it.
            if matches!(code.as_deref(), Some("40001" | "40P01" | "55P03")) {
                return format!("Alguém estava a mexer nesta empresa. {NOTHING_DONE} Corra outra vez o comando.");
            }
            return failed(&AccessError::Database(why), ASK_AGAIN);
        }
        ReopenError::AnotherCompany => "O relato não é desta empresa.".into(),
        ReopenError::OtherFailures if !is_stopped => {
            "A empresa não está parada, e o relato fala de paragens que ela não tem.".into()
        }
        ReopenError::OtherFailures => {
            "O relato não responde a todas as paragens por resolver, ou responde a outras. Corra outra vez \
             open-fatura describe-stopped-company e envie o ficheiro a quem produz o programa."
                .into()
        }
        ReopenError::OtherState => {
            "A empresa já não está como o relato diz: mudou o último documento de uma série, há outra série ou repôs-se \
             uma cópia. Corra outra vez open-fatura describe-stopped-company e envie o ficheiro a quem produz o \
             programa."
                .into()
        }
        ReopenError::IsACopy => {
            "Esta base de dados foi reposta de uma cópia, e ainda não está a uso.".into()
        }
        ReopenError::OtherTables => {
            "As tabelas são de outra versão do programa. Use a mais nova, e atualize-as com open-fatura migrate.".into()
        }
        ReopenError::TooSlow => {
            "Conferir os documentos demorou demasiado. Tente numa altura em que o Postgres esteja menos ocupado.".into()
        }
        ReopenError::StillWrong(problems) => {
            let told: Vec<_> = problems.iter().filter(|it| !it.is_empty()).collect();
            let told: Vec<_> = told.iter().map(|it| format!("\n  {it}")).collect();
            format!(
                "Ainda há diferenças, e nenhuma paragem se fecha enquanto houver: {}.{}\nCorra outra vez open-fatura \
                 describe-stopped-company e envie o ficheiro a quem produz o programa.",
                problems.len(),
                told.concat()
            )
        }
        ReopenError::NotChecked(versions) if !versions.is_empty() => {
            let versions: Vec<_> = versions.iter().map(u32::to_string).collect();
            format!(
                "Falta em OPEN_FATURA_KEYS a chave pública certa das versões {}, e sem ela não se pode conferir tudo.",
                versions.join(", ")
            )
        }
        ReopenError::NotChecked(_) => {
            "Não foi possível conferir tudo, e uma parte por conferir pode ter uma diferença.".into()
        }
    };
    match is_stopped {
        true => format!("{reason} {NOTHING_DONE} A empresa continua parada."),
        false => format!("{reason} {NOTHING_DONE}"),
    }
}
