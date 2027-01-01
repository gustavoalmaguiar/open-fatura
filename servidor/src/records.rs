// SPDX-License-Identifier: AGPL-3.0-or-later
//! The records of customers and products. The first document locks part of each one (Despacho n.º
//! 8632/2014, 3.3.3 to 3.3.5), and the database is what keeps it.

use crate::access::{Session, set_session};
use crate::draft::{DraftCustomer, DraftProduct};
use crate::issue::{FINAL_CONSUMER_NIF, IssueError, Issuer, begin_as};
use crate::letters::{has_unseen, missing_letters};
use crate::list::LONGEST_PAGE;
use crate::problem::{FieldProblem, ProblemCode, check_letters, storable, text_in, text_problem};
use crate::product_terms::{CurrentPrice, CurrentVat, count_vat, fill_terms, products_with};
use crate::proposal::UsualTerms;
use crate::saft::is_generated;
use crate::similar::{self, MOST_SIMILAR, Mistaken, finds_mistakes};
use crate::writing::{begin_to_write, finish_writing};
use open_fatura_motor::{TaxRegion, is_likely_nif};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};
use sqlx::postgres::PgConnection;
use sqlx::types::Json;
use sqlx::{AssertSqlSafe, PgPool, Postgres, Transaction};
use std::{error, fmt};
use uuid::Uuid;

/// What SAF-T has when an address isn't known.
const UNKNOWN: &str = "Desconhecido";

/// What SAF-T has when nobody said the name, which is mandatory there. The AT gives this word for a record with only a
/// NIF (frequently asked question 2755). The same as `known_name` in the database.
pub(crate) const OMITTED: &str = "Omisso";

/// The name of a customer as the documents have it, or `None` if they only gave a NIF.
pub fn known_name(name: String) -> Option<String> {
    Some(name).filter(|it| it != OMITTED)
}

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
    /// `None` if they only gave the NIF. Only for whoever isn't a taxable person, and someone has to say so. Documents
    /// have `Omisso`.
    #[serde(default)]
    pub name: Option<String>,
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
    /// What a line with it usually has. `None` to leave it as it is, for whoever doesn't have the field. A saved
    /// one always has it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usual: Option<UsualTerms>,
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
    /// The usual price that went away because it was for another unit. `None` once there is another price.
    pub dropped_price: Option<String>,
    /// What it costs now, from the record or from the last sale. `None` if nobody knows.
    #[serde(default, skip_deserializing)]
    pub price: Option<CurrentPrice>,
    /// The same for the VAT.
    #[serde(default, skip_deserializing)]
    pub vat: Option<CurrentVat>,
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
            Some("email_in_use") => (ProblemCode::EmailInUse, "revision"),
            Some("email_was_accepted") => (ProblemCode::EmailWasAccepted, "because"),
            Some("customers_have_name") => (ProblemCode::Required, "name"),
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
    const TABLE: &'static str;
    /// The record as [`Self`] reads it, from a row of the table.
    const JSON: &'static str;

    fn id(&self) -> Uuid;

    fn revision(&self) -> i64;

    fn content(&self) -> &Self::Content;

    fn code(content: &mut Self::Content) -> &mut Option<String>;

    /// Fills in what nobody wrote with what is saved.
    fn complete(content: &mut Self::Content, saved: &Self);

    /// Whether a document already locked a field, and the new content leaves it as it is.
    fn keeps(&self, content: &Self::Content, field: &str) -> bool;

    /// Fills in what isn't in the table.
    async fn fill(_: &mut PgConnection, _: &mut [Self]) -> Result<(), sqlx::Error> {
        Ok(())
    }

    /// Which of these have this VAT, in the same order. Only products have one.
    async fn with_vat(
        _: &mut PgConnection,
        ids: Vec<Uuid>,
        _: Option<&str>,
    ) -> Result<Vec<Uuid>, sqlx::Error> {
        Ok(ids)
    }

    /// Nobody else changes it until the end of the transaction.
    async fn lock(tx: &mut PgConnection, id: Uuid) -> Result<(), sqlx::Error> {
        // Safe, because it's written here.
        let lock = AssertSqlSafe(format!(
            "select from {} where company_id = current_company() and id = $1 for no key update",
            Self::TABLE
        ));
        sqlx::query(lock).bind(id).execute(tx).await?;
        Ok(())
    }

    async fn read(tx: &mut PgConnection, id: Uuid) -> Result<Option<Self>, sqlx::Error> {
        // Safe, because both are written here.
        let read = AssertSqlSafe(format!(
            "select {} from {} where company_id = current_company() and id = $1",
            Self::JSON,
            Self::TABLE
        ));
        let record: Option<Json<Self>> = sqlx::query_scalar(read)
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?;
        let mut record = record.map(|Json(record)| record);
        Self::fill(tx, record.as_mut_slice()).await?;
        Ok(record)
    }
}

impl Record for SavedCustomer {
    type Content = CustomerContent;
    const NAME: &'static str = "customer";
    const INSERT: &'static str = "
        insert into customers (company_id, id, code, nif, name, address, city, postal_code, country,
                is_taxable_person)
            select current_company(), $1, c.code, c.nif, coalesce(c.name, 'Omisso'),
                coalesce(c.address, 'Desconhecido'),
                coalesce(c.city, 'Desconhecido'), coalesce(c.postal_code, 'Desconhecido'),
                coalesce(c.country, 'Desconhecido'), c.is_taxable_person
            from jsonb_to_record($2) as c(
                code text, nif text, name text, address text, city text, postal_code text,
                country text, is_taxable_person boolean
            )
            on conflict do nothing";
    const UPDATE: &'static str = "
        update customers set code = coalesce(c.code, customers.code), nif = c.nif,
                name = coalesce(c.name, 'Omisso'), address = coalesce(c.address, 'Desconhecido'),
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
    const TABLE: &'static str = "customers";
    const JSON: &'static str = "
        jsonb_build_object('id', id, 'revision', revision, 'has_documents', has_documents, 'content',
                jsonb_build_object('code', code, 'nif', nif, 'name', known_name(name),
                    'address', nullif(address, 'Desconhecido'),
                    'city', nullif(city, 'Desconhecido'),
                    'postal_code', nullif(postal_code, 'Desconhecido'),
                    'country', nullif(country, 'Desconhecido'),
                    'is_taxable_person', is_taxable_person))";

    fn id(&self) -> Uuid {
        self.id
    }

    fn revision(&self) -> i64 {
        self.revision
    }

    fn content(&self) -> &CustomerContent {
        &self.content
    }

    fn code(content: &mut CustomerContent) -> &mut Option<String> {
        &mut content.code
    }

    fn complete(content: &mut CustomerContent, saved: &Self) {
        let saved = &saved.content;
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
        insert into products (company_id, id, code, kind, description, unit, usual_price,
                usual_vat_category, usual_exemption_code)
            select current_company(), $1, p.code, p.kind, p.description, p.unit,
                (p.usual ->> 'unit_price')::numeric, p.usual ->> 'vat_category',
                p.usual ->> 'exemption_code'
            from jsonb_to_record($2) as p(
                code text, kind text, description text, unit text, usual jsonb
            )
            on conflict do nothing";
    const UPDATE: &'static str = "
        update products set code = coalesce(p.code, products.code), kind = p.kind,
                description = p.description, unit = p.unit,
                usual_price = case when $2 ? 'usual'
                    then (p.usual ->> 'unit_price')::numeric else products.usual_price end,
                usual_vat_category = case when $2 ? 'usual'
                    then p.usual ->> 'vat_category' else products.usual_vat_category end,
                usual_exemption_code = case when $2 ? 'usual'
                    then p.usual ->> 'exemption_code' else products.usual_exemption_code end
            from jsonb_to_record($2) as p(
                code text, kind text, description text, unit text, usual jsonb
            )
            where company_id = current_company() and id = $1";
    const TABLE: &'static str = "products";
    const JSON: &'static str = "
        jsonb_build_object('id', id, 'revision', revision, 'has_documents', has_documents,
                'dropped_price', dropped_price::text, 'content',
                jsonb_build_object('code', code, 'kind', kind, 'description', description,
                    'unit', unit,
                    'usual', jsonb_build_object('unit_price', usual_price::text,
                        'vat_category', usual_vat_category,
                        'exemption_code', usual_exemption_code)))";

    async fn fill(tx: &mut PgConnection, products: &mut [Self]) -> Result<(), sqlx::Error> {
        fill_terms(tx, products).await
    }

    async fn with_vat(
        tx: &mut PgConnection,
        ids: Vec<Uuid>,
        vat: Option<&str>,
    ) -> Result<Vec<Uuid>, sqlx::Error> {
        products_with(tx, ids, vat).await
    }

    fn id(&self) -> Uuid {
        self.id
    }

    fn revision(&self) -> i64 {
        self.revision
    }

    fn content(&self) -> &ProductContent {
        &self.content
    }

    fn code(content: &mut ProductContent) -> &mut Option<String> {
        &mut content.code
    }

    fn complete(content: &mut ProductContent, saved: &Self) {
        let dropped = &saved.dropped_price;
        let saved = &saved.content;
        content.code = content.code.take().or(saved.code.clone());
        content.usual = content.usual.take().or(saved.usual.clone());
        // The price that went away with the unit is what this same request had.
        if let (Some(usual), Some(saved)) = (&mut content.usual, &saved.usual)
            && saved.unit_price.is_none()
            && dropped.is_some()
            && usual.unit_price == *dropped
        {
            usual.unit_price = None;
        }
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
    let missing_name = missing_name(customer).map(|it| FieldProblem::new(it, "customer.name"));
    let problems = [
        text_in("customer.code", code, 1, 30).or(is_reserved.then_some(reserved)),
        nif,
        text_in("customer.name", &customer.name, 1, 100).or(missing_name),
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

/// Whether there is no name, and the NIF isn't enough. Whoever isn't a taxable person can ask for theirs in an invoice
/// (Código do IVA, article 36(16)), and the name is only mandatory for the ones who are (article 36(5)(a)). While nobody
/// says which one it is, the name is still missing. The same as `customers_have_name` in the database.
pub(crate) fn lacks_name(customer: &DraftCustomer) -> bool {
    let has_nif = !matches!(customer.nif.as_deref(), None | Some(FINAL_CONSUMER_NIF));
    customer.name == OMITTED && !(has_nif && customer.is_taxable_person == Some(false))
}

/// What to say of a name that is missing. With a NIF and without that answer there are two ways out, and nobody would
/// guess the second one.
fn missing_name(customer: &DraftCustomer) -> Option<ProblemCode> {
    let has_nif = !matches!(customer.nif.as_deref(), None | Some(FINAL_CONSUMER_NIF));
    lacks_name(customer).then_some(match customer.is_taxable_person {
        None if has_nif => ProblemCode::NameUnlessPrivate,
        _ => ProblemCode::Required,
    })
}

/// What may be a mistake in a customer. The names of the fields are as in [`customer_problems`].
///
/// An invoice to a taxable person has their name, address and NIF (Código do IVA, article 36(5)(a)).
/// That includes whoever works for themselves. The NIF of anyone else only goes in if they ask for it
/// (article 36(16)). The record says which one it is, if someone knows, so none of this is refused.
pub(crate) fn customer_warnings(customer: &DraftCustomer) -> Vec<FieldProblem> {
    let mut warnings = Vec::new();
    let may_need_it = customer.is_taxable_person != Some(false);
    let is_nameless = customer.name == OMITTED;
    // Without a name, nothing else says who it is, and nobody asks for the country.
    let is_portuguese = customer.country == "PT" || (is_nameless && customer.country == UNKNOWN);
    match customer.nif.as_deref() {
        None | Some(FINAL_CONSUMER_NIF) if !may_need_it => {}
        None | Some(FINAL_CONSUMER_NIF) => warnings.push(FieldProblem::new(
            ProblemCode::CustomerWithoutNif,
            "customer.nif",
        )),
        // The sum isn't in any official text that we found (docs/duvidas-at.md, 6.13).
        Some(nif) if is_portuguese && !is_likely_nif(nif) => warnings.push(FieldProblem::new(
            ProblemCode::NifCheckDigit,
            "customer.nif",
        )),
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
    if is_nameless {
        warnings.push(FieldProblem::new(
            ProblemCode::CustomerWithoutName,
            "customer.name",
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

/// A page of customers or of products.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found<T> {
    pub items: Vec<T>,
    /// As in [`Page::next`].
    pub next: Option<String>,
    /// Nothing has what was written, and these only look like it. They come in one page, the nearest first.
    pub approximate: bool,
}

/// The longest search, in characters. A name, a code and a NIF together have fewer.
const LONGEST_SEARCH: usize = 300;

/// The most pieces of a search, because each one is looked for in every record. Each piece is a word, and the last
/// one has all the words that are left, in the order they were written.
const MOST_WORDS: usize = 8;

/// How many products are asked for their VAT at first, to fill in a page with only one of them.
const FIRST_LOOK: usize = 250;

/// A pattern for each word, or nothing if there are none. Whatever is special in a pattern counts as it is.
fn patterns(search: &str) -> Option<Vec<String>> {
    let mut words: Vec<_> = search.split_whitespace().collect();
    let rest = words.split_off(words.len().min(MOST_WORDS - 1)).join(" ");
    words.extend((!rest.is_empty()).then_some(rest.as_str()));
    let pattern = |word: &&str| {
        let escaped = word
            .replace('\\', r"\\")
            .replace('%', r"\%")
            .replace('_', r"\_");
        format!("%{escaped}%")
    };
    (!words.is_empty()).then(|| words.iter().map(pattern).collect())
}

/// All of it from the same moment. What a product has comes from more than one query, and someone can save it in the
/// meantime: it would be in the list of a VAT that isn't the one that it shows.
async fn begin_to_read(
    pool: &PgPool,
    company: Uuid,
    session: &Session,
) -> Result<Transaction<'static, Postgres>, sqlx::Error> {
    let mut tx = begin_as(pool, "repeatable read read only", company).await?;
    set_session(&mut tx, session).await?;
    Ok(tx)
}

/// Records in the order of a list, after one of them. It reads every record of the company, which has thousands and
/// not millions.
async fn next_records<T: Record>(
    tx: &mut PgConnection,
    words: Option<&[String]>,
    after: Option<&(Uuid, String)>,
    most: i64,
) -> Result<Vec<(Uuid, String)>, sqlx::Error> {
    // Safe, because everything that goes in is written here. The patterns are worked out once.
    let find = AssertSqlSafe(format!(
        "select id, sorted_by from {}
         where company_id = current_company()
             and ($1::text[] is null or looked_in like all (
                 (select array_agg(simple_text(word)) from unnest($1) as words(word))::text[]
             ))
             and ($2::uuid is null or (sorted_by, id) > ($3::text, $2))
         order by sorted_by, id limit $4",
        T::TABLE
    ));
    sqlx::query_as(find)
        .bind(words)
        .bind(after.map(|(id, _)| id))
        .bind(after.map(|(_, place)| place))
        .bind(most)
        .fetch_all(tx)
        .await
}

/// The records that look like a search that found nothing.
async fn similar_records<T: Record>(
    tx: &mut PgConnection,
    search: &str,
    limit: u16,
) -> Result<Found<T>, IssueError> {
    let (letters, numbers): (String, Vec<String>) =
        sqlx::query_as("select without_numbers($1), only_numbers($1)")
            .bind(search)
            .fetch_one(&mut *tx)
            .await?;
    let mut items = Vec::new();
    if let Some(mistaken) = Mistaken::read(&letters, numbers)
        && finds_mistakes(tx).await?
    {
        // Safe, because everything that goes in is written here.
        let list = AssertSqlSafe(format!(
            "select {json} from ({similar}) as found
                 join {table} on company_id = current_company() and id = found
                 order by distance, place, id",
            json = T::JSON,
            table = T::TABLE,
            similar = similar::query(T::TABLE, mistaken.words.len()),
        ));
        let mut list = sqlx::query_scalar(list)
            .bind(MOST_SIMILAR.min(limit.into()))
            .bind(mistaken.numbers)
            .bind(mistaken.short);
        for word in mistaken.words {
            list = list.bind(word.word).bind(word.most).bind(word.swaps);
        }
        let rows: Vec<Json<T>> = list.fetch_all(&mut *tx).await?;
        items.extend(rows.into_iter().map(|Json(record)| record));
        T::fill(tx, &mut items).await?;
    }
    Ok(Found {
        approximate: !items.is_empty(),
        items,
        next: None,
    })
}

impl SavedCustomer {
    fn with_warnings(mut self) -> Self {
        self.warnings = in_record(customer_warnings(&self.content.in_draft(self.id)));
        self
    }
}

impl CustomerContent {
    /// The same content as the database gives it back.
    fn as_saved(&self) -> Self {
        let known = |value: &Option<String>| value.clone().filter(|it| it != UNKNOWN);
        Self {
            name: self.name.clone().and_then(known_name),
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
            name: self.name.clone().unwrap_or(OMITTED.to_string()),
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
        match result {
            Ok(saved) => Ok(saved.with_warnings()),
            Err(RecordError::Changed(saved)) => {
                Err(RecordError::Changed(Box::new(saved.with_warnings())))
            }
            Err(error) => Err(error),
        }
    }

    pub async fn customer(
        &self,
        company: Uuid,
        session: &Session,
        id: Uuid,
    ) -> Result<SavedCustomer, IssueError> {
        let customer: SavedCustomer = self.record(company, session, id).await?;
        Ok(customer.with_warnings())
    }

    /// The customers of a company, by name. Each word of `search` is part of the name, the code or the NIF, with
    /// or without accents. If nobody has them, it gives the ones that look like it, and says so. `after` is the
    /// [`Found::next`] of the page before. If someone changes the name of the
    /// last one of a page, the next page goes on from its new place.
    pub async fn list_customers(
        &self,
        company: Uuid,
        session: &Session,
        search: Option<&str>,
        after: Option<&str>,
        limit: u16,
    ) -> Result<Found<SavedCustomer>, IssueError> {
        let found = self.list_records(company, session, search, None, after, limit);
        let Found {
            items,
            next,
            approximate,
        } = found.await?;
        let items = items.into_iter().map(SavedCustomer::with_warnings);
        Ok(Found {
            items: items.collect(),
            next,
            approximate,
        })
    }

    pub async fn product(
        &self,
        company: Uuid,
        session: &Session,
        id: Uuid,
    ) -> Result<SavedProduct, IssueError> {
        self.record(company, session, id).await
    }

    /// The products of a company, by description. With `vat`, only the ones that have that category now, or that
    /// nobody knows which one they have if it's `Some(None)`. The rest is as in [`Self::list_customers`].
    pub async fn list_products(
        &self,
        company: Uuid,
        session: &Session,
        search: Option<&str>,
        vat: Option<Option<&str>>,
        after: Option<&str>,
        limit: u16,
    ) -> Result<Found<SavedProduct>, IssueError> {
        self.list_records(company, session, search, vat, after, limit)
            .await
    }

    /// How many products of a search have each category of VAT now, or of the whole company without one. The ones
    /// that only look like the search count if the list has them. It isn't part of the list, because it reads every
    /// sale, and a line of an invoice asks for the list with each letter.
    pub async fn count_products(
        &self,
        company: Uuid,
        session: &Session,
        search: Option<&str>,
    ) -> Result<Vec<(Option<String>, i64)>, IssueError> {
        let (mut tx, words) = self.begin_to_search(company, session, search).await?;
        let Some(words) = words else {
            return Ok(Vec::new());
        };
        let mut found = None;
        if words.is_some() {
            let all = next_records::<SavedProduct>(&mut tx, words.as_deref(), None, i64::MAX);
            let mut ids: Vec<_> = all.await?.into_iter().map(|(id, _)| id).collect();
            if ids.is_empty() {
                let similar = similar_records(&mut tx, search.unwrap_or_default(), LONGEST_PAGE);
                let similar: Found<SavedProduct> = similar.await?;
                ids.extend(similar.items.iter().map(|it| it.id));
            }
            found = Some(ids);
        }
        Ok(count_vat(&mut tx, found).await?)
    }

    async fn record<T: Record>(
        &self,
        company: Uuid,
        session: &Session,
        id: Uuid,
    ) -> Result<T, IssueError> {
        let mut tx = begin_to_read(&self.pool, company, session).await?;
        T::read(&mut tx, id).await?.ok_or(IssueError::NotFound)
    }

    async fn list_records<T: Record>(
        &self,
        company: Uuid,
        session: &Session,
        search: Option<&str>,
        vat: Option<Option<&str>>,
        after: Option<&str>,
        limit: u16,
    ) -> Result<Found<T>, IssueError> {
        let limit = limit.clamp(1, LONGEST_PAGE);
        let (mut tx, words) = self.begin_to_search(company, session, search).await?;
        let Some(words) = words else {
            return Ok(Found {
                items: Vec::new(),
                next: None,
                approximate: false,
            });
        };
        // Records never go away, so the identifier of the last one is enough to go on from it. Its name would
        // stay in the logs of whoever is in front of the server.
        let mut place: Option<(Uuid, String)> = match after {
            None => None,
            Some(cursor) => {
                let id = cursor.parse().map_err(|_| IssueError::InvalidCursor)?;
                // Safe, because everything that goes in is written here, as below.
                let find = AssertSqlSafe(format!(
                    "select sorted_by from {} where company_id = current_company() and id = $1",
                    T::TABLE
                ));
                let place = sqlx::query_scalar(find).bind(id).fetch_optional(&mut *tx);
                Some((id, place.await?.ok_or(IssueError::InvalidCursor)?))
            }
        };
        // One more, to know if there is another page.
        let enough = usize::from(limit) + 1;
        let (mut found, mut has_words) = (Vec::new(), false);
        // The VAT of a product can come from its sales. So it's only asked of some at first, which is enough for a VAT that
        // many have, and then of all the others at once.
        let mut some = if vat.is_some() {
            enough.max(FIRST_LOOK)
        } else {
            enough
        };
        loop {
            let most = i64::try_from(some).unwrap_or(i64::MAX);
            let next = next_records::<T>(&mut tx, words.as_deref(), place.as_ref(), most).await?;
            has_words |= !next.is_empty();
            let is_all = next.len() < some;
            place = next.last().cloned();
            let mut ids: Vec<_> = next.into_iter().map(|(id, _)| id).collect();
            if let Some(vat) = vat {
                ids = T::with_vat(&mut tx, ids, vat).await?;
            }
            found.extend(ids);
            if is_all || found.len() >= enough {
                break;
            }
            some = usize::MAX;
        }
        // What was written is right if some record has it, even if it's with another VAT.
        if !has_words
            && after.is_none()
            && let Some(search) = search
        {
            let mut similar: Found<T> = similar_records(&mut tx, search, LONGEST_PAGE).await?;
            if let Some(vat) = vat {
                let ids = similar.items.iter().map(T::id).collect();
                let ids = T::with_vat(&mut tx, ids, vat).await?;
                similar.items.retain(|it| ids.contains(&it.id()));
            }
            similar.items.truncate(limit.into());
            similar.approximate = !similar.items.is_empty();
            return Ok(similar);
        }
        let has_more = found.len() >= enough;
        found.truncate(limit.into());
        // Only the ones of the page are turned into JSON.
        let list = AssertSqlSafe(format!(
            "select {} from {} where company_id = current_company() and id = any($1) order by sorted_by, id",
            T::JSON,
            T::TABLE
        ));
        let rows: Vec<Json<T>> = sqlx::query_scalar(list)
            .bind(found)
            .fetch_all(&mut *tx)
            .await?;
        let mut items: Vec<T> = rows.into_iter().map(|Json(record)| record).collect();
        T::fill(&mut tx, &mut items).await?;
        let last = items.last().filter(|_| has_more);
        Ok(Found {
            next: last.map(|last| last.id().to_string()),
            items,
            approximate: false,
        })
    }

    /// The patterns of a search, or `Some(None)` without any word. `None` if it's too long for any record to have it.
    async fn begin_to_search(
        &self,
        company: Uuid,
        session: &Session,
        search: Option<&str>,
    ) -> Result<(Transaction<'static, Postgres>, Option<Option<Vec<String>>>), IssueError> {
        if search.is_some_and(|it| storable(it).is_err()) {
            return Err(IssueError::InvalidSearch);
        }
        let tx = begin_to_read(&self.pool, company, session).await?;
        let is_too_long = search.is_some_and(|it| it.chars().count() > LONGEST_SEARCH);
        Ok((tx, (!is_too_long).then(|| search.and_then(patterns))))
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
            usual,
        } = content.clone();
        let usual = usual.map(|it| it.as_saved());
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
        problems.extend(usual.iter().flat_map(UsualTerms::problems));
        let content = ProductContent {
            usual,
            ..content.clone()
        };
        self.save_record(company, session, id, revision, &content, problems)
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
            T::lock(&mut tx, id).await?;
            let saved = T::read(&mut tx, id).await?;
            let saved = saved.ok_or(RecordError::Other(IssueError::NotFound))?;
            if saved.revision() != revision {
                T::complete(&mut asked, &saved);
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
                    T::complete(&mut asked, &saved);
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
