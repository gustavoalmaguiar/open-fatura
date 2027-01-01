// SPDX-License-Identifier: AGPL-3.0-or-later
//! What there is to see in a company: its record, the open series, and the documents that were issued.

use crate::answer::{Answer, Failure};
use crate::asked::Asked;
use crate::company::shown_particulars;
use crate::people::{self, role};
use crate::records::{USUAL_PAGE, name_of};
use crate::refusals::{confirmed, refused, refused_cancellation};
use crate::sending::state;
use crate::services::Services;
use base64ct::{Base64, Encoding};
use open_fatura_servidor::{
    Access, AsksIfUsed, CancelRequest, Cancellation, CustomerOnPaper, DocumentReference,
    DocumentTax, Issued, Issuer, LineAmounts, OpenSeries, Page, PrintError, PrintRequest, Printed,
    Settled, ShownDocument, WantedSeries, file_name, known_name,
};
use open_fatura_servidor_contract as contract;
use open_fatura_servidor_contract::{Day, Decimal};
use serde::de::DeserializeOwned;

/// A name that the database keeps as text and the contract as a list, such as `FT` or `NOR`.
pub(crate) fn named<T: DeserializeOwned>(text: &str) -> Result<T, Failure> {
    let value = serde_json::from_value(text.into());
    value.map_err(|_| Failure::internal("a name that isn't in the contract"))
}

pub(crate) async fn get_company(access: &Access, asked: &Asked) -> Result<Answer, Failure> {
    let id = asked.company()?;
    let company = access.company(id, asked.session()?).await;
    let company = company.map_err(|error| people::refused(error, ""))?;
    Answer::json(&contract::Company {
        id,
        revision: company.revision,
        nif: company.nif,
        name: company.name,
        address: company.address,
        city: company.city,
        postal_code: company.postal_code,
        email: company.email,
        email_changed: company
            .email_changed
            .map(|(user_code, at)| contract::CompanyEmailChange { user_code, at }),
        email_is_from_a_copy: company.email_is_from_a_copy,
        time_zone: company.time_zone,
        particulars: shown_particulars(company.particulars)?,
        equity_due: company.equity_due,
        lines: contract::CompanyLines {
            company: company.lines.company,
            registrations: company.lines.registrations,
        },
        cash_vat: company.cash_vat,
        role: role(company.role),
        stopped: company.stopped,
        training: company.training,
        rates_to_review: company.rates_to_review,
    })
}

pub(crate) async fn list_series(access: &Access, asked: &Asked) -> Result<Answer, Failure> {
    let (company, session) = (asked.company()?, asked.session()?);
    let refused = |error| people::refused(error, "");
    let open = access.open_series(company, session).await;
    let items = open.map_err(refused)?.into_iter().map(series);
    let items = items.collect::<Result<_, Failure>>()?;
    let to_create = access.series_to_create(company, session).await;
    let to_create = to_create.map_err(refused)?.map(|it| {
        let codes = it.codes.into_iter().map(|(kind, code)| {
            let kind = named(&kind)?;
            Ok(contract::SeriesCode { kind, code })
        });
        Ok::<_, Failure>(contract::SeriesToCreate {
            asks_if_used: match it.asks_if_used {
                AsksIfUsed::Never => contract::AsksIfUsed::Never,
                AsksIfUsed::IfChanged => contract::AsksIfUsed::IfChanged,
                AsksIfUsed::Always => contract::AsksIfUsed::Always,
            },
            codes: codes.collect::<Result<_, Failure>>()?,
        })
    });
    let to_create = to_create.transpose()?;
    Answer::json(&contract::SeriesList { items, to_create })
}

fn series(it: OpenSeries) -> Result<contract::Series, Failure> {
    Ok(contract::Series {
        id: it.id,
        kind: named(&it.kind)?,
        code: it.code,
        cash_vat: it.cash_vat,
        training: it.training,
    })
}

pub(crate) async fn create_series(access: &Access, asked: &Asked) -> Result<Answer, Failure> {
    let contract::CreateSeries {
        kind,
        code,
        validation_code,
        confirms_never_used,
    } = asked.body()?;
    let wanted = WantedSeries {
        id: asked.id()?,
        kind: &name_of(&kind)?,
        code: &code,
        validation_code: validation_code.as_deref(),
        confirms_never_used,
    };
    let created = access.create_series(asked.company()?, asked.session()?, wanted);
    let created = created.await.map_err(|error| people::refused(error, ""))?;
    Answer::json(&series(created)?)
}

pub(crate) async fn get_document(issuer: &Issuer, asked: &Asked) -> Result<Answer, Failure> {
    let company = asked.company()?;
    let shown = issuer
        .document(company, asked.session()?, asked.id()?)
        .await
        .map_err(|error| refused(error, company))?;
    Answer::json(&document(shown)?)
}

/// The database only takes all of it or nothing.
const HALF: &str = "half of what an invoice replaces";

/// What a document has in the place of something that wasn't known when it was issued.
const UNKNOWN: &str = "Desconhecido";

pub(crate) fn known(text: String) -> Option<String> {
    Some(text).filter(|it| it != UNKNOWN)
}

pub(crate) fn customer(it: CustomerOnPaper) -> contract::DocumentCustomer {
    contract::DocumentCustomer {
        id: it.id,
        nif: it.nif,
        name: known_name(it.name),
        address: known(it.address),
        city: known(it.city),
        postal_code: known(it.postal_code),
        country: known(it.country),
    }
}

pub(crate) fn tax(tax: DocumentTax) -> Result<contract::Tax, Failure> {
    Ok(contract::Tax {
        tax_region: tax.tax_region,
        vat_category: named(&tax.vat_category)?,
        vat_percent: Decimal(tax.vat_percent),
        base: Decimal(tax.base),
        vat: Decimal(tax.vat),
    })
}

pub(crate) fn settled(it: Settled) -> contract::Settled {
    contract::Settled {
        net: Decimal(it.net),
        vat: Decimal(it.vat),
        gross: Decimal(it.gross),
    }
}

/// What is left to correct in an invoice.
pub(crate) async fn get_correctable(issuer: &Issuer, asked: &Asked) -> Result<Answer, Failure> {
    let company = asked.company()?;
    let found = issuer
        .correctable(company, asked.session()?, asked.id()?)
        .await
        .map_err(|error| refused(error, company))?;
    let credited = found.is_credited();
    let lines = found.lines.into_iter().map(|line| {
        Ok(contract::CorrectableLine {
            line_number: line.line_number,
            units_left: line.units_left().map(Decimal),
            value_left: line.value_left().map(Decimal),
            unit_price_now: line.unit_price_now().map(Decimal),
            left_of_returned: line.left_of_returned().map(Decimal),
            description: line.description,
            unit: line.unit,
            quantity: Decimal(line.quantity),
            unit_price: Decimal(line.unit_price),
            discount_percent: Decimal(line.discount_percent),
            tax_region: line.tax_region,
            vat_category: named(&line.vat_category)?,
            vat_percent: Decimal(line.vat_percent),
            exemption_code: line.exemption_code,
        })
    });
    let left = found.left.into_iter().map(tax);
    Answer::json(&contract::Correctable {
        id: found.invoice.id,
        document_number: found.invoice.document_number,
        date: Day(found.date),
        cash_vat: found.cash_vat,
        cancelled: found.cancelled,
        credited,
        notes: found.notes.into_iter().map(reference).collect(),
        left: left.collect::<Result<_, _>>()?,
        lines: lines.collect::<Result<_, Failure>>()?,
    })
}

pub(crate) fn reference(it: DocumentReference) -> contract::DocumentReference {
    contract::DocumentReference {
        id: it.id,
        document_number: it.document_number,
    }
}

/// Asking again gives the cancellation that exists. A refusal is only about this request.
pub(crate) async fn cancel_document(issuer: &Issuer, asked: &Asked) -> Result<Answer, Failure> {
    let contract::CancelDocument {
        reason,
        original_printed,
        original_recovered,
        confirmed: warnings,
    } = asked.body()?;
    let company = asked.company()?;
    let request = CancelRequest {
        company,
        session: asked.session()?,
        document: asked.id()?,
        reason: &reason,
        original_printed,
        original_recovered,
        confirmed: &confirmed(&warnings),
    };
    let cancellation = issuer.cancel(request).await;
    let cancellation = cancellation.map_err(|error| refused_cancellation(error, company, &reason));
    Answer::json(&cancelled(cancellation?))
}

fn cancelled(it: Cancellation) -> contract::Cancellation {
    contract::Cancellation {
        system_entry_date: it.system_entry_date,
        user_code: it.user_code,
        reason: it.reason,
    }
}

pub(crate) async fn list_documents(
    issuer: &Issuer,
    can_send: bool,
    asked: &Asked,
) -> Result<Answer, Failure> {
    let contract::ListDocuments {
        customer_id,
        after,
        limit,
    } = asked.query()?;
    let (company, session) = (asked.company()?, asked.session()?);
    let limit = limit.unwrap_or(USUAL_PAGE).into();
    let page = issuer
        .list_documents(company, session, customer_id, after.as_deref(), limit)
        .await;
    let Page { items, next } = page.map_err(|error| refused(error, company))?;
    let ids: Vec<_> = items.iter().map(|it| it.id).collect();
    let emails = issuer.document_email_states(company, session, &ids, can_send);
    let mut emails = emails.await.map_err(|error| refused(error, company))?;
    let items = items.into_iter().map(|it| {
        Ok(contract::DocumentSummary {
            id: it.id,
            series_id: it.series_id,
            kind: named(&it.kind)?,
            document_number: it.document_number,
            date: Day(it.date),
            saved_at: it.saved_at,
            customer_id: it.customer_id,
            customer_name: known_name(it.customer_name),
            customer_nif: it.customer_nif,
            net: Decimal(it.net),
            vat: Decimal(it.vat),
            gross: Decimal(it.gross),
            is_cancelled: it.is_cancelled,
            corrects: it.corrects.map(reference),
            email: emails.remove(&it.id).map(state),
            is_credited: it.is_credited,
            outstanding: it.outstanding.map(Decimal),
            to_return: it.to_return.map(Decimal),
        })
    });
    let items = items.collect::<Result<_, Failure>>()?;
    Answer::json(&contract::Page { items, next })
}

pub(crate) fn payment(
    it: open_fatura_servidor::ReceiptPayment,
) -> Result<contract::Payment, Failure> {
    Ok(contract::Payment {
        mechanism: named(&it.mechanism)?,
        amount: Decimal(it.amount),
        date: Day(it.date),
    })
}

pub(crate) fn document(shown: ShownDocument) -> Result<contract::Document, Failure> {
    let ShownDocument {
        issued: Issued {
            document,
            cancellation,
        },
        training,
        original_printed,
        outstanding,
        to_return,
        withheld,
        outstanding_in_debit_notes,
        replaced_by,
    } = shown;
    // Every line of a note says the same about the invoice.
    let corrects = document.lines.iter().find_map(|line| {
        Some(contract::DocumentCorrection {
            id: line.corrects_document_id?,
            document_number: line.corrects_document_number.clone()?,
            reason: line.correction_reason.clone()?,
        })
    });
    let replaces = document.replaces_document_id.map(|id| {
        Ok::<_, &str>(contract::ReplacedInvoice {
            id,
            document_number: document.replaces_document_number.clone().ok_or(HALF)?,
            date: Day(document.replaces_document_date.clone().ok_or(HALF)?),
        })
    });
    let replaces = replaces.transpose().map_err(Failure::internal)?;
    let line_amounts = document.line_amounts();
    let lines_add_up = document.lines_add_up();
    let totals_add_up = document.totals_add_up();
    let settles = document.settled();
    let taxes = document.taxes.into_iter().map(tax);
    let payments = document.payments.into_iter().map(payment);
    let withholdings = document.withholdings.into_iter().map(|it| {
        Ok(contract::DocumentWithholding {
            kind: named(&it.kind)?,
            description: it.description,
            amount: Decimal(it.amount),
        })
    });
    let kind = document.document_number.split(' ').next();
    Ok(contract::Document {
        id: document.id,
        series_id: document.series_id,
        kind: named(kind.unwrap_or_default())?,
        document_number: document.document_number,
        atcud: document.atcud,
        date: Day(document.date),
        system_entry_date: document.system_entry_date,
        user_code: document.user_code,
        cash_vat: document.cash_vat,
        training,
        customer: customer(CustomerOnPaper {
            id: document.customer_id,
            nif: document.customer_nif,
            name: document.customer_name,
            address: document.customer_address,
            city: document.customer_city,
            postal_code: document.customer_postal_code,
            country: document.customer_country,
        }),
        corrects,
        replaces,
        replaced_by: replaced_by.map(reference),
        totals: contract::Totals {
            taxes: taxes.collect::<Result<_, Failure>>()?,
            net: Decimal(document.net),
            vat: Decimal(document.vat),
            gross: Decimal(document.gross),
            lines_add_up,
            totals_add_up,
            settled: settles.map(settled),
        },
        lines: document
            .lines
            .into_iter()
            .zip(line_amounts)
            .map(line)
            .collect::<Result<_, _>>()?,
        payments: payments.collect::<Result<_, Failure>>()?,
        withholdings: withholdings.collect::<Result<_, Failure>>()?,
        waives_withholding: document.waives_withholding.unwrap_or(false),
        cancellation: cancellation.map(cancelled),
        original_printed,
        outstanding: outstanding.map(Decimal),
        to_return: to_return.map(Decimal),
        withheld: withheld.map(Decimal),
        outstanding_in_debit_notes: outstanding_in_debit_notes.map(Decimal),
    })
}

pub(crate) fn amounts(it: LineAmounts) -> contract::LineAmounts {
    contract::LineAmounts {
        net: it.net.map(Decimal),
        corrected_vat: it.corrected_vat.map(Decimal),
    }
}

fn line(
    (line, shown): (open_fatura_servidor::DocumentLine, LineAmounts),
) -> Result<contract::DocumentLine, Failure> {
    // All of these are there or none is.
    let vat_correction = match (
        line.charged_vat_category,
        line.charged_vat_percent,
        line.vat_base,
        line.charged_vat,
        line.due_vat,
    ) {
        (Some(category), Some(percent), Some(base), Some(charged), Some(due)) => {
            Some(contract::VatCorrection {
                charged_vat_category: named(&category)?,
                charged_vat_percent: Decimal(percent),
                vat_base: Decimal(base),
                charged_vat: Decimal(charged),
                due_vat: Decimal(due),
            })
        }
        _ => None,
    };
    Ok(contract::DocumentLine {
        product_id: line.product_id,
        product_code: line.product_code,
        description: line.description,
        unit: line.unit,
        quantity: Decimal(line.quantity),
        unit_price: Decimal(line.unit_price),
        discount_percent: Decimal(line.discount_percent),
        tax_region: line.tax_region,
        vat_category: named(&line.vat_category)?,
        vat_percent: Decimal(line.vat_percent),
        exemption_code: line.exemption_code,
        exemption_mention: line.exemption_mention,
        tax_point_date: Day(line.tax_point_date),
        corrects_line: line.corrects_line,
        units_returned: line.units_returned,
        vat_correction,
        amounts: amounts(shown),
    })
}

/// Only the first one is the original, even if this answer never gets there.
pub(crate) async fn print_document(services: &Services, asked: &Asked) -> Result<Answer, Failure> {
    let Services {
        issuer, printing, ..
    } = services;
    let place = || services.keep_a_place();
    let printed = issuer.print_with(printing, to_print(asked)?, place).await;
    file(printed, asked)
}

/// The same for a receipt.
pub(crate) async fn print_receipt(services: &Services, asked: &Asked) -> Result<Answer, Failure> {
    let Services {
        issuer, printing, ..
    } = services;
    let place = || services.keep_a_place();
    let printed = issuer.print_receipt_with(printing, to_print(asked)?, place);
    file(printed.await, asked)
}

pub(crate) fn to_print(asked: &Asked) -> Result<PrintRequest<'_>, Failure> {
    Ok(PrintRequest {
        company: asked.company()?,
        session: asked.session()?,
        document: asked.id()?,
    })
}

fn file(printed: Result<Printed, PrintError<Failure>>, asked: &Asked) -> Result<Answer, Failure> {
    let company = asked.company()?;
    let printed = printed.map_err(|error| match error {
        PrintError::Issue(error) => refused(error, company),
        PrintError::NoPlace(failure) => failure,
    })?;
    Answer::json(&contract::PrintedDocument {
        pdf: Base64::encode_string(&printed.pdf),
        is_original: printed.is_original,
        file_name: file_name(&printed.document_number),
    })
}
