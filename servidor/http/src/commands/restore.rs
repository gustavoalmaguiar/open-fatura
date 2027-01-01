// SPDX-License-Identifier: AGPL-3.0-or-later
//! `use-restored-copy`: what whoever put back a copy has to do before it issues again (Despacho n.º 8632/2014, 2.5.1
//! and 3.1.3). The copy can have any name. If it isn't one of ours, `serve` never sees it before it's ready.

use super::{
    Ending, Given, Kept, NOTHING_DONE, Options, Terminal, clean, failed, forget, read_file,
    to_correct, wrong,
};
use crate::config::Database;
use crate::databases;
use crate::listed;
use crate::services::{check_whole, owner_of_any, refused_owner, update_copy};
use open_fatura_servidor::{
    CompanyPeople, Restored, RestoredCopy, Role, SeriesInUse, is_same_database, knows_itself,
    list_companies, open_failures, restorations, series_in_use, use_restored_copy,
};
use serde::Deserialize;
use sqlx::Connection;

/// The answers. Without one of them, it says so together with the rest.
#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Answers {
    /// The database where the copy is.
    database: String,
    /// Of the company, so that nobody closes the series of another one.
    nif: String,
    /// The name to sign in with of the administrator who gets the code.
    administrator: String,
    /// Whoever is doing it.
    done_by: String,
    /// Whether the company was stopped, because its documents were changed. The copy may be from before that.
    was_stopped: Option<bool>,
    /// Only asked for when nothing in the database shows that it's a copy, such as after putting back an image of the
    /// whole disk, or when another copy already took its place.
    is_a_copy: Option<bool>,
    /// The other databases with this company, where nobody works any more.
    put_aside: Vec<String>,
}

const DATABASE: &str =
    "o nome da base de dados onde repôs a cópia: só tem minúsculas sem acentos, algarismos e _";
const STOPPED: &str = "Uma empresa parada só volta a emitir com o relato assinado por quem produz o programa, com open-fatura \
                       reopen-company. Esta versão ainda não aceita nenhum. Guarde a cópia como está e fale com quem produz \
                       o programa.";

/// What the copy doesn't know, for whoever is about to use it.
const UNKNOWN: &str = "Esta base não sabe o que aconteceu depois da cópia: os documentos emitidos e anulados, os \
                       recibos, os originais entregues, quem saiu da empresa e quem mudou a palavra-passe.\n\n\
                       Ao continuar, e sem volta atrás:\n  \
                       - todas as séries em uso encerram, também as que parecem por usar, e são precisas outras;\n  \
                       - ninguém entra com a palavra-passe que tinha, e só o administrador escolhido recebe um código;\n  \
                       - os documentos que já existem imprimem-se como segunda via;\n  \
                       - fica registada mais uma reposição.\n\
                       Mudar de servidor também conta como repor uma cópia.";

/// For whoever runs the program, and what they have to give to the administrator with the code. Whoever created the
/// series at once would let people issue before anyone looked at what is missing.
fn next(last: Option<&str>, kinds: &str) -> String {
    let since = match last {
        Some(at) => format!("depois de {at}"),
        None => "depois da cópia".into(),
    };
    format!(
        "PARA ENTREGAR AO ADMINISTRADOR, com o código. Antes de alguém emitir:\n  \
         1. Anule outra vez o que anulou {since}. Aqui, esses documentos ainda contam.\n  \
         2. Não passe outro recibo do que já recebeu {since}: aqui, ainda aparece por receber.\n  \
         3. Procure os PDF enviados {since}, e não os emita outra vez. O programa ainda não os sabe recuperar.\n  \
         4. Veja a lista de pessoas: quem saiu entretanto voltou a aparecer, e tem de ser retirado outra vez. Os \
         outros precisam de um código, porque a palavra-passe que tinham já não serve.\n  \
         5. Confirme o email da empresa: pode ser um de antes, e é para ele que os clientes respondem.\n  \
         6. Se for preciso faturar antes disso, há o Portal das Finanças e os impressos de tipografias autorizadas.\n\n\
         PARA SI, só depois de o administrador confirmar que fez o que está acima:\n  \
         - Crie as séries novas com open-fatura create-series{kinds}. Nenhum código pode ter sido usado, nem depois da \
         cópia. Antes do certificado não se comunica nenhuma série à AT, nem o fim das antigas."
    )
}

fn shown(series: &[SeriesInUse]) -> String {
    let line = |it: &SeriesInUse| {
        let last = match &it.last_at {
            Some(at) => format!("último número {}, de {at}", it.last_number),
            None => "sem documentos".into(),
        };
        format!("  {} {}: {last}", it.kind, it.code)
    };
    let lines: Vec<_> = series.iter().map(line).collect();
    match lines.is_empty() {
        true => "  nenhuma".into(),
        false => lines.join("\n"),
    }
}

impl Terminal<'_> {
    pub(super) async fn use_restored_copy(
        &mut self,
        options: &Options,
        database: &Database,
    ) -> Result<Ending, String> {
        let nothing = |reason: String| format!("{reason}\n{NOTHING_DONE}");
        let keys = self.keys.clone();
        let keys = keys.ok_or_else(|| {
            nothing(
                "Falta OPEN_FATURA_KEYS, a pasta com as chaves públicas, para conferir se a cópia está inteira."
                    .into(),
            )
        })?;
        databases::can_create(database).await?;
        let mut answers = match &options.from {
            Some(path) => read_file(path)?,
            None => {
                self.say(
                    "Pare o open-fatura serve, se a cópia foi reposta por cima da base antiga. Para desistir, Ctrl-C.",
                )?;
                Answers {
                    database: self.ask("Nome da base de dados onde repôs a cópia:", |answer| {
                        match Database::is_name(answer) {
                            true => Vec::new(),
                            false => vec![DATABASE.into()],
                        }
                    })?,
                    ..Answers::default()
                }
            }
        };
        if !Database::is_name(&answers.database) {
            return Err(to_correct(&[DATABASE.into()]));
        }
        let copy = database.named(&answers.database);
        databases::is_of_the_owner(&copy).await.map_err(nothing)?;
        let is_ours = databases::is_one_of_ours(database, &copy);
        // The tables can be of an older version, and nothing changes in them before someone confirms.
        let mut owner = owner_of_any(&copy).await.map_err(nothing)?;
        let refused = |error: sqlx::Error| nothing(refused_owner(&error));
        let companies = list_companies(&mut owner).await;
        let companies = companies.map_err(|error| failed(&error, ""))?;
        let [company] = &companies[..] else {
            return Err(nothing("Essa base de dados não tem uma empresa.".into()));
        };
        let before = match &self.companies {
            Some(path) => listed::restored(path, company.company).map_err(nothing)?,
            None => 0,
        };
        // `None` in the tables from before a database knew itself.
        let knows: Option<(bool, i32)> = match knows_itself(&mut owner).await.map_err(refused)? {
            false => None,
            true => Some((
                is_same_database(&mut owner).await.map_err(refused)?,
                restorations(&mut owner, company.company)
                    .await
                    .map_err(refused)?,
            )),
        };
        let series = series_in_use(&mut owner, company.company).await;
        let series = series.map_err(refused)?;
        // The original also knows itself, when someone brings it back after a copy took its place.
        let looks_original = matches!(knows, Some((true, times)) if times >= before);
        if let Some((true, times)) = knows
            && looks_original
        {
            // It stopped after closing the series. Nothing can be issued, so there is nothing to confirm.
            if times > 0 && series.is_empty() {
                let _ = owner.close().await;
                let ready = self.make_ready(database, &copy, company, times).await;
                let done = format!(
                    "As séries desta cópia já estavam encerradas.\nSe o código do administrador se perdeu, corra: \
                     open-fatura reset-access\n\n{}",
                    next(None, "")
                );
                return Ok(with(self.say_done(&done), ready));
            }
            // The file may have been missing the last time.
            if let Some(path) = &self.companies
                && times > before
            {
                let added = listed::add_restored(path, company.company, times);
                added.map_err(|error| {
                    nothing(format!(
                        "Não foi possível escrever em OPEN_FATURA_COMPANIES: {}.",
                        error.kind()
                    ))
                })?;
            }
            if options.from.is_none() {
                self.say(&format!(
                    "\n{} é da empresa {}, NIF {}, e nada nela mostra que foi reposta de uma cópia. Uma imagem do disco \
                     não se nota, nem uma cópia antiga já atualizada com o migrate.",
                    copy.name(),
                    clean(&company.name),
                    company.nif
                ))?;
                let answer =
                    self.ask("Tem a certeza de que é uma cópia? (sim ou não)", yes_or_no)?;
                answers.is_a_copy = Some(is_yes(&answer));
            }
            if answers.is_a_copy != Some(true) {
                return Ok(Ending::AlreadyThere(match is_ours {
                    true => format!(
                        "{} não é uma cópia por pôr a uso, e nada mudou.",
                        copy.name()
                    ),
                    false => format!(
                        "{} não é uma cópia: é a própria base onde se emitiram os últimos documentos, e nada mudou. \
                         Confirme o nome da que repôs. Se é uma cópia que o programa não reconhece, diga-o com \
                         is_a_copy.",
                        copy.name()
                    ),
                }));
            }
        }
        if let Some((true, times)) = knows
            && !looks_original
        {
            if options.from.is_none() {
                self.say(&format!(
                    "\n{} não é a base que se repôs: OPEN_FATURA_COMPANIES tem a linha \"{} restored={before}\", e esta só \
                     sabe de {times} reposições. Se a linha veio de um ensaio ou de outra instalação, desista e tire-a do \
                     ficheiro. Esta base está como estava.",
                    copy.name(),
                    company.company
                ))?;
                let answer = self.ask(
                    "Quer mesmo encerrar as séries desta base e voltar a ela? (sim ou não)",
                    yes_or_no,
                )?;
                answers.is_a_copy = Some(is_yes(&answer));
            }
            if answers.is_a_copy != Some(true) {
                return Ok(Ending::AlreadyThere(format!(
                    "{} não é a base que se repôs, e nada mudou. Para voltar mesmo a ela, diga-o com is_a_copy.",
                    copy.name()
                )));
            }
        }
        databases::is_alone(database, &copy, company)
            .await
            .map_err(nothing)?;
        let mut in_use = Vec::new();
        let aside = databases::put_aside(database, &copy, company);
        for (place, is_read) in aside.await.map_err(nothing)? {
            let name = place.name();
            if options.from.is_none() {
                self.say(&match is_read {
                    true => format!("\nA base de dados {name} também é desta empresa."),
                    false => format!(
                        "\nA base de dados {name} não se consegue ler, e pode ser desta empresa."
                    ),
                })?;
                let answer = self.ask(
                    "Está posta de lado, e ninguém volta a trabalhar nela? (sim ou não)",
                    yes_or_no,
                )?;
                if is_yes(&answer) {
                    answers.put_aside.push(name.into());
                }
            }
            if !answers.put_aside.iter().any(|it| it == name) {
                in_use.push(format!(
                    "A mesma empresa não pode trabalhar em duas bases de dados, porque os números repetiam-se. Se {name} \
                     já não se usa, diga-o em put_aside. Para ensaiar, use outro servidor de Postgres e outro ficheiro \
                     em OPEN_FATURA_COMPANIES."
                ));
            }
        }
        if options.from.is_none() && !in_use.is_empty() {
            return Err(nothing(in_use.join("\n")));
        }
        let failures = open_failures(&mut owner, company.company).await;
        let failures = failures.map_err(|error| failed(&error, ""))?;
        if !failures.is_empty() {
            return Err(nothing(format!("Esta empresa está parada. {STOPPED}")));
        }

        self.say(&format!(
            "\nEmpresa na cópia:\n  NIF    {}\n  Nome   {}\n\nSéries em uso, com o último número que a cópia conhece:\n{}\n\n\
             {UNKNOWN}\n",
            company.nif,
            clean(&company.name),
            shown(&series)
        ))?;
        if knows.is_none() && is_ours {
            self.say(
                "ATENÇÃO: esta base tem um nome dos nossos e tabelas de uma versão anterior, por isso o programa não \
                 sabe se é uma cópia. Se não a repôs de uma cópia, desista e corra: open-fatura migrate\n",
            )?;
        }
        if options.from.is_none() {
            self.ask_about_copy(company, &mut answers)?;
        }
        in_use.extend(problems(&answers, company));
        wrong(in_use)?;
        if answers.was_stopped == Some(true) {
            return Err(nothing(STOPPED.into()));
        }
        if !options.yes && options.from.is_some() {
            self.confirm(options)?;
        }

        // From here on, the copy changes, and only it.
        let halfway = |reason: String| {
            format!("{reason}\nA cópia ainda não está a uso, e nenhuma série foi encerrada.")
        };
        self.say("A atualizar e a conferir a cópia. Pode demorar.")?;
        databases::let_in(&copy).await.map_err(halfway)?;
        update_copy(&copy).await.map_err(halfway)?;
        databases::has_protections(database, &copy)
            .await
            .map_err(halfway)?;
        check_whole(&copy, &keys, company.company)
            .await
            .map_err(halfway)?;
        let kept = options.place_for_the_code().transpose()?;
        let asked = RestoredCopy {
            company: company.company,
            done_by: answers.done_by.trim(),
            administrator: answers.administrator.trim(),
            before,
            looks_original,
        };
        let restored = use_restored_copy(&mut owner, asked).await;
        let again = "Se já estiver feito, o comando di-lo e só acaba o que faltar.";
        let restored = match restored {
            Ok(Some(restored)) => restored,
            Ok(None) => {
                forget(kept);
                return Err("Outra pessoa pôs esta cópia a uso ao mesmo tempo.".into());
            }
            Err(error) => {
                forget(kept);
                return Err(failed(&error, again));
            }
        };
        let _ = owner.close().await;
        let ready = self
            .make_ready(database, &copy, company, restored.number)
            .await;
        // An older copy knows of fewer. It's the file that never does.
        let copied = knows.map_or(0, |(_, times)| times);
        let ready = match self.companies.is_some() && copied > before {
            true if ready.is_ok() => Err(format!(
                "O ficheiro de OPEN_FATURA_COMPANIES só contava {before} reposições, e a cópia {copied}. Vale a maior. Se \
                 esse ficheiro também foi reposto, pode faltar-lhe mais alguma coisa."
            )),
            _ => ready,
        };
        Ok(with(self.give_copy(&restored, company, kept), ready))
    }

    /// Only after showing what there is. The NIF is also how whoever is doing this confirms it.
    fn ask_about_copy(
        &mut self,
        company: &CompanyPeople,
        answers: &mut Answers,
    ) -> Result<(), String> {
        let stopped = self.ask(
            "A empresa estava parada, por documentos alterados? (sim ou não)",
            yes_or_no,
        )?;
        answers.was_stopped = Some(is_yes(&stopped));
        if answers.was_stopped == Some(true) {
            answers.nif.clone_from(&company.nif);
            answers.done_by = "-".into();
            answers.administrator = admins(company)
                .first()
                .map(|it| (*it).into())
                .unwrap_or_default();
            return Ok(());
        }
        answers.administrator = self.ask(
            "Nome de entrada do administrador que recebe o código:",
            |answer| administrator_problem(company, answer),
        )?;
        answers.done_by = self.ask("O seu nome, para o registo:", name_problem)?;
        answers.nif = self.ask(
            "Se é esta a empresa e quer continuar, escreva o NIF dela:",
            |answer| nif_problem(company, answer),
        )?;
        Ok(())
    }

    /// Everything that isn't in the database itself, in an order that can stop and be asked for again: the count
    /// outside, and then a name that `serve` looks for.
    async fn make_ready(
        &self,
        database: &Database,
        copy: &Database,
        company: &CompanyPeople,
        number: i32,
    ) -> Result<(), String> {
        if let Some(path) = &self.companies {
            let is_there = listed::restored(path, company.company).is_ok_and(|it| it >= number);
            let added = match is_there {
                true => Ok(()),
                false => listed::add_restored(path, company.company, number),
            };
            added.map_err(|error| {
                format!(
                    "Mas não foi possível escrever a reposição no ficheiro de OPEN_FATURA_COMPANIES: {}. Depois de o \
                     resolver, corra o mesmo comando outra vez: só acaba o que falta.",
                    error.kind()
                )
            })?;
        }
        let ready = async {
            databases::let_in(copy).await?;
            match databases::is_one_of_ours(database, copy) {
                true => Ok(()),
                false => databases::make_ours(database, copy, company).await,
            }
        };
        ready.await.map_err(|reason: String| {
            format!(
                "Mas a empresa ainda não abre. {reason} Depois de o resolver, corra o mesmo comando outra vez: só acaba o \
                 que falta."
            )
        })
    }

    fn give_copy(
        &mut self,
        restored: &Restored,
        company: &CompanyPeople,
        kept: Option<Kept<'_>>,
    ) -> Ending {
        let last = restored
            .closed
            .iter()
            .filter_map(|it| it.last_at.as_deref());
        let mut kinds: Vec<_> = restored.closed.iter().map(|it| it.kind.as_str()).collect();
        kinds.dedup();
        let kinds = match kinds.is_empty() {
            true => String::new(),
            false => format!(" ({})", kinds.join(", ")),
        };
        let count = match self.companies {
            Some(_) => String::new(),
            None => format!(
                "\nSem OPEN_FATURA_COMPANIES, uma cópia mais antiga esquece esta conta. Quando tiver o ficheiro, \
                 acrescente-lhe:\n{} restored={}",
                company.company, restored.number
            ),
        };
        let uses = format!(
            "{}\n\nEntregue-o em mão ou por um meio em que confie. Serve uma vez, durante 24 horas. Para ter outro, corra: \
             open-fatura reset-access\n\n{}\n\n\
             Reposições desta empresa: {}.{count}",
            self.where_to_use(company.company),
            next(last.max(), &kinds),
            restored.number
        );
        let given = Given {
            done: "A cópia está pronta a usar, com as séries antigas encerradas.",
            what: "Código para o administrador voltar a entrar",
            uses: &uses,
            another: "Para ter outro, corra: open-fatura reset-access",
        };
        self.give(&given, &restored.code, kept)
    }
}

/// It was done, and something after it wasn't.
fn with(ending: Ending, ready: Result<(), String>) -> Ending {
    let Err(reason) = ready else {
        return ending;
    };
    Ending::DoneBut(match ending {
        Ending::DoneBut(before) => format!("{before}\n{reason}"),
        _ => reason,
    })
}

fn yes_or_no(answer: &str) -> Vec<String> {
    match answer.to_lowercase().as_str() {
        "sim" | "não" | "nao" => Vec::new(),
        _ => vec!["a resposta: tem de ser sim ou não".into()],
    }
}

fn is_yes(answer: &str) -> bool {
    answer.to_lowercase() == "sim"
}

fn admins(company: &CompanyPeople) -> Vec<&str> {
    let people = company.people.iter();
    let admins = people.filter(|it| it.role == Role::Admin && !it.has_left);
    admins.filter_map(|it| it.login.as_deref()).collect()
}

fn administrator_problem(company: &CompanyPeople, answer: &str) -> Vec<String> {
    let admins = admins(company);
    let answer = answer.trim().to_lowercase();
    match admins.contains(&answer.as_str()) {
        true => Vec::new(),
        false => vec![format!(
            "o administrador: tem de ser um destes nomes de entrada: {}",
            clean(&admins.join(", "))
        )],
    }
}

fn name_problem(answer: &str) -> Vec<String> {
    match (1..=100).contains(&answer.trim().chars().count()) {
        true => Vec::new(),
        false => vec!["quem está a fazer isto: tem entre 1 e 100 caracteres".into()],
    }
}

fn nif_problem(company: &CompanyPeople, answer: &str) -> Vec<String> {
    let answer: String = answer.split_whitespace().collect();
    match answer == company.nif {
        true => Vec::new(),
        false => vec!["o NIF: não é o da empresa que está na cópia".into()],
    }
}

fn problems(answers: &Answers, company: &CompanyPeople) -> Vec<String> {
    let mut problems = nif_problem(company, &answers.nif);
    problems.extend(administrator_problem(company, &answers.administrator));
    problems.extend(name_problem(&answers.done_by));
    if answers.was_stopped.is_none() {
        problems.push("was_stopped: diga se a empresa estava parada, com true ou false".into());
    }
    problems
}
