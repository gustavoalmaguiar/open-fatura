// SPDX-License-Identifier: Apache-2.0
use crate::{AnyLine, Decimal, ExemptionReason, TaxRegion, Totals, VatCategory};

/// Who the file is about, and the program that wrote it.
#[derive(Debug, Clone, Copy)]
pub struct Header<'a> {
    /// Commercial registry office and number, or the NIF if there isn't one.
    pub company_id: &'a str,
    pub nif: &'a str,
    pub company_name: &'a str,
    pub address: Address<'a>,
    /// The year in which the fiscal year starts.
    pub fiscal_year: u16,
    pub start_date: &'a str,
    pub end_date: &'a str,
    pub date_created: &'a str,
    pub producer_nif: &'a str,
    /// The number given by the AT, or 0 if the program isn't certified.
    pub certificate: u16,
    /// Name of the program, a slash and the name of its producer.
    pub product_id: &'a str,
    pub product_version: &'a str,
    /// What whoever opens the file has to know (1.18), in one line with up to 255 characters.
    pub comment: Option<&'a str>,
}

#[derive(Debug, Clone, Copy)]
pub struct Address<'a> {
    pub detail: &'a str,
    pub city: &'a str,
    pub postal_code: &'a str,
    pub country: &'a str,
}

impl Address<'static> {
    /// For final consumers, and for customers whose address isn't known.
    pub const UNKNOWN: Self = Self {
        detail: "Desconhecido",
        city: "Desconhecido",
        postal_code: "Desconhecido",
        country: "Desconhecido",
    };
}

#[derive(Debug, Clone, Copy)]
pub struct Customer<'a> {
    pub id: &'a str,
    /// Without the country. `999999990` for final consumers.
    pub tax_id: &'a str,
    /// `Consumidor final` for final consumers.
    pub name: &'a str,
    pub address: Address<'a>,
    /// The file has to have it if the program knows it (Portaria n.º 302/2016, annex I, 1(d) and 2.2.10).
    pub email: Option<&'a str>,
    /// Whether there is a self-billing agreement with this customer.
    pub self_billing: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProductType {
    Product,
    Service,
    /// Such as delivery charges and advance payments.
    Other,
    ExciseDuty,
    /// Taxes and charges other than VAT, stamp duty and excise duties.
    TaxOrCharge,
}

impl ProductType {
    pub fn code(self) -> &'static str {
        match self {
            Self::Product => "P",
            Self::Service => "S",
            Self::Other => "O",
            Self::ExciseDuty => "E",
            Self::TaxOrCharge => "I",
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Product<'a> {
    pub kind: ProductType,
    pub code: &'a str,
    pub description: &'a str,
    /// The EAN code. The product code takes its place if there isn't one.
    pub barcode: Option<&'a str>,
}

/// A tax used in the documents of the file.
#[derive(Debug, Clone, Copy)]
pub struct TaxTableEntry<'a> {
    pub tax_region: TaxRegion,
    pub vat_category: VatCategory,
    pub vat_percent: Decimal,
    pub description: &'a str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InvoiceType {
    Invoice,
    SimplifiedInvoice,
    InvoiceReceipt,
    DebitNote,
    CreditNote,
}

impl InvoiceType {
    pub const ALL: [Self; 5] = [
        Self::Invoice,
        Self::SimplifiedInvoice,
        Self::InvoiceReceipt,
        Self::DebitNote,
        Self::CreditNote,
    ];

    pub fn code(self) -> &'static str {
        match self {
            Self::Invoice => "FT",
            Self::SimplifiedInvoice => "FS",
            Self::InvoiceReceipt => "FR",
            Self::DebitNote => "ND",
            Self::CreditNote => "NC",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InvoiceStatus {
    Normal,
    Cancelled,
}

impl InvoiceStatus {
    pub fn code(self) -> &'static str {
        match self {
            Self::Normal => "N",
            Self::Cancelled => "A",
        }
    }
}

/// The current status, and who set it and when.
#[derive(Debug, Clone, Copy)]
pub struct StatusChange<'a> {
    pub status: InvoiceStatus,
    pub date: &'a str,
    pub reason: Option<&'a str>,
    pub user: &'a str,
}

/// A document of table 4.1, as it was issued.
#[derive(Debug, Clone, Copy)]
pub struct Invoice<'a> {
    pub number: &'a str,
    pub atcud: &'a str,
    pub status: StatusChange<'a>,
    /// The signature and the version of the key. `None` if the program isn't certified.
    pub signature: Option<(&'a str, u32)>,
    pub date: &'a str,
    pub kind: InvoiceType,
    /// The number of the document that this one takes the place of. It was issued after the last backup, and only the
    /// duplicate was left (Despacho n.º 8632/2014, 2.5). This one has the date of the duplicate, and the time when it
    /// was recovered (Portaria n.º 302/2016, 4.1.4.12).
    ///
    /// Whatever refers to it uses this number, and not the new one (2.5.7). Only one that counts can recover each
    /// original (3.2.2), and whoever issues it has to see to that.
    pub recovers: Option<&'a str>,
    /// Whether it follows the cash accounting scheme for VAT.
    pub cash_vat: bool,
    pub user: &'a str,
    pub system_entry_date: &'a str,
    pub customer_id: &'a str,
    pub lines: &'a [InvoiceLine<'a>],
    /// The totals the document was signed with. They aren't worked out again.
    pub totals: &'a Totals,
    pub payments: &'a [Payment<'a>],
    pub withholdings: &'a [Withholding<'a>],
}

#[derive(Debug, Clone, Copy)]
pub struct InvoiceLine<'a> {
    pub line: AnyLine<'a>,
    pub product_code: &'a str,
    pub product_description: &'a str,
    pub description: &'a str,
    pub unit: &'a str,
    /// When the goods were sent or the service was provided.
    pub tax_point_date: &'a str,
    /// What a credit or debit note corrects. Every line of one needs at least one reference
    /// (Despacho n.º 8632/2014, 1.4). One that corrects only the VAT has exactly one, an invoice. In an invoice,
    /// the documents that it comes from.
    pub references: &'a [Reference<'a>],
    /// Needed if the line has no VAT, and only then. In a line that corrects only the VAT, that
    /// means the sale shouldn't have had any. The schema refuses a reason next to the rate of such
    /// a line, so SAF-T leaves it out, and the document has to print it.
    pub exemption: Option<ExemptionReason>,
}

#[derive(Debug, Clone, Copy)]
pub enum Reference<'a> {
    Invoice {
        number: &'a str,
        reason: Option<&'a str>,
    },
    /// The period of a volume discount, which corrects no invoice in particular. The AT demo file
    /// writes it as a reason, such as `2016-01-01 / 2016-03-31`.
    Period(&'a str),
    /// A document that a sale comes from. The Despacho names invoices among them (1.3), and it's our reading that
    /// an invoice in the place of another says it here (docs/duvidas-at.md, 7.16). `Invoice` is only for the
    /// documents that correct one (1.4).
    Origin { number: &'a str, date: &'a str },
}

/// A receipt of table 4.4, as it was issued. It's always one of type `RG`, without the VAT separate.
///
/// It only says what was received. Whoever issues it has to check that the payments and the withholdings
/// add up to the lines, that no document gets more than its total, and that the dates of a series never go
/// back (2790). There's no place yet for a discount given in the payment (AT, frequently asked question
/// 2796).
#[derive(Debug, Clone, Copy)]
pub struct Receipt<'a> {
    pub number: &'a str,
    pub atcud: &'a str,
    pub status: StatusChange<'a>,
    pub date: &'a str,
    pub user: &'a str,
    pub system_entry_date: &'a str,
    pub customer_id: &'a str,
    /// Whether it has to separate the VAT. That's when the cash accounting scheme applies to the invoice, or
    /// when a customer who is in it asks (Decreto-Lei n.º 71/2013, annex, article 6(2) and (3)). It isn't
    /// supported yet, so such a receipt is refused. The invoice in the file doesn't say it, because the
    /// scheme can end before it's paid (article 2(3)).
    pub separate_vat: bool,
    /// Their sum is the total of the receipt.
    pub lines: &'a [ReceiptLine<'a>],
    pub payments: &'a [Payment<'a>],
    pub withholdings: &'a [Withholding<'a>],
}

/// What was received for an invoice or a debit note, with the VAT and with what was withheld.
#[derive(Debug, Clone, Copy)]
pub struct ReceiptLine<'a> {
    /// Its number, as it is in the file if it's there. For a recovered one, the number of the original (Despacho n.º
    /// 8632/2014, 2.5.7). The AT suggests `Omisso` for one that nobody knows,
    /// with 1900-01-01 or the date of the receipt (frequently asked question 2790).
    pub document: &'a str,
    /// `None` for a document of another program, or one that nobody knows. A credit note or an
    /// invoice-receipt is refused.
    pub document_kind: Option<InvoiceType>,
    pub document_date: &'a str,
    pub amount: Decimal,
}

#[derive(Debug, Clone, Copy)]
pub struct Payment<'a> {
    /// The SAF-T code, such as `TB` for a bank transfer.
    pub mechanism: &'a str,
    pub amount: Decimal,
    pub date: &'a str,
}

#[derive(Debug, Clone, Copy)]
pub struct Withholding<'a> {
    /// `IRS`, `IRC` or `IS`.
    pub kind: &'a str,
    /// The law it's based on.
    pub description: &'a str,
    pub amount: Decimal,
}
