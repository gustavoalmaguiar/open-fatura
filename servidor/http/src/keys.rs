// SPDX-License-Identifier: AGPL-3.0-or-later
//! Getting the public keys back from the database, when the folder with them is lost. The folder is what says
//! which documents are right. If a key of the database was enough, whoever changed the documents there could
//! also change the key. So someone has to confirm it before the program takes it.

use crate::config::{Database, KeyPlace};
use crate::databases::{self, NONE};
use crate::services::{CHECKS, Patience, for_checks, refused};
use open_fatura_motor::PublicKey;
use open_fatura_servidor::registered_keys;
use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Write};
use std::path::Path;

/// `1.por-confirmar` is version 1. The program doesn't start with one of these in the folder.
pub(crate) const TO_CONFIRM: &str = ".por-confirmar";

/// Whoever has no way of confirming it would be tempted to just change the name.
pub(crate) const NOTHING_TO_COMPARE: &str = "Se não tiver com que a comparar, não a confirme: fale com quem \
    produz o programa.";

/// Writes the ones that are missing, and says what to do with them.
pub(crate) async fn recover(place: &KeyPlace) -> Result<String, String> {
    let (known, unread) = known_in_all(&place.database).await?;
    if known.is_empty() {
        let mut said = unread;
        said.push(match said.is_empty() {
            true => "A base de dados ainda não tem chaves, porque ninguém emitiu nada.".into(),
            false => "As que se conseguiram ler ainda não têm chaves.".to_string(),
        });
        return Err(said.join("\n"));
    }
    let mut said = unread;
    let mut to_confirm = Vec::new();
    for (version, key) in known {
        let Some(der) = key else {
            said.push(format!(
                "Versão {version}: a base de dados não a tem, porque nenhum documento provou ainda qual é."
            ));
            continue;
        };
        let pem = PublicKey::from_der(&der).and_then(|key| key.to_pem());
        let pem = pem.map_err(|_| {
            format!(
                "O que a base de dados tem na versão {version} não é uma chave pública. Alguém a alterou."
            )
        })?;
        let text = fs::read_to_string(place.keys.join(format!("{version}.txt")));
        said.push(match text.map(|text| is_same(&text, &der)) {
            Ok(true) => format!("Versão {version}: {version}.txt é a mesma."),
            Ok(false) => format!(
                "Versão {version}: {version}.txt é outra chave. Se for uma nova, dê-lhe um número novo e corra \
                 este comando outra vez. Se não mexeu nas chaves, não a troque: alguém pode ter alterado a base \
                 de dados."
            ),
            Err(error) if error.kind() == ErrorKind::NotFound => {
                let name = format!("{version}{TO_CONFIRM}");
                write_new(&place.keys.join(&name), &pem)?;
                to_confirm.push(version);
                format!("Versão {version}: ficou em {name}.")
            }
            Err(error) => {
                return Err(format!(
                    "Não foi possível ler {version}.txt, em OPEN_FATURA_KEYS: {}.",
                    error.kind()
                ));
            }
        });
    }
    if let Some(version) = to_confirm.first() {
        said.push(format!(
            "\nConfirme cada uma antes de a usar, porque quem altera documentos na base de dados também pode \
             trocar lá a chave. Se tiver a chave privada dessa versão, este comando não pode mostrar \
             diferenças:\n\n  openssl pkey -in <chave privada> -pubout | diff - {version}{TO_CONFIRM}\n\n\
             Sem ela, compare com uma cópia que não tenha estado neste servidor. Só depois lhe mude o nome \
             para {version}.txt. Até lá, o programa não arranca. {NOTHING_TO_COMPARE}"
        ));
    }
    Ok(said.join("\n"))
}

type Known = BTreeMap<u32, Option<Vec<u8>>>;

/// The keys that any company knows, and what couldn't be read. All of them use the same keys, so if two disagree
/// someone changed one.
async fn known_in_all(database: &Database) -> Result<(Known, Vec<String>), String> {
    let places = databases::names(database, Patience::Little).await?;
    if places.is_empty() {
        return Err(NONE.into());
    }
    let (mut all, mut unread) = (Known::new(), Vec::new());
    let mut said_by = BTreeMap::new();
    for place in &places {
        let known = async {
            let mut checks = for_checks(place).await?;
            let known = registered_keys(&mut checks).await;
            known.map_err(|error| refused(&error, CHECKS))
        };
        let known = match known.await {
            Ok(known) => known,
            Err(reason) => {
                unread.push(format!(
                    "Não foi possível ler a base de dados {}, que pode ter mais chaves. {reason}",
                    place.name()
                ));
                continue;
            }
        };
        for (version, key) in known {
            let before = all.entry(version).or_default();
            match (&before, key) {
                (Some(before), Some(key)) if *before != key => {
                    return Err(format!(
                        "Duas empresas têm chaves diferentes na versão {version}: a base de dados {} e a {}. Ou \
                         uma chave nova ficou com o número de uma antiga, ou alguém alterou uma delas. O programa \
                         não sabe qual é a certa, por isso não recupera nenhuma. Refaça \
                         {version}.txt a partir da chave privada dessa versão, como em docs/servidor-http.md, em \
                         Recuperar as chaves públicas, e reinicie o programa: a empresa que não abrir é a que tem a \
                         errada.",
                        said_by.get(&version).copied().unwrap_or_default(),
                        place.name()
                    ));
                }
                (None, Some(key)) => {
                    *before = Some(key);
                    said_by.insert(version, place.name());
                }
                _ => {}
            }
        }
    }
    Ok((all, unread))
}

fn is_same(text: &str, der: &[u8]) -> bool {
    PublicKey::from_pem(text)
        .and_then(|key| key.to_der())
        .is_ok_and(|ours| ours == der)
}

/// Again, after a first time, is the same thing.
fn write_new(path: &Path, text: &str) -> Result<(), String> {
    let made = OpenOptions::new().write(true).create_new(true).open(path);
    let written = match made {
        Ok(mut file) => file.write_all(text.as_bytes()),
        Err(error) if error.kind() == ErrorKind::AlreadyExists => match fs::read_to_string(path) {
            Ok(there) if there == text => Ok(()),
            _ => Err(error),
        },
        Err(error) => Err(error),
    };
    written.map_err(|error| {
        format!(
            "Não foi possível escrever {} em OPEN_FATURA_KEYS: {}.",
            path.file_name().unwrap_or_default().display(),
            error.kind()
        )
    })
}
