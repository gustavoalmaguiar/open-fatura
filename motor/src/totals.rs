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
    /// The VAT that this note corrects in the line, with up to ten decimal places. In a cheap line it can be
    /// zero, but not in all of them, and it's never negative, because documents and SAF-T have no negative
    /// values.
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

/// What a document charges in one region at one VAT rate, with up to ten decimal places.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaxSummary {
    pub tax_region: TaxRegion,
    pub vat_category: VatCategory,
    pub vat_percent: Decimal,
    pub base: Decimal,
    pub vat: Decimal,
}

/// The totals of a document. Only `gross` is rounded to cents, once, and the others have up to ten decimal places
/// (Despacho n.º 8632/2014, 2.6.7 and 3.2.3). `taxes` is in order of region, category and rate.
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
    /// What those notes charged back.
    pub base: Decimal,
    pub vat: Decimal,
    /// What is left in the lines of the invoice, not rounded.
    pub net_left: Decimal,
    /// What is left of the totals of the invoice.
    pub base_left: Decimal,
    pub vat_left: Decimal,
}

/// A tenth of a cent. Some prices never end, such as a third, and a quantity can have so many digits that the price
/// has room for few. So a note for everything that is left can miss this much of it.
const NOTHING: Decimal = Decimal::from_parts(1, 0, 0, false, 3);

/// How many decimal places these sums keep, one hundred-millionth of a cent.
const PLACES: u32 = 10;

/// What an amount counts for in the sums. Notes that credit the same lines in different ways can add up to more digits
/// than a `Decimal` has, and then nobody could credit the rest.
pub fn shortened(net: Decimal) -> Decimal {
    net.round_dp_with_strategy(PLACES, RoundingStrategy::MidpointAwayFromZero)
}

impl Credited {
    /// Whether a note that credits `net` more leaves nothing at this rate.
    pub fn ends_with(&self, net: Decimal) -> Result<bool, TotalsError> {
        Ok(add(shortened(self.net_left), -shortened(net))? < NOTHING)
    }

    /// The base and the VAT of a note that credits `net` more at this rate, before [`settle`].
    ///
    /// Together with the notes before it, they are what one note for all of it would have, and a note for
    /// everything takes what is left. If this was done after a note in the middle was cancelled, it could be below
    /// zero, which no document can have. Then it's zero, and the next note takes the rest.
    pub fn part(&self, net: Decimal) -> Result<(Decimal, Decimal), TotalsError> {
        if self.ends_with(net)? {
            // The notes before can have taken a little more than the base.
            return Ok((self.base_left.max(Decimal::ZERO), self.vat_left));
        }
        let all = add(shortened(self.net), shortened(net))?;
        let vat = percent_of(all, self.tax.vat_percent)?;
        let part = |all, before: Decimal, left: Decimal| {
            Ok(add(shortened(all), -before)?.min(left).max(Decimal::ZERO))
        };
        Ok((
            part(all, self.base, self.base_left)?,
            part(vat, self.vat, self.vat_left)?,
        ))
    }
}

/// What the credit notes before this one left of an invoice.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Left {
    /// All the rates of the invoice, even the ones that this note doesn't have.
    pub taxes: Vec<Credited>,
    /// What is left of its total, in cents.
    pub gross: Decimal,
}

/// Half a cent, a cent, and the smallest amount there is here.
const HALF: Decimal = Decimal::from_parts(5, 0, 0, false, 3);
const CENT: Decimal = Decimal::from_parts(1, 0, 0, false, 2);
const SMALLEST: Decimal = Decimal::from_parts(1, 0, 0, false, PLACES);

/// `part * share / whole`, cut to ten decimal places. The database does the same with whole numbers, and the product can
/// have more digits than a `Decimal`. None of these is negative.
fn share_of(part: Decimal, share: Decimal, whole: Decimal) -> Result<Decimal, TotalsError> {
    let units = |value: Decimal| {
        let mut value = value;
        value.rescale(PLACES);
        value.mantissa()
    };
    let product = units(part).checked_mul(units(share));
    let cut = product.and_then(|it| it.checked_div(units(whole)));
    let cut = cut.ok_or(TotalsError::TooPrecise)?;
    Decimal::try_from_i128_with_scale(cut, PLACES).map_err(|_| TotalsError::TooPrecise)
}

fn add_all(mut amounts: impl Iterator<Item = Decimal>) -> Result<Decimal, TotalsError> {
    amounts.try_fold(Decimal::ZERO, add)
}

/// What an invoice has to have left of its total after a credit note. See [`settle`], which says why. `in_lines` and
/// `vat_left` are what it has before the note, `stays` is what the note leaves in the lines, and `vat` is the one of the
/// note. The database has a function with the same name, which has to give the same.
pub fn total_after(
    total_left: Decimal,
    in_lines: Decimal,
    stays: Decimal,
    vat_left: Decimal,
    vat: Decimal,
) -> Result<Decimal, TotalsError> {
    if stays < NOTHING {
        return Ok(Decimal::ZERO);
    }
    let apart = add(total_left, -add(in_lines, vat_left)?)?;
    let share = share_of((apart.abs() - HALF).max(Decimal::ZERO), stays, in_lines)?;
    let share = if apart > Decimal::ZERO { share } else { -share };
    let kept = add(add(stays, add(vat_left, -vat)?)?, share)?.max(Decimal::ZERO);
    // The VAT of this note has to fit in its total, which so can't be below zero either.
    let most = (add(total_left, HALF - vat)? * Decimal::ONE_HUNDRED).ceil() * CENT - CENT;
    Ok(to_cents(kept).min(most).max(Decimal::ZERO))
}

/// Makes the totals of the notes add up to the total of the invoice.
///
/// Each document rounds its own total, so three notes for a third of an invoice could give back a cent more or less
/// than it had. So the total of a note is what the invoice had left, less what it has to have after it: what stays in the
/// lines and its VAT, rounded. The base of the note moves by the least that gives that total. The VAT is always exact,
/// because it's what each side declares.
///
/// Once some notes are cancelled, or correct only the VAT, what is left of the total can be several cents away from what
/// is left in the lines. Beyond half a cent, each note takes its share of that, in proportion to what it gives back. The
/// last unit can be worth less than all those cents, and then nobody could credit it. Don't let the first note take it
/// all, which looks simpler: once it's cancelled too, the cents of each time would add up. This way they can't be more
/// than one for each time over the smallest note.
///
/// Below about a cent for each unit, or after correcting the VAT of the same line many times, that can still happen.
/// Then the note has no base, and only the VAT that its total has room for. It's the only case where the VAT of all the
/// notes isn't the one of the invoice, and every invoice can be credited until nothing is left in its lines.
///
/// The AT does something close in the receipts of an invoice in the cash VAT scheme (frequently asked question 2797).
/// Doing it with credit notes is our reading (docs/duvidas-at.md, 7.1).
fn settle(
    taxes: &mut [TaxSummary],
    nets: &[Option<Decimal>],
    still_open: &[bool],
    left: &Left,
) -> Result<(), TotalsError> {
    let in_lines = add_all(left.taxes.iter().map(|it| shortened(it.net_left)))?;
    let vat_left = add_all(left.taxes.iter().map(|it| it.vat_left))?;
    let stays = add_all(left.taxes.iter().map(|it| {
        let of_this = taxes.iter().zip(nets).find(|(tax, _)| it.is_at(tax));
        let net = of_this.and_then(|(_, net)| *net).unwrap_or_default();
        (shortened(it.net_left) - net).max(Decimal::ZERO)
    }))?;
    let vat = add_all(taxes.iter().map(|it| it.vat))?;
    let kept = total_after(left.gross, in_lines, stays, vat_left, vat)?;
    let gross = left.gross - kept;
    let last = gross + HALF - SMALLEST;
    let mut over = (vat - last).max(Decimal::ZERO);
    for tax in &mut *taxes {
        let cut = over.min(tax.vat);
        tax.vat -= cut;
        over -= cut;
    }
    let vat = vat.min(last);
    let base = add_all(taxes.iter().map(|it| it.base))?;
    let wanted = base
        .min(last - vat)
        .max(gross - HALF - vat)
        .max(Decimal::ZERO);

    let mut missing = wanted - base;
    let up = missing > Decimal::ZERO;
    let room = |tax: &TaxSummary| if up { left.room(tax) } else { tax.base };
    // First the rates that still have units, whose next note gives back what this one takes.
    let mut places: Vec<usize> = (0..taxes.len()).collect();
    places.sort_by_key(|place| (!still_open[*place], std::cmp::Reverse(room(&taxes[*place]))));
    for place in &places {
        let step = missing.abs().min(room(&taxes[*place]));
        let step = if up { step } else { -step };
        taxes[*place].base += step;
        missing -= step;
    }
    // When the invoice has no room, it's still better than a total that isn't its own.
    if let (true, Some(first)) = (up, places.first()) {
        taxes[*first].base += missing;
    }
    Ok(())
}

impl Left {
    /// How much more the base of a note could have at this rate.
    fn room(&self, tax: &TaxSummary) -> Decimal {
        let left = self.taxes.iter().find(|it| it.is_at(tax));
        left.map_or(Decimal::ZERO, |it| {
            (it.base_left - tax.base).max(Decimal::ZERO)
        })
    }
}

impl Credited {
    fn is_at(&self, tax: &TaxSummary) -> bool {
        self.tax
            == LineTax {
                tax_region: tax.tax_region,
                vat_category: tax.vat_category,
                vat_percent: tax.vat_percent,
            }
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
    /// A line that corrects only the VAT and has no units, or whose VAT is negative or has more than ten
    /// decimal places. Also when all the lines like that add up to zero, in the whole note or in one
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
                "a VAT correction needs a quantity, and some VAT to correct, with ten decimal places at most"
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
/// - How many decimal places the base and the VAT of each rate keep. The AT wants more than two in everything but the
///   total (docs/duvidas-at.md, 3.4), and doesn't say how many. We keep ten.
///
/// The lines that correct only the VAT add it to the group of [`VatOnlyLine::filed_under`], and
/// nothing to its base (Portaria n.º 302/2016, annex I, 4.1.4.19.8).
pub fn totals<'a, L: Into<AnyLine<'a>>>(
    lines: impl IntoIterator<Item = L>,
) -> Result<Totals, TotalsError> {
    add_up(lines, None, false)
}

/// The same for a credit note, whose total has to add up with the ones before it. See [`settle`]. The lines that
/// correct only the VAT are added up as in any other document.
pub fn credit_note_totals<'a, L: Into<AnyLine<'a>>>(
    lines: impl IntoIterator<Item = L>,
    left: &Left,
) -> Result<Totals, TotalsError> {
    add_up(lines, Some(left), true)
}

/// The VAT that a credit note should have taken and has no room for, in the total that is left. Almost always zero. See
/// [`settle`].
pub fn vat_left_out<'a, L: Into<AnyLine<'a>>>(
    lines: impl IntoIterator<Item = L>,
    left: &Left,
) -> Result<Decimal, TotalsError> {
    let lines: Vec<AnyLine<'a>> = lines.into_iter().map(Into::into).collect();
    if lines.iter().any(|it| matches!(it, AnyLine::VatOnly(_))) {
        return Ok(Decimal::ZERO);
    }
    let mut exact = Decimal::ZERO;
    for ((tax_region, vat_category, vat_percent), (base, _)) in groups(&lines, true)? {
        let tax = LineTax {
            tax_region,
            vat_category,
            vat_percent,
        };
        if let Some(before) = left.taxes.iter().find(|it| it.tax == tax) {
            exact = add(exact, before.part(base.unwrap_or_default())?.1)?;
        }
    }
    let totals = credit_note_totals(lines, left)?;
    Ok(add(exact, -totals.vat)?.max(Decimal::ZERO))
}

/// What a credit note would have if there was no other. Its lines can need more digits together than there are, and
/// then [`totals`] can't add them up.
pub fn credit_note_alone<'a, L: Into<AnyLine<'a>>>(
    lines: impl IntoIterator<Item = L>,
) -> Result<Totals, TotalsError> {
    add_up(lines, None, true)
}

/// What the lines of a credit note issued before the amounts had ten decimal places would have had by themselves. Each
/// rate was rounded to cents, from its exact sum. Its page still says how far it is from this, so this can't change.
pub fn older_credit_note_alone<'a, L: Into<AnyLine<'a>>>(
    lines: impl IntoIterator<Item = L>,
) -> Result<Totals, TotalsError> {
    let lines: Vec<AnyLine<'a>> = lines.into_iter().map(Into::into).collect();
    let round = |shortens: bool| {
        let mut taxes = Vec::new();
        for ((tax_region, vat_category, vat_percent), (base, corrected)) in
            groups(&lines, shortens)?
        {
            let base = base.unwrap_or_default();
            let vat = add(to_cents(percent_of(base, vat_percent)?), corrected)?;
            taxes.push(TaxSummary {
                tax_region,
                vat_category,
                vat_percent,
                base: to_cents(base),
                vat,
            });
        }
        let net = taxes
            .iter()
            .map(|it| it.base)
            .try_fold(Decimal::ZERO, add)?;
        let vat = taxes.iter().map(|it| it.vat).try_fold(Decimal::ZERO, add)?;
        Ok(Totals {
            taxes,
            net,
            vat,
            gross: add(net, vat)?,
        })
    };
    round(false).or_else(|_: TotalsError| round(true))
}

/// What the lines of a group add up to: the base, if one of them has it, and the VAT that comes without one.
type Sums = (Option<Decimal>, Decimal);

fn groups(
    lines: &[AnyLine<'_>],
    shortens: bool,
) -> Result<BTreeMap<(TaxRegion, VatCategory, Decimal), Sums>, TotalsError> {
    let mut groups = BTreeMap::<_, Sums>::new();
    for line in lines {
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
        let net = net.map(|net| if shortens { shortened(net) } else { net });
        let sums = groups
            .entry((tax.tax_region, tax.vat_category, percent))
            .or_default();
        if let Some(net) = net {
            sums.0 = Some(add(sums.0.unwrap_or_default(), net)?);
        }
        sums.1 = add(sums.1, corrected)?;
    }
    Ok(groups)
}

fn add_up<'a, L: Into<AnyLine<'a>>>(
    lines: impl IntoIterator<Item = L>,
    left: Option<&Left>,
    shortens: bool,
) -> Result<Totals, TotalsError> {
    let before = left.map_or(&[][..], |it| &it.taxes);
    let lines: Vec<AnyLine<'a>> = lines.into_iter().map(Into::into).collect();
    let groups = groups(&lines, shortens)?;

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
    let mut still_open = Vec::with_capacity(groups.len());
    let mut nets = Vec::with_capacity(groups.len());
    let mut settles = false;
    for ((tax_region, vat_category, vat_percent), (base, corrected)) in groups {
        let tax = LineTax {
            tax_region,
            vat_category,
            vat_percent,
        };
        let before = before.iter().find(|it| base.is_some() && it.tax == tax);
        nets.push(base.map(shortened));
        let base = base.unwrap_or_default();
        let (base, charged) = match before {
            Some(before) => {
                settles = true;
                still_open.push(!before.ends_with(base)?);
                before.part(base)?
            }
            None => {
                still_open.push(false);
                (shortened(base), shortened(percent_of(base, vat_percent)?))
            }
        };
        taxes.push(TaxSummary {
            tax_region,
            vat_category,
            vat_percent,
            base,
            vat: add(charged, corrected)?,
        });
    }
    if let (true, Some(left)) = (settles, left) {
        settle(&mut taxes, &nets, &still_open, left)?;
    }
    let (mut net, mut vat) = (Decimal::ZERO, Decimal::ZERO);
    for tax in &mut taxes {
        net = add(net, tax.base)?;
        vat = add(vat, tax.vat)?;
        (tax.base, tax.vat) = (as_money(tax.base), as_money(tax.vat));
    }
    Ok(Totals {
        taxes,
        net: as_money(net),
        vat: as_money(vat),
        gross: to_cents(add(net, vat)?),
    })
}

/// With two decimal places, or as many more as it needs.
fn as_money(value: Decimal) -> Decimal {
    let mut value = value.normalize();
    if value.scale() < 2 {
        value.rescale(2);
    }
    value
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
        || line.vat.normalize().scale() > PLACES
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
