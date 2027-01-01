// SPDX-License-Identifier: AGPL-3.0-or-later
//! Drafts, as screens and other programs save them.
#![allow(clippy::unwrap_used)]

mod common;

use common::{ADMIN, APP, Company, Setup, message, producer, setup};
use open_fatura_servidor::{
    Actor, CorrectionContent, CustomerChoice, DraftContent, DraftError, IssueError, Issuer, Keys,
    LineContent, OpenDraft, Paid, ProposedValues, SaveDraft, SavedDraft,
};
use serde_json::json;
use sqlx::{AssertSqlSafe, Executor};
use std::sync::Arc;
use std::time::Duration;
use tokio::task::JoinSet;
use uuid::Uuid;

fn person(code: &str) -> Option<Actor> {
    Some(Actor::Person(code.into()))
}

fn text(value: &str) -> Option<String> {
    Some(value.to_string())
}

/// What `Company::draft` has.
fn content(company: &Company) -> DraftContent {
    let line = LineContent {
        product_id: Some(company.product),
        quantity: text("1.50"),
        unit_price: text("10.01"),
        vat_category: text("NOR"),
        vat_percent: text("23"),
        ..LineContent::default()
    };
    DraftContent {
        series_id: company.series[0],
        date: None,
        customer: CustomerChoice::Record(company.customer),
        paid: Paid::default(),
        corrects: None,
        lines: vec![
            line.clone(),
            LineContent {
                description: text("Reuniões"),
                quantity: text("2"),
                unit_price: text("50"),
                discount_percent: text("10"),
                ..line
            },
        ],
    }
}

async fn save(
    it: &Setup,
    draft: Uuid,
    revision: Option<i64>,
    content: &DraftContent,
) -> Result<SavedDraft, DraftError> {
    let request = SaveDraft {
        company: it.company.id,
        session: &it.company.ana,
        draft,
        revision,
        content,
    };
    it.issuer.save_draft(request).await
}

async fn open(it: &Setup, draft: Uuid) -> Result<OpenDraft, DraftError> {
    it.issuer
        .open_draft(it.company.id, &it.company.ana, draft)
        .await
}

async fn delete(it: &Setup, draft: Uuid, revision: i64) -> Result<(), DraftError> {
    let company = it.company.id;
    it.issuer
        .delete_draft(company, &it.company.ana, draft, revision)
        .await
}

/// The code, the line and the field of each problem.
fn problems<T>(result: Result<T, DraftError>) -> Vec<(&'static str, u16, &'static str)> {
    match result {
        Err(DraftError::Invalid(problems)) => problems
            .iter()
            .map(|it| {
                let (line, field) = (it.line.unwrap_or(0), it.field.unwrap_or_default());
                (it.code.code(), line, field)
            })
            .collect(),
        Err(error) => panic!("{error:?}"),
        Ok(_) => Vec::new(),
    }
}

#[tokio::test]
async fn saves_a_draft_until_it_is_issued() {
    let mut it = setup().await;
    let draft = Uuid::now_v7();
    // As soon as someone starts writing.
    let mut content = DraftContent {
        customer: CustomerChoice::Missing,
        lines: vec![LineContent::default()],
        ..content(&it.company)
    };
    let first = save(&it, draft, None, &content).await.unwrap();
    assert_eq!((first.id, first.revision), (draft, 1));
    assert_eq!(first.created_by, person("ana"));
    let line = &first.content.lines[0];
    assert_eq!(line.discount_percent.as_deref(), Some("0"));
    assert_eq!(line.tax_region.as_deref(), Some("PT"));
    let result = it.try_issue(draft).await;
    assert!(matches!(result, Err(IssueError::Invalid(_))));

    content = self::content(&it.company);
    let request = SaveDraft {
        company: it.company.id,
        session: &it.company.chefe,
        draft,
        revision: Some(1),
        content: &content,
    };
    let second = it.issuer.save_draft(request).await.unwrap();
    assert_eq!(second.revision, 2);
    assert_eq!(second.created_by, person("ana"));
    assert_eq!(second.changed_by, person("chefe"));
    assert!(second.changed_at >= first.changed_at);
    assert_eq!(second.content.lines.len(), 2);
    assert_eq!(second.content.lines[1].description, text("Reuniões"));

    let review = open(&it, draft).await.unwrap();
    assert_eq!(review.saved, second);
    let seen = review.shown.fingerprint();
    let request = it.company.request(draft, &seen);
    let document = it.issuer.issue(request).await.unwrap().document;
    assert_eq!(document.gross, "129.17");
    // The draft is gone, but not who wrote it.
    let writers = "select created_by || ' ' || created_by_kind || ', ' || changed_by || ' '
        || changed_by_kind from deleted_drafts";
    assert_eq!(
        it.company.get::<String>(&mut it.app, writers).await,
        "ana person, chefe person"
    );
}

#[tokio::test]
async fn never_writes_over_what_someone_else_saved() {
    let it = setup().await;
    let draft = Uuid::now_v7();
    let content = content(&it.company);
    save(&it, draft, None, &content).await.unwrap();
    let theirs = DraftContent {
        date: text("2026-03-10"),
        ..content.clone()
    };
    let saved = save(&it, draft, Some(1), &theirs).await.unwrap();
    for old in [1, 3, 0] {
        match save(&it, draft, Some(old), &content).await {
            Err(DraftError::Changed(current)) => assert_eq!(*current, saved),
            result => panic!("{result:?}"),
        }
        let deleted = delete(&it, draft, old).await;
        assert!(matches!(deleted, Err(DraftError::Changed(current)) if *current == saved));
    }
    assert_eq!(open(&it, draft).await.unwrap().saved, saved);

    // Many at the same time, all with the same revision.
    let mut tabs = JoinSet::new();
    for day in 11..19 {
        let (issuer, company) = (Arc::clone(&it.issuer), it.company.id);
        let ana = it.company.ana.clone();
        let content = DraftContent {
            date: Some(format!("2026-03-{day}")),
            ..content.clone()
        };
        tabs.spawn(async move {
            let request = SaveDraft {
                company,
                session: &ana,
                draft,
                revision: Some(2),
                content: &content,
            };
            issuer.save_draft(request).await
        });
    }
    let results = tabs.join_all().await;
    let saved: Vec<_> = results.iter().filter_map(|it| it.as_ref().ok()).collect();
    assert_eq!(saved.len(), 1);
    for result in &results {
        if let Err(DraftError::Changed(current)) = result {
            assert_eq!(**current, *saved[0]);
        } else {
            assert!(result.is_ok(), "{result:?}");
        }
    }
}

/// Someone is saving it at that moment, so what matters is the revision after waiting for them.
#[tokio::test]
async fn whoever_waits_for_another_save_finds_out() {
    let mut it = setup().await;
    let draft = Uuid::now_v7();
    let content = content(&it.company);
    save(&it, draft, None, &content).await.unwrap();
    let set = format!(
        "{}; update drafts set date = '2026-03-10'",
        it.company.begin()
    );
    it.app.execute(AssertSqlSafe(set)).await.unwrap();
    let (issuer, company) = (Arc::clone(&it.issuer), it.company.id);
    let ana = it.company.ana.clone();
    let waiting = tokio::spawn(async move {
        let request = SaveDraft {
            company,
            session: &ana,
            draft,
            revision: Some(1),
            content: &content,
        };
        issuer.save_draft(request).await
    });
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(!waiting.is_finished());
    it.app.execute("commit").await.unwrap();
    match waiting.await.unwrap() {
        Err(DraftError::Changed(current)) => {
            assert_eq!(current.revision, 2);
            assert_eq!(current.content.date, text("2026-03-10"));
        }
        result => panic!("{result:?}"),
    }
}

/// The answer got lost, so whoever saved it asks again with the revision they had.
#[tokio::test]
async fn saving_the_same_twice_is_a_success() {
    let it = setup().await;
    let draft = Uuid::now_v7();
    let mut content = content(&it.company);
    save(&it, draft, None, &content).await.unwrap();
    content.date = text("2026-03-10");
    let saved = save(&it, draft, Some(1), &content).await.unwrap();
    assert_eq!(save(&it, draft, Some(1), &content).await.unwrap(), saved);

    // Somebody else has to know that it wasn't them.
    let request = SaveDraft {
        company: it.company.id,
        session: &it.company.chefe,
        draft,
        revision: Some(1),
        content: &content,
    };
    let result = it.issuer.save_draft(request).await;
    assert!(matches!(result, Err(DraftError::Changed(current)) if *current == saved));
    // Once they save something else, the first request doesn't undo it.
    let theirs = DraftContent {
        date: text("2026-03-11"),
        ..content.clone()
    };
    let request = SaveDraft {
        revision: Some(2),
        content: &theirs,
        ..request
    };
    let changed = it.issuer.save_draft(request).await.unwrap();
    for revision in [1, 2] {
        let result = save(&it, draft, Some(revision), &content).await;
        assert!(matches!(result, Err(DraftError::Changed(current)) if *current == changed));
    }
    assert_eq!(open(&it, draft).await.unwrap().saved, changed);
    // Neither did they have a revision that doesn't exist yet.
    let result = save(&it, draft, Some(4), &content).await;
    assert!(matches!(result, Err(DraftError::Changed(_))));
}

fn proposed(customer_id: Option<Uuid>) -> ProposedValues {
    ProposedValues {
        customer_id,
        price: true,
        vat: false,
        discount: true,
    }
}

/// Which values the program filled in, and for whom, comes back as it was, and it's part of what someone saves.
#[tokio::test]
async fn keeps_what_was_proposed() {
    let mut it = setup().await;
    let draft = Uuid::now_v7();
    let mut content = content(&it.company);
    let first = save(&it, draft, None, &content).await.unwrap();
    assert_eq!(first.content.lines[0].proposed, None);
    let theirs = proposed(Some(it.company.customer));
    let nothing = ProposedValues {
        customer_id: None,
        price: false,
        vat: false,
        discount: false,
    };
    let only_vat = ProposedValues {
        vat: true,
        ..nothing
    };
    let mut revision = 1;
    // One of each, and also when nothing else in the draft changes.
    for lines in [
        [Some(theirs), None],
        [None, Some(proposed(None))],
        [Some(nothing), Some(only_vat)],
        [None, None],
    ] {
        for (line, proposed) in content.lines.iter_mut().zip(lines) {
            line.proposed = proposed;
        }
        let saved = save(&it, draft, Some(revision), &content).await.unwrap();
        // The answer may have been lost.
        let again = save(&it, draft, Some(revision), &content).await.unwrap();
        assert_eq!(saved, again);
        revision += 1;
        assert_eq!(saved.revision, revision);
        let opened = open(&it, draft).await.unwrap();
        let of = |content: &DraftContent| {
            content
                .lines
                .iter()
                .map(|it| it.proposed)
                .collect::<Vec<_>>()
        };
        assert_eq!(of(&opened.saved.content), lines);
        let shown: Vec<_> = opened.shown.lines.iter().map(|it| it.proposed).collect();
        assert_eq!(shown, lines);
    }

    // Only a customer of this company, and it says in which line.
    let other = Company::another(&it.server, 1).await;
    for unknown in [other.customer, draft] {
        content.lines[1].proposed = Some(proposed(Some(unknown)));
        let refused = problems(save(&it, draft, Some(revision), &content).await);
        assert_eq!(refused, [("not_found", 2, "proposed.customer_id")]);
    }
    // The table knows it too, and never keeps half of one.
    let set = |value: &str| format!("update draft_lines set proposed = {value}");
    let run = async |it: &mut Setup, sql: &str| it.company.run(&mut it.app, sql).await;
    let theirs = format!("row('{0}', true, true, true)", other.customer);
    // Written apart, it has to be the same one.
    let refused = run(&mut it, &set(&theirs)).await.unwrap_err();
    let refused = message(refused);
    assert!(
        refused.contains("proposed_to_the_same_customer"),
        "{refused}"
    );
    let foreign = set(&format!(
        "{theirs}, proposed_customer_id = '{}'",
        other.customer
    ));
    let refused = run(&mut it, &foreign).await.unwrap_err();
    let refused = message(refused);
    assert!(refused.contains("proposed_to_a_customer"), "{refused}");
    for half in [
        "row(null, null, null, null)",
        "row(null, true, null, true)",
        "row(null, null, true, true)",
        "row(null, true, true, null)",
    ] {
        let refused = run(&mut it, &set(half)).await.unwrap_err();
        let refused = message(refused);
        assert!(refused.contains("proposed_is_whole"), "{refused}");
    }
    let whole = set("row(null, true, false, true)");
    assert_eq!(run(&mut it, &whole).await.unwrap(), 2);
}

/// The same limit as when it's issued. An invoice from before it may have more lines.
#[tokio::test]
async fn saves_a_longer_note_only_if_it_can_be_issued() {
    let mut it = setup().await;
    it.issue().await;
    let invoice = it.old_invoice(2002, "").await.id;
    let credit = it.company.add_series(&mut it.app, "NC", "N").await;
    let debit = it.company.add_series(&mut it.app, "ND", "D").await;
    let note = |series, lines: &[u16], corrects_vat| DraftContent {
        series_id: series,
        date: None,
        customer: CustomerChoice::Missing,
        paid: Paid::default(),
        corrects: Some(CorrectionContent {
            invoice_id: invoice,
            reason: None,
            price_without_vat: false,
        }),
        lines: lines
            .iter()
            .map(|line| LineContent {
                corrects_line: Some(*line),
                corrects_vat,
                ..LineContent::default()
            })
            .collect(),
    };
    let each: Vec<u16> = (1..=2002).collect();
    let twice = [&each[..2001], &[1]].concat();
    let not_there = [&each[..2001], &[2003]].concat();
    let too_many = [("too_many_lines", 0, "lines")];
    for (series, lines, corrects_vat, is_saved) in [
        (credit, &each, false, true),
        (credit, &twice, false, false),
        (credit, &not_there, false, false),
        (credit, &each, true, false),
        (debit, &each, false, false),
    ] {
        let content = note(series, lines, corrects_vat);
        let result = save(&it, Uuid::now_v7(), None, &content).await;
        match is_saved {
            true => assert_eq!(result.unwrap().content.lines.len(), 2002),
            false => assert_eq!(problems(result), too_many),
        }
    }
}

/// Whoever only knows invoices would delete what the note corrects.
#[tokio::test]
async fn an_invoice_is_never_saved_over_a_note() {
    let mut it = setup().await;
    let invoice = it.issue().await;
    let series = it.company.add_series(&mut it.app, "NC", "N").await;
    let lines = [(1, "1", "10")];
    let note = it
        .company
        .note(&mut it.app, series, invoice.id, &lines)
        .await;
    let before = open(&it, note).await.unwrap().saved;
    let sale = content(&it.company);
    let result = save(&it, note, Some(1), &sale).await;
    assert_eq!(problems(result), [("other_draft", 0, "")]);
    assert_eq!(open(&it, note).await.unwrap().saved, before);
    // The note itself can go on.
    assert!(save(&it, note, Some(1), &before.content).await.is_ok());
    // Nor the other way around.
    let draft = Uuid::now_v7();
    let saved = save(&it, draft, None, &sale).await.unwrap();
    let result = save(&it, draft, Some(1), &before.content).await;
    assert_eq!(problems(result), [("other_draft", 0, "")]);
    assert_eq!(open(&it, draft).await.unwrap().saved, saved);
}

/// Whoever doesn't get an answer asks again.
#[tokio::test]
async fn creating_the_same_draft_twice_makes_one() {
    let mut it = setup().await;
    let draft = Uuid::now_v7();
    let mut content = content(&it.company);
    // The database gives these back in another way.
    content.lines[0].quantity = text("007.50");
    content.lines[0].unit_price = text("-0.00");
    content.lines[1].tax_region = text("PT");
    let mut requests = JoinSet::new();
    for _ in 0..8 {
        let (issuer, company, content) = (Arc::clone(&it.issuer), it.company.id, content.clone());
        let ana = it.company.ana.clone();
        requests.spawn(async move {
            let request = SaveDraft {
                company,
                session: &ana,
                draft,
                revision: None,
                content: &content,
            };
            issuer.save_draft(request).await.unwrap()
        });
    }
    let saved = requests.join_all().await;
    assert!(saved.iter().all(|it| *it == saved[0] && it.revision == 1));
    assert_eq!(saved[0].content.lines[0].quantity, text("7.50"));
    assert_eq!(saved[0].content.lines[0].unit_price, text("0.00"));
    let count = "select count(*) from drafts";
    assert_eq!(it.company.get::<i64>(&mut it.app, count).await, 1);

    let other = DraftContent {
        lines: Vec::new(),
        ..content.clone()
    };
    let result = save(&it, draft, None, &other).await;
    assert!(matches!(result, Err(DraftError::Changed(current)) if *current == saved[0]));
    // The answer got lost, and someone else saved it before the second try.
    let changed = save(&it, draft, Some(1), &other).await.unwrap();
    let result = save(&it, draft, None, &content).await;
    assert!(matches!(result, Err(DraftError::Changed(current)) if *current == changed));
}

#[tokio::test]
async fn a_draft_that_is_gone_stays_gone() {
    let it = setup().await;
    let content = content(&it.company);
    let (issued, deleted, never) = (Uuid::now_v7(), Uuid::now_v7(), Uuid::now_v7());
    for draft in [issued, deleted] {
        save(&it, draft, None, &content).await.unwrap();
    }
    it.try_issue(issued).await.unwrap();
    delete(&it, deleted, 1).await.unwrap();
    // The answer got lost.
    delete(&it, deleted, 1).await.unwrap();

    for revision in [None, Some(1), Some(2)] {
        let result = save(&it, issued, revision, &content).await;
        assert!(matches!(result, Err(DraftError::Issued)), "{result:?}");
        let result = save(&it, deleted, revision, &content).await;
        assert!(matches!(result, Err(DraftError::Deleted)), "{result:?}");
    }
    let result = save(&it, never, Some(1), &content).await;
    assert!(matches!(
        result,
        Err(DraftError::Other(IssueError::NotFound))
    ));
    assert!(matches!(open(&it, issued).await, Err(DraftError::Issued)));
    assert!(matches!(open(&it, deleted).await, Err(DraftError::Deleted)));
    let nothing = open(&it, never).await;
    assert!(matches!(
        nothing,
        Err(DraftError::Other(IssueError::NotFound))
    ));
    assert!(matches!(
        delete(&it, issued, 1).await,
        Err(DraftError::Issued)
    ));
    let result = it.try_issue(deleted).await;
    assert!(matches!(result, Err(IssueError::DraftDeleted)));
    let request = it.company.request(never, "");
    let result = it.issuer.issue(request).await;
    assert!(matches!(result, Err(IssueError::NotFound)));
}

/// Someone creates the draft again in the moment between deleting it and committing.
#[tokio::test]
async fn a_draft_does_not_come_back_while_it_is_deleted() {
    let mut it = setup().await;
    let draft = Uuid::now_v7();
    let content = content(&it.company);
    save(&it, draft, None, &content).await.unwrap();
    let set = format!("{}; delete from drafts", it.company.begin());
    it.app.execute(AssertSqlSafe(set)).await.unwrap();
    let (issuer, company) = (Arc::clone(&it.issuer), it.company.id);
    let ana = it.company.ana.clone();
    let again = tokio::spawn(async move {
        let request = SaveDraft {
            company,
            session: &ana,
            draft,
            revision: None,
            content: &content,
        };
        issuer.save_draft(request).await
    });
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(!again.is_finished());
    it.app.execute("commit").await.unwrap();
    let result = again.await.unwrap();
    assert!(matches!(result, Err(DraftError::Deleted)), "{result:?}");
}

/// Whoever only writes drafts of invoices doesn't have to see the documents. The rules about sessions are
/// only for the account of the application, so another one needs the same ones.
#[tokio::test]
async fn an_account_that_reads_no_documents_writes_drafts() {
    let mut it = setup().await;
    let mut admin = it.server.connect(ADMIN).await;
    let grants = "create role writer login;
        grant select on series, customers, products, drafts, draft_lines, draft_payments,
            draft_withholdings to writer;
        grant insert, update, delete on drafts, draft_lines, draft_payments, draft_withholdings
            to writer;
        grant execute on function draft_fate, current_session to writer";
    admin.execute(grants).await.unwrap();
    for table in [
        "series",
        "customers",
        "products",
        "drafts",
        "draft_lines",
        "draft_payments",
        "draft_withholdings",
    ] {
        let rules = format!(
            "create policy writer_needs_a_session on {table} as restrictive to writer
                 using ((select session_code()) is not null);
             create policy writer_adds on {table} as restrictive for insert to writer
                 with check ((select may_write()));
             create policy writer_changes on {table} as restrictive for update to writer
                 using ((select may_write()));
             create policy writer_deletes on {table} as restrictive for delete to writer
                 using ((select may_write()))"
        );
        admin.execute(AssertSqlSafe(rules)).await.unwrap();
    }
    let pool = it.server.pool("writer").await;
    let writer = Issuer::new(pool, Keys::new(), it.signing.program(), producer())
        .await
        .unwrap();
    let content = content(&it.company);
    let session = it.company.chefe.clone();
    let request = |draft, revision| SaveDraft {
        company: it.company.id,
        session: &session,
        draft,
        revision,
        content: &content,
    };
    let (issued, deleted) = (Uuid::now_v7(), Uuid::now_v7());
    for draft in [issued, deleted] {
        writer.save_draft(request(draft, None)).await.unwrap();
        let again = writer.save_draft(request(draft, Some(1))).await.unwrap();
        assert_eq!(again.revision, 2);
    }
    it.try_issue(issued).await.unwrap();
    let gone = writer.delete_draft(it.company.id, &session, deleted, 2);
    gone.await.unwrap();
    for revision in [None, Some(2)] {
        let result = writer.save_draft(request(issued, revision)).await;
        assert!(matches!(result, Err(DraftError::Issued)), "{result:?}");
        let result = writer.save_draft(request(deleted, revision)).await;
        assert!(matches!(result, Err(DraftError::Deleted)), "{result:?}");
    }
    // Nobody chose the customer of this one, and deleting it looks at whether it was issued.
    let nobody = DraftContent {
        customer: CustomerChoice::Missing,
        ..content.clone()
    };
    let unfinished = Uuid::now_v7();
    let save = SaveDraft {
        content: &nobody,
        ..request(unfinished, None)
    };
    writer.save_draft(save).await.unwrap();
    let gone = writer.delete_draft(it.company.id, &session, unfinished, 1);
    gone.await.unwrap();
    let mut direct = it.server.connect("writer").await;
    let kept = Uuid::now_v7();
    writer.save_draft(request(kept, None)).await.unwrap();
    let reader = it.company.invite(&mut it.app, "conta", "reader").await;
    let set = format!("set open_fatura.company_id = '{}'", it.company.id);
    for sql in [
        "select from drafts",
        "select from customers",
        "update drafts set date = null",
        "delete from drafts",
    ] {
        // Without a session, and then with the one of someone who only reads.
        direct.execute(AssertSqlSafe(set.clone())).await.unwrap();
        let nobody = direct.execute(sql).await.unwrap_err();
        assert_eq!(message(nobody), "the session ended", "{sql}");
        if !sql.starts_with("select") {
            let result = it.company.run_as(&reader, &mut direct, sql).await;
            assert_eq!(
                message(result.unwrap_err()),
                "this person only reads",
                "{sql}"
            );
        }
    }
    let insert = format!(
        "insert into drafts (company_id, id, series_id) values ('{}', '{issued}', '{}')",
        it.company.id, it.company.series[0]
    );
    let error = it.company.run(&mut direct, &insert).await.unwrap_err();
    assert_eq!(message(error), "the draft was already issued");
    let read = it.company.run(&mut direct, "select from documents").await;
    assert_eq!(
        message(read.unwrap_err()),
        "permission denied for table documents"
    );
}

/// Whoever creates a draft chooses its identifier, so neither company can find out that the other has it.
#[tokio::test]
async fn two_companies_can_have_a_draft_with_the_same_identifier() {
    let mut it = setup().await;
    let other = Company::another(&it.server, 1).await;
    let draft = Uuid::now_v7();
    let ours = save(&it, draft, None, &content(&it.company)).await.unwrap();
    let missing = |result: Result<_, DraftError>| {
        matches!(result, Err(DraftError::Other(IssueError::NotFound)))
    };
    let opened = it.issuer.open_draft(other.id, &other.ana, draft).await;
    assert!(missing(opened.map(drop)));
    let theirs = DraftContent {
        lines: Vec::new(),
        ..content(&other)
    };
    let request = |revision| SaveDraft {
        company: other.id,
        session: &other.ana,
        draft,
        revision,
        content: &theirs,
    };
    assert!(missing(
        it.issuer.save_draft(request(Some(1))).await.map(drop)
    ));
    let created = it.issuer.save_draft(request(None)).await.unwrap();
    assert_eq!((created.revision, created.content), (1, theirs.clone()));
    let again = it.issuer.save_draft(request(Some(1))).await.unwrap();
    assert_eq!(again.revision, 2);
    assert_eq!(open(&it, draft).await.unwrap().saved, ours);
    // Not even when one of them is gone.
    it.try_issue(draft).await.unwrap();
    let result = open(&it, draft).await;
    assert!(matches!(result, Err(DraftError::Issued)), "{result:?}");
    let opened = it.issuer.open_draft(other.id, &other.ana, draft).await;
    assert_eq!(opened.unwrap().saved.revision, 2);
    let gone = it.issuer.delete_draft(other.id, &other.ana, draft, 2).await;
    gone.unwrap();
    let kept = "select count(*) from deleted_drafts";
    for company in [&it.company, &other] {
        assert_eq!(company.get::<i64>(&mut it.app, kept).await, 1);
    }
}

/// All at once, and not only the first one.
#[tokio::test]
async fn says_everything_that_cannot_be_saved() {
    let it = setup().await;
    let other = Company::another(&it.server, 1).await;
    let good = content(&it.company);
    let mut wrong = good.clone();
    wrong.date = text("0000-01-01");
    wrong.lines[0].quantity = text("NaN");
    wrong.lines[0].unit_price = text("1e3");
    wrong.lines[0].discount_percent = text("");
    wrong.lines[0].description = text("a\0b");
    wrong.lines[1].quantity = text("0.12345678901234567890123456789");
    wrong.lines[1].vat_percent = text("Infinity");
    wrong.lines[1].tax_point_date = text("2026-02-29");
    wrong.lines[1].corrects_line = Some(1);
    wrong.lines[1].units_returned = Some(true);
    wrong.lines[1].corrects_vat = true;
    let draft = Uuid::now_v7();
    let mut found = problems(save(&it, draft, None, &wrong).await);
    found.sort_unstable_by_key(|(_, line, field)| (*line, *field));
    assert_eq!(
        found,
        [
            ("invalid", 0, "date"),
            ("invalid_characters", 1, "description"),
            ("invalid", 1, "discount_percent"),
            ("invalid", 1, "quantity"),
            ("invalid", 1, "unit_price"),
            ("only_in_notes", 2, "corrects_line"),
            ("only_in_notes", 2, "corrects_vat"),
            ("too_precise", 2, "quantity"),
            ("invalid", 2, "tax_point_date"),
            ("only_in_notes", 2, "units_returned"),
            ("invalid", 2, "vat_percent"),
        ]
    );

    // What belongs to another company doesn't exist here.
    let mut theirs = good.clone();
    theirs.series_id = other.series[0];
    theirs.customer = CustomerChoice::Record(other.customer);
    theirs.lines[1].product_id = Some(other.product);
    let missing = [
        ("not_found", 0, "series_id"),
        ("not_found", 0, "customer"),
        ("not_found", 2, "product_id"),
    ];
    assert_eq!(problems(save(&it, draft, None, &theirs).await), missing);
    let mut long = good.clone();
    long.lines = vec![LineContent::default(); 2001];
    let too_many = [("too_many_lines", 0, "lines")];
    assert_eq!(problems(save(&it, draft, None, &long).await), too_many);

    long.lines.pop();
    let longest = Uuid::now_v7();
    assert!(save(&it, longest, None, &long).await.is_ok());

    // Not even the table has numbers for these, and nobody goes through all of them.
    long.lines = vec![LineContent::default(); 70_000];
    assert_eq!(problems(save(&it, draft, None, &long).await), too_many);

    // None of that was saved, and the draft stays as it was.
    let saved = save(&it, draft, None, &good).await.unwrap();
    assert_eq!(problems(save(&it, draft, Some(1), &wrong).await).len(), 11);
    assert_eq!(problems(save(&it, draft, Some(1), &theirs).await), missing);
    assert_eq!(open(&it, draft).await.unwrap().saved, saved);
    // Things that can't be issued but that someone may still be writing.
    let mut incomplete = good;
    incomplete.date = text("0001-01-01");
    incomplete.lines[0].quantity = text("-1");
    incomplete.lines[0].vat_category = text("N");
    incomplete.lines[0].description = text("");
    let saved = save(&it, draft, Some(1), &incomplete).await.unwrap();
    assert_eq!(saved.content.date, incomplete.date);
}

#[tokio::test]
async fn saves_the_draft_of_a_note() {
    let mut it = setup().await;
    let invoice = it.issue().await;
    let series = it.company.add_series(&mut it.app, "NC", "N").await;
    let line = LineContent {
        quantity: text("1"),
        unit_price: text("10"),
        corrects_line: Some(1),
        units_returned: Some(true),
        ..LineContent::default()
    };
    let note = DraftContent {
        series_id: series,
        date: None,
        customer: CustomerChoice::Missing,
        paid: Paid::default(),
        corrects: Some(CorrectionContent {
            invoice_id: invoice.id,
            reason: text("Devolução"),
            price_without_vat: false,
        }),
        lines: vec![line.clone()],
    };
    let draft = Uuid::now_v7();
    let saved = save(&it, draft, None, &note).await.unwrap();
    let again = save(&it, draft, None, &note).await.unwrap();
    assert_eq!(saved, again);
    // Whoever reads a draft can save it as it is.
    let saved = save(&it, draft, Some(1), &saved.content).await.unwrap();
    assert_eq!((saved.revision, &saved.content), (2, &again.content));
    let shown = open(&it, draft).await.unwrap().shown;
    assert!(!shown.customer_missing);
    assert_eq!(shown.customer.unwrap().id, it.company.customer);

    // Nobody writes what comes from the invoice, or what is worked out.
    let mut own = note.clone();
    own.customer = CustomerChoice::FinalConsumer;
    own.lines[0] = LineContent {
        product_id: Some(it.company.product),
        tax_region: text("PT-MA"),
        vat_category: text("NOR"),
        vat_percent: text("23"),
        exemption_code: text("M07"),
        proposed: Some(proposed(None)),
        ..line.clone()
    };
    own.lines.push(LineContent {
        corrects_vat: true,
        corrects_line: None,
        discount_percent: text("1"),
        ..line.clone()
    });
    own.lines.push(LineContent {
        corrects_line: Some(40000),
        ..line
    });
    let from_invoice = "comes_from_invoice";
    assert_eq!(
        problems(save(&it, draft, Some(2), &own).await),
        [
            (from_invoice, 0, "customer"),
            (from_invoice, 1, "proposed"),
            (from_invoice, 1, "product_id"),
            (from_invoice, 1, "tax_region"),
            (from_invoice, 1, "vat_category"),
            (from_invoice, 1, "vat_percent"),
            (from_invoice, 1, "exemption_code"),
            ("required", 2, "corrects_line"),
            (from_invoice, 2, "quantity"),
            (from_invoice, 2, "unit_price"),
            (from_invoice, 2, "units_returned"),
            (from_invoice, 2, "discount_percent"),
            ("not_found", 3, "corrects_line"),
        ]
    );
    let mut nowhere = note.clone();
    nowhere.corrects.as_mut().unwrap().invoice_id = draft;
    let missing = [("not_found", 0, "corrects.invoice_id")];
    assert_eq!(problems(save(&it, draft, Some(2), &nowhere).await), missing);

    // A correction of the VAT.
    let mut vat = note.clone();
    vat.lines = vec![LineContent {
        corrects_line: Some(1),
        corrects_vat: true,
        vat_category: text("RED"),
        vat_percent: text("6"),
        ..LineContent::default()
    }];
    save(&it, draft, Some(2), &vat).await.unwrap();
    let shown = open(&it, draft).await.unwrap().shown;
    assert!(shown.lines[0].vat_correction.is_some());

    // The invoice was changed, so nobody can go on correcting it, but what they write isn't lost.
    it.tamper("update documents set customer_name = 'Outro'")
        .await;
    let opened = open(&it, draft).await;
    assert!(matches!(
        opened,
        Err(DraftError::Other(IssueError::Stopped))
    ));
    assert!(it.is_stopped().await);
    assert_eq!(save(&it, draft, Some(3), &note).await.unwrap().revision, 4);
}

/// The end of a page comes between them, and then the identifier decides.
#[tokio::test]
async fn drafts_of_the_same_moment_are_all_listed() {
    let it = setup().await;
    let (id, content) = (it.company.id, content(&it.company));
    for number in [2, 3, 1] {
        let draft = Uuid::from_u128(number);
        save(&it, draft, None, &content).await.unwrap();
        let same = "update drafts set created_at = to_timestamp(1772000000)";
        it.tamper(&format!("{same} where id = '{draft}'")).await;
    }
    let (mut found, mut after) = (Vec::new(), None::<String>);
    for _ in 0..4 {
        let page = it
            .issuer
            .list_drafts(id, &it.company.ana, after.as_deref(), 1)
            .await;
        let page = page.unwrap();
        found.extend(page.items.iter().map(|it| it.id.as_u128()));
        after = page.next;
        if after.is_none() {
            break;
        }
    }
    assert_eq!(found, [3, 2, 1]);
}

#[tokio::test]
async fn lists_drafts_from_the_newest() {
    let it = setup().await;
    let id = it.company.id;
    let content = content(&it.company);
    let mut drafts = Vec::new();
    // The identifiers don't say the order, because whoever creates a draft chooses them.
    for number in [5, 1, 4, 2, 3] {
        let draft = Uuid::from_u128(number);
        save(&it, draft, None, &content).await.unwrap();
        drafts.insert(0, draft);
    }
    let first = it
        .issuer
        .list_drafts(id, &it.company.ana, None, 2)
        .await
        .unwrap();
    let ids: Vec<_> = first.items.iter().map(|it| it.id).collect();
    assert_eq!(ids, drafts[..2]);
    assert_eq!(
        first.items[0].customer_name.as_deref(),
        Some("Cliente de Exemplo")
    );
    assert_eq!((first.items[0].lines, first.items[0].revision), (2, 1));
    assert_eq!(first.items[0].created_by, person("ana"));

    // Someone deletes the last one of the page, changes one from the next and creates another.
    delete(&it, drafts[1], 1).await.unwrap();
    let mut changed = content.clone();
    changed.customer = CustomerChoice::Missing;
    save(&it, drafts[2], Some(1), &changed).await.unwrap();
    save(&it, Uuid::from_u128(6), None, &content).await.unwrap();
    let after = first.next.as_deref();
    let rest = it
        .issuer
        .list_drafts(id, &it.company.ana, after, 3)
        .await
        .unwrap();
    let ids: Vec<_> = rest.items.iter().map(|it| it.id).collect();
    assert_eq!(ids, drafts[2..]);
    assert_eq!(rest.next, None);
    assert!(rest.items[0].customer_missing && rest.items[0].customer_name.is_none());

    let one = it
        .issuer
        .list_drafts(id, &it.company.ana, None, 0)
        .await
        .unwrap();
    assert_eq!(one.items.len(), 1);
    for cursor in ["", "5", "x-y", "-1-00000000000000000000000000000001", "'"] {
        let result = it
            .issuer
            .list_drafts(id, &it.company.ana, Some(cursor), 2)
            .await;
        assert!(matches!(result, Err(IssueError::InvalidCursor)), "{cursor}");
    }
    let far = format!("{}-{}", i64::MAX, Uuid::from_u128(1).simple());
    let result = it
        .issuer
        .list_drafts(id, &it.company.ana, Some(&far), 2)
        .await;
    assert!(matches!(result, Err(IssueError::InvalidCursor)));

    let other = Company::another(&it.server, 1).await;
    let theirs = it.issuer.list_drafts(other.id, &other.ana, None, 200).await;
    assert!(theirs.unwrap().items.is_empty());
    // The most rows in a page, whatever is asked.
    let many = format!(
        "insert into drafts (company_id, series_id)
             select '{id}', '{}' from generate_series(1, 300)",
        it.company.series[0]
    );
    let mut app = it.server.connect(APP).await;
    it.company.run(&mut app, &many).await.unwrap();
    let page = it
        .issuer
        .list_drafts(id, &it.company.ana, None, u16::MAX)
        .await;
    assert_eq!(page.unwrap().items.len(), 200);
}

/// What programs send. A name with a mistake can't get lost, and a number of JSON may not be exact.
#[test]
fn drafts_in_json_are_strict() {
    let series = Uuid::from_u128(1);
    let read = |json| serde_json::from_value::<DraftContent>(json);
    let empty = read(json!({ "series_id": series })).unwrap();
    assert_eq!(empty.customer, CustomerChoice::Missing);
    assert!(empty.lines.is_empty());
    let full = json!({
        "series_id": series,
        "customer": { "record": series },
        "lines": [{ "quantity": "1.50" }]
    });
    let full = read(full).unwrap();
    assert_eq!(full.customer, CustomerChoice::Record(series));
    assert_eq!(full.lines[0].quantity, text("1.50"));
    let consumer = json!({ "series_id": series, "customer": "final_consumer" });
    let consumer = read(consumer).unwrap();
    assert_eq!(consumer.customer, CustomerChoice::FinalConsumer);
    for wrong in [
        json!({ "series_id": series, "custumer": "final_consumer" }),
        json!({ "series_id": series, "customer": null }),
        json!({ "series_id": series, "lines": [{ "quantity": 1.5 }] }),
        json!({ "series_id": series, "lines": [{ "quantidade": "1" }] }),
        json!({ "series_id": series, "lines": [{ "proposed": { "price": true } }] }),
        json!({ "series_id": series, "corrects": { "invoice_id": series, "why": "" } }),
    ] {
        assert!(read(wrong.clone()).is_err(), "{wrong}");
    }
}
