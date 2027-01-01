// SPDX-License-Identifier: AGPL-3.0-or-later
//! Drafts, as people and other programs write them. Nothing here is a document: a draft has no
//! number, and it can't be printed (Despacho n.º 8632/2014, 1.10).

use crate::access::{Session, begin_for, set_session};
use crate::draft::{Draft, ProposedValues};
use crate::integrity::snapshot;
use crate::issue::{IssueError, Issuer, is_too_long, refuse_newer};
use crate::note::{Correctable, NoteCorrection};
use crate::paid::Paid;
use crate::problem::{FieldProblem, ProblemCode, amount, date, storable};
use serde::{Deserialize, Serialize};
use sqlx::postgres::{PgConnection, PgPool};
use sqlx::types::Json;
use sqlx::{Postgres, Row, Transaction};
use std::collections::HashSet;
use std::{error, fmt};
use uuid::Uuid;

/// Who wrote a draft. The database takes it from the session, and never from a request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "name", rename_all = "snake_case")]
pub enum Actor {
    /// The code of someone in the company, which also goes in the documents they issue.
    Person(String),
    /// The name of a program, such as an integration. Nothing writes these until services have
    /// credentials of their own.
    Service(String),
}

/// Starts to save something, and gives the code of whoever asks. Someone who only reads finds that out
/// before anything else.
pub(crate) async fn begin_to_write(
    pool: &PgPool,
    company: Uuid,
    session: &Session,
) -> Result<(Transaction<'static, Postgres>, String), IssueError> {
    let (mut tx, code) = begin_to_issue(pool, company, session).await?;
    refuse_newer(&mut tx).await?;
    Ok((tx, code))
}

/// The same, for whoever still has to wait for a series: it calls [`refuse_newer`] only after that.
pub(crate) async fn begin_to_issue(
    pool: &PgPool,
    company: Uuid,
    session: &Session,
) -> Result<(Transaction<'static, Postgres>, String), IssueError> {
    let mut tx = begin_for(pool, company, session).await?;
    let code = writer(&mut tx).await?;
    Ok((tx, code))
}

/// The code of whoever is asking, if they can write here.
pub(crate) async fn writer(tx: &mut PgConnection) -> Result<String, sqlx::Error> {
    sqlx::query_scalar("select session_code() where may_write()")
        .fetch_one(tx)
        .await
}

/// Saves it, if whoever asked can still do it. That may have changed while this waited for someone else, and
/// a statement only sees what was there before it started to wait.
pub(crate) async fn finish_writing(
    mut tx: Transaction<'static, Postgres>,
) -> Result<(), IssueError> {
    sqlx::query("select may_write()").execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}

/// What someone writes in a draft. The rest comes from the records or, in a note, from the invoice.
/// Most of it can be missing until it's issued.
///
/// Amounts are text, because the numbers of JSON can lose digits on the way.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DraftContent {
    pub series_id: Uuid,
    /// `YYYY-MM-DD`. `None` for the day in which it's issued.
    #[serde(default)]
    pub date: Option<String>,
    /// Always missing in a note, because it's the one of the invoice.
    #[serde(default)]
    pub customer: CustomerChoice,
    /// Only in credit and debit notes.
    #[serde(default)]
    pub corrects: Option<CorrectionContent>,
    #[serde(default)]
    pub lines: Vec<LineContent>,
    /// Never in a note.
    #[serde(default)]
    pub paid: Paid,
}

/// Who the invoice is for. A final consumer has to be chosen, so that nobody issues an invoice
/// without a customer by mistake.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CustomerChoice {
    #[default]
    Missing,
    FinalConsumer,
    /// The record of a customer.
    Record(Uuid),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CorrectionContent {
    pub invoice_id: Uuid,
    #[serde(default)]
    pub reason: Option<String>,
    /// Someone says that the price was agreed or announced without VAT.
    #[serde(default)]
    pub price_without_vat: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct LineContent {
    pub product_id: Option<Uuid>,
    /// `None` for the description of the product or, in a note, of the line in the invoice.
    pub description: Option<String>,
    pub quantity: Option<String>,
    pub unit_price: Option<String>,
    /// `None` is zero.
    pub discount_percent: Option<String>,
    /// `None` is the mainland. In notes it's the one of the invoice, whatever is here.
    pub tax_region: Option<String>,
    pub vat_category: Option<String>,
    pub vat_percent: Option<String>,
    pub exemption_code: Option<String>,
    /// `None` for the date of the document.
    pub tax_point_date: Option<String>,
    /// The line of the invoice that a line of a note corrects.
    pub corrects_line: Option<u16>,
    /// Whether the customer gave the units back. A credit note has to say it.
    pub units_returned: Option<bool>,
    /// It corrects only the VAT, and the category and the rate are the ones it should have had. The
    /// amounts are worked out.
    pub corrects_vat: bool,
    /// Which values the program filled in, and for whom. `None` if a person wrote them, or if nobody knows. Never in a
    /// note.
    pub proposed: Option<ProposedValues>,
}

/// A draft as it's saved.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedDraft {
    pub id: Uuid,
    /// It changes each time that someone saves the draft. Whoever saves it again has to say it.
    pub revision: i64,
    /// `None` in drafts from before this was kept.
    pub created_by: Option<Actor>,
    pub changed_by: Option<Actor>,
    /// Seconds since 1970 (UTC). `None` if nobody saved it since this is kept.
    pub changed_at: Option<i64>,
    pub content: DraftContent,
}

/// A draft for someone to review, all from the same moment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenDraft {
    pub saved: SavedDraft,
    /// With what comes from the records and from the invoice. Its [`Draft::fingerprint`] is what
    /// issuing asks for.
    pub shown: Draft,
    /// In a note, what someone chose to correct, to save it again with [`Issuer::save_note`]. `None` if it
    /// can't be said like that.
    pub correction: Option<NoteCorrection>,
}

/// What to save, and who saves it.
#[derive(Debug, Clone, Copy)]
pub struct SaveDraft<'a> {
    pub company: Uuid,
    /// Of whoever saves it.
    pub session: &'a Session,
    /// Whoever creates a draft chooses its identifier, so that they can ask again if the answer gets
    /// lost.
    pub draft: Uuid,
    /// The [`SavedDraft::revision`] that they had. `None` to create the draft.
    pub revision: Option<i64>,
    pub content: &'a DraftContent,
}

/// Why a draft wasn't saved, read or deleted.
#[derive(Debug)]
pub enum DraftError {
    /// Everything that can't be saved, because it doesn't fit or points to nothing. What is only
    /// incomplete can.
    Invalid(Vec<FieldProblem>),
    /// Someone saved it in the meantime, or created another one with the same identifier. This is how
    /// it is now.
    Changed(Box<SavedDraft>),
    Deleted,
    /// It's a document now, with the same identifier.
    Issued,
    /// [`IssueError::NotFound`] if it never existed.
    Other(IssueError),
}

impl fmt::Display for DraftError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Invalid(_) => f.write_str("the draft has values that can't be saved"),
            Self::Changed(_) => f.write_str("someone else saved the draft"),
            Self::Deleted => f.write_str("the draft was deleted"),
            Self::Issued => f.write_str("the draft was already issued"),
            Self::Other(error) => error.fmt(f),
        }
    }
}

impl error::Error for DraftError {}

impl From<IssueError> for DraftError {
    fn from(error: IssueError) -> Self {
        Self::Other(error)
    }
}

impl From<sqlx::Error> for DraftError {
    fn from(error: sqlx::Error) -> Self {
        let database = error.as_database_error();
        match database.and_then(|error| error.constraint()) {
            Some("draft_not_issued") => Self::Issued,
            Some("draft_not_deleted") => Self::Deleted,
            // The references were there a moment ago.
            _ if database.is_some_and(|error| error.is_foreign_key_violation()) => {
                Self::Other(IssueError::Busy)
            }
            _ => Self::Other(error.into()),
        }
    }
}

impl DraftContent {
    /// The same content as the database gives it back, or everything that it can't keep.
    fn as_saved(&self) -> Result<Self, Vec<FieldProblem>> {
        let mut problems = self.paid.too_long();
        let mut found = |line, field, result: Result<(), ProblemCode>| {
            problems.extend(result.err().map(|code| FieldProblem {
                line,
                ..FieldProblem::new(code, field)
            }));
        };
        let mut content = self.clone();
        found(None, "date", self.date.as_deref().map_or(Ok(()), date));
        if let Some(correction) = &self.corrects {
            let reason = correction.reason.as_deref().unwrap_or_default();
            found(None, "corrects.reason", storable(reason));
            if self.customer != CustomerChoice::Missing {
                found(None, "customer", Err(ProblemCode::ComesFromInvoice));
            }
        }
        if self.corrects.is_some() && !self.paid.is_empty() {
            let code = ProblemCode::OnlyInInvoiceReceipts;
            found(None, "payments", Err(code));
        }
        // The table has no numbers for more lines. The limit of a document depends on its series.
        if i16::try_from(self.lines.len()).is_err() {
            found(None, "lines", Err(ProblemCode::TooManyLines));
            return Err(problems);
        }
        for (number, line) in (1..).zip(&mut content.lines) {
            line.discount_percent.get_or_insert_with(|| "0".into());
            line.tax_region.get_or_insert_with(|| "PT".into());
            for (field, value) in [
                ("quantity", &mut line.quantity),
                ("unit_price", &mut line.unit_price),
                ("discount_percent", &mut line.discount_percent),
                ("vat_percent", &mut line.vat_percent),
            ] {
                if let Some(value) = value {
                    let saved = amount(value).map(|saved| *value = saved);
                    found(Some(number), field, saved);
                }
            }
            for (field, value) in [
                ("description", &line.description),
                ("tax_region", &line.tax_region),
                ("vat_category", &line.vat_category),
                ("exemption_code", &line.exemption_code),
            ] {
                let value = value.as_deref().unwrap_or_default();
                found(Some(number), field, storable(value));
            }
            let day = line.tax_point_date.as_deref();
            found(Some(number), "tax_point_date", day.map_or(Ok(()), date));
            for (field, code) in line.out_of_place(self.corrects.is_some()) {
                found(Some(number), field, Err(code));
            }
        }
        problems.extend(content.paid.as_saved());
        if problems.is_empty() {
            Ok(content)
        } else {
            Err(problems)
        }
    }

    /// What it points to and the company doesn't have, and whether it's too long for its series. The
    /// foreign keys would refuse it without saying where it is.
    async fn missing_references(
        &self,
        tx: &mut PgConnection,
    ) -> Result<Vec<FieldProblem>, sqlx::Error> {
        let customer = match self.customer {
            CustomerChoice::Record(customer) => Some(customer),
            CustomerChoice::Missing | CustomerChoice::FinalConsumer => None,
        };
        let products: Vec<_> = self.lines.iter().filter_map(|it| it.product_id).collect();
        let proposed_to = self.lines.iter().filter_map(LineContent::proposed_to);
        let proposed_to: Vec<_> = proposed_to.collect();
        let row = sqlx::query(
            "select (
                 select kind from series where company_id = current_company() and id = $1
             ) as kind, $2 is null or exists (
                 select from customers where company_id = current_company() and id = $2
             ) as has_customer, array(
                 select id from products where company_id = current_company() and id = any($3)
             ) as products, array(
                 select id from customers where company_id = current_company() and id = any($4)
             ) as proposed_to",
        )
        .bind(self.series_id)
        .bind(customer)
        .bind(&products)
        .bind(&proposed_to)
        .fetch_one(&mut *tx)
        .await?;
        let mut missing = Vec::new();
        let not_found = |field| FieldProblem::new(ProblemCode::NotFound, field);
        let kind: Option<String> = row.try_get("kind")?;
        if kind.is_none() {
            missing.push(not_found("series_id"));
        }
        if !row.try_get::<bool, _>("has_customer")? {
            missing.push(not_found("customer"));
        }
        let mut invoice_lines = HashSet::new();
        if let Some(correction) = &self.corrects {
            // Apart, because whoever only writes sales may not be able to read documents. A document
            // always has lines.
            let numbers: Vec<i16> = sqlx::query_scalar(
                "select line_number from document_lines
                 where company_id = current_company() and document_id = $1",
            )
            .bind(correction.invoice_id)
            .fetch_all(tx)
            .await?;
            if numbers.is_empty() {
                missing.push(not_found("corrects.invoice_id"));
            }
            invoice_lines.extend(numbers.into_iter().filter_map(|it| u16::try_from(it).ok()));
        }
        let corrected = self.lines.iter().map(|line| line.corrects_line);
        let corrected: Vec<_> = corrected
            .map(|line| line.filter(|it| invoice_lines.contains(it)))
            .collect();
        let corrects_vat = self.lines.iter().any(|line| line.corrects_vat);
        if is_too_long(
            kind.as_deref().unwrap_or_default(),
            corrects_vat,
            &corrected,
        ) {
            missing.push(FieldProblem::new(ProblemCode::TooManyLines, "lines"));
        }
        let products: HashSet<Uuid> = row.try_get::<Vec<_>, _>("products")?.into_iter().collect();
        let proposed_to: Vec<Uuid> = row.try_get("proposed_to")?;
        let proposed_to: HashSet<Uuid> = proposed_to.into_iter().collect();
        for (number, line) in (1..).zip(&self.lines) {
            if line.product_id.is_some_and(|id| !products.contains(&id)) {
                missing.push(not_found("product_id").in_line(number));
            }
            if line
                .proposed_to()
                .is_some_and(|id| !proposed_to.contains(&id))
            {
                missing.push(not_found("proposed.customer_id").in_line(number));
            }
        }
        Ok(missing)
    }

    /// Puts the lines in a draft that has none.
    async fn insert_lines(&self, tx: &mut PgConnection, draft: Uuid) -> Result<(), sqlx::Error> {
        sqlx::query(
            "insert into draft_lines (company_id, draft_id, line_number, product_id, description,
                     quantity, unit_price, discount_percent, tax_region, vat_category, vat_percent,
                     exemption_code, tax_point_date, corrects_line, units_returned, corrects_vat,
                     proposed, proposed_customer_id)
                 select current_company(), $1, l.line_number, l.product_id, l.description, l.quantity,
                     l.unit_price, l.discount_percent, l.tax_region, l.vat_category, l.vat_percent,
                     l.exemption_code, l.tax_point_date, l.corrects_line, l.units_returned,
                     l.corrects_vat, l.proposed, (l.proposed).customer_id
                 from rows from (jsonb_to_recordset($2) as (
                         product_id uuid, description text, quantity numeric, unit_price numeric,
                         discount_percent numeric, tax_region text, vat_category text,
                         vat_percent numeric, exemption_code text, tax_point_date date,
                         corrects_line smallint, units_returned boolean, corrects_vat boolean,
                         proposed proposed_values
                     )) with ordinality as l(product_id, description, quantity, unit_price,
                         discount_percent, tax_region, vat_category, vat_percent, exemption_code,
                         tax_point_date, corrects_line, units_returned, corrects_vat, proposed,
                         line_number)",
        )
        .bind(draft)
        .bind(Json(&self.lines))
        .execute(tx)
        .await?;
        Ok(())
    }
}

impl LineContent {
    /// The customer that some of its values were proposed for.
    fn proposed_to(&self) -> Option<Uuid> {
        self.proposed.and_then(|it| it.customer_id)
    }

    /// What the tables refuse in a line of a sale or of a note, or would keep without using.
    fn out_of_place(&self, is_note: bool) -> Vec<(&'static str, ProblemCode)> {
        let mut found = Vec::new();
        let mut refuse_if = |condition: bool, field, code| {
            if condition {
                found.push((field, code));
            }
        };
        if !is_note {
            let code = ProblemCode::OnlyInNotes;
            refuse_if(self.corrects_line.is_some(), "corrects_line", code);
            refuse_if(self.units_returned.is_some(), "units_returned", code);
            refuse_if(self.corrects_vat, "corrects_vat", code);
            return found;
        }
        let code = ProblemCode::ComesFromInvoice;
        refuse_if(self.proposed.is_some(), "proposed", code);
        refuse_if(self.product_id.is_some(), "product_id", code);
        let other_region = self.tax_region.as_deref() != Some("PT");
        refuse_if(other_region, "tax_region", code);
        if self.corrects_vat {
            let is_missing = self.corrects_line.is_none();
            refuse_if(is_missing, "corrects_line", ProblemCode::Required);
            refuse_if(self.quantity.is_some(), "quantity", code);
            refuse_if(self.unit_price.is_some(), "unit_price", code);
            refuse_if(self.units_returned.is_some(), "units_returned", code);
            let discount = self
                .discount_percent
                .as_deref()
                .and_then(|it| amount(it).ok());
            let has_discount = discount.is_some_and(|it| it.contains(|it| matches!(it, '1'..='9')));
            refuse_if(has_discount, "discount_percent", code);
        } else {
            refuse_if(self.vat_category.is_some(), "vat_category", code);
            refuse_if(self.vat_percent.is_some(), "vat_percent", code);
            refuse_if(self.exemption_code.is_some(), "exemption_code", code);
        }
        // The number of a line is a `smallint`.
        let too_high = self
            .corrects_line
            .is_some_and(|it| i16::try_from(it).is_err());
        refuse_if(too_high, "corrects_line", ProblemCode::NotFound);
        found
    }
}

impl SavedDraft {
    async fn read(tx: &mut PgConnection, draft: Uuid) -> Result<Option<Self>, sqlx::Error> {
        let draft: Option<Json<Self>> = sqlx::query_scalar("select saved_draft_json($1)")
            .bind(draft)
            .fetch_one(tx)
            .await?;
        Ok(draft.map(|Json(draft)| draft))
    }
}

/// What someone chose to correct in this invoice.
async fn chosen(
    tx: &mut PgConnection,
    content: &DraftContent,
    invoice: Uuid,
) -> Result<Option<NoteCorrection>, sqlx::Error> {
    let kind: Option<String> = sqlx::query_scalar(
        "select kind from series where company_id = current_company() and id = $1",
    )
    .bind(content.series_id)
    .fetch_optional(&mut *tx)
    .await?;
    let invoice = Correctable::read(tx, invoice).await?;
    Ok(kind
        .zip(invoice)
        .and_then(|(kind, invoice)| NoteCorrection::from_draft(content, &kind, &invoice)))
}

/// Why there is no such draft.
pub(crate) async fn missing(tx: &mut PgConnection, draft: Uuid) -> Result<DraftError, sqlx::Error> {
    let fate: Option<String> = sqlx::query_scalar("select draft_fate($1)")
        .bind(draft)
        .fetch_one(tx)
        .await?;
    Ok(match fate.as_deref() {
        Some("issued") => DraftError::Issued,
        Some(_) => DraftError::Deleted,
        None => DraftError::Other(IssueError::NotFound),
    })
}

/// Locks a draft, if it's still the one that someone had. Nobody else can save it, delete it or issue
/// it until the end of the transaction.
async fn lock(tx: &mut PgConnection, draft: Uuid, revision: i64) -> Result<(), DraftError> {
    let current: Option<i64> = sqlx::query_scalar(
        "select revision from drafts where company_id = current_company() and id = $1 for update",
    )
    .bind(draft)
    .fetch_optional(&mut *tx)
    .await?;
    if current == Some(revision) {
        return Ok(());
    }
    // The lock is still there, so it's the same one.
    match SavedDraft::read(tx, draft).await? {
        Some(saved) => Err(DraftError::Changed(Box::new(saved))),
        None => Err(missing(tx, draft).await?),
    }
}

impl Issuer {
    /// Creates a draft, or saves it again. It can be incomplete, and it can be saved while the company
    /// is stopped, so that nobody loses what they wrote.
    ///
    /// Asking twice for the same gives the draft as it is, so whoever doesn't get an answer can ask
    /// again. Saving one that someone else saved in the meantime is refused, and gives that one. A draft
    /// that was deleted or issued never comes back.
    ///
    /// The draft of a note never becomes an invoice, because it would lose what it corrects, and an invoice
    /// never becomes a note.
    pub async fn save_draft(&self, request: SaveDraft<'_>) -> Result<SavedDraft, DraftError> {
        let SaveDraft {
            company,
            session,
            draft,
            revision,
            content,
        } = request;
        let (tx, code) = begin_to_write(&self.pool, company, session).await?;
        Self::save(tx, &code, draft, revision, content).await
    }

    /// The same, for whoever already started. `code` is of whoever saves it.
    pub(crate) async fn save(
        mut tx: Transaction<'static, Postgres>,
        code: &str,
        draft: Uuid,
        revision: Option<i64>,
        content: &DraftContent,
    ) -> Result<SavedDraft, DraftError> {
        let saved = Self::keep(&mut tx, code, draft, revision, content).await?;
        finish_writing(tx).await?;
        Ok(saved)
    }

    /// The same, for whoever has more to do before saving it.
    pub(crate) async fn keep(
        tx: &mut PgConnection,
        code: &str,
        draft: Uuid,
        revision: Option<i64>,
        content: &DraftContent,
    ) -> Result<SavedDraft, DraftError> {
        let content = content.as_saved().map_err(DraftError::Invalid)?;
        if let Some(revision) = revision {
            match lock(tx, draft, revision).await {
                // The same person already saved this.
                Err(DraftError::Changed(saved))
                    if revision < saved.revision
                        && saved.changed_by == Some(Actor::Person(code.into()))
                        && saved.content == content =>
                {
                    return Ok(*saved);
                }
                result => result?,
            }
            let is_note: bool = sqlx::query_scalar(
                "select corrects_document_id is not null from drafts
                 where company_id = current_company() and id = $1",
            )
            .bind(draft)
            .fetch_one(&mut *tx)
            .await?;
            if is_note != content.corrects.is_some() {
                let problem = FieldProblem::anywhere(ProblemCode::OtherDraft);
                return Err(DraftError::Invalid(vec![problem]));
            }
        }
        let problems = content.missing_references(tx).await?;
        if !problems.is_empty() {
            return Err(DraftError::Invalid(problems));
        }
        let statement = match revision {
            None => {
                "insert into drafts (company_id, id, series_id, date, customer_id, final_consumer,
                         corrects_document_id, correction_reason, price_without_vat,
                         waives_withholding)
                     values (current_company(), $1, $2, $3::text::date, $4, $5, $6, $7, $8, $9)
                     on conflict (company_id, id) do nothing"
            }
            // Before the lines, as issuing does. Triggers change the revision and who saved it.
            Some(_) => {
                "update drafts set series_id = $2, date = $3::text::date, customer_id = $4,
                         final_consumer = $5, corrects_document_id = $6, correction_reason = $7,
                         price_without_vat = $8, waives_withholding = $9
                     where company_id = current_company() and id = $1"
            }
        };
        let correction = content.corrects.as_ref();
        let done = sqlx::query(statement)
            .bind(draft)
            .bind(content.series_id)
            .bind(&content.date)
            .bind(match content.customer {
                CustomerChoice::Record(customer) => Some(customer),
                CustomerChoice::Missing | CustomerChoice::FinalConsumer => None,
            })
            .bind(content.customer == CustomerChoice::FinalConsumer)
            .bind(correction.map(|it| it.invoice_id))
            .bind(correction.and_then(|it| it.reason.as_deref()))
            .bind(correction.is_some_and(|it| it.price_without_vat))
            .bind(content.paid.waives_withholding)
            .execute(&mut *tx)
            .await?;
        if done.rows_affected() == 0 {
            // Someone already created it, maybe with this same request.
            return match SavedDraft::read(tx, draft).await? {
                Some(saved) if saved.content == content => Ok(saved),
                Some(saved) => Err(DraftError::Changed(Box::new(saved))),
                None => Err(missing(tx, draft).await?),
            };
        }
        if revision.is_some() {
            for table in [
                "delete from draft_lines where company_id = current_company() and draft_id = $1",
                "delete from draft_payments where company_id = current_company() and draft_id = $1",
                "delete from draft_withholdings
                 where company_id = current_company() and draft_id = $1",
            ] {
                sqlx::query(table).bind(draft).execute(&mut *tx).await?;
            }
        }
        content.insert_lines(tx, draft).await?;
        content.paid.insert(tx, draft).await?;
        let saved = SavedDraft::read(tx, draft).await?;
        saved.ok_or(DraftError::Other(IssueError::NotFound))
    }

    /// A draft, for someone to go on writing it or to review it before issuing. A note shows its
    /// invoice, so a change there stops the company here too.
    pub async fn open_draft(
        &self,
        company: Uuid,
        session: &Session,
        draft: Uuid,
    ) -> Result<OpenDraft, DraftError> {
        let (_, open) = self.review(company, session, draft).await?;
        Ok(open)
    }

    /// The same, for whoever goes on in the same transaction.
    pub(crate) async fn review(
        &self,
        company: Uuid,
        session: &Session,
        draft: Uuid,
    ) -> Result<(Transaction<'static, Postgres>, OpenDraft), DraftError> {
        // Someone can issue another note of the same invoice in the meantime. With one half from before it and the other
        // from after, what is left of the invoice would be an amount that it never had.
        let mut tx = snapshot(&self.pool, company).await?;
        set_session(&mut tx, session).await?;
        self.review_in(tx, company, session, draft).await
    }

    /// The same, for whoever already started.
    pub(crate) async fn review_in(
        &self,
        mut tx: Transaction<'static, Postgres>,
        company: Uuid,
        session: &Session,
        draft: Uuid,
    ) -> Result<(Transaction<'static, Postgres>, OpenDraft), DraftError> {
        let invoice: Option<Option<Uuid>> = sqlx::query_scalar(
            "select corrects_document_id from drafts
             where company_id = current_company() and id = $1",
        )
        .bind(draft)
        .fetch_optional(&mut *tx)
        .await?;
        // Before reading the draft, for the same reason as in `check_corrected`.
        if let Some(Some(invoice)) = invoice
            && let Err(problem) = self.check_related(&mut tx, invoice).await?
        {
            return Err(self
                .refuse_apart(tx, company, session, problem)
                .await?
                .into());
        }
        // Together, or the fingerprint could be of what someone else saved in between.
        let row =
            sqlx::query("select saved_draft_json($1) as saved, shown_draft_json($1) as shown")
                .bind(draft)
                .fetch_one(&mut *tx)
                .await?;
        let saved: Option<Json<SavedDraft>> = row.try_get("saved")?;
        let shown: Option<Json<Draft>> = row.try_get("shown")?;
        match (saved, shown) {
            (Some(Json(saved)), Some(Json(mut shown))) => {
                shown.read_so_far(&mut tx).await?;
                let correction = match invoice.flatten() {
                    Some(invoice) => chosen(&mut tx, &saved.content, invoice).await?,
                    None => None,
                };
                let open = OpenDraft {
                    saved,
                    shown,
                    correction,
                };
                Ok((tx, open))
            }
            _ => Err(missing(&mut tx, draft).await?),
        }
    }

    /// Deletes a draft, if it's still the one that someone had. Deleting it again changes nothing.
    pub async fn delete_draft(
        &self,
        company: Uuid,
        session: &Session,
        draft: Uuid,
        revision: i64,
    ) -> Result<(), DraftError> {
        let (mut tx, _) = begin_to_write(&self.pool, company, session).await?;
        match lock(&mut tx, draft, revision).await {
            Err(DraftError::Deleted) => return Ok(()),
            result => result?,
        }
        sqlx::query("delete from drafts where company_id = current_company() and id = $1")
            .bind(draft)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(())
    }
}
