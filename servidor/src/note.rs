// SPDX-License-Identifier: AGPL-3.0-or-later
//! Credit and debit notes, as someone chooses what to correct in an invoice, and what is left of it. The rest
//! comes from the invoice, so nobody copies a value. What the notes already took is worked out in the
//! database (`credited_line`, `current_tax` and `remaining_taxes`), and never here.

use crate::access::{Session, begin_for};
use crate::check::exact;
use crate::document::DocumentTax;
use crate::issue::{CorrectionError, IssueError, Issuer, refuse};
use crate::list::DocumentReference;
use crate::problem::{FieldProblem, ProblemCode, decimal};
use crate::writing::{
    CorrectionContent, CustomerChoice, DraftContent, DraftError, LineContent, SavedDraft,
    begin_to_write, missing,
};
use open_fatura_motor::saft::InvoiceType;
use open_fatura_motor::{Decimal, RoundingStrategy, parse_decimal};
use serde::{Deserialize, Serialize};
use sqlx::postgres::PgConnection;
use sqlx::types::Json;
use std::collections::BTreeMap;
use uuid::Uuid;

/// A credit or debit note that someone is still writing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoteContent {
    pub series_id: Uuid,
    /// `YYYY-MM-DD`. `None` for the day in which it's issued.
    pub date: Option<String>,
    pub invoice_id: Uuid,
    /// Up to 50 characters. SAF-T asks for it (Portaria n.º 302/2016, annex I, 4.1.4.19.10.2).
    pub reason: Option<String>,
    pub correction: NoteCorrection,
}

/// What a note corrects.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NoteCorrection {
    /// Everything that is left of the invoice at the moment when it's saved.
    Everything {
        /// Whether the customer gave the units back. `None` until someone says it.
        units_returned: Option<bool>,
    },
    Lines(Vec<NoteLine>),
    /// Only the VAT, and nothing else.
    Vat {
        lines: Vec<NoteVatLine>,
        /// Someone says that the price was agreed or announced without VAT.
        price_without_vat: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoteLine {
    /// Of the invoice.
    pub line_number: u16,
    pub change: NoteChange,
    /// In how many units. `None` until someone says it.
    pub units: Option<String>,
    /// `None` for the one in the invoice.
    pub description: Option<String>,
    /// `None` for the date of the note.
    pub tax_point_date: Option<String>,
}

/// How a line changes. A note only says how much, and the series says in which way, so the two always have to
/// agree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NoteChange {
    /// The customer gave the units back.
    Returned {
        /// What each of them was worth. `None` for what is left of it.
        unit_value: Option<String>,
    },
    /// Each unit costs less, by this much. `None` until someone says it.
    Less { by: Option<String> },
    /// Each unit costs more, by this much.
    More { by: Option<String> },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoteVatLine {
    pub line_number: u16,
    /// What the line should have had.
    pub vat_category: Option<String>,
    pub vat_percent: Option<String>,
    pub exemption_code: Option<String>,
    pub description: Option<String>,
    pub tax_point_date: Option<String>,
}

/// What to save, and who saves it. The same as [`SaveDraft`].
#[derive(Debug, Clone, Copy)]
pub struct SaveNote<'a> {
    pub company: Uuid,
    pub session: &'a Session,
    pub draft: Uuid,
    pub revision: Option<i64>,
    pub content: &'a NoteContent,
}

/// An invoice, and what is left to correct in it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Correctable {
    pub invoice: DocumentReference,
    pub date: String,
    pub cash_vat: bool,
    /// A cancelled one isn't corrected.
    pub cancelled: bool,
    /// The notes that still count, by number.
    pub notes: Vec<DocumentReference>,
    /// What is left at each rate, after the notes.
    pub left: Vec<DocumentTax>,
    pub lines: Vec<CorrectableLine>,
}

/// A line of an invoice, and what the notes that still count did to it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CorrectableLine {
    pub line_number: u16,
    pub description: String,
    pub unit: String,
    pub quantity: String,
    pub unit_price: String,
    pub discount_percent: String,
    pub tax_region: String,
    /// The one that it has now, because a note may have corrected it.
    pub vat_category: String,
    pub vat_percent: String,
    pub exemption_code: Option<String>,
    /// The units that came back.
    pub returned_quantity: String,
    /// What the credit notes took, without VAT and not rounded.
    pub credited_net: String,
    /// What the debit notes added.
    pub debited_net: String,
}

/// The amounts of a line, without VAT and not rounded.
#[derive(Debug, Clone, Copy)]
struct Amounts {
    sold: Decimal,
    /// Of each unit in the invoice, after the discount.
    price: Decimal,
    units_left: Decimal,
    /// What can still be credited.
    value_left: Decimal,
    debited: Decimal,
}

/// Prices that don't end, such as a third, stop here. Fewer digits would leave cents behind in long lines.
const MOST_PLACES: u32 = 10;

fn down(value: Decimal, places: u32) -> Decimal {
    value.round_dp_with_strategy(places, RoundingStrategy::ToZero)
}

fn cents(value: Decimal) -> Decimal {
    value.round_dp_with_strategy(2, RoundingStrategy::MidpointAwayFromZero)
}

/// What each unit has of a value, never more than its share.
fn share(value: Decimal, units: Decimal) -> Option<Decimal> {
    value
        .checked_div(units)
        .map(|it| down(it, MOST_PLACES).normalize())
}

/// The price after the discount.
fn price_of(unit_price: &str, discount_percent: &str) -> Option<Decimal> {
    let paid = Decimal::ONE_HUNDRED - parse_decimal(discount_percent)?;
    let price = exact(parse_decimal(unit_price)?, paid)?;
    exact(price, Decimal::new(1, 2)).map(|it| it.normalize())
}

impl CorrectableLine {
    fn amounts(&self) -> Option<Amounts> {
        let sold = parse_decimal(&self.quantity)?;
        let price = price_of(&self.unit_price, &self.discount_percent)?;
        let left = |all: Decimal, gone: &str| {
            let left = all.checked_sub(parse_decimal(gone)?)?;
            Some(left.max(Decimal::ZERO))
        };
        Some(Amounts {
            sold,
            price,
            units_left: left(sold, &self.returned_quantity)?,
            value_left: left(exact(sold, price)?, &self.credited_net)?,
            debited: parse_decimal(&self.debited_net)?,
        })
    }

    /// The units that didn't come back. `None` if the line has amounts that can't be calculated.
    pub fn units_left(&self) -> Option<String> {
        Some(self.amounts()?.units_left.normalize().to_string())
    }

    /// What can still be credited, without VAT and not rounded.
    pub fn value_left(&self) -> Option<String> {
        Some(self.amounts()?.value_left.normalize().to_string())
    }

    /// What each of the units that are left costs now, with everything that the notes took and added. If a
    /// note only changed some of them, it's the average. `None` if there are none left.
    pub fn unit_price_now(&self) -> Option<String> {
        let it = self.amounts()?;
        let value = it.value_left.checked_add(it.debited)?;
        Some(share(value, it.units_left)?.to_string())
    }

    /// What a unit that comes back is worth, if nobody says it. The price of the invoice, unless a note
    /// already took part of it.
    fn usual_return(&self) -> Option<Price> {
        let it = self.amounts()?;
        if exact(it.units_left, it.price) == Some(it.value_left) || it.units_left.is_zero() {
            return Some(self.price());
        }
        let share = share(it.value_left, it.units_left)?;
        Some(if share < it.price {
            Price::plain(share)
        } else {
            self.price()
        })
    }

    /// As the invoice has it, so that the note shows the same price and the same discount.
    fn price(&self) -> Price {
        Price {
            unit_price: self.unit_price.clone(),
            discount_percent: self.discount_percent.clone(),
        }
    }
}

/// A price as a line of a note has it.
#[derive(Debug, Clone)]
struct Price {
    unit_price: String,
    discount_percent: String,
}

impl Price {
    fn plain(value: Decimal) -> Self {
        Self {
            unit_price: value.normalize().to_string(),
            discount_percent: "0".into(),
        }
    }

    fn net(&self) -> Option<Decimal> {
        price_of(&self.unit_price, &self.discount_percent)
    }
}

/// Part of a note for everything that is left.
#[derive(Debug, Clone)]
struct Part {
    line_number: u16,
    units: Decimal,
    /// What it takes, without VAT and not rounded.
    value: Decimal,
    /// The price of the invoice, if it takes exactly that.
    price: Option<Price>,
    units_returned: Option<bool>,
}

impl Part {
    fn price(&self, places: u32) -> Option<Price> {
        match &self.price {
            Some(price) => Some(price.clone()),
            None => Some(Price::plain(down(
                self.value.checked_div(self.units)?,
                places,
            ))),
        }
    }

    fn net(&self, places: u32) -> Option<Decimal> {
        exact(self.units, self.price(places)?.net()?)
    }

    fn content(&self, places: u32) -> Option<LineContent> {
        let price = self.price(places)?;
        // It would change nothing, and issuing refuses that.
        if self.units_returned == Some(false) && price.net()?.is_zero() {
            return None;
        }
        Some(LineContent {
            quantity: Some(self.units.normalize().to_string()),
            unit_price: Some(price.unit_price),
            discount_percent: Some(price.discount_percent),
            corrects_line: Some(self.line_number),
            units_returned: self.units_returned,
            ..LineContent::default()
        })
    }
}

/// What a note takes at one VAT rate, rounded as every document rounds it.
fn rounded(net: Decimal, percent: Decimal) -> Option<(Decimal, Decimal)> {
    let vat = net.checked_mul(percent)?.checked_mul(Decimal::new(1, 2))?;
    Some((cents(net), cents(vat)))
}

/// Lowers what the parts take until the note fits in what is left at their rate. Each note rounds its base
/// and its VAT, so after some of them the last one can be a few cents above (docs/duvidas-at.md, 7.1). Gives
/// how many decimal places the prices need.
fn fit(parts: &mut Vec<Part>, (base, vat): (Decimal, Decimal), percent: Decimal) -> Option<u32> {
    let mut values = parts.iter().map(|part| part.value);
    let all = values.try_fold(Decimal::ZERO, |sum, it| sum.checked_add(it))?;
    // Below these, both are rounded to no more than what is left.
    let half = Decimal::new(5, 3);
    let mut limit = base.checked_add(half)?;
    if !percent.is_zero() {
        let by_vat = vat.checked_add(half)?.checked_mul(Decimal::ONE_HUNDRED)?;
        limit = limit.min(by_vat.checked_div(percent)?);
    }
    let least = Decimal::new(1, MOST_PLACES);
    let mut above = all.checked_sub(down(limit, MOST_PLACES))?;
    let mut taken = Decimal::ZERO;
    // It only takes from more than one if the first isn't enough.
    let mut order: Vec<usize> = (0..parts.len()).collect();
    order.sort_by_key(|place| std::cmp::Reverse(parts[*place].value));
    for place in order {
        if above < Decimal::ZERO {
            break;
        }
        let part = &mut parts[place];
        let less = (above + least).min(part.value);
        part.value -= less;
        part.price = None;
        above -= less;
        taken += less;
    }
    // As few places as it can, because people read these prices.
    let best = rounded(all.checked_sub(taken)?, percent)?;
    let reaches = |parts: &[Part], places| {
        let mut nets = parts.iter().map(|part| part.net(places));
        let net = nets.try_fold(Decimal::ZERO, |sum, net| sum.checked_add(net?));
        net.and_then(|net| rounded(net, percent)) == Some(best)
    };
    if let Some(places) = (2..=MOST_PLACES).find(|places| reaches(parts, *places)) {
        return Some(places);
    }
    // A price that never ends can miss half a cent by nothing. Then one of the units has the rest.
    let mut whole = Vec::new();
    for part in parts.drain(..) {
        let rest = part.units.checked_sub(Decimal::ONE)?;
        if part.price.is_some() || rest <= Decimal::ZERO {
            whole.push(part);
            continue;
        }
        let price = down(part.value.checked_div(part.units)?, MOST_PLACES - 2);
        let value = exact(rest, price)?;
        let last = Part {
            units: Decimal::ONE,
            value: part.value.checked_sub(value)?,
            ..part.clone()
        };
        whole.extend([
            Part {
                units: rest,
                value,
                ..part
            },
            last,
        ]);
    }
    *parts = whole;
    Some(MOST_PLACES)
}

impl Correctable {
    /// Reads it, without checking whether the documents are intact. `None` if there is no such invoice.
    pub(crate) async fn read(
        tx: &mut PgConnection,
        invoice: Uuid,
    ) -> Result<Option<Self>, sqlx::Error> {
        let found: Option<Json<Self>> = sqlx::query_scalar(
            "select jsonb_build_object(
                 'invoice', jsonb_build_object('id', d.id, 'document_number', d.document_number),
                 'date', d.date,
                 'cash_vat', d.cash_vat,
                 'cancelled', exists (
                     select from cancellations c
                     where c.company_id = current_company() and c.document_id = d.id
                 ),
                 'notes', (
                     select coalesce(jsonb_agg(jsonb_build_object(
                         'id', n.id, 'document_number', n.document_number
                     ) order by n.document_number), '[]')
                     from active_notes(d.id) n
                 ),
                 'left', (
                     select coalesce(jsonb_agg(to_jsonb(t) || jsonb_build_object(
                         'vat_percent', t.vat_percent::text, 'base', t.base::text, 'vat', t.vat::text
                     ) order by t.tax_region, t.vat_category, t.vat_percent), '[]')
                     from remaining_taxes(d.id, null) t where (t.base, t.vat) <> (0, 0)
                 ),
                 'lines', (
                     select coalesce(jsonb_agg(jsonb_build_object(
                         'line_number', o.line_number,
                         'description', o.description,
                         'unit', o.unit,
                         'quantity', o.quantity::text,
                         'unit_price', o.unit_price::text,
                         'discount_percent', o.discount_percent::text,
                         'tax_region', o.tax_region,
                         'vat_category', t.vat_category,
                         'vat_percent', t.vat_percent::text,
                         'exemption_code', t.exemption_code,
                         'returned_quantity', c.returned::text,
                         'credited_net', c.net::text,
                         'debited_net', coalesce(a.net, 0)::text
                     ) order by o.line_number), '[]')
                     from document_lines o
                         cross join lateral credited_line(d.id, o.line_number, null) c
                         cross join lateral current_tax(d.id, o.line_number, null) t
                         left join (
                             select l.corrects_line, sum(line_net(l)) as net
                             from active_notes(d.id) n
                                 join document_lines l on l.company_id = current_company()
                                     and l.document_id = n.id
                             where not is_credit_note(n.document_number)
                                 and l.charged_vat_percent is null
                             group by l.corrects_line
                         ) a on a.corrects_line = o.line_number
                     where o.company_id = current_company() and o.document_id = d.id
                 )
             )
             from documents d
             where d.company_id = current_company() and d.id = $1
                 and split_part(d.document_number, ' ', 1) in ('FT', 'FS', 'FR')",
        )
        .bind(invoice)
        .fetch_optional(tx)
        .await?;
        Ok(found.map(|Json(found)| found))
    }

    /// Whether no other credit note fits (Despacho n.º 8632/2014, 3.3.7). In a free invoice, only the units
    /// count. The same as in `check_correction`, in the database.
    pub fn is_credited(&self) -> bool {
        let is_zero = |text: &str| parse_decimal(text).is_some_and(|it| it.is_zero());
        let lines = || self.lines.iter().filter_map(CorrectableLine::amounts);
        let is_free = lines().all(|it| it.sold.is_zero() || it.price.is_zero());
        if is_free {
            return lines().all(|it| it.units_left.is_zero());
        }
        self.left.iter().all(|tax| is_zero(&tax.base)) || lines().all(|it| it.value_left.is_zero())
    }

    fn line(&self, number: u16) -> Option<&CorrectableLine> {
        self.lines.iter().find(|it| it.line_number == number)
    }

    /// The lines of a credit note for everything that is left. Without notes before it, the invoice always
    /// ends at zero, because it takes the same lines. After some, it takes as much as the rules let it.
    /// `None` if there is an amount that can't be calculated.
    fn everything(&self, units_returned: Option<bool>) -> Option<Vec<LineContent>> {
        let mut parts: BTreeMap<(&str, &str, Decimal), Vec<Part>> = BTreeMap::new();
        for line in &self.lines {
            let percent = parse_decimal(&line.vat_percent)?.normalize();
            let rate = (
                line.tax_region.as_str(),
                line.vat_category.as_str(),
                percent,
            );
            let found = line.everything(units_returned)?;
            parts.entry(rate).or_default().extend(found);
        }
        let mut lines = Vec::new();
        for ((region, category, percent), mut parts) in parts {
            let left = self.left.iter().find(|tax| {
                (tax.tax_region.as_str(), tax.vat_category.as_str()) == (region, category)
                    && parse_decimal(&tax.vat_percent) == Some(percent)
            });
            let left = match left {
                Some(tax) => (parse_decimal(&tax.base)?, parse_decimal(&tax.vat)?),
                None => (Decimal::ZERO, Decimal::ZERO),
            };
            let places = fit(&mut parts, left, percent)?;
            lines.extend(parts.iter().filter_map(|part| part.content(places)));
        }
        lines.sort_by_key(|line| line.corrects_line);
        Some(lines)
    }
}

impl CorrectableLine {
    /// Without looking at the rounding of the whole note.
    fn everything(&self, units_returned: Option<bool>) -> Option<Vec<Part>> {
        let it = self.amounts()?;
        let whole = exact(it.units_left, it.price)?;
        let part = |units, value, price: Option<Price>, units_returned| Part {
            line_number: self.line_number,
            units,
            value,
            price,
            units_returned,
        };
        // Over all the units that were sold, which is as many as a change of price can have. Only then does
        // it fit, if units came back for less than they cost.
        let rest = |value| part(it.sold, value, None, Some(false));
        let mut parts = Vec::new();
        if units_returned == Some(false) {
            if it.value_left > whole {
                parts.push(rest(it.value_left));
            } else if !it.value_left.is_zero() {
                let price = (it.value_left == whole).then(|| self.price());
                parts.push(part(it.units_left, it.value_left, price, units_returned));
            }
            return Some(parts);
        }
        if !it.units_left.is_zero() {
            let price = (it.value_left >= whole).then(|| self.price());
            let value = it.value_left.min(whole);
            parts.push(part(it.units_left, value, price, units_returned));
        }
        if it.value_left > whole {
            parts.push(rest(it.value_left - whole));
        }
        Some(parts)
    }
}

impl NoteContent {
    /// The draft that says the same, or everything that keeps it from being saved. `kind` is the one of the
    /// series.
    fn as_draft(
        &self,
        kind: Option<&str>,
        invoice: Option<&Correctable>,
    ) -> Result<DraftContent, Vec<FieldProblem>> {
        let mut problems = Vec::new();
        let is_credit = kind == Some(InvoiceType::CreditNote.code());
        let is_debit = kind == Some(InvoiceType::DebitNote.code());
        // A series that doesn't exist is found later, with the rest.
        if kind.is_some() && !is_credit && !is_debit {
            problems.push(FieldProblem::new(ProblemCode::WrongSeries, "series_id"));
        }
        let mut price_without_vat = false;
        let mut lines = Vec::new();
        match &self.correction {
            NoteCorrection::Everything { units_returned } => {
                if is_debit {
                    let code = ProblemCode::OnlyInCreditNotes;
                    problems.push(FieldProblem::new(code, "series_id"));
                }
                if let Some(invoice) = invoice {
                    let code = ProblemCode::Correction(CorrectionError::AlreadyCredited);
                    match invoice.everything(*units_returned) {
                        Some(all) if !all.is_empty() && !invoice.is_credited() => lines = all,
                        Some(_) => problems.push(FieldProblem::new(code, "corrects.invoice_id")),
                        None => {
                            problems.push(FieldProblem::new(ProblemCode::TooPrecise, "lines"));
                        }
                    }
                }
            }
            NoteCorrection::Lines(written) => {
                for (number, line) in (1..).zip(written) {
                    let original = invoice.and_then(|it| it.line(line.line_number));
                    if invoice.is_some() && original.is_none() {
                        let missing = FieldProblem::new(ProblemCode::NotFound, "corrects_line");
                        problems.push(missing.in_line(number));
                    }
                    let is_more = matches!(line.change, NoteChange::More { .. });
                    let wrong = match is_more {
                        true if is_credit => Some(ProblemCode::OnlyInDebitNotes),
                        false if is_debit => Some(ProblemCode::OnlyInCreditNotes),
                        _ => None,
                    };
                    let wrong = wrong.map(|code| FieldProblem::new(code, "change"));
                    problems.extend(wrong.map(|it| it.in_line(number)));
                    let content = line.as_draft(original);
                    // The database would keep it, but a note that goes the other way has its own series.
                    let written = [&content.quantity, &content.unit_price];
                    for (value, field) in written.into_iter().zip(["quantity", "unit_price"]) {
                        let is_negative = value.as_deref().and_then(|it| decimal(it).ok());
                        if is_negative.is_some_and(|it| it < Decimal::ZERO) {
                            let negative = FieldProblem::new(ProblemCode::Negative, field);
                            problems.push(negative.in_line(number));
                        }
                    }
                    lines.push(content);
                }
            }
            NoteCorrection::Vat {
                lines: written,
                price_without_vat: confirmed,
            } => {
                price_without_vat = *confirmed;
                for (number, line) in (1..).zip(written) {
                    if invoice.is_some_and(|it| it.line(line.line_number).is_none()) {
                        let missing = FieldProblem::new(ProblemCode::NotFound, "corrects_line");
                        problems.push(missing.in_line(number));
                    }
                    lines.push(LineContent {
                        description: line.description.clone(),
                        vat_category: line.vat_category.clone(),
                        vat_percent: line.vat_percent.clone(),
                        exemption_code: line.exemption_code.clone(),
                        tax_point_date: line.tax_point_date.clone(),
                        corrects_line: Some(line.line_number),
                        corrects_vat: true,
                        ..LineContent::default()
                    });
                }
            }
        }
        if !problems.is_empty() {
            return Err(problems);
        }
        Ok(DraftContent {
            series_id: self.series_id,
            date: self.date.clone(),
            customer: CustomerChoice::Missing,
            corrects: Some(CorrectionContent {
                invoice_id: self.invoice_id,
                reason: self.reason.clone(),
                price_without_vat,
            }),
            lines,
        })
    }
}

impl NoteLine {
    fn as_draft(&self, original: Option<&CorrectableLine>) -> LineContent {
        let plain = |by: &Option<String>| (by.clone(), None);
        let ((unit_price, discount_percent), returned) = match &self.change {
            NoteChange::Less { by } | NoteChange::More { by } => (plain(by), false),
            NoteChange::Returned { unit_value: None } => {
                let usual = original.and_then(CorrectableLine::usual_return);
                let usual = usual.map(|it| (Some(it.unit_price), Some(it.discount_percent)));
                (usual.unwrap_or_default(), true)
            }
            NoteChange::Returned { unit_value } => (plain(unit_value), true),
        };
        LineContent {
            description: self.description.clone(),
            quantity: self.units.clone(),
            unit_price,
            discount_percent,
            tax_point_date: self.tax_point_date.clone(),
            corrects_line: Some(self.line_number),
            units_returned: Some(returned),
            ..LineContent::default()
        }
    }

    /// The other way around. `None` if these can't say what the draft has.
    fn from_draft(line: &LineContent, kind: &str, invoice: &Correctable) -> Option<Self> {
        let line_number = line.corrects_line?;
        let discount = line.discount_percent.clone().unwrap_or("0".into());
        let price = line.unit_price.clone().map(|unit_price| Price {
            unit_price,
            discount_percent: discount,
        });
        // As it was written, unless there is a discount to take out.
        let value = |price: Price| match parse_decimal(&price.discount_percent) {
            Some(discount) if discount.is_zero() => Some(price.unit_price),
            _ => Some(price.net()?.to_string()),
        };
        let written = match price.clone() {
            Some(price) => Some(value(price)?),
            None => None,
        };
        let is_credit = kind == InvoiceType::CreditNote.code();
        let change = match line.units_returned {
            Some(true) if is_credit => {
                let usual = invoice.line(line_number)?.usual_return();
                let is_usual = price.and_then(|it| it.net()) == usual.and_then(|it| it.net());
                NoteChange::Returned {
                    unit_value: written.filter(|_| !is_usual),
                }
            }
            Some(false) if is_credit => NoteChange::Less { by: written },
            None | Some(false) if kind == InvoiceType::DebitNote.code() => {
                NoteChange::More { by: written }
            }
            _ => return None,
        };
        Some(Self {
            line_number,
            change,
            units: line.quantity.clone(),
            description: line.description.clone(),
            tax_point_date: line.tax_point_date.clone(),
        })
    }
}

impl NoteCorrection {
    /// What someone chose, from the draft that was saved, to show it and to save it again. The draft only
    /// keeps the lines. So `Everything` is what is everything now: if another note was issued or cancelled
    /// since then, the same lines are only some lines, and issuing them asks someone to look again.
    ///
    /// `None` if something else wrote the draft, and these can't say it.
    pub(crate) fn from_draft(
        content: &DraftContent,
        kind: &str,
        invoice: &Correctable,
    ) -> Option<Self> {
        let correction = content.corrects.as_ref()?;
        let vat = content.lines.iter().filter(|line| line.corrects_vat);
        if !content.lines.is_empty() && vat.clone().count() == content.lines.len() {
            let lines = vat.map(|line| {
                Some(NoteVatLine {
                    line_number: line.corrects_line?,
                    vat_category: line.vat_category.clone(),
                    vat_percent: line.vat_percent.clone(),
                    exemption_code: line.exemption_code.clone(),
                    description: line.description.clone(),
                    tax_point_date: line.tax_point_date.clone(),
                })
            });
            return Some(Self::Vat {
                lines: lines.collect::<Option<_>>()?,
                price_without_vat: correction.price_without_vat,
            });
        }
        if vat.count() > 0 {
            return None;
        }
        if kind == InvoiceType::CreditNote.code() && !content.lines.is_empty() {
            for units_returned in [Some(true), Some(false), None] {
                let all = invoice.everything(units_returned);
                if all.is_some_and(|all| is_same(&all, &content.lines)) {
                    return Some(Self::Everything { units_returned });
                }
            }
        }
        let lines = content.lines.iter();
        let lines = lines.map(|line| NoteLine::from_draft(line, kind, invoice));
        Some(Self::Lines(lines.collect::<Option<_>>()?))
    }
}

/// Whether two notes take the same, however the amounts are written.
fn is_same(one: &[LineContent], other: &[LineContent]) -> bool {
    let plain = |line: &LineContent| {
        let amount = |text: &Option<String>| text.as_deref().map(parse_decimal);
        let amounts = [&line.quantity, &line.unit_price].map(amount);
        let discount = parse_decimal(line.discount_percent.as_deref().unwrap_or("0"));
        // The rest has to be exactly the same.
        let rest = LineContent {
            quantity: None,
            unit_price: None,
            discount_percent: None,
            tax_region: None,
            ..line.clone()
        };
        (amounts, discount, rest)
    };
    one.len() == other.len() && one.iter().zip(other).all(|(a, b)| plain(a) == plain(b))
}

/// What is left of the invoice after a note that took everything it could, if it isn't zero: only cents.
pub(crate) fn left_behind(left: &[DocumentTax], gross: Decimal) -> Option<Decimal> {
    let amounts = left.iter().flat_map(|tax| [&tax.base, &tax.vat]);
    let total = amounts
        .map(|text| parse_decimal(text))
        .try_fold(Decimal::ZERO, |sum, it| sum.checked_add(it?))?;
    total.checked_sub(gross).filter(|it| *it > Decimal::ZERO)
}

/// The numbers of the debit notes that count and raised a price. A credit note never takes what they added
/// (docs/duvidas-at.md, 7.3). One that only corrects the VAT isn't here, because it changes what is left.
pub(crate) async fn debit_notes(
    tx: &mut PgConnection,
    invoice: Uuid,
) -> Result<Option<String>, sqlx::Error> {
    sqlx::query_scalar(
        "select string_agg(n.document_number, ', ' order by n.document_number)
         from active_notes($1) n
         where not is_credit_note(n.document_number) and exists (
             select from document_lines l
             where l.company_id = current_company() and l.document_id = n.id
                 and l.charged_vat_percent is null
         )",
    )
    .bind(invoice)
    .fetch_one(tx)
    .await
}

impl Issuer {
    /// What is left to correct in an invoice, for anyone in the company. If it or one of its notes was
    /// changed, the company stops. [`IssueError::NotFound`] if it isn't an invoice: a note is cancelled, and
    /// never corrected.
    pub async fn correctable(
        &self,
        company: Uuid,
        session: &Session,
        invoice: Uuid,
    ) -> Result<Correctable, IssueError> {
        let mut tx = begin_for(&self.pool, company, session).await?;
        let found = Correctable::read(&mut tx, invoice).await?;
        let found = found.ok_or(IssueError::NotFound)?;
        match self.check_related(&mut tx, invoice).await? {
            Ok(()) => Ok(found),
            Err(problem) => Err(refuse(tx, company, problem).await?),
        }
    }

    /// Creates the draft of a note, or saves it again. The same rules as in [`Self::save_draft`]: it can be
    /// incomplete, and asking twice gives the same. An invoice never becomes a note, nor the other way around.
    ///
    /// What the notes took until now decides the lines of [`NoteCorrection::Everything`] and the price of what
    /// comes back. If that changes afterwards, checking and issuing say so.
    pub async fn save_note(&self, request: SaveNote<'_>) -> Result<SavedDraft, DraftError> {
        let SaveNote {
            company,
            session,
            draft,
            revision,
            content,
        } = request;
        let (mut tx, code) = begin_to_write(&self.pool, company, session).await?;
        let kind: Option<String> = sqlx::query_scalar(
            "select kind from series where company_id = current_company() and id = $1",
        )
        .bind(content.series_id)
        .fetch_optional(&mut *tx)
        .await?;
        let invoice = Correctable::read(&mut tx, content.invoice_id).await?;
        let content = content.as_draft(kind.as_deref(), invoice.as_ref());
        let content = match content {
            Ok(content) => content,
            // Once this same note is issued, there may be nothing left. That isn't what went wrong.
            Err(problems) => {
                return Err(match missing(&mut tx, draft).await? {
                    gone @ (DraftError::Issued | DraftError::Deleted) => gone,
                    _ => DraftError::Invalid(problems),
                });
            }
        };
        Self::save(tx, &code, draft, revision, &content).await
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use open_fatura_motor::{Line, TaxRegion, VatCategory, totals};

    /// Units, price, discount and rate.
    type Sold = (&'static str, &'static str, &'static str, &'static str);

    /// The invoice as the database gives it, with no notes.
    fn invoice(lines: &[Sold]) -> Correctable {
        let lines = (1..)
            .zip(lines)
            .map(|(number, (units, price, discount, percent))| {
                let category = match *percent {
                    "0" => "ISE",
                    "6" => "RED",
                    "13" => "INT",
                    _ => "NOR",
                };
                CorrectableLine {
                    line_number: number,
                    description: "Hora".into(),
                    unit: "h".into(),
                    quantity: (*units).into(),
                    unit_price: (*price).into(),
                    discount_percent: (*discount).into(),
                    tax_region: "PT".into(),
                    vat_category: category.into(),
                    vat_percent: (*percent).into(),
                    exemption_code: None,
                    returned_quantity: "0".into(),
                    credited_net: "0".into(),
                    debited_net: "0".into(),
                }
            });
        let mut it = Correctable {
            invoice: DocumentReference {
                id: Uuid::nil(),
                document_number: "FT A/1".into(),
            },
            date: "2026-12-28".into(),
            cash_vat: false,
            cancelled: false,
            notes: Vec::new(),
            left: Vec::new(),
            lines: lines.collect(),
        };
        let all = it.lines.iter().map(|line| LineContent {
            quantity: Some(line.quantity.clone()),
            unit_price: Some(line.unit_price.clone()),
            discount_percent: Some(line.discount_percent.clone()),
            corrects_line: Some(line.line_number),
            ..LineContent::default()
        });
        it.left = sum(&it, &all.collect::<Vec<_>>());
        it
    }

    /// What these lines of a note add up to, as the engine does it.
    fn sum(invoice: &Correctable, note: &[LineContent]) -> Vec<DocumentTax> {
        let amount = |text: &Option<String>| parse_decimal(text.as_deref().unwrap()).unwrap();
        let lines: Vec<Line> = note
            .iter()
            .map(|line| {
                let original = invoice.line(line.corrects_line.unwrap()).unwrap();
                Line {
                    quantity: amount(&line.quantity),
                    unit_price: amount(&line.unit_price),
                    discount_percent: amount(&line.discount_percent.clone().or(Some("0".into()))),
                    tax_region: TaxRegion::from_code(&original.tax_region).unwrap(),
                    vat_category: VatCategory::from_code(&original.vat_category).unwrap(),
                    vat_percent: parse_decimal(&original.vat_percent).unwrap(),
                }
            })
            .collect();
        DocumentTax::all(&totals(&lines).unwrap())
    }

    /// Issues a credit note, with the limits of `check_correction`: Despacho n.º 8632/2014, 3.2.7.
    fn credit(invoice: &mut Correctable, note: &[LineContent]) {
        for tax in sum(invoice, note) {
            let left = invoice
                .left
                .iter_mut()
                .find(|it| {
                    (&it.vat_category, &it.vat_percent) == (&tax.vat_category, &tax.vat_percent)
                })
                .unwrap();
            for (left, taken) in [(&mut left.base, &tax.base), (&mut left.vat, &tax.vat)] {
                let rest = parse_decimal(left).unwrap() - parse_decimal(taken).unwrap();
                assert!(rest >= Decimal::ZERO, "{note:?}");
                *left = rest.to_string();
            }
        }
        for line in note {
            let number = line.corrects_line.unwrap();
            let lines = &mut invoice.lines;
            let original = lines.iter_mut().find(|it| it.line_number == number);
            let original = original.unwrap();
            let before = original.amounts().unwrap();
            let units = parse_decimal(line.quantity.as_deref().unwrap()).unwrap();
            let price = price_of(
                line.unit_price.as_deref().unwrap(),
                line.discount_percent.as_deref().unwrap_or("0"),
            );
            let (price, returned) = (price.unwrap(), line.units_returned != Some(false));
            assert!(price <= before.price, "{line:?}");
            assert!(units > Decimal::ZERO && units <= before.sold, "{line:?}");
            assert!(!returned || units <= before.units_left, "{line:?}");
            assert!(returned || !price.is_zero(), "{line:?}");
            assert!(units * price <= before.value_left, "{line:?}");
            let add = |text: &str, more: Decimal| (parse_decimal(text).unwrap() + more).to_string();
            original.credited_net = add(&original.credited_net, units * price);
            if returned {
                original.returned_quantity = add(&original.returned_quantity, units);
            }
        }
    }

    fn part(line_number: u16, change: NoteChange, units: &str) -> NoteLine {
        NoteLine {
            line_number,
            change,
            units: Some(units.into()),
            description: None,
            tax_point_date: None,
        }
    }

    fn back(line_number: u16, units: &str) -> NoteLine {
        part(
            line_number,
            NoteChange::Returned { unit_value: None },
            units,
        )
    }

    fn less(line_number: u16, units: &str, by: &str) -> NoteLine {
        let by = Some(by.into());
        part(line_number, NoteChange::Less { by }, units)
    }

    fn note(correction: NoteCorrection) -> NoteContent {
        NoteContent {
            series_id: Uuid::nil(),
            date: None,
            invoice_id: Uuid::nil(),
            reason: Some("Engano".into()),
            correction,
        }
    }

    fn issue(invoice: &mut Correctable, lines: Vec<NoteLine>) {
        let draft = note(NoteCorrection::Lines(lines)).as_draft(Some("NC"), Some(invoice));
        credit(invoice, &draft.unwrap().lines);
    }

    /// Issues one for everything, and gives what stays, with VAT.
    fn everything(invoice: &mut Correctable, units_returned: Option<bool>) -> Decimal {
        let all = invoice.everything(units_returned).unwrap();
        let gross = sum(invoice, &all).iter().fold(Decimal::ZERO, |sum, tax| {
            sum + parse_decimal(&tax.base).unwrap() + parse_decimal(&tax.vat).unwrap()
        });
        let stays = left_behind(&invoice.left, gross).unwrap_or_default();
        credit(invoice, &all);
        stays
    }

    fn decimal(text: &str) -> Decimal {
        parse_decimal(text).unwrap()
    }

    const LINES: &[Sold] = &[
        ("3", "0.333", "0", "23"),
        ("7", "1.005", "10", "6"),
        ("2.5", "19.905", "33.33", "23"),
        ("1", "0.335", "0", "0"),
        ("4", "0", "0", "13"),
    ];

    /// With the lines as they are in the invoice, so the note says what the customer knows.
    #[test]
    fn the_first_note_for_everything_leaves_nothing() {
        for units_returned in [Some(true), Some(false), None] {
            let mut it = invoice(LINES);
            let all = it.everything(units_returned).unwrap();
            for line in &all {
                let original = it.line(line.corrects_line.unwrap()).unwrap();
                assert_eq!(line.unit_price.as_ref(), Some(&original.unit_price));
                assert_eq!(
                    line.discount_percent.as_ref(),
                    Some(&original.discount_percent)
                );
                assert_eq!(
                    decimal(line.quantity.as_ref().unwrap()),
                    decimal(&original.quantity)
                );
            }
            // What was free has no price to take away. It only counts if it came back.
            assert_eq!(all.len(), if units_returned == Some(false) { 4 } else { 5 });
            assert_eq!(everything(&mut it, units_returned), Decimal::ZERO);
            assert!(it.is_credited());
        }
    }

    /// docs/duvidas-at.md, 7.1. The last unit has 0.33 and 0.08, and only 0.34 and 0.07 are left.
    #[test]
    fn after_other_notes_some_cents_can_stay() {
        let mut it = invoice(&[("3", "0.333", "0", "23")]);
        issue(&mut it, vec![back(1, "1")]);
        issue(&mut it, vec![back(1, "1")]);
        let left = &it.left[0];
        assert_eq!((&*left.base, &*left.vat), ("0.34", "0.07"));
        assert_eq!(everything(&mut it, Some(true)), decimal("0.01"));
        // Without those two, which is what cancelling them does, one for everything leaves nothing.
        let mut again = invoice(&[("3", "0.333", "0", "23")]);
        assert_eq!(everything(&mut again, Some(true)), Decimal::ZERO);
        // Neither does it leave anything if only one came back before.
        let mut it = invoice(&[("3", "0.333", "0", "23")]);
        issue(&mut it, vec![back(1, "1")]);
        assert_eq!(everything(&mut it, Some(true)), Decimal::ZERO);
    }

    /// Several rates, and prices that went down before.
    #[test]
    fn after_a_discount_it_takes_what_is_left() {
        let mut it = invoice(LINES);
        issue(
            &mut it,
            vec![
                less(1, "3", "0.1"),
                less(2, "4", "0.25"),
                less(3, "2.5", "1"),
            ],
        );
        assert_eq!(it.lines[0].unit_price_now().unwrap(), "0.233");
        assert_eq!(everything(&mut it, Some(true)), Decimal::ZERO);
        assert!(it.is_credited());

        // Units that came back for less than they cost, so the others have more value than their price.
        let mut it = invoice(&[("2", "10", "0", "23")]);
        let cheap = NoteChange::Returned {
            unit_value: Some("4".into()),
        };
        issue(&mut it, vec![part(1, cheap.clone(), "1")]);
        let all = it.everything(Some(true)).unwrap();
        let taken: Vec<_> = all
            .iter()
            .map(|line| {
                (
                    line.quantity.as_deref(),
                    line.unit_price.as_deref(),
                    line.units_returned,
                )
            })
            .collect();
        assert_eq!(
            taken,
            [
                (Some("1"), Some("10"), Some(true)),
                (Some("2"), Some("3"), Some(false)),
            ]
        );
        assert_eq!(everything(&mut it, Some(true)), Decimal::ZERO);
        // And when all of them did.
        for units_returned in [Some(true), Some(false)] {
            let mut it = invoice(&[("2", "10", "0", "23")]);
            issue(&mut it, vec![part(1, cheap.clone(), "2")]);
            assert_eq!(it.lines[0].unit_price_now(), None);
            assert_eq!(everything(&mut it, units_returned), Decimal::ZERO);
        }
    }

    /// Whoever doesn't say what the units are worth gets what is left of them, and never more than their price.
    #[test]
    fn units_come_back_for_what_is_left_of_them() {
        let price = |it: &Correctable| {
            let draft = note(NoteCorrection::Lines(vec![back(1, "1")]));
            let line = draft
                .as_draft(Some("NC"), Some(it))
                .unwrap()
                .lines
                .remove(0);
            (line.unit_price.unwrap(), line.discount_percent.unwrap())
        };
        let is = |price: &str, discount: &str| (price.to_string(), discount.to_string());
        let sold = invoice(&[("4", "10", "10", "23")]);
        assert_eq!(price(&sold), is("10", "10"));
        let mut lower = sold.clone();
        issue(&mut lower, vec![less(1, "4", "2")]);
        assert_eq!(price(&lower), is("7", "0"));
        // The others came back for less than they cost.
        let mut higher = sold;
        let cheap = NoteChange::Returned {
            unit_value: Some("4".into()),
        };
        issue(&mut higher, vec![part(1, cheap, "2")]);
        assert_eq!(price(&higher), is("10", "10"));
    }

    /// Numbers that change in every step, and always the same ones.
    struct Dice(u64);

    impl Dice {
        fn below(&mut self, most: u64) -> u64 {
            self.0 = self
                .0
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (self.0 >> 33) % most
        }
    }

    /// Whatever came before, it fits, and nothing larger would. What was chosen comes back as it was.
    #[test]
    fn everything_always_fits_and_takes_the_most() {
        let mut dice = Dice(7);
        let (mut cents_stay, mut tried) = (0, 0);
        for _ in 0..3000 {
            let rates = ["0", "6", "13", "23"];
            let sold: Vec<Sold> = (0..=dice.below(3))
                .map(|_| {
                    let text = |value: String| &*value.leak();
                    let units = text((2 + dice.below(9)).to_string());
                    let places = 2 + u32::try_from(dice.below(2)).unwrap();
                    let price = Decimal::new(i64::try_from(1 + dice.below(5000)).unwrap(), places);
                    let discount =
                        ["0", "0", "10", "33.33"][usize::try_from(dice.below(4)).unwrap()];
                    let rate = rates[usize::try_from(dice.below(4)).unwrap()];
                    (units, text(price.to_string()), discount, rate)
                })
                .collect();
            let mut it = invoice(&sold);
            for _ in 0..dice.below(4) {
                let number = u16::try_from(1 + dice.below(sold.len() as u64)).unwrap();
                let line = it.line(number).unwrap();
                let left = line.amounts().unwrap();
                if left.units_left < Decimal::TWO || left.value_left.is_zero() {
                    continue;
                }
                let change = match dice.below(3) {
                    0 => less(
                        number,
                        "1",
                        &down(left.value_left / Decimal::from(9), 2)
                            .min(left.price)
                            .to_string(),
                    ),
                    _ => back(number, "1"),
                };
                let content = note(NoteCorrection::Lines(vec![change.clone()]));
                let draft = content.as_draft(Some("NC"), Some(&it)).unwrap();
                let taken = sum(&it, &draft.lines);
                let is_too_much = taken.iter().any(|tax| {
                    let left = it
                        .left
                        .iter()
                        .find(|it| it.vat_category == tax.vat_category)
                        .unwrap();
                    decimal(&left.base) < decimal(&tax.base)
                        || decimal(&left.vat) < decimal(&tax.vat)
                });
                let is_nothing = draft.lines[0].units_returned == Some(false)
                    && decimal(draft.lines[0].unit_price.as_ref().unwrap()).is_zero();
                if is_too_much || is_nothing {
                    continue;
                }
                let read = NoteCorrection::from_draft(&draft, "NC", &it);
                assert_eq!(read, Some(content.correction), "{sold:?}");
                credit(&mut it, &draft.lines);
            }
            let all = it.everything(Some(true)).unwrap();
            let draft = note(NoteCorrection::Everything {
                units_returned: Some(true),
            });
            if let Ok(draft) = draft.as_draft(Some("NC"), Some(&it)) {
                let read = NoteCorrection::from_draft(&draft, "NC", &it);
                assert_eq!(
                    read,
                    Some(NoteCorrection::Everything {
                        units_returned: Some(true)
                    })
                );
            }
            // The largest that the rules let through at each rate, worked out in another way: a cent more in the
            // base would not fit, or the VAT would not.
            for tax in &it.left {
                let taken = sum(&it, &all);
                let taken = taken.iter().find(|it| it.vat_category == tax.vat_category);
                let zero = ("0".to_string(), "0".to_string());
                let (base, vat) = taken.map_or(zero, |it| (it.base.clone(), it.vat.clone()));
                let (base, vat) = (decimal(&base), decimal(&vat));
                let stays = decimal(&tax.base) - base + decimal(&tax.vat) - vat;
                tried += 1;
                if stays.is_zero() {
                    continue;
                }
                cents_stay += 1;
                let percent = decimal(&tax.vat_percent);
                let more = base + Decimal::new(5, 3);
                let value: Decimal = it
                    .lines
                    .iter()
                    .filter(|line| line.vat_category == tax.vat_category)
                    .map(|line| line.amounts().unwrap().value_left)
                    .sum();
                let vat_of_more = cents(more * percent / Decimal::ONE_HUNDRED);
                assert!(
                    more > value
                        || cents(more) > decimal(&tax.base)
                        || vat_of_more > decimal(&tax.vat),
                    "{sold:?}: {tax:?} {base} {vat}"
                );
            }
            everything(&mut it, Some(true));
        }
        assert!(tried > 2000 && cents_stay > 100, "{cents_stay} of {tried}");
    }

    /// The database keeps only the lines, so what is everything changes with the notes in between.
    #[test]
    fn what_was_everything_is_only_lines_after_another_note() {
        let mut it = invoice(&[("3", "10", "0", "23")]);
        let all = NoteCorrection::Everything {
            units_returned: Some(true),
        };
        let draft = note(all.clone()).as_draft(Some("NC"), Some(&it)).unwrap();
        assert_eq!(NoteCorrection::from_draft(&draft, "NC", &it), Some(all));
        issue(&mut it, vec![back(1, "1")]);
        let expected = NoteCorrection::Lines(vec![back(1, "3")]);
        assert_eq!(
            NoteCorrection::from_draft(&draft, "NC", &it),
            Some(expected)
        );
    }

    #[test]
    fn what_was_chosen_comes_back() {
        let it = invoice(&[("3", "10", "10", "23"), ("1", "5", "0", "6")]);
        let returned = |value: &str| NoteChange::Returned {
            unit_value: Some(value.into()),
        };
        let more = |by: Option<&str>| NoteChange::More {
            by: by.map(Into::into),
        };
        let vat = NoteVatLine {
            line_number: 1,
            vat_category: Some("RED".into()),
            vat_percent: Some("6".into()),
            exemption_code: None,
            description: Some("Outra".into()),
            tax_point_date: Some("2026-12-01".into()),
        };
        let unfinished = NoteLine {
            units: None,
            description: Some("Outra".into()),
            tax_point_date: Some("2026-12-01".into()),
            ..part(1, NoteChange::Less { by: None }, "")
        };
        for (kind, correction) in [
            (
                "NC",
                NoteCorrection::Lines(vec![back(1, "2"), less(2, "1", "0.50")]),
            ),
            (
                "NC",
                NoteCorrection::Lines(vec![part(1, returned("8.5"), "2")]),
            ),
            ("NC", NoteCorrection::Lines(vec![unfinished])),
            ("NC", NoteCorrection::Lines(Vec::new())),
            (
                "ND",
                NoteCorrection::Lines(vec![
                    part(1, more(Some("1")), "3"),
                    part(2, more(None), "1"),
                ]),
            ),
            (
                "NC",
                NoteCorrection::Everything {
                    units_returned: None,
                },
            ),
            (
                "NC",
                NoteCorrection::Everything {
                    units_returned: Some(false),
                },
            ),
            (
                "NC",
                NoteCorrection::Vat {
                    lines: vec![vat.clone()],
                    price_without_vat: false,
                },
            ),
            (
                "ND",
                NoteCorrection::Vat {
                    lines: vec![vat],
                    price_without_vat: true,
                },
            ),
        ] {
            let draft = note(correction.clone())
                .as_draft(Some(kind), Some(&it))
                .unwrap();
            assert_eq!(
                NoteCorrection::from_draft(&draft, kind, &it),
                Some(correction)
            );
        }
        // Another program can write what these can't say.
        let draft = note(NoteCorrection::Lines(vec![back(1, "2")]));
        let mut draft = draft.as_draft(Some("NC"), Some(&it)).unwrap();
        draft.lines[0].units_returned = None;
        assert_eq!(NoteCorrection::from_draft(&draft, "NC", &it), None);
        draft.lines[0].corrects_line = None;
        assert_eq!(NoteCorrection::from_draft(&draft, "ND", &it), None);
    }

    /// The draft doesn't keep which way a price goes, so a note in the wrong series would be the opposite.
    #[test]
    fn a_note_never_goes_the_other_way() {
        let it = invoice(&[("3", "10", "0", "23")]);
        let more = NoteChange::More {
            by: Some("1".into()),
        };
        let all = NoteCorrection::Everything {
            units_returned: Some(true),
        };
        let wrong = |kind, correction, it: Option<&Correctable>| {
            let problems = note(correction).as_draft(Some(kind), it).unwrap_err();
            let told = problems
                .into_iter()
                .map(|it| (it.code.code(), it.line, it.field.unwrap()));
            told.collect::<Vec<_>>()
        };
        let lines = |line| NoteCorrection::Lines(vec![line]);
        for (kind, correction, code, line, field) in [
            (
                "NC",
                lines(part(1, more.clone(), "1")),
                "only_in_debit_notes",
                Some(1),
                "change",
            ),
            (
                "ND",
                lines(back(1, "1")),
                "only_in_credit_notes",
                Some(1),
                "change",
            ),
            (
                "ND",
                lines(less(1, "1", "1")),
                "only_in_credit_notes",
                Some(1),
                "change",
            ),
            ("ND", all.clone(), "only_in_credit_notes", None, "series_id"),
            ("FT", lines(back(1, "1")), "wrong_series", None, "series_id"),
            (
                "NC",
                lines(back(2, "1")),
                "not_found",
                Some(1),
                "corrects_line",
            ),
            (
                "NC",
                lines(less(1, "1", "-1")),
                "negative",
                Some(1),
                "unit_price",
            ),
            (
                "NC",
                lines(less(1, "-1", "1")),
                "negative",
                Some(1),
                "quantity",
            ),
        ] {
            assert_eq!(wrong(kind, correction, Some(&it)), [(code, line, field)]);
        }
        let mut gone = it.clone();
        credit(&mut gone, &it.everything(Some(true)).unwrap());
        let found = wrong("NC", all, Some(&gone));
        assert_eq!(found, [("already_credited", None, "corrects.invoice_id")]);
    }
}
