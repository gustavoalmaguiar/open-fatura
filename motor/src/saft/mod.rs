// SPDX-License-Identifier: Apache-2.0
//! Writes the SAF-T (PT) file for invoicing, version 1.04_01.
//!
//! Law: Portaria n.º 302/2016, annex I. The numbers in the comments are its field numbers.
//!
//! It has the sales documents of table 4.1 and the receipts of table 4.4. Of these, some aren't supported
//! yet: the ones that separate the VAT, as in the cash accounting scheme, the ones with a discount for
//! paying early, and the ones with something to debit, such as a credit note or a receipt that undoes
//! another one. Transport documents (4.2) and working documents (4.3) aren't supported yet, and
//! neither are stamp duty and foreign currencies.

mod sum;
mod types;
mod xml;

pub use types::{
    Address, Customer, Header, Invoice, InvoiceLine, InvoiceStatus, InvoiceType, Payment, Product,
    ProductType, Receipt, ReceiptLine, Reference, StatusChange, TaxTableEntry, Withholding,
};

use crate::dates::{is_date, is_date_time};
use crate::tax::is_country;
use crate::totals::{line_amounts, unit_tax_base};
use crate::{
    AnyLine, Decimal, DocumentNumber, TaxRegion, TotalsError, VatCategory, VatOnlyLine,
    printed_characters,
};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt;
use std::io::{self, Write};
use sum::ExactSum;
use xml::Xml;

#[derive(Debug)]
pub enum SaftError {
    /// The SAF-T name of a field with a value the official schema doesn't accept.
    InvalidField(&'static str),
    /// The parts of the file have a fixed order: customers, products, taxes, invoices
    /// and receipts.
    OutOfOrder,
    /// The invoices or receipts written aren't the ones in the summary.
    SummaryMismatch,
    /// The SAF-T name of a field that has to be unique and isn't. Invoices of the same type and
    /// series also have to be in the order of their numbers.
    Repeated(&'static str),
    /// The number of a document that should come before the one given.
    MissingDocument(String),
    /// The date of the document isn't in the period of the file.
    OutsidePeriod,
    /// The SAF-T name of a field with a customer, product or tax that isn't in its table.
    NotInTables(&'static str),
    /// Something failed before, so the file isn't complete.
    Incomplete,
    Totals(TotalsError),
    Io(io::Error),
}

impl fmt::Display for SaftError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidField(field) => write!(f, "{field} isn't valid in SAF-T"),
            Self::OutOfOrder => f.write_str("the parts of the SAF-T file are out of order"),
            Self::SummaryMismatch => f.write_str("the documents don't match the summary"),
            Self::Repeated(field) => write!(f, "{field} is repeated or out of order"),
            Self::MissingDocument(number) => write!(f, "{number} is missing"),
            Self::OutsidePeriod => f.write_str("the document is outside the period of the file"),
            Self::NotInTables(field) => write!(f, "{field} isn't in the tables of the file"),
            Self::Incomplete => f.write_str("the SAF-T file is incomplete"),
            Self::Totals(error) => error.fmt(f),
            Self::Io(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for SaftError {}

impl From<io::Error> for SaftError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

impl From<TotalsError> for SaftError {
    fn from(error: TotalsError) -> Self {
        Self::Totals(error)
    }
}

/// The control totals of table 4.1. They come before the invoices, so go through the invoices
/// once to add them up here, and once more to write them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SalesSummary {
    entries: u64,
    debit: ExactSum,
    credit: ExactSum,
}

impl SalesSummary {
    /// Cancelled documents count, but their amounts don't (4.1.1 to 4.1.3). If it fails, the
    /// summary stays as it was.
    pub fn add(&mut self, invoice: &Invoice<'_>) -> Result<(), SaftError> {
        let total = match invoice.kind {
            InvoiceType::CreditNote => &mut self.debit,
            _ => &mut self.credit,
        };
        let mut sum = total.clone();
        if invoice.status.status != InvoiceStatus::Cancelled {
            for line in invoice.lines {
                // The base of a line that corrects only the VAT isn't revenue (4.1.4.19.8).
                if let AnyLine::Sale(line) = line.line {
                    sum.add(line_amounts(line)?.net)?;
                }
            }
        }
        *total = sum;
        self.entries += 1;
        Ok(())
    }
}

/// The control totals of table 4.4, for [`SaftWriter::start_receipts`]. It works like [`SalesSummary`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReceiptsSummary {
    entries: u64,
    credit: ExactSum,
}

impl ReceiptsSummary {
    /// Cancelled receipts count, but their amounts don't (4.4.1 to 4.4.3). If it fails, the summary
    /// stays as it was.
    pub fn add(&mut self, receipt: &Receipt<'_>) -> Result<(), SaftError> {
        let mut credit = self.credit.clone();
        if receipt.status.status != InvoiceStatus::Cancelled {
            for line in receipt.lines {
                if line.amount < Decimal::ZERO {
                    return Err(SaftError::InvalidField("CreditAmount"));
                }
                credit.add(line.amount)?;
            }
        }
        self.credit = credit;
        self.entries += 1;
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Part {
    Customers,
    Products,
    Taxes,
    Invoices,
    Receipts,
}

/// Writes the file piece by piece, so that it never has to be in memory as a whole.
///
/// Within a series, documents have to come in order and without gaps. It only remembers the codes
/// in the tables and the last number of each series.
///
/// If any step fails, the file is incomplete and has to be thrown away. Every later step fails too.
pub struct SaftWriter<W> {
    xml: Xml<W>,
    part: Part,
    failed: bool,
    customers: HashSet<String>,
    products: HashSet<String>,
    taxes: HashSet<(TaxRegion, VatCategory, Decimal)>,
    certified: bool,
    /// First and last day.
    period: (String, String),
    /// By type and series, as in `FT A`.
    /// And whether the documents of that series are recovered ones.
    last_numbers: HashMap<String, (u64, bool)>,
    /// By the internal code of the type, which doesn't have to be the one of the AT.
    kinds: HashMap<String, &'static str>,
    expected: SalesSummary,
    written: SalesSummary,
    expected_receipts: ReceiptsSummary,
    written_receipts: ReceiptsSummary,
}

impl<W: Write> SaftWriter<W> {
    /// `out` gets many small writes. Wrap files in a [`io::BufWriter`].
    pub fn new(out: W, header: &Header<'_>) -> Result<Self, SaftError> {
        let mut xml = Xml::new(out)?;
        xml.tag("<AuditFile xmlns=\"urn:OECD:StandardAuditFile-Tax:PT_1.04_01\">\n<Header>\n")?;
        xml.text("AuditFileVersion", "1.04_01", 10)?;
        let company_id = header.company_id;
        let valid = is_company_id(company_id) && fits(company_id, 50);
        xml.checked("CompanyID", company_id, valid)?;
        xml.checked("TaxRegistrationNumber", header.nif, is_nif(header.nif))?;
        // F: a file with invoicing only.
        xml.text("TaxAccountingBasis", "F", 1)?;
        xml.text("CompanyName", header.company_name, 100)?;
        write_address(&mut xml, "CompanyAddress", &header.address, 8, false)?;
        let fiscal_year = header.fiscal_year;
        let valid = (2000..=9999).contains(&fiscal_year);
        xml.checked("FiscalYear", &fiscal_year.to_string(), valid)?;
        write_recent_date(&mut xml, "StartDate", header.start_date)?;
        write_recent_date(&mut xml, "EndDate", header.end_date)?;
        if header.end_date < header.start_date {
            return Err(SaftError::InvalidField("EndDate"));
        }
        xml.text("CurrencyCode", "EUR", 3)?;
        write_recent_date(&mut xml, "DateCreated", header.date_created)?;
        // The file covers every establishment (1.13).
        xml.text("TaxEntity", "Global", 20)?;
        xml.text("ProductCompanyTaxID", header.producer_nif, 20)?;
        xml.text(
            "SoftwareCertificateNumber",
            &header.certificate.to_string(),
            4,
        )?;
        let names = header.product_id.split('/').filter(|name| !name.is_empty());
        let valid = names.count() == 2 && header.product_id.matches('/').count() == 1;
        xml.checked(
            "ProductID",
            header.product_id,
            valid && fits(header.product_id, 255),
        )?;
        xml.text("ProductVersion", header.product_version, 30)?;
        if let Some(comment) = header.comment {
            // In one line, or someone could miss the rest.
            let valid = fits(comment, 255) && !comment.contains(['\n', '\r']);
            xml.checked("HeaderComment", comment, valid)?;
        }
        xml.tag("</Header>\n<MasterFiles>\n")?;
        Ok(Self {
            xml,
            part: Part::Customers,
            failed: false,
            customers: HashSet::new(),
            products: HashSet::new(),
            taxes: HashSet::new(),
            certified: header.certificate != 0,
            period: (header.start_date.to_string(), header.end_date.to_string()),
            last_numbers: HashMap::new(),
            kinds: HashMap::new(),
            expected: SalesSummary::default(),
            written: SalesSummary::default(),
            expected_receipts: ReceiptsSummary::default(),
            written_receipts: ReceiptsSummary::default(),
        })
    }

    pub fn customer(&mut self, customer: &Customer<'_>) -> Result<(), SaftError> {
        self.step(|saft| saft.write_customer(customer))
    }

    fn write_customer(&mut self, customer: &Customer<'_>) -> Result<(), SaftError> {
        self.go_to(Part::Customers)?;
        if !self.customers.insert(customer.id.to_string()) {
            return Err(SaftError::Repeated("CustomerID"));
        }
        write_customer(&mut self.xml, customer)
    }

    pub fn product(&mut self, product: &Product<'_>) -> Result<(), SaftError> {
        self.step(|saft| saft.write_product(product))
    }

    fn write_product(&mut self, product: &Product<'_>) -> Result<(), SaftError> {
        self.go_to(Part::Products)?;
        if !self.products.insert(product.code.to_string()) {
            return Err(SaftError::Repeated("ProductCode"));
        }
        write_product(&mut self.xml, product)
    }

    pub fn tax(&mut self, tax: &TaxTableEntry<'_>) -> Result<(), SaftError> {
        self.step(|saft| saft.write_tax(tax))
    }

    fn write_tax(&mut self, tax: &TaxTableEntry<'_>) -> Result<(), SaftError> {
        if self.part < Part::Taxes {
            self.xml.tag("<TaxTable>\n")?;
        }
        self.go_to(Part::Taxes)?;
        let percent = tax.vat_percent.normalize();
        self.taxes
            .insert((tax.tax_region, tax.vat_category, percent));
        let xml = &mut self.xml;
        xml.tag("<TaxTableEntry>\n")?;
        xml.text("TaxType", tax_type(tax.vat_category), 3)?;
        xml.text("TaxCountryRegion", tax.tax_region.code(), 5)?;
        xml.text("TaxCode", tax.vat_category.code(), 10)?;
        xml.text("Description", tax.description, 255)?;
        xml.exact("TaxPercentage", tax.vat_percent)?;
        xml.tag("</TaxTableEntry>\n")
    }

    /// Ends the tables above and starts the invoices.
    pub fn start_invoices(&mut self, summary: &SalesSummary) -> Result<(), SaftError> {
        self.step(|saft| saft.write_start_invoices(summary))
    }

    fn write_start_invoices(&mut self, summary: &SalesSummary) -> Result<(), SaftError> {
        if self.part == Part::Taxes {
            self.xml.tag("</TaxTable>\n")?;
        }
        if self.part == Part::Invoices {
            return Err(SaftError::OutOfOrder);
        }
        self.go_to(Part::Invoices)?;
        self.expected = summary.clone();
        let xml = &mut self.xml;
        xml.tag("</MasterFiles>\n<SourceDocuments>\n<SalesInvoices>\n")?;
        xml.text("NumberOfEntries", &summary.entries.to_string(), 20)?;
        // The law doesn't say how to round these, and the AT demo file doesn't (`2201.7838`).
        xml.checked("TotalDebit", &summary.debit.to_string(), true)?;
        xml.checked("TotalCredit", &summary.credit.to_string(), true)
    }

    pub fn invoice(&mut self, invoice: &Invoice<'_>) -> Result<(), SaftError> {
        self.step(|saft| saft.write_invoice(invoice))
    }

    fn write_invoice(&mut self, invoice: &Invoice<'_>) -> Result<(), SaftError> {
        if self.part != Part::Invoices {
            return Err(SaftError::OutOfOrder);
        }
        self.check_order(&Place {
            number: invoice.number,
            date: invoice.date,
            kind: invoice.kind.code(),
            fields: ("InvoiceNo", "InvoiceType"),
            recovers: invoice.recovers.is_some(),
        })?;
        self.check_tables(invoice)?;
        // Without a certificate, SAF-T has 0 in place of the signature (4.1.4.4 and 4.1.4.5).
        if invoice.signature.is_some() != self.certified {
            return Err(SaftError::InvalidField("Hash"));
        }
        self.written.add(invoice)?;
        write_invoice(&mut self.xml, invoice)
    }

    /// Ends the invoices and starts the receipts. Only call it if there are receipts, or the file has an
    /// empty table that the law doesn't ask for.
    pub fn start_receipts(&mut self, summary: &ReceiptsSummary) -> Result<(), SaftError> {
        self.step(|saft| saft.write_start_receipts(summary))
    }

    fn write_start_receipts(&mut self, summary: &ReceiptsSummary) -> Result<(), SaftError> {
        if self.part != Part::Invoices {
            return Err(SaftError::OutOfOrder);
        }
        self.write_end_of_invoices()?;
        self.go_to(Part::Receipts)?;
        self.expected_receipts = summary.clone();
        let xml = &mut self.xml;
        xml.tag("<Payments>\n")?;
        xml.text("NumberOfEntries", &summary.entries.to_string(), 20)?;
        // Every receipt is of money that came in, and goes to credit (AT, frequently asked question
        // 2791).
        xml.text("TotalDebit", "0.00", 4)?;
        xml.checked("TotalCredit", &summary.credit.to_string(), true)
    }

    fn write_end_of_invoices(&mut self) -> Result<(), SaftError> {
        if self.written != self.expected {
            return Err(SaftError::SummaryMismatch);
        }
        self.xml.tag("</SalesInvoices>\n")
    }

    pub fn receipt(&mut self, receipt: &Receipt<'_>) -> Result<(), SaftError> {
        self.step(|saft| saft.write_receipt(receipt))
    }

    fn write_receipt(&mut self, receipt: &Receipt<'_>) -> Result<(), SaftError> {
        if self.part != Part::Receipts {
            return Err(SaftError::OutOfOrder);
        }
        self.check_order(&Place {
            number: receipt.number,
            date: receipt.date,
            kind: RECEIPT,
            fields: ("PaymentRefNo", "PaymentType"),
            recovers: false,
        })?;
        // The documents it pays may be from before this file (4.4.4.14.2.1).
        if !self.customers.contains(receipt.customer_id) {
            return Err(SaftError::NotInTables("CustomerID"));
        }
        self.written_receipts.add(receipt)?;
        write_receipt(&mut self.xml, receipt)
    }

    /// Runs a step, unless one failed before.
    fn step(
        &mut self,
        step: impl FnOnce(&mut Self) -> Result<(), SaftError>,
    ) -> Result<(), SaftError> {
        if self.failed {
            return Err(SaftError::Incomplete);
        }
        let result = step(self);
        self.failed = result.is_err();
        result
    }

    /// Ends the file and checks that it has the documents in the summaries.
    pub fn finish(mut self) -> Result<(), SaftError> {
        if self.failed {
            return Err(SaftError::Incomplete);
        }
        match self.part {
            Part::Invoices => self.write_end_of_invoices()?,
            Part::Receipts if self.written_receipts != self.expected_receipts => {
                return Err(SaftError::SummaryMismatch);
            }
            Part::Receipts => self.xml.tag("</Payments>\n")?,
            _ => return Err(SaftError::OutOfOrder),
        }
        self.xml.tag("</SourceDocuments>\n</AuditFile>\n")?;
        self.xml.finish()
    }

    /// Compares a document with the period and with the ones before it.
    fn check_order(&mut self, place: &Place<'_>) -> Result<(), SaftError> {
        let (start, end) = &self.period;
        if place.date < start.as_str() || place.date > end.as_str() {
            return Err(SaftError::OutsidePeriod);
        }
        let (number_field, kind_field) = place.fields;
        let invalid = SaftError::InvalidField(number_field);
        let Ok(number) = DocumentNumber::parse(place.number) else {
            return Err(invalid);
        };
        let Ok(sequence) = number.sequence.parse::<u64>() else {
            return Err(invalid);
        };
        // Two types can't share an internal code (4.1.4.1 and 4.4.4.1).
        let kind = *self
            .kinds
            .entry(number.kind.to_string())
            .or_insert(place.kind);
        if kind != place.kind {
            return Err(SaftError::InvalidField(kind_field));
        }
        self.check_sequence(&number, sequence, place.recovers, number_field)
    }

    fn check_sequence(
        &mut self,
        number: &DocumentNumber<'_>,
        sequence: u64,
        recovers: bool,
        field: &'static str,
    ) -> Result<(), SaftError> {
        let series = format!("{} {}", number.kind, number.series);
        match self.last_numbers.get(&series) {
            // Recovered ones have a series only for them (Despacho n.º 8632/2014, 2.5.2).
            Some((_, others)) if *others != recovers => {
                return Err(SaftError::InvalidField("SourceBilling"));
            }
            // It always starts at 1. In the other series, what isn't in the file is from before the period.
            None if recovers && sequence != 1 => {
                return Err(SaftError::MissingDocument(format!("{series}/1")));
            }
            Some((last, _)) if sequence <= *last => return Err(SaftError::Repeated(field)),
            Some((last, _)) if sequence - last > 1 => {
                return Err(SaftError::MissingDocument(format!("{series}/{}", last + 1)));
            }
            _ => {}
        }
        self.last_numbers.insert(series, (sequence, recovers));
        Ok(())
    }

    /// A recovered document that isn't in the file, because its date isn't in the period. The numbers of their series
    /// go by when each one was found, and the dates are the ones of the originals. Without this, the next one in the
    /// file would look like there was one missing. Call it in the order of the numbers.
    pub fn recovered_outside(&mut self, number: &str, date: &str) -> Result<(), SaftError> {
        self.step(|saft| saft.skip_recovered(number, date))
    }

    fn skip_recovered(&mut self, number: &str, date: &str) -> Result<(), SaftError> {
        if self.part != Part::Invoices {
            return Err(SaftError::OutOfOrder);
        }
        if !is_date(date) {
            return Err(SaftError::InvalidField("InvoiceDate"));
        }
        let (start, end) = &self.period;
        if (start.as_str()..=end.as_str()).contains(&date) {
            return Err(SaftError::MissingDocument(number.into()));
        }
        let invalid = SaftError::InvalidField("InvoiceNo");
        let Ok(parsed) = DocumentNumber::parse(number) else {
            return Err(invalid);
        };
        let Ok(sequence) = parsed.sequence.parse() else {
            return Err(invalid);
        };
        self.check_sequence(&parsed, sequence, true, "InvoiceNo")
    }

    /// Everything in an invoice has to be in the tables (Despacho n.º 8632/2014, 2.6.3).
    fn check_tables(&self, invoice: &Invoice<'_>) -> Result<(), SaftError> {
        if !self.customers.contains(invoice.customer_id) {
            return Err(SaftError::NotInTables("CustomerID"));
        }
        for invoice_line in invoice.lines {
            let tax = invoice_line.line.tax();
            if !self.products.contains(invoice_line.product_code) {
                return Err(SaftError::NotInTables("ProductCode"));
            }
            let percent = tax.vat_percent.normalize();
            let tax = (tax.tax_region, tax.vat_category, percent);
            if !self.taxes.contains(&tax) {
                return Err(SaftError::NotInTables("TaxCode"));
            }
        }
        Ok(())
    }

    fn go_to(&mut self, part: Part) -> Result<(), SaftError> {
        if self.part > part {
            return Err(SaftError::OutOfOrder);
        }
        self.part = part;
        Ok(())
    }
}

/// Where a document goes in the file.
struct Place<'a> {
    number: &'a str,
    date: &'a str,
    /// The code of the AT.
    kind: &'static str,
    /// The SAF-T names of the number and of the type.
    fields: (&'static str, &'static str),
    recovers: bool,
}

impl Customer<'_> {
    /// Whether SAF-T can have this customer. See [`Invoice::check`].
    pub fn check(&self) -> Result<(), SaftError> {
        write_customer(&mut Xml::new(io::sink())?, self)
    }
}

impl Product<'_> {
    /// Whether SAF-T can have this product. See [`Invoice::check`].
    pub fn check(&self) -> Result<(), SaftError> {
        write_product(&mut Xml::new(io::sink())?, self)
    }
}

impl Invoice<'_> {
    /// Whether SAF-T can have this document. Call it before signing, still without a signature.
    /// An issued document can't change, and one that doesn't fit blocks the file of its whole
    /// period.
    pub fn check(&self) -> Result<(), SaftError> {
        write_invoice(&mut Xml::new(io::sink())?, self)
    }
}

impl Receipt<'_> {
    /// Whether SAF-T can have this receipt. Call it before issuing. See [`Invoice::check`].
    pub fn check(&self) -> Result<(), SaftError> {
        write_receipt(&mut Xml::new(io::sink())?, self)
    }
}

fn write_customer<W: Write>(xml: &mut Xml<W>, customer: &Customer<'_>) -> Result<(), SaftError> {
    xml.tag("<Customer>\n")?;
    xml.text("CustomerID", customer.id, 30)?;
    // Only accounting programs know the account (2.2.2).
    xml.text("AccountID", "Desconhecido", 30)?;
    xml.text("CustomerTaxID", customer.tax_id, 30)?;
    xml.text("CompanyName", customer.name, 100)?;
    write_address(xml, "BillingAddress", &customer.address, 20, true)?;
    if let Some(email) = customer.email {
        xml.text("Email", email, 254)?;
    }
    xml.flag("SelfBillingIndicator", customer.self_billing)?;
    xml.tag("</Customer>\n")
}

fn write_product<W: Write>(xml: &mut Xml<W>, product: &Product<'_>) -> Result<(), SaftError> {
    xml.tag("<Product>\n")?;
    xml.text("ProductType", product.kind.code(), 1)?;
    xml.text("ProductCode", product.code, 60)?;
    write_description(xml, product.description)?;
    xml.text(
        "ProductNumberCode",
        product.barcode.unwrap_or(product.code),
        60,
    )?;
    xml.tag("</Product>\n")
}

fn write_invoice<W: Write>(xml: &mut Xml<W>, invoice: &Invoice<'_>) -> Result<(), SaftError> {
    xml.tag("<Invoice>\n")?;
    write_number(xml, "InvoiceNo", invoice.number, invoice.atcud)?;
    let origin = match invoice.recovers {
        None => MADE_HERE,
        Some(original) => {
            check_original(invoice, original)?;
            MADE_FROM_A_DUPLICATE
        }
    };
    write_status(xml, &invoice.status, &STATUS_OF_INVOICE, origin)?;
    match invoice.signature {
        Some((signature, key_version)) => {
            xml.checked("Hash", signature, printed_characters(signature).is_some())?;
            // Such as `1-FTD FT A/6` (Despacho n.º 8632/2014, 2.5.5).
            let control = match invoice.recovers {
                None => key_version.to_string(),
                Some(original) => format!("{key_version}-{}D {original}", invoice.kind.code()),
            };
            xml.checked(
                "HashControl",
                &control,
                key_version > 0 && fits(&control, 70),
            )?;
        }
        None => {
            xml.text("Hash", "0", 1)?;
            xml.text("HashControl", "0", 1)?;
        }
    }
    write_date(xml, "InvoiceDate", invoice.date)?;
    xml.text("InvoiceType", invoice.kind.code(), 2)?;
    xml.tag("<SpecialRegimes>\n")?;
    xml.flag("SelfBillingIndicator", false)?;
    xml.flag("CashVATSchemeIndicator", invoice.cash_vat)?;
    xml.flag("ThirdPartiesBillingIndicator", false)?;
    xml.tag("</SpecialRegimes>\n")?;
    xml.text("SourceID", invoice.user, 30)?;
    write_date_time(xml, "SystemEntryDate", invoice.system_entry_date)?;
    xml.text("CustomerID", invoice.customer_id, 30)?;

    if invoice.lines.is_empty() {
        return Err(SaftError::InvalidField("Line"));
    }
    check_each_invoice_is_corrected(invoice.lines)?;
    for (number, line) in (1..).zip(invoice.lines) {
        write_line(xml, number, line, invoice.kind)?;
    }

    xml.tag("<DocumentTotals>\n")?;
    xml.money("TaxPayable", invoice.totals.vat)?;
    xml.money("NetTotal", invoice.totals.net)?;
    xml.cents("GrossTotal", invoice.totals.gross)?;
    write_payments(xml, "Payment", invoice.payments)?;
    xml.tag("</DocumentTotals>\n")?;
    write_withholdings(xml, invoice.withholdings)?;
    xml.tag("</Invoice>\n")
}

/// `RG`: every receipt out of the cash accounting scheme (4.4.4.6).
const RECEIPT: &str = "RG";

fn write_receipt<W: Write>(xml: &mut Xml<W>, receipt: &Receipt<'_>) -> Result<(), SaftError> {
    xml.tag("<Payment>\n")?;
    write_number(xml, "PaymentRefNo", receipt.number, receipt.atcud)?;
    write_date(xml, "TransactionDate", receipt.date)?;
    xml.text("PaymentType", RECEIPT, 2)?;
    write_status(xml, &receipt.status, &STATUS_OF_RECEIPT, MADE_HERE)?;
    write_payments(xml, "PaymentMethod", receipt.payments)?;
    xml.text("SourceID", receipt.user, 30)?;
    write_date_time(xml, "SystemEntryDate", receipt.system_entry_date)?;
    xml.text("CustomerID", receipt.customer_id, 30)?;

    if receipt.lines.is_empty() {
        return Err(SaftError::InvalidField("Line"));
    }
    if receipt.separate_vat {
        return Err(SaftError::InvalidField("Tax"));
    }
    let mut total = Decimal::ZERO;
    for (number, line) in (1..).zip(receipt.lines) {
        let number: u32 = number;
        xml.tag("<Line>\n")?;
        xml.text("LineNumber", &number.to_string(), 10)?;
        xml.tag("<SourceDocumentID>\n")?;
        let can_be_paid = match line.document_kind {
            // What came back would go to debit (4.4.4.14.4), and the other one was paid when it was issued.
            Some(InvoiceType::CreditNote | InvoiceType::InvoiceReceipt) => false,
            Some(_) => DocumentNumber::parse(line.document).is_ok(),
            // Any text: it may be from another program (4.4.4.14.2.1), or unknown (2790).
            None => true,
        };
        if !can_be_paid {
            return Err(SaftError::InvalidField("OriginatingON"));
        }
        xml.text("OriginatingON", line.document, 60)?;
        write_date(xml, "InvoiceDate", line.document_date)?;
        xml.tag("</SourceDocumentID>\n")?;
        // Without `Tax`: the AT says it can be `NS` and `NA` at 0% (frequently asked question 2794), but
        // the schema wants a reason of exemption next to it.
        xml.cents("CreditAmount", line.amount)?;
        xml.tag("</Line>\n")?;
        total = total
            .checked_add(line.amount)
            .ok_or(TotalsError::TooPrecise)?;
    }

    // The VAT isn't separate, so there is none and both totals are the same (2794). The AT may only want
    // that when nobody knows the VAT (docs/duvidas-at.md, 5.7).
    xml.tag("<DocumentTotals>\n")?;
    xml.cents("TaxPayable", Decimal::ZERO)?;
    xml.cents("NetTotal", total)?;
    xml.cents("GrossTotal", total)?;
    xml.tag("</DocumentTotals>\n")?;
    write_withholdings(xml, receipt.withholdings)?;
    xml.tag("</Payment>\n")
}

/// The number, and the ATCUD that goes with it.
fn write_number<W: Write>(
    xml: &mut Xml<W>,
    name: &'static str,
    number: &str,
    atcud: &str,
) -> Result<(), SaftError> {
    let parsed = DocumentNumber::parse(number).ok();
    xml.checked(name, number, parsed.is_some())?;
    let matches = parsed.is_some_and(|number| number.matches_atcud(atcud));
    xml.checked("ATCUD", atcud, matches && fits(atcud, 100))
}

fn write_payments<W: Write>(
    xml: &mut Xml<W>,
    name: &str,
    payments: &[Payment<'_>],
) -> Result<(), SaftError> {
    for payment in payments {
        xml.tag(&format!("<{name}>\n"))?;
        let known = PAYMENT_MECHANISMS.contains(&payment.mechanism);
        xml.checked("PaymentMechanism", payment.mechanism, known)?;
        xml.cents("PaymentAmount", payment.amount)?;
        write_date(xml, "PaymentDate", payment.date)?;
        xml.tag(&format!("</{name}>\n"))?;
    }
    Ok(())
}

fn write_withholdings<W: Write>(
    xml: &mut Xml<W>,
    withholdings: &[Withholding<'_>],
) -> Result<(), SaftError> {
    for withholding in withholdings {
        xml.tag("<WithholdingTax>\n")?;
        let known = matches!(withholding.kind, "IRS" | "IRC" | "IS");
        xml.checked("WithholdingTaxType", withholding.kind, known)?;
        xml.text("WithholdingTaxDescription", withholding.description, 60)?;
        xml.cents("WithholdingTaxAmount", withholding.amount)?;
        xml.tag("</WithholdingTax>\n")?;
    }
    Ok(())
}

/// 4.1.4.20.6.1 and 4.4.4.10.1.
const PAYMENT_MECHANISMS: [&str; 14] = [
    "CC", "CD", "CH", "CI", "CO", "CS", "DE", "LC", "MB", "NU", "OU", "PR", "TB", "TR",
];

const MADE_HERE: &str = "P";
/// Despacho n.º 8632/2014, 2.5.4.
const MADE_FROM_A_DUPLICATE: &str = "M";

/// A recovered document is of the same type as the one that was lost, and in a series only for recovered ones (Despacho
/// n.º 8632/2014, 2.5.2 and 2.5.3).
///
/// An internal code can be anything, as in the example of the law, `XY 2013A/00099`. So another type is only noticed when
/// the code is one of the AT.
fn check_original(invoice: &Invoice<'_>, original: &str) -> Result<(), SaftError> {
    let invalid = Err(SaftError::InvalidField("HashControl"));
    let (Ok(lost), Ok(new)) = (
        DocumentNumber::parse(original),
        DocumentNumber::parse(invoice.number),
    ) else {
        return invalid;
    };
    let is_another = InvoiceType::ALL
        .iter()
        .any(|kind| kind.code() == lost.kind && *kind != invoice.kind);
    if is_another || lost.kind == RECEIPT || (lost.kind, lost.series) == (new.kind, new.series) {
        return invalid;
    }
    // Also before signing, or it would only fail when it can't change any more.
    Xml::new(io::sink())?.text("HashControl", original, 60)
}

/// The names of the status, of its date and of the origin, which are the only difference.
const STATUS_OF_INVOICE: [&str; 3] = ["InvoiceStatus", "InvoiceStatusDate", "SourceBilling"];
const STATUS_OF_RECEIPT: [&str; 3] = ["PaymentStatus", "PaymentStatusDate", "SourcePayment"];

fn write_status<W: Write>(
    xml: &mut Xml<W>,
    status: &StatusChange<'_>,
    [name, date, origin]: &[&'static str; 3],
    source: &str,
) -> Result<(), SaftError> {
    xml.tag("<DocumentStatus>\n")?;
    xml.text(name, status.status.code(), 1)?;
    write_date_time(xml, date, status.date)?;
    if let Some(reason) = status.reason {
        xml.text("Reason", reason, 50)?;
    }
    xml.text("SourceID", status.user, 30)?;
    xml.text(origin, source, 1)?;
    xml.tag("</DocumentStatus>\n")
}

/// Lines that correct only the VAT say which invoice they are of, only one because the difference is
/// rounded in each invoice, and it needs at least one cent. `totals` only knows about the whole note,
/// and the totals of this one may come from somewhere else.
fn check_each_invoice_is_corrected(lines: &[InvoiceLine]) -> Result<(), SaftError> {
    let mut invoices = BTreeMap::new();
    for line in lines {
        let AnyLine::VatOnly(correction) = line.line else {
            continue;
        };
        // A period is only for volume discounts. A note with VAT has to name the invoice (AT,
        // frequently asked question 2958).
        let [Reference::Invoice { number, .. }] = line.references else {
            return Err(SaftError::InvalidField("References"));
        };
        *invoices.entry(*number).or_insert(false) |= !correction.vat.is_zero();
    }
    if invoices.values().all(|is_corrected| *is_corrected) {
        Ok(())
    } else {
        Err(TotalsError::InvalidVatCorrection.into())
    }
}

fn write_line<W: Write>(
    xml: &mut Xml<W>,
    number: u32,
    invoice_line: &InvoiceLine<'_>,
    kind: InvoiceType,
) -> Result<(), SaftError> {
    let amounts = match invoice_line.line {
        AnyLine::Sale(line) => {
            let amounts = line_amounts(line)?;
            WrittenAmounts {
                quantity: line.quantity,
                // The price and the amount don't include the discount (4.1.4.19.7, 4.1.4.19.13 and
                // 14).
                unit_price: amounts.unit_price,
                tax_base: None,
                net: amounts.net,
                discount: amounts.discount,
                has_vat: line.vat_category.is_taxed(),
            }
        }
        AnyLine::VatOnly(line) => {
            if !fits_the_note(line, kind) {
                return Err(SaftError::InvalidField("TaxBase"));
            }
            // With a base, the price and the amount are zero (4.1.4.19.7, and the schema).
            WrittenAmounts {
                quantity: line.quantity,
                unit_price: Decimal::ZERO,
                tax_base: Some(unit_tax_base(line)?),
                net: Decimal::ZERO,
                discount: Decimal::ZERO,
                has_vat: line.due.vat_category.is_taxed(),
            }
        }
    };
    xml.tag("<Line>\n")?;
    xml.text("LineNumber", &number.to_string(), 10)?;
    let is_correction = matches!(kind, InvoiceType::CreditNote | InvoiceType::DebitNote);
    for reference in invoice_line.references {
        let Reference::Origin { number, date } = *reference else {
            continue;
        };
        // What a note is about goes below.
        if is_correction {
            return Err(SaftError::InvalidField("OrderReferences"));
        }
        xml.tag("<OrderReferences>\n")?;
        xml.text("OriginatingON", number, 60)?;
        write_date(xml, "OrderDate", date)?;
        xml.tag("</OrderReferences>\n")?;
    }
    xml.text("ProductCode", invoice_line.product_code, 60)?;
    write_description(xml, invoice_line.product_description)?;
    xml.exact("Quantity", amounts.quantity)?;
    xml.text("UnitOfMeasure", invoice_line.unit, 20)?;
    xml.exact("UnitPrice", amounts.unit_price)?;
    if let Some(tax_base) = amounts.tax_base {
        xml.exact("TaxBase", tax_base)?;
    }
    write_date(xml, "TaxPointDate", invoice_line.tax_point_date)?;
    if is_correction && invoice_line.references.is_empty() {
        return Err(SaftError::InvalidField("References"));
    }
    for reference in invoice_line.references {
        let (number, reason) = match *reference {
            Reference::Invoice { number, reason } => (Some(number), reason),
            Reference::Period(period) => (None, Some(period)),
            Reference::Origin { .. } => continue,
        };
        xml.tag("<References>\n")?;
        if let Some(number) = number {
            xml.text("Reference", number, 60)?;
        }
        if let Some(reason) = reason {
            xml.text("Reason", reason, 50)?;
        }
        xml.tag("</References>\n")?;
    }
    xml.text("Description", invoice_line.description, 200)?;
    match kind {
        InvoiceType::CreditNote => xml.exact("DebitAmount", amounts.net)?,
        _ => xml.exact("CreditAmount", amounts.net)?,
    }

    let tax = invoice_line.line.tax();
    xml.tag("<Tax>\n")?;
    xml.text("TaxType", tax_type(tax.vat_category), 3)?;
    xml.text("TaxCountryRegion", tax.tax_region.code(), 5)?;
    xml.text("TaxCode", tax.vat_category.code(), 10)?;
    xml.exact("TaxPercentage", tax.vat_percent)?;
    xml.tag("</Tax>\n")?;
    match (amounts.has_vat, invoice_line.exemption) {
        (true, None) => {}
        (false, Some(reason)) if reason.is_margin_scheme() => {
            return Err(SaftError::InvalidField("TaxCode"));
        }
        // The schema refuses a reason next to a rate that isn't zero.
        (false, Some(_)) if tax.vat_category.is_taxed() => {}
        (false, Some(reason)) => {
            xml.text("TaxExemptionReason", reason.saft_text(), 60)?;
            xml.text("TaxExemptionCode", reason.code(), 3)?;
        }
        _ => return Err(SaftError::InvalidField("TaxExemptionCode")),
    }
    if !amounts.discount.is_zero() {
        xml.exact("SettlementAmount", amounts.discount)?;
    }
    xml.tag("</Line>\n")
}

/// The amounts of a line, as SAF-T has them.
struct WrittenAmounts {
    quantity: Decimal,
    unit_price: Decimal,
    tax_base: Option<Decimal>,
    net: Decimal,
    discount: Decimal,
    has_vat: bool,
}

/// VAT charged in excess goes in a credit note, and VAT that is missing in a debit note
/// (Ofício-Circulado n.º 25131/2026, points 23 and 25). No other document corrects an invoice.
fn fits_the_note(line: &VatOnlyLine, kind: InvoiceType) -> bool {
    match kind {
        InvoiceType::CreditNote => line.charged.vat_percent > line.due.vat_percent,
        InvoiceType::DebitNote => line.charged.vat_percent < line.due.vat_percent,
        _ => false,
    }
}

fn write_address<W: Write>(
    xml: &mut Xml<W>,
    name: &'static str,
    address: &Address<'_>,
    longest_postal_code: usize,
    can_be_unknown: bool,
) -> Result<(), SaftError> {
    let country_is_valid = if can_be_unknown {
        is_country(address.country) || address.country == "Desconhecido"
    } else {
        address.country == "PT"
    };
    xml.tag(&format!("<{name}>\n"))?;
    xml.text("AddressDetail", address.detail, 210)?;
    xml.text("City", address.city, 50)?;
    xml.text("PostalCode", address.postal_code, longest_postal_code)?;
    xml.checked("Country", address.country, country_is_valid)?;
    xml.tag(&format!("</{name}>\n"))
}

fn write_description<W: Write>(xml: &mut Xml<W>, description: &str) -> Result<(), SaftError> {
    let valid = description.chars().count() >= 2 && fits(description, 200);
    xml.checked("ProductDescription", description, valid)
}

fn write_date<W: Write>(xml: &mut Xml<W>, name: &'static str, date: &str) -> Result<(), SaftError> {
    xml.checked(name, date, is_date(date))
}

/// The header only takes dates from 2000 on.
fn write_recent_date<W: Write>(
    xml: &mut Xml<W>,
    name: &'static str,
    date: &str,
) -> Result<(), SaftError> {
    xml.checked(name, date, is_date(date) && date >= "2000-01-01")
}

fn write_date_time<W: Write>(
    xml: &mut Xml<W>,
    name: &'static str,
    date_time: &str,
) -> Result<(), SaftError> {
    xml.checked(name, date_time, is_date_time(date_time))
}

fn tax_type(category: VatCategory) -> &'static str {
    match category {
        VatCategory::NotSubject => "NS",
        _ => "IVA",
    }
}

/// The pattern of `CompanyID` in the schema: `([0-9]{9})+|([^^]+ [0-9/]+)`.
pub fn is_company_id(text: &str) -> bool {
    let all_digits = !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    let is_registration = text.rsplit_once(' ').is_some_and(|(office, number)| {
        !office.is_empty()
            && !office.contains('^')
            && !number.is_empty()
            && number.bytes().all(|b| b.is_ascii_digit() || b == b'/')
    });
    (all_digits && text.len().is_multiple_of(9)) || is_registration
}

fn is_nif(text: &str) -> bool {
    text.len() == 9 && text.bytes().all(|byte| byte.is_ascii_digit()) && !text.starts_with('0')
}

fn fits(text: &str, longest: usize) -> bool {
    text.chars().count() <= longest
}
