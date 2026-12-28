// SPDX-License-Identifier: AGPL-3.0-or-later
//! Who makes the program, for the header of training documents (Despacho n.º 8632/2014, 1.5). It isn't in the
//! configuration, because whoever installs the program can't put their own company there: the producer puts it
//! in the version that it hosts, which is never published. It isn't here either, or a changed version would
//! have our name.

use crate::log;
use open_fatura_servidor::Producer;
use std::collections::BTreeSet;

/// It can only be in a program for its own developers to try, and nothing else compiles. It isn't a
/// `compile_error!` because CodeQL reads the code with every feature, and would leave this file out.
#[cfg(feature = "example-producer")]
const _: () = assert!(
    cfg!(debug_assertions),
    "no version for others can have a made-up producer: build it without `example-producer`"
);

/// The NIF of the examples. Nobody has it.
const EXAMPLE_NIF: &str = "599999993";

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
        nif: EXAMPLE_NIF.into(),
        name: "Produtor Fictício".into(),
        address: "Rua de Exemplo, 1".into(),
        city: "Lisboa".into(),
        postal_code: "1000-001".into(),
    }
}

/// Made-up documents never mix with others, because nobody can take them away afterwards. A version without a
/// producer refuses them too: it would only be found out much later, when the first one with a producer
/// started, with other records already there.
///
/// Another real producer has to open new series (docs/duvidas-at.md, 6.14). That is still to be done: for now
/// the old ones go on, and the log says it.
pub(crate) fn check(before: &BTreeSet<String>, producer: &Producer) -> Result<(), String> {
    let others = before.iter().any(|nif| *nif != producer.nif);
    if producer.nif == EXAMPLE_NIF {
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
    if before.contains(EXAMPLE_NIF) {
        return Err(
            "A base de dados tem documentos de um produtor fictício, feitos por uma compilação para \
             experimentar. Para esta versão, use outro começo de nome em OPEN_FATURA_DATABASE: veja \
             docs/servidor-http.md, em Outra empresa."
                .into(),
        );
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
