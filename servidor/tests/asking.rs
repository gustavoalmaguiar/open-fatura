// SPDX-License-Identifier: AGPL-3.0-or-later
//! Who can ask for each thing about drafts, records and lists. Everything goes through a session.
#![allow(clippy::unwrap_used)]

mod common;

use common::{ADMIN, APP, Company, OWNER, Setup, hash_of, message, setup};
use open_fatura_servidor::{
    CustomerChoice, CustomerContent, DraftContent, DraftError, IssueError, LineContent,
    ProductContent, RecordError, SaveDraft, Session,
};
use serde_json::json;
use sqlx::{AssertSqlSafe, Executor};
use std::sync::Arc;
use std::time::Duration;
use tokio::time::sleep;
use uuid::Uuid;

const READS: [&str; 8] = [
    "open",
    "check",
    "list drafts",
    "list documents",
    "read a customer",
    "read a product",
    "list customers",
    "list products",
];

fn content(company: &Company) -> DraftContent {
    DraftContent {
        series_id: company.series[0],
        date: None,
        customer: CustomerChoice::FinalConsumer,
        paid: open_fatura_servidor::Paid::default(),
        corrects: None,
        lines: vec![LineContent::default()],
    }
}

fn customer() -> CustomerContent {
    CustomerContent {
        code: None,
        nif: None,
        name: Some("Outro".into()),
        address: None,
        city: None,
        postal_code: None,
        country: None,
        is_taxable_person: Some(None),
    }
}

fn product() -> ProductContent {
    ProductContent {
        code: None,
        kind: "S".into(),
        description: "Outra coisa".into(),
        unit: "h".into(),
        usual: None,
    }
}

/// Asks for everything about a draft and the records of a company, and says how each one went.
async fn ask(
    it: &Setup,
    company: &Company,
    session: &Session,
    draft: Uuid,
) -> Vec<(&'static str, Result<(), IssueError>)> {
    fn of_draft<T>(result: Result<T, DraftError>) -> Result<(), IssueError> {
        match result {
            Ok(_) => Ok(()),
            Err(DraftError::Other(error)) => Err(error),
            Err(error) => panic!("{error}"),
        }
    }
    fn of_record<T: std::fmt::Debug>(result: Result<T, RecordError<T>>) -> Result<(), IssueError> {
        match result {
            Ok(_) => Ok(()),
            Err(RecordError::Other(error)) => Err(error),
            Err(error) => panic!("{error}"),
        }
    }
    let (issuer, id, new) = (&it.issuer, company.id, Uuid::now_v7());
    let content = content(company);
    let save = |draft, revision| SaveDraft {
        company: id,
        session,
        draft,
        revision,
        content: &content,
    };
    let (person, thing) = (customer(), product());
    let created = issuer.create_customer(id, session, new, &person).await;
    let changed = issuer.change_customer(id, session, company.customer, 1, &person);
    let changed = changed.await;
    let made = issuer.create_product(id, session, new, &thing).await;
    let remade = issuer.change_product(id, session, company.product, 1, &thing);
    let remade = remade.await;
    vec![
        (
            "open",
            of_draft(issuer.open_draft(id, session, draft).await),
        ),
        (
            "check",
            of_draft(issuer.check_draft(id, session, draft).await),
        ),
        (
            "list drafts",
            issuer.list_drafts(id, session, None, 10).await.map(drop),
        ),
        (
            "read a customer",
            issuer
                .customer(id, session, company.customer)
                .await
                .map(drop),
        ),
        (
            "read a product",
            issuer.product(id, session, company.product).await.map(drop),
        ),
        (
            "list customers",
            issuer
                .list_customers(id, session, None, None, 10)
                .await
                .map(drop),
        ),
        (
            "list products",
            issuer
                .list_products(id, session, None, None, None, 10)
                .await
                .map(drop),
        ),
        (
            "list documents",
            issuer
                .list_documents(id, session, None, None, 10)
                .await
                .map(drop),
        ),
        ("create", of_draft(issuer.save_draft(save(new, None)).await)),
        (
            "save",
            of_draft(issuer.save_draft(save(draft, Some(1))).await),
        ),
        (
            "delete",
            of_draft(issuer.delete_draft(id, session, draft, 1).await),
        ),
        ("create a customer", of_record(created)),
        ("change a customer", of_record(changed)),
        ("create a product", of_record(made)),
        ("change a product", of_record(remade)),
    ]
}

/// The tables only ask for a session when there is something to show, so it's also asked for in a company
/// that has nothing.
#[tokio::test]
async fn whoever_cannot_be_there_gets_nothing() {
    let mut it = setup().await;
    let draft = it.company.draft(&mut it.app).await;
    let empty = Company::another(&it.server, 1).await;
    let nobody = Session::parse(&"0".repeat(64)).unwrap();
    let gone = it.company.invite(&mut it.app, "gone", "admin").await;
    let ended = it.company.invite(&mut it.app, "ended", "admin").await;
    let old = it.company.invite(&mut it.app, "old", "admin").await;
    let mut admin = it.server.connect(ADMIN).await;
    let change = format!(
        "update memberships set removed_at = now() where code = 'gone';
         update sessions set ended_at = now() where token_hash = '\\x{}';
         update sign_ins set must_change = true
             where user_id = (select user_id from memberships where code = 'old')",
        hash_of(&ended.expose())
    );
    admin.execute(AssertSqlSafe(change)).await.unwrap();
    let mut before = Vec::new();
    for company in [&it.company, &empty] {
        for table in ["drafts", "customers", "products", "given_codes"] {
            let count = format!("select count(*) from {table}");
            before.push(company.get::<i64>(&mut it.app, &count).await);
        }
    }
    let nothing = Uuid::now_v7();
    type Expected = fn(&IssueError) -> bool;
    let signed_out: Expected = |it| matches!(it, IssueError::SignedOut);
    let unknown: Expected = |it| matches!(it, IssueError::UnknownUser);
    let must_change: Expected = |it| matches!(it, IssueError::MustChangePassword);
    for (who, company, session, draft, is_expected) in [
        ("nobody", &it.company, &nobody, draft, signed_out),
        ("nobody", &empty, &nobody, nothing, signed_out),
        (
            "a session that ended",
            &it.company,
            &ended,
            draft,
            signed_out,
        ),
        ("a session that ended", &empty, &ended, nothing, signed_out),
        ("someone who left", &it.company, &gone, draft, unknown),
        ("an old password", &it.company, &old, draft, must_change),
        ("an old password", &empty, &old, nothing, must_change),
        (
            "someone of another company",
            &it.company,
            &empty.chefe,
            draft,
            unknown,
        ),
        (
            "someone of another company",
            &empty,
            &it.company.chefe,
            nothing,
            unknown,
        ),
    ] {
        for (what, result) in ask(&it, company, session, draft).await {
            let error = result.expect_err(what);
            assert!(is_expected(&error), "{who}, {what}: {error:?}");
        }
    }
    let mut after = Vec::new();
    for company in [&it.company, &empty] {
        for table in ["drafts", "customers", "products", "given_codes"] {
            let count = format!("select count(*) from {table}");
            after.push(company.get::<i64>(&mut it.app, &count).await);
        }
    }
    assert_eq!(before, after);
}

/// Such as an accountant. They see everything, and find out that they can't save before anything else.
#[tokio::test]
async fn whoever_only_reads_saves_nothing() {
    let mut it = setup().await;
    let draft = it.company.draft(&mut it.app).await;
    let reader = it.company.invite(&mut it.app, "conta", "reader").await;
    for (what, result) in ask(&it, &it.company, &reader, draft).await {
        match result {
            Ok(()) => assert!(READS.contains(&what), "{what}"),
            Err(IssueError::NotAllowed) => assert!(!READS.contains(&what), "{what}"),
            Err(error) => panic!("{what}: {error:?}"),
        }
    }
    let wrong = DraftContent {
        date: Some("0000-01-01".into()),
        ..content(&it.company)
    };
    let request = SaveDraft {
        company: it.company.id,
        session: &reader,
        draft,
        revision: Some(1),
        content: &wrong,
    };
    let result = it.issuer.save_draft(request).await;
    assert!(matches!(
        result,
        Err(DraftError::Other(IssueError::NotAllowed))
    ));
    // Neither if the application forgets to ask.
    let company = it.company.id;
    let series = it.company.series[0];
    for sql in [
        format!("insert into drafts (company_id, series_id) values ('{company}', '{series}')"),
        "update drafts set date = null".into(),
        "delete from drafts".into(),
        "select next_code('customer')".into(),
        format!("insert into given_codes (company_id, record) values ('{company}', 'product')"),
    ] {
        let result = it.company.run_as(&reader, &mut it.app, &sql).await;
        assert_eq!(
            message(result.unwrap_err()),
            "this person only reads",
            "{sql}"
        );
    }
}

/// Asks for each thing that saves something, and changes who asks while the request waits for someone
/// else. A statement only sees what was there before it started to wait.
async fn nothing_is_saved_after(change: &str, is_expected: fn(&IssueError) -> bool) {
    let mut it = setup().await;
    let series = it.company.series[0];
    let empty = Uuid::now_v7();
    let insert = format!(
        "insert into drafts (company_id, id, series_id) values ('{}', '{empty}', '{series}')",
        it.company.id
    );
    it.company.run(&mut it.app, &insert).await.unwrap();
    let draft = it.company.draft(&mut it.app).await;
    let mut busy = it.server.connect(ADMIN).await;
    let mut admin = it.server.connect(ADMIN).await;
    // Nobody locks these, so changing them only waits for their new code.
    let free = Uuid::now_v7();
    let others = format!(
        "insert into customers (company_id, id, code, name, address, city, postal_code, country)
             select company_id, '{free}', 'livre', name, address, city, postal_code, country
             from customers;
         insert into products (company_id, id, code, kind, description, unit)
             select company_id, '{free}', 'livre', kind, description, unit from products",
    );
    it.company.run(&mut it.app, &others).await.unwrap();
    for (number, what) in [
        "create",
        "save",
        "save without lines",
        "delete",
        "create a customer",
        "change a customer",
        "change the code of a customer",
        "create a product",
        "change a product",
        "change the code of a product",
    ]
    .into_iter()
    .enumerate()
    {
        let code = format!("p{number}");
        let session = it.company.invite(&mut it.app, &code, "member").await;
        // The new ones wait to know whether this one takes their code.
        let lock = format!(
            "begin; select from drafts where id = '{draft}' for update;
             select from customers where id = '{1}' for update;
             select from products where id = '{2}' for update;
             insert into customers (company_id, id, code, name, address, city, postal_code, country)
                 select company_id, '{0}', 'novo', name, address, city, postal_code, country
                 from customers where id = '{1}';
             insert into products (company_id, id, code, kind, description, unit)
                 select company_id, '{0}', 'novo', kind, description, unit
                 from products where id = '{2}'",
            Uuid::now_v7(),
            it.company.customer,
            it.company.product
        );
        busy.execute(sqlx::raw_sql(AssertSqlSafe(lock)))
            .await
            .unwrap();
        let (issuer, company, asks) = (Arc::clone(&it.issuer), it.company.clone(), session.clone());
        let asking = tokio::spawn(async move {
            fn of_draft<T>(result: Result<T, DraftError>) -> IssueError {
                match result.map(drop).unwrap_err() {
                    DraftError::Other(error) => error,
                    error => panic!("{error:?}"),
                }
            }
            fn of_record<T: std::fmt::Debug>(result: Result<T, RecordError<T>>) -> IssueError {
                match result.map(drop).unwrap_err() {
                    RecordError::Other(error) => error,
                    error => panic!("{error:?}"),
                }
            }
            let (id, new) = (company.id, Uuid::now_v7());
            // Without lines, only the draft itself asks who saves it.
            let without_lines = DraftContent {
                customer: CustomerChoice::Record(company.customer),
                lines: Vec::new(),
                ..content(&company)
            };
            let content = content(&company);
            let save = |draft, revision, content| SaveDraft {
                company: id,
                session: &asks,
                draft,
                revision,
                content,
            };
            let (person, thing) = (customer(), product());
            let (customer_id, product_id) = (company.customer, company.product);
            let (new_person, new_thing) = (
                CustomerContent {
                    code: Some("novo".into()),
                    ..customer()
                },
                ProductContent {
                    code: Some("novo".into()),
                    ..product()
                },
            );
            match what {
                "create" => of_draft(issuer.save_draft(save(new, None, &without_lines)).await),
                "save" => of_draft(issuer.save_draft(save(draft, Some(1), &content)).await),
                "save without lines" => of_draft(
                    issuer
                        .save_draft(save(empty, Some(1), &without_lines))
                        .await,
                ),
                "delete" => of_draft(issuer.delete_draft(id, &asks, draft, 1).await),
                "create a customer" => {
                    of_record(issuer.create_customer(id, &asks, new, &new_person).await)
                }
                "change a customer" => {
                    let result = issuer.change_customer(id, &asks, customer_id, 1, &person);
                    of_record(result.await)
                }
                "change the code of a customer" => {
                    let result = issuer.change_customer(id, &asks, free, 1, &new_person);
                    of_record(result.await)
                }
                "create a product" => {
                    of_record(issuer.create_product(id, &asks, new, &new_thing).await)
                }
                "change a product" => {
                    let result = issuer.change_product(id, &asks, product_id, 1, &thing);
                    of_record(result.await)
                }
                _ => {
                    let result = issuer.change_product(id, &asks, free, 1, &new_thing);
                    of_record(result.await)
                }
            }
        });
        let is_waiting = "select from pg_stat_activity
            where wait_event_type = 'Lock' and usename = 'open_fatura_app'";
        while admin.fetch_optional(is_waiting).await.unwrap().is_none() {
            assert!(!asking.is_finished(), "{what}");
            sleep(Duration::from_millis(10)).await;
        }
        let change = change
            .replace("{session}", &hash_of(&session.expose()))
            .replace("{code}", &code);
        admin.execute(AssertSqlSafe(change)).await.unwrap();
        busy.execute("rollback").await.unwrap();
        match asking.await {
            Ok(error) => assert!(is_expected(&error), "{what}: {error:?}"),
            Err(error) => panic!("{what}: {error}"),
        }
    }
    let same = "select (select count(*) from drafts where revision = 1 and not final_consumer)
        + (select count(*) from customers where name = 'Cliente de Exemplo' and revision = 1)
        + (select count(*) from products where description = 'Consultoria' and revision = 1)";
    assert_eq!(it.company.get::<i64>(&mut it.app, same).await, 6);
    let all = "select (select count(*) from drafts) + (select count(*) from customers)
        + (select count(*) from products)";
    assert_eq!(it.company.get::<i64>(&mut it.app, all).await, 6);
}

/// Someone signs out in another window while a request waits.
#[tokio::test]
async fn a_session_that_ends_in_the_middle_saves_nothing() {
    let end = "update sessions set ended_at = now() where token_hash = '\\x{session}'";
    nothing_is_saved_after(end, |it| matches!(it, IssueError::SignedOut)).await;
}

/// An administrator changes what someone can do while a request of theirs waits.
#[tokio::test]
async fn whoever_can_only_read_from_now_on_saves_nothing() {
    let change = "update memberships set role = 'reader' where code = '{code}'";
    nothing_is_saved_after(change, |it| matches!(it, IssueError::NotAllowed)).await;
}

/// Who wrote a draft comes from the session, whatever a request or the application says.
#[tokio::test]
async fn nobody_writes_in_the_name_of_someone_else() {
    let mut it = setup().await;
    let series = it.company.series[0];
    for field in ["created_by", "changed_by", "actor", "user", "deleted_by"] {
        for who in [
            json!({ "kind": "person", "name": "chefe" }),
            json!({ "kind": "service", "name": "Loja" }),
        ] {
            let mut request = json!({ "series_id": series });
            request[field] = who;
            assert!(serde_json::from_value::<DraftContent>(request).is_err());
        }
    }
    let draft = Uuid::now_v7();
    let insert = format!(
        "insert into drafts (company_id, id, series_id, created_by, created_by_kind, changed_by,
                 changed_by_kind)
             values ('{}', '{draft}', '{series}', 'chefe', 'person', 'Loja', 'service')",
        it.company.id
    );
    it.company.run(&mut it.app, &insert).await.unwrap();
    let writers = "select concat_ws(' ', created_by, created_by_kind, changed_by, changed_by_kind)
        from drafts";
    let found = it.company.get::<String>(&mut it.app, writers).await;
    assert_eq!(found, "ana person ana person");
    let claim = "update drafts set changed_by = 'ana', changed_by_kind = 'service'";
    let chefe = it.company.chefe.clone();
    it.company.run_as(&chefe, &mut it.app, claim).await.unwrap();
    let found = it.company.get::<String>(&mut it.app, writers).await;
    assert_eq!(found, "ana person chefe person");
}

/// Any other account needs a person, even one that the rules of the application don't cover.
#[tokio::test]
async fn only_the_owner_of_the_tables_writes_drafts_without_a_session() {
    let mut it = setup().await;
    let draft = it.company.draft(&mut it.app).await;
    let mut admin = it.server.connect(ADMIN).await;
    let grants = "create role other login;
        grant select on drafts, series to other;
        grant insert, update on drafts to other;
        grant execute on function current_session to other";
    admin.execute(grants).await.unwrap();
    let (company, series) = (it.company.id, it.company.series[0]);
    let set = format!("begin; set local open_fatura.company_id = '{company}'");
    let new = format!(
        "insert into drafts (company_id, series_id, created_by, created_by_kind)
             values ('{company}', '{series}', 'ana', 'person')"
    );
    let change = "update drafts set changed_by = 'ana', changed_by_kind = 'person'";
    for role in ["other", ADMIN] {
        let mut writer = it.server.connect(role).await;
        for sql in [new.as_str(), change] {
            writer.execute(AssertSqlSafe(set.clone())).await.unwrap();
            let result = writer.execute(AssertSqlSafe(sql.to_string())).await;
            let error = message(result.unwrap_err());
            assert_eq!(error, "the session ended", "{role}: {sql}");
            writer.execute("rollback").await.unwrap();
        }
        it.company.run(&mut writer, change).await.unwrap();
    }
    let mut owner = it.server.connect(OWNER).await;
    owner.execute(AssertSqlSafe(set)).await.unwrap();
    owner
        .execute("update drafts set changed_by = null, changed_by_kind = null")
        .await
        .unwrap();
    owner.execute("commit").await.unwrap();
    let nobody = format!("select changed_by is null from drafts where id = '{draft}'");
    assert!(it.company.get::<bool>(&mut it.app, &nobody).await);
}

/// A page that comes back to a draft that is gone can say who to ask.
#[tokio::test]
async fn whoever_deleted_a_draft_is_kept() {
    let mut it = setup().await;
    let deleted = it.company.draft(&mut it.app).await;
    let issued = it.company.draft(&mut it.app).await;
    let (id, chefe) = (it.company.id, it.company.chefe.clone());
    it.issuer
        .delete_draft(id, &chefe, deleted, 1)
        .await
        .unwrap();
    it.try_issue(issued).await.unwrap();
    for (draft, who) in [(deleted, "ana chefe"), (issued, "ana ana")] {
        let kept = format!(
            "select created_by || ' ' || deleted_by from deleted_drafts where id = '{draft}'"
        );
        assert_eq!(it.company.get::<String>(&mut it.app, &kept).await, who);
    }
}

/// These say something about a company, so they also ask who wants to know.
#[tokio::test]
async fn what_happened_to_a_draft_needs_a_session() {
    let mut it = setup().await;
    let draft = it.company.draft(&mut it.app).await;
    let delete = "delete from drafts";
    it.company.run(&mut it.app, delete).await.unwrap();
    let mut app = it.server.connect(APP).await;
    for sql in [
        format!("select draft_fate('{draft}')"),
        // It never existed, and that is also an answer.
        format!("select draft_fate('{}')", Uuid::now_v7()),
        "select from deleted_drafts".into(),
        "select next_code('customer')".into(),
    ] {
        let begin = format!(
            "begin; set local open_fatura.company_id = '{}'",
            it.company.id
        );
        app.execute(AssertSqlSafe(begin)).await.unwrap();
        let result = app.execute(AssertSqlSafe(sql.clone())).await;
        assert_eq!(message(result.unwrap_err()), "the session ended", "{sql}");
        app.execute("rollback").await.unwrap();
    }
}
