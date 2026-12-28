// SPDX-License-Identifier: AGPL-3.0-or-later
//! Drafts, and turning one into a document. docs/contrato.md says what the screens do when an answer gets
//! lost, and it only works because nothing here says that a document wasn't issued without knowing it.

use crate::answer::{Answer, Failure, invalid};
use crate::asked::{Asked, Revision};
use crate::documents::{document, known, named, tax};
use crate::records::{USUAL_PAGE, name_of};
use crate::refusals::{confirmed, fields, is_about_the_draft, refused, refused_draft, to_confirm};
use axum::http::StatusCode;
use open_fatura_servidor as server;
use open_fatura_servidor::{DraftContent, DraftError, IssueRequest, Issuer, LineContent, Page};
use open_fatura_servidor_contract as contract;
use open_fatura_servidor_contract::{Code, Day, Decimal, FieldCode, FieldProblem, Problem};

pub(crate) async fn list_drafts(issuer: &Issuer, asked: &Asked) -> Result<Answer, Failure> {
    let contract::List { after, limit } = asked.query()?;
    let (company, session) = (asked.company()?, asked.session()?);
    let limit = limit.unwrap_or(USUAL_PAGE).into();
    let page = issuer
        .list_drafts(company, session, after.as_deref(), limit)
        .await;
    let Page { items, next } = page.map_err(|error| refused(error, company))?;
    let items = items.into_iter().map(|it| contract::DraftSummary {
        id: it.id,
        revision: it.revision,
        created_by: it.created_by.map(actor),
        changed_by: it.changed_by.map(actor),
        changed_at: it.changed_at,
        series_id: it.series_id,
        date: it.date.map(Day),
        customer_name: it.customer_name,
        customer_missing: it.customer_missing,
        corrects: it.corrects,
        lines: it.lines,
    });
    Answer::json(&contract::Page {
        items: items.collect(),
        next,
    })
}

fn actor(actor: server::Actor) -> contract::Actor {
    match actor {
        server::Actor::Person(code) => contract::Actor::Person(code),
        server::Actor::Service(name) => contract::Actor::Service(name),
    }
}

pub(crate) async fn get_draft(issuer: &Issuer, asked: &Asked) -> Result<Answer, Failure> {
    let company = asked.company()?;
    let open = issuer.open_draft(company, asked.session()?, asked.id()?);
    let open = open.await.map_err(|error| refused_draft(error, company))?;
    Answer::json(&draft(open)?)
}

fn draft(open: server::OpenDraft) -> Result<contract::Draft, Failure> {
    let server::OpenDraft { saved, shown } = open;
    let corrects = shown.corrects.clone().map(correction).transpose()?;
    let lines = shown.lines.iter().cloned().map(line);
    Ok(contract::Draft {
        id: saved.id,
        revision: saved.revision,
        created_by: saved.created_by.map(actor),
        changed_by: saved.changed_by.map(actor),
        changed_at: saved.changed_at,
        fingerprint: shown.fingerprint(),
        series_id: shown.series_id,
        cash_vat: shown.cash_vat,
        corrects,
        lines: lines.collect::<Result<_, _>>()?,
        date: shown.date.map(Day),
        today: shown.today.map(Day),
        customer: shown.customer.map(|it| contract::Customer {
            id: it.id,
            code: it.code,
            nif: it.nif,
            name: it.name,
            address: known(it.address),
            city: known(it.city),
            postal_code: known(it.postal_code),
            country: known(it.country),
            is_taxable_person: it.is_taxable_person,
        }),
        customer_missing: shown.customer_missing,
    })
}

fn correction(it: server::DraftCorrection) -> Result<contract::DraftCorrection, Failure> {
    let taxes = |taxes: Vec<_>| taxes.into_iter().map(tax).collect::<Result<_, _>>();
    Ok(contract::DraftCorrection {
        id: it.id,
        document_number: it.document_number,
        date: Day(it.date),
        reason: it.reason,
        price_without_vat: it.price_without_vat,
        cancelled: it.cancelled,
        taxes: taxes(it.taxes)?,
        credited: taxes(it.credited)?,
        left: taxes(it.left)?,
        notes: it.notes,
    })
}

fn line(line: server::DraftLine) -> Result<contract::DraftLine, Failure> {
    let product = line.product.map(|it| {
        Ok::<_, Failure>(contract::Product {
            id: it.id,
            code: it.code,
            kind: named(&it.kind)?,
            description: it.description,
            unit: it.unit,
        })
    });
    let vat_correction = line.vat_correction.map(|it| {
        Ok::<_, Failure>(contract::VatCorrection {
            charged_vat_category: named(&it.charged_vat_category)?,
            charged_vat_percent: Decimal(it.charged_vat_percent),
            vat_base: Decimal(it.vat_base),
            charged_vat: Decimal(it.charged_vat),
            due_vat: Decimal(it.due_vat),
        })
    });
    Ok(contract::DraftLine {
        product: product.transpose()?,
        description: line.description,
        quantity: line.quantity.map(Decimal),
        unit_price: line.unit_price.map(Decimal),
        discount_percent: Decimal(line.discount_percent),
        tax_region: line.tax_region,
        vat_category: line.vat_category,
        vat_percent: line.vat_percent.map(Decimal),
        exemption_code: line.exemption_code,
        tax_point_date: line.tax_point_date.map(Day),
        corrects: line.corrects.map(|it| contract::CorrectedLine {
            line_number: it.line_number,
            quantity: Decimal(it.quantity),
            unit_price: Decimal(it.unit_price),
            discount_percent: Decimal(it.discount_percent),
            exemption_mention: it.exemption_mention,
            returned_quantity: Decimal(it.returned_quantity),
            credited_net: Decimal(it.credited_net),
        }),
        units_returned: line.units_returned,
        vat_correction: vat_correction.transpose()?,
    })
}

/// Only invoices. The library refuses this over the draft of a note, which would lose what it corrects.
pub(crate) async fn save_draft(issuer: &Issuer, asked: &Asked) -> Result<Answer, Failure> {
    let contract::SaveDraft {
        series_id,
        date,
        customer,
        lines,
    } = asked.body()?;
    let content = DraftContent {
        series_id,
        date: date.map(|Day(date)| date),
        customer: match customer {
            contract::CustomerChoice::Missing => server::CustomerChoice::Missing,
            contract::CustomerChoice::FinalConsumer => server::CustomerChoice::FinalConsumer,
            contract::CustomerChoice::Record(id) => server::CustomerChoice::Record(id),
        },
        corrects: None,
        lines: lines
            .into_iter()
            .map(written)
            .collect::<Result<_, Failure>>()?,
    };
    let company = asked.company()?;
    let (revision, status) = match asked.revision.ok_or(Code::PreconditionRequired)? {
        // Also when it's asked again, or whoever lost the first answer would get another one.
        Revision::New => (None, StatusCode::CREATED),
        Revision::Read(revision) => (Some(revision), StatusCode::OK),
    };
    let request = server::SaveDraft {
        company,
        session: asked.session()?,
        draft: asked.id()?,
        revision,
        content: &content,
    };
    let saved = issuer.save_draft(request).await;
    let saved = saved.map_err(|error| refused_draft(error, company))?;
    let answer = contract::SavedDraft {
        id: saved.id,
        revision: saved.revision,
        changed_at: saved.changed_at,
    };
    Answer::json_with(status, &answer)
}

fn written(line: contract::SaveDraftLine) -> Result<LineContent, Failure> {
    let text = |it: Option<Decimal>| it.map(|Decimal(text)| text);
    Ok(LineContent {
        product_id: line.product_id,
        description: line.description,
        quantity: text(line.quantity),
        unit_price: text(line.unit_price),
        discount_percent: text(Some(line.discount_percent)),
        tax_region: Some(line.tax_region),
        vat_category: line.vat_category.as_ref().map(name_of).transpose()?,
        vat_percent: text(line.vat_percent),
        exemption_code: line.exemption_code,
        tax_point_date: line.tax_point_date.map(|Day(date)| date),
        // Only in notes.
        corrects_line: None,
        units_returned: None,
        corrects_vat: false,
    })
}

pub(crate) async fn delete_draft(issuer: &Issuer, asked: &Asked) -> Result<Answer, Failure> {
    let company = asked.company()?;
    let Revision::Read(revision) = asked.revision.ok_or(Code::PreconditionRequired)? else {
        // Nobody deletes what can't exist yet.
        return Err(invalid("", FieldCode::Invalid));
    };
    let deleted = issuer.delete_draft(company, asked.session()?, asked.id()?, revision);
    let deleted = deleted.await;
    deleted.map_err(|error| refused_draft(error, company))?;
    Ok(Answer::nothing())
}

pub(crate) async fn check_draft(issuer: &Issuer, asked: &Asked) -> Result<Answer, Failure> {
    let company = asked.company()?;
    let check = issuer.check_draft(company, asked.session()?, asked.id()?);
    let check = check.await.map_err(|error| refused_draft(error, company))?;
    let (saved, shown) = (check.draft.saved, check.draft.shown);
    let totals = check.totals.map(|it| {
        let taxes = it.taxes.into_iter().map(tax);
        Ok::<_, Failure>(contract::Totals {
            taxes: taxes.collect::<Result<_, _>>()?,
            net: Decimal(it.net),
            vat: Decimal(it.vat),
            gross: Decimal(it.gross),
        })
    });
    Answer::json(&contract::DraftCheck {
        revision: saved.revision,
        fingerprint: shown.fingerprint(),
        // It always has one of the two.
        date: Day(shown.date.or(shown.today).unwrap_or_default()),
        problems: fields(check.problems),
        warnings: fields(check.warnings),
        to_confirm: to_confirm(&check.to_confirm),
        totals: totals.transpose()?,
    })
}

/// Asking again gives the same document. A refusal is only about this request, and one that comes after the
/// document exists is always `internal_error`, which makes the screens look for it.
pub(crate) async fn issue_draft(issuer: &Issuer, asked: &Asked) -> Result<Answer, Failure> {
    let contract::IssueDraft {
        fingerprint,
        confirmed: warnings,
    } = asked.body()?;
    let company = asked.company()?;
    let request = IssueRequest {
        company,
        session: asked.session()?,
        draft: asked.id()?,
        seen: &fingerprint,
        confirmed: &confirmed(&warnings),
    };
    let mut issued = issuer.issue(request).await;
    if let Err(error) = &issued
        && is_about_the_draft(error)
    {
        match why_not(issuer, request).await {
            Some(why) => return Err(why),
            // Someone else corrected it and issued it a moment ago.
            None => issued = issuer.issue(request).await,
        }
    }
    issued.map_err(|error| refused(error, company))?;
    // Apart, because it also has what changed since it was issued.
    let shown = issuer.document(company, request.session, request.draft);
    let shown = shown.await.map_err(|error| {
        // Only for the log, if the company has just stopped.
        let _ = refused(error, company);
        Failure::internal("it was issued, but can't be shown now")
    })?;
    Answer::json(&document(shown)?)
}

/// Everything that is wrong with a draft that was refused. `None` if it's a document by now.
async fn why_not(issuer: &Issuer, request: IssueRequest<'_>) -> Option<Failure> {
    let IssueRequest {
        company,
        session,
        draft,
        ..
    } = request;
    let check = match issuer.check_draft(company, session, draft).await {
        Ok(check) => check,
        Err(DraftError::Issued) => return None,
        Err(error) => return Some(refused_draft(error, company)),
    };
    // What is wrong now is in another draft, and not in the one that the person saw.
    if check.draft.shown.fingerprint() != request.seen {
        return Some(Code::DraftChanged.into());
    }
    let mut errors = fields(check.problems);
    if errors.is_empty() {
        errors.push(FieldProblem::in_field("", FieldCode::Refused));
    }
    let problem = Problem {
        errors,
        ..Code::InvalidDraft.into()
    };
    Some(problem.into())
}
