// SPDX-License-Identifier: AGPL-3.0-or-later
//! What was already received for a sale that is still a draft. An invoice-receipt is an invoice that says it was paid, so
//! it only fits when the sale and the payment are of the same day (AT, frequently asked questions 5813 and 5855).

use crate::document::{Document, DocumentWithholding};
use crate::problem::{FieldProblem, ProblemCode, amount, date, storable};
use crate::receipt::{
    LONGEST, MECHANISMS, ReceiptPayment, ReceiptProblemCode, WITHHOLDINGS, cents, wrong_date,
    wrong_law,
};
use open_fatura_motor::Decimal;
use open_fatura_motor::saft::InvoiceType;
use serde::{Deserialize, Serialize};
use sqlx::postgres::PgConnection;
use sqlx::types::Json;
use uuid::Uuid;

/// The draft of any sale can have it, because whether everything was paid is the last thing that someone says. Only an
/// invoice-receipt can be issued with it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Paid {
    pub payments: Vec<DraftPayment>,
    pub withholdings: Vec<DraftWithholding>,
    /// As in [`crate::ReceiptContent::waives_withholding`].
    pub waives_withholding: bool,
}

/// Someone may still be writing it, so all of it can be missing.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct DraftPayment {
    /// The SAF-T code, such as `TB` for a bank transfer.
    pub mechanism: Option<String>,
    /// `None` for all that is left to pay, and only if it's the only payment.
    pub amount: Option<String>,
    /// `None` for the date of the document.
    pub date: Option<String>,
}

/// Tax that the customer kept, as in [`crate::ReceiptWithholding`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct DraftWithholding {
    /// `IRS`, `IRC` or `IS`.
    pub kind: Option<String>,
    /// The law it's based on.
    pub description: Option<String>,
    pub amount: Option<String>,
}

/// What the rules need to know about the draft.
pub(crate) struct Sale<'a> {
    /// Of its series.
    pub(crate) kind: &'a str,
    pub(crate) cash_vat: bool,
    /// The one that the document would have.
    pub(crate) date: &'a str,
    /// Where the company is.
    pub(crate) today: &'a str,
    /// The day of the sale in each line. `None` for the date of the document.
    pub(crate) days: Vec<Option<&'a str>>,
    /// With the VAT. `None` while it can't be added up.
    pub(crate) gross: Option<Decimal>,
}

impl Paid {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// Writes the amounts as the database gives them back, or says everything that it can't keep.
    pub(crate) fn as_saved(&mut self) -> Vec<FieldProblem> {
        let mut problems = Vec::new();
        let mut found = |line: u16, field, result: Result<(), ProblemCode>| {
            let problem = result.err().map(|code| FieldProblem::new(code, field));
            problems.extend(problem.map(|it| it.in_line(line)));
        };
        for (number, payment) in (1..).zip(&mut self.payments) {
            let mechanism = payment.mechanism.as_deref().unwrap_or_default();
            found(number, "payments.mechanism", storable(mechanism));
            if let Some(value) = &mut payment.amount {
                let saved = amount(value).map(|saved| *value = saved);
                found(number, "payments.amount", saved);
            }
            let day = payment.date.as_deref();
            found(number, "payments.date", day.map_or(Ok(()), date));
        }
        for (number, withheld) in (1..).zip(&mut self.withholdings) {
            for (field, value) in [
                ("withholdings.kind", &withheld.kind),
                ("withholdings.description", &withheld.description),
            ] {
                let value = value.as_deref().unwrap_or_default();
                found(number, field, storable(value));
            }
            if let Some(value) = &mut withheld.amount {
                let saved = amount(value).map(|saved| *value = saved);
                found(number, "withholdings.amount", saved);
            }
        }
        problems
    }

    /// The lists that are too long. The table has no numbers for more.
    pub(crate) fn too_long(&self) -> Vec<FieldProblem> {
        [
            ("payments", self.payments.len()),
            ("withholdings", self.withholdings.len()),
        ]
        .into_iter()
        .filter(|(_, size)| *size > LONGEST)
        .map(|(field, _)| FieldProblem::new(ProblemCode::TooManyLines, field))
        .collect()
    }

    /// Puts them in a draft that has none.
    pub(crate) async fn insert(
        &self,
        tx: &mut PgConnection,
        draft: Uuid,
    ) -> Result<(), sqlx::Error> {
        sqlx::query(
            "insert into draft_payments (company_id, draft_id, line_number, mechanism, amount, date)
                 select current_company(), $1, p.line_number, p.mechanism, p.amount, p.date
                 from rows from (jsonb_to_recordset($2) as (mechanism text, amount numeric, date date))
                     with ordinality as p(mechanism, amount, date, line_number)",
        )
        .bind(draft)
        .bind(Json(&self.payments))
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "insert into draft_withholdings (company_id, draft_id, line_number, kind, description, amount)
                 select current_company(), $1, w.line_number, w.kind, w.description, w.amount
                 from rows from (jsonb_to_recordset($2) as (kind text, description text, amount numeric))
                     with ordinality as w(kind, description, amount, line_number)",
        )
        .bind(draft)
        .bind(Json(&self.withholdings))
        .execute(tx)
        .await?;
        Ok(())
    }

    /// What goes to the document, once nothing is wrong. It always says how much and when.
    pub(crate) fn as_issued(&self, date: &str, to_receive: Option<Decimal>) -> Option<Issued> {
        let amount = |it: &Option<String>| match it {
            Some(amount) => cents(amount).ok(),
            None => to_receive,
        };
        let payments = self.payments.iter().map(|it| {
            Some(ReceiptPayment {
                mechanism: it.mechanism.clone()?,
                amount: amount(&it.amount)?.to_string(),
                date: it.date.clone().unwrap_or_else(|| date.to_string()),
            })
        });
        let withholdings = self.withholdings.iter().map(|it| {
            Some(DocumentWithholding {
                kind: it.kind.clone()?,
                description: it.description.clone()?,
                amount: cents(it.amount.as_deref()?).ok()?.to_string(),
            })
        });
        Some(Issued {
            payments: payments.collect::<Option<_>>()?,
            withholdings: withholdings.collect::<Option<_>>()?,
            waives_withholding: self.waives_withholding.then_some(true),
        })
    }

    /// What keeps the document from being issued, and what may be a mistake.
    pub(crate) fn examine(&self, sale: &Sale<'_>) -> Examined {
        let mut found = Found::default();
        if sale.kind != InvoiceType::InvoiceReceipt.code() {
            if !self.is_empty() {
                found.add(ProblemCode::OnlyInInvoiceReceipts, "payments");
            }
            return Examined {
                problems: found.0,
                ..Examined::default()
            };
        }
        if sale.cash_vat {
            found.add(ProblemCode::CashVatReceipt, "series_id");
        }
        let withheld = found.withholdings(&self.withholdings);
        let is_free = sale.gross.is_some_and(|it| it.is_zero());
        // What is left for a payment that doesn't say how much it is.
        let left = sale.gross.filter(|_| !is_free).zip(withheld);
        let left = left.and_then(|(gross, withheld)| gross.checked_sub(withheld));
        let received = found.payments(&self.payments, left);
        let are_days_right = found.days(&self.payments, sale);
        if self.payments.is_empty() {
            found.add(ProblemCode::Required, "payments");
        } else if is_free {
            found.add(ProblemCode::NothingToPay, "payments");
        } else if let Some(missing) = left
            .zip(received)
            .and_then(|(left, received)| found.subtract(left, received))
            .filter(|it| !it.is_zero())
        {
            let code = if missing > Decimal::ZERO {
                ProblemCode::PaidTooLittle
            } else {
                ProblemCode::PaidTooMuch
            };
            found.0.push(FieldProblem {
                value: Some(format!("{:.2}", missing.abs())),
                ..FieldProblem::new(code, "payments")
            });
        }
        let is_late = |it: &DraftPayment| it.date.as_deref().is_some_and(|day| day < sale.date);
        let late = (1..).zip(&self.payments);
        let late = late.filter(|(_, it)| are_days_right && is_late(it));
        let earlier = FieldProblem::new(ProblemCode::PaidEarlier, "payments.date");
        let late = late.map(|(line, _)| earlier.clone().in_line(line));
        let both = FieldProblem::new(ProblemCode::WithheldAndWaived, "waives_withholding");
        let has_both = self.waives_withholding
            && withholds_income(self.withholdings.iter().filter_map(|it| it.kind.as_deref()));
        let paid_with = self
            .payments
            .iter()
            .filter_map(|it| it.mechanism.as_deref());
        let is_large = has_cash(paid_with) && sale.gross.is_some_and(is_too_large_for_cash);
        let large = FieldProblem::new(ProblemCode::LargeSaleInCash, "payments");
        let warnings = late.chain(has_both.then_some(both));
        Examined {
            problems: found.0,
            warnings: warnings.chain(is_large.then_some(large)).collect(),
            to_receive: left.filter(|it| *it > Decimal::ZERO),
        }
    }
}

/// Whether nobody may pay or receive any of this sale in cash (Lei Geral Tributária, article 63-E(1)): "transações de
/// qualquer natureza que envolvam montantes iguais ou superiores a (euro) 3 000". That it's about the whole sale, and not
/// only about the cash, is our reading of it and of (4), which adds up all the payments. The program never refuses: the
/// limit is higher for some people who live abroad (3), and there are exceptions (6).
pub(crate) fn is_too_large_for_cash(sale: Decimal) -> bool {
    sale >= Decimal::from(3000)
}

/// Whether one of these payments is in notes and coins, as `PaymentMechanism` says it in SAF-T.
pub(crate) fn has_cash<'a>(mut mechanisms: impl Iterator<Item = &'a str>) -> bool {
    mechanisms.any(|it| it == "NU")
}

/// Whether one of these taxes is the one that the words of article 101-B(2) waive. Stamp duty isn't.
pub(crate) fn withholds_income<'a>(mut kinds: impl Iterator<Item = &'a str>) -> bool {
    kinds.any(|it| it != "IS")
}

/// What an invoice-receipt says of how it was paid.
#[derive(Debug, Default)]
pub(crate) struct Issued {
    pub(crate) payments: Vec<ReceiptPayment>,
    pub(crate) withholdings: Vec<DocumentWithholding>,
    pub(crate) waives_withholding: Option<bool>,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Examined {
    pub(crate) problems: Vec<FieldProblem>,
    pub(crate) warnings: Vec<FieldProblem>,
    /// What the payments of an invoice-receipt have to add up to, which is also how much a payment without an amount is.
    /// `None` while nobody can tell, and if there is nothing left.
    pub(crate) to_receive: Option<Decimal>,
}

/// How many documents of the customer it looks at, and as many receipts.
const LATEST: i64 = 200;

/// The same money may already be somewhere else. Nobody asks it of a final consumer: two sales that are the same on the
/// same day are normal in a shop.
pub(crate) async fn same_money(
    tx: &mut PgConnection,
    document: &Document,
) -> Result<Vec<FieldProblem>, sqlx::Error> {
    let Some(customer) = document
        .customer_id
        .filter(|_| !document.payments.is_empty())
    else {
        return Ok(Vec::new());
    };
    // The customer owes an invoice of the same amount, and this may be the money of that one. Then the sale would be
    // invoiced twice, with the VAT too. Nobody else issues in the series while this looks, so both only see the last ones
    // of the customer.
    let owed: Option<String> = sqlx::query_scalar(
        "with latest as materialized (
             select d.id, d.document_number, d.gross, d.saved_at from documents d
             where d.company_id = current_company() and d.customer_id = $1
             order by d.saved_at desc, d.series_id desc, d.number desc limit $3
         )
         select d.document_number from latest d cross join lateral document_balance(d.id) b
         where d.document_number ~ '^(FT|ND) ' and d.gross >= $2::text::numeric
             and b.outstanding = $2::text::numeric
             and not exists (
                 select from cancellations c
                 where c.company_id = current_company() and c.document_id = d.id
             )
         order by d.saved_at desc, d.id limit 1",
    )
    .bind(customer)
    .bind(&document.gross)
    .bind(LATEST)
    .fetch_optional(&mut *tx)
    .await?;
    // Another one that still counts, with the same money on the same day.
    let received: Vec<_> = document.payments.iter().map(|it| &it.amount).collect();
    let days: Vec<_> = document.payments.iter().map(|it| &it.date).collect();
    let repeated: Option<String> = sqlx::query_scalar(
        "with documents_of as materialized (
             select d.id, d.document_number, d.system_entry_date, d.saved_at from documents d
             where d.company_id = current_company() and d.customer_id = $1
             order by d.saved_at desc, d.series_id desc, d.number desc limit $4
         ),
         receipts_of as materialized (
             select r.id, r.document_number, r.system_entry_date, r.saved_at from receipts r
             where r.company_id = current_company() and r.customer_id = $1
             order by r.saved_at desc, r.series_id desc, r.number desc limit $4
         ),
         -- One at a time, or Postgres could read every payment of the company.
         others as (
             select d.document_number, d.system_entry_date, d.saved_at, p.amount, p.same_day
             from documents_of d cross join lateral (
                 select sum(p.amount) as amount,
                     bool_or(p.date = any($3::text[]::date[])) as same_day
                 from document_payments p
                 where p.company_id = current_company() and p.document_id = d.id
             ) p
             where not exists (
                 select from cancellations c
                 where c.company_id = current_company() and c.document_id = d.id
             )
             union all
             select r.document_number, r.system_entry_date, r.saved_at, p.amount, p.same_day
             from receipts_of r cross join lateral (
                 select sum(p.amount) as amount,
                     bool_or(p.date = any($3::text[]::date[])) as same_day
                 from receipt_payments p
                 where p.company_id = current_company() and p.receipt_id = r.id
             ) p
             where not exists (
                 select from receipt_cancellations c
                 where c.company_id = current_company() and c.receipt_id = r.id
             )
         )
         select document_number || ' ' || to_char(system_entry_date, 'HH24:MI') from others
         where same_day and amount = (select sum(a::numeric) from unnest($2::text[]) a)
         order by saved_at desc, document_number limit 1",
    )
    .bind(customer)
    .bind(received)
    .bind(days)
    .bind(LATEST)
    .fetch_optional(tx)
    .await?;
    let told = |code, value: Option<String>| {
        value.map(|value| FieldProblem {
            value: Some(value),
            ..FieldProblem::new(code, "payments")
        })
    };
    let owed = told(ProblemCode::MayPayInvoice, owed);
    let repeated = told(ProblemCode::RepeatedPayment, repeated);
    Ok(owed.into_iter().chain(repeated).collect())
}

#[derive(Default)]
struct Found(Vec<FieldProblem>);

impl Found {
    fn add(&mut self, code: ProblemCode, field: &'static str) {
        self.0.push(FieldProblem::new(code, field));
    }

    fn add_in(&mut self, line: u16, code: ProblemCode, field: &'static str) {
        self.0.push(FieldProblem::new(code, field).in_line(line));
    }

    fn amount(&mut self, line: u16, text: Option<&str>, field: &'static str) -> Option<Decimal> {
        let amount = text.ok_or(ProblemCode::Required);
        let amount = amount.and_then(|it| cents(it).map_err(in_a_draft));
        amount.map_err(|code| self.add_in(line, code, field)).ok()
    }

    /// Every amount fits by itself, but together they may not.
    fn add_up(&mut self, amounts: &[Option<Decimal>], field: &'static str) -> Option<Decimal> {
        let amounts: Vec<_> = amounts.iter().copied().collect::<Option<_>>()?;
        let mut amounts = amounts.into_iter();
        let sum = amounts.try_fold(Decimal::new(0, 2), |sum, it| sum.checked_add(it));
        if sum.is_none() {
            self.add(ProblemCode::TooLarge, field);
        }
        sum
    }

    /// A result that lost its cents doesn't fit either.
    fn subtract(&mut self, left: Decimal, received: Decimal) -> Option<Decimal> {
        let missing = left.checked_sub(received).filter(|it| it.scale() == 2);
        if missing.is_none() {
            self.add(ProblemCode::TooLarge, "payments");
        }
        missing
    }

    fn one_of(&mut self, line: u16, text: Option<&str>, known: &[&str], field: &'static str) {
        let code = match text {
            None | Some("") => ProblemCode::Required,
            Some(text) if !known.contains(&text) => ProblemCode::Invalid,
            Some(_) => return,
        };
        self.add_in(line, code, field);
    }

    /// What they add up to. `None` if one of them is wrong.
    fn withholdings(&mut self, withholdings: &[DraftWithholding]) -> Option<Decimal> {
        let mut amounts = Vec::with_capacity(withholdings.len());
        for (line, it) in (1..).zip(withholdings) {
            let kind = it.kind.as_deref();
            self.one_of(line, kind, &WITHHOLDINGS, "withholdings.kind");
            let law = it.description.as_deref().unwrap_or_default();
            if let Some((code, value)) = wrong_law(kind.unwrap_or_default(), law) {
                let problem = FieldProblem::new(in_a_draft(code), "withholdings.description");
                self.0.push(FieldProblem {
                    value,
                    ..problem.in_line(line)
                });
            }
            amounts.push(self.amount(line, it.amount.as_deref(), "withholdings.amount"));
        }
        self.add_up(&amounts, "withholdings")
    }

    /// The same for the payments. `left` is for one that doesn't say how much it is.
    fn payments(&mut self, payments: &[DraftPayment], left: Option<Decimal>) -> Option<Decimal> {
        let mut amounts = Vec::with_capacity(payments.len());
        for (line, it) in (1..).zip(payments) {
            let mechanism = it.mechanism.as_deref();
            self.one_of(line, mechanism, &MECHANISMS, "payments.mechanism");
            let field = "payments.amount";
            amounts.push(match (&it.amount, left) {
                // Nobody knows how much is of each one.
                (None, Some(left)) if payments.len() == 1 => {
                    if left.is_zero() {
                        self.add_in(line, ProblemCode::Zero, field);
                    }
                    // Below zero, more was withheld than what there was to pay.
                    Some(left.max(Decimal::new(0, 2)))
                }
                (None, None) if payments.len() == 1 => None,
                (amount, _) => self.amount(line, amount.as_deref(), field),
            });
        }
        self.add_up(&amounts, "payments")
    }

    /// Whether every payment is of the day of the sale, and nothing else is wrong with it.
    fn days(&mut self, payments: &[DraftPayment], sale: &Sale<'_>) -> bool {
        let before = self.0.len();
        for (line, it) in (1..).zip(payments) {
            let day = it.date.as_deref().unwrap_or(sale.date);
            let mut sold = sale.days.iter().map(|it| it.unwrap_or(sale.date));
            let code = if let Some(code) = it.date.as_deref().and_then(wrong_date) {
                in_a_draft(code)
            } else if day > sale.today {
                ProblemCode::PaymentInFuture
            } else if day > sale.date {
                ProblemCode::PaymentAfterDocument
            } else if sold.clone().any(|sold| sold < day) {
                ProblemCode::SoldBefore
            } else if sold.any(|sold| sold > day) {
                ProblemCode::PaidBeforeSale
            } else {
                continue;
            };
            self.add_in(line, code, "payments.date");
        }
        self.0.len() == before
    }
}

/// The rules of an amount, a date and a law are the ones of a receipt.
fn in_a_draft(code: ReceiptProblemCode) -> ProblemCode {
    use ReceiptProblemCode as Code;
    match code {
        Code::Required => ProblemCode::Required,
        Code::Zero => ProblemCode::Zero,
        Code::Negative => ProblemCode::Negative,
        Code::TooPrecise => ProblemCode::TooPrecise,
        Code::TooLong => ProblemCode::TooLong,
        Code::DateTooOld => ProblemCode::DateTooOld,
        Code::InvalidCharacters => ProblemCode::InvalidCharacters,
        Code::CannotPrint => ProblemCode::CannotPrint,
        Code::NotAnItem => ProblemCode::NotAnItem,
        _ => ProblemCode::Invalid,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use std::slice;

    const MONDAY: &str = "2026-12-28";
    const TUESDAY: &str = "2026-12-29";
    const WEDNESDAY: &str = "2026-12-30";
    const THURSDAY: &str = "2026-12-31";

    /// An invoice-receipt of 123 euros, with everything on the same day.
    fn sale() -> Sale<'static> {
        Sale {
            kind: "FR",
            cash_vat: false,
            date: WEDNESDAY,
            today: WEDNESDAY,
            days: vec![None, Some(WEDNESDAY)],
            gross: Some(Decimal::new(12300, 2)),
        }
    }

    fn payment(mechanism: &str, amount: Option<&str>, date: Option<&str>) -> DraftPayment {
        DraftPayment {
            mechanism: Some(mechanism.into()),
            amount: amount.map(Into::into),
            date: date.map(Into::into),
        }
    }

    fn cash(amount: &str) -> DraftPayment {
        payment("NU", Some(amount), None)
    }

    fn withheld(kind: &str, description: &str, amount: &str) -> DraftWithholding {
        DraftWithholding {
            kind: Some(kind.into()),
            description: Some(description.into()),
            amount: Some(amount.into()),
        }
    }

    const LAW: &str = "Artigo 101.º, n.º 1, alínea b), do Código do IRS";

    /// Of the whole sale, however little was in cash, and never a problem.
    #[test]
    fn cash_in_a_large_sale_is_to_confirm() {
        let large = ("large_sale_in_cash", 0, "payments", None);
        let transfer = |amount| payment("TB", Some(amount), None);
        let kept = Paid {
            withholdings: vec![withheld("IRS", LAW, "500")],
            ..paid(vec![cash("2500")])
        };
        for (gross, paid, is_large) in [
            (300_000, paid(vec![cash("3000")]), true),
            (299_999, paid(vec![cash("2999.99")]), false),
            (300_000, paid(vec![transfer("2999.99"), cash("0.01")]), true),
            (300_000, paid(vec![transfer("3000")]), false),
            // What was withheld is of the sale too.
            (300_000, kept, true),
            // All of it, without saying how much it is.
            (300_000, paid(vec![payment("NU", None, None)]), true),
            // Not notes and coins.
            (300_000, paid(vec![payment("DE", None, None)]), false),
        ] {
            let of = Sale {
                gross: Some(Decimal::new(gross, 2)),
                ..sale()
            };
            let examined = paid.examine(&of);
            assert_eq!(examined.problems, [], "{paid:?}");
            let expected: Vec<_> = is_large.then(|| large.clone()).into_iter().collect();
            assert_eq!(told(examined.warnings), expected, "{gross} {paid:?}");
        }
    }

    fn paid(payments: Vec<DraftPayment>) -> Paid {
        Paid {
            payments,
            ..Paid::default()
        }
    }

    type Told = Vec<(&'static str, u16, &'static str, Option<String>)>;

    fn told(problems: Vec<FieldProblem>) -> Told {
        let told = |it: FieldProblem| {
            let field = it.field.unwrap_or_default();
            (it.code.code(), it.line.unwrap_or(0), field, it.value)
        };
        problems.into_iter().map(told).collect()
    }

    fn problems(paid: &Paid, sale: &Sale<'_>) -> Told {
        told(paid.examine(sale).problems)
    }

    fn one(
        code: &'static str,
        line: u16,
        field: &'static str,
        value: Option<&str>,
    ) -> (&'static str, u16, &'static str, Option<String>) {
        (code, line, field, value.map(Into::into))
    }

    #[test]
    fn what_was_paid_gives_the_total() {
        let with_tax = Paid {
            withholdings: vec![withheld("IRS", LAW, "23")],
            ..paid(vec![cash("100")])
        };
        for right in [
            paid(vec![cash("123")]),
            paid(vec![cash("123.00")]),
            paid(vec![payment("MB", None, Some(WEDNESDAY))]),
            paid(vec![cash("100"), payment("CD", Some("23"), None)]),
            with_tax.clone(),
            // All that is left, without what the customer kept.
            Paid {
                payments: vec![payment("TB", None, None)],
                waives_withholding: true,
                withholdings: vec![withheld("IS", "17.3.4", "23")],
            },
        ] {
            let examined = right.examine(&sale());
            assert_eq!(
                (examined.problems, examined.warnings),
                (vec![], vec![]),
                "{right:?}"
            );
        }
        let missing = one("paid_too_little", 0, "payments", Some("50.00"));
        assert_eq!(problems(&paid(vec![cash("73")]), &sale()), [missing]);
        // Not even a cent.
        let missing = one("paid_too_little", 0, "payments", Some("0.01"));
        assert_eq!(problems(&paid(vec![cash("122.99")]), &sale()), [missing]);
        let over = one("paid_too_much", 0, "payments", Some("0.01"));
        assert_eq!(problems(&paid(vec![cash("123.01")]), &sale()), [over]);
        // More was withheld than what there was to pay.
        let all_kept = Paid {
            withholdings: vec![withheld("IRS", LAW, "123.01")],
            ..paid(vec![payment("TB", None, None)])
        };
        let over = one("paid_too_much", 0, "payments", Some("0.01"));
        assert_eq!(problems(&all_kept, &sale()), [over]);
    }

    /// It can still go: a part can be the reimbursement of expenses.
    #[test]
    fn warns_of_tax_that_was_withheld_and_waived() {
        let told = |kind, waives_withholding| {
            let both = Paid {
                withholdings: vec![withheld(kind, LAW, "23")],
                waives_withholding,
                ..paid(vec![cash("100")])
            };
            let warnings = both.examine(&sale()).warnings;
            let warnings = warnings.into_iter().map(|it| (it.code, it.field));
            warnings.collect::<Vec<_>>()
        };
        let both = (ProblemCode::WithheldAndWaived, Some("waives_withholding"));
        assert_eq!(told("IRS", true), [both]);
        assert_eq!(told("IRC", true), [both]);
        assert_eq!(told("IS", true), []);
        assert_eq!(told("IRS", false), []);
    }

    #[test]
    fn something_has_to_be_received() {
        let required = one("required", 0, "payments", None);
        assert_eq!(
            problems(&Paid::default(), &sale()),
            slice::from_ref(&required)
        );
        // What the customer kept isn't money that came in.
        let only_kept = Paid {
            withholdings: vec![withheld("IRS", LAW, "123")],
            ..Paid::default()
        };
        assert_eq!(problems(&only_kept, &sale()), [required]);
        let nothing_left = Paid {
            withholdings: vec![withheld("IRS", LAW, "123")],
            ..paid(vec![payment("TB", None, None)])
        };
        let zero = one("zero", 1, "payments.amount", None);
        assert_eq!(problems(&nothing_left, &sale()), [zero]);
        let free = Sale {
            gross: Some(Decimal::ZERO),
            ..sale()
        };
        let nothing = one("nothing_to_pay", 0, "payments", None);
        assert_eq!(
            problems(&paid(vec![payment("NU", None, None)]), &free),
            [nothing]
        );
    }

    #[test]
    fn the_sale_and_the_payment_are_of_the_same_day() {
        let on = |day| paid(vec![payment("NU", None, day)]);
        let sold = |days: &[Option<&'static str>]| Sale {
            days: days.to_vec(),
            ..sale()
        };
        let field = "payments.date";
        // The service was yesterday, and the money came in today.
        let before = one("sold_before", 1, field, None);
        assert_eq!(problems(&on(None), &sold(&[Some(TUESDAY)])), [before]);
        // The money came in yesterday, and the service was today.
        let after = one("paid_before_sale", 1, field, None);
        assert_eq!(problems(&on(Some(TUESDAY)), &sold(&[None])), [after]);
        // The service is only tomorrow. An advance payment has the day in which it came in.
        let after = one("paid_before_sale", 1, field, None);
        assert_eq!(problems(&on(None), &sold(&[Some(THURSDAY)])), [after]);
        // One of the lines is of another day.
        let before = one("sold_before", 1, field, None);
        assert_eq!(problems(&on(None), &sold(&[None, Some(MONDAY)])), [before]);
        // The second payment is of another day.
        let two = paid(vec![cash("100"), payment("TB", Some("23"), Some(TUESDAY))]);
        let after = one("paid_before_sale", 2, field, None);
        assert_eq!(problems(&two, &sale()), [after]);
    }

    #[test]
    fn a_late_document_is_only_a_warning() {
        let late = paid(vec![payment("NU", None, Some(MONDAY))]);
        let of_monday = Sale {
            days: vec![Some(MONDAY)],
            ..sale()
        };
        let examined = late.examine(&of_monday);
        assert_eq!(told(examined.problems), []);
        let earlier = one("paid_earlier", 1, "payments.date", None);
        assert_eq!(told(examined.warnings), [earlier]);
        // Nothing to say while something else is wrong with the days.
        assert_eq!(told(late.examine(&sale()).warnings), []);
    }

    #[test]
    fn says_how_much_there_is_to_receive() {
        let to_receive = |paid: &Paid, sale: &Sale<'_>| {
            let amount = paid.examine(sale).to_receive;
            amount.map(|it| it.to_string())
        };
        let with_tax = |amount| Paid {
            withholdings: vec![withheld("IRS", LAW, amount)],
            ..Paid::default()
        };
        // Also before anyone says how it was paid.
        assert_eq!(
            to_receive(&Paid::default(), &sale()).as_deref(),
            Some("123.00")
        );
        assert_eq!(
            to_receive(&with_tax("23"), &sale()).as_deref(),
            Some("100.00")
        );
        assert_eq!(to_receive(&with_tax("123"), &sale()), None);
        assert_eq!(to_receive(&with_tax("x"), &sale()), None);
        let invoice = Sale {
            kind: "FT",
            ..sale()
        };
        assert_eq!(to_receive(&paid(vec![cash("1")]), &invoice), None);
    }

    /// Each amount fits in a `Decimal`, and all of them together don't.
    #[test]
    fn what_is_too_much_to_add_up_is_refused() {
        let huge = "700000000000000000000000000";
        let many = paid(vec![cash(huge); 120]);
        let too_large = one("too_large", 0, "payments", None);
        assert_eq!(problems(&many, &sale()), slice::from_ref(&too_large));
        // Two of them still fit, but without their cents.
        let two = paid(vec![cash("700000000000000000000000000.01"); 2]);
        assert_eq!(problems(&two, &sale()), slice::from_ref(&too_large));
        let kept = Paid {
            withholdings: vec![withheld("IRS", LAW, huge); 120],
            ..paid(vec![cash("1")])
        };
        let of_tax = one("too_large", 0, "withholdings", None);
        assert_eq!(problems(&kept, &sale()), [of_tax]);
        // Each of the two sums still fits.
        let both = Paid {
            withholdings: vec![withheld("IRS", LAW, huge)],
            ..paid(vec![cash(huge)])
        };
        assert_eq!(problems(&both, &sale()), [too_large]);
        // The most that still fits is only too much.
        let one_of_them = problems(&paid(vec![cash(huge)]), &sale());
        assert_eq!(one_of_them[0].0, "paid_too_much");
    }

    #[test]
    fn only_what_already_came_in() {
        let on = |day| paid(vec![payment("NU", None, Some(day))]);
        let sold = |date, day| Sale {
            date,
            days: vec![Some(day)],
            ..sale()
        };
        let future = one("payment_in_future", 1, "payments.date", None);
        assert_eq!(
            problems(&on(THURSDAY), &sold(THURSDAY, THURSDAY)),
            slice::from_ref(&future)
        );
        // A document with a date in the future, that says nothing about the payment.
        let nobody_said = paid(vec![payment("NU", None, None)]);
        let later = Sale {
            date: THURSDAY,
            days: vec![None],
            ..sale()
        };
        assert_eq!(problems(&nobody_said, &later), [future]);
        let after = one("payment_after_document", 1, "payments.date", None);
        assert_eq!(problems(&on(WEDNESDAY), &sold(TUESDAY, WEDNESDAY)), [after]);
    }

    #[test]
    fn says_what_is_wrong_with_each_one() {
        let field = "payments.amount";
        let wrong = paid(vec![
            DraftPayment::default(),
            payment("XX", Some("0"), Some("1999-12-31")),
            payment("NU", Some("-1"), None),
            payment("NU", Some("1.005"), None),
        ]);
        assert_eq!(
            problems(&wrong, &sale()),
            [
                one("required", 1, "payments.mechanism", None),
                one("required", 1, field, None),
                one("invalid", 2, "payments.mechanism", None),
                one("zero", 2, field, None),
                one("negative", 3, field, None),
                one("too_precise", 4, field, None),
                one("date_too_old", 2, "payments.date", None),
            ]
        );
        let long = "a".repeat(61);
        let wrong = Paid {
            withholdings: vec![
                DraftWithholding::default(),
                withheld("IVA", LAW, "1"),
                withheld("IS", LAW, "1"),
                withheld("IRS", &long, "0"),
                withheld("IRC", "Artigo 😀", "1"),
            ],
            ..paid(vec![cash("120")])
        };
        let (kind, law) = ("withholdings.kind", "withholdings.description");
        assert_eq!(
            problems(&wrong, &sale()),
            [
                one("required", 1, kind, None),
                one("required", 1, law, None),
                one("required", 1, "withholdings.amount", None),
                one("invalid", 2, kind, None),
                one("not_an_item", 3, law, None),
                one("too_long", 4, law, None),
                one("zero", 4, "withholdings.amount", None),
                one("cannot_print", 5, law, Some("😀")),
            ]
        );
    }

    #[test]
    fn only_an_invoice_receipt_takes_it() {
        for kind in ["FT", "NC", "ND"] {
            let other = Sale { kind, ..sale() };
            assert_eq!(problems(&Paid::default(), &other), []);
            let only = one("only_in_invoice_receipts", 0, "payments", None);
            assert_eq!(
                problems(&paid(vec![cash("1")]), &other),
                slice::from_ref(&only)
            );
            let waives = Paid {
                waives_withholding: true,
                ..Paid::default()
            };
            assert_eq!(problems(&waives, &other), [only]);
        }
        let cash_vat = Sale {
            cash_vat: true,
            ..sale()
        };
        let refused = one("cash_vat_receipt", 0, "series_id", None);
        assert_eq!(problems(&paid(vec![cash("123")]), &cash_vat), [refused]);
    }

    #[test]
    fn a_sale_that_is_not_added_up_yet_says_nothing_about_the_total() {
        let unfinished = Sale {
            gross: None,
            ..sale()
        };
        assert_eq!(problems(&paid(vec![cash("1")]), &unfinished), []);
        assert_eq!(
            problems(&paid(vec![payment("NU", None, None)]), &unfinished),
            []
        );
    }
}
