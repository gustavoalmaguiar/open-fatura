// SPDX-License-Identifier: AGPL-3.0-or-later
use crate::document::{DocumentLine, DocumentTax, MotorLine, sha256, vat_only_line};
use crate::issue::{CorrectionError, FINAL_CONSUMER_NIF, IssueError};
use crate::paid::Paid;
use open_fatura_motor::saft::{InvoiceType, SaftError};
use open_fatura_motor::{
    Credited, Decimal, ExemptionReason, Left, Line, LineTax, TaxRegion, Totals, TotalsError,
    VatCategory, credit_note_totals, parse_decimal, totals,
};
use serde::{Deserialize, Serialize};
use sqlx::Row;
use sqlx::postgres::{PgConnection, PgRow};
use sqlx::types::Json;
use uuid::Uuid;

/// A draft, with everything that would go from the company, the customer and the products to the
/// document. Amounts are text, so that they stay exact.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Draft {
    pub series_id: Uuid,
    /// `None` for the day in which it's issued.
    pub date: Option<String>,
    /// The day that the document would have now, if there is no date. The fingerprint changes with it,
    /// so nobody issues a document with another date than the one they saw. Drafts with a date don't
    /// have it, and keep the fingerprint they always had.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub today: Option<String>,
    pub cash_vat: bool,
    /// `None` for a final consumer, or if nobody chose it yet.
    pub customer: Option<DraftCustomer>,
    /// Nobody chose the customer yet, so it can't be issued. A final consumer has to be chosen too.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub customer_missing: bool,
    /// The invoice that a credit or debit note corrects. `None` in an invoice.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub corrects: Option<DraftCorrection>,
    /// The invoice that was wrong, in the one that takes its place. Nobody saves such a draft: it only exists while
    /// the two documents are issued.
    #[serde(skip)]
    pub replaces: Option<Replaced>,
    pub lines: Vec<DraftLine>,
    /// What was already received. Drafts without it keep the fingerprint they always had.
    #[serde(default, skip_serializing_if = "Paid::is_empty")]
    pub paid: Paid,
}

/// The invoice that another one replaces, and the credit note that took what was left of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Replaced {
    pub id: Uuid,
    pub document_number: String,
    pub date: String,
    pub note: Uuid,
    /// The notes before that one that only undid the invoice.
    pub undone: Vec<Uuid>,
    /// Of the first invoice of this sale, if the wrong one had already taken the place of another.
    pub first_date: String,
    /// What each line of the new invoice copies from the one of the wrong invoice. The record of the product may have
    /// changed since then.
    pub lines: Vec<ReplacedLine>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplacedLine {
    pub product: DraftProduct,
    /// As it was printed in the invoice, or in the note that corrected its VAT.
    pub exemption_mention: Option<String>,
}

/// The invoice of a note, and what other notes already took from it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DraftCorrection {
    pub id: Uuid,
    pub document_number: String,
    pub date: String,
    /// The last time that it, one of its notes or one of their cancellations was saved, in seconds
    /// since 1970 (UTC).
    pub last_saved_at: i64,
    /// Why it's being corrected. It goes in SAF-T.
    pub reason: Option<String>,
    /// Someone says that the price was agreed or announced without VAT.
    pub price_without_vat: bool,
    pub cancelled: bool,
    pub taxes: Vec<DocumentTax>,
    /// The sum of the credit notes that still count, without the ones that correct only the VAT.
    pub credited: Vec<DocumentTax>,
    /// What's left at each rate, after the credit notes and the corrections of VAT.
    pub left: Vec<DocumentTax>,
    /// The numbers of all the notes that still count. One that adds something doesn't show above.
    pub notes: Vec<String>,
    /// What the engine needs to give this note the cents of the ones before it. Empty in a debit note. It
    /// isn't in the fingerprint, which already changes with the notes above.
    #[serde(skip)]
    pub(crate) so_far: Left,
}

/// The line of the invoice that a line of a note corrects.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CorrectedLine {
    pub line_number: u16,
    pub quantity: String,
    pub unit_price: String,
    pub discount_percent: String,
    pub exemption_mention: Option<String>,
    /// The units that came back, in the credit notes that still count.
    pub returned_quantity: String,
    /// What those notes took from the line, without VAT and not rounded.
    pub credited_net: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DraftCustomer {
    pub id: Uuid,
    pub code: String,
    pub nif: Option<String>,
    pub name: String,
    pub address: String,
    pub city: String,
    pub postal_code: String,
    pub country: String,
    /// It doesn't go to the document, and it isn't part of the fingerprint: it only changes the
    /// warnings.
    #[serde(default, skip_serializing)]
    pub is_taxable_person: Option<bool>,
    /// Whether part of the record is already locked. It isn't part of the fingerprint either.
    #[serde(default, skip_serializing)]
    pub has_documents: bool,
}

/// Someone may still be writing it, so most of it can be missing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DraftLine {
    pub product: Option<DraftProduct>,
    /// `None` for the description of the product.
    pub description: Option<String>,
    pub quantity: Option<String>,
    pub unit_price: Option<String>,
    pub discount_percent: String,
    pub tax_region: String,
    pub vat_category: Option<String>,
    pub vat_percent: Option<String>,
    pub exemption_code: Option<String>,
    /// `None` for the date of the document.
    pub tax_point_date: Option<String>,
    /// Only in notes, and `None` until someone says it. A debit note never returns units.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub units_returned: Option<bool>,
    /// Only in notes. Then the product and the tax are the ones of this line.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub corrects: Option<CorrectedLine>,
    /// Only in lines that correct just the VAT. The tax above is the one the line should have had.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vat_correction: Option<VatCorrection>,
    /// Which values the program filled in, and for whom. It doesn't go to the document, and it isn't part of the
    /// fingerprint: whoever reviews the draft already sees the values. Never in a note.
    #[serde(default, skip_serializing)]
    pub proposed: Option<ProposedValues>,
}

/// The values of a line that the program filled in, and nobody wrote. They can be `true` before there is a value,
/// while someone still has to choose between two.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProposedValues {
    /// `None` for nobody in particular, as with a final consumer.
    pub customer_id: Option<Uuid>,
    pub price: bool,
    /// The region, the category, the rate and the reason for not having any.
    pub vat: bool,
    pub discount: bool,
}

/// What a line that corrects only the VAT changes. The database works it out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VatCorrection {
    pub charged_vat_category: String,
    pub charged_vat_percent: String,
    /// What's left of the line, without VAT.
    pub vat_base: String,
    pub charged_vat: String,
    pub due_vat: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DraftProduct {
    pub id: Uuid,
    pub code: String,
    pub kind: String,
    pub description: String,
    pub unit: String,
}

/// An amount that the database worked out. It can have more digits than a `Decimal`, and then the last ones go.
/// They are zeros, or far below a cent.
pub(crate) fn added_up(text: &str) -> Option<Decimal> {
    parse_decimal(text).or_else(|| {
        let (whole, fraction) = text.split_once('.')?;
        let shorter = (1..fraction.len())
            .rev()
            .filter_map(|end| fraction.get(..end));
        shorter
            .map(|fraction| format!("{whole}.{fraction}"))
            .find_map(|text| parse_decimal(&text))
    })
}

/// What the credit notes that count took from an invoice at each rate, and what they left.
pub(crate) async fn so_far(tx: &mut PgConnection, invoice: Uuid) -> Result<Left, sqlx::Error> {
    let rows = sqlx::query(
        "select c.tax_region, c.vat_category, array[
             c.vat_percent, c.net, c.base, c.vat, c.net_left, c.base_left, c.vat_left
         ]::text[] as amounts
         from credited_so_far($1, null) c",
    )
    .bind(invoice)
    .fetch_all(&mut *tx)
    .await?;
    let read = |row: PgRow| {
        let invalid = |what: &str| sqlx::Error::Decode(format!("not {what}").into());
        let region: String = row.try_get("tax_region")?;
        let category: String = row.try_get("vat_category")?;
        let amounts: Vec<String> = row.try_get("amounts")?;
        let amounts: Option<Vec<_>> = amounts.iter().map(|it| parse_decimal(it)).collect();
        let amounts = amounts.and_then(|it| <[_; 7]>::try_from(it).ok());
        let [vat_percent, net, base, vat, net_left, base_left, vat_left] =
            amounts.ok_or_else(|| invalid("an amount"))?;
        Ok(Credited {
            tax: LineTax {
                tax_region: TaxRegion::from_code(&region).ok_or_else(|| invalid("a region"))?,
                vat_category: VatCategory::from_code(&category)
                    .ok_or_else(|| invalid("a kind of VAT"))?,
                vat_percent,
            },
            net,
            base,
            vat,
            net_left,
            base_left,
            vat_left,
        })
    };
    let taxes = rows
        .into_iter()
        .map(read)
        .collect::<Result<_, sqlx::Error>>()?;
    let gross: String = sqlx::query_scalar("select gross_left($1, null)::text")
        .bind(invoice)
        .fetch_one(tx)
        .await?;
    let invalid = || sqlx::Error::Decode("not an amount".into());
    Ok(Left {
        taxes,
        gross: parse_decimal(&gross).ok_or_else(invalid)?,
    })
}

impl Draft {
    /// Changes if anything above does. Whoever issues sends the one of the draft they saw, so that
    /// nobody issues something else that was saved in the meantime.
    pub fn fingerprint(&self) -> String {
        sha256(self)
    }

    /// The fields of a line with a value that the program filled in for another customer. A sale to one customer
    /// could otherwise have the price of another. A field that is still empty is already refused for that.
    pub(crate) fn proposed_to_another(&self, line: &DraftLine) -> Vec<&'static str> {
        let customer = self.customer.as_ref().map(|it| it.id);
        let Some(proposed) = line.proposed.filter(|it| it.customer_id != customer) else {
            return Vec::new();
        };
        let fields = [
            (proposed.price && line.unit_price.is_some(), "unit_price"),
            (proposed.vat && line.vat_category.is_some(), "vat_category"),
            (proposed.discount, "discount_percent"),
        ];
        let filled = fields.into_iter().filter(|(is_filled, _)| *is_filled);
        filled.map(|(_, field)| field).collect()
    }

    /// Reads a draft. `None` if it doesn't exist.
    pub(crate) async fn read(
        tx: &mut PgConnection,
        draft: Uuid,
    ) -> Result<Option<Self>, sqlx::Error> {
        let draft: Option<Json<Self>> = sqlx::query_scalar("select shown_draft_json($1)")
            .bind(draft)
            .fetch_one(&mut *tx)
            .await?;
        let Some(Json(mut draft)) = draft else {
            return Ok(None);
        };
        draft.read_so_far(tx).await?;
        Ok(Some(draft))
    }

    /// Reads what the other credit notes took from the invoice, if this is a credit note.
    pub(crate) async fn read_so_far(&mut self, tx: &mut PgConnection) -> Result<(), sqlx::Error> {
        let Some(invoice) = &mut self.corrects else {
            return Ok(());
        };
        // A debit note takes nothing.
        let is_credit: bool = sqlx::query_scalar(
            "select coalesce((
                 select kind = 'NC' from series where company_id = current_company() and id = $1
             ), false)",
        )
        .bind(self.series_id)
        .fetch_one(&mut *tx)
        .await?;
        if is_credit {
            invoice.so_far = so_far(tx, invoice.id).await?;
        }
        Ok(())
    }

    /// What the document would charge.
    pub(crate) fn totals(&self, lines: &[MotorLine]) -> Result<Totals, TotalsError> {
        match &self.corrects {
            Some(invoice) if !invoice.so_far.taxes.is_empty() => {
                credit_note_totals(lines, &invoice.so_far)
            }
            _ => totals(lines),
        }
    }

    /// If this is a note, every line has to correct one of the invoice (Despacho n.º 8632/2014, 1.4),
    /// and it has to say why (Portaria n.º 302/2016, annex I, 4.1.4.19.10.2).
    pub(crate) fn check_corrections(&self) -> Result<(), IssueError> {
        let Some(invoice) = &self.corrects else {
            return Ok(());
        };
        if self.lines.iter().any(|line| line.corrects.is_none()) {
            return Err(SaftError::InvalidField("References").into());
        }
        // SAF-T takes spaces, but they don't say why.
        if invoice.reason.as_deref().unwrap_or("").trim().is_empty() {
            return Err(SaftError::InvalidField("Reason").into());
        }
        self.check_vat_corrections()
    }

    /// What the engine would refuse without saying why. The database checks the same, but only once
    /// there is a document.
    pub(crate) fn check_vat_corrections(&self) -> Result<(), IssueError> {
        let refuse = |why| Err(IssueError::CannotCorrect(why));
        if !self.corrects_vat() {
            return Ok(());
        }
        let (mut changes, mut is_known) = (false, true);
        for line in &self.lines {
            let Some(correction) = &line.vat_correction else {
                continue;
            };
            let percent = line.vat_percent.as_deref().and_then(parse_decimal);
            if percent.is_some() && percent == parse_decimal(&correction.charged_vat_percent) {
                return refuse(CorrectionError::SameRate);
            }
            // The rounding can hide the difference in a cheap line, but not in all of them.
            changes |= parse_decimal(&correction.charged_vat) != parse_decimal(&correction.due_vat);
            is_known &= percent.is_some();
        }
        if is_known && !changes {
            return refuse(CorrectionError::ChangesNothing);
        }
        Ok(())
    }

    /// Whether a series of this kind can have the correction of VAT, if this is one.
    pub(crate) fn check_vat_note(&self, kind: &str) -> Result<(), IssueError> {
        let refuse = |why| Err(IssueError::CannotCorrect(why));
        let is_credit = kind == InvoiceType::CreditNote.code();
        for line in &self.lines {
            let Some(correction) = &line.vat_correction else {
                continue;
            };
            let due = line.vat_percent.as_deref().and_then(parse_decimal);
            if (due < parse_decimal(&correction.charged_vat_percent)) != is_credit {
                return refuse(CorrectionError::OtherKindOfNote);
            }
        }
        let confirmed = self
            .corrects
            .as_ref()
            .is_some_and(|it| it.price_without_vat);
        if self.charges_final_consumer(kind) && !confirmed {
            return refuse(CorrectionError::VatInPrice);
        }
        Ok(())
    }

    /// Whether it asks a customer without a NIF for VAT that was missing. `number` can be just the
    /// type of the document.
    pub(crate) fn charges_final_consumer(&self, number: &str) -> bool {
        let is_debit = number.split(' ').next() == Some(InvoiceType::DebitNote.code());
        let nif = self.customer.as_ref().and_then(|it| it.nif.as_deref());
        is_debit && self.corrects_vat() && nif.is_none_or(|nif| nif == FINAL_CONSUMER_NIF)
    }

    /// Whether some line corrects only the VAT.
    pub(crate) fn corrects_vat(&self) -> bool {
        self.lines.iter().any(|line| line.vat_correction.is_some())
    }

    /// The lines for the engine, or the SAF-T name of what is missing or isn't valid.
    pub(crate) fn motor_lines(&self) -> Result<Vec<MotorLine>, SaftError> {
        self.lines.iter().map(Self::motor_line).collect()
    }

    pub(crate) fn motor_line(line: &DraftLine) -> Result<MotorLine, SaftError> {
        let decimal = |value: Option<&str>, field| {
            value
                .and_then(parse_decimal)
                .ok_or(SaftError::InvalidField(field))
        };
        let tax_region = TaxRegion::from_code(&line.tax_region)
            .ok_or(SaftError::InvalidField("TaxCountryRegion"))?;
        let vat_category = line
            .vat_category
            .as_deref()
            .and_then(VatCategory::from_code)
            .ok_or(SaftError::InvalidField("TaxCode"))?;
        let vat_percent = decimal(line.vat_percent.as_deref(), "TaxPercentage")?;
        if let Some(correction) = &line.vat_correction {
            let due = LineTax {
                tax_region,
                vat_category,
                vat_percent,
            };
            let quantity = line.quantity.as_deref().unwrap_or_default();
            return vat_only_line(quantity, due, correction);
        }
        Ok(MotorLine::Sale(Line {
            quantity: decimal(line.quantity.as_deref(), "Quantity")?,
            unit_price: decimal(line.unit_price.as_deref(), "UnitPrice")?,
            discount_percent: decimal(Some(&line.discount_percent), "SettlementAmount")?,
            tax_region,
            vat_category,
            vat_percent,
        }))
    }

    /// The invoice that its lines come from, if someone already issued them.
    pub(crate) fn copied_from(&self) -> Option<Uuid> {
        let replaced = self.replaces.as_ref().map(|it| it.id);
        self.corrects.as_ref().map(|it| it.id).or(replaced)
    }

    /// The lines of a document with this date.
    pub(crate) fn document_lines(&self, date: &str) -> Result<Vec<DocumentLine>, SaftError> {
        (1..)
            .zip(&self.lines)
            .map(|(line_number, line)| {
                let copied = self
                    .replaces
                    .as_ref()
                    .and_then(|it| it.lines.get(usize::from(line_number).checked_sub(1)?));
                let required = |value: &Option<String>, field| {
                    value.clone().ok_or(SaftError::InvalidField(field))
                };
                let product = line.product.as_ref();
                let product = product.ok_or(SaftError::InvalidField("ProductCode"))?;
                let description = line.description.as_ref().unwrap_or(&product.description);
                let exemption_code = line.exemption_code.clone();
                let corrects = self.corrects.as_ref().zip(line.corrects.as_ref());
                let vat = line.vat_correction.as_ref();
                let exemption_mention = match corrects {
                    // As it was printed in the invoice, or in the note that corrected its VAT.
                    Some((_, original)) if vat.is_none() => original.exemption_mention.clone(),
                    None if copied.is_some() => copied.and_then(|it| it.exemption_mention.clone()),
                    _ => exemption_code
                        .as_deref()
                        .and_then(ExemptionReason::from_code)
                        .map(|reason| reason.mention().to_string()),
                };
                Ok(DocumentLine {
                    line_number,
                    product_id: product.id,
                    product_code: product.code.clone(),
                    product_kind: product.kind.clone(),
                    product_description: product.description.clone(),
                    description: description.clone(),
                    unit: product.unit.clone(),
                    quantity: required(&line.quantity, "Quantity")?,
                    unit_price: required(&line.unit_price, "UnitPrice")?,
                    discount_percent: line.discount_percent.clone(),
                    tax_region: line.tax_region.clone(),
                    vat_category: required(&line.vat_category, "TaxCode")?,
                    vat_percent: required(&line.vat_percent, "TaxPercentage")?,
                    exemption_mention,
                    exemption_code,
                    // Also in notes, as in the demo file of the AT (1N 8/00001).
                    tax_point_date: line.tax_point_date.clone().unwrap_or(date.to_string()),
                    corrects_document_id: corrects.map(|(invoice, _)| invoice.id),
                    corrects_document_number: corrects
                        .map(|(invoice, _)| invoice.document_number.clone()),
                    corrects_line: corrects.map(|(_, original)| original.line_number),
                    correction_reason: corrects.and_then(|(invoice, _)| invoice.reason.clone()),
                    units_returned: corrects.map(|_| line.units_returned.unwrap_or(false)),
                    charged_vat_category: vat.map(|it| it.charged_vat_category.clone()),
                    charged_vat_percent: vat.map(|it| it.charged_vat_percent.clone()),
                    vat_base: vat.map(|it| it.vat_base.clone()),
                    charged_vat: vat.map(|it| it.charged_vat.clone()),
                    due_vat: vat.map(|it| it.due_vat.clone()),
                    corrects_after: vat
                        .and(self.corrects.as_ref())
                        .map(|invoice| invoice.notes.clone()),
                })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Someone may be looking at a draft while the program is updated, and would have to see it again
    /// if this changed.
    #[test]
    fn the_fingerprint_of_a_draft_with_a_date_never_changes() {
        let text = |value: &str| value.to_string();
        let line = DraftLine {
            product: Some(DraftProduct {
                id: Uuid::from_u128(3),
                code: text("P1"),
                kind: text("S"),
                description: text("Consultoria"),
                unit: text("h"),
            }),
            description: None,
            quantity: Some(text("1.50")),
            unit_price: Some(text("10")),
            discount_percent: text("0"),
            tax_region: text("PT"),
            vat_category: Some(text("NOR")),
            vat_percent: Some(text("23")),
            exemption_code: None,
            tax_point_date: None,
            units_returned: None,
            corrects: None,
            vat_correction: None,
            proposed: None,
        };
        let draft = Draft {
            series_id: Uuid::from_u128(1),
            date: Some(text("2026-03-10")),
            today: None,
            cash_vat: false,
            customer: None,
            customer_missing: false,
            corrects: None,
            replaces: None,
            lines: vec![line],
            paid: Paid::default(),
        };
        assert_eq!(
            draft.fingerprint(),
            "32007d5195c9ab4a168d4851f3429452b71f3dda691e7fd94ebc1cc7dd5bf8a4"
        );
        let customer = DraftCustomer {
            id: Uuid::from_u128(2),
            code: text("C1"),
            nif: Some(text("599999993")),
            name: text("Cliente de Exemplo"),
            address: text("Rua Um"),
            city: text("Porto"),
            postal_code: text("4000-001"),
            country: text("PT"),
            // It doesn't change the fingerprint.
            is_taxable_person: Some(true),
            has_documents: true,
        };
        let draft = Draft {
            customer: Some(customer),
            ..draft
        };
        assert_eq!(
            draft.fingerprint(),
            "36486262886fcdbcfdc050f4f80c2d9e204a692abe2d697f0ff2d1b1b140af68"
        );
    }
}
