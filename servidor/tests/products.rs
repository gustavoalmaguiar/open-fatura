// SPDX-License-Identifier: AGPL-3.0-or-later
//! The price and the VAT that each product has now, and the lists of the ones with each VAT. That the last sale is the
//! right one is in `proposing.rs`, together with the proposals, which follow the same rules.
#![allow(clippy::unwrap_used)]

mod common;

use common::{ADMIN, APP, Setup, producer, setup};
use open_fatura_motor::ExemptionReason;
use open_fatura_servidor::{
    Access, CurrentPrice, CurrentVat, Issuer, Keys, ProductContent, ProposalSource, SavedProduct,
    SessionLimits, UsualTerms, VatSource,
};
use sqlx::Executor;
use std::time::Duration;
use tokio::time::{sleep, timeout};
use uuid::Uuid;

use ProposalSource::{LastSale, Record};

fn product(code: &str, name: &str, price: Option<&str>, vat: Option<&str>) -> ProductContent {
    ProductContent {
        code: Some(code.into()),
        kind: "S".into(),
        description: name.into(),
        unit: "h".into(),
        usual: Some(UsualTerms {
            unit_price: price.map(Into::into),
            vat_category: vat.map(Into::into),
            exemption_code: (vat == Some("ISE")).then(|| "M07".into()),
        }),
    }
}

async fn create(it: &Setup, content: &ProductContent) -> Uuid {
    let (company, id) = (it.company.id, Uuid::now_v7());
    let created = it
        .issuer
        .create_product(company, &it.company.ana, id, content);
    created.await.unwrap().id
}

/// Sells one of a product on a day, with what the SQL sets in the line.
async fn sell(it: &mut Setup, product: Uuid, day: &str, set: &str) -> Uuid {
    let draft = it.company.draft(&mut it.app).await;
    let sql = format!(
        "delete from draft_lines where draft_id = '{draft}' and line_number = 3;
         update draft_lines set product_id = '{product}', quantity = 1, unit_price = 50 where draft_id = '{draft}';
         update draft_lines set {set} where draft_id = '{draft}';
         update drafts set date = '{day}' where id = '{draft}'"
    );
    it.company.run(&mut it.app, &sql).await.unwrap();
    it.try_issue(draft).await.unwrap().id
}

async fn read(it: &Setup, id: Uuid) -> SavedProduct {
    let read = it.issuer.product(it.company.id, &it.company.ana, id);
    read.await.unwrap()
}

fn price(price: &str, source: ProposalSource, day: Option<&str>) -> Option<CurrentPrice> {
    Some(CurrentPrice {
        unit_price: price.into(),
        source,
        sold_on: day.map(Into::into),
    })
}

fn vat(category: &str, source: ProposalSource, day: Option<&str>) -> Option<CurrentVat> {
    Some(CurrentVat {
        vat_category: Some(category.into()),
        source: match source {
            LastSale => VatSource::LastSale,
            Record => VatSource::Record,
        },
        sold_on: day.map(Into::into),
    })
}

const REDUCED: &str = "vat_category = 'RED', vat_percent = 6";

#[tokio::test]
async fn a_product_has_what_its_record_says_or_its_last_sale() {
    let mut it = setup().await;
    let id = it.company.product;
    let empty = read(&it, id).await;
    assert_eq!((empty.price, empty.vat), (None, None));

    // Each of the two is from the last sale that says it, and what was given for free has no price.
    sell(&mut it, id, "2026-11-20", "unit_price = 80").await;
    sell(
        &mut it,
        id,
        "2026-12-02",
        &format!("unit_price = 0, {REDUCED}"),
    )
    .await;
    let sold = read(&it, id).await;
    assert_eq!(sold.price, price("80", LastSale, Some("2026-11-20")));
    assert_eq!(sold.vat, vat("RED", LastSale, Some("2026-12-02")));

    // Without VAT because of who bought it, and with the rate of another country. The price is still a price.
    let theirs = "unit_price = 81, vat_category = 'ISE', vat_percent = 0, exemption_code = 'M40'";
    sell(&mut it, id, "2026-12-03", theirs).await;
    let abroad = "unit_price = 82, tax_region = 'ES', vat_category = 'NOR', vat_percent = 21";
    sell(&mut it, id, "2026-12-04", abroad).await;
    let sold = read(&it, id).await;
    assert_eq!(sold.price, price("82", LastSale, Some("2026-12-04")));
    assert_eq!(sold.vat, vat("RED", LastSale, Some("2026-12-02")));
    // The reason of the company, or of the product, says something.
    let without = "vat_category = 'ISE', vat_percent = 0, exemption_code = 'M10'";
    sell(&mut it, id, "2026-12-05", without).await;
    assert_eq!(
        read(&it, id).await.vat,
        vat("ISE", LastSale, Some("2026-12-05"))
    );

    // The record wins, in each of the two. Whoever saves it gets what it has from then on, also a second time.
    let (company, ana) = (it.company.id, &it.company.ana);
    let mut content = product("P1", "Consultoria", None, Some("INT"));
    let first = it
        .issuer
        .change_product(company, ana, id, 1, &content)
        .await
        .unwrap();
    assert_eq!(first.price, price("50", LastSale, Some("2026-12-05")));
    assert_eq!(first.vat, vat("INT", Record, None));
    let again = it
        .issuer
        .change_product(company, ana, id, 1, &content)
        .await;
    assert_eq!(again.unwrap(), first);
    content = product("P1", "Consultoria", Some("60.00"), None);
    let second = it
        .issuer
        .change_product(company, ana, id, 2, &content)
        .await
        .unwrap();
    assert_eq!(second.price, price("60", Record, None));
    assert_eq!(second.vat, vat("ISE", LastSale, Some("2026-12-05")));
    assert_eq!(read(&it, id).await, second);
    let page = it
        .issuer
        .list_products(company, ana, None, None, None, 10)
        .await;
    assert_eq!(page.unwrap().items, [second]);

    // An hour isn't a day.
    content = ProductContent {
        unit: "dia".into(),
        ..product("P1", "Consultoria", None, None)
    };
    let days = it
        .issuer
        .change_product(company, ana, id, 3, &content)
        .await
        .unwrap();
    assert_eq!((days.price, days.vat.is_some()), (None, true));
}

/// Whoever reviews the rates looks at the products of one at a time, and has to see all of them.
#[tokio::test]
async fn products_are_listed_and_counted_by_the_vat_they_have_now() {
    let mut it = setup().await;
    for (code, name, vat) in [
        ("A", "Mesa de carvalho", Some("NOR")),
        ("B", "Mesa de pinho", Some("RED")),
        ("C", "Pinho em tábuas", None),
        ("D", "Mesa de vidro", Some("NOR")),
        ("E", "Mesa usada", None),
        ("F", "Lição de carpintaria", Some("ISE")),
        ("G", "Lixa", Some("NOR")),
        ("H", "Cadeira", Some("NOR")),
        ("I", "Cadeirão", None),
    ] {
        let id = create(&it, &product(code, name, None, vat)).await;
        // The records of these two are empty, and their sales say it.
        match code {
            "C" => drop(sell(&mut it, id, "2026-12-01", "vat_percent = 23").await),
            "I" => drop(sell(&mut it, id, "2026-12-01", REDUCED).await),
            // This one has both, and the record wins.
            "B" => drop(sell(&mut it, id, "2026-12-01", "vat_percent = 23").await),
            _ => {}
        }
    }
    let (company, ana) = (it.company.id, &it.company.ana);
    let list = async |search: Option<&str>, vat: Option<Option<&str>>, limit: u16| {
        let (mut found, mut after, mut approximate) = (Vec::new(), None::<String>, false);
        loop {
            let page = it
                .issuer
                .list_products(company, ana, search, vat, after.as_deref(), limit);
            let page = page.await.unwrap();
            assert!(page.items.len() <= limit.into());
            found.extend(page.items.into_iter().map(|it| it.content.code.unwrap()));
            approximate |= page.approximate;
            after = page.next;
            if after.is_none() {
                return (found.concat(), approximate);
            }
        }
    };
    let nor = Some(Some("NOR"));
    for (search, vat, expected, approximate) in [
        (None, nor, "HGADC", false),
        (None, Some(Some("RED")), "IB", false),
        (None, Some(Some("ISE")), "F", false),
        (None, Some(Some("INT")), "", false),
        // The one of `Company::new` was never sold either.
        (None, Some(None), "P1E", false),
        (Some("mesa"), None, "ABDE", false),
        (Some("mesa"), nor, "AD", false),
        (Some("mesa"), Some(None), "E", false),
        (Some("pinho"), nor, "C", false),
        // What was written is right, and is only in products with another VAT.
        (Some("carvalho"), Some(Some("RED")), "", false),
        (Some("lixa"), Some(None), "", false),
        // Nor when another one has that VAT and nearly the same name.
        (Some("cadeirão"), nor, "", false),
        // With a mistake, the ones that look like it also have the VAT that was asked.
        (Some("cadiera"), None, "HI", true),
        (Some("cadiera"), nor, "H", true),
        (Some("cadiera"), Some(Some("RED")), "I", true),
        (Some("cadiera"), Some(None), "", false),
    ] {
        for limit in [1, 2, 50] {
            // The ones that only look like it come in one page.
            if approximate && limit == 1 {
                continue;
            }
            let expected = (expected.to_string(), approximate);
            let found = list(search, vat, limit).await;
            assert_eq!(found, expected, "{search:?} {vat:?} {limit}");
        }
    }
    // The nearest one has another VAT, and doesn't take the place of the one that was asked.
    let found = list(Some("cadiera"), Some(Some("RED")), 1).await;
    assert_eq!(found, ("I".into(), true));

    // The numbers are the ones of the list, whatever was written.
    let long = "a".repeat(301);
    for (search, expected) in [
        (None, "2 without, 0 INT, 1 ISE, 5 NOR, 2 RED"),
        (Some("  "), "2 without, 0 INT, 1 ISE, 5 NOR, 2 RED"),
        (Some("mesa"), "1 without, 0 INT, 0 ISE, 2 NOR, 1 RED"),
        (Some("cadiera"), "0 without, 0 INT, 0 ISE, 1 NOR, 1 RED"),
        (Some("nada disto"), "0 without, 0 INT, 0 ISE, 0 NOR, 0 RED"),
        (Some(long.as_str()), "0 without, 0 INT, 0 ISE, 0 NOR, 0 RED"),
    ] {
        let counts = it
            .issuer
            .count_products(company, ana, search)
            .await
            .unwrap();
        assert!(counts.iter().all(|(_, count)| *count > 0));
        let of = |vat: Option<&str>| {
            let found = counts.iter().find(|(it, _)| it.as_deref() == vat);
            found.map_or(0, |(_, count)| *count)
        };
        let [none, int, ise, nor, red] =
            [None, Some("INT"), Some("ISE"), Some("NOR"), Some("RED")].map(of);
        let counts = format!("{none} without, {int} INT, {ise} ISE, {nor} NOR, {red} RED");
        assert_eq!(counts, expected, "{search:?}");
    }
}

/// Someone corrects the products of one VAT, one after the other. The list goes on from where it was, although the one
/// they just corrected isn't in it any more.
#[tokio::test]
async fn correcting_a_vat_changes_the_place_of_nothing() {
    let it = setup().await;
    let (company, ana) = (it.company.id, &it.company.ana);
    let mut ids = Vec::new();
    for name in ["Um", "Dois", "Três", "Quatro"] {
        ids.push(create(&it, &product(name, name, None, Some("INT"))).await);
    }
    let list = async |vat: Option<Option<&str>>, after: Option<&str>| {
        let page = it
            .issuer
            .list_products(company, ana, None, vat, after, 2)
            .await
            .unwrap();
        let codes: Vec<_> = page
            .items
            .into_iter()
            .map(|it| it.content.code.unwrap())
            .collect();
        (codes.join(" "), page.next)
    };
    let int = Some(Some("INT"));
    let (first, next) = list(int, None).await;
    assert_eq!(
        (first.as_str(), &next),
        ("Dois Quatro", &Some(ids[3].to_string()))
    );
    let whole = list(None, None).await;
    let content = product("Quatro", "Quatro", None, Some("NOR"));
    it.issuer
        .change_product(company, ana, ids[3], 1, &content)
        .await
        .unwrap();
    assert_eq!(list(int, next.as_deref()).await, ("Três Um".into(), None));
    assert_eq!(list(None, None).await, whole);
}

/// With a VAT that almost nothing has, a page has to look further and further.
#[tokio::test]
async fn the_few_products_of_a_vat_are_found_among_many() {
    let it = setup().await;
    let mut admin = it.server.connect(ADMIN).await;
    let many = "insert into products (company_id, code, kind, description, unit, usual_vat_category)
        select current_company(), n, 'P', to_char(n, '00000'), 'un', case when n in (3, 260, 2000, 2001, 3999) then 'RED' else 'NOR' end
        from generate_series(1, 4000) n";
    it.company.run(&mut admin, many).await.unwrap();
    let (company, ana) = (it.company.id, &it.company.ana);
    let (mut pages, mut after) = (Vec::new(), None::<String>);
    loop {
        let page = it
            .issuer
            .list_products(company, ana, None, Some(Some("RED")), after.as_deref(), 2)
            .await
            .unwrap();
        let codes: Vec<_> = page
            .items
            .into_iter()
            .map(|it| it.content.code.unwrap())
            .collect();
        pages.push(codes.join(" "));
        after = page.next;
        if after.is_none() {
            break;
        }
    }
    assert_eq!(pages, ["3 260", "2000 2001", "3999"]);
    // The one of `Company::new` has no number in its name.
    let counts = it
        .issuer
        .count_products(company, ana, Some("0"))
        .await
        .unwrap();
    let mut counts: Vec<_> = counts
        .iter()
        .map(|(vat, count)| (vat.as_deref(), *count))
        .collect();
    counts.sort_unstable();
    assert_eq!(counts, [(Some("NOR"), 3995), (Some("RED"), 5)]);
}

/// Most records are empty, and those products can have the old rate too.
#[tokio::test]
async fn what_was_sold_with_a_rate_is_to_review_as_well() {
    let mut it = setup().await;
    let id = it.company.product;
    let mut admin = it.server.connect(ADMIN).await;
    let company = it.company.clone();
    let mut asks = async |year: i32| -> Option<i32> {
        let ask = format!("select vat_rates_to_review('{year}-02-01')");
        company.get(&mut admin, &ask).await
    };
    assert_eq!(asks(2027).await, None);
    // Nothing here is about a rate in Portugal, or stands.
    let older = sell(&mut it, id, "2025-12-30", REDUCED).await;
    assert_eq!(asks(2026).await, Some(2026));
    it.company
        .cancel(&it.issuer, older, "Engano")
        .await
        .unwrap();
    let abroad = "tax_region = 'ES', vat_category = 'NOR', vat_percent = 21";
    sell(&mut it, id, "2026-12-01", abroad).await;
    assert_eq!(asks(2027).await, None);

    // It was already sold in November, whatever the date of the invoice.
    let of_november = format!("{REDUCED}, tax_point_date = '2026-11-30'");
    sell(&mut it, id, "2026-12-10", &of_november).await;
    assert_eq!(asks(2026).await, None);
    assert_eq!(asks(2027).await, Some(2027));
    // A sale because of who bought it hides nothing.
    let theirs = "vat_category = 'ISE', vat_percent = 0, exemption_code = 'M40'";
    sell(&mut it, id, "2026-12-11", theirs).await;
    assert_eq!(asks(2027).await, Some(2027));
    // Someone already wrote in the record that it has none.
    let (session, content) = (
        &it.company.ana,
        product("P1", "Consultoria", None, Some("ISE")),
    );
    let saved = it
        .issuer
        .change_product(it.company.id, session, id, 1, &content);
    saved.await.unwrap();
    assert_eq!(asks(2027).await, None);
}

/// Nobody is asked every year about what they stopped having.
#[tokio::test]
async fn whoever_sells_without_vat_now_has_no_rates_to_review() {
    let mut it = setup().await;
    let (id, other) = (
        it.company.product,
        create(&it, &product("O", "Outro", None, None)).await,
    );
    let mut admin = it.server.connect(ADMIN).await;
    let company = it.company.clone();
    let mut asks = async || -> Option<i32> {
        let ask = "select vat_rates_to_review('2027-02-01')";
        company.get(&mut admin, ask).await
    };
    sell(&mut it, id, "2026-11-01", REDUCED).await;
    assert_eq!(asks().await, Some(2027));
    // This product has none since then. Another one still has.
    let none = "vat_category = 'ISE', vat_percent = 0, exemption_code = 'M07'";
    sell(&mut it, id, "2026-12-01", none).await;
    assert_eq!(asks().await, None);
    sell(&mut it, other, "2026-12-02", REDUCED).await;
    assert_eq!(asks().await, Some(2027));
    // Article 53 is about everything that the company sells, also what it doesn't sell any more.
    let exempt = "vat_category = 'ISE', vat_percent = 0, exemption_code = 'M10'";
    sell(&mut it, id, "2026-12-03", exempt).await;
    assert_eq!(asks().await, None);
    // Until it has VAT again.
    sell(&mut it, id, "2026-12-04", REDUCED).await;
    assert_eq!(asks().await, Some(2027));
}

/// Every page asks it, so it can't take longer because of what a company sells.
#[tokio::test]
async fn asking_about_the_rates_reads_each_sale_once_at_most() {
    let mut it = setup().await;
    let id = it.company.product;
    let other = create(&it, &product("O", "Outro", None, None)).await;
    let taxed = sell(&mut it, other, "2026-11-01", REDUCED).await;
    let abroad = "tax_region = 'ES', vat_category = 'NOR', vat_percent = 21";
    let first = sell(&mut it, id, "2026-12-01", abroad).await;
    let mut admin = it.server.connect(ADMIN).await;
    admin
        .execute("set session_replication_role = replica")
        .await
        .unwrap();
    let documents = "'id', lpad(to_hex(n), 32, '0'), 'number', n + 10, 'saved_at', now() + n * interval '1 second'";
    for (table, key, change) in [
        ("documents", "id", documents),
        (
            "document_lines",
            "document_id",
            "'document_id', lpad(to_hex(n), 32, '0')",
        ),
    ] {
        let copies = format!(
            "insert into {table}
             select copy.* from (select * from {table} where {key} = '{first}') as one, generate_series(1, 10000) n,
                 jsonb_populate_record(null::{table}, to_jsonb(one) || jsonb_build_object({change})) as copy"
        );
        it.company.run(&mut admin, &copies).await.unwrap();
    }
    // All of them long ago, whatever the year of the test.
    let old = "update document_lines set tax_point_date = '2025-06-01'";
    it.company.run(&mut admin, old).await.unwrap();
    let year = "select extract(year from now() at time zone 'Europe/Lisbon')::integer";
    let year: i32 = it.company.get(&mut admin, year).await;
    let cancel = |which: &str| {
        format!(
            "insert into cancellations (company_id, document_id, user_code, system_entry_date, saved_at, reason, content_hash)
             select company_id, id, 'ana', now(), now(), 'x', sha256('x') from documents where id {which} '{taxed}'"
        )
    };
    let none =
        "vat_category = 'ISE', vat_percent = 0, exemption_code = 'M07', exemption_mention = 'x'";
    let clinic = format!(
        "update document_lines set tax_region = 'PT', {none} where document_id <> '{taxed}'"
    );
    let here = format!(
        "update document_lines set {REDUCED}, exemption_code = null, exemption_mention = null where document_id <> '{taxed}'"
    );
    for (what, sql, expected, most) in [
        (
            "one product with VAT, and all the others abroad",
            vec![],
            Some(year),
            5000,
        ),
        (
            "the same, and all the others without VAT",
            vec![clinic],
            Some(year),
            5000,
        ),
        ("nothing with VAT", vec![cancel("=")], None, 5000),
        // Each one is read, and nothing stands.
        (
            "all of it cancelled",
            vec![here, cancel("<>")],
            None,
            100_000,
        ),
    ] {
        for sql in sql {
            it.company.run(&mut admin, &sql).await.unwrap();
        }
        admin.execute("vacuum analyze").await.unwrap();
        let pool = it.server.pool_of(APP, 1).await;
        let access = Access::new(pool.clone(), SessionLimits::default())
            .await
            .unwrap();
        for _ in 0..2 {
            let before = it.rows_read_by(&pool).await;
            let card = access
                .company(it.company.id, &it.company.chefe)
                .await
                .unwrap();
            let read = it.rows_read_by(&pool).await - before;
            assert_eq!(card.rates_to_review, expected, "{what}");
            assert!((1..most).contains(&read), "{what}: {read}");
        }
    }
}

/// Someone finds many old invoices of when the company had no VAT. They are the newest ones, and not the last sales.
#[tokio::test]
async fn old_invoices_that_were_recovered_hide_no_rates() {
    let mut it = setup().await;
    let id = it.company.product;
    let taxed = sell(&mut it, id, "2026-12-01", REDUCED).await;
    let mut admin = it.server.connect(ADMIN).await;
    admin
        .execute("set session_replication_role = replica")
        .await
        .unwrap();
    for (table, key, change) in [
        (
            "documents",
            "id",
            "'id', lpad(to_hex(n), 32, '0'), 'number', n + 10, 'saved_at', now() + n * interval '1 second',
                 'date', '2020-01-01', 'recovers_number', 'FT Z/' || n, 'recovers_atcud', 'ABCD1234-' || n",
        ),
        (
            "document_lines",
            "document_id",
            "'document_id', lpad(to_hex(n), 32, '0'), 'vat_category', 'ISE', 'vat_percent', 0, 'exemption_code', 'M10',
                 'exemption_mention', 'x'",
        ),
    ] {
        let copies = format!(
            "insert into {table}
             select copy.* from (select * from {table} where {key} = '{taxed}') as one, generate_series(1, 301) n,
                 jsonb_populate_record(null::{table}, to_jsonb(one) || jsonb_build_object({change})) as copy"
        );
        it.company.run(&mut admin, &copies).await.unwrap();
    }
    let asks = "select vat_rates_to_review('2027-02-01')";
    let asks: Option<i32> = it.company.get(&mut admin, asks).await;
    assert_eq!(asks, Some(2027));
}

/// Someone saves the record while it's being read. What it says and what the product has are from the same moment.
#[tokio::test]
async fn a_product_is_read_as_it_was_at_one_moment() {
    let it = setup().await;
    let (company, id) = (it.company.id, it.company.product);
    let mut admin = it.server.connect(ADMIN).await;
    // What it has comes after what the record says, and waits here.
    admin
        .execute("begin; lock table documents in access exclusive mode")
        .await
        .unwrap();
    let (issuer, ana) = (it.issuer.clone(), it.company.ana.clone());
    let reading = tokio::spawn(async move {
        let page = issuer.list_products(company, &ana, None, None, None, 10);
        page.await.unwrap().items.remove(0)
    });
    let mut other = it.server.connect(ADMIN).await;
    let waits = "select exists (select from pg_locks where relation = 'documents'::regclass and not granted)";
    timeout(Duration::from_secs(20), async {
        while !it.company.get::<bool>(&mut other, waits).await {
            sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    let saved = "update products set usual_vat_category = 'NOR'";
    it.company.run(&mut other, saved).await.unwrap();
    admin.execute("rollback").await.unwrap();
    let read = reading.await.unwrap();
    assert_eq!(
        (read.content.usual.unwrap().vat_category, read.vat),
        (None, None)
    );
    let vat = self::read(&it, id).await.vat;
    assert_eq!(vat.unwrap().source, VatSource::Record);
}

/// After some calls in the same connection, Postgres can keep one plan for any number of products. For a count of all of
/// them, that one takes fifty times longer, and no test with a few products would notice.
#[tokio::test]
async fn whoever_asks_for_products_plans_for_how_many_they_are() {
    let it = setup().await;
    let mut admin = it.server.connect(ADMIN).await;
    let functions = "select array_agg(proname::text order by proname) from pg_proc
        where 'plan_cache_mode=force_custom_plan' = any(proconfig)";
    let functions: Vec<String> = it.company.get(&mut admin, functions).await;
    let expected = [
        "price_of_products",
        "vat_of_products",
        "vat_rates_to_review",
    ];
    assert_eq!(functions, expected);
}

/// They are written in the tables too, because the question of January is asked there.
#[tokio::test]
async fn the_tables_know_the_reasons_that_are_about_who_buys() {
    let it = setup().await;
    let mut admin = it.server.connect(ADMIN).await;
    let known = "select reasons_of_customers()";
    let known: Vec<String> = it.company.get(&mut admin, known).await;
    let expected = ExemptionReason::all().filter(|it| it.depends_on_customer());
    let mut expected: Vec<_> = expected.map(ExemptionReason::code).collect();
    expected.sort_unstable();
    assert_eq!(known, expected);
}

/// Whoever writes a line asks for the list with each letter, in a company with years of sales. One of the products is
/// sold in every invoice, and the other was only sold once.
#[tokio::test]
async fn a_page_reads_few_sales_whatever_was_sold() {
    let mut it = setup().await;
    let often = it.company.product;
    let rarely = create(&it, &product("R", "Raro", None, None)).await;
    let id = sell(&mut it, often, "2026-12-01", REDUCED).await;
    sell(&mut it, rarely, "2026-12-02", "unit_price = 70").await;
    let mut admin = it.server.connect(ADMIN).await;
    admin
        .execute("set session_replication_role = replica")
        .await
        .unwrap();
    // A thousand of them are newer than those two.
    let documents = "'id', lpad(to_hex(n), 32, '0'), 'number', n + 10,
        'saved_at', case when n > 19000 then now() + n * interval '1 second' else to_timestamp(n) end";
    // One of the newest is only the duplicate of an old invoice.
    let recovered = "'id', lpad(to_hex(n + 90000), 32, '0'), 'number', n + 90000, 'date', '2001-01-01',
        'saved_at', now() + interval '1 day', 'recovers_number', 'FT Z/7', 'recovers_atcud', 'ABCD1234-7'";
    let its_line = format!(
        "'document_id', lpad(to_hex(n + 90000), 32, '0'), 'product_id', '{rarely}', 'unit_price', 9"
    );
    for (table, key, count, change) in [
        ("documents", "id", 20_000, documents),
        (
            "document_lines",
            "document_id",
            20_000,
            "'document_id', lpad(to_hex(n), 32, '0')",
        ),
        ("documents", "id", 1, recovered),
        ("document_lines", "document_id", 1, &its_line),
    ] {
        let copies = format!(
            "insert into {table}
             select copy.* from (select * from {table} where {key} = '{id}') as one, generate_series(1, {count}) n,
                 jsonb_populate_record(null::{table}, to_jsonb(one) || jsonb_build_object({change})) as copy"
        );
        it.company.run(&mut admin, &copies).await.unwrap();
    }
    admin.execute("vacuum analyze").await.unwrap();
    let pool = it.server.pool_of(APP, 1).await;
    let keys = Keys::from([(1, it.signing.key())]);
    let issuer = Issuer::new(pool.clone(), keys, it.signing.program(), producer())
        .await
        .unwrap();
    let (company, ana) = (it.company.id, &it.company.ana);
    // After some times, Postgres can keep a plan that is for any product.
    for time in 0..8 {
        for (name, cost, day) in [
            ("raro", "70", "2026-12-02"),
            ("consultoria", "50", "2026-12-01"),
        ] {
            let before = it.rows_read_by(&pool).await;
            let page = issuer.list_products(company, ana, Some(name), None, None, 20);
            let page = page.await.unwrap();
            let read = it.rows_read_by(&pool).await - before;
            assert_eq!(
                page.items[0].price,
                price(cost, LastSale, Some(day)),
                "{name}"
            );
            assert!((1..5000).contains(&read), "{name}: {read} the time {time}");
        }
    }
    // It isn't among the newest any more, and has thousands of sales. Its record says all, so nobody looks for them.
    let replaced = format!(
        "update document_lines set product_id = '{rarely}' where document_id in (
             select id from documents order by saved_at desc limit 500
         )"
    );
    it.company.run(&mut admin, &replaced).await.unwrap();
    let filled = format!(
        "update products set usual_price = 5, usual_vat_category = 'NOR' where id = '{often}'"
    );
    it.company.run(&mut admin, &filled).await.unwrap();
    admin.execute("vacuum analyze").await.unwrap();
    let before = it.rows_read_by(&pool).await;
    let read = issuer.product(company, ana, often).await.unwrap();
    assert_eq!(read.price, price("5", Record, None));
    let read = it.rows_read_by(&pool).await - before;
    assert!((1..5000).contains(&read), "{read}");
}

/// Whoever looks at a product without a VAT knows if it was never sold, or if its sales say nothing.
#[tokio::test]
async fn a_product_says_why_nobody_knows_its_vat() {
    let mut it = setup().await;
    let id = it.company.product;
    let free = "unit_price = 0, vat_category = 'ISE', vat_percent = 0, exemption_code = 'M99'";
    sell(&mut it, id, "2026-12-01", free).await;
    assert_eq!(read(&it, id).await.vat, None);
    let theirs = "vat_category = 'ISE', vat_percent = 0, exemption_code = 'M40'";
    let abroad = "tax_region = 'ES', vat_category = 'NOR', vat_percent = 21";
    let without = |source, day: &str| {
        Some(CurrentVat {
            vat_category: None,
            source,
            sold_on: Some(day.into()),
        })
    };
    sell(&mut it, id, "2026-12-02", theirs).await;
    let expected = without(VatSource::Buyer, "2026-12-02");
    assert_eq!(read(&it, id).await.vat, expected);
    sell(&mut it, id, "2026-12-03", abroad).await;
    let expected = without(VatSource::Abroad, "2026-12-03");
    assert_eq!(read(&it, id).await.vat, expected);
    // Both are in the list of the ones that have none.
    let (company, ana) = (it.company.id, &it.company.ana);
    let page = it
        .issuer
        .list_products(company, ana, None, Some(None), None, 10);
    assert_eq!(page.await.unwrap().items[0].vat, expected);
    let counts = it.issuer.count_products(company, ana, None).await;
    assert_eq!(counts.unwrap(), [(None, 1)]);
}

/// Looking first in the newest documents is only faster. Whatever is in them, the last sale is the one that comes out of
/// reading all of them: with sales that were recovered or issued again, notes, documents that were cancelled, days that go
/// back, and many at the same time.
#[tokio::test]
async fn the_last_sale_is_the_same_as_after_reading_all_of_them() {
    let mut it = setup().await;
    let id = it.issue().await.id;
    let customer = it.company.customer;
    let mut admin = it.server.connect(ADMIN).await;
    let function = "select pg_get_functiondef('newest_documents'::regproc)";
    let function: String = it.company.get(&mut admin, function).await;
    assert!(function.contains("limit 300") && function.contains("< 300"));
    let products = "insert into products (company_id, id, code, kind, description, unit)
        select current_company(), lpad(to_hex(n), 32, '0')::uuid, n, 'P', 'Artigo', 'h' from generate_series(1, 9) n";
    it.company.run(&mut admin, products).await.unwrap();
    admin
        .execute("set session_replication_role = replica; create temp table chances (n int, saved int, back int, what float, other int)")
        .await
        .unwrap();
    // `n` and `other` are documents, and the other one always has a lower number, but it can have been saved later.
    let doc = |n: &str| format!("lpad(to_hex({n} + 1000), 32, '0')::uuid");
    let documents = format!(
        "insert into documents select copy.* from chances c, (select * from documents where id = '{id}') as one,
             jsonb_populate_record(null::documents, to_jsonb(one) || jsonb_build_object(
                 'id', {this}, 'number', c.n + 100, 'saved_at', '2026-06-01'::timestamptz + c.saved * interval '1 hour',
                 'date', '2026-06-20'::date - c.back,
                 'document_number', case when c.what < 0.3 then 'NC A/' else 'FT A/' end || c.n + 100
             ) || case when c.what between 0.3 and 0.45 then
                 jsonb_build_object('recovers_number', 'FT Z/' || c.n, 'recovers_atcud', 'ABCD1234-' || c.n) else '{{}}' end
             || case when c.what between 0.4 and 0.6 and c.other > 0 then jsonb_build_object(
                 'replaces_document_id', {other}, 'replaces_document_number', 'FT A/1',
                 'replaces_document_date', '2026-06-01', 'replaces_note_id', {this}
             ) else '{{}}' end) as copy",
        this = doc("c.n"),
        other = doc("c.other"),
    );
    // Every line has a price of its own, to tell them apart.
    let lines = format!(
        "insert into document_lines select copy.* from chances c, generate_series(1, 3) l,
             (select * from document_lines where document_id = '{id}' and line_number = 1) as one,
             lateral (select random() as free, random() as vat) r,
             jsonb_populate_record(null::document_lines, to_jsonb(one) || jsonb_build_object(
                 'document_id', {this}, 'line_number', l, 'quantity', case when random() < 0.1 then 0 else 2 end, 'discount_percent', 0,
                 'product_id', lpad(to_hex(1 + floor(random() * 9)::int), 32, '0'),
                 'unit_price', case when r.free < 0.1 then 0 else c.n * 10 + l end
             ) || case when r.vat < 0.3 then '{{\"vat_category\": \"RED\", \"vat_percent\": 6}}'::jsonb
                 when r.vat < 0.4 then '{{\"vat_category\": \"NOR\", \"vat_percent\": 21, \"tax_region\": \"ES\"}}'
                 when r.vat < 0.6 then jsonb_build_object('vat_category', 'ISE', 'vat_percent', 0, 'exemption_mention', 'x',
                     'exemption_code', case when r.vat < 0.5 then 'M07' else 'M40' end)
                 else '{{}}' end) as copy
             where c.what >= 0.3",
        this = doc("c.n"),
    );
    let notes = format!(
        "insert into document_lines select copy.* from chances c join document_lines as one
                 on one.document_id = {other} and one.corrects_line is null and one.line_number <= 2,
             jsonb_populate_record(null::document_lines, to_jsonb(one) || jsonb_build_object(
                 'document_id', {this}, 'corrects_document_id', {other}, 'corrects_line', one.line_number,
                 'corrects_document_number', 'FT A/1', 'correction_reason', 'x', 'units_returned', c.what < 0.15,
                 'quantity', case when c.what < 0.1 then 2 else 1 end
             ) || case when c.what > 0.2 then jsonb_build_object('quantity', 0, 'unit_price', 0, 'units_returned', false,
                 'vat_category', 'INT', 'vat_percent', 13,
                 'exemption_code', null, 'exemption_mention', null, 'charged_vat_category', 'NOR',
                 'charged_vat_percent', 23, 'vat_base', 1, 'charged_vat', 1, 'due_vat', 1, 'corrects_after', '{{}}'::text[]
             ) else '{{}}' end) as copy
             where c.what < 0.3",
        this = doc("c.n"),
        other = doc("c.other"),
    );
    let cancelled = format!(
        "insert into cancellations (company_id, document_id, user_code, system_entry_date, saved_at, reason, content_hash)
             select current_company(), {}, 'ana', now(), now(), 'x', sha256('x') from chances where random() < 0.15",
        doc("n"),
    );
    let ids = "(select array_agg(id) from products)";
    let reasons = "'{M40}'::text[]";
    let same = |found: &str, all: &str| {
        format!(
            "select coalesce(string_agg(format('%s: %s, and not %s', a.product_id, a.it, b.it), '; '), '')
             from ({found}) a full join ({all}) b using (product_id) where a.it is distinct from b.it"
        )
    };
    let vat = same(
        &format!("select product_id, concat_ws(' ', vat_category, source, sold_on) as it from vat_of_products({ids}, {reasons})"),
        &format!(
            "select p.id as product_id, concat_ws(' ', case says when 'last_sale' then vat_category end, says, sold_on) as it
             from products p left join last_vat_sales(null, null, {reasons}) s on s.product_id = p.id"
        ),
    );
    let price = same(
        &format!(
            "select product_id, concat_ws(' ', unit_price, sold_on) as it from price_of_products({ids})"
        ),
        &format!(
            "select p.id as product_id, concat_ws(' ', s.unit_price, s.sold_on) as it
             from products p left join last_price_sales({ids}, null) s on s.product_id = p.id"
        ),
    );
    // With only one customer, it's also the one that a line would propose.
    let proposed = same(
        &format!(
            "select product_id, concat_ws(' ', unit_price, sold_on) as it from price_of_products({ids})"
        ),
        &format!(
            "select p.id as product_id, concat_ws(' ', s.unit_price, s.document_date) as it
             from products p left join last_sale(p.id, '{customer}', true, '{{}}') s on true"
        ),
    );
    let mut found_first = 0;
    for round in 1..=25 {
        let chances = format!(
            "truncate chances; delete from document_lines; delete from cancellations;
             delete from documents where id <> '{id}';
             select setseed({round} / 100.0);
             insert into chances select n, floor(random() * 40), floor(random() * 40), random(), floor(random() * n)
                 from generate_series(1, 120) n"
        );
        // The line that all of them are copied from comes back each time.
        let keep = format!(
            "create temp table if not exists one_line as select * from document_lines where document_id = '{id}'"
        );
        it.company.run(&mut admin, &keep).await.unwrap();
        for sql in chances.split(';') {
            it.company.run(&mut admin, sql).await.unwrap();
        }
        let line = "insert into document_lines select * from one_line";
        it.company.run(&mut admin, line).await.unwrap();
        for sql in [&documents, &lines, &notes, &cancelled] {
            it.company.run(&mut admin, sql).await.unwrap();
        }
        // Without it, Postgres makes a plan for empty tables, and takes minutes.
        admin.execute("analyze").await.unwrap();
        for newest in [1, 2, 5, 20, 60, 300] {
            let fewer = function.replace("300", &newest.to_string());
            admin.execute(sqlx::AssertSqlSafe(fewer)).await.unwrap();
            // The proposal doesn't look in the newest ones first, so once is enough.
            let proposed = (newest == 5).then_some(("proposed", &proposed));
            for (what, sql) in [("vat", &vat), ("price", &price)]
                .into_iter()
                .chain(proposed)
            {
                let differ: String = it.company.get(&mut admin, sql).await;
                assert_eq!(differ, "", "{what}, round {round}, the newest {newest}");
            }
            let first = "select count(*) from newest_documents() w,
                last_price_sales((select array_agg(id) from products), w.documents) s where s.sold_at > w.since";
            found_first += it.company.get::<i64>(&mut admin, first).await;
        }
    }
    // Both ways were used.
    assert!((200..1300).contains(&found_first), "{found_first}");
}
