// SPDX-License-Identifier: Apache-2.0
use crate::{TaxRegion, VatCategory};
use rust_decimal::{Decimal, RoundingStrategy};
use std::collections::BTreeMap;
use std::fmt;

/// 1/100, to turn a percentage into a factor.
const PERCENT: Decimal = Decimal::from_parts(1, 0, 0, false, 2);

/// One line of a document. The unit price doesn't include VAT.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub quantity: Decimal,
    pub unit_price: Decimal,
    pub discount_percent: Decimal,
    pub tax_region: TaxRegion,
    pub vat_category: VatCategory,
    /// Zero if the category isn't taxed, more than zero if it is.
    pub vat_percent: Decimal,
}

/// The VAT of a line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LineTax {
    pub tax_region: TaxRegion,
    pub vat_category: VatCategory,
    /// Zero if the category isn't taxed, more than zero if it is.
    pub vat_percent: Decimal,
}

/// A line of a credit or debit note that corrects only the VAT of a sale, because its rate was
/// wrong. The sale itself doesn't change, so the line has no amount.
///
/// Law: Ofício-Circulado n.º 25131/2026, points 23 and 25.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VatOnlyLine {
    /// How many of the units in the invoice had the wrong rate.
    pub quantity: Decimal,
    /// What they had before this correction.
    pub charged: LineTax,
    /// What they should have.
    pub due: LineTax,
    /// The VAT that this note corrects in the line, in whole cents. The invoice rounds the VAT of
    /// each rate, not of each line, so whoever calls this has to share the cents between the lines
    /// that go to the same rate. In a cheap line it can be zero, but not in all of them, and it's
    /// never negative, because documents and SAF-T have no negative values.
    pub vat: Decimal,
}

impl VatOnlyLine {
    /// The rate the difference goes under, in the summary, in the QR code and in SAF-T.
    ///
    /// The AT asks for the rate that should have been charged (frequently asked question 2958).
    /// If there is none, because the sale was exempt or not subject, no base times 0% gives the
    /// VAT to return. Then it's the rate that was charged, whose base is the one of the sale. No
    /// official text has this case (docs/duvidas-at.md, 7.8). To change it, change only this.
    pub fn filed_under(&self) -> LineTax {
        if self.due.vat_category.is_taxed() {
            self.due
        } else {
            self.charged
        }
    }
}

/// Any line a document can have.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnyLine<'a> {
    Sale(&'a Line),
    VatOnly(&'a VatOnlyLine),
}

impl<'a> From<&'a Line> for AnyLine<'a> {
    fn from(line: &'a Line) -> Self {
        Self::Sale(line)
    }
}

impl<'a> From<&'a VatOnlyLine> for AnyLine<'a> {
    fn from(line: &'a VatOnlyLine) -> Self {
        Self::VatOnly(line)
    }
}

impl AnyLine<'_> {
    pub(crate) fn tax(&self) -> LineTax {
        match self {
            Self::Sale(line) => LineTax {
                tax_region: line.tax_region,
                vat_category: line.vat_category,
                vat_percent: line.vat_percent,
            },
            Self::VatOnly(line) => line.filed_under(),
        }
    }
}

/// What a document charges in one region at one VAT rate, rounded to cents.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaxSummary {
    pub tax_region: TaxRegion,
    pub vat_category: VatCategory,
    pub vat_percent: Decimal,
    pub base: Decimal,
    pub vat: Decimal,
}

/// The totals of a document, rounded to cents. `taxes` is in order of region, category and rate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Totals {
    pub taxes: Vec<TaxSummary>,
    pub net: Decimal,
    pub vat: Decimal,
    pub gross: Decimal,
}

/// What the credit notes before this one took from an invoice at one rate, and what they left.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Credited {
    pub tax: LineTax,
    /// What the lines of those notes add up to, without VAT and not rounded.
    pub net: Decimal,
    /// What those notes charged back, in cents.
    pub base: Decimal,
    pub vat: Decimal,
    /// What is left in the lines of the invoice, not rounded.
    pub net_left: Decimal,
    /// What is left of the totals of the invoice, in cents.
    pub base_left: Decimal,
    pub vat_left: Decimal,
}

/// A ten-thousandth of a cent. Some prices never end, such as a third, so a note for everything that is left can
/// miss this much of it.
const NOTHING: Decimal = Decimal::from_parts(1, 0, 0, false, 6);

/// How many decimal places these sums keep, one hundred-millionth of a cent.
const PLACES: u32 = 10;

/// What a line of a credit note counts for in the sums. Notes that credit the same lines in different ways can add up
/// to more digits than a `Decimal` has, and then nobody could credit the rest.
pub fn shortened(net: Decimal) -> Decimal {
    net.round_dp_with_strategy(PLACES, RoundingStrategy::MidpointAwayFromZero)
}

impl Credited {
    /// The base and the VAT of a note that credits `net` more at this rate.
    ///
    /// Together with the notes before it, they are what one note for all of it would have. So the cents that
    /// those notes rounded away come back here, and a note for everything leaves nothing. If this was done
    /// after a note in the middle was cancelled, it could be below zero, which no document can have. Then
    /// it's zero, and the next note takes the rest.
    ///
    /// The AT does it in the receipts of an invoice in the cash VAT scheme (frequently asked question 2797).
    /// Doing the same with credit notes is our reading (docs/duvidas-at.md, 7.1). `check_correction`, in the
    /// database, checks that each note has these amounts.
    pub fn settle(&self, net: Decimal) -> Result<(Decimal, Decimal), TotalsError> {
        let net = shortened(net);
        if add(shortened(self.net_left), -net)? < NOTHING {
            return Ok((self.base_left, self.vat_left));
        }
        let all = add(shortened(self.net), net)?;
        let vat = percent_of(all, self.tax.vat_percent)?;
        let part = |all, before, left: Decimal| {
            let part = add(to_cents(all), -before)?;
            // `max` would keep the sign of a negative zero.
            let is_something = part > Decimal::ZERO;
            Ok(to_cents(if is_something {
                part.min(left)
            } else {
                Decimal::ZERO
            }))
        };
        Ok((
            part(all, self.base, self.base_left)?,
            part(vat, self.vat, self.vat_left)?,
        ))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TotalsError {
    NegativeValue,
    DiscountOutOfRange,
    VatOutOfRange,
    /// A taxed line with a zero rate, or an exempt one with a rate.
    VatDoesNotMatchCategory,
    /// A line that corrects only the VAT, between two equal rates.
    SameVatRate,
    /// A line that corrects only the VAT, between rates of two regions or countries.
    DifferentRegions,
    /// A line that corrects only the VAT and has no units, or whose VAT is negative or has fractions
    /// of a cent. Also when all the lines like that add up to zero, in the whole note or in one
    /// of the invoices it corrects.
    InvalidVatCorrection,
    /// The exact result has more digits than a `Decimal` can hold.
    TooPrecise,
}

impl fmt::Display for TotalsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NegativeValue => "quantity and unit price can't be negative",
            Self::DiscountOutOfRange => "the discount must be between 0 and 100%",
            Self::VatOutOfRange => "the VAT rate must be between 0 and 100%",
            Self::VatDoesNotMatchCategory => {
                "exempt and not subject lines have a zero VAT rate, and the others don't"
            }
            Self::SameVatRate => "there is no VAT to correct between two equal rates",
            Self::DifferentRegions => {
                "a note with only VAT can't move the tax to another region or country"
            }
            Self::InvalidVatCorrection => {
                "a VAT correction needs a quantity, and at least one cent in total, without \
                 fractions of a cent"
            }
            Self::TooPrecise => "the values have too many digits to be calculated exactly",
        })
    }
}

impl std::error::Error for TotalsError {}

/// Adds up the lines of a document.
///
/// Law: Despacho n.º 8632/2014, unless it says otherwise.
/// - 3.2.3: calculations use more than two decimal places. Nothing is rounded until each
///   group of lines with the same region, category and rate has been added up, and VAT is worked
///   out on the unrounded base.
/// - 2.6.7: the total with taxes is rounded to two decimal places.
/// - 3.2.8: discounts are between 0 and 100%.
/// - 2.2.6: documents don't print negative values. The exceptions it allows (cancelling an entry
///   in the same document, and estimates in continuous services) aren't supported yet.
/// - Portaria n.º 302/2016, annex I, 4.1.4.19.15.4: the rate is zero if the line is exempt or not
///   subject to VAT.
///
/// Open questions. The law doesn't answer them, and the AT demo file gives the same totals
/// either way:
/// - What to do with half a cent. We round it up, once. An AT FAQ from 2010 (Q41) also rounds it
///   up, but digit by digit, so 10.1446 becomes 10.15 instead of 10.14. We only found that FAQ on
///   a third-party site.
/// - Whether to round each group or only the document. We round each group, so that the summary in
///   the QR code and in SAF-T adds up to the totals. The total can differ by a cent from rounding
///   once, even without VAT: 0.335 exempt and 0.335 not subject add up to 0.68.
///
/// The lines that correct only the VAT add it to the group of [`VatOnlyLine::filed_under`], and
/// nothing to its base (Portaria n.º 302/2016, annex I, 4.1.4.19.8).
pub fn totals<'a, L: Into<AnyLine<'a>>>(
    lines: impl IntoIterator<Item = L>,
) -> Result<Totals, TotalsError> {
    credit_note_totals(lines, &[])
}

/// The same for a credit note, which takes the cents that the ones before it rounded away. See
/// [`Credited::settle`]. The rates that aren't in `before` are rounded as in any other document, and so are
/// the lines that correct only the VAT.
pub fn credit_note_totals<'a, L: Into<AnyLine<'a>>>(
    lines: impl IntoIterator<Item = L>,
    before: &[Credited],
) -> Result<Totals, TotalsError> {
    /// What the lines of a group add up to: the base, if one of them has it, and the VAT that comes without
    /// one.
    type Sums = (Option<Decimal>, Decimal);
    let mut groups = BTreeMap::<(TaxRegion, VatCategory, Decimal), Sums>::new();
    let lines: Vec<AnyLine<'a>> = lines.into_iter().map(Into::into).collect();
    for line in &lines {
        let (net, corrected) = match *line {
            AnyLine::Sale(line) => (Some(line_amounts(line)?.net), Decimal::ZERO),
            AnyLine::VatOnly(line) => {
                unit_tax_base(line)?;
                // Without the sign of a negative zero.
                (None, line.vat.normalize())
            }
        };
        let tax = line.tax();
        let percent = tax.vat_percent.normalize();
        let settles = before.iter().any(|it| it.tax == tax);
        let net = net.map(|net| if settles { shortened(net) } else { net });
        let sums = groups
            .entry((tax.tax_region, tax.vat_category, percent))
            .or_default();
        if let Some(net) = net {
            sums.0 = Some(add(sums.0.unwrap_or_default(), net)?);
        }
        sums.1 = add(sums.1, corrected)?;
    }

    // None of the corrections is negative, so one is enough.
    let mut corrections = lines.iter().filter_map(|line| match line {
        AnyLine::Sale(_) => None,
        AnyLine::VatOnly(line) => Some(line.vat),
    });
    if corrections
        .next()
        .is_some_and(|first| first.is_zero() && corrections.all(|it| it.is_zero()))
    {
        return Err(TotalsError::InvalidVatCorrection);
    }

    let mut taxes = Vec::with_capacity(groups.len());
    let (mut net, mut vat) = (Decimal::ZERO, Decimal::ZERO);
    for ((tax_region, vat_category, vat_percent), (base, corrected)) in groups {
        let has_sales = base.is_some();
        let base = base.unwrap_or_default();
        let tax = LineTax {
            tax_region,
            vat_category,
            vat_percent,
        };
        let before = before.iter().find(|it| has_sales && it.tax == tax);
        let (base, charged) = match before {
            Some(before) => before.settle(base)?,
            None => (to_cents(base), to_cents(percent_of(base, vat_percent)?)),
        };
        let tax = TaxSummary {
            tax_region,
            vat_category,
            vat_percent,
            base,
            vat: to_cents(add(charged, corrected)?),
        };
        net = add(net, tax.base)?;
        vat = add(vat, tax.vat)?;
        taxes.push(tax);
    }

    Ok(Totals {
        taxes,
        net: to_cents(net),
        vat: to_cents(vat),
        gross: to_cents(add(net, vat)?),
    })
}

/// What a line costs without VAT, not rounded: exactly what [`totals`] adds up. It doesn't work out the VAT of
/// the line, which can need more digits than there are even if the one of the whole document doesn't.
pub fn line_net(line: &Line) -> Result<Decimal, TotalsError> {
    Ok(line_amounts(line)?.net)
}

/// The amounts of a line without VAT, not rounded. SAF-T needs all three, so a line that can't
/// give one of them exactly can't be issued either.
pub(crate) struct LineAmounts {
    pub net: Decimal,
    /// The unit price after the discount.
    pub unit_price: Decimal,
    /// What the discount takes from the whole line.
    pub discount: Decimal,
}

pub(crate) fn line_amounts(line: &Line) -> Result<LineAmounts, TotalsError> {
    if line.quantity < Decimal::ZERO || line.unit_price < Decimal::ZERO {
        return Err(TotalsError::NegativeValue);
    }
    if !is_percentage(line.discount_percent) {
        return Err(TotalsError::DiscountOutOfRange);
    }
    check_rate(line.vat_category, line.vat_percent)?;
    let paid = Decimal::ONE_HUNDRED - line.discount_percent;
    let full = multiply(line.quantity, line.unit_price)?;
    Ok(LineAmounts {
        net: percent_of(full, paid)?,
        unit_price: percent_of(line.unit_price, paid)?,
        discount: percent_of(full, line.discount_percent)?,
    })
}

/// The base that gives the VAT of the line: `vat / (quantity x rate)`. `TaxBase` in SAF-T.
///
/// The formula is in the frequently asked question 2958 of the AT. It isn't the base of the sale:
/// 1000 euros charged at 23% instead of 6% give 170 euros of VAT and a base of 2833.33... SAF-T
/// doesn't limit the decimal places (frequently asked question 2797). We write as few as it takes
/// to get the VAT back with an error under a millionth of a cent, so that adding up many lines
/// never moves a cent.
pub(crate) fn unit_tax_base(line: &VatOnlyLine) -> Result<Decimal, TotalsError> {
    /// 10^-8 euros.
    const LARGEST_ERROR: Decimal = Decimal::from_parts(1, 0, 0, false, 8);
    for tax in [line.charged, line.due] {
        check_rate(tax.vat_category, tax.vat_percent)?;
    }
    // No official text says how to correct the region (docs/duvidas-at.md, 7.9). A note with only
    // the difference would leave the whole tax in the wrong one. If one of them has no VAT, the
    // note has all the tax, and goes where it was charged or where it's due.
    let both_taxed = line.charged.vat_category.is_taxed() && line.due.vat_category.is_taxed();
    if both_taxed && line.charged.tax_region != line.due.tax_region {
        return Err(TotalsError::DifferentRegions);
    }
    if line.charged.vat_percent == line.due.vat_percent {
        return Err(TotalsError::SameVatRate);
    }
    if line.quantity <= Decimal::ZERO
        || line.vat < Decimal::ZERO
        || line.vat.normalize().scale() > 2
    {
        return Err(TotalsError::InvalidVatCorrection);
    }
    let factor = percent_of(line.quantity, line.filed_under().vat_percent)?;
    let base = line
        .vat
        .checked_div(factor)
        .ok_or(TotalsError::TooPrecise)?;
    (2..=Decimal::MAX_SCALE)
        .map(|places| base.round_dp_with_strategy(places, RoundingStrategy::MidpointAwayFromZero))
        .find(|base| {
            let vat = base.checked_mul(factor);
            vat.is_some_and(|vat| (vat - line.vat).abs() < LARGEST_ERROR)
        })
        .ok_or(TotalsError::TooPrecise)
}

fn is_percentage(value: Decimal) -> bool {
    (Decimal::ZERO..=Decimal::ONE_HUNDRED).contains(&value)
}

fn check_rate(category: VatCategory, percent: Decimal) -> Result<(), TotalsError> {
    if !is_percentage(percent) {
        return Err(TotalsError::VatOutOfRange);
    }
    if category.is_taxed() == percent.is_zero() {
        return Err(TotalsError::VatDoesNotMatchCategory);
    }
    Ok(())
}

/// Both orders are exact, but each one fits where the other doesn't. The first one keeps the size of an amount
/// without a discount. The second one can lose a zero at the end before it needs the last two decimal places.
///
/// What one version issued, all the next ones have to work out again: SAF-T has the amounts of the lines, and an
/// invoice that no longer fits would leave its company without a file. So this can take more, and never less.
fn percent_of(value: Decimal, percent: Decimal) -> Result<Decimal, TotalsError> {
    multiply(percent, PERCENT)
        .and_then(|factor| multiply(value, factor))
        .or_else(|_| multiply(multiply(value, percent)?, PERCENT))
}

/// Rounds as in the totals of a document. Only for what shows: nothing else is rounded before adding up.
pub fn to_cents(value: Decimal) -> Decimal {
    let mut cents = value.round_dp_with_strategy(2, RoundingStrategy::MidpointAwayFromZero);
    cents.rescale(2);
    cents
}

/// Multiplies without losing digits. `Decimal` rounds silently when the result doesn't fit, and
/// the only sign of it is a scale smaller than the sum of the two.
fn multiply(a: Decimal, b: Decimal) -> Result<Decimal, TotalsError> {
    let (a, b) = (a.normalize(), b.normalize());
    let product = a.checked_mul(b).ok_or(TotalsError::TooPrecise)?;
    if product.scale() == a.scale() + b.scale() || a.is_zero() || b.is_zero() {
        Ok(product)
    } else {
        Err(TotalsError::TooPrecise)
    }
}

/// Adds two non-negative values without losing digits, for the same reason as [`multiply`].
fn add(a: Decimal, b: Decimal) -> Result<Decimal, TotalsError> {
    let sum = a.checked_add(b).ok_or(TotalsError::TooPrecise)?;
    if sum.checked_sub(a) == Some(b) && sum.checked_sub(b) == Some(a) {
        Ok(sum)
    } else {
        Err(TotalsError::TooPrecise)
    }
}
