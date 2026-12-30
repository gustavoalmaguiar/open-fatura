// SPDX-License-Identifier: AGPL-3.0-or-later
use crate::cancel::Cancellation;
use crate::draft::VatCorrection;
use crate::receipt::{ReceiptPayment, sum};
use crate::saft::{decimal, tax};
use open_fatura_motor::saft::{Address, Customer, InvoiceType, SaftError};
use open_fatura_motor::{
    AnyLine, Decimal, DocumentNumber, IssuedDocument, Line, LineTax, SignedFields, TaxSummary,
    Totals, VatOnlyLine, credit_note_alone, line_net, older_credit_note_alone, parse_decimal,
    to_cents, totals,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

/// A document as it was issued. The names are the ones in the database, and amounts are text, so
/// that they stay exact.
///
/// The content hash depends on the names, the order and the format of these fields. Never change
/// them. A new field has to be left out of the JSON in the documents that don't have it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Document {
    pub company_id: Uuid,
    /// The one of the draft it came from.
    pub id: Uuid,
    pub series_id: Uuid,
    pub number: u64,
    /// As it was signed, such as `FT A/1`.
    pub document_number: String,
    pub atcud: String,
    pub date: String,
    /// Local time.
    pub system_entry_date: String,
    /// Seconds since 1970 (UTC).
    pub saved_at: i64,
    pub user_code: String,
    pub cash_vat: bool,
    /// What the header shows. In training series it's who makes the program.
    pub issuer_nif: String,
    pub issuer_name: String,
    pub issuer_address: String,
    pub issuer_city: String,
    pub issuer_postal_code: String,
    /// `None` for a final consumer.
    pub customer_id: Option<Uuid>,
    pub customer_code: String,
    pub customer_nif: String,
    pub customer_name: String,
    pub customer_address: String,
    pub customer_city: String,
    pub customer_postal_code: String,
    pub customer_country: String,
    /// The invoice that was wrong, in the one that was issued in its place. Other documents don't have these four,
    /// and neither does their hash.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub replaces_document_id: Option<Uuid>,
    /// As it was printed, such as `FT A/1`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub replaces_document_number: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub replaces_document_date: Option<String>,
    /// The credit note that took what was left of it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub replaces_note_id: Option<Uuid>,
    /// The credit notes before that one that only undid the wrong invoice.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub replaces_undone_notes: Option<Vec<Uuid>>,
    pub taxes: Vec<DocumentTax>,
    pub net: String,
    pub vat: String,
    pub gross: String,
    /// `true` since the base and the VAT keep up to ten decimal places, and only the total is rounded. Before that, each
    /// rate was rounded to cents, and those documents don't have this. Neither does their hash. Whoever prints one
    /// again gets the same page, so the page can't guess which of the two it was from the amounts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exact_amounts: Option<bool>,
    /// The number and the ATCUD of the document that was lost, if this one took its place (`recover.rs`). The others
    /// don't have this, and neither does their hash.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recovers_number: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recovers_atcud: Option<String>,
    pub signature: String,
    pub key_version: u32,
    pub lines: Vec<DocumentLine>,
    /// Only in an invoice-receipt, as the next two. What came in, which with what was withheld gives the total.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub payments: Vec<ReceiptPayment>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub withholdings: Vec<DocumentWithholding>,
    /// Only `true`, as in [`crate::Receipt::waives_withholding`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waives_withholding: Option<bool>,
    /// SHA-256 of what the paper says, in hexadecimal. The older documents don't have it, and neither does their hash.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sheet_hash: Option<String>,
    /// SHA-256 of everything above, in hexadecimal.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub content_hash: String,
}

/// Tax that the customer kept when paying an invoice-receipt, as in [`crate::ReceiptWithholding`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocumentWithholding {
    /// `IRS`, `IRC` or `IS`.
    pub kind: String,
    /// The law it's based on.
    pub description: String,
    pub amount: String,
}

/// A document, and whether it still counts. Whoever shows or prints a cancelled one has to say that
/// it's cancelled (AT, frequently asked question 2764).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Issued {
    pub document: Document,
    pub cancellation: Option<Cancellation>,
}

/// What the document charges in one region at one VAT rate.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocumentTax {
    pub tax_region: String,
    pub vat_category: String,
    pub vat_percent: String,
    pub base: String,
    pub vat: String,
}

impl DocumentTax {
    pub(crate) fn all(totals: &Totals) -> Vec<Self> {
        let taxes = totals.taxes.iter().map(|tax| Self {
            tax_region: tax.tax_region.code().to_string(),
            vat_category: tax.vat_category.code().to_string(),
            vat_percent: tax.vat_percent.to_string(),
            base: tax.base.to_string(),
            vat: tax.vat.to_string(),
        });
        taxes.collect()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocumentLine {
    pub line_number: u16,
    pub product_id: Uuid,
    pub product_code: String,
    pub product_kind: String,
    pub product_description: String,
    pub description: String,
    pub unit: String,
    pub quantity: String,
    pub unit_price: String,
    pub discount_percent: String,
    pub tax_region: String,
    pub vat_category: String,
    pub vat_percent: String,
    pub exemption_code: Option<String>,
    /// What the document prints to explain why there is no VAT.
    pub exemption_mention: Option<String>,
    pub tax_point_date: String,
    /// What a credit or debit note corrects. Other documents don't have these five, and neither does
    /// their hash.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub corrects_document_id: Option<Uuid>,
    /// As it was printed, such as `FT A/1`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub corrects_document_number: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub corrects_line: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub correction_reason: Option<String>,
    /// Whether the customer gave the units back. If not, only the price changes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub units_returned: Option<bool>,
    /// The rate the line had, in a note that corrects only the VAT. The one it should have had is in
    /// `vat_category` and `vat_percent`. Other documents don't have these six, and neither does their
    /// hash.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub charged_vat_category: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub charged_vat_percent: Option<String>,
    /// What was left of the line in the invoice. It doesn't count for the total of the note.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vat_base: Option<String>,
    /// The VAT of that at the rate it had, and at the one it should have had.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub charged_vat: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub due_vat: Option<String>,
    /// The numbers of the notes over the same invoice that counted at the time.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub corrects_after: Option<Vec<String>>,
}

/// A line of a document, as the engine takes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum MotorLine {
    Sale(Line),
    VatOnly(VatOnlyLine),
}

impl<'a> From<&'a MotorLine> for AnyLine<'a> {
    fn from(line: &'a MotorLine) -> Self {
        match line {
            MotorLine::Sale(line) => Self::Sale(line),
            MotorLine::VatOnly(line) => Self::VatOnly(line),
        }
    }
}

/// What each line shows for its amount. It's the same before and after issuing, and in the PDF.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LineAmounts {
    /// Without VAT. `None` if it can't be calculated, or if the line corrects only the VAT.
    pub net: Option<String>,
    /// Only in a line that corrects just the VAT: what it corrects, whichever way it goes.
    pub corrected_vat: Option<String>,
}

impl LineAmounts {
    /// Of a line that someone is still writing. If it has something wrong, it has no amount.
    pub(crate) fn of(line: &MotorLine) -> Self {
        /// A note can have a line with nothing to correct, but not when it's the only one (docs/duvidas-at.md,
        /// 7.17).
        const CENT: Decimal = Decimal::from_parts(1, 0, 0, false, 2);
        let amount = match line {
            MotorLine::Sale(line) => line_net(line).ok(),
            MotorLine::VatOnly(line) => {
                let alone = VatOnlyLine {
                    vat: line.vat.max(CENT),
                    ..*line
                };
                totals([&alone]).is_ok().then_some(line.vat)
            }
        };
        Self::shown(amount, matches!(line, MotorLine::VatOnly(_)))
    }

    fn shown(amount: Option<Decimal>, corrects_vat: bool) -> Self {
        let amount = amount.map(|it| to_cents(it).to_string());
        match corrects_vat {
            true => Self {
                net: None,
                corrected_vat: amount,
            },
            false => Self {
                net: amount,
                corrected_vat: None,
            },
        }
    }
}

/// What a line that was issued costs or corrects, not rounded. The document exists, so whatever the engine
/// refuses by now, there is still something to show.
fn issued_amount(line: &MotorLine) -> Option<Decimal> {
    match line {
        MotorLine::VatOnly(line) => Some(line.vat),
        MotorLine::Sale(line) => line_net(line).ok().or_else(|| {
            // It loses digits that are far below a cent.
            let paid = Decimal::ONE_HUNDRED.checked_sub(line.discount_percent)?;
            let full = line.quantity.checked_mul(line.unit_price)?;
            full.checked_mul(paid)?.checked_mul(Decimal::new(1, 2))
        }),
    }
}

/// Whether the amounts of the lines, as they show, give the total. Each line is rounded by itself, and the
/// totals only after adding up the lines of each rate, so they can be some cents apart. The lines of a note that
/// corrects only the VAT show that VAT, and the others show what they cost. What a note settles is already
/// said, and has to be exactly what is missing.
pub(crate) fn lines_add_up(
    lines: &[LineAmounts],
    sums: &Totals,
    settled: Option<&Settled>,
) -> bool {
    let corrects_vat = lines.iter().any(|it| it.corrected_vat.is_some());
    let shown = |it: &LineAmounts| {
        let amount = if corrects_vat {
            &it.corrected_vat
        } else {
            &it.net
        };
        parse_decimal(amount.as_deref()?)
    };
    let sum = lines
        .iter()
        .try_fold(Decimal::ZERO, |sum, it| sum.checked_add(shown(it)?));
    let total = to_cents(if corrects_vat { sums.vat } else { sums.net });
    let missing = sum.and_then(|sum| total.checked_sub(sum));
    missing == Some(settled.map_or(Decimal::ZERO, |it| it.cents()[0]))
}

/// The cents of a credit note that come from the ones before it, and not from its lines (docs/duvidas-at.md, 7.1).
/// Below zero if it has less than its lines. If all are zero, they only go from one rate to another.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Settled {
    pub net: String,
    pub vat: String,
    pub gross: String,
}

impl Settled {
    /// Of the base, of the VAT, and of the total.
    fn cents(&self) -> [Decimal; 3] {
        [&self.net, &self.vat, &self.gross].map(|it| parse_decimal(it).unwrap_or_default())
    }
}

/// Whether the amounts that show, each one rounded to cents, give the ones below them: the rates give the base and the
/// VAT, and those two give the total. The total comes from the exact amounts (Despacho n.º 8632/2014, 2.6.7), so whoever
/// adds up what shows can be a cent away. As in the lines, what a note settles is already said.
pub(crate) fn totals_add_up(sums: &Totals, settled: Option<&Settled>) -> bool {
    let of = |amount: fn(&TaxSummary) -> Decimal| {
        let mut rates = sums.taxes.iter().map(|it| to_cents(amount(it)));
        rates.try_fold(Decimal::ZERO, Decimal::checked_add)
    };
    let [net, vat] = [sums.net, sums.vat].map(to_cents);
    let shown = net.checked_add(vat);
    // What it settles in the total, and doesn't show in the other two.
    let settles = settled.map_or(Decimal::ZERO, |it| {
        let [net, vat, gross] = it.cents();
        gross - net - vat
    });
    of(|it| it.base) == Some(net)
        && of(|it| it.vat) == Some(vat)
        && shown.and_then(|it| it.checked_add(settles)) == Some(sums.gross)
}

/// `None` if the totals are what the lines give by themselves. `is_exact` is [`Document::is_exact`]. If it isn't, each
/// rate was rounded by itself.
pub(crate) fn settled(lines: &[MotorLine], sums: &Totals, is_exact: bool) -> Option<Settled> {
    let alone = if is_exact {
        credit_note_alone(lines).ok()?
    } else {
        older_credit_note_alone(lines).ok()?
    };
    if !is_exact && alone == *sums {
        return None;
    }
    let cents = |of: fn(&Totals) -> Decimal| {
        let cents = to_cents(of(sums)).checked_sub(to_cents(of(&alone)))?;
        Some((!cents.is_zero(), cents.to_string()))
    };
    let (net, vat, gross) = (
        cents(|it| it.net)?,
        cents(|it| it.vat)?,
        cents(|it| it.gross)?,
    );
    // A base can move by less than a cent, and nobody sees it.
    (!is_exact || net.0 || vat.0 || gross.0).then_some(Settled {
        net: net.1,
        vat: vat.1,
        gross: gross.1,
    })
}

/// How far the base of a credit note is from what its lines cost, if it's two cents or more. It moves for the totals of
/// all the notes to be the one of the invoice, and almost always by less than a cent (docs/duvidas-at.md, 7.1).
pub(crate) fn base_moves(lines: &[MotorLine], sums: &Totals) -> Option<Decimal> {
    let alone = credit_note_alone(lines).ok()?;
    let moves = sums.net.checked_sub(alone.net)?.abs();
    (moves >= Decimal::new(2, 2)).then(|| to_cents(moves))
}

/// A line that corrects only the VAT. `quantity` and the other amounts are the ones of
/// `vat_to_correct`, in the database.
pub(crate) fn vat_only_line(
    quantity: &str,
    due: LineTax,
    correction: &VatCorrection,
) -> Result<MotorLine, SaftError> {
    let (tax_region, vat_category, vat_percent) = tax(
        due.tax_region.code(),
        &correction.charged_vat_category,
        &correction.charged_vat_percent,
    )?;
    let charged = decimal(&correction.charged_vat, "TaxPayable")?;
    let vat = (charged - decimal(&correction.due_vat, "TaxPayable")?).abs();
    Ok(MotorLine::VatOnly(VatOnlyLine {
        quantity: decimal(quantity, "Quantity")?,
        charged: LineTax {
            tax_region,
            vat_category,
            vat_percent,
        },
        due,
        vat,
    }))
}

/// The SHA-256 of the JSON of something, in hexadecimal.
pub(crate) fn sha256(content: &impl Serialize) -> String {
    // It can't fail, because every field is text or a number. If it did, no hash would match.
    let content = serde_json::to_vec(content).unwrap_or_default();
    let hash = Sha256::digest(content);
    hash.iter().map(|byte| format!("{byte:02x}")).collect()
}

impl DocumentLine {
    fn vat_correction(&self) -> Option<VatCorrection> {
        Some(VatCorrection {
            charged_vat_category: self.charged_vat_category.clone()?,
            charged_vat_percent: self.charged_vat_percent.clone()?,
            vat_base: self.vat_base.clone()?,
            charged_vat: self.charged_vat.clone()?,
            due_vat: self.due_vat.clone()?,
        })
    }

    /// As the engine takes it.
    fn motor_line(&self) -> Result<MotorLine, SaftError> {
        let (tax_region, vat_category, vat_percent) =
            tax(&self.tax_region, &self.vat_category, &self.vat_percent)?;
        if let Some(correction) = self.vat_correction() {
            let due = LineTax {
                tax_region,
                vat_category,
                vat_percent,
            };
            return vat_only_line(&self.quantity, due, &correction);
        }
        Ok(MotorLine::Sale(Line {
            quantity: decimal(&self.quantity, "Quantity")?,
            unit_price: decimal(&self.unit_price, "UnitPrice")?,
            discount_percent: decimal(&self.discount_percent, "SettlementAmount")?,
            tax_region,
            vat_category,
            vat_percent,
        }))
    }

    /// What it costs, or the VAT that it corrects, not rounded. `None` never keeps a document from showing.
    pub(crate) fn amount(&self) -> Option<Decimal> {
        issued_amount(&self.motor_line().ok()?)
    }
}

/// The code in the number of a document, which is also the one in SAF-T.
pub(crate) fn kind_of(document_number: &str) -> Option<InvoiceType> {
    let number = DocumentNumber::parse(document_number).ok()?;
    [
        InvoiceType::Invoice,
        InvoiceType::InvoiceReceipt,
        InvoiceType::CreditNote,
        InvoiceType::DebitNote,
    ]
    .into_iter()
    .find(|kind| kind.code() == number.kind)
}

impl Document {
    /// The number and the date of the invoice that was wrong, in the one that was issued in its place.
    pub(crate) fn replaced(&self) -> Option<(&str, &str)> {
        let number = self.replaces_document_number.as_deref()?;
        Some((number, self.replaces_document_date.as_deref()?))
    }

    pub(crate) fn kind(&self) -> Option<InvoiceType> {
        kind_of(&self.document_number)
    }

    /// Whether an invoice-receipt has all of its total in what was paid and withheld, and the others have nothing.
    pub(crate) fn is_paid_as_it_says(&self) -> bool {
        if self.kind() != Some(InvoiceType::InvoiceReceipt) {
            return self.payments.is_empty()
                && self.withholdings.is_empty()
                && self.waives_withholding.is_none();
        }
        let paid = self.payments.iter().map(|it| &it.amount);
        let all = sum(paid.chain(self.withholdings.iter().map(|it| &it.amount)));
        !self.payments.is_empty() && all.is_some() && all == parse_decimal(&self.gross)
    }

    /// The ones whose number is on its paper.
    pub(crate) fn related(&self) -> Vec<Uuid> {
        let corrected = self.lines.iter().filter_map(|it| it.corrects_document_id);
        let mut related: Vec<_> = corrected.chain(self.replaces_document_id).collect();
        related.sort_unstable();
        related.dedup();
        related
    }

    /// The customer, as SAF-T has it.
    pub(crate) fn customer(&self) -> Customer<'_> {
        Customer {
            id: &self.customer_code,
            tax_id: &self.customer_nif,
            name: &self.customer_name,
            address: Address {
                detail: &self.customer_address,
                city: &self.customer_city,
                postal_code: &self.customer_postal_code,
                country: &self.customer_country,
            },
            // It isn't in any document. The file gets it from the record.
            email: None,
            self_billing: false,
        }
    }

    /// The lines, as the engine takes them.
    pub(crate) fn motor_lines(&self) -> Result<Vec<MotorLine>, SaftError> {
        self.lines.iter().map(DocumentLine::motor_line).collect()
    }

    /// The amount of each line, in the same order.
    pub fn line_amounts(&self) -> Vec<LineAmounts> {
        let amounts = |it: &DocumentLine| LineAmounts::shown(it.amount(), it.charged_vat.is_some());
        self.lines.iter().map(amounts).collect()
    }

    /// Whether what the lines show gives the total that was signed.
    pub fn lines_add_up(&self) -> bool {
        let lines = self.line_amounts();
        let sums = self.motor_totals();
        sums.is_ok_and(|sums| lines_add_up(&lines, &sums, self.settled().as_ref()))
    }

    /// Whether the rates, the base and the VAT, as they show, give the total that was signed.
    pub fn totals_add_up(&self) -> bool {
        self.motor_totals()
            .is_ok_and(|it| totals_add_up(&it, self.settled().as_ref()))
    }

    /// Whether only its total was rounded.
    pub(crate) fn is_exact(&self) -> bool {
        self.exact_amounts == Some(true)
    }

    /// What this note settles. No other kind of document does.
    pub fn settled(&self) -> Option<Settled> {
        let is_credit = self.kind() == Some(InvoiceType::CreditNote);
        let lines = is_credit.then(|| self.motor_lines().ok()).flatten()?;
        settled(&lines, &self.motor_totals().ok()?, self.is_exact())
    }

    /// The totals that were signed. They aren't worked out again (Despacho n.º 8632/2014, 2.6.7).
    pub(crate) fn motor_totals(&self) -> Result<Totals, SaftError> {
        let taxes = self.taxes.iter().map(|it| {
            let (tax_region, vat_category, vat_percent) =
                tax(&it.tax_region, &it.vat_category, &it.vat_percent)?;
            Ok(TaxSummary {
                tax_region,
                vat_category,
                vat_percent,
                base: decimal(&it.base, "NetTotal")?,
                vat: decimal(&it.vat, "TaxPayable")?,
            })
        });
        Ok(Totals {
            taxes: taxes.collect::<Result<_, SaftError>>()?,
            net: decimal(&self.net, "NetTotal")?,
            vat: decimal(&self.vat, "TaxPayable")?,
            gross: decimal(&self.gross, "GrossTotal")?,
        })
    }

    /// The signature only covers the date, the time, the number, the total and the previous
    /// signature. This covers the rest, so that a change made directly in the database shows.
    /// It has no secret, so it doesn't stop someone who also works out the new hash.
    pub(crate) fn hash(&self) -> String {
        let content = Self {
            content_hash: String::new(),
            ..self.clone()
        };
        sha256(&content)
    }

    /// What was signed. `None` if the total isn't a number.
    pub(crate) fn signed(&self) -> Option<IssuedDocument<'_>> {
        Some(IssuedDocument {
            date: &self.date,
            system_entry_date: &self.system_entry_date,
            number: &self.document_number,
            gross: parse_decimal(&self.gross)?,
            signature: &self.signature,
        })
    }

    /// The same, with the signature of the one before it in the series.
    pub(crate) fn signed_after<'a>(
        &'a self,
        previous: Option<&'a str>,
    ) -> Option<SignedFields<'a>> {
        let signed = self.signed()?;
        Some(SignedFields {
            date: signed.date,
            system_entry_date: signed.system_entry_date,
            number: signed.number,
            gross: signed.gross,
            previous_signature: previous,
        })
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use open_fatura_motor::{TaxRegion, TotalsError, VatCategory};

    /// The second note for a unit of each line, as it was issued when each rate was rounded. The cents went from one rate
    /// to another, and its page said so. In a newer note, nobody would see anything.
    #[test]
    fn an_older_note_still_says_that_cents_went_between_rates() {
        let dec = |text: &str| parse_decimal(text).unwrap();
        let line = |price: &str, vat_category, percent: &str| {
            MotorLine::Sale(Line {
                quantity: Decimal::ONE,
                unit_price: dec(price),
                discount_percent: Decimal::ZERO,
                tax_region: TaxRegion::MAINLAND,
                vat_category,
                vat_percent: dec(percent),
            })
        };
        let (normal, intermediate) = (VatCategory::Normal, VatCategory::Intermediate);
        let lines = [
            line("0.333", normal, "23"),
            line("0.335", intermediate, "13"),
        ];
        let tax = |vat_category, percent: &str, base: &str, vat: &str| TaxSummary {
            tax_region: TaxRegion::MAINLAND,
            vat_category,
            vat_percent: dec(percent),
            base: dec(base),
            vat: dec(vat),
        };
        let note = |taxes: [TaxSummary; 2]| Totals {
            taxes: taxes.to_vec(),
            net: dec("0.67"),
            vat: dec("0.12"),
            gross: dec("0.79"),
        };
        let nothing = Settled {
            net: "0.00".into(),
            vat: "0.00".into(),
            gross: "0.00".into(),
        };
        let older = note([
            tax(intermediate, "13", "0.33", "0.05"),
            tax(normal, "23", "0.34", "0.07"),
        ]);
        assert_eq!(settled(&lines, &older, false), Some(nothing));
        let newer = note([
            tax(intermediate, "13", "0.337", "0.04355"),
            tax(normal, "23", "0.333", "0.07645"),
        ]);
        assert_eq!(settled(&lines, &newer, true), None);
        // The amounts can be the same, and the page still isn't.
        assert_eq!(settled(&lines, &older, true), None);
    }

    /// One unit of three, in a credit note of an invoice in cents, and whether its page said that it had a cent more than
    /// its line. The prices are almost half a cent, on either side, so rounding them to ten decimal places first would
    /// change what the page says.
    #[test]
    fn an_older_note_says_the_same_with_the_longest_prices() {
        for (price, base, is_told) in [
            ("111.63499999999996", "111.64", true),
            ("238.01500000000001", "238.02", false),
            ("163.91499999999996", "163.92", true),
            ("170.80500000000001", "170.81", false),
            ("135.71499999999996", "135.72", true),
            ("378.35500000000001", "378.36", false),
            ("180.76499999999996", "180.77", true),
            ("351.24500000000001", "351.25", false),
            ("170.83499999999996", "170.84", true),
            ("368.55500000000001", "368.56", false),
            ("204.21499999999996", "204.22", true),
            ("256.68500000000001", "256.69", false),
            ("154.73499999999996", "154.74", true),
            ("307.38500000000001", "307.39", false),
            ("238.82499999999996", "238.83", true),
            ("111.37500000000001", "111.38", false),
            ("349.23499999999996", "349.24", true),
            ("382.45500000000001", "382.46", false),
            ("326.49499999999996", "326.50", true),
            ("101.75500000000001", "101.76", false),
            ("127.01499999999996", "127.02", true),
            ("45.95500000000001", "45.96", false),
            ("241.31499999999996", "241.32", true),
            ("389.73500000000001", "389.74", false),
            ("41.64499999999996", "41.65", true),
            ("55.44500000000001", "55.45", false),
            ("383.27499999999996", "383.28", true),
            ("340.38500000000001", "340.39", false),
            ("12.13499999999996", "12.14", true),
            ("233.52500000000001", "233.53", false),
            ("182.16499999999996", "182.17", true),
            ("211.27500000000001", "211.28", false),
            ("163.15499999999996", "163.16", true),
            ("274.54500000000001", "274.55", false),
            ("152.73499999999996", "152.74", true),
            ("258.82500000000001", "258.83", false),
            ("49.89499999999996", "49.90", true),
            ("311.25500000000001", "311.26", false),
            ("348.27499999999996", "348.28", true),
            ("63.92500000000001", "63.93", false),
            ("288.01499999999996", "288.02", true),
            ("34.59500000000001", "34.60", false),
            ("171.85499999999996", "171.86", true),
            ("130.01500000000001", "130.02", false),
            ("373.98499999999996", "373.99", true),
            ("21.25500000000001", "21.26", false),
            ("370.08499999999996", "370.09", true),
            ("223.92500000000001", "223.93", false),
            ("356.65499999999996", "356.66", true),
            ("337.97500000000001", "337.98", false),
            ("349.15499999999996", "349.16", true),
            ("367.33500000000001", "367.34", false),
            ("89.09499999999996", "89.10", true),
            ("197.23500000000001", "197.24", false),
            ("38.14499999999996", "38.15", true),
            ("193.41500000000001", "193.42", false),
            ("183.53499999999996", "183.54", true),
            ("139.42500000000001", "139.43", false),
            ("326.51499999999996", "326.52", true),
            ("346.09500000000001", "346.10", false),
        ] {
            let dec = |text: &str| parse_decimal(text).unwrap();
            let line = Line {
                quantity: Decimal::ONE,
                unit_price: dec(price),
                discount_percent: Decimal::ZERO,
                tax_region: TaxRegion::MAINLAND,
                vat_category: VatCategory::Exempt,
                vat_percent: Decimal::ZERO,
            };
            let tax = TaxSummary {
                tax_region: TaxRegion::MAINLAND,
                vat_category: VatCategory::Exempt,
                vat_percent: Decimal::ZERO,
                base: dec(base),
                vat: dec("0.00"),
            };
            let sums = Totals {
                taxes: vec![tax],
                net: dec(base),
                vat: dec("0.00"),
                gross: dec(base),
            };
            let told = settled(&[MotorLine::Sale(line)], &sums, false);
            let told = told.map(|it| [it.net, it.vat]);
            let expected = is_told.then(|| ["0.01".to_string(), "0.00".to_string()]);
            assert_eq!(told, expected, "{price}");
        }
    }

    /// Each amount shows rounded, and the total comes from the exact ones.
    #[test]
    fn says_whether_the_totals_that_show_add_up() {
        let dec = |text: &str| parse_decimal(text).unwrap();
        let tax = |base: &str, vat: &str| TaxSummary {
            tax_region: TaxRegion::MAINLAND,
            vat_category: VatCategory::Normal,
            vat_percent: dec("23"),
            base: dec(base),
            vat: dec(vat),
        };
        for (rates, expected) in [
            (&[("10.00", "2.30")][..], true),
            (&[("105.015", "24.15345")], true),
            // 0.34 and 0.08 show as 0.42, and the total is 0.41.
            (&[("0.335", "0.07705")], false),
            // The bases show 4.49 each, and together 8.97.
            (&[("4.485", "1.00"), ("4.485", "1.00")], false),
            // And here only the VAT does.
            (&[("1.00", "0.115"), ("1.00", "0.115")], false),
        ] {
            let taxes: Vec<_> = rates.iter().map(|it| tax(it.0, it.1)).collect();
            let net = taxes.iter().map(|it| it.base).sum();
            let vat = taxes.iter().map(|it| it.vat).sum();
            let gross = to_cents(net + vat);
            let sums = Totals {
                taxes,
                net,
                vat,
                gross,
            };
            assert_eq!(totals_add_up(&sums, None), expected, "{rates:?}");
        }
    }

    /// A document that was issued always shows, even with a line that the engine would now refuse.
    #[test]
    fn an_issued_line_has_an_amount_even_if_the_engine_refuses_it() {
        let line = |quantity: &str, unit_price: &str| {
            MotorLine::Sale(Line {
                quantity: parse_decimal(quantity).unwrap(),
                unit_price: parse_decimal(unit_price).unwrap(),
                discount_percent: Decimal::TEN,
                tax_region: TaxRegion::from_code("PT").unwrap(),
                vat_category: VatCategory::from_code("NOR").unwrap(),
                vat_percent: Decimal::from(23),
            })
        };
        let long = line("1.23456789012345678", "2.34567890123456789");
        assert_eq!(LineAmounts::of(&long), LineAmounts::default());
        // 2.8959 less 10%.
        let shown = issued_amount(&long).map(to_cents);
        assert_eq!(shown.unwrap().to_string(), "2.61");
        let largest = Decimal::MAX.to_string();
        assert_eq!(issued_amount(&line(&largest, &largest)), None);
    }

    /// If this fails, no document issued before the change matches its hash any more, and every
    /// company stops. Fix the code, not the test.
    #[test]
    fn the_hash_of_a_document_never_changes() {
        let text = |value: &str| value.to_string();
        let line = DocumentLine {
            line_number: 1,
            product_id: Uuid::from_u128(3),
            product_code: text("P1"),
            product_kind: text("S"),
            product_description: text("Consultoria"),
            description: text("Reuniões \"A\""),
            unit: text("h"),
            quantity: text("1.50"),
            unit_price: text("10"),
            discount_percent: text("0"),
            tax_region: text("PT"),
            vat_category: text("ISE"),
            vat_percent: text("0"),
            exemption_code: Some(text("M07")),
            exemption_mention: Some(text("Isento artigo 9.º do CIVA")),
            tax_point_date: text("2026-03-10"),
            corrects_document_id: None,
            corrects_document_number: None,
            corrects_line: None,
            correction_reason: None,
            units_returned: None,
            charged_vat_category: None,
            charged_vat_percent: None,
            vat_base: None,
            charged_vat: None,
            due_vat: None,
            corrects_after: None,
        };
        let taxed = DocumentLine {
            line_number: 2,
            vat_category: text("NOR"),
            vat_percent: text("23"),
            exemption_code: None,
            exemption_mention: None,
            ..line.clone()
        };
        let document = Document {
            company_id: Uuid::from_u128(4),
            id: Uuid::from_u128(1),
            series_id: Uuid::from_u128(2),
            number: 1,
            document_number: text("FT A/1"),
            atcud: text("AAAA1111-1"),
            date: text("2026-03-10"),
            system_entry_date: text("2026-03-10T15:00:00"),
            saved_at: 1_773_154_800,
            user_code: text("ana"),
            cash_vat: false,
            issuer_nif: text("599999993"),
            issuer_name: text("Produtor"),
            issuer_address: text("Rua"),
            issuer_city: text("Lisboa"),
            issuer_postal_code: text("1000-001"),
            customer_id: None,
            customer_code: text("Consumidor final"),
            customer_nif: text("999999990"),
            customer_name: text("Consumidor final"),
            customer_address: text("Desconhecido"),
            customer_city: text("Desconhecido"),
            customer_postal_code: text("Desconhecido"),
            customer_country: text("Desconhecido"),
            replaces_document_id: None,
            replaces_document_number: None,
            replaces_document_date: None,
            replaces_note_id: None,
            replaces_undone_notes: None,
            taxes: vec![DocumentTax {
                tax_region: text("PT"),
                vat_category: text("NOR"),
                vat_percent: text("23"),
                base: text("15.00"),
                vat: text("3.45"),
            }],
            net: text("30.00"),
            vat: text("3.45"),
            gross: text("33.45"),
            exact_amounts: None,
            recovers_number: None,
            recovers_atcud: None,
            signature: text("signature"),
            key_version: 1,
            payments: Vec::new(),
            withholdings: Vec::new(),
            waives_withholding: None,
            lines: vec![line, taxed],
            sheet_hash: None,
            content_hash: text("isn't part of itself"),
        };
        assert_eq!(
            document.hash(),
            "1084fea586970994557a67792384d8298e603e3002305d366939c0cf8ca38efa"
        );

        // An invoice in the place of another has four more fields, and says which one it corrects.
        let new = Document {
            replaces_document_id: Some(Uuid::from_u128(6)),
            replaces_document_number: Some(text("FT A/0")),
            replaces_document_date: Some(text("2026-03-01")),
            replaces_note_id: Some(Uuid::from_u128(7)),
            ..document.clone()
        };
        assert_eq!(
            new.hash(),
            "f794720bc679c3d67443f1bcdb73242bf2296d01cfd9add7674a15c8319792eb"
        );
        let corrected = (
            "Corrige a fatura".to_string(),
            "FT A/0, de 2026-03-01".to_string(),
        );
        assert_eq!(crate::print::details(&new), [corrected]);
        assert_eq!(crate::print::details(&document), []);

        // An invoice-receipt says how it was paid, and what isn't there isn't in the hash.
        let mut paid = Document {
            payments: vec![ReceiptPayment {
                mechanism: text("NU"),
                amount: text("20.00"),
                date: text("2026-03-10"),
            }],
            ..document.clone()
        };
        assert_eq!(
            paid.hash(),
            "3ce45ad0c1875918fc62549d862f0d610a44b94062b8413dccd4ba1941c57083"
        );
        paid.withholdings = vec![DocumentWithholding {
            kind: text("IRS"),
            description: text("Artigo 101.º"),
            amount: text("5.00"),
        }];
        paid.waives_withholding = Some(true);
        assert_eq!(
            paid.hash(),
            "d2052ad2629b0a54b0e55749d649213ebaf800a677423297591e6b080d46dc76"
        );

        // A note has five more fields in each line.
        let mut note = document;
        note.lines.truncate(1);
        note.lines[0].corrects_document_id = Some(Uuid::from_u128(5));
        note.lines[0].corrects_document_number = Some(text("FT A/1"));
        note.lines[0].corrects_line = Some(2);
        note.lines[0].correction_reason = Some(text("Devolução"));
        note.lines[0].units_returned = Some(true);
        assert_eq!(
            note.hash(),
            "48b42846dc2785ae6ca7d9a42c4e1fecf8a9011979800851ee723ca9b4e8068b"
        );
    }
    /// Together, these lines need 30 digits. The PDF still has to say which cent isn't theirs.
    #[test]
    fn a_note_with_too_many_digits_says_what_it_settles() {
        let dec = |text: &str| parse_decimal(text).unwrap();
        let line = |quantity: &str, unit_price: &str| {
            MotorLine::Sale(Line {
                quantity: dec(quantity),
                unit_price: dec(unit_price),
                discount_percent: Decimal::ZERO,
                tax_region: TaxRegion::MAINLAND,
                vat_category: VatCategory::Normal,
                vat_percent: dec("23"),
            })
        };
        // 100000.0202..., with 23000.0046... of VAT.
        let lines = [
            line("1", "100000.005"),
            line("0.1234567890123", "0.12345678901"),
        ];
        assert_eq!(totals(&lines), Err(TotalsError::TooPrecise));
        let alone = credit_note_alone(&lines).unwrap();
        assert_eq!(settled(&lines, &alone, true), None);
        // As it was issued before, in cents, and as it is now.
        for (base, vat, expected) in [
            ("100000.01", "23000.00", Some(["-0.01", "0.00", "-0.01"])),
            ("100000.02", "23000.00", None),
            (
                "100000.0103446687",
                "23000.0046553313",
                Some(["-0.01", "0.00", "0.00"]),
            ),
            ("100000.0201", "23000.0046553313", None),
        ] {
            let (base, vat) = (dec(base), dec(vat));
            let mut sums = alone.clone();
            (sums.taxes[0].base, sums.taxes[0].vat) = (base, vat);
            (sums.net, sums.vat, sums.gross) = (base, vat, to_cents(base + vat));
            let is_exact = vat.normalize().scale() > 2;
            let found = settled(&lines, &sums, is_exact).map(|it| [it.net, it.vat, it.gross]);
            assert_eq!(found, expected.map(|it| it.map(String::from)), "{base}");
        }
    }
}
