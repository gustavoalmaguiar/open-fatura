// SPDX-License-Identifier: AGPL-3.0-or-later
//! Who makes the program, for the header of training documents (Despacho n.º 8632/2014, 1.5). It isn't in the
//! configuration, because whoever installs the program can't put their own company there: the producer puts it
//! in the version that it hosts, which is never published. It isn't here either, or a changed version would
//! have our name.

use crate::log;
use open_fatura_servidor::{Keys, Producer, ReportKeys};
use std::collections::BTreeSet;

/// It can only be in a program for its own developers to try, and nothing else compiles. It isn't a
/// `compile_error!` because CodeQL reads the code with every feature, and would leave this file out.
#[cfg(feature = "example-producer")]
const _: () = assert!(
    cfg!(debug_assertions),
    "no version for others can have a made-up producer: build it without `example-producer`"
);

/// There is none yet, and then nothing can be issued, because the header would be blank.
#[cfg(not(feature = "example-producer"))]
pub(crate) fn producer() -> Producer {
    Producer {
        nif: String::new(),
        name: String::new(),
        address: String::new(),
        city: String::new(),
        postal_code: String::new(),
    }
}

/// A made-up one, to try the program.
#[cfg(feature = "example-producer")]
pub(crate) fn producer() -> Producer {
    log::note(
        "PRODUTOR FICTÍCIO: esta compilação é só para experimentar. Os documentos que emitir não servem \
         para nada, e a base de dados não pode ser usada por outra versão.",
    );
    Producer {
        nif: Producer::MADE_UP.into(),
        name: "Produtor Fictício".into(),
        address: "Rua de Exemplo, 1".into(),
        city: "Lisboa".into(),
        postal_code: "1000-001".into(),
    }
}

/// The public keys of whoever makes the program, in PEM, only for the reports that let a stopped company issue again. They are
/// here and not in the configuration, because whoever installs the program can't write the report (Decreto-Lei n.º 28/2019,
/// article 11(2)(c)). There is none yet, and then no report is taken.
const REPORT_KEYS: [&str; 0] = [];

/// It doesn't start with one of the tests.
pub(crate) fn report_keys() -> Result<ReportKeys, String> {
    let keys = ReportKeys::new(&REPORT_KEYS);
    keys.map_err(|_| "Uma das chaves dos relatos desta versão do programa não serve.".into())
}

/// Whether the documents are of a version with a made-up producer and this one isn't, or the other way around.
pub(crate) fn is_of_another_kind(before: &BTreeSet<String>, producer: &Producer) -> bool {
    before
        .iter()
        .any(|nif| (nif == Producer::MADE_UP) != producer.is_made_up())
}

/// Made-up documents never mix with others, because nobody can take them away afterwards. A version without a
/// producer refuses them too: it would only be found out much later, when the first one with a producer
/// started, with other records already there.
///
/// Another real producer has to open new series (docs/duvidas-at.md, 6.14). That is still to be done: for now
/// the old ones go on, and the log says it.
pub(crate) fn check(
    before: &BTreeSet<String>,
    producer: &Producer,
    keys: &Keys,
) -> Result<(), String> {
    let others = before.iter().any(|nif| *nif != producer.nif);
    if producer.is_made_up() {
        return if others {
            Err(
                "Esta compilação tem um produtor fictício, e a base de dados tem documentos de uma versão \
                 verdadeira. Para experimentar, use outro começo de nome em OPEN_FATURA_DATABASE: veja docs/servidor-http.md, em \
                 Outra empresa."
                    .into(),
            )
        } else {
            Ok(())
        };
    }
    if before.contains(Producer::MADE_UP) {
        return Err(
            "A base de dados tem documentos de um produtor fictício, feitos por uma compilação para \
             experimentar. Para esta versão, use outro começo de nome em OPEN_FATURA_DATABASE: veja \
             docs/servidor-http.md, em Outra empresa."
                .into(),
        );
    }
    // One without a producer signs nothing, and only shows what others signed.
    let mut refused = keys.iter().filter(|(_, key)| !producer.takes(key));
    if let Some((version, _)) = refused.next().filter(|_| producer.is_known()) {
        return Err(format!(
            "{version}.txt, em OPEN_FATURA_KEYS, é uma chave que só serve para testes, e esta versão do programa \
             só aceita as de quem a produz. Retire de lá esse ficheiro."
        ));
    }
    if !producer.is_known() {
        log::note(
            "Esta versão do programa é só para desenvolver e não emite documentos, porque não diz quem a \
             produz. Veja docs/servidor-http.md, em Quem produz o programa.",
        );
    } else if others {
        log::note("the database has documents of a version made by someone else");
    }
    Ok(())
}
