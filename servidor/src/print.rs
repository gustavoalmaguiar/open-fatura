// SPDX-License-Identifier: AGPL-3.0-or-later
use crate::access::{Session, begin_for};
use crate::document::{Document, DocumentLine, Issued, Settled, kind_of, totals_add_up};
use crate::integrity::Stored;
use crate::issue::{FINAL_CONSUMER, FINAL_CONSUMER_NIF, IssueError, Issuer, qr_message, refuse};
use crate::mode::Mode;
use crate::paid::withholds_income;
use crate::receipt::{IssuedReceipt, Receipt, ReceiptPayment, StoredReceipt, is_item, sum};
use crate::records::OMITTED;
use crate::recover::OriginalError;
use crate::saft::decimal;
use open_fatura_motor::saft::{Address, Customer, InvoiceType, SaftError};
use open_fatura_motor::{Decimal, parse_decimal, printed_characters, to_cents};
use open_fatura_servidor_protocol::printing::{
    LARGEST_PDF, LONGEST_REASON, List, PATIENCE, PROGRAMS, REFUSED, Row as SheetRow, Sheet,
    is_whole, only_refuses_lists,
};
use sqlx::types::Json;
use sqlx::{Postgres, Row, Transaction};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;
use std::{fmt, io};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::Command;
use tokio::sync::Semaphore;
use tokio::time::timeout;
use uuid::Uuid;

#[derive(Debug)]
pub enum PrintingError {
    /// The program isn't there, or it stopped.
    Unavailable(io::Error),
    TimedOut,
    /// The program says why it can't print it, such as characters that the font doesn't have.
    Refused(String),
}

impl PrintingError {
    /// Whether it's a second copy of a paper with lists, and the program can't draw them. An original comes out without
    /// them instead.
    pub fn is_about_lists(&self) -> bool {
        matches!(self, Self::Refused(why) if only_refuses_lists(why))
    }
}

impl fmt::Display for PrintingError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unavailable(error) => write!(f, "the printing program isn't available: {error}"),
            Self::TimedOut => f.write_str("the printing program took too long"),
            Self::Refused(why) => write!(f, "the document can't be printed: {why}"),
        }
    }
}

impl std::error::Error for PrintingError {}

/// Where the printing program is.
#[derive(Debug)]
pub struct PrintingProgram {
    program: PathBuf,
    patience: Duration,
    running: Semaphore,
}

impl PrintingProgram {
    /// A relative path is from the current folder, and never one of the folders in `PATH`.
    pub fn new(program: impl Into<PathBuf>) -> Self {
        let program = program.into();
        Self {
            // It runs in another folder. This only fails if the path is empty or there is no current
            // folder, and then the program isn't found either.
            program: std::path::absolute(&program).unwrap_or(program),
            patience: PATIENCE,
            running: Semaphore::new(PROGRAMS),
        }
    }

    /// Changes how long to wait for a document.
    #[must_use]
    pub fn with_patience(self, patience: Duration) -> Self {
        Self { patience, ..self }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct PrintRequest<'a> {
    pub company: Uuid,
    /// Of anyone in the company, even someone who only reads.
    pub session: &'a Session,
    /// Or the receipt.
    pub document: Uuid,
}

#[derive(Debug, Clone, Copy)]
enum Kind {
    Document,
    Receipt,
}

/// The PDF of a document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Printed {
    /// Of the document, such as `FT A/1`.
    pub document_number: String,
    pub pdf: Vec<u8>,
    /// Only the first one is. The others say that they aren't (Despacho n.º 8632/2014, 2.2.15).
    pub is_original: bool,
}

impl PrintingProgram {
    /// Waits for its turn, and then for the program.
    async fn run(&self, sheet: &Sheet) -> Result<Vec<u8>, PrintingError> {
        // Nothing closes the semaphore, so it only fails if it takes too long.
        let Ok(Ok(_turn)) = timeout(self.patience, self.running.acquire()).await else {
            return Err(PrintingError::TimedOut);
        };
        timeout(self.patience, self.ask(sheet))
            .await
            .unwrap_or(Err(PrintingError::TimedOut))
    }

    async fn ask(&self, sheet: &Sheet) -> Result<Vec<u8>, PrintingError> {
        let sheet =
            serde_json::to_vec(sheet).map_err(|error| PrintingError::Unavailable(error.into()))?;
        let mut program = Command::new(&self.program)
            // It needs nothing from here, and these can have passwords.
            .env_clear()
            .current_dir("/")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .map_err(PrintingError::Unavailable)?;
        let (Some(mut input), Some(output), Some(errors)) = (
            program.stdin.take(),
            program.stdout.take(),
            program.stderr.take(),
        ) else {
            return Err(PrintingError::Unavailable(io::ErrorKind::BrokenPipe.into()));
        };
        let (mut pdf, mut why) = (Vec::new(), Vec::new());
        let (mut output, mut errors) = (output.take(LARGEST_PDF), errors.take(LONGEST_REASON));
        // All at once, or each one could be waiting for the other.
        let (_, read, _) = tokio::join!(
            // If it stops before reading everything, its exit says why.
            async move {
                let _ = input.write_all(&sheet).await;
            },
            output.read_to_end(&mut pdf),
            errors.read_to_end(&mut why),
        );
        read.map_err(PrintingError::Unavailable)?;
        let status = program.wait().await.map_err(PrintingError::Unavailable)?;
        match status.code() {
            Some(0) => {}
            // It says why, and it would say the same again.
            Some(code) if code == i32::from(REFUSED) => {
                let why = String::from_utf8_lossy(&why).trim().to_string();
                return Err(PrintingError::Refused(why));
            }
            // It crashed, or the system ended it.
            _ => {
                return Err(PrintingError::Unavailable(io::Error::other(
                    status.to_string(),
                )));
            }
        }
        if !is_whole(&pdf) {
            return Err(PrintingError::Unavailable(
                io::ErrorKind::InvalidData.into(),
            ));
        }
        Ok(pdf)
    }

    /// The PDF, and whether it has the lists. The program draws a sheet as it is or refuses it, so this always knows what
    /// is on the paper.
    async fn draw(&self, seen: &Seen) -> Result<(Vec<u8>, bool), IssueError> {
        let run = async |sheet: &Sheet| self.run(sheet).await.map_err(IssueError::Printing);
        if seen.had_lists {
            // Never with the sums instead, even if this program can't draw it.
            let notices = seen.notices(seen.paper.is_cancelled(), true);
            if let Some(sheet) = seen.with_lists(notices)? {
                return Ok((run(&sheet).await?, true));
            }
        }
        if seen.is_original
            && let Some(sheet) = seen.with_lists(seen.notices(false, false))?
        {
            // The copies say more, and have less room. If it didn't fit there, nobody could print it again.
            let copy = Sheet {
                notices: seen.notices(true, true),
                ..sheet.clone()
            };
            let drawn = match run(&copy).await {
                Ok(_) => run(&sheet).await,
                refused => refused,
            };
            match drawn {
                Ok(pdf) => return Ok((pdf, true)),
                // The sums say what is missing. For any other reason nobody gets a shorter original, or it would look
                // like there was no room, and all the copies would be like that.
                Err(IssueError::Printing(why)) if why.is_about_lists() => {}
                Err(other) => return Err(other),
            }
        }
        Ok((run(&seen.sheet()?).await?, false))
    }
}

impl Issuer {
    /// The PDF of a document, from what was saved when it was issued. Anyone in the company can ask,
    /// and their session has to last until the PDF is ready.
    ///
    /// Only the first one is the original. If the answer is lost on the way, the next one says that
    /// it isn't: nobody can tell whether the customer got it. Keep the file to send it again.
    ///
    /// A document that was changed isn't printed, and stops the company. A company that is stopped can
    /// still print the others.
    pub async fn print(
        &self,
        program: &PrintingProgram,
        request: PrintRequest<'_>,
    ) -> Result<Printed, IssueError> {
        self.print_one(program, request, Kind::Document).await
    }

    /// The same for a receipt.
    pub async fn print_receipt(
        &self,
        program: &PrintingProgram,
        request: PrintRequest<'_>,
    ) -> Result<Printed, IssueError> {
        self.print_one(program, request, Kind::Receipt).await
    }

    async fn print_one(
        &self,
        program: &PrintingProgram,
        request: PrintRequest<'_>,
        kind: Kind,
    ) -> Result<Printed, IssueError> {
        loop {
            // Nothing is locked while the program runs. It can take seconds, and someone may want to
            // cancel the document or correct it.
            let (tx, seen) = self.look(request, kind).await?;
            tx.commit().await?;
            let (pdf, has_lists) = program.draw(&seen).await?;
            let (mut tx, now) = self.look(request, kind).await?;
            if !now.is_like(&seen) {
                // In the meantime someone else got the original, or cancelled the document. This PDF
                // doesn't say so, and is never given to anyone. Each of them happens only once.
                continue;
            }
            if now.is_original {
                sqlx::query(
                    "insert into audit_log (company_id, user_code, action, details)
                     values ($1, $2, $4, jsonb_build_object('document_id', $3)
                         || case when $5 then '{\"lists\": true}' else '{}' end::jsonb)",
                )
                .bind(request.company)
                .bind(&now.user_code)
                .bind(request.document)
                .bind(match kind {
                    Kind::Document => "printed the original",
                    Kind::Receipt => "printed the original receipt",
                })
                .bind(has_lists)
                .execute(&mut *tx)
                .await?;
            }
            tx.commit().await?;
            return Ok(Printed {
                document_number: now.number().into(),
                pdf,
                is_original: now.is_original,
            });
        }
    }

    /// Reads a document to print it, and checks that it's as it was issued. It stays locked until the
    /// end of the transaction.
    async fn look(
        &self,
        request: PrintRequest<'_>,
        kind: Kind,
    ) -> Result<(Transaction<'static, Postgres>, Seen), IssueError> {
        let PrintRequest {
            company, document, ..
        } = request;
        let mut tx = begin_for(&self.pool, company, request.session).await?;
        // Whoever cancels it, or prints it too, waits.
        let lock = match kind {
            Kind::Document => "select * from lock_document($1)",
            Kind::Receipt => "select * from lock_receipt($1)",
        };
        let row = sqlx::query(lock).bind(document).fetch_one(&mut *tx).await?;
        let user_code = row.try_get("user_code")?;
        let checked = match kind {
            Kind::Document => {
                let stored: Option<Json<Stored>> = row.try_get("issued")?;
                let Json(stored) = stored.ok_or(IssueError::NotFound)?;
                let issued = stored.check(&self.keys);
                issued.map(|it| Paper::Document(Box::new(it)))
            }
            Kind::Receipt => {
                let stored: Option<Json<StoredReceipt>> = row.try_get("issued")?;
                let Json(stored) = stored.ok_or(IssueError::NotFound)?;
                let issued = stored.check(&self.keys);
                issued.map(|it| Paper::Receipt(Box::new(it)))
            }
        };
        let paper = match checked {
            Ok(paper) => paper,
            Err(problem) => return Err(refuse(tx, company, problem).await?),
        };
        let mode = Mode::of_issued(&mut tx, paper.series()).await?;
        // A recovered one has to say `Cópia do documento original - FTD FT A/6` (Despacho n.º 8632/2014, 2.2.10), and
        // whatever is about it has the number of the original (2.5.7). Nothing here writes that yet, and what the
        // original says never changes. So nothing comes out until then.
        let is_about_a_recovered_one: bool = sqlx::query_scalar(
            "select exists (
                 select from documents d
                 where d.company_id = current_company() and d.recovers_number is not null and (
                     d.id = $1
                     or exists (
                         select from documents o where o.company_id = current_company() and o.id = $1
                             and o.replaces_document_id = d.id
                     )
                     or exists (
                         select from document_lines l where l.company_id = current_company()
                             and l.document_id = $1 and l.corrects_document_id = d.id
                     )
                     or exists (
                         select from receipt_lines l where l.company_id = current_company()
                             and l.receipt_id = $1 and l.document_id = d.id
                     )
                 )
             )",
        )
        .bind(document)
        .fetch_one(&mut *tx)
        .await?;
        if is_about_a_recovered_one {
            return Err(IssueError::Original(OriginalError::CannotPrint));
        }
        // A receipt and a document can have the same identifier.
        let printed = match kind {
            Kind::Document => {
                "select exists (
                     select from audit_log where company_id = current_company() and document_id = $1
                         and action = 'printed the original'
                 )"
            }
            Kind::Receipt => "select is_receipt_printed($1)",
        };
        let was_printed: bool = sqlx::query_scalar(printed)
            .bind(document)
            .fetch_one(&mut *tx)
            .await?;
        let is_original = !was_printed && !paper.is_cancelled();
        // Without it, the original came out without them, also if it's from before there were any.
        let had_lists = "select exists (
                select from audit_log where company_id = current_company() and document_id = $1
                    and action = 'printed the original receipt' and details @> '{\"lists\": true}'
            )";
        let had_lists = match kind {
            Kind::Receipt if was_printed => {
                let had_lists = sqlx::query_scalar(had_lists).bind(document);
                had_lists.fetch_one(&mut *tx).await?
            }
            _ => false,
        };
        let seen = Seen {
            user_code,
            paper,
            is_original,
            had_lists,
            mode,
        };
        Ok((tx, seen))
    }
}

enum Paper {
    Document(Box<Issued>),
    Receipt(Box<IssuedReceipt>),
}

impl Paper {
    fn series(&self) -> Uuid {
        match self {
            Self::Document(issued) => issued.document.series_id,
            Self::Receipt(issued) => issued.receipt.series_id,
        }
    }

    fn is_cancelled(&self) -> bool {
        match self {
            Self::Document(issued) => issued.cancellation.is_some(),
            Self::Receipt(issued) => issued.cancellation.is_some(),
        }
    }
}

/// A document or a receipt as it is in the database, and who wants to print it.
struct Seen {
    user_code: String,
    paper: Paper,
    /// Nobody has the original yet, and it isn't cancelled.
    is_original: bool,
    /// The original has everything that was withheld of each document, and not only the sums.
    had_lists: bool,
    mode: Mode,
}

impl Seen {
    /// Whether a PDF of the other one still says the truth. The rest of a document never changes.
    fn is_like(&self, other: &Self) -> bool {
        self.is_original == other.is_original
            && self.paper.is_cancelled() == other.paper.is_cancelled()
    }

    fn number(&self) -> &str {
        match &self.paper {
            Paper::Document(issued) => &issued.document.document_number,
            Paper::Receipt(issued) => &issued.receipt.document_number,
        }
    }

    /// The whole sheet, that any program can draw. A second copy has the same as the original (Despacho n.º 8632/2014,
    /// 2.2.15).
    fn sheet(&self) -> Result<Sheet, IssueError> {
        let notices = self.notices(self.paper.is_cancelled(), !self.is_original);
        match &self.paper {
            Paper::Document(issued) => sheet(&issued.document, self.mode, notices),
            Paper::Receipt(issued) => receipt_sheet(&issued.receipt, self.mode, notices),
        }
    }

    /// The same with all that was withheld of each document, if [`Self::sheet`] only has the sums.
    fn with_lists(&self, notices: Vec<String>) -> Result<Option<Sheet>, IssueError> {
        match &self.paper {
            Paper::Document(_) => Ok(None),
            Paper::Receipt(issued) => receipt_sheet_with_lists(&issued.receipt, self.mode, notices),
        }
    }

    fn notices(&self, is_cancelled: bool, is_copy: bool) -> Vec<String> {
        let mut notices = vec![self.mode.notice()];
        if matches!(self.paper, Paper::Receipt(_)) {
            // For everything in table 4.4 of SAF-T (1.2).
            notices.push("Este documento não serve de fatura");
        }
        if is_cancelled {
            notices.push("DOCUMENTO ANULADO");
        }
        if is_copy {
            notices.push("2.ª via, não é o original");
        }
        notices.into_iter().map(Into::into).collect()
    }
}

/// The four characters say nothing by themselves. Whether they go in a document of a program with no
/// certificate is an open question (docs/duvidas-at.md, 6.9).
fn printed(signature: &str) -> Result<String, IssueError> {
    let hash = IssueError::Invalid(SaftError::InvalidField("Hash"));
    printed_characters(signature).ok_or(hash)
}

/// Every word of a receipt. No law has a list of them, as the Código do IVA has for invoices. There are the ones
/// for every document of the program (Despacho n.º 8632/2014, 1.2 and 2.2, and Portaria n.º 195/2020), the ones that
/// waive the tax (Código do IRS, article 101-B(2)), and what makes it a receipt: who received what, and for what.
fn receipt_sheet(receipt: &Receipt, mode: Mode, notices: Vec<String>) -> Result<Sheet, IssueError> {
    let taxes = by_tax(&kept_in(receipt)?)?;
    let withheld = in_words(&taxes, receipt.lines.len(), ASK_FOR_EACH);
    sheet_with(receipt, mode, notices, withheld)
}

/// The same with lists. `None` if the other already says it all.
fn receipt_sheet_with_lists(
    receipt: &Receipt,
    mode: Mode,
    notices: Vec<String>,
) -> Result<Option<Sheet>, IssueError> {
    let taxes = by_tax(&kept_in(receipt)?)?;
    if always_fits(&taxes, receipt.lines.len()) {
        return Ok(None);
    }
    sheet_with(receipt, mode, notices, in_lists(&taxes)).map(Some)
}

fn sheet_with(
    receipt: &Receipt,
    mode: Mode,
    notices: Vec<String>,
    mut withheld: Withheld,
) -> Result<Sheet, IssueError> {
    let mut carried = Decimal::ZERO;
    let mut rows = Vec::with_capacity(receipt.lines.len());
    for line in &receipt.lines {
        let kind = kind_of(&line.document_number).and_then(title);
        let kind = kind.ok_or(SaftError::InvalidField("OriginatingON"))?;
        carried = add(carried, decimal(&line.amount, "CreditAmount")?)?;
        rows.push(SheetRow {
            cells: vec![
                format!("{kind} {}", line.document_number),
                line.document_date.clone(),
                euros(&line.amount)?,
            ],
            carried: money(carried),
        });
    }
    let waiver = receipt.waives_withholding.then(|| WAIVER.to_string());
    withheld.reasons.extend(waiver);
    // Also when nothing did, because the total alone looks like what came in.
    let received = euros(&receipt.totals().received)?;
    withheld.after_total.push(("Recebido".into(), received));
    let payments = ways(&receipt.payments)?;
    let settled = match receipt.withholdings.is_empty() {
        true => "Pago neste recibo",
        false => "Liquidado neste recibo",
    };
    Ok(Sheet {
        title: "Recibo".into(),
        number: receipt.document_number.clone(),
        date: receipt.date.clone(),
        issuer: vec![
            receipt.issuer_name.clone(),
            receipt.issuer_address.clone(),
            format!("{} {}", receipt.issuer_postal_code, receipt.issuer_city),
            format!("NIF {}", receipt.issuer_nif),
        ],
        notices,
        watermark: mode.watermark().into(),
        customer: customer(&receipt.customer()),
        details: Vec::new(),
        // What was withheld is also settled, and nobody was paid that.
        columns: ["Documento", "Data", settled].map(Into::into).into(),
        rows,
        nothing_carried: euros("0")?,
        // It doesn't separate the VAT (docs/duvidas-at.md, 5.7).
        taxes: Vec::new(),
        reasons: withheld.reasons,
        totals: vec![("Total".into(), euros(&receipt.total)?)],
        after_total: withheld.after_total,
        payments,
        lists: withheld.lists,
        signature: printed(&receipt.signature)?,
        atcud: format!("ATCUD:{}", receipt.atcud),
        qr: receipt.qr_message(mode)?,
    })
}

/// Of how many documents the paper can say what was withheld without measuring it, counting one again for each other law.
/// With more, they could need another page after the one of the total, which has to be the last one (Despacho n.º
/// 8632/2014, 2.2.11), and it's the program that prints it that finds out. Measured with the longest numbers, amounts and
/// addresses that there can be (docs/base-de-dados.md).
///
/// It can't change: the second copies of the receipts that were already printed would have something else (2.2.15).
const MOST_EACH: usize = 3;

/// Whoever has the paper doesn't have the program.
const ASK_FOR_EACH: &str = "A retenção de cada fatura pode ser pedida a quem emitiu este recibo.";

/// The same for an invoice-receipt, which is about itself. It has the laws and the sum, and not how much is by each.
const ASK_FOR_EACH_LAW: &str =
    "O valor retido por cada lei pode ser pedido a quem emitiu esta fatura-recibo.";

/// What was withheld by a law: what the receipt has of it, what the paper says, the sum, and how much of each document.
struct ByLaw<'a> {
    law: &'a str,
    text: String,
    sum: Decimal,
    documents: Vec<(String, Decimal)>,
}

/// What was withheld of one tax, and what it's called on the paper.
struct ByTax<'a> {
    name: String,
    sum: Decimal,
    laws: Vec<ByLaw<'a>>,
}

impl ByTax<'_> {
    /// Whether the sum already says how much is of each document.
    fn says_it_all(&self, documents: usize) -> bool {
        self.laws.len() == 1 && documents == 1
    }

    /// With their numbers if what is under the sum also has them.
    fn reasons(&self, has_numbers: bool) -> impl Iterator<Item = String> {
        let has_numbers = has_numbers && self.laws.len() > 1;
        (1..).zip(&self.laws).map(move |(place, law)| {
            let (name, text) = (&self.name, &law.text);
            match has_numbers {
                true => format!("{name}, lei {place}: {text}"),
                false => format!("{name}: {text}"),
            }
        })
    }
}

/// What the paper says of what was withheld, after the total and next to the reasons.
///
/// It doesn't change the total, and comes after it. Nobody can change what the field is called (Despacho n.º 8632/2014,
/// 2.2.7), so the law that the user wrote goes with the reasons. Those can be before the total, and so have no
/// amounts. For the same reason, there is no column with them next to each document.
#[derive(Default)]
struct Withheld {
    reasons: Vec<String>,
    after_total: Vec<(String, String)>,
    lists: Vec<List>,
}

/// How it was paid, and when.
fn ways(payments: &[ReceiptPayment]) -> Result<Vec<(String, String)>, IssueError> {
    let ways = payments.iter().map(|payment| {
        // They can go under the documents, and can't look like some more of them.
        let mechanism = mechanism(&payment.mechanism)?;
        let name = format!("Recebido {mechanism}, {}", payment.date);
        Ok((name, euros(&payment.amount)?))
    });
    ways.collect()
}

/// Something that was withheld, and of which document.
struct Kept<'a> {
    kind: &'a str,
    law: &'a str,
    amount: &'a str,
    number: &'a str,
}

fn kept_in(receipt: &Receipt) -> Result<Vec<Kept<'_>>, IssueError> {
    let kept = receipt.withholdings.iter().map(|withheld| {
        let mut lines = receipt.lines.iter();
        let line = lines.find(|it| it.document_id == withheld.document_id);
        let line = line.ok_or(SaftError::InvalidField("OriginatingON"))?;
        Ok(Kept {
            kind: &withheld.kind,
            law: &withheld.description,
            amount: &withheld.amount,
            number: &line.document_number,
        })
    });
    kept.collect()
}

fn by_tax<'a>(all: &[Kept<'a>]) -> Result<Vec<ByTax<'a>>, IssueError> {
    let mut taxes = Vec::new();
    for (kind, tax) in [("IRS", "IRS"), ("IRC", "IRC"), ("IS", "Imposto do Selo")] {
        let mut sum = Decimal::ZERO;
        let mut laws: Vec<ByLaw<'_>> = Vec::new();
        for withheld in all.iter().filter(|it| it.kind == kind) {
            let amount = decimal(withheld.amount, "WithholdingTaxAmount")?;
            sum = add(sum, amount)?;
            let number = withheld.number.replace(' ', "\u{a0}");
            let law = withheld.law;
            let text = match kind == "IS" && is_item(law) {
                true => format!("verba {law}"),
                // An older receipt can have another text, and comes out as it did the first time.
                false => law.to_string(),
            };
            let place = laws.iter().position(|it| it.law == law);
            let place = place.unwrap_or(laws.len());
            if place == laws.len() {
                laws.push(ByLaw {
                    law,
                    text,
                    sum: Decimal::ZERO,
                    documents: Vec::new(),
                });
            }
            let law = &mut laws[place];
            law.sum = add(law.sum, amount)?;
            match law.documents.iter_mut().find(|it| it.0 == number) {
                Some((_, of_document)) => *of_document = add(*of_document, amount)?,
                None => law.documents.push((number, amount)),
            }
        }
        if !laws.is_empty() {
            let name = format!("Retenção na fonte de {tax}");
            taxes.push(ByTax { name, sum, laws });
        }
    }
    Ok(taxes)
}

/// Whether there is room for what was withheld of each document in any page.
fn always_fits(taxes: &[ByTax<'_>], documents: usize) -> bool {
    let taxes = taxes.iter().filter(|it| !it.says_it_all(documents));
    let each = taxes.flat_map(|it| it.laws.iter().map(|it| it.documents.len()));
    each.sum::<usize>() <= MOST_EACH
}

/// For any program: what is of each document if there is always room for it, and whom to ask if not.
fn in_words(taxes: &[ByTax<'_>], documents: usize, ask: &str) -> Withheld {
    let has_each = always_fits(taxes, documents);
    let mut withheld = Withheld::default();
    for tax in taxes {
        withheld.reasons.extend(tax.reasons(has_each));
        let after_total = &mut withheld.after_total;
        after_total.push((tax.name.clone(), money(tax.sum)));
        if has_each && !tax.says_it_all(documents) {
            let each = of_each_document(&tax.laws);
            after_total.extend(each.into_iter().map(|it| (it, String::new())));
        }
    }
    if !has_each {
        withheld.after_total.push((ask.into(), String::new()));
    }
    withheld
}

/// For a program that finds out if there is room. It only has them if [`in_words`] has the sums alone.
fn in_lists(taxes: &[ByTax<'_>]) -> Withheld {
    let mut withheld = Withheld::default();
    for (under, tax) in taxes.iter().enumerate() {
        withheld.reasons.extend(tax.reasons(true));
        let sum = (tax.name.clone(), money(tax.sum));
        withheld.after_total.push(sum);
        let lists = (1..).zip(&tax.laws).map(|(place, law)| List {
            under,
            name: match tax.laws.len() > 1 {
                true => format!("Lei {place}: {}", unbroken(law.sum)),
                false => String::new(),
            },
            items: law
                .documents
                .iter()
                .map(|(number, amount)| (number.clone(), unbroken(*amount)))
                .collect(),
        });
        withheld.lists.extend(lists);
    }
    withheld
}

/// Under the sum of a tax: `FT A/1: 20,00 €; FT A/2: 19,00 €`, or one of these for each law.
fn of_each_document(laws: &[ByLaw<'_>]) -> Vec<String> {
    let has_several = laws.len() > 1;
    let of_law = |(place, law): (usize, &ByLaw<'_>)| {
        let each = match &law.documents[..] {
            [(number, _)] => number.clone(),
            all => {
                let each = |(number, amount): &(String, Decimal)| {
                    format!("{number}:\u{a0}{}", unbroken(*amount))
                };
                all.iter().map(each).collect::<Vec<_>>().join("; ")
            }
        };
        match (has_several, &*each) {
            // An invoice-receipt doesn't give its own number.
            (true, "") => format!("Lei {place}: {}", unbroken(law.sum)),
            (true, each) => format!("Lei {place}: {} ({each})", unbroken(law.sum)),
            (false, _) => each,
        }
    };
    (1..).zip(laws).map(of_law).collect()
}

/// An amount that is never divided between two lines.
fn unbroken(amount: Decimal) -> String {
    money(amount).replace(' ', "\u{a0}")
}

/// Whoever doesn't want the tax withheld has to write exactly this (Código do IRS, article 101-B(2)).
const WAIVER: &str = "Sem retenção, nos termos do n.º 1 do artigo 101.º-B do Código do IRS.";

/// As in Portaria n.º 302/2016, annex I, 4.4.4.10.1, but shorter.
fn mechanism(code: &str) -> Result<&'static str, SaftError> {
    Ok(match code {
        "CC" => "por cartão de crédito",
        "CD" => "por cartão de débito",
        "CH" => "por cheque",
        "CI" => "por crédito documentário internacional",
        "CO" => "por cheque ou cartão oferta",
        "CS" => "por compensação de saldos",
        "DE" => "em dinheiro eletrónico",
        "LC" => "por letra comercial",
        "MB" => "por referência Multibanco",
        "NU" => "em numerário",
        "OU" => "por outro meio",
        "PR" => "por permuta de bens",
        "TB" => "por transferência bancária ou débito direto",
        "TR" => "em títulos de compensação extrassalarial",
        _ => return Err(SaftError::InvalidField("PaymentMechanism")),
    })
}

fn title(kind: InvoiceType) -> Option<&'static str> {
    match kind {
        InvoiceType::Invoice => Some("Fatura"),
        InvoiceType::InvoiceReceipt => Some("Fatura-recibo"),
        InvoiceType::CreditNote => Some("Nota de crédito"),
        InvoiceType::DebitNote => Some("Nota de débito"),
        _ => None,
    }
}

/// Every word of a document. The law asks for them in the Código do IVA, article 36, and in the
/// Despacho n.º 8632/2014, 2.2. How the page looks isn't here (docs/duvidas-at.md, 2.7).
fn sheet(document: &Document, mode: Mode, notices: Vec<String>) -> Result<Sheet, IssueError> {
    let title = document.kind().and_then(title);
    let title = title.ok_or(SaftError::InvalidField("InvoiceType"))?;
    let mut reasons = Vec::new();
    let (columns, rows) = if document.lines.iter().any(|it| it.charged_vat.is_some()) {
        vat_rows(document, &mut reasons)?
    } else {
        rows(document, &mut reasons)?
    };
    if document.cash_vat {
        // Decreto-Lei n.º 71/2013, annex, article 6(1).
        reasons.push("IVA - regime de caixa".to_string());
    }
    reasons.extend(settled_cents(document));
    reasons.extend(exact_total(document)?);
    let mut withheld = Withheld::default();
    let mut details = details(document);
    // An invoice-receipt says it at the top, or the customer could pay it again.
    if let Some(last) = document.payments.iter().map(|it| &it.date).max() {
        let kept = document.withholdings.iter().map(|it| Kept {
            kind: &it.kind,
            law: &it.description,
            amount: &it.amount,
            // It's all of this one, so the number would say nothing, and take the room of the total.
            number: "",
        });
        withheld = in_words(&by_tax(&kept.collect::<Vec<_>>())?, 1, ASK_FOR_EACH_LAW);
        reasons.append(&mut withheld.reasons);
        // The words of the law can't change, so what they are for goes before them.
        let kinds = document.withholdings.iter().map(|it| &*it.kind);
        let rest = match withholds_income(kinds) {
            true => "Na parte restante: ",
            false => "",
        };
        reasons.extend(
            document
                .waives_withholding
                .map(|_| format!("{rest}{WAIVER}")),
        );
        let received = sum(document.payments.iter().map(|it| &it.amount));
        let received = received.ok_or(SaftError::InvalidField("PaymentAmount"))?;
        withheld
            .after_total
            .push(("Recebido".into(), money(received)));
        let paid = paid_on(last, !document.withholdings.is_empty());
        details.push(("Pago".into(), paid));
    }
    let mut taxes = vec![["Taxa", "Base", "IVA"].map(str::to_string).to_vec()];
    for tax in &document.taxes {
        let rate = rate(&tax.vat_percent, &tax.tax_region)?;
        taxes.push(vec![rate, euros(&tax.base)?, euros(&tax.vat)?]);
    }
    let texts = |it: Vec<&str>| it.into_iter().map(Into::into).collect();
    Ok(Sheet {
        title: title.into(),
        number: document.document_number.clone(),
        date: document.date.clone(),
        issuer: vec![
            document.issuer_name.clone(),
            document.issuer_address.clone(),
            format!("{} {}", document.issuer_postal_code, document.issuer_city),
            format!("NIF {}", document.issuer_nif),
        ],
        notices,
        watermark: mode.watermark().into(),
        customer: customer(&document.customer()),
        details,
        columns: texts(columns),
        rows,
        nothing_carried: euros("0")?,
        taxes,
        reasons,
        totals: vec![
            ("Total sem IVA".into(), euros(&document.net)?),
            ("IVA".into(), euros(&document.vat)?),
            ("Total".into(), euros(&document.gross)?),
        ],
        after_total: withheld.after_total,
        payments: ways(&document.payments)?,
        lists: Vec::new(),
        signature: printed(&document.signature)?,
        atcud: format!("ATCUD:{}", document.atcud),
        qr: qr_message(document, &document.motor_totals()?, mode)?,
    })
}

/// What was withheld isn't for whoever sold, but the customer still has to hand it over to the state. So then the page
/// doesn't say that there is nothing left to pay.
fn paid_on(date: &str, has_withheld: bool) -> String {
    const MONTHS: [&str; 12] = [
        "janeiro",
        "fevereiro",
        "março",
        "abril",
        "maio",
        "junho",
        "julho",
        "agosto",
        "setembro",
        "outubro",
        "novembro",
        "dezembro",
    ];
    let mut parts = date.splitn(3, '-').map(|it| it.parse::<usize>().ok());
    let mut next = || parts.next().flatten();
    let (year, month, day) = (next(), next(), next());
    let month = month.and_then(|it| MONTHS.get(it.checked_sub(1)?));
    let date = match (year, month, day) {
        (Some(year), Some(month), Some(day)) => format!("{day} de {month} de {year}"),
        _ => date.to_string(),
    };
    match has_withheld {
        true => date,
        false => format!("{date}. Nada a pagar."),
    }
}

/// Without the words that only SAF-T needs for what isn't known. Whoever only gave their NIF has only that. They aren't a
/// "Consumidor final", which is for the ones who don't give it (Despacho n.º 8632/2014, 2.2.5).
fn customer(customer: &Customer<'_>) -> Vec<String> {
    let unknown = Address::UNKNOWN;
    let known = |text: &str, unknown: &str| (text != unknown).then(|| text.to_string());
    let place = [
        known(customer.address.postal_code, unknown.postal_code),
        known(customer.address.city, unknown.city),
        known(customer.address.country, unknown.country)
            .filter(|country| country != "PT")
            .map(|country| format!("({country})")),
    ];
    let place = place.into_iter().flatten().collect::<Vec<_>>().join(" ");
    let mut lines: Vec<_> = [
        known(customer.name, FINAL_CONSUMER).filter(|it| it != OMITTED),
        known(customer.address.detail, unknown.detail),
        Some(place).filter(|it| !it.is_empty()),
    ]
    .into_iter()
    .flatten()
    .collect();
    lines.push(if customer.tax_id == FINAL_CONSUMER_NIF {
        // Despacho n.º 8632/2014, 2.2.5.
        FINAL_CONSUMER.to_string()
    } else {
        format!("NIF {}", customer.tax_id)
    });
    lines
}

/// The one day of all the lines, if there is only one.
fn operation_date(document: &Document) -> Option<&str> {
    let mut dates = document.lines.iter().map(|it| it.tax_point_date.as_str());
    let first = dates.next()?;
    dates.all(|it| it == first).then_some(first)
}

pub(crate) fn details(document: &Document) -> Vec<(String, String)> {
    let mut details = Vec::new();
    let mut add = |name: &str, value: Option<&str>| {
        if let Some(value) = value {
            details.push((name.to_string(), value.to_string()));
        }
    };
    let first = document.lines.first();
    // Código do IVA, article 36(6). The reason isn't mandatory. An invoice in the place of another also says which
    // one it corrects (Ofício-Circulado n.º 25131/2026, point 66), and never why.
    let replaced = document
        .replaced()
        .map(|(number, date)| format!("{number}, de {date}"));
    let corrected = first.and_then(|it| it.corrects_document_number.as_deref());
    add("Corrige a fatura", corrected.or(replaced.as_deref()));
    add(
        "Motivo",
        first.and_then(|it| it.correction_reason.as_deref()),
    );
    // Article 36(5)(f).
    let date = operation_date(document).filter(|it| *it != document.date);
    add("Data da operação", date);
    details
}

type Rows = (Vec<&'static str>, Vec<SheetRow>);

fn rows(document: &Document, reasons: &mut Vec<String>) -> Result<Rows, IssueError> {
    let is_discounted = |it: &DocumentLine| Ok(!percent(&it.discount_percent)?.is_zero());
    let has_discount = document
        .lines
        .iter()
        .map(is_discounted)
        .collect::<Result<Vec<_>, IssueError>>()?
        .contains(&true);
    let mut columns = vec!["Descrição", "Qtd.", "Preço", "Desc.", "IVA", "Valor"];
    if !has_discount {
        columns.remove(3);
    }
    let mut carried = Carried {
        in_cents: !document.is_exact(),
        ..Carried::default()
    };
    let mut rows = Vec::new();
    let has_one_date = operation_date(document).is_some();
    let is_credit = document.kind() == Some(InvoiceType::CreditNote);
    for line in &document.lines {
        let price = decimal(&line.unit_price, "UnitPrice")?;
        let discount = percent(&line.discount_percent)?;
        let value = line.amount();
        let tax = (
            line.tax_region.as_str(),
            line.vat_category.as_str(),
            percent(&line.vat_percent)?,
        );
        let carried = carried.with(tax, value)?;
        let mut cells = vec![
            description(line, has_one_date, is_credit),
            quantity_of(line)?,
            format!("{} €", number(price, 2)),
            rate_of(line, reasons)?,
            value.map_or_else(String::new, money),
        ];
        if has_discount {
            let discount = match discount.is_zero() {
                true => String::new(),
                false => format!("{}%", number(discount, 0)),
            };
            cells.insert(3, discount);
        }
        rows.push(SheetRow { cells, carried });
    }
    Ok((columns, rows))
}

/// The lines of a note that corrects only the VAT. Both rates show (Ofício-Circulado n.º 25131/2026,
/// example 9).
fn vat_rows(document: &Document, reasons: &mut Vec<String>) -> Result<Rows, IssueError> {
    let columns = vec![
        "Descrição",
        "Qtd.",
        "Base",
        // Not the ones of the invoice, if another note came before.
        "Taxa anterior",
        "IVA anterior",
        "Taxa corrigida",
        "IVA corrigido",
        "Diferença",
    ];
    // In a document from before, each line is already in cents, so both ways give the same.
    let mut carried = Carried {
        in_cents: !document.is_exact(),
        ..Carried::default()
    };
    let mut rows = Vec::new();
    let has_one_date = operation_date(document).is_some();
    for line in &document.lines {
        let amount = |it: &Option<String>| {
            let text = it.as_deref().ok_or(SaftError::InvalidField("TaxBase"))?;
            decimal(text, "TaxBase")
        };
        let (charged, due) = (amount(&line.charged_vat)?, amount(&line.due_vat)?);
        // Never negative (2.2.6). The type of note says which way it goes.
        let difference = line.amount();
        let charged_percent = line.charged_vat_percent.as_deref().unwrap_or_default();
        let charged_category = line.charged_vat_category.as_deref().unwrap_or_default();
        let tax = (
            line.tax_region.as_str(),
            charged_category,
            percent(charged_percent)?,
        );
        let carried = carried.with(tax, difference)?;
        rows.push(SheetRow {
            cells: vec![
                // It changes neither the units nor the price.
                description(line, has_one_date, false),
                quantity_of(line)?,
                money(amount(&line.vat_base)?),
                rate(charged_percent, &line.tax_region)?,
                money(charged),
                rate_of(line, reasons)?,
                money(due),
                difference.map_or_else(String::new, money),
            ],
            carried,
        });
    }
    Ok((columns, rows))
}

/// What the lines up to one of them add up to, as in the totals. In a document from before, whose rates were
/// rounded one by one, so is this: all the lines together could be a cent away from its total. After a line without an
/// amount, it says nothing.
#[derive(Default)]
struct Carried<'a> {
    in_cents: bool,
    is_unknown: bool,
    /// The exact sum of each region, category and rate, and the one that counts.
    taxes: BTreeMap<(&'a str, &'a str, Decimal), (Decimal, Decimal)>,
    total: Decimal,
}

impl<'a> Carried<'a> {
    /// The text for the end of a page, once this line is there.
    fn with(
        &mut self,
        tax: (&'a str, &'a str, Decimal),
        value: Option<Decimal>,
    ) -> Result<String, SaftError> {
        self.is_unknown |= value.is_none();
        let Some(value) = value.filter(|_| !self.is_unknown) else {
            return Ok(String::new());
        };
        let (exact, rounded) = self.taxes.entry(tax).or_default();
        let without = add(self.total, -*rounded)?;
        *exact = add(*exact, value)?;
        *rounded = if self.in_cents {
            to_cents(*exact)
        } else {
            *exact
        };
        self.total = add(without, *rounded)?;
        Ok(money(self.total))
    }
}

fn add(sum: Decimal, value: Decimal) -> Result<Decimal, SaftError> {
    sum.checked_add(value)
        .ok_or(SaftError::InvalidField("NetTotal"))
}

/// Why the totals of a credit note aren't the ones of its lines, if it settles the cents of the notes of an invoice
/// (docs/duvidas-at.md, 7.1). Whoever gets the note may add up the lines. It says in words which way each amount goes,
/// because no document has negative values (2.2.6).
fn settled_cents(document: &Document) -> Option<String> {
    Some(told_cents(&document.settled()?, !document.is_exact()))
}

/// The page of a document never changes, so one from before keeps the words that it had. Then the total was always the
/// sum of the other two, and the page said nothing about it.
fn told_cents(settled: &Settled, in_cents: bool) -> String {
    let told = |cents: &str, of: &str| {
        let cents = parse_decimal(cents)?;
        let way = if cents > Decimal::ZERO {
            "a mais"
        } else {
            "a menos"
        };
        (!cents.is_zero()).then(|| format!("{} {way} no {of}", money(cents.abs())))
    };
    let mut cents: Vec<_> = [
        told(&settled.net, "valor sem IVA"),
        told(&settled.vat, "IVA"),
    ]
    .into_iter()
    .flatten()
    .collect();
    let settles = if in_cents {
        "Esta nota acerta os cêntimos que as notas anteriores da mesma fatura arredondaram"
    } else {
        cents.extend(told(&settled.gross, "total"));
        "Esta nota acerta os cêntimos para que as notas somem o total da fatura"
    };
    match cents.split_last() {
        // One rate can have a cent more, and another one a cent less.
        None => format!("{settles}, entre taxas de IVA."),
        Some((last, [])) => format!("{settles}: {last}."),
        Some((last, others)) => format!("{settles}: {} e {last}.", others.join(", ")),
    }
}

/// Whoever adds up what the page shows can be a cent away from the total. The page of an older document didn't say it.
/// The total of a note that settles something isn't the one of its lines, so there it only says that they are rounded.
fn exact_total(document: &Document) -> Result<Option<String>, IssueError> {
    let settled = document.settled();
    let adds_up = !document.is_exact()
        || document.lines_add_up() && totals_add_up(&document.motor_totals()?, settled.as_ref());
    Ok((!adds_up).then(|| {
        if settled.is_some() {
            return "As parcelas que aqui se mostram estão arredondadas ao cêntimo.".into();
        }
        "Os totais são calculados com os valores exatos. Podem diferir em cêntimos da soma dos valores \
         que aqui se mostram, que estão arredondados."
            .into()
    }))
}

/// With its unit. The space between them can end a line, and so can the ones in the unit.
fn quantity_of(line: &DocumentLine) -> Result<String, SaftError> {
    let unit = line.unit.replace(['\u{a0}', '\u{2007}', '\u{202f}'], " ");
    Ok(format!(
        "{} {unit}",
        number(decimal(&line.quantity, "Quantity")?, 0)
    ))
}

/// With its date, unless all the lines have the same one.
///
/// A credit note also says if the units came back. A note says what it changes (Código do IVA, article
/// 36(6)), and a return and a lower price are two different things (article 78(2)).
fn description(line: &DocumentLine, has_one_date: bool, is_credit: bool) -> String {
    let changes = match line.units_returned {
        Some(true) => Some("devolução"),
        Some(false) if is_credit => Some("redução do preço"),
        _ => None,
    };
    let date = (!has_one_date).then_some(line.tax_point_date.as_str());
    let notes: Vec<_> = changes.into_iter().chain(date).collect();
    if notes.is_empty() {
        line.description.clone()
    } else {
        format!("{} ({})", line.description, notes.join(", "))
    }
}

/// The rate of a line, with the number of the reason if it has none (2.2.14).
fn rate_of(line: &DocumentLine, reasons: &mut Vec<String>) -> Result<String, IssueError> {
    let rate = rate(&line.vat_percent, &line.tax_region)?;
    let Some(mention) = &line.exemption_mention else {
        return Ok(rate);
    };
    let is_same = |it: &String| it.split_once(' ').is_some_and(|(_, it)| it == mention);
    let place = reasons.iter().position(is_same).unwrap_or(reasons.len());
    if place == reasons.len() {
        reasons.push(format!("({}) {mention}", place + 1));
    }
    Ok(format!("{rate} ({})", place + 1))
}

fn rate(percent_text: &str, region: &str) -> Result<String, IssueError> {
    let rate = number(percent(percent_text)?, 0);
    Ok(match region {
        "PT" => format!("{rate}%"),
        "PT-AC" => format!("{rate}% Açores"),
        "PT-MA" => format!("{rate}% Madeira"),
        region => format!("{rate}% {region}"),
    })
}

fn percent(text: &str) -> Result<Decimal, SaftError> {
    decimal(text, "TaxPercentage")
}

fn euros(text: &str) -> Result<String, SaftError> {
    Ok(money(decimal(text, "GrossTotal")?))
}

/// In cents, as in the totals. If the totals get more decimal places (docs/duvidas-at.md, 3.4), the documents
/// that already exist still have to come out with these.
fn money(value: Decimal) -> String {
    format!("{} €", number(to_cents(value), 2))
}

/// The way numbers are written in Portugal: `1 234,5`. The spaces don't break the line.
fn number(value: Decimal, places: usize) -> String {
    let text = value.normalize().to_string();
    let (whole, fraction) = text.split_once('.').unwrap_or((&text, ""));
    let mut number = String::new();
    for (place, digit) in whole.chars().enumerate() {
        if place > 0 && (whole.len() - place).is_multiple_of(3) {
            number.push('\u{a0}');
        }
        number.push(digit);
    }
    if places > 0 || !fraction.is_empty() {
        number += &format!(",{fraction:0<places$}");
    }
    number
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::document::DocumentWithholding;
    use crate::receipt::{ReceiptLine, ReceiptPayment, ReceiptWithholding};
    use uuid::Uuid;

    #[test]
    fn writes_numbers_as_in_portugal() {
        for (value, places, expected) in [
            ("0", 2, "0,00"),
            ("1.5", 0, "1,5"),
            ("2.00", 0, "2"),
            ("999.9", 2, "999,90"),
            ("1000", 2, "1\u{a0}000,00"),
            ("1234567.891", 2, "1\u{a0}234\u{a0}567,891"),
        ] {
            let value = decimal(value, "").unwrap();
            assert_eq!(number(value, places), expected);
        }
        assert_eq!(money(decimal("0.005", "").unwrap()), "0,01 €");
    }

    /// The first ones are what the pages of older notes say, and they can't change (2.2.15).
    #[test]
    fn a_note_says_which_cents_it_settles() {
        let before =
            "Esta nota acerta os cêntimos que as notas anteriores da mesma fatura arredondaram";
        let now = "Esta nota acerta os cêntimos para que as notas somem o total da fatura";
        for (net, vat, gross, in_cents, expected) in [
            (
                "0.01",
                "-0.01",
                "0.00",
                true,
                format!("{before}: 0,01 € a mais no valor sem IVA e 0,01 € a menos no IVA."),
            ),
            (
                "0.00",
                "0.01",
                "0.01",
                true,
                format!("{before}: 0,01 € a mais no IVA."),
            ),
            (
                "0.00",
                "0.00",
                "0.00",
                true,
                format!("{before}, entre taxas de IVA."),
            ),
            (
                "0.00",
                "0.00",
                "0.01",
                false,
                format!("{now}: 0,01 € a mais no total."),
            ),
            (
                "-0.01",
                "0.00",
                "-0.01",
                false,
                format!("{now}: 0,01 € a menos no valor sem IVA e 0,01 € a menos no total."),
            ),
        ] {
            let settled = Settled {
                net: net.into(),
                vat: vat.into(),
                gross: gross.into(),
            };
            assert_eq!(
                told_cents(&settled, in_cents).replace('\u{a0}', " "),
                expected
            );
        }
    }

    /// The pages of older documents round each rate, and they have to stay like that.
    #[test]
    fn the_amount_carried_over_follows_the_totals_of_its_document() {
        let [normal, reduced] = ["NOR", "RED"].map(|it| ("PT", it, Decimal::ONE));
        for (in_cents, expected) in [(true, "8,98 €"), (false, "8,97 €")] {
            let mut carried = Carried {
                in_cents,
                ..Carried::default()
            };
            let amount = Some(Decimal::new(4485, 3));
            carried.with(normal, amount).unwrap();
            let both = carried.with(reduced, amount).unwrap();
            assert_eq!(both.replace('\u{a0}', " "), expected);
        }
    }

    #[test]
    fn a_line_without_an_amount_does_not_stop_the_page() {
        let tax = ("PT", "NOR", Decimal::ONE);
        let mut carried = Carried::default();
        let mut with = |value| carried.with(tax, value).unwrap();
        assert_eq!(with(Some(Decimal::ONE)), "1,00 €");
        assert_eq!([with(None), with(Some(Decimal::ONE))], ["", ""]);
    }

    /// The one of `receipt`, without anything withheld.
    const SHEET: &str = r#"{"title":"Recibo","number":"RG R/1","date":"2026-12-29","issuer":["Produtor de Exemplo","Rua do Produtor, 1","4700-001 Braga","NIF 599999993"],"notices":["Este documento não serve de fatura"],"watermark":"FORMAÇÃO","customer":["Cliente de Exemplo","Rua Um","4000-001 Porto","NIF 599999993"],"details":[],"columns":["Documento","Data","Pago neste recibo"],"rows":[{"cells":["Fatura FT A/1","2026-12-10","123,00 €"],"carried":"123,00 €"},{"cells":["Fatura FT A/2","2026-12-10","123,00 €"],"carried":"246,00 €"}],"nothing_carried":"0,00 €","taxes":[],"reasons":[],"totals":[["Total","246,00 €"]],"after_total":[["Recebido","246,00 €"]],"payments":[["Recebido por transferência bancária ou débito direto, 2026-12-29","246,00 €"]],"signature":"A3A3","atcud":"ATCUD:RGR000000-1","qr":"A:599999993*B:599999993*C:PT*D:RG*E:N*F:20261229*G:RG R/1*H:RGR000000-1*I1:0*L:246.00*N:0.00*O:246.00*Q:A3A3*R:0"}"#;

    /// With this many invoices, all of them of 123 euros.
    fn receipt(invoices: u128) -> Receipt {
        let line = |it: u128| ReceiptLine {
            document_id: Uuid::from_u128(it),
            document_number: format!("FT A/{it}"),
            document_date: "2026-12-10".into(),
            amount: "123.00".into(),
        };
        Receipt {
            company_id: Uuid::nil(),
            id: Uuid::nil(),
            series_id: Uuid::nil(),
            number: 1,
            document_number: "RG R/1".into(),
            atcud: "RGR000000-1".into(),
            date: "2026-12-29".into(),
            system_entry_date: "2026-12-29T10:00:00".into(),
            saved_at: 1_798_538_400,
            user_code: "ana".into(),
            issuer_nif: "599999993".into(),
            issuer_name: "Produtor de Exemplo".into(),
            issuer_address: "Rua do Produtor, 1".into(),
            issuer_city: "Braga".into(),
            issuer_postal_code: "4700-001".into(),
            customer_id: Some(Uuid::from_u128(1)),
            customer_code: "C1".into(),
            customer_nif: "599999993".into(),
            customer_name: "Cliente de Exemplo".into(),
            customer_address: "Rua Um".into(),
            customer_city: "Porto".into(),
            customer_postal_code: "4000-001".into(),
            customer_country: "PT".into(),
            waives_withholding: false,
            total: format!("{}.00", invoices * 123),
            lines: (1..=invoices).map(line).collect(),
            payments: vec![ReceiptPayment {
                mechanism: "TB".into(),
                amount: format!("{}.00", invoices * 123),
                date: "2026-12-29".into(),
            }],
            withholdings: Vec::new(),
            signature: "Ab3d".repeat(43),
            key_version: 1,
            content_hash: "x".into(),
        }
    }

    /// The customer keeps this much of one of the invoices.
    fn withhold(receipt: &mut Receipt, invoice: u128, kind: &str, law: &str, amount: &str) {
        receipt.withholdings.push(ReceiptWithholding {
            document_id: Uuid::from_u128(invoice),
            kind: kind.into(),
            description: law.into(),
            amount: amount.into(),
        });
        let paid = &mut receipt.payments[0].amount;
        *paid = (decimal(paid, "").unwrap() - decimal(amount, "").unwrap()).to_string();
    }

    fn sheet(receipt: &Receipt) -> Sheet {
        let notices = vec!["Este documento não serve de fatura".into()];
        receipt_sheet(receipt, Mode::Training, notices).unwrap()
    }

    fn with_lists(receipt: &Receipt) -> Option<Sheet> {
        receipt_sheet_with_lists(receipt, Mode::Training, sheet(receipt).notices).unwrap()
    }

    /// Written down before the series said what its documents are. Not even the QR code changed (Despacho n.º 8632/2014,
    /// 2.2.15, and AT, frequently asked question 4443).
    #[test]
    fn an_invoice_is_as_it_always_was() {
        const SHEET: &str = r#"{"title":"Fatura","number":"FT A/1","date":"2026-03-10","issuer":["Produtor de Exemplo","Rua do Produtor, 1","4700-001 Braga","NIF 599999993"],"notices":["A"],"watermark":"FORMAÇÃO","customer":["Consumidor final"],"details":[],"columns":["Descrição","Qtd.","Preço","IVA","Valor"],"rows":[{"cells":["Reuniões","1,5 h","10,00 €","0% (1)","15,00 €"],"carried":"15,00 €"},{"cells":["Reuniões","1,5 h","10,00 €","23%","15,00 €"],"carried":"30,00 €"}],"nothing_carried":"0,00 €","taxes":[["Taxa","Base","IVA"],["0%","15,00 €","0,00 €"],["23%","15,00 €","3,45 €"]],"reasons":["(1) Isento artigo 9.º do CIVA"],"totals":[["Total sem IVA","30,00 €"],["IVA","3,45 €"],["Total","33,45 €"]],"after_total":[],"payments":[],"signature":"A3A3","atcud":"ATCUD:AAAA1111-1","qr":"A:599999993*B:999999990*C:PT*D:FT*E:N*F:20260310*G:FT A/1*H:AAAA1111-1*I1:PT*I2:15.00*I7:15.00*I8:3.45*N:3.45*O:33.45*Q:A3A3*R:0"}"#;
        let invoice: Document = serde_json::from_str(INVOICE).unwrap();
        let sheet = super::sheet(&invoice, Mode::Training, vec!["A".into()]).unwrap();
        assert_eq!(serde_json::to_string(&sheet).unwrap(), SHEET);
    }

    /// Word by word, because the second copy has to be like the first one.
    #[test]
    fn a_receipt_without_tax_is_as_it_always_was() {
        let expected: serde_json::Value = serde_json::from_str(SHEET).unwrap();
        assert_eq!(serde_json::to_value(sheet(&receipt(2))).unwrap(), expected);
    }

    const INVOICE: &str = r#"{"company_id":"00000000-0000-0000-0000-000000000004","id":"00000000-0000-0000-0000-000000000001","series_id":"00000000-0000-0000-0000-000000000002","number":1,"document_number":"FT A/1","atcud":"AAAA1111-1","date":"2026-03-10","system_entry_date":"2026-03-10T15:00:00","saved_at":1773154800,"user_code":"ana","cash_vat":false,"issuer_nif":"599999993","issuer_name":"Produtor de Exemplo","issuer_address":"Rua do Produtor, 1","issuer_city":"Braga","issuer_postal_code":"4700-001","customer_id":null,"customer_code":"Consumidor final","customer_nif":"999999990","customer_name":"Consumidor final","customer_address":"Desconhecido","customer_city":"Desconhecido","customer_postal_code":"Desconhecido","customer_country":"PT","taxes":[{"tax_region":"PT","vat_category":"ISE","vat_percent":"0","base":"15.00","vat":"0.00"},{"tax_region":"PT","vat_category":"NOR","vat_percent":"23","base":"15.00","vat":"3.45"}],"net":"30.00","vat":"3.45","gross":"33.45","exact_amounts":true,"signature":"Ab3dAb3dAb3dAb3dAb3dAb3dAb3dAb3dAb3dAb3dAb3dAb3dAb3dAb3dAb3dAb3dAb3dAb3dAb3dAb3dAb3dAb3dAb3dAb3dAb3dAb3dAb3dAb3dAb3dAb3dAb3dAb3dAb3dAb3dAb3dAb3dAb3dAb3dAb3dAb3dAb3dAb3dAb3d","key_version":1,"lines":[{"line_number":1,"product_id":"00000000-0000-0000-0000-000000000003","product_code":"P1","product_kind":"S","product_description":"Consultoria","description":"Reuniões","unit":"h","quantity":"1.50","unit_price":"10","discount_percent":"0","tax_region":"PT","vat_category":"ISE","vat_percent":"0","exemption_code":"M07","exemption_mention":"Isento artigo 9.º do CIVA","tax_point_date":"2026-03-10","corrects_document_id":null,"corrects_document_number":null,"corrects_line":null,"correction_reason":null,"units_returned":null,"charged_vat_category":null,"charged_vat_percent":null,"vat_base":null,"charged_vat":null,"due_vat":null},{"line_number":2,"product_id":"00000000-0000-0000-0000-000000000003","product_code":"P1","product_kind":"S","product_description":"Consultoria","description":"Reuniões","unit":"h","quantity":"1.50","unit_price":"10","discount_percent":"0","tax_region":"PT","vat_category":"NOR","vat_percent":"23","exemption_code":null,"exemption_mention":null,"tax_point_date":"2026-03-10","corrects_document_id":null,"corrects_document_number":null,"corrects_line":null,"correction_reason":null,"units_returned":null,"charged_vat_category":null,"charged_vat_percent":null,"vat_base":null,"charged_vat":null,"due_vat":null}],"content_hash":"x"}"#;

    /// There is no other invoice, it isn't a receipt, and what is under the sum has no room for its own number.
    #[test]
    fn an_invoice_receipt_only_speaks_of_itself() {
        let of = |laws: &[&str]| {
            let mut paid: Document = serde_json::from_str(INVOICE).unwrap();
            paid.payments = receipt(1).payments;
            paid.withholdings = laws
                .iter()
                .map(|law| DocumentWithholding {
                    kind: "IRS".into(),
                    description: (*law).into(),
                    amount: "10.00".into(),
                })
                .collect();
            super::sheet(&paid, Mode::Training, vec!["A".into()]).unwrap()
        };
        let names = |sheet: &Sheet| {
            let names = sheet.after_total.iter().map(|(name, _)| name.clone());
            names.collect::<Vec<_>>()
        };
        let several = of(&["A", "B", "A", "C"]);
        let expected = [
            "Retenção na fonte de IRS",
            "Lei 1: 20,00\u{a0}€",
            "Lei 2: 10,00\u{a0}€",
            "Lei 3: 10,00\u{a0}€",
            "Recebido",
        ];
        assert_eq!(names(&several), expected);
        // With the longest amounts, a line that also had the number of the document took two, and then the total wasn't on
        // the last page (Despacho n.º 8632/2014, 2.2.11). The one that draws the pages isn't here to say it.
        assert!(names(&several).iter().all(|it| it.chars().count() < 40));
        let many = of(&["A", "B", "C", "D"]);
        let expected = ["Retenção na fonte de IRS", ASK_FOR_EACH_LAW, "Recebido"];
        assert_eq!(names(&many), expected);
        for law in ["A", "B", "C", "D"] {
            let reason = format!("Retenção na fonte de IRS: {law}");
            assert!(many.reasons.contains(&reason), "{:?}", many.reasons);
        }
    }

    #[test]
    fn the_paper_says_how_much_was_withheld_of_each_invoice() {
        let named = |it: &str, value: &str| (it.replace('_', "\u{a0}"), value.to_string());
        // The sum says it all.
        let mut one = receipt(1);
        withhold(&mut one, 1, "IRS", "Lei B", "20");
        let one = sheet(&one);
        assert_eq!(one.columns[2], "Liquidado neste recibo");
        assert_eq!(one.reasons, ["Retenção na fonte de IRS: Lei B"]);
        let expected = [
            named("Retenção na fonte de IRS", "20,00 €"),
            named("Recebido", "103,00 €"),
        ];
        assert_eq!(one.after_total, expected);

        // One law of each tax, and only one of the invoices.
        let mut several = receipt(2);
        withhold(&mut several, 1, "IRS", "Lei B", "20");
        withhold(&mut several, 2, "IRS", "Lei B", "1019");
        // As in a receipt from before stamp duty only had the code of the item.
        withhold(&mut several, 2, "IS", "Lei do selo", "4");
        let expected = [
            named("Retenção na fonte de IRS", "1\u{a0}039,00 €"),
            named("FT_A/1:_20,00_€; FT_A/2:_1_019,00_€", ""),
            named("Retenção na fonte de Imposto do Selo", "4,00 €"),
            named("FT_A/2", ""),
        ];
        let several = sheet(&several);
        assert_eq!(several.after_total[..4], expected);
        let duty = "Retenção na fonte de Imposto do Selo: Lei do selo";
        assert_eq!(several.reasons[1], duty);

        // Only stamp duty has items.
        let mut duty = receipt(1);
        withhold(&mut duty, 1, "IS", "22.2", "4");
        withhold(&mut duty, 1, "IRC", "94", "5");
        let expected = [
            "Retenção na fonte de IRC: 94",
            "Retenção na fonte de Imposto do Selo: verba 22.2",
        ];
        assert_eq!(sheet(&duty).reasons, expected);

        // Several laws of the same tax, and the same one twice.
        let mut laws = receipt(2);
        withhold(&mut laws, 1, "IRS", "Lei B", "20");
        withhold(&mut laws, 2, "IRS", "Lei C", "12");
        withhold(&mut laws, 2, "IRS", "Lei B", "9");
        withhold(&mut laws, 2, "IRS", "Lei B", "10");
        let laws = sheet(&laws);
        let expected = [
            named("Retenção na fonte de IRS", "51,00 €"),
            named("Lei 1: 39,00_€ (FT_A/1:_20,00_€; FT_A/2:_19,00_€)", ""),
            named("Lei 2: 12,00_€ (FT_A/2)", ""),
            named("Recebido", "195,00 €"),
        ];
        assert_eq!(laws.after_total, expected);
        // These can be before the total, and so have no amounts.
        let expected = [
            "Retenção na fonte de IRS, lei 1: Lei B",
            "Retenção na fonte de IRS, lei 2: Lei C",
        ];
        assert_eq!(laws.reasons, expected);
        assert!(laws.payments.iter().all(|it| !it.0.contains("Lei")));
    }

    /// With more, the total could be left out of the last page. The paper says that it's not all there.
    #[test]
    fn a_long_list_of_what_was_withheld_is_only_for_who_measures_it() {
        assert_eq!(MOST_EACH, 3);
        let of = |invoices: u128, laws: usize| {
            let mut receipt = receipt(invoices);
            for invoice in 1..=invoices {
                // The second tax is one more list, and counts for the same limit.
                let kind = if invoice > 2 { "IRC" } else { "IRS" };
                let law = format!("Lei {}", invoice as usize % laws);
                withhold(&mut receipt, invoice, kind, &law, "23");
            }
            receipt.waives_withholding = true;
            receipt
        };
        let names = |it: &Sheet| {
            let names = it.after_total.iter().map(|it| it.0.replace('\u{a0}', " "));
            names.collect::<Vec<_>>()
        };
        let expected = [
            "Retenção na fonte de IRS",
            "FT A/1: 23,00 €; FT A/2: 23,00 €",
            "Retenção na fonte de IRC",
            "FT A/3",
            "Recebido",
        ];
        assert_eq!(names(&sheet(&of(3, 1))), expected);
        assert_eq!(with_lists(&of(3, 1)), None);
        for laws in [1, 2] {
            let sums = sheet(&of(4, laws));
            let expected = [
                "Retenção na fonte de IRS",
                "Retenção na fonte de IRC",
                "A retenção de cada fatura pode ser pedida a quem emitiu este recibo.",
                "Recebido",
            ];
            assert_eq!(names(&sums), expected);
            assert_eq!(sums.lists, []);
            // Nothing has the number of a law, so the reasons don't either.
            assert!(sums.reasons.iter().all(|it| !it.contains(", lei")));
            assert_eq!(sums.reasons.len(), laws * 2 + 1);

            let mut all = with_lists(&of(4, laws)).unwrap();
            let list = |under, name: &str, invoices: &[u32]| List {
                under,
                name: name.replace('_', "\u{a0}"),
                items: invoices
                    .iter()
                    .map(|it| (format!("FT\u{a0}A/{it}"), "23,00\u{a0}€".into()))
                    .collect(),
            };
            let (one, two) = ("Lei 1: 23,00_€", "Lei 2: 23,00_€");
            let expected = match laws {
                1 => vec![list(0, "", &[1, 2]), list(1, "", &[3, 4])],
                _ => vec![
                    list(0, one, &[1]),
                    list(0, two, &[2]),
                    list(1, one, &[3]),
                    list(1, two, &[4]),
                ],
            };
            assert_eq!(all.lists, expected);
            let numbered = all.reasons.iter().filter(|it| it.contains(", lei"));
            assert_eq!(numbered.count(), (laws - 1) * 4);
            assert_eq!(all.reasons.len(), sums.reasons.len());
            // The rest is the same.
            let mut same = sums;
            same.after_total.remove(2);
            (all.lists, all.reasons) = (Vec::new(), same.reasons.clone());
            assert_eq!(all, same);
        }

        // The same invoice counts once for each law, and the sum of an only one says it all.
        for (laws, fits) in [(3, true), (4, false)] {
            let mut one = receipt(1);
            for law in 1..=laws {
                withhold(&mut one, 1, "IRS", &format!("Lei {law}"), "10");
            }
            withhold(&mut one, 1, "IS", "22.2", "1");
            let all = names(&sheet(&one));
            assert_eq!(all.iter().any(|it| it == "Lei 1: 10,00 € (FT A/1)"), fits);
            assert_eq!(all.iter().any(|it| it == ASK_FOR_EACH), !fits);
        }
    }
}
