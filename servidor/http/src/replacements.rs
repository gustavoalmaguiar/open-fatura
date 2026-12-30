// SPDX-License-Identifier: AGPL-3.0-or-later
//! An invoice in the place of another that was wrong. docs/contrato.md says when.

use crate::answer::{Answer, Failure};
use crate::asked::Asked;
use crate::documents::{customer, document, named, settled, tax};
use crate::refusals::{fields, refused};
use open_fatura_servidor::{
    CustomerChoice, DocumentWarning, DraftTotals, EarlierNote, FieldProblem, IssueReplacement,
    Issuer, NewNote, ReplacementCheck, ReplacementContent, ReplacementError, ReplacementLine,
    ReplacementNote, ReplacementWarning, ReturnedUnits,
};
use open_fatura_servidor_contract as contract;
use open_fatura_servidor_contract::{Code, Day, Decimal, Problem};
use uuid::Uuid;

fn content(it: contract::ReplacementContent) -> ReplacementContent {
    ReplacementContent {
        invoice: it.invoice_id,
        series: it.series_id,
        customer: match it.customer {
            contract::CustomerChoice::Missing => CustomerChoice::Missing,
            contract::CustomerChoice::FinalConsumer => CustomerChoice::FinalConsumer,
            contract::CustomerChoice::Record(id) => CustomerChoice::Record(id),
        },
        note: match it.note {
            contract::ReplacementNote::New(note) => ReplacementNote::New(NewNote {
                id: note.id,
                series: note.series_id,
                reason: note.reason,
            }),
            contract::ReplacementNote::Issued(id) => ReplacementNote::Issued(id),
        },
        undone_notes: it.undone_notes,
    }
}

fn warning(it: &ReplacementWarning) -> contract::Warning {
    match it {
        ReplacementWarning::Document(it) => match it {
            DocumentWarning::FutureDate => contract::Warning::FutureDate,
            DocumentWarning::ClockBehind => contract::Warning::ClockBehind,
            DocumentWarning::UnusualVatRate => contract::Warning::UnusualVatRate,
            DocumentWarning::FromACopy => contract::Warning::FromACopy,
            DocumentWarning::PaidEarlier => contract::Warning::PaidEarlier,
            DocumentWarning::MayPayInvoice => contract::Warning::MayPayInvoice,
            DocumentWarning::RepeatedPayment => contract::Warning::RepeatedPayment,
            DocumentWarning::LargeSaleInCash => contract::Warning::LargeSaleInCash,
        },
        ReplacementWarning::SaleStands => contract::Warning::SaleStands,
        ReplacementWarning::CentsDiffer => contract::Warning::CentsDiffer,
        ReplacementWarning::LessThanInvoice => contract::Warning::LessThanInvoice,
        ReplacementWarning::VatCorrectedSince => contract::Warning::VatCorrectedSince,
        ReplacementWarning::UnitsNotReturned => contract::Warning::UnitsNotReturned,
    }
}

fn confirmed(it: &contract::Warning) -> Option<ReplacementWarning> {
    let of_any = |it| Some(ReplacementWarning::Document(it));
    match it {
        contract::Warning::FutureDate => of_any(DocumentWarning::FutureDate),
        contract::Warning::ClockBehind => of_any(DocumentWarning::ClockBehind),
        contract::Warning::UnusualVatRate => of_any(DocumentWarning::UnusualVatRate),
        contract::Warning::FromACopy => of_any(DocumentWarning::FromACopy),
        contract::Warning::PaidEarlier => of_any(DocumentWarning::PaidEarlier),
        contract::Warning::MayPayInvoice => of_any(DocumentWarning::MayPayInvoice),
        contract::Warning::RepeatedPayment => of_any(DocumentWarning::RepeatedPayment),
        contract::Warning::LargeSaleInCash => of_any(DocumentWarning::LargeSaleInCash),
        contract::Warning::SaleStands => Some(ReplacementWarning::SaleStands),
        contract::Warning::CentsDiffer => Some(ReplacementWarning::CentsDiffer),
        contract::Warning::LessThanInvoice => Some(ReplacementWarning::LessThanInvoice),
        contract::Warning::VatCorrectedSince => Some(ReplacementWarning::VatCorrectedSince),
        contract::Warning::UnitsNotReturned => Some(ReplacementWarning::UnitsNotReturned),
        // Of a receipt.
        contract::Warning::RepeatedReceipt => None,
    }
}

fn refused_replacement(error: ReplacementError, company: Uuid) -> Failure {
    let with = |code: Code, problems: Vec<FieldProblem>| {
        let errors = fields(problems);
        Problem {
            errors,
            ..code.into()
        }
    };
    match error {
        ReplacementError::AlreadyReplaced => Code::AlreadyReplaced.into(),
        ReplacementError::Changed => Code::ReplacementChanged.into(),
        ReplacementError::Invalid(problems) => with(Code::InvalidReplacement, problems).into(),
        ReplacementError::NeedsConfirmation {
            to_confirm,
            warnings,
        } => Problem {
            to_confirm: to_confirm.iter().map(warning).collect(),
            ..with(Code::NeedsConfirmation, warnings)
        }
        .into(),
        ReplacementError::Other(error) => refused(error, company),
    }
}

fn totals(it: DraftTotals) -> Result<contract::Totals, Failure> {
    let taxes = it.taxes.into_iter().map(tax);
    Ok(contract::Totals {
        taxes: taxes.collect::<Result<_, Failure>>()?,
        net: Decimal(it.net),
        vat: Decimal(it.vat),
        gross: Decimal(it.gross),
        lines_add_up: it.lines_add_up,
        totals_add_up: it.totals_add_up,
        settled: it.settled.map(settled),
    })
}

fn earlier(it: EarlierNote) -> contract::EarlierNote {
    contract::EarlierNote {
        id: it.id,
        document_number: it.document_number,
        date: Day(it.date),
        gross: Decimal(it.gross),
        reason: it.reason,
        returned: it.returned.into_iter().map(returned).collect(),
    }
}

fn returned(it: ReturnedUnits) -> contract::ReturnedUnits {
    contract::ReturnedUnits {
        description: it.description,
        unit: it.unit,
        quantity: Decimal(it.quantity),
    }
}

fn line(it: ReplacementLine) -> Result<contract::ReplacementLine, Failure> {
    Ok(contract::ReplacementLine {
        description: it.description,
        unit: it.unit,
        quantity: Decimal(it.quantity),
        unit_price: Decimal(it.unit_price),
        discount_percent: Decimal(it.discount_percent),
        tax_region: it.tax_region,
        vat_category: named(&it.vat_category)?,
        vat_percent: Decimal(it.vat_percent),
        exemption_code: it.exemption_code,
        tax_point_date: Day(it.tax_point_date),
        net: Decimal(it.net),
    })
}

pub(crate) async fn check_replacement(issuer: &Issuer, asked: &Asked) -> Result<Answer, Failure> {
    let content = content(asked.body()?);
    let company = asked.company()?;
    let check = issuer
        .check_replacement(company, asked.session()?, asked.id()?, &content)
        .await;
    let ReplacementCheck {
        fingerprint,
        date,
        problems,
        warnings,
        to_confirm,
        earlier_notes,
        customer: chosen,
        wrong_customer,
        lines,
        note,
        invoice,
    } = check.map_err(|error| refused_replacement(error, company))?;
    let lines = lines.into_iter().map(line);
    Answer::json(&contract::ReplacementCheck {
        fingerprint,
        date: Day(date),
        problems: fields(problems),
        warnings: fields(warnings),
        to_confirm: to_confirm.iter().map(warning).collect(),
        earlier_notes: earlier_notes.into_iter().map(earlier).collect(),
        customer: chosen.map(customer),
        wrong_customer: wrong_customer.map(customer),
        lines: lines.collect::<Result<_, Failure>>()?,
        note: note.map(totals).transpose()?,
        invoice: invoice.map(totals).transpose()?,
    })
}

pub(crate) async fn issue_replacement(issuer: &Issuer, asked: &Asked) -> Result<Answer, Failure> {
    let contract::IssueReplacement {
        content: chosen,
        fingerprint,
        confirmed: warnings,
    } = asked.body()?;
    let content = content(chosen);
    let (company, session, invoice) = (asked.company()?, asked.session()?, asked.id()?);
    let request = IssueReplacement {
        company,
        session,
        invoice,
        content: &content,
        seen: &fingerprint,
        confirmed: &warnings.iter().filter_map(confirmed).collect::<Vec<_>>(),
    };
    let shown = issuer.issue_replacement_to_show(request).await;
    let shown = shown.map_err(|error| refused_replacement(error, company))?;
    Answer::json(&contract::IssuedReplacement {
        id: invoice,
        note: document(shown.note)?,
        invoice: document(shown.invoice)?,
    })
}
