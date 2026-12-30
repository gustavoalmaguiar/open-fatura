// SPDX-License-Identifier: AGPL-3.0-or-later
//! Sends a document or a receipt by email, with the session of whoever asks. There is no queue: nothing goes when nobody
//! is there, nor after a copy of the database is put back.
//!
//! What matters most is that nobody gets two, and that nobody is told that something went if it may not have. So it's
//! written down before anyone speaks with the mail server, and whatever gets lost after that reads as "it may have gone".

use crate::access::{Session, begin_for};
use crate::document::sha256;
use crate::emails::{CannotSend, CustomerEmail};
use crate::integrity::Problem;
use crate::issue::{IssueError, Issuer, refuse};
use crate::print::{Kind, PrintRequest, PrintingProgram, euros};
use crate::writing::{finish_writing, writer};
use serde::{Deserialize, Serialize};
use sqlx::postgres::PgConnection;
use sqlx::types::Json;
use sqlx::{AssertSqlSafe, Row};
use std::fmt;
use std::pin::Pin;
use std::time::Duration;
use tokio::time::timeout;
use uuid::Uuid;

/// After this, nobody waits for the mail server any longer. It's well before the minute in which the database still takes
/// the answer (`waits_for_an_answer`).
const LONGEST: Duration = Duration::from_secs(40);
/// As in `sent_emails`.
const LONGEST_DETAIL: usize = 500;

/// Whoever hands the messages to a mail server.
pub trait Mailer: fmt::Debug + Send + Sync {
    /// What the customer sees as the sender, beside the name of the company.
    fn address(&self) -> &str;

    /// Tries once. It says that it went, or that it didn't, only when it's certain.
    fn send<'a>(
        &'a self,
        message: Message<'a>,
    ) -> Pin<Box<dyn Future<Output = Handed> + Send + 'a>>;
}

/// What goes to one person.
#[derive(Clone, Copy)]
pub struct Message<'a> {
    /// The mail server of the customer can use it to throw away a second one with the same.
    pub id: Uuid,
    /// The name beside the address of the sender.
    pub from: &'a str,
    pub reply_to: &'a str,
    pub to: &'a str,
    pub subject: &'a str,
    pub text: &'a str,
    pub file_name: &'a str,
    pub pdf: &'a [u8],
}

/// Nobody can write the address or the content somewhere by mistake.
impl fmt::Debug for Message<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Message({})", self.id)
    }
}

/// What the mail server did with a message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Handed {
    /// It took it, and has to deliver it or to say that it couldn't (RFC 5321, 6.1). It isn't proof that anyone got it.
    Accepted,
    /// It certainly didn't go.
    Refused(Refusal),
    /// The answer got lost. It may have gone.
    Unknown,
}

/// Why something didn't go.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Refusal {
    pub because: RefusedBecause,
    /// In Portuguese, for whoever runs the program. Never the words of the mail server, nor an address.
    pub detail: String,
}

/// Who can do something about it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RefusedBecause {
    /// The mail server doesn't take this address.
    Address,
    /// It's busy, or didn't answer in time.
    Later,
    /// It doesn't take this message, such as one that is too big.
    Message,
    /// The program can't get in, or can't trust the server.
    Installation,
}

/// What would go by email, and what already went.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Emails {
    /// Of everything below. Whoever sends says which one they saw.
    pub fingerprint: String,
    /// `None` if it can't go, and then `problems` says why.
    pub next: Option<NextEmail>,
    pub problems: Vec<EmailProblem>,
    /// The first one comes first.
    pub sent: Vec<SentEmail>,
    /// A copy of the database was put back after it was issued, and forgot what was sent since that copy was made.
    pub may_have_been_sent: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct NextEmail {
    pub to: String,
    /// It's for training, so it goes to the company and never to the customer.
    pub is_test: bool,
    /// Of the email of the customer.
    pub revision: i64,
    /// Nothing ever went to this customer at this address.
    pub is_new_address: bool,
    pub is_original: bool,
    pub from_name: String,
    pub from: String,
    pub reply_to: String,
    pub subject: String,
    pub text: String,
}

/// Something that someone sent, or tried to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SentEmail {
    pub id: Uuid,
    /// `None` if someone erased it.
    pub to: Option<String>,
    pub revision: i64,
    pub user_code: String,
    /// Seconds since 1970 (UTC).
    pub at: i64,
    pub is_original: bool,
    pub outcome: EmailOutcome,
    /// Only with [`EmailOutcome::Refused`].
    pub refused: Option<Refusal>,
    pub mistake: Option<EmailMistake>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EmailOutcome {
    /// Right now. After a minute it's one of the others.
    Sending,
    Accepted,
    Refused,
    /// It may have gone. It stays like this, because someone may have sent a second copy since then.
    Unknown,
}

/// It went to the wrong person.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EmailMistake {
    pub user_code: String,
    /// Seconds since 1970 (UTC).
    pub at: i64,
    /// From this day on, the address has to be erased.
    pub erase_from: String,
    /// Who erased it, and when.
    pub erased: Option<(String, i64)>,
}

/// Why a document can't go by email. Each one is another thing to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EmailProblem {
    /// Whoever installed the program didn't say which one to use.
    NoMailServer,
    /// The customers would have nowhere to answer.
    CompanyWithoutEmail,
    CompanyEmailFromACopy,
    /// It's of a final consumer.
    NoCustomerRecord,
    CustomerWithoutEmail,
    CustomerNotAsked,
    CustomerRefused,
    EmailFromACopy,
    Cancelled,
    /// There is no PDF of a recovered document yet, nor of whatever is about one.
    Recovered,
    StillSending,
}

impl From<CannotSend> for EmailProblem {
    fn from(why: CannotSend) -> Self {
        match why {
            CannotSend::NoEmail => Self::CustomerWithoutEmail,
            CannotSend::NotAsked => Self::CustomerNotAsked,
            CannotSend::Refused => Self::CustomerRefused,
            CannotSend::FromACopy => Self::EmailFromACopy,
        }
    }
}

/// What to send, and who asks for it.
#[derive(Debug, Clone, Copy)]
pub struct SendRequest<'a> {
    pub company: Uuid,
    pub session: &'a Session,
    /// Or the receipt.
    pub document: Uuid,
    /// Asking again with the same one never sends another. It only says what happened to that one.
    pub id: Uuid,
    /// [`Emails::fingerprint`], of what the person saw.
    pub seen: &'a str,
    /// The person said that the address is right. Only needed with [`NextEmail::is_new_address`].
    pub address_confirmed: bool,
}

/// How a row is read, from a table that is `e`.
const JSON: &str = "jsonb_build_object(
    'id', e.id, 'to', e.email, 'revision', e.revision, 'user_code', e.user_code, 'at', epoch(e.at),
    'is_original', e.is_original,
    'outcome', coalesce(e.outcome, case when waits_for_an_answer(e.outcome, e.at) then 'sending' else 'unknown' end),
    'refused', case when e.outcome = 'refused' then
        jsonb_build_object('because', e.because, 'detail', e.detail) end,
    'mistake', case when e.mistake_at is not null then jsonb_build_object(
        'user_code', e.mistake_by, 'at', epoch(e.mistake_at), 'erase_from', kept_until(e.mistake_at),
        'erased', case when e.erased_at is not null then
            jsonb_build_array(e.erased_by, epoch(e.erased_at)) end) end)";

/// What the message says of a document or of a receipt.
struct Facts {
    number: String,
    customer: Option<Uuid>,
    training: bool,
    is_cancelled: bool,
    is_original: bool,
    /// Seconds since 1970 (UTC).
    saved_at: i64,
    /// Such as `Total: 123,00 €, por pagar.`
    money: String,
}

/// With its article, for the middle of a sentence.
fn named(number: &str) -> &'static str {
    match number.split(' ').next().unwrap_or_default() {
        "FT" => "a fatura",
        "FR" => "a fatura-recibo",
        "NC" => "a nota de crédito",
        "ND" => "a nota de débito",
        "RG" => "o recibo",
        _ => "o documento",
    }
}

/// What the customer reads. Each part answers something that they would ask.
fn text(facts: &Facts, company: &str) -> String {
    let Facts { number, money, .. } = facts;
    let named = named(number);
    let mut parts = vec!["Bom dia,".to_string()];
    if facts.training {
        parts.push(
            "Isto é um teste. O documento em anexo é de formação e não tem valor, e o cliente não recebeu nada.".into(),
        );
    }
    let copy = if facts.is_original {
        ""
    } else {
        " É uma 2.ª via."
    };
    // As in `Empresa de Exemplo, Lda.`
    let stop = if company.ends_with('.') { "" } else { "." };
    parts.push(format!(
        "Em anexo, {named} {number}, de {company}{stop}{copy} {money}"
    ));
    // The answer is the proof that the VAT needs (Código do IVA, article 78(5), and Ofício-Circulado n.º 25131/2026,
    // example 2), so the number goes with it.
    parts.push(if number.starts_with("NC ") {
        format!(
            "Precisamos que responda a esta mensagem com estas palavras: Confirmamos a receção da nota de crédito {number}."
        )
    } else {
        "Se tiver alguma dúvida, responda a esta mensagem.".into()
    });
    parts.push("Se não era para si, avise-nos, respondendo, e apague-a.".into());
    parts.join("\n\n") + "\n"
}

/// A name in a header of a message is one line.
fn one_line(text: &str) -> String {
    text.split(|it: char| it.is_control() || it.is_whitespace())
        .filter(|it| !it.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// The name of the file with the PDF of a document. Its number only has letters, digits and a few signs, and `/` can't be
/// in the name of a file.
pub fn file_name(number: &str) -> String {
    format!("{}.pdf", number.replace([' ', '/'], "-"))
}

impl Issuer {
    /// What would go by email of a document, and what already went. It draws nothing, so the original stays where it is.
    pub async fn document_emails(
        &self,
        mailer: Option<&dyn Mailer>,
        request: PrintRequest<'_>,
    ) -> Result<Emails, IssueError> {
        self.emails(mailer, request, Kind::Document).await
    }

    /// The same for a receipt.
    pub async fn receipt_emails(
        &self,
        mailer: Option<&dyn Mailer>,
        request: PrintRequest<'_>,
    ) -> Result<Emails, IssueError> {
        self.emails(mailer, request, Kind::Receipt).await
    }

    /// Sends the PDF of a document, and says what happened. It isn't an error if the mail server refuses it: that is in
    /// [`Emails::sent`]. The document is issued, whatever happens here.
    pub async fn send_document(
        &self,
        program: &PrintingProgram,
        mailer: Option<&dyn Mailer>,
        request: SendRequest<'_>,
    ) -> Result<Emails, IssueError> {
        self.send(program, mailer, request, Kind::Document).await
    }

    /// The same for a receipt.
    pub async fn send_receipt(
        &self,
        program: &PrintingProgram,
        mailer: Option<&dyn Mailer>,
        request: SendRequest<'_>,
    ) -> Result<Emails, IssueError> {
        self.send(program, mailer, request, Kind::Receipt).await
    }

    /// An administrator says that it went to the wrong person. The first time is what counts.
    pub async fn mark_email_mistake(
        &self,
        company: Uuid,
        session: &Session,
        id: Uuid,
    ) -> Result<SentEmail, IssueError> {
        let mut tx = begin_for(&self.pool, company, session).await?;
        sqlx::query("select mark_email_mistake($1)")
            .bind(id)
            .execute(&mut *tx)
            .await?;
        let sent = one_sent(&mut tx, id).await?.ok_or(IssueError::NotFound)?;
        tx.commit().await?;
        Ok(sent)
    }

    /// An administrator erases the address of a mistake. Before its day, only if they say that they know it.
    pub async fn erase_sent_address(
        &self,
        company: Uuid,
        session: &Session,
        id: Uuid,
        before_the_day: bool,
    ) -> Result<SentEmail, IssueError> {
        let mut tx = begin_for(&self.pool, company, session).await?;
        let mistake = one_sent(&mut tx, id).await?.and_then(|it| it.mistake);
        let erased = sqlx::query("select erase_sent_address($1, $2)")
            .bind(id)
            .bind(before_the_day)
            .execute(&mut *tx)
            .await;
        if let Err(error) = erased {
            let rule = error.as_database_error().and_then(|it| it.constraint());
            return Err(match mistake {
                Some(it) if rule == Some("too_soon_to_erase") => {
                    IssueError::TooSoonToErase(it.erase_from)
                }
                _ => error.into(),
            });
        }
        let sent = one_sent(&mut tx, id).await?.ok_or(IssueError::NotFound)?;
        tx.commit().await?;
        Ok(sent)
    }

    async fn emails(
        &self,
        mailer: Option<&dyn Mailer>,
        request: PrintRequest<'_>,
        kind: Kind,
    ) -> Result<Emails, IssueError> {
        let company = request.company;
        let mut tx = begin_for(&self.pool, company, request.session).await?;
        match self
            .emails_in(&mut tx, mailer, kind, request.document)
            .await?
        {
            Ok((emails, _)) => Ok(emails),
            Err(problem) => Err(refuse(tx, company, problem).await?),
        }
    }

    async fn send(
        &self,
        program: &PrintingProgram,
        mailer: Option<&dyn Mailer>,
        request: SendRequest<'_>,
        kind: Kind,
    ) -> Result<Emails, IssueError> {
        let SendRequest {
            company,
            session,
            document,
            id,
            ..
        } = request;
        let to_print = PrintRequest {
            company,
            session,
            document,
        };
        let (next, number, pdf) = loop {
            let mut tx = begin_for(&self.pool, company, session).await?;
            writer(&mut tx).await?;
            let seen = match self.emails_in(&mut tx, mailer, kind, document).await? {
                Ok((emails, _)) => emails,
                Err(problem) => return Err(refuse(tx, company, problem).await?),
            };
            // Before anything else, or whoever lost the answer could hear that nothing went.
            if seen.sent.iter().any(|it| it.id == id) {
                return Ok(seen);
            }
            if one_sent(&mut tx, id).await?.is_some() {
                return Err(IssueError::NotFound);
            }
            if seen.fingerprint != request.seen {
                return Err(IssueError::EmailChanged);
            }
            let agreed = seen.fingerprint;
            let Some(next) = seen.next else {
                return Err(IssueError::CannotEmail(seen.problems));
            };
            if next.is_new_address && !request.address_confirmed {
                return Err(IssueError::AddressNotConfirmed);
            }
            tx.commit().await?;

            // As when printing, nothing is locked while the program draws it.
            let (tx, before) = self.look(to_print, kind).await?;
            tx.commit().await?;
            let pdf = program
                .run(&before.sheet()?)
                .await
                .map_err(IssueError::Printing)?;
            // From here on, whoever cancels, prints or sends it waits.
            let (mut tx, now) = self.look(to_print, kind).await?;
            let (again, facts) = match self.emails_in(&mut tx, mailer, kind, document).await? {
                Ok(it) => it,
                Err(problem) => return Err(refuse(tx, company, problem).await?),
            };
            if !now.is_like(&before) || again.fingerprint != agreed {
                // The start of the loop says what changed. This PDF is never given to anyone.
                continue;
            }
            // The database looks at all of it again, and nobody changes what the customer agreed to in the meantime.
            if let Some(customer) = facts.customer {
                CustomerEmail::lock(&mut tx, customer).await?;
            }
            sqlx::query(
                "insert into sent_emails
                     (company_id, id, document_id, receipt_id, customer_id, revision, email)
                 values (current_company(), $1, $2, $3, $4, $5, $6)",
            )
            .bind(id)
            .bind((kind == Kind::Document).then_some(document))
            .bind((kind == Kind::Receipt).then_some(document))
            .bind(facts.customer)
            .bind(next.revision)
            .bind(&next.to)
            .execute(&mut *tx)
            .await?;
            finish_writing(tx).await?;
            break (next, facts.number, pdf);
        };

        let handed = match mailer {
            Some(mailer) => {
                let message = Message {
                    id,
                    from: &next.from_name,
                    reply_to: &next.reply_to,
                    to: &next.to,
                    subject: &next.subject,
                    text: &next.text,
                    file_name: &file_name(&number),
                    pdf: &pdf,
                };
                // Whoever gives up halfway can't know how far it got.
                let handed = timeout(LONGEST, mailer.send(message)).await;
                handed.unwrap_or(Handed::Unknown)
            }
            // There is no message without one.
            None => return Err(IssueError::CannotEmail(vec![EmailProblem::NoMailServer])),
        };
        let mut tx = begin_for(&self.pool, company, session).await?;
        write_down(&mut tx, id, handed).await?;
        let emails = match self.emails_in(&mut tx, mailer, kind, document).await? {
            Ok((emails, _)) => emails,
            // What the mail server said is saved first.
            Err(problem) => return Err(refuse(tx, company, problem).await?),
        };
        tx.commit().await?;
        Ok(emails)
    }

    /// In a transaction that already started.
    async fn emails_in(
        &self,
        tx: &mut PgConnection,
        mailer: Option<&dyn Mailer>,
        kind: Kind,
        id: Uuid,
    ) -> Result<Result<(Emails, Facts), Problem>, IssueError> {
        let facts = match self.facts(tx, kind, id).await? {
            Ok(facts) => facts,
            Err(problem) => return Ok(Err(problem)),
        };
        let recovered = match kind {
            Kind::Document => "is_document_about_a_recovered_one($1)",
            Kind::Receipt => "is_receipt_about_a_recovered_one($1)",
        };
        // Safe, because the text is always written in the code. The seconds of what was issued have no fraction, so one that
        // was put back in the same second also counts.
        let row = sqlx::query(AssertSqlSafe(format!(
            "select c.name, c.email, company_email_is_from_a_copy() as is_from_a_copy,
                 {recovered} as is_recovered,
                 coalesce((
                     select max(r.at) from restorations r where r.company_id = current_company()
                 ) >= to_timestamp($2), false) as may_have_been_sent
             from companies c where c.id = current_company()"
        )))
        .bind(id)
        .bind(facts.saved_at)
        .fetch_one(&mut *tx)
        .await?;
        let company: String = row.try_get("name")?;
        let company = one_line(&company);
        let company_email: Option<String> = row.try_get("email")?;
        let sent = sent(tx, kind, id).await?;

        let mut problems = Vec::new();
        if facts.is_cancelled {
            problems.push(EmailProblem::Cancelled);
        }
        if row.try_get("is_recovered")? {
            problems.push(EmailProblem::Recovered);
        }
        if sent.iter().any(|it| it.outcome == EmailOutcome::Sending) {
            problems.push(EmailProblem::StillSending);
        }
        if mailer.is_none() {
            problems.push(EmailProblem::NoMailServer);
        }
        if company_email.is_none() {
            problems.push(EmailProblem::CompanyWithoutEmail);
        } else if row.try_get("is_from_a_copy")? {
            problems.push(EmailProblem::CompanyEmailFromACopy);
        }
        let customer = match facts.customer {
            Some(customer) => CustomerEmail::read(tx, customer).await?,
            None => None,
        };
        let address = match &customer {
            Some(customer) => customer.to_send().map_err(EmailProblem::from),
            None => Err(EmailProblem::NoCustomerRecord),
        };
        if let Err(why) = address {
            problems.push(why);
        }
        let next = match (mailer, company_email, address) {
            (Some(mailer), Some(reply_to), Ok((email, revision))) if problems.is_empty() => {
                // The database refuses anything else.
                let to = if facts.training {
                    reply_to.clone()
                } else {
                    email.to_string()
                };
                let is_known: bool = sqlx::query_scalar(
                    "select exists (
                         select from sent_emails where company_id = current_company() and customer_id = $1
                             and lower(email) = lower($2) and outcome is distinct from 'refused'
                     )",
                )
                .bind(facts.customer)
                .bind(&to)
                .fetch_one(&mut *tx)
                .await?;
                let test = if facts.training { "[Teste] " } else { "" };
                let named = named(&facts.number);
                let title = named.split_once(' ').map_or(named, |(_, name)| name);
                let mut letters = title.chars();
                let first = letters.next().map(|it| it.to_uppercase().to_string());
                let title = first.unwrap_or_default() + letters.as_str();
                Some(NextEmail {
                    is_test: facts.training,
                    revision,
                    is_new_address: !is_known,
                    is_original: facts.is_original,
                    from: mailer.address().into(),
                    subject: format!("{test}{title} {}, de {company}", facts.number),
                    text: text(&facts, &company),
                    from_name: company,
                    reply_to,
                    to,
                })
            }
            _ => None,
        };
        let may_have_been_sent = row.try_get("may_have_been_sent")?;
        Ok(Ok((
            Emails {
                fingerprint: sha256(&(id, &next, &problems, &sent, may_have_been_sent)),
                next,
                problems,
                sent,
                may_have_been_sent,
            },
            facts,
        )))
    }

    async fn facts(
        &self,
        tx: &mut PgConnection,
        kind: Kind,
        id: Uuid,
    ) -> Result<Result<Facts, Problem>, IssueError> {
        let amount = |it: &str| euros(it).map_err(|_| IssueError::CannotShow("a total"));
        if kind == Kind::Receipt {
            let shown = match self.show_receipt_in(tx, id).await? {
                None => return Err(IssueError::NotFound),
                Some(Err(problem)) => return Ok(Err(problem)),
                Some(Ok(shown)) => shown,
            };
            let receipt = shown.issued.receipt;
            let received = amount(&shown.totals.received)?;
            let is_only_tax = received == amount("0.00")?;
            return Ok(Ok(Facts {
                money: if is_only_tax {
                    let withheld = amount(&shown.totals.withheld)?;
                    format!("É só do imposto que reteve: {withheld}.")
                } else {
                    format!("Recebemos {received}.")
                },
                number: receipt.document_number,
                customer: receipt.customer_id,
                training: shown.training,
                is_cancelled: shown.issued.cancellation.is_some(),
                is_original: !shown.original_printed,
                saved_at: receipt.saved_at,
            }));
        }
        let shown = match self.show_in(tx, id).await? {
            None => return Err(IssueError::NotFound),
            Some(Err(problem)) => return Ok(Err(problem)),
            Some(Ok(shown)) => shown,
        };
        let document = shown.issued.document;
        let total = amount(&document.gross)?;
        // It can have nothing to pay because of a credit note, so only an invoice-receipt says that it was paid.
        let owed = shown.outstanding.as_deref().map(amount).transpose()?;
        let money = match owed {
            _ if document.document_number.starts_with("FR ") => format!("Total: {total}, já pago."),
            None => format!("Total: {total}."),
            Some(owed) if owed == total => format!("Total: {total}, por pagar."),
            Some(owed) if owed == amount("0.00")? => {
                format!("Total: {total}. Não falta pagar nada.")
            }
            Some(owed) => format!("Total: {total}. Falta pagar {owed}."),
        };
        Ok(Ok(Facts {
            money,
            number: document.document_number,
            customer: document.customer_id,
            training: shown.training,
            is_cancelled: shown.issued.cancellation.is_some(),
            is_original: !shown.original_printed,
            saved_at: document.saved_at,
        }))
    }
}

/// Everything that was sent of one, the first one first.
async fn sent(tx: &mut PgConnection, kind: Kind, id: Uuid) -> Result<Vec<SentEmail>, sqlx::Error> {
    let of = match kind {
        Kind::Document => "document_id",
        Kind::Receipt => "receipt_id",
    };
    // Safe, because the text is always written in the code.
    let sent = AssertSqlSafe(format!(
        "select {JSON} from sent_emails e where e.company_id = current_company() and e.{of} = $1
         order by e.at, e.id"
    ));
    let sent: Vec<Json<SentEmail>> = sqlx::query_scalar(sent).bind(id).fetch_all(tx).await?;
    Ok(sent.into_iter().map(|Json(it)| it).collect())
}

async fn one_sent(tx: &mut PgConnection, id: Uuid) -> Result<Option<SentEmail>, sqlx::Error> {
    // Safe, because the text is always written in the code.
    let sent = AssertSqlSafe(format!(
        "select {JSON} from sent_emails e where e.company_id = current_company() and e.id = $1"
    ));
    let sent: Option<Json<SentEmail>> =
        sqlx::query_scalar(sent).bind(id).fetch_optional(tx).await?;
    Ok(sent.map(|Json(it)| it))
}

/// If it comes too late, nothing changes: someone may already have read that nobody knows.
async fn write_down(tx: &mut PgConnection, id: Uuid, handed: Handed) -> Result<(), sqlx::Error> {
    let (outcome, refusal) = match handed {
        Handed::Accepted => ("accepted", None),
        Handed::Unknown => ("unknown", None),
        Handed::Refused(refusal) => ("refused", Some(refusal)),
    };
    let detail = refusal.as_ref().map(|it| {
        let detail: String = it.detail.chars().take(LONGEST_DETAIL).collect();
        if detail.is_empty() {
            "O servidor de email não disse porquê.".into()
        } else {
            detail
        }
    });
    sqlx::query(
        "update sent_emails set outcome = $2, because = $3::jsonb #>> '{}', detail = $4
         where company_id = current_company() and id = $1 and waits_for_an_answer(outcome, at)",
    )
    .bind(id)
    .bind(outcome)
    .bind(refusal.map(|it| Json(it.because)))
    .bind(detail)
    .execute(tx)
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The logs of the program are read by whoever runs it, who may be someone else.
    #[test]
    fn a_message_never_shows_what_it_says() {
        let message = Message {
            id: Uuid::nil(),
            from: "Empresa",
            reply_to: "empresa@exemplo.pt",
            to: "cliente@exemplo.pt",
            subject: "Fatura",
            text: "segredo",
            file_name: "FT-A-1.pdf",
            pdf: b"segredo",
        };
        assert_eq!(format!("{message:?}"), format!("Message({})", Uuid::nil()));
    }
}
