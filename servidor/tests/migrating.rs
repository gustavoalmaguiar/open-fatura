// SPDX-License-Identifier: AGPL-3.0-or-later
//! Documents that were issued before each migration have to stay as they were. This doesn't use the
//! code of the application to issue them, because it changes with the migrations.
#![allow(clippy::unwrap_used)]

mod common;

use common::made_up::made_up;
use common::{
    ADMIN, APP, Company, OWNER, Server, Signing, checker, hash_of, issuer, migrate_before, new_code,
};
use open_fatura_servidor::{
    Access, AccessError, Actor, Document, DraftError, DraftSummary, IssueError, SaveDraft,
    SessionLimits, WrongKey, invite_administrator, is_migrated, is_newer, list_companies,
};
use open_fatura_servidor_protocol::signing::SignRequest;
use open_fatura_testes::Signer;
use sha2::{Digest, Sha256};
use sqlx::migrate::{Migration, MigrationType, Migrator};
use sqlx::{AssertSqlSafe, Connection, Executor, Row, SqlSafeStr};
use std::collections::BTreeMap;
use uuid::Uuid;

/// A document as the first version of the application wrote it. The content hash is the SHA-256 of
/// this text, so not even a space can change.
const DOCUMENT: &str = r#"{"company_id":"{company}","id":"{id}","series_id":"{series}","number":{number},"document_number":"FT A/{number}","atcud":"AAAAAAAA-{number}","date":"{date}","system_entry_date":"{time}","saved_at":{saved_at},"user_code":"ana","cash_vat":false,"issuer_nif":"599999993","issuer_name":"Produtor de Exemplo","issuer_address":"Rua do Exemplo","issuer_city":"Lisboa","issuer_postal_code":"1000-001","customer_id":"{customer}","customer_code":"C1","customer_nif":"{nif}","customer_name":"{name}","customer_address":"Rua Um","customer_city":"Porto","customer_postal_code":"4000-001","customer_country":"PT","taxes":[{"tax_region":"PT","vat_category":"NOR","vat_percent":"23","base":"15.02","vat":"3.45"},{"tax_region":"PT","vat_category":"ISE","vat_percent":"0","base":"90.00","vat":"0.00"}],"net":"105.02","vat":"3.45","gross":"108.47","signature":"{signature}","key_version":1,"lines":[{"line_number":1,"product_id":"{product}","product_code":"P1","product_kind":"S","product_description":"Consultoria","description":"Consultoria","unit":"hora 😀","quantity":"1.50","unit_price":"10.01","discount_percent":"0","tax_region":"PT","vat_category":"NOR","vat_percent":"23","exemption_code":null,"exemption_mention":null,"tax_point_date":"{date}"},{"line_number":2,"product_id":"{product}","product_code":"P1","product_kind":"S","product_description":"Consultoria","description":"Reuniões 🎂","unit":"hora 😀","quantity":"2","unit_price":"50","discount_percent":"10","tax_region":"PT","vat_category":"ISE","vat_percent":"0","exemption_code":"M07","exemption_mention":"Isento artigo 9.º do CIVA","tax_point_date":"{date}"}]}"#;

/// The local time and the seconds since 1970 of the current transaction.
const NOW: &str = "select to_char(now() at time zone 'Europe/Lisbon', 'YYYY-MM-DD\"T\"HH24:MI:SS')
    || ' ' || floor(extract(epoch from now()))";

/// Whoever adds a migration makes `tables_version` again in it. Otherwise the program wouldn't know its own tables.
#[tokio::test]
async fn the_tables_say_which_migration_they_are_of() {
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/migrations");
    let names = std::fs::read_dir(folder).unwrap();
    let names = names.map(|it| it.unwrap().file_name().into_string().unwrap());
    let last = names.max().unwrap();
    let number: i64 = last.split_once('_').unwrap().0.parse().unwrap();
    let server = Server::new().await;
    let mut app = server.connect(APP).await;
    let said: i64 = sqlx::query_scalar("select tables_version()")
        .fetch_one(&mut app)
        .await
        .unwrap();
    assert_eq!(said, number, "make tables_version() again in {last}");
    // The one before is too old, and the one after is of another program.
    let mut owner = server.connect(OWNER).await;
    for (of, is_ready, is_ahead) in [
        (number, true, false),
        (number - 1, false, false),
        (number + 1, true, true),
    ] {
        let make = format!(
            "create or replace function tables_version() returns bigint language sql immutable
                 as 'select {of}::bigint'"
        );
        owner.execute(AssertSqlSafe(make)).await.unwrap();
        let said = (is_migrated(&mut app).await, is_newer(&mut app).await);
        assert_eq!((said.0.unwrap(), said.1.unwrap()), (is_ready, is_ahead));
    }
}

/// Copied from a page, with a letter that nobody sees.
const NIF: &str = "599999993\u{200b}";

/// A cancellation as the first version that had them wrote it.
const CANCELLATION: &str = r#"{"company_id":"{company}","document_id":"{id}","user_code":"chefe","system_entry_date":"{time}","saved_at":{saved_at},"reason":"Não é este"}"#;

/// The tables as they were with this many migrations.
async fn first_tables(server: &Server, count: usize) {
    let migrations = [
        (
            1,
            "tables",
            include_str!("../migrations/0001_tables.sql").into_sql_str(),
        ),
        (
            2,
            "issue",
            include_str!("../migrations/0002_issue.sql").into_sql_str(),
        ),
        (
            3,
            "cancel",
            include_str!("../migrations/0003_cancel.sql").into_sql_str(),
        ),
        (
            4,
            "correct",
            include_str!("../migrations/0004_correct.sql").into_sql_str(),
        ),
        (
            5,
            "vat",
            include_str!("../migrations/0005_vat.sql").into_sql_str(),
        ),
        (
            6,
            "print",
            include_str!("../migrations/0006_print.sql").into_sql_str(),
        ),
        (
            7,
            "access",
            include_str!("../migrations/0007_access.sql").into_sql_str(),
        ),
        (
            8,
            "people issue",
            include_str!("../migrations/0008_people_issue.sql").into_sql_str(),
        ),
    ]
    .map(|(version, name, sql)| {
        Migration::new(version, name.into(), MigrationType::Simple, sql, false)
    });
    let mut owner = server.connect(OWNER).await;
    let migrator = Migrator::with_migrations(migrations[..count].to_vec());
    migrator.run(&mut owner).await.unwrap();
}

/// An empty server, with the migrations before this one.
async fn before_migration(name: &str) -> Server {
    let server = Server::empty().await;
    migrate_before(&mut server.connect(OWNER).await, name).await;
    server
}

/// A build made for trying it out could issue receipts without a signature. A series can't have both kinds, so the
/// update stops before changing anything, and says what to do.
#[tokio::test]
async fn receipts_without_a_signature_stop_the_update() {
    let server = before_migration("0017_signed_receipts.sql").await;
    let mut owner = server.connect(OWNER).await;
    // Without the protections, because the application of that time isn't here.
    let mut admin = server.connect(ADMIN).await;
    let receipt = "set session_replication_role = replica;
        insert into receipts select (jsonb_populate_record(null::receipts, jsonb_object_agg(
            attname, case
                when attname in ('company_id', 'id', 'series_id', 'customer_id') then to_jsonb(uuidv7())
                when attname = 'content_hash' then to_jsonb('\\x' || repeat('00', 32))
                when attname = 'document_number' then '\"RG R/1\"'
                when attname = 'number' then '1'
                when attname = 'total' then to_jsonb('1.00'::text)
                when attname = 'waives_withholding' then 'false'
                when atttypid in ('date'::regtype, 'timestamp'::regtype, 'timestamptz'::regtype)
                    then '\"2026-12-28\"'
                else '\"x\"'
            end
        ))).* from pg_attribute where attrelid = 'receipts'::regclass and attnum > 0";
    admin.execute(receipt).await.unwrap();
    let error = open_fatura_servidor::migrate(&mut owner).await.unwrap_err();
    let error = format!("{error:?}");
    assert!(error.contains("receipts without a signature"), "{error}");
    assert!(error.contains("receipts_are_signed"), "{error}");
    assert!(!is_migrated(&mut owner).await.unwrap());
    admin.execute("delete from receipts").await.unwrap();
}

/// The same for one that has what was withheld and doesn't say of which document. Nobody can add it later, because it's
/// in the hash.
#[tokio::test]
async fn withholdings_without_a_document_stop_the_update() {
    let server = before_migration("0028_withheld_lines.sql").await;
    let mut admin = server.connect(ADMIN).await;
    let withheld = "set session_replication_role = replica;
        insert into receipt_withholdings (company_id, receipt_id, line_number, kind, description, amount)
            values (uuidv7(), uuidv7(), 1, 'IRS', 'x', 1.00)";
    admin.execute(withheld).await.unwrap();
    let mut owner = server.connect(OWNER).await;
    let error = open_fatura_servidor::migrate(&mut owner).await.unwrap_err();
    let error = format!("{error:?}");
    assert!(error.contains("withholdings_have_a_document"), "{error}");
}

/// Someone could have written the word that now stands for no name. It stops nothing, and the record stays as it was until
/// someone says who it is.
#[tokio::test]
async fn a_record_with_the_word_for_no_name_does_not_stop_the_update() {
    let server = before_migration("0038_nameless.sql").await;
    let mut admin = server.connect(ADMIN).await;
    let old = "set session_replication_role = replica;
        insert into customers (company_id, code, name, address, city, postal_code, country)
            values (uuidv7(), 'C1', 'Omisso', 'Rua Um', 'Porto', '4000-001', 'PT')";
    admin.execute(old).await.unwrap();
    let mut owner = server.connect(OWNER).await;
    open_fatura_servidor::migrate(&mut owner).await.unwrap();
    let refused = admin.execute("update customers set city = 'Faro'").await;
    let refused = refused.unwrap_err().to_string();
    assert!(refused.contains("customers_have_name"), "{refused}");
    let named = "update customers set name = 'Loja', city = 'Faro' returning sorted_by";
    let place: String = sqlx::query_scalar(named)
        .fetch_one(&mut admin)
        .await
        .unwrap();
    assert_eq!(place, "loja");
}

/// Nobody knows when they came. An update in December asks nothing about the year that ends, and one in January or later
/// still asks about the one that began. Whoever has a record open can still save it.
#[tokio::test]
async fn the_records_from_before_are_from_no_later_than_2026() {
    let server = before_migration("0045_review_rates.sql").await;
    let mut admin = server.connect(ADMIN).await;
    let add = |code: &str| {
        let insert = format!(
            "set session_replication_role = replica;
             insert into products (company_id, code, kind, description, unit, revision)
                 values (uuidv7(), '{code}', 'S', 'Consultoria', 'h', 7)"
        );
        sqlx::raw_sql(AssertSqlSafe(insert))
    };
    admin.execute(add("OLD")).await.unwrap();
    let before: String = admin.fetch_one("select now()::text").await.unwrap().get(0);
    let mut owner = server.connect(OWNER).await;
    open_fatura_servidor::migrate(&mut owner).await.unwrap();
    admin.execute(add("NEW")).await.unwrap();
    let last = "'2026-12-31 12:00Z'::timestamptz";
    let right = format!(
        "select array_agg(revision = 7 and case code
                 when 'OLD' then added_at between least('{before}', {last}) and least(now(), {last})
                 else added_at between '{before}' and clock_timestamp() end order by code)
             from products"
    );
    let right: Vec<bool> = sqlx::query_scalar(AssertSqlSafe(right))
        .fetch_one(&mut admin)
        .await
        .unwrap();
    assert_eq!(right, [true, true]);
}

/// The program asks this before it starts. The folder has every migration, so a new one that forgets to
/// change what `is_migrated` looks for fails here.
#[tokio::test]
async fn only_the_last_migration_makes_the_tables_ready() {
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/migrations");
    let files = std::fs::read_dir(folder).unwrap();
    let mut files: Vec<_> = files.map(|file| file.unwrap().path()).collect();
    files.sort();
    let server = Server::empty().await;
    let mut owner = server.connect(OWNER).await;
    let mut app = server.connect(APP).await;
    let mut migrations = Vec::new();
    for (version, file) in (1..).zip(&files) {
        assert!(!is_migrated(&mut app).await.unwrap(), "{}", file.display());
        let sql = std::fs::read_to_string(file).unwrap();
        let sql = AssertSqlSafe(sql).into_sql_str();
        let migration = Migration::new(version, "".into(), MigrationType::Simple, sql, false);
        migrations.push(migration);
        let migrator = Migrator::with_migrations(migrations.clone());
        migrator.run(&mut owner).await.unwrap();
    }
    assert!(is_migrated(&mut app).await.unwrap());
}

/// Someone can add a migration with a lower number than the last one that ran, and it writes its own. Nobody could open the
/// company after that, and updating again would change nothing.
#[tokio::test]
async fn the_last_word_of_an_update_is_its_last_migration() {
    let server = Server::new().await;
    let mut owner = server.connect(OWNER).await;
    let lower = "create or replace function tables_version() returns bigint language sql immutable as 'select 1::bigint'";
    owner.execute(lower).await.unwrap();
    assert!(!is_migrated(&mut owner).await.unwrap());
    open_fatura_servidor::migrate(&mut owner).await.unwrap();
    assert!(is_migrated(&mut owner).await.unwrap());
    // It never takes a newer one back. Only the row of its migration says that it ran, and here it isn't there.
    let newer = lower.replace("select 1", "select 9999");
    owner.execute(AssertSqlSafe(newer)).await.unwrap();
    open_fatura_servidor::migrate(&mut owner).await.unwrap();
    assert!(is_newer(&mut owner).await.unwrap());
}

/// A company that was already there goes on working after every update, and a copy never starts to by being updated.
/// A migration that writes the row of `this_database` again fails here: either every company would look like a copy, or
/// a copy would look right.
#[tokio::test]
async fn no_migration_changes_what_a_database_knows_about_itself() {
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/migrations");
    let files = std::fs::read_dir(folder).unwrap();
    let mut files: Vec<_> = files.map(|file| file.unwrap().path()).collect();
    files.sort();
    for is_a_copy in [false, true] {
        let server = Server::empty().await;
        let mut owner = server.connect(OWNER).await;
        let mut admin = server.connect(ADMIN).await;
        let set = format!(
            "set open_fatura.is_a_copy = '{}'",
            if is_a_copy { "yes" } else { "no" }
        );
        owner.execute(AssertSqlSafe(set)).await.unwrap();
        let mut migrations = Vec::new();
        let mut known: Option<String> = None;
        let mut seen = 0;
        for (version, file) in (1..).zip(&files) {
            let sql = std::fs::read_to_string(file).unwrap();
            let sql = AssertSqlSafe(sql).into_sql_str();
            let migration = Migration::new(version, "".into(), MigrationType::Simple, sql, false);
            migrations.push(migration);
            let migrator = Migrator::with_migrations(migrations.clone());
            migrator.run(&mut owner).await.unwrap();
            if version == 1 {
                let company = "insert into companies (id, nif, name, address, city, postal_code)
                    values (gen_random_uuid(), '599999993', 'Loja', 'Rua', 'Lisboa', '1000-001')";
                admin.execute(company).await.unwrap();
            }
            let there = "select to_regclass('public.this_database') is not null";
            let there: bool = sqlx::query_scalar(there)
                .fetch_one(&mut admin)
                .await
                .unwrap();
            if !there {
                continue;
            }
            seen += 1;
            let row = "select coalesce(string_agg(t.xmin || ' ' || t::text, ','), 'none') from this_database t";
            let row: String = sqlx::query_scalar(row).fetch_one(&mut admin).await.unwrap();
            assert_eq!(*known.get_or_insert(row.clone()), row, "{}", file.display());
            let is_same = "select is_same_database()";
            let is_same: bool = sqlx::query_scalar(is_same)
                .fetch_one(&mut admin)
                .await
                .unwrap();
            assert_eq!(is_same, !is_a_copy, "{}", file.display());
        }
        assert!(seen > 0);
    }
}

/// One from the tables of each version, with only what they had then. Nobody signed them: what matters is the text.
#[tokio::test]
async fn a_document_of_every_version_reads_the_same() {
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/migrations");
    let files = std::fs::read_dir(folder).unwrap();
    let mut files: Vec<_> = files.map(|file| file.unwrap().path()).collect();
    files.sort();
    let server = Server::empty().await;
    let mut owner = server.connect(OWNER).await;
    let mut admin = server.connect(ADMIN).await;
    admin
        .execute("set session_replication_role = replica")
        .await
        .unwrap();
    // What has no value by itself gets one of its type. Whatever is in both tables, a later version may read.
    let fill = "create function pg_temp.fill(target regclass, given jsonb) returns jsonb language sql as $$
        select jsonb_object_agg(attname, coalesce(given -> attname, case
            when atthasdef or not attnotnull then null
            when atttypid = 'uuid'::regtype then to_jsonb(gen_random_uuid())
            when atttypid = 'bytea'::regtype then to_jsonb('\\x' || repeat('00', 32))
            when atttypid = 'jsonb'::regtype then '[]'
            when atttypid = 'boolean'::regtype then 'false'
            when atttypid in ('date'::regtype, 'timestamp'::regtype, 'timestamptz'::regtype)
                then to_jsonb('2026-12-28T10:00:00'::text)
            when atttypid in ('smallint'::regtype, 'integer'::regtype, 'bigint'::regtype, 'numeric'::regtype)
                then '1'
            else to_jsonb('x'::text)
        end)) filter (where given ? attname or attnotnull and not atthasdef)
        from pg_attribute where attrelid = target and attnum > 0 and not attisdropped and attgenerated = '' $$";
    admin.execute(fill).await.unwrap();
    let mut migrations = Vec::new();
    let mut saved = 0;
    let company = Uuid::new_v4().to_string();
    for (version, file) in (1..).zip(&files) {
        let sql = std::fs::read_to_string(file).unwrap();
        let sql = AssertSqlSafe(sql).into_sql_str();
        migrations.push(Migration::new(
            version,
            "".into(),
            MigrationType::Simple,
            sql,
            false,
        ));
        let migrator = Migrator::with_migrations(migrations.clone());
        migrator.run(&mut owner).await.unwrap();
        if version == 1 {
            let there = format!(
                "insert into companies (id, nif, name, address, city, postal_code)
                 values ('{company}', '599999993', 'Loja', 'Rua', 'Lisboa', '1000-001')"
            );
            admin.execute(AssertSqlSafe(there)).await.unwrap();
            continue;
        }
        let document = DOCUMENT
            .replace("{company}", &company)
            .replace("{name}", "Loja 😀")
            .replace("{nif}", NIF)
            .replace("{id}", &Uuid::new_v4().to_string())
            .replace("{series}", &Uuid::new_v4().to_string())
            .replace("{customer}", &Uuid::new_v4().to_string())
            .replace("{product}", &Uuid::new_v4().to_string())
            .replace("{number}", &version.to_string())
            .replace("{date}", "2026-12-28")
            .replace("{time}", "2026-12-28T10:00:00")
            .replace("{saved_at}", "\"2026-12-28T10:00:00Z\"")
            .replace("{signature}", &"A".repeat(172));
        let insert = format!(
            "do $$ declare
                -- Since 0029, every new one has this. Before, there is no such column, and it's left out.
                it jsonb := '{document}'::jsonb || '{{\"exact_amounts\": true}}';
                target text;
                one jsonb;
                names text;
            begin
                for target, one in select 'documents', it - 'lines' union all
                    select 'document_lines', line || jsonb_build_object(
                        'company_id', it -> 'company_id', 'document_id', it -> 'id')
                    from jsonb_array_elements(it -> 'lines') as line
                loop
                    one := pg_temp.fill(target::regclass, one);
                    select string_agg(quote_ident(key), ', ') into names from jsonb_object_keys(one) as key;
                    execute format('insert into %1$I (%2$s) select %2$s from jsonb_populate_record(null::%1$I, $1)',
                        target, names) using one;
                end loop;
            end $$"
        );
        let result = admin.execute(AssertSqlSafe(insert)).await;
        result.unwrap_or_else(|error| panic!("{}: {error}", file.display()));
        saved += 1;
    }
    assert!(is_migrated(&mut owner).await.unwrap());
    assert_eq!(common::read_as_before(&server).await, saved);
}

#[tokio::test]
async fn documents_from_before_cancelling_are_still_intact() {
    documents_are_still_intact(2, "Loja 😀", false).await;
}

/// As `try-update` does in a copy, so that nobody puts it to use between two migrations.
#[tokio::test]
async fn every_migration_also_runs_in_one_transaction() {
    documents_are_still_intact(3, "Loja 😀", true).await;
}

#[tokio::test]
async fn documents_from_before_notes_are_still_intact() {
    documents_are_still_intact(3, "   ", false).await;
}

#[tokio::test]
async fn documents_from_before_corrections_of_vat_are_still_intact() {
    documents_are_still_intact(4, "北京公司", false).await;
}

/// Drafts are only checked when they are issued, so there may be some that couldn't be saved today.
#[tokio::test]
async fn drafts_from_before_their_checks_can_be_corrected() {
    let server = Server::empty().await;
    first_tables(&server, 6).await;
    let signing = Signing::start(&server);
    let mut app = server.connect(APP).await;
    let company = Company::before_access(&server, &mut app, 1).await;
    let draft = company.draft(&mut app).await;
    let not_a_number = "update draft_lines set quantity = 'NaN' where line_number = 1;
        update drafts set customer_id = null";
    company.run(&mut app, not_a_number).await.unwrap();

    // One from 1 January 2026, at noon, and two whose identifiers don't say when they are from.
    let new_year = Uuid::parse_str("019b796d-d600-7000-8000-000000000001").unwrap();
    let random = Uuid::parse_str("019b796d-d600-4000-8000-000000000001").unwrap();
    let ahead = Uuid::parse_str("ffffffff-e000-7000-8000-000000000001").unwrap();
    for id in [new_year, random, ahead] {
        let insert = format!(
            "insert into drafts (company_id, id, series_id) values ('{}', '{id}', '{}')",
            company.id, company.series[0]
        );
        company.run(&mut app, &insert).await.unwrap();
    }

    let mut owner = server.connect(OWNER).await;
    open_fatura_servidor::migrate(&mut owner).await.unwrap();
    company.let_in(&server).await;
    let when = format!(
        "select to_char(created_at at time zone 'UTC', 'YYYY-MM-DD HH24') from drafts
         where id = '{new_year}'"
    );
    assert_eq!(
        company.get::<String>(&mut app, &when).await,
        "2026-01-01 12"
    );
    let recent = "select count(*) from drafts where created_at > now() - interval '1 hour'
        and created_at <= now()";
    assert_eq!(company.get::<i64>(&mut app, recent).await, 3);
    let issuer = issuer(&server, signing.key(), signing.program()).await;
    // Nobody knows when they were changed, or by whom.
    let drafts = issuer
        .list_drafts(company.id, &company.ana, None, 10)
        .await
        .unwrap();
    assert_eq!(drafts.items.len(), 4);
    assert_eq!(drafts.items[3].id, new_year);
    let unknown = |it: &DraftSummary| (it.changed_at, &it.changed_by) == (None, &None);
    assert!(drafts.items.iter().all(unknown));
    let result = company.issue(&issuer, draft).await;
    assert!(matches!(result, Err(IssueError::Invalid(_))));
    let number = "update draft_lines set quantity = 1 where line_number = 1";
    company.run(&mut app, number).await.unwrap();
    // It could be a final consumer, or someone who was forgotten.
    let result = company.issue(&issuer, draft).await;
    assert!(matches!(result, Err(IssueError::CustomerMissing)));
    let consumer = "update drafts set final_consumer = true";
    company.run(&mut app, consumer).await.unwrap();
    assert_eq!(company.issue(&issuer, draft).await.unwrap().number, 1);
}

#[tokio::test]
async fn documents_from_before_people_signed_in_are_still_intact() {
    documents_are_still_intact(6, "Loja 😀", false).await;
}

/// People who were already signed in go on with the drafts that they had, and whoever was invited still comes in.
#[tokio::test]
async fn people_go_on_with_the_drafts_from_before() {
    let server = Server::empty().await;
    first_tables(&server, 8).await;
    let signing = Signing::start(&server);
    let mut app = server.connect(APP).await;
    let company = Company::new(&server, 1).await;
    let reader = company.invite(&mut app, "conta", "reader").await;
    let mut drafts = Vec::new();
    for _ in 0..3 {
        drafts.push(company.draft(&mut app).await);
    }
    let codes = [new_code(), new_code()];
    for (code, user_code) in codes.iter().zip(["rita", "rui"]) {
        let hash = hash_of(&code.expose());
        let invite = format!("select invite('\\x{hash}', '{user_code}', 'Pessoa', 'member')");
        let invited = company.run_as(&company.chefe, &mut app, &invite).await;
        invited.unwrap();
    }

    let mut owner = server.connect(OWNER).await;
    open_fatura_servidor::migrate(&mut owner).await.unwrap();
    let pool = server.pool(APP).await;
    let access = Access::new(pool, SessionLimits::default()).await.unwrap();
    let staff = access.people(company.id, &company.chefe).await.unwrap();
    assert!(staff.people.iter().all(|it| it.revision == 1));
    let [rita, rui] = &staff.invitations[..] else {
        panic!("{staff:?}")
    };
    assert_eq!((&*rita.user_code, &*rui.user_code), ("rita", "rui"));
    let withdrawn = access.withdraw_invitation(company.id, &company.chefe, rita.id);
    withdrawn.await.unwrap();
    assert!(access.about(&codes[0]).await.is_err());
    assert!(access.about(&codes[1]).await.is_ok());
    let issuer = issuer(&server, signing.key(), signing.program()).await;
    for who in [&company.ana, &company.chefe, &reader] {
        let listed = issuer.list_drafts(company.id, who, None, 10).await;
        let listed = listed.unwrap().items;
        assert_eq!(listed.len(), 3);
        let unknown = |it: &DraftSummary| {
            (&it.created_by, &it.changed_by, it.changed_at) == (&None, &None, None)
        };
        assert!(listed.iter().all(unknown));
    }
    let other = Company::another(&server, 1).await;
    let listed = issuer.list_drafts(company.id, &other.ana, None, 10).await;
    assert!(matches!(listed, Err(IssueError::UnknownUser)));

    // The records from before have the first revision, like a new one.
    let content = serde_json::from_value(serde_json::json!({
        "nif": "599999993", "name": "Cliente de Exemplo", "city": "Faro"
    }))
    .unwrap();
    let (id, ana) = (company.customer, &company.ana);
    let moved = issuer.change_customer(company.id, ana, id, 1, &content);
    assert_eq!(moved.await.unwrap().revision, 2);

    // Now it's known who changed it, but never who created it.
    let [changed, deleted, issued] = drafts[..] else {
        panic!("{drafts:?}")
    };
    let opened = issuer.open_draft(company.id, &company.chefe, changed).await;
    let before = opened.unwrap().saved;
    assert_eq!((before.revision, before.content.lines.len()), (1, 2));
    let mut request = SaveDraft {
        company: company.id,
        session: &reader,
        draft: changed,
        revision: Some(1),
        content: &before.content,
    };
    let refused = issuer.save_draft(request).await;
    assert!(matches!(
        refused,
        Err(DraftError::Other(IssueError::NotAllowed))
    ));
    request.session = &company.chefe;
    let saved = issuer.save_draft(request).await.unwrap();
    assert_eq!((saved.revision, &saved.created_by), (2, &None));
    assert_eq!(saved.changed_by, Some(Actor::Person("chefe".into())));
    assert!(saved.changed_at.is_some());
    assert_eq!(saved.content, before.content);

    let gone = issuer.delete_draft(company.id, &company.ana, deleted, 1);
    gone.await.unwrap();
    let document = company.issue(&issuer, issued).await.unwrap();
    assert_eq!((document.number, document.user_code.as_str()), (1, "ana"));
    let kept = "select count(*) from deleted_drafts
        where num_nonnulls(created_by, changed_by) = 0 and deleted_by = 'ana'";
    assert_eq!(company.get::<i64>(&mut app, kept).await, 2);
}

/// The steps in docs/base-de-dados.md for an installation that already had people.
#[tokio::test]
async fn an_old_company_gets_people_who_can_sign_in() {
    let server = Server::empty().await;
    first_tables(&server, 6).await;
    let mut app = server.connect(APP).await;
    let old = Company::before_access(&server, &mut app, 1).await;
    let mut owner = server.connect(OWNER).await;
    open_fatura_servidor::migrate(&mut owner).await.unwrap();

    let companies = list_companies(&mut owner).await.unwrap();
    assert_eq!(companies[0].company, old.id);
    assert_eq!(companies[0].people.len(), 2);
    assert!(companies[0].people.iter().all(|it| it.login.is_none()));
    // The same person, but the codes are never used again.
    let again = invite_administrator(&mut owner, old.id, "chefe", "Chefe").await;
    assert!(matches!(again, Err(AccessError::UserCodeTaken)));
    let code = invite_administrator(&mut owner, old.id, "chefe2", "Chefe").await;
    let pool = server.pool(APP).await;
    let access = Access::new(pool, SessionLimits::default()).await.unwrap();
    let password = made_up("right");
    let login = access.join(&code.unwrap(), "chefe", password).await;
    let session = access.sign_in(&login.unwrap(), password).await.unwrap();
    for user in [old.user, old.admin] {
        access
            .remove_member(old.id, &session, user, 1)
            .await
            .unwrap();
    }
    let company = Company {
        ana: session.clone(),
        chefe: session,
        ..old
    };
    let signing = Signing::start(&server);
    let issuer = issuer(&server, signing.key(), signing.program()).await;
    let draft = company.draft(&mut app).await;
    let document = company.issue(&issuer, draft).await.unwrap();
    assert_eq!(document.user_code, "chefe2");
}

/// A credit note as the first version that had them wrote it: one unit of the first line of `FT A/2`.
const NOTE: &str = r#"{"company_id":"{company}","id":"{id}","series_id":"{series}","number":1,"document_number":"NC V/1","atcud":"NCV000000-1","date":"{date}","system_entry_date":"{time}","saved_at":{saved_at},"user_code":"ana","cash_vat":false,"issuer_nif":"599999993","issuer_name":"Produtor de Exemplo","issuer_address":"Rua do Exemplo","issuer_city":"Lisboa","issuer_postal_code":"1000-001","customer_id":"{customer}","customer_code":"C1","customer_nif":"{nif}","customer_name":"{name}","customer_address":"Rua Um","customer_city":"Porto","customer_postal_code":"4000-001","customer_country":"PT","taxes":[{"tax_region":"PT","vat_category":"NOR","vat_percent":"23","base":"10.01","vat":"2.30"}],"net":"10.01","vat":"2.30","gross":"12.31","signature":"{signature}","key_version":1,"lines":[{"line_number":1,"product_id":"{product}","product_code":"P1","product_kind":"S","product_description":"Consultoria","description":"Consultoria","unit":"hora 😀","quantity":"1","unit_price":"10.01","discount_percent":"0","tax_region":"PT","vat_category":"NOR","vat_percent":"23","exemption_code":null,"exemption_mention":null,"tax_point_date":"{date}","corrects_document_id":"{invoice}","corrects_document_number":"FT A/2","corrects_line":1,"correction_reason":"Devolução","units_returned":true}]}"#;

/// The application still writes the same text, byte by byte, and signs the same.
#[tokio::test]
async fn new_documents_have_the_same_bytes() {
    let server = Server::new().await;
    let signing = Signing::start(&server);
    let signer = signing.signer();
    let issuer = issuer(&server, signing.key(), signing.program()).await;
    let mut app = server.connect(APP).await;
    let company = Company::new(&server, 1).await;
    let notes = company.add_series(&mut app, "NC", "V").await;
    // The engine puts the lines without VAT first.
    let normal = r#"{"tax_region":"PT","vat_category":"NOR","vat_percent":"23","base":"15.02","vat":"3.45"}"#;
    // Only the amounts have more decimal places than the first version had.
    let exact = r#"{"tax_region":"PT","vat_category":"NOR","vat_percent":"23","base":"15.015","vat":"3.45345"}"#;
    let exempt =
        r#"{"tax_region":"PT","vat_category":"ISE","vat_percent":"0","base":"90.00","vat":"0.00"}"#;
    let taxes = [format!("{normal},{exempt}"), format!("{exempt},{normal}")];
    assert!(DOCUMENT.contains(&taxes[0]));
    let without_odd_letters = |text: &str| {
        text.replace("{name}", "Cliente de Exemplo")
            .replace("{nif}", "599999993")
            .replace("hora 😀", "h")
            .replace("Reuniões 🎂", "Reuniões")
    };
    let invoice = without_odd_letters(&DOCUMENT.replace(&taxes[0], &taxes[1]))
        .replace(normal, exact)
        .replace(
            r#""net":"105.02","vat":"3.45""#,
            r#""net":"105.015","vat":"3.45345""#,
        )
        .replace(
            r#""gross":"108.47","#,
            r#""gross":"108.47","exact_amounts":true,"#,
        );
    let mut invoices = Vec::new();
    let mut previous_signature = None;
    for _ in 1..=2 {
        let draft = company.draft(&mut app).await;
        let exempt = "update draft_lines set vat_category = 'ISE', vat_percent = 0,
                exemption_code = 'M07' where line_number = 3";
        company.run(&mut app, exempt).await.unwrap();
        let document = company.issue(&issuer, draft).await.unwrap();
        same_bytes(&signer, &invoice, &document, &mut previous_signature, "");
        invoices.push(draft);
    }
    let lines = [(1, "1", "10.01")];
    let note = company.note(&mut app, notes, invoices[1], &lines).await;
    let note = company.issue(&issuer, note).await.unwrap();
    let invoice = invoices[1].to_string();
    same_bytes(
        &signer,
        &without_odd_letters(NOTE)
            .replace(r#""vat":"2.30""#, r#""vat":"2.3023""#)
            .replace(
                r#""gross":"12.31","#,
                r#""gross":"12.31","exact_amounts":true,"#,
            ),
        &note,
        &mut None,
        &invoice,
    );
}

/// Whether a document is this text, signed after the one before it.
fn same_bytes(
    signer: &Signer,
    text: &str,
    document: &Document,
    previous_signature: &mut Option<String>,
    invoice: &str,
) {
    let signature = signer
        .sign(&SignRequest {
            date: document.date.clone(),
            system_entry_date: document.system_entry_date.clone(),
            number: document.document_number.clone(),
            gross: document.gross.clone(),
            previous_signature: previous_signature.take(),
        })
        .unwrap();
    assert_eq!(document.signature, signature);
    let text = text
        .replace("{company}", &document.company_id.to_string())
        .replace("{id}", &document.id.to_string())
        .replace("{series}", &document.series_id.to_string())
        .replace("{customer}", &document.customer_id.unwrap().to_string())
        .replace("{product}", &document.lines[0].product_id.to_string())
        .replace("{invoice}", invoice)
        .replace("{number}", &document.number.to_string())
        .replace("{date}", &document.date)
        .replace("{time}", &document.system_entry_date)
        .replace("{saved_at}", &document.saved_at.to_string())
        .replace("{signature}", &signature);
    // The older ones don't have it.
    let sheet = document.sheet_hash.as_deref().unwrap();
    let text = text.strip_suffix('}').unwrap();
    let text = format!(r#"{text},"sheet_hash":"{sheet}"}}"#);
    let mut now = document.clone();
    now.content_hash.clear();
    assert_eq!(serde_json::to_string(&now).unwrap(), text);
    assert_eq!(document.content_hash, sha256(&text));
    *previous_signature = Some(signature);
}

fn sha256(text: &str) -> String {
    let hash = Sha256::digest(text);
    hash.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The name and the NIF of the customer, the unit and a description are ones that can't be issued any more, because their PDF would
/// have an empty box or nothing at all. A note has to copy them from its invoice.
async fn documents_are_still_intact(migrations: usize, name: &str, at_once: bool) {
    let server = Server::empty().await;
    first_tables(&server, migrations).await;
    let signing = Signing::start(&server);
    let signer = signing.signer();
    let mut app = server.connect(APP).await;
    let company = Company::before_access(&server, &mut app, 1).await;
    let renamed = |name: &str, unit: &str| {
        format!("update customers set name = '{name}'; update products set unit = '{unit}'")
    };
    company
        .run(&mut app, &renamed(name, "hora 😀"))
        .await
        .unwrap();
    let copied = format!("update customers set nif = '{NIF}'");
    company.run(&mut app, &copied).await.unwrap();
    let mut previous_signature = None;
    let mut drafts: Vec<Uuid> = Vec::new();
    let mut hashes = Vec::new();
    for number in 1..=3 {
        let draft = company.draft(&mut app).await;
        // The time has to be the one of the transaction that saves it.
        let begin = format!("begin; set local open_fatura.company_id = '{}'", company.id);
        app.execute(AssertSqlSafe(begin)).await.unwrap();
        let now: String = app.fetch_one(NOW).await.unwrap().get(0);
        let (time, saved_at) = now.split_once(' ').unwrap();
        let signature = signer
            .sign(&SignRequest {
                date: time[..10].into(),
                system_entry_date: time.into(),
                number: format!("FT A/{number}"),
                gross: "108.47".into(),
                previous_signature: previous_signature.take(),
            })
            .unwrap();
        let document = DOCUMENT
            .replace("{company}", &company.id.to_string())
            .replace("{name}", name)
            .replace("{nif}", NIF)
            .replace("{id}", &draft.to_string())
            .replace("{series}", &company.series[0].to_string())
            .replace("{customer}", &company.customer.to_string())
            .replace("{product}", &company.product.to_string())
            .replace("{number}", &number.to_string())
            .replace("{date}", &time[..10])
            .replace("{time}", time)
            .replace("{saved_at}", saved_at)
            .replace("{signature}", &signature);
        let hash = sha256(&document);
        let save = format!(
            "select issue_document('{document}'::jsonb || '{{\"content_hash\": \"{hash}\"}}'); commit"
        );
        app.execute(sqlx::raw_sql(AssertSqlSafe(save)))
            .await
            .unwrap();
        previous_signature = Some(signature);
        drafts.push(draft);
        hashes.push(hash);
        if migrations > 2 && number == 1 {
            let begin = format!("begin; set local open_fatura.company_id = '{}'", company.id);
            app.execute(AssertSqlSafe(begin)).await.unwrap();
            let now: String = app.fetch_one(NOW).await.unwrap().get(0);
            let (time, saved_at) = now.split_once(' ').unwrap();
            let cancellation = CANCELLATION
                .replace("{company}", &company.id.to_string())
                .replace("{id}", &draft.to_string())
                .replace("{time}", time)
                .replace("{saved_at}", saved_at);
            let hash = sha256(&cancellation);
            let save = format!(
                "select cancel_document('{cancellation}'::jsonb || '{{\"content_hash\": \"{hash}\"}}'); commit"
            );
            app.execute(sqlx::raw_sql(AssertSqlSafe(save)))
                .await
                .unwrap();
        }
    }

    let mut old_note = None;
    if migrations > 3 {
        let series = company.add_series(&mut app, "NC", "V").await;
        let lines = [(1, "1", "10.01")];
        let draft = company.note(&mut app, series, drafts[1], &lines).await;
        let begin = format!("begin; set local open_fatura.company_id = '{}'", company.id);
        app.execute(AssertSqlSafe(begin)).await.unwrap();
        let now: String = app.fetch_one(NOW).await.unwrap().get(0);
        let (time, saved_at) = now.split_once(' ').unwrap();
        let signature = signer
            .sign(&SignRequest {
                date: time[..10].into(),
                system_entry_date: time.into(),
                number: "NC V/1".into(),
                gross: "12.31".into(),
                previous_signature: None,
            })
            .unwrap();
        let note = NOTE
            .replace("{company}", &company.id.to_string())
            .replace("{name}", name)
            .replace("{nif}", NIF)
            .replace("{id}", &draft.to_string())
            .replace("{series}", &series.to_string())
            .replace("{customer}", &company.customer.to_string())
            .replace("{product}", &company.product.to_string())
            .replace("{invoice}", &drafts[1].to_string())
            .replace("{date}", &time[..10])
            .replace("{time}", time)
            .replace("{saved_at}", saved_at)
            .replace("{signature}", &signature);
        let hash = sha256(&note);
        let save = format!(
            "select issue_document('{note}'::jsonb || '{{\"content_hash\": \"{hash}\"}}'); commit"
        );
        app.execute(sqlx::raw_sql(AssertSqlSafe(save)))
            .await
            .unwrap();
        old_note = Some((draft, hash));
    }

    let mut owner = server.connect(OWNER).await;
    if at_once {
        let mut tx = owner.begin().await.unwrap();
        tx.execute("set constraints all immediate").await.unwrap();
        open_fatura_servidor::migrate_copy(&mut tx).await.unwrap();
        tx.commit().await.unwrap();
        // Or it would be a copy, where nobody can issue.
        let use_it = "select know_this_database()";
        owner.execute(use_it).await.unwrap();
    } else {
        open_fatura_servidor::migrate(&mut owner).await.unwrap();
    }
    owner.execute("analyze").await.unwrap();
    // The ones that have no sheet, and no other after them.
    let mut admin = server.connect(ADMIN).await;
    let before = "select string_agg(s.kind || ' ' || s.code || '/' || b.last_number, ' ' order by s.kind)
        from series_before_sheets b join series s on s.company_id = b.company_id and s.id = b.series_id";
    let before: String = sqlx::query_scalar(before)
        .fetch_one(&mut admin)
        .await
        .unwrap();
    let last = if migrations > 3 {
        "FT A/3 NC V/1"
    } else {
        "FT A/3"
    };
    assert_eq!(before, last);
    company.let_in(&server).await;
    let checker = checker(&server, signing.key()).await;
    let issuer = issuer(&server, signing.key(), signing.program()).await;
    // The migration doesn't know which key it was. Another one can't take its place, and it can't be used
    // until a document proves it.
    let new = Company::another(&server, 1).await;
    let draft = new.draft(&mut app).await;
    let early = new.issue(&issuer, draft).await;
    assert!(matches!(early, Err(IssueError::KeyNotProved)), "{early:?}");
    let other = Signing::in_folder(&server, "other", 1);
    let wrong = common::checker(&server, other.key()).await;
    // Only one company has documents, so this alone could be a document that was changed.
    assert_eq!(wrong.wrong_keys().await.unwrap(), BTreeMap::new());
    let early = new.issue(&issuer, draft).await;
    assert!(matches!(early, Err(IssueError::KeyNotProved)), "{early:?}");
    assert_eq!(checker.wrong_keys().await.unwrap(), BTreeMap::new());
    let known = BTreeMap::from([(1, WrongKey::Another)]);
    assert_eq!(wrong.wrong_keys().await.unwrap(), known);
    assert_eq!(new.issue(&issuer, draft).await.unwrap().number, 1);
    let problems = checker.verify(company.id).await.unwrap();
    assert_eq!(problems, Vec::<String>::new());
    // With the one of the other company.
    let all = if migrations > 3 { 5 } else { 4 };
    assert_eq!(common::read_as_before(&server).await, all);
    for (number, draft) in (1..).zip(&drafts) {
        let document = company.issue(&issuer, *draft).await.unwrap();
        assert_eq!(document.number, number);
        assert_eq!(
            document.content_hash,
            hashes[usize::try_from(number).unwrap() - 1]
        );
    }
    let request = company.request(drafts[0], "");
    let first = issuer.issue(request).await.unwrap();
    assert_eq!(first.cancellation.is_some(), migrations > 2);
    if let Some((note, hash)) = old_note {
        assert_eq!(
            company.issue(&issuer, note).await.unwrap().content_hash,
            hash
        );
        // It counts for what's left to correct, and has to go before its invoice.
        let series = company.add_series(&mut app, "NC", "W").await;
        let draft = Uuid::now_v7();
        let correction = format!(
            "insert into drafts (company_id, id, series_id, corrects_document_id, correction_reason)
                 values ('{0}', '{draft}', '{series}', '{1}', 'Taxa errada');
             insert into draft_lines (company_id, draft_id, line_number, corrects_line,
                     corrects_vat, vat_category, vat_percent)
                 values ('{0}', '{draft}', 1, 1, true, 'RED', 6)",
            company.id, drafts[1]
        );
        company.run(&mut app, &correction).await.unwrap();
        let correction = company.issue(&issuer, draft).await.unwrap();
        // The invoice still has 1.15 of VAT for the 5.005 that are left, which should be 0.3003.
        assert_eq!(correction.vat, "0.8497");
        for document in [draft, note] {
            company.cancel(&issuer, document, "Engano").await.unwrap();
        }
    }
    // The series goes on, and the old documents can be corrected and cancelled.
    company
        .run(&mut app, &renamed("Cliente de Exemplo", "h"))
        .await
        .unwrap();
    // Neither can change any more, so new sales go to another record of the same customer (Despacho n.º
    // 8632/2014, 3.3.3 and 3.3.4).
    let draft = company.draft(&mut app).await;
    let other = Uuid::now_v7();
    let again = format!(
        "insert into customers (company_id, id, code, nif, name, address, city, postal_code, country)
             select company_id, '{other}', 'C2', '599999993', name, address, city, postal_code, country
             from customers where id = '{}';
         update drafts set customer_id = '{other}' where id = '{draft}'",
        company.customer
    );
    company.run(&mut app, &again).await.unwrap();
    let next = company.issue(&issuer, draft).await.unwrap();
    assert_eq!(next.document_number, "FT A/4");
    let cancelled = company.cancel(&issuer, drafts[1], "Engano").await;
    assert_eq!(cancelled.unwrap().document_id, drafts[1]);
    let notes = company.add_series(&mut app, "NC", "N").await;
    let lines = [(1, "1.50", "10.01"), (2, "2", "45")];
    let note = company.note(&mut app, notes, drafts[2], &lines).await;
    let note = company.issue(&issuer, note).await.unwrap();
    assert_eq!(note.gross, "108.47");
    let problems = checker.verify(company.id).await.unwrap();
    assert_eq!(problems, Vec::<String>::new());
}

/// With one line, and these amounts.
fn one_line(text: &str, [net, vat, gross]: [&str; 3], [quantity, price]: [&str; 2]) -> String {
    let (start, rest) = text.split_once(r#""taxes":["#).unwrap();
    let (_, rest) = rest.split_once(r#""signature":"#).unwrap();
    let rest = rest.split_once(r#",{"line_number":2,"#);
    let rest = rest.map_or_else(
        || text.split_once(r#""signature":"#).unwrap().1.to_string(),
        |(first, _)| format!("{first}]}}"),
    );
    let (before, line) = rest.split_once(r#""quantity":""#).unwrap();
    let (_, after) = line.split_once(r#","discount_percent""#).unwrap();
    let tax = format!(
        r#"{{"tax_region":"PT","vat_category":"NOR","vat_percent":"23","base":"{net}","vat":"{vat}"}}"#
    );
    format!(
        r#"{start}"taxes":[{tax}],"net":"{net}","vat":"{vat}","gross":"{gross}","signature":{before}"quantity":"{quantity}","unit_price":"{price}","discount_percent"{after}"#
    )
}

/// Each version of the program used to round the base and the VAT of each rate, and each note only its own lines. What
/// was issued like that stays as it is, and the notes after the update give back the rest of the invoice.
#[tokio::test]
async fn invoices_and_notes_in_cents_can_be_finished() {
    // As that version wrote them: 3 x 10.01 with a unit back, and 10 x 1.3328 with two discounts of half the price.
    let sold = [
        (["30.03", "6.91", "36.94"], ["3", "10.01"]),
        (["13.33", "3.07", "16.40"], ["10", "1.3328"]),
    ];
    let credited = [
        (0, ["10.01", "2.30", "12.31"], ["1", "10.01"]),
        (1, ["6.66", "1.53", "8.19"], ["10", "0.6664"]),
        (1, ["6.66", "1.53", "8.19"], ["10", "0.6664"]),
    ];
    let server = Server::empty().await;
    first_tables(&server, 6).await;
    let signing = Signing::start(&server);
    let signer = signing.signer();
    let mut app = server.connect(APP).await;
    let company = Company::before_access(&server, &mut app, 1).await;
    let series = company.add_series(&mut app, "NC", "V").await;
    let (mut invoices, mut notes): (Vec<Uuid>, Vec<Uuid>) = (Vec::new(), Vec::new());
    let mut previous: [Option<String>; 2] = [None, None];
    let invoice = sold.map(|it| (None, it.0, it.1));
    let note = credited.map(|it| (Some(it.0), it.1, it.2));
    for (corrects, amounts, line) in invoice.into_iter().chain(note) {
        let (draft, template, series, number) = match corrects {
            None => {
                let draft = company.draft(&mut app).await;
                (draft, DOCUMENT, company.series[0], invoices.len() + 1)
            }
            Some(place) => {
                let corrected: usize = place;
                let lines = [(1, line[0], line[1])];
                let draft = company
                    .note(&mut app, series, invoices[corrected], &lines)
                    .await;
                (draft, NOTE, series, notes.len() + 1)
            }
        };
        let begin = format!("begin; set local open_fatura.company_id = '{}'", company.id);
        app.execute(AssertSqlSafe(begin)).await.unwrap();
        let now: String = app.fetch_one(NOW).await.unwrap().get(0);
        let (time, saved_at) = now.split_once(' ').unwrap();
        let name = if corrects.is_some() { "NC V" } else { "FT A" };
        let previous = &mut previous[usize::from(corrects.is_some())];
        let signature = signer
            .sign(&SignRequest {
                date: time[..10].into(),
                system_entry_date: time.into(),
                number: format!("{name}/{number}"),
                gross: amounts[2].into(),
                previous_signature: previous.take(),
            })
            .unwrap();
        let mut text = one_line(template, amounts, line)
            .replace("hora 😀", "h")
            .replace("{company}", &company.id.to_string())
            .replace("{name}", "Cliente de Exemplo")
            .replace("{nif}", "599999993")
            .replace("{id}", &draft.to_string())
            .replace("{series}", &series.to_string())
            .replace("{customer}", &company.customer.to_string())
            .replace("{product}", &company.product.to_string())
            .replace("{date}", &time[..10])
            .replace("{time}", time)
            .replace("{saved_at}", saved_at)
            .replace("{signature}", &signature);
        text = match corrects {
            None => text.replace("{number}", &number.to_string()),
            Some(place) => text
                .replace("{invoice}", &invoices[place].to_string())
                .replace("FT A/2", &format!("FT A/{}", place + 1))
                .replace(r#""number":1,"#, &format!(r#""number":{number},"#))
                .replace("NC V/1", &format!("NC V/{number}"))
                .replace("NCV000000-1", &format!("NCV000000-{number}"))
                .replace(
                    r#""units_returned":true"#,
                    &format!(r#""units_returned":{}"#, place == 0),
                ),
        };
        let hash = sha256(&text);
        let save = format!(
            "select issue_document('{text}'::jsonb || '{{\"content_hash\": \"{hash}\"}}'); commit"
        );
        app.execute(sqlx::raw_sql(AssertSqlSafe(save)))
            .await
            .unwrap();
        *previous = Some(signature);
        if corrects.is_some() {
            &mut notes
        } else {
            &mut invoices
        }
        .push(draft);
    }

    let mut owner = server.connect(OWNER).await;
    open_fatura_servidor::migrate(&mut owner).await.unwrap();
    company.let_in(&server).await;
    let checker = checker(&server, signing.key()).await;
    let issuer = issuer(&server, signing.key(), signing.program()).await;
    // A document proves which key it is.
    assert_eq!(checker.wrong_keys().await.unwrap(), BTreeMap::new());
    let clean = Vec::<String>::new();
    assert_eq!(checker.verify(company.id).await.unwrap(), clean);
    for (invoice, (amounts, _)) in invoices.iter().zip(sold) {
        let invoice = company.issue(&issuer, *invoice).await.unwrap();
        assert_eq!([&*invoice.net, &*invoice.vat, &*invoice.gross], amounts);
        assert!(invoice.exact_amounts.is_none() && invoice.totals_add_up());
    }
    for (note, (_, amounts, _)) in notes.iter().zip(credited) {
        let note = company.issue(&issuer, *note).await.unwrap();
        assert_eq!([&*note.net, &*note.vat, &*note.gross], amounts);
        assert_eq!(note.exact_amounts, None);
        // Everything in it is in cents, so what shows always gives the total.
        assert!(note.totals_add_up());
        // They settled nothing, and their page can't say now that they did.
        assert_eq!(note.settled(), None);
    }
    // The next notes take the VAT of what comes back, and the last one what is left.
    for expected in [["10.01", "2.3046", "12.31"], ["10.01", "2.3054", "12.32"]] {
        let lines = [(1, "1", "10.01")];
        let note = company.note(&mut app, series, invoices[0], &lines).await;
        let note = company.issue(&issuer, note).await.unwrap();
        assert_eq!([&*note.net, &*note.vat, &*note.gross], expected);
        assert_eq!(note.exact_amounts, Some(true));
    }
    // Two cents of the other one stay, because nothing is left in its lines. No other note can take them.
    for invoice in invoices {
        let left = issuer.correctable(company.id, &company.ana, invoice).await;
        let left = left.unwrap();
        assert!(left.is_credited());
        assert_eq!(left.left, []);
    }
    assert_eq!(checker.verify(company.id).await.unwrap(), clean);

    // Whoever changes by which rule a document was made, in either direction, changes the document.
    let mut admin = server.connect(ADMIN).await;
    for (number, before, after) in [("NC V/1", "null", "true"), ("NC V/4", "true", "null")] {
        let change = |to: &str| {
            format!("update documents set exact_amounts = {to} where document_number = '{number}'")
        };
        let without_triggers = "set session_replication_role = replica;
            alter table documents drop constraint if exists documents_are_exact";
        admin.execute(without_triggers).await.unwrap();
        admin.execute(AssertSqlSafe(change(after))).await.unwrap();
        let problems = checker.verify(company.id).await.unwrap();
        assert!(
            problems.iter().any(|it| it.contains(number)),
            "{problems:?}"
        );
        admin.execute(AssertSqlSafe(change(before))).await.unwrap();
        assert_eq!(checker.verify(company.id).await.unwrap(), clean);
    }
}

/// Whoever had several companies in the same tables gets told why, and loses none of them.
#[tokio::test]
async fn a_database_with_two_companies_is_not_updated() {
    let server = Server::empty().await;
    first_tables(&server, 8).await;
    let mut admin = server.connect(ADMIN).await;
    let companies = "insert into companies (nif, name, address, city, postal_code)
                     select nif, 'Empresa', 'Rua', 'Lisboa', '1000-001'
                     from unnest(array['599999993', '599999990']) as nif";
    admin.execute(companies).await.unwrap();
    let mut owner = server.connect(OWNER).await;
    let refused = open_fatura_servidor::migrate(&mut owner).await.unwrap_err();
    let refused = refused.to_string();
    assert!(refused.contains("a database of its own"), "{refused}");
    let there: i64 = sqlx::query_scalar("select count(*) from companies")
        .fetch_one(&mut admin)
        .await
        .unwrap();
    assert_eq!(there, 2);
    let mut app = server.connect(APP).await;
    assert!(!is_migrated(&mut app).await.unwrap());
}

/// Whoever marked one before can still take it back: the program tells them that they saw one mark.
#[tokio::test]
async fn a_mistake_from_before_can_be_taken_back() {
    let server = before_migration("0055_not_a_mistake.sql").await;
    let mut admin = server.connect(ADMIN).await;
    let insert = "set session_replication_role = replica;
        insert into sent_emails (company_id, id, document_id, document_date, customer_id, revision, email, is_test,
                is_original, user_code, at, outcome, mistake_by, mistake_at)
            select uuidv7(), uuidv7(), uuidv7(), '2027-01-04', uuidv7(), 1, 'a@exemplo.pt', true, true, 'ana', now(),
                'accepted', who, case when who is not null then now() end
            from (values ('chefe'), (null)) said (who)";
    admin.execute(insert).await.unwrap();
    let mut owner = server.connect(OWNER).await;
    open_fatura_servidor::migrate(&mut owner).await.unwrap();
    let marks = "select array_agg(marks order by mistake_by) from sent_emails";
    let marks: Vec<i32> = sqlx::query_scalar(marks)
        .fetch_one(&mut admin)
        .await
        .unwrap();
    assert_eq!(marks, [1, 0]);
}
