// SPDX-License-Identifier: AGPL-3.0-or-later
//! Drafts, and turning one into a document. docs/contrato.md says what the screens do when an answer gets
//! lost, and it only works because nothing here says that a document wasn't issued without knowing it.

use crate::answer::{Answer, Failure, invalid};
use crate::asked::{Asked, Revision};
use crate::documents::{amounts, document, known, named, settled, tax};
use crate::records::{USUAL_PAGE, name_of};
use crate::refusals::{
    confirmed, fields, is_about_the_draft, refused, refused_draft, refused_note, to_confirm,
};
use axum::http::StatusCode;
use open_fatura_servidor as server;
use open_fatura_servidor::{
    DraftContent, DraftError, IssueRequest, Issuer, LineContent, NoteChange, NoteContent,
    NoteCorrection, NoteLine, NoteVatLine, Page, known_name,
};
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
        customer_name: it.customer_name.and_then(known_name),
        customer_nif: it.customer_nif,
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
    let server::OpenDraft {
        saved,
        shown,
        correction: choice,
    } = open;
    // Another program can write a category that isn't in the contract. The rest of the draft still shows.
    let choice = choice.and_then(|it| chosen(it).ok());
    let corrects = shown.corrects.clone();
    let corrects = corrects.map(|it| correction(it, choice)).transpose()?;
    let lines = shown.lines.iter().cloned().map(line);
    let paid = shown.paid.clone();
    let payments = paid.payments.into_iter().map(|it| contract::DraftPayment {
        mechanism: it.mechanism,
        amount: it.amount.map(Decimal),
        date: it.date.map(Day),
    });
    let withholdings = paid.withholdings.into_iter();
    let withholdings = withholdings.map(|it| contract::DraftWithholding {
        kind: it.kind,
        description: it.description,
        amount: it.amount.map(Decimal),
    });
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
        payments: payments.collect(),
        withholdings: withholdings.collect(),
        waives_withholding: paid.waives_withholding,
        date: shown.date.map(Day),
        today: shown.today.map(Day),
        customer: shown.customer.map(|it| contract::Customer {
            id: it.id,
            code: it.code,
            nif: it.nif,
            name: known_name(it.name),
            address: known(it.address),
            city: known(it.city),
            postal_code: known(it.postal_code),
            country: known(it.country),
            is_taxable_person: it.is_taxable_person,
        }),
        customer_missing: shown.customer_missing,
    })
}

fn correction(
    it: server::DraftCorrection,
    choice: Option<contract::NoteCorrection>,
) -> Result<contract::DraftCorrection, Failure> {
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
        correction: choice,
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
        proposed: line.proposed.map(|it| contract::ProposedValues {
            customer_id: it.customer_id,
            price: it.price,
            vat: it.vat,
            discount: it.discount,
        }),
    })
}

/// Only invoices. The library refuses this over the draft of a note, which would lose what it corrects.
pub(crate) async fn save_draft(issuer: &Issuer, asked: &Asked) -> Result<Answer, Failure> {
    let contract::SaveDraft {
        series_id,
        date,
        customer,
        lines,
        payments,
        withholdings,
        waives_withholding,
    } = asked.body()?;
    let payments = payments.into_iter().map(|it| {
        Ok(server::DraftPayment {
            mechanism: it.mechanism.as_ref().map(name_of).transpose()?,
            amount: text(it.amount),
            date: it.date.map(|Day(date)| date),
        })
    });
    let withholdings = withholdings.into_iter().map(|it| {
        Ok(server::DraftWithholding {
            kind: it.kind.as_ref().map(name_of).transpose()?,
            description: it.description,
            amount: text(it.amount),
        })
    });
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
        paid: server::Paid {
            payments: payments.collect::<Result<_, Failure>>()?,
            withholdings: withholdings.collect::<Result<_, Failure>>()?,
            waives_withholding,
        },
    };
    let company = asked.company()?;
    let (revision, status) = had(asked)?;
    let request = server::SaveDraft {
        company,
        session: asked.session()?,
        draft: asked.id()?,
        revision,
        content: &content,
    };
    let saved = issuer.save_draft(request).await;
    saved_draft(
        status,
        saved.map_err(|error| refused_draft(error, company))?,
    )
}

/// The revision that they had, and what to answer.
fn had(asked: &Asked) -> Result<(Option<i64>, StatusCode), Failure> {
    Ok(match asked.revision.ok_or(Code::PreconditionRequired)? {
        // Also when it's asked again, or whoever lost the first answer would get another one.
        Revision::New => (None, StatusCode::CREATED),
        Revision::Read(revision) => (Some(revision), StatusCode::OK),
    })
}

fn saved_draft(status: StatusCode, saved: server::SavedDraft) -> Result<Answer, Failure> {
    let answer = contract::SavedDraft {
        id: saved.id,
        revision: saved.revision,
        changed_at: saved.changed_at,
    };
    Answer::json_with(status, &answer)
}

/// Only credit and debit notes. The library works out the lines from what is left of the invoice.
pub(crate) async fn save_note(issuer: &Issuer, asked: &Asked) -> Result<Answer, Failure> {
    let contract::SaveNote {
        series_id,
        date,
        invoice_id,
        reason,
        correction: chosen,
    } = asked.body()?;
    let content = NoteContent {
        series_id,
        date: date.map(|Day(date)| date),
        invoice_id,
        reason,
        correction: correction_from(chosen.clone())?,
    };
    let company = asked.company()?;
    let (revision, status) = had(asked)?;
    let request = server::SaveNote {
        company,
        session: asked.session()?,
        draft: asked.id()?,
        revision,
        content: &content,
    };
    let saved = issuer.save_note(request).await;
    let saved = saved.map_err(|error| refused_note(error, company, &chosen))?;
    saved_draft(status, saved)
}

fn text(amount: Option<Decimal>) -> Option<String> {
    amount.map(|Decimal(text)| text)
}

fn correction_from(chosen: contract::NoteCorrection) -> Result<NoteCorrection, Failure> {
    let day = |day: Option<Day>| day.map(|Day(date)| date);
    Ok(match chosen {
        contract::NoteCorrection::Everything(it) => NoteCorrection::Everything {
            units_returned: it.units_returned,
        },
        contract::NoteCorrection::Lines(lines) => {
            let lines = lines.into_iter().map(|line| NoteLine {
                line_number: line.line_number,
                change: match line.change {
                    contract::NoteChange::Returned(it) => NoteChange::Returned {
                        unit_value: text(it.unit_value),
                    },
                    contract::NoteChange::Less(it) => NoteChange::Less { by: text(it.by) },
                    contract::NoteChange::More(it) => NoteChange::More { by: text(it.by) },
                },
                units: text(line.units),
                description: line.description,
                tax_point_date: day(line.tax_point_date),
            });
            NoteCorrection::Lines(lines.collect())
        }
        contract::NoteCorrection::Vat(it) => {
            let lines = it.lines.into_iter().map(|line| {
                Ok(NoteVatLine {
                    line_number: line.line_number,
                    vat_category: line.vat_category.as_ref().map(name_of).transpose()?,
                    vat_percent: text(line.vat_percent),
                    exemption_code: line.exemption_code,
                    description: line.description,
                    tax_point_date: day(line.tax_point_date),
                })
            });
            NoteCorrection::Vat {
                lines: lines.collect::<Result<_, Failure>>()?,
                price_without_vat: it.price_without_vat,
            }
        }
    })
}

/// The other way around, for the screen to show what someone chose.
fn chosen(correction: NoteCorrection) -> Result<contract::NoteCorrection, Failure> {
    Ok(match correction {
        NoteCorrection::Everything { units_returned } => {
            contract::NoteCorrection::Everything(contract::NoteEverything { units_returned })
        }
        NoteCorrection::Lines(lines) => {
            let lines = lines.into_iter().map(|line| contract::NoteLine {
                line_number: line.line_number,
                change: match line.change {
                    NoteChange::Returned { unit_value } => {
                        contract::NoteChange::Returned(contract::NoteReturn {
                            unit_value: unit_value.map(Decimal),
                        })
                    }
                    NoteChange::Less { by } => contract::NoteChange::Less(difference(by)),
                    NoteChange::More { by } => contract::NoteChange::More(difference(by)),
                },
                units: line.units.map(Decimal),
                description: line.description,
                tax_point_date: line.tax_point_date.map(Day),
            });
            contract::NoteCorrection::Lines(lines.collect())
        }
        NoteCorrection::Vat {
            lines,
            price_without_vat,
        } => {
            let lines = lines.into_iter().map(|line| {
                Ok(contract::NoteVatLine {
                    line_number: line.line_number,
                    vat_category: line.vat_category.as_deref().map(named).transpose()?,
                    vat_percent: line.vat_percent.map(Decimal),
                    exemption_code: line.exemption_code,
                    description: line.description,
                    tax_point_date: line.tax_point_date.map(Day),
                })
            });
            contract::NoteCorrection::Vat(contract::NoteVat {
                lines: lines.collect::<Result<_, Failure>>()?,
                price_without_vat,
            })
        }
    })
}

fn difference(by: Option<String>) -> contract::NoteDifference {
    contract::NoteDifference {
        by: by.map(Decimal),
    }
}

fn written(line: contract::SaveDraftLine) -> Result<LineContent, Failure> {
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
        proposed: line.proposed.map(|it| server::ProposedValues {
            customer_id: it.customer_id,
            price: it.price,
            vat: it.vat,
            discount: it.discount,
        }),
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
            lines_add_up: it.lines_add_up,
            totals_add_up: it.totals_add_up,
            settled: it.settled.map(settled),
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
        lines: check.lines.into_iter().map(amounts).collect(),
        totals: totals.transpose()?,
        to_receive: check.to_receive.map(Decimal),
        invoice_after: check.invoice_after.map(|it| contract::InvoiceAfter {
            total: Decimal(it.total),
            outstanding: Decimal(it.outstanding),
            to_return: Decimal(it.to_return),
            withheld: it.withheld.map(Decimal),
            outstanding_in_debit_notes: Decimal(it.outstanding_in_debit_notes),
        }),
    })
}

/// Asking again gives the same document. Nothing is refused after it exists: whoever could issue it hears what they
/// issued, even if someone took them out of the company meanwhile.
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
    let mut issued = issuer.issue_to_show(request).await;
    if let Err(error) = &issued
        && is_about_the_draft(error)
    {
        match why_not(issuer, request).await {
            Some(why) => return Err(why),
            // Someone else corrected it and issued it a moment ago.
            None => issued = issuer.issue_to_show(request).await,
        }
    }
    let shown = issued.map_err(|error| refused(error, company))?;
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
