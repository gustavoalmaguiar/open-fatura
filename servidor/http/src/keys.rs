// SPDX-License-Identifier: AGPL-3.0-or-later
//! Getting the public keys back from the database, when the folder with them is lost. The folder is what says
//! which documents are right. If a key of the database was enough, whoever changed the documents there could
//! also change the key. So someone has to confirm it before the program takes it.

use crate::config::KeyPlace;
use crate::databases;
use crate::services::{CHECKS, Patience, for_checks, refused};
use open_fatura_motor::PublicKey;
use open_fatura_servidor::registered_keys;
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
    let database = databases::to_serve(&place.database, Patience::Little).await?;
    let mut checks = for_checks(&database).await?;
    let known = registered_keys(&mut checks).await;
    let known = known.map_err(|error| refused(&error, CHECKS))?;
    if known.is_empty() {
        return Err("A base de dados ainda não tem chaves, porque ninguém emitiu nada.".into());
    }
    let mut said = Vec::new();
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
