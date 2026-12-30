// SPDX-License-Identifier: AGPL-3.0-or-later
//! Where a customer receives documents by email, and whether they accepted it.
#![allow(clippy::unwrap_used)]

mod common;

use common::{ADMIN, APP, Company, Setup, setup};
use open_fatura_servidor::{
    CannotSend, CustomerEmail, EmailAnswer, EmailContent, ErasedBecause, ExportRequest, IssueError,
    Period, RecordError, Session,
};
use std::sync::Arc;
use uuid::Uuid;

const ADDRESS: &str = "faturas@cliente.example";

/// Without an address there is no answer either.
fn content(email: Option<&str>, answer: EmailAnswer) -> EmailContent {
    EmailContent {
        email: email.map(Into::into),
        answer: email.map(|_| answer),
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
async fn history(it: &Setup) -> Vec<(i64, String, Option<String>, Option<EmailAnswer>)> {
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
            let EmailContent { email, answer } = it.content;
            (it.revision, it.user_code, email, answer)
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
        content(Some(ADDRESS), EmailAnswer::NotAsked),
        content(Some(ADDRESS), EmailAnswer::Word),
        content(Some("outro@cliente.example"), EmailAnswer::NotAsked),
        content(Some("outro@cliente.example"), EmailAnswer::Contract),
        content(Some("outro@cliente.example"), EmailAnswer::Refused),
        content(None, EmailAnswer::NotAsked),
        content(Some(ADDRESS), EmailAnswer::Writing),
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
        let EmailContent { email, answer } = change.clone();
        expected.insert(0, (saved.revision, code.to_string(), email, answer));
    }
    assert_eq!(history(&it).await, expected);
    // Whoever has the record open can still save it.
    assert_eq!(it.company.get::<i64>(&mut it.app, revision).await, before);
}

/// Whoever doesn't get the answer asks again, and nobody saves over what they didn't see.
#[tokio::test]
async fn nobody_saves_over_what_they_did_not_see() {
    let it = setup().await;
    let first = content(Some(ADDRESS), EmailAnswer::Word);
    let saved = save(&it, None, &first).await.unwrap();
    assert_eq!(save(&it, None, &first).await.unwrap(), saved);
    assert_eq!(save(&it, Some(1), &first).await.unwrap(), saved);
    let second = content(Some(ADDRESS), EmailAnswer::Refused);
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
    let agreed = content(Some(ADDRESS), EmailAnswer::Word);
    let mut last = None;
    for (at, change) in [
        &agreed,
        &content(Some(ADDRESS), EmailAnswer::Refused),
        &agreed,
    ]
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
            content(Some(ADDRESS), EmailAnswer::NotAsked),
            Err(CannotSend::NotAsked),
        ),
        (
            Some(1),
            content(Some(ADDRESS), EmailAnswer::Writing),
            Ok((ADDRESS, 2)),
        ),
        // They took it back.
        (
            Some(2),
            content(Some(ADDRESS), EmailAnswer::Refused),
            Err(CannotSend::Refused),
        ),
        (
            Some(3),
            content(None, EmailAnswer::NotAsked),
            Err(CannotSend::NoEmail),
        ),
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
        let [one, other] = new.map(|it| content(Some(&it), EmailAnswer::NotAsked));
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
        "-oQ@exemplo.pt",
        "a\0@exemplo.pt",
    ] {
        let result = save(&it, None, &content(Some(wrong), EmailAnswer::NotAsked)).await;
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
            "insert into customer_emails (company_id, customer_id, revision, answer, email)
                 values (current_company(), '{id}', 1, 'word', '{wrong}')"
        );
        let refused = it.company.run(&mut it.app, &add).await.unwrap_err();
        assert!(
            refused.to_string().contains("customer_emails_email_check"),
            "{refused}"
        );
    }
    // Whoever writes an address says what the customer answered, or that nobody asked.
    for (email, answer, field) in [
        (None, Some(EmailAnswer::Word), "email"),
        (Some(ADDRESS.to_string()), None, "answer"),
    ] {
        let result = save(&it, None, &EmailContent { email, answer }).await;
        let Err(RecordError::Invalid(problems)) = result else {
            panic!("{result:?}");
        };
        let told = (problems[0].code.code(), problems[0].field);
        assert_eq!((problems.len(), told), (1, ("required", Some(field))));
    }
    assert_eq!(history(&it).await, []);
}

/// The application can add a change and erase an address, and nothing else. Who and when come from the database.
#[tokio::test]
async fn what_was_agreed_never_changes() {
    let mut it = setup().await;
    let first = content(Some("errado@cliente.example"), EmailAnswer::NotAsked);
    save(&it, None, &first).await.unwrap();
    let agreed = content(Some(ADDRESS), EmailAnswer::Word);
    save(&it, Some(1), &agreed).await.unwrap();
    save(&it, Some(2), &content(None, EmailAnswer::NotAsked))
        .await
        .unwrap();
    let id = it.company.customer;
    let add = |columns: &str, values: &str| {
        format!(
            "insert into customer_emails (company_id, customer_id, revision{columns})
                 values (current_company(), '{id}', {values})"
        )
    };
    let change = |what: &str| format!("update customer_emails set {what} where revision = 1");
    let erase = "email = null, erased_because = 'never_accepted'";
    for denied in [
        "delete from customer_emails".to_string(),
        "truncate customer_emails".to_string(),
        add(", user_code", "4, 'rui'"),
        add(", at", "4, now()"),
        add(", restoration", "4, 9"),
        add(", erased_because", "4, 'never_accepted'"),
        // It skips one, or goes in the place of another.
        add("", "5"),
        add("", "1"),
        add(", answer", "4, 'word'"),
        add(", email", "4, 'a@exemplo.pt'"),
        add(", answer, email", "4, 'guess', 'a@exemplo.pt'"),
        change("answer = 'word'"),
        change("email = 'a@exemplo.pt'"),
        change("email = null"),
        change("erased_because = 'never_accepted'"),
        change("email = null, erased_because = 'i want to'"),
        change(&format!("{erase}, answer = 'word'")),
        change(&format!("{erase}, erased_by = 'rui'")),
        change(&format!("{erase}, erased_at = now()")),
        change(&format!("{erase}, at = now()")),
        // The customer accepted it.
        format!("update customer_emails set {erase} where revision = 2"),
        // There is nothing in this one, and it's the last.
        format!("update customer_emails set {erase} where revision = 3"),
    ] {
        let result = it.company.run(&mut it.app, &denied).await;
        assert!(result.is_err(), "{denied}");
    }
    // Not even whoever owns the tables, with a session of the company.
    let mut admin = it.server.connect(ADMIN).await;
    for denied in [
        change(&format!("{erase}, answer = 'word'")),
        change(&format!("{erase}, user_code = 'rui'")),
        format!("update customer_emails set {erase} where revision = 2"),
        "delete from customer_emails".to_string(),
        "truncate customer_emails".to_string(),
    ] {
        let result = it.company.run(&mut admin, &denied).await;
        assert!(result.is_err(), "{denied}");
    }
    // Who and when aren't the ones that someone writes.
    let forged = format!("{erase}, erased_by = 'rui', erased_at = '2020-01-01'");
    it.company.run(&mut admin, &change(&forged)).await.unwrap();
    let erased = "select count(*) from customer_emails
        where revision = 1 and email is null and answer = 'not_asked' and user_code = 'ana'
            and erased_by = 'ana' and erased_at > now() - interval '1 hour'";
    assert_eq!(it.company.get::<i64>(&mut it.app, erased).await, 1);
    assert_eq!(history(&it).await.len(), 3);
}

/// An address that proves nothing can't stay forever (RGPD, article 5(1)(e)), and what the customer accepted has to
/// (Decreto-Lei n.º 28/2019, article 14).
#[tokio::test]
async fn an_address_that_proves_nothing_can_be_erased() {
    let mut it = setup().await;
    let rui = it.company.invite(&mut it.app, "rui", "member").await;
    let reader = it.company.invite(&mut it.app, "conta", "reader").await;
    let erase = async |session: &Session, revision, because| {
        let (company, customer) = (it.company.id, it.company.customer);
        it.issuer
            .erase_customer_email(company, session, customer, revision, because)
            .await
    };
    let refused = |result: Result<(), RecordError<CustomerEmail>>| match result {
        Err(RecordError::Invalid(problems)) => problems[0].code.code(),
        result => panic!("{result:?}"),
    };
    let (mistake, other) = ("engano@cliente.example", "vizinho@cliente.example");
    let mut last = None;
    for (email, answer) in [
        (mistake, EmailAnswer::NotAsked),
        // The same one, written in another way.
        ("Engano@Cliente.example", EmailAnswer::Refused),
        (other, EmailAnswer::Word),
        (ADDRESS, EmailAnswer::Writing),
        (mistake, EmailAnswer::NotAsked),
    ] {
        let saved = save(&it, last, &content(Some(email), answer)).await;
        last = saved.unwrap().last.map(|it| it.revision);
    }
    use ErasedBecause::{NeverAccepted, WrongPerson};
    // In use, also in the changes from before.
    for revision in [1, 2, 5] {
        for because in [NeverAccepted, WrongPerson] {
            let result = erase(&it.company.ana, revision, because).await;
            assert_eq!(refused(result), "email_in_use", "{revision}");
        }
    }
    let now = content(Some("novo@cliente.example"), EmailAnswer::NotAsked);
    save(&it, last, &now).await.unwrap();
    for revision in [3, 4] {
        let result = erase(&it.company.ana, revision, NeverAccepted).await;
        assert_eq!(refused(result), "email_was_accepted");
    }
    let result = erase(&reader, 1, NeverAccepted).await;
    let is_refused = matches!(result, Err(RecordError::Other(IssueError::NotAllowed)));
    assert!(is_refused, "{result:?}");
    for unknown in [0, 7] {
        let result = erase(&rui, unknown, NeverAccepted).await;
        let is_missing = matches!(result, Err(RecordError::Other(IssueError::NotFound)));
        assert!(is_missing, "{result:?}");
    }
    let before = history(&it).await;
    // All of them at once, and twice changes nothing.
    for session in [&rui, &it.company.ana] {
        erase(session, 2, NeverAccepted).await.unwrap();
    }
    erase(&rui, 3, WrongPerson).await.unwrap();

    let (company, customer) = (it.company.id, it.company.customer);
    let page = it
        .issuer
        .customer_email_changes(company, &reader, customer, None, 50);
    let page = page.await.unwrap();
    let told: Vec<_> = page
        .items
        .iter()
        .map(|it| {
            let erased = it.erased.as_ref();
            let erased = erased.map(|it| (it.because, &*it.user_code));
            (it.revision, it.content.email.as_deref(), erased)
        })
        .collect();
    let mistake_is_gone = Some((NeverAccepted, "rui"));
    let expected = [
        (6, Some("novo@cliente.example"), None),
        (5, None, mistake_is_gone),
        (4, Some(ADDRESS), None),
        (3, None, Some((WrongPerson, "rui"))),
        (2, None, mistake_is_gone),
        (1, None, mistake_is_gone),
    ];
    assert_eq!(told, expected);
    // What the customer said, and who wrote it down, stays.
    for (before, now) in before.iter().zip(history(&it).await) {
        assert_eq!((before.0, &before.1, before.3), (now.0, &now.1, now.3));
    }
    assert_eq!(read(&it).await.last.unwrap().content, now);
    let left = format!(
        "select count(*) from customer_emails e
         where lower(to_jsonb(e)::text) similar to '%({mistake}|{other})%'"
    );
    assert_eq!(it.company.get::<i64>(&mut it.app, &left).await, 0);
}

/// Nobody erases what is of another company.
#[tokio::test]
async fn nobody_erases_in_another_company() {
    let it = setup().await;
    for (last, email) in [(None, "a@cliente.example"), (Some(1), ADDRESS)] {
        let content = content(Some(email), EmailAnswer::NotAsked);
        save(&it, last, &content).await.unwrap();
    }
    let other = Company::another(&it.server, 1).await;
    let erased = it.issuer.erase_customer_email(
        other.id,
        &other.ana,
        it.company.customer,
        1,
        ErasedBecause::NeverAccepted,
    );
    let erased = erased.await;
    let is_missing = matches!(erased, Err(RecordError::Other(IssueError::NotFound)));
    assert!(is_missing, "{erased:?}");
    assert!(history(&it).await.iter().all(|it| it.2.is_some()));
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
    save(&it, None, &content(Some(ADDRESS), EmailAnswer::Word))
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
    save(&it, None, &content(Some(ADDRESS), EmailAnswer::NotAsked))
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
    save(&it, None, &content(Some(ADDRESS), EmailAnswer::NotAsked))
        .await
        .unwrap();
    let other = Company::another(&it.server, 1).await;
    let issuer = Arc::clone(&it.issuer);
    let new = content(Some("a@exemplo.pt"), EmailAnswer::NotAsked);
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
    let agreed = content(Some(ADDRESS), EmailAnswer::Contract);
    save(&it, None, &agreed).await.unwrap();
    let (company, customer) = (it.company.id, it.company.customer);
    let seen = it.issuer.customer_email(company, &reader, customer).await;
    assert_eq!(seen.unwrap().last.unwrap().content, agreed);
    let changes = it
        .issuer
        .customer_email_changes(company, &reader, customer, None, 5);
    assert_eq!(changes.await.unwrap().items.len(), 1);
    let result = save_as(&it, &reader, Some(1), &content(None, EmailAnswer::NotAsked)).await;
    let is_refused = matches!(result, Err(RecordError::Other(IssueError::NotAllowed)));
    assert!(is_refused, "{result:?}");
    let add = format!(
        "insert into customer_emails (company_id, customer_id, revision)
             values (current_company(), '{customer}', 2)"
    );
    let mut app = it.server.connect(APP).await;
    assert!(it.company.run_as(&reader, &mut app, &add).await.is_err());
}
