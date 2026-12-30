// SPDX-License-Identifier: AGPL-3.0-or-later
//! Cancelling documents. The document stays as it was, and a new row says that it doesn't count.
#![allow(clippy::unwrap_used)]

mod common;

use common::{APP, Company, OWNER, Setup, assert_intact, cancellation_hash, message, setup};
use open_fatura_motor::saft::SaftError;
use open_fatura_servidor::{
    CancelRequest, Cancellation, Document, DocumentWarning as Warning, IssueError, Session,
};
use sqlx::{AssertSqlSafe, Executor};
use std::sync::Arc;
use std::time::Duration;
use tokio::task::JoinSet;
use uuid::Uuid;

const REASON: &str = "Cliente errado";
const LOGGED: &str = "select count(*) from audit_log where action = 'cancelled a document'";

impl Setup {
    async fn cancel(&self, document: &Document) -> Result<Cancellation, IssueError> {
        self.company.cancel(&self.issuer, document.id, REASON).await
    }

    /// The problems that checking the company finds. Both checking and asking for this document
    /// again have to stop the company.
    async fn stops_for(&self, document: &Document) -> Vec<String> {
        let again = self.issuer.issue(self.company.request(document.id, ""));
        assert!(matches!(again.await, Err(IssueError::Stopped)));
        assert!(self.is_stopped().await);
        let mut owner = self.server.connect(OWNER).await;
        let close = "update integrity_failures set closed_at = now(), report = 'Relatório' where closed_at is null";
        self.company.run(&mut owner, close).await.unwrap();
        assert!(!self.is_stopped().await);
        let problems = self.checker.verify(self.company.id).await.unwrap();
        assert!(self.is_stopped().await);
        problems
    }

    async fn count(&mut self, sql: &str) -> i64 {
        self.company.get(&mut self.app, sql).await
    }
}

/// AT, frequently asked questions 2763 and 2798.
#[tokio::test]
async fn cancels_a_document_without_changing_it() {
    let mut it = setup().await;
    let document = it.issue().await;
    let cancellation = it.cancel(&document).await.unwrap();
    assert_eq!(cancellation.company_id, it.company.id);
    assert_eq!(cancellation.document_id, document.id);
    assert_eq!(cancellation.user_code, "chefe");
    assert_eq!(cancellation.reason, REASON);
    assert!(cancellation.saved_at >= document.saved_at);
    assert!(cancellation.system_entry_date >= document.system_entry_date);
    assert_eq!(cancellation.system_entry_date.len(), 19);

    // Whoever asks for the document again has to know, because a copy has to say it's cancelled
    // (question 2764).
    let request = it.company.request(document.id, "");
    let again = it.issuer.issue(request).await.unwrap();
    assert!(again.document == document);
    assert_eq!(again.cancellation, Some(cancellation));

    // Nobody confirmed anything about an original that nobody had.
    let log = "select user_code || ': ' || (details ->> 'original') from audit_log
        where action = 'cancelled a document' and not details ? 'confirmed'";
    assert_eq!(
        it.company.get::<String>(&mut it.app, log).await,
        "chefe: nobody took it"
    );
    // The number isn't used again.
    assert_eq!(it.issue().await.document_number, "FT A/2");
    assert_intact(&it.server, &it.signing, 2).await;
    let problems = it.checker.verify(it.company.id).await.unwrap();
    assert_eq!(problems, Vec::<String>::new());
}

#[tokio::test]
async fn a_document_that_was_not_cancelled_says_so() {
    let mut it = setup().await;
    let cancelled = it.issue().await;
    let normal = it.issue().await;
    it.cancel(&cancelled).await.unwrap();
    let request = it.company.request(normal.id, "");
    assert_eq!(it.issuer.issue(request).await.unwrap().cancellation, None);
}

/// Portaria n.º 302/2016, annex I, 4.1.4.3.3. A cancellation can't be corrected, and one that
/// doesn't fit would block the file of the whole period.
#[tokio::test]
async fn the_reason_has_to_fit_in_saft() {
    let mut it = setup().await;
    let document = it.issue().await;
    let too_long = "é".repeat(51);
    for reason in [
        "", "   ", "\t\n", "\u{a0}", "a\u{1}", "a\0", "\u{ffff}", &too_long,
    ] {
        let result = it.company.cancel(&it.issuer, document.id, reason).await;
        assert!(
            matches!(
                result,
                Err(IssueError::Invalid(SaftError::InvalidField("Reason")))
            ),
            "{reason:?}"
        );
    }
    assert_eq!(it.count("select count(*) from cancellations").await, 0);
    let longest = "é".repeat(50);
    for reason in ["?", " Engano\n", "<&>", "☕", &longest] {
        let document = it.issue().await;
        let result = it.company.cancel(&it.issuer, document.id, reason).await;
        assert_eq!(result.unwrap().reason, reason);
    }
}

/// The lists of the engine can change after a document was issued. That's not a reason to keep it.
#[tokio::test]
async fn cancels_a_document_that_could_not_be_issued_today() {
    let mut it = setup().await;
    let draft = it.company.draft(&mut it.app).await;
    let change = "update draft_lines set vat_category = 'ISE', vat_percent = 0,
        exemption_code = 'M07'";
    it.company.run(&mut it.app, change).await.unwrap();
    let mut document = it.try_issue(draft).await.unwrap();
    // M26 was only valid until the start of 2024.
    for line in &mut document.lines {
        line.exemption_code = Some("M26".into());
    }
    let change = "with lines as (update document_lines set exemption_code = 'M26')
        update documents set net = net";
    it.tamper(change).await;
    it.replace(&mut document).await;
    assert!(it.cancel(&document).await.is_ok());
}

#[tokio::test]
async fn only_administrators_cancel() {
    let mut it = setup().await;
    let document = it.issue().await;
    let other = Company::another(&it.server, 1).await;
    let admin = it.company.admin;
    let as_user = |session: &Session| Company {
        chefe: session.clone(),
        ..it.company.clone()
    };
    let member = as_user(&it.company.ana);
    let result = member.cancel(&it.issuer, document.id, REASON).await;
    assert!(matches!(result, Err(IssueError::NotAllowed)));
    let nobody = Session::parse(&"0".repeat(64)).unwrap();
    let result = as_user(&other.chefe)
        .cancel(&it.issuer, document.id, REASON)
        .await;
    assert!(matches!(result, Err(IssueError::UnknownUser)));
    let result = as_user(&nobody)
        .cancel(&it.issuer, document.id, REASON)
        .await;
    assert!(matches!(result, Err(IssueError::SignedOut)));
    for (change, undo, expected) in [
        ("removed_at = now()", "removed_at = null", "unknown"),
        ("role = 'member'", "role = 'admin'", "not allowed"),
    ] {
        let update = |change| format!("update memberships set {change} where user_id = '{admin}'");
        it.as_owner(&update(change)).await;
        let result = it.cancel(&document).await;
        match expected {
            "unknown" => assert!(matches!(result, Err(IssueError::UnknownUser))),
            _ => assert!(matches!(result, Err(IssueError::NotAllowed))),
        }
        it.as_owner(&update(undo)).await;
    }
    assert!(it.cancel(&document).await.is_ok());
}

/// AT, frequently asked question 2764: the original can't stay with the customer.
#[tokio::test]
async fn someone_has_to_say_that_the_customer_has_no_original() {
    let mut it = setup().await;
    let document = it.issue().await;
    let company = it.company.clone();
    let of = |printed, recovered| CancelRequest {
        original_printed: printed,
        original_recovered: recovered,
        ..company.cancel_request(document.id, REASON)
    };
    // Whoever says that it left also has to say that it's back, even if nobody knew.
    let result = it.issuer.cancel(of(true, false)).await;
    assert!(matches!(result, Err(IssueError::OriginalNotRecovered)));
    let takes = company.takes_original(document.id);
    company.run(&mut it.app, &takes).await.unwrap();
    let result = it.issuer.cancel(of(true, false)).await;
    assert!(matches!(result, Err(IssueError::OriginalNotRecovered)));
    assert_eq!(it.count("select count(*) from cancellations").await, 0);
    assert_eq!(it.count(LOGGED).await, 0);
    it.issuer.cancel(of(true, true)).await.unwrap();
    let log = "select user_code || ': ' || (details ->> 'confirmed') from audit_log
        where action = 'cancelled a document' and not details ? 'original'";
    assert_eq!(
        company.get::<String>(&mut it.app, log).await,
        "chefe: the customer doesn't have the original"
    );
}

/// A backup from before the original left doesn't know about it, but the person does.
#[tokio::test]
async fn whoever_knows_that_the_original_left_is_heard() {
    let mut it = setup().await;
    let document = it.issue().await;
    let company = it.company.clone();
    let request = CancelRequest {
        original_printed: true,
        original_recovered: true,
        ..company.cancel_request(document.id, REASON)
    };
    it.issuer.cancel(request).await.unwrap();
    let log = "select (details ->> 'confirmed') || ', ' || (details ->> 'original') from audit_log
        where action = 'cancelled a document'";
    assert_eq!(
        company.get::<String>(&mut it.app, log).await,
        "the customer doesn't have the original, not in this log"
    );
}

/// Someone has the page to cancel it open, and saw that nobody had the original. Meanwhile someone else takes it.
#[tokio::test]
async fn nobody_cancels_under_an_original_that_they_did_not_see() {
    let mut it = setup().await;
    let document = it.issue().await;
    let company = it.company.clone();
    let unseen = company.cancel_request(document.id, REASON);
    // The other one has the document locked, and is about to have the original.
    let mut other = it.server.connect(APP).await;
    let takes = format!(
        "{}; select from lock_document('{}'); {}",
        company.begin(),
        document.id,
        company.takes_original(document.id)
    );
    other
        .execute(sqlx::raw_sql(AssertSqlSafe(takes)))
        .await
        .unwrap();
    let ends = async {
        tokio::time::sleep(Duration::from_secs(1)).await;
        other.execute("commit").await.unwrap();
    };
    let (result, ()) = tokio::join!(it.issuer.cancel(unseen), ends);
    assert!(
        matches!(result, Err(IssueError::OriginalWasPrinted)),
        "{result:?}"
    );
    // Saying that it came back changes nothing: this person was never asked.
    let recovered = CancelRequest {
        original_recovered: true,
        ..unseen
    };
    let result = it.issuer.cancel(recovered).await;
    assert!(matches!(result, Err(IssueError::OriginalWasPrinted)));
    assert_eq!(it.count("select count(*) from cancellations").await, 0);

    let seen = CancelRequest {
        original_printed: true,
        ..recovered
    };
    let done = it.issuer.cancel(seen).await.unwrap();
    // The same request again gives what there is, whatever it saw.
    assert_eq!(it.issuer.cancel(unseen).await.unwrap(), done);
}

#[tokio::test]
async fn only_documents_of_the_company_can_be_cancelled() {
    let mut it = setup().await;
    let other = Company::another(&it.server, 1).await;
    let theirs = other.draft(&mut it.app).await;
    other.issue(&it.issuer, theirs).await.unwrap();
    let draft = it.company.draft(&mut it.app).await;
    for document in [theirs, draft, Uuid::now_v7()] {
        let result = it.company.cancel(&it.issuer, document, REASON).await;
        assert!(matches!(result, Err(IssueError::NotFound)));
    }
    let done = other.cancel(&it.issuer, theirs, REASON).await;
    assert_eq!(done.unwrap().document_id, theirs);
}

/// Two clicks, an answer that was lost, or two people with different reasons.
#[tokio::test(flavor = "multi_thread")]
async fn a_document_is_only_cancelled_once() {
    let mut it = setup().await;
    let document = it.issue().await;
    let first = it.cancel(&document).await.unwrap();
    let other_reason = it.company.cancel(&it.issuer, document.id, "Outro").await;
    assert_eq!(other_reason.unwrap(), first);

    let document = it.issue().await;
    let mut clicks = JoinSet::new();
    for number in 0..16 {
        let (issuer, company, id) = (Arc::clone(&it.issuer), it.company.clone(), document.id);
        clicks.spawn(async move { company.cancel(&issuer, id, &format!("R{number}")).await });
    }
    let results = clicks.join_all().await;
    let first = results[0].as_ref().unwrap();
    assert!(
        results
            .iter()
            .all(|result| result.as_ref().unwrap() == first)
    );
    assert_eq!(it.count("select count(*) from cancellations").await, 2);
    assert_eq!(it.count(LOGGED).await, 2);
}

/// Some documents are cancelled while others come out in the same series.
#[tokio::test(flavor = "multi_thread")]
async fn cancelling_and_issuing_do_not_get_in_each_others_way() {
    let mut it = setup().await;
    let mut tasks = JoinSet::new();
    for _ in 0..40 {
        let document = it.issue().await;
        let draft = it.company.draft(&mut it.app).await;
        let (issuer, company) = (Arc::clone(&it.issuer), it.company.clone());
        tasks.spawn(async move { company.issue(&issuer, draft).await.map(drop) });
        let (issuer, company) = (Arc::clone(&it.issuer), it.company.clone());
        tasks.spawn(async move { company.cancel(&issuer, document.id, REASON).await.map(drop) });
    }
    for result in tasks.join_all().await {
        result.unwrap();
    }
    assert_intact(&it.server, &it.signing, 80).await;
    assert_eq!(it.count("select count(*) from cancellations").await, 40);
    let problems = it.checker.verify(it.company.id).await.unwrap();
    assert_eq!(problems, Vec::<String>::new());
}

/// Decreto-Lei n.º 28/2019, article 11(2)(c).
#[tokio::test]
async fn a_changed_document_is_not_cancelled() {
    let mut it = setup().await;
    for change in [
        "update documents set customer_name = 'Outro' where number = 1",
        "update documents set gross = 29.17, net = 5.02 where number = 1",
        "update document_lines set quantity = 9 where line_number = 1 and document_id =
            (select id from documents where number = 1)",
    ] {
        it.company = Company::another(&it.server, 2).await;
        let document = it.issue().await;
        it.issue().await;
        it.tamper(change).await;
        let result = it.cancel(&document).await;
        assert!(matches!(result, Err(IssueError::Stopped)), "{change}");
        assert_eq!(it.count("select count(*) from cancellations").await, 0);
        assert!(it.is_stopped().await, "{change}");
    }
}

#[tokio::test]
async fn a_stopped_company_does_not_cancel() {
    let mut it = setup().await;
    let before = it.issue().await;
    let document = it.issue().await;
    let cancellation = it.cancel(&before).await.unwrap();
    let stop = "insert into integrity_failures (company_id, problem) select id, 'x' from companies";
    it.company.run(&mut it.app, stop).await.unwrap();
    let result = it.cancel(&document).await;
    assert!(matches!(result, Err(IssueError::Stopped)));
    // What was already done can still be seen.
    assert_eq!(it.cancel(&before).await.unwrap(), cancellation);
    let mut owner = it.server.connect(OWNER).await;
    let close = "update integrity_failures set closed_at = now(), report = 'Relatório'";
    it.company.run(&mut owner, close).await.unwrap();
    assert!(it.cancel(&document).await.is_ok());
}

/// Despacho n.º 8632/2014, 3.4.3. Otherwise SAF-T could say that a document was cancelled before it
/// was issued.
#[tokio::test]
async fn a_clock_that_is_behind_needs_confirmation() {
    let mut it = setup().await;
    let document = it.issue().await;
    it.tamper("update series set last_saved_at = now() + interval '1 hour' where code = 'A'")
        .await;
    let result = it.cancel(&document).await;
    assert!(matches!(
        result,
        Err(IssueError::NeedsConfirmation { warnings, .. }) if warnings == [Warning::ClockBehind]
    ));
    let confirming = |confirmed| CancelRequest {
        confirmed,
        ..it.company.cancel_request(document.id, REASON)
    };
    let other = it.issuer.cancel(confirming(&[Warning::FutureDate])).await;
    assert!(matches!(other, Err(IssueError::NeedsConfirmation { .. })));
    let done = it.issuer.cancel(confirming(&[Warning::ClockBehind])).await;
    assert!(done.is_ok());
    let log = "select count(*) from audit_log where user_code = 'chefe'
        and action = 'confirmed a clock that is behind'";
    assert_eq!(it.count(log).await, 1);
}

/// Once someone confirms a clock that is behind, the last document of the company can be older than
/// others. Each one is still compared with its own time.
#[tokio::test]
async fn a_document_is_not_cancelled_before_it_was_issued() {
    let mut it = setup().await;
    let first = it.issue().await;
    // As if the clock had been an hour ahead, and then it was corrected.
    let ahead = Document {
        saved_at: first.saved_at + 3600,
        ..first.clone()
    };
    it.tamper("update documents set saved_at = saved_at + interval '1 hour'")
        .await;
    it.replace(&mut ahead.clone()).await;
    let result = it.cancel(&first).await;
    assert!(matches!(
        result,
        Err(IssueError::NeedsConfirmation { warnings, .. }) if warnings == [Warning::ClockBehind]
    ));
}

/// The time is the one after waiting for the document, not the one in which it started waiting.
#[tokio::test]
async fn the_time_is_the_one_after_waiting() {
    let mut it = setup().await;
    let document = it.issue().await;
    let mut other = it.server.connect(OWNER).await;
    let lock = format!(
        "begin; set local open_fatura.company_id = '{}'; select from documents for update",
        it.company.id
    );
    other.execute(AssertSqlSafe(lock)).await.unwrap();
    let waiting = tokio::spawn({
        let (issuer, company) = (Arc::clone(&it.issuer), it.company.clone());
        async move { company.cancel(&issuer, document.id, REASON).await }
    });
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let now = "select extract(epoch from date_trunc('second', clock_timestamp()))::bigint";
    let before = it.count(now).await;
    other.execute("rollback").await.unwrap();
    assert!(waiting.await.unwrap().unwrap().saved_at >= before);
}

/// Despacho n.º 8632/2014, 1.9 and 3.3.6.
#[tokio::test]
async fn a_cancellation_outlives_who_made_it_and_the_series() {
    let mut it = setup().await;
    let first = it.issue().await;
    let second = it.issue().await;
    let close = "update series set closed_at = now() where code = 'A'";
    it.company.run(&mut it.app, close).await.unwrap();
    let cancellation = it.cancel(&first).await.unwrap();
    let leave = "update memberships set removed_at = now() where role = 'admin'";
    it.as_owner(leave).await;
    let request = it.company.request(first.id, "");
    let again = it.issuer.issue(request).await.unwrap();
    assert_eq!(again.cancellation, Some(cancellation));
    assert!(matches!(
        it.cancel(&second).await,
        Err(IssueError::UnknownUser)
    ));
    let problems = it.checker.verify(it.company.id).await.unwrap();
    assert_eq!(problems, Vec::<String>::new());
}

/// A cancellation that changes or goes away makes a document count again, or stop counting.
#[tokio::test]
async fn changed_cancellations_stop_the_company() {
    let mut it = setup().await;
    let changed = "FT A/1: the cancellation isn't the one that was saved";
    let gone = "FT A/1: the cancellation is gone";
    for (change, problem) in [
        ("update cancellations set reason = 'Outro'", changed),
        ("update cancellations set user_code = 'ana'", changed),
        (
            "update cancellations set system_entry_date = system_entry_date - interval '1 day'",
            changed,
        ),
        (
            "update cancellations set saved_at = saved_at - interval '1 day'",
            changed,
        ),
        (
            "update cancellations set content_hash = sha256('')",
            changed,
        ),
        // This one can't even be read as a number of seconds.
        ("update cancellations set saved_at = 'infinity'", changed),
        ("delete from cancellations", gone),
        // Only the log says it's another one.
        (
            "delete from audit_log where action = 'cancelled a document'",
            changed,
        ),
        (
            "update audit_log set details = details - 'content_hash'
             where action = 'cancelled a document'",
            changed,
        ),
        // The log still says that it was cancelled, although not how.
        (
            "with c as (delete from cancellations)
             update audit_log set details = details - 'content_hash'
             where action = 'cancelled a document'",
            gone,
        ),
    ] {
        it.company = Company::another(&it.server, 2).await;
        let document = it.issue().await;
        it.cancel(&document).await.unwrap();
        it.tamper(change).await;
        assert_eq!(it.stops_for(&document).await, [problem], "{change}");
    }
}

/// What was changed in one place can't keep the rest from being found.
#[tokio::test]
async fn an_empty_record_in_the_log_does_not_hide_other_changes() {
    let mut it = setup().await;
    let document = it.issue().await;
    it.issue().await;
    it.cancel(&document).await.unwrap();
    it.tamper("update documents set customer_name = 'Outro' where number = 1")
        .await;
    let empty = "insert into audit_log (company_id, action)
        select id, 'cancelled a document' from companies";
    it.tamper(empty).await;
    let problems = it.checker.verify(it.company.id).await.unwrap();
    // And it says what the second one is, and not only that something couldn't be read.
    let empty = Uuid::nil();
    let expected = [
        "FT A/1: the content isn't the one that was issued".to_string(),
        format!("the cancelled document {empty} is gone"),
    ];
    assert_eq!(problems, expected);
    assert!(it.is_stopped().await);
}

/// The same when the cancellations can't be read at all.
#[tokio::test]
async fn an_error_does_not_hide_other_changes() {
    let mut it = setup().await;
    it.issue().await;
    it.issue().await;
    it.tamper("update documents set customer_name = 'Outro' where number = 1")
        .await;
    let mut owner = it.server.connect(OWNER).await;
    let revoke = "revoke select on cancellations from open_fatura_checks";
    owner.execute(revoke).await.unwrap();
    let result = it.checker.verify(it.company.id).await;
    assert!(matches!(result, Err(IssueError::Database(_))));
    let grant = "grant select on cancellations to open_fatura_checks";
    owner.execute(grant).await.unwrap();
    assert!(it.is_stopped().await);
}

/// Nor when Postgres goes away in the meantime.
#[tokio::test]
async fn a_lost_connection_does_not_hide_other_changes() {
    let mut it = setup().await;
    it.issue().await;
    it.issue().await;
    it.tamper("update documents set customer_name = 'Outro' where number = 1")
        .await;
    // The check stops here, after it went through the documents.
    let mut admin = it.server.connect(common::ADMIN).await;
    let lock = "begin; lock table cancellations in access exclusive mode";
    admin.execute(lock).await.unwrap();
    let check = tokio::spawn({
        let (checker, company) = (Arc::clone(&it.checker), it.company.id);
        async move { checker.verify(company).await }
    });
    let mut other = it.server.connect(common::ADMIN).await;
    let kill = "select count(pg_terminate_backend(pid)) from pg_stat_activity
        where wait_event_type = 'Lock' and usename = 'open_fatura_checks'";
    while !check.is_finished() && it.company.get::<i64>(&mut other, kill).await == 0 {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(matches!(check.await.unwrap(), Err(IssueError::Database(_))));
    admin.execute("rollback").await.unwrap();
    assert!(it.is_stopped().await);
}

/// The hash has no secret, so anyone can work it out again. The log still has the original one.
#[tokio::test]
async fn a_new_hash_does_not_hide_a_changed_cancellation() {
    let mut it = setup().await;
    let first = it.issue().await;
    let second = it.issue().await;
    let cancellation = it.cancel(&first).await.unwrap();
    let mut changed = Cancellation {
        reason: "Outro".into(),
        ..cancellation.clone()
    };
    changed.content_hash = cancellation_hash(&changed);
    let Cancellation {
        reason,
        content_hash,
        ..
    } = &changed;
    it.tamper(&format!(
        "update cancellations set reason = '{reason}', content_hash = '\\x{content_hash}'"
    ))
    .await;
    let saved_another = "FT A/1: the cancellation isn't the one that was saved";
    assert_eq!(it.stops_for(&first).await, [saved_another]);

    // Moved to the other document, which was never cancelled.
    let mut moved = Cancellation {
        document_id: second.id,
        ..cancellation
    };
    moved.content_hash = cancellation_hash(&moved);
    let mut it = Setup { ..it };
    it.tamper(&format!(
        "update cancellations set document_id = '{}', reason = '{REASON}', content_hash = '\\x{}'",
        second.id, moved.content_hash
    ))
    .await;
    let mut owner = it.server.connect(OWNER).await;
    let close = "update integrity_failures set closed_at = now(), report = 'Relatório' where closed_at is null";
    it.company.run(&mut owner, close).await.unwrap();
    assert_eq!(it.stops_for(&second).await.len(), 1);
    assert_eq!(it.count("select count(*) from cancellations").await, 1);
}

/// Documents deleted from the end of a series leave no trace in it, if its last number and time go
/// back too. If one of them was cancelled, that stays.
#[tokio::test]
async fn a_cancellation_shows_that_its_document_is_gone() {
    let mut it = setup().await;
    let first = it.issue().await;
    // In another second, or the series would have the right time by chance.
    tokio::time::sleep(std::time::Duration::from_millis(1100)).await;
    let last = it.issue().await;
    it.cancel(&last).await.unwrap();
    it.tamper(&format!(
        "with l as (delete from document_lines where document_id in
             (select id from documents where number = 2)),
         s as (delete from document_sheets where document_id in (select id from documents where number = 2)),
         d as (delete from documents where number = 2)
         update series set last_number = 1, last_saved_at = to_timestamp({})
         where code = 'A'",
        first.saved_at
    ))
    .await;
    let problems = it.checker.verify(it.company.id).await.unwrap();
    assert_eq!(
        problems,
        [
            format!("the cancelled document {} is gone", last.id),
            format!(
                "the document {} was issued, and is gone. In all: 1",
                last.id
            ),
        ]
    );
    assert!(it.is_stopped().await);
}

/// Which session it was, and not only which person. The application doesn't choose it.
#[tokio::test]
async fn the_log_has_the_session_of_whoever_did_it() {
    let mut it = setup().await;
    let document = it.issue().await;
    it.cancel(&document).await.unwrap();
    let mut admin = it.server.connect(common::ADMIN).await;
    for (action, session) in [
        ("issued a document", &it.company.ana),
        ("cancelled a document", &it.company.chefe),
    ] {
        let right = format!(
            "select count(*) from audit_log l join sessions s on s.id = l.session_id
             where l.action = '{action}' and l.document_id = '{}'
                 and s.token_hash = '\\x{}'",
            document.id,
            common::hash_of(&session.expose())
        );
        assert_eq!(it.company.get::<i64>(&mut admin, &right).await, 1);
    }
    let forged =
        "insert into audit_log (company_id, action) select id, 'issued a document' from companies";
    let error = it.company.run(&mut it.app, forged).await.unwrap_err();
    assert!(message(error).contains("row-level security"));
    let forged = "insert into audit_log (company_id, action, session_id)
        select id, 'x', id from companies";
    let error = it.company.run(&mut it.app, forged).await.unwrap_err();
    assert!(message(error).contains("permission denied"));
}

/// What the application would get if it called the function by itself.
#[tokio::test]
async fn the_database_refuses_cancellations_out_of_place() {
    let mut it = setup().await;
    let cancelled = it.issue().await;
    let document = it.issue().await;
    let cancellation = it.cancel(&cancelled).await.unwrap();
    let new = Cancellation {
        document_id: document.id,
        ..cancellation.clone()
    };
    let save = |cancellation: &Cancellation, seconds: i64| {
        let json = serde_json::to_string(cancellation).unwrap();
        format!(
            "select cancel_document(jsonb_set('{json}', '{{saved_at}}',
                 to_jsonb(floor(extract(epoch from now()))::bigint + {seconds})))"
        )
    };
    let other_time = "the time isn't the one of this transaction";
    let not_admin = "only an administrator can cancel a document";
    let by = |code: &str| Cancellation {
        user_code: code.into(),
        ..new.clone()
    };
    let because = |reason: &str| Cancellation {
        reason: reason.into(),
        ..new.clone()
    };
    let nowhere = Cancellation {
        document_id: Uuid::now_v7(),
        ..new.clone()
    };
    for (cancellation, seconds, reason) in [
        (new.clone(), -60, other_time),
        (new.clone(), 60, other_time),
        (by("ana"), 0, not_admin),
        (by("nobody"), 0, not_admin),
        (because(" \n"), 0, "cancellations_say_why"),
        (because(""), 0, "cancellations_"),
        (because(&"a".repeat(51)), 0, "cancellations_reason_check"),
        (cancellation, 0, "cancellations_pkey"),
        (nowhere, 0, "cancellations_company_id_document_id_fkey"),
    ] {
        let sql = save(&cancellation, seconds);
        let error = it
            .company
            .run_as(&it.company.chefe, &mut it.app, &sql)
            .await
            .unwrap_err();
        let error = message(error);
        assert!(error.contains(reason), "expected {reason}, got {error}");
    }
    let leave = "update memberships set removed_at = {when} where role = 'admin'";
    let left = leave.replace("{when}", "now()");
    it.as_owner(&left).await;
    // With the session of someone who is still there. The one of who left isn't enough to ask.
    let error = it.company.run(&mut it.app, &save(&new, 0)).await;
    assert_eq!(message(error.unwrap_err()), not_admin);
    let back = leave.replace("{when}", "null");
    it.as_owner(&back).await;
    let stop = "insert into integrity_failures (company_id, problem) select id, 'x' from companies";
    it.company.run(&mut it.app, stop).await.unwrap();
    let error = it
        .company
        .run_as(&it.company.chefe, &mut it.app, &save(&new, 0))
        .await;
    assert_eq!(message(error.unwrap_err()), "the company is stopped");
    let mut owner = it.server.connect(OWNER).await;
    let close = "update integrity_failures set closed_at = now(), report = 'Relatório'";
    it.company.run(&mut owner, close).await.unwrap();
    it.company
        .run_as(&it.company.chefe, &mut it.app, &save(&new, 0))
        .await
        .map(drop)
        .unwrap();
    let next = it.issue().await;
    let takes = it.company.takes_original(next.id);
    it.company.run(&mut it.app, &takes).await.unwrap();
    let next = Cancellation {
        document_id: next.id,
        ..new
    };
    let chefe = &it.company.chefe;
    let error = it.company.run_as(chefe, &mut it.app, &save(&next, 0)).await;
    let said = message(error.unwrap_err());
    assert!(said.contains("nobody said where the original is"), "{said}");
}

/// Each function runs with the privileges of the owner of the tables.
#[tokio::test]
async fn other_accounts_cannot_cancel() {
    let it = setup().await;
    let mut admin = it.server.connect(common::ADMIN).await;
    admin.execute("create role other login").await.unwrap();
    let mut other = it.server.connect("other").await;
    for (function, call) in [
        ("cancel_document", "select cancel_document('{}')"),
        ("lock_document", "select lock_document(null)"),
        ("hold_document", "select hold_document(null)"),
    ] {
        let error = other.execute(call).await.unwrap_err();
        let expected = format!("permission denied for function {function}");
        assert_eq!(message(error), expected);
    }
}

/// The company of the transaction decides, and not the one in the cancellation.
#[tokio::test]
async fn a_company_never_cancels_for_another() {
    let mut it = setup().await;
    let document = it.issue().await;
    let cancellation = it.cancel(&document).await.unwrap();
    let theirs = it.issue().await;
    let other = Company::another(&it.server, 1).await;
    let forged = Cancellation {
        document_id: theirs.id,
        ..cancellation
    };
    let json = serde_json::to_string(&forged).unwrap();
    let sql = format!(
        "select cancel_document(jsonb_set('{json}', '{{saved_at}}',
             to_jsonb(floor(extract(epoch from now()))::bigint)))"
    );
    let mut app = it.server.connect(APP).await;
    let error = other
        .run_as(&other.chefe, &mut app, &sql)
        .await
        .unwrap_err();
    assert!(message(error).contains("cancellations_company_id_document_id_fkey"));
    let locked = format!("select issued is null from lock_document('{}')", theirs.id);
    assert!(other.get::<bool>(&mut app, &locked).await);
}
