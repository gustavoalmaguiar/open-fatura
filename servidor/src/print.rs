// SPDX-License-Identifier: AGPL-3.0-or-later
use crate::access::{Session, begin_for};
use crate::document::{Document, DocumentLine, Issued};
use crate::integrity::Stored;
use crate::issue::{FINAL_CONSUMER, FINAL_CONSUMER_NIF, IssueError, Issuer, qr_message, refuse};
use crate::saft::decimal;
use open_fatura_motor::saft::{Address, InvoiceType, SaftError};
use open_fatura_motor::{Decimal, printed_characters, to_cents};
use serde::Serialize;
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

/// How long a document can wait for others, and then how long it can take. The longest documents take
/// 3.7 seconds in a fast computer.
const PATIENCE: Duration = Duration::from_secs(20);
/// No document gets near this.
const LARGEST_PDF: u64 = 64 * 1024 * 1024;
const LONGEST_REASON: u64 = 2000;
/// How many documents are printed at once. The others wait.
const PROGRAMS: usize = 4;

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
    pub document: Uuid,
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

/// The same as `Sheet` in the printing program. That crate brings a whole typesetter, so this one
/// doesn't depend on it.
#[derive(Debug, Serialize)]
struct Sheet {
    title: &'static str,
    number: String,
    date: String,
    issuer: Vec<String>,
    notices: Vec<&'static str>,
    watermark: &'static str,
    customer: Vec<String>,
    details: Vec<(&'static str, String)>,
    columns: Vec<&'static str>,
    rows: Vec<SheetRow>,
    nothing_carried: String,
    taxes: Vec<Vec<String>>,
    reasons: Vec<String>,
    totals: Vec<(&'static str, String)>,
    signature: String,
    atcud: String,
    qr: String,
}

#[derive(Debug, Serialize)]
struct SheetRow {
    cells: Vec<String>,
    carried: String,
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
            Some(1) => {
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
        let is_whole = pdf.starts_with(b"%PDF-") && pdf.trim_ascii_end().ends_with(b"%%EOF");
        if !is_whole {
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
        loop {
            // Nothing is locked while the program runs. It can take seconds, and someone may want to
            // cancel the document or correct it.
            let (tx, seen) = self.look(request).await?;
            tx.commit().await?;
            let pdf = program
                .run(&sheet(&seen.issued, seen.is_original)?)
                .await
                .map_err(IssueError::Printing)?;
            let (mut tx, now) = self.look(request).await?;
            if !now.is_like(&seen) {
                // In the meantime someone else got the original, or cancelled the document. This PDF
                // doesn't say so, and is never given to anyone. Each of them happens only once.
                continue;
            }
            if now.is_original {
                sqlx::query(
                    "insert into audit_log (company_id, user_code, action, details)
                     values ($1, $2, 'printed the original', jsonb_build_object('document_id', $3))",
                )
                .bind(request.company)
                .bind(now.user_code)
                .bind(request.document)
                .execute(&mut *tx)
                .await?;
            }
            tx.commit().await?;
            return Ok(Printed {
                document_number: now.issued.document.document_number,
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
    ) -> Result<(Transaction<'static, Postgres>, Seen), IssueError> {
        let PrintRequest {
            company, document, ..
        } = request;
        let mut tx = begin_for(&self.pool, company, request.session).await?;
        // Whoever cancels it, or prints it too, waits.
        let row = sqlx::query("select * from lock_document($1)")
            .bind(document)
            .fetch_one(&mut *tx)
            .await?;
        let user_code = row.try_get("user_code")?;
        let stored: Option<Json<Stored>> = row.try_get("issued")?;
        let Json(stored) = stored.ok_or(IssueError::NotFound)?;
        let issued = match stored.check(&self.keys) {
            Ok(issued) => issued,
            Err(problem) => return Err(refuse(tx, company, problem).await?),
        };
        let was_printed: bool = sqlx::query_scalar(
            "select exists (
                 select from audit_log where company_id = current_company() and document_id = $1
                     and action = 'printed the original'
             )",
        )
        .bind(document)
        .fetch_one(&mut *tx)
        .await?;
        let is_original = !was_printed && issued.cancellation.is_none();
        let seen = Seen {
            user_code,
            issued,
            is_original,
        };
        Ok((tx, seen))
    }
}

/// A document as it is in the database, and who wants to print it.
struct Seen {
    user_code: String,
    issued: Issued,
    /// Nobody has the original yet, and it isn't cancelled.
    is_original: bool,
}

impl Seen {
    /// Whether a PDF of the other one still says the truth. The rest of a document never changes.
    fn is_like(&self, other: &Self) -> bool {
        let is_cancelled = |it: &Self| it.issued.cancellation.is_some();
        self.is_original == other.is_original && is_cancelled(self) == is_cancelled(other)
    }
}

/// Every word of a document. The law asks for them in the Código do IVA, article 36, and in the
/// Despacho n.º 8632/2014, 2.2.
fn sheet(issued: &Issued, is_original: bool) -> Result<Sheet, IssueError> {
    let document = &issued.document;
    let title = match document.kind() {
        Some(InvoiceType::Invoice) => "Fatura",
        Some(InvoiceType::CreditNote) => "Nota de crédito",
        Some(InvoiceType::DebitNote) => "Nota de débito",
        _ => return Err(SaftError::InvalidField("InvoiceType").into()),
    };
    // Every series is for training (1.5). The certificate is never mentioned, because there is none.
    let mut notices = vec!["Documento emitido para fins de Formação"];
    if issued.cancellation.is_some() {
        notices.push("DOCUMENTO ANULADO");
    }
    if !is_original {
        notices.push("2.ª via, não é o original");
    }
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
    let mut taxes = vec![["Taxa", "Base", "IVA"].map(str::to_string).to_vec()];
    for tax in &document.taxes {
        let rate = rate(&tax.vat_percent, &tax.tax_region)?;
        taxes.push(vec![rate, euros(&tax.base)?, euros(&tax.vat)?]);
    }
    // The four characters say nothing by themselves. Whether they go in a document of a program with
    // no certificate is an open question (docs/duvidas-at.md, 6.9).
    let signature = printed_characters(&document.signature)
        .ok_or(IssueError::Invalid(SaftError::InvalidField("Hash")))?;
    Ok(Sheet {
        title,
        number: document.document_number.clone(),
        date: document.date.clone(),
        issuer: vec![
            document.issuer_name.clone(),
            document.issuer_address.clone(),
            format!("{} {}", document.issuer_postal_code, document.issuer_city),
            format!("NIF {}", document.issuer_nif),
        ],
        notices,
        watermark: "FORMAÇÃO",
        customer: customer(document),
        details: details(document),
        columns,
        rows,
        nothing_carried: euros("0")?,
        taxes,
        reasons,
        totals: vec![
            ("Total sem IVA", euros(&document.net)?),
            ("IVA", euros(&document.vat)?),
            ("Total", euros(&document.gross)?),
        ],
        signature,
        atcud: format!("ATCUD:{}", document.atcud),
        qr: qr_message(document, &document.motor_totals()?)?,
    })
}

/// Without the words that only SAF-T needs for what isn't known.
fn customer(document: &Document) -> Vec<String> {
    let unknown = Address::UNKNOWN;
    let known = |text: &str, unknown: &str| (text != unknown).then(|| text.to_string());
    let place = [
        known(&document.customer_postal_code, unknown.postal_code),
        known(&document.customer_city, unknown.city),
        known(&document.customer_country, unknown.country)
            .filter(|country| country != "PT")
            .map(|country| format!("({country})")),
    ];
    let place = place.into_iter().flatten().collect::<Vec<_>>().join(" ");
    let mut lines: Vec<_> = [
        known(&document.customer_name, FINAL_CONSUMER),
        known(&document.customer_address, unknown.detail),
        Some(place).filter(|it| !it.is_empty()),
    ]
    .into_iter()
    .flatten()
    .collect();
    lines.push(if document.customer_nif == FINAL_CONSUMER_NIF {
        // Despacho n.º 8632/2014, 2.2.5.
        FINAL_CONSUMER.to_string()
    } else {
        format!("NIF {}", document.customer_nif)
    });
    lines
}

/// The one day of all the lines, if there is only one.
fn operation_date(document: &Document) -> Option<&str> {
    let mut dates = document.lines.iter().map(|it| it.tax_point_date.as_str());
    let first = dates.next()?;
    dates.all(|it| it == first).then_some(first)
}

fn details(document: &Document) -> Vec<(&'static str, String)> {
    let mut details = Vec::new();
    let mut add = |name, value: Option<&str>| {
        if let Some(value) = value {
            details.push((name, value.to_string()));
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
