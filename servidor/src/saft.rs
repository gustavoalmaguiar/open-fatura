// SPDX-License-Identifier: AGPL-3.0-or-later
//! Writes the SAF-T file of a company, from the documents as they were issued.
//!
//! Law: Portaria n.º 302/2016, annex I. The numbers in the comments are its field numbers.

use crate::access::{Session, begin_for, set_session};
use crate::cancel::Cancellation;
use crate::document::{Document, MotorLine, sha256};
use crate::integrity::{Reach, check_snapshot, snapshot};
use crate::issue::{FINAL_CONSUMER_NIF, IssueError, Issuer, refuse_newer};
use crate::mode::Mode;
use crate::receipt::{Receipt, ReceiptCancellation, ReceiptPayment, payments_in_saft};
use crate::rows::Rows;
use open_fatura_motor::saft::{self, ReceiptsSummary};
use open_fatura_motor::saft::{
    Address, Customer, Header, Invoice, InvoiceLine, InvoiceStatus, Product, ProductType,
    Reference, SaftError, SaftWriter, SalesSummary, StatusChange, TaxTableEntry,
};
use open_fatura_motor::{Decimal, ExemptionReason, TaxRegion, Totals, VatCategory, parse_decimal};
use serde_json::json;
use sqlx::postgres::{PgConnection, PgRow};
use sqlx::types::Json;
use sqlx::{AssertSqlSafe, Row};
use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufWriter, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use uuid::Uuid;

/// How many rows each query reads. Only one document is in memory at a time.
const PAGE: i64 = 1000;

/// What a file covers: a year, or a whole month if the year is too big (annex I, 1(c) and 1(i), and
/// AT, frequently asked question 2740). Whoever exports can't leave anything else out (Despacho n.º
/// 8632/2014, 2.6.4 and 3.3.1).
///
/// The fiscal year is the calendar year. Companies with another one aren't supported yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Period {
    Year(u16),
    Month { year: u16, month: u8 },
}

impl Period {
    fn year(self) -> u16 {
        match self {
            Self::Year(year) | Self::Month { year, .. } => year,
        }
    }

    /// The first day, and how long it lasts. `None` if there is no such period in SAF-T, which
    /// starts in 2000.
    fn start(self) -> Option<(String, &'static str)> {
        let (month, length) = match self {
            Self::Year(_) => (1, "1 year"),
            Self::Month { month, .. } => (month, "1 month"),
        };
        let exists = (2000..=9999).contains(&self.year()) && (1..=12).contains(&month);
        exists.then(|| (format!("{}-{month:02}-01", self.year()), length))
    }
}

/// What to export, who asks for it and where to write it.
#[derive(Debug, Clone, Copy)]
pub struct ExportRequest<'a> {
    pub company: Uuid,
    /// Of an administrator of the company, or of someone who only reads. It can end while the file is being written, but then the
    /// export isn't in the log and there is no file.
    pub session: &'a Session,
    pub period: Period,
    /// If there is already a file here, the new one takes its place once it's complete.
    pub path: &'a Path,
}

/// A file that is complete and in its place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Export {
    pub start_date: String,
    /// The end of the period, or the day of the export if it comes first.
    pub end_date: String,
    /// Invoices and their notes, cancelled ones included.
    pub documents: u64,
    /// Cancelled ones included.
    pub receipts: u64,
}

impl Issuer {
    /// Writes the SAF-T file of a period, with every document of the company.
    ///
    /// First it checks everything, as [`Checker::verify`](crate::Checker::verify) does. If something
    /// was changed, the company stops and there is no file. The check and the file see the database at
    /// the same moment, even if others go on issuing.
    ///
    /// The file only gets its name when it's complete. Nobody waits for it to be on the disk, which would keep a thread
    /// and slow Postgres down: if the machine fails, ask again. Until then it ends in `.partial`, and it's
    /// deleted if anything fails. One that is still there belongs to an export that is running, or to
    /// a program that died.
    ///
    /// Only for training documents. The header has whoever makes the program, as the documents do
    /// (docs/duvidas-at.md, 6.2). When there are real ones, it has to be the company.
    pub async fn export_saft(&self, request: ExportRequest<'_>) -> Result<Export, IssueError> {
        let ExportRequest {
            company,
            session,
            path,
            ..
        } = request;
        let mut tx = snapshot(&self.pool, company).await?;
        set_session(&mut tx, session).await?;
        let scope = Scope::read(&mut tx, request).await?;
        // The file could leave out something that this version doesn't know.
        refuse_newer(&mut tx).await?;
        // The header would be blank.
        if !self.producer.is_known() {
            return Err(IssueError::NoProducer);
        }
        let checked = check_snapshot(&self.keys, tx, Reach::Company).await;
        let mut tx = match checked {
            Ok(tx) => tx,
            Err(found) => {
                // If the session ended, nothing stops the company here. The daily check does it.
                let tx = begin_for(&self.pool, company, session).await?;
                found.stop(tx, company).await?;
                return Err(IssueError::Stopped);
            }
        };
        // A month can have only receipts, of invoices from the month before.
        let anything = "select exists (
            select from documents
            where company_id = current_company() and date between $1::date and $2::date
        ) or exists (
            select from receipts
            where company_id = current_company() and date between $1::date and $2::date
        )";
        if !sqlx::query_scalar(anything)
            .bind(&scope.start_date)
            .bind(&scope.end_date)
            .fetch_one(&mut *tx)
            .await?
        {
            return Err(IssueError::NothingToExport);
        }
        let mode = Mode::of_company(&mut tx).await?;
        let partial = Partial::create(path, scope.id)?;
        let (documents, receipts) = self
            .write_saft(&mut tx, mode, &scope, &partial.file)
            .await?;
        drop(tx);

        // Before the file has its name, so that there is never one that isn't in the log.
        let mut tx = begin_for(&self.pool, company, session).await?;
        // The role may have changed while the file was being written.
        if !sqlx::query_scalar(MAY_EXPORT).fetch_one(&mut *tx).await? {
            return Err(IssueError::NotAllowed);
        }
        let stopped = "select exists (
            select from integrity_failures
            where company_id = current_company() and closed_at is null
        )";
        if sqlx::query_scalar(stopped).fetch_one(&mut *tx).await? {
            return Err(IssueError::Stopped);
        }
        let export = Export {
            start_date: scope.start_date,
            end_date: scope.end_date,
            documents,
            receipts,
        };
        sqlx::query(
            "insert into audit_log (company_id, id, user_code, action, details)
             values ($1, $2, $3, 'exported SAF-T', $4)",
        )
        .bind(company)
        .bind(scope.id)
        .bind(&scope.user_code)
        .bind(Json(json!({
            "start_date": export.start_date,
            "end_date": export.end_date,
            "documents": export.documents,
            "receipts": export.receipts,
        })))
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        partial.finish(path)?;
        Ok(export)
    }

    async fn write_saft(
        &self,
        tx: &mut PgConnection,
        mode: Mode,
        scope: &Scope,
        file: &File,
    ) -> Result<(u64, u64), IssueError> {
        let producer = mode.issuer(&self.producer);
        // The slash separates the two names (1.16).
        let product_id = format!("open-fatura/{}", producer.name.replace('/', "-"));
        let header = Header {
            company_id: &producer.nif,
            nif: &producer.nif,
            company_name: &producer.name,
            address: Address {
                detail: &producer.address,
                city: &producer.city,
                postal_code: &producer.postal_code,
                country: "PT",
            },
            fiscal_year: scope.fiscal_year,
            start_date: &scope.start_date,
            end_date: &scope.end_date,
            date_created: &scope.today,
            producer_nif: &producer.nif,
            certificate: mode.certificate(),
            product_id: &product_id,
            product_version: env!("CARGO_PKG_VERSION"),
            comment: comment(mode.certificate()),
        };
        let mut saft = SaftWriter::new(BufWriter::new(file), &header)?;
        write_customers(tx, scope, &mut saft).await?;
        write_products(tx, scope, &mut saft).await?;
        write_taxes(tx, scope, &mut saft).await?;

        // The totals come before the documents (4.1.1 to 4.1.3), so these are read twice.
        let mut summary = SalesSummary::default();
        let mut documents = 0;
        for_each_document(tx, scope, |listed| {
            let Listed::Here(invoice) = listed else {
                return Ok(());
            };
            documents += 1;
            summary.add(invoice)
        })
        .await?;
        saft.start_invoices(&summary)?;
        for_each_document(tx, scope, |listed| match listed {
            Listed::Here(invoice) => saft.invoice(invoice),
            Listed::Outside { number, date } => saft.recovered_outside(number, date),
        })
        .await?;
        let receipts = write_receipts(tx, scope, &mut saft).await?;
        saft.finish()?;
        Ok((documents, receipts))
    }
}

/// The file can get to someone who never saw the screen, such as an accountant or the AT. It's what the screen says
/// too (docs/contrato.md).
const WITHOUT_CERTIFICATE: &str = "Só para desenvolver, com dados inventados. Não o entregue à AT nem ao \
    contabilista. Os documentos não são faturas.";

/// `HeaderComment` (1.18). It's the only place in the header for anything else that has to be said, such as the time
/// zone of the hours, if it's ever not the one of the company. That goes after this, in the same 255 characters.
fn comment(certificate: u16) -> Option<&'static str> {
    (certificate == 0).then_some(WITHOUT_CERTIFICATE)
}

/// Administrators, and whoever only reads, such as an accountant.
const MAY_EXPORT: &str = "select (current_session()).role in ('admin', 'reader')";

/// What the file covers, and who asked for it.
struct Scope {
    /// Of the export, in the log.
    id: Uuid,
    user_code: String,
    fiscal_year: u16,
    start_date: String,
    end_date: String,
    /// In the time zone of the company, as in the documents.
    today: String,
}

impl Scope {
    fn has(&self, date: &str) -> bool {
        (self.start_date.as_str()..=self.end_date.as_str()).contains(&date)
    }

    async fn read(tx: &mut PgConnection, request: ExportRequest<'_>) -> Result<Self, IssueError> {
        if !sqlx::query_scalar(MAY_EXPORT).fetch_one(&mut *tx).await? {
            return Err(IssueError::NotAllowed);
        }
        let row = sqlx::query(
            "select uuidv7() as id, s.code as user_code, exists (
                 select from integrity_failures
                 where company_id = current_company() and closed_at is null
             ) as stopped,
             to_char(clock_timestamp() at time zone c.time_zone, 'YYYY-MM-DD') as today
             from current_session() s, companies c where c.id = current_company()",
        )
        .fetch_one(&mut *tx)
        .await?;
        let user_code: String = row.try_get("user_code")?;
        if row.try_get("stopped")? {
            return Err(IssueError::Stopped);
        }
        let today: String = row.try_get("today")?;
        let (start_date, length) = request.period.start().ok_or(IssueError::InvalidPeriod)?;
        if start_date > today {
            return Err(IssueError::InvalidPeriod);
        }
        // A period that isn't over ends today (annex I, 1(c)), unless there are documents or receipts
        // with a later date, which someone confirmed (Despacho n.º 8632/2014, 3.4.2).
        let end_date = sqlx::query_scalar(
            "select to_char(least(last, greatest($3::date, (
                 select max(date) from documents
                 where company_id = current_company() and date between $1::date and last
             ), (
                 select max(date) from receipts
                 where company_id = current_company() and date between $1::date and last
             ))), 'YYYY-MM-DD')
             from (select ($1::date + $2::interval - interval '1 day')::date as last) as period",
        )
        .bind(&start_date)
        .bind(length)
        .bind(&today)
        .fetch_one(tx)
        .await?;
        Ok(Self {
            id: row.try_get("id")?,
            user_code,
            fiscal_year: request.period.year(),
            start_date,
            end_date,
            today,
        })
    }

    /// The rows of a query over the documents of the period, page by page. `$1` and `$2` are its
    /// first and last day.
    ///
    /// Each query needs a `name` of its own, because the driver keeps the columns of a `fetch` by its
    /// text.
    async fn for_each_row(
        &self,
        tx: &mut PgConnection,
        name: &'static str,
        query: &'static str,
        mut then: impl FnMut(&PgRow) -> Result<(), IssueError>,
    ) -> Result<(), IssueError> {
        // A cursor sorts everything only once. The texts are safe, because the name and the query are
        // always written in the code, and the dates are parameters.
        let declare = format!("declare {name} no scroll cursor for {query}");
        sqlx::query(AssertSqlSafe(declare))
            .bind(&self.start_date)
            .bind(&self.end_date)
            .execute(&mut *tx)
            .await?;
        loop {
            let page = sqlx::query(AssertSqlSafe(format!("fetch {PAGE} from {name}")))
                .fetch_all(&mut *tx)
                .await?;
            if page.is_empty() {
                break;
            }
            page.iter().try_for_each(&mut then)?;
        }
        Ok(())
    }
}

/// Writes the customers with documents or receipts in the period (AT, frequently asked question 2747).
///
/// Whoever has a NIF has one record, with the data of the last invoice that counts. A note or a receipt only repeats what its invoice had, so what matters is when that one was issued,
/// and whether it was cancelled: that may be because of this data. Without a NIF, there is one for each
/// identification in the documents.
async fn write_customers<W: Write>(
    tx: &mut PgConnection,
    scope: &Scope,
    saft: &mut SaftWriter<W>,
) -> Result<(), IssueError> {
    // Which invoice each one repeats is worked out before looking for it, and all of them at once. Otherwise
    // Postgres can read every document of the company for each receipt, because the rules of who sees each row keep
    // it from using the index with a function.
    let query = "with repeated as materialized (
             select id, invoice_of(id) as invoice from documents
             where company_id = current_company() and date between $1::date and $2::date
                 and split_part(document_number, ' ', 1) in ('NC', 'ND')
         ), settled as materialized (
             select r.id, invoice_of(d.id) as invoice, d.date, d.number
             from receipts r
                 join receipt_lines l on l.company_id = current_company() and l.receipt_id = r.id
                 join documents d on d.company_id = current_company() and d.id = l.document_id
             where r.company_id = current_company() and r.date between $1::date and $2::date
         ), received as materialized (
             -- Which one the receipt got its customer from, in the order of `Issuer::issue_receipt`.
             select distinct on (s.id) s.id, s.invoice
             from settled s
                 join documents o on o.company_id = current_company() and o.id = s.invoice
             order by s.id, o.customer_nif = '999999990', o.saved_at desc,
                 s.date desc, s.number desc
         ), emails as (
             -- The one that counts now. No document has it, and it goes in whether or not they accept documents there.
             select distinct on (e.customer_id) e.customer_id, e.email from customer_emails e
             where e.company_id = current_company()
             order by e.customer_id, e.revision desc
         )
         select distinct on (customer_code, customer_nif, identification) customer.*, emails.email
         from (
             select customer_id, customer_code, customer_nif, customer_name, customer_address,
                 customer_city, customer_postal_code, customer_country, id as invoice
             from documents
             where company_id = current_company() and date between $1::date and $2::date
                 and split_part(document_number, ' ', 1) not in ('NC', 'ND')
             union all
             select d.customer_id, d.customer_code, d.customer_nif, d.customer_name, d.customer_address,
                 d.customer_city, d.customer_postal_code, d.customer_country, n.invoice
             from repeated n join documents d on d.company_id = current_company() and d.id = n.id
             union all
             select r.customer_id, r.customer_code, r.customer_nif, r.customer_name, r.customer_address,
                 r.customer_city, r.customer_postal_code, r.customer_country, s.invoice
             from received s join receipts r on r.company_id = current_company() and r.id = s.id
             union all
             -- The other invoices of the receipt, for when that one was cancelled. Without a NIF, another address is
             -- another customer.
             select o.customer_id, o.customer_code, o.customer_nif, o.customer_name, o.customer_address,
                 o.customer_city, o.customer_postal_code, o.customer_country, o.id
             from settled s
                 join receipts r on r.company_id = current_company() and r.id = s.id
                 join documents o on o.company_id = current_company() and o.id = s.invoice
             where (o.customer_code, o.customer_nif) = (r.customer_code, r.customer_nif)
                 and o.customer_nif <> '999999990'
         ) as customer
             join documents i on i.company_id = current_company() and i.id = customer.invoice
             cross join lateral (
                 select case when customer.customer_nif = '999999990' then row(
                     customer.customer_name, customer.customer_address, customer.customer_city,
                     customer.customer_postal_code, customer.customer_country
                 )::text end as identification, exists (
                     select from cancellations
                     where company_id = current_company() and document_id = i.id
                 ) or exists (
                     -- What was wrong in an invoice with another in its place was the customer.
                     select from documents r
                     where r.company_id = current_company() and r.replaces_document_id = i.id
                         and not exists (
                             select from cancellations c
                             where c.company_id = current_company() and c.document_id = r.id
                         )
                 ) as is_cancelled
             ) as about
             left join emails on emails.customer_id = customer.customer_id
         order by customer_code, customer_nif, identification, is_cancelled,
             -- The address of an old duplicate isn't the last one of the customer.
             case when i.recovers_number is null then i.saved_at else i.date::timestamptz end desc, i.id desc";
    scope
        .for_each_row(tx, "customers_of_file", query, |row| {
            let mut customer = Customer {
                id: row.try_get("customer_code")?,
                tax_id: row.try_get("customer_nif")?,
                name: row.try_get("customer_name")?,
                address: Address {
                    detail: row.try_get("customer_address")?,
                    city: row.try_get("customer_city")?,
                    postal_code: row.try_get("customer_postal_code")?,
                    country: row.try_get("customer_country")?,
                },
                email: row.try_get("email")?,
                self_billing: false,
            };
            let id = customer_id(row.try_get("customer_id")?, &customer);
            customer.id = &id;
            Ok(saft.customer(&customer)?)
        })
        .await
}

/// `CustomerID`. It only depends on what's in the document, so an invoice has the same one in every
/// file. It's the code of the customer, but the AT wants another one for each identification
/// without a NIF, such as a name or an address (frequently asked question 2753). Otherwise, an
/// invoice from before the customer had a NIF, or moved, would look as if it was from after.
fn customer_id(id: Option<Uuid>, customer: &Customer<'_>) -> String {
    let Customer {
        id: code,
        name,
        address,
        ..
    } = customer;
    // The generic customer isn't identified at all.
    if id.is_none() || customer.tax_id != FINAL_CONSUMER_NIF {
        return code.to_string();
    }
    let hash = sha256(&[
        code,
        name,
        address.detail,
        address.city,
        address.postal_code,
        address.country,
    ]);
    // SAF-T takes 30 characters. No other customer can have this code, because of `is_generated`.
    let code: String = code.chars().take(13).collect();
    format!("{code}-{}", &hash[..16])
}

/// Whether a code looks like the ones from [`customer_id`]. No document can be issued to a customer
/// with one, or no file could ever have both.
pub(crate) fn is_generated(code: &str) -> bool {
    code.rsplit_once('-').is_some_and(|(_, hash)| {
        hash.len() == 16
            && hash
                .bytes()
                .all(|it| matches!(it, b'0'..=b'9' | b'a'..=b'f'))
    })
}

/// Writes the products in the documents of the period. The type is the one of the last sale that
/// counts, because it can change. The description can't (Despacho n.º 8632/2014, 3.3.5).
async fn write_products<W: Write>(
    tx: &mut PgConnection,
    scope: &Scope,
    saft: &mut SaftWriter<W>,
) -> Result<(), IssueError> {
    let query = "select distinct on (l.product_code) l.product_code, l.product_kind,
             l.product_description
         from documents d
             join document_lines l on l.company_id = current_company() and l.document_id = d.id
             left join cancellations c
                 on c.company_id = current_company() and c.document_id = d.id
         where d.company_id = current_company() and d.date between $1::date and $2::date
         order by l.product_code, c.document_id is not null, l.corrects_line is not null,
             case when d.recovers_number is null then d.saved_at else d.date::timestamptz end desc,
             d.id desc, l.line_number desc";
    scope
        .for_each_row(tx, "products_of_file", query, |row| {
            Ok(saft.product(&product(
                row.try_get("product_kind")?,
                row.try_get("product_code")?,
                row.try_get("product_description")?,
            )?)?)
        })
        .await
}

/// Writes the taxes in the documents of the period. They come from the totals and not from the lines,
/// because a line that corrects only the VAT has two rates, and just one goes in the file.
async fn write_taxes<W: Write>(
    tx: &mut PgConnection,
    scope: &Scope,
    saft: &mut SaftWriter<W>,
) -> Result<(), IssueError> {
    let query =
        "select t.tax_region, t.vat_category, trim_scale(t.vat_percent)::text as vat_percent
         from documents d
             cross join jsonb_to_recordset(d.taxes) as t(
                 tax_region text, vat_category text, vat_percent numeric
             )
         where d.company_id = current_company() and d.date between $1::date and $2::date
         group by 1, 2, trim_scale(t.vat_percent)
         order by 1, 2, trim_scale(t.vat_percent)";
    scope
        .for_each_row(tx, "taxes_of_file", query, |row| {
            let (tax_region, vat_category, vat_percent) = tax(
                row.try_get("tax_region")?,
                row.try_get("vat_category")?,
                row.try_get("vat_percent")?,
            )?;
            Ok(saft.tax(&TaxTableEntry {
                tax_region,
                vat_category,
                vat_percent,
                // As in 2.5.1.3.
                description: match vat_category {
                    VatCategory::Reduced => "Taxa reduzida",
                    VatCategory::Intermediate => "Taxa intermédia",
                    VatCategory::Normal => "Taxa normal",
                    VatCategory::Exempt => "Isenta",
                    VatCategory::NotSubject => "Não sujeição",
                },
            })?)
        })
        .await
}

/// A document of a series, on the way through the ones of the period.
enum Listed<'a> {
    Here(&'a Invoice<'a>),
    /// A recovered one with a date out of the period. The numbers of its series don't follow the dates.
    Outside {
        number: &'a str,
        date: &'a str,
    },
}

/// The number of the original, by the one of the document that took its place. Whatever refers to a recovered document
/// uses the first one, which is what the customer has (Despacho n.º 8632/2014, 2.5.7). The tables keep the second one,
/// because the rules of the notes compare it.
async fn originals(tx: &mut PgConnection) -> Result<BTreeMap<String, String>, sqlx::Error> {
    let all: Vec<(String, String)> = sqlx::query_as(
        "select document_number, recovers_number from documents
         where company_id = current_company() and recovers_number is not null",
    )
    .fetch_all(tx)
    .await?;
    Ok(all.into_iter().collect())
}

fn as_the_customer_has_it(originals: &BTreeMap<String, String>, number: &mut String) {
    if let Some(original) = originals.get(number) {
        number.clone_from(original);
    }
}

/// Goes through the documents of the period, series by series and in order.
async fn for_each_document(
    tx: &mut PgConnection,
    scope: &Scope,
    mut then: impl FnMut(Listed<'_>) -> Result<(), SaftError>,
) -> Result<(), IssueError> {
    let originals = originals(tx).await?;
    // In a series, later numbers never have earlier dates, so these are all the ones in between. Only the ones that
    // recover documents do, so they go from the start.
    let series: Vec<(Uuid, i64, i64)> = sqlx::query_as(
        "select s.id, case when s.recovers is null then d.first else 1 end, d.last
         from series s join (
             select series_id, min(number) as first, max(number) as last from documents
             where company_id = current_company() and date between $1::date and $2::date
             group by series_id
         ) as d on d.series_id = s.id
         where s.company_id = current_company()
         order by s.kind, s.code",
    )
    .bind(&scope.start_date)
    .bind(&scope.end_date)
    .fetch_all(&mut *tx)
    .await?;
    for (series, first, last) in series {
        let mut next = first;
        while next <= last {
            let page = sqlx::query(
                "select (select document from document_read(d)) as document, cancellation_json(c) as cancellation,
                     received.payments
                 from documents d
                     left join cancellations c
                         on c.company_id = current_company() and c.document_id = d.id
                     -- What the receipts that count say that was received for this one, even after the period:
                     -- `Payment` goes whenever, and only when, the database knows it (2783). With several
                     -- documents and several ways of paying, nobody knows which money was for each one
                     -- (docs/duvidas-at.md, 5.16). What was withheld of this one isn't a payment, and stays in the
                     -- receipt: in the invoice it has to be what its QR code says, which was printed without it
                     -- (5.17).
                     cross join lateral (
                         select jsonb_agg(p.payments order by r.saved_at, r.id) as payments
                         from receipt_lines l
                             join receipts r on r.company_id = current_company() and r.id = l.receipt_id
                             cross join lateral (
                                 select not exists (
                                     select from receipt_lines other
                                     where other.company_id = current_company()
                                         and other.receipt_id = r.id and other.document_id <> d.id
                                 ) as is_alone
                             ) a
                             cross join lateral (
                                 select l.amount - coalesce(sum(w.amount), 0.00) as amount
                                 from receipt_withholdings w
                                 where w.company_id = current_company() and w.receipt_id = r.id
                                     and w.document_id = d.id
                             ) of_this
                             cross join lateral (
                                 select coalesce(jsonb_agg(jsonb_build_object(
                                         'mechanism', p.mechanism, 'amount', p.amount::text,
                                         'date', to_char(p.date, 'YYYY-MM-DD')
                                     ) order by p.line_number), '[]') as payments,
                                     jsonb_agg(distinct jsonb_build_object(
                                         'mechanism', p.mechanism, 'amount', of_this.amount::text,
                                         'date', to_char(p.date, 'YYYY-MM-DD')
                                     )) as ways
                                 from receipt_payments p
                                 where p.company_id = current_company() and p.receipt_id = r.id
                             ) paid
                             cross join lateral (
                                 select case when a.is_alone then paid.payments else paid.ways end
                                         as payments
                                 where a.is_alone or jsonb_array_length(paid.ways) = 1 and of_this.amount > 0
                             ) p
                         where l.company_id = current_company() and l.document_id = d.id and not exists (
                             select from receipt_cancellations rc
                             where rc.company_id = current_company() and rc.receipt_id = r.id
                         )
                     ) as received
                 where d.company_id = current_company() and d.series_id = $1
                     and d.number >= $2 and d.number < $2 + $3 and d.number <= $4
                 order by d.number limit all",
            )
            .bind(series)
            .bind(next)
            .bind(PAGE)
            .bind(last)
            .fetch(&mut *tx);
            let mut page = Rows::new(page);
            next += PAGE;
            while let Some(row) = page.next().await? {
                let Json(mut document): Json<Document> = row.try_get("document")?;
                if document.recovers_number.is_some() && !scope.has(&document.date) {
                    then(Listed::Outside {
                        number: &document.document_number,
                        date: &document.date,
                    })?;
                    continue;
                }
                let of_lines = document.lines.iter_mut();
                let corrected = of_lines.filter_map(|line| line.corrects_document_number.as_mut());
                for number in corrected.chain(document.replaces_document_number.as_mut()) {
                    as_the_customer_has_it(&originals, number);
                }
                let cancellation: Option<Json<Cancellation>> = row.try_get("cancellation")?;
                let cancellation = cancellation.map(|Json(cancellation)| cancellation);
                document.customer_code = customer_id(document.customer_id, &document.customer());
                let lines = document.motor_lines()?;
                let totals = document.motor_totals()?;
                let payments: Option<Json<Vec<Vec<ReceiptPayment>>>> = row.try_get("payments")?;
                let payments = payments.map_or_else(Vec::new, |Json(it)| it.concat());
                let payments = payments_in_saft(&payments)?;
                let invoice = |invoice: &Invoice<'_>| {
                    // The ones of an invoice-receipt are its own, and no receipt settles it.
                    let payments = match invoice.payments {
                        [] => &payments,
                        of_itself => of_itself,
                    };
                    then(Listed::Here(&Invoice {
                        payments,
                        ..*invoice
                    }))
                };
                with_invoice(&document, cancellation.as_ref(), &lines, &totals, invoice)?;
            }
        }
    }
    Ok(())
}

/// Writes the receipts of the period, and says how many there are. They have no signature, because SAF-T has no
/// place for it yet (docs/duvidas-at.md, 5.6).
async fn write_receipts<W: Write>(
    tx: &mut PgConnection,
    scope: &Scope,
    saft: &mut SaftWriter<W>,
) -> Result<u64, IssueError> {
    // The totals come first, as with the documents.
    let mut summary = ReceiptsSummary::default();
    let mut receipts = 0;
    for_each_receipt(tx, scope, |receipt| {
        receipts += 1;
        summary.add(receipt)
    })
    .await?;
    if receipts > 0 {
        saft.start_receipts(&summary)?;
        for_each_receipt(tx, scope, |receipt| saft.receipt(receipt)).await?;
    }
    Ok(receipts)
}

/// Goes through the receipts of the period, series by series and in order.
async fn for_each_receipt(
    tx: &mut PgConnection,
    scope: &Scope,
    mut then: impl FnMut(&saft::Receipt<'_>) -> Result<(), SaftError>,
) -> Result<(), IssueError> {
    let originals = originals(tx).await?;
    let series: Vec<(Uuid, i64, i64)> = sqlx::query_as(
        "select s.id, r.first, r.last
         from series s join (
             select series_id, min(number) as first, max(number) as last from receipts
             where company_id = current_company() and date between $1::date and $2::date
             group by series_id
         ) as r on r.series_id = s.id
         where s.company_id = current_company()
         order by s.code",
    )
    .bind(&scope.start_date)
    .bind(&scope.end_date)
    .fetch_all(&mut *tx)
    .await?;
    for (series, first, last) in series {
        let mut next = first;
        while next <= last {
            let page = sqlx::query(
                "select receipt_json(r) as receipt, to_jsonb(c) || jsonb_build_object(
                         'saved_at', epoch(c.saved_at), 'content_hash', encode(c.content_hash, 'hex')
                     ) as cancellation
                 from receipts r
                     left join receipt_cancellations c
                         on c.company_id = current_company() and c.receipt_id = r.id
                 where r.company_id = current_company() and r.series_id = $1
                     and r.number >= $2 and r.number < $2 + $3 and r.number <= $4
                 order by r.number limit all",
            )
            .bind(series)
            .bind(next)
            .bind(PAGE)
            .bind(last)
            .fetch(&mut *tx);
            let mut page = Rows::new(page);
            next += PAGE;
            while let Some(row) = page.next().await? {
                let Json(mut receipt): Json<Receipt> = row.try_get("receipt")?;
                let cancellation: Option<Json<ReceiptCancellation>> =
                    row.try_get("cancellation")?;
                let cancellation = cancellation.map(|Json(cancellation)| cancellation);
                receipt.customer_code = customer_id(receipt.customer_id, &receipt.customer());
                for line in &mut receipt.lines {
                    as_the_customer_has_it(&originals, &mut line.document_number);
                }
                receipt.with_saft(cancellation.as_ref(), &mut then)?;
            }
        }
    }
    Ok(())
}

/// Gives `then` the document as SAF-T has it. It borrows from too many places to be returned.
pub(crate) fn with_invoice<T>(
    document: &Document,
    cancellation: Option<&Cancellation>,
    lines: &[MotorLine],
    totals: &Totals,
    then: impl FnOnce(&Invoice<'_>) -> Result<T, SaftError>,
) -> Result<T, SaftError> {
    let kind = document.kind();
    let references: Vec<_> = document
        .lines
        .iter()
        .map(|line| {
            let number = line.corrects_document_number.as_deref();
            let reason = line.correction_reason.as_deref();
            let corrected = number.map(|number| Reference::Invoice { number, reason });
            corrected.or(document
                .replaced()
                .map(|(number, date)| Reference::Origin { number, date }))
        })
        .collect();
    let mut invoice_lines = Vec::with_capacity(lines.len());
    for ((line, amounts), references) in document.lines.iter().zip(lines).zip(&references) {
        let exemption = line.exemption_code.as_deref();
        invoice_lines.push(InvoiceLine {
            line: amounts.into(),
            product_code: &line.product_code,
            product_description: &line.product_description,
            description: &line.description,
            unit: &line.unit,
            tax_point_date: &line.tax_point_date,
            references: references.as_slice(),
            exemption: exemption
                .map(|code| {
                    ExemptionReason::from_code(code)
                        .ok_or(SaftError::InvalidField("TaxExemptionCode"))
                })
                .transpose()?,
        });
    }
    // A cancelled one keeps them, because nothing changes besides its status (AT, frequently asked question 2798).
    let payments = payments_in_saft(&document.payments)?;
    let withholdings = document.withholdings_in_saft()?;
    then(&Invoice {
        number: &document.document_number,
        atcud: &document.atcud,
        // The date is the one of the last change (AT, frequently asked question 2763).
        status: match cancellation {
            None => StatusChange {
                status: InvoiceStatus::Normal,
                date: &document.system_entry_date,
                reason: None,
                user: &document.user_code,
            },
            Some(cancellation) => StatusChange {
                status: InvoiceStatus::Cancelled,
                date: &cancellation.system_entry_date,
                reason: Some(&cancellation.reason),
                user: &cancellation.user_code,
            },
        },
        // The program has no certificate yet (docs/duvidas-at.md, 6.6).
        signature: None,
        date: &document.date,
        kind: kind.ok_or(SaftError::InvalidField("InvoiceType"))?,
        recovers: document.recovers_number.as_deref(),
        cash_vat: document.cash_vat,
        user: &document.user_code,
        system_entry_date: &document.system_entry_date,
        customer_id: &document.customer_code,
        lines: &invoice_lines,
        totals,
        payments: &payments,
        withholdings: &withholdings,
    })
}

/// The next file, still with another name. It goes away if it never gets the right one.
struct Partial {
    file: File,
    path: PathBuf,
}

impl Partial {
    fn create(path: &Path, id: Uuid) -> io::Result<Self> {
        // Next to the other, because a file only changes its name in a single step within a disk.
        let mut partial = path.as_os_str().to_owned();
        partial.push(format!(".{}.partial", id.simple()));
        let path = PathBuf::from(partial);
        // It has everything about the customers, so nobody else reads it.
        let mut options = OpenOptions::new();
        let file = options
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)?;
        Ok(Self { file, path })
    }

    fn finish(self, path: &Path) -> io::Result<()> {
        fs::rename(&self.path, path)
    }
}

impl Drop for Partial {
    fn drop(&mut self) {
        // After it got its name, there is nothing here to delete.
        let _ = fs::remove_file(&self.path);
    }
}

/// A tax in the types of the engine, from the text in the database.
pub(crate) fn tax(
    region: &str,
    category: &str,
    percent: &str,
) -> Result<(TaxRegion, VatCategory, Decimal), SaftError> {
    Ok((
        TaxRegion::from_code(region).ok_or(SaftError::InvalidField("TaxCountryRegion"))?,
        VatCategory::from_code(category).ok_or(SaftError::InvalidField("TaxCode"))?,
        decimal(percent, "TaxPercentage")?,
    ))
}

pub(crate) fn decimal(value: &str, field: &'static str) -> Result<Decimal, SaftError> {
    parse_decimal(value).ok_or(SaftError::InvalidField(field))
}

/// A product as SAF-T has it. The kind is its code there.
pub(crate) fn product<'a>(
    kind: &str,
    code: &'a str,
    description: &'a str,
) -> Result<Product<'a>, SaftError> {
    let kind = match kind {
        "P" => ProductType::Product,
        "S" => ProductType::Service,
        "O" => ProductType::Other,
        "E" => ProductType::ExciseDuty,
        "I" => ProductType::TaxOrCharge,
        _ => return Err(SaftError::InvalidField("ProductType")),
    };
    Ok(Product {
        kind,
        code,
        description,
        barcode: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// With one, the file is the real thing.
    #[test]
    fn a_certified_program_has_no_warning() {
        assert_eq!(comment(0), Some(WITHOUT_CERTIFICATE));
        assert_eq!(comment(1), None);
    }
}
