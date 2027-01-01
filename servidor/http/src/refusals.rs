// SPDX-License-Identifier: AGPL-3.0-or-later
//! What the library says no to, in the codes of the contract. Nothing here has a `_`, so that a new error
//! doesn't compile until someone chooses its code.

use crate::answer::{Failure, busy, invalid, invalid_fields, not_done};
use crate::log;
use open_fatura_servidor::{
    CorrectionError, DocumentWarning, DraftError, EmailProblem, FieldProblem, IssueError,
    PrintingError, ProblemCode, RecordError, SignerError, check_reason,
};
use open_fatura_servidor_contract as contract;
use open_fatura_servidor_contract::{Code, FieldCode, Problem};
use std::io::{self, ErrorKind};
use uuid::Uuid;

/// What stops something about documents, drafts or records. None of these says that an earlier request did
/// nothing.
pub(crate) fn refused(error: IssueError, company: Uuid) -> Failure {
    match error {
        // Someone who isn't in the company can't find out that it exists.
        IssueError::NotFound | IssueError::UnknownUser => Code::NotFound.into(),
        IssueError::SignedOut => Code::SignedOut.into(),
        IssueError::MustChangePassword => Code::MustChangePassword.into(),
        IssueError::NotAllowed => Code::NotAllowed.into(),
        IssueError::DraftChanged => Code::DraftChanged.into(),
        IssueError::DraftDeleted => Code::DraftDeleted.into(),
        IssueError::SeriesClosed => Code::SeriesClosed.into(),
        IssueError::NoProducer => Code::NoProducer.into(),
        IssueError::SeriesBeforeCertificate => Code::SeriesBeforeCertificate.into(),
        IssueError::OnlyTraining => {
            Failure::internal("this version only has series for training, without a certificate")
        }
        // Only issuing gives these two. Asking again changes nothing: it's in the installation.
        IssueError::KeyReused => Failure::from(Code::KeyReused)
            .because("the key of the signing program has the version of another key"),
        IssueError::KeyNotProved => Failure::from(Code::KeyNotProved)
            .because("no document proved which key the signing program has"),
        IssueError::NeedsConfirmation { warnings, details } => {
            needs_confirmation(&warnings, details)
        }
        IssueError::InvalidCursor => invalid("after", FieldCode::Invalid),
        IssueError::InvalidSearch => invalid("q", FieldCode::InvalidCharacters),
        IssueError::InvalidDay(field) => invalid(field, FieldCode::Invalid),
        // Of what was asked for. The other documents can still be seen in a company that already stopped.
        IssueError::Stopped => {
            log::stopped(company, 1);
            Code::CompanyStopped.into()
        }
        // Asking again changes nothing, and the log of the next look says what to do.
        IssueError::RestoredCopy => Failure::from(Code::CompanyUnavailable)
            .because("the database is a copy that was put back"),
        IssueError::NewerDatabase => Failure::from(Code::CompanyUnavailable)
            .because("the tables are of a newer version of the program"),
        IssueError::Busy => busy().because("something else is changing the same data"),
        IssueError::Database(error) => not_done(&error),
        IssueError::CannotShow(why) => Failure::internal(why),
        // Only a new signature gives these, and the document wasn't saved without one.
        IssueError::Signer(error) => Failure::from(Code::SigningUnavailable).because(match error {
            SignerError::Unavailable(_) => "the signing program isn't available",
            SignerError::TimedOut => "the signing program took too long",
            // What it says can have part of the document.
            SignerError::Refused(_) => "the signing program refused the document",
            SignerError::BadAnswer => "the signing program gave a wrong signature",
            SignerError::UnknownKey(_) => {
                "OPEN_FATURA_KEYS doesn't have the key of the signing program"
            }
        }),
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
        IssueError::Printing(PrintingError::NewerSheet) => Failure::from(Code::NewerDocument)
            .because("only a newer version of this program can print the document"),
        // What it says can have part of the document.
        IssueError::Printing(PrintingError::Refused(_)) => {
            Failure::internal("the printing program refused the document")
        }
        // Issuing asks `check_draft` for the fields, and never gets here with these (`is_about_the_draft`).
        IssueError::Invalid(_)
        | IssueError::UnsupportedType(_)
        | IssueError::CannotCorrect(_)
        | IssueError::Numbering(_)
        | IssueError::Original(_)
        | IssueError::Qr(_)
        | IssueError::CustomerMissing
        | IssueError::CannotPrint(_) => Failure::internal("the document can't be as it is"),
        // Only cancelling gives these.
        IssueError::OriginalNotRecovered => {
            invalid_field("original_recovered", FieldCode::OriginalNotRecovered)
        }
        IssueError::OriginalWasPrinted => {
            invalid_field("original_printed", FieldCode::OriginalWasPrinted)
        }
        IssueError::BeingSent => invalid_field("", FieldCode::BeingSent),
        IssueError::HasCorrections => invalid_field("", FieldCode::HasNotes),
        IssueError::HasReceipts => invalid_field("", FieldCode::HasReceipts),
        IssueError::HasLaterNotes => invalid_field("", FieldCode::HasLaterNotes),
        IssueError::HasReplacement(number) => {
            let problem = contract::FieldProblem::in_field("", FieldCode::HasReplacement);
            invalid_fields(vec![problem.with_value(&number)])
        }
        // Only sending by email gives these.
        IssueError::EmailChanged => Code::EmailChanged.into(),
        IssueError::CannotEmail(why) => invalid_fields(cannot_email(&why)),
        IssueError::AddressNotConfirmed => {
            invalid_field("address_confirmed", FieldCode::AddressNotConfirmed)
        }
        IssueError::NotAMistake(day) => {
            let problem = contract::FieldProblem::in_field("", FieldCode::NotAMistake);
            invalid_fields(vec![problem.with_value(&day)])
        }
        IssueError::TooSoonToErase(day) => {
            let problem =
                contract::FieldProblem::in_field("before_the_day", FieldCode::TooSoonToErase);
            invalid_fields(vec![problem.with_value(&day)])
        }
        // Only exporting gives these.
        IssueError::InvalidPeriod => Code::InvalidPeriod.into(),
        IssueError::NothingToExport => Code::NothingToExport.into(),
        IssueError::File(error) => no_file(&error),
    }
}

/// Why something can't go by email. None of it is in what was asked.
pub(crate) fn cannot_email(why: &[EmailProblem]) -> Vec<contract::FieldProblem> {
    let code = |it: &EmailProblem| match it {
        EmailProblem::NoMailServer => FieldCode::NoMailServer,
        EmailProblem::CompanyWithoutEmail => FieldCode::CompanyWithoutEmail,
        EmailProblem::CompanyEmailFromACopy => FieldCode::CompanyEmailFromACopy,
        EmailProblem::NoCustomerRecord => FieldCode::NoCustomerRecord,
        EmailProblem::CustomerWithoutEmail => FieldCode::CustomerWithoutEmail,
        EmailProblem::CustomerNotAsked => FieldCode::CustomerNotAsked,
        EmailProblem::CustomerRefused => FieldCode::CustomerRefused,
        EmailProblem::EmailFromACopy => FieldCode::EmailFromACopy,
        EmailProblem::Cancelled => FieldCode::CancelledIsNotSent,
        EmailProblem::Recovered => FieldCode::RecoveredIsNotSent,
        EmailProblem::StillSending => FieldCode::StillSending,
    };
    let problem = |it| contract::FieldProblem::in_field("", code(it));
    why.iter().map(problem).collect()
}

/// Asking again changes nothing until someone makes room, so whoever looks after the program has to know which
/// disk it is. What the system says could have the place of the file.
pub(crate) fn no_file(error: &io::Error) -> Failure {
    Failure::internal(match error.kind() {
        ErrorKind::StorageFull | ErrorKind::QuotaExceeded => {
            "the disk with the temporary files (TMPDIR) is full"
        }
        _ => "the folder for temporary files (TMPDIR) can't be used",
    })
}

/// The reason can't be corrected after the document is cancelled, so whoever asks has to know what is wrong. With
/// everything at once: the library says one thing at a time.
pub(crate) fn refused_cancellation(error: IssueError, company: Uuid, reason: &str) -> Failure {
    // The original comes before the reason, so whoever is refused for the reason has nothing else wrong.
    let original = match error {
        IssueError::OriginalNotRecovered => {
            Some(("original_recovered", FieldCode::OriginalNotRecovered))
        }
        IssueError::OriginalWasPrinted => Some(("original_printed", FieldCode::OriginalWasPrinted)),
        IssueError::Invalid(_) => None,
        _ => return refused(error, company),
    };
    let original = original.map(|(name, code)| contract::FieldProblem::in_field(name, code));
    let mut errors = fields(check_reason(reason).into_iter().collect());
    errors.extend(original);
    if errors.is_empty() {
        return refused(error, company);
    }
    invalid_fields(errors)
}

fn invalid_field(name: &str, code: FieldCode) -> Failure {
    invalid_fields(vec![contract::FieldProblem::in_field(name, code)])
}

/// The place in `SaveNote` of what is wrong in the draft that it makes.
pub(crate) fn refused_note(
    error: DraftError,
    company: Uuid,
    correction: &contract::NoteCorrection,
) -> Failure {
    let DraftError::Invalid(problems) = error else {
        return refused_draft(error, company);
    };
    let place = |problem: FieldProblem| {
        let list = match correction {
            contract::NoteCorrection::Everything(_) => "correction",
            contract::NoteCorrection::Lines(_) => "correction.lines",
            contract::NoteCorrection::Vat(_) => "correction.vat.lines",
        };
        let change = match (correction, problem.line) {
            (contract::NoteCorrection::Lines(lines), Some(line)) => {
                lines.get(usize::from(line).saturating_sub(1))
            }
            _ => None,
        };
        let name = match problem.field.unwrap_or_default() {
            "corrects.reason" => "reason",
            "corrects.invoice_id" => "invoice_id",
            "corrects_line" => "line_number",
            "quantity" => "units",
            "unit_price" | "discount_percent" => match change.map(|it| &it.change) {
                Some(contract::NoteChange::Returned(_)) => "change.returned.unit_value",
                Some(contract::NoteChange::More(_)) => "change.more.by",
                _ => "change.less.by",
            },
            "lines" => list,
            name => name,
        };
        let code = field_code(problem.code);
        let found = match (correction, problem.line) {
            // The person wrote no lines, so nobody could find it.
            (contract::NoteCorrection::Everything(_), Some(_)) => {
                contract::FieldProblem::in_field("correction", code)
            }
            (_, Some(line)) => contract::FieldProblem::in_correction(list, line.into(), name, code),
            (_, None) => contract::FieldProblem::in_field(name, code),
        };
        match problem.value {
            Some(value) => found.with_value(&value),
            None => found,
        }
    };
    invalid_fields(problems.into_iter().map(place).collect())
}

/// Whether it's something in the draft that someone can correct.
pub(crate) fn is_about_the_draft(error: &IssueError) -> bool {
    matches!(
        error,
        IssueError::Invalid(_)
            | IssueError::UnsupportedType(_)
            | IssueError::CannotCorrect(_)
            | IssueError::Numbering(_)
            | IssueError::Qr(_)
            | IssueError::CustomerMissing
            | IssueError::CannotPrint(_)
    )
}

pub(crate) fn refused_draft(error: DraftError, company: Uuid) -> Failure {
    match error {
        DraftError::Invalid(problems) => invalid_fields(fields(problems)),
        // The screen reads the draft to show both. This one already lost the race.
        DraftError::Changed(_) => Code::ChangedMeanwhile.into(),
        DraftError::Deleted => Code::DraftDeleted.into(),
        DraftError::Issued => Code::DraftIssued.into(),
        DraftError::Other(error) => refused(error, company),
    }
}

pub(crate) fn refused_record<T>(error: RecordError<T>, company: Uuid) -> Failure {
    match error {
        RecordError::Invalid(problems) => invalid_fields(fields(problems)),
        // As with a draft.
        RecordError::Changed(_) => Code::ChangedMeanwhile.into(),
        RecordError::Other(error) => refused(error, company),
    }
}

/// With the text of each one, because whoever issues may not have seen them before.
fn needs_confirmation(warnings: &[DocumentWarning], details: Vec<FieldProblem>) -> Failure {
    let errors = details.into_iter().map(field);
    let problem = Problem {
        errors: errors.collect(),
        to_confirm: to_confirm(warnings),
        ..Code::NeedsConfirmation.into()
    };
    problem.into()
}

pub(crate) fn to_confirm(warnings: &[DocumentWarning]) -> Vec<contract::Warning> {
    let warning = |it: &DocumentWarning| match it {
        DocumentWarning::FutureDate => contract::Warning::FutureDate,
        DocumentWarning::ClockBehind => contract::Warning::ClockBehind,
        DocumentWarning::UnusualVatRate => contract::Warning::UnusualVatRate,
        DocumentWarning::FromACopy => contract::Warning::FromACopy,
        DocumentWarning::PaidEarlier => contract::Warning::PaidEarlier,
        DocumentWarning::MayPayInvoice => contract::Warning::MayPayInvoice,
        DocumentWarning::RepeatedPayment => contract::Warning::RepeatedPayment,
        DocumentWarning::LargeSaleInCash => contract::Warning::LargeSaleInCash,
    };
    warnings.iter().map(warning).collect()
}

/// The ones that an invoice can have.
pub(crate) fn confirmed(warnings: &[contract::Warning]) -> Vec<DocumentWarning> {
    let warning = |it: &contract::Warning| match it {
        contract::Warning::FutureDate => Some(DocumentWarning::FutureDate),
        contract::Warning::ClockBehind => Some(DocumentWarning::ClockBehind),
        contract::Warning::UnusualVatRate => Some(DocumentWarning::UnusualVatRate),
        contract::Warning::FromACopy => Some(DocumentWarning::FromACopy),
        contract::Warning::PaidEarlier => Some(DocumentWarning::PaidEarlier),
        contract::Warning::MayPayInvoice => Some(DocumentWarning::MayPayInvoice),
        contract::Warning::RepeatedPayment => Some(DocumentWarning::RepeatedPayment),
        contract::Warning::LargeSaleInCash => Some(DocumentWarning::LargeSaleInCash),
        contract::Warning::RepeatedReceipt
        | contract::Warning::SaleStands
        | contract::Warning::CentsDiffer
        | contract::Warning::LessThanInvoice
        | contract::Warning::UnitsNotReturned
        | contract::Warning::VatCorrectedSince => None,
    };
    warnings.iter().filter_map(warning).collect()
}

pub(crate) fn fields(problems: Vec<FieldProblem>) -> Vec<contract::FieldProblem> {
    problems.into_iter().map(field).collect()
}

fn field(problem: FieldProblem) -> contract::FieldProblem {
    let FieldProblem {
        code,
        line,
        field,
        value,
    } = problem;
    let (code, field) = (field_code(code), field.unwrap_or_default());
    let list = field.split_once('.');
    let list =
        list.filter(|(list, _)| matches!(*list, "payments" | "withholdings" | "registrations"));
    let problem = match line {
        Some(line) if let Some((list, field)) = list => {
            contract::FieldProblem::in_item(list, line.into(), field, code)
        }
        Some(line) => contract::FieldProblem::in_line(line.into(), field, code),
        None => contract::FieldProblem::in_field(field, code),
    };
    match value {
        Some(value) => problem.with_value(&value),
        None => problem,
    }
}

fn field_code(code: ProblemCode) -> FieldCode {
    use CorrectionError as Why;
    match code {
        ProblemCode::Required => FieldCode::Required,
        ProblemCode::Invalid => FieldCode::Invalid,
        ProblemCode::TooPrecise => FieldCode::TooPrecise,
        ProblemCode::TooShort => FieldCode::TooShort,
        ProblemCode::TooLong => FieldCode::TooLong,
        ProblemCode::InvalidCharacters => FieldCode::InvalidCharacters,
        ProblemCode::InvalidUserCode => FieldCode::InvalidUserCode,
        ProblemCode::NotFound => FieldCode::NotFound,
        ProblemCode::TooManyLines => FieldCode::TooManyLines,
        ProblemCode::ComesFromInvoice => FieldCode::ComesFromInvoice,
        ProblemCode::OnlyInNotes => FieldCode::OnlyInNotes,
        ProblemCode::Reserved => FieldCode::Reserved,
        ProblemCode::InvalidEmail => FieldCode::InvalidEmail,
        ProblemCode::EmailInUse => FieldCode::EmailInUse,
        ProblemCode::EmailWasAccepted => FieldCode::EmailWasAccepted,
        ProblemCode::Taken => FieldCode::Taken,
        ProblemCode::HasDocuments => FieldCode::HasDocuments,
        ProblemCode::LockedNif => FieldCode::LockedNif,
        ProblemCode::LockedName => FieldCode::LockedName,
        ProblemCode::NifCheckDigit => FieldCode::NifCheckDigit,
        ProblemCode::CustomerWithoutNif => FieldCode::CustomerWithoutNif,
        ProblemCode::CustomerWithoutAddress => FieldCode::CustomerWithoutAddress,
        ProblemCode::CustomerWithoutName => FieldCode::CustomerWithoutName,
        ProblemCode::NameUnlessPrivate => FieldCode::NameUnlessPrivate,
        ProblemCode::MayBePrivate => FieldCode::MayBePrivate,
        ProblemCode::CompanyStopped => FieldCode::CompanyStopped,
        ProblemCode::NoProducer => FieldCode::NoProducer,
        ProblemCode::SeriesClosed => FieldCode::SeriesClosed,
        ProblemCode::SeriesFull => FieldCode::SeriesFull,
        ProblemCode::UnsupportedType => FieldCode::UnsupportedType,
        ProblemCode::WrongSeries => FieldCode::WrongSeries,
        ProblemCode::OnlyInCreditNotes => FieldCode::OnlyInCreditNotes,
        ProblemCode::OnlyInDebitNotes => FieldCode::OnlyInDebitNotes,
        ProblemCode::OtherDraft => FieldCode::OtherDraft,
        ProblemCode::TooLittle => FieldCode::TooLittle,
        ProblemCode::DebitNotesStay => FieldCode::DebitNotesStay,
        ProblemCode::ReceiptsStay => FieldCode::ReceiptsStay,
        ProblemCode::InvoiceReceiptStays => FieldCode::InvoiceReceiptStays,
        ProblemCode::SameCustomer => FieldCode::SameCustomer,
        ProblemCode::ValueWithoutUnits => FieldCode::ValueWithoutUnits,
        ProblemCode::DebitNotesOfOther => FieldCode::DebitNotesOfOther,
        ProblemCode::NotTheLastNote => FieldCode::NotTheLastNote,
        ProblemCode::NoteInFuture => FieldCode::NoteInFuture,
        ProblemCode::SaleStands => FieldCode::SaleStands,
        ProblemCode::CentsDiffer => FieldCode::CentsDiffer,
        ProblemCode::LessThanInvoice => FieldCode::LessThanInvoice,
        ProblemCode::UnitsNotReturned => FieldCode::UnitsNotReturned,
        ProblemCode::VatCorrectedSince => FieldCode::VatCorrectedSince,
        ProblemCode::NotTheSameAmount => FieldCode::NotTheSameAmount,
        ProblemCode::BaseMoves => FieldCode::BaseMoves,
        ProblemCode::VatDoesNotFit => FieldCode::VatDoesNotFit,
        ProblemCode::DateTooOld => FieldCode::DateTooOld,
        ProblemCode::DateBeforeLast => FieldCode::DateBeforeLast,
        ProblemCode::Negative => FieldCode::Negative,
        ProblemCode::OutOfRange => FieldCode::OutOfRange,
        ProblemCode::VatDoesNotMatchCategory => FieldCode::VatDoesNotMatchCategory,
        ProblemCode::OnlyWithoutVat => FieldCode::OnlyWithoutVat,
        ProblemCode::NotValidOnDate => FieldCode::NotValidOnDate,
        ProblemCode::MarginScheme => FieldCode::MarginScheme,
        ProblemCode::DependsOnCustomer => FieldCode::DependsOnCustomer,
        ProblemCode::NeedsTaxablePerson => FieldCode::NeedsTaxablePerson,
        ProblemCode::NeedsCustomerNif => FieldCode::NeedsCustomerNif,
        ProblemCode::NeedsCustomerAddress => FieldCode::NeedsCustomerAddress,
        ProblemCode::TooManyRegions => FieldCode::TooManyRegions,
        ProblemCode::TooLarge => FieldCode::TooLarge,
        ProblemCode::CannotPrint => FieldCode::CannotPrint,
        ProblemCode::Refused => FieldCode::Refused,
        ProblemCode::FutureDate => FieldCode::FutureDate,
        ProblemCode::ClockBehind => FieldCode::ClockBehind,
        ProblemCode::UnusualVatRate => FieldCode::UnusualVatRate,
        ProblemCode::FromACopy => FieldCode::FromACopy,
        ProblemCode::MayPayInvoice => FieldCode::MayPayInvoice,
        ProblemCode::RepeatedPayment => FieldCode::RepeatedPayment,
        ProblemCode::NotOfThisKind => FieldCode::NotOfThisKind,
        ProblemCode::NotAnAmount => FieldCode::NotAnAmount,
        ProblemCode::MoreThanCapital => FieldCode::MoreThanCapital,
        ProblemCode::MoreThanHalfCapital => FieldCode::MoreThanHalfCapital,
        ProblemCode::CapitalChanged => FieldCode::CapitalChanged,
        ProblemCode::RepeatedRegistration => FieldCode::RepeatedRegistration,
        ProblemCode::TooManyRegistrations => FieldCode::TooManyRegistrations,
        ProblemCode::SeriesCodeCharacters => FieldCode::SeriesCodeCharacters,
        ProblemCode::SeriesCodeOfTheAt => FieldCode::SeriesCodeOfTheAt,
        ProblemCode::SeriesCodeTaken => FieldCode::SeriesCodeTaken,
        ProblemCode::SeriesAlreadyOpen => FieldCode::SeriesAlreadyOpen,
        ProblemCode::MayHaveBeenUsed => FieldCode::MayHaveBeenUsed,
        ProblemCode::OnlyWithCertificate => FieldCode::OnlyWithCertificate,
        ProblemCode::UnknownRegistration => FieldCode::UnknownRegistration,
        ProblemCode::LargeSaleInCash => FieldCode::LargeSaleInCash,
        ProblemCode::FreeLine => FieldCode::FreeLine,
        ProblemCode::OnlyInInvoiceReceipts => FieldCode::OnlyInInvoiceReceipts,
        ProblemCode::Zero => FieldCode::Zero,
        ProblemCode::NotAnItem => FieldCode::NotAnItem,
        ProblemCode::PaidTooLittle => FieldCode::PaidTooLittle,
        ProblemCode::PaidTooMuch => FieldCode::PaidTooMuch,
        ProblemCode::NothingToPay => FieldCode::NothingToPay,
        ProblemCode::SoldBefore => FieldCode::SoldBefore,
        ProblemCode::PaidBeforeSale => FieldCode::PaidBeforeSale,
        ProblemCode::PaymentInFuture => FieldCode::PaymentInFuture,
        ProblemCode::PaymentAfterDocument => FieldCode::PaymentAfterDocument,
        ProblemCode::PaidEarlier => FieldCode::PaidEarlier,
        ProblemCode::WithheldAndWaived => FieldCode::WithheldAndWaived,
        ProblemCode::CashVatReceipt => FieldCode::CashVatReceipt,
        ProblemCode::Correction(why) => match why {
            Why::NotAnInvoice => FieldCode::NotAnInvoice,
            Why::Cancelled => FieldCode::InvoiceCancelled,
            Why::AlreadyCredited => FieldCode::AlreadyCredited,
            Why::OtherVatScheme => FieldCode::OtherVatScheme,
            Why::BeforeInvoice => FieldCode::BeforeInvoice,
            Why::ReturnOrDiscount => FieldCode::ReturnOrDiscount,
            Why::NoQuantity => FieldCode::NoQuantity,
            Why::ChangesNothing => FieldCode::ChangesNothing,
            Why::TooMuchQuantity => FieldCode::TooMuchQuantity,
            Why::PriceTooHigh => FieldCode::PriceTooHigh,
            Why::TooMuchValue => FieldCode::TooMuchValue,
            Why::TooMuchInTotal => FieldCode::TooMuchInTotal,
            Why::OnlyVat => FieldCode::OnlyVat,
            Why::SameRate => FieldCode::SameRate,
            Why::OtherKindOfNote => FieldCode::OtherKindOfNote,
            Why::DebitedBefore => FieldCode::DebitedBefore,
            Why::BeforeOtherNotes => FieldCode::BeforeOtherNotes,
            Why::VatInPrice => FieldCode::VatInPrice,
            Why::Replaced => FieldCode::Replaced,
        },
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Only the log can say which disk it is.
    #[test]
    fn a_full_disk_says_so_in_the_log() {
        for (kind, is_full) in [
            (ErrorKind::StorageFull, true),
            (ErrorKind::QuotaExceeded, true),
            (ErrorKind::PermissionDenied, false),
        ] {
            let failure = no_file(&kind.into());
            assert_eq!(failure.problem.code, Code::InternalError);
            let said = format!("{failure:?}");
            assert!(said.contains("TMPDIR"), "{said}");
            assert_eq!(said.contains("is full"), is_full, "{said}");
        }
    }

    /// Whoever is issuing can do something about the first one. The other is a series that this version doesn't know.
    #[test]
    fn a_series_from_before_the_certificate_says_what_to_do() {
        for (error, expected) in [
            (
                IssueError::SeriesBeforeCertificate,
                Code::SeriesBeforeCertificate,
            ),
            (IssueError::OnlyTraining, Code::InternalError),
        ] {
            assert_eq!(refused(error, Uuid::nil()).problem.code, expected);
        }
    }

    /// The names are the same in both, so a mistake in the list above shows.
    #[test]
    fn each_code_keeps_its_name() {
        use CorrectionError as Why;
        use ProblemCode as Is;
        let notes = [
            Why::NotAnInvoice,
            Why::Cancelled,
            Why::AlreadyCredited,
            Why::OtherVatScheme,
            Why::BeforeInvoice,
            Why::ReturnOrDiscount,
            Why::NoQuantity,
            Why::ChangesNothing,
            Why::TooMuchQuantity,
            Why::PriceTooHigh,
            Why::TooMuchValue,
            Why::TooMuchInTotal,
            Why::OnlyVat,
            Why::SameRate,
            Why::OtherKindOfNote,
            Why::DebitedBefore,
            Why::BeforeOtherNotes,
            Why::VatInPrice,
        ];
        let others = [
            Is::Required,
            Is::Invalid,
            Is::TooPrecise,
            Is::TooShort,
            Is::TooLong,
            Is::InvalidCharacters,
            Is::InvalidUserCode,
            Is::NotFound,
            Is::TooManyLines,
            Is::ComesFromInvoice,
            Is::OnlyInNotes,
            Is::Reserved,
            Is::InvalidEmail,
            Is::EmailInUse,
            Is::EmailWasAccepted,
            Is::Taken,
            Is::HasDocuments,
            Is::LockedNif,
            Is::LockedName,
            Is::NifCheckDigit,
            Is::CustomerWithoutNif,
            Is::CustomerWithoutAddress,
            Is::CustomerWithoutName,
            Is::NameUnlessPrivate,
            Is::MayBePrivate,
            Is::CompanyStopped,
            Is::NoProducer,
            Is::SeriesClosed,
            Is::SeriesFull,
            Is::UnsupportedType,
            Is::WrongSeries,
            Is::OnlyInCreditNotes,
            Is::OnlyInDebitNotes,
            Is::OtherDraft,
            Is::TooLittle,
            Is::DebitNotesStay,
            Is::BaseMoves,
            Is::VatDoesNotFit,
            Is::DateTooOld,
            Is::DateBeforeLast,
            Is::Negative,
            Is::OutOfRange,
            Is::VatDoesNotMatchCategory,
            Is::OnlyWithoutVat,
            Is::NotValidOnDate,
            Is::MarginScheme,
            Is::DependsOnCustomer,
            Is::NeedsTaxablePerson,
            Is::NeedsCustomerNif,
            Is::NeedsCustomerAddress,
            Is::TooManyRegions,
            Is::TooLarge,
            Is::CannotPrint,
            Is::Refused,
            Is::FutureDate,
            Is::ClockBehind,
            Is::UnusualVatRate,
            Is::FromACopy,
            Is::MayPayInvoice,
            Is::RepeatedPayment,
            Is::NotOfThisKind,
            Is::NotAnAmount,
            Is::MoreThanCapital,
            Is::MoreThanHalfCapital,
            Is::CapitalChanged,
            Is::RepeatedRegistration,
            Is::TooManyRegistrations,
            Is::SeriesCodeCharacters,
            Is::SeriesCodeOfTheAt,
            Is::SeriesCodeTaken,
            Is::SeriesAlreadyOpen,
            Is::MayHaveBeenUsed,
            Is::OnlyWithCertificate,
            Is::UnknownRegistration,
            Is::LargeSaleInCash,
            Is::FreeLine,
            Is::OnlyInInvoiceReceipts,
            Is::Zero,
            Is::NotAnItem,
            Is::PaidTooLittle,
            Is::PaidTooMuch,
            Is::NothingToPay,
            Is::SoldBefore,
            Is::PaidBeforeSale,
            Is::PaymentInFuture,
            Is::PaymentAfterDocument,
            Is::PaidEarlier,
            Is::WithheldAndWaived,
            Is::CashVatReceipt,
        ];
        for code in others.into_iter().chain(notes.map(Is::Correction)) {
            assert_eq!(json!(field_code(code)), json!(code.code()));
        }
    }
    /// Nobody wrote the draft that the server makes, so each problem says where it is in what they sent.
    #[test]
    fn each_problem_of_a_note_is_where_the_person_wrote_it() {
        let line = |change| {
            json!({"line_number": 1, "change": change, "units": "1", "description": null,
                "tax_point_date": null})
        };
        let changes = ["less", "more"].map(|it| line(json!({it: {"by": "1"}})));
        let back = line(json!({"returned": {"unit_value": "1"}}));
        let lines = json!({"lines": [changes[0], changes[1], back]});
        let vat = json!({"vat": {"lines": [], "price_without_vat": false}});
        let all = json!({"everything": {"units_returned": true}});
        for (chosen, line, field, pointer) in [
            (&lines, None, "corrects.reason", "/reason"),
            (&lines, None, "corrects.invoice_id", "/invoice_id"),
            (&lines, None, "series_id", "/series_id"),
            (&lines, None, "date", "/date"),
            (&lines, None, "", ""),
            (&lines, None, "lines", "/correction/lines"),
            (&vat, None, "lines", "/correction/vat/lines"),
            (&all, None, "lines", "/correction"),
            (&all, Some(3), "unit_price", "/correction"),
            (
                &lines,
                Some(1),
                "unit_price",
                "/correction/lines/0/change/less/by",
            ),
            (
                &lines,
                Some(2),
                "unit_price",
                "/correction/lines/1/change/more/by",
            ),
            (
                &lines,
                Some(3),
                "unit_price",
                "/correction/lines/2/change/returned/unit_value",
            ),
            (&lines, Some(2), "quantity", "/correction/lines/1/units"),
            (
                &lines,
                Some(2),
                "corrects_line",
                "/correction/lines/1/line_number",
            ),
            (&lines, Some(2), "change", "/correction/lines/1/change"),
            (
                &vat,
                Some(2),
                "corrects_line",
                "/correction/vat/lines/1/line_number",
            ),
            (
                &vat,
                Some(1),
                "vat_percent",
                "/correction/vat/lines/0/vat_percent",
            ),
        ] {
            let problem = FieldProblem {
                code: ProblemCode::Invalid,
                line,
                field: Some(field).filter(|it| !it.is_empty()),
                value: None,
            };
            let error = DraftError::Invalid(vec![problem]);
            let chosen = serde_json::from_value(chosen.clone()).unwrap();
            let failure = refused_note(error, Uuid::nil(), &chosen);
            assert_eq!(failure.problem.code, Code::InvalidFields);
            assert_eq!(failure.problem.errors[0].pointer, pointer);
        }
    }

    /// What cancelling refuses, with the place in what was sent.
    #[test]
    fn a_refused_cancellation_says_what_to_do() {
        let of = |error, reason: &str| {
            let failure = refused_cancellation(error, Uuid::nil(), reason);
            let error = failure.problem.errors[0].clone();
            (failure.problem.code, error.code, error.pointer)
        };
        let invalid =
            || IssueError::Invalid(open_fatura_motor::saft::SaftError::InvalidField("Reason"));
        for (error, reason, code, pointer) in [
            (IssueError::HasCorrections, "", FieldCode::HasNotes, ""),
            (IssueError::HasReceipts, "", FieldCode::HasReceipts, ""),
            (IssueError::HasLaterNotes, "", FieldCode::HasLaterNotes, ""),
            (
                IssueError::OriginalNotRecovered,
                "x",
                FieldCode::OriginalNotRecovered,
                "/original_recovered",
            ),
            (
                IssueError::OriginalWasPrinted,
                "x",
                FieldCode::OriginalWasPrinted,
                "/original_printed",
            ),
            (invalid(), " ", FieldCode::Required, "/reason"),
            (invalid(), &"é".repeat(51), FieldCode::TooLong, "/reason"),
            (invalid(), "a\0", FieldCode::InvalidCharacters, "/reason"),
        ] {
            let expected = (Code::InvalidFields, code, pointer.to_string());
            assert_eq!(of(error, reason), expected);
        }
    }
}
