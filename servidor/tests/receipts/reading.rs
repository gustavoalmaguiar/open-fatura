// SPDX-License-Identifier: AGPL-3.0-or-later
//! What the screens show about receipts, and about what is still to be received.

use super::*;
use open_fatura_servidor::{
    Checker, OutstandingDocument, Owed, Page, ReceiptFilter, ReceiptTotals,
};
use std::time::Duration;
use tokio::time::timeout;

/// Each one takes less than a tenth of a second when it's right, and more than ten when it isn't.
const ENOUGH: Duration = Duration::from_secs(5);

const EVERY: ReceiptFilter = ReceiptFilter {
    customer: None,
    document: None,
};

fn numbers(page: &Page<OutstandingDocument>) -> Vec<&str> {
    let items = page.items.iter();
    items.map(|it| it.document_number.as_str()).collect()
}

impl Receipts {
    async fn owed(&self, what: Owed, after: Option<&str>, limit: u16) -> Page<OutstandingDocument> {
        let company = &self.it.company;
        let page =
            self.it
                .issuer
                .list_outstanding(company.id, &company.ana, what, None, after, limit);
        page.await.unwrap()
    }
}

#[tokio::test]
async fn a_receipt_is_shown_as_it_was_issued() {
    let mut it = receipts().await;
    let invoice = it.it.issue().await;
    let content = ReceiptContent {
        payments: vec![it.payment("100"), it.payment("5.02")],
        withholdings: vec![withheld("24.15")],
        ..it.content(&[(&invoice, TOTAL)])
    };
    let issued = it.issue(&content).await.unwrap();
    let id = issued.receipt.id;
    let reader = it.it.company.invite(&mut it.it.app, "rui", "reader").await;
    let company = it.it.company.clone();
    let shown = it.it.issuer.receipt(company.id, &reader, id).await.unwrap();
    assert_eq!(shown.issued, issued);
    assert!(shown.training && !shown.original_printed);
    let totals = ReceiptTotals {
        total: TOTAL.into(),
        received: "105.02".into(),
        withheld: "24.15".into(),
    };
    assert_eq!(shown.totals, totals);
    // One that was cancelled says so.
    let cancellation = it.cancel(&issued.receipt).await.unwrap();
    let shown = it.it.issuer.receipt(company.id, &reader, id).await.unwrap();
    assert_eq!(shown.issued.cancellation, Some(cancellation));

    let other = common::Company::another(&it.it.server, 1).await;
    for (company, session, id) in [
        (company.id, &company.ana, Uuid::now_v7()),
        (company.id, &company.ana, invoice.id),
        (other.id, &other.ana, id),
    ] {
        let result = it.it.issuer.receipt(company, session, id).await;
        assert!(matches!(result, Err(IssueError::NotFound)), "{result:?}");
    }
}

#[tokio::test]
async fn a_changed_receipt_is_not_shown_and_stops_the_company() {
    let mut it = receipts().await;
    let invoice = it.it.issue().await;
    let changed = it.receive(&invoice, "1").await;
    let intact = it.receive(&invoice, "2").await;
    it.tamper("update receipts set customer_name = 'Outro' where number = 1")
        .await;
    let company = it.it.company.clone();
    let show = |id| it.it.issuer.receipt(company.id, &company.ana, id);
    let result = show(changed.id).await;
    assert!(matches!(result, Err(IssueError::Stopped)), "{result:?}");
    assert!(it.it.is_stopped().await);
    // The others are still there to see.
    let shown = it.it.issuer.receipt(company.id, &company.ana, intact.id);
    assert_eq!(shown.await.unwrap().issued.receipt, intact);
}

#[tokio::test]
async fn receipts_are_listed_from_the_newest() {
    let mut it = receipts().await;
    let (first, second) = (it.it.issue().await, it.it.issue().await);
    let only_withheld = ReceiptContent {
        payments: Vec::new(),
        withholdings: vec![withheld("3.00")],
        ..it.content(&[(&first, "3.00")])
    };
    let made = [
        it.receive(&first, "1").await,
        it.issue(&only_withheld).await.unwrap().receipt,
        it.issue(&it.content(&[(&first, "4"), (&second, "5")]))
            .await
            .unwrap()
            .receipt,
        it.receive(&second, "6").await,
    ];
    it.cancel(&made[3]).await.unwrap();
    let company = it.it.company.clone();
    let list = async |filter, after: Option<String>, limit| {
        let page =
            it.it
                .issuer
                .list_receipts(company.id, &company.ana, filter, after.as_deref(), limit);
        page.await.unwrap()
    };
    let page = list(EVERY, None, 50).await;
    assert_eq!(page.next, None);
    let found: Vec<_> = page.items.iter().map(|it| it.id).collect();
    let expected: Vec<_> = made.iter().rev().map(|it| it.id).collect();
    assert_eq!(found, expected);
    let cancelled: Vec<_> = page.items.iter().map(|it| it.is_cancelled).collect();
    assert_eq!(cancelled, [true, false, false, false]);
    let totals: Vec<_> = page
        .items
        .iter()
        .map(|it| {
            (
                &*it.totals.total,
                &*it.totals.received,
                &*it.totals.withheld,
            )
        })
        .collect();
    let expected = [
        ("6.00", "6.00", "0.00"),
        ("9.00", "9.00", "0.00"),
        ("3.00", "0.00", "3.00"),
        ("1.00", "1.00", "0.00"),
    ];
    assert_eq!(totals, expected);
    let newest = &page.items[0];
    assert_eq!(newest.document_number, "RG R/4");
    assert_eq!((newest.series_id, &newest.date), (it.series, &it.today));
    assert_eq!(newest.saved_at, Some(made[3].saved_at));
    assert_eq!(newest.customer_id, first.customer_id);
    assert_eq!(newest.customer_name, first.customer_name);
    assert_eq!(newest.customer_nif, first.customer_nif);

    // One at a time, and with each filter.
    let of = |document: &Document| ReceiptFilter {
        document: Some(document.id),
        customer: None,
    };
    let nobody = ReceiptFilter {
        customer: Some(Uuid::now_v7()),
        document: None,
    };
    let both = ReceiptFilter {
        customer: first.customer_id,
        document: Some(first.id),
    };
    for (filter, expected) in [
        (EVERY, vec![4, 3, 2, 1]),
        (of(&first), vec![3, 2, 1]),
        (of(&second), vec![4, 3]),
        (both, vec![3, 2, 1]),
        (nobody, vec![]),
    ] {
        let (mut found, mut after) = (Vec::new(), None);
        loop {
            let page = list(filter, after, 1).await;
            found.extend(page.items.iter().map(|it| it.document_number.clone()));
            assert!(found.len() <= made.len(), "{found:?}");
            after = page.next;
            if after.is_none() {
                break;
            }
        }
        let expected: Vec<_> = expected.iter().map(|it| format!("RG R/{it}")).collect();
        assert_eq!(found, expected, "{filter:?}");
    }

    // How much of the document each one settles, which can be less than the receipt.
    for (document, expected) in [
        (
            Some(first.id),
            vec![Some("4.00"), Some("3.00"), Some("1.00")],
        ),
        (Some(second.id), vec![Some("6.00"), Some("5.00")]),
        (None, vec![None; 4]),
    ] {
        let filter = ReceiptFilter {
            document,
            customer: None,
        };
        let page = list(filter, None, 50).await;
        let found: Vec<_> = page
            .items
            .iter()
            .map(|it| it.of_document.as_deref())
            .collect();
        assert_eq!(found, expected);
    }

    // Nobody goes on from something that isn't a receipt of the company.
    let other = common::Company::another(&it.it.server, 1).await;
    let elsewhere = made[0].id.to_string();
    for (company, after) in [
        (&company, "x"),
        (&company, &*first.id.to_string()),
        (&other, &*elsewhere),
    ] {
        let result = it
            .it
            .issuer
            .list_receipts(company.id, &company.ana, EVERY, Some(after), 1)
            .await;
        assert!(matches!(result, Err(IssueError::InvalidCursor)), "{after}");
    }
    let page = it
        .it
        .issuer
        .list_receipts(other.id, &other.ana, EVERY, None, 9);
    assert_eq!(page.await.unwrap().items, []);
}

#[tokio::test]
async fn lists_what_is_still_to_be_received() {
    let mut it = receipts().await;
    let company = it.it.company.clone();
    let mut made = Vec::new();
    for _ in 0..8 {
        made.push(it.it.issue().await);
    }
    it.receive(&made[0], TOTAL).await;
    it.receive(&made[1], "29.17").await;
    company
        .cancel(&it.it.issuer, made[2].id, "Engano")
        .await
        .unwrap();
    let note = it.credit(&made[3], "1").await.unwrap();
    // It was paid, and something was given back afterwards.
    it.receive(&made[4], TOTAL).await;
    let after_paid = it.credit(&made[4], "1").await.unwrap();
    let cancelled = it.receive(&made[5], TOTAL).await;
    it.cancel(&cancelled).await.unwrap();

    // Nothing to give back, because the note was a mistake.
    it.receive(&made[7], TOTAL).await;
    let mistake = it.credit(&made[7], "1").await.unwrap();
    company
        .cancel(&it.it.issuer, mistake.id, "Engano")
        .await
        .unwrap();

    let page = it.owed(Owed::Outstanding, None, 50).await;
    assert_eq!(page.next, None);
    assert_eq!(numbers(&page), ["FT A/2", "FT A/4", "FT A/6", "FT A/7"]);
    let part = &page.items[0];
    assert_eq!((part.id, &part.date), (made[1].id, &made[1].date));
    assert_eq!((part.kind.as_str(), part.cash_vat), ("FT", false));
    assert_eq!(part.customer_id, made[1].customer_id);
    assert_eq!(part.customer_name, made[1].customer_name);
    let amounts = |it: &OutstandingDocument| {
        [
            &it.total,
            &it.credited,
            &it.settled,
            &it.outstanding,
            &it.to_return,
        ]
        .map(Clone::clone)
    };
    assert_eq!(amounts(part), [TOTAL, "0.00", "29.17", "100.00", "0.00"]);
    let credited = &page.items[1];
    assert_eq!(credited.credited, note.gross);
    assert_eq!(part.corrects, None);

    // Only the ones of a customer.
    for (customer, expected) in [(made[0].customer_id, 4), (Some(Uuid::now_v7()), 0)] {
        let issuer = &it.it.issuer;
        let page = issuer.list_outstanding(
            company.id,
            &company.ana,
            Owed::Outstanding,
            customer,
            None,
            9,
        );
        assert_eq!(page.await.unwrap().items.len(), expected);
    }
    // Never in the same list.
    let page = it.owed(Owed::ToReturn, None, 50).await;
    assert_eq!(numbers(&page), ["FT A/5"]);
    let back = &*after_paid.gross;
    assert_eq!(amounts(&page.items[0]), [TOTAL, back, TOTAL, "0.00", back]);
}

/// A debit note is owed by itself, and says of which invoice it is.
#[tokio::test]
async fn a_debit_note_that_is_owed_says_what_it_corrects() {
    let mut it = receipts().await;
    let company = it.it.company.clone();
    let debit = company.add_series(&mut it.it.app, "ND", "D").await;
    let invoice = it.it.issue().await;
    let lines = [(1, "1", "2")];
    let draft = company
        .note(&mut it.it.app, debit, invoice.id, &lines)
        .await;
    let note = it.it.try_issue(draft).await.unwrap();
    // The note takes nothing from the invoice, although it's more than what is missing there.
    it.receive(&invoice, "128.17").await;
    let page = it.owed(Owed::Outstanding, None, 9).await;
    let mut kinds: Vec<_> = page
        .items
        .iter()
        .map(|it| (&*it.kind, &*it.outstanding))
        .collect();
    kinds.sort_unstable();
    assert_eq!(kinds, [("FT", "1.00"), ("ND", &*note.gross)]);
    it.receive(&invoice, "1").await;
    let page = it.owed(Owed::Outstanding, None, 9).await;
    let [owed] = &page.items[..] else {
        panic!("{page:?}");
    };
    assert_eq!((owed.id, owed.kind.as_str()), (note.id, "ND"));
    let corrects = owed.corrects.as_ref().unwrap();
    assert_eq!(
        (corrects.id, &*corrects.document_number),
        (invoice.id, "FT A/1")
    );
    // Whatever is paid as it's issued isn't owed, although nothing issues one of these yet.
    it.tamper("update series set kind = 'FR' where kind = 'ND'; update documents set document_number = 'FR D/1' where document_number like 'ND %'").await;
    assert_eq!(it.owed(Owed::Outstanding, None, 9).await.items, []);
}

/// The place, and not the document: it can be paid in the meantime.
#[tokio::test]
async fn the_next_page_goes_on_after_something_was_paid() {
    let mut it = receipts().await;
    let mut app = it.it.server.connect(APP).await;
    let company = it.it.company.clone();
    // Two series, with the same numbers on the same day.
    let other = company.add_series(&mut app, "FT", "Z").await;
    let mut made = Vec::new();
    for _ in 0..2 {
        made.push(it.it.issue().await);
        let draft = company.draft(&mut app).await;
        let sql = format!("update drafts set series_id = '{other}' where id = '{draft}'");
        company.run(&mut app, &sql).await.unwrap();
        made.push(it.it.try_issue(draft).await.unwrap());
    }
    let whole = it.owed(Owed::Outstanding, None, 50).await;
    let expected = numbers(&whole);
    assert_eq!(expected.len(), 4);
    let digits: Vec<_> = expected.iter().map(|it| it.split('/').nth(1)).collect();
    assert_eq!(digits, [Some("1"), Some("1"), Some("2"), Some("2")]);
    // Nothing comes twice, also when nobody pays.
    let (mut found, mut after) = (Vec::new(), None);
    loop {
        let page = it.owed(Owed::Outstanding, after.as_deref(), 1).await;
        found.extend(page.items.iter().map(|it| it.document_number.clone()));
        assert!(found.len() <= made.len(), "{found:?}");
        after = page.next;
        if after.is_none() {
            break;
        }
    }
    assert_eq!(found, expected);
    let (mut found, mut after) = (Vec::new(), None);
    loop {
        let page = it.owed(Owed::Outstanding, after.as_deref(), 1).await;
        let [one] = &page.items[..] else {
            panic!("{page:?}");
        };
        found.push(one.document_number.clone());
        assert!(found.len() <= made.len(), "{found:?}");
        let paid = made.iter().find(|it| it.id == one.id).unwrap();
        it.receive(paid, TOTAL).await;
        after = page.next;
        if after.is_none() {
            break;
        }
    }
    assert_eq!(found, expected);
    let today = &it.today;
    let id = made[0].id;
    for after in [
        String::new(),
        "x".into(),
        id.to_string(),
        format!("{today}.1"),
        format!("{today}.x.{id}"),
        format!("2026-02-30.1.{id}"),
        // Postgres has no such year.
        format!("0000-01-01.1.{id}"),
        format!("{today}.1.{id}.1"),
    ] {
        let result = it.it.issuer.list_outstanding(
            company.id,
            &company.ana,
            Owed::Outstanding,
            None,
            Some(&after),
            1,
        );
        assert!(
            matches!(result.await, Err(IssueError::InvalidCursor)),
            "{after}"
        );
    }
}

/// It isn't lost, although nobody can receive it yet.
#[tokio::test]
async fn an_invoice_in_the_cash_accounting_scheme_is_also_owed() {
    let mut it = receipts().await;
    let mine = it.it.issue().await;
    let company = common::Company::another(&it.it.server, 1).await;
    let mut admin = it.it.server.connect(ADMIN).await;
    let cash = format!(
        "update series set cash_vat = true where company_id = '{}'",
        company.id
    );
    admin
        .execute("set session_replication_role = replica")
        .await
        .unwrap();
    admin.execute(AssertSqlSafe(cash)).await.unwrap();
    let mut app = it.it.server.connect(APP).await;
    let draft = company.draft(&mut app).await;
    let theirs = company.issue(&it.it.issuer, draft).await.unwrap();
    let page =
        it.it
            .issuer
            .list_outstanding(company.id, &company.ana, Owed::Outstanding, None, None, 9);
    let page = page.await.unwrap();
    let found: Vec<_> = page.items.iter().map(|it| (it.id, it.cash_vat)).collect();
    // And nobody sees what is owed to another company.
    assert_eq!(found, [(theirs.id, true)]);
    assert_eq!(
        it.owed(Owed::Outstanding, None, 9).await.items[0].id,
        mine.id
    );
}

/// The list looks for what is owed in another way, to be fast in a large company. Whatever happens to the
/// invoices, both say the same.
#[tokio::test]
async fn the_list_says_the_same_as_each_document() {
    let mut it = receipts().await;
    let company = it.it.company.clone();
    let debit = company.add_series(&mut it.it.app, "ND", "D").await;
    let mut documents = Vec::new();
    // The order of these three, and how much, changes from one invoice to the next.
    for step in 0..12_usize {
        let invoice = it.at_reduced_rate().await;
        let mut is_corrected = false;
        for turn in 0..3 {
            match (step + turn * (1 + step / 3)) % 3 {
                0 => {
                    let left: String = it.balance(&invoice).await;
                    let left = left.split(' ').nth(2).unwrap().to_string();
                    let amount = if step % 2 == 0 { "30" } else { &left };
                    if left != "0.00" {
                        it.receive(&invoice, amount).await;
                    }
                }
                1 => {
                    let _ = it.credit(&invoice, "10.01").await;
                }
                // Each line only once, and never the one that was credited.
                _ if step % 4 != 3 && !is_corrected => {
                    is_corrected = true;
                    let note = it.correct_vat(debit, &invoice, &[(2, "NOR", "23")]).await;
                    if step % 5 == 0 {
                        it.receive(&note, "1").await;
                    }
                    if step % 5 == 4 {
                        let _ = company.cancel(&it.it.issuer, note.id, "Engano").await;
                    }
                    documents.push(note);
                }
                _ => {}
            }
        }
        documents.push(invoice);
    }
    let mut seen = [0, 0];
    for (place, (what, field)) in [(Owed::Outstanding, 2), (Owed::ToReturn, 3)]
        .into_iter()
        .enumerate()
    {
        let page = it.owed(what, None, 200).await;
        for document in &documents {
            let listed = page.items.iter().find(|it| it.id == document.id);
            let sql = format!(
                "select count(*) from cancellations where document_id = '{}'",
                document.id
            );
            let is_cancelled = company.get::<i64>(&mut it.it.app, &sql).await == 1;
            let balance = it.balance(document).await;
            let is_owed = !is_cancelled && balance.split(' ').nth(field) != Some("0.00");
            let number = &document.document_number;
            assert_eq!(listed.is_some(), is_owed, "{what:?} {number}: {balance}");
            if let Some(listed) = listed {
                let found = [
                    &listed.credited,
                    &listed.settled,
                    &listed.outstanding,
                    &listed.to_return,
                ];
                assert_eq!(found.map(String::as_str).join(" "), balance, "{number}");
                seen[place] += 1;
            }
        }
    }
    // Otherwise, this could be looking at nothing.
    assert!(seen[0] > 5 && seen[1] > 2, "{seen:?}");
    let checker: &Checker = &it.it.checker;
    assert_eq!(
        checker.verify(company.id).await.unwrap(),
        Vec::<String>::new()
    );
}

/// The list looks at every document, so here it's the time that counts: with the plans of a small company, it
/// takes minutes. The same for the daily check.
#[tokio::test]
async fn a_small_company_does_not_slow_down_a_large_one() {
    let mut it = receipts().await;
    let large = it.it.company.clone();
    let invoice = it.it.issue().await;
    it.receive(&invoice, TOTAL).await;
    let small = common::Company::another(&it.it.server, 1).await;
    // With something to receive and a note, so that each part of the calculation runs.
    let mut app = it.it.server.connect(APP).await;
    let credit = small.add_series(&mut app, "NC", "N").await;
    let draft = small.draft(&mut app).await;
    let open = small.issue(&it.it.issuer, draft).await.unwrap();
    let draft = small
        .note(&mut app, credit, open.id, &[(1, "1", "1")])
        .await;
    small.issue(&it.it.issuer, draft).await.unwrap();
    let mut admin = it.it.server.connect(ADMIN).await;
    let without_triggers = "set session_replication_role = replica";
    admin.execute(without_triggers).await.unwrap();
    // The last hundred are still to be received.
    for (table, count, change) in [
        (
            "documents",
            12_000,
            "'id', {d}, 'number', n + 2, 'document_number', 'FT A/' || n + 2",
        ),
        ("document_lines", 12_000, "'document_id', {d}"),
        (
            "receipts",
            11_900,
            "'id', {r}, 'number', n + 2, 'document_number', 'RG R/' || n + 2",
        ),
        (
            "receipt_lines",
            11_900,
            "'receipt_id', {r}, 'document_id', {d}",
        ),
        ("receipt_payments", 11_900, "'receipt_id', {r}"),
    ] {
        let change = change
            .replace("{d}", "lpad(to_hex(n), 32, '0')")
            .replace("{r}", "lpad(to_hex(n + 1000000), 32, '0')");
        let copies = format!(
            "insert into {table}
             select copy.* from (select * from {table} limit 1) as one, generate_series(1, {count}) n,
                 jsonb_populate_record(
                     null::{table}, to_jsonb(one) || jsonb_build_object({change})
                 ) as copy"
        );
        large.run(&mut admin, &copies).await.unwrap();
    }
    admin.execute("vacuum analyze").await.unwrap();
    let pool = it.it.server.pool_of(APP, 1).await;
    let keys = Keys::from([(1, it.it.signing.key())]);
    let issuer = Issuer::new(pool, keys, it.it.signing.program(), common::producer());
    let issuer = issuer.await.unwrap();
    let pool = it.it.server.pool_of(common::CHECKS, 1).await;
    let keys = Keys::from([(1, it.it.signing.key())]);
    let checker = Checker::new(pool, keys).await.unwrap();
    for company in [&small; 8].into_iter().chain([&large]) {
        let list =
            issuer.list_outstanding(company.id, &company.ana, Owed::Outstanding, None, None, 50);
        let page = timeout(ENOUGH, list)
            .await
            .expect("the list takes too long");
        let expected = if company.id == large.id { 50 } else { 1 };
        assert_eq!(page.unwrap().items.len(), expected);
        let list = issuer.list_receipts(company.id, &company.ana, EVERY, None, 9);
        let page = timeout(ENOUGH, list)
            .await
            .expect("the receipts take too long");
        page.unwrap();
        // The copies aren't signed, so it always finds something in the large one.
        let checking = timeout(ENOUGH, checker.verify(company.id)).await;
        checking.expect("the daily check takes too long").unwrap();
    }
}
