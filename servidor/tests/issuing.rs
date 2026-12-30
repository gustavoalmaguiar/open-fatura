// SPDX-License-Identifier: AGPL-3.0-or-later
//! Issuing documents, with real signatures from the signing program.
#![allow(clippy::unwrap_used)]

mod common;

use common::{
    ADMIN, APP, CHECKS, Company, IssueAsSeen, OWNER, Server, Setup, Signing, TELL_WHAT_IT_READ,
    assert_intact, hash_of, message, producer, real_producer, saving, setup,
};
use open_fatura_motor::NumberingError;
use open_fatura_servidor::{
    Access, CancelReceiptRequest, Checker, Document, DocumentWarning as Warning, Draft,
    ExportRequest, IssueError, IssueRequest, Issuer, Keys, Period, ProblemCode, Producer,
    ReceiptContent, ReceiptContentLine, ReceiptContentPayment, ReceiptRequest, Session,
    SessionLimits, SignerError, WrongKey,
};
use open_fatura_servidor_protocol::signing::SignRequest;
use sqlx::{AssertSqlSafe, Executor};
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;
use tokio::task::JoinSet;
use tokio::time::{sleep, timeout};
use uuid::Uuid;

#[tokio::test]
async fn issues_documents_with_everything_they_need() {
    let mut it = setup().await;
    let first = it.issue().await;
    assert_eq!(first.number, 1);
    assert_eq!(first.document_number, "FT A/1");
    assert_eq!(first.atcud, "AAAAAAAA-1");
    assert_eq!(first.date, first.system_entry_date[..10]);
    assert_eq!(first.user_code, "ana");
    let totals = [&first.net, &first.vat, &first.gross];
    assert_eq!(totals, ["105.015", "24.15345", "129.17"]);
    assert_eq!(first.taxes.len(), 1);
    assert_eq!(first.taxes[0].base, "105.015");
    assert!(first.customer_nif == "599999993");
    assert_eq!(first.customer_name, "Cliente de Exemplo");
    // Despacho n.º 8632/2014, 1.5: not the company.
    assert_eq!(first.issuer_name, "Produtor de Exemplo");
    let lines: Vec<_> = first
        .lines
        .iter()
        .map(|line| {
            (
                line.line_number,
                line.description.as_str(),
                line.quantity.as_str(),
            )
        })
        .collect();
    assert_eq!(lines, [(1, "Consultoria", "1.50"), (2, "Reuniões", "2")]);
    assert!(
        first
            .lines
            .iter()
            .all(|line| line.tax_point_date == first.date)
    );

    let second = it.issue().await;
    assert_eq!(second.document_number, "FT A/2");
    let other_series = it.issue_in(1).await;
    assert_eq!(other_series.document_number, "FT B/1");

    let left = "select count(*) from drafts";
    assert_eq!(it.company.get::<i64>(&mut it.app, left).await, 0);
    assert_intact(&it.server, &it.signing, 3).await;
}

#[tokio::test]
async fn invoices_a_final_consumer() {
    let mut it = setup().await;
    let draft = it.company.draft(&mut it.app).await;
    let change = "update drafts set customer_id = null, final_consumer = true";
    it.company.run(&mut it.app, change).await.unwrap();
    let document = it.try_issue(draft).await.unwrap();
    assert_eq!(document.customer_name, "Consumidor final");
    assert!(document.customer_nif == "999999990");
    assert_eq!(document.customer_country, "Desconhecido");
}

/// A forgotten customer isn't a final consumer, and an issued invoice can't get one.
#[tokio::test]
async fn never_issues_without_a_choice_of_customer() {
    let mut it = setup().await;
    let first = it.issue().await;
    let draft = it.company.draft(&mut it.app).await;
    let forget = "update drafts set customer_id = null";
    it.company.run(&mut it.app, forget).await.unwrap();
    let result = it.try_issue(draft).await;
    assert!(matches!(result, Err(IssueError::CustomerMissing)));
    let document = Document {
        id: draft,
        number: 2,
        document_number: "FT A/2".into(),
        atcud: "AAAAAAAA-2".into(),
        customer_id: None,
        ..first
    };
    let error = it.save(&document, 0).await.unwrap_err();
    assert_eq!(error, "nobody chose the customer");

    // Whoever saw it without a customer didn't see this one.
    let shown = it.issuer.draft(it.company.id, &it.company.ana, draft);
    let shown = shown.await.unwrap();
    assert!(shown.customer_missing && shown.customer.is_none());
    let seen = shown.fingerprint();
    let choose = "update drafts set final_consumer = true";
    it.company.run(&mut it.app, choose).await.unwrap();
    let request = it.company.request(draft, &seen);
    let result = it.issuer.issue(request).await;
    assert!(matches!(result, Err(IssueError::DraftChanged)));
    assert_eq!(it.try_issue(draft).await.unwrap().number, 2);
}

/// Despacho n.º 8632/2014, 2.2.14 and 3.2.6.
#[tokio::test]
async fn exempt_lines_keep_the_reason_as_it_was_printed() {
    let mut it = setup().await;
    let draft = it.company.draft(&mut it.app).await;
    let change = "update draft_lines set vat_category = 'ISE', vat_percent = 0,
        exemption_code = 'M07'";
    it.company.run(&mut it.app, change).await.unwrap();
    let document = it.try_issue(draft).await.unwrap();
    let mention = document.lines[0].exemption_mention.as_deref();
    assert_eq!(mention, Some("Isento artigo 9.º do CIVA"));
    assert_eq!(document.vat, "0.00");
    assert!(it.try_issue(draft).await.unwrap() == document);
}

#[tokio::test]
async fn the_same_draft_gives_the_same_document() {
    let mut it = setup().await;
    let draft = it.company.draft(&mut it.app).await;
    let first = it.try_issue(draft).await.unwrap();
    // It comes from the database this time, so this also checks that nothing is lost there.
    let again = it.try_issue(draft).await.unwrap();
    assert!(first == again);

    // Many at the same time, as when someone clicks twice.
    let draft = it.company.draft(&mut it.app).await;
    let mut clicks = JoinSet::new();
    for _ in 0..8 {
        let (issuer, company) = (Arc::clone(&it.issuer), it.company.clone());
        clicks.spawn(async move { company.issue(&issuer, draft).await });
    }
    let documents = clicks.join_all().await;
    assert!(
        documents
            .iter()
            .all(|document| document.as_ref().unwrap().number == 2)
    );
    assert_intact(&it.server, &it.signing, 2).await;
}

/// Several companies and series at the same time, and some drafts that fail half way.
#[tokio::test]
async fn numbers_have_no_gaps_when_many_issue_at_once() {
    let mut it = setup().await;
    let other = Company::another(&it.server, 1).await;
    let mut work = Vec::new();
    for number in 0..120 {
        let (company, series) = match number % 6 {
            0 => (&other, 0),
            1 => (&it.company, 1),
            // Most of them in the same series.
            _ => (&it.company, 0),
        };
        let draft = company.draft_in(&mut it.app, series).await;
        let fails = number % 10 == 9;
        if fails {
            // SAF-T needs a description. It's only checked with the series already locked.
            let change =
                format!("update draft_lines set description = '' where draft_id = '{draft}'");
            company.run(&mut it.app, &change).await.unwrap();
        }
        work.push((company.clone(), draft, fails));
    }
    let mut tasks = JoinSet::new();
    for part in work.chunks(work.len().div_ceil(16)) {
        let (issuer, part) = (Arc::clone(&it.issuer), part.to_vec());
        tasks.spawn(async move {
            for (company, draft, fails) in part {
                match company.issue(&issuer, draft).await {
                    Ok(_) => assert!(!fails),
                    Err(IssueError::Invalid(_)) => assert!(fails),
                    Err(error) => panic!("{error}"),
                }
            }
        });
    }
    tasks.join_all().await;
    assert_intact(&it.server, &it.signing, 108).await;
}

/// The time is the one after waiting for the series, not the one in which it started waiting.
#[tokio::test]
async fn the_time_is_the_one_after_waiting() {
    let mut it = setup().await;
    let draft = it.company.draft(&mut it.app).await;
    let mut other = it.server.connect(OWNER).await;
    let lock = format!(
        "begin; set local open_fatura.company_id = '{}'; select from series for update",
        it.company.id
    );
    other.execute(AssertSqlSafe(lock)).await.unwrap();
    let waiting = tokio::spawn({
        let (issuer, company) = (Arc::clone(&it.issuer), it.company.clone());
        async move { company.issue(&issuer, draft).await }
    });
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let now = "select extract(epoch from date_trunc('second', clock_timestamp()))::bigint";
    let before = it.company.get::<i64>(&mut it.app, now).await;
    other.execute("rollback").await.unwrap();
    let document = waiting.await.unwrap().unwrap();
    assert!(document.saved_at >= before);
}

#[tokio::test]
async fn a_date_in_the_future_needs_confirmation() {
    let mut it = setup().await;
    let draft = it.company.draft(&mut it.app).await;
    let change = "update drafts set date = '2999-01-01'";
    it.company.run(&mut it.app, change).await.unwrap();
    let asked = it.try_issue(draft).await;
    let Err(IssueError::NeedsConfirmation { warnings, .. }) = asked else {
        panic!("{:?}", asked.err());
    };
    assert_eq!(warnings, [Warning::FutureDate]);
    let document = it.try_issue_confirming(draft, &warnings).await.unwrap();
    assert_eq!(document.document_number, "FT A/1");
    assert_eq!(document.date, "2999-01-01");
    let log = "select user_code || ' ' || action from audit_log where action like 'confirmed%'";
    assert_eq!(
        it.company.get::<String>(&mut it.app, log).await,
        "ana confirmed a date in the future"
    );
    // Despacho n.º 8632/2014, 3.4.2: from now on, the series can't go back.
    let draft = it.company.draft(&mut it.app).await;
    let result = it.try_issue(draft).await;
    assert!(matches!(
        result,
        Err(IssueError::Numbering(NumberingError::DateBeforeLast))
    ));
}

/// Despacho n.º 8632/2014, 3.4.3: it counts for every series.
#[tokio::test]
async fn a_clock_that_is_behind_needs_confirmation() {
    let mut it = setup().await;
    it.issue_in(1).await;
    it.tamper("update series set last_saved_at = now() + interval '1 hour' where code = 'B'")
        .await;
    let draft = it.company.draft(&mut it.app).await;
    let asked = it.try_issue(draft).await;
    assert!(matches!(
        asked,
        Err(IssueError::NeedsConfirmation { warnings, .. }) if warnings == [Warning::ClockBehind]
    ));
    // Confirming something else isn't enough.
    let other = it.try_issue_confirming(draft, &[Warning::FutureDate]).await;
    assert!(matches!(other, Err(IssueError::NeedsConfirmation { .. })));
    let confirmed = it
        .try_issue_confirming(draft, &[Warning::ClockBehind])
        .await;
    assert_eq!(confirmed.unwrap().document_number, "FT A/1");
}

/// The local time goes back in October, and between Lisbon and the Azores, with nothing wrong.
#[tokio::test]
async fn the_order_is_checked_in_utc() {
    let mut it = setup().await;
    let lisbon = it.issue().await;
    let change = "update companies set time_zone = 'Atlantic/Azores'";
    it.as_owner(change).await;
    let draft = it.company.draft(&mut it.app).await;
    // In the first hour of the day in Lisbon, the Azores are still in the day before.
    let azores = match it.try_issue(draft).await {
        Err(IssueError::Numbering(NumberingError::DateBeforeLast)) => return,
        result => result.unwrap(),
    };
    assert!(azores.system_entry_date < lisbon.system_entry_date);
    assert!(azores.saved_at >= lisbon.saved_at);
}

#[tokio::test]
async fn refuses_what_cannot_be_issued() {
    let mut it = setup().await;
    let other = Company::another(&it.server, 1).await;
    let theirs = other.draft(&mut it.app).await;
    assert!(matches!(
        it.try_issue(theirs).await,
        Err(IssueError::NotFound)
    ));
    let no_draft = it.try_issue(Uuid::now_v7()).await;
    assert!(matches!(no_draft, Err(IssueError::NotFound)));

    let draft = it.company.draft(&mut it.app).await;
    let stranger = Company {
        ana: other.ana.clone(),
        ..it.company.clone()
    };
    let result = stranger.issue(&it.issuer, draft).await;
    assert!(matches!(result, Err(IssueError::UnknownUser)));

    for (change, undo) in [
        (
            "update draft_lines set vat_percent = 0",
            "update draft_lines set vat_percent = 23",
        ),
        (
            "update draft_lines set quantity = -1",
            "update draft_lines set quantity = 1",
        ),
        (
            "update draft_lines set quantity = 0.12345678901234567890123456789",
            "update draft_lines set quantity = 1",
        ),
        (
            "update draft_lines set quantity = null",
            "update draft_lines set quantity = 1",
        ),
        (
            "update draft_lines set unit_price = null",
            "update draft_lines set unit_price = 1",
        ),
        (
            "update draft_lines set vat_percent = null",
            "update draft_lines set vat_percent = 23",
        ),
        (
            "update draft_lines set vat_category = null",
            "update draft_lines set vat_category = 'NOR'",
        ),
        (
            "update draft_lines set product_id = null",
            "update draft_lines set product_id = (select id from products)",
        ),
        (
            "update draft_lines set tax_region = 'XX'",
            "update draft_lines set tax_region = 'PT'",
        ),
        (
            "update customers set city = ''",
            "update customers set city = 'Porto'",
        ),
        (
            "update customers set country = 'Portugal'",
            "update customers set country = 'PT'",
        ),
        (
            "update products set unit = ''",
            "update products set unit = 'h'",
        ),
        // Someone typed a zero too many. No SAF-T file could have it.
        (
            "update draft_lines set tax_point_date = '2026-03-10';
             update drafts set date = '0202-03-10'",
            "update draft_lines set tax_point_date = null; update drafts set date = null",
        ),
        (
            "update draft_lines set tax_point_date = '0202-03-10'",
            "update draft_lines set tax_point_date = null",
        ),
        // M26 was only valid in 2023 and at the start of 2024.
        (
            "update draft_lines set vat_category = 'ISE', vat_percent = 0, exemption_code = 'M26'",
            "update draft_lines set vat_category = 'NOR', vat_percent = 23, exemption_code = null",
        ),
    ] {
        it.company.run(&mut it.app, change).await.unwrap();
        let result = it.try_issue(draft).await;
        assert!(matches!(result, Err(IssueError::Invalid(_))), "{change}");
        it.company.run(&mut it.app, undo).await.unwrap();
    }
    // None of them used a number.
    assert_eq!(it.try_issue(draft).await.unwrap().number, 1);

    let empty = it.company.draft(&mut it.app).await;
    let delete = "delete from draft_lines";
    it.company.run(&mut it.app, delete).await.unwrap();
    assert!(matches!(
        it.try_issue(empty).await,
        Err(IssueError::Invalid(_))
    ));

    let draft = it.company.draft(&mut it.app).await;
    let leave = "update memberships set removed_at = now()";
    it.as_owner(leave).await;
    assert!(matches!(
        it.try_issue(draft).await,
        Err(IssueError::UnknownUser)
    ));
    let back = "update memberships set removed_at = null";
    it.as_owner(back).await;
    let close = "update series set closed_at = now() where code = 'A'";
    it.company.run(&mut it.app, close).await.unwrap();
    assert!(matches!(
        it.try_issue(draft).await,
        Err(IssueError::SeriesClosed)
    ));
    assert_intact(&it.server, &it.signing, 1).await;
}

/// One tab shows 100, another one changes it to 200, and the first one asks to issue. The same
/// goes for everything that would go from other tables to the document.
#[tokio::test]
async fn never_issues_something_else_than_what_was_seen() {
    let mut it = setup().await;
    let draft = it.company.draft(&mut it.app).await;
    let other = it.company.draft(&mut it.app).await;
    let move_line = format!(
        "update draft_lines set draft_id = '{other}', line_number = 9 where line_number = 3 and draft_id = '{draft}'"
    );
    let Company { id, ana, .. } = it.company.clone();
    for change in [
        "update draft_lines set unit_price = 200 where line_number = 1",
        "update drafts set date = '2999-01-01'",
        "update drafts set date = null, customer_id = null",
        "update drafts set customer_id = (select id from customers)",
        "update customers set name = 'Outro Nome'",
        "update customers set nif = '599900075'",
        "update customers set address = 'Rua Nova'",
        "update customers set city = 'Faro'",
        "update customers set postal_code = '8000-001'",
        "update customers set country = 'ES'",
        "update customers set code = 'C9'",
        "update products set unit = 'dia'",
        "update drafts set series_id = (select id from series where code = 'B')",
        &move_line,
    ] {
        let seen = it
            .issuer
            .draft(id, &ana, draft)
            .await
            .unwrap()
            .fingerprint();
        it.company.run(&mut it.app, change).await.unwrap();
        let result = it.issuer.issue(it.company.request(draft, &seen)).await;
        assert!(matches!(result, Err(IssueError::DraftChanged)), "{change}");
    }
    let seen = it
        .issuer
        .draft(id, &ana, draft)
        .await
        .unwrap()
        .fingerprint();
    let request = it.company.request(draft, &seen);
    let document = it.issuer.issue(request).await.unwrap().document;
    assert_eq!(document.lines.len(), 1);
    assert_eq!(document.lines[0].unit_price, "200");
    // It's already issued, so whoever asks again gets the document, whatever they had seen.
    let request = it.company.request(draft, "something else");
    assert!(it.issuer.issue(request).await.unwrap().document == document);
}

/// Someone reviews an invoice without a date at 23:59, and issues it at 00:01.
#[tokio::test]
async fn never_issues_with_another_day_than_the_one_that_was_seen() {
    let mut it = setup().await;
    let (id, ana) = (it.company.id, it.company.ana.clone());
    let draft = it.company.draft(&mut it.app).await;
    let today = it.issuer.draft(id, &ana, draft).await.unwrap();
    let date = "select to_char(now() at time zone 'Europe/Lisbon', 'YYYY-MM-DD')";
    let date = it.company.get::<String>(&mut it.app, date).await;
    assert_eq!(today.today, Some(date.clone()));
    let yesterday = Draft {
        today: Some("2000-01-01".into()),
        ..today
    };
    let seen = yesterday.fingerprint();
    let result = it.issuer.issue(it.company.request(draft, &seen)).await;
    assert!(matches!(result, Err(IssueError::DraftChanged)));

    // The day changes while it waits for the series.
    let mut owner = it.server.connect(OWNER).await;
    let tomorrow = "do $$ begin execute replace(
            pg_get_functiondef('lock_series'::regproc),
            'clock_timestamp()', 'clock_timestamp() + interval ''1 day'''
        ); end $$";
    let back = "select pg_get_functiondef('lock_series'::regproc)";
    let back = it.company.get::<String>(&mut owner, back).await;
    owner.execute(tomorrow).await.unwrap();
    let result = it.try_issue(draft).await;
    assert!(
        matches!(result, Err(IssueError::DraftChanged)),
        "{result:?}"
    );
    owner.execute(AssertSqlSafe(back)).await.unwrap();

    // With a date, the day in which it was seen doesn't matter.
    let choose = format!("update drafts set date = '{date}'");
    it.company.run(&mut it.app, &choose).await.unwrap();
    let dated = it.issuer.draft(id, &ana, draft).await.unwrap();
    assert_eq!(dated.today, None);
    assert_eq!(it.try_issue(draft).await.unwrap().date, date);
}

/// The tables only ask for a session when there is something to show, and here there is nothing. It can't
/// look like the draft had gone away.
#[tokio::test]
async fn an_empty_company_also_needs_a_session() {
    let it = setup().await;
    let empty = Company::another(&it.server, 0).await;
    let nobody = Session::parse(&"0".repeat(64)).unwrap();
    for (session, signed_out) in [(&nobody, true), (&it.company.chefe, false)] {
        let company = Company {
            ana: session.clone(),
            chefe: session.clone(),
            ..empty.clone()
        };
        let nothing = Uuid::now_v7();
        let export = ExportRequest {
            company: empty.id,
            session,
            period: Period::Year(2026),
            path: &it.server.folder().join("saft.xml"),
        };
        for (what, result) in [
            (
                "issue",
                it.issuer
                    .issue(company.request(nothing, ""))
                    .await
                    .map(drop),
            ),
            (
                "draft",
                it.issuer.draft(empty.id, session, nothing).await.map(drop),
            ),
            (
                "cancel",
                company.cancel(&it.issuer, nothing, "x").await.map(drop),
            ),
            ("export", it.issuer.export_saft(export).await.map(drop)),
        ] {
            let right = match result {
                Err(IssueError::SignedOut) => signed_out,
                Err(IssueError::UnknownUser) => !signed_out,
                _ => false,
            };
            assert!(right, "{what}: {result:?}");
        }
    }
    // Whoever works there only finds nothing.
    let result = empty.issue(&it.issuer, Uuid::now_v7()).await;
    assert!(matches!(result, Err(IssueError::NotFound)));
}

/// An issued document has the customer's data, so it isn't for everyone who knows its identifier.
#[tokio::test]
async fn only_users_of_the_company_get_its_documents() {
    let mut it = setup().await;
    let draft = it.company.draft(&mut it.app).await;
    let other = Company::another(&it.server, 1).await;
    it.try_issue(draft).await.unwrap();
    let stranger = Company {
        ana: other.ana.clone(),
        ..it.company.clone()
    };
    let result = it.issuer.issue(stranger.request(draft, "")).await;
    assert!(matches!(result, Err(IssueError::UnknownUser)));
    let leave = "update memberships set removed_at = now()";
    it.as_owner(leave).await;
    let result = it.issuer.issue(it.company.request(draft, "")).await;
    assert!(matches!(result, Err(IssueError::UnknownUser)));
}

/// SAF-T takes a `*` in the NIF, and the QR code doesn't. The database refuses it too, so this
/// goes around that check.
#[tokio::test]
async fn never_issues_what_would_have_no_qr_code() {
    let mut it = setup().await;
    let mut owner = it.server.connect(OWNER).await;
    let without = "alter table customers drop constraint customers_nif_check";
    owner.execute(without).await.unwrap();
    let draft = it.company.draft(&mut it.app).await;
    let change = "update customers set nif = '59*9999993'";
    it.company.run(&mut it.app, change).await.unwrap();
    assert!(matches!(it.try_issue(draft).await, Err(IssueError::Qr(_))));
    let change = "update customers set nif = '599999993'";
    it.company.run(&mut it.app, change).await.unwrap();
    assert_eq!(it.try_issue(draft).await.unwrap().number, 1);
}

#[tokio::test]
async fn only_issues_invoices_and_notes_for_now() {
    let mut it = setup().await;
    let notes = "insert into series (company_id, kind, code, validation_code)
        select id, 'FS', 'N', 'AAAANNNN' from companies";
    it.company.run(&mut it.app, notes).await.unwrap();
    let draft = it.company.draft(&mut it.app).await;
    let change = "update drafts set series_id = (select id from series where kind = 'FS')";
    it.company.run(&mut it.app, change).await.unwrap();
    let result = it.try_issue(draft).await;
    assert!(matches!(result, Err(IssueError::UnsupportedType(kind)) if kind == "FS"));
}

/// Despacho n.º 8632/2014, 2.2.15 and 3.3.3 to 3.3.5.
#[tokio::test]
async fn documents_keep_their_copies() {
    let mut it = setup().await;
    let draft = it.company.draft(&mut it.app).await;
    let before = it.try_issue(draft).await.unwrap();
    let mut app = it.server.connect(APP).await;
    for change in [
        "update customers set address = 'Rua Nova', name = 'Outro Nome'",
        "update products set unit = 'dia'",
    ] {
        it.company.run(&mut app, change).await.unwrap();
    }
    assert!(it.try_issue(draft).await.unwrap() == before);
    for change in [
        "update customers set nif = null",
        "update products set description = 'Outra'",
        "delete from customers",
        "delete from products",
    ] {
        assert!(it.company.run(&mut app, change).await.is_err(), "{change}");
    }
}

/// Everything a document has, not only what its signature covers.
#[tokio::test]
async fn a_changed_document_stops_the_company() {
    let mut it = setup().await;
    let other = it.company.clone();
    for change in [
        "update documents set net = 5.02, gross = 29.17",
        "update documents set date = date - 1",
        "update documents set customer_name = 'Outro'",
        "update documents set key_version = 2",
        "update documents set saved_at = 'infinity'",
        "update documents set taxes = '[]'",
        // These don't even have the shape of a document any more.
        "update documents set taxes = '[{}]'",
        "with lines as (delete from document_lines) update documents set net = net",
        // One signature in 64 already starts with each letter.
        "update documents set signature = case left(signature, 1) when 'b' then 'c' else 'b' end
             || substr(signature, 2)",
        "update document_lines set quantity = 1.51 where line_number = 1",
        "delete from document_lines where line_number = 2",
        "with lines as (delete from document_lines) delete from documents",
        "update series set last_number = 2 where code = 'A'",
        "update series set last_number = 0, last_saved_at = null where code = 'A'",
    ] {
        it.company = Company::another(&it.server, 2).await;
        it.issue().await;
        it.tamper(change).await;
        let draft = it.company.draft(&mut it.app).await;
        let result = it.try_issue(draft).await;
        assert!(matches!(result, Err(IssueError::Stopped)), "{change}");
        // The other series too, but not the other companies.
        assert!(it.is_stopped().await, "{change}");
        let theirs = other.draft(&mut it.app).await;
        let result = other.issue(&it.issuer, theirs).await;
        assert!(result.is_ok(), "{change}");
    }
}

/// Issuing only looks at the last document, so the others need the check of the whole company.
#[tokio::test]
async fn checking_the_company_finds_older_changes() {
    let mut it = setup().await;
    for _ in 0..3 {
        it.issue().await;
    }
    it.issue_in(1).await;
    assert_eq!(
        it.checker.verify(it.company.id).await.unwrap(),
        Vec::<String>::new()
    );
    it.tamper("update documents set customer_name = 'Outro' where document_number = 'FT A/2'")
        .await;
    assert!(!it.is_stopped().await);
    let problems = it.checker.verify(it.company.id).await.unwrap();
    assert_eq!(
        problems,
        ["FT A/2: the content isn't the one that was issued"]
    );
    assert!(it.is_stopped().await);

    // Checking again finds the same problem, and doesn't repeat it.
    it.checker.verify(it.company.id).await.unwrap();
    let count = "select count(*) from integrity_failures";
    assert_eq!(it.company.get::<i64>(&mut it.app, count).await, 1);

    // Only the owner of the tables lets the company go on, and with a report.
    let close = "update integrity_failures set closed_at = now(), report = 'Relatório'";
    assert!(it.company.run(&mut it.app, close).await.is_err());
    let mut owner = it.server.connect(OWNER).await;
    it.company.run(&mut owner, close).await.unwrap();
    assert!(!it.is_stopped().await);

    // The document is still changed, so the next check stops the company again. The report isn't
    // enough: the original has to come back from a copy.
    it.checker.verify(it.company.id).await.unwrap();
    assert!(it.is_stopped().await);
}

#[tokio::test]
async fn checking_the_company_finds_missing_documents() {
    let mut it = setup().await;
    for _ in 0..2 {
        it.issue().await;
    }
    let third = it.issue().await.id;
    let last = "with l as (delete from document_lines where document_id in
        (select id from documents where number = 3)),
        s as (delete from document_sheets where document_id in (select id from documents where number = 3)) delete from documents where number = 3";
    it.tamper(last).await;
    let problems = it.checker.verify(it.company.id).await.unwrap();
    assert_eq!(
        problems,
        [
            "the series FT A is at 3, but its last document is 2".into(),
            format!("the document {third} was issued, and is gone. In all: 1"),
        ]
    );
    assert!(it.is_stopped().await);
}

/// The clock is compared with this time (Despacho n.º 8632/2014, 3.4.3).
#[tokio::test]
async fn checking_the_company_finds_another_time_in_the_series() {
    let mut it = setup().await;
    let document = it.issue().await;
    let changes = ["last_saved_at - interval '1 day'", "'infinity'"];
    for change in changes {
        it.tamper(&format!(
            "update series set last_saved_at = {change} where code = 'A'"
        ))
        .await;
        let problems = it.checker.verify(it.company.id).await.unwrap();
        let expected = "the series FT A doesn't have the time of its last document";
        assert_eq!(problems, [expected], "{change}");
    }
    let mut owner = it.server.connect(OWNER).await;
    let close = "update integrity_failures set closed_at = now(), report = 'Relatório'";
    it.company.run(&mut owner, close).await.unwrap();
    // The document is still the one that was issued.
    let cancelled = it.company.cancel(&it.issuer, document.id, "Engano").await;
    assert!(cancelled.is_ok());
}

/// The number is outside of the series, so nothing can go through all the numbers up to it.
#[tokio::test]
async fn checking_the_company_ends_even_with_a_huge_number() {
    let mut it = setup().await;
    it.issue().await;
    let patience = Duration::from_secs(5);
    it.tamper("update documents set number = 1000000000000")
        .await;
    let check = tokio::time::timeout(patience, it.checker.verify(it.company.id));
    let problems = check.await.unwrap().unwrap();
    let expected = "the series FT A is at 1, but its last document is 1000000000000";
    assert_eq!(problems, [expected]);
    // The series agrees now, but there's nothing in between.
    it.tamper("update series set last_number = 1000000000000 where code = 'A'")
        .await;
    let check = tokio::time::timeout(patience, it.checker.verify(it.company.id));
    let problems = check.await.unwrap().unwrap();
    assert_eq!(problems, ["the series FT A has documents missing after 0"]);
}

/// The signature covers the number as text, and the order comes from the number in its column.
#[tokio::test]
async fn the_two_numbers_of_a_document_have_to_agree() {
    let mut it = setup().await;
    it.issue().await;
    let second = it.issue().await;
    it.tamper("update series set last_number = 3 where code = 'A'")
        .await;
    it.tamper("update documents set number = 3 where number = 2")
        .await;
    let mut changed = Document {
        number: 3,
        ..second
    };
    it.replace(&mut changed).await;
    let draft = it.company.draft(&mut it.app).await;
    assert!(matches!(
        it.try_issue(draft).await,
        Err(IssueError::Stopped)
    ));
    let problems = it.checker.verify(it.company.id).await.unwrap();
    assert_eq!(
        problems,
        ["FT A/2: the number isn't the one that was signed"]
    );
}

/// The signature doesn't say to which company or series a document belongs.
#[tokio::test]
async fn documents_stay_in_their_company_and_series() {
    let mut it = setup().await;
    let moved = it.issue_in(1).await;

    // To another series, where it would be the first one, with a new hash.
    let series = it.company.series[0];
    it.tamper("update series set last_number = 1, last_saved_at = now() where code = 'A'")
        .await;
    it.tamper("update series set last_number = 0, last_saved_at = null where code = 'B'")
        .await;
    it.tamper(&format!("update documents set series_id = '{series}'"))
        .await;
    let mut document = Document {
        series_id: series,
        ..moved
    };
    it.replace(&mut document).await;
    let draft = it.company.draft(&mut it.app).await;
    assert!(matches!(
        it.try_issue(draft).await,
        Err(IssueError::Stopped)
    ));

    // To another company, with everything that goes with it.
    let mut it = setup().await;
    let other = Company::another(&it.server, 0).await.id;
    it.issue().await;
    let mut admin = it.server.connect(ADMIN).await;
    let without_triggers = "set session_replication_role = replica";
    admin.execute(without_triggers).await.unwrap();
    for table in ["series", "documents", "document_lines", "document_sheets"] {
        let change = format!("update {table} set company_id = '{other}'");
        admin.execute(AssertSqlSafe(change)).await.unwrap();
    }
    let problems = it.checker.verify(other).await.unwrap();
    assert_eq!(
        problems,
        ["FT A/1: the content isn't the one that was issued"]
    );
}

#[tokio::test]
async fn checking_the_company_finds_documents_without_a_series() {
    let mut it = setup().await;
    it.issue().await;
    it.issue().await;
    it.tamper("delete from series where code = 'A'").await;
    let problems = it.checker.verify(it.company.id).await.unwrap();
    assert_eq!(problems, ["documents without a series: 2"]);
    assert!(it.is_stopped().await);
}

/// Decreto-Lei n.º 71/2013, annex, article 6(1): invoices under the cash accounting scheme for VAT
/// have a series of their own.
#[tokio::test]
async fn cash_vat_belongs_to_the_series() {
    let mut it = setup().await;
    let normal = it.issue().await;
    assert!(!normal.cash_vat);
    let insert = "insert into series (company_id, kind, code, validation_code, cash_vat)
        select id, 'FT', 'CAIXA', 'CAIXA000', true from companies";
    it.company.run(&mut it.app, insert).await.unwrap();
    let draft = it.company.draft(&mut it.app).await;
    let change = "update drafts set series_id = (select id from series where cash_vat)";
    it.company.run(&mut it.app, change).await.unwrap();
    assert!(it.try_issue(draft).await.unwrap().cash_vat);

    let mut owner = it.server.connect(OWNER).await;
    let change = "update series set cash_vat = true where code = 'A'";
    let error = it.company.run(&mut owner, change).await.unwrap_err();
    assert_eq!(message(error), "the identity of a series never changes");
    let draft = it.company.draft(&mut it.app).await;
    let mixed = Document {
        id: draft,
        number: 2,
        document_number: "FT A/2".into(),
        atcud: "AAAAAAAA-2".into(),
        cash_vat: true,
        ..normal
    };
    let error = it.save(&mixed, 0).await.unwrap_err();
    assert_eq!(error, "the series has another VAT scheme");
}

/// Whoever asks for an issued document again may print it.
#[tokio::test]
async fn never_gives_a_changed_document_as_the_original() {
    let mut it = setup().await;
    for change in [
        "update documents set customer_name = 'Outro'",
        "update documents set taxes = '[{}]'",
    ] {
        it.company = Company::another(&it.server, 2).await;
        let draft = it.company.draft(&mut it.app).await;
        it.try_issue(draft).await.unwrap();
        it.tamper(change).await;
        let result = it.try_issue(draft).await;
        assert!(matches!(result, Err(IssueError::Stopped)), "{change}");
        assert!(it.is_stopped().await, "{change}");
    }
}

/// A document signed with a key that nobody gave to the application can't be checked, but that
/// doesn't hide what was found in the others.
#[tokio::test]
async fn an_unknown_key_does_not_hide_other_changes() {
    let mut it = setup().await;
    let new = Signing::with_version(&it.server, 2);
    let both = Keys::from([(1, it.signing.key()), (2, new.key())]);
    let issuer = Issuer::new(it.server.pool(APP).await, both, new.program(), producer());
    let draft = it.company.draft(&mut it.app).await;
    it.company
        .issue(&issuer.await.unwrap(), draft)
        .await
        .unwrap();
    it.issue_in(1).await;
    // This one only has the first key.
    let result = it.checker.verify(it.company.id).await;
    assert!(
        matches!(result, Err(IssueError::UnknownKey(2))),
        "{result:?}"
    );
    assert!(!it.is_stopped().await);
    it.tamper("update documents set customer_name = 'Outro' where document_number = 'FT B/1'")
        .await;
    let result = it.checker.verify(it.company.id).await;
    assert!(
        matches!(result, Err(IssueError::UnknownKey(2))),
        "{result:?}"
    );
    let problem = "select problem from integrity_failures";
    let problem = it.company.get::<String>(&mut it.app, problem).await;
    assert_eq!(problem, "FT B/1: the content isn't the one that was issued");
}

/// The cancellation is another problem, and the technical report needs both.
#[tokio::test]
async fn a_changed_cancellation_does_not_hide_a_key_that_signed_nothing() {
    let mut it = setup().await;
    let mut document = it.issue().await;
    let cancelled = it.company.cancel(&it.issuer, document.id, "Engano").await;
    cancelled.unwrap();
    document.signature = "A".repeat(172);
    document.key_version = 9;
    it.replace(&mut document).await;
    it.tamper("delete from cancellations").await;
    let found = it.checker.verify(it.company.id).await.unwrap();
    assert_eq!(
        found,
        [
            "FT A/1: the cancellation is gone",
            "FT A/1: its key never signed anything"
        ]
    );
}

/// The content hash has no secret, so anyone can work it out again. The signature is what stops
/// them, for what it covers.
#[tokio::test]
async fn a_new_hash_does_not_hide_a_change() {
    let mut it = setup().await;
    it.issue().await;
    let second = it.issue().await;
    let third = it.issue().await;
    let company = it.company.id;

    // An older document with another total.
    let mut changed = Document {
        net: "5.02".into(),
        gross: "29.17".into(),
        ..second.clone()
    };
    it.replace(&mut changed).await;
    // Whoever asks for it again may print it.
    assert!(matches!(
        it.try_issue(second.id).await,
        Err(IssueError::Stopped)
    ));
    let problems = it.checker.verify(company).await.unwrap();
    let mismatch = "FT A/2: the signature doesn't match the document";
    assert_eq!(problems, [mismatch]);

    // Signed with the right key, but outside the chain.
    let signer = it.signing.signer();
    let request = SignRequest {
        date: second.date.clone(),
        system_entry_date: second.system_entry_date.clone(),
        number: second.document_number.clone(),
        gross: second.gross.clone(),
        previous_signature: None,
    };
    let mut changed = Document {
        signature: signer.sign(&request).unwrap(),
        ..second.clone()
    };
    it.replace(&mut changed).await;
    let problems = it.checker.verify(company).await.unwrap();
    assert_eq!(problems, ["FT A/2: the chain of signatures is broken"]);

    // The last one, which is checked before issuing the next.
    it.replace(&mut second.clone()).await;
    let mut owner = it.server.connect(OWNER).await;
    let close = "update integrity_failures set closed_at = now(), report = 'Relatório'";
    it.company.run(&mut owner, close).await.unwrap();
    assert_eq!(
        it.checker.verify(company).await.unwrap(),
        Vec::<String>::new()
    );
    let mut changed = Document {
        net: "5.02".into(),
        gross: "29.17".into(),
        ..third
    };
    it.replace(&mut changed).await;
    let draft = it.company.draft(&mut it.app).await;
    assert!(matches!(
        it.try_issue(draft).await,
        Err(IssueError::Stopped)
    ));
}

/// Whoever is waiting has to get an answer, even if something keeps the series and never ends.
#[tokio::test]
async fn nobody_waits_for_a_series_for_ever() {
    let mut it = setup().await;
    let draft = it.company.draft(&mut it.app).await;
    let mut busy = it.server.connect(ADMIN).await;
    busy.execute("begin; select from series for update")
        .await
        .unwrap();
    // It gives up after 10 s.
    let result = timeout(Duration::from_secs(30), it.try_issue(draft)).await;
    assert!(matches!(result, Ok(Err(IssueError::Busy))));
    busy.execute("rollback").await.unwrap();
    assert_eq!(it.try_issue(draft).await.unwrap().number, 1);
}

/// Whoever looks after the program has to know why, from the log, which never has anything of a document.
#[tokio::test]
async fn what_can_not_be_read_is_not_issued_and_says_why() {
    let mut it = setup().await;
    let draft = it.company.draft(&mut it.app).await;
    let mut admin = it.server.connect(ADMIN).await;
    let right = "select pg_get_functiondef('issued_json'::regproc)";
    let right: String = it.company.get(&mut admin, right).await;
    let wrong = "create or replace function issued_json(p_document uuid) returns jsonb
        language sql stable as $$ select '{\"document\": {\"document_number\": \"FT A/1\"}}'::jsonb $$";
    admin.execute(wrong).await.unwrap();
    let refused = it.try_issue(draft).await;
    let Err(IssueError::CannotShow(why)) = refused else {
        panic!("{refused:?}");
    };
    assert_eq!(
        why,
        "nothing was issued, because the document doesn't read as it was saved"
    );
    admin.execute(AssertSqlSafe(right)).await.unwrap();
    // It isn't there, and it didn't stop the company.
    assert_eq!(it.try_issue(draft).await.unwrap().number, 1);
}

/// The series can be busy for some seconds, and people can leave the company in the meantime.
#[tokio::test]
async fn whoever_left_while_waiting_issues_nothing() {
    let mut it = setup().await;
    let draft = it.company.draft(&mut it.app).await;
    let mut busy = it.server.connect(ADMIN).await;
    busy.execute("begin; select from series for update")
        .await
        .unwrap();
    let issuing = tokio::spawn({
        let (issuer, company) = (Arc::clone(&it.issuer), it.company.clone());
        async move { company.issue(&issuer, draft).await }
    });
    let waiting = "select count(*) from pg_stat_activity
        where wait_event_type = 'Lock' and usename = 'open_fatura_app'";
    let mut other = it.server.connect(ADMIN).await;
    while !issuing.is_finished() && it.company.get::<i64>(&mut other, waiting).await == 0 {
        sleep(Duration::from_millis(10)).await;
    }
    let leave = "update memberships set removed_at = now() where code = 'ana'";
    it.as_owner(leave).await;
    busy.execute("rollback").await.unwrap();
    let result = issuing.await.unwrap();
    assert!(matches!(result, Err(IssueError::UnknownUser)));
    let issued = "select count(*) from documents";
    assert_eq!(it.company.get::<i64>(&mut it.app, issued).await, 0);
}

/// The company goes as a parameter, like everything else that varies.
#[tokio::test]
async fn the_company_goes_as_a_parameter() {
    let mut it = setup().await;
    let draft = it.company.draft(&mut it.app).await;
    // In the period that is exported below, whatever the year.
    let date = "update drafts set date = '2026-03-10'";
    it.company.run(&mut it.app, date).await.unwrap();
    // The log has every statement, however fast it is. Only the connections made from now on write there.
    let mut admin = it.server.connect(ADMIN).await;
    for role in [APP, CHECKS] {
        let log = format!("alter role {role} set log_statement = 'all'");
        admin.execute(AssertSqlSafe(log)).await.unwrap();
    }
    let issuer = common::issuer(&it.server, it.signing.key(), it.signing.program()).await;
    let checker = common::checker(&it.server, it.signing.key()).await;
    let company = it.company.clone();
    let path = it.server.folder().join("saft.xml");
    let request = ExportRequest {
        company: company.id,
        session: &company.chefe,
        period: Period::Year(2026),
        path: &path,
    };
    let document = company.issue(&issuer, draft).await.unwrap();
    let problems = checker.verify(company.id).await.unwrap();
    assert_eq!(problems, Vec::<String>::new());
    issuer.export_saft(request).await.unwrap();
    let cancelled = company.cancel(&issuer, document.id, "Engano").await;
    cancelled.unwrap();

    let log = std::fs::read_to_string(it.server.folder().join("log")).unwrap();
    // The parameters are in lines of their own.
    let lines = log.lines().filter(|it| !it.contains(" DETAIL:  "));
    let seen = lines.collect::<Vec<_>>().join("\n");
    // Otherwise the test would also pass without a log.
    for start in [
        "begin isolation level read committed",
        "begin isolation level repeatable read read only",
        "select set_config('open_fatura.company_id', $1, true)",
        // Of the session.
        "with chosen as materialized",
    ] {
        assert!(seen.contains(&format!(": {start}")), "{start}: {seen}");
    }
    // The daily check, with its own account, and the export.
    let reads = seen.matches(": begin isolation level repeatable read read only");
    assert!(reads.count() >= 2, "{seen}");
    let sessions = [&company.ana, &company.chefe].map(|it| it.expose());
    let hashes = sessions.each_ref().map(|it| hash_of(it));
    let ids = [
        company.id,
        company.user,
        company.admin,
        company.customer,
        company.product,
        company.series[0],
        draft,
    ];
    let ids = ids.map(|it| it.to_string());
    for value in ids.into_iter().chain(sessions).chain(hashes) {
        let with_value = seen.lines().find(|it| it.contains(&value));
        assert_eq!(with_value, None);
    }
}

/// The rule of the session also refuses this, but not to the owner of the tables. So these two functions
/// have to know it by themselves.
#[tokio::test]
async fn the_code_of_whoever_left_is_not_given() {
    let it = setup().await;
    let (user, series) = (it.company.user, it.company.series[0]);
    let mut owner = it.server.connect(OWNER).await;
    let code = format!("select coalesce(active_code('{user}'), 'nobody')");
    assert_eq!(it.company.get::<String>(&mut owner, &code).await, "ana");
    let locking = |user_code: &str| {
        format!(
            "select coalesce(user_code, 'nobody') = '{user_code}'
             from lock_series('{series}', '{user}')"
        )
    };
    let locked = it.company.get::<bool>(&mut owner, &locking("ana")).await;
    assert!(locked);

    let mut busy = it.server.connect(ADMIN).await;
    busy.execute("begin; select from series for update")
        .await
        .unwrap();
    let waiting = tokio::spawn({
        let (company, sql) = (it.company.clone(), locking("nobody"));
        async move { company.get::<bool>(&mut owner, &sql).await }
    });
    let locks = "select count(*) from pg_stat_activity
        where wait_event_type = 'Lock' and usename = 'open_fatura_owner'";
    let mut other = it.server.connect(ADMIN).await;
    while !waiting.is_finished() && it.company.get::<i64>(&mut other, locks).await == 0 {
        sleep(Duration::from_millis(10)).await;
    }
    it.as_owner("update memberships set removed_at = now() where code = 'ana'")
        .await;
    busy.execute("rollback").await.unwrap();
    assert!(waiting.await.unwrap(), "the code of who left");
    let mut owner = it.server.connect(OWNER).await;
    assert_eq!(it.company.get::<String>(&mut owner, &code).await, "nobody");
}

/// The same with someone who signs out in another tab. The number isn't used.
#[tokio::test]
async fn a_session_that_ends_while_waiting_issues_nothing() {
    let mut it = setup().await;
    let draft = it.company.draft(&mut it.app).await;
    let mut busy = it.server.connect(ADMIN).await;
    busy.execute("begin; select from series for update")
        .await
        .unwrap();
    let issuing = tokio::spawn({
        let (issuer, company) = (Arc::clone(&it.issuer), it.company.clone());
        async move { company.issue(&issuer, draft).await }
    });
    let waiting = "select count(*) from pg_stat_activity
        where wait_event_type = 'Lock' and usename = 'open_fatura_app'";
    let mut other = it.server.connect(ADMIN).await;
    while !issuing.is_finished() && it.company.get::<i64>(&mut other, waiting).await == 0 {
        sleep(Duration::from_millis(10)).await;
    }
    let pool = it.server.pool(APP).await;
    let access = Access::new(pool, SessionLimits::default()).await.unwrap();
    access.sign_out(&it.company.ana).await.unwrap();
    busy.execute("rollback").await.unwrap();
    let result = issuing.await.unwrap();
    assert!(matches!(result, Err(IssueError::SignedOut)));
    // It isn't a changed document, so the company goes on with someone else.
    let company = Company {
        ana: it.company.chefe.clone(),
        ..it.company.clone()
    };
    let document = company.issue(&it.issuer, draft).await.unwrap();
    assert_eq!((document.number, document.user_code.as_str()), (1, "chefe"));
}

/// Issuing takes the same time in a large company, because it never goes through all of its rows.
#[tokio::test]
async fn issuing_reads_the_same_in_a_company_with_thousands_of_rows() {
    let mut it = setup().await;
    let first = it.issue().await;
    let notes = it.company.add_series(&mut it.app, "NC", "N").await;
    let half = [(1, "0.75", "10.01")];
    let paid = it.issue().await;
    let note = it.company.note(&mut it.app, notes, first.id, &half).await;
    it.try_issue(note).await.unwrap();
    it.company.cancel(&it.issuer, note, "x").await.unwrap();
    let note = it.company.note(&mut it.app, notes, first.id, &half).await;
    let draft = it.company.draft(&mut it.app).await;
    let mut admin = it.server.connect(ADMIN).await;
    let without_triggers = "set session_replication_role = replica";
    admin.execute(without_triggers).await.unwrap();
    // Copies of what's there. The documents go to the other series, to stay out of the way. All
    // of them come before the real ones, so a plan that goes through the list reads them all.
    let other = it.company.series[1];
    for (table, change) in [
        ("customers", "'id', {id}, 'code', 'X' || n"),
        ("products", "'id', {id}, 'code', 'X' || n"),
        ("drafts", "'id', {id}"),
        ("draft_lines", "'draft_id', {id}"),
        (
            "documents",
            "'id', {id}, 'number', n, 'series_id', '{other}'",
        ),
        ("document_lines", "'document_id', {id}"),
        ("cancellations", "'document_id', {id}"),
    ] {
        let change = change
            .replace("{id}", "lpad(to_hex(n), 32, '0')")
            .replace("{other}", &other.to_string());
        // Postgres works out the others by itself.
        let columns = "select string_agg('copy.' || quote_ident(column_name), ', ')
            from information_schema.columns
            where table_schema = 'public' and table_name = $1 and is_generated = 'NEVER'";
        let columns: String = sqlx::query_scalar(columns)
            .bind(table)
            .fetch_one(&mut admin)
            .await
            .unwrap();
        let names = columns.replace("copy.", "");
        let copies = format!(
            "insert into {table} ({names})
             select {columns} from (select * from {table} limit 1) as one, generate_series(1, 5000) n,
                 jsonb_populate_record(
                     null::{table}, to_jsonb(one) || jsonb_build_object({change})
                 ) as copy"
        );
        assert_eq!(it.company.run(&mut admin, &copies).await.unwrap(), 5000);
    }
    // Each of the copies also has a note over another one.
    let corrections = "insert into document_lines
        select copy.*
        from (select * from document_lines where corrects_line is not null limit 1) as one,
            generate_series(1, 5000) n,
            jsonb_populate_record(null::document_lines, to_jsonb(one) || jsonb_build_object(
                'document_id', lpad(to_hex(n), 32, '0'), 'line_number', 2,
                'corrects_document_id', lpad(to_hex(n), 32, '0')
            )) as copy";
    let copied = it.company.run(&mut admin, corrections).await;
    assert_eq!(copied.unwrap(), 5000);
    let log = "insert into audit_log (company_id, action, details)
        select company_id, action,
            details || jsonb_build_object('document_id', lpad(to_hex(n), 32, '0'))
        from (select * from audit_log where action = 'cancelled a document') as one,
            generate_series(1, 5000) n";
    assert_eq!(it.company.run(&mut admin, log).await.unwrap(), 5000);
    // And a receipt, whose copies also go to another series.
    let series = it.company.add_series(&mut it.app, "RG", "R").await;
    let other = it.company.add_series(&mut it.app, "RG", "S").await;
    let content = |amount: &str| ReceiptContent {
        series_id: series,
        date: Some(paid.date.clone()),
        lines: vec![ReceiptContentLine {
            document_id: paid.id,
            received: amount.into(),
        }],
        payments: vec![ReceiptContentPayment {
            mechanism: "TB".into(),
            amount: Some(amount.into()),
            date: paid.date.clone(),
        }],
        withholdings: Vec::new(),
        waives_withholding: false,
    };
    let (one, two) = (content("1"), content("2"));
    let receipt = |content| ReceiptRequest {
        company: it.company.id,
        session: &it.company.ana,
        receipt: Uuid::now_v7(),
        content,
        seen: None,
        confirmed: &[],
    };
    let cancel = |receipt| CancelReceiptRequest {
        company: it.company.id,
        session: &it.company.chefe,
        receipt,
        reason: "x",
        original_printed: false,
        original_recovered: false,
        confirmed: &[],
    };
    let issued = it.issuer.issue_as_seen(receipt(&one)).await.unwrap();
    let request = cancel(issued.receipt.id);
    it.issuer.cancel_receipt(request).await.unwrap();
    for (table, id) in [
        ("receipts", "id"),
        ("receipt_lines", "receipt_id"),
        ("receipt_payments", "receipt_id"),
        ("receipt_cancellations", "receipt_id"),
    ] {
        let copies = format!(
            "insert into {table}
             select copy.* from (select * from {table} limit 1) as one, generate_series(1, 5000) n,
                 jsonb_populate_record(null::{table}, to_jsonb(one) || jsonb_build_object(
                     '{id}', lpad(to_hex(n), 32, '0'), 'number', n, 'series_id', '{other}',
                     'document_id', lpad(to_hex(n), 32, '0')
                 )) as copy"
        );
        assert_eq!(it.company.run(&mut admin, &copies).await.unwrap(), 5000);
    }
    admin.execute("vacuum analyze").await.unwrap();
    admin.execute(TELL_WHAT_IT_READ).await.unwrap();

    let pool = it.server.pool_of(APP, 1).await;
    let before = it.rows_read_by(&pool).await;
    let keys = Keys::from([(1, it.signing.key())]);
    let signer = it.signing.program();
    let issuer = Issuer::new(pool.clone(), keys, signer, producer())
        .await
        .unwrap();
    it.company.issue(&issuer, note).await.unwrap();
    it.company.issue(&issuer, draft).await.unwrap();
    it.company.cancel(&issuer, draft, "x").await.unwrap();
    it.company.issue(&issuer, draft).await.unwrap();
    // As the screens do: they ask once, and then issue it.
    let request = receipt(&two);
    let checked = issuer
        .check_receipt(it.company.id, &it.company.ana, request.receipt, &two)
        .await
        .unwrap();
    let request = ReceiptRequest {
        seen: Some(&checked.fingerprint),
        ..request
    };
    issuer.issue_receipt(request).await.unwrap();
    issuer.issue_receipt(request).await.unwrap();
    issuer
        .cancel_receipt(cancel(request.receipt))
        .await
        .unwrap();
    // One of the copies, in the middle of a long series. It isn't the original, so the company
    // stops, but only after reading it.
    let copy = Uuid::from_u128(2500);
    let result = it.company.cancel(&issuer, copy, "x").await;
    assert!(matches!(result, Err(IssueError::Stopped)), "{result:?}");
    let rows = it.rows_read_by(&pool).await - before;
    assert!((1..1000).contains(&rows), "{rows} rows");
}

/// A connection goes from one company to another, and can't take the first one with it, or its person.
#[tokio::test]
async fn the_company_does_not_stay_in_the_connection() {
    let mut it = setup().await;
    let pool = it.server.pool_of(APP, 1).await;
    let signer = it.signing.program();
    let keys = Keys::from([(1, it.signing.key())]);
    let issuer = Issuer::new(pool.clone(), keys, signer, producer())
        .await
        .unwrap();
    let draft = it.company.draft(&mut it.app).await;
    it.company.issue(&issuer, draft).await.unwrap();
    let left = "select concat(current_setting('open_fatura.company_id', true),
        current_setting('open_fatura.session', true))";
    let left: String = sqlx::query_scalar(left).fetch_one(&pool).await.unwrap();
    assert_eq!(left, "");
}

#[tokio::test]
async fn other_accounts_cannot_issue() {
    let server = Server::new().await;
    let mut admin = server.connect(ADMIN).await;
    admin.execute("create role other login").await.unwrap();
    let mut other = server.connect("other").await;
    // The last two are inside of the first ones, and nobody calls them by themselves.
    for (function, arguments) in [
        ("issue_document_with_sheet", "'{}', null, null"),
        ("issue_receipt_with_sheet", "'{}', null, null"),
        ("issue_document", "'{}', null"),
        ("issue_receipt", "'{}', null"),
    ] {
        let call = format!("select {function}({arguments})");
        let error = other.execute(AssertSqlSafe(call)).await.unwrap_err();
        let message = error.as_database_error().unwrap().message().to_string();
        assert_eq!(
            message,
            format!("permission denied for function {function}")
        );
    }
}

/// An old page saves a draft in the moment between deleting it and committing the document.
#[tokio::test]
async fn an_old_page_does_not_bring_back_an_issued_draft() {
    let mut it = setup().await;
    let first = it.issue().await;
    let draft = it.company.draft(&mut it.app).await;
    let document = Document {
        id: draft,
        number: 2,
        document_number: "FT A/2".into(),
        atcud: "AAAAAAAA-2".into(),
        ..first
    };
    let company = it.company.id;
    it.app
        .execute(AssertSqlSafe(it.company.begin()))
        .await
        .unwrap();
    it.app
        .execute(AssertSqlSafe(saving(&document, 0, &it.signing)))
        .await
        .unwrap();

    let mut old_page = it.server.connect(APP).await;
    let page = it.company.clone();
    let again = tokio::spawn(async move {
        let insert = format!(
            "insert into drafts (company_id, id, series_id) values ('{company}', '{draft}', '{}')",
            page.series[0]
        );
        page.run(&mut old_page, &insert).await
    });
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(!again.is_finished());
    it.app.execute("commit").await.unwrap();
    let error = again.await.unwrap().unwrap_err();
    assert_eq!(message(error), "the draft was already issued");
}

/// What the application would get if it called the function by itself.
#[tokio::test]
async fn the_database_refuses_documents_out_of_place() {
    let mut it = setup().await;
    let document = it.issue().await;
    let draft = it.company.draft(&mut it.app).await;
    let numbered = |number: u64| Document {
        id: draft,
        number,
        document_number: format!("FT A/{number}"),
        atcud: format!("AAAAAAAA-{number}"),
        ..document.clone()
    };
    let not_next = "the number isn't the next one in the series";
    let other_time = "the time isn't the one of this transaction";
    let cases = [
        (numbered(3), 0, not_next),
        (numbered(1), 0, not_next),
        (numbered(2), -60, other_time),
        (numbered(2), 60, other_time),
        (
            Document {
                lines: Vec::new(),
                ..numbered(2)
            },
            0,
            "a document needs lines",
        ),
        (
            Document {
                id: Uuid::now_v7(),
                ..numbered(2)
            },
            0,
            "the document needs a draft",
        ),
        (
            Document {
                customer_name: "Outro".into(),
                ..numbered(2)
            },
            0,
            "the customer changed",
        ),
    ];
    for (document, seconds, reason) in cases {
        assert_eq!(it.save(&document, seconds).await.unwrap_err(), reason);
    }
    let stop = "insert into integrity_failures (company_id, problem) select id, 'x' from companies";
    it.company.run(&mut it.app, stop).await.unwrap();
    let stopped = it.save(&numbered(2), 0).await;
    assert_eq!(stopped.unwrap_err(), "the company is stopped");
}

/// A superuser sees every company, whatever the policies say.
#[tokio::test]
async fn refuses_accounts_that_get_around_the_protections() {
    let server = Server::new().await;
    for role in [ADMIN, OWNER] {
        let pool = server.pool(role).await;
        let signer = open_fatura_servidor::SigningProgram::new("/nowhere");
        let issuer = Issuer::new(pool, Keys::new(), signer, producer()).await;
        assert!(issuer.is_err(), "{role}");
    }
}

/// The ones of the programs in `testes/` are only for the made-up producer. No number is used, and the
/// database doesn't learn the key.
#[tokio::test]
async fn a_real_producer_takes_no_key_for_tests() {
    let mut it = setup().await;
    let draft = it.company.draft(&mut it.app).await;
    let pool = it.server.pool(APP).await;
    let keys = Keys::from([(1, it.signing.key())]);
    let issuer = Issuer::new(pool.clone(), keys, it.signing.program(), real_producer());
    let result = it.company.issue(&issuer.await.unwrap(), draft).await;
    assert!(
        matches!(result, Err(IssueError::Signer(SignerError::UnknownKey(1)))),
        "{result:?}"
    );
    let mut admin = it.server.connect(ADMIN).await;
    let known: i64 = sqlx::query_scalar("select count(*) from signing_keys")
        .fetch_one(&mut admin)
        .await
        .unwrap();
    assert_eq!(known, 0);

    let own = Signing::of_a_producer(&it.server);
    let keys = Keys::from([(1, own.key())]);
    let issuer = Issuer::new(pool, keys, own.program(), real_producer());
    let document = it.company.issue(&issuer.await.unwrap(), draft).await;
    assert_eq!(document.unwrap().number, 1);
}

/// Despacho n.º 8632/2014, 2.1.3 and 2.1.4: the producer can change keys in the middle of a series,
/// and each document keeps the version it was signed with.
#[tokio::test]
async fn a_series_goes_on_with_a_new_key() {
    let mut it = setup().await;
    it.issue().await;
    let new = Signing::with_version(&it.server, 2);
    let pool = it.server.pool(APP).await;
    let keys = Keys::from([(1, it.signing.key()), (2, new.key())]);
    let issuer = Issuer::new(pool.clone(), keys, new.program(), producer())
        .await
        .unwrap();
    for number in 2..4 {
        let draft = it.company.draft(&mut it.app).await;
        let document = it.company.issue(&issuer, draft).await.unwrap();
        assert_eq!((document.number, document.key_version), (number, 2));
    }
    let company = it.company.id;
    let keys = Keys::from([(1, it.signing.key()), (2, new.key())]);
    let pool = it.server.pool(CHECKS).await;
    let checker = Checker::new(pool.clone(), keys).await.unwrap();
    assert_eq!(checker.verify(company).await.unwrap(), Vec::<String>::new());

    // Without the old key, nothing says whether the first document is intact. That's a mistake in
    // the settings, and not a changed document, so the company doesn't stop.
    let only_new = Keys::from([(2, new.key())]);
    let forgot = Checker::new(pool, only_new).await.unwrap();
    let result = forgot.verify(company).await;
    assert!(matches!(result, Err(IssueError::UnknownKey(1))));
    // Neither does asking again for a document that was already issued.
    let first = "select id from documents where number = 1";
    let first = it.company.get::<Uuid>(&mut it.app, first).await;
    let pool = it.server.pool(APP).await;
    let only_new = Keys::from([(2, new.key())]);
    let forgot = Issuer::new(pool, only_new, new.program(), producer());
    let result = it.company.issue(&forgot.await.unwrap(), first).await;
    assert!(matches!(result, Err(IssueError::UnknownKey(1))));
    assert!(!it.is_stopped().await);
}

/// Two companies, and two keys. The first company has a document of each key.
struct TwoKeys {
    it: Setup,
    second: Signing,
    other: Company,
    documents: [Document; 2],
}

impl TwoKeys {
    async fn new() -> Self {
        let mut it = setup().await;
        let second = Signing::with_version(&it.server, 2);
        let first = it.issue().await;
        let other = Company::another(&it.server, 1).await;
        let mut two = Self {
            documents: [first.clone(), first],
            it,
            second,
            other,
        };
        two.documents[1] = two.issue(&two.it.company.clone(), 1).await;
        two
    }

    fn keys(&self) -> Keys {
        Keys::from([(1, self.it.signing.key()), (2, self.second.key())])
    }

    async fn issue(&mut self, company: &Company, series: usize) -> Document {
        let pool = self.it.server.pool(APP).await;
        let issuer = Issuer::new(pool, self.keys(), self.second.program(), producer());
        let draft = company.draft_in(&mut self.it.app, series).await;
        company.issue(&issuer.await.unwrap(), draft).await.unwrap()
    }

    async fn issue_with(&mut self, company: &Company, keys: Keys) -> Document {
        let pool = self.it.server.pool(APP).await;
        let issuer = Issuer::new(pool, keys, self.second.program(), producer());
        let draft = company.draft(&mut self.it.app).await;
        company.issue(&issuer.await.unwrap(), draft).await.unwrap()
    }

    /// As when the program starts, and then once a day. Gives the wrong keys, and if the companies stopped.
    async fn check(&mut self, keys: Keys) -> (Vec<u32>, [bool; 2]) {
        let pool = self.it.server.pool(CHECKS).await;
        let checker = Checker::new(pool, keys).await.unwrap();
        let wrong = checker.wrong_keys().await.unwrap();
        checker.verify_all().await.unwrap();
        (wrong.into_keys().collect(), self.stopped().await)
    }

    /// As in an installation from before the database kept which key each version is.
    async fn forget_keys(&self) {
        let mut admin = self.it.server.connect(ADMIN).await;
        let forget = "set session_replication_role = replica;
            update signing_keys set public_key = null";
        admin.execute(forget).await.unwrap();
    }

    async fn stopped(&mut self) -> [bool; 2] {
        let mut stopped = [false; 2];
        for (company, stopped) in [&self.it.company, &self.other]
            .into_iter()
            .zip(&mut stopped)
        {
            let failures = "select count(*) from integrity_failures";
            *stopped = company.get::<i64>(&mut self.it.app, failures).await > 0;
        }
        stopped
    }
}

/// Even by someone who works out the new hash, and in the only document of its key.
#[tokio::test]
async fn a_change_in_one_company_never_stops_the_others() {
    let mut two = TwoKeys::new().await;
    let [first, second] = two.documents.clone();
    let other = two.other.clone();
    let draft = other.draft(&mut two.it.app).await;
    other.issue(&two.it.issuer, draft).await.unwrap();
    let intact = two.check(two.keys()).await;
    assert_eq!(intact, (vec![], [false, false]));
    for changed in [
        Document {
            key_version: 2,
            ..first.clone()
        },
        // Nobody has this one.
        Document {
            key_version: 9,
            ..first.clone()
        },
        Document {
            net: "5.02".into(),
            gross: "29.17".into(),
            ..second.clone()
        },
        Document {
            signature: second.signature.clone(),
            ..first.clone()
        },
        // Every version that signed something is registered.
        Document {
            net: "5.02".into(),
            gross: "29.17".into(),
            signature: "A".repeat(172),
            key_version: 9,
            ..second.clone()
        },
    ] {
        let original = [&first, &second].into_iter().find(|it| it.id == changed.id);
        let (mut changed, mut original) = (changed, original.unwrap().clone());
        two.it.replace(&mut changed).await;
        let found = two.check(two.keys()).await;
        assert_eq!(found, (vec![], [true, false]), "{}", changed.key_version);
        two.it.replace(&mut original).await;
        two.it.tamper("delete from integrity_failures").await;
    }

    // A signature that no key here made, in the only document of its key.
    let third = Signing::with_version(&two.it.server, 3);
    let signer = third.signer();
    let signed = signer.sign(&SignRequest {
        date: second.date.clone(),
        system_entry_date: second.system_entry_date.clone(),
        number: second.document_number.clone(),
        gross: second.gross.clone(),
        previous_signature: None,
    });
    let mut forged = Document {
        signature: signed.unwrap(),
        ..second.clone()
    };
    let mut original = second;
    two.it.replace(&mut forged).await;
    let found = two.check(two.keys()).await;
    assert_eq!(found, (vec![], [true, false]));
    two.it.tamper("delete from integrity_failures").await;

    // Without knowing which key it was, the key can also be the one that is wrong. The others go on, with
    // a new key, and this company waits.
    two.forget_keys().await;
    let found = two.check(two.keys()).await;
    assert_eq!(found, (vec![], [false, false]));
    let pool = two.it.server.pool(APP).await;
    let issuer = Issuer::new(pool.clone(), two.keys(), two.second.program(), producer());
    let issuer = issuer.await.unwrap();
    let draft = two.it.company.draft_in(&mut two.it.app, 1).await;
    let result = two.it.company.issue(&issuer, draft).await;
    assert!(matches!(result, Err(IssueError::UnknownKey(2))));
    let draft = other.draft(&mut two.it.app).await;
    let result = other.issue(&issuer, draft).await;
    assert!(matches!(result, Err(IssueError::KeyNotProved)));
    let mut keys = two.keys();
    keys.insert(3, third.key());
    let new = Issuer::new(pool, keys, third.program(), producer());
    let issued = other.issue(&new.await.unwrap(), draft).await.unwrap();
    assert_eq!((issued.number, issued.key_version), (2, 3));

    // The proof can come from a company that is checked later.
    two.it.replace(&mut original).await;
    let mut keys = two.keys();
    keys.insert(3, third.key());
    assert_eq!(two.check(keys.clone()).await, (vec![], [false, false]));
    two.issue_with(&other, keys.clone()).await;
    two.forget_keys().await;
    two.it.replace(&mut forged).await;
    // These haven't proved anything yet.
    let mut keys = two.keys();
    keys.insert(3, third.key());
    let pool = two.it.server.pool(CHECKS).await;
    let checker = Checker::new(pool, keys).await.unwrap();
    let checked = checker.verify_all().await.unwrap();
    let companies: Vec<_> = checked.iter().map(|it| it.company).collect();
    assert_eq!(companies, [two.it.company.id, other.id]);
    assert_eq!(checked[0].result.as_ref().unwrap().len(), 1);
    assert_eq!(two.stopped().await, [true, false]);
}

/// Despacho n.º 8632/2014, 2.1.3: the versions are numbers in sequence, and each one is of one key.
#[tokio::test]
async fn a_version_is_always_of_the_same_key() {
    let mut it = setup().await;
    let first = it.issue().await;
    let other = Company::another(&it.server, 1).await;
    let reused = Signing::in_folder(&it.server, "reused", 1);
    let keys = Keys::from([(1, reused.key())]);
    let pool = it.server.pool(APP).await;
    let wrong = Issuer::new(pool, keys.clone(), reused.program(), producer());
    let wrong = wrong.await.unwrap();
    let draft = other.draft(&mut it.app).await;
    for _ in 0..2 {
        let result = other.issue(&wrong, draft).await;
        assert!(matches!(result, Err(IssueError::KeyReused)));
    }
    let checker = Checker::new(it.server.pool(CHECKS).await, keys.clone());
    let checker = checker.await.unwrap();
    let found = checker.wrong_keys().await.unwrap();
    assert_eq!(found, BTreeMap::from([(1, WrongKey::Another)]));
    let none = Checker::new(it.server.pool(CHECKS).await, Keys::new());
    let found = none.await.unwrap().wrong_keys().await.unwrap();
    assert_eq!(found, BTreeMap::from([(1, WrongKey::Missing)]));
    checker.verify_all().await.unwrap();
    // No company stopped, and no number was used.
    let failures = "select count(*) from integrity_failures";
    for company in [&it.company, &other] {
        assert_eq!(company.get::<i64>(&mut it.app, failures).await, 0);
    }
    let issued = other.issue(&it.issuer, draft).await.unwrap();
    assert_eq!((issued.number, issued.key_version), (1, 1));
    // The application can't leave out which key it was.
    let next = Document {
        id: other.draft(&mut it.app).await,
        number: 2,
        document_number: "FT A/2".into(),
        atcud: "AAAAAAAA-2".into(),
        ..issued
    };
    let sql = saving(&next, 0, &it.signing).replace(&it.signing.key_text(), "null");
    let sql = sql.replace("'null'", "null");
    assert!(sql.contains(", null, ("), "{sql}");
    let error = other.run(&mut it.app, &sql).await.unwrap_err();
    assert_eq!(message(error), "a document needs its key");
    assert_eq!(it.checker.wrong_keys().await.unwrap(), BTreeMap::new());
    // It's the one of `openssl pkey -pubin -outform der`.
    let mut admin = it.server.connect(ADMIN).await;
    let kept = "select version::text || ' \\x' || encode(public_key, 'hex') from signing_keys";
    let kept: String = sqlx::query_scalar(kept)
        .fetch_one(&mut admin)
        .await
        .unwrap();
    assert_eq!(kept, format!("1 {}", it.signing.key_text()));
    // A new key has a new number, and the documents of the old one stay as they were.
    let new = Signing::with_version(&it.server, 2);
    let keys = Keys::from([(1, it.signing.key()), (2, new.key())]);
    let issuer = Issuer::new(
        it.server.pool(APP).await,
        keys.clone(),
        new.program(),
        producer(),
    );
    let draft = it.company.draft(&mut it.app).await;
    let issued = it
        .company
        .issue(&issuer.await.unwrap(), draft)
        .await
        .unwrap();
    assert_eq!((issued.number, issued.key_version), (first.number + 1, 2));
    let checker = Checker::new(it.server.pool(CHECKS).await, keys);
    let checker = checker.await.unwrap();
    assert_eq!(checker.wrong_keys().await.unwrap(), BTreeMap::new());
    let problems = checker.verify(it.company.id).await.unwrap();
    assert_eq!(problems, Vec::<String>::new());
}

/// In an older installation, the key can be only in the middle of a series, where nobody looks when the
/// program starts.
#[tokio::test]
async fn the_check_of_everything_also_proves_keys() {
    let mut it = setup().await;
    let second = Signing::with_version(&it.server, 2);
    let keys = || Keys::from([(1, it.signing.key()), (2, second.key())]);
    let pool = it.server.pool(APP).await;
    let [first, issuer] = [&it.signing, &second]
        .map(|signing| Issuer::new(pool.clone(), keys(), signing.program(), producer()));
    let (first, issuer) = (first.await.unwrap(), issuer.await.unwrap());
    for issuer in [&first, &issuer, &first] {
        let draft = it.company.draft(&mut it.app).await;
        it.company.issue(issuer, draft).await.unwrap();
    }
    for version in [1, 2] {
        let forget = "update signing_keys set public_key = null where version = ";
        it.tamper(&format!("{forget}{version}")).await;
    }
    let checker = Checker::new(it.server.pool(CHECKS).await, keys());
    let checker = checker.await.unwrap();
    assert_eq!(checker.wrong_keys().await.unwrap(), BTreeMap::new());
    assert_eq!(checker.unproved_keys().await.unwrap(), [2]);
    let other = Company::another(&it.server, 1).await;
    let draft = other.draft(&mut it.app).await;
    let result = other.issue(&issuer, draft).await;
    assert!(matches!(result, Err(IssueError::KeyNotProved)));
    for checked in checker.verify_all().await.unwrap() {
        assert_eq!(checked.result.unwrap(), Vec::<String>::new());
    }
    assert_eq!(checker.unproved_keys().await.unwrap(), Vec::<u32>::new());
    assert_eq!(other.issue(&issuer, draft).await.unwrap().number, 1);
}

/// Two keys had the same number before the database kept them. The first one that is proved stays, and the
/// documents of the other look changed.
#[tokio::test]
async fn a_number_that_two_keys_already_had() {
    let mut two = TwoKeys::new().await;
    let again = Signing::in_folder(&two.it.server, "again", 1);
    let forget = "delete from signing_keys where version = 1";
    two.it.tamper(forget).await;
    let pool = two.it.server.pool(APP).await;
    let keys = Keys::from([(1, again.key())]);
    let issuer = Issuer::new(pool, keys, again.program(), producer());
    let draft = two.other.draft(&mut two.it.app).await;
    let result = two.other.issue(&issuer.await.unwrap(), draft).await;
    assert_eq!(result.unwrap().key_version, 1);
    two.forget_keys().await;
    let found = two.check(two.keys()).await;
    assert_eq!(found, (vec![], [false, true]));
}

/// Two keys, with the same new number, in eight companies at the same time. Only one of them gets it.
#[tokio::test]
async fn one_of_two_keys_gets_the_number() {
    let mut it = setup().await;
    let again = Signing::in_folder(&it.server, "again", 1);
    let pool = it.server.pool(APP).await;
    let keys = Keys::from([(1, again.key())]);
    let other = Issuer::new(pool, keys, again.program(), producer());
    let issuers = [Arc::clone(&it.issuer), Arc::new(other.await.unwrap())];
    let mut tasks = JoinSet::new();
    for number in 0..8 {
        let company = Company::another(&it.server, 1).await;
        let draft = company.draft(&mut it.app).await;
        let issuer = Arc::clone(&issuers[number % 2]);
        tasks.spawn(async move { (number % 2, company.issue(&issuer, draft).await) });
    }
    let mut issued = [0; 2];
    for (key, result) in tasks.join_all().await {
        match result {
            Ok(document) => {
                assert_eq!(document.number, 1);
                issued[key] += 1;
            }
            Err(IssueError::KeyReused) => {}
            Err(error) => panic!("{error:?}"),
        }
    }
    issued.sort_unstable();
    assert_eq!(issued, [0, 4]);
    let mut admin = it.server.connect(ADMIN).await;
    let used = "select sum(last_number)::bigint from series";
    let used: i64 = sqlx::query_scalar(used)
        .fetch_one(&mut admin)
        .await
        .unwrap();
    assert_eq!(used, 4);
}

/// As who puts a backup back in another machine.
#[tokio::test]
async fn a_backup_has_the_keys() {
    let mut it = setup().await;
    it.issue().await;
    let new = Server::empty().await;
    let backup = new.folder().join("backup");
    for (program, server, last) in [("pg_dump", &it.server, "--file"), ("pg_restore", &new, "")] {
        let mut command = std::process::Command::new(program);
        command.arg("--host").arg(server.folder());
        command.args(["--username", ADMIN, "--dbname", "open_fatura"]);
        if last.is_empty() {
            command.arg(&backup);
        } else {
            command.args(["--format", "custom", last]).arg(&backup);
        }
        assert!(command.status().unwrap().success(), "{program}");
    }
    let again = Signing::in_folder(&it.server, "again", 1);
    for (key, wrong) in [
        (it.signing.key(), BTreeMap::new()),
        (again.key(), BTreeMap::from([(1, WrongKey::Another)])),
    ] {
        let checker = Checker::new(new.pool(CHECKS).await, Keys::from([(1, key)]));
        let checker = checker.await.unwrap();
        assert_eq!(checker.wrong_keys().await.unwrap(), wrong);
    }
    let mut owner = new.connect(OWNER).await;
    assert!(owner.execute("delete from signing_keys").await.is_err());
}

/// Many companies issue for the first time at the same moment, with a key that is also new.
#[tokio::test]
async fn first_documents_never_stop_each_other() {
    let it = setup().await;
    let mut tasks = JoinSet::new();
    for _ in 0..12 {
        let company = Company::another(&it.server, 1).await;
        let mut app = it.server.connect(APP).await;
        let draft = company.draft(&mut app).await;
        let issuer = Arc::clone(&it.issuer);
        tasks.spawn(async move { company.issue(&issuer, draft).await.unwrap().number });
    }
    assert!(tasks.join_all().await.iter().all(|number| *number == 1));

    // One that is saving its document and doesn't end. The next one waits only for that, whatever happens
    // to it, and doesn't use a number for nothing.
    let mut owner = it.server.connect(OWNER).await;
    let mut app = it.server.connect(APP).await;
    let other = Signing::in_folder(&it.server, "other", 2);
    for (version, ending, hash) in [
        (2, "rollback", other.key_text()),
        (3, "commit", Signing::with_version(&it.server, 3).key_text()),
        (4, "commit", other.key_text()),
    ] {
        let signing = match version {
            2 => Signing::with_version(&it.server, 2),
            3 => Signing::in_folder(&it.server, "three", 3),
            _ => Signing::with_version(&it.server, 4),
        };
        let claim = format!("begin; select claim_key({version}, '{hash}')");
        owner.execute(AssertSqlSafe(claim)).await.unwrap();
        let keys = Keys::from([
            (1, it.signing.key()),
            (2, it.signing.key()),
            (version, signing.key()),
        ]);
        let pool = it.server.pool(APP).await;
        let issuer = Issuer::new(pool, keys, signing.program(), producer())
            .await
            .unwrap();
        let company = Company::another(&it.server, 1).await;
        let (issuing, draft) = (company.clone(), company.draft(&mut app).await);
        let waiting = tokio::spawn(async move { issuing.issue(&issuer, draft).await });
        sleep(Duration::from_millis(300)).await;
        if waiting.is_finished() {
            panic!("it didn't wait: {:?}", waiting.await.unwrap());
        }
        owner.execute(ending).await.unwrap();
        let result = waiting.await.unwrap();
        match ending {
            "rollback" => assert_eq!(result.unwrap().number, 1),
            _ => assert!(matches!(result, Err(IssueError::KeyReused))),
        }
        let numbers = "select last_number from series";
        let used = i64::from(ending == "rollback");
        assert_eq!(company.get::<i64>(&mut app, numbers).await, used);
    }
}

/// The signature of each document covers the one before, so the next one shows it, whatever the keys.
#[tokio::test]
async fn a_forged_signature_in_the_middle_is_found() {
    let mut two = TwoKeys::new().await;
    // The only one of its key, and the next one has the other key.
    let (pool, keys) = (two.it.server.pool(APP).await, two.keys());
    let issuer = Issuer::new(pool, keys, two.it.signing.program(), producer());
    let draft = two.it.company.draft_in(&mut two.it.app, 1).await;
    let next = two.it.company.issue(&issuer.await.unwrap(), draft).await;
    assert_eq!(next.unwrap().key_version, 1);
    let mut forged = Document {
        signature: "A".repeat(171) + "=",
        ..two.documents[1].clone()
    };
    two.it.replace(&mut forged).await;
    let found = two.check(two.keys()).await;
    assert_eq!(found.1, [true, false]);
    // Even when nobody knows yet which key it was.
    two.it.tamper("delete from integrity_failures").await;
    two.forget_keys().await;
    let found = two.check(two.keys()).await;
    assert_eq!(found, (vec![], [true, false]));
}

/// A mistake in the configuration isn't a changed document, whoever asks.
#[tokio::test]
async fn a_wrong_key_never_stops_a_company() {
    let mut two = TwoKeys::new().await;
    let other = two.other.clone();
    two.issue(&other, 0).await;
    let (first, second) = (two.it.signing.key(), two.second.key());
    let third = Signing::with_version(&two.it.server, 3).key();
    // What the database says when it knows which key each version is, and in an older installation.
    for (keys, wrong, unproved) in [
        ([(1, &first), (2, &third)], vec![2], vec![2]),
        ([(1, &first), (1, &first)], vec![2], vec![2]),
        ([(1, &first), (2, &first)], vec![2], vec![2]),
        // Only one company has documents of the first one.
        ([(1, &third), (2, &second)], vec![1], vec![]),
        // One in the place of the other.
        ([(1, &second), (2, &first)], vec![1, 2], vec![2]),
    ] {
        // The right ones say which they are, for the next time.
        assert_eq!(two.check(two.keys()).await, (vec![], [false, false]));
        // Each one remembers what was proved, so these are made again.
        let given = || Keys::from(keys.map(|(version, key)| (version, key.clone())));
        assert_eq!(two.check(given()).await, (wrong, [false, false]));
        two.forget_keys().await;
        let keys = given();
        let found = two.check(keys.clone()).await;
        assert_eq!(found, (unproved, [false, false]));
        let pool = two.it.server.pool(APP).await;
        let issuer = Issuer::new(pool, keys, two.second.program(), producer());
        let issuer = issuer.await.unwrap();
        let company = two.it.company.clone();
        let mut unknown = 0;
        for document in &two.documents {
            let shown = issuer.document(company.id, &company.ana, document.id).await;
            match shown {
                Ok(_) => {}
                Err(IssueError::UnknownKey(_)) => unknown += 1,
                Err(error) => panic!("{error:?}"),
            }
        }
        assert!(unknown > 0);
        assert_eq!(two.stopped().await, [false, false]);
    }
    let found = two.check(two.keys()).await;
    assert_eq!(found, (vec![], [false, false]));
}

/// Despacho n.º 8632/2014, 3.1.3. An error in a company can't hide what happened in the next ones.
#[tokio::test]
async fn the_daily_check_goes_through_every_company() {
    let mut it = setup().await;
    // The checks go in the order in which the companies were created.
    let first = it.company.clone();
    let new = Signing::with_version(&it.server, 2);
    let pool = it.server.pool(APP).await;
    let keys = Keys::from([(1, it.signing.key()), (2, new.key())]);
    let issuer = Issuer::new(pool, keys, new.program(), producer())
        .await
        .unwrap();
    let draft = first.draft(&mut it.app).await;
    first.issue(&issuer, draft).await.unwrap();
    let intact = Company::another(&it.server, 1).await;
    let draft = intact.draft(&mut it.app).await;
    intact.issue(&it.issuer, draft).await.unwrap();
    it.company = Company::another(&it.server, 2).await;
    it.issue().await;
    it.issue().await;
    it.tamper("update documents set customer_name = 'Outro' where number = 1")
        .await;
    let checked = it.checker.verify_all().await.unwrap();
    let companies: Vec<_> = checked.iter().map(|it| it.company).collect();
    assert_eq!(companies, [first.id, intact.id, it.company.id]);
    assert!(matches!(checked[0].result, Err(IssueError::UnknownKey(2))));
    assert!(checked[1].result.as_ref().unwrap().is_empty());
    assert_eq!(checked[2].result.as_ref().unwrap().len(), 1);
    assert!(it.is_stopped().await);
}

/// With the wrong account there is an error, and no company looks changed.
#[tokio::test]
async fn issuing_and_checking_have_accounts_of_their_own() {
    let mut it = setup().await;
    let draft = it.company.draft(&mut it.app).await;
    let keys = Keys::from([(1, it.signing.key())]);
    let wrong = Checker::new(it.server.pool(APP).await, keys.clone())
        .await
        .unwrap();
    let result = wrong.verify(it.company.id).await;
    assert!(matches!(result, Err(IssueError::SignedOut)));
    let pool = it.server.pool(CHECKS).await;
    let wrong = Issuer::new(pool, keys.clone(), it.signing.program(), producer())
        .await
        .unwrap();
    let result = it.company.issue(&wrong, draft).await;
    assert!(matches!(result, Err(IssueError::Database(_))));
    assert_eq!(it.try_issue(draft).await.unwrap().number, 1);
    for role in [ADMIN, OWNER] {
        let pool = it.server.pool(role).await;
        assert!(Checker::new(pool, keys.clone()).await.is_err(), "{role}");
    }
}

/// The QR code takes 70 characters of ATCUD. The code of a series never changes, so a series with
/// one that is too long could never issue anything.
#[tokio::test]
async fn a_validation_code_leaves_room_for_the_number() {
    let mut it = setup().await;
    let insert = "insert into series (company_id, kind, code, validation_code)
        select id, 'FT', 'Z', '{code}' from companies";
    let too_long = insert.replace("{code}", &"A".repeat(51));
    let error = it.company.run(&mut it.app, &too_long).await.unwrap_err();
    assert!(message(error).contains("validation_code_fits_in_qr"));
    let longest = insert.replace("{code}", &"A".repeat(50));
    it.company.run(&mut it.app, &longest).await.unwrap();
    let draft = it.company.draft(&mut it.app).await;
    let change = "update drafts set series_id = (select id from series where code = 'Z')";
    it.company.run(&mut it.app, change).await.unwrap();
    assert_eq!(it.try_issue(draft).await.unwrap().number, 1);
}

#[tokio::test]
async fn never_saves_a_signature_it_cannot_check() {
    let mut it = setup().await;
    let signer = it.signing.program();
    let pool = it.server.pool(APP).await;
    let no_keys = Issuer::new(pool, Keys::new(), signer, producer())
        .await
        .unwrap();
    let draft = it.company.draft(&mut it.app).await;
    let result = it.company.issue(&no_keys, draft).await;
    assert!(matches!(
        result,
        Err(IssueError::Signer(SignerError::UnknownKey(1)))
    ));
    assert_eq!(it.try_issue(draft).await.unwrap().number, 1);
}

/// Whoever makes the program is in the header of every training document (Despacho n.º 8632/2014, 1.5).
#[tokio::test]
async fn nothing_is_issued_without_who_makes_the_program() {
    let mut it = setup().await;
    let issued = it.issue().await;
    let draft = it.company.draft(&mut it.app).await;
    let full = producer();
    for missing in [
        Producer {
            nif: String::new(),
            ..full.clone()
        },
        Producer {
            name: " ".into(),
            ..full.clone()
        },
        Producer {
            postal_code: String::new(),
            ..full.clone()
        },
    ] {
        let keys = Keys::from([(1, it.signing.key())]);
        let pool = it.server.pool(APP).await;
        let issuer = Issuer::new(pool, keys, it.signing.program(), missing)
            .await
            .unwrap();
        let result = it.company.issue(&issuer, draft).await;
        assert!(matches!(result, Err(IssueError::NoProducer)), "{result:?}");
        let checked = issuer
            .check_draft(it.company.id, &it.company.ana, draft)
            .await;
        let codes: Vec<_> = checked.unwrap().problems.iter().map(|it| it.code).collect();
        assert_eq!(codes, [ProblemCode::NoProducer]);
        // What already exists is still given.
        let request = it.company.request(issued.id, "");
        assert_eq!(issuer.issue(request).await.unwrap().document, issued);
    }
    let checker = common::checker(&it.server, it.signing.key()).await;
    let producers: Vec<_> = checker.producers().await.unwrap().into_iter().collect();
    assert_eq!(producers, [full.nif]);
}

/// They can read the document, but not from here, whatever happened to the draft.
#[tokio::test]
async fn whoever_only_reads_issues_nothing() {
    let mut it = setup().await;
    let issued = it.issue().await;
    let reader = it.company.invite(&mut it.app, "conta", "reader").await;
    for draft in [
        it.company.draft(&mut it.app).await,
        issued.id,
        Uuid::now_v7(),
    ] {
        let request = IssueRequest {
            session: &reader,
            ..it.company.request(draft, "")
        };
        let result = it.issuer.issue(request).await;
        assert!(matches!(result, Err(IssueError::NotAllowed)), "{result:?}");
    }
}

/// Each line of a note looks for what the others took of it. It read all of the lines of all of them, so a note of 1000 lines
/// took seconds with the series held.
#[tokio::test]
async fn a_long_note_reads_each_line_only_for_itself() {
    let mut it = setup().await;
    let credits = it.company.add_series(&mut it.app, "NC", "N").await;
    let mut read = Vec::new();
    for count in [50, 200] {
        let (company, invoice) = (it.company.clone(), Uuid::now_v7());
        let sale = format!(
            "insert into drafts (company_id, id, series_id, customer_id)
                 values ('{0}', '{invoice}', '{1}', '{2}');
             insert into draft_lines (company_id, draft_id, line_number, product_id, quantity, unit_price,
                     vat_category, vat_percent)
                 select '{0}', '{invoice}', n, '{3}', 10, 10, 'NOR', 23 from generate_series(1, {count}) n",
            company.id, company.series[0], company.customer, company.product
        );
        company.run(&mut it.app, &sale).await.unwrap();
        it.try_issue(invoice).await.unwrap();
        let lines: Vec<(u16, &str, &str)> = (1..=count).map(|line| (line, "1", "10")).collect();
        for _ in 0..3 {
            let note = company.note(&mut it.app, credits, invoice, &lines).await;
            it.try_issue(note).await.unwrap();
        }
        let note = company.note(&mut it.app, credits, invoice, &lines).await;
        let mut admin = it.server.connect(ADMIN).await;
        admin.execute("vacuum analyze").await.unwrap();
        admin.execute(TELL_WHAT_IT_READ).await.unwrap();
        let pool = it.server.pool_of(APP, 1).await;
        let keys = Keys::from([(1, it.signing.key())]);
        let issuer = Issuer::new(pool.clone(), keys, it.signing.program(), producer());
        let issuer = issuer.await.unwrap();
        let before = it.rows_read_by(&pool).await;
        let check = issuer.check_draft(company.id, &company.ana, note).await;
        assert_eq!(check.unwrap().problems, []);
        read.push(it.rows_read_by(&pool).await - before);
    }
    // Four times the lines, and not sixteen times the rows.
    assert!(read[1] < read[0] * 6, "{read:?}");
}
