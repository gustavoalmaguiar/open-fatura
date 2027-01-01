// SPDX-License-Identifier: AGPL-3.0-or-later
use crate::issue::CorrectionError;
use crate::letters::{is_blank, missing_letters};
use open_fatura_motor::{Decimal, is_date, parse_decimal};
use serde::{Serialize, Serializer};
use std::fmt;

/// Something wrong, or odd, in what someone wrote. Whoever shows it can point to where it is.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize)]
pub struct FieldProblem {
    pub code: ProblemCode,
    /// The line of the draft, from 1. `None` if it isn't in the lines. If the field starts with `payments.` or
    /// `withholdings.`, it's the place in that list.
    pub line: Option<u16>,
    /// The field, with the name it has in [`crate::DraftContent`], [`crate::LineContent`],
    /// [`crate::CustomerContent`] or [`crate::ProductContent`]. The ones of a record start with its
    /// name, as in `customer.city`. `None` if it isn't in one field.
    pub field: Option<&'static str>,
    /// What whoever explains it has to mention: the least number of characters in
    /// [`ProblemCode::TooShort`], the first day in [`ProblemCode::DateBeforeLast`], and the characters
    /// in [`ProblemCode::CannotPrint`], the notes in [`ProblemCode::DebitNotesStay`], how much in
    /// [`ProblemCode::BaseMoves`], [`ProblemCode::VatDoesNotFit`], [`ProblemCode::PaidTooLittle`] and
    /// [`ProblemCode::PaidTooMuch`], which one it is in [`ProblemCode::MayPayInvoice`] and
    /// [`ProblemCode::RepeatedPayment`], and what would go in that field in [`ProblemCode::UnusualVatRate`].
    pub value: Option<String>,
}

impl FieldProblem {
    pub(crate) fn new(code: ProblemCode, field: &'static str) -> Self {
        Self {
            field: Some(field),
            ..Self::anywhere(code)
        }
    }

    /// One that isn't in a field.
    pub(crate) fn anywhere(code: ProblemCode) -> Self {
        Self {
            code,
            line: None,
            field: None,
            value: None,
        }
    }

    pub(crate) fn in_line(self, line: u16) -> Self {
        Self {
            line: Some(line),
            ..self
        }
    }
}

/// What is wrong. Programs use [`Self::code`], which never changes. The text is for whoever writes
/// programs, and not for screens.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ProblemCode {
    Required,
    /// Not a decimal, a date, or a code that exists.
    Invalid,
    /// More digits than what can be calculated exactly.
    TooPrecise,
    TooShort,
    TooLong,
    InvalidCharacters,
    /// The code of a user has 1 to 30 letters without accents, digits or `._@-`.
    InvalidUserCode,
    /// The company has no such series, customer, product, invoice, or line in the invoice.
    NotFound,
    TooManyLines,
    /// Notes take this from the invoice, so nobody writes it.
    ComesFromInvoice,
    OnlyInNotes,
    /// SAF-T has another customer with this code.
    Reserved,
    /// Not a single email address.
    InvalidEmail,
    /// Nobody can erase the address that counts now.
    EmailInUse,
    /// The customer accepted it, and that has to be kept (Decreto-Lei n.º 28/2019, article 14).
    EmailWasAccepted,
    /// Another record of the company has this code.
    Taken,
    /// It was in a document, so it can't change any more (Despacho n.º 8632/2014, 3.3.3 to 3.3.5).
    HasDocuments,
    /// No invoice can have the NIF of this customer, and documents already locked it (Despacho n.º
    /// 8632/2014, 3.3.3). Only when checking, because nobody tried to change it.
    LockedNif,
    /// The same for the name of a customer without a NIF (3.3.4). It can change once there is one.
    LockedName,
    /// Only a warning: the check digit isn't the one that the NIF should have.
    NifCheckDigit,
    /// Only a warning: whoever does business needs the NIF in the invoice (Código do IVA, article 36(5)(a)).
    CustomerWithoutNif,
    /// Only a warning: whoever does business needs the address in the invoice, for the same reason.
    CustomerWithoutAddress,
    /// Only a warning: the invoice says who it is only by the NIF. The name is mandatory in SAF-T, so the program has to
    /// say that nobody filled it in (Despacho n.º 8632/2014, 3.4.1).
    CustomerWithoutName,
    /// The name is missing, and nobody said whether they are a taxable person. Only whoever isn't can go without it.
    NameUnlessPrivate,
    /// Only a warning: the NIF is of a person, the VAT is reversed, and nobody said whether they are a taxable person.
    MayBePrivate,
    /// A document of the company was changed after it was issued, and nothing can be issued.
    CompanyStopped,
    /// This version of the program doesn't say who makes it, so nothing can be issued.
    NoProducer,
    SeriesClosed,
    SeriesFull,
    UnsupportedType,
    /// A sale in a series of notes, or a note in a series of invoices.
    WrongSeries,
    /// Units that come back, and a lower price, only go in a credit note.
    OnlyInCreditNotes,
    /// A higher price only goes in a debit note.
    OnlyInDebitNotes,
    /// The draft is of an invoice, and what was sent is of a note, or the other way around.
    OtherDraft,
    DateTooOld,
    /// Despacho n.º 8632/2014, 3.2.1 and 3.4.2.
    DateBeforeLast,
    Negative,
    OutOfRange,
    VatDoesNotMatchCategory,
    OnlyWithoutVat,
    NotValidOnDate,
    MarginScheme,
    /// The reason for not having VAT is about who buys, so the record of a product can't have it.
    DependsOnCustomer,
    /// The reason is only for selling to a taxable person. The value of this and of the next two is the reason.
    NeedsTaxablePerson,
    /// The reason is only for a customer whose NIF is in the invoice.
    NeedsCustomerNif,
    /// The same, with their name and where they live.
    NeedsCustomerAddress,
    TooManyRegions,
    TooLarge,
    /// The PDF doesn't have some of its characters.
    CannotPrint,
    /// Issuing refuses it for another reason. If the field has the SAF-T name, that's where it is.
    Refused,
    /// Only a warning, but someone has to confirm it: after this document, the series refuses any other
    /// with a date before this one (Despacho n.º 8632/2014, 3.4.2).
    FutureDate,
    /// Only a warning, but someone has to confirm that the clock is right (Despacho n.º 8632/2014,
    /// 3.4.3).
    ClockBehind,
    /// Only a warning, but someone has to confirm it: it isn't the VAT rate that we know for this region and
    /// this date (Código do IVA, article 18). Our list may be missing a regional budget. It's in the field that
    /// may be wrong: the kind of VAT, the region or the rate.
    UnusualVatRate,
    /// Only a warning, but someone has to confirm it: the draft came with a copy of the database that was put back,
    /// and may have been issued after the copy was made.
    FromACopy,
    /// Only a warning: the line costs nothing. A gift can also have VAT (Código do IVA, article 3(3)(f)).
    FreeLine,
    /// A lower price that takes less than a cent, or a cent that the notes before it already took
    /// (docs/duvidas-at.md, 7.1). The note would have no value at all.
    TooLittle,
    /// Only a warning, in a note for everything that is left of an invoice: it doesn't take what these debit
    /// notes added (docs/duvidas-at.md, 7.3).
    DebitNotesStay,
    /// The invoice has receipts, and another one can't take them yet.
    ReceiptsStay,
    /// The invoice to replace is an invoice-receipt, and nobody can say yet how the new one was paid.
    InvoiceReceiptStays,
    /// Another invoice would say the same about the customer.
    SameCustomer,
    /// Units came back for less than they cost, and an invoice can't have only what is left of them.
    ValueWithoutUnits,
    /// The invoice has debit notes, which would stay with the wrong customer. `value` has their numbers.
    DebitNotesOfOther,
    /// The credit note isn't the one that took everything that was left of the invoice.
    NotTheLastNote,
    /// The credit note has a date that hasn't come yet, in `value`, and the new invoice can't be before it.
    NoteInFuture,
    /// Only a warning, but someone has to confirm it: the invoice was already credited, and nobody knows why.
    SaleStands,
    /// Only a warning, but someone has to confirm it: how much the invoice and the note differ, in `value`.
    CentsDiffer,
    /// Only a warning, but someone has to confirm it: how much less than the wrong invoice the new one has, in `value`,
    /// because other notes still count.
    LessThanInvoice,
    /// Only a warning, but someone has to confirm it: the note in `value` says that units came back, and the new invoice
    /// charges them again.
    UnitsNotReturned,
    /// Only a warning, but someone has to confirm it: the VAT was corrected since. `value` has the rate
    /// that it had, the one that it has and how much the VAT differs, as in `6 23 6.80`.
    VatCorrectedSince,
    /// More than what rounding can explain.
    NotTheSameAmount,
    /// Only a warning: the base of the note is this far from what its lines cost, so that the totals of all the notes are
    /// the one of the invoice (docs/duvidas-at.md, 7.1).
    BaseMoves,
    /// Only a warning: the note takes this much less VAT than was left, because its total has no room for more
    /// (docs/duvidas-at.md, 7.1).
    VatDoesNotFit,
    // What was received for a sale, in the payments and the withholdings of the draft.
    /// Only an invoice-receipt can be issued with it.
    OnlyInInvoiceReceipts,
    Zero,
    /// In stamp duty, SAF-T only takes the code of the item (Portaria n.º 302/2016, annex I, 4.1.4.21.2).
    NotAnItem,
    /// The payments and what was withheld are less than the total. An invoice-receipt is of all of it, which is
    /// our choice.
    PaidTooLittle,
    PaidTooMuch,
    /// The total is zero, so there is nothing to receive.
    NothingToPay,
    /// The payment is of a day after the sale, which takes an invoice and a receipt (AT, frequently asked
    /// questions 5813 and 5855).
    SoldBefore,
    /// The payment is of a day before the sale.
    PaidBeforeSale,
    PaymentInFuture,
    PaymentAfterDocument,
    /// Only a warning, but someone has to confirm it: the sale and the payment are of the same day, but before the document. It's late, or it takes
    /// the place of one that was cancelled.
    PaidEarlier,
    /// Only a warning: something was withheld, and the invoice-receipt also has the words that waive it. Both are right only
    /// if a part has another rule (Código do IRS, article 101-B(1)): the reimbursement of expenses can be waived by itself,
    /// and commissions for closing contracts never are.
    WithheldAndWaived,
    /// Receipts in the cash accounting scheme aren't supported yet.
    CashVatReceipt,
    /// Only a warning, but someone has to confirm it: the customer owes an invoice of the same amount. If this is that
    /// money, the sale would be invoiced twice.
    MayPayInvoice,
    /// Only a warning, but someone has to confirm it: there is already something with the same money of this customer.
    RepeatedPayment,
    /// Only a warning, but someone has to confirm it: a part was in cash, in a sale of 3000 euros or more (Lei Geral
    /// Tributária, article 63-E).
    LargeSaleInCash,
    // In the particulars of a company.
    /// This kind of company doesn't have it.
    NotOfThisKind,
    NotAnAmount,
    MoreThanCapital,
    /// Someone answered that it's half of the capital or less.
    MoreThanHalfCapital,
    /// The answer is about half of another capital.
    CapitalChanged,
    RepeatedRegistration,
    TooManyRegistrations,
    // In a new series.
    /// Something besides unaccented letters and digits, with single `.`, `_` or `-` between them.
    SeriesCodeCharacters,
    /// It starts with `AT`, as the ones of the programs of the AT.
    SeriesCodeOfTheAt,
    /// The company already has, or had, one of this kind with this code.
    SeriesCodeTaken,
    /// There is one of this kind that takes the same documents. `value` has its code.
    SeriesAlreadyOpen,
    /// The company came from a copy, which doesn't know what was used after it, and nobody confirmed the code.
    MayHaveBeenUsed,
    /// Only a real series has it, and the program isn't certified.
    OnlyWithCertificate,
    /// A newer version of the program saved one, and this one would take it out without knowing what it is.
    UnknownRegistration,
    /// The note doesn't fit in its invoice.
    Correction(CorrectionError),
}

impl ProblemCode {
    pub fn code(self) -> &'static str {
        match self {
            Self::Required => "required",
            Self::Invalid => "invalid",
            Self::TooPrecise => "too_precise",
            Self::TooShort => "too_short",
            Self::TooLong => "too_long",
            Self::InvalidCharacters => "invalid_characters",
            Self::InvalidUserCode => "invalid_user_code",
            Self::NotFound => "not_found",
            Self::TooManyLines => "too_many_lines",
            Self::ComesFromInvoice => "comes_from_invoice",
            Self::OnlyInNotes => "only_in_notes",
            Self::Reserved => "reserved",
            Self::InvalidEmail => "invalid_email",
            Self::EmailInUse => "email_in_use",
            Self::EmailWasAccepted => "email_was_accepted",
            Self::Taken => "taken",
            Self::HasDocuments => "has_documents",
            Self::LockedNif => "locked_nif",
            Self::LockedName => "locked_name",
            Self::NifCheckDigit => "nif_check_digit",
            Self::CustomerWithoutNif => "customer_without_nif",
            Self::CustomerWithoutAddress => "customer_without_address",
            Self::CustomerWithoutName => "customer_without_name",
            Self::NameUnlessPrivate => "name_unless_private",
            Self::MayBePrivate => "may_be_private",
            Self::CompanyStopped => "company_stopped",
            Self::NoProducer => "no_producer",
            Self::SeriesClosed => "series_closed",
            Self::SeriesFull => "series_full",
            Self::UnsupportedType => "unsupported_type",
            Self::WrongSeries => "wrong_series",
            Self::OnlyInCreditNotes => "only_in_credit_notes",
            Self::OnlyInDebitNotes => "only_in_debit_notes",
            Self::OtherDraft => "other_draft",
            Self::DateTooOld => "date_too_old",
            Self::DateBeforeLast => "date_before_last",
            Self::Negative => "negative",
            Self::OutOfRange => "out_of_range",
            Self::VatDoesNotMatchCategory => "vat_does_not_match_category",
            Self::OnlyWithoutVat => "only_without_vat",
            Self::NotValidOnDate => "not_valid_on_date",
            Self::MarginScheme => "margin_scheme",
            Self::DependsOnCustomer => "depends_on_customer",
            Self::NeedsTaxablePerson => "needs_taxable_person",
            Self::NeedsCustomerNif => "needs_customer_nif",
            Self::NeedsCustomerAddress => "needs_customer_address",
            Self::TooManyRegions => "too_many_regions",
            Self::TooLarge => "too_large",
            Self::CannotPrint => "cannot_print",
            Self::Refused => "refused",
            Self::FutureDate => "future_date",
            Self::ClockBehind => "clock_behind",
            Self::UnusualVatRate => "unusual_vat_rate",
            Self::FromACopy => "from_a_copy",
            Self::FreeLine => "free_line",
            Self::TooLittle => "too_little",
            Self::DebitNotesStay => "debit_notes_stay",
            Self::ReceiptsStay => "receipts_stay",
            Self::InvoiceReceiptStays => "invoice_receipt_stays",
            Self::SameCustomer => "same_customer",
            Self::ValueWithoutUnits => "value_without_units",
            Self::DebitNotesOfOther => "debit_notes_of_other",
            Self::NotTheLastNote => "not_the_last_note",
            Self::NoteInFuture => "note_in_future",
            Self::SaleStands => "sale_stands",
            Self::CentsDiffer => "cents_differ",
            Self::LessThanInvoice => "less_than_invoice",
            Self::UnitsNotReturned => "units_not_returned",
            Self::VatCorrectedSince => "vat_corrected_since",
            Self::NotTheSameAmount => "not_the_same_amount",
            Self::BaseMoves => "base_moves",
            Self::VatDoesNotFit => "vat_does_not_fit",
            Self::OnlyInInvoiceReceipts => "only_in_invoice_receipts",
            Self::Zero => "zero",
            Self::NotAnItem => "not_an_item",
            Self::PaidTooLittle => "paid_too_little",
            Self::PaidTooMuch => "paid_too_much",
            Self::NothingToPay => "nothing_to_pay",
            Self::SoldBefore => "sold_before",
            Self::PaidBeforeSale => "paid_before_sale",
            Self::PaymentInFuture => "payment_in_future",
            Self::PaymentAfterDocument => "payment_after_document",
            Self::PaidEarlier => "paid_earlier",
            Self::WithheldAndWaived => "withheld_and_waived",
            Self::CashVatReceipt => "cash_vat_receipt",
            Self::MayPayInvoice => "may_pay_invoice",
            Self::RepeatedPayment => "repeated_payment",
            Self::LargeSaleInCash => "large_sale_in_cash",
            Self::NotOfThisKind => "not_of_this_kind",
            Self::NotAnAmount => "not_an_amount",
            Self::MoreThanCapital => "more_than_capital",
            Self::MoreThanHalfCapital => "more_than_half_capital",
            Self::CapitalChanged => "capital_changed",
            Self::RepeatedRegistration => "repeated_registration",
            Self::TooManyRegistrations => "too_many_registrations",
            Self::SeriesCodeCharacters => "series_code_characters",
            Self::SeriesCodeOfTheAt => "series_code_of_the_at",
            Self::SeriesCodeTaken => "series_code_taken",
            Self::SeriesAlreadyOpen => "series_already_open",
            Self::MayHaveBeenUsed => "may_have_been_used",
            Self::OnlyWithCertificate => "only_with_certificate",
            Self::UnknownRegistration => "unknown_registration",
            Self::Correction(why) => why.code(),
        }
    }
}

impl fmt::Display for ProblemCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Required => "it's missing",
            Self::Invalid => "it isn't valid",
            Self::TooPrecise => "it has too many digits to be calculated exactly",
            Self::TooShort => "it's too short",
            Self::TooLong => "it's too long",
            Self::InvalidCharacters => "it has characters that can't be there",
            Self::InvalidUserCode => "it isn't the code of a user",
            Self::NotFound => "the company doesn't have it",
            Self::TooManyLines => "there are too many lines",
            Self::ComesFromInvoice => "a note takes it from the invoice",
            Self::OnlyInNotes => "only credit and debit notes have it",
            Self::Reserved => "no customer can have this code",
            Self::InvalidEmail => "it isn't a single email address",
            Self::EmailInUse => "the address is still in use",
            Self::EmailWasAccepted => "the customer accepted the address",
            Self::Taken => "another record has this code",
            Self::HasDocuments => "it was in a document, so it can't change any more",
            Self::LockedNif => "no invoice can have this NIF, and it can't change any more",
            Self::LockedName => {
                "no invoice can have this name, and it can't change until there is a NIF"
            }
            Self::NifCheckDigit => "the NIF may have a typing mistake",
            Self::CustomerWithoutNif => "whoever does business needs the NIF in the invoice",
            Self::CustomerWithoutAddress => {
                "whoever does business needs the address in the invoice"
            }
            Self::CustomerWithoutName => "the invoice only has the NIF of the customer",
            Self::NameUnlessPrivate => "only whoever isn't a taxable person can go without a name",
            Self::MayBePrivate => "nobody said whether this person is a taxable person",
            Self::CompanyStopped => "the company is stopped, because its documents changed",
            Self::NoProducer => "this version doesn't say who makes it",
            Self::SeriesClosed => "the series is closed",
            Self::SeriesFull => "the series has no numbers left",
            Self::UnsupportedType => "documents of this type can't be issued yet",
            Self::WrongSeries => "invoices and notes have different series",
            Self::OnlyInCreditNotes => "only a credit note has this",
            Self::OnlyInDebitNotes => "only a debit note has this",
            Self::OtherDraft => "the draft is of another type of document",
            Self::DateTooOld => "no SAF-T file could have a date before 2000",
            Self::DateBeforeLast => "the date is before the last document of the series",
            Self::Negative => "it can't be negative",
            Self::OutOfRange => "it isn't between 0 and 100",
            Self::VatDoesNotMatchCategory => {
                "exempt and not subject lines have a zero VAT rate, and the others don't"
            }
            Self::OnlyWithoutVat => "only lines without VAT have a reason for it",
            Self::NotValidOnDate => "this reason isn't valid on this date",
            Self::MarginScheme => "margin schemes aren't supported yet",
            Self::DependsOnCustomer => "the reason depends on the customer, and not on the product",
            Self::NeedsTaxablePerson => "this reason is only for a taxable person",
            Self::NeedsCustomerNif => "this reason needs the NIF of the customer",
            Self::NeedsCustomerAddress => {
                "this reason needs the name and the address of the customer"
            }
            Self::TooManyRegions => "a QR code has room for three tax regions",
            Self::TooLarge => "the total doesn't fit in the QR code",
            Self::CannotPrint => "the PDF can't show some of its characters",
            Self::Refused => "it can't be issued like this",
            Self::FutureDate => {
                "after this document, the series refuses any other with a date before this one"
            }
            Self::ClockBehind => "the clock is behind the last document of the company",
            Self::UnusualVatRate => "it isn't the usual VAT rate in this region and on this date",
            Self::FromACopy => "it may have been issued after the copy that was put back",
            Self::FreeLine => "the line costs nothing, and a gift may have VAT",
            Self::TooLittle => "it's less than a cent, or the notes before it already took it",
            Self::DebitNotesStay => "it doesn't take what the debit notes added",
            Self::ReceiptsStay => "the program can't move the receipts to another invoice",
            Self::InvoiceReceiptStays => "the program can't move what was paid to another invoice",
            Self::SameCustomer => "the new invoice would say the same about the customer",
            Self::ValueWithoutUnits => "what is left isn't of any unit",
            Self::DebitNotesOfOther => "the invoice has debit notes",
            Self::NotTheLastNote => "it isn't the note that took what was left",
            Self::NoteInFuture => "the date of the note hasn't come yet",
            Self::SaleStands => "someone has to say that the sale stands",
            Self::CentsDiffer => "the invoice and the note aren't the same to the cent",
            Self::LessThanInvoice => "it's less than the wrong invoice",
            Self::UnitsNotReturned => "the note says that units came back",
            Self::VatCorrectedSince => "the VAT was corrected after the note",
            Self::NotTheSameAmount => "it isn't what was left in the lines of the invoice",
            Self::BaseMoves => "its base is some cents away from its lines, for the total",
            Self::VatDoesNotFit => "its total has no room for all the VAT that was left",
            Self::OnlyInInvoiceReceipts => "only an invoice-receipt says that it was paid",
            Self::Zero => "it has to be more than zero",
            Self::NotAnItem => "stamp duty takes the code of the item",
            Self::PaidTooLittle => "what was received is less than the total",
            Self::PaidTooMuch => "what was received is more than the total",
            Self::NothingToPay => "the total is zero, so nothing was received",
            Self::SoldBefore => "the sale was before the payment",
            Self::PaidBeforeSale => "the payment was before the sale",
            Self::PaymentInFuture => "the payment has a day that hasn't come yet",
            Self::PaymentAfterDocument => "the payment is after the date of the document",
            Self::PaidEarlier => "the sale and the payment were before the date of the document",
            Self::WithheldAndWaived => "it has tax withheld and the words that waive it",
            Self::CashVatReceipt => "receipts in the cash accounting scheme aren't supported yet",
            Self::MayPayInvoice => "the customer owes an invoice of the same amount",
            Self::RepeatedPayment => {
                "the same money of this customer is already in another document"
            }
            Self::LargeSaleInCash => "the sale is of 3000 euros or more, and a part was in cash",
            Self::NotOfThisKind => "this kind of company doesn't have it",
            Self::NotAnAmount => "it isn't an amount in euros and cents, or it's too large",
            Self::MoreThanCapital => "it's more than the capital",
            Self::MoreThanHalfCapital => "it's more than half of the capital",
            Self::CapitalChanged => "the capital changed, and this has to be answered again",
            Self::RepeatedRegistration => "it's in the list twice",
            Self::TooManyRegistrations => "the list is too long",
            Self::SeriesCodeCharacters => {
                "it can only have unaccented letters and digits, with one of . _ - between them"
            }
            Self::SeriesCodeOfTheAt => "the codes that start with AT belong to the AT",
            Self::SeriesCodeTaken => "the company already used this code for this kind of document",
            Self::SeriesAlreadyOpen => "there is already an open series of this kind",
            Self::MayHaveBeenUsed => {
                "a copy was put back, and the code may have been used after it"
            }
            Self::OnlyWithCertificate => "only a series of a certified program has it",
            Self::UnknownRegistration => {
                "there is one that this version doesn't know, and that wasn't sent"
            }
            Self::Correction(why) => return why.fmt(f),
        })
    }
}

impl Serialize for ProblemCode {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.code())
    }
}

/// An amount exactly as the database gives it back, so `007` is `7` and `-0` is `0`.
pub(crate) fn amount(text: &str) -> Result<String, ProblemCode> {
    decimal(text).map(|amount| amount.to_string())
}

pub(crate) fn decimal(text: &str) -> Result<Decimal, ProblemCode> {
    parse_decimal(text).ok_or_else(|| {
        // Everything else that isn't exact, such as `1e3`, `NaN` or `1,5`, has other characters.
        let is_number = text.contains(|it: char| it.is_ascii_digit())
            && !text.contains(|it: char| !it.is_ascii_digit() && it != '.' && it != '-');
        if is_number && text.len() > 28 {
            ProblemCode::TooPrecise
        } else {
            ProblemCode::Invalid
        }
    })
}

/// A day that exists. Postgres has no year 0.
pub(crate) fn date(text: &str) -> Result<(), ProblemCode> {
    if is_date(text) && !text.starts_with("0000") {
        Ok(())
    } else {
        Err(ProblemCode::Invalid)
    }
}

/// Postgres can't keep this character in a text.
pub(crate) fn storable(text: &str) -> Result<(), ProblemCode> {
    if text.contains('\0') {
        Err(ProblemCode::InvalidCharacters)
    } else {
        Ok(())
    }
}

/// Whether SAF-T can have a text with this many characters. The same as in the engine, which stops at
/// the first one.
pub(crate) fn text_problem(text: &str, shortest: usize, longest: usize) -> Option<ProblemCode> {
    let is_forbidden = |it| match it {
        '\t' | '\n' | '\r' => false,
        _ => it < ' ' || matches!(it, '\u{fffe}' | '\u{ffff}'),
    };
    let length = text.chars().count();
    if length == 0 {
        Some(ProblemCode::Required)
    } else if length < shortest {
        Some(ProblemCode::TooShort)
    } else if length > longest {
        Some(ProblemCode::TooLong)
    } else {
        text.contains(is_forbidden)
            .then_some(ProblemCode::InvalidCharacters)
    }
}

/// The same, with the field and what has to be mentioned.
pub(crate) fn text_in(
    field: &'static str,
    text: &str,
    shortest: usize,
    longest: usize,
) -> Option<FieldProblem> {
    let code = text_problem(text, shortest, longest)?;
    Some(FieldProblem {
        value: (code == ProblemCode::TooShort).then(|| shortest.to_string()),
        ..FieldProblem::new(code, field)
    })
}

/// Adds why the PDF of a document couldn't show a text, if the field has no other problem. To whoever
/// reads it, a text with nothing but characters that nobody sees is missing.
pub(crate) fn check_letters(problems: &mut Vec<FieldProblem>, field: &'static str, text: &str) {
    if problems.iter().any(|it| it.field == Some(field)) {
        return;
    }
    let missing = missing_letters([text]);
    if is_blank(text) {
        problems.push(FieldProblem::new(ProblemCode::Required, field));
    } else if !missing.is_empty() {
        problems.push(FieldProblem {
            value: Some(missing),
            ..FieldProblem::new(ProblemCode::CannotPrint, field)
        });
    }
}
