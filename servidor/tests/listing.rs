// SPDX-License-Identifier: AGPL-3.0-or-later
//! Lists of documents, one page at a time.
#![allow(clippy::unwrap_used)]

mod common;

use common::{ADMIN, APP, Company, IssueAsSeen, producer, setup};
use open_fatura_servidor::{
    IssueError, Issuer, Keys, ReceiptContent, ReceiptContentLine, ReceiptContentPayment,
    ReceiptRequest,
};
use sqlx::{Connection, Executor};
use uuid::Uuid;

#[tokio::test]
async fn lists_documents_from_the_newest() {
    let mut it = setup().await;
    let company = it.company.id;
    let empty = it
        .issuer
        .list_documents(company, &it.company.ana, None, None, 10)
        .await;
    assert!(empty.unwrap().items.is_empty());

    let mut documents = Vec::new();
    for number in 0..5 {
        documents.push(it.issue_in(number % 2).await);
    }
    let cancelled = documents[3].id;
    it.company.cancel(&it.issuer, cancelled, "x").await.unwrap();
    // Each one a second later than the one before, but the two in the middle at the same time.
    for (seconds, document) in [0, 1, 1, 2, 3].iter().zip(&documents) {
        let id = document.id;
        let time = format!(
            "update documents set saved_at = to_timestamp(1772000000 + {seconds})
             where id = '{id}'"
        );
        it.tamper(&time).await;
    }
    // They are of different series, and the identifier of the series decides between those two.
    if documents[1].series_id > documents[2].series_id {
        documents.swap(1, 2);
    }
    documents.reverse();

    for limit in 1..=6 {
        let mut listed = Vec::new();
        let mut after = None;
        // One page more than what there is, or a page that repeats itself would never end.
        for _ in 0..=documents.len() {
            let page = it
                .issuer
                .list_documents(company, &it.company.ana, None, after.as_deref(), limit)
                .await
                .unwrap();
            assert!(page.items.len() <= limit.into());
            listed.extend(page.items);
            after = page.next;
            if after.is_none() {
                break;
            }
        }
        let ids: Vec<_> = listed.iter().map(|it| it.id).collect();
        let expected: Vec<_> = documents.iter().map(|it| it.id).collect();
        assert_eq!(ids, expected, "{limit}");
        for (item, document) in listed.iter().zip(&documents) {
            assert_eq!((item.kind.as_str(), item.corrects.clone()), ("FT", None));
            assert!(!item.is_credited);
            assert_eq!(item.document_number, document.document_number);
            assert_eq!(item.gross, "129.17");
            assert_eq!(item.customer_name, "Cliente de Exemplo");
            assert_eq!(item.is_cancelled, item.id == cancelled);
        }
    }
}

/// The time has no fractions of a second, and the identifiers don't say the order.
#[tokio::test]
async fn documents_of_the_same_second_follow_their_numbers() {
    let mut it = setup().await;
    let mut drafts = Vec::new();
    for number in 0..12 {
        drafts.push(it.company.draft_in(&mut it.app, number % 2).await);
    }
    // The first to be written is the last to be issued.
    for draft in drafts.into_iter().rev() {
        it.try_issue(draft).await.unwrap();
    }
    let mut admin = it.server.connect(ADMIN).await;
    admin
        .execute("set session_replication_role = replica")
        .await
        .unwrap();
    let same = "update documents set saved_at = to_timestamp(1772000000)";
    assert_eq!(it.company.run(&mut admin, same).await.unwrap(), 12);
    let mut numbers = Vec::new();
    let mut after = None;
    for _ in 0..5 {
        let page = it
            .issuer
            .list_documents(it.company.id, &it.company.ana, None, after.as_deref(), 5)
            .await
            .unwrap();
        numbers.extend(page.items.into_iter().map(|it| it.document_number));
        after = page.next;
        if after.is_none() {
            break;
        }
    }
    assert_eq!(numbers.len(), 12);
    for code in ["A", "B"] {
        let start = format!("FT {code}/");
        let found: Vec<_> = numbers
            .iter()
            .filter_map(|it| it.strip_prefix(&start))
            .collect();
        assert_eq!(found, ["6", "5", "4", "3", "2", "1"], "{code}");
    }
}

/// The last invoice of a customer is the first one here that is neither cancelled nor credited.
#[tokio::test]
async fn lists_the_documents_of_a_customer() {
    let mut it = setup().await;
    let company = it.company.id;
    let first = it.issue().await;
    let consumer = it.company.draft(&mut it.app).await;
    let change = "update drafts set customer_id = null, final_consumer = true";
    it.company.run(&mut it.app, change).await.unwrap();
    let consumer = it.try_issue(consumer).await.unwrap();
    let last = it.issue().await;
    let mut made = Vec::new();
    for (kind, code) in [("ND", "D"), ("NC", "N")] {
        let series = it.company.add_series(&mut it.app, kind, code).await;
        let line = [(1, "1", "1")];
        let note = it.company.note(&mut it.app, series, last.id, &line).await;
        it.try_issue(note).await.unwrap();
        made.push(note);
        let page = it
            .issuer
            .list_documents(
                company,
                &it.company.ana,
                Some(it.company.customer),
                None,
                10,
            )
            .await
            .unwrap();
        let found: Vec<_> = page
            .items
            .iter()
            .map(|it| (it.kind.as_str(), it.is_credited))
            .collect();
        // Only a credit note takes something from the invoice.
        match kind {
            "ND" => assert_eq!(found, [("ND", false), ("FT", false), ("FT", false)]),
            _ => assert_eq!(
                found,
                [("NC", false), ("ND", false), ("FT", true), ("FT", false)]
            ),
        }
        let owed = page.items.iter().map(|it| {
            let owed = (it.outstanding.as_deref(), it.to_return.as_deref());
            (it.kind.as_str(), owed.0.zip(owed.1))
        });
        let owed: Vec<_> = owed.collect();
        // Nobody pays a credit note.
        let (whole, little) = (Some(("129.17", "0.00")), Some(("1.23", "0.00")));
        match kind {
            "ND" => assert_eq!(owed, [("ND", little), ("FT", whole), ("FT", whole)]),
            _ => assert_eq!(
                owed,
                [
                    ("NC", None),
                    ("ND", little),
                    ("FT", Some(("127.94", "0.00"))),
                    ("FT", whole)
                ]
            ),
        }
        let corrects = page.items[0].corrects.as_ref().unwrap();
        assert_eq!(corrects.id, last.id);
        assert_eq!(corrects.document_number, last.document_number);
        let of_the_customer = |id| page.items.iter().any(|it| it.id == id);
        assert!(of_the_customer(first.id) && !of_the_customer(consumer.id));
        let customer = page.items[0].customer_id;
        assert_eq!(customer, Some(it.company.customer));
    }
    // A note that was cancelled doesn't count.
    it.company.cancel(&it.issuer, made[1], "x").await.unwrap();
    let customer = Some(it.company.customer);
    let page = it
        .issuer
        .list_documents(company, &it.company.ana, customer, None, 3)
        .await;
    let page = page.unwrap();
    assert!(page.items[0].is_cancelled && !page.items[2].is_credited);
    assert_eq!(page.items[2].outstanding.as_deref(), Some("129.17"));
    // The next page goes on with the same customer.
    let after = page.next.as_deref();
    let rest = it
        .issuer
        .list_documents(company, &it.company.ana, customer, after, 3)
        .await;
    let ids: Vec<_> = rest.unwrap().items.iter().map(|it| it.id).collect();
    assert_eq!(ids, [first.id]);
    // The next one counts, whatever happened to the one before.
    let line = [(1, "1", "1")];
    let series = "select series_id from documents where document_number like 'NC %'";
    let series = it.company.get(&mut it.app, series).await;
    let note = it.company.note(&mut it.app, series, last.id, &line).await;
    it.try_issue(note).await.unwrap();
    let page = it
        .issuer
        .list_documents(company, &it.company.ana, customer, None, 10)
        .await;
    let credited: Vec<_> = page.unwrap().items;
    let credited = credited.iter().filter(|it| it.is_credited);
    assert_eq!(credited.map(|it| it.id).collect::<Vec<_>>(), [last.id]);
    let nobody = Some(Uuid::now_v7());
    let page = it
        .issuer
        .list_documents(company, &it.company.ana, nobody, None, 3)
        .await;
    assert!(page.unwrap().items.is_empty());
}

/// The list says the same as the document, also after a receipt.
#[tokio::test]
async fn what_was_received_is_not_owed() {
    let mut it = setup().await;
    let invoice = it.issue().await;
    let company = it.company.clone();
    let series = company.add_series(&mut it.app, "RG", "R").await;
    let content = ReceiptContent {
        series_id: series,
        date: Some(invoice.date.clone()),
        lines: vec![ReceiptContentLine {
            document_id: invoice.id,
            received: "100.00".into(),
        }],
        payments: vec![ReceiptContentPayment {
            mechanism: "TB".into(),
            amount: Some("100.00".into()),
            date: invoice.date.clone(),
        }],
        withholdings: Vec::new(),
        waives_withholding: false,
    };
    let request = ReceiptRequest {
        company: company.id,
        session: &company.ana,
        receipt: Uuid::now_v7(),
        content: &content,
        seen: None,
        confirmed: &[],
    };
    it.issuer.issue_as_seen(request).await.unwrap();
    let page = it
        .issuer
        .list_documents(company.id, &company.ana, None, None, 9);
    let page = page.await.unwrap();
    // The receipt itself isn't a document of this list.
    assert_eq!(page.items.len(), 1);
    assert_eq!(page.items[0].outstanding.as_deref(), Some("29.17"));
    assert_eq!(page.items[0].to_return.as_deref(), Some("0.00"));
}

/// A new document doesn't push the others to the next page.
#[tokio::test]
async fn pages_go_on_from_where_they_were() {
    let mut it = setup().await;
    let company = it.company.id;
    let oldest = it.issue().await;
    it.issue().await;
    let first = it
        .issuer
        .list_documents(company, &it.company.ana, None, None, 1)
        .await;
    let next = first.unwrap().next.unwrap();
    it.issue().await;
    let second = it
        .issuer
        .list_documents(company, &it.company.ana, None, Some(&next), 1)
        .await
        .unwrap();
    assert_eq!(second.items[0].id, oldest.id);
    assert_eq!(second.next, None);

    // Someone put there a time that doesn't exist. The list still opens, in every page.
    it.tamper("update documents set saved_at = 'infinity' where number = 1")
        .await;
    let first = it
        .issuer
        .list_documents(company, &it.company.ana, None, None, 1)
        .await;
    let first = first.unwrap();
    assert_eq!(
        (first.items[0].id, first.items[0].saved_at),
        (oldest.id, None)
    );
    let next = first.next.as_deref();
    let second = it
        .issuer
        .list_documents(company, &it.company.ana, None, next, 1)
        .await;
    assert_eq!(second.unwrap().items[0].document_number, "FT A/3");
}

#[tokio::test]
async fn a_company_only_lists_its_own_documents() {
    let mut it = setup().await;
    let document = it.issue().await;
    let company = it.company.id;
    let other = Company::another(&it.server, 1).await;
    let theirs = it
        .issuer
        .list_documents(other.id, &other.ana, None, None, 1)
        .await;
    assert!(theirs.unwrap().items.is_empty());
    // The document of another company isn't a place in this one.
    for cursor in [document.id.to_string(), "x".into(), String::new()] {
        let result = it
            .issuer
            .list_documents(other.id, &other.ana, None, Some(&cursor), 1)
            .await;
        assert!(matches!(result, Err(IssueError::InvalidCursor)), "{cursor}");
    }
    let last = Uuid::max().to_string();
    let result = it
        .issuer
        .list_documents(company, &it.company.ana, None, Some(&last), 1)
        .await;
    assert!(matches!(result, Err(IssueError::InvalidCursor)));
}

/// A page in the middle of a large company reads the same as the first one.
#[tokio::test]
async fn pages_read_the_same_in_a_company_with_thousands_of_rows() {
    let mut it = setup().await;
    let cancelled = it.issue().await.id;
    it.company.cancel(&it.issuer, cancelled, "x").await.unwrap();
    let document = it.issue().await;
    it.company.draft(&mut it.app).await;
    let mut admin = it.server.connect(ADMIN).await;
    let without_triggers = "set session_replication_role = replica";
    admin.execute(without_triggers).await.unwrap();
    // Each document is cancelled and corrected by another, so that whoever looks for one of these in a
    // list of all of them shows.
    for (table, change) in [
        (
            "documents",
            "'id', {id}, 'number', n + 2, 'saved_at', to_timestamp(n),
                 'customer_id', lpad(to_hex(n % 100), 32, '0')",
        ),
        ("drafts", "'id', {id}, 'created_at', to_timestamp(n)"),
        ("cancellations", "'document_id', {id}"),
        (
            "document_lines",
            "'document_id', {id}, 'corrects_document_id', {id}, 'corrects_line', 1,
                 'corrects_document_number', 'FT A/1', 'correction_reason', 'x',
                 'units_returned', true",
        ),
    ] {
        let change = change.replace("{id}", "lpad(to_hex(n), 32, '0')");
        let copies = format!(
            "insert into {table}
             select copy.* from (select * from {table} limit 1) as one, generate_series(1, 5000) n,
                 jsonb_populate_record(
                     null::{table}, to_jsonb(one) || jsonb_build_object({change})
                 ) as copy"
        );
        assert_eq!(it.company.run(&mut admin, &copies).await.unwrap(), 5000);
    }
    admin.execute("vacuum analyze").await.unwrap();
    // After some calls, Postgres can plan without looking at the parameters.
    let generic = "alter role open_fatura_app set plan_cache_mode = force_generic_plan";
    admin.execute(generic).await.unwrap();
    // The server counts what each connection read when it closes.
    admin.close().await.unwrap();
    let before = it.rows_read().await;

    let pool = it.server.pool_of(APP, 1).await;
    let keys = Keys::from([(1, it.signing.key())]);
    let issuer = Issuer::new(pool.clone(), keys, it.signing.program(), producer())
        .await
        .unwrap();
    let company = it.company.id;
    let middle = Uuid::from_u128(2500);
    for after in [None, Some(middle.to_string())] {
        let page = issuer
            .list_documents(company, &it.company.ana, None, after.as_deref(), 50)
            .await
            .unwrap();
        assert_eq!(page.items.len(), 50);
        let first = after.map_or(document.id, |_| Uuid::from_u128(2499));
        assert_eq!(page.items[0].id, first);
    }
    for customer in [Uuid::from_u128(50), it.company.customer] {
        let after = middle.to_string();
        issuer
            .list_documents(company, &it.company.ana, Some(customer), Some(&after), 50)
            .await
            .unwrap();
    }
    let after = format!("2500000000-{}", middle.simple());
    let page = issuer
        .list_drafts(company, &it.company.ana, Some(&after), 50)
        .await
        .unwrap();
    assert_eq!(page.items[0].id, Uuid::from_u128(2499));
    pool.close().await;
    let rows = it.rows_read().await - before;
    // The other connections may still add a few of their own.
    assert!((1..1000).contains(&rows), "{rows} rows");
}
