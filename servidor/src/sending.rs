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
use crate::issue::{IssueError, Issuer, refuse, refuse_newer};
use crate::letters::is_hidden;
use crate::print::{Kind, PrintRequest, PrintingProgram, euros};
use crate::writing::{finish_writing, writer};
use serde::{Deserialize, Serialize};
use sqlx::postgres::PgConnection;
use sqlx::types::Json;
use sqlx::{AssertSqlSafe, Row};
use std::fmt;
use std::pin::Pin;
use std::time::Duration;
use tokio::time::{Instant, timeout, timeout_at};
use uuid::Uuid;

/// From when it's written down until nobody waits for the mail server any longer. With what [`WRITING_TAKES`], it's well
/// before the minute in which nobody can cancel the document or send another (`waits_for_an_answer`).
const LONGEST: Duration = Duration::from_secs(40);
/// With less than this, a message isn't handed over at all.
const ENOUGH: Duration = Duration::from_secs(30);
/// For what the mail server said to be saved. After that it goes on being unknown.
const WRITING_TAKES: Duration = Duration::from_secs(10);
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
    /// Nothing went to this customer at this address since the last mistake, if there was one. It isn't in the fingerprint: it
    /// asks for a confirmation of its own, and the first invoice that goes would make whoever has the others open look at them
    /// again.
    #[serde(skip)]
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
    /// Everything that someone said about it, the first one first.
    pub marks: Vec<EmailMark>,
    /// From this day on, an administrator can erase the address. Of a mistake, also before.
    pub erase_from: String,
    /// Who erased it, and when.
    pub erased: Option<(String, i64)>,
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
}

/// What someone said about where it went.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EmailMark {
    /// If not, that it was right.
    pub is_mistake: bool,
    pub user_code: String,
    /// Seconds since 1970 (UTC).
    pub at: i64,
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

impl SendRequest<'_> {
    /// Whether someone still has to say that the address is right.
    fn needs_confirmation(&self, next: Option<&NextEmail>) -> bool {
        !self.address_confirmed && next.is_none_or(|it| it.is_new_address)
    }
}

/// What comes before the message leaves.
#[derive(Debug)]
pub enum ToSend<'a> {
    /// Someone already asked for this one, and this is what happened to it.
    Done(Box<Emails>),
    /// It's written down that it goes. [`Issuer::hand_over`] has to come right after.
    Ready(Box<ReadyEmail<'a>>),
}

/// A message that is written down and still didn't leave.
pub struct ReadyEmail<'a> {
    mailer: &'a dyn Mailer,
    company: Uuid,
    session: &'a Session,
    document: Uuid,
    kind: Kind,
    next: NextEmail,
    file_name: String,
    pdf: Vec<u8>,
    /// What there was before, and the new one.
    seen: Emails,
    this: SentEmail,
    /// Right before it was written down. The minute of the database counts from then, and not from when it was saved, which
    /// can take long.
    since: Instant,
}

/// As with [`Message`].
impl fmt::Debug for ReadyEmail<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ReadyEmail({})", self.this.id)
    }
}

/// How a row is read, from a table that is `e`.
pub(crate) const JSON: &str = "jsonb_build_object(
    'id', e.id, 'to', e.email, 'revision', e.revision, 'user_code', e.user_code, 'at', epoch(e.at),
    'is_original', e.is_original,
    'outcome', coalesce(e.outcome, case when waits_for_an_answer(e.outcome, e.at) then 'sending' else 'unknown' end),
    'refused', case when e.outcome = 'refused' then
        jsonb_build_object('because', e.because, 'detail', e.detail) end,
    'mistake', case when e.mistake_at is not null then jsonb_build_object(
        'user_code', e.mistake_by, 'at', epoch(e.mistake_at)) end,
    'marks', (
        select coalesce(jsonb_agg(jsonb_build_object(
            'is_mistake', l.action = 'marked an email as a mistake', 'user_code', l.user_code, 'at', epoch(l.at)
        ) order by l.at, l.id), '[]')
        from audit_log l where l.company_id = e.company_id and l.details ->> 'email_id' = e.id::text
            and l.action in ('marked an email as a mistake', 'said that an email was right')
    ),
    'erase_from', address_kept_until(e),
    'erased', case when e.erased_at is not null then jsonb_build_array(e.erased_by, epoch(e.erased_at)) end)";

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
fn text(facts: &Facts, company: &str, nif: &str) -> String {
    let Facts { number, money, .. } = facts;
    let named = named(number);
    let mut parts = vec!["Bom dia,".to_string()];
    if facts.training {
        parts.push(
            "Isto é um teste. Não pague nada. O documento em anexo é de formação e não tem valor, e o cliente não recebeu nada.".into(),
        );
    }
    let copy = if facts.is_original {
        ""
    } else {
        " É uma 2.ª via."
    };
    // With the NIF, because whoever asks for money from an address that nobody knows looks like a fraud.
    parts.push(format!(
        "Em anexo, {named} {number}, de {company}, NIF {nif}.{copy} {money}"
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

/// A name in a header of a message is one line, and has nothing that nobody sees or that turns what comes next around.
fn one_line(text: &str) -> String {
    let words = text
        .split(char::is_whitespace)
        .map(|it| it.chars().filter(|it| !is_hidden(*it)).collect::<String>());
    let words: Vec<_> = words.filter(|it| !it.is_empty()).collect();
    words.join(" ")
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

    /// Draws the PDF of a document, and writes down that it goes by email. Nothing left yet, so whatever goes wrong here is an
    /// error.
    pub async fn prepare_document<'a>(
        &self,
        program: &PrintingProgram,
        mailer: Option<&'a dyn Mailer>,
        request: SendRequest<'a>,
    ) -> Result<ToSend<'a>, IssueError> {
        self.prepare_email(program, mailer, request, Kind::Document)
            .await
    }

    /// The same for a receipt.
    pub async fn prepare_receipt<'a>(
        &self,
        program: &PrintingProgram,
        mailer: Option<&'a dyn Mailer>,
        request: SendRequest<'a>,
    ) -> Result<ToSend<'a>, IssueError> {
        self.prepare_email(program, mailer, request, Kind::Receipt)
            .await
    }

    /// Hands the message to the mail server, and says what happened. It's never an error: the document is issued, and if
    /// anything goes wrong from here on, nobody can say that it didn't go.
    pub async fn hand_over(&self, ready: ReadyEmail<'_>) -> Emails {
        let ReadyEmail { next, .. } = &ready;
        let until = ready.since + LONGEST;
        let handed = if until.saturating_duration_since(Instant::now()) < ENOUGH {
            // The document could be cancelled, or sent again, while this one was still on its way.
            Handed::Refused(Refusal {
                because: RefusedBecause::Later,
                detail: "A base de dados demorou, e a mensagem não chegou a ser entregue ao servidor de email.".into(),
            })
        } else {
            let message = Message {
                id: ready.this.id,
                from: &next.from_name,
                reply_to: &next.reply_to,
                to: &next.to,
                subject: &next.subject,
                text: &next.text,
                file_name: &ready.file_name,
                pdf: &ready.pdf,
            };
            // Whoever gives up halfway can't know how far it got.
            let handed = timeout_at(until, ready.mailer.send(message)).await;
            handed.unwrap_or(Handed::Unknown)
        };
        let saved = timeout(WRITING_TAKES, self.save_answer(&ready, handed)).await;
        if let Ok(Ok(emails)) = saved {
            return emails;
        }
        // It isn't saved, or nobody could read it: the database went away, or the person can't write here any more. Until
        // someone looks again, this is all that is certain.
        let ReadyEmail {
            document,
            mut seen,
            mut this,
            ..
        } = ready;
        this.outcome = EmailOutcome::Unknown;
        seen.next = None;
        seen.problems = vec![EmailProblem::StillSending];
        seen.sent.push(this);
        Emails {
            fingerprint: fingerprint(document, &seen),
            ..seen
        }
    }

    async fn save_answer(
        &self,
        ready: &ReadyEmail<'_>,
        handed: Handed,
    ) -> Result<Emails, IssueError> {
        let mut tx = begin_for(&self.pool, ready.company, ready.session).await?;
        write_down(&mut tx, ready.this.id, handed).await?;
        tx.commit().await?;
        let request = PrintRequest {
            company: ready.company,
            session: ready.session,
            document: ready.document,
        };
        self.emails(Some(ready.mailer), request, ready.kind).await
    }

    /// An administrator says that it went to the wrong person. `marks` is how many [`SentEmail::marks`] they saw. While it's a
    /// mistake, asking again gives the same.
    pub async fn mark_email_mistake(
        &self,
        company: Uuid,
        session: &Session,
        id: Uuid,
        marks: i64,
    ) -> Result<SentEmail, IssueError> {
        let say = "select mark_email_mistake($1, $2)";
        self.say_of_an_email(company, session, (id, marks), say)
            .await
    }

    /// Takes the mark away, with the revision of [`Self::mark_email_mistake`].
    pub async fn take_back_email_mistake(
        &self,
        company: Uuid,
        session: &Session,
        id: Uuid,
        marks: i64,
    ) -> Result<SentEmail, IssueError> {
        let say = "select take_back_email_mistake($1, $2)";
        self.say_of_an_email(company, session, (id, marks), say)
            .await
    }

    async fn say_of_an_email(
        &self,
        company: Uuid,
        session: &Session,
        (id, marks): (Uuid, i64),
        say: &'static str,
    ) -> Result<SentEmail, IssueError> {
        let mut tx = begin_for(&self.pool, company, session).await?;
        refuse_newer(&mut tx).await?;
        let said = sqlx::query(say).bind(id).bind(marks).execute(&mut *tx);
        if let Err(error) = said.await {
            let rule = error.as_database_error().and_then(|it| it.constraint());
            return Err(match rule {
                Some("address_erased") => IssueError::AddressErased,
                Some("access_of_the_last_revision") => IssueError::MarkedMeanwhile,
                _ => error.into(),
            });
        }
        let sent = one_sent(&mut tx, id).await?.ok_or(IssueError::NotFound)?;
        tx.commit().await?;
        Ok(sent)
    }

    /// An administrator erases an address from its day on. The one of a mistake also before, if they say that they know it.
    pub async fn erase_sent_address(
        &self,
        company: Uuid,
        session: &Session,
        id: Uuid,
        before_the_day: bool,
    ) -> Result<SentEmail, IssueError> {
        let mut tx = begin_for(&self.pool, company, session).await?;
        refuse_newer(&mut tx).await?;
        let erased = sqlx::query("select erase_sent_address($1, $2)")
            .bind(id)
            .bind(before_the_day)
            .execute(&mut *tx)
            .await;
        if let Err(error) = erased {
            let rule = error.as_database_error().and_then(|it| it.constraint());
            // As it is by now: someone may have said meanwhile that it was right.
            tx.rollback().await?;
            let mut tx = begin_for(&self.pool, company, session).await?;
            let day = one_sent(&mut tx, id).await?.map(|it| it.erase_from);
            return Err(match (rule, day) {
                (Some("too_soon_to_erase"), Some(day)) => IssueError::TooSoonToErase(day),
                (Some("not_a_mistake"), Some(day)) => IssueError::NotAMistake(day),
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

    async fn prepare_email<'a>(
        &self,
        program: &PrintingProgram,
        mailer: Option<&'a dyn Mailer>,
        request: SendRequest<'a>,
        kind: Kind,
    ) -> Result<ToSend<'a>, IssueError> {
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
        loop {
            let mut tx = begin_for(&self.pool, company, session).await?;
            writer(&mut tx).await?;
            let seen = match self.emails_in(&mut tx, mailer, kind, document).await? {
                Ok((emails, _)) => emails,
                Err(problem) => return Err(refuse(tx, company, problem).await?),
            };
            // Before anything else, or whoever lost the answer could hear that nothing went.
            if seen.sent.iter().any(|it| it.id == id) {
                return Ok(ToSend::Done(Box::new(seen)));
            }
            if one_sent(&mut tx, id).await?.is_some() {
                return Err(IssueError::NotFound);
            }
            if seen.fingerprint != request.seen {
                return Err(IssueError::EmailChanged);
            }
            let agreed = seen.fingerprint;
            let (Some(next), Some(mailer)) = (seen.next, mailer) else {
                return Err(IssueError::CannotEmail(seen.problems));
            };
            // Before drawing anything, because it would be for nothing.
            if request.needs_confirmation(Some(&next)) {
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
            let (again, facts) = match self
                .emails_in(&mut tx, Some(mailer), kind, document)
                .await?
            {
                Ok(it) => it,
                Err(problem) => return Err(refuse(tx, company, problem).await?),
            };
            if !now.is_like(&before) || again.fingerprint != agreed {
                // The start of the loop says what changed. This PDF is never given to anyone.
                continue;
            }
            // It isn't in the fingerprint, and someone may have said in the meantime that another document went to the wrong
            // person there.
            if request.needs_confirmation(again.next.as_ref()) {
                return Err(IssueError::AddressNotConfirmed);
            }
            // The database looks at all of it again, and nobody changes what the customer agreed to in the meantime.
            if let Some(customer) = facts.customer {
                CustomerEmail::lock(&mut tx, customer).await?;
            }
            let since = Instant::now();
            // Safe, because the text is always written in the code.
            let write = AssertSqlSafe(format!(
                "insert into sent_emails as e
                     (company_id, id, document_id, receipt_id, customer_id, revision, email)
                 values (current_company(), $1, $2, $3, $4, $5, $6) returning {JSON}"
            ));
            let Json(this): Json<SentEmail> = sqlx::query_scalar(write)
                .bind(id)
                .bind((kind == Kind::Document).then_some(document))
                .bind((kind == Kind::Receipt).then_some(document))
                .bind(facts.customer)
                .bind(next.revision)
                .bind(&next.to)
                .fetch_one(&mut *tx)
                .await?;
            finish_writing(tx).await?;
            return Ok(ToSend::Ready(Box::new(ReadyEmail {
                mailer,
                company,
                session,
                document,
                kind,
                next,
                file_name: file_name(&facts.number),
                pdf,
                seen: again,
                this,
                since,
            })));
        }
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
            "select c.name, c.nif, c.email, company_email_is_from_a_copy() as is_from_a_copy,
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
                    // What went to the wrong person doesn't count, nor does anything before someone said it. Once its address
                    // was erased, nobody knows which one it was.
                    "select exists (
                         select from sent_emails e where e.company_id = current_company() and e.customer_id = $1
                             and lower(e.email) = lower($2) and e.outcome is distinct from 'refused'
                             and e.at > coalesce((
                                 select max(m.mistake_at) from sent_emails m
                                 where m.company_id = current_company() and m.customer_id = $1
                                     and (m.email is null or lower(m.email) = lower($2))
                             ), '-infinity')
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
                    text: text(&facts, &company, row.try_get("nif")?),
                    from_name: company,
                    reply_to,
                    to,
                })
            }
            _ => None,
        };
        let may_have_been_sent = row.try_get("may_have_been_sent")?;
        let emails = Emails {
            fingerprint: String::new(),
            next,
            problems,
            sent,
            may_have_been_sent,
        };
        Ok(Ok((
            Emails {
                fingerprint: fingerprint(id, &emails),
                ..emails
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
            // Nobody pays a credit note. What was cancelled never goes.
            None => format!("Creditámos-lhe {total}."),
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

/// Of everything that a person sees before sending.
fn fingerprint(document: Uuid, seen: &Emails) -> String {
    let Emails {
        fingerprint: _,
        next,
        problems,
        sent,
        may_have_been_sent,
    } = seen;
    sha256(&(document, next, problems, sent, may_have_been_sent))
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

pub(crate) async fn one_sent(
    tx: &mut PgConnection,
    id: Uuid,
) -> Result<Option<SentEmail>, sqlx::Error> {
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

    /// With them, `Loja <certo@exemplo.pt>` could look like an address that it isn't.
    #[test]
    fn a_name_is_one_line_that_reads_the_right_way() {
        for (name, expected) in [
            ("Empresa de Exemplo, Lda.", "Empresa de Exemplo, Lda."),
            (
                "  Loja\r\nBcc: outro@exemplo.pt\t ",
                "Loja Bcc: outro@exemplo.pt",
            ),
            ("Loja\u{202e}tp.olpmexe\u{202c}", "Lojatp.olpmexe"),
            ("Lo\u{200b}ja\u{2066} do \u{2069}Zé\u{200f}", "Loja do Zé"),
            ("Loja\u{2028}do Zé\u{a0}e filhos", "Loja do Zé e filhos"),
            ("\u{200e}", ""),
        ] {
            assert_eq!(one_line(name), expected);
        }
    }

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
