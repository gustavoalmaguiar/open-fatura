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
    /// The draft came with a copy of the database, and may have been issued after the copy was made. Issuing it again
    /// would charge the customer twice.
    FromACopy,
    /// An invoice-receipt with a date after the day of the sale and of the payment. It was due on that day (Código do IVA,
    /// article 36(1)(c)).
    PaidEarlier,
    /// The customer owes an invoice of the same amount. Our choice, as the next one.
    MayPayInvoice,
    /// There is already another invoice-receipt or a receipt with the same money of this customer.
    RepeatedPayment,
    /// Cash in a sale of 3000 euros or more (Lei Geral Tributária, article 63-E).
    LargeSaleInCash,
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
            ProblemCode::FromACopy => Some(Self::FromACopy),
            ProblemCode::PaidEarlier => Some(Self::PaidEarlier),
            ProblemCode::MayPayInvoice => Some(Self::MayPayInvoice),
            ProblemCode::RepeatedPayment => Some(Self::RepeatedPayment),
            ProblemCode::LargeSaleInCash => Some(Self::LargeSaleInCash),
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
    // An invoice in the place of another has the lines of that one, and nobody can change them here.
    if draft.replaces.is_some() {
        return Vec::new();
    }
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
                field,
                value: Some(value),
                ..FieldProblem::anywhere(ProblemCode::UnusualVatRate)
            };
            Some(problem.in_line(number))
        })
        .collect()
}

/// What the line may have wrong, if we know another rate for it: the field, and what would go there.
///
/// Often it's the rate that is right, and whoever wrote it left the kind of VAT or the region as they were. So
/// first it looks for that rate in all of them. It's the kind if only that would change, and the region if only
/// that would. If both would, it's the whole line, with the region and the kind, as in `PT-AC INT`. There can be
/// more than one, and nobody chooses for the person. Only if no one has that rate is it the rate. A note never
/// moves the tax to another region (docs/duvidas-at.md, 7.9), so there it only looks in its own.
///
/// The law wants the one of the day in which the tax is due (Código do IVA, article 18(9)). It's the day of
/// the invoice or, if it's late, the last one in which it could be issued. What was paid before counts on the
/// day in which it was paid (article 8(1)). Nobody tells us which, so the one of the day in the line, which is
/// of the sale or of the payment (article 36(5)(f)), is also right. If we don't know one of the two, nobody can say
/// that it's wrong.
fn what_fits(line: &DraftLine, date: &str) -> Option<(Option<&'static str>, String)> {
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
    let is_it = |region, category| {
        [date, sold]
            .iter()
            .any(|day| vat_rate(region, category, day) == Some(percent))
    };
    let is_note = line.vat_correction.is_some();
    // The ones of the same region first.
    let others = REGIONS.into_iter().filter(|it| *it != region && !is_note);
    let fits: Vec<_> = [region]
        .into_iter()
        .chain(others)
        .flat_map(|region| TAXED.map(|category| (region, category)))
        .filter(|(region, category)| is_it(*region, *category))
        .collect();
    let list = |text: &dyn Fn(&(TaxRegion, VatCategory)) -> String| {
        fits.iter().map(text).collect::<Vec<_>>().join(", ")
    };
    Some(if fits.is_empty() {
        (Some("vat_percent"), known[0].to_string())
    } else if fits.iter().all(|(it, _)| *it == region) {
        (Some("vat_category"), list(&|(_, it)| it.code().into()))
    } else if fits.iter().all(|(_, it)| *it == category) {
        (Some("tax_region"), list(&|(it, _)| it.code().into()))
    } else {
        (
            None,
            list(&|(region, category)| format!("{} {}", region.code(), category.code())),
        )
    })
}

/// The lines of an invoice that cost nothing. It's legal, but someone may have forgotten the price. A good
/// that is given away can also be a sale for VAT, over what it cost (Código do IVA, articles 3(3)(f), 3(7)
/// and 16(2)(b)), and the program can't charge that yet. A bonus isn't: it's out of the taxable value
/// (article 16(6)(b)). Nobody tells us which of them it is.
pub(crate) fn free_lines(draft: &Draft) -> Vec<FieldProblem> {
    // The same.
    if draft.replaces.is_some() {
        return Vec::new();
    }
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

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    const DATE: &str = "2026-12-28";

    fn line(region: TaxRegion, category: VatCategory, percent: Decimal) -> DraftLine {
        DraftLine {
            product: None,
            description: None,
            quantity: None,
            unit_price: None,
            discount_percent: "0".into(),
            tax_region: region.code().into(),
            vat_category: Some(category.code().into()),
            vat_percent: Some(percent.to_string()),
            exemption_code: None,
            tax_point_date: None,
            units_returned: None,
            corrects: None,
            vat_correction: None,
            proposed: None,
        }
    }

    /// Every rate that exists, in every region and kind of VAT. Nobody is told to change it for another one.
    #[test]
    fn a_rate_that_exists_is_never_the_one_to_change() {
        let all = || {
            REGIONS
                .into_iter()
                .flat_map(|region| TAXED.map(|category| (region, category)))
        };
        let rate = |region, category| vat_rate(region, category, DATE).unwrap();
        for (region, category) in all() {
            let percent = rate(region, category);
            for (written_region, written_category) in all() {
                let found = what_fits(&line(written_region, written_category, percent), DATE);
                if rate(written_region, written_category) == percent {
                    assert_eq!(found, None);
                    continue;
                }
                let (field, value) = found.unwrap();
                let fits: Vec<_> = value.split(", ").collect();
                let both = format!("{} {}", region.code(), category.code());
                let what = format!("{percent} in {written_region:?} {written_category:?}: {value}");
                let expected = match field {
                    Some("vat_category") => {
                        assert_eq!(written_region, region, "{what}");
                        category.code()
                    }
                    Some("tax_region") => {
                        assert_eq!(written_category, category, "{what}");
                        region.code()
                    }
                    None => &both,
                    _ => panic!("{what}"),
                };
                assert!(fits.contains(&expected), "{what}");
                // As many as there are, so nobody chose.
                let same = all().filter(|(region, category)| rate(*region, *category) == percent);
                assert_eq!(fits.len(), same.count(), "{what}");
            }
        }
        // And one that nobody has.
        let odd = line(TaxRegion::MAINLAND, VatCategory::Normal, Decimal::from(5));
        assert_eq!(
            what_fits(&odd, DATE),
            Some((Some("vat_percent"), "23".into()))
        );
    }
}
