// SPDX-License-Identifier: AGPL-3.0-or-later
//! Takes the emails when trying the program, and sends none. The address says what the answer is, so that each screen can be
//! seen with the real program. It's only in the version with the made-up producer (`producer.rs`), and only if asked for.

use open_fatura_servidor::{Handed, Mailer, Message, Refusal, RefusedBecause};
use std::pin::Pin;
use std::time::Duration;
use tokio::time::sleep;

/// For someone to see that it's still going, and well before nobody waits for an answer any longer.
const SLOW: Duration = Duration::from_secs(5);

#[derive(Debug)]
pub(crate) struct ExampleMailer;

impl Mailer for ExampleMailer {
    fn address(&self) -> &'static str {
        "envios@programa.example"
    }

    fn send<'a>(
        &'a self,
        message: Message<'a>,
    ) -> Pin<Box<dyn Future<Output = Handed> + Send + 'a>> {
        Box::pin(async move {
            let to = message.to.to_ascii_lowercase();
            let (name, domain) = to.rsplit_once('@').unwrap_or_default();
            // No address of anyone ends like this (RFC 2606, 2).
            if !domain.ends_with(".example") {
                return refused(
                    RefusedBecause::Installation,
                    "Os emails são a fingir, e só para endereços acabados em .example.",
                );
            }
            match name {
                "aceita" => Handed::Accepted,
                "lento" => {
                    sleep(SLOW).await;
                    Handed::Accepted
                }
                "perde-se" => Handed::Unknown,
                "recusa" => refused(
                    RefusedBecause::Address,
                    "A fingir: o endereço foi recusado.",
                ),
                "mais-tarde" => {
                    refused(RefusedBecause::Later, "A fingir: o servidor está ocupado.")
                }
                "mensagem" => refused(
                    RefusedBecause::Message,
                    "A fingir: a mensagem foi recusada.",
                ),
                "instalacao" => refused(
                    RefusedBecause::Installation,
                    "A fingir: o servidor não deixou entrar.",
                ),
                _ => refused(
                    RefusedBecause::Installation,
                    "Os emails são a fingir. Antes da arroba, o endereço tem de ter aceita, lento, perde-se, recusa, \
                     mais-tarde, mensagem ou instalacao.",
                ),
            }
        })
    }
}

fn refused(because: RefusedBecause, detail: &str) -> Handed {
    Handed::Refused(Refusal {
        because,
        detail: detail.into(),
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;
    use tokio::time::timeout;
    use uuid::Uuid;

    async fn sent_to(to: &str) -> Handed {
        let message = Message {
            id: Uuid::nil(),
            from: "Empresa de Exemplo",
            reply_to: "respostas@empresa.example",
            to,
            subject: "Fatura",
            text: "Segue a fatura.",
            file_name: "fatura.pdf",
            pdf: b"%PDF",
        };
        ExampleMailer.send(message).await
    }

    fn why(handed: Handed) -> RefusedBecause {
        match handed {
            Handed::Refused(refusal) => refusal.because,
            other => panic!("{other:?}"),
        }
    }

    #[tokio::test]
    async fn the_address_says_what_happens() {
        assert_eq!(sent_to("aceita@loja.example").await, Handed::Accepted);
        assert_eq!(sent_to("Aceita@Loja.Example").await, Handed::Accepted);
        assert_eq!(sent_to("perde-se@loja.example").await, Handed::Unknown);
        for (name, because) in [
            ("recusa", RefusedBecause::Address),
            ("mais-tarde", RefusedBecause::Later),
            ("mensagem", RefusedBecause::Message),
            ("instalacao", RefusedBecause::Installation),
            // Written wrong, nobody takes it for one that went.
            ("aceite", RefusedBecause::Installation),
        ] {
            let handed = sent_to(&format!("{name}@loja.example")).await;
            assert_eq!(why(handed), because, "{name}");
        }
        let slow = timeout(SLOW / 50, sent_to("lento@loja.example")).await;
        assert!(slow.is_err());
    }

    /// Nobody can read that something went to an address that may be of someone.
    #[tokio::test]
    async fn an_address_that_can_exist_is_refused() {
        for to in [
            "aceita@loja.pt",
            "aceita@example.com",
            "aceita@loja.example.com",
            "aceita@lojaexample",
            "aceita@loja.example@loja.pt",
            "aceita",
        ] {
            assert_eq!(why(sent_to(to).await), RefusedBecause::Installation, "{to}");
        }
    }
}
