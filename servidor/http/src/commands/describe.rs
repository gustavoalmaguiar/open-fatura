// SPDX-License-Identifier: AGPL-3.0-or-later
//! `describe-stopped-company`: what whoever makes the program needs to say what happened in a company that is stopped.
//! It only reads the database.

use super::{
    Ending, Kept, NOTHING_DONE, Options, Terminal, failed, find_company, forget, read_file, wrong,
};
use crate::config::Database;
use crate::databases;
use crate::services::{describe, refused_owner};
use open_fatura_servidor::{Description, last_migration, open_failures};
use serde::Deserialize;
use std::path::PathBuf;

/// The answers. Without one of them, it says so together with the rest.
#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Answers {
    /// The NIF, or the identifier if there is more than one company with it.
    company: String,
    /// Where to write it.
    file: PathBuf,
}

/// Before it's written, and again after, for whoever is about to send it.
const WHAT_IT_HAS: &str = "A descrição leva o NIF e o identificador da empresa, o que a parou, os números e as datas dos \
                           documentos com uma diferença, e o estado das séries, das chaves e das reposições. Não leva \
                           nada dos clientes, nem valores, artigos ou nomes de pessoas.\n\
                           O NIF de quem trabalha em nome individual é um dado dessa pessoa. Entregue o ficheiro só a \
                           quem mantém o programa, por um meio em que confie, e nunca o ponha num issue ou noutro \
                           sítio público.";
const NOT_STOPPED: &str = "Esta empresa não está parada, por isso não há nada a descrever.";

/// Nobody can take this file for the report that the law asks for (docs/servidor-http.md, and docs/duvidas-at.md, 4.10).
const WHAT_COMES_NEXT: &str = "A EMPRESA CONTINUA PARADA. Só volta a emitir depois do relato técnico que a lei pede a quem \
                               produz o programa. Esta descrição não é esse relato: serve para ele o poder fazer.\n\
                               Entretanto, enquanto só houver documentos de formação, continue noutra base de dados. Com \
                               faturas a sério, há o Portal das Finanças e os impressos de tipografias autorizadas. É a \
                               nossa leitura da lei para uma paragem destas, e falta a AT confirmá-la.\n\
                               Guarde também uma cópia da base de dados como está, e não apague nada dela.";

impl Terminal<'_> {
    pub(super) async fn describe_stopped_company(
        &mut self,
        options: &Options,
        database: &Database,
    ) -> Result<Ending, String> {
        let keys = self.keys.clone().ok_or_else(|| {
            format!(
                "Falta OPEN_FATURA_KEYS, a pasta com as chaves públicas, para conferir os documentos. {NOTHING_DONE}"
            )
        })?;
        let found = databases::find(database).await?;
        let answers = match &options.from {
            Some(path) => read_file(path)?,
            None => Answers {
                company: self.ask("NIF ou identificador da empresa:", |answer| {
                    find_company(&found, answer).err().into_iter().collect()
                })?,
                file: self
                    .ask("Ficheiro novo, onde escrever a descrição:", |answer| {
                        let is_missing = answer.is_empty();
                        is_missing
                            .then(|| "o ficheiro: falta".into())
                            .into_iter()
                            .collect()
                    })?
                    .into(),
            },
        };
        let company = find_company(&found, &answers.company);
        let mut problems: Vec<_> = company.clone().err().into_iter().collect();
        if answers.file.as_os_str().is_empty() {
            problems.push("o ficheiro: falta".into());
        }
        wrong(problems)?;
        let company = company?;
        let place = found.place_of(company);
        let place = place.ok_or("Essa empresa já não está em nenhuma base de dados.")?;
        let mut owner = found.owner_of(company).await?;
        let failures = open_failures(&mut owner, company.company).await;
        let nothing = || Ending::AlreadyThere(format!("{NOT_STOPPED} {NOTHING_DONE}"));
        if failures.map_err(|error| failed(&error, ""))?.is_empty() {
            return Ok(nothing());
        }
        let tables = last_migration(&mut owner).await;
        let tables = tables.map_err(|error| format!("{} {NOTHING_DONE}", refused_owner(&error)))?;
        self.say(&format!(
            "\n{WHAT_IT_HAS}\n\nA conferir os documentos. Numa empresa grande, demora uns minutos."
        ))?;
        let kept = Kept::new(&answers.file, "para a descrição")?;
        let described = describe(place, &keys, company, tables).await;
        let text = match described {
            Ok(Some(described)) => serde_json::to_string_pretty(&described)
                .map(|text| (text, described))
                .map_err(|_| "Não foi possível escrever a descrição.".to_string()),
            Ok(None) => {
                forget(Some(kept));
                return Ok(nothing());
            }
            Err(reason) => Err(reason),
        };
        let (text, described) = match text {
            Ok(it) => it,
            Err(reason) => {
                forget(Some(kept));
                return Err(format!("{reason} {NOTHING_DONE}"));
            }
        };
        let path = kept.path.display();
        if let Err(error) = kept.keep(&text) {
            return Err(format!(
                "Não foi possível escrever em {path}: {}. {NOTHING_DONE}",
                error.kind()
            ));
        }
        Ok(self.say_done(&format!(
            "A descrição está em {path}, que só o dono do ficheiro lê.\n\n{}\n\n{WHAT_IT_HAS}\n\n{WHAT_COMES_NEXT}",
            found_in(&described)
        )))
    }
}

/// What the check found, in a few lines.
fn found_in(described: &Description) -> String {
    let check = &described.check;
    let new = check.problems.iter().filter(|it| !it.is_recorded).count();
    let now = match (check.problems.len(), check.is_whole) {
        (0, true) => "Esta versão do programa não encontra agora nenhuma diferença.".into(),
        (0, false) => {
            "Esta versão do programa não encontrou nenhuma diferença até onde conseguiu ler.".into()
        }
        (all, _) => format!("Diferenças que esta versão do programa encontra agora: {all}."),
    };
    let mut lines = vec![
        format!("Paragens por resolver: {}.", described.open.len()),
        now,
    ];
    if new > 0 {
        lines.push(format!(
            "Destas, ainda não estavam gravadas: {new}. Estão na descrição, e este comando não gravou nada na base de \
             dados."
        ));
    }
    match described.tables {
        Some(tables) if tables > described.known_tables => lines.push(format!(
            "ATENÇÃO: uma versão mais nova do programa já atualizou as tabelas (até à migração {tables}, e esta só conhece \
             até à {}). O que esta dá por alterado pode estar certo. Corra este comando com a versão mais nova.",
            described.known_tables
        )),
        Some(_) => {}
        None => lines.push(
            "ATENÇÃO: não se sabe que versão do programa atualizou as tabelas, porque a última migração não tem um \
             número possível."
                .into(),
        ),
    }
    let unknown: usize = described.documents.iter().map(|it| it.unknown_fields).sum();
    if unknown > 0 {
        lines.push(format!(
            "Campos dos documentos com uma diferença que esta versão não conhece: {unknown}."
        ));
    }
    if !described.unread.is_empty() {
        lines.push(
            "Parte da base de dados não se conseguiu ler. A descrição diz qual, e leva o resto."
                .into(),
        );
    }
    if !check.is_whole {
        lines.push("A conferência não chegou ao fim, por isso pode haver mais.".into());
    }
    if !check.without_keys.is_empty() {
        let keys: Vec<_> = check.without_keys.iter().map(u32::to_string).collect();
        lines.push(format!(
            "Falta em OPEN_FATURA_KEYS a chave pública certa das versões {}: sem ela, parte dos documentos ficou por \
             conferir.",
            keys.join(", ")
        ));
    }
    lines.join("\n")
}
