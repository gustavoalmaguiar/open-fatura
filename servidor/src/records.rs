// SPDX-License-Identifier: AGPL-3.0-or-later
//! The records of customers and products. The first document locks part of each one (Despacho n.º
//! 8632/2014, 3.3.3 to 3.3.5), and the database is what keeps it.

use crate::access::Session;
use crate::draft::{DraftCustomer, DraftProduct};
use crate::issue::{FINAL_CONSUMER_NIF, IssueError, Issuer};
use crate::letters::{has_unseen, missing_letters};
use crate::problem::{FieldProblem, ProblemCode, check_letters, text_in, text_problem};
use crate::saft::is_generated;
use crate::writing::{begin_to_write, finish_writing};
use open_fatura_motor::{TaxRegion, is_likely_nif};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};
use sqlx::postgres::PgConnection;
use sqlx::types::Json;
use std::{error, fmt};
use uuid::Uuid;

/// What SAF-T has when an address isn't known.
const UNKNOWN: &str = "Desconhecido";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CustomerContent {
    /// Up to 30 characters. No other customer of the company has it. `None` to let the server choose,
    /// or to leave it as it is. A saved customer always has one.
    #[serde(default)]
    pub code: Option<String>,
    /// Without the country. `None` if it isn't known.
    #[serde(default)]
    pub nif: Option<String>,
    pub name: String,
    /// `None` if it isn't known, as in the other three. Documents have `Desconhecido`.
    #[serde(default)]
    pub address: Option<String>,
    #[serde(default)]
    pub city: Option<String>,
    #[serde(default)]
    pub postal_code: Option<String>,
    /// Two letters, such as `PT`.
    #[serde(default)]
    pub country: Option<String>,
    /// Whether the customer is a taxable person for VAT. `Some(None)` if nobody knows, which is `null`
    /// in JSON. `None` to leave it as it is, for whoever doesn't have the field. It only changes the
    /// warnings.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub is_taxable_person: Option<Option<bool>>,
}

/// Tells `null` from a field that isn't there.
fn present<'de, D: Deserializer<'de>>(value: D) -> Result<Option<Option<bool>>, D::Error> {
    Option::deserialize(value).map(Some)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProductContent {
    /// Up to 60 characters. No other product of the company has it. `None` to let the server choose, or
    /// to leave it as it is. A saved product always has one.
    #[serde(default)]
    pub code: Option<String>,
    /// The type in SAF-T: `P` for goods, `S` for services, `O` for others, `E` for excise duties and
    /// `I` for other taxes and charges.
    pub kind: String,
    pub description: String,
    pub unit: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedCustomer {
    pub id: Uuid,
    /// It goes up each time that someone changes something. Not when a document locks the record.
    pub revision: i64,
    /// Whether part of it is already locked.
    pub has_documents: bool,
    pub content: CustomerContent,
    /// What may be a mistake. After the first document it can be too late to correct it.
    #[serde(default, skip_deserializing)]
    pub warnings: Vec<FieldProblem>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedProduct {
    pub id: Uuid,
    /// As in a customer.
    pub revision: i64,
    /// Whether part of it is already locked.
    pub has_documents: bool,
    pub content: ProductContent,
}

/// Why a customer or a product wasn't saved.
#[derive(Debug)]
pub enum RecordError<T> {
    /// Everything that no document could have. If the database is what refuses it, only the first
    /// thing.
    Invalid(Vec<FieldProblem>),
    /// Someone else saved it in the meantime, or created another one with the same identifier. This is how it
    /// is now.
    Changed(Box<T>),
    /// [`IssueError::NotFound`] if there is nothing to change.
    Other(IssueError),
}

impl<T> fmt::Display for RecordError<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Invalid(_) => f.write_str("the record has values that can't be saved"),
            Self::Changed(_) => f.write_str("someone else saved the record in the meantime"),
            Self::Other(error) => error.fmt(f),
        }
    }
}

impl<T: fmt::Debug> error::Error for RecordError<T> {}

impl<T> From<IssueError> for RecordError<T> {
    fn from(error: IssueError) -> Self {
        Self::Other(error)
    }
}

impl<T> From<sqlx::Error> for RecordError<T> {
    fn from(error: sqlx::Error) -> Self {
        let constraint = error.as_database_error().and_then(|it| it.constraint());
        let (code, field) = match constraint {
            Some("customers_company_id_code_key" | "products_company_id_code_key") => {
                (ProblemCode::Taken, "code")
            }
            Some("customer_keeps_code" | "product_keeps_code") => {
                (ProblemCode::HasDocuments, "code")
            }
            // The table takes fewer letters than a PDF can write.
            Some("customers_nif_letters" | "customers_nif_check") => {
                (ProblemCode::InvalidCharacters, "nif")
            }
            Some("customer_keeps_nif") => (ProblemCode::HasDocuments, "nif"),
            Some("customer_keeps_name") => (ProblemCode::HasDocuments, "name"),
            Some("product_keeps_description") => (ProblemCode::HasDocuments, "description"),
            _ => return Self::Other(error.into()),
        };
        Self::Invalid(vec![FieldProblem::new(code, field)])
    }
}

/// How many codes the server tries for a new record. One only fails if someone wrote it by hand at the
/// same time.
const CODES_TO_TRY: usize = 10;

/// What customers and products have in common.
trait Record: DeserializeOwned + Send + Unpin + 'static {
    type Content: Clone + PartialEq + Serialize + Sync;
    /// As in the table `given_codes`.
    const NAME: &'static str;
    /// They take the identifier and the content.
    const INSERT: &'static str;
    const UPDATE: &'static str;
    /// They take the identifier.
    const LOCK: &'static str;
    const READ: &'static str;

    fn revision(&self) -> i64;

    fn content(&self) -> &Self::Content;

    fn code(content: &mut Self::Content) -> &mut Option<String>;

    /// Fills in what nobody wrote with what is saved.
    fn complete(content: &mut Self::Content, saved: &Self::Content);

    /// Whether a document already locked a field, and the new content leaves it as it is.
    fn keeps(&self, content: &Self::Content, field: &str) -> bool;

    async fn read(tx: &mut PgConnection, id: Uuid) -> Result<Option<Self>, sqlx::Error> {
        let record: Option<Json<Self>> = sqlx::query_scalar(Self::READ)
            .bind(id)
            .fetch_optional(tx)
            .await?;
        Ok(record.map(|Json(record)| record))
    }
}

impl Record for SavedCustomer {
    type Content = CustomerContent;
    const NAME: &'static str = "customer";
    const INSERT: &'static str = "
        insert into customers (company_id, id, code, nif, name, address, city, postal_code, country,
                is_taxable_person)
            select current_company(), $1, c.code, c.nif, c.name, coalesce(c.address, 'Desconhecido'),
                coalesce(c.city, 'Desconhecido'), coalesce(c.postal_code, 'Desconhecido'),
                coalesce(c.country, 'Desconhecido'), c.is_taxable_person
            from jsonb_to_record($2) as c(
                code text, nif text, name text, address text, city text, postal_code text,
                country text, is_taxable_person boolean
            )
            on conflict do nothing";
    const UPDATE: &'static str = "
        update customers set code = coalesce(c.code, customers.code), nif = c.nif, name = c.name,
                address = coalesce(c.address, 'Desconhecido'),
                city = coalesce(c.city, 'Desconhecido'),
                postal_code = coalesce(c.postal_code, 'Desconhecido'),
                country = coalesce(c.country, 'Desconhecido'),
                is_taxable_person = case when $2 ? 'is_taxable_person'
                    then c.is_taxable_person else customers.is_taxable_person end
            from jsonb_to_record($2) as c(
                code text, nif text, name text, address text, city text, postal_code text,
                country text, is_taxable_person boolean
            )
            where company_id = current_company() and id = $1";
    const LOCK: &'static str = "
        select from customers where company_id = current_company() and id = $1 for no key update";
    const READ: &'static str = "
        select jsonb_build_object('id', id, 'revision', revision, 'has_documents', has_documents,
                'content', jsonb_build_object('code', code, 'nif', nif, 'name', name,
                    'address', nullif(address, 'Desconhecido'),
                    'city', nullif(city, 'Desconhecido'),
                    'postal_code', nullif(postal_code, 'Desconhecido'),
                    'country', nullif(country, 'Desconhecido'),
                    'is_taxable_person', is_taxable_person))
            from customers where company_id = current_company() and id = $1";

    fn revision(&self) -> i64 {
        self.revision
    }

    fn content(&self) -> &CustomerContent {
        &self.content
    }

    fn code(content: &mut CustomerContent) -> &mut Option<String> {
        &mut content.code
    }

    fn complete(content: &mut CustomerContent, saved: &CustomerContent) {
        content.code = content.code.take().or(saved.code.clone());
        content.is_taxable_person = content.is_taxable_person.or(saved.is_taxable_person);
    }

    /// The same as in `check_customer_change`, in the database, which also refuses to take a NIF away.
    fn keeps(&self, content: &CustomerContent, field: &str) -> bool {
        let saved = &self.content;
        let has_nif =
            |it: &CustomerContent| !matches!(it.nif.as_deref(), None | Some(FINAL_CONSUMER_NIF));
        self.has_documents
            && match field {
                "code" => content.code.is_none() || content.code == saved.code,
                "nif" => has_nif(saved) && content.nif == saved.nif,
                "name" => !has_nif(content) && content.name == saved.name,
                _ => false,
            }
    }
}

impl Record for SavedProduct {
    type Content = ProductContent;
    const NAME: &'static str = "product";
    const INSERT: &'static str = "
        insert into products (company_id, id, code, kind, description, unit)
            select current_company(), $1, p.code, p.kind, p.description, p.unit
            from jsonb_to_record($2) as p(code text, kind text, description text, unit text)
            on conflict do nothing";
    const UPDATE: &'static str = "
        update products set code = coalesce(p.code, products.code), kind = p.kind,
                description = p.description, unit = p.unit
            from jsonb_to_record($2) as p(code text, kind text, description text, unit text)
            where company_id = current_company() and id = $1";
    const LOCK: &'static str = "
        select from products where company_id = current_company() and id = $1 for no key update";
    const READ: &'static str = "
        select jsonb_build_object('id', id, 'revision', revision, 'has_documents', has_documents,
                'content', jsonb_build_object('code', code, 'kind', kind, 'description', description,
                    'unit', unit))
            from products where company_id = current_company() and id = $1";

    fn revision(&self) -> i64 {
        self.revision
    }

    fn content(&self) -> &ProductContent {
        &self.content
    }

    fn code(content: &mut ProductContent) -> &mut Option<String> {
        &mut content.code
    }

    fn complete(content: &mut ProductContent, saved: &ProductContent) {
        content.code = content.code.take().or(saved.code.clone());
    }

    /// The same as in `check_product_change`, in the database.
    fn keeps(&self, content: &ProductContent, field: &str) -> bool {
        let saved = &self.content;
        self.has_documents
            && match field {
                "code" => content.code.is_none() || content.code == saved.code,
                "description" => content.description == saved.description,
                _ => false,
            }
    }
}

/// Everything in a customer that a document couldn't have (Portaria n.º 302/2016, annex I, 2.2). The
/// names of the fields start with `customer.`, as in a draft.
pub(crate) fn customer_problems(customer: &DraftCustomer) -> Vec<FieldProblem> {
    let code = customer.code.as_str();
    // SAF-T has other customers with these.
    let is_reserved = code.eq_ignore_ascii_case("consumidor final") || is_generated(code);
    let nif = customer.nif.as_deref().and_then(|nif| match nif {
        "" => Some(ProblemCode::Invalid),
        // The QR code separates its fields with `*`. With something that nobody sees, two of these could
        // look the same on paper.
        _ if has_unseen(nif) || nif.contains(|it: char| it.is_control() || it == '*') => {
            Some(ProblemCode::InvalidCharacters)
        }
        _ => text_problem(nif, 1, 30),
    });
    let missing = missing_letters(customer.nif.as_deref());
    let nif = nif.map(|code| FieldProblem::new(code, "customer.nif"));
    let nif = nif.or((!missing.is_empty()).then(|| FieldProblem {
        value: Some(missing),
        ..FieldProblem::new(ProblemCode::CannotPrint, "customer.nif")
    }));
    let country = customer.country.as_str();
    let is_country = country.len() == 2 && TaxRegion::from_code(country).is_some();
    let country = text_problem(country, 1, 12)
        .or((!is_country && country != UNKNOWN).then_some(ProblemCode::Invalid));
    let reserved = FieldProblem::new(ProblemCode::Reserved, "customer.code");
    let problems = [
        text_in("customer.code", code, 1, 30).or(is_reserved.then_some(reserved)),
        nif,
        text_in("customer.name", &customer.name, 1, 100),
        text_in("customer.address", &customer.address, 1, 210),
        text_in("customer.city", &customer.city, 1, 50),
        text_in("customer.postal_code", &customer.postal_code, 1, 20),
        country.map(|code| FieldProblem::new(code, "customer.country")),
    ];
    let mut problems: Vec<_> = problems.into_iter().flatten().collect();
    for (field, text) in [
        ("customer.name", &customer.name),
        ("customer.address", &customer.address),
        ("customer.city", &customer.city),
        ("customer.postal_code", &customer.postal_code),
    ] {
        check_letters(&mut problems, field, text);
    }
    problems
}

/// What may be a mistake in a customer. The names of the fields are as in [`customer_problems`].
///
/// An invoice to a taxable person has their name, address and NIF (Código do IVA, article 36(5)(a)).
/// That includes whoever works for themselves. The NIF of anyone else only goes in if they ask for it
/// (article 36(16)). The record says which one it is, if someone knows, so none of this is refused.
pub(crate) fn customer_warnings(customer: &DraftCustomer) -> Vec<FieldProblem> {
    let mut warnings = Vec::new();
    let may_need_it = customer.is_taxable_person != Some(false);
    match customer.nif.as_deref() {
        None | Some(FINAL_CONSUMER_NIF) if !may_need_it => {}
        None | Some(FINAL_CONSUMER_NIF) => warnings.push(FieldProblem::new(
            ProblemCode::CustomerWithoutNif,
            "customer.nif",
        )),
        // The sum isn't in any official text that we found (docs/duvidas-at.md, 6.13).
        Some(nif) if customer.country == "PT" && !is_likely_nif(nif) => warnings.push(
            FieldProblem::new(ProblemCode::NifCheckDigit, "customer.nif"),
        ),
        Some(_) => {}
    }
    let address = [
        &customer.address,
        &customer.city,
        &customer.postal_code,
        &customer.country,
    ];
    if may_need_it && address.iter().any(|it| it.eq_ignore_ascii_case(UNKNOWN)) {
        warnings.push(FieldProblem::new(
            ProblemCode::CustomerWithoutAddress,
            "customer.address",
        ));
    }
    warnings
}

/// Everything in a product that a document couldn't have (Portaria n.º 302/2016, annex I, 2.4 and
/// 4.1.4.19.6). The names of the fields start with `product.`, as in a draft.
pub(crate) fn product_problems(product: &DraftProduct) -> Vec<FieldProblem> {
    let is_kind = matches!(product.kind.as_str(), "P" | "S" | "O" | "E" | "I");
    let kind = FieldProblem::new(ProblemCode::Invalid, "product.kind");
    [
        text_in("product.code", &product.code, 1, 60),
        (!is_kind).then_some(kind),
        text_in("product.description", &product.description, 2, 200),
        text_in("product.unit", &product.unit, 1, 20),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// The same problems, with the names that the fields have in the record itself.
fn in_record(mut problems: Vec<FieldProblem>) -> Vec<FieldProblem> {
    for problem in &mut problems {
        let field = problem.field.and_then(|field| field.split_once('.'));
        problem.field = field.map(|(_, field)| field);
    }
    problems
}

impl CustomerContent {
    /// The same content as the database gives it back.
    fn as_saved(&self) -> Self {
        let known = |value: &Option<String>| value.clone().filter(|it| it != UNKNOWN);
        Self {
            address: known(&self.address),
            city: known(&self.city),
            postal_code: known(&self.postal_code),
            country: known(&self.country),
            ..self.clone()
        }
    }

    fn in_draft(&self, id: Uuid) -> DraftCustomer {
        let or_unknown = |value: &Option<String>| value.clone().unwrap_or(UNKNOWN.to_string());
        DraftCustomer {
            id,
            // Whatever the server chooses is right.
            code: self.code.clone().unwrap_or("1".to_string()),
            nif: self.nif.clone(),
            name: self.name.clone(),
            address: or_unknown(&self.address),
            city: or_unknown(&self.city),
            postal_code: or_unknown(&self.postal_code),
            country: or_unknown(&self.country),
            is_taxable_person: self.is_taxable_person.flatten(),
            has_documents: false,
        }
    }
}

impl Issuer {
    /// Creates a customer. Asking twice for the same one gives the one that exists.
    pub async fn create_customer(
        &self,
        company: Uuid,
        session: &Session,
        id: Uuid,
        content: &CustomerContent,
    ) -> Result<SavedCustomer, RecordError<SavedCustomer>> {
        self.save_customer(company, session, id, None, content)
            .await
    }

    /// Changes a customer, if it's still the one that someone read. If not, it gives the one that is there now.
    /// Asking twice for the same change is a success, so whoever doesn't get an answer can ask again.
    pub async fn change_customer(
        &self,
        company: Uuid,
        session: &Session,
        id: Uuid,
        revision: i64,
        content: &CustomerContent,
    ) -> Result<SavedCustomer, RecordError<SavedCustomer>> {
        self.save_customer(company, session, id, Some(revision), content)
            .await
    }

    async fn save_customer(
        &self,
        company: Uuid,
        session: &Session,
        id: Uuid,
        revision: Option<i64>,
        content: &CustomerContent,
    ) -> Result<SavedCustomer, RecordError<SavedCustomer>> {
        let content = content.as_saved();
        let problems = customer_problems(&content.in_draft(id));
        let result = self
            .save_record::<SavedCustomer>(company, session, id, revision, &content, problems)
            .await;
        let warn = |saved: &mut SavedCustomer| {
            saved.warnings = in_record(customer_warnings(&saved.content.in_draft(id)));
        };
        match result {
            Ok(mut saved) => {
                warn(&mut saved);
                Ok(saved)
            }
            Err(RecordError::Changed(mut saved)) => {
                warn(&mut saved);
                Err(RecordError::Changed(saved))
            }
            Err(error) => Err(error),
        }
    }

    /// Creates a product. Asking twice for the same one gives the one that exists.
    pub async fn create_product(
        &self,
        company: Uuid,
        session: &Session,
        id: Uuid,
        content: &ProductContent,
    ) -> Result<SavedProduct, RecordError<SavedProduct>> {
        self.save_product(company, session, id, None, content).await
    }

    /// Changes a product, as in [`Self::change_customer`].
    pub async fn change_product(
        &self,
        company: Uuid,
        session: &Session,
        id: Uuid,
        revision: i64,
        content: &ProductContent,
    ) -> Result<SavedProduct, RecordError<SavedProduct>> {
        self.save_product(company, session, id, Some(revision), content)
            .await
    }

    async fn save_product(
        &self,
        company: Uuid,
        session: &Session,
        id: Uuid,
        revision: Option<i64>,
        content: &ProductContent,
    ) -> Result<SavedProduct, RecordError<SavedProduct>> {
        let ProductContent {
            code,
            kind,
            description,
            unit,
        } = content.clone();
        let product = DraftProduct {
            id,
            // Whatever the server chooses is right.
            code: code.unwrap_or("1".to_string()),
            kind,
            description,
            unit,
        };
        let mut problems = product_problems(&product);
        // A line can have another description, but after the first document this one never changes.
        check_letters(&mut problems, "product.description", &product.description);
        check_letters(&mut problems, "product.unit", &product.unit);
        self.save_record(company, session, id, revision, content, problems)
            .await
    }

    async fn save_record<T: Record>(
        &self,
        company: Uuid,
        session: &Session,
        id: Uuid,
        revision: Option<i64>,
        content: &T::Content,
        problems: Vec<FieldProblem>,
    ) -> Result<T, RecordError<T>> {
        let (mut tx, _) = begin_to_write(&self.pool, company, session).await?;
        let mut asked = content.clone();
        if let Some(revision) = revision {
            // The next statement sees what someone saved while this one waited.
            sqlx::query(T::LOCK).bind(id).execute(&mut *tx).await?;
            let saved = T::read(&mut tx, id).await?;
            let saved = saved.ok_or(RecordError::Other(IssueError::NotFound))?;
            if saved.revision() != revision {
                T::complete(&mut asked, saved.content());
                // Maybe with this same request. If someone else saved the same, nothing is lost either.
                return if revision < saved.revision() && *saved.content() == asked {
                    Ok(saved)
                } else {
                    Err(RecordError::Changed(Box::new(saved)))
                };
            }
        }
        let mut problems = in_record(problems);
        if !problems.is_empty() {
            // Nobody can correct what is locked, and that can't stop the rest from changing.
            if let Some(saved) = T::read(&mut tx, id).await? {
                problems.retain(|it| !it.field.is_some_and(|field| saved.keeps(content, field)));
            }
            if !problems.is_empty() {
                return Err(RecordError::Invalid(problems));
            }
        }
        if revision.is_some() {
            sqlx::query(T::UPDATE)
                .bind(id)
                .bind(Json(content))
                .execute(&mut *tx)
                .await?;
            let saved = T::read(&mut tx, id).await?;
            let saved = saved.ok_or(RecordError::Other(IssueError::NotFound))?;
            finish_writing(tx).await?;
            return Ok(saved);
        }
        let chooses = T::code(&mut asked).is_none();
        for _ in 0..CODES_TO_TRY {
            let mut record = content.clone();
            if chooses {
                let code = sqlx::query_scalar("select next_code($1)")
                    .bind(T::NAME)
                    .fetch_one(&mut *tx)
                    .await?;
                *T::code(&mut record) = Some(code);
            }
            let done = sqlx::query(T::INSERT)
                .bind(id)
                .bind(Json(&record))
                .execute(&mut *tx)
                .await?;
            let saved = T::read(&mut tx, id).await?;
            match saved {
                Some(saved) if done.rows_affected() == 1 => {
                    finish_writing(tx).await?;
                    return Ok(saved);
                }
                // Someone already created it, maybe with this same request.
                Some(saved) => {
                    T::complete(&mut asked, saved.content());
                    return if *saved.content() == asked {
                        Ok(saved)
                    } else {
                        Err(RecordError::Changed(Box::new(saved)))
                    };
                }
                // Only the code exists. Whoever didn't write it can't do anything about it.
                None if chooses => {}
                None => {
                    let taken = FieldProblem::new(ProblemCode::Taken, "code");
                    return Err(RecordError::Invalid(vec![taken]));
                }
            }
        }
        Err(RecordError::Other(IssueError::Busy))
    }
}
