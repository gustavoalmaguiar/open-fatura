// SPDX-License-Identifier: AGPL-3.0-or-later
//! What whoever makes the program gets to read of a company that is stopped. `everything.rs` also describes each thing
//! that the check finds.
#![allow(clippy::unwrap_used)]

mod common;

use common::{ADMIN, CHECKS, OWNER, Setup, checker, setup};
use open_fatura_servidor::{
    Checker, Description, KeyState, Keys, OtherTables, Said, SignatureState, last_migration,
};
use sqlx::{AssertSqlSafe, Executor};
use std::collections::BTreeMap;
use uuid::Uuid;

const NIF: &str = "599999993";
const CHANGED: &str = "FT A/1: the content isn't the one that was issued";

/// As the check does when it finds something.
async fn stop(it: &Setup, problem: &str) {
    let mut admin = it.server.connect(ADMIN).await;
    sqlx::query("insert into integrity_failures (company_id, problem) values ($1, $2)")
        .bind(it.company.id)
        .bind(problem)
        .execute(&mut admin)
        .await
        .unwrap();
}

/// As the command that creates a series does.
async fn created(it: &Setup) {
    let log = "insert into audit_log (company_id, action, details)
        select company_id, 'created a series', jsonb_build_object('series_id', id, 'kind', kind, 'code', code)
        from series";
    let mut admin = it.server.connect(ADMIN).await;
    admin.execute(log).await.unwrap();
}

async fn describe_with(it: &Setup, checker: &Checker) -> Description {
    let described = checker.describe(it.company.id, NIF, 40).await;
    described.unwrap().unwrap()
}

async fn describe(it: &Setup) -> Description {
    describe_with(it, &it.checker).await
}

fn texts<'a>(said: impl IntoIterator<Item = &'a Said>) -> Vec<Option<&'a str>> {
    said.into_iter().map(|it| it.text.as_deref()).collect()
}

/// Every row of every table, whoever it's of.
async fn everything(it: &Setup) -> BTreeMap<String, String> {
    let mut admin = it.server.connect(ADMIN).await;
    let tables = "select relname::text from pg_class
        where relnamespace = 'public'::regnamespace and relkind = 'r' order by 1";
    let tables: Vec<String> = sqlx::query_scalar(tables)
        .fetch_all(&mut admin)
        .await
        .unwrap();
    let mut all = BTreeMap::new();
    for table in tables {
        let sql = format!(
            "select coalesce(string_agg(t.xmin || t::text, ',' order by t::text), '') from {table} t"
        );
        let rows = sqlx::query_scalar(AssertSqlSafe(sql));
        all.insert(table, rows.fetch_one(&mut admin).await.unwrap());
    }
    all
}

#[tokio::test]
async fn a_company_that_goes_on_has_nothing_to_describe() {
    let mut it = setup().await;
    created(&it).await;
    it.issue().await;
    let described = it.checker.describe(it.company.id, NIF, 40).await.unwrap();
    assert_eq!(described, None);
}

/// Decreto-Lei n.º 28/2019, article 11(2)(c): whoever makes the program has to say what happened.
#[tokio::test]
async fn it_says_what_stopped_the_company_and_how_it_is_now() {
    let mut it = setup().await;
    created(&it).await;
    let first = it.issue().await;
    let last = it.issue().await;
    stop(&it, CHANGED).await;
    let closed = "insert into integrity_failures (company_id, problem, report, closed_at)
        select company_id, 'FT A/2: it is there twice', 'Rita', now() from integrity_failures";
    let mut admin = it.server.connect(ADMIN).await;
    admin.execute(closed).await.unwrap();
    let restored = "insert into restorations (company_id, number, done_by, series)
        select company_id, 3, 'Rita', '[]' from integrity_failures limit 1";
    admin.execute(restored).await.unwrap();
    let tables = last_migration(&mut it.server.connect(OWNER).await).await;
    assert!(tables.unwrap() >= 40);

    let described = describe(&it).await;
    assert_eq!((described.format, described.tables), (1, Some(40)));
    assert!(described.known_tables >= 40);
    assert_eq!((described.company, &*described.nif), (it.company.id, NIF));
    assert_eq!(
        texts(described.open.iter().map(|it| &it.said)),
        [Some(CHANGED)]
    );
    assert_eq!(described.closed.len(), 1);
    assert_eq!(described.restorations[0].number, Some(3));
    assert_eq!(described.keys, [(1, KeyState::Right)].into());
    // This version finds nothing, and it says so.
    assert!(described.check.is_whole && described.check.problems.is_empty());
    assert!(described.check.without_keys.is_empty());
    let [document] = &described.documents[..] else {
        panic!("{described:?}")
    };
    assert_eq!(document.number, "FT A/1");
    assert_eq!(document.date.as_ref(), Some(&first.date));
    assert_eq!(document.issued_at.as_ref(), Some(&first.system_entry_date));
    assert_eq!(document.key_version, Some(1));
    assert!(document.is_there && document.is_complete && document.unknown_fields == 0);
    let [a, b] = &described.series[..] else {
        panic!("{described:?}")
    };
    assert_eq!(
        (a.code.as_deref(), b.code.as_deref()),
        (Some("A"), Some("B"))
    );
    assert_eq!((a.last_number, a.documents), (Some(2), Some(2)));
    // Whoever opens the company again has to find it here.
    assert_eq!(a.last_signature.as_ref(), Some(&last.signature));
    assert_eq!(a.last_signature_state, Some(SignatureState::Right));
    assert_eq!(
        (b.last_number, b.documents, &b.last_signature),
        (Some(0), Some(0), &None)
    );
    assert_eq!(b.last_signature_state, None);
    // No migration has this number.
    let other = it.checker.describe(it.company.id, NIF, 123_456_789).await;
    assert_eq!(other.unwrap().unwrap().tables, None);
}

/// A company that is stopped stays as it was, also with something else to find.
#[tokio::test]
async fn it_only_reads() {
    let mut it = setup().await;
    created(&it).await;
    it.issue().await;
    stop(&it, "FT B/1: it is there twice").await;
    let before = everything(&it).await;
    assert!(describe(&it).await.check.problems.is_empty());
    assert_eq!(everything(&it).await, before);
    it.tamper("update documents set customer_name = 'Rita Exemplo'")
        .await;
    let before = everything(&it).await;
    let described = describe(&it).await;
    let [found] = &described.check.problems[..] else {
        panic!("{described:?}")
    };
    assert_eq!(
        (found.is_recorded, found.said.text.as_deref()),
        (false, Some(CHANGED))
    );
    assert_eq!(everything(&it).await, before);
    // Once it's recorded, it's one of those.
    it.checker.verify(it.company.id).await.unwrap();
    let described = describe(&it).await;
    assert!(described.check.problems[0].is_recorded);
    assert_eq!(described.open.len(), 2);
}

/// It goes to someone else, who has nothing to do with the customers of the company.
#[tokio::test]
async fn nothing_of_a_customer_or_of_who_works_there_is_told() {
    let mut it = setup().await;
    created(&it).await;
    let document = it.issue().await;
    for problem in [
        "FT A/1: o cliente é Rita Exemplo",
        "Rita Exemplo, rita@exemplo.pt",
        "the document 123456789 is gone",
        CHANGED,
    ] {
        stop(&it, problem).await;
    }
    it.tamper("update documents set customer_name = 'Rita Exemplo', document_number = 'FT Rita/1'")
        .await;
    let described = describe(&it).await;
    let open = texts(described.open.iter().map(|it| &it.said));
    assert_eq!(open, [None, None, None, Some(CHANGED)]);
    // The number of the document is still there, and so is that it isn't the one of any document any more.
    assert_eq!(described.open[0].said.documents, ["FT A/1"]);
    assert_eq!(
        texts(described.check.problems.iter().map(|it| &it.said)),
        [None]
    );
    assert!(!described.documents[0].is_there);
    let told = serde_json::to_string(&described).unwrap();
    let stored =
        "select to_jsonb(d) - array['company_id', 'series_id', 'number', 'date', 'system_entry_date', 'key_version']
        || jsonb_build_object('hash', encode(content_hash, 'hex')) from documents d";
    let mut admin = it.server.connect(ADMIN).await;
    let stored: serde_json::Value = sqlx::query_scalar(stored)
        .fetch_one(&mut admin)
        .await
        .unwrap();
    for (name, value) in stored.as_object().unwrap() {
        let is_ours = name == "signature" || value == NIF;
        if let Some(text) = value.as_str().filter(|it| it.len() > 3 && !is_ours) {
            assert!(!told.contains(text), "it has the {name}");
        }
    }
    for (place, text) in [
        "Rita",
        "exemplo.pt",
        "123456789",
        "chefe",
        "Empresa de Exemplo",
    ]
    .iter()
    .enumerate()
    {
        assert!(!told.contains(text), "it has the text {place}");
    }
    for line in &document.lines {
        assert!(!told.contains(&line.description));
    }

    // Neither in the place of a series, of a signature or of a number, nor in what this version doesn't know.
    let mut admin = it.server.connect(ADMIN).await;
    let rules = "alter table series drop constraint series_code_check;
        alter table documents drop constraint documents_signature_check;
        alter table documents drop constraint documents_key_version_check;
        alter table documents add column rita_exemplo text";
    admin.execute(rules).await.unwrap();
    for change in [
        "update series set code = '123456789' where code = 'B'",
        "update series set last_number = 123456789, last_saved_at = now() where code = '123456789'",
        "update documents set signature = 'Rita Exemplo', document_number = 'FT A/1', rita_exemplo = 'Rita',
             key_version = 123456789,
             taxes = jsonb_set(taxes, '{0,rita_exemplo}', '\"Rita\"')",
    ] {
        it.tamper(change).await;
    }
    stop(
        &it,
        "the series FT 123456789 is at 1, but its last document is 0",
    )
    .await;
    stop(&it, "FT A/1: 123 456 789").await;
    let described = describe(&it).await;
    let codes: Vec<_> = described
        .series
        .iter()
        .map(|it| it.code.as_deref())
        .collect();
    assert_eq!(codes, [None, Some("A")]);
    assert!(
        described
            .series
            .iter()
            .all(|it| it.last_signature.is_none())
    );
    assert_eq!(described.series[0].last_number, None);
    let last = texts(described.open.iter().map(|it| &it.said));
    assert_eq!(last[4..], [None, None]);
    assert_eq!(described.documents[0].key_version, None);
    assert_eq!(described.documents[0].unknown_fields, 2);
    let told = serde_json::to_string(&described).unwrap().to_lowercase();
    for secret in ["rita", "123456789", "123 456 789"] {
        assert!(!told.contains(secret));
    }
    assert_eq!(
        described.series[1].last_signature_state,
        Some(SignatureState::WithoutKey)
    );
    // One with the right shape isn't enough.
    it.tamper("update documents set signature = repeat('a', 171) || '=', key_version = 1")
        .await;
    let series = &describe(&it).await.series[1];
    assert_eq!(series.last_signature, None);
    assert_eq!(series.last_signature_state, Some(SignatureState::NoMatch));
    // Without the log there is nothing to compare with.
    let forgotten = "set session_replication_role = replica;
        delete from audit_log where action = 'created a series'";
    admin.execute(forgotten).await.unwrap();
    let described = describe(&it).await;
    assert!(
        described
            .series
            .iter()
            .all(|it| it.code.is_none() && it.kind.is_none())
    );
}

/// A program that isn't the last one says that a document was changed, and nobody touched it.
#[tokio::test]
async fn it_says_what_a_newer_version_wrote() {
    let mut it = setup().await;
    created(&it).await;
    it.issue().await;
    let mut admin = it.server.connect(ADMIN).await;
    let newer = "alter table documents add column tip text; alter table document_lines add column color text";
    admin.execute(newer).await.unwrap();
    stop(&it, CHANGED).await;
    // Whoever doesn't have it says nothing.
    assert_eq!(describe(&it).await.documents[0].unknown_fields, 0);
    it.tamper("update documents set tip = 'Rita'").await;
    it.tamper("update document_lines set color = 'Rita' where line_number = 1")
        .await;
    let described = describe(&it).await;
    assert_eq!(described.documents[0].unknown_fields, 2);
    assert!(!serde_json::to_string(&described).unwrap().contains("Rita"));
    let rule = "alter table documents drop constraint documents_key_version_check";
    admin.execute(rule).await.unwrap();
    it.tamper("update documents set key_version = -1").await;
    let document = &describe(&it).await.documents[0];
    assert!(document.is_there && !document.is_complete && document.key_version.is_none());
}

#[tokio::test]
async fn it_says_which_keys_are_missing() {
    let mut it = setup().await;
    created(&it).await;
    it.issue().await;
    stop(&it, CHANGED).await;
    let none = Checker::new(it.server.pool(CHECKS).await, Keys::new())
        .await
        .unwrap();
    let described = describe_with(&it, &none).await;
    assert_eq!(described.keys, [(1, KeyState::Missing)].into());
    assert_eq!(described.check.without_keys, [1]);
    assert_eq!(described.series[0].last_signature, None);
    assert_eq!(
        described.series[0].last_signature_state,
        Some(SignatureState::WithoutKey)
    );
    let another = common::Signing::of_a_producer(&it.server).key();
    let another = checker(&it.server, another).await;
    let described = describe_with(&it, &another).await;
    assert_eq!(described.keys, [(1, KeyState::Another)].into());
    let mut admin = it.server.connect(ADMIN).await;
    let forgot =
        "set session_replication_role = replica; update signing_keys set public_key = null";
    admin.execute(forgot).await.unwrap();
    assert_eq!(describe(&it).await.keys, [(1, KeyState::Unproved)].into());
    // It didn't prove it either, which would be writing.
    let known: Option<Vec<u8>> = sqlx::query_scalar("select public_key from signing_keys")
        .fetch_one(&mut admin)
        .await
        .unwrap();
    assert_eq!(known, None);
}

/// A disk that lost something also stops a company, and nobody else can say what is left.
#[tokio::test]
async fn what_cannot_be_read_leaves_the_rest() {
    for state in ["XX001", "21000"] {
        let mut it = setup().await;
        created(&it).await;
        it.issue().await;
        stop(&it, CHANGED).await;
        let mut admin = it.server.connect(ADMIN).await;
        let broken = format!(
            "create or replace function document_json(d documents) returns jsonb language plpgsql stable as $$
             begin raise exception 'broken' using errcode = '{state}'; end $$"
        );
        admin.execute(AssertSqlSafe(broken)).await.unwrap();
        let described = describe(&it).await;
        let [a, b] = &described.series[..] else {
            panic!("{described:?}")
        };
        assert_eq!((a.last_number, a.documents), (Some(1), Some(1)));
        assert_eq!(a.last_signature, None);
        assert_eq!(a.last_signature_state, Some(SignatureState::Unread));
        assert_eq!(b.last_signature_state, None);
        let [document] = &described.documents[..] else {
            panic!("{described:?}")
        };
        assert!(document.is_there && !document.is_complete, "{state}");
        assert_eq!(described.keys, [(1, KeyState::Right)].into());
        assert_eq!(described.unread, ["documents".to_string()].into());
        assert!(!described.check.is_whole);
    }
}

/// Every table can be read, and still one part of the check didn't end.
#[tokio::test]
async fn it_says_which_part_of_the_check_did_not_end() {
    let mut it = setup().await;
    created(&it).await;
    it.issue().await;
    stop(&it, CHANGED).await;
    let mut admin = it.server.connect(ADMIN).await;
    let broken = "create or replace function rows_of_other_companies()
        returns table (table_name text, how_many bigint) language plpgsql stable as $$
        begin raise exception 'broken' using errcode = 'XX002'; end $$";
    admin.execute(broken).await.unwrap();
    let described = describe(&it).await;
    assert_eq!(described.unread, ["every table".to_string()].into());
    assert!(!described.check.is_whole);
}

/// Someone keeps something of theirs in the same database, with a name that says who it's about.
#[tokio::test]
async fn it_never_says_the_name_of_a_table_that_is_not_ours() {
    let mut it = setup().await;
    created(&it).await;
    it.issue().await;
    stop(&it, CHANGED).await;
    let before = describe(&it).await;
    assert_eq!(before.other_tables, OtherTables::default());
    assert!(before.check.is_whole);
    let mut admin = it.server.connect(ADMIN).await;
    let theirs = "create table clientes_rita_exemplo (nif text);
        create table \"Outra, da Rita\" (nif text);
        create table rita_lida (nif text);
        grant select on rita_lida to open_fatura_checks";
    admin.execute(sqlx::raw_sql(theirs)).await.unwrap();
    // Nor in what someone wrote by hand, as if it was the check.
    stop(&it, "rita_lida: 3 rows aren't of this company").await;
    let after = describe(&it).await;
    let two = OtherTables {
        unread: 0,
        not_seen: 2,
    };
    assert_eq!((&after.other_tables, after.check.is_whole), (&two, true));
    let texts: Vec<_> = after
        .open
        .iter()
        .map(|it| it.said.text.as_deref())
        .collect();
    assert_eq!(texts, [Some(CHANGED), None]);
    let broken = "create function broken() returns boolean language plpgsql stable as $$
         begin raise exception 'broken' using errcode = 'XX001'; end $$;
         create view vista_da_rita as select * from rita_lida where broken();
         insert into rita_lida values ('x');
         grant select on vista_da_rita to open_fatura_checks";
    admin.execute(sqlx::raw_sql(broken)).await.unwrap();
    let after = describe(&it).await;
    let three = OtherTables {
        unread: 1,
        not_seen: 2,
    };
    assert_eq!((&after.other_tables, after.check.is_whole), (&three, false));
    assert_eq!(
        (&after.unread, &after.not_seen),
        (&before.unread, &before.not_seen)
    );
    let text = serde_json::to_string(&after).unwrap().to_lowercase();
    assert!(!text.contains("rita"), "{text}");
}

/// Each table by itself, and the others are still there.
#[tokio::test]
async fn it_says_which_tables_cannot_be_read() {
    for table in ["audit_log", "restorations", "series", "signing_keys"] {
        let mut it = setup().await;
        created(&it).await;
        it.issue().await;
        stop(&it, CHANGED).await;
        let mut admin = it.server.connect(ADMIN).await;
        let broken = format!(
            "create function broken() returns boolean language plpgsql stable as $$
             begin raise exception 'broken' using errcode = 'XX001'; end $$;
             alter table {table} rename to before;
             create view {table} as select * from before where broken();
             grant select on {table} to open_fatura_checks"
        );
        admin
            .execute(sqlx::raw_sql(AssertSqlSafe(broken)))
            .await
            .unwrap();
        let described = describe(&it).await;
        assert!(described.unread.contains(table), "{:?}", described.unread);
        assert!(!described.check.is_whole);
        assert_eq!(described.open.len(), 1);
        assert_eq!(described.series.is_empty(), table == "series");
        assert_eq!(described.keys.is_empty(), table == "signing_keys");
        let named = described.series.iter().all(|it| it.code.is_some());
        assert_eq!(named, table != "audit_log");
    }
}

/// What it couldn't look at is no proof that all is well.
#[tokio::test]
async fn it_says_that_the_check_did_not_end() {
    let mut it = setup().await;
    created(&it).await;
    it.issue().await;
    stop(&it, CHANGED).await;
    let mut admin = it.server.connect(ADMIN).await;
    let revoked = "revoke select on cancellations from open_fatura_checks";
    admin.execute(revoked).await.unwrap();
    let described = describe(&it).await;
    assert!(!described.check.is_whole && described.check.problems.is_empty());
    assert!(described.documents[0].is_complete);
}

/// Nobody reads another company with it.
#[tokio::test]
async fn it_is_of_one_company() {
    let mut it = setup().await;
    created(&it).await;
    it.issue().await;
    stop(&it, CHANGED).await;
    let nobody = it.checker.describe(Uuid::now_v7(), NIF, 40).await.unwrap();
    assert_eq!(nobody, None);
}
