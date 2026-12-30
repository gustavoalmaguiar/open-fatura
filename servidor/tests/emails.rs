// SPDX-License-Identifier: AGPL-3.0-or-later
//! Where a customer receives documents by email, and whether they accepted it.
#![allow(clippy::unwrap_used)]

mod common;

use common::{ADMIN, APP, Company, Setup, setup};
use open_fatura_servidor::{
    AcceptedBy, CannotSend, CustomerEmail, EmailContent, ExportRequest, IssueError, Period,
    RecordError, Session,
};
use sqlx::Executor;
use std::sync::Arc;
use uuid::Uuid;

const ADDRESS: &str = "faturas@cliente.example";

fn content(email: Option<&str>, accepted_by: Option<AcceptedBy>) -> EmailContent {
    EmailContent {
        email: email.map(Into::into),
        accepted_by,
    }
}

type Saved = Result<CustomerEmail, RecordError<CustomerEmail>>;

async fn save_as(
    it: &Setup,
    session: &Session,
    revision: Option<i64>,
    content: &EmailContent,
) -> Saved {
    let (company, customer) = (it.company.id, it.company.customer);
    it.issuer
        .save_customer_email(company, session, customer, revision, content)
        .await
}

async fn save(it: &Setup, revision: Option<i64>, content: &EmailContent) -> Saved {
    save_as(it, &it.company.ana, revision, content).await
}

async fn read(it: &Setup) -> CustomerEmail {
    let (company, session) = (it.company.id, &it.company.ana);
    let email = it
        .issuer
        .customer_email(company, session, it.company.customer);
    email.await.unwrap()
}

/// What each change says, the last one first.
async fn history(it: &Setup) -> Vec<(i64, String, Option<String>, Option<AcceptedBy>)> {
    let (company, session) = (it.company.id, &it.company.ana);
    let (mut after, mut found) = (None::<String>, Vec::new());
    loop {
        let page = it
            .issuer
            .customer_email_changes(company, session, it.company.customer, after.as_deref(), 2)
            .await
            .unwrap();
        let changes = page.items.into_iter();
        found.extend(changes.map(|it| {
            let EmailContent { email, accepted_by } = it.content;
            (it.revision, it.user_code, email, accepted_by)
        }));
        after = page.next;
        assert!(found.len() < 50, "the pages never end");
        if after.is_none() {
            return found;
        }
    }
}

/// The agreements have to be available (Decreto-Lei n.º 28/2019, article 14). With another address someone has to say
/// again that the customer accepted.
#[tokio::test]
async fn every_change_stays_with_who_made_it() {
    let mut it = setup().await;
    let rui = it.company.invite(&mut it.app, "rui", "member").await;
    let nothing = read(&it).await;
    assert_eq!(nothing, CustomerEmail::default());
    assert_eq!(history(&it).await, []);
    let revision = "select revision from customers";
    let before: i64 = it.company.get(&mut it.app, revision).await;

    let changes = [
        content(Some(ADDRESS), None),
        content(Some(ADDRESS), Some(AcceptedBy::Word)),
        content(Some("outro@cliente.example"), None),
        content(Some("outro@cliente.example"), Some(AcceptedBy::Contract)),
        content(Some("outro@cliente.example"), None),
        content(None, None),
        content(Some(ADDRESS), Some(AcceptedBy::Writing)),
    ];
    let mut expected = Vec::new();
    let mut last = None;
    for (at, change) in changes.iter().enumerate() {
        let (session, code) = [(&it.company.ana, "ana"), (&rui, "rui")][at % 2];
        let saved = save_as(&it, session, last, change).await.unwrap();
        assert_eq!(saved, read(&it).await);
        assert!(!saved.is_from_a_copy);
        let saved = saved.last.unwrap();
        assert_eq!(saved.revision, last.unwrap_or(0) + 1);
        assert_eq!((&saved.content, &*saved.user_code), (change, code));
        last = Some(saved.revision);
        let EmailContent { email, accepted_by } = change.clone();
        expected.insert(0, (saved.revision, code.to_string(), email, accepted_by));
    }
    assert_eq!(history(&it).await, expected);
    // Whoever has the record open can still save it.
    assert_eq!(it.company.get::<i64>(&mut it.app, revision).await, before);
}

/// Whoever doesn't get the answer asks again, and nobody saves over what they didn't see.
#[tokio::test]
async fn nobody_saves_over_what_they_did_not_see() {
    let it = setup().await;
    let first = content(Some(ADDRESS), Some(AcceptedBy::Word));
    let saved = save(&it, None, &first).await.unwrap();
    assert_eq!(save(&it, None, &first).await.unwrap(), saved);
    assert_eq!(save(&it, Some(1), &first).await.unwrap(), saved);
    let second = content(Some(ADDRESS), None);
    for unseen in [None, Some(0), Some(2)] {
        let result = save(&it, unseen, &second).await;
        let Err(RecordError::Changed(now)) = result else {
            panic!("{result:?}");
        };
        assert_eq!(*now, saved);
    }
    let taken_back = save(&it, Some(1), &second).await.unwrap();
    assert_eq!(save(&it, Some(1), &second).await.unwrap(), taken_back);
    // The one from before, by someone who didn't see that the customer took it back.
    let result = save(&it, Some(1), &first).await;
    assert!(matches!(result, Err(RecordError::Changed(_))), "{result:?}");
    assert_eq!(history(&it).await.len(), 2);
}

/// Whoever sends a document says which revision they saw. The same address and the same words aren't the same agreement, if
/// the customer took it back in between.
#[tokio::test]
async fn the_same_address_is_another_revision() {
    let it = setup().await;
    let agreed = content(Some(ADDRESS), Some(AcceptedBy::Word));
    let mut last = None;
    for (at, change) in [&agreed, &content(Some(ADDRESS), None), &agreed]
        .into_iter()
        .enumerate()
    {
        let saved = save(&it, last, change).await.unwrap();
        let revision = i64::try_from(at).unwrap() + 1;
        assert_eq!(saved.last.unwrap().revision, revision);
        last = Some(revision);
    }
    // Pressing the button without changing anything isn't another agreement, by whoever pressed it.
    let saved = save(&it, last, &agreed).await.unwrap();
    assert_eq!(saved.last.unwrap().revision, 3);
    assert_eq!(history(&it).await.len(), 3);
}

/// Each reason is another thing to do.
#[tokio::test]
async fn says_why_nothing_can_be_sent() {
    let it = setup().await;
    assert_eq!(read(&it).await.to_send(), Err(CannotSend::NoEmail));
    for (last, change, expected) in [
        (
            None,
            content(Some(ADDRESS), None),
            Err(CannotSend::NotAccepted),
        ),
        (
            Some(1),
            content(Some(ADDRESS), Some(AcceptedBy::Writing)),
            Ok((ADDRESS, 2)),
        ),
        (Some(2), content(None, None), Err(CannotSend::NoEmail)),
    ] {
        let saved = save(&it, last, &change).await.unwrap();
        assert_eq!(saved.to_send(), expected);
    }
}

/// Two people at the same time: one hears that it changed, and the history has no holes.
#[tokio::test]
async fn two_people_at_the_same_time() {
    let it = setup().await;
    for round in 0..5 {
        let last = (round > 0).then_some(round);
        let new = [0, 1].map(|who| format!("nome{round}{who}@cliente.example"));
        let [one, other] = new.map(|it| content(Some(&it), None));
        let (one, other) = tokio::join!(save(&it, last, &one), save(&it, last, &other));
        let done = usize::from(one.is_ok()) + usize::from(other.is_ok());
        assert_eq!(done, 1, "{one:?} {other:?}");
        let refused = [one, other].into_iter().find_map(Result::err).unwrap();
        assert!(matches!(refused, RecordError::Changed(_)), "{refused:?}");
        assert_eq!(read(&it).await.last.unwrap().revision, round + 1);
    }
}

/// Nobody adds another recipient or another header, not even without the application.
#[tokio::test]
async fn takes_only_one_address_in_each_customer() {
    let mut it = setup().await;
    for wrong in [
        "",
        "nome",
        "a@exemplo.pt, b@exemplo.pt",
        "a@exemplo.pt;b@exemplo.pt",
        "a@exemplo.pt\nBcc: b@exemplo.pt",
        "a@exemplo.pt\r\n",
        "Nome <a@exemplo.pt>",
        "joão@exemplo.pt",
        "a\0@exemplo.pt",
    ] {
        let result = save(&it, None, &content(Some(wrong), None)).await;
        let Err(RecordError::Invalid(problems)) = result else {
            panic!("{wrong:?} {result:?}");
        };
        let told = (problems[0].code.code(), problems[0].field);
        assert_eq!(
            (problems.len(), told),
            (1, ("invalid_email", Some("email")))
        );
        if wrong.contains('\0') {
            continue;
        }
        let id = it.company.customer;
        let wrong = wrong
            .replace('\n', "' || chr(10) || '")
            .replace('\r', "' || chr(13) || '");
        let add = format!(
            "insert into customer_emails (company_id, customer_id, revision, email)
                 values (current_company(), '{id}', 1, '{wrong}')"
        );
        let refused = it.company.run(&mut it.app, &add).await.unwrap_err();
        assert!(
            refused.to_string().contains("check constraint"),
            "{refused}"
        );
    }
    let result = save(&it, None, &content(None, Some(AcceptedBy::Word))).await;
    let Err(RecordError::Invalid(problems)) = result else {
        panic!("{result:?}");
    };
    assert_eq!(problems[0].code.code(), "required");
    assert_eq!(history(&it).await, []);
}

/// The application can add a change, and nothing else. Who and when come from the database.
#[tokio::test]
async fn what_was_agreed_never_changes() {
    let mut it = setup().await;
    save(&it, None, &content(Some(ADDRESS), Some(AcceptedBy::Word)))
        .await
        .unwrap();
    let id = it.company.customer;
    let add = |columns: &str, values: &str| {
        format!(
            "insert into customer_emails (company_id, customer_id, revision{columns})
                 values (current_company(), '{id}', {values})"
        )
    };
    for denied in [
        "update customer_emails set accepted_by = null".to_string(),
        "delete from customer_emails".to_string(),
        "truncate customer_emails".to_string(),
        add(", user_code", "2, 'rui'"),
        add(", at", "2, now()"),
        add(", restoration", "2, 9"),
        // It skips one, or goes in the place of another.
        add("", "3"),
        add("", "1"),
        add(", accepted_by", "2, 'word'"),
        add(", accepted_by, email", "2, 'guess', 'a@exemplo.pt'"),
    ] {
        let result = it.company.run(&mut it.app, &denied).await;
        assert!(result.is_err(), "{denied}");
    }
    // Not even whoever owns the tables.
    let mut admin = it.server.connect(ADMIN).await;
    for denied in [
        "update customer_emails set email = null, accepted_by = null",
        "delete from customer_emails",
        "truncate customer_emails",
    ] {
        assert!(admin.execute(denied).await.is_err(), "{denied}");
    }
    assert_eq!(history(&it).await.len(), 1);
}

/// The whole file of the year.
async fn saft(it: &Setup, year: &str) -> String {
    let path = it.server.folder().join("saft.xml");
    let request = ExportRequest {
        company: it.company.id,
        session: &it.company.chefe,
        period: Period::Year(year.parse().unwrap()),
        path: &path,
    };
    it.issuer.export_saft(request).await.unwrap();
    let file = std::fs::read(&path).unwrap();
    std::fs::remove_file(path).unwrap();
    String::from_utf8_lossy(&file).into_owned()
}

/// It's of the relation with the customer, and not of what was sold.
#[tokio::test]
async fn it_never_goes_to_a_document() {
    let mut it = setup().await;
    let draft = it.company.draft(&mut it.app).await;
    save(&it, None, &content(Some(ADDRESS), Some(AcceptedBy::Word)))
        .await
        .unwrap();
    let company = it.company.clone();
    let check = it.issuer.check_draft(company.id, &company.ana, draft).await;
    assert!(!format!("{:?}", check.unwrap()).contains(ADDRESS));
    let issued = it.try_issue(draft).await.unwrap();
    assert!(!serde_json::to_string(&issued).unwrap().contains(ADDRESS));
    saft(&it, &issued.date[..4]).await;
    // Everywhere else in the database, whatever the table is.
    let mut admin = it.server.connect(ADMIN).await;
    let tables = "select array_agg(c.oid::regclass::text) from pg_class c
        where c.relkind = 'r' and c.relnamespace = 'public'::regnamespace";
    let tables: Vec<String> = company.get(&mut admin, tables).await;
    let mut found = Vec::new();
    for table in tables {
        let count =
            format!("select count(*) from {table} t where to_jsonb(t)::text like '%{ADDRESS}%'");
        if company.get::<i64>(&mut admin, &count).await > 0 {
            found.push(table);
        }
    }
    assert_eq!(found, ["customer_emails"]);
}

/// Nobody finds who has an address by writing it, and the list doesn't have it.
#[tokio::test]
async fn a_search_does_not_look_in_it() {
    let it = setup().await;
    save(&it, None, &content(Some(ADDRESS), None))
        .await
        .unwrap();
    let (company, ana) = (it.company.id, &it.company.ana);
    for search in [ADDRESS, "faturas", "cliente.example"] {
        let found = it
            .issuer
            .list_customers(company, ana, Some(search), None, 10);
        let found = found.await.unwrap();
        assert!(!format!("{found:?}").contains(ADDRESS), "{search}");
        assert!(found.items.is_empty() || found.approximate, "{search}");
    }
    let all = it.issuer.list_customers(company, ana, None, None, 10).await;
    assert!(!format!("{:?}", all.unwrap()).contains(ADDRESS));
}

#[tokio::test]
async fn each_company_only_has_its_own() {
    let mut it = setup().await;
    save(&it, None, &content(Some(ADDRESS), None))
        .await
        .unwrap();
    let other = Company::another(&it.server, 1).await;
    let issuer = Arc::clone(&it.issuer);
    let new = content(Some("a@exemplo.pt"), None);
    for customer in [it.company.customer, Uuid::now_v7()] {
        let (company, ana) = (other.id, &other.ana);
        let asked = issuer.customer_email(company, ana, customer).await;
        assert!(matches!(asked, Err(IssueError::NotFound)), "{asked:?}");
        let asked = issuer.customer_email_changes(company, ana, customer, None, 5);
        let asked = asked.await;
        assert!(matches!(asked, Err(IssueError::NotFound)), "{asked:?}");
        for revision in [None, Some(1)] {
            let saved = issuer.save_customer_email(company, ana, customer, revision, &new);
            let saved = saved.await;
            let is_missing = matches!(saved, Err(RecordError::Other(IssueError::NotFound)));
            assert!(is_missing, "{saved:?}");
        }
    }
    let own = issuer.customer_email(other.id, &other.ana, other.customer);
    assert_eq!(own.await.unwrap(), CustomerEmail::default());
    let count = "select count(*) from customer_emails";
    assert_eq!(other.get::<i64>(&mut it.app, count).await, 0);
    assert_eq!(it.company.get::<i64>(&mut it.app, count).await, 1);
}

/// An accountant can see what was agreed.
#[tokio::test]
async fn whoever_only_reads_sees_it_and_changes_nothing() {
    let mut it = setup().await;
    let reader = it.company.invite(&mut it.app, "conta", "reader").await;
    let agreed = content(Some(ADDRESS), Some(AcceptedBy::Contract));
    save(&it, None, &agreed).await.unwrap();
    let (company, customer) = (it.company.id, it.company.customer);
    let seen = it.issuer.customer_email(company, &reader, customer).await;
    assert_eq!(seen.unwrap().last.unwrap().content, agreed);
    let changes = it
        .issuer
        .customer_email_changes(company, &reader, customer, None, 5);
    assert_eq!(changes.await.unwrap().items.len(), 1);
    let result = save_as(&it, &reader, Some(1), &content(None, None)).await;
    let is_refused = matches!(result, Err(RecordError::Other(IssueError::NotAllowed)));
    assert!(is_refused, "{result:?}");
    let add = format!(
        "insert into customer_emails (company_id, customer_id, revision)
             values (current_company(), '{customer}', 2)"
    );
    let mut app = it.server.connect(APP).await;
    assert!(it.company.run_as(&reader, &mut app, &add).await.is_err());
}
