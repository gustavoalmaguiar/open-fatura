// SPDX-License-Identifier: AGPL-3.0-or-later
//! What a new line with a product probably has: its price, its VAT, and where they come from.
#![allow(clippy::unwrap_used)]

mod common;

use common::{ADMIN, APP, Company, Setup, producer, setup};
use open_fatura_motor::{TaxRegion, VatCategory, vat_rate};
use open_fatura_servidor::{
    Document, DraftError, IssueError, Issuer, Keys, LineProposal, LineToPropose, ProductContent,
    ProposalRequest, ProposalSource, ProposalsRequest, RecordError, SavedProduct, UsualTerms,
};
use sqlx::{AssertSqlSafe, Executor};
use std::sync::Arc;
use uuid::Uuid;

use ProposalSource::{LastSale, Record};

/// Before the rates of 2027, whatever the day of the test.
const DAY: &str = "2026-12-28";

fn terms(price: &str, category: &str, reason: &str) -> UsualTerms {
    let known = |it: &str| (!it.is_empty()).then(|| it.to_string());
    UsualTerms {
        unit_price: known(price),
        vat_category: known(category),
        exemption_code: known(reason),
    }
}

fn product(usual: Option<UsualTerms>) -> ProductContent {
    ProductContent {
        code: None,
        kind: "S".into(),
        description: "Consultoria".into(),
        unit: "h".into(),
        usual,
    }
}

async fn read(it: &Setup) -> SavedProduct {
    let (company, id) = (it.company.id, it.company.product);
    let read = it.issuer.product(company, &it.company.ana, id);
    read.await.unwrap()
}

async fn save(
    it: &Setup,
    content: &ProductContent,
) -> Result<SavedProduct, RecordError<SavedProduct>> {
    let (company, id) = (it.company.id, it.company.product);
    let revision = read(it).await.revision;
    it.issuer
        .change_product(company, &it.company.ana, id, revision, content)
        .await
}

/// Writes the usual terms in the record. Documents have no fractions of a second, so what comes after one of them
/// has to be in another second.
async fn set_usual(it: &Setup, usual: UsualTerms) {
    save(it, &product(Some(usual))).await.unwrap();
}

/// As if someone had changed both of them later.
async fn age_usual(it: &Setup, seconds: i64) {
    it.tamper(&format!(
        "update products set usual_price_since = usual_price_since + interval '{seconds} seconds',
             usual_vat_since = usual_vat_since + interval '{seconds} seconds'
             where id = '{}'",
        it.company.product
    ))
    .await;
}

fn asking(company: &Company) -> ProposalRequest<'_> {
    ProposalRequest {
        company: company.id,
        session: &company.ana,
        product: company.product,
        customer: Some(company.customer),
        date: Some(DAY),
        tax_point_date: None,
    }
}

async fn propose(it: &Setup) -> LineProposal {
    it.issuer.propose_line(asking(&it.company)).await.unwrap()
}

fn prices(proposal: &LineProposal) -> Vec<(&str, ProposalSource)> {
    let prices = proposal.prices.iter();
    prices
        .map(|it| (it.unit_price.as_str(), it.source))
        .collect()
}

/// The only one, if there is no doubt.
fn price(proposal: &LineProposal) -> Option<(&str, ProposalSource)> {
    let mut prices = prices(proposal);
    assert!(prices.len() < 2, "{prices:?}");
    prices.pop()
}

/// The category, the region, the rate, the reason and the source.
type Vat<'a> = (
    &'a str,
    &'a str,
    Option<&'a str>,
    Option<&'a str>,
    ProposalSource,
);

fn vats(proposal: &LineProposal) -> Vec<Vat<'_>> {
    let vats = proposal.vat.iter().map(|it| {
        let (percent, reason) = (it.vat_percent.as_deref(), it.exemption_code.as_deref());
        let (category, region) = (it.vat_category.as_str(), it.tax_region.as_str());
        (category, region, percent, reason, it.source)
    });
    vats.collect()
}

fn vat(proposal: &LineProposal) -> Option<Vat<'_>> {
    let mut vats = vats(proposal);
    assert!(vats.len() < 2, "{vats:?}");
    vats.pop()
}

/// Issues an invoice of one line to the customer, with what the SQL sets in it.
async fn sell(it: &mut Setup, set: &str) -> Document {
    let draft = it.company.draft(&mut it.app).await;
    let sql = format!(
        "delete from draft_lines where draft_id = '{draft}' and line_number = 3;
         update draft_lines set quantity = 1, unit_price = 50 where draft_id = '{draft}';
         update draft_lines set {set} where draft_id = '{draft}'"
    );
    it.company.run(&mut it.app, &sql).await.unwrap();
    it.try_issue(draft).await.unwrap()
}

/// Issues a note over the only line of an invoice, with what the SQL sets in it.
async fn correct(it: &mut Setup, kind: &str, invoice: &Document, line: (&str, &str), set: &str) {
    let company = it.company.id;
    let exists = format!("select count(*) from series where kind = '{kind}'");
    if it.company.get::<i64>(&mut it.app, &exists).await == 0 {
        it.company.add_series(&mut it.app, kind, "N").await;
    }
    let find = format!("select id from series where kind = '{kind}'");
    let series = it.company.get(&mut it.app, &find).await;
    let lines = [(1, line.0, line.1)];
    let note = it
        .company
        .note(&mut it.app, series, invoice.id, &lines)
        .await;
    let sql = format!(
        "update draft_lines set {set} where company_id = '{company}' and draft_id = '{note}'"
    );
    it.company.run(&mut it.app, &sql).await.unwrap();
    it.try_issue(note).await.unwrap();
}

#[tokio::test]
async fn proposes_what_is_known_and_says_where_it_comes_from() {
    let mut it = setup().await;
    // Nobody knows anything yet.
    let nothing = propose(&it).await;
    assert_eq!((price(&nothing), vat(&nothing)), (None, None));
    assert_eq!(nothing.usual, UsualTerms::default());

    set_usual(&it, terms("60.00", "INT", "")).await;
    let from_record = propose(&it).await;
    assert_eq!(price(&from_record), Some(("60", Record)));
    let expected = ("INT", "PT", Some("13"), None, Record);
    assert_eq!(vat(&from_record), Some(expected));
    assert_eq!(from_record.prices[0].sale, None);
    assert_eq!(from_record.vat[0].sale, None);

    // The last sale wins, and the record is still there to compare.
    let invoice = sell(&mut it, "quantity = 3, discount_percent = 10").await;
    let from_sale = propose(&it).await;
    assert_eq!(price(&from_sale), Some(("50", LastSale)));
    let expected = ("NOR", "PT", Some("23"), None, LastSale);
    assert_eq!(vat(&from_sale), Some(expected));
    assert_eq!(from_sale.usual, terms("60", "INT", ""));
    // Whoever sees the price also sees that it was for three, and less 10%.
    let last = from_sale.prices[0].sale.as_ref().unwrap();
    assert_eq!((last.document.id, &last.date), (invoice.id, &invoice.date));
    assert_eq!(last.document.document_number, invoice.document_number);
    let terms_of_sale = [
        &last.quantity,
        &last.unit,
        &last.unit_price,
        &last.discount_percent,
    ];
    assert_eq!(terms_of_sale, ["3", "h", "50", "10"]);
    assert_eq!(from_sale.vat[0].sale.as_ref(), Some(last));

    // Someone changes the record after the sale. The price can be one that was agreed with this customer, and
    // nobody's rate changes in silence, so a person chooses.
    set_usual(&it, terms("65", "RED", "")).await;
    age_usual(&it, 60).await;
    let newer = propose(&it).await;
    assert_eq!(prices(&newer), [("50", LastSale), ("65", Record)]);
    let record = ("RED", "PT", Some("6"), None, Record);
    assert_eq!(vats(&newer), [expected, record]);
    assert_eq!(newer.prices[0].sale.as_ref().unwrap().unit_price, "50");

    // The same price written in another way is no doubt.
    set_usual(&it, terms("50.00", "NOR", "")).await;
    age_usual(&it, 60).await;
    let same = propose(&it).await;
    assert_eq!(price(&same), Some(("50", LastSale)));
    assert_eq!(vat(&same).unwrap().4, LastSale);

    // And then sold it again, which answers it for the next one.
    set_usual(&it, terms("65", "RED", "")).await;
    sell(&mut it, "unit_price = 55").await;
    let answered = propose(&it).await;
    assert_eq!(price(&answered), Some(("55", LastSale)));
    assert_eq!(vat(&answered), Some(expected));

    // What this customer pays says nothing about the others.
    for customer in [None, Some(another_customer(&mut it).await)] {
        let request = ProposalRequest {
            customer,
            ..asking(&it.company)
        };
        let other = it.issuer.propose_line(request).await.unwrap();
        assert_eq!(price(&other), Some(("65", Record)));
        assert_eq!(vat(&other).unwrap().4, Record);
    }
}

/// Someone who fills in the records for the first time says nothing about who already buys.
#[tokio::test]
async fn filling_in_the_record_is_not_a_change() {
    let mut it = setup().await;
    let theirs = "unit_price = 45, tax_region = 'PT-MA', vat_category = 'ISE', vat_percent = 0,
        exemption_code = 'M10'";
    sell(&mut it, theirs).await;
    let expected = ("ISE", "PT-MA", Some("0"), Some("M10"), LastSale);
    for usual in [terms("60", "NOR", ""), terms("60", "NOR", "")] {
        set_usual(&it, usual).await;
        age_usual(&it, 60).await;
        let proposal = propose(&it).await;
        assert_eq!(price(&proposal), Some(("45", LastSale)));
        assert_eq!(vat(&proposal), Some(expected));
    }
    // From here on someone is changing it, also by erasing it first.
    set_usual(&it, UsualTerms::default()).await;
    set_usual(&it, terms("70", "NOR", "")).await;
    age_usual(&it, 60).await;
    let proposal = propose(&it).await;
    assert_eq!(prices(&proposal), [("45", LastSale), ("70", Record)]);
    let record = ("NOR", "PT-MA", Some("22"), None, Record);
    assert_eq!(vats(&proposal), [expected, record]);
}

/// Who buys, and not the product, is why there is no VAT. The record can never say otherwise.
#[tokio::test]
async fn a_reverse_charge_of_the_last_sale_wins() {
    let mut it = setup().await;
    set_usual(&it, terms("50", "RED", "")).await;
    for reason in ["M40", "M05", "M16"] {
        let without = format!("vat_category = 'ISE', vat_percent = 0, exemption_code = '{reason}'");
        sell(&mut it, &without).await;
        for usual in [terms("50", "NOR", ""), terms("50", "ISE", "M07")] {
            set_usual(&it, usual).await;
            age_usual(&it, 60).await;
            let expected = ("ISE", "PT", Some("0"), Some(reason), LastSale);
            assert_eq!(vat(&propose(&it).await), Some(expected));
        }
    }
}

async fn another_customer(it: &mut Setup) -> Uuid {
    let (company, id) = (it.company.id, Uuid::now_v7());
    let sql = format!(
        "insert into customers (company_id, id, code, name, address, city, postal_code, country)
             values ('{company}', '{id}', 'C9', 'Outro', 'Rua', 'Porto', '4000-001', 'PT')"
    );
    it.company.run(&mut it.app, &sql).await.unwrap();
    id
}

/// A price that goes up in January puts nobody's VAT in doubt.
#[tokio::test]
async fn the_price_and_the_vat_change_apart() {
    let mut it = setup().await;
    set_usual(&it, terms("40", "RED", "")).await;
    set_usual(&it, terms("50", "INT", "")).await;
    let without = "tax_region = 'PT-MA', vat_category = 'ISE', vat_percent = 0,
        exemption_code = 'M10'";
    sell(&mut it, without).await;
    age_usual(&it, -3600).await;
    set_usual(&it, terms("70", "INT", "")).await;
    // The VAT is still from almost an hour before the sale.
    age_usual(&it, 60).await;
    let proposal = propose(&it).await;
    assert_eq!(prices(&proposal), [("50", LastSale), ("70", Record)]);
    let last = ("ISE", "PT-MA", Some("0"), Some("M10"), LastSale);
    assert_eq!(vat(&proposal), Some(last));
    // Someone has to confirm it, and reads what the document would say.
    let mention = proposal.vat[0].exemption_mention.as_deref();
    assert_eq!(mention, Some("IVA – regime de isenção"));

    // The product changed to another rate, and only a person knows if this customer still has none. The region is
    // the one of the customer in both.
    set_usual(&it, terms("70", "NOR", "")).await;
    age_usual(&it, 60).await;
    let record = ("NOR", "PT-MA", Some("22"), None, Record);
    assert_eq!(vats(&propose(&it).await), [last, record]);
    // The same between two reasons.
    set_usual(&it, terms("70", "ISE", "M07")).await;
    age_usual(&it, 60).await;
    let record = ("ISE", "PT-MA", Some("0"), Some("M07"), Record);
    assert_eq!(vats(&propose(&it).await), [last, record]);
    // And if it's the record that says why there is none.
    sell(&mut it, "vat_percent = 23").await;
    age_usual(&it, 60).await;
    let expected = [
        ("NOR", "PT", Some("23"), None, LastSale),
        ("ISE", "PT", Some("0"), Some("M07"), Record),
    ];
    assert_eq!(vats(&propose(&it).await), expected);
}

/// Whoever has to choose sees since when the record says it. Nobody keeps when it was first filled in, so then
/// there is no day, instead of one that isn't true.
#[tokio::test]
async fn a_proposal_of_the_record_says_when_it_changed() {
    let mut it = setup().await;
    let days = async |it: &Setup| {
        let proposal = propose(it).await;
        let price = proposal
            .prices
            .iter()
            .map(|it| (it.source, it.changed_on.clone()));
        let vat = proposal
            .vat
            .iter()
            .map(|it| (it.source, it.changed_on.clone()));
        (price.collect::<Vec<_>>(), vat.collect::<Vec<_>>())
    };
    set_usual(&it, terms("50", "NOR", "")).await;
    assert_eq!(
        days(&it).await,
        (vec![(Record, None)], vec![(Record, None)])
    );
    sell(&mut it, "unit_price = 50").await;
    assert_eq!(
        days(&it).await,
        (vec![(LastSale, None)], vec![(LastSale, None)])
    );

    // Only the price, and then the VAT. In the Azores, half past midnight in Lisbon is still the day before.
    set_usual(&it, terms("60", "NOR", "")).await;
    let next = "2099-06-12 23:30+00";
    it.tamper(&format!("update products set usual_price_since = '{next}'"))
        .await;
    let june = |day: &str| Some(format!("2099-06-{day}"));
    let both = |day: Option<String>| vec![(LastSale, None), (Record, day)];
    assert_eq!(days(&it).await, (both(june("13")), vec![(LastSale, None)]));
    set_usual(&it, terms("60", "INT", "")).await;
    it.tamper("update products set usual_vat_since = '2099-06-20 23:30+00'")
        .await;
    assert_eq!(days(&it).await, (both(june("13")), both(june("21"))));
    it.as_owner("update companies set time_zone = 'Atlantic/Azores'")
        .await;
    assert_eq!(days(&it).await, (both(june("12")), both(june("20"))));

    // If someone erases it first, it's the day when it stopped saying the other one.
    set_usual(&it, UsualTerms::default()).await;
    it.tamper("update products set usual_price_since = '2099-07-01 12:00+00'")
        .await;
    set_usual(&it, terms("70", "", "")).await;
    assert_eq!(days(&it).await.0, both(Some("2099-07-01".into())));
}

/// The rate is always the one of the table of the engine for that day, and never one that was kept.
#[tokio::test]
async fn the_rate_is_the_one_of_the_day_and_of_the_region() {
    let mut it = setup().await;
    set_usual(&it, terms("", "NOR", "")).await;
    let on = async |it: &Setup, day: &str| {
        let request = ProposalRequest {
            date: Some(day),
            ..asking(&it.company)
        };
        it.issuer.propose_line(request).await.unwrap()
    };
    for (zone, region, code) in [
        ("Atlantic/Azores", TaxRegion::AZORES, "PT-AC"),
        ("Atlantic/Madeira", TaxRegion::MADEIRA, "PT-MA"),
        ("Europe/Lisbon", TaxRegion::MAINLAND, "PT"),
    ] {
        it.as_owner(&format!("update companies set time_zone = '{zone}'"))
            .await;
        // The Azores had another rate until 30 June 2021, and the table doesn't have it.
        for day in ["2021-06-30", "2021-07-01", DAY, "2027-01-01"] {
            let expected = vat_rate(region, VatCategory::Normal, day).map(|it| it.to_string());
            let proposal = on(&it, day).await;
            assert_eq!(proposal.tax_point_date, day);
            let expected = ("NOR", code, expected.as_deref(), None, Record);
            assert_eq!(vat(&proposal), Some(expected), "{zone} {day}");
        }
    }
    // The sale was in Madeira, at a rate that isn't the one of the day.
    let madeira = "tax_region = 'PT-MA', vat_percent = 21, tax_point_date = '2012-03-01'";
    sell(&mut it, madeira).await;
    let proposal = propose(&it).await;
    assert_eq!(
        vat(&proposal),
        Some(("NOR", "PT-MA", Some("22"), None, LastSale))
    );
    let sale = proposal.vat[0].sale.as_ref().unwrap();
    assert_eq!(sale.vat_percent, "21");
    // Nobody here knows the rates of other countries, so whoever writes the line does it.
    sell(&mut it, "tax_region = 'ES', vat_percent = 21").await;
    assert_eq!(
        vat(&propose(&it).await),
        Some(("NOR", "ES", None, None, LastSale))
    );

    // Without a day, it's today.
    let request = ProposalRequest {
        date: None,
        ..asking(&it.company)
    };
    let find = "select to_char(now() at time zone 'Europe/Lisbon', 'YYYY-MM-DD')";
    let before: String = it.company.get(&mut it.app, find).await;
    let today = it.issuer.propose_line(request).await.unwrap();
    let after: String = it.company.get(&mut it.app, find).await;
    assert!([before, after].contains(&today.date));
    assert_eq!(today.date, today.tax_point_date);
    for wrong in ["", "2026-02-30", "28-12-2026", "0000-01-01"] {
        let days = [
            ("date", Some(wrong), None),
            ("tax_point_date", None, Some(wrong)),
        ];
        for (field, date, tax_point_date) in days {
            let request = ProposalRequest {
                date,
                tax_point_date,
                ..asking(&it.company)
            };
            let result = it.issuer.propose_line(request).await;
            assert!(
                matches!(result, Err(IssueError::InvalidDay(it)) if it == field),
                "{wrong}"
            );
        }
    }
}

/// The date of the document decides if a reason applies, and the one of the operation decides the rate (Código do
/// IVA, article 18(9)). Whoever checks the draft has to say the same.
#[tokio::test]
async fn the_reason_goes_by_the_document_and_the_rate_by_the_operation() {
    let mut it = setup().await;
    let housing = "vat_category = 'ISE', vat_percent = 0, exemption_code = 'M35'";
    sell(&mut it, housing).await;
    // It applies to invoices from 1 July 2026.
    for (date, tax_point_date, applies) in [
        ("2026-07-02", "2026-06-20", true),
        ("2026-06-30", "2026-06-20", false),
        ("2026-06-30", "2026-07-02", false),
    ] {
        let request = ProposalRequest {
            date: Some(date),
            tax_point_date: Some(tax_point_date),
            ..asking(&it.company)
        };
        let proposal = it.issuer.propose_line(request).await.unwrap();
        assert_eq!(vat(&proposal).is_some(), applies, "{date}");
        let draft = it.company.draft(&mut it.app).await;
        let sql = format!(
            "update drafts set date = '{date}' where id = '{draft}';
             update draft_lines set {housing}, tax_point_date = '{tax_point_date}'
                 where draft_id = '{draft}'"
        );
        it.company.run(&mut it.app, &sql).await.unwrap();
        let (company, ana) = (it.company.id, &it.company.ana);
        let check = it.issuer.check_draft(company, ana, draft).await.unwrap();
        let refused = check
            .problems
            .iter()
            .any(|it| it.field == Some("exemption_code"));
        assert_eq!(refused, !applies, "{date}");
    }
    // Then what the record says is what is left.
    set_usual(&it, terms("50", "RED", "")).await;
    let request = ProposalRequest {
        date: Some("2026-06-30"),
        ..asking(&it.company)
    };
    let proposal = it.issuer.propose_line(request).await.unwrap();
    let record = ("RED", "PT", Some("6"), None, Record);
    assert_eq!(vat(&proposal), Some(record));
    assert_eq!(proposal.ended_exemption.as_deref(), Some("M35"));

    // The old rate of Madeira, for something from before it changed.
    sell(
        &mut it,
        "tax_region = 'PT-MA', vat_category = 'RED', vat_percent = 4",
    )
    .await;
    let request = ProposalRequest {
        tax_point_date: Some("2024-10-01"),
        ..asking(&it.company)
    };
    let proposal = it.issuer.propose_line(request).await.unwrap();
    assert_eq!(vat(&proposal).unwrap().2, Some("4"));
    let request = ProposalRequest {
        tax_point_date: Some("2024-09-30"),
        ..asking(&it.company)
    };
    let proposal = it.issuer.propose_line(request).await.unwrap();
    assert_eq!(vat(&proposal).unwrap().2, None);
}

#[tokio::test]
async fn a_reason_that_ended_is_not_proposed() {
    let it = setup().await;
    set_usual(&it, terms("2", "ISE", "M26")).await;
    // Lei n.º 17/2023, article 3.
    for (day, applies) in [("2024-01-04", true), ("2024-01-05", false)] {
        let request = ProposalRequest {
            date: Some(day),
            ..asking(&it.company)
        };
        let proposal = it.issuer.propose_line(request).await.unwrap();
        assert_eq!(vat(&proposal).is_some(), applies, "{day}");
        let ended = proposal.ended_exemption.as_deref();
        assert_eq!(ended, (!applies).then_some("M26"), "{day}");
        assert_eq!(price(&proposal), Some(("2", Record)));
    }
    // The other one is still there if only one of them ended.
    let mut it = it;
    let old = "vat_category = 'ISE', vat_percent = 0, exemption_code = 'M07'";
    sell(&mut it, old).await;
    set_usual(&it, terms("2", "NOR", "")).await;
    set_usual(&it, terms("2", "ISE", "M26")).await;
    age_usual(&it, 60).await;
    let proposal = propose(&it).await;
    assert_eq!(vat(&proposal).unwrap().3, Some("M07"));
    assert_eq!(proposal.ended_exemption.as_deref(), Some("M26"));
    // Once the last sale answers without any doubt, nobody has to hear about it.
    sell(&mut it, "vat_percent = 23").await;
    age_usual(&it, -120).await;
    let proposal = propose(&it).await;
    assert_eq!(vat(&proposal).unwrap().0, "NOR");
    assert_eq!(proposal.ended_exemption, None);
    // Nor if it's the customer who pays the VAT, however new the record is.
    sell(
        &mut it,
        "vat_category = 'ISE', vat_percent = 0, exemption_code = 'M40'",
    )
    .await;
    age_usual(&it, 240).await;
    let proposal = propose(&it).await;
    assert_eq!(vat(&proposal).unwrap().3, Some("M40"));
    assert_eq!(proposal.ended_exemption, None);
}

#[tokio::test]
async fn only_a_sale_that_still_stands_counts() {
    let mut it = setup().await;
    sell(&mut it, "unit_price = 40").await;
    let is = async |it: &Setup, expected: &str| {
        assert_eq!(price(&propose(it).await), Some((expected, LastSale)));
    };
    is(&it, "40").await;

    let cancelled = sell(&mut it, "unit_price = 500").await;
    is(&it, "500").await;
    it.company
        .cancel(&it.issuer, cancelled.id, "Engano")
        .await
        .unwrap();
    is(&it, "40").await;

    // One of two came back, and the other was still sold at this price. Then nothing is left.
    let invoice = sell(&mut it, "unit_price = 41, quantity = 2").await;
    correct(
        &mut it,
        "NC",
        &invoice,
        ("1", "41"),
        "units_returned = true",
    )
    .await;
    is(&it, "41").await;
    correct(
        &mut it,
        "NC",
        &invoice,
        ("1", "41"),
        "units_returned = true",
    )
    .await;
    is(&it, "40").await;

    // A note says that the price was another, for less and for more. What was given for free, in both ways, isn't a
    // price either. All of them still say which VAT the customer has.
    let reduced = "vat_category = 'RED', vat_percent = 6";
    let only_vat = async |it: &Setup, invoice: &Document| {
        let proposal = propose(it).await;
        assert_eq!(price(&proposal), Some(("40", LastSale)));
        assert_eq!(vat(&proposal).unwrap().0, "RED");
        let sale = proposal.vat[0].sale.as_ref().unwrap();
        assert_eq!(sale.document.id, invoice.id);
    };
    let invoice = sell(&mut it, &format!("unit_price = 99, {reduced}")).await;
    correct(
        &mut it,
        "NC",
        &invoice,
        ("1", "9"),
        "units_returned = false",
    )
    .await;
    only_vat(&it, &invoice).await;
    let invoice = sell(&mut it, &format!("unit_price = 9, {reduced}")).await;
    correct(&mut it, "ND", &invoice, ("1", "9"), "units_returned = null").await;
    only_vat(&it, &invoice).await;
    let invoice = sell(&mut it, &format!("unit_price = 0, {reduced}")).await;
    only_vat(&it, &invoice).await;
    let invoice = sell(
        &mut it,
        &format!("unit_price = 88, discount_percent = 100, {reduced}"),
    )
    .await;
    only_vat(&it, &invoice).await;
    sell(&mut it, "unit_price = 42").await;
    is(&it, "42").await;

    // The first of the two lines with this product, and nothing in between.
    it.issue().await;
    is(&it, "10.01").await;
}

/// Something for free can have a reason just because it's free, and that says nothing about the next sale.
#[tokio::test]
async fn a_free_sample_only_says_the_vat_if_it_is_about_the_customer() {
    let mut it = setup().await;
    set_usual(&it, terms("50", "NOR", "")).await;
    let free = async |it: &mut Setup, set: &str| {
        sell(it, &format!("unit_price = 0, {set}")).await;
        vat(&propose(it).await).map(|(category, _, _, reason, source)| {
            (category.to_string(), reason.map(str::to_string), source)
        })
    };
    let without = |reason: &str| {
        format!("vat_category = 'ISE', vat_percent = 0, exemption_code = '{reason}'")
    };
    let record = ("NOR".to_string(), None, Record);
    assert_eq!(free(&mut it, &without("M99")).await, Some(record));
    // With an older sale, it's that one.
    sell(&mut it, "vat_category = 'RED', vat_percent = 6").await;
    let older = ("RED".to_string(), None, LastSale);
    assert_eq!(free(&mut it, &without("M99")).await, Some(older));
    // These two say something.
    let rate = ("INT".to_string(), None, LastSale);
    let set = "vat_category = 'INT', vat_percent = 13";
    assert_eq!(free(&mut it, set).await, Some(rate));
    let theirs = ("ISE".to_string(), Some("M40".to_string()), LastSale);
    assert_eq!(free(&mut it, &without("M40")).await, Some(theirs));
}

/// What a note said is as new as the note, and not as the sale.
#[tokio::test]
async fn a_note_after_the_record_is_the_newest() {
    let mut it = setup().await;
    set_usual(&it, terms("50", "NOR", "")).await;
    let invoice = sell(&mut it, "unit_price = 50").await;
    // Documents have no fractions of a second.
    tokio::time::sleep(std::time::Duration::from_millis(1100)).await;
    set_usual(&it, terms("50", "INT", "")).await;
    let sale = ("NOR", "PT", Some("23"), None, LastSale);
    let record = ("INT", "PT", Some("13"), None, Record);
    assert_eq!(vats(&propose(&it).await), [sale, record]);
    let set = "corrects_vat = true, quantity = null, unit_price = null, units_returned = null,
        vat_category = 'RED', vat_percent = 6";
    correct(&mut it, "NC", &invoice, ("1", "1"), set).await;
    let corrected = ("RED", "PT", Some("6"), None, LastSale);
    assert_eq!(vat(&propose(&it).await), Some(corrected));
}

/// The price stays, and the VAT is the one that it should have had.
#[tokio::test]
async fn a_note_that_corrects_the_vat_corrects_the_proposal() {
    let mut it = setup().await;
    let invoice = sell(&mut it, "unit_price = 50").await;
    let set = "corrects_vat = true, quantity = null, unit_price = null, units_returned = null,
        vat_category = 'RED', vat_percent = 6";
    correct(&mut it, "NC", &invoice, ("1", "1"), set).await;
    let proposal = propose(&it).await;
    assert_eq!(price(&proposal), Some(("50", LastSale)));
    assert_eq!(
        vat(&proposal),
        Some(("RED", "PT", Some("6"), None, LastSale))
    );
}

/// An hour isn't a day, neither in the last sale nor in the record.
#[tokio::test]
async fn a_price_for_another_unit_is_not_proposed() {
    let mut it = setup().await;
    set_usual(&it, terms("60", "NOR", "")).await;
    sell(&mut it, "unit_price = 50").await;
    let of = |unit: &str, usual: Option<UsualTerms>| ProductContent {
        unit: unit.into(),
        ..product(usual)
    };
    // Whoever saves sends the price that they read.
    let day = of("dia", Some(terms("60", "NOR", "")));
    let first = read(&it).await.revision;
    let saved = save(&it, &day).await.unwrap();
    assert_eq!(saved.content.usual, Some(terms("", "NOR", "")));
    assert_eq!(saved.dropped_price.as_deref(), Some("60"));
    let proposal = propose(&it).await;
    assert_eq!(price(&proposal), None);
    assert_eq!(vat(&proposal).unwrap().4, LastSale);
    let last = proposal.vat[0].sale.as_ref().unwrap();
    assert_eq!((last.unit.as_str(), last.unit_price.as_str()), ("h", "50"));
    // The answer got lost.
    let (company, id, ana) = (it.company.id, it.company.product, &it.company.ana);
    let again = it
        .issuer
        .change_product(company, ana, id, first, &day)
        .await;
    assert_eq!(again.unwrap(), saved);
    // But not if it was another price that nobody saved.
    let other = of("dia", Some(terms("61", "NOR", "")));
    let again = it
        .issuer
        .change_product(company, ana, id, first, &other)
        .await;
    assert!(matches!(again, Err(RecordError::Changed(_))));

    // With the new price, it's there, and the old one is forgotten.
    let saved = save(&it, &of("dia", Some(terms("400", "NOR", ""))))
        .await
        .unwrap();
    assert_eq!(
        (saved.content.usual, saved.dropped_price),
        (Some(terms("400", "NOR", "")), None)
    );
    assert_eq!(price(&propose(&it).await), Some(("400", Record)));
    // Together with the unit, too.
    let saved = save(&it, &of("mês", Some(terms("5000", "NOR", ""))))
        .await
        .unwrap();
    assert_eq!(
        (saved.content.usual, saved.dropped_price),
        (Some(terms("5000", "NOR", "")), None)
    );
    // Whoever doesn't know the field changes the unit too.
    let saved = save(&it, &of("ano", None)).await.unwrap();
    assert_eq!(saved.content.usual, Some(terms("", "NOR", "")));
    assert_eq!(saved.dropped_price.as_deref(), Some("5000"));
}

#[tokio::test]
async fn the_record_takes_only_what_a_line_could_have() {
    let it = setup().await;
    for (usual, expected) in [
        (terms("x", "", ""), ("invalid", "usual.unit_price")),
        (terms("NaN", "", ""), ("invalid", "usual.unit_price")),
        (terms("-1", "", ""), ("negative", "usual.unit_price")),
        (
            terms(&"9".repeat(40), "", ""),
            ("too_precise", "usual.unit_price"),
        ),
        (terms("1", "XXX", ""), ("invalid", "usual.vat_category")),
        (terms("1", "XXX", "M07"), ("invalid", "usual.vat_category")),
        (terms("1", "ISE", ""), ("required", "usual.exemption_code")),
        (terms("1", "NS", ""), ("required", "usual.exemption_code")),
        (
            terms("1", "ISE", "M00"),
            ("invalid", "usual.exemption_code"),
        ),
        (
            terms("1", "ISE", "M40"),
            ("depends_on_customer", "usual.exemption_code"),
        ),
        (
            terms("1", "ISE", "M12"),
            ("margin_scheme", "usual.exemption_code"),
        ),
        (
            terms("1", "NOR", "M07"),
            ("only_without_vat", "usual.exemption_code"),
        ),
        (
            terms("1", "", "M07"),
            ("only_without_vat", "usual.exemption_code"),
        ),
    ] {
        let Err(RecordError::Invalid(found)) = save(&it, &product(Some(usual.clone()))).await
        else {
            panic!("{usual:?} was saved");
        };
        let found: Vec<_> = found
            .iter()
            .map(|it| (it.code.code(), it.field.unwrap()))
            .collect();
        assert_eq!(found, [expected], "{usual:?}");
    }
    for usual in [
        terms("0", "", ""),
        terms("0.000001", "NOR", ""),
        terms("", "ISE", "M07"),
        terms("", "NS", "M99"),
        UsualTerms::default(),
    ] {
        let saved = save(&it, &product(Some(usual.clone()))).await.unwrap();
        assert_eq!(saved.content.usual, Some(usual));
    }
}

/// Whoever doesn't know the fields, such as an older program, leaves them as they are.
#[tokio::test]
async fn the_terms_can_always_change_and_issuing_never_changes_them() {
    let mut it = setup().await;
    let first = read(&it).await;
    set_usual(&it, terms("50.00", "NOR", "")).await;
    let saved = read(&it).await;
    assert_eq!(saved.revision, first.revision + 1);
    assert_eq!(saved.content.usual, Some(terms("50", "NOR", "")));
    let draft = it.company.draft(&mut it.app).await;
    let seen = it.issuer.draft(it.company.id, &it.company.ana, draft).await;
    let seen = seen.unwrap().fingerprint();

    // Neither someone who saves the same nor a document changes the revision.
    set_usual(&it, terms("50.0", "NOR", "")).await;
    it.issue().await;
    let after = read(&it).await;
    assert_eq!(
        (after.revision, after.has_documents),
        (saved.revision, true)
    );
    assert_eq!(after.content, saved.content);

    // The description is locked, and this isn't (Despacho n.º 8632/2014, 3.3.5).
    set_usual(&it, terms("60", "ISE", "M07")).await;
    let changed = save(&it, &product(None)).await.unwrap();
    assert_eq!(changed.content.usual, Some(terms("60", "ISE", "M07")));
    assert_eq!(changed.revision, saved.revision + 1);
    // Whoever is about to issue doesn't have to look at the draft again.
    let now = it.issuer.draft(it.company.id, &it.company.ana, draft).await;
    assert_eq!(now.unwrap().fingerprint(), seen);
    let cleared = save(&it, &product(Some(UsualTerms::default())))
        .await
        .unwrap();
    assert_eq!(cleared.content.usual, Some(UsualTerms::default()));

    // The application can't say when it was.
    for column in ["usual_price_since", "usual_vat_since", "dropped_price"] {
        let sql = format!("update products set {column} = null");
        assert!(it.company.run(&mut it.app, &sql).await.is_err(), "{column}");
    }
    // Not even with everything else out of the way can a table keep these.
    for (set, constraint) in [
        ("usual_price = -1", "products_usual_price_check"),
        ("usual_price = 'NaN'", "products_usual_price_check"),
        (
            "usual_vat_category = 'X'",
            "products_usual_vat_category_check",
        ),
        ("usual_vat_category = 'ISE'", "usual_vat_says_why"),
        (
            "usual_vat_category = null, usual_exemption_code = 'M07'",
            "usual_vat_says_why",
        ),
    ] {
        let sql = format!("update products set {set}");
        let error = it.company.run(&mut it.app, &sql).await.unwrap_err();
        let error = error
            .as_database_error()
            .and_then(|it| it.constraint().map(str::to_string));
        assert_eq!(error.as_deref(), Some(constraint), "{set}");
    }
}

/// An accountant is who finds a wrong VAT in the record, and doesn't write invoices.
#[tokio::test]
async fn who_only_reads_sees_the_record_and_asks_for_no_proposal() {
    let mut it = setup().await;
    set_usual(&it, terms("50", "NOR", "")).await;
    let (company, id) = (it.company.id, it.company.product);
    let reader = it.company.invite(&mut it.app, "rui", "reader").await;
    let read = it.issuer.product(company, &reader, id).await.unwrap();
    assert_eq!(read.content.usual, Some(terms("50", "NOR", "")));
    let request = ProposalRequest {
        session: &reader,
        ..asking(&it.company)
    };
    let result = it.issuer.propose_line(request).await;
    assert!(matches!(result, Err(IssueError::NotAllowed)));
    // Members and administrators write invoices.
    for session in [&it.company.ana, &it.company.chefe] {
        let list = it
            .issuer
            .list_products(company, session, None, None, 10)
            .await;
        let usual = &list.unwrap().items[0].content.usual;
        assert_eq!(usual, &Some(terms("50", "NOR", "")));
        let request = ProposalRequest {
            session,
            ..asking(&it.company)
        };
        assert_eq!(
            price(&it.issuer.propose_line(request).await.unwrap()),
            Some(("50", Record))
        );
    }
}

/// Neither the product nor the customer of one company says anything to another.
#[tokio::test]
async fn nothing_comes_from_another_company() {
    let mut it = setup().await;
    sell(&mut it, "unit_price = 50").await;
    let other = Company::another(&it.server, 1).await;
    let theirs = asking(&other);
    let proposal = it.issuer.propose_line(theirs).await.unwrap();
    assert_eq!((price(&proposal), vat(&proposal)), (None, None));
    let requests = [
        ProposalRequest {
            product: it.company.product,
            ..theirs
        },
        ProposalRequest {
            customer: Some(it.company.customer),
            ..theirs
        },
        ProposalRequest {
            product: Uuid::now_v7(),
            ..theirs
        },
        ProposalRequest {
            company: it.company.id,
            ..theirs
        },
    ];
    for request in requests {
        let result = it.issuer.propose_line(request).await;
        let refused = matches!(result, Err(IssueError::NotFound | IssueError::UnknownUser));
        assert!(refused, "{result:?}");
    }
    // Nor through the function by itself.
    let mut app = it.server.connect(APP).await;
    let (product, customer) = (it.company.product, it.company.customer);
    let count = format!("select count(*) from last_sale('{product}', '{customer}', false, '{{}}')");
    assert_eq!(other.get::<i64>(&mut app, &count).await, 0);
    assert_eq!(it.company.get::<i64>(&mut app, &count).await, 1);
}

fn all_of<'a>(company: &'a Company, lines: &'a [LineToPropose]) -> ProposalsRequest<'a> {
    ProposalsRequest {
        company: company.id,
        session: &company.ana,
        customer: Some(company.customer),
        date: Some(DAY),
        lines,
    }
}

/// Someone changes the customer of a draft, and every line needs another proposal.
#[tokio::test]
async fn several_lines_have_the_same_as_one_by_one() {
    let mut it = setup().await;
    // The customer bought the first, the second has a record and nobody knows anything about the third.
    sell(&mut it, "unit_price = 40").await;
    let [sold, recorded, unknown] = [it.company.product, Uuid::now_v7(), Uuid::now_v7()];
    let company = it.company.id;
    for (id, price, category) in [(recorded, "70", "'NOR'"), (unknown, "null", "null")] {
        let add = format!(
            "insert into products (company_id, id, code, kind, description, unit, usual_price,
                     usual_vat_category)
                 values ('{company}', '{id}', '{id}', 'S', 'Outro', 'h', {price}, {category})"
        );
        it.company.run(&mut it.app, &add).await.unwrap();
    }
    let other = another_customer(&mut it).await;
    // The same one can be there again, on another day, with another rate.
    let lines = [
        (unknown, None),
        (sold, None),
        (recorded, Some("2020-08-01")),
        (sold, Some("2010-12-01")),
        (sold, None),
    ];
    let asked = lines.map(|(product, day)| LineToPropose {
        product,
        tax_point_date: day.map(String::from),
    });
    for customer in [Some(it.company.customer), Some(other), None] {
        for date in [Some(DAY), None] {
            let request = ProposalsRequest {
                customer,
                date,
                ..all_of(&it.company, &asked)
            };
            let all = it.issuer.propose_lines(request).await.unwrap();
            let mut one_by_one = Vec::new();
            for (product, tax_point_date) in lines {
                let request = ProposalRequest {
                    product,
                    customer,
                    date,
                    tax_point_date,
                    ..asking(&it.company)
                };
                one_by_one.push(it.issuer.propose_line(request).await.unwrap());
            }
            assert_eq!(all, one_by_one);
            if customer == Some(it.company.customer) {
                assert_eq!(price(&all[1]), Some(("40", LastSale)));
                assert_ne!(vat(&all[1]), vat(&all[3]));
            }
            assert_eq!(price(&all[2]), Some(("70", Record)));
        }
    }
    let nothing = it.issuer.propose_lines(all_of(&it.company, &[])).await;
    assert_eq!(nothing.unwrap(), []);
}

#[tokio::test]
async fn several_lines_say_which_one_is_wrong() {
    let mut it = setup().await;
    let other = Company::another(&it.server, 1).await;
    let line = |product, day: &str| LineToPropose {
        product,
        tax_point_date: Some(day.into()),
    };
    let ours = it.company.product;
    let told = |result: Result<Vec<LineProposal>, DraftError>| match result {
        Err(DraftError::Invalid(problems)) => problems
            .iter()
            .map(|it| (it.code.code(), it.line, it.field.unwrap()))
            .collect::<Vec<_>>(),
        other => panic!("{other:?}"),
    };
    let lines = [
        line(ours, DAY),
        line(other.product, DAY),
        line(ours, DAY),
        line(Uuid::now_v7(), DAY),
    ];
    let refused = told(it.issuer.propose_lines(all_of(&it.company, &lines)).await);
    let missing = |line| ("not_found", Some(line), "product_id");
    assert_eq!(refused, [missing(2), missing(4)]);
    let request = ProposalsRequest {
        customer: Some(other.customer),
        ..all_of(&it.company, &lines)
    };
    let refused = told(it.issuer.propose_lines(request).await);
    assert_eq!(refused, [("not_found", None, "customer_id")]);
    let wrong = [line(ours, DAY), line(ours, "2026-02-30")];
    let request = ProposalsRequest {
        date: Some("ontem"),
        ..all_of(&it.company, &wrong)
    };
    let refused = told(it.issuer.propose_lines(request).await);
    let expected = [
        ("invalid", None, "date"),
        ("invalid", Some(2), "tax_point_date"),
    ];
    assert_eq!(refused, expected);

    // As many as a document can have.
    let mut long = vec![line(ours, DAY); 2000];
    let all = it.issuer.propose_lines(all_of(&it.company, &long)).await;
    assert_eq!(all.unwrap().len(), 2000);
    long.push(line(ours, DAY));
    let refused = told(it.issuer.propose_lines(all_of(&it.company, &long)).await);
    assert_eq!(refused, [("too_many_lines", None, "lines")]);

    let reader = it.company.invite(&mut it.app, "rui", "reader").await;
    for (session, company) in [(&reader, it.company.id), (&it.company.ana, other.id)] {
        let request = ProposalsRequest {
            session,
            company,
            ..all_of(&it.company, &long[..1])
        };
        let refused = it.issuer.propose_lines(request).await;
        let is_right = matches!(
            refused,
            Err(DraftError::Other(
                IssueError::NotAllowed | IssueError::UnknownUser
            ))
        );
        assert!(is_right, "{refused:?}");
    }
}

/// Copies the last document of the customer, without its lines, each one a second after the other.
async fn copy_documents(it: &Setup, first: i64, last: i64) {
    let mut admin = it.server.connect(ADMIN).await;
    let sql = format!(
        "set session_replication_role = replica;
         create temp table copies as
             select n, d.* from generate_series({first}, {last}) n,
                 (select * from documents order by saved_at desc, number desc limit 1) d;
         update copies set id = uuidv7(), number = n, saved_at = saved_at + n * interval '1 second';
         alter table copies drop column n;
         insert into documents select * from copies;
         analyze documents"
    );
    admin.execute(AssertSqlSafe(sql)).await.unwrap();
}

/// The same documents, now as if each one had 2000 lines of other products.
async fn make_long(it: &Setup) {
    let mut admin = it.server.connect(ADMIN).await;
    let sql = "set session_replication_role = replica;
         create temp table lines as select d.id, l.* from documents d,
             (select * from document_lines order by line_number limit 1) l where d.number > 1000;
         update lines set document_id = id, line_number = 2000, product_id = uuidv7();
         alter table lines drop column id;
         insert into document_lines select * from lines";
    admin.execute(sqlx::raw_sql(sql)).await.unwrap();
}

/// A customer with thousands of invoices, or with very long ones, takes as long as any other, and finds only what is
/// recent.
#[tokio::test]
async fn only_the_newest_documents_are_looked_at() {
    let mut it = setup().await;
    sell(&mut it, "unit_price = 40").await;
    copy_documents(&it, 1001, 1002).await;
    make_long(&it).await;
    assert_eq!(price(&propose(&it).await), None);

    let mut it = setup().await;
    sell(&mut it, "unit_price = 40").await;
    copy_documents(&it, 1001, 1001).await;
    make_long(&it).await;
    assert_eq!(price(&propose(&it).await), Some(("40", LastSale)));
    copy_documents(&it, 2001, 2198).await;
    assert_eq!(price(&propose(&it).await), Some(("40", LastSale)));
    copy_documents(&it, 3001, 3001).await;
    assert_eq!(price(&propose(&it).await), None);

    copy_documents(&it, 10_000, 30_000).await;
    let pool = it.server.pool_of(APP, 1).await;
    let keys = Keys::from([(1, it.signing.key())]);
    let issuer = Issuer::new(pool.clone(), keys, it.signing.program(), producer());
    it.issuer = Arc::new(issuer.await.unwrap());
    let before = it.rows_read_by(&pool).await;
    propose(&it).await;
    let read = it.rows_read_by(&pool).await - before;
    assert!((1..2_000).contains(&read), "{read}");
}
