// SPDX-License-Identifier: AGPL-3.0-or-later
//! What the program needs to start, and what it says when something is wrong.

use super::common::{ADMIN, APP, CHECKS, OWNER};
use super::*;
use crate::config::Database;
use crate::services::{Patience, connect, owner, refused as told, update};
use sqlx::error::{DatabaseError, ErrorKind};
use sqlx::{AssertSqlSafe, Executor};
use std::borrow::Cow;

async fn refused(outside: Outside) -> String {
    match Companies::open(&outside, common::producer()).await {
        Ok(_) => panic!("it should have been refused"),
        Err(reason) => reason,
    }
}

#[tokio::test]
async fn the_tables_come_first() {
    let place = Place::shared().await;
    let postgres = common::Server::empty().await;
    let variables = [("OPEN_FATURA_DATABASE".into(), postgres.address().into())];
    let outside = Outside {
        database: Database::read(variables).unwrap(),
        ..place.outside.clone()
    };
    let reason = refused(outside.clone()).await;
    assert!(reason.contains("open-fatura migrate"), "{reason}");
    assert!(!update(&outside.database).await.unwrap());
    // Again changes nothing.
    assert!(update(&outside.database).await.unwrap());
    let reason = refused(outside.clone()).await;
    assert!(reason.contains("open-fatura create-company"), "{reason}");
    common::Company::new(&postgres, 1).await;
    assert!(Companies::open(&outside, common::producer()).await.is_ok());
}

/// An error with any code. Postgres never gives most of them.
#[derive(Debug)]
struct Fake(String);

impl std::fmt::Display for Fake {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("too many")
    }
}

impl std::error::Error for Fake {}

impl DatabaseError for Fake {
    fn message(&self) -> &str {
        "too many"
    }
    fn code(&self) -> Option<Cow<'_, str>> {
        Some((&*self.0).into())
    }
    fn as_error(&self) -> &(dyn std::error::Error + Send + Sync + 'static) {
        self
    }
    fn as_error_mut(&mut self) -> &mut (dyn std::error::Error + Send + Sync + 'static) {
        self
    }
    fn into_error(self: Box<Self>) -> Box<dyn std::error::Error + Send + Sync + 'static> {
        self
    }
    fn kind(&self) -> ErrorKind {
        ErrorKind::Other
    }
}

/// Something else can be in the place of Postgres, and send any text. The first ones could pass by themselves.
#[test]
fn a_code_that_postgres_never_writes_is_not_shown() {
    for (code, shown) in [
        ("53300", true),
        ("42P07", true),
        (&*format!("53{}", "A".repeat(5000)), false),
        ("53-00", false),
        ("5330a", false),
        ("533000", false),
        ("5330", false),
        ("4é00", false),
        ("", false),
    ] {
        let said = told(&sqlx::Error::Database(Box::new(Fake(code.into()))), OWNER);
        assert_eq!(said.contains("código"), shown, "{code}");
        assert!(said.len() < 300, "{code}");
    }
}

/// Its code says what was missing. The text can have what is in the tables, so nobody sees it.
#[tokio::test]
async fn whoever_is_refused_by_a_busy_postgres_knows_its_code() {
    let place = Place::new().await;
    let mut admin = place.postgres.connect(ADMIN).await;
    // In the middle of something, and then before it.
    let slow = "set statement_timeout = 1; select pg_sleep(9)";
    let ended = admin.execute(slow).await.unwrap_err();
    let ended = told(&ended, OWNER);
    let full = format!("alter role {APP} connection limit 0");
    admin.execute(AssertSqlSafe(full)).await.unwrap();
    let full = connect(&place.outside.database, APP, Patience::None).await;
    for (said, code) in [(ended, "57014"), (full.unwrap_err(), "53300")] {
        let expected = format!("nos registos do Postgres, a esta hora. O código do erro é {code}.");
        assert!(said.ends_with(&expected), "{code}");
        for text in ["canceling", "too many", APP] {
            assert!(!said.contains(text), "{code}: {text}");
        }
    }
    // It said nothing, so there is no code.
    let lost = told(&sqlx::Error::PoolTimedOut, APP);
    assert!(!lost.contains("código"));
}

/// The one that is installed again after an update. Nothing is wrong with the documents, so it says which one to install.
#[tokio::test]
async fn the_tables_of_a_newer_version_are_left_alone() {
    let place = Place::new().await;
    common::Company::new(&place.postgres, 1).await;
    let mut admin = place.postgres.connect(ADMIN).await;
    // What a migration leaves: its row, and its number in the function.
    let newer =
        "insert into _sqlx_migrations (version, description, success, checksum, execution_time)
            values (9999, 'newer', true, 'x', 0);
        create or replace function tables_version() returns bigint language sql immutable
            as 'select 9999::bigint'";
    admin.execute(newer).await.unwrap();
    for reason in [
        refused(place.outside.clone()).await,
        update(&place.outside.database).await.unwrap_err(),
        // The commands of whoever installs the program, such as the one that creates a series.
        owner(&place.outside.database).await.unwrap_err(),
    ] {
        assert!(reason.contains("alguém já a atualizou"), "{reason}");
        assert!(
            reason.contains("Instale a versão que a atualizou"),
            "{reason}"
        );
    }
}

/// It would only say what the migration says, in English and with nothing to do about it.
#[tokio::test]
async fn an_old_database_with_two_companies_is_explained() {
    let place = Place::new().await;
    for _ in 0..2 {
        common::Company::new(&place.postgres, 1).await;
    }
    // As it was before the last migration.
    let mut admin = place.postgres.connect(ADMIN).await;
    let before = "drop index only_one_company; delete from _sqlx_migrations where version = 16";
    admin.execute(before).await.unwrap();
    let reason = update(&place.outside.database).await.unwrap_err();
    assert!(reason.contains("mais do que uma empresa"), "{reason}");
    assert!(reason.contains("Nada se apagou"), "{reason}");
}

/// The same for receipts from before they were signed.
#[tokio::test]
async fn an_old_database_with_unsigned_receipts_is_explained() {
    let place = Place::new().await;
    // As it was before that migration, and without the protections.
    let mut admin = place.postgres.connect(ADMIN).await;
    let before = "delete from _sqlx_migrations where version = 17;
        alter table receipts drop column signature cascade, drop column key_version cascade,
            drop column sheet_hash cascade;
        set session_replication_role = replica;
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
        ))).* from pg_attribute
        where attrelid = 'receipts'::regclass and attnum > 0 and not attisdropped";
    admin.execute(before).await.unwrap();
    let reason = update(&place.outside.database).await.unwrap_err();
    assert!(reason.contains("antes de serem assinados"), "{reason}");
    assert!(reason.contains("rename to antiga"), "{reason}");
}

/// The same for what was withheld before the program kept of which document it is.
#[tokio::test]
async fn an_old_database_with_tax_of_no_document_is_explained() {
    let place = Place::new().await;
    // As it was before that migration, and without the protections.
    let mut admin = place.postgres.connect(ADMIN).await;
    let before = "delete from _sqlx_migrations where description = 'withheld lines';
        alter table receipt_withholdings drop column document_id cascade;
        drop function check_withheld_lines cascade;
        set session_replication_role = replica;
        insert into receipt_withholdings (company_id, receipt_id, line_number, kind, description, amount)
            values (uuidv7(), uuidv7(), 1, 'IRS', 'x', 1.00)";
    admin.execute(before).await.unwrap();
    let reason = update(&place.outside.database).await.unwrap_err();
    for part in [
        "não dizem de que fatura",
        "Nada se apagou",
        "rename to antiga",
        "create-company",
    ] {
        assert!(reason.contains(part), "{part}: {reason}");
    }
}

/// Each reason says what to do, and has nothing that Postgres said.
#[tokio::test]
async fn an_account_that_is_wrong_is_explained() {
    let place = Place::new().await;
    common::Company::new(&place.postgres, 1).await;
    let outside = place.outside.clone();
    let mut admin = place.postgres.connect(ADMIN).await;
    for (break_it, fix_it, account, expected) in [
        (
            format!("grant {OWNER} to {APP}"),
            format!("revoke {OWNER} from {APP}"),
            APP,
            "privilégios a mais",
        ),
        (
            format!("alter role {CHECKS} bypassrls"),
            format!("alter role {CHECKS} nobypassrls"),
            CHECKS,
            "privilégios a mais",
        ),
        (
            format!("alter role {APP} nologin"),
            format!("alter role {APP} login"),
            APP,
            "setup.sql",
        ),
        (
            format!("alter role {CHECKS} rename to other"),
            format!("alter role other rename to {CHECKS}"),
            CHECKS,
            "setup.sql",
        ),
    ] {
        admin.execute(AssertSqlSafe(break_it)).await.unwrap();
        let reason = refused(outside.clone()).await;
        assert!(reason.contains(account), "{reason}");
        assert!(reason.contains(expected), "{reason}");
        assert!(!reason.contains("role"), "{reason}");
        admin.execute(AssertSqlSafe(fix_it)).await.unwrap();
    }
    assert!(Companies::open(&outside, common::producer()).await.is_ok());
    let address = place.postgres.address().replace("open_fatura", "other");
    let variables = [("OPEN_FATURA_DATABASE".into(), address.into())];
    let database = Database::read(variables).unwrap();
    let reason = refused(Outside {
        database,
        ..outside
    });
    let reason = reason.await;
    assert!(reason.contains("open-fatura create-company"), "{reason}");
}

/// `createdb` can choose another encoding by itself, from the language of the machine.
#[tokio::test]
async fn the_database_has_to_be_in_utf_8() {
    let postgres = common::Server::empty().await;
    let mut admin = postgres.connect(ADMIN).await;
    let create = format!(
        "create database other owner {OWNER} encoding 'SQL_ASCII' locale 'C' template template0"
    );
    admin.execute(AssertSqlSafe(create)).await.unwrap();
    let address = postgres.address().replace("/open_fatura", "/other");
    let variables = [("OPEN_FATURA_DATABASE".into(), address.into())];
    let database = Database::read(variables).unwrap();
    let place = Place::shared().await;
    let outside = Outside {
        database,
        ..place.outside.clone()
    };
    for reason in [
        update(&outside.database).await.unwrap_err(),
        refused(outside.clone()).await,
    ] {
        assert!(reason.contains("createdb -E UTF8 -T template0"), "{reason}");
    }
}

/// With a wrong key every document looks changed. The program doesn't start, and stops nobody.
#[tokio::test]
async fn wrong_keys_stop_no_company() {
    let place = Arc::new(Place::new().await);
    let limits = Limits::default();
    let server = Connected::start_in(place, limits, Screens::default()).await;
    let postgres = &server.place.postgres;
    let outside = server.place.outside.clone();
    let other = Signing::with_version(postgres, 2);
    let (right, second) = (outside.keys.join("1.txt"), other.keys().join("2.txt"));
    let kept = fs::read(&right).unwrap();
    // Nobody signed anything yet, so nobody can tell.
    fs::copy(&second, &right).unwrap();
    assert!(Companies::open(&outside, common::producer()).await.is_ok());
    fs::write(&right, &kept).unwrap();

    let signing = &server.place.signing;
    let issuer = common::issuer(postgres, signing.key(), signing.program()).await;
    let mut app = postgres.connect(APP).await;
    let mut documents = Vec::new();
    for _ in 0..2 {
        let draft = server.company.draft(&mut app).await;
        documents.push(server.company.issue(&issuer, draft).await.unwrap().id);
    }
    assert!(Companies::open(&outside, common::producer()).await.is_ok());
    // The wrong one, and then none for that version.
    fs::copy(&second, &right).unwrap();
    let reason = refused(outside.clone()).await;
    assert!(
        reason.contains("1.txt não é a chave que a base de dados conhece"),
        "{reason}"
    );
    assert!(!reason.contains("alterou"), "{reason}");
    fs::copy(&second, outside.keys.join("2.txt")).unwrap();
    fs::remove_file(&right).unwrap();
    let reason = refused(outside.clone()).await;
    assert!(reason.contains("Falta a versão 1,"), "{reason}");
    assert!(!reason.contains("alterou"), "{reason}");
    let stopped = "select count(*) from integrity_failures";
    assert_eq!(server.company.get::<i64>(&mut app, stopped).await, 0);

    // In an older installation nobody knows which key it was. With another company, the doubt can't keep it
    // from working, and no check stops the first one.
    let mut admin = postgres.connect(ADMIN).await;
    let forget = "set session_replication_role = replica;
        update signing_keys set public_key = null";
    admin.execute(forget).await.unwrap();
    let reason = refused(outside.clone()).await;
    assert!(
        reason.contains("foram os documentos que alguém alterou"),
        "{reason}"
    );
    let another = common::Company::new(postgres, 1).await;
    let companies = Companies::open(&outside, common::producer()).await.unwrap();
    assert!(companies.check_all(LONG).await);
    assert_eq!(server.company.get::<i64>(&mut app, stopped).await, 0);
    let services = companies.of(another.id).await.unwrap();
    let company = services.access.company(another.id, &another.ana).await;
    assert!(!company.unwrap().stopped);

    // One document that was changed isn't a wrong key: the program starts, and stops the company.
    fs::write(&right, &kept).unwrap();
    let change = format!(
        "set session_replication_role = replica;
         update documents set customer_name = 'Outro' where id = '{}'",
        documents[1]
    );
    admin.execute(AssertSqlSafe(change)).await.unwrap();
    let companies = Companies::open(&outside, common::producer()).await.unwrap();
    companies.check_all(LONG).await;
    assert_eq!(server.company.get::<i64>(&mut app, stopped).await, 1);
}

#[tokio::test]
async fn the_files_have_to_be_the_right_ones() {
    let place = Place::shared().await;
    let outside = place.outside.clone();
    let folder = Folder::new(&[("empty/.keep", ""), ("private/1.txt", "segredo")]);
    let named = |name: &str| {
        let keys = folder.0.join(name.replace('/', "-"));
        fs::create_dir_all(&keys).unwrap();
        fs::copy(outside.keys.join("1.txt"), keys.join(name)).unwrap();
        keys
    };
    for (keys, expected) in [
        (folder.0.join("nowhere"), "ler a pasta"),
        (folder.0.join("empty"), "não tem chaves"),
        (folder.0.join("private"), "não é uma chave pública"),
        (named("public-key.txt"), "1.txt"),
        (named("01.txt"), "1.txt"),
        (named("0.txt"), "1.txt"),
    ] {
        let reason = refused(Outside {
            keys,
            ..outside.clone()
        });
        let reason = reason.await;
        assert!(reason.contains(expected), "{reason}");
        assert!(!reason.contains("segredo"), "{reason}");
    }
    for printing in ["nowhere", "private/1.txt", "private"] {
        let printing = folder.0.join(printing);
        let reason = refused(Outside {
            printing,
            ..outside.clone()
        });
        assert!(reason.await.contains("OPEN_FATURA_PRINTING"));
    }
}

/// Both can start at the same time, when the machine does.
#[tokio::test]
async fn the_program_waits_for_postgres() {
    let mut place = Place::new().await;
    common::Company::new(&place.postgres, 1).await;
    let outside = place.outside.clone();
    place.postgres.crash();
    let opening = tokio::spawn(async move {
        Companies::open(&outside, common::producer())
            .await
            .map(drop)
    });
    sleep(5 * SHORT).await;
    assert!(!opening.is_finished());
    place.postgres.restart();
    let opened = timeout(LONG, opening).await.unwrap().unwrap();
    assert_eq!(opened, Ok(()));
}
