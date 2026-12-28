// SPDX-License-Identifier: AGPL-3.0-or-later
//! What is allowed in a document, but may be a mistake.

use crate::draft::{Draft, DraftLine};
use crate::problem::{FieldProblem, ProblemCode};
use open_fatura_motor::{Decimal, TaxRegion, VatCategory, Warning, parse_decimal, vat_rate};

const TAXED: [VatCategory; 3] = [
    VatCategory::Reduced,
    VatCategory::Intermediate,
    VatCategory::Normal,
];
/// The ones whose rates we know.
const REGIONS: [TaxRegion; 3] = [TaxRegion::MAINLAND, TaxRegion::AZORES, TaxRegion::MADEIRA];

/// Someone has to confirm it before the document is issued or cancelled.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DocumentWarning {
    /// Despacho n.º 8632/2014, 3.4.2.
    FutureDate,
    /// Despacho n.º 8632/2014, 3.4.3.
    ClockBehind,
    /// Some line has a VAT rate that isn't the one we know for its region and dates (Código do IVA,
    /// article 18). Confirming it is our choice.
    UnusualVatRate,
}

impl DocumentWarning {
    /// The ones that are in a list, each one once. The others need no confirmation.
    pub(crate) fn among(problems: &[FieldProblem]) -> Vec<Self> {
        let mut found = Vec::new();
        for warning in problems.iter().filter_map(|it| Self::from_code(it.code)) {
            if !found.contains(&warning) {
                found.push(warning);
            }
        }
        found
    }

    pub(crate) fn from_code(code: ProblemCode) -> Option<Self> {
        match code {
            ProblemCode::FutureDate => Some(Self::FutureDate),
            ProblemCode::ClockBehind => Some(Self::ClockBehind),
            ProblemCode::UnusualVatRate => Some(Self::UnusualVatRate),
            _ => None,
        }
    }
}

impl From<Warning> for FieldProblem {
    fn from(warning: Warning) -> Self {
        match warning {
            Warning::FutureDate => Self::new(ProblemCode::FutureDate, "date"),
            Warning::ClockBehind => Self::anywhere(ProblemCode::ClockBehind),
        }
    }
}

/// The lines whose VAT rate isn't the one we know, in a document with this date. In a note, the rate comes from
/// the invoice, unless the note is there to correct it. Then someone wrote the new one, and it's the one of the
/// invoice that counts (Código do IVA, article 18(9)).
///
/// It's never a refusal: our list may be missing a regional budget, and that can't stop someone from
/// invoicing.
pub(crate) fn unusual_rates(draft: &Draft, date: &str) -> Vec<FieldProblem> {
    let invoice = draft.corrects.as_ref();
    let date = invoice.map_or(date, |it| it.date.as_str());
    let usual = |line: &DraftLine| {
        let is_written = invoice.is_none() || line.vat_correction.is_some();
        is_written.then(|| what_fits(line, date)).flatten()
    };
    (1..)
        .zip(&draft.lines)
        .filter_map(|(number, line)| {
            let (field, value) = usual(line)?;
            let problem = FieldProblem {
                value: Some(value),
                ..FieldProblem::new(ProblemCode::UnusualVatRate, field)
            };
            Some(problem.in_line(number))
        })
        .collect()
}

/// What the line may have wrong, if we know another rate for it: the field, and what would go there.
///
/// Often it's the rate that is right: someone wrote 13%, and left the kind of VAT as it was. So if the same
/// region has that rate for another kind, it's the kind. If not, and other regions have it for the same kind,
/// it's the region, which can be more than one. Only then is it the rate. A note never moves the tax to another
/// region (docs/duvidas-at.md, 7.9), so there it's never the region.
///
/// The law wants the one of the day in which the tax is due (Código do IVA, article 18(9)). It's the day of
/// the invoice or, if it's late, the last one in which it could be issued. What was paid before counts on the
/// day in which it was paid (article 8(1)). Nobody tells us which, so the one of the day in the line, which is
/// of the sale or of the payment (article 36(5)(f)), is also right. If we don't know one of the two, nobody can say
/// that it's wrong.
fn what_fits(line: &DraftLine, date: &str) -> Option<(&'static str, String)> {
    let region = TaxRegion::from_code(&line.tax_region)?;
    let category = VatCategory::from_code(line.vat_category.as_deref()?)?;
    let percent = parse_decimal(line.vat_percent.as_deref()?)?;
    // Everything else is already refused.
    let is_possible = percent > Decimal::ZERO && percent <= Decimal::ONE_HUNDRED;
    if !category.is_taxed() || !is_possible {
        return None;
    }
    let sold = line.tax_point_date.as_deref().unwrap_or(date);
    let known = [
        vat_rate(region, category, date)?,
        vat_rate(region, category, sold)?,
    ];
    if known.contains(&percent) {
        return None;
    }
    let has_it = |region, category| {
        [date, sold]
            .iter()
            .any(|day| vat_rate(region, category, day) == Some(percent))
    };
    if let Some(category) = TAXED.into_iter().find(|it| has_it(region, *it)) {
        return Some(("vat_category", category.code().to_string()));
    }
    let is_note = line.vat_correction.is_some();
    let regions = REGIONS
        .into_iter()
        .filter(|it| !is_note && has_it(*it, category));
    let regions: Vec<_> = regions.map(|it| it.code().to_string()).collect();
    if !regions.is_empty() {
        return Some(("tax_region", regions.join(", ")));
    }
    Some(("vat_percent", known[0].to_string()))
}

/// The lines of an invoice that cost nothing. It's legal, but someone may have forgotten the price. A good
/// that is given away can also be a sale for VAT, over what it cost (Código do IVA, articles 3(3)(f), 3(7)
/// and 16(2)(b)), and the program can't charge that yet. A bonus isn't: it's out of the taxable value
/// (article 16(6)(b)). Nobody tells us which of them it is.
pub(crate) fn free_lines(draft: &Draft) -> Vec<FieldProblem> {
    if draft.corrects.is_some() {
        return Vec::new();
    }
    let is = |text: &str, amount| parse_decimal(text) == Some(amount);
    (1..)
        .zip(&draft.lines)
        .filter_map(|(number, line)| {
            let field = if is(line.unit_price.as_deref()?, Decimal::ZERO) {
                "unit_price"
            } else if is(&line.discount_percent, Decimal::ONE_HUNDRED) {
                "discount_percent"
            } else {
                return None;
            };
            Some(FieldProblem::new(ProblemCode::FreeLine, field).in_line(number))
        })
        .collect()
}
