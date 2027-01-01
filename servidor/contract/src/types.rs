// SPDX-License-Identifier: AGPL-3.0-or-later
//! The bodies of the requests refuse fields that nobody knows and fields that are missing, so that a
//! mistake doesn't get lost in silence. Only `null` means empty: every `Option` in a body needs
//! [`nullable`]. Whoever reads an answer ignores what they don't know, so that a field can be added.
//!
//! [`Withholding`] is the exception: a receipt says back what the request said, with the same type. A program in Rust that reads receipts refuses a field that is new in them, so it has to be
//! updated first. The screens don't.

use crate::problem::FieldProblem;
use crate::values::{Day, Decimal, NewSecret, Secret, nullable};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

// People

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(test, derive(Serialize, ts_rs::TS))]
#[serde(deny_unknown_fields)]
pub struct SignIn {
    pub login: String,
    pub password: Secret,
}

/// For someone who doesn't have the address of the company. The answer says which one it is, and only if all of
/// this is right.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(test, derive(Serialize, ts_rs::TS))]
#[serde(deny_unknown_fields)]
pub struct SignInByNif {
    pub nif: String,
    pub login: String,
    pub password: Secret,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(test, derive(Serialize, ts_rs::TS))]
#[serde(deny_unknown_fields)]
pub struct ChangePassword {
    pub current: Secret,
    pub new: Secret,
}

/// Goes in a body, because addresses stay in logs.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(test, derive(Serialize, ts_rs::TS))]
#[serde(deny_unknown_fields)]
pub struct AboutCode {
    pub code: Secret,
}

/// What a code is for, so that the screen knows what to ask.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(tag = "for", rename_all = "snake_case")]
pub enum CodeUse {
    /// To work in the company.
    Invitation { company_name: String, name: String },
    /// To choose another password.
    Recovery { login: String },
}

/// Without a session. What comes after a code is used can't fail, or someone would be
/// told to try again with a code that doesn't work any more.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(test, derive(Serialize, ts_rs::TS))]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum RedeemCode {
    /// Someone who was invited chooses how to sign in. In another company it's another account, even with the same
    /// name. Whoever worked here before comes back with the name and the password that they had. If they
    /// were asked for another one, the answer is `must_change_password`: they sign in, choose it and use the code
    /// again.
    Join {
        code: Secret,
        login: String,
        password: Secret,
    },
    /// Someone who forgot the password chooses another one.
    Recover { code: Secret, password: Secret },
}

/// A code that was used. Whoever joined or recovered the access signs in next, with this name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct RedeemedCode {
    pub login: String,
}

/// The cookie changed, so the entry from before doesn't work any more.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct NewEntry {
    /// As in `Session`.
    pub entry: String,
}

/// Who is signed in to a company. The session itself only goes in the cookie, and never here. Each company has its
/// own (docs/duvidas-at.md, 4.4).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Session {
    /// Which session this is. The screen says it in every request that needs one, and the server refuses it if
    /// it isn't the one of the cookie (docs/contrato.md). It isn't a secret: nobody can sign in with it.
    pub entry: String,
    /// The one in the address of the other requests.
    pub company_id: Uuid,
    /// Always there, or someone could change a password without knowing of which company it is.
    pub company_name: String,
    /// Two companies can have the same name.
    pub company_nif: String,
    pub login: String,
    /// Someone asked for another password. Until it changes, `membership` is `null` and every other request to
    /// this company answers `must_change_password`.
    pub must_change_password: bool,
    pub membership: Option<Membership>,
}

/// What whoever installed the program says of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Installation {
    /// `null` if nobody wrote one. Then the screens only say whoever runs the program.
    pub contact: Option<Contact>,
}

/// Whoever runs the program, or helps the people who use it. At least one of these isn't `null`. A page shows them as
/// text, and only makes a link of the email and of the phone.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Contact {
    pub name: Option<String>,
    /// Only letters, digits and `@._+-`. The link is `mailto:` and this, with `%2B` for each `+`: some programs read it
    /// as a space (RFC 6068, 5).
    pub email: Option<String>,
    /// Digits, with a space between some of them, and maybe a `+` first. The link is `tel:` and this without the spaces.
    pub phone: Option<String>,
}

/// The companies where this browser has a session that still works.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Sessions {
    /// By the name of the company. The ones that wait for another password come last.
    pub items: Vec<Session>,
    /// The companies that didn't answer in time. Nobody knows if there is still a session.
    pub unanswered: Vec<Uuid>,
}

/// What is left after leaving every company.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct SignedOutOfAll {
    /// The companies that didn't answer in time. Those sessions didn't end, and the browser still has them.
    pub unanswered: Vec<Uuid>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Membership {
    /// `SourceID` in SAF-T.
    pub user_code: String,
    pub role: Role,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// Also cancels documents, exports them, and says who is in the company.
    Admin,
    Member,
    /// Only sees and exports, such as an accountant.
    Reader,
}

/// Everyone who works or worked in the company, and the invitations that nobody accepted yet. Each list is by
/// user code.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct People {
    pub items: Vec<Person>,
    pub invitations: Vec<Invitation>,
}

/// Someone who accepted an invitation. It never has the name that they sign in with: only they need it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Person {
    pub id: Uuid,
    /// To send when changing or removing them.
    pub revision: i64,
    /// `SourceID` in SAF-T. It never changes, and nobody else can have it (Despacho n.º 8632/2014, 3.3.6). The one
    /// of whoever is asking is in the session.
    pub user_code: String,
    pub name: String,
    pub role: Role,
    /// They still have a user code, and nothing else.
    pub has_left: bool,
    /// `false` for whoever left, for whoever has to use a code first, and for whoever never chose a name to sign
    /// in with. The last administrator who can has to stay.
    pub can_sign_in: bool,
    /// When they came into the company, in seconds since 1970 (UTC), so that someone new stands out. It isn't when
    /// they last signed in. For whoever left and came back, it's the last time. `null` for whoever comes from before
    /// there were names to sign in with.
    pub joined_at: Option<i64>,
    /// The `user_code` of whoever invited them. `null` if it was whoever runs the installation, or if nobody knows: who
    /// comes back is invited with another user code and keeps the first one.
    pub invited_by: Option<String>,
}

/// One that nobody accepted. It doesn't have the code: nobody can read it again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Invitation {
    pub id: Uuid,
    pub user_code: String,
    pub name: String,
    pub role: Role,
    /// Seconds since 1970 (UTC). After this the code doesn't work, and the invitation stays here for some time, so
    /// that someone sees that it wasn't accepted.
    pub ends_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(test, derive(Serialize, ts_rs::TS))]
#[serde(deny_unknown_fields)]
pub struct InvitePerson {
    /// Up to 30 letters without accents, digits and `._@-`. It goes in every document that the person issues, and
    /// never changes. Whoever comes back to the company needs another one here, and still keeps the one they had.
    pub user_code: String,
    pub name: String,
    /// `reader` for an accountant (docs/contrato.md).
    pub role: Role,
}

/// A code to hand over. It's only here, so the screen shows it until someone says that they have it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct NewCode {
    pub code: NewSecret,
    /// Seconds since 1970 (UTC).
    pub ends_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(test, derive(Serialize, ts_rs::TS))]
#[serde(deny_unknown_fields)]
pub struct ChangePerson {
    pub name: String,
    pub role: Role,
}

/// Something that was saved. Only this, so that nothing can fail after saving it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct NewRevision {
    /// To send the next time.
    pub revision: i64,
}

// The company, its customers and its products

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Company {
    pub id: Uuid,
    /// To send when changing it.
    pub revision: i64,
    /// It never changes. Another NIF is another company.
    pub nif: String,
    pub name: String,
    pub address: String,
    pub city: String,
    pub postal_code: String,
    /// Where the customers answer, when they get a document by email. `null` while nobody wrote it, and then nothing can be
    /// sent. `ChangeCompanyEmail` changes it.
    pub email: Option<String>,
    /// Whoever changed it last, or took it away. The screen says it beside the address: whoever changes it gets the answers.
    /// `null` if nobody ever did.
    pub email_changed: Option<CompanyEmailChange>,
    /// Nothing can be sent. It came with a copy of the database that was put back, and someone may have changed it after the
    /// copy was made. An administrator says that it's still right by saving it again, also with the same address.
    pub email_is_from_a_copy: bool,
    /// Such as `Europe/Lisbon`. Documents have the local time of the company.
    pub time_zone: String,
    /// `ChangeParticulars` changes them.
    pub particulars: Particulars,
    /// The answer about the equity is of another balance, so ask an administrator for it again. Until then, the one from
    /// before counts.
    pub equity_due: bool,
    /// `particulars` as they will be on paper, once the documents are of the company. The ones for training never have
    /// them: their header is of who makes the program.
    pub lines: CompanyLines,
    pub cash_vat: bool,
    /// Of whoever is asking.
    pub role: Role,
    /// Nothing can be issued, because a document was changed.
    pub stopped: bool,
    /// Documents aren't real invoices. The screens always have to say so.
    pub training: bool,
    /// The year whose VAT rates nobody looked at yet in the records of the products, such as 2027. `null` once someone
    /// did, if no product from before this year has a reduced, intermediate or normal rate, while the company is stopped,
    /// and always for whoever only issues. Never say which products changed: the
    /// program doesn't know (docs/contrato.md).
    pub rates_to_review: Option<i32>,
}

/// What an administrator says after looking at the rates in the records of the products.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(test, derive(Serialize, ts_rs::TS))]
#[serde(deny_unknown_fields)]
pub struct ReviewRates {
    /// The one that the page said, in `rates_to_review`, and not the one of today.
    pub year: u16,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct CompanyEmailChange {
    pub user_code: String,
    /// Seconds since 1970 (UTC).
    pub at: i64,
}

/// What an administrator can change. Documents that were already issued stay as they are.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(test, derive(Serialize, ts_rs::TS))]
#[serde(deny_unknown_fields)]
pub struct ChangeCompany {
    pub name: String,
    pub address: String,
    pub city: String,
    pub postal_code: String,
    /// `Europe/Lisbon`, `Atlantic/Madeira` or `Atlantic/Azores`.
    pub time_zone: String,
}

/// The screen says that this is where the customers answer. By itself, so that a screen that doesn't show it never erases
/// it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(test, derive(Serialize, ts_rs::TS))]
#[serde(deny_unknown_fields)]
pub struct ChangeCompanyEmail {
    /// Only one. `null` to take it away.
    #[serde(deserialize_with = "nullable")]
    pub email: Option<String>,
}

/// The screen shows them as they are, and never writes its own.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct CompanyLines {
    /// Under the NIF, on every page. `null` if there is nothing to say.
    pub company: Option<String>,
    /// At the end, each one in all the width of the paper.
    pub registrations: Vec<String>,
}

/// What some companies and some trades have to say in what they write (docs/contrato.md). What isn't for this kind of company
/// is `null`, and so is what nobody answered yet. No document has it yet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(deny_unknown_fields)]
pub struct Particulars {
    /// `null` only until the first answer.
    #[serde(deserialize_with = "nullable")]
    pub kind: Option<CompanyKind>,
    /// The office where it's registered, such as `Porto`. The number there is the NIF. Someone who works in their own name
    /// can also have one.
    #[serde(deserialize_with = "nullable")]
    pub registry: Option<String>,
    /// In euros. Only of `limited_by_quotas`, `limited_by_shares`, `partnership_by_shares` and, if they want, `cooperative`.
    #[serde(deserialize_with = "nullable")]
    pub capital: Option<Decimal>,
    /// How much of the capital the partners already paid. `null` if it's all of it.
    #[serde(deserialize_with = "nullable")]
    pub paid_in: Option<Decimal>,
    /// Only of the first three. `null` while nobody knows.
    #[serde(deserialize_with = "nullable")]
    pub equity: Option<Equity>,
    /// Never of `sole_trader` or `other_entity`.
    pub in_liquidation: bool,
    /// Only of a branch.
    #[serde(deserialize_with = "nullable")]
    pub origin: Option<Origin>,
    /// `null` while nobody answers. An empty list says that there are none, and 50 is the most.
    #[serde(deserialize_with = "nullable")]
    pub registrations: Option<Vec<Registration>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum CompanyKind {
    /// Someone who works in their own name.
    SoleTrader,
    /// `Lda.`, also with only one partner.
    LimitedByQuotas,
    /// `S.A.`
    LimitedByShares,
    GeneralPartnership,
    LimitedPartnership,
    PartnershipByShares,
    /// Estabelecimento individual de responsabilidade limitada.
    IndividualEstablishment,
    Cooperative,
    /// Of a company from another country.
    ForeignBranch,
    /// Such as an association.
    OtherEntity,
}

/// The equity of the last balance that was approved, against half of the capital.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum Equity {
    AboveHalf,
    /// How much it is, in euros. It can be below zero.
    HalfOrLess(Decimal),
}

/// The company of a branch, in its country. The address of the branch is the one in [`Company`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(deny_unknown_fields)]
pub struct Origin {
    /// As it's written there, such as `S.L.`
    pub kind: String,
    /// The address of the head office, in one line, up to 200 characters.
    pub seat: String,
    pub registry: String,
    pub number: String,
}

/// A number that the law wants to see next to who does some trade.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(deny_unknown_fields)]
pub struct Registration {
    pub activity: Activity,
    pub number: String,
}

/// The laws are in docs/contrato.md.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum Activity {
    /// There is a number for each kind of waste.
    Producer(ProducerOf),
    PrivateSecurity,
    Construction,
    RealEstate,
    TravelAgency,
    /// With the name of the lodging, up to 100 characters.
    LocalLodging(String),
    FreightForwarder,
    TouristActivities,
    /// With the name of the registration, up to 40 characters.
    Other(String),
    /// One that this version of the program doesn't know, because a newer one saved it. The screen shows only the number,
    /// and sends it back as it came: without it, or with a new one, nothing is saved.
    Unknown(UnknownActivity),
}

/// As it is in the database.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(deny_unknown_fields)]
pub struct UnknownActivity {
    pub name: String,
    #[serde(deserialize_with = "nullable")]
    pub of: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum ProducerOf {
    Packaging,
    ElectricalEquipment,
    Batteries,
    Tyres,
    Oils,
    Vehicles,
    FishingGear,
    Tobacco,
    PlasticCups,
    WetWipes,
    Balloons,
    /// Mattresses too.
    Furniture,
    /// What people use to treat themselves at home.
    SelfCare,
}

/// By itself, so that a screen that doesn't show it never erases it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(test, derive(Serialize, ts_rs::TS))]
#[serde(deny_unknown_fields)]
pub struct ChangeParticulars {
    pub particulars: Particulars,
    /// Someone was asked for the equity again, and it's still this. Otherwise, the same answer as before stays as old as it
    /// was, and is refused with another capital (`capital_changed`).
    pub confirms_equity: bool,
}

/// Only the ones that are open.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct SeriesList {
    pub items: Vec<Series>,
    /// What the screen needs to create another one. `null` for whoever can't, which is everyone but an administrator.
    pub to_create: Option<SeriesToCreate>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct SeriesToCreate {
    /// When the screen has to ask if the code was ever used. It sends the answer in `confirms_never_used`, and without it
    /// `createSeries` is refused with `may_have_been_used`.
    pub asks_if_used: AsksIfUsed,
    /// A code for each kind that the program can create, to have already written. The person can change it.
    pub codes: Vec<SeriesCode>,
}

/// A company that came from a copy doesn't know the codes that were used after it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum AsksIfUsed {
    Never,
    /// Only if the person doesn't take the code of `codes`. The server knows that it was never used.
    IfChanged,
    /// Also about the one of `codes`. The clock was behind when the copy was put back, so not even the server knows.
    Always,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct SeriesCode {
    pub kind: SeriesKind,
    pub code: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(deny_unknown_fields)]
pub struct CreateSeries {
    pub kind: SeriesKind,
    pub code: String,
    /// Always `null` today, or it's refused with `only_with_certificate`. It's the place of the code that the AT gives when
    /// someone communicates a series, and the ones for training have none.
    #[serde(deserialize_with = "nullable")]
    pub validation_code: Option<String>,
    /// Whether the person said that the company never used this code. It only counts when the screen had to ask.
    pub confirms_never_used: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Series {
    pub id: Uuid,
    pub kind: SeriesKind,
    pub code: String,
    pub cash_vat: bool,
    pub training: bool,
}

/// What a series has: the kinds of `DocumentKind`, and receipts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub enum SeriesKind {
    #[serde(rename = "FT")]
    Invoice,
    #[serde(rename = "FS")]
    SimplifiedInvoice,
    #[serde(rename = "FR")]
    InvoiceReceipt,
    #[serde(rename = "ND")]
    DebitNote,
    #[serde(rename = "NC")]
    CreditNote,
    /// `PaymentType` in SAF-T. The ones of the cash accounting scheme are `RC`, which isn't supported.
    #[serde(rename = "RG")]
    Receipt,
}

/// `InvoiceType` in SAF-T.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub enum DocumentKind {
    #[serde(rename = "FT")]
    Invoice,
    #[serde(rename = "FS")]
    SimplifiedInvoice,
    #[serde(rename = "FR")]
    InvoiceReceipt,
    #[serde(rename = "ND")]
    DebitNote,
    #[serde(rename = "NC")]
    CreditNote,
}

/// What goes in the address to look for something.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(deny_unknown_fields)]
pub struct Search {
    /// Each word is part of the name, the code or the NIF, with or without accents. If nothing has them, the answer
    /// has the names that look like it.
    pub q: Option<String>,
    /// The `next` of the page before.
    pub after: Option<String>,
    /// From 1 to 200. Without it, 50.
    pub limit: Option<u8>,
}

/// What goes in the address to list products.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(deny_unknown_fields)]
pub struct ListProducts {
    /// As in `Search`. The names that look like it only come if no product has the words, whatever its VAT.
    pub q: Option<String>,
    /// Only the ones that have this VAT now, as in `ListedProduct`.
    pub vat_category: Option<KnownVat>,
    /// The `next` of the page before, which has the same `q` and `vat_category`.
    pub after: Option<String>,
    /// From 1 to 200. Without it, 50.
    pub limit: Option<u8>,
}

/// What goes in the address to count products.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(deny_unknown_fields)]
pub struct CountProducts {
    /// The one of the list, so that the numbers are the ones of what is there. `null` for all of the company.
    pub q: Option<String>,
}

/// What goes in the address to list documents.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(deny_unknown_fields)]
pub struct ListDocuments {
    /// Only the ones of this customer.
    pub customer_id: Option<Uuid>,
    /// The `next` of the page before.
    pub after: Option<String>,
    /// From 1 to 200. Without it, 50.
    pub limit: Option<u8>,
}

/// What goes in the address to list something.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(deny_unknown_fields)]
pub struct List {
    /// The `next` of the page before.
    pub after: Option<String>,
    /// From 1 to 200. Without it, 50.
    pub limit: Option<u8>,
}

/// Part of a list. It doesn't say how many there are, because counting reads all of them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Page<T> {
    pub items: Vec<T>,
    /// Goes in `after` to get the next page. What it has inside can change. `null` in the last page.
    pub next: Option<String>,
}

/// Customers or products, one page at a time.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Found<T> {
    pub items: Vec<T>,
    /// As in `Page`.
    pub next: Option<String>,
    /// Nothing has what was written, and these only look like it, as if there was a mistake in it. The nearest
    /// comes first, and there are 10 at the most. The screen has to say so, and never chooses one by itself.
    pub approximate: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Customer {
    pub id: Uuid,
    pub code: String,
    /// Without the country. `null` if it isn't known.
    pub nif: Option<String>,
    /// `null` if they only gave the NIF, and then the screen shows that one: "NIF 123 456 789".
    pub name: Option<String>,
    /// `null` if it isn't known, as in the other three.
    pub address: Option<String>,
    pub city: Option<String>,
    pub postal_code: Option<String>,
    /// Two letters, such as `PT`.
    pub country: Option<String>,
    /// Whether they are a taxable person for VAT, which includes whoever works for themselves. `null`
    /// if nobody knows. It only changes the warnings, and never goes to a document.
    pub is_taxable_person: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(deny_unknown_fields)]
pub struct SaveCustomer {
    /// `null` for the server to choose one. In a customer that exists, it stays the same.
    #[serde(deserialize_with = "nullable")]
    pub code: Option<String>,
    /// Without the country. `null` if it isn't known.
    #[serde(deserialize_with = "nullable")]
    pub nif: Option<String>,
    /// `null` if they only gave the NIF. Only with `is_taxable_person` as `false`: for a company, or while nobody
    /// knows, the name is `required`, as it is without a NIF.
    #[serde(deserialize_with = "nullable")]
    pub name: Option<String>,
    /// `null` if it isn't known, as in the other three.
    #[serde(deserialize_with = "nullable")]
    pub address: Option<String>,
    #[serde(deserialize_with = "nullable")]
    pub city: Option<String>,
    #[serde(deserialize_with = "nullable")]
    pub postal_code: Option<String>,
    /// Two letters, such as `PT`.
    #[serde(deserialize_with = "nullable")]
    pub country: Option<String>,
    /// Whether they are a taxable person for VAT. `null` if nobody knows, and never for something that
    /// the screen didn't show: that would erase it.
    #[serde(deserialize_with = "nullable")]
    pub is_taxable_person: Option<bool>,
}

/// The record of a customer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct SavedCustomer {
    pub customer: Customer,
    /// To send when saving it. It goes up when someone changes something, and not when a document locks part of
    /// the record.
    pub revision: i64,
    /// The first document locks part of the record. The code never changes again. The NIF can only be
    /// added, if there was none or it was `999999990` (Despacho n.º 8632/2014, 3.3.3). The name can't
    /// change while there is no NIF, and can from the moment one is added (3.3.4).
    pub has_documents: bool,
    /// What may be a mistake. After the first document it can be too late to correct it.
    pub warnings: Vec<FieldProblem>,
}

/// What a customer said about receiving documents by email. They have to accept it (Código do IVA, article 36(10), and
/// Decreto-Lei n.º 28/2019, article 12(1)), and the law doesn't say in which way.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum EmailAnswer {
    /// Nobody asked yet. It isn't a no, and the screen asks before sending anything.
    NotAsked,
    /// They don't want it, or took back what they had said.
    Refused,
    /// They said yes, in person or on the phone.
    Word,
    /// They wrote it, in an email or a message.
    Writing,
    Contract,
}

/// Where a customer receives documents by email, and what they said about it. It's never in a document, in a list or in
/// the logs. The address does go in SAF-T, because the law wants there all that the program knows (Portaria n.º 302/2016,
/// annex I, 1(d) and 2.2.10), and the screen says so where someone writes it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct CustomerEmail {
    /// To send when saving it. It isn't the one of the record. `null` while nobody ever wrote one, and then whoever saves
    /// it sends `If-None-Match: *`.
    pub revision: Option<i64>,
    pub email: Option<String>,
    /// Only for this address: with another one, someone has to ask again. `null` without an address.
    pub answer: Option<CustomerAnswer>,
    /// Nothing can be sent, even if they accepted. This came with a copy of the database that was put back, and the
    /// customer may have changed the address or taken it back after the copy was made. Saving it again, also with the same
    /// content, says that it's still right.
    pub is_from_a_copy: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct CustomerAnswer {
    pub said: EmailAnswer,
    /// Of whoever wrote it down.
    pub user_code: String,
    /// When they wrote it down, in seconds since 1970 (UTC). The customer may have said it before.
    pub at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(deny_unknown_fields)]
pub struct SaveCustomerEmail {
    /// Only one. `null` to take it away, and then `answer` is `null` too.
    #[serde(deserialize_with = "nullable")]
    pub email: Option<String>,
    /// `required` with an address. The screen never fills in an acceptance by itself: with another address, it goes back
    /// to `not_asked`.
    #[serde(deserialize_with = "nullable")]
    pub answer: Option<EmailAnswer>,
}

/// What someone saved once. It never goes away: the agreements have to be available to the AT (Decreto-Lei n.º 28/2019,
/// article 14). Only the address in it can be erased.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct CustomerEmailChange {
    pub revision: i64,
    /// `null` if they took it away, or if it was `erased`.
    pub email: Option<String>,
    /// `null` if they took the address away.
    pub answer: Option<EmailAnswer>,
    pub user_code: String,
    /// Seconds since 1970 (UTC).
    pub at: i64,
    /// The address was there, and someone erased it.
    pub erased: Option<ErasedEmail>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ErasedEmail {
    pub because: ErasedBecause,
    pub user_code: String,
    /// Seconds since 1970 (UTC).
    pub at: i64,
}

/// An address that proves nothing can't stay forever (RGPD, article 5(1)(e)).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum ErasedBecause {
    /// The customer never accepted it.
    NeverAccepted,
    /// It was wrong, and someone else's. Also if someone had written down that the customer accepted it.
    WrongPerson,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(deny_unknown_fields)]
pub struct EraseCustomerEmail {
    /// Of the change with the address, as in `ListCustomerEmails`.
    pub revision: i64,
    pub because: ErasedBecause,
}

// Documents and receipts by email

/// What the screen shows before sending a document or a receipt, and what was already sent of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct DocumentEmails {
    /// Of `next` and of `sent`, as they are here. It goes back in `SendByEmail`.
    pub fingerprint: String,
    /// What would go now. `null` if it can't, and then `problems` says why.
    pub next: Option<NextEmail>,
    /// Everything that keeps it from going. Each one is another thing to do.
    pub problems: Vec<FieldProblem>,
    /// The first one comes first.
    pub sent: Vec<SentEmail>,
    /// A copy of the database was put back after this document was issued, so someone may have sent it and it isn't in
    /// `sent`. The screen says so, also when `sent` is empty.
    pub may_have_been_sent: bool,
}

/// The screen shows the address in full, beside the name of the customer. Nobody writes it here: it comes from the record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct NextEmail {
    pub to: String,
    /// It's a training document, so `to` is the email of the company and never the one of the customer. The button says that
    /// it sends a test, and where to. Everything else is asked for as if it were going to the customer. The server decides
    /// it, and no request can say otherwise.
    pub is_test: bool,
    /// Of the email of the customer, as in `CustomerEmail`.
    pub revision: i64,
    /// Nothing was ever sent to this customer at this address, or someone said since then that it was a mistake. So whoever
    /// sends it has to say that it's right. The only thing here that isn't in the fingerprint.
    pub is_new_address: bool,
    /// Whether the PDF would be the original. If not, it says that it's a second copy.
    pub is_original: bool,
    /// What the customer sees as the sender: the name of the company, with the address of whoever runs the program. It isn't
    /// the one of the company, or the mail server of the customer could take it for someone pretending to be it.
    pub from_name: String,
    pub from: String,
    /// Where the answers go: the email of the company.
    pub reply_to: String,
    pub subject: String,
    /// As the customer reads it. The PDF goes with it.
    pub text: String,
}

/// Something that someone sent, or tried to. The PDF and the text aren't kept.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct SentEmail {
    /// The one that the screen chose.
    pub id: Uuid,
    /// `null` if it was `erased`.
    pub to: Option<String>,
    /// Of the email of the customer that counted then, with what they had answered.
    pub revision: i64,
    pub user_code: String,
    /// Seconds since 1970 (UTC).
    pub at: i64,
    pub is_original: bool,
    pub outcome: EmailOutcome,
    /// Only with `refused`.
    pub refused: Option<EmailRefusal>,
    /// Someone said that it went to the wrong person.
    pub mistake: Option<EmailMistake>,
    /// From this day on, nothing asks for the address any longer, and an administrator can erase it: ten whole years after the
    /// one of the document, or three years after someone said that it was a mistake (docs/base-de-dados.md).
    pub erase_from: Day,
    pub erased: Option<ErasedAddress>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum EmailOutcome {
    /// Someone is sending it right now. It lasts a minute at most, and then it's one of the others.
    Sending,
    /// The mail server took it. It doesn't mean that it was delivered, nor that anyone read it.
    Accepted,
    /// It didn't go. If it was the original, it's still to be given.
    Refused,
    /// Nobody knows: the connection or the program stopped halfway. It may have gone, so the original counts as given.
    /// It stays like this, whatever comes later: by then, someone may have sent a second copy.
    Unknown,
}

/// Why something didn't go, and who can do something about it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct EmailRefusal {
    pub because: RefusedBecause,
    /// In Portuguese, for whoever manages the program. It has the codes of the mail server and never its words, which
    /// nobody can trust.
    pub detail: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum RefusedBecause {
    /// The mail server doesn't take this address. Whoever sends it corrects the record of the customer.
    Address,
    /// It's busy, or didn't answer in time. Whoever sends it tries again later.
    Later,
    /// It doesn't take this message, such as one that is too big. Whoever sends it downloads the PDF.
    Message,
    /// The program can't get in, or can't trust the server. Only whoever manages the program can do something.
    Installation,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct EmailMistake {
    pub user_code: String,
    /// Seconds since 1970 (UTC).
    pub at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ErasedAddress {
    pub user_code: String,
    /// Seconds since 1970 (UTC).
    pub at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(deny_unknown_fields)]
pub struct SendByEmail {
    /// The screen chooses it when the person asks to send, and keeps it until it knows what happened. Asking again with the
    /// same one never sends another: it only says what happened to that one, whatever changed since then. To try again
    /// after `refused` or `unknown`, it chooses another.
    pub id: Uuid,
    /// `DocumentEmails::fingerprint`, of what the person saw.
    pub fingerprint: String,
    /// The person said that the address is right. Only needed with `is_new_address`.
    pub address_confirmed: bool,
}

/// Erases the address of something that was sent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(deny_unknown_fields)]
pub struct EraseSentAddress {
    /// Only counts for a mistake. The person knows that it's before `erase_from`, and that nobody will know who got it.
    pub before_the_day: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Product {
    pub id: Uuid,
    pub code: String,
    pub kind: ProductKind,
    pub description: String,
    pub unit: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(deny_unknown_fields)]
pub struct SaveProduct {
    /// `null` for the server to choose one. In a product that exists, it stays the same.
    #[serde(deserialize_with = "nullable")]
    pub code: Option<String>,
    pub kind: ProductKind,
    pub description: String,
    pub unit: String,
    /// `null` to leave them as they are, for a screen that doesn't show them. To erase them, each one is `null`.
    #[serde(deserialize_with = "nullable")]
    pub usual: Option<UsualTerms>,
}

/// What a line with a product usually has. It only fills in what someone is about to write, so it can always
/// change, even after the first document.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(deny_unknown_fields)]
pub struct UsualTerms {
    /// Without VAT. `null` if nobody said it, as in the other two.
    #[serde(deserialize_with = "nullable")]
    pub unit_price: Option<Decimal>,
    /// Without the percentage, which depends on the day and on the region.
    #[serde(deserialize_with = "nullable")]
    pub vat_category: Option<VatCategory>,
    /// Needed without VAT, and only then.
    #[serde(deserialize_with = "nullable")]
    pub exemption_code: Option<String>,
}

/// A product in a list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ListedProduct {
    pub id: Uuid,
    pub code: String,
    pub kind: ProductKind,
    pub description: String,
    pub unit: String,
    /// What the record says, which can be nothing.
    pub usual: UsualTerms,
    pub price: Option<CurrentPrice>,
    pub vat: Option<CurrentVat>,
}

/// What a product costs now. It's what the record says or, if it says nothing, the price of the last sale to any
/// customer. `null` if neither does. What a line proposes is another thing, because it's for one customer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct CurrentPrice {
    /// Without VAT, and before the discount.
    pub unit_price: Decimal,
    pub source: ProposalSource,
    /// The date of the invoice. `null` if it's from the record.
    pub sold_on: Option<Day>,
}

/// The same for the VAT. The two can be from different sales. It's `null` in a product that was never sold, or only given
/// for free without VAT, and whose record says nothing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct CurrentVat {
    /// `null` if nobody knows it, although it was sold. `source` says why.
    pub vat_category: Option<VatCategory>,
    pub source: VatSource,
    /// As in a price. If a note corrected the VAT, it's still the date of the invoice.
    pub sold_on: Option<Day>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum VatSource {
    /// The record of the product.
    Record,
    /// The last sale that says it, to any customer.
    LastSale,
    /// It was only sold without VAT because of who bought it, so nobody knows the one of the others.
    Buyer,
    /// The same, and the last sale had the VAT of another country.
    Abroad,
}

/// As in `VatCategory`, and `none` for the products that nobody knows, sold or not.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub enum KnownVat {
    #[serde(rename = "NOR")]
    Normal,
    #[serde(rename = "INT")]
    Intermediate,
    #[serde(rename = "RED")]
    Reduced,
    #[serde(rename = "ISE")]
    Exempt,
    #[serde(rename = "NS")]
    NotSubject,
    #[serde(rename = "none")]
    Unknown,
}

impl KnownVat {
    pub const ALL: [Self; 6] = [
        Self::Normal,
        Self::Intermediate,
        Self::Reduced,
        Self::Exempt,
        Self::NotSubject,
        Self::Unknown,
    ];
}

/// How many products of a search have each VAT now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ProductCounts {
    /// Always in the order of `KnownVat`, without the ones that no product has.
    pub items: Vec<ProductCount>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ProductCount {
    pub vat_category: KnownVat,
    pub products: i64,
}

/// The record of a product.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct SavedProduct {
    pub product: Product,
    /// To send when saving it, as in a customer.
    pub revision: i64,
    /// The code and the description never change again (Despacho n.º 8632/2014, 3.3.5).
    pub has_documents: bool,
    pub usual: UsualTerms,
    /// As in `ListedProduct`, after saving.
    pub price: Option<CurrentPrice>,
    pub vat: Option<CurrentVat>,
    /// The usual price that went away because it was for another unit. `null` once there is another. The screen says
    /// it right after saving.
    pub dropped_price: Option<Decimal>,
}

/// What goes in the address to ask what a line probably has.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(deny_unknown_fields)]
pub struct ProposeLine {
    /// `null` for a final consumer, or if nobody chose one yet.
    pub customer_id: Option<Uuid>,
    /// The one of the draft. `null` for today, where the company is.
    pub date: Option<Day>,
    /// The one of the line, which decides the rate. `null` for the date of the document.
    pub tax_point_date: Option<Day>,
}

/// Where a proposal comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum ProposalSource {
    /// The last sale: to the customer in a proposal, and to any of them in a product.
    LastSale,
    /// The record of the product.
    Record,
}

/// What a new line with a product probably has. Nothing is saved.
///
/// Each list is empty if nobody knows, and then the screen can offer to save in the record what someone writes.
/// With one, the screen fills it in and says where it comes from. With two, the record changed after the last sale
/// and says something else: the screen fills in none, and asks. The next sale answers it for the ones after it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct LineProposal {
    /// The one of the document, which decides if a reason for not having VAT still applies.
    pub date: Day,
    /// The day that the rate is for.
    pub tax_point_date: Day,
    /// The last sale comes first.
    pub price_options: Vec<ProposedPrice>,
    /// The same. Without VAT, the screen says why and asks to confirm that it still applies.
    pub vat_options: Vec<ProposedVat>,
    /// The reason that would be there, if it doesn't apply on that date. `null` if the proposal is the same without it.
    pub ended_exemption: Option<String>,
    pub usual: UsualTerms,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ProposedPrice {
    pub source: ProposalSource,
    /// Without VAT.
    pub unit_price: Decimal,
    /// `null` if it's from the record.
    pub sale: Option<LastSale>,
    /// The day when the record stopped saying another price. `null` if it never said another, because nobody keeps
    /// when it was first filled in, and `null` if it's from a sale.
    pub changed_on: Option<Day>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ProposedVat {
    pub source: ProposalSource,
    /// `PT`, `PT-AC`, `PT-MA` or the code of another country.
    pub tax_region: String,
    pub vat_category: VatCategory,
    /// The one of the day. `null` for another country, whose rates the program doesn't have.
    pub vat_percent: Option<Decimal>,
    pub exemption_code: Option<String>,
    /// What the document would say.
    pub exemption_mention: Option<String>,
    /// Can be a newer one than the one of the price. `null` if it's from the record.
    pub sale: Option<LastSale>,
    /// As in a price. Each of the two has its own day.
    pub changed_on: Option<Day>,
}

/// The last sale of a product to a customer that still stands. If a note corrected its VAT, this is the right one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct LastSale {
    pub document: DocumentReference,
    pub date: Day,
    pub quantity: Decimal,
    /// The one of the invoice. If the product has another one now, its price isn't proposed.
    pub unit: String,
    /// Before the discount.
    pub unit_price: Decimal,
    /// The screen can offer to apply it too, and never does it by itself.
    pub discount_percent: Decimal,
    pub tax_region: String,
    pub vat_category: VatCategory,
    pub vat_percent: Decimal,
    pub exemption_code: Option<String>,
}

/// `ProductType` in SAF-T.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub enum ProductKind {
    #[serde(rename = "P")]
    Product,
    #[serde(rename = "S")]
    Service,
    #[serde(rename = "O")]
    Other,
    #[serde(rename = "E")]
    ExciseDuty,
    #[serde(rename = "I")]
    TaxOrCharge,
}

// Drafts

/// `TaxCode` in SAF-T, and `NS` for what is outside the scope of VAT.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub enum VatCategory {
    #[serde(rename = "ISE")]
    Exempt,
    #[serde(rename = "RED")]
    Reduced,
    #[serde(rename = "INT")]
    Intermediate,
    #[serde(rename = "NOR")]
    Normal,
    #[serde(rename = "NS")]
    NotSubject,
}

/// Someone may still be writing it, so most of it can be `null`. Only an invoice: credit and debit
/// notes have `SaveNote`, and none of the two writes over the other.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(deny_unknown_fields)]
pub struct SaveDraft {
    pub series_id: Uuid,
    /// `null` for the day in which it's issued.
    #[serde(deserialize_with = "nullable")]
    pub date: Option<Day>,
    pub customer: CustomerChoice,
    pub lines: Vec<SaveDraftLine>,
    /// What was already received. An invoice-receipt (`FR`) needs all of it, and nothing else can be issued with it. The
    /// draft of an invoice also keeps it, because whether everything was paid is the last thing that the screen asks,
    /// and then only `series_id` changes. Before issuing an invoice, the screen takes it out of the draft, and starts the
    /// receipt with it afterwards.
    pub payments: Vec<SaveDraftPayment>,
    pub withholdings: Vec<SaveDraftWithholding>,
    /// As in `ReceiptContent`.
    pub waives_withholding: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(deny_unknown_fields)]
pub struct SaveDraftPayment {
    /// `null` while nobody chose.
    #[serde(deserialize_with = "nullable")]
    pub mechanism: Option<PaymentMechanism>,
    /// `null` for all that is left to pay, without what the customer withheld, and only if it's the only payment.
    #[serde(deserialize_with = "nullable")]
    pub amount: Option<Decimal>,
    /// When it was paid, which has to be the day of the sale in every line. `null` for the date of the document.
    #[serde(deserialize_with = "nullable")]
    pub date: Option<Day>,
}

/// As [`Withholding`], but it's always of this document.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(deny_unknown_fields)]
pub struct SaveDraftWithholding {
    #[serde(deserialize_with = "nullable")]
    pub kind: Option<WithholdingKind>,
    #[serde(deserialize_with = "nullable")]
    pub description: Option<String>,
    #[serde(deserialize_with = "nullable")]
    pub amount: Option<Decimal>,
}

/// Who the invoice is for. A final consumer has to be chosen, so that nobody issues an invoice
/// without a customer by mistake.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum CustomerChoice {
    /// Nobody chose yet, so it can't be issued.
    Missing,
    FinalConsumer,
    /// The identifier of a customer.
    Record(Uuid),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(deny_unknown_fields)]
pub struct SaveDraftLine {
    #[serde(deserialize_with = "nullable")]
    pub product_id: Option<Uuid>,
    /// `null` for the description of the product.
    #[serde(deserialize_with = "nullable")]
    pub description: Option<String>,
    #[serde(deserialize_with = "nullable")]
    pub quantity: Option<Decimal>,
    /// Without VAT.
    #[serde(deserialize_with = "nullable")]
    pub unit_price: Option<Decimal>,
    pub discount_percent: Decimal,
    /// `PT`, `PT-AC`, `PT-MA` or the code of another country.
    pub tax_region: String,
    #[serde(deserialize_with = "nullable")]
    pub vat_category: Option<VatCategory>,
    #[serde(deserialize_with = "nullable")]
    pub vat_percent: Option<Decimal>,
    /// Such as `M07`.
    #[serde(deserialize_with = "nullable")]
    pub exemption_code: Option<String>,
    /// `null` for the date of the document.
    #[serde(deserialize_with = "nullable")]
    pub tax_point_date: Option<Day>,
}

/// A credit or debit note over one invoice, which someone may still be writing. It says what changes, and
/// everything else comes from the invoice: the customer, the products, the prices and the rates. Nobody copies
/// a value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(deny_unknown_fields)]
pub struct SaveNote {
    /// `NC` for `everything`, `returned` and `less`. `ND` for `more`. For `vat`, `NC` if the rate goes down and
    /// `ND` if it goes up. Another one is refused.
    pub series_id: Uuid,
    /// `null` for the day in which it's issued.
    #[serde(deserialize_with = "nullable")]
    pub date: Option<Day>,
    pub invoice_id: Uuid,
    /// Up to 50 characters. The Código do IVA doesn't ask for it: article 36(6) wants the reference to the
    /// invoice and what changes in it. SAF-T does (Portaria n.º 302/2016, annex I, 4.1.4.19.10.2), but
    /// not as one of the mandatory fields: issuing nothing without one is our choice. `null` while nobody wrote it.
    #[serde(deserialize_with = "nullable")]
    pub reason: Option<String>,
    pub correction: NoteCorrection,
}

/// What a note corrects. The screen starts from `getCorrectable`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum NoteCorrection {
    /// Everything that is left of the invoice at the moment of saving. What a debit note added isn't part of
    /// it, and the check says so, with `debit_notes_stay`.
    Everything(NoteEverything),
    /// Some lines, or some units of a line.
    Lines(Vec<NoteLine>),
    /// Only the VAT, because the rate was wrong. The price stays.
    Vat(NoteVat),
}

/// It leaves the invoice at zero, because it takes the cents that the notes before it rounded away. Only in an
/// invoice with a thousand lines or so, each with hundreds of thousands of units, can some cents stay.
///
/// When someone returns the last units of an invoice, suggest this instead of one more note with lines: nobody has
/// to write how many are left.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(deny_unknown_fields)]
pub struct NoteEverything {
    /// Whether the customer gave the units back. If not, only the price goes away. `null` while nobody said it,
    /// and then it isn't issued.
    #[serde(deserialize_with = "nullable")]
    pub units_returned: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(deny_unknown_fields)]
pub struct NoteLine {
    /// Of the invoice, from 1.
    pub line_number: u16,
    pub change: NoteChange,
    /// In how many units. `null` while nobody said it.
    #[serde(deserialize_with = "nullable")]
    pub units: Option<Decimal>,
    /// `null` for the one in the invoice.
    #[serde(deserialize_with = "nullable")]
    pub description: Option<String>,
    /// `null` for the date of the note.
    #[serde(deserialize_with = "nullable")]
    pub tax_point_date: Option<Day>,
}

/// How a line changes.
///
/// In `less` and `more`, it's by how much each unit changes, and not the right price: after another correction,
/// the server couldn't tell which price it was. People think of the right price, so the screen asks for that
/// one and sends the difference to `unit_price_now` of `getCorrectable`, for all the units that are left, without
/// the ones that the same note takes back. It works it out with whole numbers, or with a library of decimals, and
/// never with a `number` that has a fraction.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum NoteChange {
    /// The customer gave the units back. For now, also units that were invoiced by mistake and never delivered
    /// (docs/duvidas-at.md, 7.18).
    Returned(NoteReturn),
    /// Each unit costs less.
    Less(NoteDifference),
    /// Each unit costs more. Units that were left out of the invoice go in another invoice, and not here.
    More(NoteDifference),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(deny_unknown_fields)]
pub struct NoteReturn {
    /// What each unit is worth, without VAT. `null` for the price of the invoice or, if other notes already took
    /// part of it, for what is left. The server fills it in, so what is read later can have a value here: it's
    /// the one that was right then.
    #[serde(deserialize_with = "nullable")]
    pub unit_value: Option<Decimal>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(deny_unknown_fields)]
pub struct NoteDifference {
    /// Without VAT, and never negative. `null` while nobody said it.
    #[serde(deserialize_with = "nullable")]
    pub by: Option<Decimal>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(deny_unknown_fields)]
pub struct NoteVat {
    /// At least one. The draft only keeps the lines, so without them it couldn't say that it was this.
    pub lines: Vec<NoteVatLine>,
    /// Only for a debit note to a final consumer, who already paid the VAT inside the price
    /// (Ofício-Circulado n.º 25131/2026, points 59 to 61): someone says that the price was agreed or announced
    /// without it.
    pub price_without_vat: bool,
}

/// The rate that a line should have had. The server works out the VAT of everything that is left of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(deny_unknown_fields)]
pub struct NoteVatLine {
    /// Of the invoice, from 1.
    pub line_number: u16,
    #[serde(deserialize_with = "nullable")]
    pub vat_category: Option<VatCategory>,
    #[serde(deserialize_with = "nullable")]
    pub vat_percent: Option<Decimal>,
    /// Such as `M07`, if it should have had no VAT.
    #[serde(deserialize_with = "nullable")]
    pub exemption_code: Option<String>,
    /// `null` for the one in the invoice.
    #[serde(deserialize_with = "nullable")]
    pub description: Option<String>,
    /// `null` for the date of the note.
    #[serde(deserialize_with = "nullable")]
    pub tax_point_date: Option<Day>,
}

/// What saving a draft gives back. To show what comes from the records, read it or check it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct SavedDraft {
    pub id: Uuid,
    /// To send the next time.
    pub revision: i64,
    /// Seconds since 1970 (UTC). `null` if someone created one from before this was kept with the same
    /// content, because then nothing is saved.
    pub changed_at: Option<i64>,
}

/// Who wrote a draft.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(tag = "kind", content = "name", rename_all = "snake_case")]
pub enum Actor {
    /// The code of someone in the company.
    Person(String),
    /// The name of a program, such as an integration.
    Service(String),
}

/// If `corrects` isn't `null`, it's a credit or debit note, and never an invoice. The screen has to say
/// so, and saves it with `saveNote`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Draft {
    pub id: Uuid,
    /// Changes each time it's saved. Whoever saves it sends the one they read.
    pub revision: i64,
    /// `null` in the ones from before this was kept.
    pub created_by: Option<Actor>,
    pub changed_by: Option<Actor>,
    /// Seconds since 1970 (UTC). `null` in the ones from before this was kept, until someone saves them.
    pub changed_at: Option<i64>,
    /// Of everything that would go to the document. Also changes if the customer or a product does.
    /// Whoever issues sends the one they saw.
    pub fingerprint: String,
    pub series_id: Uuid,
    pub cash_vat: bool,
    /// `null` for the day in which it's issued.
    pub date: Option<Day>,
    /// The day it would have if it was issued now. `null` if it has a date. The fingerprint changes
    /// with it.
    pub today: Option<Day>,
    /// `null` for a final consumer, or while nobody chose.
    pub customer: Option<Customer>,
    /// Nobody chose yet, so it can't be issued.
    pub customer_missing: bool,
    /// The invoice that a note corrects.
    pub corrects: Option<DraftCorrection>,
    pub lines: Vec<DraftLine>,
    /// What was already received, as in `SaveDraft`. Whoever saves the draft sends it back, even if it doesn't show it.
    pub payments: Vec<DraftPayment>,
    pub withholdings: Vec<DraftWithholding>,
    pub waives_withholding: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct DraftPayment {
    /// One of `PaymentMechanism`, unless something other than the screens wrote it.
    pub mechanism: Option<String>,
    /// `null` for all that is left to pay.
    pub amount: Option<Decimal>,
    /// `null` for the date of the document.
    pub date: Option<Day>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct DraftWithholding {
    /// One of `WithholdingKind`, unless something other than the screens wrote it.
    pub kind: Option<String>,
    pub description: Option<String>,
    pub amount: Option<Decimal>,
}

/// The invoice of a note, and what other notes already took from it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct DraftCorrection {
    pub id: Uuid,
    /// Such as `FT A/1`.
    pub document_number: String,
    pub date: Day,
    pub reason: Option<String>,
    /// Someone says that the price was agreed or announced without VAT.
    pub price_without_vat: bool,
    pub cancelled: bool,
    pub taxes: Vec<Tax>,
    /// The sum of the credit notes that still count, without the ones that correct only the VAT.
    pub credited: Vec<Tax>,
    /// What's left at each rate.
    pub left: Vec<Tax>,
    /// The numbers of the notes that still count.
    pub notes: Vec<String>,
    /// What the person chose, to show it and to send it again in `SaveNote`. `lines` is what it takes.
    ///
    /// The draft keeps only those lines. `everything` is what is everything now, so if another note was issued
    /// or cancelled since it was saved, it comes back as `lines`. If they don't fit any more, the check says
    /// so, and issuing always answers `draft_changed`. To take everything again, choose it again. Lines that
    /// take everything also come back as `everything`, because it's the same note.
    ///
    /// `null` if something else wrote it and this can't say it. Then the screen shows the lines and only lets
    /// people issue it or delete it.
    pub correction: Option<NoteCorrection>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct DraftLine {
    pub product: Option<Product>,
    /// `null` for the description of the product.
    pub description: Option<String>,
    pub quantity: Option<Decimal>,
    /// Without VAT.
    pub unit_price: Option<Decimal>,
    pub discount_percent: Decimal,
    pub tax_region: String,
    /// One of `VatCategory`, unless something other than the screens wrote it.
    pub vat_category: Option<String>,
    pub vat_percent: Option<Decimal>,
    pub exemption_code: Option<String>,
    /// `null` for the date of the document.
    pub tax_point_date: Option<Day>,
    /// The line of the invoice. `null` outside notes, as in the other two.
    pub corrects: Option<CorrectedLine>,
    /// Whether the customer gave the units back. Also `null` until someone says it.
    pub units_returned: Option<bool>,
    /// Only in lines that correct just the VAT.
    pub vat_correction: Option<VatCorrection>,
}

/// The line of an invoice that a line of a note corrects.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct CorrectedLine {
    /// From 1.
    pub line_number: u16,
    pub quantity: Decimal,
    pub unit_price: Decimal,
    pub discount_percent: Decimal,
    pub exemption_mention: Option<String>,
    /// The units that came back, in the credit notes that still count.
    pub returned_quantity: Decimal,
    /// What those notes took from the line, without VAT and not rounded.
    pub credited_net: Decimal,
}

/// What a line that corrects only the VAT changes. The line itself has the rate it should have had.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct VatCorrection {
    /// The rate that was charged.
    pub charged_vat_category: VatCategory,
    pub charged_vat_percent: Decimal,
    /// What was left of the line, without VAT. It doesn't count for the total of the note.
    pub vat_base: Decimal,
    pub charged_vat: Decimal,
    pub due_vat: Decimal,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct DraftSummary {
    pub id: Uuid,
    pub revision: i64,
    /// `null` in the ones from before this was kept.
    pub created_by: Option<Actor>,
    pub changed_by: Option<Actor>,
    /// Seconds since 1970 (UTC). `null` in the ones from before this was kept, until someone saves them.
    pub changed_at: Option<i64>,
    pub series_id: Uuid,
    pub date: Option<Day>,
    /// `null` for a final consumer, while nobody chose, or if they only gave the NIF.
    pub customer_name: Option<String>,
    /// `null` for a final consumer, while nobody chose, or if it isn't known. In a note, it's always the one of the
    /// invoice. With one, and without a name, the screen shows it in the place of the name.
    pub customer_nif: Option<String>,
    pub customer_missing: bool,
    /// The number of the invoice that a note corrects. If it isn't `null`, this is a note.
    pub corrects: Option<String>,
    /// How many.
    pub lines: u32,
}

/// What would happen if the draft was issued now. Nothing is saved.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct DraftCheck {
    /// Of the draft that was checked, as in `Draft`.
    pub revision: i64,
    pub fingerprint: String,
    /// The date the document would have. Without one in the draft, it's today.
    pub date: Day,
    /// Everything that keeps it from being issued.
    pub problems: Vec<FieldProblem>,
    /// What is allowed, but may be a mistake. The ones to confirm are here too, with their place.
    pub warnings: Vec<FieldProblem>,
    /// The ones that whoever issues has to confirm.
    pub to_confirm: Vec<Warning>,
    /// One for each line of the draft, in the same order. Even if other lines have something wrong.
    pub lines: Vec<LineAmounts>,
    /// `null` while they can't be calculated, and in a note with a line that asks for more than what is left.
    pub totals: Option<Totals>,
    /// Only in an invoice-receipt: what the payments have to add up to, already without what the customer withheld. It's
    /// how much a payment with a `null` amount is, so the screen shows it. `null` while nobody can tell, and if there is
    /// nothing left to receive.
    pub to_receive: Option<Decimal>,
    /// Only in a note. `null` in an invoice, without `totals`, and while there is a problem that can change it: in the
    /// lines, in the series or in what the note corrects.
    pub invoice_after: Option<InvoiceAfter>,
}

/// What an invoice would have if the note was issued now, with what was received and with the notes that still count.
/// It's the same that anyone reads after issuing it. `fingerprint` doesn't change with what someone receives in the
/// meantime, so then this can be another.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct InvoiceAfter {
    /// The invoice less its credit notes, plus its debit notes. What was received doesn't change it.
    pub total: Decimal,
    /// Of the invoice, as `Document` will say it. The same for `to_return`. One of them is always zero.
    pub outstanding: Decimal,
    /// With what the notes before this one left to give back, and with the tax in `withheld`.
    pub to_return: Decimal,
    /// As in `Document`: the tax that the customer withheld, which whoever sold never received. The note doesn't change it.
    pub withheld: Option<Decimal>,
    /// What is still to be received in all of its debit notes. Each one is received by itself, and isn't in
    /// `outstanding`.
    pub outstanding_in_debit_notes: Decimal,
}

/// What a line shows for its amount, already rounded: the same in the check of a draft, in the document and in
/// its PDF. The screen writes it with the decimal places that come, which can change, and never adds them up.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct LineAmounts {
    /// Without VAT, and with the discount. `null` while it can't be calculated, and in a line that corrects just
    /// the VAT, because the price doesn't change.
    pub net: Option<Decimal>,
    /// Only in a line that corrects just the VAT: how much it corrects. It's never negative. The type of the
    /// note says which way it goes. If the two are `null`, the line has something wrong.
    pub corrected_vat: Option<Decimal>,
}

/// Someone has to confirm it. The codes are the same as in `FieldCode`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum Warning {
    /// The date is after today. Once issued, the series can't go back to an earlier one (Despacho
    /// n.º 8632/2014, 3.4.2).
    FutureDate,
    /// The clock of the server is behind the last document (3.4.3).
    ClockBehind,
    /// Only in an invoice or in a note that corrects just the VAT, and our choice: some line has a VAT rate that isn't the one we know for its region
    /// and dates (Código do IVA, article 18). Our list may be missing a regional budget.
    UnusualVatRate,
    /// Only when issuing a draft that came with a copy of the database that was put back: it may have been issued after
    /// the copy was made.
    FromACopy,
    /// Only in an invoice-receipt, as the next two: the sale and the payment were before the date of the document. It was
    /// due on that day (Código do IVA, article 36(1)(c)).
    PaidEarlier,
    /// Our choice: the customer owes an invoice or a debit note of the same amount. If it's that money, the sale would be
    /// invoiced twice. It looks at the last 200 documents of the customer.
    MayPayInvoice,
    /// Our choice: there is already a receipt or another invoice-receipt of this customer, that still counts, with the
    /// same amount received and a payment on the same day. It looks at the last 200 of each. Never asked of a final consumer.
    RepeatedPayment,
    /// In an invoice-receipt and in a receipt: a part was paid in cash (`NU`), and the sale is of 3000 euros or more (Lei
    /// Geral Tributária, article 63-E). The sale is the invoice with its notes, whatever was paid in another way or
    /// withheld, and that is our reading. In a receipt of several invoices, one is enough.
    LargeSaleInCash,
    /// Only when issuing a receipt, and our choice: there is already another one, that still counts, with
    /// the same document, the same amount in its line and the same date in some payment. Without payments,
    /// it's the date of the receipt. Asking again with the same identifier never gives this.
    RepeatedReceipt,
    /// Only when an invoice takes the place of one that was already credited: the customer still has what was sold.
    SaleStands,
    /// Only when an invoice takes the place of another that had notes before: it isn't the same to the cent as the
    /// credit note, which also has what those rounded. The new one has what was left in the lines.
    CentsDiffer,
    /// Only when an invoice takes the place of another that had credit notes before the last one. They still count, so it
    /// is less than the wrong one. If one of them only undid the invoice, it goes in `undone_notes` instead.
    LessThanInvoice,
    /// Only when an invoice takes the place of another, and a note in `undone_notes` says that units came back. The new one
    /// charges them again.
    UnitsNotReturned,
    /// Only when an invoice takes the place of another whose VAT was corrected after a note in `undone_notes`.
    VatCorrectedSince,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Totals {
    pub taxes: Vec<Tax>,
    /// Without VAT. Like the VAT and the amounts of each rate, it can have up to ten decimal places, and shows with two
    /// (docs/contrato.md).
    pub net: Decimal,
    pub vat: Decimal,
    /// The only one that is rounded.
    pub gross: Decimal,
    /// `false` if the amounts of the lines, as they show, don't give the total to the cent. Nothing is wrong: they
    /// are rounded one by one, and the totals only after adding up the lines of each rate. The screen says so
    /// (docs/contrato.md). What `settled` explains by itself doesn't count.
    pub lines_add_up: bool,
    /// `false` if the rates, the base and the VAT, as they show, don't give the total to the cent. Nothing is wrong
    /// here either, and the screen says so. What `settled` explains by itself doesn't count.
    pub totals_add_up: bool,
    /// Only in a credit note that takes the cents that the ones before it rounded away. The screen says it in the
    /// words of the PDF (docs/contrato.md).
    pub settled: Option<Settled>,
}

/// How many cents a credit note has more than its lines, or less if it's below zero. If all are zero, the cents
/// only go from one VAT rate to another.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Settled {
    /// Without VAT.
    pub net: Decimal,
    pub vat: Decimal,
    /// It can move without the others, because only the total is rounded.
    pub gross: Decimal,
}

/// What is charged in one region at one VAT rate.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Tax {
    pub tax_region: String,
    pub vat_category: VatCategory,
    pub vat_percent: Decimal,
    pub base: Decimal,
    pub vat: Decimal,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(deny_unknown_fields)]
pub struct IssueDraft {
    /// Of the draft that the person saw.
    pub fingerprint: String,
    /// The warnings that the person saw and accepted.
    pub confirmed: Vec<Warning>,
}

/// What is left to correct in an invoice, after the notes that still count.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Correctable {
    /// The invoice.
    pub id: Uuid,
    /// Such as `FT A/1`.
    pub document_number: String,
    pub date: Day,
    /// The series of the note has to be the same in this.
    pub cash_vat: bool,
    /// It isn't corrected any more.
    pub cancelled: bool,
    /// It doesn't take any other credit note (Despacho n.º 8632/2014, 3.3.7). A debit note still fits.
    pub credited: bool,
    /// The notes that still count. The invoice can only be cancelled after all of them (3.3.8).
    pub notes: Vec<DocumentReference>,
    /// What is left at each rate.
    pub left: Vec<Tax>,
    pub lines: Vec<CorrectableLine>,
}

/// A line of an invoice, and what is left of it. An amount that can't be worked out is `null`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct CorrectableLine {
    /// From 1.
    pub line_number: u16,
    pub description: String,
    pub unit: String,
    /// As in the invoice, like the next two.
    pub quantity: Decimal,
    pub unit_price: Decimal,
    pub discount_percent: Decimal,
    pub tax_region: String,
    /// The rate it has now, if a note already corrected it.
    pub vat_category: VatCategory,
    pub vat_percent: Decimal,
    pub exemption_code: Option<String>,
    /// The units that didn't come back.
    pub units_left: Option<Decimal>,
    /// What can still be credited, without VAT and not rounded.
    pub value_left: Option<Decimal>,
    /// What each unit that is left costs now, without VAT, with the discount. Only notes that change the price
    /// change it, and not the units that came back. If a note changed only some of them, it's the average, so
    /// the right price is always for all the units that are left. `null` if there are none.
    pub unit_price_now: Option<Decimal>,
    /// The part of `value_left` that is of units that came back for less than they cost. Nothing in
    /// `unit_price_now` says it, and `everything` takes it.
    pub left_of_returned: Option<Decimal>,
}

// Documents

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct DocumentSummary {
    pub id: Uuid,
    pub series_id: Uuid,
    /// Notes are here too, and are never shown as invoices.
    pub kind: DocumentKind,
    /// Such as `FT A/1`.
    pub document_number: String,
    pub date: Day,
    /// Seconds since 1970 (UTC). `null` if someone put something that isn't a time in the database.
    pub saved_at: Option<i64>,
    /// `null` for a final consumer.
    pub customer_id: Option<Uuid>,
    /// `null` if they only gave the NIF, and then the screen shows that one: "NIF 123 456 789".
    pub customer_name: Option<String>,
    pub customer_nif: String,
    pub net: Decimal,
    pub vat: Decimal,
    pub gross: Decimal,
    /// Whoever shows it has to say so.
    pub is_cancelled: bool,
    /// The invoice that a note corrects. `null` in an invoice.
    pub corrects: Option<DocumentReference>,
    /// Some credit note over this invoice still counts, even if it's only for part of it. Then it isn't
    /// offered as the last invoice of the customer.
    pub is_credited: bool,
    /// As in `Document`.
    pub outstanding: Option<Decimal>,
    pub to_return: Option<Decimal>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct DocumentReference {
    pub id: Uuid,
    /// Such as `FT A/1`.
    pub document_number: String,
}

/// A document as it was issued. The PDF is what goes to the customer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Document {
    /// The one of the draft it came from.
    pub id: Uuid,
    pub series_id: Uuid,
    pub kind: DocumentKind,
    /// Such as `FT A/1`.
    pub document_number: String,
    pub atcud: String,
    pub date: Day,
    /// Local time, as `YYYY-MM-DDThh:mm:ss`.
    pub system_entry_date: String,
    pub user_code: String,
    pub cash_vat: bool,
    pub training: bool,
    pub customer: DocumentCustomer,
    /// What a note corrects. `null` in an invoice.
    pub corrects: Option<DocumentCorrection>,
    /// The invoice that was wrong, in the one that was issued in its place. The PDF says it too.
    pub replaces: Option<ReplacedInvoice>,
    /// The invoice that is in the place of this one, if it still counts.
    pub replaced_by: Option<DocumentReference>,
    pub lines: Vec<DocumentLine>,
    pub totals: Totals,
    /// What is still to be received, as in `OutstandingDocument`: zero in an invoice that was paid or fully
    /// credited. `null`, like the next one, in what isn't received by itself: credit notes, and documents
    /// that were cancelled.
    pub outstanding: Option<Decimal>,
    /// What the credit notes and the receipts have above the total. The program doesn't know if it was
    /// already given back.
    pub to_return: Option<Decimal>,
    /// The tax that the customer withheld of this invoice, in the receipts that count or in the invoice-receipt itself. `null` if they withheld nothing, and never
    /// zero.
    /// Whoever sold never received it, and it's in `to_return` as if they had. So nobody gives it back without asking an
    /// accountant: how it's put right depends on what the customer did with it, and the program doesn't know that.
    /// Nothing says how much of `to_return` it is, unless all of the invoice is to return.
    /// Also `null` where `to_return` is.
    pub withheld: Option<Decimal>,
    /// What is still to be received in all the debit notes of this invoice, as in `InvoiceAfter`. Each one is received by
    /// itself, and isn't in `outstanding`. The screen never adds them up. `null` in a note, and in what was cancelled.
    pub outstanding_in_debit_notes: Option<Decimal>,
    /// How it was paid, only in an invoice-receipt (`FR`), as the next two. With what was withheld, it gives the total.
    pub payments: Vec<Payment>,
    pub withholdings: Vec<DocumentWithholding>,
    /// As in `ReceiptContent`.
    pub waives_withholding: bool,
    /// `null` if it still counts. Whoever shows a cancelled one has to say so.
    pub cancellation: Option<Cancellation>,
    /// The original already left, as a PDF or by email, so the next one won't be the original.
    pub original_printed: bool,
}

/// As [`Withholding`], but it's always of the document that has it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct DocumentWithholding {
    pub kind: WithholdingKind,
    pub description: String,
    pub amount: Decimal,
}

/// As it was printed, even if the customer changed since then.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct DocumentCustomer {
    /// `null` for a final consumer.
    pub id: Option<Uuid>,
    pub nif: String,
    /// `null` if they only gave the NIF, and then the screen shows that one: "NIF 123 456 789".
    pub name: Option<String>,
    /// `null` if it wasn't known, as in the other three.
    pub address: Option<String>,
    pub city: Option<String>,
    pub postal_code: Option<String>,
    pub country: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct DocumentCorrection {
    /// The invoice.
    pub id: Uuid,
    /// Such as `FT A/1`.
    pub document_number: String,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct DocumentLine {
    pub product_id: Uuid,
    pub product_code: String,
    pub description: String,
    pub unit: String,
    pub quantity: Decimal,
    /// Without VAT.
    pub unit_price: Decimal,
    pub discount_percent: Decimal,
    pub tax_region: String,
    pub vat_category: VatCategory,
    pub vat_percent: Decimal,
    /// Such as `M07`. `null` if there is VAT.
    pub exemption_code: Option<String>,
    /// Why there is no VAT, as it was printed.
    pub exemption_mention: Option<String>,
    pub tax_point_date: Day,
    /// The line of the invoice, from 1. `null` outside notes, as in the other two.
    pub corrects_line: Option<u16>,
    /// Whether the customer gave the units back. If not, only the price changes.
    pub units_returned: Option<bool>,
    /// Only in lines that correct just the VAT.
    pub vat_correction: Option<VatCorrection>,
    /// The same that `checkDraft` said before it was issued.
    pub amounts: LineAmounts,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Cancellation {
    /// Local time, as `YYYY-MM-DDThh:mm:ss`.
    pub system_entry_date: String,
    pub user_code: String,
    pub reason: String,
}

/// A PDF to give to the customer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct PrintedDocument {
    /// In base64.
    pub pdf: String,
    /// Only the first one that is asked for. The law wants a second copy to say that it isn't the
    /// original (Despacho n.º 8632/2014, 2.2.15). Taking every other download for a second copy is
    /// our choice (docs/duvidas-at.md, 6.12).
    pub is_original: bool,
    /// Such as `FT-A-1.pdf`, without anything about the customer.
    pub file_name: String,
}

/// A whole year, or one of its months. Nobody can leave out anything else (Portaria n.º 302/2016, annex I, 1(c)
/// and 1(i), and Despacho n.º 8632/2014, 2.6.4). A period that isn't over yet goes until today.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[cfg_attr(test, derive(Serialize, ts_rs::TS))]
#[serde(deny_unknown_fields)]
pub struct ExportSaft {
    pub year: u16,
    /// From 1 to 12, or `null` for the whole year.
    #[serde(deserialize_with = "nullable")]
    pub month: Option<u8>,
}

/// A file to save, which isn't JSON: the answer is the file itself, and its name is in
/// `Content-Disposition`. The screens get both.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ExportedFile {
    /// Such as `TESTE-SAFT-599999993-2026-11.xml`, with the NIF of the company. Without a certificate, it
    /// always starts by saying that it's only a test.
    pub file_name: String,
}

/// Why a document or a receipt is cancelled. It never comes back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(deny_unknown_fields)]
pub struct CancelDocument {
    /// Up to 50 characters, for SAF-T (Portaria n.º 302/2016, annex I, 4.1.4.3.3 and 4.4.4.9.3).
    pub reason: String,
    /// The `original_printed` that the person saw, or `true` if they say that it left: after restoring a backup, the
    /// server may not know. If someone took the original in the meantime, nothing is cancelled
    /// (`original_was_printed`): this person was never asked where it is.
    pub original_printed: bool,
    /// The person says that the original never got to the customer, or came back. It can't stay with
    /// them (AT, frequently asked question 2764). Asking the same of a receipt is our choice
    /// (docs/duvidas-at.md, 5.13). It's only asked for if `original_printed`. Otherwise it's `false`: nobody
    /// has to say that something came back if it never left.
    pub original_recovered: bool,
    /// The warnings that the person saw and accepted.
    pub confirmed: Vec<Warning>,
}

// An invoice in the place of another

/// The new invoice has the same lines, with the same date of delivery, for the right customer. Only the customer
/// changes: a wrong date or description still can't be corrected here, and the screen says so.
///
/// This way is only for when the customer kept the original, so it can't be cancelled. The AT accepts it for
/// now, until Directive (EU) 2025/516 is in place, and says no date (Ofício-Circulado n.º 25131/2026, points 65
/// and 66).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(deny_unknown_fields)]
pub struct ReplacementContent {
    /// The one that is wrong.
    pub invoice_id: Uuid,
    /// Of the new invoice. The screen suggests the one of the wrong invoice, if it's still open.
    pub series_id: Uuid,
    /// The right one.
    pub customer: CustomerChoice,
    pub note: ReplacementNote,
    /// The ones of `earlier_notes` that only undid the wrong invoice. The sale is what it was before them. The program can't
    /// know, so the screen asks about each one. The others were a return or a lower price.
    pub undone_notes: Vec<Uuid>,
}

/// The credit note for everything that is left of the wrong invoice. It always comes first (point 65). The AT only speaks
/// of one note for the whole invoice, and that several can do it between them is our reading.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum ReplacementNote {
    /// The two are issued together, or none is.
    New(ReplacementNewNote),
    /// Someone already issued it, and the sale has no invoice. Its identifier.
    Issued(Uuid),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(deny_unknown_fields)]
pub struct ReplacementNewNote {
    /// The screen chooses it, as it chooses the one of the new invoice, and never changes it.
    pub id: Uuid,
    pub series_id: Uuid,
    /// Up to 50 characters, such as "Faltava o NIF do cliente". The customer reads it.
    pub reason: String,
}

/// What would be issued now. Nothing is saved.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ReplacementCheck {
    /// Of the two documents that would be issued. It changes with the invoice, its notes, the record of the
    /// customer and the day.
    pub fingerprint: String,
    /// Of both documents. It's always today, and each line keeps its own date of delivery.
    pub date: Day,
    /// Everything that keeps them from being issued.
    pub problems: Vec<FieldProblem>,
    /// What is allowed, but may be a mistake. The ones to confirm are here too, with their place.
    pub warnings: Vec<FieldProblem>,
    /// The ones that whoever issues has to confirm.
    pub to_confirm: Vec<Warning>,
    /// The credit notes over the wrong invoice before the one that took the rest, from the first to the last. They may
    /// have been real, or may have only undone the invoice.
    pub earlier_notes: Vec<EarlierNote>,
    /// The customer of the new invoice, as it would be printed. Show this one before issuing, and not the one of the
    /// search: the record can have changed since then. If it changes after this, issuing says `replacement_changed`.
    /// `null` while nobody chose one, or if there is no such record.
    pub customer: Option<DocumentCustomer>,
    /// The customer of the credit note, which is the one of the wrong invoice, as it was printed. `null` if there is no
    /// invoice to replace.
    pub wrong_customer: Option<DocumentCustomer>,
    /// Of the new invoice, copied from the wrong one, with the units that didn't come back. Empty while they can't be
    /// worked out.
    pub lines: Vec<ReplacementLine>,
    /// Of the credit note, also when it was already issued. `null` while they can't be calculated.
    pub note: Option<Totals>,
    /// Of the new invoice. They are the ones of the note, except for `cents_differ`.
    pub invoice: Option<Totals>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ReplacementLine {
    pub description: String,
    pub unit: String,
    pub quantity: Decimal,
    /// Without VAT.
    pub unit_price: Decimal,
    pub discount_percent: Decimal,
    pub tax_region: String,
    pub vat_category: VatCategory,
    pub vat_percent: Decimal,
    pub exemption_code: Option<String>,
    /// When the goods were delivered or the service was done, as in the wrong invoice. The new one has to say it
    /// (point 66).
    pub tax_point_date: Day,
    /// As in `LineAmounts`.
    pub net: Decimal,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(deny_unknown_fields)]
pub struct IssueReplacement {
    pub content: ReplacementContent,
    /// Of what the person saw.
    pub fingerprint: String,
    /// The warnings that the person saw and accepted.
    pub confirmed: Vec<Warning>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct IssuedReplacement {
    /// Of the new invoice, the one that the screen chose.
    pub id: Uuid,
    /// To send to the customer of the wrong invoice.
    pub note: Document,
    /// To send to the right customer.
    pub invoice: Document,
}

/// What the screen shows of a note when it asks if it was real.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct EarlierNote {
    pub id: Uuid,
    /// Such as `NC A/3`.
    pub document_number: String,
    pub date: Day,
    /// The total, with VAT.
    pub gross: Decimal,
    /// What someone wrote in it. It can have personal data, so it's only for whoever can see the note.
    pub reason: String,
    /// What it says that came back. If it's in `undone_notes`, the screen asks if it really didn't.
    pub returned: Vec<ReturnedUnits>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ReturnedUnits {
    pub description: String,
    pub unit: String,
    pub quantity: Decimal,
}

/// The invoice that was wrong.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ReplacedInvoice {
    pub id: Uuid,
    /// Such as `FT A/1`.
    pub document_number: String,
    pub date: Day,
}

// Receipts

/// What someone writes in a receipt, to check it and to issue it. There are no drafts of receipts.
///
/// The server adds up what each document settles: what was received, and what the customer withheld. All the
/// documents are of the same customer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(deny_unknown_fields)]
pub struct ReceiptContent {
    pub series_id: Uuid,
    /// `null` for today, but only to check. Issuing needs the one that `ReceiptCheck` showed, because midnight can
    /// come in between, and nobody issues a receipt with a day that they didn't see.
    #[serde(deserialize_with = "nullable")]
    pub date: Option<Day>,
    pub lines: Vec<ReceiptContentLine>,
    /// They add up to what was received in the lines. Empty if it's only for what was withheld, such as when someone
    /// forgot it in the last receipt.
    pub payments: Vec<ReceiptContentPayment>,
    pub withholdings: Vec<Withholding>,
    /// The person makes use of the waiver of the Código do IRS, article 101-B(1)(a) or (b): who expects to
    /// earn little in the year, except in commissions for brokering contracts, and the reimbursement of
    /// expenses. The receipt has to say so, with the
    /// words of article 101-B(2): "Sem retenção, nos termos do n.º 1 do artigo 101.º-B do Código do IRS."
    ///
    /// It can come together with withholdings, for the rest of what was received. When the tax to withhold
    /// is below 25 euros, whatever the receipt adds up to, nobody withholds it and the receipt says nothing
    /// (101-B(1)(d)). The program doesn't work out the tax, so the screen can't know when not to ask.
    pub waives_withholding: bool,
    /// The `fingerprint` of the `ReceiptCheck` that the person saw. `null` only to check, which doesn't look at it.
    #[serde(deserialize_with = "nullable")]
    pub seen: Option<String>,
    /// The warnings that the person saw and accepted. Checking doesn't look at them.
    pub confirmed: Vec<Warning>,
}

/// What came in for an invoice or a debit note.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(deny_unknown_fields)]
pub struct ReceiptContentLine {
    pub document_id: Uuid,
    /// With the VAT, and without what the customer withheld. Zero if it's only for what was withheld. The two
    /// together are never more than what is outstanding.
    pub received: Decimal,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(deny_unknown_fields)]
pub struct ReceiptContentPayment {
    pub mechanism: PaymentMechanism,
    /// `null` for all that was received, but only to check, and only if it's the only payment. Issuing needs what
    /// `totals.received` showed.
    #[serde(deserialize_with = "nullable")]
    pub amount: Option<Decimal>,
    /// When it was paid.
    pub date: Day,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Payment {
    pub mechanism: PaymentMechanism,
    pub amount: Decimal,
    /// When it was paid.
    pub date: Day,
}

/// `PaymentMechanism` in SAF-T (Portaria n.º 302/2016, annex I, 4.4.4.10.1):
/// - `CC` credit card, `CD` debit card, `CH` bank cheque, `CI` international documentary credit;
/// - `CO` gift cheque or card, `CS` offset of balances in a current account;
/// - `DE` electronic money, such as in loyalty cards, `LC` bill of exchange;
/// - `MB` payment references for Multibanco, `NU` cash, `PR` exchange of goods;
/// - `TB` bank transfer or authorized direct debit;
/// - `TR` titles of extra-salary compensation, such as meal vouchers;
/// - `OU` others.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub enum PaymentMechanism {
    #[serde(rename = "CC")]
    CreditCard,
    #[serde(rename = "CD")]
    DebitCard,
    #[serde(rename = "CH")]
    Cheque,
    #[serde(rename = "CI")]
    DocumentaryCredit,
    #[serde(rename = "CO")]
    Gift,
    #[serde(rename = "CS")]
    Offset,
    #[serde(rename = "DE")]
    ElectronicMoney,
    #[serde(rename = "LC")]
    BillOfExchange,
    #[serde(rename = "MB")]
    Multibanco,
    #[serde(rename = "NU")]
    Cash,
    #[serde(rename = "OU")]
    Other,
    #[serde(rename = "PR")]
    Exchange,
    #[serde(rename = "TB")]
    Transfer,
    #[serde(rename = "TR")]
    ExtraSalary,
}

/// Tax that the customer kept, to hand it over to the state. One document can have several, such as when it has two
/// kinds of income.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(deny_unknown_fields)]
pub struct Withholding {
    /// One of the lines of the receipt.
    pub document_id: Uuid,
    pub kind: WithholdingKind,
    /// The law it's based on. In stamp duty, only the code of the item in its table, such as `22.2`. Up to 60
    /// characters (Portaria n.º 302/2016, annex I, 4.4.4.16.2). It can't be empty, which is our choice. The screen
    /// suggests the ones of [`WITHHOLDING_LAWS`].
    pub description: String,
    pub amount: Decimal,
}

/// `WithholdingTaxType` in SAF-T (Portaria n.º 302/2016, annex I, 4.4.4.16.1): income tax of a person
/// (`IRS`) or of a company (`IRC`), and stamp duty (`IS`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub enum WithholdingKind {
    #[serde(rename = "IRS")]
    Personal,
    #[serde(rename = "IRC")]
    Corporate,
    #[serde(rename = "IS")]
    StampDuty,
}

/// A law that a customer withholds tax by. The screen says in plain words what each `name` is, and a person can also
/// write another law.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct WithholdingLaw {
    pub name: &'static str,
    pub kind: WithholdingKind,
    /// As in [`Withholding`].
    pub description: &'static str,
    /// Only to help, over the amount without VAT (Código do IRS, article 101(4)). Nothing is worked out nor refused by
    /// it. It's the one of the mainland on 28 December 2026: Madeira and the Azores have lower ones. `None` if we
    /// don't show it.
    pub percent: Option<&'static str>,
}

/// Código do IRS, article 101, and Código do IRC, article 94.
pub const WITHHOLDING_LAWS: [WithholdingLaw; 7] = {
    use WithholdingKind::{Corporate, Personal};
    const fn law(
        name: &'static str,
        kind: WithholdingKind,
        description: &'static str,
        percent: Option<&'static str>,
    ) -> WithholdingLaw {
        WithholdingLaw {
            name,
            kind,
            description,
            percent,
        }
    }
    [
        // A profession with a name in the table of article 151, whatever the CAE is. Without the rate, because the
        // state budget for 2027 lets it depend on the income.
        law(
            "profession",
            Personal,
            "Artigo 101.º, n.º 1, alínea b), do Código do IRS",
            None,
        ),
        // Also the ones with the code 1519 of that table, which is for the others.
        law(
            "services",
            Personal,
            "Artigo 101.º, n.º 1, alínea c), do Código do IRS",
            Some("11.5"),
        ),
        // Only of whoever made it.
        law(
            "authorship",
            Personal,
            "Artigo 101.º, n.º 1, alínea a), do Código do IRS",
            Some("16.5"),
        ),
        // Point (e) is about the rents of category F. Paragraph 9 brings in the ones of a business, and doesn't say the
        // rate: it's our reading (docs/contrato.md).
        law(
            "rent",
            Personal,
            "Artigo 101.º, n.º 1, alínea e), e n.º 9, do Código do IRS",
            Some("25"),
        ),
        law(
            "company_rent",
            Corporate,
            "Artigo 94.º, n.º 1, alínea c), do Código do IRC",
            Some("25"),
        ),
        law(
            "company_authorship",
            Corporate,
            "Artigo 94.º, n.º 1, alínea a), do Código do IRC",
            Some("25"),
        ),
        // A company that belongs to the bodies of another.
        law(
            "company_board",
            Corporate,
            "Artigo 94.º, n.º 1, alínea d), do Código do IRC",
            Some("21.5"),
        ),
    ]
};

/// What would happen if the receipt was issued now. Nothing is saved.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ReceiptCheck {
    /// Of what was outstanding in each document, and of the receipts and notes that count for it. Issuing takes it
    /// in `seen`, or two people could write down the same money. It doesn't have the date nor the amounts of the request.
    pub fingerprint: String,
    /// The date the receipt would have. `null` while the one in the request isn't valid, and then
    /// `problems` says it.
    pub date: Option<Day>,
    /// Everything that keeps it from being issued.
    pub problems: Vec<FieldProblem>,
    /// What is allowed, but may be a mistake. The ones to confirm are here too, with their place.
    pub warnings: Vec<FieldProblem>,
    /// The ones that whoever issues has to confirm.
    pub to_confirm: Vec<Warning>,
    /// The ones of the request, in the same order.
    pub lines: Vec<ReceiptCheckLine>,
    /// `null` while they can't be calculated.
    pub totals: Option<ReceiptTotals>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ReceiptCheckLine {
    pub document_id: Uuid,
    /// What was received and what was withheld. `null` while it can't be calculated.
    pub settled: Option<Decimal>,
    /// What would still be outstanding after this receipt. Never below zero. `null` while it can't be calculated,
    /// also if the line has more than there is.
    pub outstanding_after: Option<Decimal>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ReceiptTotals {
    /// What was settled: the sum of the lines.
    pub total: Decimal,
    /// The sum of the payments.
    pub received: Decimal,
    /// The sum of the withholdings.
    pub withheld: Decimal,
}

/// A receipt as it was issued, outside the cash accounting scheme (`RG` in SAF-T).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Receipt {
    /// The one that the screen chose.
    pub id: Uuid,
    pub series_id: Uuid,
    /// Such as `RG A/1`.
    pub document_number: String,
    pub atcud: String,
    pub date: Day,
    /// Local time, as `YYYY-MM-DDThh:mm:ss`.
    pub system_entry_date: String,
    pub user_code: String,
    pub training: bool,
    pub customer: DocumentCustomer,
    pub lines: Vec<ReceiptLine>,
    pub payments: Vec<Payment>,
    pub withholdings: Vec<Withholding>,
    /// The receipt says that there was no withholding, as in `ReceiptContent`.
    pub waives_withholding: bool,
    pub totals: ReceiptTotals,
    /// `null` if it still counts. Whoever shows a cancelled one has to say so.
    pub cancellation: Option<Cancellation>,
    /// The original already left, as a PDF or by email, so the next one won't be the original.
    pub original_printed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ReceiptLine {
    pub document_id: Uuid,
    pub kind: DocumentKind,
    /// Such as `FT A/1`.
    pub document_number: String,
    /// Of the document that was settled.
    pub document_date: Day,
    /// With the VAT and with what was withheld.
    pub amount: Decimal,
}

/// What goes in the address to list receipts.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(deny_unknown_fields)]
pub struct ListReceipts {
    /// Only the ones of this customer.
    pub customer_id: Option<Uuid>,
    /// Only the ones that settle something of this document, such as the ones to cancel before it.
    pub document_id: Option<Uuid>,
    /// The `next` of the page before.
    pub after: Option<String>,
    /// From 1 to 200. Without it, 50.
    pub limit: Option<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ReceiptSummary {
    pub id: Uuid,
    pub series_id: Uuid,
    /// Such as `RG A/1`.
    pub document_number: String,
    pub date: Day,
    /// Seconds since 1970 (UTC). `null` if someone put something that isn't a time in the database.
    pub saved_at: Option<i64>,
    /// `null` for a final consumer.
    pub customer_id: Option<Uuid>,
    /// `null` if they only gave the NIF, and then the screen shows that one: "NIF 123 456 789".
    pub customer_name: Option<String>,
    pub customer_nif: String,
    pub totals: ReceiptTotals,
    /// With `document_id`, how much of the receipt is of that document. It can settle several. `null` without it.
    pub of_document: Option<Decimal>,
    /// Whoever shows it has to say so.
    pub is_cancelled: bool,
}

/// Which documents to list. The two are never together, because one is money to ask for and the other is
/// money to give back.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum OutstandingFilter {
    /// With something still to be received.
    Outstanding,
    /// With more in credit notes and receipts than their total.
    ToReturn,
}

/// What goes in the address to list what is outstanding.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(deny_unknown_fields)]
pub struct ListOutstanding {
    /// Only the ones of this customer. Without it, the ones of everybody, which is the only way to find
    /// the ones of final consumers.
    pub customer_id: Option<Uuid>,
    /// Without it, `outstanding`.
    pub filter: Option<OutstandingFilter>,
    /// The `next` of the page before.
    pub after: Option<String>,
    /// From 1 to 200. Without it, 50.
    pub limit: Option<u8>,
}

/// An invoice or a debit note with something to receive or to give back. Cancelled ones aren't here, and
/// cancelled notes and receipts don't count.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct OutstandingDocument {
    pub id: Uuid,
    pub kind: DocumentKind,
    /// Such as `FT A/1`.
    pub document_number: String,
    pub date: Day,
    /// `null` for a final consumer.
    pub customer_id: Option<Uuid>,
    /// `null` if they only gave the NIF, and then the screen shows that one: "NIF 123 456 789".
    pub customer_name: Option<String>,
    pub customer_nif: String,
    /// The invoice, in a debit note. It may not be in this list: it can be paid, or have something to return.
    pub corrects: Option<DocumentReference>,
    /// It's in the cash accounting scheme, whose receipts aren't supported yet.
    pub cash_vat: bool,
    /// With VAT, as in the others.
    pub total: Decimal,
    /// What the credit notes took from it.
    pub credited: Decimal,
    /// What the receipts settled: what was received, and what was withheld.
    pub settled: Decimal,
    /// What a receipt can still have. Never below zero.
    pub outstanding: Decimal,
    /// What the credit notes and the receipts have above the total. An invoice that was paid can have a
    /// credit note afterwards. The program doesn't keep what was given back, so the customer may already
    /// have it, and the screen says so.
    pub to_return: Decimal,
}
