// SPDX-License-Identifier: AGPL-3.0-or-later
//! The price and the VAT that each product has now, and the lists of the ones with each VAT. That the last sale is the
//! right one is in `proposing.rs`, together with the proposals, which follow the same rules.
#![allow(clippy::unwrap_used)]

mod common;

use common::{ADMIN, APP, Setup, producer, setup};
use open_fatura_servidor::{
    CurrentPrice, CurrentVat, Issuer, Keys, ProductContent, ProposalSource, SavedProduct,
    UsualTerms,
};
use sqlx::Executor;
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
        vat_category: category.into(),
        source,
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
    let without = "vat_category = 'ISE', vat_percent = 0, exemption_code = 'M10'";
    sell(&mut it, id, "2026-12-01", without).await;
    let abroad = "tax_region = 'ES', vat_category = 'NOR', vat_percent = 21";
    sell(&mut it, id, "2026-12-01", abroad).await;
    assert_eq!(asks(2027).await, None);

    let cancelled = sell(&mut it, id, "2026-12-02", REDUCED).await;
    assert_eq!(asks(2027).await, Some(2027));
    it.company
        .cancel(&it.issuer, cancelled, "Engano")
        .await
        .unwrap();
    assert_eq!(asks(2027).await, None);

    // What decides the rate is the day of the operation.
    sell(
        &mut it,
        id,
        "2026-12-10",
        &format!("{REDUCED}, tax_point_date = '2026-11-30'"),
    )
    .await;
    assert_eq!(asks(2026).await, None);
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

/// Whoever writes a line asks for the list with each letter, in a company with years of sales.
#[tokio::test]
async fn a_page_only_reads_the_sales_of_its_products() {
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
    for (table, change) in [
        (
            "documents",
            "'id', lpad(to_hex(n), 32, '0'), 'number', n + 10",
        ),
        ("document_lines", "'document_id', lpad(to_hex(n), 32, '0')"),
    ] {
        let key = if table == "documents" {
            "id"
        } else {
            "document_id"
        };
        let copies = format!(
            "insert into {table}
             select copy.* from (select * from {table} where {key} = '{id}') as one, generate_series(1, 20000) n,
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
    // After some times, Postgres can keep a plan that is for any product.
    for time in 0..8 {
        let before = it.rows_read_by(&pool).await;
        let page =
            issuer.list_products(it.company.id, &it.company.ana, Some("raro"), None, None, 20);
        let page = page.await.unwrap();
        let read = it.rows_read_by(&pool).await - before;
        assert_eq!(
            page.items[0].price,
            price("70", LastSale, Some("2026-12-02"))
        );
        assert!((1..500).contains(&read), "{read} the time {time}");
    }
}
