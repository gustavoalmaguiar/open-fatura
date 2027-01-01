// SPDX-License-Identifier: AGPL-3.0-or-later
use crate::problem::{Code, FieldProblem, Problem};
use crate::types::*;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    Get,
    Post,
    Put,
    Delete,
}

impl Method {
    pub fn name(self) -> &'static str {
        match self {
            Self::Get => "GET",
            Self::Post => "POST",
            Self::Put => "PUT",
            Self::Delete => "DELETE",
        }
    }
}

/// What stays different after a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Effect {
    Reads,
    Writes,
    /// Makes or cancels a document, which can't be undone. Only a person in the application can ask
    /// for it, so it only exists under `/app/`.
    Issues,
}

/// What is known about a request.
#[derive(Debug, Clone, Copy)]
pub struct Spec {
    pub method: Method,
    /// As the server writes it, with the parameters between braces.
    pub path: &'static str,
    pub effect: Effect,
    /// Needs `If-Match` with the revision that was read, or `If-None-Match: *` to create.
    pub needs_revision: bool,
    /// 201 means that it didn't exist yet, and 204 that the answer has no body.
    pub statuses: &'static [u16],
    /// The ones that only some requests have. All of them also have [`COMMON_ERRORS`].
    pub errors: &'static [Code],
    /// The names of the types. `()` is nothing.
    pub query: &'static str,
    pub body: &'static str,
    pub answer: &'static str,
}

impl Spec {
    fn is_problem(&self, status: u16, answer: &Value) -> bool {
        let Ok(problem) = serde_json::from_value::<Problem>(answer.clone()) else {
            return false;
        };
        let is_known = self.errors.contains(&problem.code) || COMMON_ERRORS.contains(&problem.code);
        let has_values = |it: &FieldProblem| {
            it.value.is_some() == it.code.needs_value() || it.code.may_have_value()
        };
        // Each warning to confirm comes with its text, and nothing else does.
        let texts: Vec<_> = problem.errors.iter().map(|it| json!(it.code)).collect();
        let warnings: Vec<_> = problem.to_confirm.iter().map(|it| json!(it)).collect();
        let has_texts = !warnings.is_empty()
            && warnings.iter().all(|it| texts.contains(it))
            && texts.iter().all(|it| warnings.contains(it));
        is_known
            && (problem.code != Code::NeedsConfirmation || has_texts)
            && is_same::<Problem>(answer)
            && (status, problem.status) == (problem.code.status(), status)
            && problem.errors.iter().all(has_values)
    }
}

/// Whether it has everything that the type has, and nothing else.
fn is_same<T: Serialize + DeserializeOwned>(value: &Value) -> bool {
    let same = serde_json::from_value::<T>(value.clone()).and_then(serde_json::to_value);
    same.is_ok_and(|same| same == *value)
}

/// What any request can have for an answer.
pub const COMMON_ERRORS: &[Code] = &[
    Code::InvalidRequest,
    Code::OtherSite,
    Code::TooLarge,
    Code::InternalError,
    Code::TryAgain,
    Code::CompanyUnavailable,
    Code::SecondCopyStopped,
];

/// The types of a request, for the tests.
#[cfg(test)]
pub(crate) struct Types {
    pub query: crate::tests::Type,
    pub body: crate::tests::Type,
    pub answer: crate::tests::Type,
}

macro_rules! requests {
    ($(
        $(#[doc = $doc:literal])*
        $name:ident: $method:ident $path:literal {
            effect: $effect:ident,
            needs_revision: $revision:literal,
            query: $query:ty,
            body: $body:ty,
            answer: $statuses:tt $answer:ty,
            errors: [$($code:ident),*],
        }
    )*) => {
        /// Every request that the screens can make. A server that matches on this doesn't compile
        /// until it has all of them.
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum Request { $($(#[doc = $doc])* $name,)* }

        impl Request {
            pub const ALL: &[Self] = &[$(Self::$name,)*];

            pub const fn spec(self) -> Spec {
                match self {
                    $(Self::$name => Spec {
                        method: Method::$method,
                        path: $path,
                        effect: Effect::$effect,
                        needs_revision: $revision,
                        statuses: &$statuses,
                        errors: &[$(Code::$code),*],
                        query: stringify!($query),
                        body: stringify!($body),
                        answer: stringify!($answer),
                    },)*
                }
            }

            /// Whether the request can answer this, with nothing missing and nothing more. An error
            /// has to be one that it can have. For the tests of the server, which can put every
            /// answer through it. Without a body, `answer` is `null`.
            pub fn is_answer(self, status: u16, answer: &Value) -> bool {
                let spec = self.spec();
                if !spec.statuses.contains(&status) {
                    return spec.is_problem(status, answer);
                }
                match self { $(Self::$name => is_same::<$answer>(answer),)* }
            }

            #[cfg(test)]
            pub(crate) fn types(self) -> Types {
                match self {
                    $(Self::$name => Types {
                        query: crate::tests::Type::of::<$query>(),
                        body: crate::tests::Type::of::<$body>(),
                        answer: crate::tests::Type::of::<$answer>(),
                    },)*
                }
            }

            #[cfg(test)]
            pub(crate) fn docs(self) -> &'static [&'static str] {
                match self { $(Self::$name => &[$($doc),*],)* }
            }
        }
    };
}

requests! {
    /// The cookie of the session comes with the answer. It's only for this company: a session in another one stays
    /// as it was. A company that doesn't exist answers as a wrong password.
    SignIn: Post "/app/companies/{company}/session" {
        effect: Writes,
        needs_revision: false,
        query: (),
        body: SignIn,
        answer: [200] Session,
        errors: [WrongCredentials, TooManyAttempts, InvalidFields],
    }
    /// The same, for someone who only knows the NIF of the company. It never says whether there is a company with
    /// that NIF, so whatever is only of that company is also `wrong_credentials`: having to wait after too many
    /// attempts, or a database that doesn't answer. The screen has to say that it can be that.
    SignInByNif: Post "/app/session" {
        effect: Writes,
        needs_revision: false,
        query: (),
        body: SignInByNif,
        answer: [200] Session,
        errors: [WrongCredentials, InvalidFields],
    }
    /// Who is signed in to this company.
    GetSession: Get "/app/companies/{company}/session" {
        effect: Reads,
        needs_revision: false,
        query: (),
        body: (),
        answer: [200] Session,
        errors: [SignedOut],
    }
    /// It works even if the session already ended. It only ends the one that the screen says, and only in this
    /// company.
    SignOut: Delete "/app/companies/{company}/session" {
        effect: Writes,
        needs_revision: false,
        query: (),
        body: (),
        answer: [204] (),
        errors: [OtherEntry],
    }
    /// Whom to talk to when the program can't help. Anyone can ask, and it answers even when a company doesn't open or
    /// when there are too many requests for anything else. Ask when the page opens, and keep it: later there may be no
    /// network. If it fails, the screens are as if there was no contact.
    GetInstallation: Get "/app/installation" {
        effect: Reads,
        needs_revision: false,
        query: (),
        body: (),
        answer: [200] Installation,
        errors: [],
    }
    /// Where this browser is signed in. It only looks at the cookies of this request, so it says nothing to anyone
    /// else. Without any, the list is empty.
    ListSessions: Get "/app/sessions" {
        effect: Reads,
        needs_revision: false,
        query: (),
        body: (),
        answer: [200] Sessions,
        errors: [],
    }
    /// Leaves every company of this browser at once. It has no entry, because all that it can do is leave.
    SignOutOfAll: Delete "/app/sessions" {
        effect: Writes,
        needs_revision: false,
        query: (),
        body: (),
        answer: [200] SignedOutOfAll,
        errors: [],
    }
    /// What a code is for, without using it. A company that doesn't exist answers as a wrong code.
    AboutCode: Post "/app/companies/{company}/codes/about" {
        effect: Reads,
        needs_revision: false,
        query: (),
        body: AboutCode,
        answer: [200] CodeUse,
        errors: [InvalidCode, InvalidFields],
    }
    /// Uses a code. It opens no session: whoever joined or recovered the access signs in next. A code works
    /// once, so asking again after a lost answer is always refused. Sign in with the name and the password that
    /// were chosen, to know if it was used.
    RedeemCode: Post "/app/companies/{company}/codes/redeem" {
        effect: Writes,
        needs_revision: false,
        query: (),
        body: RedeemCode,
        answer: [200] RedeemedCode,
        errors: [InvalidCode, InvalidFields, LoginTaken, TooManyAttempts, MustChangePassword],
    }
    /// Ends all the sessions of the person in this company, and starts another one here. The password in other
    /// companies stays the same, and the screen has to say so. The cookie comes with the answer, which only says
    /// which session it is, for the next requests. It has nothing else, for the same reason as with a code.
    /// After a lost answer, sign in with the new password, and then with the old one.
    ChangePassword: Put "/app/companies/{company}/password" {
        effect: Writes,
        needs_revision: false,
        query: (),
        body: ChangePassword,
        answer: [200] NewEntry,
        errors: [SignedOut, OtherEntry, WrongPassword, TooManyAttempts, InvalidFields],
    }
    GetCompany: Get "/app/companies/{company}" {
        effect: Reads,
        needs_revision: false,
        query: (),
        body: (),
        answer: [200] Company,
        errors: [SignedOut, OtherEntry, MustChangePassword, NotFound],
    }
    /// Only for administrators, as everything about people. No document that was issued changes. Saving the same
    /// content twice gives the same answer.
    ChangeCompany: Put "/app/companies/{company}" {
        effect: Writes,
        needs_revision: true,
        query: (),
        body: ChangeCompany,
        answer: [200] NewRevision,
        errors: [
            SignedOut, OtherEntry, MustChangePassword, NotAllowed, NotFound, InvalidFields,
            PreconditionRequired, ChangedMeanwhile
        ],
    }
    /// Only for administrators. The revision is the one of the company. Saving the same twice gives the same answer.
    ChangeCompanyEmail: Put "/app/companies/{company}/email" {
        effect: Writes,
        needs_revision: true,
        query: (),
        body: ChangeCompanyEmail,
        answer: [200] NewRevision,
        errors: [
            SignedOut, OtherEntry, MustChangePassword, NotAllowed, NotFound, InvalidFields,
            PreconditionRequired, ChangedMeanwhile
        ],
    }
    /// Only for administrators. The revision is the one of the company. Saving the same twice gives the same answer.
    ChangeParticulars: Put "/app/companies/{company}/particulars" {
        effect: Writes,
        needs_revision: true,
        query: (),
        body: ChangeParticulars,
        answer: [200] NewRevision,
        errors: [
            SignedOut, OtherEntry, MustChangePassword, NotAllowed, NotFound, InvalidFields,
            PreconditionRequired, ChangedMeanwhile
        ],
    }
    /// Someone looked at the rates in the records of the products. Only for administrators, who can correct them: an
    /// accountant sees `rates_to_review` too, and tells them what to change. Saying it twice is the same as once. Read
    /// the company again afterwards: a page that was open since December said the year before.
    ReviewRates: Post "/app/companies/{company}/rates/review" {
        effect: Writes,
        needs_revision: false,
        query: (),
        body: ReviewRates,
        answer: [204] (),
        errors: [SignedOut, OtherEntry, MustChangePassword, NotAllowed, NotFound, InvalidFields],
    }
    /// Who is in the company. Only for administrators: the others see their own role in the session.
    ListPeople: Get "/app/companies/{company}/people" {
        effect: Reads,
        needs_revision: false,
        query: (),
        body: (),
        answer: [200] People,
        errors: [SignedOut, OtherEntry, MustChangePassword, NotAllowed, NotFound],
    }
    /// Gives a code that works for 72 hours, and shows it only this once. If the answer gets lost, ask again: the
    /// same person gets another code, and the one before stops working.
    InvitePerson: Post "/app/companies/{company}/invitations" {
        effect: Writes,
        needs_revision: false,
        query: (),
        body: InvitePerson,
        answer: [200] NewCode,
        errors: [
            SignedOut, OtherEntry, MustChangePassword, NotAllowed, NotFound, InvalidFields, UserCodeTaken,
            AlreadyInvited
        ],
    }
    /// The code stops working. It's also a success if there is no such invitation any more.
    WithdrawInvitation: Delete "/app/companies/{company}/invitations/{id}" {
        effect: Writes,
        needs_revision: false,
        query: (),
        body: (),
        answer: [204] (),
        errors: [SignedOut, OtherEntry, MustChangePassword, NotAllowed, NotFound, InvitationUsed],
    }
    /// The name and the role. It counts from the next request of that person, also with a session open.
    ChangePerson: Put "/app/companies/{company}/people/{id}" {
        effect: Writes,
        needs_revision: true,
        query: (),
        body: ChangePerson,
        answer: [200] NewRevision,
        errors: [
            SignedOut, OtherEntry, MustChangePassword, NotAllowed, NotFound, InvalidFields,
            PreconditionRequired, ChangedMeanwhile, LastAdministrator
        ],
    }
    /// The next request of that person in this company gets `not_found`. Their other companies stay the same.
    /// Asking twice changes nothing, and it never takes out someone who came back in the meantime.
    RemovePerson: Delete "/app/companies/{company}/people/{id}" {
        effect: Writes,
        needs_revision: true,
        query: (),
        body: (),
        answer: [204] (),
        errors: [
            SignedOut, OtherEntry, MustChangePassword, NotAllowed, NotFound, PreconditionRequired,
            ChangedMeanwhile, LastAdministrator
        ],
    }
    /// For someone who forgot the password: a code that works for 24 hours, shown only this once. If the answer
    /// gets lost, ask again, and the one before stops working. It ends nothing until the person uses it.
    OfferRecovery: Post "/app/companies/{company}/people/{id}/recovery" {
        effect: Writes,
        needs_revision: false,
        query: (),
        body: (),
        answer: [200] NewCode,
        errors: [
            SignedOut, OtherEntry, MustChangePassword, NotAllowed, NotFound, CodeForOneself,
            NeedsInvitation
        ],
    }
    /// Ends the sessions of that person, who signs in with the old password and has to choose another one. If
    /// someone else may know the old one, this isn't enough (docs/contrato.md).
    RequireNewPassword: Post "/app/companies/{company}/people/{id}/new-password" {
        effect: Writes,
        needs_revision: false,
        query: (),
        body: (),
        answer: [204] (),
        errors: [
            SignedOut, OtherEntry, MustChangePassword, NotAllowed, NotFound, NeedsInvitation
        ],
    }
    ListSeries: Get "/app/companies/{company}/series" {
        effect: Reads,
        needs_revision: false,
        query: (),
        body: (),
        answer: [200] SeriesList,
        errors: [SignedOut, OtherEntry, MustChangePassword, NotFound],
    }
    /// Only for administrators. Today it's always a series for training. Whoever creates it chooses the identifier. If the
    /// answer gets lost, ask again: with the same content it's the same series, and with another one it's
    /// `series_already_created`. Nobody can delete or change a series, and its code never serves again for that kind.
    CreateSeries: Put "/app/companies/{company}/series/{id}" {
        effect: Writes,
        needs_revision: false,
        query: (),
        body: CreateSeries,
        answer: [200] Series,
        errors: [
            SignedOut, OtherEntry, MustChangePassword, NotAllowed, NotFound, InvalidFields, SeriesAlreadyCreated
        ],
    }
    /// By name.
    ListCustomers: Get "/app/companies/{company}/customers" {
        effect: Reads,
        needs_revision: false,
        query: Search,
        body: (),
        answer: [200] Found<Customer>,
        errors: [SignedOut, OtherEntry, MustChangePassword, NotFound],
    }
    GetCustomer: Get "/app/companies/{company}/customers/{id}" {
        effect: Reads,
        needs_revision: false,
        query: (),
        body: (),
        answer: [200] SavedCustomer,
        errors: [SignedOut, OtherEntry, MustChangePassword, NotFound],
    }
    /// Creates or changes, with the revision that was read, so that nobody puts back what someone else
    /// already corrected. Whoever creates chooses the identifier. If the answer gets lost, ask again: saving
    /// the same content twice gives the same answer.
    SaveCustomer: Put "/app/companies/{company}/customers/{id}" {
        effect: Writes,
        needs_revision: true,
        query: (),
        body: SaveCustomer,
        answer: [200, 201] SavedCustomer,
        errors: [
            SignedOut, OtherEntry, MustChangePassword, NotAllowed, NotFound, InvalidFields,
            PreconditionRequired, ChangedMeanwhile
        ],
    }
    /// Where the customer receives documents by email. Without any, everything is `null`, and it isn't an error. Whoever
    /// only reads sees it too.
    GetCustomerEmail: Get "/app/companies/{company}/customers/{id}/email" {
        effect: Reads,
        needs_revision: false,
        query: (),
        body: (),
        answer: [200] CustomerEmail,
        errors: [SignedOut, OtherEntry, MustChangePassword, NotFound],
    }
    /// Writes down the address, and what the customer said. The two always go together, so nobody can change one and leave
    /// the answer of the other. As with the record, saving the same content twice gives the same answer. It
    /// doesn't move the revision of the record.
    SaveCustomerEmail: Put "/app/companies/{company}/customers/{id}/email" {
        effect: Writes,
        needs_revision: true,
        query: (),
        body: SaveCustomerEmail,
        answer: [200, 201] CustomerEmail,
        errors: [
            SignedOut, OtherEntry, MustChangePassword, NotAllowed, NotFound, InvalidFields,
            PreconditionRequired, ChangedMeanwhile
        ],
    }
    /// All that was ever written, the last one first.
    ListCustomerEmails: Get "/app/companies/{company}/customers/{id}/email/changes" {
        effect: Reads,
        needs_revision: false,
        query: List,
        body: (),
        answer: [200] Page<CustomerEmailChange>,
        errors: [SignedOut, OtherEntry, MustChangePassword, NotFound],
    }
    /// Takes an address out of the history, from every change of this customer that has it. What the customer said, who wrote
    /// it down and when stay. Not the address that counts now (`email_in_use`), nor one that the customer accepted
    /// (`email_was_accepted`), unless it was someone else's. Asking twice changes nothing.
    EraseCustomerEmail: Post "/app/companies/{company}/customers/{id}/email/erase" {
        effect: Writes,
        needs_revision: false,
        query: (),
        body: EraseCustomerEmail,
        answer: [204] (),
        errors: [SignedOut, OtherEntry, MustChangePassword, NotAllowed, NotFound, InvalidFields],
    }
    /// By description.
    ListProducts: Get "/app/companies/{company}/products" {
        effect: Reads,
        needs_revision: false,
        query: Search,
        body: (),
        answer: [200] Found<ListedProduct>,
        errors: [SignedOut, OtherEntry, MustChangePassword, NotFound],
    }
    GetProduct: Get "/app/companies/{company}/products/{id}" {
        effect: Reads,
        needs_revision: false,
        query: (),
        body: (),
        answer: [200] SavedProduct,
        errors: [SignedOut, OtherEntry, MustChangePassword, NotFound],
    }
    /// What a new line with a product probably has. Only for whoever can write it.
    ProposeLine: Get "/app/companies/{company}/products/{id}/proposal" {
        effect: Reads,
        needs_revision: false,
        query: ProposeLine,
        body: (),
        answer: [200] LineProposal,
        errors: [SignedOut, OtherEntry, MustChangePassword, NotAllowed, NotFound],
    }
    /// The same as with customers.
    SaveProduct: Put "/app/companies/{company}/products/{id}" {
        effect: Writes,
        needs_revision: true,
        query: (),
        body: SaveProduct,
        answer: [200, 201] SavedProduct,
        errors: [
            SignedOut, OtherEntry, MustChangePassword, NotAllowed, NotFound, InvalidFields,
            PreconditionRequired, ChangedMeanwhile
        ],
    }
    /// The newest comes first. Saving one doesn't change its place.
    ListDrafts: Get "/app/companies/{company}/drafts" {
        effect: Reads,
        needs_revision: false,
        query: List,
        body: (),
        answer: [200] Page<DraftSummary>,
        errors: [SignedOut, OtherEntry, MustChangePassword, NotFound],
    }
    GetDraft: Get "/app/companies/{company}/drafts/{id}" {
        effect: Reads,
        needs_revision: false,
        query: (),
        body: (),
        answer: [200] Draft,
        errors: [
            SignedOut, OtherEntry, MustChangePassword, NotFound, DraftDeleted, DraftIssued, CompanyStopped
        ],
    }
    /// Creates or changes. It takes a draft that isn't finished. If the answer gets lost, ask again:
    /// saving the same content twice gives the same answer. A draft of a note isn't saved with this:
    /// it's `invalid_fields`, with `other_draft`.
    SaveDraft: Put "/app/companies/{company}/drafts/{id}" {
        effect: Writes,
        needs_revision: true,
        query: (),
        body: SaveDraft,
        answer: [200, 201] SavedDraft,
        errors: [
            SignedOut, OtherEntry, MustChangePassword, NotAllowed, NotFound, InvalidFields,
            PreconditionRequired, ChangedMeanwhile, DraftDeleted, DraftIssued
        ],
    }
    /// The same, for a credit or debit note. What it corrects is worked out when it's saved, so save it again to
    /// count with a note that was issued in the meantime. An invoice never becomes a note, nor the other way
    /// around: that's `invalid_fields`, with `other_draft`.
    ///
    /// The invoice and its notes are checked first, because the lines come from them. If one was changed, it's
    /// `company_stopped`, and nothing is saved.
    SaveNote: Put "/app/companies/{company}/drafts/{id}/note" {
        effect: Writes,
        needs_revision: true,
        query: (),
        body: SaveNote,
        answer: [200, 201] SavedDraft,
        errors: [
            SignedOut, OtherEntry, MustChangePassword, NotAllowed, NotFound, InvalidFields,
            PreconditionRequired, ChangedMeanwhile, DraftDeleted, DraftIssued,
            CompanyStopped
        ],
    }
    /// Deleting it again is a success.
    DeleteDraft: Delete "/app/companies/{company}/drafts/{id}" {
        effect: Writes,
        needs_revision: true,
        query: (),
        body: (),
        answer: [204] (),
        errors: [
            SignedOut, OtherEntry, MustChangePassword, NotAllowed, NotFound, PreconditionRequired,
            ChangedMeanwhile, DraftIssued
        ],
    }
    /// What is missing to issue the draft that is saved, and its totals.
    CheckDraft: Post "/app/companies/{company}/drafts/{id}/check" {
        effect: Reads,
        needs_revision: false,
        query: (),
        body: (),
        answer: [200] DraftCheck,
        errors: [
            SignedOut, OtherEntry, MustChangePassword, NotFound, DraftDeleted, DraftIssued, SeriesBeforeCertificate, CompanyStopped
        ],
    }
    /// Asking again to issue the same draft is always safe: it gives the same document, and never makes
    /// another. If an answer gets lost, no refusal afterwards proves that nothing was issued. Only the
    /// document proves that it was. Never offer another draft for the same sale, unless this one was
    /// deleted, which can't be issued any more, or its document was cancelled, which is what asking
    /// again would give. If someone else issued it first, the document can be different from the draft
    /// that was seen: show the document.
    IssueDraft: Post "/app/companies/{company}/drafts/{id}/issue" {
        effect: Issues,
        needs_revision: false,
        query: (),
        body: IssueDraft,
        answer: [200] Document,
        errors: [
            SignedOut, OtherEntry, MustChangePassword, NotAllowed, NotFound, DraftDeleted, DraftChanged,
            NeedsConfirmation, SeriesClosed, SeriesBeforeCertificate, CompanyStopped, KeyReused, KeyNotProved, NoProducer,
            InvalidDraft, SigningUnavailable
        ],
    }
    /// The last issued comes first. With a customer, it finds their last invoice: notes, and invoices
    /// that were cancelled or credited, are also here and say so.
    ListDocuments: Get "/app/companies/{company}/documents" {
        effect: Reads,
        needs_revision: false,
        query: ListDocuments,
        body: (),
        answer: [200] Page<DocumentSummary>,
        errors: [SignedOut, OtherEntry, MustChangePassword, NotFound],
    }
    GetDocument: Get "/app/companies/{company}/documents/{id}" {
        effect: Reads,
        needs_revision: false,
        query: (),
        body: (),
        answer: [200] Document,
        errors: [SignedOut, OtherEntry, MustChangePassword, NotFound, CompanyStopped],
    }
    /// What is left to correct in an invoice. Of any other document, it's `not_found`: a note that is wrong is
    /// cancelled, and never corrected.
    GetCorrectable: Get "/app/companies/{company}/documents/{id}/correctable" {
        effect: Reads,
        needs_revision: false,
        query: (),
        body: (),
        answer: [200] Correctable,
        errors: [SignedOut, OtherEntry, MustChangePassword, NotFound, CompanyStopped],
    }
    /// What would be issued in the place of a wrong invoice, and what keeps it from being issued. Nothing stays
    /// saved. Only for whoever can issue: the server prepares the two documents, and then undoes it.
    CheckReplacement: Post "/app/companies/{company}/replacements/{id}/check" {
        effect: Writes,
        needs_revision: false,
        query: (),
        body: ReplacementContent,
        answer: [200] ReplacementCheck,
        errors: [
            SignedOut, OtherEntry, MustChangePassword, NotAllowed, NotFound, AlreadyReplaced,
            SeriesBeforeCertificate, CompanyStopped
        ],
    }
    /// Issues the credit note for what is left of the wrong invoice and the new invoice, in this order, or none of
    /// them. The screen chooses the identifiers when the person starts, and they are always the same until there
    /// are documents. Asking again gives the same two, and with other content it's `already_replaced`. If an answer
    /// gets lost, no refusal afterwards proves that nothing was issued. Only the new invoice proves that it was.
    IssueReplacement: Post "/app/companies/{company}/replacements/{id}/issue" {
        effect: Issues,
        needs_revision: false,
        query: (),
        body: IssueReplacement,
        answer: [200] IssuedReplacement,
        errors: [
            SignedOut, OtherEntry, MustChangePassword, NotAllowed, NotFound, AlreadyReplaced,
            ReplacementChanged, NeedsConfirmation, SeriesBeforeCertificate, CompanyStopped, KeyReused, KeyNotProved, NoProducer,
            InvalidReplacement, SigningUnavailable
        ],
    }
    /// Only for administrators. The document stays as it was, and its number isn't used again.
    ///
    /// `invalid_fields` says one of `has_notes`, `has_receipts`, `has_later_notes` and `has_replacement`, which are about the whole
    /// request, or what is wrong with the reason and with the original (`original_not_recovered` or
    /// `original_was_printed`), these two together. `being_sent` is said by itself. Asking again gives the cancellation that exists, even with
    /// another reason. If an answer gets lost, no refusal afterwards proves that it wasn't cancelled: read the
    /// document, and look at `cancellation`.
    CancelDocument: Post "/app/companies/{company}/documents/{id}/cancel" {
        effect: Issues,
        needs_revision: false,
        query: (),
        body: CancelDocument,
        answer: [200] Cancellation,
        errors: [
            SignedOut, OtherEntry, MustChangePassword, NotAllowed, NotFound, InvalidFields, NeedsConfirmation,
            CompanyStopped
        ],
    }
    /// Makes the PDF. Only the first one is the original, so ask for it only when a person wants the
    /// file, and never to show a preview or to try again without asking. `original_printed` in the
    /// document says if that one is already gone, which also happens when the answer gets lost.
    PrintDocument: Post "/app/companies/{company}/documents/{id}/pdf" {
        effect: Writes,
        needs_revision: false,
        query: (),
        body: (),
        answer: [200] PrintedDocument,
        errors: [SignedOut, OtherEntry, MustChangePassword, NotFound, CompanyStopped, NewerDocument],
    }
    /// What would go to the customer by email, and what already did. It draws nothing, so the original stays where it is.
    GetDocumentEmails: Get "/app/companies/{company}/documents/{id}/emails" {
        effect: Reads,
        needs_revision: false,
        query: (),
        body: (),
        answer: [200] DocumentEmails,
        errors: [SignedOut, OtherEntry, MustChangePassword, NotFound, CompanyStopped],
    }
    /// Sends the PDF to the customer. The answer comes after the mail server's: up to 40 seconds, after drawing the PDF. `sent` says
    /// what happened, also when it didn't go: that isn't an error. It goes on even if the browser leaves. If an answer gets
    /// lost, ask again with the same `id`.
    /// It never sends twice.
    SendDocument: Post "/app/companies/{company}/documents/{id}/emails" {
        effect: Writes,
        needs_revision: false,
        query: (),
        body: SendByEmail,
        answer: [200] DocumentEmails,
        errors: [
            SignedOut, OtherEntry, MustChangePassword, NotAllowed, NotFound, InvalidFields, EmailChanged, CompanyStopped
        ],
    }
    /// Someone says that it went to the wrong person. Only for administrators. The revision is how many `marks` it has, so that
    /// asking again after a lost answer never undoes what someone else said. While it's a mistake, asking again gives the same.
    MarkEmailMistake: Post "/app/companies/{company}/emails/{id}/mistake" {
        effect: Writes,
        needs_revision: true,
        query: (),
        body: (),
        answer: [200] SentEmail,
        errors: [
            SignedOut, OtherEntry, MustChangePassword, NotAllowed, NotFound,
            PreconditionRequired, ChangedMeanwhile
        ],
    }
    /// Takes the mark away. Only for administrators, and only while there is an address. The revision is the one of
    /// `MarkEmailMistake`.
    TakeBackEmailMistake: Post "/app/companies/{company}/emails/{id}/not-a-mistake" {
        effect: Writes,
        needs_revision: true,
        query: (),
        body: (),
        answer: [200] SentEmail,
        errors: [
            SignedOut, OtherEntry, MustChangePassword, NotAllowed, NotFound, InvalidFields,
            PreconditionRequired, ChangedMeanwhile
        ],
    }
    /// The emails with something to settle, or all of a customer, from the newest to the oldest.
    ListEmails: Get "/app/companies/{company}/emails" {
        effect: Reads,
        needs_revision: false,
        query: ListEmails,
        body: (),
        answer: [200] Page<ListedEmail>,
        errors: [SignedOut, OtherEntry, MustChangePassword, NotFound],
    }
    /// Takes an email out of the ones with something to settle, without sending another. Asking twice gives the same.
    SettleEmail: Post "/app/companies/{company}/emails/{id}/settled" {
        effect: Writes,
        needs_revision: false,
        query: (),
        body: SettleEmail,
        answer: [204] (),
        errors: [SignedOut, OtherEntry, MustChangePassword, NotAllowed, NotFound, InvalidFields],
    }
    /// Only for administrators, and from `erase_from` on. Of a mistake, also before. Everything else about it stays.
    EraseSentAddress: Post "/app/companies/{company}/emails/{id}/erase" {
        effect: Writes,
        needs_revision: false,
        query: (),
        body: EraseSentAddress,
        answer: [200] SentEmail,
        errors: [SignedOut, OtherEntry, MustChangePassword, NotAllowed, NotFound, InvalidFields],
    }
    /// Makes the SAF-T file of a year or of a month. For administrators, and for whoever only reads, such as an
    /// accountant. Asking again is always safe, and makes another file with what there is by then. While
    /// `training` in `GetCompany` is true, say before asking that the file is only for development, and that it
    /// goes neither to the AT nor to an accountant (docs/contrato.md). It checks every document of the company first,
    /// even for a month, and can take almost a minute: say so while they wait, and that the page has to stay open.
    ExportSaft: Post "/app/companies/{company}/saft" {
        effect: Writes,
        needs_revision: false,
        query: (),
        body: ExportSaft,
        answer: [200] ExportedFile,
        errors: [
            SignedOut, OtherEntry, MustChangePassword, NotAllowed, NotFound, InvalidPeriod,
            NothingToExport, YearTakesTooLong, CompanyStopped, NoProducer, MonthTakesTooLong
        ],
    }
    /// What is wrong with a receipt, what has to be confirmed, its totals and what would still be outstanding. It takes
    /// what `IssueReceipt` takes.
    CheckReceipt: Post "/app/companies/{company}/receipts/{id}/check" {
        effect: Reads,
        needs_revision: false,
        query: (),
        body: ReceiptContent,
        answer: [200] ReceiptCheck,
        errors: [SignedOut, OtherEntry, MustChangePassword, NotFound, AlreadyIssued, SeriesBeforeCertificate, CompanyStopped],
    }
    /// The screen chooses the identifier when someone starts to write down what was received, and it's
    /// always the same one until there is a receipt. Asking again with the same content gives the same
    /// receipt, and with another content it's `already_issued`. With the same one, nobody looks at `seen`: it
    /// was this receipt that changed what is outstanding. If an answer gets lost, no refusal
    /// afterwards proves that nothing was issued. Only the receipt proves that it was.
    IssueReceipt: Post "/app/companies/{company}/receipts/{id}/issue" {
        effect: Issues,
        needs_revision: false,
        query: (),
        body: ReceiptContent,
        answer: [200] Receipt,
        errors: [
            SignedOut, OtherEntry, MustChangePassword, NotAllowed, NotFound, AlreadyIssued, ReceiptChanged, NeedsConfirmation,
            SeriesBeforeCertificate, CompanyStopped, NoProducer, InvalidReceipt, SigningUnavailable, KeyReused, KeyNotProved
        ],
    }
    /// The last issued comes first. The cancelled ones are also here, and say so.
    ListReceipts: Get "/app/companies/{company}/receipts" {
        effect: Reads,
        needs_revision: false,
        query: ListReceipts,
        body: (),
        answer: [200] Page<ReceiptSummary>,
        errors: [SignedOut, OtherEntry, MustChangePassword, NotFound],
    }
    GetReceipt: Get "/app/companies/{company}/receipts/{id}" {
        effect: Reads,
        needs_revision: false,
        query: (),
        body: (),
        answer: [200] Receipt,
        errors: [SignedOut, OtherEntry, MustChangePassword, NotFound, CompanyStopped],
    }
    /// The same as with documents: only the first one is the original, even if the answer gets lost.
    PrintReceipt: Post "/app/companies/{company}/receipts/{id}/pdf" {
        effect: Writes,
        needs_revision: false,
        query: (),
        body: (),
        answer: [200] PrintedDocument,
        errors: [SignedOut, OtherEntry, MustChangePassword, NotFound, CompanyStopped, NewerDocument],
    }
    /// The same as with documents.
    GetReceiptEmails: Get "/app/companies/{company}/receipts/{id}/emails" {
        effect: Reads,
        needs_revision: false,
        query: (),
        body: (),
        answer: [200] DocumentEmails,
        errors: [SignedOut, OtherEntry, MustChangePassword, NotFound, CompanyStopped],
    }
    /// Sends the PDF to the customer. The answer comes after the mail server's: up to 40 seconds, after drawing the PDF. `sent` says
    /// what happened, also when it didn't go: that isn't an error. It goes on even if the browser leaves. If an answer gets
    /// lost, ask again with the same `id`.
    /// It never sends twice.
    SendReceipt: Post "/app/companies/{company}/receipts/{id}/emails" {
        effect: Writes,
        needs_revision: false,
        query: (),
        body: SendByEmail,
        answer: [200] DocumentEmails,
        errors: [
            SignedOut, OtherEntry, MustChangePassword, NotAllowed, NotFound, InvalidFields, EmailChanged, CompanyStopped
        ],
    }
    /// Only for administrators. What it settled is outstanding again. Asking twice gives the cancellation
    /// that exists, whatever the reason.
    CancelReceipt: Post "/app/companies/{company}/receipts/{id}/cancel" {
        effect: Issues,
        needs_revision: false,
        query: (),
        body: CancelDocument,
        answer: [200] Cancellation,
        errors: [
            SignedOut, OtherEntry, MustChangePassword, NotAllowed, NotFound, InvalidFields, NeedsConfirmation,
            CompanyStopped
        ],
    }
    /// What is still to be received or, with a filter, what is to be given back. The oldest comes first: by
    /// date, and then by number.
    ListOutstanding: Get "/app/companies/{company}/outstanding" {
        effect: Reads,
        needs_revision: false,
        query: ListOutstanding,
        body: (),
        answer: [200] Page<OutstandingDocument>,
        errors: [SignedOut, OtherEntry, MustChangePassword, NotFound],
    }
}
