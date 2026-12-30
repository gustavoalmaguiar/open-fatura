// SPDX-License-Identifier: AGPL-3.0-or-later
//! Credit and debit notes, as someone chooses what to correct in an invoice, and what is left of it. The rest
//! comes from the invoice, so nobody copies a value. What the notes already took is worked out in the
//! database (`credited_line`, `current_tax` and `remaining_taxes`), and never here.

use crate::access::{Session, begin_for};
use crate::check::exact;
use crate::document::DocumentTax;
use crate::draft::{added_up, so_far};
use crate::issue::{CorrectionError, IssueError, Issuer, LONGEST_DOCUMENT, refuse};
use crate::list::DocumentReference;
use crate::paid::Paid;
use crate::problem::{FieldProblem, ProblemCode, decimal};
use crate::writing::{
    CorrectionContent, CustomerChoice, DraftContent, DraftError, LineContent, SavedDraft,
    begin_to_write, missing,
};
use open_fatura_motor::saft::InvoiceType;
use open_fatura_motor::{
    Credited, Decimal, Left, Line, RoundingStrategy, TaxRegion, VatCategory, line_net,
    parse_decimal, shortened,
};
use serde::{Deserialize, Serialize};
use sqlx::postgres::PgConnection;
use sqlx::types::Json;
use sqlx::{Postgres, Transaction};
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
    /// Without VAT, as it was issued.
    pub net: String,
    /// What it charged.
    pub gross: String,
    /// A cancelled one isn't corrected.
    pub cancelled: bool,
    /// The notes that still count, by number.
    pub notes: Vec<DocumentReference>,
    /// What is left at each rate, after the notes.
    pub left: Vec<DocumentTax>,
    /// The same, with what a new note needs to take the last cents.
    #[serde(skip)]
    pub(crate) so_far: Left,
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
    /// What the notes over the price did to it, from the first to the last.
    pub changes: Vec<LineChange>,
}

/// What a line of a note did to the one of the invoice, unless it only corrects the VAT.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LineChange {
    /// Of a credit note, and not of a debit note.
    pub is_credit: bool,
    pub units_returned: bool,
    pub quantity: String,
    /// Without VAT and not rounded.
    pub net: String,
}

/// What a customer still has of a line, as it would be sold now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct StillSold {
    pub quantity: String,
    pub unit_price: String,
    pub discount_percent: String,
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
    /// The part of it that the units that are left cost now. The rest is of units that came back for less than
    /// they cost.
    of_units: Decimal,
    /// What the debit notes added to the units that are left.
    debited: Decimal,
}

/// Prices that don't end, such as a third, stop here. Fewer digits would leave cents behind in long lines.
const MOST_PLACES: u32 = 10;

fn down(value: Decimal, places: u32) -> Decimal {
    value.round_dp_with_strategy(places, RoundingStrategy::ToZero)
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
            let left = all.checked_sub(added_up(gone)?)?;
            Some(left.max(Decimal::ZERO))
        };
        let units_left = left(sold, &self.returned_quantity)?;
        let value_left = left(exact(sold, price)?, &self.credited_net)?;
        let (of_units, debited) = self.changed(sold, exact(sold, price)?)?;
        // What a price that doesn't end leaves behind isn't of any unit.
        let least = sold.checked_mul(Decimal::new(1, MOST_PLACES))?;
        // The units that are left can have more decimal places than the ones that were sold, and then their value may
        // not fit. It only loses digits far below a cent.
        let whole = exact(units_left, price).or_else(|| units_left.checked_mul(price))?;
        let of_units = match value_left.checked_sub(of_units)? {
            rest if rest <= least => value_left.min(whole),
            _ => of_units,
        };
        Some(Amounts {
            sold,
            price,
            units_left,
            value_left,
            of_units,
            debited,
        })
    }

    /// What the units that are left cost after the changes, and what the debit notes added to them. Only a
    /// change of price changes the price: whoever took a unit back for less than it cost didn't make the others
    /// more expensive.
    ///
    /// Nobody knows which units came back, so each one has its share of what changed before.
    fn changed(&self, mut units: Decimal, mut value: Decimal) -> Option<(Decimal, Decimal)> {
        let mut debited = Decimal::ZERO;
        for change in &self.changes {
            let (quantity, net) = (parse_decimal(&change.quantity)?, added_up(&change.net)?);
            if !change.is_credit {
                debited = debited.checked_add(net)?;
            } else if !change.units_returned {
                value = value.checked_sub(net)?.max(Decimal::ZERO);
            } else if !units.is_zero() {
                let share = |all: Decimal| all.checked_mul(quantity)?.checked_div(units);
                // For more than its share, it leaves less to the others.
                value = value.checked_sub(net.max(share(value)?))?;
                debited = debited.checked_sub(share(debited)?)?;
                units = units.checked_sub(quantity)?;
                value = value.max(Decimal::ZERO);
            }
        }
        // `Decimal` has 28 digits, so a third of something is a little less than that.
        Some((
            value.round_dp(MOST_PLACES + 6),
            debited.round_dp(MOST_PLACES + 6),
        ))
    }

    /// The units that didn't come back. `None` if the line has amounts that can't be calculated.
    pub fn units_left(&self) -> Option<String> {
        Some(self.amounts()?.units_left.normalize().to_string())
    }

    /// What can still be credited, without VAT and not rounded.
    pub fn value_left(&self) -> Option<String> {
        Some(self.amounts()?.value_left.normalize().to_string())
    }

    /// What each of the units that are left costs now, with every change of price. If a note only changed some
    /// of them, it's the average. `None` if there are none left.
    pub fn unit_price_now(&self) -> Option<String> {
        let it = self.amounts()?;
        let value = it.of_units.checked_add(it.debited)?;
        Some(share(value, it.units_left)?.to_string())
    }

    /// The part of [`Self::value_left`] that is of units that already came back, for less than they cost.
    pub fn left_of_returned(&self) -> Option<String> {
        let it = self.amounts()?;
        Some((it.value_left - it.of_units).normalize().to_string())
    }

    /// The units that are still with the customer, and what each one costs now, for an invoice in the place of this one.
    /// `None` if there are none.
    pub(crate) fn still_sold(&self) -> Result<Option<StillSold>, ProblemCode> {
        let it = self.amounts().ok_or(ProblemCode::TooPrecise)?;
        // Units came back for less than they cost, and what is left of them isn't of any other.
        if it.value_left != it.of_units {
            return Err(ProblemCode::ValueWithoutUnits);
        }
        if it.units_left.is_zero() {
            return Ok(None);
        }
        let price = self.usual_return().ok_or(ProblemCode::TooPrecise)?;
        Ok(Some(StillSold {
            quantity: it.units_left.normalize().to_string(),
            unit_price: price.unit_price,
            discount_percent: price.discount_percent,
        }))
    }

    /// What a unit that comes back is worth, if nobody says it. The price of the invoice, unless a note
    /// already lowered it.
    fn usual_return(&self) -> Option<Price> {
        let it = self.amounts()?;
        if exact(it.units_left, it.price) == Some(it.of_units) || it.units_left.is_zero() {
            return Some(self.price());
        }
        Some(Price::plain(share(it.of_units, it.units_left)?))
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
    /// What each unit cost in the invoice. No note takes more than that.
    most: Decimal,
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

    /// As the engine works it out, which is what issues the note. `None` if it doesn't fit.
    fn net(&self, places: u32) -> Option<Decimal> {
        let price = self.price(places)?;
        let line = Line {
            quantity: self.units,
            unit_price: parse_decimal(&price.unit_price)?,
            discount_percent: parse_decimal(&price.discount_percent)?,
            tax_region: TaxRegion::MAINLAND,
            // The amount without VAT is the same in all of them.
            vat_category: VatCategory::Exempt,
            vat_percent: Decimal::ZERO,
        };
        line_net(&line).ok()
    }

    /// The same value with prices that end: some of the units cost the least more than the others, and one of
    /// them has the rest. `None` if some price would be above the one of the invoice.
    fn split(&self, places: u32) -> Option<Vec<Self>> {
        if self.price.is_some() {
            return Some(vec![self.clone()]);
        }
        let least = Decimal::new(1, places);
        let low = down(self.value.checked_div(self.units)?, places);
        if low.checked_add(least)? > self.most {
            return None;
        }
        let over = self.value.checked_sub(exact(self.units, low)?)?;
        let more = down(over.checked_div(least)?, 0);
        let rest = over.checked_sub(exact(more, least)?)?;
        let same = self.units.checked_sub(more)?;
        let last = same.min(Decimal::ONE);
        let last_price = low.checked_add(down(rest.checked_div(last)?, MOST_PLACES))?;
        let parts = [
            (same.checked_sub(last)?, low),
            (more, low.checked_add(least)?),
            (last, last_price),
        ];
        let parts = parts.into_iter().filter(|(units, _)| !units.is_zero());
        let parts = parts.map(|(units, price)| {
            Some(Self {
                units,
                value: exact(units, price)?,
                price: Some(Price::plain(price)),
                ..self.clone()
            })
        });
        parts.collect()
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

/// Chooses how many decimal places the prices need, so that the note takes the last cents. Some of the values have
/// a price that never ends, and over many units it can miss a cent. Then some of the parts are split: as few
/// as it can, because a document only has room for so many lines, and then with as few decimal places as it
/// can, because people read these prices.
fn fit(parts: &mut Vec<Part>, so_far: &Credited, may_split: bool) -> Option<u32> {
    // Ten times less than what counts as nothing in the whole invoice, which can have several rates.
    let least = Decimal::new(1, 4);
    let takes_all = |net| shortened(so_far.net_left) - net < least;
    let mut found: Option<(u32, BTreeMap<usize, Vec<Part>>)> = None;
    // The most that the engine can work out.
    let mut most = None;
    for places in 2..=MOST_PLACES {
        // As the engine adds them.
        let nets = parts.iter().map(|part| part.net(places).map(shortened));
        let Some(nets) = nets.collect::<Option<Vec<_>>>() else {
            break;
        };
        most = Some(places);
        let mut net = nets
            .iter()
            .try_fold(Decimal::ZERO, |sum, it| sum.checked_add(*it))?;
        // First the ones that lose more.
        let mut order: Vec<usize> = (0..parts.len()).collect();
        order.sort_by_key(|place| std::cmp::Reverse(parts[*place].value - nets[*place]));
        let mut split = BTreeMap::new();
        for place in order {
            if !may_split || takes_all(net) {
                break;
            }
            let Some(new) = parts[place].split(places) else {
                continue;
            };
            for part in &new {
                net = net.checked_add(shortened(part.net(places)?))?;
            }
            net = net.checked_sub(nets[place])?;
            split.insert(place, new);
        }
        let is_better = found
            .as_ref()
            .is_none_or(|(_, before)| split.len() < before.len());
        if takes_all(net) && is_better {
            found = Some((places, split));
        }
    }
    let Some((places, mut split)) = found else {
        return most;
    };
    let whole = parts.drain(..).enumerate();
    *parts = whole
        .flat_map(|(place, part)| split.remove(&place).unwrap_or_else(|| vec![part]))
        .collect();
    Some(places)
}

impl Correctable {
    /// Reads it, without checking whether the documents are intact. `None` if there is no such invoice.
    pub(crate) async fn read(
        tx: &mut PgConnection,
        invoice: Uuid,
    ) -> Result<Option<Self>, sqlx::Error> {
        Self::read_with(tx, invoice, &[]).await
    }

    /// Its lines, as if these credit notes had never been there.
    pub(crate) async fn lines_without(
        tx: &mut PgConnection,
        invoice: Uuid,
        notes: &[Uuid],
    ) -> Result<Vec<CorrectableLine>, sqlx::Error> {
        let found = Self::read_with(tx, invoice, notes).await?;
        Ok(found.map(|it| it.lines).unwrap_or_default())
    }

    /// The lines don't count with these notes. The rest does.
    async fn read_with(
        tx: &mut PgConnection,
        invoice: Uuid,
        without: &[Uuid],
    ) -> Result<Option<Self>, sqlx::Error> {
        let found: Option<Json<Self>> = sqlx::query_scalar(
            "select jsonb_build_object(
                 'invoice', jsonb_build_object('id', d.id, 'document_number', d.document_number),
                 'date', d.date,
                 'cash_vat', d.cash_vat,
                 'net', d.net::text,
                 'gross', d.gross::text,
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
                     from left_to_credit(d.id) t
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
                         'returned_quantity', coalesce(c.returned, 0)::text,
                         'credited_net', coalesce(c.net, 0)::text,
                         'changes', coalesce(a.changes, '[]')
                     ) order by o.line_number), '[]')
                     from document_lines o
                         left join credited_lines(d.id, $2) c on c.line = o.line_number
                         cross join lateral current_tax(d.id, o.line_number, null) t
                         left join (
                             select l.corrects_line, jsonb_agg(jsonb_build_object(
                                 'is_credit', is_credit_note(n.document_number),
                                 'units_returned', coalesce(l.units_returned, false),
                                 'quantity', l.quantity::text,
                                 'net', line_net(l)::text
                             ) order by n.saved_at, n.series_id, n.number, l.line_number) as changes
                             from active_notes(d.id) n
                                 join document_lines l on l.company_id = current_company()
                                     and l.document_id = n.id
                             where l.charged_vat_percent is null and n.id <> all($2)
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
        .bind(without)
        .fetch_optional(&mut *tx)
        .await?;
        let Some(Json(mut found)) = found else {
            return Ok(None);
        };
        found.so_far = so_far(tx, invoice).await?;
        Ok(Some(found))
    }

    /// Whether no other credit note fits (Despacho n.º 8632/2014, 3.3.7). If the invoice charged nothing, only the
    /// units count. The same as `is_credited_in_full`, in the database, which says why. An amount that can't be
    /// calculated is never taken for one that isn't there.
    pub fn is_credited(&self) -> bool {
        let is_free = parse_decimal(&self.gross).is_some_and(|it| it.is_zero());
        let mut rest = Decimal::ZERO;
        for line in &self.lines {
            let Some(it) = line.amounts() else {
                return false;
            };
            if !it.units_left.is_zero() && (is_free || it.value_left >= Decimal::new(1, 6)) {
                return false;
            }
            let Some(sum) = rest.checked_add(it.value_left) else {
                return false;
            };
            rest = sum;
        }
        is_free || rest < Decimal::new(1, 3) || self.so_far.gross.is_zero()
    }

    fn line(&self, number: u16) -> Option<&CorrectableLine> {
        self.lines.iter().find(|it| it.line_number == number)
    }

    /// The lines of a credit note for everything that is left. The invoice ends at zero.
    /// `None` if there is an amount that can't be calculated.
    fn everything(&self, units_returned: Option<bool>) -> Option<Vec<LineContent>> {
        let lines = self.everything_in(units_returned, true)?;
        if lines.len() <= LONGEST_DOCUMENT {
            return Some(lines);
        }
        // A cent that stays is better than a note that nobody can issue. We only know this from invoices with
        // more than a thousand lines.
        self.everything_in(units_returned, false)
    }

    fn everything_in(
        &self,
        units_returned: Option<bool>,
        may_split: bool,
    ) -> Option<Vec<LineContent>> {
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
            let so_far = self.so_far.taxes.iter().find(|it| {
                (it.tax.tax_region.code(), it.tax.vat_category.code()) == (region, category)
                    && it.tax.vat_percent == percent
            })?;
            let places = fit(&mut parts, so_far, may_split)?;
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
        let whole = exact(it.units_left, it.price);
        let of_returned = it.value_left.checked_sub(it.of_units)?;
        let part = |units, value, price: Option<Price>, units_returned| Part {
            line_number: self.line_number,
            units,
            value,
            price,
            most: it.price,
            units_returned,
        };
        // Over all the units that were sold, which is as many as a change of price can have. Only then does
        // it fit, if units came back for less than they cost.
        let rest = |value| part(it.sold, value, None, Some(false));
        let mut parts = Vec::new();
        if units_returned == Some(false) {
            if !of_returned.is_zero() {
                parts.push(rest(it.value_left));
            } else if !it.value_left.is_zero() {
                let price = (whole == Some(it.value_left)).then(|| self.price());
                parts.push(part(it.units_left, it.value_left, price, units_returned));
            }
            return Some(parts);
        }
        if !it.units_left.is_zero() {
            let price = (whole == Some(it.of_units)).then(|| self.price());
            parts.push(part(it.units_left, it.of_units, price, units_returned));
        }
        if !of_returned.is_zero() {
            parts.push(rest(of_returned));
        }
        Some(parts)
    }
}

impl NoteContent {
    /// The draft that says the same, or everything that keeps it from being saved. `kind` is the one of the
    /// series.
    pub(crate) fn as_draft(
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
                    use CorrectionError as Why;
                    match invoice.everything(*units_returned) {
                        _ if invoice.is_credited() => {
                            let code = ProblemCode::Correction(Why::AlreadyCredited);
                            problems.push(FieldProblem::new(code, "corrects.invoice_id"));
                        }
                        Some(all) if !all.is_empty() => lines = all,
                        // It was free, and the units stay with the customer.
                        Some(_) => {
                            let code = ProblemCode::Correction(Why::ChangesNothing);
                            problems.push(FieldProblem::new(code, "lines"));
                        }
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
                // The draft only keeps the lines, so without one nothing would say that it was this.
                if written.is_empty() {
                    problems.push(FieldProblem::new(ProblemCode::Required, "lines"));
                }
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
            paid: Paid::default(),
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
        let tx = begin_for(&self.pool, company, session).await?;
        let (_, found) = self.read_corrected(tx, company, invoice).await?;
        found.flatten().ok_or(IssueError::NotFound)
    }

    /// The outer one is `None` if the company has no such document, and the inner one if it isn't an invoice.
    /// It's checked before reading it, or what someone wrote in the place of an amount would look like an error
    /// of the database, and the company would go on.
    pub(crate) async fn read_corrected(
        &self,
        mut tx: Transaction<'static, Postgres>,
        company: Uuid,
        document: Uuid,
    ) -> Result<(Transaction<'static, Postgres>, Option<Option<Correctable>>), IssueError> {
        let exists: bool = sqlx::query_scalar(
            "select exists (
                 select from documents where company_id = current_company() and id = $1
             )",
        )
        .bind(document)
        .fetch_one(&mut *tx)
        .await?;
        if !exists {
            return Ok((tx, None));
        }
        if let Err(problem) = self.check_related(&mut tx, document).await? {
            return Err(refuse(tx, company, problem).await?);
        }
        let found = Correctable::read(&mut tx, document).await?;
        Ok((tx, Some(found)))
    }

    /// Creates the draft of a note, or saves it again. The same rules as in [`Self::save_draft`]: it can be
    /// incomplete, and asking twice gives the same. An invoice never becomes a note, nor the other way around.
    ///
    /// What the notes took until now decides the lines of [`NoteCorrection::Everything`] and the price of what
    /// comes back. If that changes afterwards, checking and issuing say so. So the invoice and its notes are
    /// checked first, and if one was changed the company stops.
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
        let (mut tx, found) = self.read_corrected(tx, company, content.invoice_id).await?;
        let content = match found {
            Some(None) => {
                let code = ProblemCode::Correction(CorrectionError::NotAnInvoice);
                Err(vec![FieldProblem::new(code, "corrects.invoice_id")])
            }
            // One that doesn't exist is found later, with the rest.
            _ => content.as_draft(kind.as_deref(), found.flatten().as_ref()),
        };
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
    use open_fatura_motor::{LineTax, Totals, credit_note_totals, totals};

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
                    changes: Vec::new(),
                }
            });
        let mut it = Correctable {
            invoice: DocumentReference {
                id: Uuid::nil(),
                document_number: "FT A/1".into(),
            },
            date: "2026-12-28".into(),
            cash_vat: false,
            net: "0".into(),
            gross: "0".into(),
            cancelled: false,
            notes: Vec::new(),
            left: Vec::new(),
            so_far: Left::default(),
            lines: lines.collect(),
        };
        let all = it.lines.iter().map(|line| LineContent {
            quantity: Some(line.quantity.clone()),
            unit_price: Some(line.unit_price.clone()),
            discount_percent: Some(line.discount_percent.clone()),
            corrects_line: Some(line.line_number),
            ..LineContent::default()
        });
        let totals = sum(&it, &all.collect::<Vec<_>>());
        it.left = DocumentTax::all(&totals);
        it.net = totals.net.to_string();
        it.gross = totals.gross.to_string();
        it.so_far.gross = totals.gross;
        settle(&mut it);
        it
    }

    /// What these lines of a note add up to, as the engine does it.
    fn sum(invoice: &Correctable, note: &[LineContent]) -> Totals {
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
        let sum = if invoice.so_far.taxes.is_empty() {
            totals(&lines)
        } else {
            credit_note_totals(&lines, &invoice.so_far)
        };
        sum.unwrap()
    }

    /// What `credited_so_far` gives, in the database. No line here has its VAT corrected.
    fn settle(invoice: &mut Correctable) {
        let mut rates = BTreeMap::<String, (Decimal, Decimal)>::new();
        for line in &invoice.lines {
            let gone = decimal(&line.credited_net);
            let (sold, taken) = rates.entry(line.vat_percent.clone()).or_default();
            *taken += gone;
            *sold += gone + line.amounts().unwrap().value_left;
        }
        let rates = rates.into_iter().map(|(rate, (sold, net))| {
            let left = invoice.left.iter().find(|it| it.vat_percent == rate);
            let [base_left, vat_left] = left.map_or([Decimal::ZERO; 2], |it| {
                [&it.base, &it.vat].map(|it| decimal(it))
            });
            let percent = decimal(&rate);
            let line = invoice.lines.iter().find(|it| it.vat_percent == rate);
            let category = VatCategory::from_code(&line.unwrap().vat_category).unwrap();
            Credited {
                tax: LineTax {
                    tax_region: TaxRegion::MAINLAND,
                    vat_category: category,
                    vat_percent: percent,
                },
                net,
                base: shortened(sold) - base_left,
                vat: shortened(sold * percent / Decimal::ONE_HUNDRED) - vat_left,
                net_left: sold - net,
                base_left,
                vat_left,
            }
        });
        let taxes: Vec<Credited> = rates.collect();
        invoice.so_far = Left {
            taxes,
            gross: invoice.so_far.gross,
        };
    }

    /// Issues a credit note, with the limits of `check_correction`: Despacho n.º 8632/2014, 3.2.7.
    fn credit(invoice: &mut Correctable, note: &[LineContent]) {
        let totals = sum(invoice, note);
        invoice.so_far.gross -= totals.gross;
        assert!(invoice.so_far.gross >= Decimal::ZERO, "{note:?}");
        for tax in DocumentTax::all(&totals) {
            let left = invoice
                .left
                .iter_mut()
                .find(|it| {
                    (&it.vat_category, &it.vat_percent) == (&tax.vat_category, &tax.vat_percent)
                })
                .unwrap();
            for (left, taken) in [(&mut left.base, &tax.base), (&mut left.vat, &tax.vat)] {
                let rest = parse_decimal(left).unwrap() - parse_decimal(taken).unwrap();
                // The base can move by about a cent, for the total.
                assert!(rest > Decimal::new(-2, 2), "{note:?}");
                *left = rest.max(Decimal::ZERO).to_string();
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
            original.changes.push(LineChange {
                is_credit: true,
                units_returned: returned,
                quantity: units.to_string(),
                net: (units * price).to_string(),
            });
            original.credited_net = add(&original.credited_net, units * price);
            if returned {
                original.returned_quantity = add(&original.returned_quantity, units);
            }
        }
        settle(invoice);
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
        credit(invoice, &all);
        let left = invoice.left.iter().flat_map(|tax| [&tax.base, &tax.vat]);
        left.map(|it| decimal(it)).sum()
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

    /// docs/duvidas-at.md, 7.1. Each one alone would have 10.01, and a total of 12.31.
    #[test]
    fn the_notes_share_the_cents_of_the_total() {
        let mut it = invoice(&[("3", "10.01", "0", "23")]);
        let taken = |it: &Correctable, lines: &[LineContent]| {
            let taken = DocumentTax::all(&sum(it, lines)).remove(0);
            (taken.base, taken.vat)
        };
        let mut found = Vec::new();
        for _ in 0..3 {
            let draft = note(NoteCorrection::Lines(vec![back(1, "1")]));
            let draft = draft.as_draft(Some("NC"), Some(&it)).unwrap();
            // The price is the one of the invoice in all of them.
            assert_eq!(draft.lines[0].unit_price.as_deref(), Some("10.01"));
            found.push(taken(&it, &draft.lines));
            credit(&mut it, &draft.lines);
        }
        let expected = ["10.0127", "10.0073", "10.01"].map(|base| (base, "2.3023"));
        assert_eq!(found, expected.map(|(base, vat)| (base.into(), vat.into())));
        assert!(it.is_credited());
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

    fn now(it: &Correctable) -> [String; 3] {
        let line = &it.lines[0];
        [
            line.value_left().unwrap(),
            line.unit_price_now().unwrap_or_default(),
            line.left_of_returned().unwrap(),
        ]
    }

    fn cheap(value: &str, units: &str) -> NoteLine {
        let unit_value = Some(value.into());
        part(1, NoteChange::Returned { unit_value }, units)
    }

    fn debit(it: &mut Correctable, units: &str, net: &str) {
        it.lines[0].changes.push(LineChange {
            is_credit: false,
            units_returned: false,
            quantity: units.into(),
            net: net.into(),
        });
    }

    /// The screen asks for the right price, and sends the difference to this one.
    #[test]
    fn only_a_change_of_price_changes_the_price() {
        let sold = invoice(&[("4", "10", "0", "23")]);
        assert_eq!(now(&sold), ["40", "10", "0"]);
        // One came back for 4. The others still cost 10, and whoever says 9 credits 3.
        let mut it = sold.clone();
        issue(&mut it, vec![cheap("4", "1")]);
        assert_eq!(now(&it), ["36", "10", "6"]);
        issue(&mut it, vec![less(1, "3", "1")]);
        assert_eq!(now(&it), ["33", "9", "6"]);
        // One more, for what it costs now.
        issue(&mut it, vec![back(1, "1")]);
        assert_eq!(now(&it), ["24", "9", "6"]);
        assert_eq!(everything(&mut it, Some(true)), Decimal::ZERO);
        assert_eq!(now(&it), ["0", "", "0"]);

        // The order doesn't matter: the units that came back had their share of what changed before.
        let mut it = sold.clone();
        issue(&mut it, vec![less(1, "4", "1")]);
        issue(&mut it, vec![back(1, "1")]);
        assert_eq!(now(&it), ["27", "9", "0"]);
        // One that came back for more than the average leaves less to the others.
        let mut it = sold.clone();
        issue(&mut it, vec![less(1, "2", "1")]);
        assert_eq!(now(&it), ["38", "9.5", "0"]);
        issue(&mut it, vec![cheap("10", "1")]);
        assert_eq!(now(&it), ["28", "9.3333333333", "0"]);

        // A debit note stays with the units that stay, and can't be credited.
        let mut it = sold;
        debit(&mut it, "4", "4");
        assert_eq!(now(&it), ["40", "11", "0"]);
        issue(&mut it, vec![back(1, "1")]);
        assert_eq!(now(&it), ["30", "11", "0"]);
        // What doesn't end isn't of any unit.
        let mut it = invoice(&[("7", "1", "0", "23")]);
        issue(&mut it, vec![less(1, "7", "0.1428571428")]);
        for _ in 0..6 {
            issue(&mut it, vec![back(1, "1")]);
            assert_eq!(now(&it)[2], "0", "{it:?}");
        }
    }

    /// The last unit alone would cost more than in the invoice.
    #[test]
    fn a_long_line_is_split_without_going_above_its_price() {
        let mut it = invoice(&[("12395", "0.271", "0", "23")]);
        issue(&mut it, vec![less(1, "12", "0.095")]);
        // `credit` refuses a higher price.
        everything(&mut it, Some(true));
        for (units, price, discount) in [("12395", "0.271", "0"), ("7", "1.0050505", "33.33")] {
            let it = invoice(&[(units, price, discount, "23")]);
            let most = price_of(price, discount).unwrap();
            let units = decimal(units);
            for less in 1..200 {
                let value = units * most - Decimal::new(less, 5);
                let part = Part {
                    line_number: 1,
                    units,
                    value,
                    price: None,
                    most,
                    units_returned: Some(true),
                };
                for places in 2..=MOST_PLACES {
                    let Some(parts) = part.split(places) else {
                        continue;
                    };
                    let all = parts.iter().map(|it| it.units).sum::<Decimal>();
                    assert_eq!(all, units);
                    let net = parts
                        .iter()
                        .map(|it| it.net(places).unwrap())
                        .sum::<Decimal>();
                    assert!(
                        net <= value && value - net < Decimal::new(1, MOST_PLACES),
                        "{parts:?}"
                    );
                    for it in &parts {
                        assert!(it.price(places).unwrap().net().unwrap() <= most, "{it:?}");
                    }
                }
            }
            drop(it);
        }
    }

    /// A document has room for 2000 lines, and each of these has a price that never ends.
    #[test]
    fn only_what_is_needed_is_split() {
        let note = |first: Sold, last: Sold| {
            let mut sold = vec![("3", "1", "0", "0"); 1200];
            sold[0] = first;
            sold.push(last);
            let mut it = invoice(&sold);
            issue(
                &mut it,
                (1..=1200).map(|line| less(line, "1", "0.1")).collect(),
            );
            let lines = it.everything(Some(true)).unwrap().len();
            (lines, everything(&mut it, Some(true)))
        };
        // The first line loses more than all the others together: up to 0.009, with ten decimal places.
        let (lines, stays) = note(("90000000", "1", "0", "0"), ("1", "0.005001", "0", "0"));
        assert!((1202..1206).contains(&lines), "{lines}");
        assert_eq!(stays, Decimal::ZERO);
        // Here each price misses so little that all of them together are still nothing.
        let (lines, stays) = note(("3", "1", "0", "0"), ("1", "0.005", "0", "0"));
        assert_eq!((lines, stays), (1201, Decimal::ZERO));
        // And here all of them would have to be split, and then nobody could issue it.
        let sold = vec![("900000", "1", "0", "0"); 1000];
        let mut it = invoice(&sold);
        issue(
            &mut it,
            (1..=1000).map(|line| less(line, "1", "0.1")).collect(),
        );
        assert_eq!(it.everything(Some(true)).unwrap().len(), 1000);
        let stays = everything(&mut it, Some(true));
        assert!(!stays.is_zero() && stays < decimal("0.1"), "{stays}");
        // Another one takes them.
        assert!(!it.is_credited());
        assert_eq!(everything(&mut it, Some(true)), Decimal::ZERO);
    }

    /// With more places it can't be calculated, but with fewer it can.
    #[test]
    fn a_price_with_too_many_digits_is_no_reason_to_give_up() {
        let mut it = invoice(&[("2.3333333333333335", "350", "0", "23")]);
        issue(&mut it, vec![less(1, "0.3", "20")]);
        assert!(it.everything(Some(true)).is_some());
        everything(&mut it, Some(true));
    }

    /// Without value, only the units count, as in the database.
    #[test]
    fn an_invoice_worth_nothing_is_not_credited_yet() {
        let gives = |it: &Correctable, units_returned| {
            let all = NoteCorrection::Everything { units_returned };
            let draft = note(all).as_draft(Some("NC"), Some(it));
            let problem = |all: Vec<FieldProblem>| (all[0].code.code(), all[0].field.unwrap());
            draft.map(|it| it.lines.len()).map_err(problem)
        };
        for sold in [
            ("1", "10", "100", "23"),
            ("2", "0", "0", "0"),
            ("1", "0.004", "0", "23"),
        ] {
            let mut it = invoice(&[sold]);
            assert!(!it.is_credited(), "{sold:?}");
            assert_eq!(gives(&it, Some(true)), Ok(1));
            everything(&mut it, Some(true));
            assert!(it.is_credited(), "{sold:?}");
            let credited = Err(("already_credited", "corrects.invoice_id"));
            assert_eq!(gives(&it, Some(true)), credited);
        }
        // Nobody can take the price of what was free.
        let it = invoice(&[("1", "10", "100", "23")]);
        assert_eq!(gives(&it, Some(false)), Err(("changes_nothing", "lines")));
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

    /// Ten units at 0.10004, each 0.10 cheaper. The total is over, but the units are still out, and worth something.
    #[test]
    fn units_can_come_back_after_the_total_is_over() {
        let mut it = invoice(&[("10", "0.10004", "0", "23")]);
        it.so_far.gross = Decimal::ZERO;
        assert!(!it.is_credited());
        it.lines[0].returned_quantity = "10".into();
        assert!(it.is_credited());
    }

    /// Whatever came before, it leaves nothing. What was chosen comes back as it was.
    #[test]
    fn everything_always_leaves_nothing() {
        let mut dice = Dice(7);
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
                let is_nothing = draft.lines[0].units_returned == Some(false)
                    && decimal(draft.lines[0].unit_price.as_ref().unwrap()).is_zero();
                if is_nothing {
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
            assert_eq!(all, it.everything(Some(true)).unwrap());
            // With several rates, the bases can end a little away.
            let several = sold.iter().any(|line| line.3 != sold[0].3);
            let most = if several {
                Decimal::new(5, 3)
            } else {
                Decimal::ZERO
            };
            assert!(everything(&mut it, Some(true)) <= most, "{sold:?}");
            assert!(it.is_credited(), "{sold:?}");
        }
    }

    /// Forty lines with almost as many digits as the engine takes, and notes over some of their units. What is left
    /// has more digits than any of them.
    #[test]
    fn whatever_was_issued_can_be_credited() {
        let mut dice = Dice(11);
        let mut amount = |most: u64| {
            let whole = [9, 99, 9999][usize::try_from(dice.below(3)).unwrap()];
            let whole = dice.below(whole);
            let digits = (0..dice.below(most + 1)).map(|_| dice.below(10).to_string());
            format!("{whole}.{}1", digits.collect::<String>())
        };
        let mut credited = 0;
        while credited < 200 {
            let sold = (0..40).map(|place| {
                let discount = ["0", "0", "10", "33.33"][place % 4];
                let (units, price) = (amount(11).leak(), amount(9).leak());
                (&*units, &*price, discount, "23")
            });
            let sold: Vec<Sold> = sold.collect();
            let line = |(units, price, discount, percent): &Sold| Line {
                quantity: decimal(units),
                unit_price: decimal(price),
                discount_percent: decimal(discount),
                tax_region: TaxRegion::MAINLAND,
                vat_category: VatCategory::Normal,
                vat_percent: decimal(percent),
            };
            let lines: Vec<_> = sold.iter().map(line).collect();
            // This one is never issued.
            if totals(&lines).is_err() {
                continue;
            }
            let mut it = invoice(&sold);
            for (first, places) in [(1, 12), (2, 5), (3, 9)] {
                let third = |number: u16| {
                    let left = it.line(number).unwrap().amounts().unwrap().units_left;
                    down(left / Decimal::from(3), places)
                };
                // Whoever writes units with too many digits hears about it at once.
                let fits = |number: u16, units: Decimal| {
                    let (_, price, discount, percent) = sold[usize::from(number) - 1];
                    let units = units.to_string().leak();
                    line_net(&line(&(units, price, discount, percent))).is_ok()
                };
                let numbers = (first..=40)
                    .step_by(4)
                    .map(|number| (number, third(number)));
                let lines =
                    numbers.filter(|(number, units)| !units.is_zero() && fits(*number, *units));
                let lines = lines.map(|(number, units)| match number % 8 {
                    3 => less(number, &units.to_string(), "0.0000000001"),
                    _ => back(number, &units.to_string()),
                });
                let lines = lines.collect();
                issue(&mut it, lines);
            }
            assert_eq!(everything(&mut it, Some(true)), Decimal::ZERO, "{sold:?}");
            credited += 1;
        }
    }

    /// The value of the units that are left has more digits than there are. The line isn't over because of that, and
    /// what is left of it can still be credited.
    #[test]
    fn a_line_that_does_not_fit_still_has_something() {
        let returned = |units: &str, value: &str| {
            let unit_value = Some(value.into());
            part(1, NoteChange::Returned { unit_value }, units)
        };
        let short = [
            ("2.033333333", "45278.656639317"),
            ("2.0333333333333333", "15092.886"),
        ];
        let long = [
            ("0.87143", "45278.656639317"),
            ("2.033333333", "15092.886"),
            ("0.87143", "45278.656639317"),
            ("2.0333333333333333", "15092.88555"),
        ];
        for (notes, left) in [
            (&short[..], ["153444.3354816487", "19947.7636126143"]),
            (&long, ["135907.7105094646", "17668.0023662304"]),
        ] {
            let mut it = invoice(&[("6.1", "67917.951", "33.3333", "13")]);
            for (units, value) in notes {
                issue(&mut it, vec![returned(units, value)]);
            }
            assert_eq!([&*it.left[0].base, &*it.left[0].vat], left);
            assert!(!it.is_credited());
            let line = &it.lines[0];
            assert!(line.units_left().is_some() && line.value_left().is_some());
            assert_eq!(everything(&mut it, Some(true)), Decimal::ZERO);
            assert!(it.is_credited());
        }
    }

    /// The engine takes these lines, so what is left of them always has a value. By multiplying in the usual order they
    /// need one more digit than there are, and it's a zero.
    #[test]
    fn whatever_the_engine_takes_can_be_read_in_a_note() {
        for sold in [
            ("0.3965965263879742", "0.3471464715", "87.5", "0"),
            ("0.777710834596", "0.300948153978935", "87.5", "0"),
            ("360.7695914360898", "0.6926452845", "33.33", "0"),
            ("0.48482557607216", "0.113064986755", "87.5", "0"),
        ] {
            let mut it = invoice(&[sold]);
            assert!(it.lines[0].value_left().is_some(), "{sold:?}");
            assert!(!it.is_credited(), "{sold:?}");
            assert_eq!(everything(&mut it, Some(true)), Decimal::ZERO);
            assert!(it.is_credited(), "{sold:?}");
        }
    }

    /// With so many units, each price only has room for a few decimal places. Something stays, but the note is issued,
    /// and the next one takes them.
    #[test]
    fn a_long_line_with_long_units_takes_two_notes() {
        let mut it = invoice(&[("3001.1", "67917.951", "33.3333", "13")]);
        let unit_value = Some("15092.88".into());
        let change = NoteChange::Returned { unit_value };
        issue(&mut it, vec![part(1, change, "1000.0333333333333333")]);
        let first = everything(&mut it, Some(true));
        assert!(
            !first.is_zero() && first < Decimal::TEN && !it.is_credited(),
            "{first}"
        );
        assert_eq!(everything(&mut it, Some(true)), Decimal::ZERO);
        assert!(it.is_credited());
    }

    /// Without amounts there is nothing to say, so nobody can say that it's over.
    #[test]
    fn a_line_without_amounts_is_not_over() {
        let mut it = invoice(&[("1", "10", "0", "23"), ("1", "10", "0", "23")]);
        issue(&mut it, vec![back(1, "1")]);
        it.lines[1].quantity = "?".into();
        assert!(!it.is_credited());
        it.net = "0".into();
        assert!(!it.is_credited());
    }

    /// The units come back with sixteen decimal places, as a third or a ninth of what was left.
    #[test]
    fn units_that_never_end_do_not_lock_an_invoice() {
        let mut dice = Dice(3);
        let mut long = 0;
        for _ in 0..3000 {
            let price = Decimal::new(i64::try_from(1 + dice.below(99_999_999_999)).unwrap(), 6);
            let units = Decimal::new(i64::try_from(11 + dice.below(990)).unwrap(), 1);
            let discount = ["0", "33.3333", "12.5"][usize::try_from(dice.below(3)).unwrap()];
            let text = |value: Decimal| &*value.to_string().leak();
            let mut it = invoice(&[(text(units), text(price), discount, "23")]);
            for _ in 0..=dice.below(3) {
                let left = it.lines[0].amounts().unwrap().units_left;
                let parts = Decimal::from([3, 9, 7][usize::try_from(dice.below(3)).unwrap()]);
                let units = down(left / parts, 16);
                // Less than what each one was worth, or the engine would have nowhere to put its digits.
                let value = down(price / Decimal::from(4), 2);
                let whole = Some(value.to_string());
                let change = NoteChange::Returned { unit_value: whole };
                if !value.is_zero() {
                    issue(&mut it, vec![part(1, change, &units.to_string())]);
                }
            }
            let now = it.lines[0].amounts().unwrap();
            long += u32::from(exact(now.units_left, now.price).is_none());
            assert!(!it.is_credited(), "{it:?}");
            // What the digits of the first one leave goes in the next one.
            for _ in 0..3 {
                if !it.is_credited() {
                    everything(&mut it, Some(true));
                }
            }
            assert!(it.is_credited(), "{it:?}");
            assert!(it.left.iter().all(|it| decimal(&it.base).is_zero()));
        }
        assert!(long > 300, "{long}");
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
        let vat = |lines| NoteCorrection::Vat {
            lines,
            price_without_vat: true,
        };
        let line = NoteVatLine {
            line_number: 2,
            vat_category: None,
            vat_percent: None,
            exemption_code: None,
            description: None,
            tax_point_date: None,
        };
        let found = wrong("NC", vat(vec![line]), Some(&it));
        assert_eq!(found, [("not_found", Some(1), "corrects_line")]);
        // The draft couldn't say that it was this.
        let found = wrong("NC", vat(Vec::new()), Some(&it));
        assert_eq!(found, [("required", None, "lines")]);
        let mut gone = it.clone();
        credit(&mut gone, &it.everything(Some(true)).unwrap());
        let found = wrong("NC", all, Some(&gone));
        assert_eq!(found, [("already_credited", None, "corrects.invoice_id")]);
    }
}
