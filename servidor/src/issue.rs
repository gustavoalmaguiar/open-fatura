// SPDX-License-Identifier: AGPL-3.0-or-later
use crate::access::{Session, begin_for};
use crate::document::{Document, DocumentTax, Issued, MotorLine};
use crate::draft::{Draft, DraftCustomer};
use crate::integrity::{Keys, Problem, Stored};
use crate::letters::{blank_field, unprintable};
use crate::mode::Mode;
use crate::paid::{Sale, same_money};
use crate::print::{PrintingError, new_sheet};
use crate::problem::FieldProblem;
use crate::reading::ShownDocument;
use crate::receipt::sum;
use crate::records::lacks_name;
use crate::recover::{Original, OriginalError, has_recovered, log_original};
use crate::rows::Rows;
use crate::saft::{is_generated, product, with_invoice};
use crate::sending::EmailProblem;
use crate::sheet::{Facts, KeptSheet};
use crate::signer::{SignerError, SigningProgram};
use crate::warning::{DocumentWarning, unusual_rates};
use crate::writing::begin_to_issue;
use open_fatura_motor::saft::{Address, InvoiceStatus, InvoiceType, SaftError};
use open_fatura_motor::{
    Amounts, Clock, Decimal, DocumentNumber, ExemptionReason, LastDocument, NextDocument,
    NumberingError, PublicKey, QrError, QrFields, SeriesState, SignedFields, Totals,
};
use sqlx::postgres::{PgConnection, PgPool, PgRow};
use sqlx::types::Json;
use sqlx::{AssertSqlSafe, Executor, Postgres, Row, Transaction};
use std::collections::BTreeSet;
use std::{error, fmt, io};
use uuid::Uuid;

/// Why a document wasn't issued. No number was used, and the draft is still there.
#[derive(Debug)]
pub enum IssueError {
    /// The company has no such draft, and no document that came from it.
    NotFound,
    /// The draft isn't the one that the user saw any more. Show it again.
    DraftChanged,
    /// There is no session, or it ended.
    SignedOut,
    /// Someone asked for another password, and nothing else works before that.
    MustChangePassword,
    /// The person isn't in the company, or has left it. The same for a company that doesn't exist.
    UnknownUser,
    /// Only administrators can cancel documents. Whoever only reads can export them, as administrators
    /// do, but can't issue.
    NotAllowed,
    /// Someone has to say that the customer doesn't have the original (AT, frequently asked question
    /// 2764).
    OriginalNotRecovered,
    /// Someone took the original after whoever cancels saw that nobody had it.
    OriginalWasPrinted,
    SeriesClosed,
    /// This version of the program doesn't say who makes it, and the header of a training document would be
    /// blank (Despacho n.º 8632/2014, 1.5). So would the one of a SAF-T file.
    NoProducer,
    /// A series isn't for training, or has a certificate. This version of the program knows no others.
    OnlyTraining,
    /// The series is from before the program had a certificate, and nothing new goes there.
    SeriesBeforeCertificate,
    /// Somebody deleted the draft, and it doesn't come back.
    DraftDeleted,
    /// Nobody chose the customer of the draft, not even a final consumer.
    CustomerMissing,
    /// Only invoices (`FT`), credit notes (`NC`) and debit notes (`ND`) can be issued for now.
    UnsupportedType(String),
    /// The note doesn't fit in its invoice.
    CannotCorrect(CorrectionError),
    /// The document has notes that still count. They have to be cancelled first (Despacho n.º
    /// 8632/2014, 3.3.8).
    HasCorrections,
    /// The document has receipts that still count. They have to be cancelled first, which is our choice
    /// (docs/duvidas-at.md, 5.12).
    HasReceipts,
    /// Later notes over the same invoice count with this one. They have to be cancelled first.
    HasLaterNotes,
    /// Someone is sending it by email, so nobody knows yet if the customer has the original.
    BeingSent,
    /// It can't go by email, for all of these.
    CannotEmail(Vec<EmailProblem>),
    /// What would go by email, or what already went, isn't what the person saw. Nothing was sent.
    EmailChanged,
    /// Nothing ever went to this address, or it was a mistake, and nobody said that it's the right one.
    AddressNotConfirmed,
    /// Nobody said that it went to the wrong person, so its address stays until this day.
    NotAMistake(String),
    /// The address is kept until this day.
    TooSoonToErase(String),
    /// The mark of a mistake can't be taken away from an email without its address.
    AddressErased,
    /// The email has no mark, for `MistakeHandled`. For `CustomerHasIt`, it was accepted, is still going, or its
    /// mark isn't settled.
    NothingToSettle,
    /// The email has another number of marks by now.
    MarkedMeanwhile,
    /// The invoice with this number came after this credit note, in the place of the one that was wrong. The sale
    /// would have two invoices without the note.
    HasReplacement(String),
    /// Someone has to confirm all of these. Ask again with them in `confirmed`.
    NeedsConfirmation {
        warnings: Vec<DocumentWarning>,
        /// What each one is about. There can be several lines for the same one.
        details: Vec<FieldProblem>,
    },
    Numbering(NumberingError),
    /// It can't take the place of a document that was lost.
    Original(OriginalError),
    /// Something in the draft isn't valid. It has the SAF-T name of the field.
    Invalid(SaftError),
    /// The document would be left without a QR code.
    Qr(QrError),
    Signer(SignerError),
    /// A document that already exists was signed with a key that nobody gave to the program, so nothing
    /// says whether it's intact. It's a mistake in the settings, and asking again changes nothing.
    UnknownKey(u32),
    /// Another key already signed documents with this version. A new key always has a new number
    /// (Despacho n.º 8632/2014, 2.1.3).
    KeyReused,
    /// What was about to be issued couldn't be read, so nothing was. This says why, for the log, and has nothing of the
    /// document.
    CannotShow(&'static str),
    /// The version signed documents before the database kept which key each one is, and no document proved it
    /// yet. [`Checker::wrong_keys`](crate::Checker::wrong_keys) looks for one.
    KeyNotProved,
    /// A document of the company was changed after it was issued. The company can't issue anything
    /// until there is a technical report (Decreto-Lei n.º 28/2019, article 11(2)(c)).
    Stopped,
    /// Its series could repeat numbers, until [`use_restored_copy`](crate::use_restored_copy).
    RestoredCopy,
    /// A newer version of the program changed the tables, and this one can't tell if the documents are as they were issued.
    NewerDatabase,
    /// The customer or a product changed at the same time, or the series is too busy. Try again.
    Busy,
    /// It doesn't say where a list goes on.
    InvalidCursor,
    /// It has a character that no text can have.
    InvalidSearch,
    /// Its PDF couldn't show these characters, such as an emoji. Nothing was issued. If they are in the
    /// name of a customer with documents and no NIF, that name can't change any more, and it takes a new
    /// customer.
    CannotPrint(String),
    /// The document exists, but there is no PDF of it.
    Printing(PrintingError),
    /// This day of a proposal isn't one.
    InvalidDay(&'static str),
    /// There is no such year or month, or it hasn't started yet.
    InvalidPeriod,
    /// The period has no documents, and no receipts either. There is no file, or someone could take an empty one
    /// for what the AT asks when a company issued nothing (Decreto-Lei n.º 198/2012, article 3(9)).
    NothingToExport,
    /// The file to export couldn't be written.
    File(io::Error),
    /// If the connection was lost, the document may have been issued. Asking again tells.
    Database(sqlx::Error),
}

/// Why a credit or debit note can't correct an invoice. The database is what decides, in
/// `check_correction`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CorrectionError {
    /// Notes can't be corrected with another note. They are cancelled.
    NotAnInvoice,
    Cancelled,
    /// The credit notes already took all of its value.
    AlreadyCredited,
    /// A note is in a series with the same VAT scheme as its invoice.
    OtherVatScheme,
    BeforeInvoice,
    /// A credit note has to say if the units came back, or if only the price is lower. In a debit
    /// note they never do.
    ReturnOrDiscount,
    NoQuantity,
    /// The units stay with the customer at the same price.
    ChangesNothing,
    /// More units than the ones that were sold, or that can still come back. In a debit note, more
    /// than the ones that are still with the customer.
    TooMuchQuantity,
    PriceTooHigh,
    /// More than what's left of a line, after the discounts and the returns that it already had.
    TooMuchValue,
    /// Each note rounds its own base and VAT, so the last one may not fit, although the units and the
    /// price do. A lower price usually does (docs/duvidas-at.md, 7.1).
    TooMuchInTotal,
    /// A note that corrects the VAT has each line of the invoice once, and nothing else.
    OnlyVat,
    /// The line already has the rate it should have.
    SameRate,
    /// Too much VAT goes in a credit note, and too little in a debit note.
    OtherKindOfNote,
    /// The line has a debit note, which would stay with the wrong rate. It has to be cancelled first.
    DebitedBefore,
    /// Around a correction of the VAT, the dates of the notes are in the order they were issued.
    BeforeOtherNotes,
    /// What a final consumer paid already had the VAT that is missing, unless the price was agreed or
    /// announced without it (Ofício-Circulado n.º 25131/2026, points 59 to 61).
    VatInPrice,
    /// The invoice has another in its place, and that one is what counts.
    Replaced,
}

impl CorrectionError {
    fn from_constraint(name: &str) -> Option<Self> {
        Some(match name {
            "correction_of_invoice" => Self::NotAnInvoice,
            "correction_of_active" => Self::Cancelled,
            "correction_of_something_left" => Self::AlreadyCredited,
            "correction_in_scheme" => Self::OtherVatScheme,
            "correction_after_invoice" => Self::BeforeInvoice,
            "correction_returns_units" => Self::ReturnOrDiscount,
            "correction_has_quantity" => Self::NoQuantity,
            "correction_changes_something" => Self::ChangesNothing,
            "correction_within_quantity" => Self::TooMuchQuantity,
            "correction_within_price" => Self::PriceTooHigh,
            "correction_within_value" => Self::TooMuchValue,
            "correction_within_total" => Self::TooMuchInTotal,
            "correction_only_of_vat" => Self::OnlyVat,
            "correction_of_rate" => Self::SameRate,
            "correction_in_right_note" => Self::OtherKindOfNote,
            "correction_before_debits" => Self::DebitedBefore,
            "correction_in_order" => Self::BeforeOtherNotes,
            "correction_of_current" => Self::Replaced,
            _ => return None,
        })
    }
}

impl CorrectionError {
    /// The name that programs use. It never changes.
    pub fn code(self) -> &'static str {
        match self {
            Self::NotAnInvoice => "not_an_invoice",
            Self::Cancelled => "invoice_cancelled",
            Self::AlreadyCredited => "already_credited",
            Self::OtherVatScheme => "other_vat_scheme",
            Self::BeforeInvoice => "before_invoice",
            Self::ReturnOrDiscount => "return_or_discount",
            Self::NoQuantity => "no_quantity",
            Self::ChangesNothing => "changes_nothing",
            Self::TooMuchQuantity => "too_much_quantity",
            Self::PriceTooHigh => "price_too_high",
            Self::TooMuchValue => "too_much_value",
            Self::TooMuchInTotal => "too_much_in_total",
            Self::OnlyVat => "only_vat",
            Self::SameRate => "same_rate",
            Self::OtherKindOfNote => "other_kind_of_note",
            Self::DebitedBefore => "debited_before",
            Self::BeforeOtherNotes => "before_other_notes",
            Self::VatInPrice => "vat_in_price",
            Self::Replaced => "replaced",
        }
    }
}

impl fmt::Display for CorrectionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NotAnInvoice => "only invoices can be corrected",
            Self::Cancelled => "the invoice was cancelled",
            Self::AlreadyCredited => "the invoice was already credited in full",
            Self::OtherVatScheme => "the invoice has another VAT scheme",
            Self::BeforeInvoice => "the note is older than its invoice",
            Self::ReturnOrDiscount => "the note doesn't say well whether the units came back",
            Self::NoQuantity => "each line of a note needs a quantity",
            Self::ChangesNothing => "a line doesn't change anything in the invoice",
            Self::TooMuchQuantity => "the quantity is more than what's left of the invoice",
            Self::PriceTooHigh => "the price is higher than in the invoice",
            Self::TooMuchValue => "the value is more than what's left of the line",
            Self::TooMuchInTotal => "the total is more than what's left of the invoice",
            Self::OnlyVat => "a note that corrects the VAT has each line once, and nothing else",
            Self::SameRate => "the line already has this VAT rate",
            Self::OtherKindOfNote => {
                "too much VAT goes in a credit note, and too little in a debit note"
            }
            Self::DebitedBefore => "the line has a debit note that has to be cancelled first",
            Self::BeforeOtherNotes => "the note is older than others that it counts with",
            Self::VatInPrice => "what a final consumer paid already had the VAT",
            Self::Replaced => "the invoice has another in its place",
        })
    }
}

impl error::Error for CorrectionError {}

impl fmt::Display for IssueError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFound => f.write_str("there is no such draft"),
            Self::DraftChanged => f.write_str("the draft has changed"),
            Self::SignedOut => f.write_str("the session ended"),
            Self::MustChangePassword => f.write_str("the password has to change first"),
            Self::UnknownUser => f.write_str("the person doesn't work in this company"),
            Self::NotAllowed => f.write_str("the role of the person doesn't allow this"),
            Self::OriginalNotRecovered => f.write_str("the customer may still have the original"),
            Self::OriginalWasPrinted => f.write_str("someone took the original in the meantime"),
            Self::BeingSent => f.write_str("someone is sending it by email"),
            Self::CannotEmail(why) => write!(f, "it can't go by email: {why:?}"),
            Self::EmailChanged => f.write_str("what would go by email isn't what the person saw"),
            Self::AddressNotConfirmed => f.write_str("nobody said that the address is right"),
            Self::NotAMistake(day) => {
                write!(
                    f,
                    "nobody said that it was a mistake, so the address is kept until {day}"
                )
            }
            Self::TooSoonToErase(day) => write!(f, "the address is kept until {day}"),
            Self::AddressErased => f.write_str("the address was erased"),
            Self::NothingToSettle => f.write_str("nobody has to do anything about it"),
            Self::MarkedMeanwhile => f.write_str("someone else said something about it"),
            Self::DraftDeleted => f.write_str("the draft was deleted"),
            Self::CustomerMissing => f.write_str("nobody chose the customer"),
            Self::SeriesClosed => f.write_str("the series is closed"),
            Self::NoProducer => f.write_str("this version doesn't say who makes it"),
            Self::OnlyTraining => f.write_str("this version only has series for training"),
            Self::SeriesBeforeCertificate => {
                f.write_str("the series is from before the certificate")
            }
            Self::UnsupportedType(kind) => write!(f, "{kind} can't be issued yet"),
            Self::CannotCorrect(error) => error.fmt(f),
            Self::HasCorrections => f.write_str("the document has notes that still count"),
            Self::HasReceipts => f.write_str("the document has receipts that still count"),
            Self::HasLaterNotes => f.write_str("there are later notes that count with this one"),
            Self::HasReplacement(number) => write!(f, "{number} came after this note"),
            Self::NeedsConfirmation { .. } => {
                f.write_str("the date, the clock or a VAT rate needs confirmation")
            }
            Self::Numbering(error) => error.fmt(f),
            Self::Original(error) => error.fmt(f),
            Self::Invalid(error) => error.fmt(f),
            Self::Qr(error) => error.fmt(f),
            Self::Signer(error) => error.fmt(f),
            Self::UnknownKey(version) => SignerError::UnknownKey(*version).fmt(f),
            Self::KeyReused => f.write_str("another key already has this version"),
            Self::CannotShow(why) => f.write_str(why),
            Self::KeyNotProved => f.write_str("no document proved which key has this version"),
            Self::Stopped => f.write_str("the company is stopped, because its documents changed"),
            Self::RestoredCopy => f.write_str("this database is a copy that was put back"),
            Self::NewerDatabase => f.write_str("the tables are of a newer version of the program"),
            Self::Busy => f.write_str("something else is changing the same data, try again"),
            Self::CannotPrint(characters) => {
                write!(f, "a document can't have these characters: {characters}")
            }
            Self::Printing(error) => error.fmt(f),
            Self::InvalidDay(field) => write!(f, "there is no such day in {field}"),
            Self::InvalidPeriod => f.write_str("there is no such period, or it hasn't started"),
            Self::InvalidCursor => f.write_str("it doesn't say where the list goes on"),
            Self::InvalidSearch => f.write_str("no text can have what is being looked for"),
            Self::NothingToExport => f.write_str("the period has no documents"),
            Self::File(error) => error.fmt(f),
            Self::Database(error) => error.fmt(f),
        }
    }
}

impl error::Error for IssueError {}

impl From<sqlx::Error> for IssueError {
    fn from(error: sqlx::Error) -> Self {
        let database = error.as_database_error();
        let rule = database.and_then(|error| error.constraint());
        match rule {
            Some("needs_a_session") => return Self::SignedOut,
            Some("needs_a_new_password") => return Self::MustChangePassword,
            Some("needs_a_membership") => return Self::UnknownUser,
            Some("needs_to_write") => return Self::NotAllowed,
            Some("restored_copy") => return Self::RestoredCopy,
            Some("needs_an_administrator") => return Self::NotAllowed,
            Some("being_sent") => return Self::BeingSent,
            Some("email_changed") => return Self::EmailChanged,
            // Someone sent another document with the same identifier right now.
            Some("sent_emails_pkey") => return Self::Busy,
            Some("key_is_the_same") => return Self::KeyReused,
            Some("key_is_proved") => return Self::KeyNotProved,
            _ => {}
        }
        let correction = rule.and_then(CorrectionError::from_constraint);
        if let Some(why) = correction {
            return Self::CannotCorrect(why);
        }
        let code = database.and_then(|error| error.code());
        match code.as_deref() {
            // Serialization failure, deadlock and lock timeout.
            Some("40001" | "40P01" | "55P03") => Self::Busy,
            _ => Self::Database(error),
        }
    }
}

impl From<SaftError> for IssueError {
    fn from(error: SaftError) -> Self {
        match error {
            SaftError::Io(error) => Self::File(error),
            error => Self::Invalid(error),
        }
    }
}

impl From<io::Error> for IssueError {
    fn from(error: io::Error) -> Self {
        Self::File(error)
    }
}

/// The descriptions of the lines of an invoice, which its notes start with.
pub(crate) async fn descriptions(
    tx: &mut PgConnection,
    invoice: Uuid,
) -> Result<Vec<String>, sqlx::Error> {
    sqlx::query_scalar(
        "select distinct description from document_lines
         where company_id = current_company() and document_id = $1",
    )
    .bind(invoice)
    .fetch_all(tx)
    .await
}

/// How many lines a document can have. In the worst case, this many take 3.7 seconds to print, and
/// 950 MB.
pub(crate) const LONGEST_DOCUMENT: usize = 2000;

/// Whether a document has too many lines. `corrected` has the line of the invoice that each one
/// corrects, if the invoice has it.
///
/// An invoice from before this rule may have more lines, and only a credit note with all of them leaves no
/// cents to credit. So one that has each line only once can be longer, and never is longer than the
/// invoice. The other notes can be divided.
pub(crate) fn is_too_long(kind: &str, corrects_vat: bool, corrected: &[Option<u16>]) -> bool {
    let is_credit = kind == InvoiceType::CreditNote.code() && !corrects_vat;
    let different: BTreeSet<_> = corrected.iter().flatten().collect();
    let has_each_once = is_credit && different.len() == corrected.len();
    corrected.len() > LONGEST_DOCUMENT && !has_each_once
}

impl Draft {
    /// See [`is_too_long`]. The kind is the one of the series.
    pub(crate) fn is_too_long(&self, kind: &str) -> bool {
        let corrected = self.lines.iter().map(|line| line.corrects.as_ref());
        let corrected: Vec<_> = corrected.map(|it| Some(it?.line_number)).collect();
        is_too_long(kind, self.corrects_vat(), &corrected)
    }
}

/// What goes in the documents of final consumers (Portaria n.º 302/2016, annex I, 2.2).
pub(crate) const FINAL_CONSUMER: &str = "Consumidor final";
pub(crate) const FINAL_CONSUMER_NIF: &str = "999999990";

/// Who makes the program. Training documents show this in the header, instead of the company
/// (Despacho n.º 8632/2014, 1.5). What to show for a person is still an open question
/// (docs/duvidas-at.md, 6.3).
#[derive(Debug, Clone)]
pub struct Producer {
    pub nif: String,
    pub name: String,
    pub address: String,
    pub city: String,
    pub postal_code: String,
}

impl Producer {
    /// The NIF of the examples, which nobody has. Whoever has it makes nothing but examples.
    pub const MADE_UP: &str = "599999993";

    pub fn is_made_up(&self) -> bool {
        self.nif == Self::MADE_UP
    }

    /// Whether its documents can be signed with this key. The ones in `testes/` have another exponent, and are
    /// only for the made-up one.
    pub fn takes(&self, key: &PublicKey) -> bool {
        self.is_made_up() || key.has_common_exponent()
    }

    pub fn is_known(&self) -> bool {
        let Self {
            nif,
            name,
            address,
            city,
            postal_code,
        } = self;
        let all = [nif, name, address, city, postal_code];
        all.iter().all(|it| !it.trim().is_empty())
    }
}

/// What to issue, and who asks for it.
#[derive(Debug, Clone, Copy)]
pub struct IssueRequest<'a> {
    pub company: Uuid,
    /// Of whoever issues it. The document gets their code.
    pub session: &'a Session,
    pub draft: Uuid,
    /// The [`Draft::fingerprint`] of what the user saw.
    pub seen: &'a str,
    /// The warnings that the user saw and accepted.
    pub confirmed: &'a [DocumentWarning],
}

/// Issues documents. Nothing else in the application does.
#[derive(Debug)]
pub struct Issuer {
    pub(crate) pool: PgPool,
    pub(crate) keys: Keys,
    signer: SigningProgram,
    pub(crate) producer: Producer,
}

impl Issuer {
    /// `keys` has every key that signed documents, by version. With a wrong one, every document
    /// looks changed, and every company stops. The pool has to use the account `open_fatura_app`,
    /// or another one with as few privileges.
    pub async fn new(
        pool: PgPool,
        keys: Keys,
        signer: SigningProgram,
        producer: Producer,
    ) -> Result<Self, sqlx::Error> {
        refuse_privileges(&pool).await?;
        Ok(Self {
            pool,
            keys,
            signer,
            producer,
        })
    }

    /// Turns a draft into a document. If it already is one, gives that document.
    ///
    /// The number, the time, the signature and the saving are in the same transaction, with the
    /// series locked. If anything fails, nothing is saved and the number isn't used.
    pub async fn issue(&self, request: IssueRequest<'_>) -> Result<Issued, IssueError> {
        self.issue_to_show(request).await.map(|it| it.issued)
    }

    /// The same, with all that whoever asked has to see.
    ///
    /// It's read before the end of the transaction. Someone can leave the company right after issuing it, and then
    /// nothing would tell them what they did.
    pub async fn issue_to_show(
        &self,
        request: IssueRequest<'_>,
    ) -> Result<ShownDocument, IssueError> {
        self.issue_or_recover(request, None).await
    }

    pub(crate) async fn issue_or_recover(
        &self,
        request: IssueRequest<'_>,
        original: Option<&Original>,
    ) -> Result<ShownDocument, IssueError> {
        let IssueRequest {
            company,
            session,
            draft,
            ..
        } = request;
        // Whoever only reads can see a document, but doesn't get it from here.
        let (mut tx, _) = begin_to_issue(&self.pool, company, session).await?;
        if let Err(problem) = self.check_corrected(&mut tx, draft, true).await? {
            return Err(refuse(tx, company, problem).await?);
        }
        let Some(content) = Draft::read(&mut tx, draft).await? else {
            return self.issued(tx, company, draft).await;
        };
        if content.fingerprint() != request.seen {
            return Err(IssueError::DraftChanged);
        }
        let (mut tx, document) = self
            .issue_in(tx, company, draft, &content, request.confirmed, original)
            .await?;
        if let Err(problem) = document {
            return Err(refuse(tx, company, problem).await?);
        }
        let shown = self.show_in(&mut tx, draft).await?;
        let shown = just_saved(&mut tx, shown).await?;
        tx.commit().await?;
        Ok(shown)
    }

    /// The same, for a draft that whoever asked already saw. Nothing is issued until the end of the transaction.
    ///
    /// If the last document of the series was changed, that is what it gives. [`refuse`] saves what is in the
    /// transaction, so whoever already did something in it has to undo that first.
    pub(crate) async fn issue_in(
        &self,
        mut tx: Transaction<'static, Postgres>,
        company: Uuid,
        draft: Uuid,
        content: &Draft,
        confirmed: &[DocumentWarning],
        original: Option<&Original>,
    ) -> Result<(Transaction<'static, Postgres>, Result<Document, Problem>), IssueError> {
        if !self.producer.is_known() {
            return Err(IssueError::NoProducer);
        }
        // Whatever doesn't depend on the series comes before locking it.
        //
        // Our rule. An issued document can't be made shorter, and one that is too long to print would
        // never have a PDF.
        if content.lines.len() > LONGEST_DOCUMENT {
            // The type of a series never changes.
            let kind: String = sqlx::query_scalar(
                "select kind from series where company_id = current_company() and id = $1",
            )
            .bind(content.series_id)
            .fetch_one(&mut *tx)
            .await?;
            if content.is_too_long(&kind) {
                return Err(SaftError::InvalidField("LineNumber").into());
            }
        }
        content.check_corrections()?;
        let lines = content.motor_lines()?;
        let worked_out = content.totals(&lines).map_err(SaftError::from)?;
        let totals = match original {
            None => worked_out.clone(),
            Some(original) => original.totals(&worked_out).map_err(IssueError::Original)?,
        };

        let series = Series::lock(&mut tx, content.series_id).await?;
        // The tables may have been updated while this waited.
        refuse_newer(&mut tx).await?;
        if series.stopped {
            return Err(IssueError::Stopped);
        }
        let last = match series.check_last(&self.keys) {
            Ok(last) => last,
            Err(problem) => return Ok((tx, Err(problem))),
        };
        let (mut document, warnings) = self
            .compose(
                &mut tx,
                &series,
                last.as_ref(),
                company,
                draft,
                content,
                &lines,
                &totals,
            )
            .await?;
        let mut warnings = warnings;
        let mut is_known = false;
        match original {
            Some(original) => {
                is_known = original
                    .check(&mut tx, &series, content, &document, &mut warnings)
                    .await?;
                document.recovers_number = Some(original.number.clone());
                document.recovers_atcud = Some(original.atcud.clone());
                // Again, because SAF-T has the number of the original too.
                with_invoice(&document, None, &lines, &totals, |invoice| invoice.check())?;
            }
            None if series.recovers_year.is_some() => {
                return Err(IssueError::Original(OriginalError::Missing));
            }
            // It may be the draft of something that was lost, and whoever recovers it knows.
            None => warnings.extend(from_a_copy(&mut tx, draft).await?),
        }
        confirm(&warnings, confirmed)?;

        let fields = SignedFields {
            date: &document.date,
            system_entry_date: &document.system_entry_date,
            number: &document.document_number,
            gross: totals.gross,
            previous_signature: last.as_ref().map(|last| last.signature.as_str()),
        };
        let (signature, version, key) = self.sign(&fields).await?;
        document.signature = signature;
        document.key_version = version;
        check_qr(&document, &totals, series.mode)?;
        // Nothing prints the ones about a recovered document yet. Their sheet would have the wrong number for good.
        let is_about_a_recovered_one =
            original.is_some() || has_recovered(&mut tx, &document.related()).await?;
        let sheet = match is_about_a_recovered_one {
            true => None,
            false => Some(KeptSheet::new(
                new_sheet(&document, series.mode)?,
                &Facts::of_document(&document, series.mode),
            )?),
        };
        document.sheet_hash = sheet.as_ref().map(|it| it.hash.clone());
        document.content_hash = document.hash();
        sqlx::query("select issue_document_with_sheet($1, $2, $3)")
            .bind(Json(&document))
            .bind(key)
            .bind(sheet.map(|it| it.text))
            .execute(&mut *tx)
            .await?;
        let user_code = &document.user_code;
        log_confirmed(&mut tx, company, user_code, draft, &warnings).await?;
        if let Some(original) = original {
            let both = [&worked_out, &totals];
            log_original(&mut tx, original, &document, is_known, both).await?;
        }
        if content.charges_final_consumer(&document.document_number) {
            sqlx::query(
                "insert into audit_log (company_id, user_code, action, details)
                 values ($1, $2, 'confirmed that the price had no VAT',
                     jsonb_build_object('document_id', $3))",
            )
            .bind(company)
            .bind(user_code)
            .bind(draft)
            .execute(&mut *tx)
            .await?;
        }
        Ok((tx, Ok(document)))
    }

    /// The next document of a series, still without a signature, if it can be issued. Saying what is
    /// wrong with a draft without issuing it goes through here too.
    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn compose(
        &self,
        tx: &mut PgConnection,
        series: &Series,
        last: Option<&Document>,
        company: Uuid,
        draft: Uuid,
        content: &Draft,
        lines: &[MotorLine],
        totals: &Totals,
    ) -> Result<(Document, Vec<FieldProblem>), IssueError> {
        if let Some(invoice) = content.copied_from() {
            Mode::check_related(tx, content.series_id, &[invoice]).await?;
        }
        let (document, mut warnings) =
            series.next(last, company, draft, content, totals, &self.producer)?;
        warnings.extend(unusual_rates(content, &document.date));
        warnings.extend(same_money(tx, &document).await?);
        let first_date = content.replaces.as_ref().map(|it| it.first_date.as_str());
        let invoice_date = content.corrects.as_ref().map(|it| it.date.as_str());
        let invoice_date = invoice_date.or(first_date);
        check(&document, invoice_date, lines, totals)?;
        let copied = match content.copied_from() {
            Some(invoice) => descriptions(tx, invoice).await?,
            None => Vec::new(),
        };
        let missing = unprintable(&document, &copied);
        if !missing.is_empty() {
            return Err(IssueError::CannotPrint(missing));
        }
        if let Some(field) = blank_field(&document, &copied) {
            return Err(SaftError::InvalidField(field).into());
        }
        if content.corrects.is_some() {
            // The database checks it again when it's saved, but by then it's already signed.
            sqlx::query("select check_correction($1)")
                .bind(Json(&document))
                .execute(tx)
                .await?;
        }
        Ok((document, warnings))
    }

    /// Whether what a draft corrects is intact. It comes before reading the draft, which adds up the
    /// amounts of the notes. After a change they may not even be numbers.
    ///
    /// With `lock`, nobody else can change the draft or issue it until the end of the transaction.
    async fn check_corrected(
        &self,
        tx: &mut PgConnection,
        draft: Uuid,
        lock: bool,
    ) -> Result<Result<(), Problem>, IssueError> {
        let invoice: Option<Uuid> = sqlx::query_scalar(if lock {
            "select lock_draft($1)"
        } else {
            "select (
                 select corrects_document_id from drafts
                 where company_id = current_company() and id = $1
             )"
        })
        .bind(draft)
        .fetch_one(&mut *tx)
        .await?;
        match invoice {
            Some(invoice) => Ok(self.check_related(tx, invoice).await?),
            None => Ok(Ok(())),
        }
    }

    /// Whether an invoice, the notes that say they correct it and the ones that say they take its place are intact. What's
    /// left to correct comes from them. Only [`Checker::verify`](crate::Checker::verify) finds a note that was moved to
    /// another invoice.
    pub(crate) async fn check_related(
        &self,
        tx: &mut PgConnection,
        invoice: Uuid,
    ) -> Result<Result<(), Problem>, sqlx::Error> {
        let related = sqlx::query(
            "select id, issued_json(id) as stored, bool_or(replaces) as replaces from (
                 select $1 as id, false as replaces
                 union all
                 select document_id, false from document_lines
                 where company_id = current_company() and corrects_document_id = $1
                 union all
                 select id, false from documents
                 where company_id = current_company() and replaces_document_id = $1
                 union all
                 select case when pg_input_is_valid(details ->> 'replacement', 'uuid')
                     then (details ->> 'replacement')::uuid end, true
                 from audit_log
                 where company_id = current_company() and document_id = $1
                     and action = 'replaced an invoice'
             ) as related
             group by id",
        )
        .bind(invoice)
        .fetch(tx);
        let mut related = Rows::new(related);
        let mut result = Ok(());
        while let Some(row) = related.next().await? {
            let stored: Option<Json<Stored>> = row.try_get("stored")?;
            let replaces: bool = row.try_get("replaces")?;
            // Nothing else writes what isn't one in the log.
            let id: Option<Uuid> = row.try_get("id")?;
            let id = id.map_or("?".into(), |it| it.to_string());
            let checked = match stored {
                Some(Json(stored)) => stored.check(&self.keys).and_then(|it| {
                    // The log says that it takes the place of this one.
                    match it.document.replaces_document_id {
                        found if replaces && found != Some(invoice) => Err(Problem::Changed(
                            format!("the document {id} replaces another"),
                        )),
                        _ => Ok(()),
                    }
                }),
                None => Err(Problem::Changed(format!("the document {id} is gone"))),
            };
            match checked {
                Ok(()) => {}
                // Something that was changed matters more, and may come later.
                Err(Problem::UnknownKey(_)) => result = checked,
                Err(Problem::Changed(_)) => return Ok(checked),
            }
        }
        Ok(result)
    }

    /// A draft as it is now, for a user of the company to see before issuing it. A note shows its
    /// invoice, so a change there stops the company here too.
    pub async fn draft(
        &self,
        company: Uuid,
        session: &Session,
        draft: Uuid,
    ) -> Result<Draft, IssueError> {
        let mut tx = begin_for(&self.pool, company, session).await?;
        if let Err(problem) = self.check_corrected(&mut tx, draft, false).await? {
            return Err(refuse(tx, company, problem).await?);
        }
        match Draft::read(&mut tx, draft).await? {
            Some(draft) => Ok(draft),
            None => Err(Self::not_there(&mut tx, draft).await?),
        }
    }

    /// The same as [`refuse`], for whoever only reads, or wrote something that can't stay.
    pub(crate) async fn refuse_apart(
        &self,
        tx: Transaction<'static, Postgres>,
        company: Uuid,
        session: &Session,
        problem: Problem,
    ) -> Result<IssueError, sqlx::Error> {
        drop(tx);
        let tx = begin_for(&self.pool, company, session).await?;
        refuse(tx, company, problem).await
    }

    /// Why there is no such draft, if there is no document either.
    async fn not_there(tx: &mut PgConnection, draft: Uuid) -> Result<IssueError, sqlx::Error> {
        let fate: Option<String> = sqlx::query_scalar("select draft_fate($1)")
            .bind(draft)
            .fetch_one(tx)
            .await?;
        Ok(match fate.as_deref() {
            Some("deleted") => IssueError::DraftDeleted,
            _ => IssueError::NotFound,
        })
    }

    /// The document that came from a draft. It may be printed again, so it has to be the original,
    /// and to say if it was cancelled.
    async fn issued(
        &self,
        mut tx: Transaction<'static, Postgres>,
        company: Uuid,
        draft: Uuid,
    ) -> Result<ShownDocument, IssueError> {
        match self.show_in(&mut tx, draft).await? {
            None => Err(Self::not_there(&mut tx, draft).await?),
            Some(Ok(shown)) => Ok(shown),
            Some(Err(problem)) => Err(refuse(tx, company, problem).await?),
        }
    }

    /// The signature, the version of the key and the public key, for the database to see if it's the one of this
    /// version.
    pub(crate) async fn sign(
        &self,
        fields: &SignedFields<'_>,
    ) -> Result<(String, u32, Vec<u8>), IssueError> {
        let (signature, version) = self.signer.sign(fields).await.map_err(IssueError::Signer)?;
        // A wrong signature would stop the company at the next document.
        let key = self.keys.get(&version);
        let key = key.filter(|key| self.producer.takes(key));
        let key = key.ok_or(IssueError::Signer(SignerError::UnknownKey(version)))?;
        key.verify(fields, &signature)
            .map_err(|_| IssueError::Signer(SignerError::BadAnswer))?;
        let public = key.to_der();
        let public = public.map_err(|_| IssueError::Signer(SignerError::UnknownKey(version)))?;
        Ok((signature, version, public))
    }
}

/// Refuses an account that gets around the protections. A superuser sees every company, the owner of the
/// tables can turn the protections off, and `open_fatura_access` can take the place of anyone. So only the
/// owner of the tables can become that one, and not even it sees the same without asking.
pub(crate) async fn refuse_privileges(pool: &PgPool) -> Result<(), sqlx::Error> {
    if gets_around(&mut *pool.acquire().await?, None).await? {
        let reason = "the application can't use an account that gets around the protections";
        return Err(sqlx::Error::Configuration(reason.into()));
    }
    Ok(())
}

/// Whether this account does, or the one that asks. Whoever asks about another one doesn't need its password.
pub async fn gets_around(
    connection: &mut PgConnection,
    account: Option<&str>,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(
        "select r.rolsuper or r.rolbypassrls or pg_has_role(r.oid, 'open_fatura_access', 'member') or exists (
             select from pg_class
             where oid = 'documents'::regclass and pg_has_role(r.oid, relowner, 'member')
         ) or exists (
             select from pg_roles a
             where a.rolname = 'open_fatura_access' and (a.rolcanlogin or exists (
                 select from pg_auth_members m
                 where m.roleid = a.oid and (m.inherit_option or m.set_option and m.member not in (
                     select relowner from pg_class where oid = 'documents'::regclass
                 ))
             ))
         )
         from pg_roles r where r.rolname = coalesce($1, current_user)",
    )
    .bind(account)
    .fetch_one(connection)
    .await
}

/// Starts a transaction for one company, to read and write. With this alone the application sees
/// nothing: it also needs a session, from [`begin_for`].
///
/// Read committed is needed: after waiting for a series, the next statement has to see what the
/// others saved in the meantime.
pub(crate) async fn begin(
    pool: &PgPool,
    company: Uuid,
) -> Result<Transaction<'static, Postgres>, sqlx::Error> {
    begin_as(pool, "read committed", company).await
}

/// Starts a transaction of this kind for one company. The company is only set until the end of it,
/// so the next one to use the connection has to say which company it wants.
///
/// The kind can't change afterwards, because setting the company is already a query.
///
/// Postgres keeps the plan of each query in the connection. One made when the company had a few documents reads all
/// of them over and over after it grows, until Postgres counts them again. So no transaction uses the plans of
/// another one. They are still kept until the end of it, for what it asks many times.
/// `plan_cache_mode = force_custom_plan` isn't enough: a query without parameters still uses the plan that was kept,
/// and the company comes from a function. It would also plan again for each document.
pub(crate) async fn begin_as(
    pool: &PgPool,
    kind: &'static str,
    company: Uuid,
) -> Result<Transaction<'static, Postgres>, sqlx::Error> {
    // Safe, because the kind is always written in the code.
    let begin = AssertSqlSafe(format!(
        "begin isolation level {kind};
         set local lock_timeout = '10s';
         set local idle_in_transaction_session_timeout = '30s';
         discard plans"
    ));
    let mut tx = pool.begin_with(begin).await?;
    // What changes from one transaction to another goes here, always as a parameter.
    sqlx::query("select set_config('open_fatura.company_id', $1, true)")
        .bind(company.to_string())
        .execute(&mut *tx)
        .await?;
    Ok(tx)
}

/// What this transaction has just saved, to answer whoever asked. If it can't be read, nothing is saved: they left the
/// company meanwhile, or it would be something that nobody can see.
pub(crate) async fn just_saved<T>(
    tx: &mut PgConnection,
    shown: Option<Result<T, Problem>>,
) -> Result<T, IssueError> {
    let why = match shown {
        Some(Ok(shown)) => return Ok(shown),
        None => "nothing was issued, because the document isn't where it was saved",
        // What it says is about a document that nobody will ever see.
        Some(Err(Problem::Changed(_))) => {
            "nothing was issued, because the document doesn't read as it was saved"
        }
        Some(Err(Problem::UnknownKey(_))) => {
            "nothing was issued, because the key of the document isn't here"
        }
    };
    sqlx::query("select may_write()").execute(tx).await?;
    Err(IssueError::CannotShow(why))
}

/// Nothing goes on until someone confirms every warning.
pub(crate) fn confirm(
    warnings: &[FieldProblem],
    confirmed: &[DocumentWarning],
) -> Result<(), IssueError> {
    let mut unconfirmed = DocumentWarning::among(warnings);
    unconfirmed.retain(|warning| !confirmed.contains(warning));
    if unconfirmed.is_empty() {
        Ok(())
    } else {
        let is_missing = |it: &&FieldProblem| {
            DocumentWarning::from_code(it.code).is_some_and(|it| unconfirmed.contains(&it))
        };
        Err(IssueError::NeedsConfirmation {
            details: warnings.iter().filter(is_missing).cloned().collect(),
            warnings: unconfirmed,
        })
    }
}

/// Whether the draft was already in a copy of the database when someone put it back.
pub(crate) async fn from_a_copy(
    tx: &mut PgConnection,
    draft: Uuid,
) -> Result<Option<FieldProblem>, sqlx::Error> {
    let is_from_a_copy: Option<bool> = sqlx::query_scalar(
        "select is_from_a_copy from drafts where company_id = current_company() and id = $1",
    )
    .bind(draft)
    .fetch_optional(tx)
    .await?;
    let problem = || FieldProblem::anywhere(crate::ProblemCode::FromACopy);
    Ok(is_from_a_copy.unwrap_or(false).then(problem))
}

/// The action in `audit_log`, also of a receipt.
pub(crate) const LARGE_SALE_IN_CASH: &str = "confirmed cash in a large sale";

/// Keeps who confirmed each warning. It's saved with the rest of the transaction.
pub(crate) async fn log_confirmed(
    tx: &mut PgConnection,
    company: Uuid,
    user_code: &str,
    document: Uuid,
    warnings: &[FieldProblem],
) -> Result<(), sqlx::Error> {
    let warnings = DocumentWarning::among(warnings);
    for warning in warnings {
        sqlx::query(
            "insert into audit_log (company_id, user_code, action, details)
             values ($1, $2, $3, jsonb_build_object('document_id', $4))",
        )
        .bind(company)
        .bind(user_code)
        .bind(match warning {
            DocumentWarning::FutureDate => "confirmed a date in the future",
            DocumentWarning::ClockBehind => "confirmed a clock that is behind",
            DocumentWarning::UnusualVatRate => "confirmed an unusual VAT rate",
            DocumentWarning::FromACopy => "confirmed a draft from a copy",
            DocumentWarning::PaidEarlier => {
                "confirmed an invoice-receipt after the day of the payment"
            }
            DocumentWarning::MayPayInvoice => {
                "confirmed that an invoice wasn't the one that was paid"
            }
            DocumentWarning::RepeatedPayment => "confirmed a repeated payment",
            DocumentWarning::LargeSaleInCash => LARGE_SALE_IN_CASH,
        })
        .bind(document)
        .execute(&mut *tx)
        .await?;
    }
    Ok(())
}

/// Why nothing is saved when a document has a problem. If it was changed, the company stops.
pub(crate) async fn refuse(
    mut tx: Transaction<'static, Postgres>,
    company: Uuid,
    problem: Problem,
) -> Result<IssueError, sqlx::Error> {
    match problem {
        Problem::UnknownKey(version) => Ok(IssueError::UnknownKey(version)),
        Problem::Changed(what) => {
            if !stop(&mut tx, company, &what).await? {
                return Ok(IssueError::NewerDatabase);
            }
            tx.commit().await?;
            Ok(IssueError::Stopped)
        }
    }
}

/// The same for whoever wants to save something. In a stopped company nobody can, whatever the keys are. Whoever
/// only reads still gets to know about the key.
pub(crate) async fn refuse_to_save(
    mut tx: Transaction<'static, Postgres>,
    company: Uuid,
    problem: Problem,
) -> Result<IssueError, sqlx::Error> {
    let is_stopped = "select exists (
        select from integrity_failures
        where company_id = current_company() and closed_at is null
    )";
    if matches!(problem, Problem::UnknownKey(_))
        && sqlx::query_scalar(is_stopped).fetch_one(&mut *tx).await?
    {
        return Ok(IssueError::Stopped);
    }
    refuse(tx, company, problem).await
}

/// Whether the tables are of a newer version of the program. An error, or an answer that takes too long, isn't one: then
/// everything goes on as if nobody had asked. It's apart, because after an error Postgres does nothing more.
///
/// Ask after whatever it waits for. To ask again only works if other tables were opened meanwhile: otherwise Postgres can
/// give the first answer.
pub(crate) async fn is_surely_newer(tx: &mut PgConnection) -> Result<bool, sqlx::Error> {
    tx.execute("savepoint version; set local statement_timeout = '2s'")
        .await?;
    let is_newer = crate::is_newer(tx).await;
    // Closed too, and not only undone as `rollback` does: a document and its lines can't be of different parts.
    tx.execute("rollback to savepoint version; release savepoint version")
        .await?;
    Ok(is_newer.unwrap_or(false))
}

/// Before saving anything: whoever writes in tables that it doesn't know could leave something out.
pub(crate) async fn refuse_newer(tx: &mut PgConnection) -> Result<(), IssueError> {
    match is_surely_newer(tx).await? {
        true => Err(IssueError::NewerDatabase),
        false => Ok(()),
    }
}

/// Stops the company, unless it's already stopped for this reason. It's saved with the rest of the
/// transaction.
///
/// `false` if the tables are of a newer version, and then nothing stops: what looks changed may only have something that
/// this version doesn't know. The program looks when it opens the company, but the tables can change after that. In a
/// transaction that only sees what there was when it started, the answer can be from before, and then the company stops.
pub(crate) async fn stop(
    tx: &mut PgConnection,
    company: Uuid,
    problem: &str,
) -> Result<bool, sqlx::Error> {
    if is_surely_newer(tx).await? {
        return Ok(false);
    }
    sqlx::query(
        "insert into integrity_failures (company_id, problem)
         select $1, $2 where not exists (
             select from integrity_failures
             where company_id = current_company() and problem = $2 and closed_at is null
         )",
    )
    .bind(company)
    .bind(problem)
    .execute(tx)
    .await?;
    Ok(true)
}

/// A locked series, and the time at which it was locked.
pub(crate) struct Series {
    /// `None` if the user isn't in the company any more.
    pub user_code: Option<String>,
    pub kind: String,
    pub code: String,
    pub validation_code: String,
    pub last_number: i64,
    pub closed: bool,
    pub stopped: bool,
    pub now: i64,
    pub local_time: String,
    company_saved_at: Option<i64>,
    /// Only [`Self::check_last`] gives it, after checking it.
    pub last_document: Option<Json<serde_json::Value>>,
    pub signature_before_last: Option<String>,
    pub mode: Mode,
    /// The year of the documents that it recovers, if it's only for them.
    pub recovers_year: Option<i16>,
}

impl Series {
    pub async fn lock(tx: &mut PgConnection, series: Uuid) -> Result<Self, IssueError> {
        let row = sqlx::query("select * from lock_series($1, (current_session()).person)")
            .bind(series)
            .fetch_one(&mut *tx)
            .await?;
        Self::from_row(&row, Mode::of_series(tx, series).await?)
    }

    /// The same as [`Self::lock`], but nobody waits for it, and whoever asked won't issue anything.
    /// It's all from the same moment.
    pub async fn read(tx: &mut PgConnection, series: Uuid) -> Result<Self, IssueError> {
        let row = sqlx::query(
            "select session_code() as user_code, s.kind, s.code, s.validation_code, s.last_number,
                 s.closed_at is not null as closed, s.recovers_year,
                 exists (
                     select from integrity_failures f
                     where f.company_id = current_company() and f.closed_at is null
                 ) as stopped,
                 extract(epoch from date_trunc('second', statement_timestamp()))::bigint as now,
                 to_char(
                     statement_timestamp() at time zone c.time_zone, 'YYYY-MM-DD\"T\"HH24:MI:SS'
                 ) as local_time,
                 (
                     select epoch(max(o.last_saved_at)) from series o
                     where o.company_id = current_company()
                 ) as company_saved_at,
                 (
                     select document_json(d) from documents d
                     where d.company_id = current_company() and d.series_id = $1
                     order by d.number desc limit 1
                 ) as last_document,
                 (
                     select d.signature from documents d
                     where d.company_id = current_company() and d.series_id = $1
                     order by d.number desc offset 1 limit 1
                 ) as signature_before_last
             from series s join companies c on c.id = current_company()
             where s.company_id = current_company() and s.id = $1",
        )
        .bind(series)
        .fetch_one(&mut *tx)
        .await?;
        Self::from_row(&row, Mode::of_series(tx, series).await?)
    }

    fn from_row(row: &PgRow, mode: Mode) -> Result<Self, IssueError> {
        Ok(Self {
            mode,
            user_code: row.try_get("user_code")?,
            kind: row.try_get("kind")?,
            code: row.try_get("code")?,
            validation_code: row.try_get("validation_code")?,
            last_number: row.try_get("last_number")?,
            recovers_year: row.try_get("recovers_year")?,
            closed: row.try_get("closed")?,
            stopped: row.try_get("stopped")?,
            now: row.try_get("now")?,
            local_time: row.try_get("local_time")?,
            company_saved_at: row.try_get("company_saved_at")?,
            last_document: row.try_get("last_document")?,
            signature_before_last: row.try_get("signature_before_last")?,
        })
    }

    /// The local day.
    pub fn today(&self) -> &str {
        let (today, _) = self.local_time.split_once('T').unwrap_or_default();
        today
    }

    /// The number of the next document, if it has the date of this draft.
    pub fn numbering(
        &self,
        last: Option<&Document>,
        draft: &Draft,
    ) -> Result<NextDocument, NumberingError> {
        // The last document of the company can be older than the invoice, if someone confirmed a clock
        // that was behind.
        let invoice_saved_at = draft.corrects.as_ref().map(|it| it.last_saved_at);
        let last = last.map(|last| LastDocument {
            sequence: last.number,
            date: &last.date,
            saved_at: last.saved_at,
        });
        self.number_after(last, draft.date.as_deref(), invoice_saved_at)
    }

    /// The number that comes after this one, on this date or today. `related_saved_at` is when what it
    /// depends on was last saved.
    pub fn number_after(
        &self,
        last: Option<LastDocument<'_>>,
        date: Option<&str>,
        related_saved_at: Option<i64>,
    ) -> Result<NextDocument, NumberingError> {
        let today = self.today();
        let state = SeriesState {
            first: 1,
            last,
            latest_saved_at_in_any_series: self.company_saved_at.max(related_saved_at),
        };
        let clock = Clock {
            today,
            now: self.now,
        };
        let date = date.unwrap_or(today);
        match self.recovers_year {
            None => state.next(date, clock),
            Some(_) => state.next_recovered(date, clock),
        }
    }

    /// The next document of the series, still without a signature.
    fn next(
        &self,
        last: Option<&Document>,
        company_id: Uuid,
        id: Uuid,
        draft: &Draft,
        totals: &Totals,
        producer: &Producer,
    ) -> Result<(Document, Vec<FieldProblem>), IssueError> {
        if self.closed {
            return Err(IssueError::SeriesClosed);
        }
        let is_note = match self.kind.as_str() {
            "FT" | "FR" => false,
            "NC" | "ND" => true,
            _ => return Err(IssueError::UnsupportedType(self.kind.clone())),
        };
        // No sales in notes, and no returns in sales (Despacho n.º 8632/2014, 3.3.9).
        if draft.corrects.is_some() != is_note {
            return Err(SaftError::InvalidField("References").into());
        }
        if draft.customer_missing {
            return Err(IssueError::CustomerMissing);
        }
        // A note has the customer of its invoice, as it was.
        if !is_note && draft.customer.as_ref().is_some_and(lacks_name) {
            return Err(SaftError::InvalidField("CompanyName").into());
        }
        draft.check_vat_note(&self.kind)?;
        let unknown = draft
            .lines
            .iter()
            .any(|line| line.units_returned.is_none() && line.vat_correction.is_none());
        if self.kind == InvoiceType::CreditNote.code() && unknown {
            return Err(IssueError::CannotCorrect(CorrectionError::ReturnOrDiscount));
        }
        let today = self.today();
        // The day may have changed while waiting for the series.
        if draft.date.is_none() && draft.today.as_deref() != Some(today) {
            return Err(IssueError::DraftChanged);
        }
        let date = draft.date.as_deref().unwrap_or(today);
        let next = self.numbering(last, draft).map_err(IssueError::Numbering)?;
        let sequence = next.sequence.to_string();
        let number = DocumentNumber {
            kind: &self.kind,
            series: &self.code,
            sequence: &sequence,
        };
        let atcud = number
            .atcud(&self.validation_code)
            .map_err(|_| SaftError::InvalidField("ATCUD"))?;
        let lines = draft.document_lines(date)?;
        let days = draft.lines.iter().map(|it| it.tax_point_date.as_deref());
        let paid = draft.paid.examine(&Sale {
            kind: &self.kind,
            cash_vat: draft.cash_vat,
            date,
            today,
            days: days.collect(),
            gross: Some(totals.gross),
        });
        if !paid.problems.is_empty() {
            return Err(SaftError::InvalidField("Payment").into());
        }
        let received = draft.paid.as_issued(date, paid.to_receive);
        let received = received.ok_or(SaftError::InvalidField("Payment"))?;
        let customer = draft.customer.as_ref();
        let replaces = draft.replaces.as_ref();
        let unknown = Address::UNKNOWN;
        let copy = |field: fn(&DraftCustomer) -> &String, otherwise: &str| {
            customer.map_or(otherwise.to_string(), |customer| field(customer).clone())
        };
        let producer = self.mode.issuer(producer);
        let document = Document {
            company_id,
            id,
            series_id: draft.series_id,
            number: next.sequence,
            document_number: number.to_string(),
            atcud,
            date: date.to_string(),
            system_entry_date: self.local_time.clone(),
            saved_at: self.now,
            user_code: self.user_code.clone().ok_or(IssueError::UnknownUser)?,
            cash_vat: draft.cash_vat,
            issuer_nif: producer.nif.clone(),
            issuer_name: producer.name.clone(),
            issuer_address: producer.address.clone(),
            issuer_city: producer.city.clone(),
            issuer_postal_code: producer.postal_code.clone(),
            customer_id: customer.map(|customer| customer.id),
            customer_code: copy(|customer| &customer.code, FINAL_CONSUMER),
            customer_nif: customer
                .and_then(|customer| customer.nif.clone())
                .unwrap_or_else(|| FINAL_CONSUMER_NIF.to_string()),
            customer_name: copy(|customer| &customer.name, FINAL_CONSUMER),
            customer_address: copy(|customer| &customer.address, unknown.detail),
            customer_city: copy(|customer| &customer.city, unknown.city),
            customer_postal_code: copy(|customer| &customer.postal_code, unknown.postal_code),
            customer_country: copy(|customer| &customer.country, unknown.country),
            replaces_document_id: replaces.map(|it| it.id),
            replaces_document_number: replaces.map(|it| it.document_number.clone()),
            replaces_document_date: replaces.map(|it| it.date.clone()),
            replaces_note_id: replaces.map(|it| it.note),
            replaces_undone_notes: replaces
                .map(|it| it.undone.clone())
                .filter(|it| !it.is_empty()),
            taxes: DocumentTax::all(totals),
            net: totals.net.to_string(),
            vat: totals.vat.to_string(),
            gross: totals.gross.to_string(),
            recovers_number: None,
            recovers_atcud: None,
            exact_amounts: Some(true),
            signature: String::new(),
            key_version: 0,
            lines,
            payments: received.payments,
            withholdings: received.withholdings,
            waives_withholding: received.waives_withholding,
            sheet_hash: None,
            content_hash: String::new(),
        };
        let warnings = next.warnings.into_iter().map(FieldProblem::from);
        Ok((document, warnings.chain(paid.warnings).collect()))
    }
}

/// The header of a SAF-T file doesn't take periods before this, so none could have an older document.
pub(crate) fn is_recent(date: &str) -> bool {
    date >= "2000-01-01"
}

/// Whether SAF-T can have the document. Afterwards it can't be corrected, and it would block the
/// file of its whole period.
///
/// It doesn't refuse a VAT rate that isn't in the list of the engine, which may be missing a regional
/// budget. In an invoice, someone has to confirm it (`unusual_rates`).
fn check(
    document: &Document,
    invoice_date: Option<&str>,
    lines: &[MotorLine],
    totals: &Totals,
) -> Result<(), SaftError> {
    if !is_recent(&document.date) {
        return Err(SaftError::InvalidField("InvoiceDate"));
    }
    for line in &document.lines {
        product(
            &line.product_kind,
            &line.product_code,
            &line.product_description,
        )?
        .check()?;
        if !is_recent(&line.tax_point_date) {
            return Err(SaftError::InvalidField("TaxPointDate"));
        }
        // The one in a note is from the invoice, which may be older. If the note corrects the VAT, the
        // reason is new, but it's for the sale (Código do IVA, article 18(9)).
        let exemption = line.exemption_code.as_deref();
        let reason = exemption.and_then(ExemptionReason::from_code);
        let used_on = match (line.corrects_line, &line.charged_vat_percent) {
            // In the place of another, it was already in the first one.
            (None, _) => invoice_date.or(Some(document.date.as_str())),
            (Some(_), Some(_)) => invoice_date,
            (Some(_), None) => None,
        };
        let has_ended = |it: ExemptionReason| used_on.is_some_and(|date| !it.is_valid_on(date));
        if reason.is_some_and(has_ended) {
            return Err(SaftError::InvalidField("TaxExemptionCode"));
        }
    }
    document.customer().check()?;
    if is_generated(&document.customer_code) {
        return Err(SaftError::InvalidField("CustomerID"));
    }
    with_invoice(document, None, lines, totals, |invoice| invoice.check())
}

/// Whether the QR code can have the document. It refuses some things that SAF-T takes, and a
/// document can't be printed without it.
pub(crate) fn check_qr(document: &Document, totals: &Totals, mode: Mode) -> Result<(), IssueError> {
    qr_message(document, totals, mode).map(drop)
}

/// The text of the QR code. It's always the one the document was issued with, also after it's
/// cancelled (AT, frequently asked question 4443).
pub(crate) fn qr_message(
    document: &Document,
    totals: &Totals,
    mode: Mode,
) -> Result<String, IssueError> {
    // Also outside the total (Portaria n.º 302/2016, annex I, 4.1.4.20.3).
    let withheld = sum(document.withholdings.iter().map(|it| &it.amount));
    let withheld = withheld.ok_or(SaftError::InvalidField("WithholdingTaxAmount"))?;
    let kind = document.kind().ok_or(QrError::InvalidField("D"));
    QrFields {
        issuer_nif: &document.issuer_nif,
        customer_tax_id: &document.customer_nif,
        customer_country: &document.customer_country,
        document_type: kind.map_err(IssueError::Qr)?.code(),
        status: InvoiceStatus::Normal.code(),
        date: &document.date,
        number: &document.document_number,
        atcud: &document.atcud,
        amounts: Amounts::ByTax(&totals.taxes),
        stamp_duty: Decimal::ZERO,
        withheld,
        signature: Some(&document.signature),
        certificate: mode.certificate(),
        other: None,
    }
    .message()
    .map_err(IssueError::Qr)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn only_a_credit_note_with_each_line_once_can_be_longer() {
        let draft = |lines: &[u16], corrects_vat: bool| -> Draft {
            let lines = lines.iter().map(|line| {
                let mut json = serde_json::json!({ "discount_percent": "0", "tax_region": "PT" });
                if *line > 0 {
                    json["corrects"] = serde_json::json!({
                        "line_number": line, "quantity": "1", "unit_price": "1",
                        "discount_percent": "0", "returned_quantity": "0", "credited_net": "0"
                    });
                }
                if corrects_vat {
                    json["vat_correction"] = serde_json::json!({
                        "charged_vat_category": "NOR", "charged_vat_percent": "23",
                        "vat_base": "1", "charged_vat": "0.23", "due_vat": "0.06"
                    });
                }
                json
            });
            let lines: Vec<_> = lines.collect();
            let series = Uuid::nil();
            let json =
                serde_json::json!({ "series_id": series, "cash_vat": false, "lines": lines });
            serde_json::from_value(json).unwrap()
        };
        let each: Vec<u16> = (1..=2500).collect();
        let twice = [&each[..2000], &[1]].concat();
        for (kind, lines, corrects_vat, expected) in [
            ("FT", &vec![0; 2000], false, false),
            ("FT", &vec![0; 2001], false, true),
            ("NC", &each, false, false),
            ("NC", &twice, false, true),
            ("NC", &vec![1; 2000], false, false),
            // These can be divided and leave no cents, and take the longest to print.
            ("NC", &each, true, true),
            ("ND", &each, true, true),
            ("ND", &each, false, true),
        ] {
            let result = draft(lines, corrects_vat).is_too_long(kind);
            assert_eq!(result, expected, "{kind} {} {corrects_vat}", lines.len());
        }
    }
}
