// SPDX-License-Identifier: AGPL-3.0-or-later
//! Says everything that is wrong with a draft, without issuing it.
//!
//! Issuing keeps its own checks, and stops at the first one. Each rule in here has the same limits,
//! and at the end the draft goes through what issuing does before signing. So what passes here is
//! issued, unless something changes in between.

use crate::access::Session;
use crate::buyer::{buyer_problems, may_be_private};
use crate::document::{
    DocumentTax, LineAmounts, MotorLine, Settled, base_moves, lines_add_up, settled, totals_add_up,
};
use crate::draft::{Draft, DraftCustomer, DraftLine, added_up};
use crate::integrity::Problem;
use crate::issue::{
    CorrectionError, FINAL_CONSUMER_NIF, IssueError, Issuer, Series, check_qr, descriptions,
    from_a_copy, is_recent,
};
use crate::note::{NoteCorrection, debit_notes};
use crate::paid::{Examined, Sale};
use crate::problem::{FieldProblem, ProblemCode, check_letters, decimal, text_in};
use crate::reading::InvoiceAfter;
use crate::records::{customer_problems, customer_warnings, product_problems};
use crate::warning::{DocumentWarning, free_lines, unusual_rates};
use crate::writing::{DraftContent, DraftError, LineContent, OpenDraft};
use open_fatura_motor::saft::{InvoiceType, SaftError};
use open_fatura_motor::{
    Decimal, ExemptionReason, NumberingError, TaxRegion, Totals, TotalsError, VatCategory, is_date,
    line_net, parse_decimal, to_cents, totals, vat_left_out,
};
use serde::Serialize;
use sqlx::postgres::PgConnection;
use sqlx::{Executor, Postgres, Row, Transaction};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use uuid::Uuid;

/// A draft, and what someone has to know before issuing it. It has no number and no signature, and it
/// isn't for the customer (Despacho n.º 8632/2014, 1.10).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DraftCheck {
    pub draft: OpenDraft,
    /// Everything that keeps it from being issued. If it's empty, issuing only needs what is in
    /// `to_confirm`.
    pub problems: Vec<FieldProblem>,
    /// What is allowed, but may be a mistake.
    pub warnings: Vec<FieldProblem>,
    /// The warnings that someone has to confirm, for `IssueRequest::confirmed`.
    pub to_confirm: Vec<DocumentWarning>,
    /// One for each line of the draft, in the same order. A line that can't be calculated has no amount, and
    /// takes nothing from the others.
    pub lines: Vec<LineAmounts>,
    /// `None` until every line can be added up, and while a note asks for more than what is left.
    pub totals: Option<DraftTotals>,
    /// Only in an invoice-receipt: what the payments have to add up to, without what was withheld. It's how much a
    /// payment without an amount is. `None` while nobody can tell, and if there is nothing left to receive.
    pub to_receive: Option<String>,
    /// Only in a note with totals, and without problems that can change them. Whoever only issues doesn't ask for it.
    pub invoice_after: Option<InvoiceAfter>,
}

/// What the document would charge.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DraftTotals {
    pub taxes: Vec<DocumentTax>,
    pub net: String,
    pub vat: String,
    pub gross: String,
    /// Whether the amounts of the lines, as they show, give the total.
    pub lines_add_up: bool,
    /// Whether the rates, the base and the VAT, as they show, give the total.
    pub totals_add_up: bool,
    /// What a credit note settles.
    pub settled: Option<Settled>,
}

/// After trying to issue something. Without releasing it, whatever comes next would still be in a part of the
/// transaction, and a document can't be saved there (`refuse_later_lines`, in 0001_tables.sql).
const FORGET: &str = "rollback to savepoint rehearsal; release savepoint rehearsal";

/// What was found so far, each thing once.
#[derive(Default)]
struct Found {
    problems: Vec<FieldProblem>,
    seen: HashSet<FieldProblem>,
}

impl Found {
    fn push(&mut self, problem: FieldProblem) {
        if self.seen.insert(problem.clone()) {
            self.problems.push(problem);
        }
    }

    fn add(&mut self, code: ProblemCode, line: Option<u16>, field: &'static str) {
        self.push(FieldProblem {
            line,
            ..FieldProblem::new(code, field)
        });
    }

    fn has(&self, code: ProblemCode) -> bool {
        self.problems.iter().any(|it| it.code == code)
    }
}

impl Issuer {
    /// Everything that is wrong with a draft, all at once. Nothing is issued, and nobody waits for it.
    ///
    /// The database says one thing at a time about what a note can correct. Here each line is compared
    /// with what's left of its line in the invoice.
    pub async fn check_draft(
        &self,
        company: Uuid,
        session: &Session,
        draft: Uuid,
    ) -> Result<DraftCheck, DraftError> {
        let mut again = true;
        let (tx, open, series) = loop {
            let (mut tx, open) = self.review(company, session, draft).await?;
            let series = Series::read(&mut tx, open.shown.series_id).await?;
            let today = open.shown.today.as_deref();
            // The day can change between the two.
            if !again || today.is_none_or(|today| today == series.today()) {
                break (tx, open, series);
            }
            again = false;
        };
        let kind = series.kind.clone();
        let (mut tx, mut check) = self.check_open(tx, company, session, open, series).await?;
        // Any other problem can be in what the note takes. In the wrong kind of series, a correction of VAT would even go
        // the other way.
        let changes_no_amount = |it: &FieldProblem| {
            it.line.is_none()
                && (matches!(
                    it.code,
                    ProblemCode::CompanyStopped | ProblemCode::NoProducer
                ) || matches!(
                    it.field,
                    Some("date" | "corrects.reason" | "corrects.price_without_vat")
                ))
        };
        if check.problems.iter().all(changes_no_amount)
            && let Some(invoice) = &check.draft.shown.corrects
            && let Some(gross) = check
                .totals
                .as_ref()
                .and_then(|it| parse_decimal(&it.gross))
        {
            let is_credit = kind == InvoiceType::CreditNote.code();
            let after = InvoiceAfter::read(&mut tx, invoice.id, is_credit, gross);
            check.invoice_after = Some(after.await?);
        }
        Ok(check)
    }

    /// The same, for whoever already has the draft and its series, and goes on in the same transaction.
    pub(crate) async fn check_open(
        &self,
        mut tx: Transaction<'static, Postgres>,
        company: Uuid,
        session: &Session,
        open: OpenDraft,
        series: Series,
    ) -> Result<(Transaction<'static, Postgres>, DraftCheck), DraftError> {
        let (written, shown) = (&open.saved.content, &open.shown);
        let mut found = Found::default();
        if series.stopped {
            found.push(FieldProblem::anywhere(ProblemCode::CompanyStopped));
        }
        if !self.producer.is_known() {
            found.push(FieldProblem::anywhere(ProblemCode::NoProducer));
        }
        let last = match series.check_last(&self.keys) {
            Ok(last) => last,
            Err(Problem::Changed(_)) if series.stopped => None,
            Err(problem) => {
                return Err(self
                    .refuse_apart(tx, company, session, problem)
                    .await?
                    .into());
            }
        };

        found.check_head(&mut tx, written, shown, &series).await?;
        let mut to_confirm = Vec::new();
        match series.numbering(last.as_ref(), shown) {
            Ok(next) => to_confirm = next.warnings,
            Err(NumberingError::DateBeforeLast) => {
                // The day of the last document is the first one that this can have.
                found.push(FieldProblem {
                    value: last.as_ref().map(|last| last.date.clone()),
                    ..FieldProblem::new(ProblemCode::DateBeforeLast, "date")
                });
            }
            // There is nothing in the draft to correct: the clock of the server is wrong.
            Err(NumberingError::InvalidDate | NumberingError::ClockBehindLast) => {
                found.add(ProblemCode::Invalid, None, "date");
            }
            Err(NumberingError::SeriesFull) => {
                found.add(ProblemCode::SeriesFull, None, "series_id");
            }
        }
        let copied = match shown.copied_from() {
            Some(invoice) => descriptions(&mut tx, invoice).await?,
            None => Vec::new(),
        };
        for (number, (line, written)) in (1..).zip(shown.lines.iter().zip(&written.lines)) {
            for problem in line_problems(line, written, shown, &series.kind, &copied) {
                found.push(problem.in_line(number));
            }
        }
        // What a copy lost already came out like that.
        if series.recovers_year.is_none() {
            for problem in buyer_problems(shown) {
                found.push(problem);
            }
        }
        found.check_what_is_left(shown, &series.kind);
        let sums = found.add_up(shown);
        let date = shown.date.as_deref().or(shown.today.as_deref());
        let days = shown.lines.iter().map(|it| it.tax_point_date.as_deref());
        let paid = Sale {
            kind: &series.kind,
            cash_vat: shown.cash_vat,
            date: date.unwrap_or_default(),
            today: series.today(),
            days: days.collect(),
            gross: sums.as_ref().map(|it| it.gross),
        };
        let paid = match &shown.replaces {
            None => shown.paid.examine(&paid),
            // Its series is already refused, and nobody could write the payments.
            Some(_) => Examined::default(),
        };
        for problem in paid.problems {
            found.push(problem);
        }

        // The rest of what issuing does, with the draft as it is. If it already has a problem, only what
        // is still right, in a note that has nothing else wrong.
        let id = open.saved.id;
        let mut same = Vec::new();
        if found.problems.is_empty() {
            tx.execute("savepoint rehearsal").await?;
            let result = self
                .rehearse(&mut tx, &series, last.as_ref(), company, id, shown)
                .await;
            tx.execute(FORGET).await?;
            match result {
                Ok(warnings) => same = warnings,
                Err(error) => found.push(explain(error)?),
            }
        }

        let mut warnings: Vec<_> = to_confirm.into_iter().map(FieldProblem::from).collect();
        if let Some(date) = date {
            warnings.extend(unusual_rates(shown, date));
        }
        warnings.extend(from_a_copy(&mut tx, id).await?);
        warnings.extend(paid.warnings);
        warnings.extend(same);
        // The same that issuing asks for. Nobody has to confirm any of the others.
        let to_confirm = DocumentWarning::among(&warnings);
        warnings.extend(free_lines(shown));
        // In a note, the customer is the one of the invoice, and nobody can change it.
        if let (None, Some(customer)) = (&shown.corrects, &shown.customer) {
            warnings.extend(customer_warnings(customer));
        }
        // The record can still say it.
        warnings.extend(may_be_private(shown));
        // Nothing is wrong, but in several notes it would be less.
        if let (true, Some(sums), Ok(lines)) = (series.kind == "NC", &sums, shown.motor_lines()) {
            warnings.extend(base_moves(&lines, sums).map(|moves| FieldProblem {
                value: Some(moves.to_string()),
                ..FieldProblem::anywhere(ProblemCode::BaseMoves)
            }));
            let left = shown.corrects.as_ref().map(|it| &it.so_far);
            let left_out = left.and_then(|left| vat_left_out(&lines, left).ok());
            // What shows as zero isn't worth telling.
            let left_out = left_out.map(to_cents).filter(|it| !it.is_zero());
            warnings.extend(left_out.map(|vat| FieldProblem {
                value: Some(vat.to_string()),
                ..FieldProblem::anywhere(ProblemCode::VatDoesNotFit)
            }));
        }
        // Whoever asked for everything has to know what stays.
        if let (Some(NoteCorrection::Everything { .. }), Some(invoice)) =
            (&open.correction, &shown.corrects)
        {
            let debited = debit_notes(&mut tx, invoice.id).await?;
            warnings.extend(debited.map(|numbers| FieldProblem {
                value: Some(numbers),
                ..FieldProblem::anywhere(ProblemCode::DebitNotesStay)
            }));
        }
        let amounts = |line| Draft::motor_line(line).map(|it| LineAmounts::of(&it));
        let lines = shown.lines.iter().map(amounts);
        let lines: Vec<_> = lines.map(Result::unwrap_or_default).collect();
        let check = DraftCheck {
            problems: found.problems,
            warnings,
            to_confirm,
            to_receive: paid.to_receive.map(|it| it.to_string()),
            totals: sums.map(|sums| {
                let settled = settled(&shown.motor_lines().unwrap_or_default(), &sums, true);
                DraftTotals {
                    taxes: DocumentTax::all(&sums),
                    net: sums.net.to_string(),
                    vat: sums.vat.to_string(),
                    gross: sums.gross.to_string(),
                    lines_add_up: lines_add_up(&lines, &sums, settled.as_ref()),
                    totals_add_up: totals_add_up(&sums, settled.as_ref()),
                    settled,
                }
            }),
            lines,
            invoice_after: None,
            draft: open,
        };
        Ok((tx, check))
    }

    /// Everything that issuing does before signing, except for locking. Gives what may be the same money again.
    async fn rehearse(
        &self,
        tx: &mut PgConnection,
        series: &Series,
        last: Option<&crate::Document>,
        company: Uuid,
        id: Uuid,
        draft: &Draft,
    ) -> Result<Vec<FieldProblem>, IssueError> {
        draft.check_corrections()?;
        let lines = draft.motor_lines()?;
        let totals = draft.totals(&lines).map_err(SaftError::from)?;
        let (mut document, mut warnings) = self
            .compose(tx, series, last, company, id, draft, &lines, &totals)
            .await?;
        // It has the shape of a signature, to see if the QR code has room for the rest.
        document.signature = format!("{}=", "A".repeat(171));
        check_qr(&document, &totals, series.mode)?;
        // Whoever asks already has the others.
        warnings.retain(|it| {
            matches!(
                it.code,
                ProblemCode::MayPayInvoice | ProblemCode::RepeatedPayment
            )
        });
        Ok(warnings)
    }
}

/// The code to use instead if documents already locked a field of the customer, so nobody can correct it in
/// that record (Despacho n.º 8632/2014, 3.3.3 and 3.3.4). Once there is a NIF, the name can change again.
fn locked(customer: &DraftCustomer, field: Option<&str>) -> Option<ProblemCode> {
    let has_nif = !matches!(customer.nif.as_deref(), None | Some(FINAL_CONSUMER_NIF));
    match field {
        _ if !customer.has_documents => None,
        Some("customer.nif") => Some(ProblemCode::LockedNif),
        Some("customer.name") if !has_nif => Some(ProblemCode::LockedName),
        _ => None,
    }
}

fn is_note(kind: &str) -> bool {
    kind == InvoiceType::CreditNote.code() || kind == InvoiceType::DebitNote.code()
}

/// Why issuing would refuse a draft that seemed right. An error that has nothing to do with the draft
/// comes back.
fn explain(error: IssueError) -> Result<FieldProblem, IssueError> {
    let refused = |field| FieldProblem {
        field,
        ..FieldProblem::anywhere(ProblemCode::Refused)
    };
    match error {
        IssueError::CannotCorrect(why) => {
            Ok(FieldProblem::new(ProblemCode::Correction(why), "lines"))
        }
        IssueError::Invalid(SaftError::InvalidField(field)) => Ok(refused(our_name(field))),
        // The fields of the draft were already looked at, one by one.
        IssueError::CannotPrint(characters) => Ok(FieldProblem {
            value: Some(characters),
            ..FieldProblem::anywhere(ProblemCode::CannotPrint)
        }),
        IssueError::Invalid(_)
        | IssueError::Qr(_)
        | IssueError::Numbering(_)
        | IssueError::Original(_)
        | IssueError::SeriesClosed
        | IssueError::CustomerMissing
        | IssueError::DraftChanged
        | IssueError::UnsupportedType(_) => Ok(refused(None)),
        // What `check_correction` refuses without a name.
        IssueError::Database(sqlx::Error::Database(error))
            if error.code().as_deref() == Some("23001") =>
        {
            Ok(refused(None))
        }
        error => Err(error),
    }
}

/// The name that a field of SAF-T has in a draft. It doesn't say which line it is.
fn our_name(field: &str) -> Option<&'static str> {
    Some(match field {
        "InvoiceDate" => "date",
        "Payment" => "payments",
        "CustomerID" => "customer.code",
        "CustomerTaxID" => "customer.nif",
        "CompanyName" => "customer.name",
        "AddressDetail" => "customer.address",
        "City" => "customer.city",
        "PostalCode" => "customer.postal_code",
        "Country" => "customer.country",
        "Reason" => "corrects.reason",
        "ATCUD" | "InvoiceNo" | "InvoiceType" => "series_id",
        "Line" | "LineNumber" | "ProductType" | "ProductCode" | "ProductDescription"
        | "ProductNumberCode" | "Quantity" | "UnitOfMeasure" | "UnitPrice" | "TaxBase"
        | "TaxPointDate" | "References" | "Description" | "DebitAmount" | "CreditAmount"
        | "TaxCountryRegion" | "TaxCode" | "TaxPercentage" | "TaxExemptionCode"
        | "TaxExemptionReason" | "SettlementAmount" | "NetTotal" | "TaxPayable" | "GrossTotal" => {
            "lines"
        }
        _ => return None,
    })
}

impl Found {
    /// Everything that isn't in the lines.
    async fn check_head(
        &mut self,
        tx: &mut PgConnection,
        written: &DraftContent,
        draft: &Draft,
        series: &Series,
    ) -> Result<(), sqlx::Error> {
        use CorrectionError as Why;
        if series.closed {
            self.add(ProblemCode::SeriesClosed, None, "series_id");
        }
        let sales = [InvoiceType::Invoice, InvoiceType::InvoiceReceipt];
        let is_sale = sales.iter().any(|it| it.code() == series.kind);
        let is_known = is_sale || is_note(&series.kind);
        // One in the place of another never says how it was paid (`replace.rs`).
        if draft.replaces.is_some() && series.kind == InvoiceType::InvoiceReceipt.code() {
            self.add(ProblemCode::WrongSeries, None, "series_id");
        } else if !is_known {
            self.add(ProblemCode::UnsupportedType, None, "series_id");
        } else if is_note(&series.kind) != draft.corrects.is_some() {
            self.add(ProblemCode::WrongSeries, None, "series_id");
        }
        let date = draft.date.as_deref();
        if date.is_some_and(|date| is_date(date) && !is_recent(date)) {
            self.add(ProblemCode::DateTooOld, None, "date");
        }
        if draft.lines.is_empty() {
            self.add(ProblemCode::Required, None, "lines");
        }
        if draft.is_too_long(&series.kind) {
            self.add(ProblemCode::TooManyLines, None, "lines");
        }
        let Some(invoice) = &draft.corrects else {
            if draft.customer_missing {
                self.add(ProblemCode::Required, None, "customer");
            }
            if let Some(customer) = &draft.customer {
                for problem in customer_problems(customer) {
                    let code = locked(customer, problem.field).unwrap_or(problem.code);
                    self.push(FieldProblem { code, ..problem });
                }
            }
            return Ok(());
        };

        // What is wrong now is corrected in the one that counts.
        let replacement: Option<String> =
            sqlx::query_scalar("select document_number from active_replacement($1)")
                .bind(invoice.id)
                .fetch_optional(&mut *tx)
                .await?;
        if let Some(number) = replacement {
            let code = ProblemCode::Correction(Why::Replaced);
            self.push(FieldProblem {
                value: Some(number),
                ..FieldProblem::new(code, "corrects.invoice_id")
            });
        }
        let reason = invoice.reason.as_deref().unwrap_or_default();
        let mut problems: Vec<_> = text_in("corrects.reason", reason, 1, 50)
            .into_iter()
            .collect();
        check_letters(&mut problems, "corrects.reason", reason);
        for problem in problems {
            self.push(problem);
        }
        // Another note can't be corrected (Portaria n.º 302/2016, annex I, 4.1.4.19.10.1).
        let corrected = invoice.document_number.split(' ').next();
        if !matches!(corrected, Some("FT" | "FS" | "FR")) {
            let code = ProblemCode::Correction(Why::NotAnInvoice);
            self.add(code, None, "corrects.invoice_id");
        }
        if invoice.cancelled {
            let code = ProblemCode::Correction(Why::Cancelled);
            self.add(code, None, "corrects.invoice_id");
        }
        let day = date.or(draft.today.as_deref()).unwrap_or_default();
        if is_date(day) && day < invoice.date.as_str() {
            self.add(ProblemCode::Correction(Why::BeforeInvoice), None, "date");
        }
        // The same as in `check_correction`, in the database, but all at once. What depends on the lines
        // is in `check_what_is_left`.
        let row = sqlx::query(
            "select d.cash_vat = $2 as same_scheme,
                 d.gross > 0 and is_credited_in_full(d.id, null) as is_credited,
                 (
                     select max(n.date)::text from active_notes(d.id) n
                     where $3 or exists (
                         select from document_lines l
                         where l.company_id = current_company() and l.document_id = n.id
                             and l.charged_vat_percent is not null
                     )
                 ) as last_date,
                 array(
                     select distinct l.corrects_line::integer from active_notes(d.id) n
                         join document_lines l
                             on l.company_id = current_company() and l.document_id = n.id
                     where not is_credit_note(n.document_number) and l.charged_vat_percent is null
                 ) as debited
             from documents d where d.company_id = current_company() and d.id = $1",
        )
        .bind(invoice.id)
        .bind(draft.cash_vat)
        .bind(draft.corrects_vat())
        .fetch_one(tx)
        .await?;
        if !row.try_get::<bool, _>("same_scheme")? {
            let code = ProblemCode::Correction(Why::OtherVatScheme);
            self.add(code, None, "series_id");
        }
        let is_credit = series.kind == InvoiceType::CreditNote.code();
        if is_credit && row.try_get("is_credited")? {
            let code = ProblemCode::Correction(Why::AlreadyCredited);
            self.add(code, None, "corrects.invoice_id");
        }
        let last_date: Option<String> = row.try_get("last_date")?;
        if is_date(day) && last_date.is_some_and(|last| day < last.as_str()) {
            let code = ProblemCode::Correction(Why::BeforeOtherNotes);
            self.add(code, None, "date");
        }
        let debited: Vec<i32> = row.try_get("debited")?;
        if draft.charges_final_consumer(&series.kind) && !invoice.price_without_vat {
            let code = ProblemCode::Correction(Why::VatInPrice);
            self.add(code, None, "corrects.price_without_vat");
        }
        if written.lines.iter().any(|line| line.corrects_vat) {
            let mut corrected = BTreeSet::new();
            let unchanged = matches!(
                draft.check_vat_corrections(),
                Err(IssueError::CannotCorrect(Why::ChangesNothing))
            );
            for (number, line) in (1..).zip(&written.lines) {
                let corrects = line.corrects_line.map(i32::from);
                if line.corrects_vat && corrects.is_some_and(|it| debited.contains(&it)) {
                    let code = ProblemCode::Correction(Why::DebitedBefore);
                    self.add(code, Some(number), "corrects_line");
                }
                if line.corrects_vat && unchanged {
                    let code = ProblemCode::Correction(Why::ChangesNothing);
                    self.add(code, Some(number), "corrects_line");
                }
                let code = ProblemCode::Correction(Why::OnlyVat);
                if !line.corrects_vat {
                    self.add(code, Some(number), "corrects_vat");
                } else if line.corrects_line.is_some() && !corrected.insert(line.corrects_line) {
                    self.add(code, Some(number), "corrects_line");
                }
            }
        }
        Ok(())
    }

    /// The totals, if every line can be added up, and what is wrong with them.
    fn add_up(&mut self, draft: &Draft) -> Option<Totals> {
        use CorrectionError as Why;
        let lines = draft.motor_lines().ok()?;
        let sums = match draft.totals(&lines) {
            Ok(sums) => sums,
            Err(error) => {
                // If one line can't be calculated by itself, it already says so.
                if error == TotalsError::TooPrecise && !self.has(ProblemCode::TooPrecise) {
                    for index in too_precise_together(&lines) {
                        let number = (1..).nth(index);
                        self.add(
                            ProblemCode::TooPrecise,
                            number,
                            longest_field(&lines[index]),
                        );
                    }
                    // Rounding wouldn't help any of them.
                    if !self.has(ProblemCode::TooPrecise) {
                        self.add(ProblemCode::TooPrecise, None, "lines");
                    }
                }
                return None;
            }
        };
        // The engine never gives a note more than what is left. For one that asks for more, that isn't the total.
        let asks_too_much = [Why::TooMuchQuantity, Why::PriceTooHigh, Why::TooMuchValue];
        if asks_too_much
            .into_iter()
            .any(|why| self.has(ProblemCode::Correction(why)))
        {
            return None;
        }
        // The QR code has room for this (sections 3 and 4 of its specification).
        let taxed = sums
            .taxes
            .iter()
            .filter(|tax| tax.vat_category != VatCategory::NotSubject);
        let regions: BTreeSet<TaxRegion> = taxed.map(|tax| tax.tax_region).collect();
        if regions.len() > 3 {
            self.add(ProblemCode::TooManyRegions, None, "lines");
        }
        // The largest of all the amounts.
        if sums.gross.to_string().len() > 16 {
            self.add(ProblemCode::TooLarge, None, "lines");
        }
        // So little that the rounding hides all of it.
        let is_nothing = sums.gross.is_zero();
        let returned = |line: &DraftLine| line.units_returned == Some(true);
        // Someone still has to say what these do.
        let is_unfinished = [Why::ReturnOrDiscount, Why::NoQuantity]
            .into_iter()
            .any(|why| self.has(ProblemCode::Correction(why)));
        if draft.corrects.is_some()
            && !draft.corrects_vat()
            && is_nothing
            && !is_unfinished
            && !draft.lines.iter().any(returned)
        {
            for (number, line) in (1..).zip(&lines) {
                let is_empty = match line {
                    MotorLine::Sale(line) => line_net(line).is_ok_and(|net| net.is_zero()),
                    MotorLine::VatOnly(_) => true,
                };
                let code = if is_empty {
                    ProblemCode::Correction(Why::ChangesNothing)
                } else {
                    ProblemCode::TooLittle
                };
                self.add(code, Some(number), "unit_price");
            }
        }
        Some(sums)
    }

    /// What the lines of a note take from each line of the invoice, one after the other. The same limits
    /// as in `check_correction`, in the database, which stops at the first one (Despacho n.º 8632/2014,
    /// 3.2.7). An amount with too many digits is left for it.
    fn check_what_is_left(&mut self, draft: &Draft, kind: &str) {
        use CorrectionError as Why;
        let is_credit = kind == InvoiceType::CreditNote.code();
        // What this note already took from each line: units, and value times 100.
        let mut taken = BTreeMap::<u16, (Decimal, Decimal)>::new();
        for (number, line) in (1..).zip(&draft.lines) {
            let Some(original) = line.corrects.as_ref().filter(|_| is_note(kind)) else {
                continue;
            };
            let sold = Amounts::read(
                Some(&original.quantity),
                Some(&original.unit_price),
                &original.discount_percent,
            );
            let credited = added_up(&original.credited_net).and_then(|it| exact(it, HUNDRED));
            let (Some(sold), Some(credited)) = (sold, credited) else {
                continue;
            };
            if line.vat_correction.is_some() {
                if sold.net <= credited {
                    let code = ProblemCode::Correction(Why::ChangesNothing);
                    self.add(code, Some(number), "corrects_line");
                }
                continue;
            }
            let quantity = line.quantity.as_deref().and_then(parse_decimal);
            let quantity = quantity.filter(|it| *it >= Decimal::ZERO);
            let (Some(quantity), Some(returned)) =
                (quantity, added_up(&original.returned_quantity))
            else {
                continue;
            };
            let (units, value) = taken.entry(original.line_number).or_default();
            let comes_back = line.units_returned == Some(true);
            // Without a return, the price can change in any of the units. A debit note only charges the
            // ones that stayed with the customer.
            let total = match (is_credit, comes_back) {
                (true, false) => Some(quantity),
                (true, true) => plus(plus(returned, *units), Some(quantity)),
                (false, _) => returned.checked_add(quantity),
            };
            let mut fits = true;
            if total.is_some_and(|total| total > sold.quantity) {
                let code = ProblemCode::Correction(Why::TooMuchQuantity);
                self.add(code, Some(number), "quantity");
                fits = false;
            } else if comes_back {
                // They come back whatever their price is, so they count for the next lines.
                *units = units.checked_add(quantity).unwrap_or(*units);
            }
            let price = line.unit_price.as_deref();
            let note = Amounts::read(line.quantity.as_deref(), price, &line.discount_percent);
            let Some(note) = note else {
                continue;
            };
            if is_credit && note.price > sold.price {
                let code = ProblemCode::Correction(Why::PriceTooHigh);
                self.add(code, Some(number), "unit_price");
                fits = false;
            }
            // The value would only say the same in another way.
            let total = plus(plus(credited, *value), Some(note.net));
            if fits && is_credit && total.is_some_and(|total| total > sold.net) {
                let code = ProblemCode::Correction(Why::TooMuchValue);
                self.add(code, Some(number), "unit_price");
                fits = false;
            }
            if fits {
                *value = value.checked_add(note.net).unwrap_or(*value);
            }
        }
    }
}

const HUNDRED: Decimal = Decimal::ONE_HUNDRED;

/// What a line takes or has, without VAT. `None` if something isn't an amount, or can't be calculated
/// exactly.
struct Amounts {
    quantity: Decimal,
    /// With the discount, times 100.
    price: Decimal,
    /// Also times 100.
    net: Decimal,
}

impl Amounts {
    fn read(quantity: Option<&str>, unit_price: Option<&str>, discount: &str) -> Option<Self> {
        let quantity = quantity.and_then(parse_decimal)?;
        let unit_price = unit_price.and_then(parse_decimal)?;
        let discount = parse_decimal(discount)?;
        let is_right = quantity >= Decimal::ZERO
            && unit_price >= Decimal::ZERO
            && (Decimal::ZERO..=HUNDRED).contains(&discount);
        let price = exact(unit_price, HUNDRED - discount).filter(|_| is_right)?;
        Some(Self {
            quantity,
            price,
            net: exact(quantity, price)?,
        })
    }
}

/// Multiplies without losing digits. `Decimal` rounds without saying so. `None` only if the result doesn't fit: a 2 in
/// one of them and a 5 in the other make a zero at the end, which would take the place of a digit.
pub(crate) fn exact(a: Decimal, b: Decimal) -> Option<Decimal> {
    let (a, b) = (a.normalize(), b.normalize());
    let (mut one, mut other) = (a.mantissa(), b.mantissa());
    let mut scale = a.scale() + b.scale();
    if one == 0 || other == 0 {
        return Some(Decimal::ZERO);
    }
    for (first, second) in [(2, 5), (5, 2)] {
        while scale > 0 && one % first == 0 && other % second == 0 {
            (one, other) = (one / first, other / second);
            scale -= 1;
        }
    }
    Decimal::try_from_i128_with_scale(one.checked_mul(other)?, scale).ok()
}

fn plus(a: impl Into<Option<Decimal>>, b: impl Into<Option<Decimal>>) -> Option<Decimal> {
    a.into()?.checked_add(b.into()?)
}

/// Whether nothing in the other lines can make up for it. The VAT of a sale alone doesn't count, because
/// issuing only works out the one of all the lines with the same rate. [`Found::add_up`] says it, if it fails.
fn is_too_precise(line: &MotorLine) -> bool {
    let error = match line {
        MotorLine::Sale(line) => line_net(line).err(),
        MotorLine::VatOnly(_) => totals([line]).err(),
    };
    error == Some(TotalsError::TooPrecise)
}

/// The lines to round, when each amount can be calculated and all of them together can't. The VAT is worked out
/// for each rate, so the lines of a rate that can be calculated are right.
fn too_precise_together(lines: &[MotorLine]) -> BTreeSet<usize> {
    let fails =
        |lines: &[&MotorLine]| totals(lines.iter().copied()) == Err(TotalsError::TooPrecise);
    let mut rates = BTreeMap::<_, Vec<usize>>::new();
    for (index, line) in lines.iter().enumerate() {
        let rate = match line {
            MotorLine::Sale(line) => (line.tax_region, line.vat_category, line.vat_percent),
            MotorLine::VatOnly(line) => {
                let tax = line.filed_under();
                (tax.tax_region, tax.vat_category, tax.vat_percent)
            }
        };
        rates.entry(rate).or_default().push(index);
    }
    // One line can be very large and another very small, and the small one is what can be rounded.
    let places = |index: usize| match &lines[index] {
        MotorLine::Sale(line) => line_net(line).map_or(0, |net| net.normalize().scale()),
        // Its VAT only has cents. What can have too many digits is the base, and that's only of this line.
        line @ MotorLine::VatOnly(_) if fails(&[line]) => Decimal::MAX_SCALE,
        MotorLine::VatOnly(_) => 0,
    };
    let mut to_round = BTreeSet::new();
    for indexes in rates.into_values() {
        let together: Vec<_> = indexes.iter().map(|&index| &lines[index]).collect();
        if fails(&together) {
            let most = indexes.iter().map(|&it| places(it)).max();
            let most = most.filter(|&most| most > 2);
            to_round.extend(indexes.iter().filter(|&&it| Some(places(it)) == most));
        }
    }
    to_round
}

/// What to round in a line with too many digits: whatever has more decimal places.
fn longest_field(line: &MotorLine) -> &'static str {
    let MotorLine::Sale(line) = line else {
        return "unit_price";
    };
    let places = |value: Decimal| value.normalize().scale();
    // The last one, if they have the same.
    let fields = [
        ("discount_percent", places(line.discount_percent)),
        ("quantity", places(line.quantity)),
        ("unit_price", places(line.unit_price)),
    ];
    let longest = fields.into_iter().max_by_key(|(_, places)| *places);
    longest.map_or("unit_price", |(field, _)| field)
}

/// Everything that is wrong with one line by itself. `copied` has the descriptions of the invoice that a
/// note corrects, or of the one that this invoice takes the place of.
fn line_problems(
    line: &DraftLine,
    written: &LineContent,
    draft: &Draft,
    kind: &str,
    copied: &[String],
) -> Vec<FieldProblem> {
    use CorrectionError as Why;
    let problem = FieldProblem::new;
    let mut found = Vec::new();
    let is_note = draft.corrects.is_some();
    let corrects_vat = written.corrects_vat;
    match (&line.product, &line.corrects) {
        (_, Some(_)) => {}
        (_, None) if is_note => {
            let code = match written.corrects_line {
                None => ProblemCode::Required,
                Some(_) => ProblemCode::NotFound,
            };
            found.push(problem(code, "corrects_line"));
        }
        (None, None) => found.push(problem(ProblemCode::Required, "product_id")),
        (Some(product), None) => found.extend(product_problems(product)),
    }
    let description = line.description.as_deref();
    found.extend(description.and_then(|it| text_in("description", it, 1, 200)));
    // A note only shows letters of its own in the descriptions that aren't the ones of the invoice.
    match (description, &line.product) {
        (Some(description), _) if !copied.iter().any(|it| it == description) => {
            check_letters(&mut found, "description", description);
        }
        (None, Some(product)) if !is_note => {
            check_letters(&mut found, "product.description", &product.description);
        }
        _ => {}
    }
    if let (Some(product), false) = (&line.product, draft.copied_from().is_some()) {
        check_letters(&mut found, "product.unit", &product.unit);
    }
    match line.tax_point_date.as_deref() {
        Some(date) if !is_date(date) => found.push(problem(ProblemCode::Invalid, "tax_point_date")),
        Some(date) if !is_recent(date) => {
            found.push(problem(ProblemCode::DateTooOld, "tax_point_date"))
        }
        _ => {}
    }
    // In the other lines of a note, the tax is the one of the invoice.
    if !is_note || corrects_vat {
        found.extend(tax_problems(line, draft));
    }

    if corrects_vat {
        if let Some(correction) = &line.vat_correction {
            let due = line.vat_percent.as_deref().and_then(parse_decimal);
            let charged = parse_decimal(&correction.charged_vat_percent);
            let is_credit = kind == InvoiceType::CreditNote.code();
            if due.is_some() && due == charged {
                found.push(problem(
                    ProblemCode::Correction(Why::SameRate),
                    "vat_percent",
                ));
            } else if due.is_some() && self::is_note(kind) && (due < charged) != is_credit {
                found.push(problem(
                    ProblemCode::Correction(Why::OtherKindOfNote),
                    "vat_percent",
                ));
            }
        }
        return found;
    }

    let mut amount = |value: Option<&str>, field| {
        let result = value.ok_or(ProblemCode::Required).and_then(decimal);
        result.map_err(|code| found.push(problem(code, field))).ok()
    };
    let quantity = amount(line.quantity.as_deref(), "quantity");
    let unit_price = amount(line.unit_price.as_deref(), "unit_price");
    let discount = amount(Some(&line.discount_percent), "discount_percent");
    if is_note && quantity.is_some_and(|it| it <= Decimal::ZERO) {
        found.push(problem(
            ProblemCode::Correction(Why::NoQuantity),
            "quantity",
        ));
    } else if quantity.is_some_and(|it| it < Decimal::ZERO) {
        found.push(problem(ProblemCode::Negative, "quantity"));
    }
    if unit_price.is_some_and(|it| it < Decimal::ZERO) {
        found.push(problem(ProblemCode::Negative, "unit_price"));
    }
    if discount.is_some_and(|it| !(Decimal::ZERO..=Decimal::ONE_HUNDRED).contains(&it)) {
        found.push(problem(ProblemCode::OutOfRange, "discount_percent"));
    }
    if is_note {
        // Nothing guesses, and a debit note never brings anything back.
        let is_credit = kind == InvoiceType::CreditNote.code();
        let is_debit = kind == InvoiceType::DebitNote.code();
        let returned = line.units_returned;
        if (is_credit && returned.is_none()) || (is_debit && returned == Some(true)) {
            found.push(problem(
                ProblemCode::Correction(Why::ReturnOrDiscount),
                "units_returned",
            ));
        } else if returned != Some(true)
            && (unit_price == Some(Decimal::ZERO) || discount == Some(Decimal::ONE_HUNDRED))
        {
            found.push(problem(
                ProblemCode::Correction(Why::ChangesNothing),
                "unit_price",
            ));
        }
    }
    if found.is_empty()
        && let Ok(line) = Draft::motor_line(line)
        && is_too_precise(&line)
    {
        found.push(problem(ProblemCode::TooPrecise, longest_field(&line)));
    }
    found
}

/// What is wrong with the VAT of a line, and with the reason for not having any.
///
/// A line without VAT has to say why (Despacho n.º 8632/2014, 3.2.6). Not filling it in for whoever
/// writes the draft is our choice.
fn tax_problems(line: &DraftLine, draft: &Draft) -> Vec<FieldProblem> {
    let problem = FieldProblem::new;
    let mut found = Vec::new();
    if TaxRegion::from_code(&line.tax_region).is_none() {
        found.push(problem(ProblemCode::Invalid, "tax_region"));
    }
    let category = match line.vat_category.as_deref() {
        None => {
            found.push(problem(ProblemCode::Required, "vat_category"));
            None
        }
        Some(code) => {
            let category = VatCategory::from_code(code);
            if category.is_none() {
                found.push(problem(ProblemCode::Invalid, "vat_category"));
            }
            category
        }
    };
    let percent = line.vat_percent.as_deref();
    match percent.ok_or(ProblemCode::Required).and_then(decimal) {
        Err(code) => found.push(problem(code, "vat_percent")),
        Ok(percent) if !(Decimal::ZERO..=Decimal::ONE_HUNDRED).contains(&percent) => {
            found.push(problem(ProblemCode::OutOfRange, "vat_percent"));
        }
        Ok(percent) => {
            if category.is_some_and(|it| it.is_taxed() == percent.is_zero()) {
                found.push(problem(ProblemCode::VatDoesNotMatchCategory, "vat_percent"));
            }
        }
    }

    // In a correction, the reason is for the sale (Código do IVA, article 18(9)).
    let invoice_date = draft.corrects.as_ref().map(|it| it.date.as_str());
    // The same in one that takes the place of another.
    let wrong_date = draft.replaces.as_ref().map(|it| it.first_date.as_str());
    let used_on = invoice_date
        .or(wrong_date)
        .or(draft.date.as_deref())
        .or(draft.today.as_deref());
    let reason = line.exemption_code.as_deref();
    let known = reason.map(ExemptionReason::from_code);
    let is_taxed = category.map(VatCategory::is_taxed);
    let code = match (known, is_taxed) {
        (Some(None), _) => Some(ProblemCode::Invalid),
        (Some(Some(_)), Some(true)) => Some(ProblemCode::OnlyWithoutVat),
        (Some(Some(reason)), _) if reason.is_margin_scheme() => Some(ProblemCode::MarginScheme),
        (Some(Some(reason)), _)
            if used_on.is_some_and(|it| is_date(it) && !reason.is_valid_on(it)) =>
        {
            Some(ProblemCode::NotValidOnDate)
        }
        (None, Some(false)) => Some(ProblemCode::Required),
        _ => None,
    };
    found.extend(code.map(|code| problem(code, "exemption_code")));
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use open_fatura_motor::{LineTax, VatOnlyLine};

    /// What has too many digits is the base of the second line, and the others with the same rate are right.
    #[test]
    fn a_correction_of_vat_with_too_many_digits_is_the_one() {
        let tax = |category, percent: u32| LineTax {
            tax_region: TaxRegion::MAINLAND,
            vat_category: category,
            vat_percent: percent.into(),
        };
        let line = |quantity: &str| {
            MotorLine::VatOnly(VatOnlyLine {
                quantity: quantity.parse().unwrap_or_default(),
                charged: tax(VatCategory::Reduced, 6),
                due: tax(VatCategory::Normal, 23),
                vat: Decimal::ONE,
            })
        };
        let lines = ["2", "7.456789012345678901234567891", "1.5"].map(line);
        assert_eq!(too_precise_together(&lines), BTreeSet::from([1]));
        assert_eq!(
            too_precise_together(&["2", "1.5"].map(line)),
            BTreeSet::new()
        );
    }

    /// Whoever shows a problem only knows the names of a draft.
    #[test]
    fn a_refusal_has_the_names_of_a_draft() {
        for (saft, expected) in [
            ("CompanyName", Some("customer.name")),
            ("InvoiceDate", Some("date")),
            ("Quantity", Some("lines")),
            ("Hash", None),
        ] {
            let problem = explain(SaftError::InvalidField(saft).into()).unwrap_or_else(|error| {
                panic!("{error}");
            });
            assert_eq!(
                (problem.code, problem.field),
                (ProblemCode::Refused, expected)
            );
        }
        // Such as in the name of whoever makes the program.
        let problem = explain(IssueError::CannotPrint("😀".into())).ok();
        let problem = problem.map(|it| (it.code, it.field, it.value));
        let expected = (ProblemCode::CannotPrint, None, Some("😀".to_string()));
        assert_eq!(problem, Some(expected));
        let why = CorrectionError::TooMuchInTotal;
        let problem = explain(IssueError::CannotCorrect(why)).ok();
        assert_eq!(problem.and_then(|it| it.field), Some("lines"));
        // This has nothing to do with the draft.
        assert!(explain(IssueError::Busy).is_err());
    }
}
