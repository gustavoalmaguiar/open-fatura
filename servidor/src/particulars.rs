// SPDX-License-Identifier: AGPL-3.0-or-later
//! What some companies and some trades have to say in what they write (Código das Sociedades Comerciais, article 171, and
//! the laws of each trade, in docs/contrato.md). No document has it yet: the ones for training have who makes the program.

use crate::access::{Access, AccessError, Session, all_right, begin_to_change};
use crate::letters::is_hidden;
use crate::problem::{FieldProblem, ProblemCode, check_letters, decimal, text_in};
use open_fatura_motor::{Decimal, saft::is_company_id};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::postgres::PgRow;
use sqlx::types::Json;
use sqlx::{Row, types::JsonValue};
use uuid::Uuid;

/// The types of company of article 1(2) of the same law, and who else the program can be for.
pub const COMPANY_KINDS: [&str; 10] = [
    "sole_trader",
    "limited_by_quotas",
    "limited_by_shares",
    "general_partnership",
    "limited_partnership",
    "partnership_by_shares",
    "individual_establishment",
    "cooperative",
    "foreign_branch",
    "other_entity",
];

/// The ones that say how their equity is (article 171(2)).
const WITH_EQUITY: [&str; 3] = [
    "limited_by_quotas",
    "limited_by_shares",
    "partnership_by_shares",
];

/// It also has a capital, but article 171 doesn't name it, so it only says how much if it wants.
const COOPERATIVE: &str = "cooperative";

/// Article 171 doesn't reach them.
const NO_COMPANY: [&str; 2] = ["sole_trader", "other_entity"];

const BRANCH: &str = "foreign_branch";

/// What each producer puts in the market. There is a register for each one (Decreto-Lei n.º 152-D/2017, article 19(6), and
/// Decreto-Lei n.º 78/2021, article 8-A). The tables take any, so another one is only added here and in the contract.
pub(crate) const PRODUCER_OF: [&str; 13] = [
    "packaging",
    "electrical_equipment",
    "batteries",
    "tyres",
    "oils",
    "vehicles",
    "fishing_gear",
    "tobacco",
    "plastic_cups",
    "wet_wipes",
    "balloons",
    "furniture",
    "self_care",
];

/// Its papers also have its name (Decreto-Lei n.º 128/2014, article 17(2)).
pub(crate) const LOCAL_LODGING: &str = "local_lodging";

/// The ones that only have a number.
pub(crate) const ACTIVITIES: [&str; 6] = [
    "private_security",
    "construction",
    "real_estate",
    "travel_agency",
    "freight_forwarder",
    "tourist_activities",
];

/// There are 21 different ones, and each lodging has its own.
const MOST_REGISTRATIONS: usize = 50;

/// What isn't for this kind of company is `None`, and so is what nobody answered yet.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Particulars {
    /// Such as `limited_by_quotas`.
    pub kind: Option<String>,
    /// The office where it's registered. The number there is the NIF.
    pub registry: Option<String>,
    pub capital: Option<String>,
    /// How much of the capital was paid, if it isn't all of it.
    pub paid_in: Option<String>,
    pub equity: Option<Equity>,
    pub in_liquidation: bool,
    /// Only of a branch.
    pub origin: Option<Origin>,
    /// Empty if there are none, and `None` while nobody says so.
    pub registrations: Option<Vec<Registration>>,
}

/// The company of a branch, in its country (article 171(3)).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Origin {
    /// Such as `S.L.`
    pub kind: String,
    /// The address of its head office.
    pub seat: String,
    pub registry: String,
    pub number: String,
}

/// The equity of the last balance, against half of the capital.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Equity {
    AboveHalf,
    /// How much it is.
    HalfOrLess(String),
}

/// A number that the law wants to see next to who does some trade. The names are the ones in the database.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Registration {
    /// Such as `construction`.
    pub activity: String,
    /// What a `producer` produces, the name of a `local_lodging`, or the one of an `other`.
    pub of: Option<String>,
    pub number: String,
}

impl Particulars {
    fn is_one_of(&self, kinds: &[&str]) -> bool {
        self.kind.as_deref().is_some_and(|it| kinds.contains(&it))
    }

    /// Everything that is wrong, with the names of the fields. `kept` is what the company has now.
    fn check(&self, kept: &[Registration]) -> Vec<FieldProblem> {
        let mut problems = Vec::new();
        if !self.is_one_of(&COMPANY_KINDS) {
            let code = match self.kind {
                Some(_) => ProblemCode::Invalid,
                None => ProblemCode::Required,
            };
            problems.push(FieldProblem::new(code, "kind"));
            return problems;
        }
        if let Some(registry) = &self.registry {
            check_text(&mut problems, "registry", registry, 40);
            // The NIF of the company comes after it in SAF-T, and has 9 digits.
            let is_right = is_company_id(&format!("{registry} 599999993"));
            if !is_right && problems.is_empty() {
                let code = ProblemCode::InvalidCharacters;
                problems.push(FieldProblem::new(code, "registry"));
            }
        }
        self.check_capital(&mut problems);
        if self.in_liquidation && self.is_one_of(&NO_COMPANY) {
            problems.push(other_kind("in_liquidation"));
        }
        if let Some(origin) = &self.origin {
            if self.is_one_of(&[BRANCH]) {
                check_text(&mut problems, "origin.kind", &origin.kind, 40);
                check_text(&mut problems, "origin.seat", &origin.seat, 200);
                check_text(&mut problems, "origin.registry", &origin.registry, 40);
                check_text(&mut problems, "origin.number", &origin.number, 30);
            } else {
                problems.push(other_kind("origin"));
            }
        }
        check_registrations(
            &mut problems,
            self.registrations.as_deref().unwrap_or_default(),
            kept,
        );
        problems
    }

    fn check_capital(&self, problems: &mut Vec<FieldProblem>) {
        let amounts = [
            ("capital", self.capital.as_deref()),
            ("paid_in", self.paid_in.as_deref()),
            ("equity", self.equity.as_ref().map(Equity::amount)),
        ];
        let given = amounts
            .into_iter()
            .filter_map(|(field, it)| Some((field, it?)));
        let fields: &[&str] = match self.is_one_of(&[COOPERATIVE]) {
            true => &["capital", "paid_in"],
            false if self.is_one_of(&WITH_EQUITY) => &["capital", "paid_in", "equity"],
            false => &[],
        };
        let (given, others): (Vec<_>, Vec<_>) =
            given.partition(|(field, _)| fields.contains(field));
        problems.extend(others.into_iter().map(|(field, _)| other_kind(field)));
        let [mut capital, mut paid_in, mut equity] = [None; 3];
        for (field, text) in given {
            let place = match field {
                "capital" => &mut capital,
                "paid_in" => &mut paid_in,
                // There is no amount to look at.
                _ if self.equity == Some(Equity::AboveHalf) => continue,
                _ => &mut equity,
            };
            match cents(text) {
                Ok(amount) if amount < Decimal::ZERO && field != "equity" => {
                    problems.push(FieldProblem::new(ProblemCode::Negative, field));
                }
                Ok(amount) if amount.is_zero() && field == "capital" => {
                    problems.push(FieldProblem::new(ProblemCode::Zero, field));
                }
                Ok(amount) => *place = Some(amount),
                Err(code) => problems.push(FieldProblem::new(code, field)),
            }
        }
        if self.capital.is_none() && (paid_in.is_some() || equity.is_some()) {
            problems.push(FieldProblem::new(ProblemCode::Required, "capital"));
        }
        let Some(capital) = capital else { return };
        if paid_in.is_some_and(|it| it > capital) {
            problems.push(FieldProblem::new(ProblemCode::MoreThanCapital, "paid_in"));
        }
        if equity.is_some_and(|it| it > capital / Decimal::TWO) {
            problems.push(FieldProblem::new(
                ProblemCode::MoreThanHalfCapital,
                "equity",
            ));
        }
    }

    /// As `change_particulars` takes them.
    fn to_json(&self) -> JsonValue {
        // All of the capital is what it says without this.
        let amount = |it: &Option<String>| it.as_deref().and_then(|it| cents(it).ok());
        let is_all = amount(&self.paid_in) == amount(&self.capital);
        let paid_in = self.paid_in.as_ref().filter(|_| !is_all);
        let (has_low_equity, equity) = match &self.equity {
            None => (None, None),
            Some(Equity::AboveHalf) => (Some(false), None),
            Some(Equity::HalfOrLess(amount)) => (Some(true), Some(amount)),
        };
        let origin = self.origin.as_ref();
        json!({
            "kind": self.kind,
            "registry": self.registry,
            "capital": self.capital,
            "paid_in": paid_in,
            "has_low_equity": has_low_equity,
            "equity": equity,
            "in_liquidation": self.in_liquidation,
            "origin_kind": origin.map(|it| &it.kind),
            "origin_seat": origin.map(|it| &it.seat),
            "origin_registry": origin.map(|it| &it.registry),
            "origin_number": origin.map(|it| &it.number),
            "registrations": self.registrations,
        })
    }

    /// From the columns of `companies`, with the amounts as text.
    pub(crate) fn of_row(row: &PgRow) -> Result<Self, sqlx::Error> {
        let has_low_equity: Option<bool> = row.try_get("has_low_equity")?;
        let equity: Option<String> = row.try_get("equity")?;
        // The tables have all of it or nothing.
        let origin = match row.try_get("origin_kind")? {
            Some(kind) => Some(Origin {
                kind,
                seat: row.try_get("origin_seat")?,
                registry: row.try_get("origin_registry")?,
                number: row.try_get("origin_number")?,
            }),
            None => None,
        };
        let registrations: Option<Json<Vec<Registration>>> = row.try_get("registrations")?;
        Ok(Self {
            kind: row.try_get("company_kind")?,
            registry: row.try_get("registry")?,
            capital: row.try_get("capital")?,
            paid_in: row.try_get("paid_in")?,
            equity: has_low_equity.map(|is_low| match equity.filter(|_| is_low) {
                Some(amount) => Equity::HalfOrLess(amount),
                None => Equity::AboveHalf,
            }),
            in_liquidation: row.try_get("in_liquidation")?,
            origin,
            registrations: registrations.map(|Json(all)| all),
        })
    }
}

/// Whether a name looks like the one of a company, for someone who says that they work in their own.
pub fn is_odd_kind(kind: &str, name: &str) -> bool {
    let name = name.to_lowercase();
    let words = name.split(|it: char| !it.is_alphanumeric());
    let words: Vec<_> = words.filter(|it| !it.is_empty()).collect();
    let is_limited = |it: &&str| ["lda", "limitada", "unipessoal"].contains(it);
    let is_by_shares = words.ends_with(&["sa"]) || words.ends_with(&["s", "a"]);
    kind == "sole_trader" && (words.iter().any(is_limited) || is_by_shares)
}

impl Registration {
    fn is_known(&self) -> bool {
        match (&*self.activity, self.of.as_deref()) {
            ("producer", Some(of)) => PRODUCER_OF.contains(&of),
            ("other" | LOCAL_LODGING, Some(_)) => true,
            (activity, None) => ACTIVITIES.contains(&activity),
            _ => false,
        }
    }
}

impl Equity {
    fn amount(&self) -> &str {
        match self {
            Self::AboveHalf => "",
            Self::HalfOrLess(amount) => amount,
        }
    }
}

fn other_kind(field: &'static str) -> FieldProblem {
    FieldProblem::new(ProblemCode::NotOfThisKind, field)
}

/// It goes in the middle of a line one day, so the PDF has to be able to write it, and nothing can be hidden there: it
/// would be another number, and nobody could tell.
pub(crate) fn check_text(
    problems: &mut Vec<FieldProblem>,
    field: &'static str,
    text: &str,
    longest: usize,
) {
    problems.extend(text_in(field, text, 1, longest));
    check_letters(problems, field, text);
    if text.contains(is_hidden) && !problems.iter().any(|it| it.field == Some(field)) {
        problems.push(FieldProblem::new(ProblemCode::InvalidCharacters, field));
    }
}

/// With up to 13 digits before the cents, as in the tables.
fn cents(text: &str) -> Result<Decimal, ProblemCode> {
    let amount = decimal(text)?.normalize();
    match amount.scale() <= 2 && amount.abs() < Decimal::from(10_000_000_000_000_i64) {
        true => Ok(amount),
        false => Err(ProblemCode::NotAnAmount),
    }
}

/// A newer version of the program can have saved one that this one doesn't know. It stays as it is: whoever looks at it
/// here can't say what it is, so nobody changes it or takes it out.
fn check_registrations(
    problems: &mut Vec<FieldProblem>,
    all: &[Registration],
    kept: &[Registration],
) {
    let mut unknown = kept.iter().filter(|it| !it.is_known());
    if unknown.any(|it| !all.contains(it)) {
        let code = ProblemCode::UnknownRegistration;
        problems.push(FieldProblem::new(code, "registrations"));
    }
    if all.len() > MOST_REGISTRATIONS {
        let code = ProblemCode::TooManyRegistrations;
        problems.push(FieldProblem::new(code, "registrations"));
        return;
    }
    for (place, (line, it)) in (1..).zip(all).enumerate() {
        let mut found = Vec::new();
        let activity = "registrations.activity";
        match (&*it.activity, it.of.as_deref()) {
            ("other", Some(name)) => check_text(&mut found, activity, name, 40),
            (LOCAL_LODGING, Some(name)) => check_text(&mut found, activity, name, 100),
            _ if it.is_known() || kept.contains(it) => {}
            _ => found.push(FieldProblem::new(ProblemCode::Invalid, activity)),
        }
        check_text(&mut found, "registrations.number", &it.number, 20);
        if all[..place].contains(it) {
            let code = ProblemCode::RepeatedRegistration;
            found.push(FieldProblem::new(code, "registrations.number"));
        }
        problems.extend(found.into_iter().map(|it| it.in_line(line)));
    }
}

impl Access {
    /// Changes what the company says of itself, and gives the new revision, as in [`Self::change_company`]. The documents
    /// that were already issued stay as they are.
    ///
    /// The answer about the equity is of a balance, and there is another one each year. `confirms_equity` says that someone
    /// was asked again, and gave the same answer.
    pub async fn change_particulars(
        &self,
        company: Uuid,
        session: &Session,
        revision: i64,
        particulars: &Particulars,
        confirms_equity: bool,
    ) -> Result<i64, AccessError> {
        let mut tx = begin_to_change(&self.pool, company, session).await?;
        // If someone else changes it after this, the revision isn't the same any more, and nothing is saved.
        let (now, kept): (i64, Option<Json<Vec<Registration>>>) = sqlx::query_as(
            "select revision, registrations from companies where id = current_company()",
        )
        .fetch_one(&mut *tx)
        .await?;
        let kept = kept.map(|Json(kept)| kept).unwrap_or_default();
        let problems = particulars.check(&kept);
        // Another version can have added one or taken it out, and whoever has an old screen has to read it again first.
        let sent = particulars.registrations.iter().flatten();
        let has_unknown = kept.iter().chain(sent).any(|it| !it.is_known());
        if now != revision && has_unknown && !problems.is_empty() {
            return Err(AccessError::Changed);
        }
        all_right(problems)?;
        let revision = sqlx::query_scalar("select change_particulars($1, $2, $3)")
            .bind(revision)
            .bind(particulars.to_json())
            .bind(confirms_equity)
            .fetch_one(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(revision)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_name_of_a_company_is_odd_for_someone_alone() {
        for name in [
            "Exemplo, Lda.",
            "Exemplo,Lda.",
            "Exemplo LDA",
            "Exemplo, Lda. ",
            "Exemplo, Limitada",
            "Exemplo, S.A.",
            "Exemplo, S. A.",
            "Exemplo SA",
            "Exemplo Unipessoal",
            "Exemplo, Unipessoal, Lda",
        ] {
            assert!(is_odd_kind("sole_trader", name), "{name}");
            assert!(!is_odd_kind("limited_by_quotas", name), "{name}");
        }
        for name in ["Ana de S\u{e1}", "Rita Alda", "SA Exemplo", "Rita S.", ""] {
            assert!(!is_odd_kind("sole_trader", name), "{name}");
        }
    }
}
