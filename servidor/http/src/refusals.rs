// SPDX-License-Identifier: AGPL-3.0-or-later
//! What the library says no to, in the codes of the contract. Nothing here has a `_`, so that a new error
//! doesn't compile until someone chooses its code.

use crate::answer::{Failure, busy, invalid, invalid_fields, not_done};
use crate::log;
use open_fatura_motor::Warning;
use open_fatura_servidor::{
    CorrectionError, DraftError, FieldProblem, IssueError, PrintingError, ProblemCode, RecordError,
    SignerError,
};
use open_fatura_servidor_contract as contract;
use open_fatura_servidor_contract::{Code, FieldCode, Problem};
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
        // Only issuing gives these two. Asking again changes nothing: it's in the installation.
        IssueError::KeyReused => Failure::from(Code::KeyReused)
            .because("the key of the signing program has the version of another key"),
        IssueError::KeyNotProved => Failure::from(Code::KeyNotProved)
            .because("no document proved which key the signing program has"),
        IssueError::NeedsConfirmation(warnings) => needs_confirmation(&warnings),
        IssueError::InvalidCursor => invalid("after", FieldCode::Invalid),
        // Of what was asked for. The other documents can still be seen in a company that already stopped.
        IssueError::Stopped => {
            log::stopped(company, 1);
            Code::CompanyStopped.into()
        }
        IssueError::Busy => busy().because("something else is changing the same data"),
        IssueError::Database(error) => not_done(&error),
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
        // What it says can have part of the document.
        IssueError::Printing(PrintingError::Refused(_)) => {
            Failure::internal("the printing program refused the document")
        }
        // Issuing asks `check_draft` for the fields, and never gets here with these (`is_about_the_draft`).
        IssueError::Invalid(_)
        | IssueError::UnsupportedType(_)
        | IssueError::CannotCorrect(_)
        | IssueError::Numbering(_)
        | IssueError::Qr(_)
        | IssueError::CustomerMissing
        | IssueError::CannotPrint(_) => Failure::internal("the document can't be as it is"),
        // Only for cancelling and exporting, which no request does yet.
        IssueError::OriginalNotRecovered
        | IssueError::HasCorrections
        | IssueError::HasLaterNotes
        | IssueError::HasReceipts
        | IssueError::HasReceiptsToExport
        | IssueError::InvalidPeriod
        | IssueError::File(_) => Failure::internal("an error of cancelling or exporting"),
    }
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
fn needs_confirmation(warnings: &[Warning]) -> Failure {
    let errors = warnings.iter().map(|it| field((*it).into()));
    let problem = Problem {
        errors: errors.collect(),
        to_confirm: to_confirm(warnings),
        ..Code::NeedsConfirmation.into()
    };
    problem.into()
}

pub(crate) fn to_confirm(warnings: &[Warning]) -> Vec<contract::Warning> {
    let warning = |it: &Warning| match it {
        Warning::FutureDate => contract::Warning::FutureDate,
        Warning::ClockBehind => contract::Warning::ClockBehind,
    };
    warnings.iter().map(warning).collect()
}

/// The ones that an invoice can have.
pub(crate) fn confirmed(warnings: &[contract::Warning]) -> Vec<Warning> {
    let warning = |it: &contract::Warning| match it {
        contract::Warning::FutureDate => Some(Warning::FutureDate),
        contract::Warning::ClockBehind => Some(Warning::ClockBehind),
        contract::Warning::RepeatedReceipt => None,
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
    let problem = match line {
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
        ProblemCode::Taken => FieldCode::Taken,
        ProblemCode::HasDocuments => FieldCode::HasDocuments,
        ProblemCode::LockedNif => FieldCode::LockedNif,
        ProblemCode::LockedName => FieldCode::LockedName,
        ProblemCode::NifCheckDigit => FieldCode::NifCheckDigit,
        ProblemCode::CustomerWithoutNif => FieldCode::CustomerWithoutNif,
        ProblemCode::CustomerWithoutAddress => FieldCode::CustomerWithoutAddress,
        ProblemCode::CompanyStopped => FieldCode::CompanyStopped,
        ProblemCode::NoProducer => FieldCode::NoProducer,
        ProblemCode::SeriesClosed => FieldCode::SeriesClosed,
        ProblemCode::SeriesFull => FieldCode::SeriesFull,
        ProblemCode::UnsupportedType => FieldCode::UnsupportedType,
        ProblemCode::WrongSeries => FieldCode::WrongSeries,
        ProblemCode::DateTooOld => FieldCode::DateTooOld,
        ProblemCode::DateBeforeLast => FieldCode::DateBeforeLast,
        ProblemCode::Negative => FieldCode::Negative,
        ProblemCode::OutOfRange => FieldCode::OutOfRange,
        ProblemCode::VatDoesNotMatchCategory => FieldCode::VatDoesNotMatchCategory,
        ProblemCode::OnlyWithoutVat => FieldCode::OnlyWithoutVat,
        ProblemCode::NotValidOnDate => FieldCode::NotValidOnDate,
        ProblemCode::MarginScheme => FieldCode::MarginScheme,
        ProblemCode::TooManyRegions => FieldCode::TooManyRegions,
        ProblemCode::TooLarge => FieldCode::TooLarge,
        ProblemCode::CannotPrint => FieldCode::CannotPrint,
        ProblemCode::Refused => FieldCode::Refused,
        ProblemCode::FutureDate => FieldCode::FutureDate,
        ProblemCode::ClockBehind => FieldCode::ClockBehind,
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
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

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
            Is::Taken,
            Is::HasDocuments,
            Is::LockedNif,
            Is::LockedName,
            Is::NifCheckDigit,
            Is::CustomerWithoutNif,
            Is::CustomerWithoutAddress,
            Is::CompanyStopped,
            Is::NoProducer,
            Is::SeriesClosed,
            Is::SeriesFull,
            Is::UnsupportedType,
            Is::WrongSeries,
            Is::DateTooOld,
            Is::DateBeforeLast,
            Is::Negative,
            Is::OutOfRange,
            Is::VatDoesNotMatchCategory,
            Is::OnlyWithoutVat,
            Is::NotValidOnDate,
            Is::MarginScheme,
            Is::TooManyRegions,
            Is::TooLarge,
            Is::CannotPrint,
            Is::Refused,
            Is::FutureDate,
            Is::ClockBehind,
        ];
        for code in others.into_iter().chain(notes.map(Is::Correction)) {
            assert_eq!(json!(field_code(code)), json!(code.code()));
        }
    }
}
