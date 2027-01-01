// SPDX-License-Identifier: AGPL-3.0-or-later
//! An older version of the program with tables that a newer one already changed. It can't tell what that one wrote from
//! something that was changed, so it stops nobody.
#![allow(clippy::unwrap_used)]

mod common;

use common::made_up::made_up;
use common::{ADMIN, APP, OWNER, Setup, setup};
use open_fatura_servidor::{
    Access, AccessError, Code, CompanyDetails, ExportRequest, Invitation, IssueError, NewSeries,
    Particulars, Period, PrintRequest, PrintingProgram, Role, SeriesError, SessionLimits,
    WantedSeries, create_series, invite_administrator, is_migrated, is_newer,
};
use sha2::{Digest, Sha256};
use sqlx::{AssertSqlSafe, Executor};
use std::time::Duration;
use uuid::Uuid;

/// As the next version would leave it.
const UPDATED: &str =
    "create or replace function tables_version() returns bigint language sql immutable
    as 'select 9999::bigint'";

/// Issues an invoice, and writes in it something that this version doesn't know, with the hash of all of it.
async fn with_something_new(it: &mut Setup) -> uuid::Uuid {
    let mut invoice = it.issue().await;
    let id = invoice.id;
    invoice.content_hash = String::new();
    let known = serde_json::to_string(&invoice).unwrap();
    let all = format!("{},\"newer\":true}}", known.strip_suffix('}').unwrap());
    let hash = Sha256::digest(all.as_bytes());
    let hash: String = hash.iter().map(|byte| format!("{byte:02x}")).collect();
    let mut admin = it.server.connect(ADMIN).await;
    let column = "alter table documents add column newer boolean";
    admin.execute(column).await.unwrap();
    let write = format!("update documents set newer = true, content_hash = '\\x{hash}'");
    it.tamper(&write).await;
    id
}

/// Everything that finds out that a document was changed, one after the other, and what each one says.
async fn each_way_to_stop(
    it: &mut Setup,
    id: uuid::Uuid,
) -> Vec<(&'static str, Option<IssueError>)> {
    let draft = it.company.draft(&mut it.app).await;
    let path = it.server.folder().join("saft.xml");
    let (company, issuer) = (&it.company, &it.issuer);
    let export = ExportRequest {
        company: company.id,
        session: &company.chefe,
        period: Period::Year(2026),
        path: &path,
    };
    vec![
        (
            "read",
            issuer.document(company.id, &company.ana, id).await.err(),
        ),
        ("issue", it.try_issue(draft).await.err()),
        ("cancel", company.cancel(issuer, id, "Engano").await.err()),
        ("export", issuer.export_saft(export).await.err()),
        ("check", it.checker.verify(company.id).await.err()),
    ]
}

async fn how_many(it: &Setup, table: &str) -> i64 {
    let mut admin = it.server.connect(ADMIN).await;
    let sql = format!("select count(*) from {table}");
    it.company.get(&mut admin, &sql).await
}

#[tokio::test]
async fn what_a_newer_version_wrote_is_not_a_change() {
    let mut it = setup().await;
    let id = with_something_new(&mut it).await;
    let mut admin = it.server.connect(ADMIN).await;
    assert!(!is_newer(&mut admin).await.unwrap());
    admin.execute(UPDATED).await.unwrap();
    // Everything that this version made is still there, and only this says that there is more.
    assert!(is_migrated(&mut admin).await.unwrap());
    assert!(is_newer(&mut admin).await.unwrap());
    for (what, error) in each_way_to_stop(&mut it, id).await {
        let is_it = matches!(error, Some(IssueError::NewerDatabase));
        assert!(is_it, "{what}: {error:?}");
    }
    assert_eq!(how_many(&it, "integrity_failures").await, 0);
}

/// With every document as it was, and in every series: this version could leave something out of what it writes.
#[tokio::test]
async fn nothing_is_written_in_the_tables_of_a_newer_version() {
    let mut it = setup().await;
    let id = it.issue().await.id;
    let other = it.company.draft_in(&mut it.app, 1).await;
    let person = Invitation {
        user_code: "ines",
        name: "Inês",
        role: Role::Member,
    };
    let chefe = &it.company.chefe;
    let access = access_of(&it).await;
    let invited = access.invite(it.company.id, chefe, person);
    let code = invited.await.unwrap().code;
    let mut admin = it.server.connect(ADMIN).await;
    admin.execute(UPDATED).await.unwrap();
    let company = &it.company;
    let issued = it.try_issue(other).await.err();
    let cancelled = company.cancel(&it.issuer, id, "Engano").await.err();
    let path = it.server.folder().join("saft.xml");
    let export = ExportRequest {
        company: company.id,
        session: &company.chefe,
        period: Period::Year(2026),
        path: &path,
    };
    let exported = it.issuer.export_saft(export).await.err();
    // There is no program here, and nobody gets as far as asking for it.
    let program = PrintingProgram::new(it.server.folder().join("print"));
    let print = PrintRequest {
        company: company.id,
        session: &company.ana,
        document: id,
    };
    let printed = it.issuer.print(&program, print).await.err();
    for (what, error) in [
        ("issue", issued),
        ("cancel", cancelled),
        ("export", exported),
        ("print", printed),
    ] {
        let is_it = matches!(error, Some(IssueError::NewerDatabase));
        assert!(is_it, "{what}: {error:?}");
    }
    assert!(!path.exists());
    // A draft too, as everything else that someone writes.
    let deleted = it.issuer.delete_draft(company.id, &company.ana, other, 1);
    let deleted = format!("{:?}", deleted.await);
    assert!(deleted.contains("NewerDatabase"), "{deleted}");
    changes_nothing(&it, &code).await;
    // What is erased never comes back.
    let marked = it
        .issuer
        .mark_email_mistake(company.id, &company.chefe, other, 0);
    let taken_back = it
        .issuer
        .take_back_email_mistake(company.id, &company.chefe, other, 1);
    let erased = it
        .issuer
        .erase_sent_address(company.id, &company.chefe, other, true);
    for (what, error) in [
        ("mistake", marked.await.err()),
        ("not a mistake", taken_back.await.err()),
        ("erase", erased.await.err()),
    ] {
        let is_it = matches!(error, Some(IssueError::NewerDatabase));
        assert!(is_it, "{what}: {error:?}");
    }
    // Nobody is kept from seeing what this version understands.
    let read = it.issuer.document(company.id, &company.ana, id).await;
    assert!(read.is_ok(), "{read:?}");
    assert_eq!(how_many(&it, "documents").await, 1);
    assert_eq!(how_many(&it, "cancellations").await, 0);
}

async fn access_of(it: &Setup) -> Access {
    let access = Access::new(it.server.pool(APP).await, SessionLimits::default());
    access.await.unwrap()
}

/// The people and the company too. Whoever adds a change to one of them adds it here.
async fn changes_nothing(it: &Setup, code: &Code) {
    let access = access_of(it).await;
    let (company, chefe) = (it.company.id, &it.company.chefe);
    let someone = Uuid::now_v7();
    let person = Invitation {
        user_code: "rita",
        name: "Rita",
        role: Role::Member,
    };
    let details = CompanyDetails {
        name: "Outro Nome",
        address: "Rua do Exemplo",
        city: "Lisboa",
        postal_code: "1000-001",
        time_zone: "Europe/Lisbon",
    };
    let nothing = Particulars::default();
    let mut owner = it.server.connect(OWNER).await;
    let series = NewSeries {
        kind: "FT",
        code: "NOVA",
        validation_code: None,
        cash_vat: false,
        recovers_year: None,
    };
    let created = create_series(&mut owner, company, series).await;
    let is_it = matches!(created, Err(SeriesError::NewerDatabase));
    assert!(is_it, "{created:?}");
    let joined = access.join(code, "rita", made_up("other")).await.err();
    let accepted = access.accept(chefe, code).await.err();
    let ordered = invite_administrator(&mut owner, company, "rui", "Rui").await;
    let logged = how_many(it, "audit_log").await;
    let invited = access.invite(company, chefe, person).await.err();
    let withdrawn = access.withdraw_invitation(company, chefe, someone);
    let changed = access.change_member(company, chefe, someone, 1, "Rita", Role::Reader);
    let removed = access.remove_member(company, chefe, someone, 1);
    let recovered = access.offer_recovery(company, chefe, someone).await.err();
    let asked = access.require_new_password(company, chefe, someone);
    let moved = access
        .change_company(company, chefe, 1, details)
        .await
        .err();
    let written = access.change_company_email(company, chefe, 1, None);
    let described = access.change_particulars(company, chefe, 1, &nothing, false);
    let wanted = WantedSeries {
        id: someone,
        kind: "FT",
        code: "NOVA",
        validation_code: None,
        confirms_never_used: false,
    };
    let created = access.create_series(company, chefe, wanted).await.err();
    for (what, error) in [
        ("create a series", created),
        ("join", joined),
        ("accept", accepted),
        ("invite with the command", ordered.err()),
        ("forget", access.forget_old().await.err()),
        ("invite", invited),
        ("withdraw", withdrawn.await.err()),
        ("change someone", changed.await.err()),
        ("remove", removed.await.err()),
        ("recover", recovered),
        ("another password", asked.await.err()),
        ("company", moved),
        ("email", written.await.err()),
        ("particulars", described.await.err()),
        (
            "rates",
            access.review_rates(company, chefe, 2026).await.err(),
        ),
    ] {
        let is_it = matches!(error, Some(AccessError::NewerDatabase));
        assert!(is_it, "{what}: {error:?}");
    }
    assert_eq!(how_many(it, "audit_log").await, logged);
}

/// Someone else has the series, or the document, and the tables are updated before they let it go.
#[tokio::test]
async fn an_update_while_someone_waits_is_noticed() {
    let mut it = setup().await;
    let id = it.issue().await.id;
    let draft = it.company.draft(&mut it.app).await;
    let mut holder = it.server.connect(ADMIN).await;
    let mut admin = it.server.connect(ADMIN).await;
    let number = "select tables_version()";
    let number: i64 = sqlx::query_scalar(number)
        .fetch_one(&mut admin)
        .await
        .unwrap();
    let program = PrintingProgram::new(it.server.folder().join("print"));
    for (held, what) in [
        ("series", "issue"),
        ("documents", "cancel"),
        ("documents", "print"),
    ] {
        let hold = format!("begin; select from {held} for update");
        holder.execute(AssertSqlSafe(hold)).await.unwrap();
        let ask = async {
            match what {
                "issue" => it.try_issue(draft).await.err(),
                "print" => {
                    let print = PrintRequest {
                        company: it.company.id,
                        session: &it.company.ana,
                        document: id,
                    };
                    it.issuer.print(&program, print).await.err()
                }
                _ => it.company.cancel(&it.issuer, id, "Engano").await.err(),
            }
        };
        let update = async {
            let waiting = "select exists (select from pg_stat_activity
                where wait_event_type = 'Lock' and usename = 'open_fatura_app')";
            while !sqlx::query_scalar::<_, bool>(waiting)
                .fetch_one(&mut admin)
                .await
                .unwrap()
            {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            let updated = format!("begin; {UPDATED}; commit");
            admin.execute(AssertSqlSafe(updated)).await.unwrap();
            holder.execute("commit").await.unwrap();
        };
        let (error, ()) = tokio::join!(ask, update);
        let is_it = matches!(error, Some(IssueError::NewerDatabase));
        assert!(is_it, "{what}: {error:?}");
        let before = UPDATED.replace("9999", &number.to_string());
        admin.execute(AssertSqlSafe(before)).await.unwrap();
    }
    assert_eq!(how_many(&it, "documents").await, 1);
    assert_eq!(how_many(&it, "cancellations").await, 0);
}

/// The same invoice in tables of this version is one that someone changed.
#[tokio::test]
async fn a_change_still_stops_the_company() {
    let mut it = setup().await;
    let id = with_something_new(&mut it).await;
    let (company, issuer) = (&it.company, &it.issuer);
    let read = issuer.document(company.id, &company.ana, id).await;
    assert!(matches!(read, Err(IssueError::Stopped)), "{read:?}");
    assert_eq!(how_many(&it, "integrity_failures").await, 1);
}

/// Whatever keeps the program from knowing the version, the company stops.
#[tokio::test]
async fn an_unknown_version_still_stops_the_company() {
    for break_it in [
        "revoke execute on function tables_version from public, open_fatura_app, open_fatura_checks",
        "drop function tables_version",
        "create or replace function tables_version() returns bigint language sql as 'select null::bigint'",
        "create or replace function tables_version() returns bigint language sql as 'select 1 / 0'",
        // It takes longer than anyone waits.
        "create or replace function tables_version() returns bigint language plpgsql
             as 'begin perform pg_sleep(30); return 9999; end'",
        // The one of an older migration, that someone wrote again.
        "create or replace function tables_version() returns bigint language sql as 'select 1::bigint'",
    ] {
        let mut it = setup().await;
        let id = with_something_new(&mut it).await;
        let mut admin = it.server.connect(ADMIN).await;
        admin.execute(break_it).await.unwrap();
        let (company, issuer) = (&it.company, &it.issuer);
        let read = issuer.document(company.id, &company.ana, id).await;
        assert!(
            matches!(read, Err(IssueError::Stopped)),
            "{break_it}: {read:?}"
        );
        assert_eq!(how_many(&it, "integrity_failures").await, 1, "{break_it}");
        let found = it.checker.verify(company.id).await.unwrap();
        assert!(!found.is_empty(), "{break_it}");
    }
}

/// A newer version can be updating the same tables, and it would fail when it writes its number.
#[tokio::test]
async fn the_number_is_written_as_the_migrations_are() {
    let it = setup().await;
    let mut owner = it.server.connect(OWNER).await;
    let older = "create or replace function tables_version() returns bigint language sql immutable as 'select 1::bigint'";
    owner.execute(older).await.unwrap();
    let mut admin = it.server.connect(ADMIN).await;
    let alone = "create function only_alone() returns event_trigger language plpgsql as $$ begin
            if not exists (select from pg_locks where locktype = 'advisory' and pid = pg_backend_pid() and granted) then
                raise exception 'without the lock of the migrations';
            end if;
        end $$;
        create event trigger only_alone on ddl_command_start when tag in ('CREATE FUNCTION') execute function only_alone()";
    admin.execute(sqlx::raw_sql(alone)).await.unwrap();
    open_fatura_servidor::migrate(&mut owner).await.unwrap();
    assert!(!is_newer(&mut owner).await.unwrap() && is_migrated(&mut owner).await.unwrap());
    // And nobody else waits for it afterwards.
    let held = "select count(*) from pg_locks where locktype = 'advisory'";
    assert_eq!(it.company.get::<i64>(&mut owner, held).await, 0);
}

/// What is said is what went wrong, and not that the transaction can't go on.
#[tokio::test]
async fn a_number_that_cannot_be_written_says_why() {
    let it = setup().await;
    let mut owner = it.server.connect(OWNER).await;
    let mut admin = it.server.connect(ADMIN).await;
    let theirs = "create or replace function tables_version() returns bigint language sql immutable as 'select 1::bigint';
        alter function tables_version() owner to postgres";
    admin.execute(sqlx::raw_sql(theirs)).await.unwrap();
    owner.execute("begin").await.unwrap();
    let error = open_fatura_servidor::migrate(&mut owner).await.unwrap_err();
    assert!(error.to_string().contains("must be owner"), "{error}");
}

/// Someone holds the company, and the tables are updated before they let it go.
#[tokio::test]
async fn a_series_that_waited_for_an_update_is_not_created() {
    let it = setup().await;
    let access = access_of(&it).await;
    let mut holder = it.server.connect(ADMIN).await;
    let hold = "begin; select from companies for update";
    holder.execute(sqlx::raw_sql(hold)).await.unwrap();
    let wanted = WantedSeries {
        id: Uuid::now_v7(),
        kind: "ND",
        code: "NOVA",
        validation_code: None,
        confirms_never_used: true,
    };
    let before = how_many(&it, "series").await;
    let update = async {
        let mut admin = it.server.connect(ADMIN).await;
        let waiting = "select exists (select from pg_stat_activity
            where usename = 'open_fatura_app' and wait_event_type = 'Lock')";
        while !it.company.get::<bool>(&mut admin, waiting).await {
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        admin.execute(UPDATED).await.unwrap();
        holder.execute("commit").await.unwrap();
    };
    let create = access.create_series(it.company.id, &it.company.chefe, wanted);
    let (created, ()) = tokio::join!(create, update);
    assert!(
        matches!(created, Err(AccessError::NewerDatabase)),
        "{created:?}"
    );
    assert_eq!(how_many(&it, "series").await, before);
}
