// SPDX-License-Identifier: AGPL-3.0-or-later
//! A copy of the database that was put back (Despacho n.º 8632/2014, 2.5.1 and 3.1.3).
#![allow(clippy::unwrap_used)]

mod common;

use common::made_up::made_up;
use common::{ADMIN, APP, OWNER, Setup, dump, hash_of, put_back, setup};
use open_fatura_servidor::{
    Access, AccessError, CannotSend, DocumentWarning, EmailAnswer, EmailContent, IssueError,
    RecordError, Restored, RestoredCopy, Session, SessionLimits, is_same_database, migrate_copy,
    restorations, series_in_use, use_restored_copy,
};
use sqlx::{AssertSqlSafe, Connection, Executor};

async fn is_same(it: &Setup) -> bool {
    let mut owner = it.server.connect(OWNER).await;
    is_same_database(&mut owner).await.unwrap()
}

async fn use_it(it: &Setup, before: i32) -> Option<Restored> {
    let mut owner = it.server.connect(OWNER).await;
    let copy = RestoredCopy {
        company: it.company.id,
        done_by: "Quem gere",
        administrator: &format!("chefe-{}", it.company.id),
        before,
        looks_original: false,
    };
    use_restored_copy(&mut owner, copy).await.unwrap()
}

/// Over the same database, as whoever is in a hurry does it. The connections that were open go on.
#[tokio::test]
async fn a_copy_never_issues_a_number_again() {
    let mut it = setup().await;
    assert_eq!(it.issue().await.number, 1);
    let mut app = it.server.connect(APP).await;
    let draft = it.company.draft(&mut app).await;
    let file = dump(&it, "copy");
    assert_eq!(it.issue().await.number, 2);
    assert!(is_same(&it).await);
    put_back(&it, &file, &["--clean", "--dbname", "open_fatura"]);
    assert!(!is_same(&it).await);

    // With the session that came in the copy, and also without needing one.
    let refused = it.try_issue(draft).await;
    assert!(matches!(refused, Err(IssueError::SignedOut)), "{refused:?}");
    let mut admin = it.server.connect(ADMIN).await;
    for table in [
        "documents",
        "cancellations",
        "receipts",
        "receipt_cancellations",
        "sessions",
    ] {
        let insert = AssertSqlSafe(format!("insert into {table} default values"));
        let refused = admin.execute(insert).await.unwrap_err();
        let rule = refused.as_database_error().unwrap().constraint();
        assert_eq!(rule, Some("restored_copy"), "{table}");
    }

    let mut owner = it.server.connect(OWNER).await;
    let used = series_in_use(&mut owner, it.company.id).await.unwrap();
    assert_eq!(used.iter().map(|it| it.last_number).max(), Some(1));
    assert!(
        used.iter()
            .all(|it| it.last_at.is_some() == (it.last_number > 0))
    );
    let restored = use_it(&it, 0).await.unwrap();
    assert_eq!((restored.number, restored.closed), (1, used));
    assert!(is_same(&it).await);
    let left = series_in_use(&mut owner, it.company.id).await.unwrap();
    assert!(left.is_empty());
    // Whoever asks again changes nothing.
    assert!(use_it(&it, 0).await.is_none());
    let count = restorations(&mut owner, it.company.id).await.unwrap();
    assert_eq!(count, 1);
}

/// Nobody who had left comes back in, and nobody with a password that changed since then.
#[tokio::test]
async fn nobody_comes_in_with_what_the_copy_brings_back() {
    let it = setup().await;
    let person = open_fatura_servidor::Invitation {
        user_code: "outra",
        name: "Outra",
        role: open_fatura_servidor::Role::Member,
    };
    let pool = it.server.pool(APP).await;
    let access = Access::new(pool, SessionLimits::default()).await.unwrap();
    let invited = access
        .invite(it.company.id, &it.company.chefe, person)
        .await;
    let code = invited.unwrap().code;
    // Someone with a password of their own.
    let rita = open_fatura_servidor::Invitation {
        user_code: "rita",
        name: "Rita",
        role: open_fatura_servidor::Role::Member,
    };
    let invited = access.invite(it.company.id, &it.company.chefe, rita).await;
    let password = made_up("right");
    access
        .join(&invited.unwrap().code, "rita", password)
        .await
        .unwrap();
    access.sign_in("rita", password).await.unwrap();
    let file = dump(&it, "copy");
    put_back(&it, &file, &["--clean", "--dbname", "open_fatura"]);
    let pool = it.server.pool(APP).await;
    let access = Access::new(pool, SessionLimits::default()).await.unwrap();
    // Not even before someone uses the copy, when the old password is still there.
    let login = format!("chefe-{}", it.company.id);
    let about = access.session(&it.company.ana).await;
    assert!(matches!(about, Err(AccessError::SignedOut)), "{about:?}");
    let entered = access.sign_in("rita", password).await;
    assert!(
        matches!(entered, Err(AccessError::RestoredCopy)),
        "{entered:?}"
    );
    let codes = "select count(*) from access_codes where used_at is null";
    let mut admin = it.server.connect(ADMIN).await;
    let left: i64 = sqlx::query_scalar(codes)
        .fetch_one(&mut admin)
        .await
        .unwrap();
    assert_eq!(left, 1);
    let restored = use_it(&it, 0).await.unwrap();
    // Only the new one.
    let left: i64 = sqlx::query_scalar(codes)
        .fetch_one(&mut admin)
        .await
        .unwrap();
    assert_eq!(left, 1);
    let old = access.join(&code, "outra", made_up("right")).await;
    assert!(matches!(old, Err(AccessError::InvalidCode)), "{old:?}");
    for session in [&it.company.ana, &it.company.chefe] {
        let about = access.session(session).await;
        assert!(matches!(about, Err(AccessError::SignedOut)), "{about:?}");
    }
    let entered = access.sign_in("rita", password).await;
    assert!(
        matches!(entered, Err(AccessError::WrongCredentials)),
        "{entered:?}"
    );
    access
        .recover(&restored.code, made_up("other"))
        .await
        .unwrap();
    access.sign_in(&login, made_up("other")).await.unwrap();
}

/// Each way of putting it back. What Postgres does by itself never looks like one.
#[tokio::test]
async fn a_database_knows_whether_it_is_a_copy() {
    let it = setup().await;
    let mut admin = it.server.connect(ADMIN).await;
    for change in [
        "vacuum full",
        "vacuum (freeze) this_database",
        "cluster this_database using this_database_pkey",
        "reindex table this_database",
    ] {
        admin.execute(change).await.unwrap();
        assert!(is_same(&it).await, "{change}");
    }
    // The rows only, where the identifiers stay the same.
    let file = dump(&it, "copy");
    admin.execute("truncate this_database").await.unwrap();
    assert!(!is_same(&it).await);
    let only = [
        "--data-only",
        "--table",
        "this_database",
        "--dbname",
        "open_fatura",
    ];
    put_back(&it, &file, &only);
    assert!(!is_same(&it).await);
    use_it(&it, 0).await.unwrap();
    assert!(is_same(&it).await);

    // Another database, made from this one.
    drop(admin);
    let mut other = it.server.connect_to("postgres", ADMIN).await;
    let close =
        "select pg_terminate_backend(pid) from pg_stat_activity where datname = 'open_fatura'";
    other.execute(close).await.unwrap();
    let clone = format!("create database cloned template open_fatura owner {OWNER}");
    other.execute(AssertSqlSafe(clone)).await.unwrap();
    let mut cloned = it.server.connect_to("cloned", OWNER).await;
    assert!(!is_same_database(&mut cloned).await.unwrap());
    // Another name changes nothing.
    other.execute(close).await.unwrap();
    other
        .execute("alter database open_fatura rename to renamed")
        .await
        .unwrap();
    let mut renamed = it.server.connect_to("renamed", OWNER).await;
    assert!(is_same_database(&mut renamed).await.unwrap());

    // Another timeline. A lower one only comes from `pg_upgrade`, and is written down.
    let mut admin = it.server.connect_to("renamed", ADMIN).await;
    let timeline = async |admin: &mut sqlx::PgConnection, number: i64| {
        let set = format!(
            "begin; create or replace function current_timeline() returns bigint language sql volatile
                 return {number}; commit"
        );
        admin.execute(AssertSqlSafe(set)).await.unwrap();
    };
    timeline(&mut admin, 2).await;
    assert!(!is_same_database(&mut renamed).await.unwrap());
    renamed
        .execute("select know_this_database()")
        .await
        .unwrap();
    timeline(&mut admin, 1).await;
    assert!(is_same_database(&mut renamed).await.unwrap());
    let keep = "select keep_lower_timeline()";
    assert!(
        sqlx::query_scalar::<_, bool>(keep)
            .fetch_one(&mut renamed)
            .await
            .unwrap()
    );
    timeline(&mut admin, 2).await;
    assert!(!is_same_database(&mut renamed).await.unwrap());
    let still: bool = sqlx::query_scalar(keep)
        .fetch_one(&mut renamed)
        .await
        .unwrap();
    assert!(!still);
}

/// An older copy forgets the times before it, and whoever kept them outside says how many there were.
#[tokio::test]
async fn every_time_counts() {
    let it = setup().await;
    let file = dump(&it, "copy");
    for (before, expected) in [(0, 1), (1, 2), (0, 1), (7, 8)] {
        put_back(&it, &file, &["--clean", "--dbname", "open_fatura"]);
        assert_eq!(use_it(&it, before).await.unwrap().number, expected);
    }
    // One made right after another time also counts, and knows the one before.
    let file = dump(&it, "after");
    put_back(&it, &file, &["--clean", "--dbname", "open_fatura"]);
    assert_eq!(use_it(&it, 0).await.unwrap().number, 9);
    for change in [
        "delete from restorations",
        "update restorations set number = 1",
    ] {
        let mut owner = it.server.connect(OWNER).await;
        assert!(
            it.company.run(&mut owner, change).await.is_err(),
            "{change}"
        );
    }
}

/// From before the database knew itself. Updating it isn't enough to use it.
#[tokio::test]
async fn an_old_copy_still_has_to_say_that_it_is_one() {
    let it = setup().await;
    let mut admin = it.server.connect(ADMIN).await;
    let before = "drop function is_same_database cascade; drop table this_database cascade;
        drop table restorations; drop function start_access_again; drop function know_this_database;
        drop function keep_lower_timeline; drop function current_timeline; drop function has_first_rows;
        drop function refuse_in_a_copy cascade; alter table drafts drop column is_from_a_copy;
        drop function is_still_same_database;
        delete from _sqlx_migrations where description in ('restored copies', 'ask once')";
    admin.execute(before).await.unwrap();
    let mut owner = it.server.connect(OWNER).await;
    migrate_copy(&mut owner).await.unwrap();
    assert!(!is_same(&it).await);
    assert_eq!(use_it(&it, 0).await.unwrap().number, 1);
    // In the same connection, the next one isn't a copy.
    admin.execute(before).await.unwrap();
    open_fatura_servidor::migrate(&mut owner).await.unwrap();
    assert!(is_same(&it).await);
}

/// The rule for real series refuses nothing that a company already had: the update passes over its series, and the daily
/// check finds nothing.
#[tokio::test]
async fn a_copy_from_before_the_rule_for_real_series_goes_on() {
    let mut it = setup().await;
    it.issue().await;
    let mut admin = it.server.connect(ADMIN).await;
    let yesterday = "alter table series drop constraint series_real_with_certificate;
        delete from _sqlx_migrations where description = 'real series'";
    admin.execute(sqlx::raw_sql(yesterday)).await.unwrap();
    let file = dump(&it, "yesterday");
    put_back(&it, &file, &["--clean", "--dbname", "open_fatura"]);
    let mut owner = it.server.connect(OWNER).await;
    let rule = "select exists (select from pg_constraint
        where conname = 'series_real_with_certificate' and conrelid = 'series'::regclass and convalidated)";
    assert!(!it.company.get::<bool>(&mut owner, rule).await);
    migrate_copy(&mut owner).await.unwrap();
    assert!(it.company.get::<bool>(&mut owner, rule).await);
    let company = it.company.id;
    assert!(it.checker.verify(company).await.unwrap().is_empty());
    assert_eq!(use_it(&it, 0).await.unwrap().number, 1);
    assert!(it.checker.verify(company).await.unwrap().is_empty());
}

/// It may be out already, with a number that this copy doesn't know.
#[tokio::test]
async fn a_draft_from_a_copy_waits_for_someone_to_confirm_it() {
    let it = setup().await;
    let mut app = it.server.connect(APP).await;
    let draft = it.company.draft(&mut app).await;
    let file = dump(&it, "copy");
    let written = format!("select revision || ' ' || changed_at from drafts where id = '{draft}'");
    let before: String = it.company.get(&mut app, &written).await;
    put_back(&it, &file, &["--clean", "--dbname", "open_fatura"]);
    let restored = use_it(&it, 0).await.unwrap();
    let access = Access::new(it.server.pool(APP).await, SessionLimits::default());
    let access = access.await.unwrap();
    access
        .recover(&restored.code, made_up("other"))
        .await
        .unwrap();
    let login = format!("chefe-{}", it.company.id);
    let session = access.sign_in(&login, made_up("other")).await.unwrap();
    let company = common::Company {
        ana: session.clone(),
        chefe: session,
        ..it.company.clone()
    };
    // When it was written is how anyone can tell whether it already went out.
    assert_eq!(company.get::<String>(&mut app, &written).await, before);
    let unmark = "update drafts set is_from_a_copy = false";
    assert!(company.run(&mut app, unmark).await.is_err());
    let new = company.add_series(&mut app, "FT", "NOVA").await;
    let choose = format!("update drafts set series_id = '{new}' where id = '{draft}'");
    company.run(&mut app, &choose).await.unwrap();

    let check = it.issuer.check_draft(company.id, &company.ana, draft).await;
    assert_eq!(check.unwrap().to_confirm, [DocumentWarning::FromACopy]);
    let refused = company.issue(&it.issuer, draft).await;
    let Err(IssueError::NeedsConfirmation { warnings, .. }) = refused else {
        panic!("{refused:?}");
    };
    assert_eq!(warnings, [DocumentWarning::FromACopy]);
    let issued = company
        .issue_confirming(&it.issuer, draft, &warnings)
        .await
        .unwrap();
    assert_eq!((issued.number, &*issued.document_number), (1, "FT NOVA/1"));
    let log = "select count(*) from audit_log where action = 'confirmed a draft from a copy'";
    assert_eq!(company.get::<i64>(&mut app, log).await, 1);
    // A new one has nothing to confirm.
    let draft = company.draft(&mut app).await;
    let choose = format!("update drafts set series_id = '{new}' where id = '{draft}'");
    company.run(&mut app, &choose).await.unwrap();
    assert_eq!(company.issue(&it.issuer, draft).await.unwrap().number, 2);
}

/// The customer may have taken it back after the copy was made, and nobody would know. Someone has to say that it's still
/// right, and only once.
#[tokio::test]
async fn an_email_from_a_copy_has_to_be_confirmed() {
    let it = setup().await;
    let mut app = it.server.connect(APP).await;
    let agreed = EmailContent {
        email: Some("faturas@cliente.example".into()),
        answer: Some(EmailAnswer::Word),
    };
    let (id, customer) = (it.company.id, it.company.customer);
    let save = async |session: &Session, revision| {
        it.issuer
            .save_customer_email(id, session, customer, revision, &agreed)
            .await
    };
    save(&it.company.ana, None).await.unwrap();
    let mut before = Vec::new();
    for time in 0..2 {
        let file = dump(&it, &format!("copy-{time}"));
        put_back(&it, &file, &["--clean", "--dbname", "open_fatura"]);
        let restored = use_it(&it, 0).await.unwrap();
        let access = Access::new(it.server.pool(APP).await, SessionLimits::default());
        let access = access.await.unwrap();
        let password = || made_up(["other", "third"][time]);
        access.recover(&restored.code, password()).await.unwrap();
        let login = format!("chefe-{id}");
        let session = access.sign_in(&login, password()).await.unwrap();

        let revision = i64::try_from(time).unwrap() + 1;
        let found = it.issuer.customer_email(id, &session, customer).await;
        let found = found.unwrap();
        assert!(found.is_from_a_copy);
        assert_eq!(found.to_send(), Err(CannotSend::FromACopy));
        assert_eq!(found.last.as_ref().unwrap().revision, revision);
        // Whoever saw nothing yet confirms nothing, even with the same content.
        for unseen in [None, Some(revision - 1)] {
            let result = save(&session, unseen).await;
            assert!(matches!(result, Err(RecordError::Changed(_))), "{result:?}");
        }
        let confirmed = save(&session, Some(revision)).await.unwrap();
        assert!(!confirmed.is_from_a_copy && confirmed.to_send().is_ok());
        let last = confirmed.last.as_ref().unwrap();
        assert_eq!((last.revision, &last.content), (revision + 1, &agreed));
        // The answer got lost.
        assert_eq!(save(&session, Some(revision)).await.unwrap(), confirmed);
        before.push(session);
    }
    let count = "select count(*) from customer_emails";
    let company = common::Company {
        ana: before.pop().unwrap(),
        ..it.company.clone()
    };
    assert_eq!(company.get::<i64>(&mut app, count).await, 3);
}

#[tokio::test]
async fn what_a_copy_prints_is_never_the_original() {
    let mut it = setup().await;
    let invoice = it.issue().await;
    let file = dump(&it, "copy");
    put_back(&it, &file, &["--clean", "--dbname", "open_fatura"]);
    use_it(&it, 0).await.unwrap();
    // The first PDF may already be with the customer.
    let mut app = it.server.connect(OWNER).await;
    let printed = format!(
        "select count(*) from audit_log where action = 'printed the original' and document_id = '{}'",
        invoice.id
    );
    assert_eq!(it.company.get::<i64>(&mut app, &printed).await, 1);
}

/// Two copies of the same day would give the same code to two series, and the ATCUD has it.
#[tokio::test]
async fn a_series_after_a_copy_has_another_code() {
    let it = setup().await;
    let mut owner = it.server.connect(OWNER).await;
    let series = |code| open_fatura_servidor::NewSeries {
        kind: "FT",
        code,
        validation_code: None,
        cash_vat: false,
        recovers_year: None,
    };
    let given = "select validation_code from series where code = ";
    let file = dump(&it, "copy");
    open_fatura_servidor::create_series(&mut owner, it.company.id, series("DEPOIS"))
        .await
        .unwrap();
    let first: String = it
        .company
        .get(&mut owner, &format!("{given}'DEPOIS'"))
        .await;
    put_back(&it, &file, &["--clean", "--dbname", "open_fatura"]);
    let mut owner = it.server.connect(OWNER).await;
    use_it(&it, 0).await.unwrap();
    open_fatura_servidor::create_series(&mut owner, it.company.id, series("NOVA"))
        .await
        .unwrap();
    let second: String = it.company.get(&mut owner, &format!("{given}'NOVA'")).await;
    assert!(first.starts_with("FORMACAOFT") && second.starts_with("FORMACAOFT"));
    assert_ne!(first, second);
}

/// Who is working is asked many times in a transaction, and whether this is a copy only once. The next transaction asks
/// again, and whatever is written always does.
#[tokio::test]
async fn what_was_seen_only_lasts_for_the_transaction() {
    let it = setup().await;
    let mut app = it.server.connect(APP).await;
    it.company.draft(&mut app).await;
    let mut admin = it.server.connect(ADMIN).await;
    let start = format!(
        "begin; select set_config('open_fatura.company_id', '{}', true),
             set_config('open_fatura.session', '{}', true); select session_code()",
        it.company.id,
        hash_of(&it.company.ana.expose())
    );
    app.execute(AssertSqlSafe(start.clone())).await.unwrap();
    // Someone puts the row back, as a copy does.
    let put_back = "update this_database set only_one = only_one";
    admin.execute(put_back).await.unwrap();
    assert!(!is_same(&it).await);
    app.execute("select session_code()").await.unwrap();
    for table in [
        "documents",
        "cancellations",
        "receipts",
        "receipt_cancellations",
        "sessions",
        "memberships",
    ] {
        let insert = AssertSqlSafe(format!("insert into {table} default values"));
        admin.execute("begin").await.unwrap();
        let seen = "set local open_fatura.same_database = 'yes'";
        admin.execute(seen).await.unwrap();
        let refused = admin.execute(insert).await.unwrap_err();
        let rule = refused.as_database_error().unwrap().constraint();
        assert_eq!(rule, Some("restored_copy"), "{table}");
        admin.execute("rollback").await.unwrap();
    }
    app.execute("commit").await.unwrap();
    // Whatever a person changes asks the table, whoever they are.
    for change in [
        "update customers set name = name",
        "update products set description = description",
        "update series set closed_at = now()",
        "insert into draft_lines select l.* from draft_lines l",
        "insert into drafts select (jsonb_populate_record(d, '{\"revision\": 1}')).* from drafts d",
        "update drafts set revision = revision",
        "delete from drafts",
        "delete from draft_lines",
        "select change_company(1, 'Loja', 'Rua', 'Lisboa', '1000-001', 'Europe/Lisbon')",
        "select invite(sha256('x'), 'nova', 'Nova', 'admin')",
    ] {
        let write = format!(
            "begin; set local open_fatura.same_database = 'yes';
             select set_config('open_fatura.company_id', '{}', true),
                 set_config('open_fatura.session', '{}', true); {change}",
            it.company.id,
            hash_of(&it.company.chefe.expose())
        );
        let refused = app.execute(AssertSqlSafe(write)).await.unwrap_err();
        let rule = refused.as_database_error().unwrap().constraint();
        assert_eq!(rule, Some("needs_a_session"), "{change}: {refused}");
        app.execute("rollback").await.unwrap();
    }
    let refused = app.execute(AssertSqlSafe(start)).await.unwrap_err();
    let rule = refused.as_database_error().unwrap().constraint();
    assert_eq!(rule, Some("needs_a_session"));
}

/// Each table asks who is working, so otherwise it would read this row dozens of times in each document.
#[tokio::test]
async fn issuing_seldom_asks_whether_it_is_a_copy() {
    let it = setup().await;
    let mut app = it.server.connect(APP).await;
    let draft = it.company.draft(&mut app).await;
    // It tells what it did when it closes, and that isn't issuing.
    app.close().await.unwrap();
    let mut admin = it.server.connect(ADMIN).await;
    tokio::time::sleep(std::time::Duration::from_millis(1500)).await;
    admin.execute("select pg_stat_reset()").await.unwrap();
    it.try_issue(draft).await.unwrap();
    // A connection can take ten seconds to tell what it did, and tells everything at once.
    let count = "select asked.seq_tup_read + coalesce(asked.idx_tup_fetch, 0)
        from pg_stat_user_tables asked, pg_stat_user_tables issued
        where asked.relname = 'this_database' and issued.relname = 'documents' and issued.n_tup_ins = 1";
    let start = std::time::Instant::now();
    let count: i64 = loop {
        let told = sqlx::query_scalar(count).fetch_optional(&mut admin).await;
        if let Some(count) = told.unwrap() {
            break count;
        }
        assert!(start.elapsed().as_secs() < 20, "nobody told");
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    };
    assert!((1..10).contains(&count), "{count}");
}
