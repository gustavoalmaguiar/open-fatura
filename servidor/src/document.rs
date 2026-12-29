// SPDX-License-Identifier: AGPL-3.0-or-later
use crate::cancel::Cancellation;
use crate::draft::VatCorrection;
use crate::saft::{decimal, tax};
use open_fatura_motor::saft::{Address, Customer, InvoiceType, SaftError};
use open_fatura_motor::{
    AnyLine, Credited, Decimal, DocumentNumber, IssuedDocument, Line, LineTax, TaxSummary, Totals,
    VatOnlyLine, credit_note_totals, line_net, parse_decimal, to_cents, totals,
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
    pub taxes: Vec<DocumentTax>,
    pub net: String,
    pub vat: String,
    pub gross: String,
    pub signature: String,
    pub key_version: u32,
    pub lines: Vec<DocumentLine>,
    /// SHA-256 of everything above, in hexadecimal.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub content_hash: String,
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
/// totals only after adding up the lines of each rate, so they can be some cents apart. In a note that corrects
/// only the VAT they always do, because each line already corrects whole cents.
pub(crate) fn lines_add_up(lines: &[LineAmounts], net: Decimal) -> bool {
    let mut nets = lines.iter().filter_map(|it| it.net.as_deref());
    let sum = nets.try_fold(Decimal::ZERO, |sum, it| sum.checked_add(parse_decimal(it)?));
    sum == Some(net)
}

/// In euros. The largest total has 13 digits before the cents.
const FAR_MORE: i64 = 1_000_000_000_000_000;

/// The cents of a credit note that come from the ones before it, and not from its lines (docs/duvidas-at.md, 7.1).
/// Below zero if it has less than its lines. If both are zero, they only go from one rate to another.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Settled {
    pub net: String,
    pub vat: String,
}

/// `None` if the totals are what the lines give by themselves.
pub(crate) fn settled(lines: &[MotorLine], sums: &Totals) -> Option<Settled> {
    // The lines of a note can need more digits together than there are. Then they count as in the note, with
    // nothing before it and far more left than any document has.
    let first = |tax: &TaxSummary| Credited {
        tax: LineTax {
            tax_region: tax.tax_region,
            vat_category: tax.vat_category,
            vat_percent: tax.vat_percent,
        },
        net: Decimal::ZERO,
        base: Decimal::ZERO,
        vat: Decimal::ZERO,
        net_left: Decimal::from(FAR_MORE),
        base_left: Decimal::from(FAR_MORE),
        vat_left: Decimal::from(FAR_MORE),
    };
    let shortened = || credit_note_totals(lines, &sums.taxes.iter().map(first).collect::<Vec<_>>());
    let alone = totals(lines).or_else(|_| shortened()).ok();
    let alone = alone.filter(|alone| alone != sums)?;
    Some(Settled {
        net: sums.net.checked_sub(alone.net)?.to_string(),
        vat: sums.vat.checked_sub(alone.vat)?.to_string(),
    })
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
        InvoiceType::CreditNote,
        InvoiceType::DebitNote,
    ]
    .into_iter()
    .find(|kind| kind.code() == number.kind)
}

impl Document {
    pub(crate) fn kind(&self) -> Option<InvoiceType> {
        kind_of(&self.document_number)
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
        parse_decimal(&self.net).is_some_and(|net| lines_add_up(&self.line_amounts(), net))
    }

    /// What this note settles. No other kind of document does.
    pub fn settled(&self) -> Option<Settled> {
        let is_credit = self.kind() == Some(InvoiceType::CreditNote);
        let lines = is_credit.then(|| self.motor_lines().ok()).flatten()?;
        settled(&lines, &self.motor_totals().ok()?)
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
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use open_fatura_motor::{TaxRegion, TotalsError, VatCategory};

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
            signature: text("signature"),
            key_version: 1,
            lines: vec![line, taxed],
            content_hash: text("isn't part of itself"),
        };
        assert_eq!(
            document.hash(),
            "1084fea586970994557a67792384d8298e603e3002305d366939c0cf8ca38efa"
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
        let tax = LineTax {
            tax_region: TaxRegion::MAINLAND,
            vat_category: VatCategory::Normal,
            vat_percent: dec("23"),
        };
        let line = |quantity: &str, unit_price: &str| {
            MotorLine::Sale(Line {
                quantity: dec(quantity),
                unit_price: dec(unit_price),
                discount_percent: Decimal::ZERO,
                tax_region: tax.tax_region,
                vat_category: tax.vat_category,
                vat_percent: tax.vat_percent,
            })
        };
        // 100000.0202..., with 23000.0046... of VAT.
        let lines = [
            line("1", "100000.005"),
            line("0.1234567890123", "0.12345678901"),
        ];
        assert_eq!(totals(&lines), Err(TotalsError::TooPrecise));
        for (base_left, expected) in [("100000.01", Some("-0.01")), ("100000.02", None)] {
            let before = Credited {
                tax,
                net: Decimal::ZERO,
                base: Decimal::ZERO,
                vat: Decimal::ZERO,
                net_left: dec("100000.0202415787"),
                base_left: dec(base_left),
                vat_left: dec("23000.00"),
            };
            let sums = credit_note_totals(&lines, &[before]).unwrap();
            assert_eq!(sums.net, dec(base_left));
            let found = settled(&lines, &sums);
            assert_eq!(found.as_ref().map(|it| &*it.net), expected);
            assert!(found.is_none_or(|it| it.vat == "0.00"));
        }
    }
}
