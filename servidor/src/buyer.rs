// SPDX-License-Identifier: AGPL-3.0-or-later
//! What some reasons for not having VAT ask of who buys ([`Buyer`]).

use crate::draft::{Draft, DraftCustomer};
use crate::issue::FINAL_CONSUMER_NIF;
use crate::problem::{FieldProblem, ProblemCode};
use crate::records::{OMITTED, UNKNOWN};
use open_fatura_motor::{Buyer, ExemptionReason};

/// The lines of a sale whose reason isn't for this customer.
///
/// A note has the customer and the reasons of its invoice, and it's how one that is wrong is corrected. While nobody chose
/// the customer, that is what is missing.
pub(crate) fn buyer_problems(draft: &Draft) -> Vec<FieldProblem> {
    if draft.corrects.is_some() || draft.customer_missing {
        return Vec::new();
    }
    let customer = draft.customer.as_ref();
    let problem = |(number, reason): (u16, ExemptionReason)| {
        let code = missing(reason.buyer()?, customer)?;
        let problem = FieldProblem {
            value: Some(reason.code().into()),
            ..FieldProblem::new(code, "exemption_code")
        };
        Some(problem.in_line(number))
    };
    reasons(draft).filter_map(problem).collect()
}

/// What to ask of a customer whose NIF is of a person, if some line is only for a taxable person and the record doesn't say
/// whether they are one. Whoever works for themselves has that same NIF (Código do IVA, article 2(1)(a)), so nobody can tell.
pub(crate) fn may_be_private(draft: &Draft) -> Option<FieldProblem> {
    let customer = draft.customer.as_ref()?;
    let is_of_a_person = customer.is_taxable_person.is_none()
        && [UNKNOWN, "PT"].contains(&customer.country.as_str())
        && nif(customer).is_some_and(is_of_a_person);
    let is_asked = |(_, reason): (u16, ExemptionReason)| is_for_taxable_persons(reason.buyer());
    let asks = is_of_a_person && draft.corrects.is_none() && reasons(draft).any(is_asked);
    asks.then(|| FieldProblem::new(ProblemCode::MayBePrivate, "customer.nif"))
}

fn reasons(draft: &Draft) -> impl Iterator<Item = (u16, ExemptionReason)> + '_ {
    let lines = (1..).zip(&draft.lines);
    lines.filter_map(|(number, line)| {
        let reason = ExemptionReason::from_code(line.exemption_code.as_deref()?)?;
        Some((number, reason))
    })
}

fn is_for_taxable_persons(buyer: Option<Buyer>) -> bool {
    matches!(
        buyer,
        Some(Buyer::TaxablePerson | Buyer::TaxablePersonAnywhere)
    )
}

fn missing(buyer: Buyer, customer: Option<&DraftCustomer>) -> Option<ProblemCode> {
    let has_nif = customer.and_then(nif).is_some();
    // Only the record says it. The NIF of a person can also be of someone with a business.
    let may_be_taxable = customer.is_some_and(|it| it.is_taxable_person != Some(false));
    let is_known = |it: &DraftCustomer| {
        let place = [&it.address, &it.city, &it.country];
        it.name != OMITTED && !place.iter().any(|it| it.eq_ignore_ascii_case(UNKNOWN))
    };
    let (is_right, code) = match buyer {
        Buyer::TaxablePerson => (may_be_taxable && has_nif, ProblemCode::NeedsTaxablePerson),
        Buyer::TaxablePersonAnywhere => (may_be_taxable, ProblemCode::NeedsTaxablePerson),
        Buyer::WithNif => (has_nif, ProblemCode::NeedsCustomerNif),
        Buyer::WithAddress => (
            customer.is_some_and(is_known),
            ProblemCode::NeedsCustomerAddress,
        ),
    };
    (!is_right).then_some(code)
}

fn nif(customer: &DraftCustomer) -> Option<&str> {
    let nif = customer.nif.as_deref();
    nif.filter(|it| *it != FINAL_CONSUMER_NIF)
}

/// Decreto-Lei n.º 14/2013, article 4(2).
fn is_of_a_person(nif: &str) -> bool {
    nif.starts_with(['1', '2', '3', '4'])
}
