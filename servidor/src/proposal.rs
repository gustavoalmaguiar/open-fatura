// SPDX-License-Identifier: AGPL-3.0-or-later
//! What a new line with a product probably has, for whoever writes a draft to see and to change. Nothing here goes
//! to a document by itself.

use crate::access::Session;
use crate::issue::{IssueError, Issuer};
use crate::list::DocumentReference;
use crate::problem::{FieldProblem, ProblemCode, date, decimal};
use crate::writing::{DraftError, begin_to_write};
use open_fatura_motor::{Decimal, ExemptionReason, TaxRegion, VatCategory, vat_rate};
use serde::{Deserialize, Serialize};
use sqlx::AssertSqlSafe;
use sqlx::postgres::PgConnection;
use sqlx::types::Json;
use std::collections::HashMap;
use uuid::Uuid;

/// What a product usually has, in its record. Each part can be missing.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct UsualTerms {
    /// Without VAT.
    pub unit_price: Option<String>,
    /// `TaxCode` in SAF-T, or `NS`. The percentage isn't kept, because it depends on the day and on the region.
    pub vat_category: Option<String>,
    /// Only without VAT, and then it's needed (Despacho n.º 8632/2014, 3.2.6). Never one that depends on who buys,
    /// such as a reverse charge.
    pub exemption_code: Option<String>,
}

impl UsualTerms {
    /// The same terms as the database gives them back.
    pub(crate) fn as_saved(&self) -> Self {
        let price = self.unit_price.as_deref();
        let price = price.map(|it| decimal(it).map_or(it.to_string(), in_text));
        Self {
            unit_price: price,
            ..self.clone()
        }
    }

    /// What no line could have.
    pub(crate) fn problems(&self) -> Vec<FieldProblem> {
        let mut found = Vec::new();
        match self.unit_price.as_deref().map(decimal) {
            Some(Err(code)) => found.push(FieldProblem::new(code, "product.usual.unit_price")),
            Some(Ok(price)) if price < Decimal::ZERO => found.push(FieldProblem::new(
                ProblemCode::Negative,
                "product.usual.unit_price",
            )),
            _ => {}
        }
        let category = self.vat_category.as_deref();
        let known = category.map(VatCategory::from_code);
        if known == Some(None) {
            found.push(FieldProblem::new(
                ProblemCode::Invalid,
                "product.usual.vat_category",
            ));
        }
        let has_vat = known.flatten().is_none_or(VatCategory::is_taxed);
        let reason = self.exemption_code.as_deref();
        let code = match reason.map(ExemptionReason::from_code) {
            None if !has_vat => Some(ProblemCode::Required),
            Some(None) => Some(ProblemCode::Invalid),
            // Also without a category. If that one is wrong, one problem is enough.
            Some(_) if has_vat && known != Some(None) => Some(ProblemCode::OnlyWithoutVat),
            Some(Some(it)) if it.is_margin_scheme() => Some(ProblemCode::MarginScheme),
            // It would be there for everyone, also for a final consumer.
            Some(Some(it)) if it.depends_on_customer() => Some(ProblemCode::DependsOnCustomer),
            _ => None,
        };
        found.extend(code.map(|it| FieldProblem::new(it, "product.usual.exemption_code")));
        found
    }
}

/// As short as it can be, so that `50` and `50.00` are the same.
fn in_text(amount: Decimal) -> String {
    amount.normalize().to_string()
}

/// Asks what a line probably has.
#[derive(Debug, Clone, Copy)]
pub struct ProposalRequest<'a> {
    pub company: Uuid,
    pub session: &'a Session,
    pub product: Uuid,
    /// `None` for a final consumer, or if nobody chose one yet. What another final consumer paid says nothing.
    pub customer: Option<Uuid>,
    /// The one of the document, as `YYYY-MM-DD`, which decides if a reason for not having VAT still applies, as in
    /// [`Issuer::check_draft`]. `None` for today, where the company is.
    pub date: Option<&'a str>,
    /// When the goods were sent or the service was provided, which decides the rate (Código do IVA, article 18(9)).
    /// `None` for the date of the document.
    pub tax_point_date: Option<&'a str>,
}

/// A company only has a few connections, and each request keeps one. Whoever has more lines asks again for the rest.
const MOST_AT_ONCE: usize = 200;

/// Asks the same for several lines at once, as when the customer of a draft changes.
#[derive(Debug, Clone, Copy)]
pub struct ProposalsRequest<'a> {
    pub company: Uuid,
    pub session: &'a Session,
    pub customer: Option<Uuid>,
    pub date: Option<&'a str>,
    /// Up to 200.
    pub lines: &'a [LineToPropose],
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineToPropose {
    pub product: Uuid,
    /// As in [`ProposalRequest`].
    pub tax_point_date: Option<String>,
}

/// Where a proposal comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProposalSource {
    /// The last sale to the customer.
    LastSale,
    /// The record of the product.
    Record,
}

/// What a line probably has. Whoever writes it sees where each part comes from, and what the other source says.
///
/// Each list is empty if nobody knows, and has one if there is no doubt. With two, the record changed after the
/// last sale and says something else, and only a person knows if it's also for this customer. The next sale is
/// then the newest, so nobody is asked twice. The last sale comes first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineProposal {
    /// The one of the document.
    pub date: String,
    /// The day that the rate is for.
    pub tax_point_date: String,
    pub prices: Vec<ProposedPrice>,
    /// Without the ones whose reason for not having VAT doesn't apply on that date.
    pub vat: Vec<ProposedVat>,
    /// The reason that would be there, if it doesn't apply on that date. `None` if the proposal is the same without
    /// it.
    pub ended_exemption: Option<String>,
    pub usual: UsualTerms,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProposedPrice {
    pub source: ProposalSource,
    pub unit_price: String,
    /// Where it comes from. `None` if it's the record.
    pub sale: Option<LastSale>,
    /// The day when the record stopped saying another price, where the company is. `None` if it never said another,
    /// because nobody keeps when it was first filled in, and `None` if it comes from a sale.
    pub changed_on: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProposedVat {
    pub source: ProposalSource,
    pub tax_region: String,
    pub vat_category: String,
    /// The one of the day. `None` for another country, and for days older than the rates that we know.
    pub vat_percent: Option<String>,
    /// The table only says until when the law had it. Whether it's still for this company, this customer and this
    /// sale is something that a person has to confirm.
    pub exemption_code: Option<String>,
    /// What the document would say, for the screen to ask about it.
    pub exemption_mention: Option<String>,
    /// Where it comes from, which can be a newer sale than the one of the price: one with another price, or for
    /// free, still says which VAT the customer has. `None` if it's the record.
    pub sale: Option<LastSale>,
    /// As in a price, and never the same day just because the price changed.
    pub changed_on: Option<String>,
}

/// The last sale of a product to a customer that still stands. A note may have corrected its VAT, and then this is
/// the right one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LastSale {
    pub document: DocumentReference,
    pub date: String,
    /// So that a price for a thousand units isn't taken for the one of a single unit.
    pub quantity: String,
    /// Of the invoice. The product may have another one now, and then its price isn't proposed.
    pub unit: String,
    /// Before the discount, which is never part of the proposal: the screen can offer it.
    pub unit_price: String,
    pub discount_percent: String,
    pub tax_region: String,
    pub vat_category: String,
    pub vat_percent: String,
    pub exemption_code: Option<String>,
}

/// What the database knows.
#[derive(Deserialize)]
struct Known {
    product: Uuid,
    today: String,
    time_zone: String,
    unit: String,
    usual: UsualTerms,
    /// The last one whose price is a guide for the next.
    price_sale: Option<LastSale>,
    vat_sale: Option<LastSale>,
    /// Whether someone changed the record after each of them.
    price_is_newer: bool,
    vat_is_newer: bool,
    /// The days of those changes, where the company is.
    price_changed_on: Option<String>,
    vat_changed_on: Option<String>,
}

/// A sale, from the row with this name.
fn sale_json(row: &str) -> String {
    format!(
        "case when {row}.document_id is not null then jsonb_build_object(
            'document', jsonb_build_object(
                'id', {row}.document_id, 'document_number', {row}.document_number
            ),
            'date', {row}.document_date,
            'quantity', {row}.quantity::text,
            'unit', {row}.unit,
            'unit_price', {row}.unit_price::text,
            'discount_percent', {row}.discount_percent::text,
            'tax_region', {row}.tax_region,
            'vat_category', {row}.vat_category,
            'vat_percent', {row}.vat_percent::text,
            'exemption_code', {row}.exemption_code
        ) end"
    )
}

fn read() -> String {
    format!(
        "select jsonb_build_object(
            'product', p.id,
            'today', to_char(statement_timestamp() at time zone c.time_zone, 'YYYY-MM-DD'),
            'time_zone', c.time_zone,
            'unit', p.unit,
            'usual', jsonb_build_object('unit_price', p.usual_price::text,
                'vat_category', p.usual_vat_category, 'exemption_code', p.usual_exemption_code),
            -- Documents have no fractions of a second.
            'price_is_newer', coalesce(
                date_trunc('second', p.usual_price_since) > of_price.saved_at, false
            ),
            'vat_is_newer', coalesce(
                date_trunc('second', p.usual_vat_since) > of_vat.vat_since, false
            ),
            'price_changed_on',
                to_char(p.usual_price_since at time zone c.time_zone, 'YYYY-MM-DD'),
            'vat_changed_on',
                to_char(p.usual_vat_since at time zone c.time_zone, 'YYYY-MM-DD'),
            'price_sale', {},
            'vat_sale', {}
        )
        from companies c
            join products p on p.company_id = current_company() and p.id = any($1)
            left join lateral last_sale(p.id, $2, true, $3) of_price on true
            left join lateral last_sale(p.id, $2, false, $3) of_vat on true
        where c.id = current_company() and ($2 is null or exists (
            select from customers where company_id = current_company() and id = $2
        ))",
        sale_json("of_price"),
        sale_json("of_vat")
    )
}

/// Where the company is, which is where its sales usually pay VAT. Whoever writes the line can choose another.
fn home_region(time_zone: &str) -> TaxRegion {
    match time_zone {
        "Atlantic/Azores" => TaxRegion::AZORES,
        "Atlantic/Madeira" => TaxRegion::MADEIRA,
        _ => TaxRegion::MAINLAND,
    }
}

/// Which sources have something to say, with the last sale first.
fn sources(has_sale: bool, has_record: bool, both: bool) -> Vec<ProposalSource> {
    match (has_sale, has_record) {
        (true, true) if both => vec![ProposalSource::LastSale, ProposalSource::Record],
        (true, _) => vec![ProposalSource::LastSale],
        (false, true) => vec![ProposalSource::Record],
        (false, false) => Vec::new(),
    }
}

impl Known {
    /// About each of the products that the company has. None if it doesn't have the customer.
    async fn read(
        tx: &mut PgConnection,
        products: &[Uuid],
        customer: Option<Uuid>,
    ) -> Result<HashMap<Uuid, Self>, sqlx::Error> {
        let customer_reasons: Vec<_> = ExemptionReason::all()
            .filter(|it| it.depends_on_customer())
            .map(ExemptionReason::code)
            .collect();
        // Safe, because all of it is written here.
        let known: Vec<Json<Self>> = sqlx::query_scalar(AssertSqlSafe(read()))
            .bind(products)
            .bind(customer)
            .bind(customer_reasons)
            .fetch_all(tx)
            .await?;
        Ok(known.into_iter().map(|Json(it)| (it.product, it)).collect())
    }

    fn proposal(&self, date: Option<&str>, tax_point_date: Option<&str>) -> LineProposal {
        let date = date.unwrap_or(&self.today).to_string();
        let tax_point_date = tax_point_date.unwrap_or(&date).to_string();
        let (vat, ended_exemption) = self.vat(&date, &tax_point_date);
        LineProposal {
            prices: self.prices(),
            vat,
            ended_exemption,
            usual: self.usual.clone(),
            date,
            tax_point_date,
        }
    }

    fn prices(&self) -> Vec<ProposedPrice> {
        let sale = self.price_sale.as_ref().filter(|it| it.unit == self.unit);
        let last = sale.map(|it| &it.unit_price);
        let record = self.usual.unit_price.as_ref();
        // What this customer pays may be something that was agreed with them.
        let differ = last.zip(record).is_some_and(|(a, b)| !is_same(a, b));
        let both = self.price_is_newer && differ;
        let from = sources(last.is_some(), record.is_some(), both);
        let price = |source| {
            let (price, sale, changed_on) = match source {
                ProposalSource::LastSale => (last, sale, None),
                ProposalSource::Record => (record, None, self.price_changed_on.clone()),
            };
            Some(ProposedPrice {
                source,
                unit_price: price?.clone(),
                sale: sale.cloned(),
                changed_on,
            })
        };
        from.into_iter().filter_map(price).collect()
    }

    /// Also the reason that doesn't apply on that date, if that's why the proposal is another one, or none.
    fn vat(&self, date: &str, tax_point_date: &str) -> (Vec<ProposedVat>, Option<String>) {
        // What it says, or the reason that ended.
        let on_date = |category: &str, code: Option<&String>| {
            let reason = code.and_then(|it| ExemptionReason::from_code(it));
            match reason {
                Some(it) if !it.is_valid_on(date) => Err(it.code().to_string()),
                _ => Ok((category.to_string(), reason)),
            }
        };
        let sale = self.vat_sale.as_ref();
        let last = sale.map(|it| on_date(&it.vat_category, it.exemption_code.as_ref()));
        let record = self.usual.vat_category.as_ref();
        let record = record.map(|it| on_date(it, self.usual.exemption_code.as_ref()));

        // The record can only say something about the product.
        let is_theirs = matches!(
            &last,
            Some(Ok((_, Some(reason)))) if reason.depends_on_customer()
        );
        // Nobody's rate changes in silence.
        let both = self.vat_is_newer && !is_theirs && last != record;
        let ended = match (&last, &record) {
            (Some(Err(code)), _) | (None, Some(Err(code))) => Some(code.clone()),
            // If the last sale already answered, an old record is nobody's problem.
            (Some(Ok(_)), Some(Err(code))) if both => Some(code.clone()),
            _ => None,
        };
        let (last, record) = (last.and_then(Result::ok), record.and_then(Result::ok));
        // It depends on where the customer is, and never on the product.
        let region = sale.map_or(home_region(&self.time_zone).code(), |it| &it.tax_region);
        let vat = |source| {
            let ((category, reason), sale, changed_on) = match source {
                ProposalSource::LastSale => (last.clone()?, sale, None),
                ProposalSource::Record => (record.clone()?, None, self.vat_changed_on.clone()),
            };
            let percent = TaxRegion::from_code(region)
                .zip(VatCategory::from_code(&category))
                .and_then(|(region, category)| vat_rate(region, category, tax_point_date));
            Some(ProposedVat {
                source,
                tax_region: region.into(),
                vat_category: category,
                vat_percent: percent.map(in_text),
                exemption_code: reason.map(|it| it.code().into()),
                exemption_mention: reason.map(|it| it.mention().into()),
                sale: sale.cloned(),
                changed_on,
            })
        };
        let from = sources(last.is_some(), record.is_some(), both);
        (from.into_iter().filter_map(vat).collect(), ended)
    }
}

/// Documents keep a price as it was written, and records as short as it can be.
fn is_same(one: &str, other: &str) -> bool {
    one == other || decimal(one).is_ok_and(|one| decimal(other) == Ok(one))
}

impl Issuer {
    /// What a new line with a product probably has. Only for whoever can write it.
    pub async fn propose_line(
        &self,
        request: ProposalRequest<'_>,
    ) -> Result<LineProposal, IssueError> {
        for (field, day) in [
            ("date", request.date),
            ("tax_point_date", request.tax_point_date),
        ] {
            if day.is_some_and(|it| date(it).is_err()) {
                return Err(IssueError::InvalidDay(field));
            }
        }
        let (mut tx, _) = begin_to_write(&self.pool, request.company, request.session).await?;
        let known = Known::read(&mut tx, &[request.product], request.customer).await?;
        let known = known.get(&request.product).ok_or(IssueError::NotFound)?;
        Ok(known.proposal(request.date, request.tax_point_date))
    }

    /// The same as [`Self::propose_line`] for each of the lines, in the same order, all from the same moment. A product
    /// can be there more than once. If one of them doesn't exist, it says which, and proposes nothing.
    pub async fn propose_lines(
        &self,
        request: ProposalsRequest<'_>,
    ) -> Result<Vec<LineProposal>, DraftError> {
        let lines = request.lines;
        let is_wrong = |day: Option<&str>| day.and_then(|it| date(it).err());
        let mut problems: Vec<_> = is_wrong(request.date)
            .map(|code| FieldProblem::new(code, "date"))
            .into_iter()
            .collect();
        if lines.len() > MOST_AT_ONCE {
            problems.push(FieldProblem::new(ProblemCode::TooManyAtOnce, "lines"));
            return Err(DraftError::Invalid(problems));
        }
        for (number, line) in (1..).zip(lines) {
            let wrong = is_wrong(line.tax_point_date.as_deref());
            let wrong = wrong.map(|code| FieldProblem::new(code, "tax_point_date"));
            problems.extend(wrong.map(|it| it.in_line(number)));
        }
        if !problems.is_empty() {
            return Err(DraftError::Invalid(problems));
        }
        let (mut tx, _) = begin_to_write(&self.pool, request.company, request.session).await?;
        let has_customer: bool = sqlx::query_scalar(
            "select $1 is null or exists (
                 select from customers where company_id = current_company() and id = $1
             )",
        )
        .bind(request.customer)
        .fetch_one(&mut *tx)
        .await?;
        if !has_customer {
            let problem = FieldProblem::new(ProblemCode::NotFound, "customer_id");
            return Err(DraftError::Invalid(vec![problem]));
        }
        let products: Vec<_> = lines.iter().map(|it| it.product).collect();
        let known = Known::read(&mut tx, &products, request.customer).await?;
        let mut proposals = Vec::with_capacity(lines.len());
        for (number, line) in (1..).zip(lines) {
            match known.get(&line.product) {
                Some(it) => {
                    proposals.push(it.proposal(request.date, line.tax_point_date.as_deref()));
                }
                None => {
                    let missing = FieldProblem::new(ProblemCode::NotFound, "product_id");
                    problems.push(missing.in_line(number));
                }
            }
        }
        if problems.is_empty() {
            Ok(proposals)
        } else {
            Err(DraftError::Invalid(problems))
        }
    }
}
