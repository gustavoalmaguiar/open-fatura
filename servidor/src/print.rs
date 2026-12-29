// SPDX-License-Identifier: AGPL-3.0-or-later
use crate::access::{Session, begin_for};
use crate::document::{Document, DocumentLine, Issued, kind_of};
use crate::integrity::Stored;
use crate::issue::{FINAL_CONSUMER, FINAL_CONSUMER_NIF, IssueError, Issuer, qr_message, refuse};
use crate::receipt::{IssuedReceipt, Receipt, StoredReceipt};
use crate::saft::decimal;
use open_fatura_motor::saft::{Address, Customer, InvoiceType, SaftError};
use open_fatura_motor::{Decimal, parse_decimal, printed_characters, to_cents};
use open_fatura_servidor_protocol::printing::{
    LARGEST_PDF, LONGEST_REASON, PATIENCE, PROGRAMS, REFUSED, Row as SheetRow, Sheet, is_whole,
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
            let pdf = program
                .run(&seen.sheet()?)
                .await
                .map_err(IssueError::Printing)?;
            let (mut tx, now) = self.look(request, kind).await?;
            if !now.is_like(&seen) {
                // In the meantime someone else got the original, or cancelled the document. This PDF
                // doesn't say so, and is never given to anyone. Each of them happens only once.
                continue;
            }
            if now.is_original {
                sqlx::query(
                    "insert into audit_log (company_id, user_code, action, details)
                     values ($1, $2, $4, jsonb_build_object('document_id', $3))",
                )
                .bind(request.company)
                .bind(&now.user_code)
                .bind(request.document)
                .bind(match kind {
                    Kind::Document => "printed the original",
                    Kind::Receipt => "printed the original receipt",
                })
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
                stored.check(&self.keys).map(Paper::Document)
            }
            Kind::Receipt => {
                let stored: Option<Json<StoredReceipt>> = row.try_get("issued")?;
                let Json(stored) = stored.ok_or(IssueError::NotFound)?;
                stored.check(&self.keys).map(Paper::Receipt)
            }
        };
        let paper = match checked {
            Ok(paper) => paper,
            Err(problem) => return Err(refuse(tx, company, problem).await?),
        };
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
        let seen = Seen {
            user_code,
            paper,
            is_original,
        };
        Ok((tx, seen))
    }
}

enum Paper {
    Document(Issued),
    Receipt(IssuedReceipt),
}

impl Paper {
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

    fn sheet(&self) -> Result<Sheet, IssueError> {
        // Every series is for training (1.5). The certificate is never mentioned, because there is none.
        let mut notices = vec!["Documento emitido para fins de Formação"];
        if matches!(self.paper, Paper::Receipt(_)) {
            // For everything in table 4.4 of SAF-T (1.2).
            notices.push("Este documento não serve de fatura");
        }
        if self.paper.is_cancelled() {
            notices.push("DOCUMENTO ANULADO");
        }
        if !self.is_original {
            notices.push("2.ª via, não é o original");
        }
        let notices = notices.into_iter().map(Into::into).collect();
        match &self.paper {
            Paper::Document(issued) => sheet(&issued.document, notices),
            Paper::Receipt(issued) => receipt_sheet(&issued.receipt, notices),
        }
    }
}

const WATERMARK: &str = "FORMAÇÃO";

/// The four characters say nothing by themselves. Whether they go in a document of a program with no
/// certificate is an open question (docs/duvidas-at.md, 6.9).
fn printed(signature: &str) -> Result<String, IssueError> {
    let hash = IssueError::Invalid(SaftError::InvalidField("Hash"));
    printed_characters(signature).ok_or(hash)
}

/// Every word of a receipt. No law has a list of them, as the Código do IVA has for invoices. There are the ones
/// for every document of the program (Despacho n.º 8632/2014, 1.2 and 2.2, and Portaria n.º 195/2020), the ones that
/// waive the tax (Código do IRS, article 101-B(2)), and what makes it a receipt: who received what, and for what.
fn receipt_sheet(receipt: &Receipt, notices: Vec<String>) -> Result<Sheet, IssueError> {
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
    // The tax is after the total, and doesn't change it. Nobody can change what the field is called (2.2.7), so the
    // law that the user wrote goes apart. There is one field for each tax, or a long list would push the total away
    // from the last page.
    let mut after_total = Vec::new();
    let mut reasons = Vec::new();
    for (kind, tax) in [("IRS", "IRS"), ("IRC", "IRC"), ("IS", "Imposto do Selo")] {
        let of_this: Vec<_> = receipt
            .withholdings
            .iter()
            .filter(|it| it.kind == kind)
            .collect();
        let name = format!("Retenção na fonte de {tax}");
        let mut sum = Decimal::ZERO;
        for withheld in &of_this {
            sum = add(sum, decimal(&withheld.amount, "WithholdingTaxAmount")?)?;
            // Without its amount, which can't be before the total, and these can.
            reasons.push(format!("{name}: {}", withheld.description));
        }
        if !of_this.is_empty() {
            after_total.push((name, money(sum)));
        }
    }
    reasons.extend(receipt.waives_withholding.then(|| WAIVER.to_string()));
    // Also when nothing did, because the total alone looks like what came in.
    after_total.push(("Recebido".into(), euros(&receipt.totals().received)?));
    let mut payments = Vec::with_capacity(receipt.payments.len());
    for payment in &receipt.payments {
        // They can go under the documents, and can't look like some more of them.
        let name = format!(
            "Recebido {}, {}",
            mechanism(&payment.mechanism)?,
            payment.date
        );
        payments.push((name, euros(&payment.amount)?));
    }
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
        watermark: WATERMARK.into(),
        customer: customer(&receipt.customer()),
        details: Vec::new(),
        columns: ["Documento", "Data", "Pago neste recibo"]
            .map(Into::into)
            .into(),
        rows,
        nothing_carried: euros("0")?,
        // It doesn't separate the VAT (docs/duvidas-at.md, 5.7).
        taxes: Vec::new(),
        reasons,
        totals: vec![("Total".into(), euros(&receipt.total)?)],
        after_total,
        payments,
        signature: printed(&receipt.signature)?,
        atcud: format!("ATCUD:{}", receipt.atcud),
        qr: receipt.qr_message()?,
    })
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
        InvoiceType::CreditNote => Some("Nota de crédito"),
        InvoiceType::DebitNote => Some("Nota de débito"),
        _ => None,
    }
}

/// Every word of a document. The law asks for them in the Código do IVA, article 36, and in the
/// Despacho n.º 8632/2014, 2.2. How the page looks isn't here (docs/duvidas-at.md, 2.7).
fn sheet(document: &Document, notices: Vec<String>) -> Result<Sheet, IssueError> {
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
        watermark: WATERMARK.into(),
        customer: customer(&document.customer()),
        details: details(document),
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
        after_total: Vec::new(),
        payments: Vec::new(),
        signature: printed(&document.signature)?,
        atcud: format!("ATCUD:{}", document.atcud),
        qr: qr_message(document, &document.motor_totals()?)?,
    })
}

/// Without the words that only SAF-T needs for what isn't known.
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
        known(customer.name, FINAL_CONSUMER),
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

fn details(document: &Document) -> Vec<(String, String)> {
    let mut details = Vec::new();
    let mut add = |name: &str, value: Option<&str>| {
        if let Some(value) = value {
            details.push((name.to_string(), value.to_string()));
        }
    };
    let first = document.lines.first();
    // Código do IVA, article 36(6). The reason isn't mandatory.
    add(
        "Corrige a fatura",
        first.and_then(|it| it.corrects_document_number.as_deref()),
    );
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
    let mut carried = Carried::default();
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
    let mut carried = Carried::default();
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

/// What the lines up to one of them add up to. It's rounded for each tax, as in the totals. All the lines
/// together could be a cent away from them. After a line without an amount, it says nothing.
#[derive(Default)]
struct Carried<'a> {
    is_unknown: bool,
    /// The exact sum of each region, category and rate, and the rounded one.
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
        *rounded = to_cents(*exact);
        self.total = add(without, *rounded)?;
        Ok(money(self.total))
    }
}

fn add(sum: Decimal, value: Decimal) -> Result<Decimal, SaftError> {
    sum.checked_add(value)
        .ok_or(SaftError::InvalidField("NetTotal"))
}

/// Why the totals of a credit note aren't the ones of its lines, if it took the cents that the notes before it
/// rounded away (docs/duvidas-at.md, 7.1). Whoever gets the note may add up the lines. It says in words which way
/// each amount goes, because no document has negative values (2.2.6).
fn settled_cents(document: &Document) -> Option<String> {
    let settled = document.settled()?;
    let told = |cents: &str, of: &str| {
        let cents = parse_decimal(cents)?;
        let way = if cents > Decimal::ZERO {
            "a mais"
        } else {
            "a menos"
        };
        (!cents.is_zero()).then(|| format!("{} {way} no {of}", money(cents.abs())))
    };
    let cents = [
        told(&settled.net, "valor sem IVA"),
        told(&settled.vat, "IVA"),
    ];
    let cents: Vec<_> = cents.into_iter().flatten().collect();
    let settles =
        "Esta nota acerta os cêntimos que as notas anteriores da mesma fatura arredondaram";
    Some(if cents.is_empty() {
        // One rate can have a cent more, and another one a cent less.
        format!("{settles}, entre taxas de IVA.")
    } else {
        format!("{settles}: {}.", cents.join(" e "))
    })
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

    #[test]
    fn a_line_without_an_amount_does_not_stop_the_page() {
        let tax = ("PT", "NOR", Decimal::ONE);
        let mut carried = Carried::default();
        let mut with = |value| carried.with(tax, value).unwrap();
        assert_eq!(with(Some(Decimal::ONE)), "1,00 €");
        assert_eq!([with(None), with(Some(Decimal::ONE))], ["", ""]);
    }
}
