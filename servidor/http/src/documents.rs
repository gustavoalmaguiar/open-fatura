// SPDX-License-Identifier: AGPL-3.0-or-later
//! What there is to see in a company: its record, the open series, and the documents that were issued.

use crate::answer::{Answer, Failure, busy, not_done};
use crate::asked::Asked;
use crate::log;
use crate::people::{refused, role};
use base64ct::{Base64, Encoding};
use open_fatura_servidor::{
    Access, IssueError, Issued, Issuer, PrintRequest, PrintingError, PrintingProgram, ShownDocument,
};
use open_fatura_servidor_contract as contract;
use open_fatura_servidor_contract::{Code, Day, Decimal};
use serde::de::DeserializeOwned;
use uuid::Uuid;

/// What the library says when someone reads or prints a document. Without a `_`, so that a new error
/// doesn't compile until someone chooses its code.
fn refused_to_show(error: IssueError, company: Uuid) -> Failure {
    match error {
        // Someone who isn't in the company can't find out that it exists.
        IssueError::NotFound | IssueError::UnknownUser => Code::NotFound.into(),
        IssueError::SignedOut => Code::SignedOut.into(),
        IssueError::MustChangePassword => Code::MustChangePassword.into(),
        IssueError::NotAllowed => Code::NotAllowed.into(),
        // It was this document. The others can still be seen in a company that already stopped.
        IssueError::Stopped => {
            log::stopped(company, 1);
            Code::CompanyStopped.into()
        }
        IssueError::Busy => busy().because("something else has the same document"),
        IssueError::Database(error) => not_done(&error),
        // Asking again changes nothing: it's in the configuration.
        IssueError::UnknownKey(_) => {
            Failure::internal("OPEN_FATURA_KEYS doesn't have the right key of this document")
        }
        IssueError::Printing(PrintingError::TimedOut) => {
            busy().because("the printing program took too long")
        }
        IssueError::Printing(PrintingError::Unavailable(_)) => {
            Failure::internal("the printing program isn't available")
        }
        // What it says can have part of the document.
        IssueError::Printing(PrintingError::Refused(_)) => {
            Failure::internal("the printing program refused the document")
        }
        IssueError::Invalid(_) => Failure::internal("the document can't be printed as it is"),
        // Only issuing gives these two, and it has a code for each one in the contract.
        IssueError::KeyReused => {
            Failure::internal("the key of the signing program has the version of another key")
        }
        IssueError::KeyNotProved => {
            Failure::internal("no document proved which key the signing program has")
        }
        // Only for drafts, lists, issuing, cancelling and exporting, which no request does yet.
        IssueError::DraftChanged
        | IssueError::DraftDeleted
        | IssueError::InvalidCursor
        | IssueError::OriginalNotRecovered
        | IssueError::SeriesClosed
        | IssueError::UnsupportedType(_)
        | IssueError::CannotCorrect(_)
        | IssueError::HasCorrections
        | IssueError::HasLaterNotes
        | IssueError::NeedsConfirmation(_)
        | IssueError::Numbering(_)
        | IssueError::Qr(_)
        | IssueError::CustomerMissing
        | IssueError::Signer(_)
        | IssueError::CannotPrint(_)
        | IssueError::InvalidPeriod
        | IssueError::File(_) => Failure::internal("an error of issuing"),
    }
}

/// A name that the database keeps as text and the contract as a list, such as `FT` or `NOR`.
fn named<T: DeserializeOwned>(text: &str) -> Result<T, Failure> {
    let value = serde_json::from_value(text.into());
    value.map_err(|_| Failure::internal("a name that isn't in the contract"))
}

pub(crate) async fn get_company(access: &Access, asked: &Asked) -> Result<Answer, Failure> {
    let id = asked.company()?;
    let company = access.company(id, asked.session()?).await;
    let company = company.map_err(|error| refused(error, ""))?;
    Answer::json(&contract::Company {
        id,
        nif: company.nif,
        name: company.name,
        address: company.address,
        city: company.city,
        postal_code: company.postal_code,
        time_zone: company.time_zone,
        cash_vat: company.cash_vat,
        role: role(company.role),
        stopped: company.stopped,
        training: company.training,
    })
}

pub(crate) async fn list_series(access: &Access, asked: &Asked) -> Result<Answer, Failure> {
    let series = access.open_series(asked.company()?, asked.session()?).await;
    let series = series.map_err(|error| refused(error, ""))?;
    let items = series.into_iter().map(|it| {
        Ok(contract::Series {
            id: it.id,
            kind: named(&it.kind)?,
            code: it.code,
            cash_vat: it.cash_vat,
            training: it.training,
        })
    });
    Answer::json(&contract::SeriesList {
        items: items.collect::<Result<_, Failure>>()?,
    })
}

pub(crate) async fn get_document(issuer: &Issuer, asked: &Asked) -> Result<Answer, Failure> {
    let company = asked.company()?;
    let shown = issuer
        .document(company, asked.session()?, asked.id()?)
        .await
        .map_err(|error| refused_to_show(error, company))?;
    Answer::json(&document(shown)?)
}

/// What a document has in the place of something that wasn't known when it was issued.
const UNKNOWN: &str = "Desconhecido";

fn document(shown: ShownDocument) -> Result<contract::Document, Failure> {
    let ShownDocument {
        issued: Issued {
            document,
            cancellation,
        },
        training,
        original_printed,
        outstanding,
        to_return,
    } = shown;
    let known = |text: String| Some(text).filter(|it| it != UNKNOWN);
    // Every line of a note says the same about the invoice.
    let corrects = document.lines.iter().find_map(|line| {
        Some(contract::DocumentCorrection {
            id: line.corrects_document_id?,
            document_number: line.corrects_document_number.clone()?,
            reason: line.correction_reason.clone()?,
        })
    });
    let taxes = document.taxes.into_iter().map(|tax| {
        Ok(contract::Tax {
            tax_region: tax.tax_region,
            vat_category: named(&tax.vat_category)?,
            vat_percent: Decimal(tax.vat_percent),
            base: Decimal(tax.base),
            vat: Decimal(tax.vat),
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
        customer: contract::DocumentCustomer {
            id: document.customer_id,
            nif: document.customer_nif,
            name: document.customer_name,
            address: known(document.customer_address),
            city: known(document.customer_city),
            postal_code: known(document.customer_postal_code),
            country: known(document.customer_country),
        },
        corrects,
        totals: contract::Totals {
            taxes: taxes.collect::<Result<_, Failure>>()?,
            net: Decimal(document.net),
            vat: Decimal(document.vat),
            gross: Decimal(document.gross),
        },
        lines: document
            .lines
            .into_iter()
            .map(line)
            .collect::<Result<_, _>>()?,
        cancellation: cancellation.map(|it| contract::Cancellation {
            system_entry_date: it.system_entry_date,
            user_code: it.user_code,
            reason: it.reason,
        }),
        original_printed,
        outstanding: outstanding.map(Decimal),
        to_return: to_return.map(Decimal),
    })
}

fn line(line: open_fatura_servidor::DocumentLine) -> Result<contract::DocumentLine, Failure> {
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
    })
}

/// Only the first one is the original, even if this answer never gets there.
pub(crate) async fn print_document(
    issuer: &Issuer,
    program: &PrintingProgram,
    asked: &Asked,
) -> Result<Answer, Failure> {
    let company = asked.company()?;
    let request = PrintRequest {
        company,
        session: asked.session()?,
        document: asked.id()?,
    };
    let printed = issuer.print(program, request).await;
    let printed = printed.map_err(|error| refused_to_show(error, company))?;
    // The number only has letters, digits and a few signs, and `/` can't be in the name of a file.
    let name = printed.document_number.replace([' ', '/'], "-");
    Answer::json(&contract::PrintedDocument {
        pdf: Base64::encode_string(&printed.pdf),
        is_original: printed.is_original,
        file_name: format!("{name}.pdf"),
    })
}
