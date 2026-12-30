// SPDX-License-Identifier: AGPL-3.0-or-later
//! An invoice in the place of another that was wrong, when the customer kept the original and it can't be
//! cancelled. A credit note takes all that is left of it, and then the new invoice says which one it corrects
//! and when the sale was (AT, Ofício-Circulado n.º 25131/2026, points 65 and 66). The two are issued together, or
//! none is.
//!
//! The AT only accepts this until Directive (EU) 2025/516 is in place, and says no date.
//!
//! Nobody sends lines or amounts: the new invoice has the ones of the wrong one, with the units that didn't come back.
//! `check_replacement`, in the database, checks all of it again.

use crate::access::{Session, begin_for, set_session};
use crate::check::{DraftCheck, DraftTotals};
use crate::document::{Document, DocumentTax, LineAmounts, MotorLine, sha256};
use crate::draft::{Draft, DraftLine, DraftProduct, Replaced, ReplacedLine};
use crate::issue::{
    CorrectionError, FINAL_CONSUMER, FINAL_CONSUMER_NIF, IssueError, Issuer, Series, begin_as,
    just_saved, refuse,
};
use crate::note::{Correctable, CorrectableLine, NoteContent, NoteCorrection, debit_notes};
use crate::problem::{FieldProblem, ProblemCode, decimal};
use crate::reading::ShownDocument;
use crate::warning::DocumentWarning;
use crate::writing::{
    CustomerChoice, DraftContent, DraftError, LineContent, begin_to_write, finish_writing, writer,
};
use open_fatura_motor::saft::Address;
use open_fatura_motor::{Decimal, line_net, to_cents, totals as motor_totals};
use serde::Deserialize;
use sqlx::postgres::PgConnection;
use sqlx::types::Json;
use sqlx::{Postgres, Row, Transaction};
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

/// What someone chooses. Everything else comes from the invoice that is wrong.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplacementContent {
    /// The one that is wrong.
    pub invoice: Uuid,
    /// Of the new invoice.
    pub series: Uuid,
    /// The right one.
    pub customer: CustomerChoice,
    pub note: ReplacementNote,
    /// The credit notes before that one that only undid the wrong invoice. The sale is what it was before them. The others
    /// were a return or a lower price, and still count.
    pub undone_notes: Vec<Uuid>,
}

/// The credit note for all that is left of the wrong invoice.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReplacementNote {
    New(NewNote),
    /// Someone already issued it, and the sale has no invoice.
    Issued(Uuid),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewNote {
    /// Whoever asks chooses it, as the one of the new invoice.
    pub id: Uuid,
    pub series: Uuid,
    pub reason: String,
}

impl ReplacementContent {
    pub fn note_id(&self) -> Uuid {
        match &self.note {
            ReplacementNote::New(note) => note.id,
            ReplacementNote::Issued(note) => *note,
        }
    }

    /// Each one once, always in the same order.
    fn undone(&self) -> Vec<Uuid> {
        let once: BTreeSet<_> = self.undone_notes.iter().copied().collect();
        once.into_iter().collect()
    }
}

/// What someone has to confirm.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplacementWarning {
    /// The same as in any other document.
    Document(DocumentWarning),
    /// The invoice was already credited, and nobody knows why: if the customer gave everything back, there is
    /// nothing to invoice.
    SaleStands,
    /// The note took the cents of the ones before it, and the new invoice doesn't have them.
    CentsDiffer,
    /// It counts with other notes, and nobody knows if they were real.
    LessThanInvoice,
    /// A note that only undid the invoice says that units came back, and the new one charges them again.
    UnitsNotReturned,
    /// The VAT was corrected after a note that only undid the invoice.
    VatCorrectedSince,
}

impl ReplacementWarning {
    fn from_code(code: ProblemCode) -> Option<Self> {
        match code {
            ProblemCode::SaleStands => Some(Self::SaleStands),
            ProblemCode::CentsDiffer => Some(Self::CentsDiffer),
            ProblemCode::LessThanInvoice => Some(Self::LessThanInvoice),
            ProblemCode::UnitsNotReturned => Some(Self::UnitsNotReturned),
            ProblemCode::VatCorrectedSince => Some(Self::VatCorrectedSince),
            _ => DocumentWarning::from_code(code).map(Self::Document),
        }
    }
}

/// What would be issued now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplacementCheck {
    pub fingerprint: String,
    /// Of both documents.
    pub date: String,
    /// Everything that keeps them from being issued. The fields have the names of the contract.
    pub problems: Vec<FieldProblem>,
    pub warnings: Vec<FieldProblem>,
    pub to_confirm: Vec<ReplacementWarning>,
    /// The credit notes before the last one, from the first. Someone has to say which ones only undid the invoice.
    pub earlier_notes: Vec<EarlierNote>,
    /// What the new invoice would say about its customer. The fingerprint has it too. `None` if nobody chose one, or if
    /// it can't be read.
    pub customer: Option<CustomerOnPaper>,
    /// What the credit note says, which is what the wrong invoice said.
    pub wrong_customer: Option<CustomerOnPaper>,
    /// Of the new invoice.
    pub lines: Vec<ReplacementLine>,
    pub note: Option<DraftTotals>,
    pub invoice: Option<DraftTotals>,
}

/// What someone needs to say if a note was real.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EarlierNote {
    pub id: Uuid,
    pub document_number: String,
    pub date: String,
    /// With VAT.
    pub gross: String,
    pub reason: String,
    /// What it says that came back.
    pub returned: Vec<ReturnedUnits>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ReturnedUnits {
    pub description: String,
    pub unit: String,
    pub quantity: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplacementLine {
    pub description: String,
    pub unit: String,
    pub quantity: String,
    pub unit_price: String,
    pub discount_percent: String,
    pub tax_region: String,
    pub vat_category: String,
    pub vat_percent: String,
    pub exemption_code: Option<String>,
    /// When the sale was.
    pub tax_point_date: String,
    pub net: String,
}

#[derive(Debug, Clone, Copy)]
pub struct IssueReplacement<'a> {
    pub company: Uuid,
    pub session: &'a Session,
    /// Of the new invoice. Whoever asks chooses it, so that they can ask again if the answer gets lost.
    pub invoice: Uuid,
    pub content: &'a ReplacementContent,
    /// [`ReplacementCheck::fingerprint`] of what they saw.
    pub seen: &'a str,
    pub confirmed: &'a [ReplacementWarning],
}

/// The two documents that were issued, for whoever asked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShownReplacement {
    pub note: ShownDocument,
    pub invoice: ShownDocument,
}

#[derive(Debug)]
pub enum ReplacementError {
    /// Another invoice is in the place of the wrong one, or an identifier was used for something else.
    AlreadyReplaced,
    /// What would be issued isn't what someone saw.
    Changed,
    Invalid(Vec<FieldProblem>),
    /// Someone has to confirm all of these. `warnings` says them with their value.
    NeedsConfirmation {
        to_confirm: Vec<ReplacementWarning>,
        warnings: Vec<FieldProblem>,
    },
    Other(IssueError),
}

impl From<IssueError> for ReplacementError {
    fn from(error: IssueError) -> Self {
        Self::Other(error)
    }
}

impl From<sqlx::Error> for ReplacementError {
    fn from(error: sqlx::Error) -> Self {
        Self::Other(error.into())
    }
}

/// The two, as they would be issued.
struct Prepared {
    tx: Transaction<'static, Postgres>,
    check: ReplacementCheck,
    /// `None` if it was already issued, or if there is a problem.
    note: Option<Draft>,
    invoice: Option<Draft>,
}

/// What a check found in one of the two, with the names of the contract.
fn renamed(problem: FieldProblem, name: fn(&'static str) -> &'static str) -> FieldProblem {
    FieldProblem {
        // Nobody wrote the lines, so nobody can correct them.
        line: None,
        field: problem
            .field
            .map(|field| match (problem.line, problem.code) {
                // Who buys is what can still change.
                (
                    Some(_),
                    ProblemCode::NeedsTaxablePerson
                    | ProblemCode::NeedsCustomerNif
                    | ProblemCode::NeedsCustomerAddress,
                ) => "customer",
                (Some(_), _) => "invoice_id",
                (None, _) => name(field),
            }),
        ..problem
    }
}

fn in_note(field: &'static str) -> &'static str {
    match field {
        "series_id" | "date" => "note.new.series_id",
        "corrects.reason" => "note.new.reason",
        _ => "invoice_id",
    }
}

fn in_invoice(field: &'static str) -> &'static str {
    match field {
        "series_id" | "date" => "series_id",
        _ if field.starts_with("customer") => field,
        _ => "invoice_id",
    }
}

/// The most that rounding can explain at each rate, between the new invoice and what was left in the lines of the wrong
/// one.
pub(crate) const TWO_CENTS: Decimal = Decimal::from_parts(2, 0, 0, false, 2);

fn number(text: &str) -> Decimal {
    decimal(text).unwrap_or_default()
}

/// How far apart two amounts are, as they show.
fn apart(one: &str, other: &str) -> Decimal {
    (to_cents(number(one)) - to_cents(number(other))).abs()
}

/// The most that a base or a VAT differs, at any rate.
fn most_apart(one: &[DocumentTax], other: &[DocumentTax]) -> Decimal {
    let mut rates = BTreeMap::<_, [(&str, &str); 2]>::new();
    for (side, taxes) in [one, other].into_iter().enumerate() {
        for tax in taxes {
            let percent = number(&tax.vat_percent).normalize();
            let rate = (&tax.tax_region, &tax.vat_category, percent);
            rates.entry(rate).or_default()[side] = (&tax.base, &tax.vat);
        }
    }
    let differs = |[one, other]: &[(&str, &str); 2]| [apart(one.0, other.0), apart(one.1, other.1)];
    rates.values().flat_map(differs).max().unwrap_or_default()
}

/// Whether rounding can explain what the new invoice has, from what was left in the lines of the wrong one.
fn is_what_was_left(left: &[DocumentTax], new: &[DocumentTax]) -> bool {
    most_apart(left, new) <= TWO_CENTS
}

/// The largest difference between two documents, at some rate, in what they charge without VAT, in the VAT or in the
/// total. `None` if they show the same. The total alone can be the same when the others aren't.
fn difference(one: &DraftTotals, other: &DraftTotals) -> Option<Decimal> {
    let totals = [
        apart(&one.net, &other.net),
        apart(&one.vat, &other.vat),
        apart(&one.gross, &other.gross),
    ];
    let largest = totals.into_iter().max().unwrap_or_default();
    let largest = largest.max(most_apart(&one.taxes, &other.taxes));
    (!largest.is_zero()).then_some(largest)
}

/// What the lines of the wrong invoice still have at each rate, without counting with these notes.
async fn left_in_lines(
    tx: &mut PgConnection,
    invoice: Uuid,
    without: &[Uuid],
) -> Result<Vec<DocumentTax>, sqlx::Error> {
    let rows = sqlx::query(
        "select tax_region, vat_category, vat_percent::text, base::text, vat::text
         from left_in_lines($1, $2)",
    )
    .bind(invoice)
    .bind(without)
    .fetch_all(tx)
    .await?;
    let tax = |row: sqlx::postgres::PgRow| {
        Ok(DocumentTax {
            tax_region: row.try_get("tax_region")?,
            vat_category: row.try_get("vat_category")?,
            vat_percent: row.try_get("vat_percent")?,
            base: row.try_get("base")?,
            vat: row.try_get("vat")?,
        })
    };
    rows.into_iter().map(tax).collect()
}

/// What a document says about its customer, whatever the record is.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct CustomerOnPaper {
    /// `None` for a final consumer.
    pub id: Option<Uuid>,
    pub nif: String,
    pub name: String,
    pub address: String,
    pub city: String,
    pub postal_code: String,
    pub country: String,
}

impl CustomerOnPaper {
    /// Of the document that would come from this draft. `None` if nobody chose the customer yet.
    fn of_draft(draft: &Draft) -> Option<Self> {
        let unknown = Address::UNKNOWN;
        match &draft.customer {
            Some(it) => Some(Self {
                id: Some(it.id),
                nif: it.nif.clone().unwrap_or(FINAL_CONSUMER_NIF.into()),
                name: it.name.clone(),
                address: it.address.clone(),
                city: it.city.clone(),
                postal_code: it.postal_code.clone(),
                country: it.country.clone(),
            }),
            None if draft.customer_missing => None,
            None => Some(Self {
                id: None,
                nif: FINAL_CONSUMER_NIF.into(),
                name: FINAL_CONSUMER.into(),
                address: unknown.detail.into(),
                city: unknown.city.into(),
                postal_code: unknown.postal_code.into(),
                country: unknown.country.into(),
            }),
        }
    }

    async fn of_document(tx: &mut PgConnection, document: Uuid) -> Result<Self, sqlx::Error> {
        let Json(customer) = sqlx::query_scalar(
            "select jsonb_build_object(
                 'id', customer_id, 'nif', customer_nif, 'name', customer_name, 'address', customer_address,
                 'city', customer_city, 'postal_code', customer_postal_code, 'country', customer_country
             ) from documents where company_id = current_company() and id = $1",
        )
        .bind(document)
        .fetch_one(tx)
        .await?;
        Ok(customer)
    }

    /// Whether nobody could tell the two documents apart by their customer. Two records can say the same.
    fn says_the_same(&self, other: &Self) -> bool {
        let other = Self {
            id: self.id,
            ..other.clone()
        };
        *self == other
    }
}

/// What the lines of the wrong invoice have and [`Correctable`] doesn't, by number.
struct SoldLine {
    copied: ReplacedLine,
    description: String,
    date: String,
}

async fn sold_lines(
    tx: &mut PgConnection,
    invoice: Uuid,
) -> Result<BTreeMap<u16, SoldLine>, sqlx::Error> {
    let rows = sqlx::query(
        "select o.line_number, o.product_id, o.product_code, o.product_kind, o.product_description, o.unit,
             o.description, o.tax_point_date::text as date, t.exemption_mention
         from document_lines o cross join lateral current_tax($1, o.line_number, null) t
         where o.company_id = current_company() and o.document_id = $1",
    )
    .bind(invoice)
    .fetch_all(tx)
    .await?;
    let line = |row: sqlx::postgres::PgRow| {
        let number: i16 = row.try_get("line_number")?;
        let product = DraftProduct {
            id: row.try_get("product_id")?,
            code: row.try_get("product_code")?,
            kind: row.try_get("product_kind")?,
            description: row.try_get("product_description")?,
            unit: row.try_get("unit")?,
        };
        let sold = SoldLine {
            copied: ReplacedLine {
                product,
                exemption_mention: row.try_get("exemption_mention")?,
            },
            description: row.try_get("description")?,
            date: row.try_get("date")?,
        };
        Ok((number.unsigned_abs(), sold))
    };
    rows.into_iter().map(line).collect()
}

/// The lines of the new invoice: the ones of the wrong invoice as it was `before` the note that takes the rest, with
/// the units that are still with the customer and the day of the sale. What was free is still there.
fn new_lines(
    before: &[CorrectableLine],
    sold: BTreeMap<u16, SoldLine>,
) -> Result<(Vec<LineContent>, Vec<ReplacedLine>), ProblemCode> {
    let (mut lines, mut copied) = (Vec::new(), Vec::new());
    for (number, sold) in sold {
        let original = before.iter().find(|it| it.line_number == number);
        let original = original.ok_or(ProblemCode::NotFound)?;
        let Some(still) = original.still_sold()? else {
            continue;
        };
        lines.push(LineContent {
            product_id: Some(sold.copied.product.id),
            description: Some(sold.description),
            quantity: Some(still.quantity),
            unit_price: Some(still.unit_price),
            discount_percent: Some(still.discount_percent),
            tax_region: Some(original.tax_region.clone()),
            vat_category: Some(original.vat_category.clone()),
            vat_percent: Some(original.vat_percent.clone()),
            exemption_code: original.exemption_code.clone(),
            tax_point_date: Some(sold.date),
            ..LineContent::default()
        });
        copied.push(sold.copied);
    }
    // Everything came back, and what is left isn't of any unit.
    if lines.is_empty() {
        return Err(ProblemCode::ValueWithoutUnits);
    }
    Ok((lines, copied))
}

fn totals_of(document: &Document) -> DraftTotals {
    DraftTotals {
        taxes: document.taxes.clone(),
        net: document.net.clone(),
        vat: document.vat.clone(),
        gross: document.gross.clone(),
        lines_add_up: document.lines_add_up(),
        totals_add_up: document.totals_add_up(),
        settled: document.settled(),
    }
}

impl ReplacementCheck {
    fn blame(&mut self, problems: Vec<FieldProblem>, name: fn(&'static str) -> &'static str) {
        for problem in problems {
            let problem = renamed(problem, name);
            // The two documents can have the same one, such as when the company is stopped.
            if !self.problems.contains(&problem) {
                self.problems.push(problem);
            }
        }
    }

    /// What was found in one of the two.
    fn add(&mut self, found: &DraftCheck, name: fn(&'static str) -> &'static str) {
        self.blame(found.problems.clone(), name);
        for warning in &found.warnings {
            // With a debit note, it isn't issued.
            if warning.code == ProblemCode::DebitNotesStay {
                continue;
            }
            let mut warning = renamed(warning.clone(), name);
            if matches!(
                warning.code,
                ProblemCode::FutureDate | ProblemCode::ClockBehind
            ) {
                // Of both documents.
                warning.field = None;
            }
            self.warn(warning);
        }
    }

    /// Someone has to confirm some of them, each one once.
    fn warn(&mut self, warning: FieldProblem) {
        if let Some(code) = ReplacementWarning::from_code(warning.code)
            && !self.to_confirm.contains(&code)
        {
            self.to_confirm.push(code);
        }
        if !self.warnings.contains(&warning) {
            self.warnings.push(warning);
        }
    }
}

fn shown_lines(draft: &Draft, amounts: &[LineAmounts]) -> Vec<ReplacementLine> {
    let line = |(line, amounts): (&DraftLine, &LineAmounts)| {
        let product = line.product.as_ref()?;
        Some(ReplacementLine {
            description: line
                .description
                .clone()
                .unwrap_or_else(|| product.description.clone()),
            unit: product.unit.clone(),
            quantity: line.quantity.clone()?,
            unit_price: line.unit_price.clone()?,
            discount_percent: line.discount_percent.clone(),
            tax_region: line.tax_region.clone(),
            vat_category: line.vat_category.clone()?,
            vat_percent: line.vat_percent.clone()?,
            exemption_code: line.exemption_code.clone(),
            tax_point_date: line.tax_point_date.clone()?,
            net: amounts.net.clone()?,
        })
    };
    let lines: Option<Vec<_>> = draft.lines.iter().zip(amounts).map(line).collect();
    lines.unwrap_or_default()
}

async fn is_document(tx: &mut PgConnection, id: Uuid) -> Result<bool, sqlx::Error> {
    let exists = "select exists (
         select from documents where company_id = current_company() and id = $1
     )";
    sqlx::query_scalar(exists).bind(id).fetch_one(tx).await
}

/// The number of the invoice that is in the place of this one, if it still counts.
async fn replaced_by(tx: &mut PgConnection, invoice: Uuid) -> Result<Option<String>, sqlx::Error> {
    sqlx::query_scalar("select document_number from active_replacement($1)")
        .bind(invoice)
        .fetch_optional(tx)
        .await
}

/// The credit notes of an invoice that still count, from the first to the last, without the ones that correct only the
/// VAT.
async fn credit_notes(
    tx: &mut PgConnection,
    invoice: Uuid,
) -> Result<Vec<EarlierNote>, sqlx::Error> {
    let rows = sqlx::query(
        "select n.id, n.document_number, n.date::text, n.gross::text, coalesce((
                 select l.correction_reason from document_lines l
                 where l.company_id = current_company() and l.document_id = n.id
                 order by l.line_number limit 1
             ), '') as reason, coalesce((
                 select jsonb_agg(jsonb_build_object(
                     'description', l.description, 'unit', l.unit, 'quantity', trim_scale(l.quantity)::text
                 ) order by l.line_number) from document_lines l
                 where l.company_id = current_company() and l.document_id = n.id and l.units_returned
             ), '[]') as returned
         from active_notes($1) n
         where is_credit_note(n.document_number) and exists (
             select from document_lines l
             where l.company_id = current_company() and l.document_id = n.id
                 and l.charged_vat_percent is null
         )
         order by n.saved_at, n.date, n.number",
    )
    .bind(invoice)
    .fetch_all(tx)
    .await?;
    let note = |row: sqlx::postgres::PgRow| {
        Ok(EarlierNote {
            id: row.try_get("id")?,
            document_number: row.try_get("document_number")?,
            date: row.try_get("date")?,
            gross: row.try_get("gross")?,
            reason: row.try_get("reason")?,
            returned: row.try_get::<Json<_>, _>("returned")?.0,
        })
    };
    rows.into_iter().map(note).collect()
}

/// The date of the first invoice of a sale, if this one took the place of another.
async fn first_date(tx: &mut PgConnection, invoice: Uuid) -> Result<String, sqlx::Error> {
    sqlx::query_scalar(
        "select d.date::text from (
                 select $1 as invoice union all select b.invoice from replaced_by_this($1) b
             ) c join documents d on d.company_id = current_company() and d.id = c.invoice
         where d.replaces_document_id is null",
    )
    .bind(invoice)
    .fetch_one(tx)
    .await
}

/// A document as it was issued, for whoever already knows that it's intact.
async fn issued_document(tx: &mut PgConnection, id: Uuid) -> Result<Document, sqlx::Error> {
    let found: Json<Document> = sqlx::query_scalar("select issued_json($1) -> 'document'")
        .bind(id)
        .fetch_one(tx)
        .await?;
    Ok(found.0)
}

/// How much VAT differs in what a note took, by the rate that it had and the one that its lines have now.
type Corrected = BTreeMap<(Decimal, Decimal), Decimal>;

/// What a note would have taken with the VAT that its lines have now. `None` if nobody corrected it since then.
fn with_current_vat(
    document: &Document,
    wrong: &Correctable,
    corrected: &mut Corrected,
) -> Option<DraftTotals> {
    let mut now = document.clone();
    let nets = document.motor_lines().ok()?;
    let nets = nets.iter().map(|it| match it {
        MotorLine::Sale(line) => line_net(line).ok(),
        // It only corrects the VAT, and undoes nothing.
        _ => None,
    });
    let nets = nets.collect::<Option<Vec<_>>>()?;
    let mut is_other = false;
    for (line, net) in now.lines.iter_mut().zip(nets) {
        let corrects = line.corrects_line;
        let current = wrong
            .lines
            .iter()
            .find(|it| Some(it.line_number) == corrects)?;
        let rates = [&line.vat_percent, &current.vat_percent].map(|it| number(it).normalize());
        is_other |= line.vat_category != current.vat_category || rates[0] != rates[1];
        if rates[0] != rates[1] {
            *corrected.entry((rates[0], rates[1])).or_default() +=
                net * (rates[1] - rates[0]).abs() * Decimal::new(1, 2);
        }
        line.vat_category.clone_from(&current.vat_category);
        line.vat_percent.clone_from(&current.vat_percent);
        line.exemption_code.clone_from(&current.exemption_code);
    }
    if !is_other {
        return None;
    }
    let sum = |it: &Document| motor_totals(&it.motor_lines().ok()?).ok();
    let mut sums = sum(&now)?;
    // It also took what the notes before it had rounded.
    let rounded = number(&document.net) - sum(document)?.net;
    sums.net += rounded;
    if let Some(first) = sums.taxes.first_mut() {
        first.base += rounded;
    }
    Some(DraftTotals {
        taxes: DocumentTax::all(&sums),
        net: sums.net.to_string(),
        vat: sums.vat.to_string(),
        gross: to_cents(sums.net + sums.vat).to_string(),
        ..totals_of(document)
    })
}

/// What two credit notes took between them.
fn together(one: &DraftTotals, other: &DraftTotals) -> DraftTotals {
    let sum = |one: &str, other: &str| (number(one) + number(other)).to_string();
    let mut taxes = one.taxes.clone();
    for tax in &other.taxes {
        let same = |it: &&mut DocumentTax| {
            (&it.tax_region, &it.vat_category) == (&tax.tax_region, &tax.vat_category)
                && number(&it.vat_percent) == number(&tax.vat_percent)
        };
        match taxes.iter_mut().find(same) {
            Some(found) => {
                found.base = sum(&found.base, &tax.base);
                found.vat = sum(&found.vat, &tax.vat);
            }
            None => taxes.push(tax.clone()),
        }
    }
    DraftTotals {
        taxes,
        net: sum(&one.net, &other.net),
        vat: sum(&one.vat, &other.vat),
        gross: sum(&one.gross, &other.gross),
        ..one.clone()
    }
}

impl Issuer {
    /// Makes a draft that nobody keeps, and checks it as any other. The inner one is what keeps it from being a
    /// draft at all.
    #[allow(clippy::type_complexity)]
    async fn checked(
        &self,
        mut tx: Transaction<'static, Postgres>,
        (company, session): (Uuid, &Session),
        code: &str,
        id: Uuid,
        written: &DraftContent,
        replaces: Option<Replaced>,
    ) -> Result<
        (
            Transaction<'static, Postgres>,
            Result<DraftCheck, Vec<FieldProblem>>,
        ),
        ReplacementError,
    > {
        let failed = |error| match error {
            DraftError::Other(error) => ReplacementError::Other(error),
            // Someone used the identifier for something else.
            _ => ReplacementError::AlreadyReplaced,
        };
        match Self::keep(&mut tx, code, id, None, written).await {
            Ok(_) => {}
            Err(DraftError::Invalid(problems)) => return Ok((tx, Err(problems))),
            Err(error) => return Err(failed(error)),
        }
        let (mut tx, mut open) = self
            .review_in(tx, company, session, id)
            .await
            .map_err(failed)?;
        if let Some(replaces) = &replaces {
            // The sale was what the wrong invoice said, and not what the records say now.
            for (line, copied) in open.shown.lines.iter_mut().zip(&replaces.lines) {
                line.product = Some(copied.product.clone());
            }
        }
        open.shown.replaces = replaces;
        let series = Series::read(&mut tx, written.series_id).await?;
        let checked = self.check_open(tx, company, session, open, series).await;
        let (tx, check) = checked.map_err(failed)?;
        Ok((tx, Ok(check)))
    }

    /// What would be issued in the place of a wrong invoice, and everything that keeps it from being issued.
    /// Nothing stays saved. Only whoever can issue asks for it, because it prepares the two and undoes it.
    pub async fn check_replacement(
        &self,
        company: Uuid,
        session: &Session,
        invoice: Uuid,
        content: &ReplacementContent,
    ) -> Result<ReplacementCheck, ReplacementError> {
        // All of it from the same moment. Nobody holds the invoice here, so someone can issue another note of it in the
        // meantime, and what is left would be an amount that it never had.
        let mut tx = begin_as(&self.pool, "repeatable read", company).await?;
        set_session(&mut tx, session).await?;
        let code = writer(&mut tx).await?;
        if is_document(&mut tx, invoice).await? {
            return Err(ReplacementError::AlreadyReplaced);
        }
        // Nobody else can be using these, so nobody waits.
        let ids = (Uuid::now_v7(), Uuid::now_v7());
        let prepared = self
            .prepare(tx, (company, session), &code, content, ids)
            .await?;
        prepared.tx.rollback().await?;
        Ok(prepared.check)
    }

    /// One of the two, when the same request comes again.
    async fn show_again(
        &self,
        mut tx: Transaction<'static, Postgres>,
        company: Uuid,
        document: Uuid,
    ) -> Result<(Transaction<'static, Postgres>, ShownDocument), IssueError> {
        match self.show_in(&mut tx, document).await? {
            None => Err(IssueError::NotFound),
            Some(Ok(shown)) => Ok((tx, shown)),
            Some(Err(problem)) => Err(refuse(tx, company, problem).await?),
        }
    }

    /// Issues the credit note and the new invoice, or none of them. Asking again gives the same two: the answer is
    /// only that they exist.
    pub async fn issue_replacement(
        &self,
        request: IssueReplacement<'_>,
    ) -> Result<(), ReplacementError> {
        self.issue_replacement_to_show(request).await.map(drop)
    }

    /// The same, with all that whoever asked has to see, as in [`Self::issue_to_show`].
    pub async fn issue_replacement_to_show(
        &self,
        request: IssueReplacement<'_>,
    ) -> Result<ShownReplacement, ReplacementError> {
        let IssueReplacement {
            company,
            session,
            invoice,
            content,
            ..
        } = request;
        let (mut tx, code) = begin_to_write(&self.pool, company, session).await?;
        // Whoever corrects or cancels the same invoice waits. It always comes first, and then its notes.
        let mut held = vec![content.invoice];
        if let ReplacementNote::Issued(note) = content.note {
            held.push(note);
        }
        for document in held {
            sqlx::query("select hold_document($1)")
                .bind(document)
                .execute(&mut *tx)
                .await?;
        }
        let (customer, is_known) = match content.customer {
            CustomerChoice::Record(id) => (Some(id), true),
            CustomerChoice::FinalConsumer => (None, true),
            CustomerChoice::Missing => (None, false),
        };
        let new_note = match &content.note {
            ReplacementNote::New(note) => Some((note.series, note.reason.as_str())),
            ReplacementNote::Issued(_) => None,
        };
        let done: Option<bool> = sqlx::query_scalar(
            "select $5 and (d.replaces_document_id, d.replaces_note_id, d.series_id, d.customer_id,
                         coalesce(d.replaces_undone_notes, '{}'))
                     is not distinct from ($2, $3, $4, $6, $9)
                 and ($7 is null or exists (
                     select from documents n
                         join document_lines l on l.company_id = current_company() and l.document_id = n.id
                     where n.company_id = current_company() and n.id = $3 and n.series_id = $7
                         and l.correction_reason = $8
                 ))
             from documents d where d.company_id = current_company() and d.id = $1",
        )
        .bind(invoice)
        .bind(content.invoice)
        .bind(content.note_id())
        .bind(content.series)
        .bind(is_known)
        .bind(customer)
        .bind(new_note.map(|it| it.0))
        .bind(new_note.map(|it| it.1))
        .bind(content.undone())
        .fetch_optional(&mut *tx)
        .await?;
        match done {
            // It was this same request.
            Some(true) => {
                let (tx, note) = self.show_again(tx, company, content.note_id()).await?;
                let (_, invoice) = self.show_again(tx, company, invoice).await?;
                return Ok(ShownReplacement { note, invoice });
            }
            Some(false) => return Err(ReplacementError::AlreadyReplaced),
            None => {}
        }
        if replaced_by(&mut tx, content.invoice).await?.is_some() {
            return Err(ReplacementError::AlreadyReplaced);
        }
        let mut series = vec![content.series];
        if let ReplacementNote::New(note) = &content.note {
            if is_document(&mut tx, note.id).await? {
                return Err(ReplacementError::AlreadyReplaced);
            }
            series.push(note.series);
        }
        // Everyone who needs two series locks them in this order, so nobody waits for who waits for them.
        sqlx::query(
            "select from series where company_id = current_company() and id = any($1)
             order by id for no key update",
        )
        .bind(&series)
        .execute(&mut *tx)
        .await?;

        let ids = (content.note_id(), invoice);
        let Prepared {
            mut tx,
            check,
            note,
            invoice: draft,
        } = self
            .prepare(tx, (company, session), &code, content, ids)
            .await?;
        if check.fingerprint != request.seen {
            return Err(ReplacementError::Changed);
        }
        for (code, error) in [
            (ProblemCode::CompanyStopped, IssueError::Stopped),
            (ProblemCode::NoProducer, IssueError::NoProducer),
        ] {
            if check.problems.iter().any(|it| it.code == code) {
                return Err(error.into());
            }
        }
        let Some(draft) = draft.filter(|_| check.problems.is_empty()) else {
            return Err(ReplacementError::Invalid(check.problems));
        };
        let mut missing = check.to_confirm.clone();
        missing.retain(|it| !request.confirmed.contains(it));
        if !missing.is_empty() {
            let mut warnings = check.warnings;
            warnings.retain(|it| {
                ReplacementWarning::from_code(it.code).is_some_and(|it| missing.contains(&it))
            });
            return Err(ReplacementError::NeedsConfirmation {
                warnings,
                to_confirm: missing,
            });
        }
        let accepted = check.to_confirm.iter().filter_map(|it| match it {
            ReplacementWarning::Document(warning) => Some(*warning),
            _ => None,
        });
        let of_documents: Vec<_> = accepted.collect();

        // First the note (point 65). If signing the second one fails, the first one was never issued.
        let both = note.map(|note| (ids.0, note)).into_iter();
        for (id, draft) in both.chain([(invoice, draft)]) {
            let issued;
            (tx, issued) = self
                .issue_in(tx, company, id, &draft, &of_documents, None)
                .await?;
            if let Err(problem) = issued {
                // Stopping the company saves the transaction, and the note can't stay by itself.
                tx.rollback().await?;
                let tx = begin_for(&self.pool, company, session).await?;
                return Err(refuse(tx, company, problem).await?.into());
            }
        }
        let accepted = check.to_confirm.iter().filter_map(|it| match it {
            ReplacementWarning::Document(_) => None,
            ReplacementWarning::SaleStands => Some("the sale stands"),
            ReplacementWarning::CentsDiffer => Some("the cents differ"),
            ReplacementWarning::LessThanInvoice => Some("it is less than the invoice"),
            ReplacementWarning::UnitsNotReturned => Some("the units didn't come back"),
            ReplacementWarning::VatCorrectedSince => Some("the VAT was corrected since"),
        });
        let accepted: Vec<_> = accepted.collect();
        if !accepted.is_empty() {
            sqlx::query("select log_replacement($1, $2)")
                .bind(invoice)
                .bind(&accepted)
                .execute(&mut *tx)
                .await?;
        }
        let note = self.show_in(&mut tx, content.note_id()).await?;
        let note = just_saved(&mut tx, note).await?;
        let invoice = self.show_in(&mut tx, invoice).await?;
        let invoice = just_saved(&mut tx, invoice).await?;
        finish_writing(tx).await?;
        Ok(ShownReplacement { note, invoice })
    }

    /// Makes the drafts of the two with these identifiers, and checks them as any other. The transaction goes on
    /// with them, for whoever issues them.
    async fn prepare(
        &self,
        tx: Transaction<'static, Postgres>,
        (company, session): (Uuid, &Session),
        code: &str,
        content: &ReplacementContent,
        (note_id, invoice_id): (Uuid, Uuid),
    ) -> Result<Prepared, ReplacementError> {
        use CorrectionError as Why;
        let wrong = |code| FieldProblem::new(code, "invoice_id");
        let (mut tx, found) = self.read_corrected(tx, company, content.invoice).await?;
        let date: String = sqlx::query_scalar(
            "select to_char(statement_timestamp() at time zone time_zone, 'YYYY-MM-DD')
             from companies where id = current_company()",
        )
        .fetch_one(&mut *tx)
        .await?;
        let mut check = ReplacementCheck {
            fingerprint: String::new(),
            date,
            problems: Vec::new(),
            warnings: Vec::new(),
            to_confirm: Vec::new(),
            earlier_notes: Vec::new(),
            customer: None,
            wrong_customer: None,
            lines: Vec::new(),
            note: None,
            invoice: None,
        };
        let nothing = |tx, mut check: ReplacementCheck, problem| {
            check.problems.push(problem);
            check.fingerprint = sha256(&check.date);
            Ok(Prepared {
                tx,
                check,
                note: None,
                invoice: None,
            })
        };
        let invoice = match found {
            None => return nothing(tx, check, wrong(ProblemCode::NotFound)),
            Some(None) => {
                let code = ProblemCode::Correction(Why::NotAnInvoice);
                return nothing(tx, check, wrong(code));
            }
            Some(Some(invoice)) if invoice.cancelled => {
                let code = ProblemCode::Correction(Why::Cancelled);
                return nothing(tx, check, wrong(code));
            }
            Some(Some(invoice)) => invoice,
        };
        let wrong_customer = CustomerOnPaper::of_document(&mut tx, content.invoice).await?;
        check.wrong_customer = Some(wrong_customer.clone());
        if let Some(number) = replaced_by(&mut tx, content.invoice).await? {
            let code = ProblemCode::Correction(Why::Replaced);
            let problem = FieldProblem {
                value: Some(number),
                ..wrong(code)
            };
            return nothing(tx, check, problem);
        }
        if invoice.invoice.document_number.starts_with("FR ") {
            check.problems.push(wrong(ProblemCode::InvoiceReceiptStays));
        }
        let has_receipts = "select exists (select from active_receipt_lines($1)) or exists (
                 select from active_notes($1) n cross join lateral active_receipt_lines(n.id)
             )";
        if sqlx::query_scalar(has_receipts)
            .bind(content.invoice)
            .fetch_one(&mut *tx)
            .await?
        {
            check.problems.push(wrong(ProblemCode::ReceiptsStay));
        }
        if let Some(numbers) = debit_notes(&mut tx, content.invoice).await? {
            check.problems.push(FieldProblem {
                value: Some(numbers),
                ..wrong(ProblemCode::DebitNotesOfOther)
            });
        }

        // Before there is anything to save, because stopping the company saves the transaction.
        let mut series = vec![content.series];
        if let ReplacementNote::New(note) = &content.note {
            series.push(note.series);
        }
        for series in series {
            let exists = "select exists (
                 select from series where company_id = current_company() and id = $1
             )";
            if !sqlx::query_scalar(exists)
                .bind(series)
                .fetch_one(&mut *tx)
                .await?
            {
                continue;
            }
            let series = Series::read(&mut tx, series).await?;
            if let Err(problem) = series.check_last(&self.keys)
                && !series.stopped
            {
                return Err(refuse(tx, company, problem).await?.into());
            }
        }

        let sold = sold_lines(&mut tx, content.invoice).await?;
        let mut fingerprints = Vec::new();
        let mut note = None;
        let mut credits = credit_notes(&mut tx, content.invoice).await?;
        let last = credits.last().map(|it| it.id);
        credits.retain(|it| it.id != content.note_id());
        check.earlier_notes = credits;
        // The sale is what it was before these.
        let mut without = content.undone();
        let is_earlier = |id: &Uuid| check.earlier_notes.iter().any(|it| it.id == *id);
        if !without.iter().all(is_earlier) {
            let problem = FieldProblem::new(ProblemCode::NotFound, "undone_notes");
            return nothing(tx, check, problem);
        }
        // With all that they took, what the new invoice has to be the same as.
        let mut undone = Vec::new();
        let mut corrected = Corrected::new();
        for id in &without {
            let document = issued_document(&mut tx, *id).await?;
            fingerprints.push(document.content_hash.clone());
            let taken = totals_of(&document);
            let now = with_current_vat(&document, &invoice, &mut corrected);
            undone.push(now.unwrap_or(taken));
        }
        // Each rate apart. One that went up and another that went down could add up to nothing.
        for ((before, now), vat) in corrected {
            let vat = to_cents(vat);
            if !vat.is_zero() {
                check.warn(FieldProblem {
                    value: Some(format!("{before} {now} {vat}")),
                    ..FieldProblem::new(ProblemCode::VatCorrectedSince, "undone_notes")
                });
            }
        }
        let came_back = check.earlier_notes.iter().filter(|it| {
            // The new invoice charges them again.
            without.contains(&it.id) && !it.returned.is_empty()
        });
        let came_back: Vec<_> = came_back.map(|it| it.document_number.clone()).collect();
        for note in came_back {
            check.warn(FieldProblem {
                value: Some(note),
                ..FieldProblem::new(ProblemCode::UnitsNotReturned, "undone_notes")
            });
        }
        if let ReplacementNote::Issued(note) = content.note {
            without.push(note);
        }
        // Whether there is a note, new or not.
        let is_credited = match &content.note {
            ReplacementNote::New(new) => {
                let kind: Option<String> = sqlx::query_scalar(
                    "select kind from series where company_id = current_company() and id = $1",
                )
                .bind(new.series)
                .fetch_optional(&mut *tx)
                .await?;
                let written = NoteContent {
                    series_id: new.series,
                    date: None,
                    invoice_id: content.invoice,
                    reason: Some(new.reason.clone()),
                    // They go to the new invoice.
                    correction: NoteCorrection::Everything {
                        units_returned: Some(true),
                    },
                };
                let written = written.as_draft(kind.as_deref(), Some(&invoice));
                let kept = match written {
                    Ok(written) => {
                        self.checked(tx, (company, session), code, note_id, &written, None)
                            .await?
                    }
                    Err(problems) => (tx, Err(problems)),
                };
                let found;
                (tx, found) = kept;
                match found {
                    Ok(found) => {
                        check.add(&found, in_note);
                        fingerprints.push(found.draft.shown.fingerprint());
                        check.note = found.totals;
                        note = Some(found.draft.shown);
                        true
                    }
                    Err(problems) => {
                        check.blame(problems, in_note);
                        false
                    }
                }
            }
            ReplacementNote::Issued(id) => {
                if last != Some(*id) || !invoice.is_credited() {
                    let code = ProblemCode::NotTheLastNote;
                    let problem = FieldProblem::new(code, "note.issued");
                    check.problems.push(problem);
                    false
                } else {
                    let issued = issued_document(&mut tx, *id).await?;
                    check.note = Some(totals_of(&issued));
                    fingerprints.push(issued.content_hash.clone());
                    if issued.date > check.date {
                        check.problems.push(FieldProblem {
                            value: Some(issued.date.clone()),
                            ..FieldProblem::new(ProblemCode::NoteInFuture, "note.issued")
                        });
                    }
                    check.warn(FieldProblem::new(ProblemCode::SaleStands, "note.issued"));
                    true
                }
            }
        };

        let (mut lines, mut copied) = Default::default();
        if is_credited {
            let before = if without.is_empty() {
                invoice.lines.clone()
            } else {
                Correctable::lines_without(&mut tx, content.invoice, &without).await?
            };
            match new_lines(&before, sold) {
                Ok(found) => (lines, copied) = found,
                Err(code) => check.problems.push(wrong(code)),
            }
        }
        let written = DraftContent {
            series_id: content.series,
            date: None,
            customer: content.customer,
            paid: crate::Paid::default(),
            corrects: None,
            lines,
        };
        let replaces = Replaced {
            id: content.invoice,
            document_number: invoice.invoice.document_number.clone(),
            date: invoice.date.clone(),
            note: content.note_id(),
            undone: content.undone(),
            first_date: first_date(&mut tx, content.invoice).await?,
            lines: copied,
        };
        let has_lines = !written.lines.is_empty();
        let (mut tx, found) = self
            .checked(
                tx,
                (company, session),
                code,
                invoice_id,
                &written,
                Some(replaces),
            )
            .await?;
        let mut draft = None;
        match found {
            Ok(mut found) => {
                // Without lines to copy, that is what is wrong.
                let no_lines = FieldProblem::new(ProblemCode::Required, "lines");
                found.problems.retain(|it| has_lines || *it != no_lines);
                check.add(&found, in_invoice);
                let shown = found.draft.shown;
                fingerprints.push(shown.fingerprint());
                if shown.cash_vat != invoice.cash_vat {
                    let code = ProblemCode::Correction(Why::OtherVatScheme);
                    check.problems.push(FieldProblem::new(code, "series_id"));
                }
                check.customer = CustomerOnPaper::of_draft(&shown);
                let customer = check.customer.as_ref();
                if customer.is_some_and(|it| it.says_the_same(&wrong_customer)) {
                    let code = ProblemCode::SameCustomer;
                    check.problems.push(FieldProblem::new(code, "customer"));
                }
                check.lines = shown_lines(&shown, &found.lines);
                check.invoice = found.totals.filter(|_| has_lines);
                draft = Some(shown);
            }
            Err(problems) => check.blame(problems, in_invoice),
        }
        if let Some(new) = &check.invoice {
            let left = left_in_lines(&mut tx, content.invoice, &without).await?;
            // Not with the note, which also has what the ones before it rounded.
            if !is_what_was_left(&left, &new.taxes) {
                check.problems.push(wrong(ProblemCode::NotTheSameAmount));
            }
            // Without VAT, which a note can have corrected.
            let less = to_cents(number(&invoice.net)) - to_cents(number(&new.net));
            if less > Decimal::ZERO {
                check.warn(FieldProblem {
                    value: Some(less.to_string()),
                    ..FieldProblem::anywhere(ProblemCode::LessThanInvoice)
                });
            }
        }
        if let (Some(note), Some(invoice)) = (&check.note, &check.invoice)
            && let Some(largest) = difference(
                &undone
                    .iter()
                    .fold(note.clone(), |sum, it| together(&sum, it)),
                invoice,
            )
        {
            check.warn(FieldProblem {
                value: Some(largest.to_string()),
                ..FieldProblem::anywhere(ProblemCode::CentsDiffer)
            });
        }
        check.fingerprint = sha256(&(&check.date, fingerprints));
        Ok(Prepared {
            tx,
            check,
            note,
            invoice: draft,
        })
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn totals(taxes: &[(&str, &str, &str)]) -> DraftTotals {
        let sum = |it: fn(&(&str, &str, &str)) -> String| -> Decimal {
            taxes.iter().map(|tax| decimal(&it(tax)).unwrap()).sum()
        };
        let (net, vat) = (sum(|it| it.1.into()), sum(|it| it.2.into()));
        let tax = |(percent, base, vat): &(&str, &str, &str)| DocumentTax {
            tax_region: "PT".into(),
            vat_category: "NOR".into(),
            vat_percent: (*percent).into(),
            base: (*base).into(),
            vat: (*vat).into(),
        };
        DraftTotals {
            taxes: taxes.iter().map(tax).collect(),
            net: net.to_string(),
            vat: vat.to_string(),
            gross: (net + vat).to_string(),
            lines_add_up: true,
            totals_add_up: true,
            settled: None,
        }
    }

    /// Whoever confirms sees the largest one, wherever it is.
    #[test]
    fn says_how_much_two_documents_differ() {
        let note = [("23", "10.00", "2.30"), ("6", "5.00", "0.30")];
        for (invoice, is_rounding, largest) in [
            (
                vec![("6.0", "5.00", "0.30"), ("23", "10.00", "2.30")],
                true,
                None,
            ),
            // What nobody sees isn't a difference.
            (vec![note[0], ("6", "5.0000000001", "0.3049")], true, None),
            (vec![note[0], ("6", "5.02", "0.30")], true, Some("0.02")),
            // The total is the same.
            (vec![note[0], ("6", "5.01", "0.29")], true, Some("0.01")),
            (
                vec![("23", "10.02", "2.32"), ("6", "5.02", "0.32")],
                true,
                Some("0.08"),
            ),
            (vec![note[0], ("6", "4.97", "0.30")], false, Some("0.03")),
            (vec![note[0], ("6", "5.00", "0.33")], false, Some("0.03")),
            // At another rate, or without one.
            (vec![note[0], ("13", "5.00", "0.30")], false, Some("5.00")),
            (vec![note[0]], false, Some("5.30")),
        ] {
            let (note, new) = (totals(&note), totals(&invoice));
            let found = is_what_was_left(&note.taxes, &new.taxes);
            assert_eq!(found, is_rounding, "{invoice:?}");
            let found = difference(&note, &new).map(|it| it.to_string());
            assert_eq!(found.as_deref(), largest, "{invoice:?}");
        }
    }
}
