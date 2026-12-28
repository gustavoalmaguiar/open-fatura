// SPDX-License-Identifier: AGPL-3.0-or-later
//! What is allowed in a document, but may be a mistake.

use crate::draft::{Draft, DraftLine};
use crate::problem::{FieldProblem, ProblemCode};
use open_fatura_motor::{Decimal, TaxRegion, VatCategory, Warning, parse_decimal, vat_rate};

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

/// The lines whose VAT rate isn't the one we know, in an invoice with this date. In a note, the lines come
/// from the invoice.
///
/// It's never a refusal: our list may be missing a regional budget, and that can't stop someone from
/// invoicing.
pub(crate) fn unusual_rates(draft: &Draft, date: &str) -> Vec<FieldProblem> {
    if draft.corrects.is_some() {
        return Vec::new();
    }
    let usual = |line| usual_rate(line, date);
    (1..)
        .zip(&draft.lines)
        .filter_map(|(number, line)| {
            let problem = FieldProblem {
                value: Some(usual(line)?.to_string()),
                ..FieldProblem::new(ProblemCode::UnusualVatRate, "vat_percent")
            };
            Some(problem.in_line(number))
        })
        .collect()
}

/// The rate that the line should have, if it has another one.
///
/// The law wants the one of the day in which the tax is due (Código do IVA, article 18(9)). It's the day of
/// the invoice or, if it's late, the last one in which it could be issued (article 8(1)). Nobody tells us
/// which, so the one of the day of the sale is also right. If we don't know one of the two, nobody can say
/// that it's wrong.
fn usual_rate(line: &DraftLine, date: &str) -> Option<Decimal> {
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
    (!known.contains(&percent)).then_some(known[0])
}

/// The lines of an invoice that cost nothing. It's legal, but someone may have forgotten the price. A good
/// that is given away can also be a sale for VAT, over what it cost (Código do IVA, articles 3(3)(f), 3(7)
/// and 16(2)(b)), and the program can't charge that yet.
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
