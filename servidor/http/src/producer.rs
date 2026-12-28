// SPDX-License-Identifier: AGPL-3.0-or-later
//! Who makes the program, for the header of training documents (Despacho n.º 8632/2014, 1.5). It isn't in the
//! configuration, because whoever installs the program can't put their own company there: it's put in each
//! version when it's published. It isn't here either, or a changed version would have our name.

use crate::log;
use open_fatura_servidor::Producer;
use std::collections::BTreeSet;

/// It can only be in a program for its own developers to try.
#[cfg(all(feature = "example-producer", not(debug_assertions)))]
compile_error!(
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
        name: "Produtor de Exemplo".into(),
        address: "Rua de Exemplo, 1".into(),
        city: "Lisboa".into(),
        postal_code: "1000-001".into(),
    }
}

/// Made-up documents never mix with others, because nobody can take them away afterwards. Two real producers
/// can: a project can change hands, and stopping the program would leave its people without a way out.
pub(crate) fn check(before: &BTreeSet<String>, producer: &Producer) -> Result<(), String> {
    let others = before.iter().any(|nif| *nif != producer.nif);
    // Without a producer nothing is issued, so nothing mixes.
    if !producer.is_known() || !others {
        return Ok(());
    }
    if producer.nif == EXAMPLE_NIF {
        return Err(
            "Esta compilação tem um produtor fictício, e a base de dados tem documentos de uma versão \
             verdadeira. Crie outra base de dados para experimentar."
                .into(),
        );
    }
    if before.contains(EXAMPLE_NIF) {
        return Err(
            "A base de dados tem documentos de um produtor fictício, feitos por uma compilação para \
             experimentar. Crie outra base de dados para esta versão."
                .into(),
        );
    }
    log::note("the database has documents of a version made by someone else");
    Ok(())
}
