// SPDX-License-Identifier: AGPL-3.0-or-later
//! Receipts, and what is still to be received.

use crate::answer::{Answer, Failure};
use crate::asked::Asked;
use crate::documents::{known, named, payment, reference};
use crate::records::{USUAL_PAGE, name_of};
use crate::refusals::{confirmed, refused, refused_cancellation};
use crate::sending::state;
use open_fatura_servidor::{
    CancelReceiptRequest, IssuedReceipt, Issuer, Owed, Page, ReceiptContent, ReceiptContentLine,
    ReceiptContentPayment, ReceiptError, ReceiptFilter, ReceiptProblem, ReceiptProblemCode,
    ReceiptRequest, ReceiptTotals, ReceiptWarning, ReceiptWithholding, ShownReceipt, known_name,
};
use open_fatura_servidor_contract as contract;
use open_fatura_servidor_contract::{
    Code, Day, Decimal, FieldCode, FieldProblem, Problem, Warning,
};
use uuid::Uuid;

/// What someone wrote, what they saw and what they already confirmed.
type Written = (ReceiptContent, Option<String>, Vec<ReceiptWarning>);

fn content(asked: &Asked) -> Result<Written, Failure> {
    let contract::ReceiptContent {
        series_id,
        date,
        lines,
        payments,
        withholdings,
        waives_withholding,
        seen,
        confirmed,
    } = asked.body()?;
    let lines = lines.into_iter().map(|it| ReceiptContentLine {
        document_id: it.document_id,
        received: it.received.0,
    });
    let payments = payments.into_iter().map(|it| {
        Ok(ReceiptContentPayment {
            mechanism: name_of(&it.mechanism)?,
            amount: it.amount.map(|it| it.0),
            date: it.date.0,
        })
    });
    let withholdings = withholdings.into_iter().map(|it| {
        Ok(ReceiptWithholding {
            document_id: it.document_id,
            kind: name_of(&it.kind)?,
            description: it.description,
            amount: it.amount.0,
        })
    });
    let content = ReceiptContent {
        series_id,
        date: date.map(|it| it.0),
        lines: lines.collect(),
        payments: payments.collect::<Result<_, Failure>>()?,
        withholdings: withholdings.collect::<Result<_, Failure>>()?,
        waives_withholding,
    };
    let confirmed = confirmed.iter().filter_map(|it| match it {
        Warning::FutureDate => Some(ReceiptWarning::FutureDate),
        Warning::ClockBehind => Some(ReceiptWarning::ClockBehind),
        Warning::RepeatedReceipt => Some(ReceiptWarning::RepeatedReceipt),
        Warning::LargeSaleInCash => Some(ReceiptWarning::LargeSaleInCash),
        // Only invoices have them.
        Warning::UnusualVatRate
        | Warning::FromACopy
        | Warning::PaidEarlier
        | Warning::MayPayInvoice
        | Warning::RepeatedPayment
        | Warning::SaleStands
        | Warning::CentsDiffer
        | Warning::LessThanInvoice
        | Warning::UnitsNotReturned
        | Warning::VatCorrectedSince => None,
    });
    Ok((content, seen, confirmed.collect()))
}

pub(crate) async fn check_receipt(issuer: &Issuer, asked: &Asked) -> Result<Answer, Failure> {
    let (content, ..) = content(asked)?;
    let company = asked.company()?;
    let check = issuer
        .check_receipt(company, asked.session()?, asked.id()?, &content)
        .await
        .map_err(|error| refused_receipt(error, company))?;
    let lines = check
        .lines
        .into_iter()
        .map(|it| contract::ReceiptCheckLine {
            document_id: it.document_id,
            settled: it.settled.map(Decimal),
            outstanding_after: it.outstanding_after.map(Decimal),
        });
    let mut warnings = warnings(&check.to_confirm, &check.repeated);
    // Only to read. The others also have to be confirmed.
    if check.withheld_and_waived {
        let code = FieldCode::WithheldAndWaived;
        warnings.push(FieldProblem::in_field("waives_withholding", code));
    }
    Answer::json(&contract::ReceiptCheck {
        fingerprint: check.fingerprint,
        lines: lines.collect(),
        date: check.date.map(Day),
        problems: check.problems.into_iter().map(field).collect(),
        warnings,
        to_confirm: to_confirm(&check.to_confirm),
        totals: check.totals.map(totals),
    })
}

/// Asking again gives the receipt that exists. No refusal says that an earlier request issued nothing.
pub(crate) async fn issue_receipt(issuer: &Issuer, asked: &Asked) -> Result<Answer, Failure> {
    let (content, seen, confirmed) = content(asked)?;
    let (company, session, id) = (asked.company()?, asked.session()?, asked.id()?);
    let request = ReceiptRequest {
        company,
        session,
        receipt: id,
        content: &content,
        seen: seen.as_deref(),
        confirmed: &confirmed,
    };
    let shown = issuer.issue_receipt_to_show(request).await;
    let shown = shown.map_err(|error| refused_receipt(error, company))?;
    Answer::json(&receipt(shown)?)
}

pub(crate) async fn get_receipt(issuer: &Issuer, asked: &Asked) -> Result<Answer, Failure> {
    let company = asked.company()?;
    let shown = issuer
        .receipt(company, asked.session()?, asked.id()?)
        .await
        .map_err(|error| refused(error, company))?;
    Answer::json(&receipt(shown)?)
}

pub(crate) async fn list_receipts(
    issuer: &Issuer,
    can_send: bool,
    asked: &Asked,
) -> Result<Answer, Failure> {
    let contract::ListReceipts {
        customer_id,
        document_id,
        after,
        limit,
    } = asked.query()?;
    let company = asked.company()?;
    let filter = ReceiptFilter {
        customer: customer_id,
        document: document_id,
    };
    let limit = limit.unwrap_or(USUAL_PAGE).into();
    let page = issuer
        .list_receipts(company, asked.session()?, filter, after.as_deref(), limit)
        .await;
    let Page { items, next } = page.map_err(|error| refused(error, company))?;
    let ids: Vec<_> = items.iter().map(|it| it.id).collect();
    let emails = issuer.receipt_email_states(company, asked.session()?, &ids, can_send);
    let mut emails = emails.await.map_err(|error| refused(error, company))?;
    let items = items.into_iter().map(|it| contract::ReceiptSummary {
        id: it.id,
        series_id: it.series_id,
        document_number: it.document_number,
        date: Day(it.date),
        saved_at: it.saved_at,
        customer_id: it.customer_id,
        customer_name: known_name(it.customer_name),
        customer_nif: it.customer_nif,
        totals: totals(it.totals),
        of_document: it.of_document.map(Decimal),
        email: emails.remove(&it.id).map(state),
        is_cancelled: it.is_cancelled,
    });
    Answer::json(&contract::Page {
        items: items.collect(),
        next,
    })
}

/// Asking again gives the cancellation that exists. A refusal is only about this request.
pub(crate) async fn cancel_receipt(issuer: &Issuer, asked: &Asked) -> Result<Answer, Failure> {
    let contract::CancelDocument {
        reason,
        original_printed,
        original_recovered,
        confirmed: warnings,
    } = asked.body()?;
    let company = asked.company()?;
    let request = CancelReceiptRequest {
        company,
        session: asked.session()?,
        receipt: asked.id()?,
        reason: &reason,
        original_printed,
        original_recovered,
        confirmed: &confirmed(&warnings),
    };
    let it = issuer.cancel_receipt(request).await;
    let it = it.map_err(|error| refused_cancellation(error, company, &reason))?;
    Answer::json(&contract::Cancellation {
        system_entry_date: it.system_entry_date,
        user_code: it.user_code,
        reason: it.reason,
    })
}

pub(crate) async fn list_outstanding(issuer: &Issuer, asked: &Asked) -> Result<Answer, Failure> {
    let contract::ListOutstanding {
        customer_id,
        filter,
        after,
        limit,
    } = asked.query()?;
    let company = asked.company()?;
    let what = match filter {
        None | Some(contract::OutstandingFilter::Outstanding) => Owed::Outstanding,
        Some(contract::OutstandingFilter::ToReturn) => Owed::ToReturn,
    };
    let limit = limit.unwrap_or(USUAL_PAGE).into();
    let page = issuer
        .list_outstanding(
            company,
            asked.session()?,
            what,
            customer_id,
            after.as_deref(),
            limit,
        )
        .await;
    let Page { items, next } = page.map_err(|error| refused(error, company))?;
    let items = items.into_iter().map(|it| {
        Ok(contract::OutstandingDocument {
            id: it.id,
            kind: named(&it.kind)?,
            document_number: it.document_number,
            date: Day(it.date),
            customer_id: it.customer_id,
            customer_name: known_name(it.customer_name),
            customer_nif: it.customer_nif,
            corrects: it.corrects.map(reference),
            cash_vat: it.cash_vat,
            total: Decimal(it.total),
            credited: Decimal(it.credited),
            settled: Decimal(it.settled),
            outstanding: Decimal(it.outstanding),
            to_return: Decimal(it.to_return),
        })
    });
    let items = items.collect::<Result<_, Failure>>()?;
    Answer::json(&contract::Page { items, next })
}

fn totals(it: ReceiptTotals) -> contract::ReceiptTotals {
    contract::ReceiptTotals {
        total: Decimal(it.total),
        received: Decimal(it.received),
        withheld: Decimal(it.withheld),
    }
}

fn receipt(shown: ShownReceipt) -> Result<contract::Receipt, Failure> {
    let ShownReceipt {
        issued: IssuedReceipt {
            receipt,
            cancellation,
        },
        totals: sums,
        training,
        original_printed,
    } = shown;
    let lines = receipt.lines.into_iter().map(|it| {
        let kind = it.document_number.split(' ').next();
        Ok(contract::ReceiptLine {
            document_id: it.document_id,
            kind: named(kind.unwrap_or_default())?,
            document_number: it.document_number,
            document_date: Day(it.document_date),
            amount: Decimal(it.amount),
        })
    });
    let payments = receipt.payments.into_iter().map(payment);
    let withholdings = receipt.withholdings.into_iter().map(|it| {
        Ok(contract::Withholding {
            document_id: it.document_id,
            kind: named(&it.kind)?,
            description: it.description,
            amount: Decimal(it.amount),
        })
    });
    Ok(contract::Receipt {
        id: receipt.id,
        series_id: receipt.series_id,
        document_number: receipt.document_number,
        atcud: receipt.atcud,
        date: Day(receipt.date),
        system_entry_date: receipt.system_entry_date,
        user_code: receipt.user_code,
        training,
        customer: contract::DocumentCustomer {
            id: receipt.customer_id,
            nif: receipt.customer_nif,
            name: known_name(receipt.customer_name),
            address: known(receipt.customer_address),
            city: known(receipt.customer_city),
            postal_code: known(receipt.customer_postal_code),
            country: known(receipt.customer_country),
        },
        lines: lines.collect::<Result<_, Failure>>()?,
        payments: payments.collect::<Result<_, Failure>>()?,
        withholdings: withholdings.collect::<Result<_, Failure>>()?,
        waives_withholding: receipt.waives_withholding,
        totals: totals(sums),
        cancellation: cancellation.map(|it| contract::Cancellation {
            system_entry_date: it.system_entry_date,
            user_code: it.user_code,
            reason: it.reason,
        }),
        original_printed,
    })
}

fn refused_receipt(error: ReceiptError, company: Uuid) -> Failure {
    let problem = match error {
        ReceiptError::AlreadyIssued => Code::AlreadyIssued.into(),
        ReceiptError::Changed => Code::ReceiptChanged.into(),
        ReceiptError::Invalid(problems) => Problem {
            errors: problems.into_iter().map(field).collect(),
            ..Code::InvalidReceipt.into()
        },
        ReceiptError::NeedsConfirmation {
            warnings: missing,
            repeated,
        } => Problem {
            errors: warnings(&missing, &repeated),
            to_confirm: to_confirm(&missing),
            ..Code::NeedsConfirmation.into()
        },
        ReceiptError::Other(error) => return refused(error, company),
    };
    problem.into()
}

fn to_confirm(warnings: &[ReceiptWarning]) -> Vec<Warning> {
    let warning = |it: &ReceiptWarning| match it {
        ReceiptWarning::FutureDate => Warning::FutureDate,
        ReceiptWarning::ClockBehind => Warning::ClockBehind,
        ReceiptWarning::RepeatedReceipt => Warning::RepeatedReceipt,
        ReceiptWarning::LargeSaleInCash => Warning::LargeSaleInCash,
    };
    warnings.iter().map(warning).collect()
}

/// Each one with its place. Confirming a repeated receipt is for all of its lines, so the screen shows them all.
fn warnings(warnings: &[ReceiptWarning], repeated: &[u16]) -> Vec<FieldProblem> {
    let mut found = Vec::new();
    for warning in warnings {
        match warning {
            ReceiptWarning::FutureDate => {
                found.push(FieldProblem::in_field("date", FieldCode::FutureDate));
            }
            ReceiptWarning::ClockBehind => {
                found.push(FieldProblem::in_field("", FieldCode::ClockBehind));
            }
            ReceiptWarning::LargeSaleInCash => {
                found.push(FieldProblem::in_field(
                    "payments",
                    FieldCode::LargeSaleInCash,
                ));
            }
            ReceiptWarning::RepeatedReceipt => {
                found.extend(repeated.iter().map(|line| {
                    FieldProblem::in_line((*line).into(), "", FieldCode::RepeatedReceipt)
                }))
            }
        }
    }
    found
}

fn field(problem: ReceiptProblem) -> FieldProblem {
    let ReceiptProblem {
        code,
        field,
        line,
        value,
    } = problem;
    let code = field_code(code);
    let place = match (line, field.split_once('.')) {
        (Some(line), Some((list, name))) => FieldProblem::in_item(list, line.into(), name, code),
        (Some(line), None) => FieldProblem::in_item(field, line.into(), "", code),
        (None, _) => FieldProblem::in_field(field, code),
    };
    match value {
        Some(value) => place.with_value(&value),
        None => place,
    }
}

fn field_code(code: ReceiptProblemCode) -> FieldCode {
    use ReceiptProblemCode as Is;
    match code {
        Is::Required => FieldCode::Required,
        Is::Invalid => FieldCode::Invalid,
        Is::TooPrecise => FieldCode::TooPrecise,
        Is::TooLong => FieldCode::TooLong,
        Is::TooManyLines => FieldCode::TooManyLines,
        Is::CannotPrint => FieldCode::CannotPrint,
        Is::NotFound => FieldCode::NotFound,
        Is::Zero => FieldCode::Zero,
        Is::Negative => FieldCode::Negative,
        Is::DateTooOld => FieldCode::DateTooOld,
        Is::InvalidCharacters => FieldCode::InvalidCharacters,
        Is::DoesNotAddUp => FieldCode::DoesNotAddUp,
        Is::NotInReceipt => FieldCode::NotInReceipt,
        Is::NotAnItem => FieldCode::NotAnItem,
        Is::RepeatedDocument => FieldCode::RepeatedDocument,
        Is::NotReceivable => FieldCode::NotReceivable,
        Is::PaidWhenIssued => FieldCode::PaidWhenIssued,
        Is::DocumentCancelled => FieldCode::DocumentCancelled,
        Is::OtherCustomer => FieldCode::OtherCustomer,
        Is::CashVat => FieldCode::CashVat,
        Is::OneDocumentEach => FieldCode::OneDocumentEach,
        Is::NothingOutstanding => FieldCode::NothingOutstanding,
        Is::MoreThanOutstanding => FieldCode::MoreThanOutstanding,
        Is::PaymentAfterReceipt => FieldCode::PaymentAfterReceipt,
        Is::PaymentInFuture => FieldCode::PaymentInFuture,
        Is::BeforeDocument => FieldCode::BeforeDocument,
        Is::DateBeforeLast => FieldCode::DateBeforeLast,
        Is::SeriesClosed => FieldCode::SeriesClosed,
        Is::SeriesFull => FieldCode::SeriesFull,
        Is::WrongSeries => FieldCode::WrongSeries,
        Is::NoProducer => FieldCode::NoProducer,
        Is::Refused => FieldCode::Refused,
    }
}
