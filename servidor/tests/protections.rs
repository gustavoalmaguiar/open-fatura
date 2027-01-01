// SPDX-License-Identifier: AGPL-3.0-or-later
//! What the database refuses, whatever the application asks. Everything here goes straight to the
//! database, as a mistake in the application would.
#![allow(clippy::unwrap_used)]

mod common;

use common::{ADMIN, APP, CHECKS, OWNER, Server};
use open_fatura_motor::is_series_identifier;
use open_fatura_servidor_protocol::letters::{can_print, is_invisible};
use sqlx::postgres::PgConnection;
use sqlx::{AssertSqlSafe, Executor, Row};

/// Two companies with one row in each table. Company 1 is `A` and company 2 is `B`. The application
/// can't write these directly.
const PEOPLE: &str = "
    insert into companies (id, nif, name, address, city, postal_code)
        values ('{C}1', '599999993', 'Empresa', 'Rua', 'Lisboa', '1000-001');
    insert into users (id) values ('{C}2');
    insert into memberships (company_id, user_id, code, name, role)
        values ('{C}1', '{C}2', 'u1', 'Pessoa', 'admin');
    insert into series (company_id, id, kind, code, validation_code) values
        ('{C}1', '{C}3', 'FT', 'A', 'AAAA1111'), ('{C}1', '{C}4', 'NC', 'A', 'AAAA2222');";

/// The rest, as the application writes it.
const COMPANY: &str = "
    insert into customers (company_id, id, code, nif, name, address, city, postal_code, country)
        values ('{C}1', '{C}5', 'C1', '599999993', 'Cliente', 'Rua', 'Porto', '4000-001', 'PT');
    insert into customer_emails (company_id, customer_id, revision, email, answer)
        values ('{C}1', '{C}5', 1, 'a@exemplo.pt', 'not_asked');
    insert into products (company_id, id, code, kind, description, unit)
        values ('{C}1', '{C}6', 'P1', 'S', 'Consultoria', 'h');
    insert into given_codes (company_id, record, last) values ('{C}1', 'customer', 1);
    insert into drafts (company_id, id, series_id, customer_id)
        values ('{C}1', '{C}7', '{C}3', '{C}5');
    insert into draft_lines (company_id, draft_id, line_number, product_id, quantity, unit_price,
            vat_category, vat_percent)
        values ('{C}1', '{C}7', 1, '{C}6', 1, 10, 'NOR', 23);
    insert into draft_payments (company_id, draft_id, line_number) values ('{C}1', '{C}7', 1);
    insert into draft_withholdings (company_id, draft_id, line_number) values ('{C}1', '{C}7', 1);
    insert into drafts (company_id, id, series_id) values ('{C}1', '{C}a', '{C}3');
    delete from drafts where id = '{C}a';
    insert into audit_log (company_id, user_code, action) values ('{C}1', 'u1', 'exported SAF-T');
    insert into integrity_failures (company_id, problem) values ('{C}1', 'test');";

/// A document with one line. Only the owner of the tables can write it like this.
const DOCUMENT: &str = "
    insert into documents (company_id, id, series_id, number, document_number, atcud, date,
            system_entry_date, saved_at, user_code, cash_vat, issuer_nif, issuer_name,
            issuer_address, issuer_city, issuer_postal_code, customer_id, customer_code,
            customer_nif, customer_name, customer_address, customer_city, customer_postal_code,
            customer_country, taxes, net, vat, gross, exact_amounts, signature, key_version,
            sheet_hash, content_hash)
        values ('{C}1', '{C}8', '{C}3', 1, 'FT A/1', 'AAAA1111-1', '2026-03-10',
            '2026-03-10 15:00', '2026-03-10 15:00Z', 'u1', false, '599999993',
            'Produtor', 'Rua', 'Braga', '4700-001', '{C}5', 'C1', '599999993',
            'Cliente', 'Rua', 'Porto', '4000-001', 'PT', '[]', 10.00, 2.30, 12.30,
            true, repeat('a', 172), 1, sheet_hash_of('x'), sha256(''));
    insert into document_lines (company_id, document_id, line_number, product_id, product_code,
            product_kind, product_description, description, unit, quantity, unit_price,
            discount_percent, tax_region, vat_category, vat_percent, tax_point_date)
        values ('{C}1', '{C}8', 1, '{C}6', 'P1', 'S', 'Consultoria', 'Consultoria', 'h', 1, 10, 0,
            'PT', 'NOR', 23, '2026-03-10');
    insert into document_sheets values ('{C}1', '{C}8', 'x');
    insert into cancellations (company_id, document_id, user_code, system_entry_date, saved_at,
            reason, content_hash)
        values ('{C}1', '{C}8', 'u1', '2026-03-10 15:01', '2026-03-10 15:01Z', 'Engano',
            sha256(''));";

/// A receipt of that document, from before both were cancelled.
const RECEIPT: &str = "
    insert into series (company_id, id, kind, code, validation_code)
        values ('{C}1', '{C}d', 'RG', 'A', 'AAAA3333');
    insert into receipts (company_id, id, series_id, number, document_number, atcud, date,
            system_entry_date, saved_at, user_code, issuer_nif, issuer_name, issuer_address,
            issuer_city, issuer_postal_code, customer_id, customer_code, customer_nif, customer_name,
            customer_address, customer_city, customer_postal_code, customer_country,
            waives_withholding, total, signature, key_version, sheet_hash, content_hash)
        values ('{C}1', '{C}e', '{C}d', 1, 'RG A/1', 'AAAA3333-1', '2026-03-10',
            '2026-03-10 15:00', '2026-03-10 15:00Z', 'u1', '599999993', 'Produtor', 'Rua', 'Braga',
            '4700-001', '{C}5', 'C1', '599999993', 'Cliente', 'Rua', 'Porto', '4000-001', 'PT', false,
            12.30, repeat('a', 172), 1, sheet_hash_of('x'), sha256(''));
    insert into receipt_payments (company_id, receipt_id, line_number, mechanism, amount, date)
        values ('{C}1', '{C}e', 1, 'TB', 10.00, '2026-03-10');
    insert into receipt_withholdings (company_id, receipt_id, line_number, document_id, kind, description,
            amount)
        values ('{C}1', '{C}e', 1, '{C}8', 'IRS', 'Artigo 101.º', 2.30);
    insert into receipt_lines (company_id, receipt_id, line_number, document_id, document_number,
            document_date, amount)
        values ('{C}1', '{C}e', 1, '{C}8', 'FT A/1', '2026-03-10', 12.30);
    insert into receipt_sheets values ('{C}1', '{C}e', 'x');
    insert into receipt_cancellations (company_id, receipt_id, user_code, system_entry_date, saved_at,
            reason, content_hash)
        values ('{C}1', '{C}e', 'u1', '2026-03-10 15:01', '2026-03-10 15:01Z', 'Engano', sha256(''));";

/// An invoice-receipt of the same sale, in its own series: 10.00 came in, and 2.30 was withheld.
fn paid_document() -> String {
    let (document, _) = DOCUMENT.split_once("insert into cancellations").unwrap();
    let document = document.replace("'{C}8'", "'{C}b'").replace(
        "'{C}3', 1, 'FT A/1', 'AAAA1111-1'",
        "'{C}c', 1, 'FR B/1', 'AAAA4444-1'",
    );
    format!(
        "insert into series (company_id, id, kind, code, validation_code)
             values ('{{C}}1', '{{C}}c', 'FR', 'B', 'AAAA4444');
         {document}
         insert into document_payments (company_id, document_id, line_number, mechanism, amount, date)
             values ('{{C}}1', '{{C}}b', 1, 'NU', 10.00, '2026-03-10');
         insert into document_withholdings (company_id, document_id, line_number, kind, description, amount)
             values ('{{C}}1', '{{C}}b', 1, 'IRS', 'Artigo 101.º', 2.30);"
    )
}

/// The document that comes after [`DOCUMENT`] in the same series.
fn next_document() -> String {
    DOCUMENT
        .replace("'{C}8'", "'{C}9'")
        .replace("1, 'FT A/1', 'AAAA1111-1'", "2, 'FT A/2', 'AAAA1111-2'")
}

/// The receipt that comes after [`RECEIPT`], of [`next_document`], and still counts.
fn next_receipt() -> String {
    let (_, receipt) = RECEIPT.split_once("insert into receipts").unwrap();
    let (receipt, _) = receipt
        .split_once("insert into receipt_cancellations")
        .unwrap();
    format!("insert into receipts {receipt}")
        .replace("'{C}e'", "'{C}f'")
        .replace("'{C}8'", "'{C}9'")
        .replace("'FT A/1'", "'FT A/2'")
        .replace("1, 'RG A/1', 'AAAA3333-1'", "2, 'RG A/2', 'AAAA3333-2'")
}

/// Every table with rows that belong to a company.
const TABLES: [&str; 32] = [
    "companies",
    "users",
    "memberships",
    "series",
    "customers",
    "customer_emails",
    "products",
    "given_codes",
    "drafts",
    "draft_lines",
    "draft_payments",
    "draft_withholdings",
    "deleted_drafts",
    "documents",
    "document_lines",
    "document_payments",
    "document_withholdings",
    "document_sheets",
    "cancellations",
    "receipts",
    "receipt_lines",
    "receipt_payments",
    "receipt_withholdings",
    "receipt_sheets",
    "series_before_sheets",
    "receipt_cancellations",
    "sent_emails",
    "settled_emails",
    "audit_log",
    "integrity_failures",
    "failure_reports",
    "restorations",
];

/// The ones about how people sign in, which only the functions of `0007_access.sql` can see.
const ACCESS_TABLES: [&str; 6] = [
    "sign_ins",
    "failed_sign_ins",
    "sessions",
    "access_codes",
    "taken_names",
    "made_up_salts",
];

/// Replaces `{C}` with the start of the identifiers of a company.
fn of(company: char, sql: &str) -> String {
    sql.replace(
        "{C}",
        &format!("{company}0000000-0000-7000-8000-00000000000"),
    )
}

/// Opens the session of the only person of a company, which [`two_companies`] made.
fn session_of(company: char) -> String {
    format!("select set_config('open_fatura.session', encode(sha256('{company}'), 'hex'), true);")
}

/// Runs statements in one transaction, for one company. Gives the number of rows of the last one,
/// or why it was refused.
async fn run(
    connection: &mut PgConnection,
    company: Option<char>,
    sql: &str,
) -> Result<u64, String> {
    let set = company.map_or(String::new(), |company| {
        of(company, "set local open_fatura.company_id = '{C}1';") + &session_of(company)
    });
    connection.execute("begin").await.unwrap();
    let mut result = connection.execute(AssertSqlSafe(set)).await;
    if result.is_ok() {
        for statement in sql.split(';').filter(|part| !part.trim().is_empty()) {
            result = connection
                .execute(AssertSqlSafe(statement.to_string()))
                .await;
            if result.is_err() {
                break;
            }
        }
    }
    let end = if result.is_ok() { "commit" } else { "rollback" };
    connection.execute(end).await.unwrap();
    result
        .map(|done| done.rows_affected())
        .map_err(|error| error.as_database_error().unwrap().message().to_string())
}

/// A server with companies A and B, and an issued document in each.
async fn two_companies() -> Server {
    let server = Server::new().await;
    server.let_companies_share().await;
    let mut app = server.connect(APP).await;
    let mut owner = server.connect(OWNER).await;
    let mut admin = server.connect(ADMIN).await;
    owner.execute("select know_this_database()").await.unwrap();
    for company in ['a', 'b'] {
        run(&mut owner, Some(company), &of(company, PEOPLE))
            .await
            .unwrap();
        let sign_in = "insert into sign_ins values
                ('{C}2', 'pessoa-{c}', sha256('pessoa-{c}'), substring(sha256('') for 16), 19456, 2, 1, sha256(''));
            select add_session('{C}2', sha256('{c}'), '12 hours', '1 hour')";
        let sign_in = of(company, sign_in).replace("{c}", &company.to_string());
        admin.execute(AssertSqlSafe(sign_in)).await.unwrap();
        run(&mut app, Some(company), &of(company, COMPANY))
            .await
            .unwrap();
        // The company would be stopped.
        let close = "update integrity_failures set closed_at = now(), report = 'ok'";
        run(&mut owner, Some(company), close).await.unwrap();
        let copy = "insert into restorations (company_id, number, done_by, series)
            values ('{C}1', 1, 'x', '[]')";
        run(&mut owner, Some(company), &of(company, copy))
            .await
            .unwrap();
        let report = "insert into failure_reports (company_id, done_by, failures, statement, signature, key_hash)
            select company_id, 'x', array[id], '{}', '\\x00', repeat('0', 64) from integrity_failures";
        run(&mut owner, Some(company), report).await.unwrap();
        // The receipt has to be cancelled before its document.
        let cancellation = "insert into cancellations";
        let (document, cancelled) = DOCUMENT.split_once(cancellation).unwrap();
        let paid = paid_document();
        let rows = format!("{document} {RECEIPT} {cancellation} {cancelled} {paid}");
        run(&mut owner, Some(company), &of(company, &rows))
            .await
            .unwrap();
        // Only the migration writes in the first one. Nobody sends a document that was cancelled.
        let before = "set session_replication_role = replica;
            insert into series_before_sheets values ('{C}1', '{C}4', 1);
            insert into sent_emails (company_id, id, document_id, document_date, customer_id, revision, email, is_test,
                    is_original, user_code, at, outcome)
                values ('{C}1', '{C}0', '{C}8', '2026-03-10', '{C}5', 1, 'a@exemplo.pt', true, true, 'u1', now(), 'accepted');
            insert into settled_emails values ('{C}1', '{C}0', 'customer_has_it', 0, 'u1', now());
            set session_replication_role = origin";
        admin
            .execute(sqlx::raw_sql(AssertSqlSafe(of(company, before))))
            .await
            .unwrap();
    }
    server
}

/// Runs a statement for company A, which has to be refused for this reason.
async fn refused(connection: &mut PgConnection, sql: &str, reason: &str) {
    let result = run(connection, Some('a'), &of('a', sql)).await;
    let refused = matches!(&result, Err(why) if why.contains(reason));
    assert!(refused, "{sql}\nexpected: {reason}\ngot: {result:?}");
}

async fn accepted(connection: &mut PgConnection, sql: &str) {
    assert_eq!(
        run(connection, Some('a'), &of('a', sql)).await,
        Ok(1),
        "{sql}"
    );
}

const IMMUTABLE: &str = "never change or go away";
const DENIED: &str = "permission denied";
const NO_SESSION: &str = "the session ended";
const STRANGER: &str = "the person doesn't work in this company";

#[tokio::test]
async fn only_training_series_exist() {
    let server = two_companies().await;
    for role in [OWNER, ADMIN] {
        let mut connection = server.connect(role).await;
        let real = "insert into series (company_id, kind, code, validation_code, training)
            values ('{C}1', 'FT', 'REAL', 'AAAA3333', false)";
        refused(&mut connection, real, "series_only_for_training").await;
        let numbered = "insert into series (company_id, kind, code, validation_code, certificate)
            values ('{C}1', 'FT', 'REAL', 'AAAA3333', 1)";
        refused(&mut connection, numbered, "series_without_certificate").await;
    }
    let mut owner = server.connect(OWNER).await;
    let change = "update series set training = false where id = '{C}3'";
    refused(&mut owner, change, "the identity of a series never changes").await;
    // Also in a version that takes others.
    let without = "alter table series drop constraint series_without_certificate";
    owner.execute(without).await.unwrap();
    let change = "update series set certificate = 1 where id = '{C}3'";
    refused(
        &mut owner,
        change,
        "the certificate of a series never changes",
    )
    .await;
}

/// The other two rules go away once the program is certified, and then only this one keeps a real series from being created
/// without a certificate. The numbers are only examples.
#[tokio::test]
async fn a_real_series_always_has_a_certificate() {
    let server = two_companies().await;
    let mut admin = server.connect(ADMIN).await;
    let without = "alter table series drop constraint series_only_for_training,
        drop constraint series_without_certificate";
    admin.execute(without).await.unwrap();
    let rule = "series_real_with_certificate";
    for role in [OWNER, ADMIN] {
        let mut connection = server.connect(role).await;
        let series = |code: &str, training: bool, certificate: i16| {
            format!(
                "insert into series (company_id, kind, code, validation_code, training, certificate)
                 values ('{{C}}1', 'FT', '{role}.{code}', '{code}00000{}', {training}, {certificate})",
                role.len()
            )
            .replace("open_fatura_", "")
        };
        // Real ones.
        refused(&mut connection, &series("AAA", false, 0), rule).await;
        refused(&mut connection, &series("AAA", false, -1), rule).await;
        accepted(&mut connection, &series("BBB", false, 1)).await;
        // The ones for training, before the certificate and after it.
        accepted(&mut connection, &series("CCC", true, 0)).await;
        accepted(&mut connection, &series("DDD", true, 1)).await;
    }
    // Nor does one become real, even for whoever turns off what keeps a series from changing.
    let off = "set session_replication_role = replica";
    admin.execute(off).await.unwrap();
    let change = "update series set training = false where id = '{C}3'";
    refused(&mut admin, change, rule).await;
}

/// Despacho n.º 8632/2014, 1.6.
#[tokio::test]
async fn documents_take_the_next_number_of_their_series() {
    let server = two_companies().await;
    let mut owner = server.connect(OWNER).await;
    let not_next = "the number isn't the next one in the series";
    let not_its_own = "the number isn't from this series";
    let next = next_document();
    let numbered = |number: u8| {
        let new = format!("{number}, 'FT A/{number}', 'AAAA1111-{number}'");
        next.replace("2, 'FT A/2', 'AAAA1111-2'", &new)
    };
    let other_series = format!("'{{C}}9', '{}', 2", of('b', "{C}3"));
    for (document, reason) in [
        (numbered(1), not_next),
        (numbered(3), not_next),
        (next.replace("'{C}9', '{C}3', 2", &other_series), not_next),
        (next.replace("FT A/2", "FT B/2"), not_its_own),
        (next.replace("FT A/2", "FT A/02"), not_its_own),
        (next.replace("AAAA1111-2", "AAAA2222-2"), not_its_own),
    ] {
        refused(&mut owner, &document, reason).await;
    }
    accepted(&mut owner, &next).await;
    let moved = "select from series where last_number = 2 and last_saved_at is not null";
    accepted(&mut owner, moved).await;

    let close = "update series set closed_at = now() where id = '{C}3'";
    accepted(&mut owner, close).await;
    let after = numbered(3).replace("'{C}9'", "'{C}a'");
    refused(&mut owner, &after, "the series is closed").await;
}

/// Decreto-Lei n.º 28/2019, article 11(2)(c).
#[tokio::test]
async fn a_stopped_company_takes_no_documents() {
    let server = two_companies().await;
    let mut owner = server.connect(OWNER).await;
    let mut app = server.connect(APP).await;
    let stop = "insert into integrity_failures (company_id, problem) values ('{C}1', 'x')";
    accepted(&mut app, stop).await;
    refused(&mut owner, &next_document(), "the company is stopped").await;
    let (_, cancellation) = DOCUMENT.split_once("insert into cancellations").unwrap();
    let cancellation = format!("insert into cancellations {cancellation}");
    refused(&mut owner, &cancellation, "the company is stopped").await;
    refused(&mut owner, &next_receipt(), "the company is stopped").await;
    let (_, cancellation) = RECEIPT
        .split_once("insert into receipt_cancellations")
        .unwrap();
    let cancellation = format!("insert into receipt_cancellations {cancellation}");
    refused(&mut owner, &cancellation, "the company is stopped").await;
    let result = run(&mut owner, Some('b'), &of('b', &next_document())).await;
    assert_eq!(result, Ok(1));
}

/// The log is what tells that a cancellation was deleted or made up, so only cancelling writes it.
#[tokio::test]
async fn the_application_cannot_make_up_a_cancellation() {
    let server = two_companies().await;
    let mut app = server.connect(APP).await;
    let log = "insert into audit_log (company_id, user_code, action, details)
        values ('{C}1', 'u1', '{action}', '{\"document_id\": \"{C}8\"}')";
    let cancelled = log.replace("{action}", "cancelled a document");
    refused(&mut app, &cancelled, "row-level security").await;
    accepted(&mut app, &log.replace("{action}", "exported SAF-T")).await;
    // Neither does another account with the same privileges.
    let mut admin = server.connect(ADMIN).await;
    admin
        .execute(
            "create role other_app login;
             grant select on all tables in schema public to other_app;
             grant insert (company_id, user_code, action, details) on audit_log to other_app",
        )
        .await
        .unwrap();
    let mut other = server.connect("other_app").await;
    refused(&mut other, &cancelled, "row-level security").await;
    accepted(&mut other, &log.replace("{action}", "exported SAF-T")).await;
    // Two rules refuse it. Each one is enough, for every account.
    for (first, second) in [
        ("only_cancelling_logs_it", "only_functions_log_the_rest"),
        ("only_functions_log_the_rest", "only_cancelling_logs_it"),
    ] {
        let server = two_companies().await;
        let mut admin = server.connect(ADMIN).await;
        admin
            .execute(
                "create role other_app login;
                 grant select on all tables in schema public to other_app;
                 grant insert (company_id, user_code, action, details) on audit_log to other_app",
            )
            .await
            .unwrap();
        let drop = format!("drop policy {first} on audit_log");
        admin.execute(AssertSqlSafe(drop)).await.unwrap();
        for role in [APP, "other_app"] {
            let mut connection = server.connect(role).await;
            let reason = format!("\"{second}\"");
            refused(&mut connection, &cancelled, &reason).await;
        }
    }
    // And only once for each document.
    let mut owner = server.connect(OWNER).await;
    accepted(&mut owner, &cancelled).await;
    refused(&mut owner, &cancelled, "audit_log_cancellations").await;
}

/// Portaria n.º 302/2016, annex I, 4.1.4.3.3.
#[tokio::test]
async fn cancellations_say_why() {
    let server = two_companies().await;
    let mut owner = server.connect(OWNER).await;
    for reason in ["' '", "e'\\n'"] {
        let document = next_document().replace("'Engano'", reason);
        refused(&mut owner, &document, "cancellations_say_why").await;
    }
    accepted(&mut owner, &next_document()).await;
}

/// These also hold without the trigger that gives out the numbers.
#[tokio::test]
async fn a_number_is_only_used_once_and_in_its_company() {
    let server = two_companies().await;
    let mut owner = server.connect(OWNER).await;
    let disable = "alter table documents disable trigger takes_next_number";
    owner.execute(disable).await.unwrap();
    let again = DOCUMENT.replace("'{C}8'", "'{C}9'");
    refused(
        &mut owner,
        &again,
        "documents_company_id_series_id_number_key",
    )
    .await;
    let other_series = format!("'{{C}}9', '{}', 1", of('b', "{C}3"));
    let foreign = again.replace("'{C}9', '{C}3', 1", &other_series);
    refused(&mut owner, &foreign, "documents_company_id_series_id_fkey").await;
}

#[tokio::test]
async fn issued_documents_never_change() {
    let server = two_companies().await;
    let changes = [
        "update documents set customer_name = 'Outro' where id = '{C}8'",
        "delete from documents where id = '{C}8'",
        "update document_lines set quantity = 2 where document_id = '{C}8'",
        "delete from document_lines where document_id = '{C}8'",
        "update cancellations set reason = 'Outro' where document_id = '{C}8'",
        "delete from cancellations where document_id = '{C}8'",
        "update audit_log set action = 'other'",
        "delete from audit_log",
        "truncate documents cascade",
        "truncate document_lines",
        "truncate cancellations",
        "truncate audit_log",
        "truncate companies cascade",
    ];
    for (role, reason) in [(APP, DENIED), (OWNER, IMMUTABLE), (ADMIN, IMMUTABLE)] {
        let mut connection = server.connect(role).await;
        for change in changes {
            refused(&mut connection, change, reason).await;
        }
    }
}

/// What the tables refuse by themselves, even from their owner. Each case is a row that would be
/// right, except for one thing.
#[tokio::test]
async fn every_table_has_its_limits() {
    let server = two_companies().await;
    let mut owner = server.connect(OWNER).await;
    let company = |nif: &str, zone: &str| {
        format!(
            "insert into companies (id, nif, name, address, city, postal_code, time_zone)
                 values ('{{C}}1', '{nif}', 'Outra', 'Rua', 'Braga', '4700-001', '{zone}')"
        )
    };
    let member = |code: &str, role: &str| {
        format!(
            "insert into users values ('{{C}}9');
             insert into memberships values ('{{C}}1', '{{C}}9', '{code}', 'Outro', '{role}')"
        )
    };
    let series = |kind: &str, validation: &str, last: &str| {
        format!(
            "insert into series (company_id, kind, code, validation_code, last_number)
                 values ('{{C}}1', '{kind}', 'Z', '{validation}', {last})"
        )
    };
    let customer = |code: &str| {
        format!(
            "insert into customers (company_id, code, nif, name, address, city, postal_code, country)
                 values ('{{C}}1', '{code}', '599999993', 'Outro', 'Rua', 'Porto', '4000-001', 'PT')"
        )
    };
    let product = |code: &str, kind: &str| {
        format!(
            "insert into products (company_id, code, kind, description, unit)
                 values ('{{C}}1', '{code}', '{kind}', 'Outro', 'h')"
        )
    };
    // In a series that already starts below zero, or the number wouldn't be the next one.
    let negative = "insert into series (company_id, id, kind, code, validation_code, last_number,
                last_saved_at)
            values ('{C}1', '{C}2', 'FT', 'Z', 'ZZZZ9999', -2, '2026-01-01Z');"
        .to_string()
        + &DOCUMENT
            .replace("'{C}8', '{C}3'", "'{C}9', '{C}2'")
            .replace("1, 'FT A/1', 'AAAA1111-1'", "-1, 'FT Z/-1', 'ZZZZ9999--1'");
    let failure = |report: &str| {
        format!(
            "insert into integrity_failures (company_id, problem, closed_at, report)
                 values ('{{C}}1', 'x', now(), {report})"
        )
    };
    // The next document, with something in the place of something else.
    let document = |old: &str, new: &str| {
        let next = next_document();
        assert_eq!(next.matches(old).count(), 1, "{old}");
        next.replace(old, new)
    };
    let line = "'h', 1, 10, 0,\n            'PT', 'NOR', 23, '2026-03-10')";
    let line_with = |quantity: &str, price: &str, discount: &str, vat: &str| {
        let new =
            format!("'h', {quantity}, {price}, {discount}, 'PT', 'NOR', {vat}, '2026-03-10')");
        document(line, &new)
    };

    // The same rows without anything wrong, so that what follows is refused for its own reason.
    for (company, right) in [
        ('c', company("599999993", "Atlantic/Azores")),
        ('a', member("outro@x", "member")),
        ('a', series("FT", "ZZZZ9999", "0")),
        ('a', customer("C9")),
        ('a', product("P9", "S")),
        ('a', line_with("0", "0", "100", "100")),
        ('a', failure("'x'")),
    ] {
        assert!(
            run(&mut owner, Some(company), &of(company, &right))
                .await
                .is_ok(),
            "{right}"
        );
    }

    let server = two_companies().await;
    let mut owner = server.connect(OWNER).await;
    for (company, wrong, constraint) in [
        (
            'c',
            company("099999993", "Atlantic/Azores"),
            "companies_nif_check",
        ),
        (
            'c',
            company("599999993", "Europe/Madrid"),
            "companies_time_zone_check",
        ),
        ('a', member("um dois", "member"), "memberships_code_check"),
        ('a', member("outro", "owner"), "memberships_role_check"),
        (
            'a',
            member("outro", "member").replace("'Outro'", "' '"),
            "memberships_have_a_name",
        ),
        ('a', series("XX", "ZZZZ9999", "0"), "series_kind_check"),
        (
            'a',
            series("FT", "ZZZZ999", "0"),
            "series_validation_code_check",
        ),
        ('a', series("FT", "ZZZZ9999", "1"), "series_check"),
        ('a', customer("C1"), "customers_company_id_code_key"),
        ('a', product("P1", "S"), "products_company_id_code_key"),
        ('a', product("P9", "X"), "products_kind_check"),
        ('a', negative, "documents_number_check"),
        ('a', document("'[]'", "'{}'"), "documents_taxes_check"),
        (
            'a',
            document("2.30, 12.30", "-2.30, 7.70"),
            "documents_vat_check",
        ),
        (
            'a',
            document("172), 1,", "171), 1,"),
            "documents_signature_check",
        ),
        (
            'a',
            document("172), 1,", "172), 0,"),
            "documents_key_version_check",
        ),
        (
            'a',
            document(
                "sheet_hash_of('x'), sha256(''));\n    insert into document_lines",
                "sheet_hash_of('x'), '');\n    insert into document_lines",
            ),
            "documents_content_hash_check",
        ),
        (
            'a',
            line_with("-1", "10", "0", "23"),
            "document_lines_quantity_check",
        ),
        (
            'a',
            line_with("1", "-10", "0", "23"),
            "document_lines_unit_price_check",
        ),
        (
            'a',
            line_with("1", "10", "100.01", "23"),
            "document_lines_discount_percent_check",
        ),
        (
            'a',
            line_with("1", "10", "0", "100.01"),
            "document_lines_vat_percent_check",
        ),
        // No VAT, and no reason for it (3.2.6).
        ('a', line_with("1", "10", "0", "0"), "document_lines_check"),
        // A reason without what has to be printed (2.2.14).
        (
            'a',
            line_with("1", "10", "0", "0")
                .replace(
                    "vat_percent, tax_point_date",
                    "vat_percent, exemption_code, tax_point_date",
                )
                .replace("'NOR', 0,", "'ISE', 0, 'M07',"),
            "document_lines_check1",
        ),
        // Decreto-Lei n.º 28/2019, article 11(2)(c): only a technical report lets the company go on.
        ('a', failure("null"), "integrity_failures_check"),
    ] {
        let result = run(&mut owner, Some(company), &of(company, &wrong)).await;
        let expected = format!("constraint \"{constraint}\"");
        let refused = matches!(&result, Err(why) if why.contains(&expected));
        assert!(refused, "{constraint}: {result:?}");
    }
    // Only the functions of `0007_access.sql` write these. They become the person above.
    let mut admin = server.connect(ADMIN).await;
    let invitation = |code: &str, name: &str, role: &str| {
        format!(
            "insert into access_codes (code_hash, company_id, member_code, name, role, ends_at)
                 values (sha256('x'), '{{C}}1', '{code}', '{name}', '{role}', now())"
        )
    };
    for (code, name, role, constraint) in [
        (
            "um dois",
            "Outro",
            "member",
            "access_codes_member_code_check",
        ),
        ("outro", " ", "member", "access_codes_name_check"),
        ("outro", "Outro", "owner", "access_codes_role_check"),
    ] {
        refused(&mut admin, &invitation(code, name, role), constraint).await;
    }
    accepted(&mut admin, &invitation("outro", "Outro", "member")).await;
}

/// Decreto-Lei n.º 28/2019, article 11(2)(c): without this, a failure could go away without a report.
#[tokio::test]
async fn what_can_change_never_goes_away() {
    let server = two_companies().await;
    let failure = "insert into integrity_failures (company_id, problem) values ('{C}1', 'x')";
    accepted(&mut server.connect(APP).await, failure).await;
    for (role, reason) in [(APP, DENIED), (OWNER, IMMUTABLE), (ADMIN, IMMUTABLE)] {
        let mut connection = server.connect(role).await;
        for table in [
            "companies",
            "users",
            "memberships",
            "series",
            "integrity_failures",
        ] {
            refused(&mut connection, &format!("delete from {table}"), reason).await;
        }
        for table in ["memberships", "integrity_failures"] {
            refused(&mut connection, &format!("truncate {table}"), reason).await;
        }
    }
}

#[tokio::test]
async fn issued_documents_take_no_new_lines() {
    let server = two_companies().await;
    let (_, line) = DOCUMENT.split_once(';').unwrap();
    let (line, _) = line.split_once(';').unwrap();
    let another = line.replace("'{C}8', 1", "'{C}8', 2");
    for (role, reason) in [
        (APP, DENIED),
        (OWNER, "issued documents don't take new lines"),
        (ADMIN, "issued documents don't take new lines"),
    ] {
        let mut connection = server.connect(role).await;
        refused(&mut connection, &another, reason).await;
    }
}

#[tokio::test]
async fn the_application_cannot_write_documents_or_numbers() {
    let server = two_companies().await;
    let mut app = server.connect(APP).await;
    for write in [
        "insert into documents select * from documents",
        "insert into document_lines select * from document_lines",
        "insert into cancellations select * from cancellations",
        "update series set last_number = 1, last_saved_at = now()",
        "insert into series (company_id, kind, code, validation_code) values ('{C}1', 'FT', 'B', 'AAAA3333')",
        "select add_series('{C}9', 'u1', 'FT', 'B', null, false, null, 0)",
        "update customers set has_documents = true",
        "update products set has_documents = true",
        "insert into companies (nif, name, address, city, postal_code)
            values ('599999993', '', '', '', '')",
        "update companies set name = 'Outra'",
        "insert into users values ('{C}9')",
        "insert into memberships values ('{C}1', '{C}2', 'u2', 'Outra', 'admin')",
        "update memberships set role = 'admin'",
        "update memberships set removed_at = null",
        "update integrity_failures set closed_at = now(), report = 'ok'",
        "insert into audit_log (company_id, at, action) values ('{C}1', '2020-01-01', 'exported SAF-T')",
        "delete from integrity_failures",
        "delete from memberships",
        "delete from series",
        "select * from _sqlx_migrations",
        "create table other ()",
    ] {
        refused(&mut app, write, DENIED).await;
    }
}

/// What stopped the company, and the report that let it go on, stay as they were. Not even the owner of the tables changes
/// them, and closing one is the only thing that can happen to it.
#[tokio::test]
async fn a_failure_only_changes_to_be_closed() {
    let server = two_companies().await;
    let reason = "a failure only changes once, to be closed";
    for account in [OWNER, ADMIN] {
        let mut connection = server.connect(account).await;
        // The one that is already closed.
        for change in [
            "update integrity_failures set problem = 'outro'",
            "update integrity_failures set report = 'outro'",
            "update integrity_failures set found_at = now()",
            "update integrity_failures set closed_at = now()",
            "update integrity_failures set closed_at = null",
            "update integrity_failures set closed_at = null, report = null",
            "update integrity_failures set closed_by = 'x'",
            "update integrity_failures f set closed_by = 'x',
                 closing_report = (select id from failure_reports r where f.id = any(r.failures))",
        ] {
            refused(&mut connection, change, reason).await;
        }
    }
    let mut owner = server.connect(OWNER).await;
    let stop = "insert into integrity_failures (company_id, problem) values ('{C}1', 'x')";
    accepted(&mut owner, stop).await;
    for change in [
        "problem = 'outro'",
        "found_at = now()",
        "id = uuidv7()",
        "report = 'ok'",
        "closed_at = now(), report = 'ok', problem = 'outro'",
        "closed_at = now(), report = 'ok', found_at = now()",
        "closed_by = 'x'",
        "closed_at = now(), report = 'ok', closed_by = 'x', problem = 'outro'",
    ] {
        let change = format!("update integrity_failures set {change} where closed_at is null");
        refused(&mut owner, &change, reason).await;
    }
    for blank in ["''", "E' \\n\\t'", "U&'\\00A0\\3000'"] {
        let close = format!(
            "update integrity_failures set closed_at = now(), report = {blank} where closed_at is null"
        );
        refused(&mut owner, &close, "a failure is only closed with a report").await;
    }
    let without = "update integrity_failures set closed_at = now() where closed_at is null";
    refused(&mut owner, without, "integrity_failures_check").await;
    // The same names mean the same, whoever asks.
    for function in [
        "keep_failure",
        "check_failure_report",
        "check_closing_report",
    ] {
        let names = "select array_to_string(proconfig, ' ') from pg_proc where proname = $1";
        let names: String = sqlx::query_scalar(names)
            .bind(function)
            .fetch_one(&mut owner)
            .await
            .unwrap();
        assert_eq!(names, "search_path=public, pg_temp", "{function}");
    }
    let close =
        "update integrity_failures set closed_at = now(), report = 'ok' where closed_at is null";
    accepted(&mut owner, close).await;
    let again = "update integrity_failures set closed_at = now(), report = 'ok'";
    refused(&mut owner, again, reason).await;
}

/// The report that whoever makes the program signed. One closes the failure, and another one can come later.
#[tokio::test]
async fn a_report_closes_only_what_it_is_about() {
    let server = two_companies().await;
    let mut owner = server.connect(OWNER).await;
    let stop =
        "insert into integrity_failures (company_id, id, problem) values ('{C}1', '{C}d', 'x')";
    accepted(&mut owner, stop).await;
    let report = |id: &str, failures: &str, signature: &str| {
        format!(
            "insert into failure_reports (company_id, id, done_by, failures, statement, signature, key_hash)
             values ('{{C}}1', '{id}', 'Quem instala', {failures}, '{{}}', '{signature}', repeat('0', 64))"
        )
    };
    let unknown = "a report is about failures of its company";
    // Of nobody, of the other company, and together with a right one.
    for failures in [
        "array['{C}e']::uuid[]",
        "array[replace('{C}d', 'a0', 'b0')]::uuid[]",
        "array['{C}d', null]::uuid[]",
    ] {
        refused(&mut owner, &report("{C}f", failures, "\\x01"), unknown).await;
    }
    let none = report("{C}f", "'{}'", "\\x01");
    refused(&mut owner, &none, "failure_reports_failures_check").await;

    for blank in ["''", "' '", "U&'\\00A0\\3000'", "repeat('x', 101)"] {
        let right = report("{C}f", "array['{C}d']::uuid[]", "\\x01");
        let nobody = right.replace("'Quem instala'", blank);
        refused(&mut owner, &nobody, "failure_reports_done_by_check").await;
        let close = format!(
            "update integrity_failures set closed_at = now(), report = 'ok', closed_by = {blank} where closed_at is null"
        );
        refused(&mut owner, &close, "integrity_failures_closed_by_check").await;
    }

    let close = |report: &str| {
        format!(
            "update integrity_failures set closed_at = now(), report = 'ok', closed_by = 'Quem instala',
                 closing_report = {report} where closed_at is null"
        )
    };
    let another = "a failure is closed by a report about it";
    // The one that is already there is about another failure.
    refused(
        &mut owner,
        &close("(select id from failure_reports)"),
        another,
    )
    .await;
    refused(&mut owner, &close("'{C}f'"), another).await;
    accepted(
        &mut owner,
        &report("{C}f", "array['{C}d']::uuid[]", "\\x01"),
    )
    .await;
    let still_open = close("'{C}f'").replace("closed_at = now(), ", "");
    refused(
        &mut owner,
        &still_open,
        "a failure only changes once, to be closed",
    )
    .await;
    let nobody = close("'{C}f'").replace("closed_by = 'Quem instala',", "");
    refused(&mut owner, &nobody, "a_report_is_brought_by_someone").await;
    let written = "insert into integrity_failures (company_id, problem, report, closed_at, closed_by, closing_report)
        values ('{C}1', 'x', 'ok', now(), 'x', '{C}f')";
    refused(&mut owner, written, another).await;
    let open =
        "insert into integrity_failures (company_id, problem, closed_by) values ('{C}1', 'x', 'x')";
    refused(&mut owner, open, "only_closed_by_someone").await;
    accepted(&mut owner, &close("'{C}f'")).await;

    // It's already closed, and the new report changes nothing in it.
    let same = report("{C}e", "array['{C}d']::uuid[]", "\\x01");
    refused(
        &mut owner,
        &same,
        "failure_reports_company_id_signature_key",
    )
    .await;
    accepted(&mut owner, &same.replace("x01", "x02")).await;
    let later = "update integrity_failures set closing_report = '{C}e' where id = '{C}d'";
    refused(
        &mut owner,
        later,
        "a failure only changes once, to be closed",
    )
    .await;
    for account in [OWNER, ADMIN] {
        let mut connection = server.connect(account).await;
        for change in [
            "update failure_reports set statement = 'outro'",
            "update failure_reports set done_by = 'outro'",
            "delete from failure_reports",
            // The failures would go too, and they also refuse it.
            "truncate failure_reports cascade",
        ] {
            let reason = format!("failure_reports {IMMUTABLE}");
            refused(&mut connection, change, &reason).await;
        }
    }
    let add = report("{C}9", "array['{C}d']::uuid[]", "\\x03");
    for account in [APP, CHECKS] {
        refused(&mut server.connect(account).await, &add, DENIED).await;
    }
}

#[tokio::test]
async fn a_company_only_sees_its_own_rows() {
    let server = two_companies().await;
    for role in [APP, OWNER] {
        let mut connection = server.connect(role).await;
        for table in TABLES {
            for (company, expected) in [('a', "a0"), ('b', "b0")] {
                let column = match table {
                    "companies" | "users" => "id",
                    _ => "company_id",
                };
                connection.execute("begin").await.unwrap();
                let set = of(company, "set local open_fatura.company_id = '{C}1';")
                    + &session_of(company);
                connection.execute(AssertSqlSafe(set)).await.unwrap();
                let select =
                    format!("select distinct left({column}::text, 2) as start from {table}");
                let rows = connection.fetch_all(AssertSqlSafe(select)).await.unwrap();
                connection.execute("commit").await.unwrap();
                let starts: Vec<&str> = rows.iter().map(|row| row.get("start")).collect();
                assert_eq!(starts, [expected], "{table} as {role}");
            }
        }
    }
}

#[tokio::test]
async fn without_a_company_nothing_is_seen_or_written() {
    let server = two_companies().await;
    for role in [APP, OWNER] {
        let mut connection = server.connect(role).await;
        // The second time, the setting exists and is empty, because a transaction used it.
        for _ in 0..2 {
            for table in TABLES {
                let select = format!("select * from {table}");
                match run(&mut connection, None, &select).await {
                    Ok(rows) => assert_eq!(rows, 0, "{table}"),
                    // Of `users` it only knows that there is no company after looking at them.
                    Err(why) => assert_eq!((role, why.as_str()), (APP, NO_SESSION), "{table}"),
                }
            }
            // The first one inserts a company, and the second one a person.
            let reason = if role == APP {
                DENIED
            } else {
                "row-level security"
            };
            for write in of('c', PEOPLE).split(';').take(2) {
                let result = run(&mut connection, None, write).await;
                assert!(result.unwrap_err().contains(reason));
            }
            accepted(&mut connection, "select * from companies").await;
        }
    }
}

#[tokio::test]
async fn a_company_never_writes_in_another() {
    let server = two_companies().await;
    let mut app = server.connect(APP).await;
    let other = of('b', "'{C}1'");
    for insert in COMPANY
        .split(';')
        .filter(|part| part.contains("company_id"))
    {
        // The same row with new identifiers, but in the other company.
        let insert = insert
            .replace("'{C}1'", &other)
            .replace("{C}", &of('c', "{C}"));
        refused(&mut app, &insert, "row-level security").await;
    }
    for change in [
        "update customers set name = 'Outro' where company_id = '{C}1'",
        "update products set unit = 'd' where company_id = '{C}1'",
        "update given_codes set last = 2 where company_id = '{C}1'",
        "update drafts set date = null where company_id = '{C}1'",
        "update draft_payments set mechanism = 'NU' where company_id = '{C}1'",
        "update draft_withholdings set kind = 'IRS' where company_id = '{C}1'",
        "delete from draft_payments where company_id = '{C}1'",
        "delete from draft_withholdings where company_id = '{C}1'",
        "delete from draft_lines where company_id = '{C}1'",
        "delete from drafts where company_id = '{C}1'",
    ] {
        let done = run(&mut app, Some('a'), &of('b', change)).await;
        assert_eq!(done, Ok(0), "{change}");
        assert_eq!(
            run(&mut app, Some('b'), &of('b', change)).await,
            Ok(1),
            "{change}"
        );
    }
}

/// Every table of the catalog, so that a new one can't be forgotten: either the application can't use
/// it at all, or it needs the session of someone who works in the company.
#[tokio::test]
async fn every_table_needs_a_session_of_the_company() {
    let server = two_companies().await;
    let mut admin = server.connect(ADMIN).await;
    let tables = admin
        .fetch_all(
            "select c.relname::text as name,
                 has_table_privilege('open_fatura_app', c.oid, 'select, insert, update, delete')
                     or has_any_column_privilege('open_fatura_app', c.oid, 'select, insert, update')
                     as used,
                 exists (
                     select from pg_policy p
                     where p.polrelid = c.oid and p.polname = 'needs_a_session'
                         and not p.polpermissive and p.polcmd = '*' and p.polwithcheck is null
                         and p.polroles = array['open_fatura_app'::regrole::oid]
                 ) as protected
             from pg_class c
             where c.relnamespace = 'public'::regnamespace and c.relkind in ('r', 'p', 'v', 'm', 'f')",
        )
        .await
        .unwrap();
    let mut app = server.connect(APP).await;
    let set = of('a', "set local open_fatura.company_id = '{C}1';");
    let mut used = 0;
    for table in &tables {
        let name: &str = table.get("name");
        assert_eq!(
            table.get::<bool, _>("used"),
            table.get::<bool, _>("protected"),
            "{name}"
        );
        // Without a session, with one that doesn't exist, and with the one of another company.
        for (session, expected) in [
            (String::new(), NO_SESSION),
            (session_of('x'), NO_SESSION),
            (session_of('b'), STRANGER),
            (
                "select set_config('open_fatura.session', '', true);".into(),
                NO_SESSION,
            ),
        ] {
            let sql = format!("{set} {session} select from {name}");
            let error = run(&mut app, None, &sql).await.unwrap_err();
            if table.get("used") {
                assert_eq!(error, expected, "{name} {session}");
            } else {
                assert!(error.contains(DENIED), "{name} {session}: {error}");
            }
        }
        if table.get("used") {
            used += 1;
            // Company A has a row in all of them.
            let seen = run(&mut app, Some('a'), &format!("select from {name}")).await;
            assert!(seen.unwrap() > 0, "{name}");
        }
    }
    assert_eq!(used, TABLES.len());
}

/// Also from the catalog. Whoever adds a table that readers can write in has to say it here.
#[tokio::test]
async fn whoever_only_reads_changes_no_table() {
    let server = Server::new().await;
    let mut admin = server.connect(ADMIN).await;
    let open: String = admin
        .fetch_one(
            "select string_agg(c.relname, ' ' order by c.relname) from pg_class c
             where c.relnamespace = 'public'::regnamespace and c.relkind in ('r', 'p')
                 and (has_table_privilege('open_fatura_app', c.oid, 'insert, update, delete')
                     or has_any_column_privilege('open_fatura_app', c.oid, 'insert, update'))
                 and 3 <> (
                     select count(distinct p.polcmd) from pg_policy p
                     where p.polrelid = c.oid and not p.polpermissive
                         and p.polroles = array['open_fatura_app'::regrole::oid]
                         and pg_get_expr(coalesce(p.polqual, p.polwithcheck), c.oid)
                             like '%may_write()%'
                 )",
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(open, "audit_log integrity_failures");
}

/// An empty answer would look like documents that went away, and stop the company.
#[tokio::test]
async fn a_session_that_ends_is_an_error_and_not_an_empty_company() {
    let server = two_companies().await;
    let mut admin = server.connect(ADMIN).await;
    let mut app = server.connect(APP).await;
    for (end, undo, expected) in [
        (
            "update sessions set ended_at = now()",
            "update sessions set ended_at = null",
            NO_SESSION,
        ),
        (
            "update sessions set ends_at = now() - interval '1 minute'",
            "update sessions set ends_at = limit_at",
            NO_SESSION,
        ),
        (
            "update sign_ins set must_change = true",
            "update sign_ins set must_change = false",
            "the person has to change the password first",
        ),
        (
            "update memberships set removed_at = now()",
            "update memberships set removed_at = null",
            STRANGER,
        ),
    ] {
        let begin = of('a', "begin; set local open_fatura.company_id = '{C}1';") + &session_of('a');
        app.execute(AssertSqlSafe(begin)).await.unwrap();
        let documents = "select from documents";
        assert_eq!(app.fetch_all(documents).await.unwrap().len(), 2);
        admin.execute(end).await.unwrap();
        let error = app.fetch_all(documents).await.unwrap_err();
        assert_eq!(common::message(error), expected, "{end}");
        app.execute("rollback").await.unwrap();
        admin.execute(undo).await.unwrap();
    }
}

/// Whatever the account, because another one can get the right to call the functions by mistake.
#[tokio::test]
async fn only_whoever_is_signed_in_writes_documents() {
    let server = two_companies().await;
    let (_, cancellation) = DOCUMENT.split_once("insert into cancellations").unwrap();
    let cancellation = format!("insert into cancellations {cancellation}");
    let next = next_document();
    let (next, _) = next.split_once("insert into cancellations").unwrap();
    let receipt = next_receipt();
    let (_, cancelled_receipt) = RECEIPT
        .split_once("insert into receipt_cancellations")
        .unwrap();
    let cancelled_receipt = format!("insert into receipt_cancellations {cancelled_receipt}");
    let set = of('a', "set local open_fatura.company_id = '{C}1';");
    for role in [OWNER, ADMIN] {
        let mut connection = server.connect(role).await;
        for write in [next, &cancellation, &receipt, &cancelled_receipt] {
            for (session, expected) in [(String::new(), NO_SESSION), (session_of('b'), STRANGER)] {
                let sql = format!("{set} {session} {}", of('a', write));
                let error = run(&mut connection, None, &sql).await.unwrap_err();
                assert_eq!(error, expected);
            }
            let someone_else = write.replace("'u1'", "'u2'");
            let person = "only a person who is signed in can do this";
            refused(&mut connection, &someone_else, person).await;
        }
    }
    accepted(&mut server.connect(OWNER).await, next).await;
}

/// Despacho n.º 8632/2014, 2.2.15. Without it, a second copy could have other words. Whatever account saves the document.
#[tokio::test]
async fn a_document_and_a_receipt_need_their_sheet() {
    let server = two_companies().await;
    let mut owner = server.connect(OWNER).await;
    let (document, _) = next_document()
        .split_once("insert into cancellations")
        .map(|(document, rest)| (document.to_string(), rest.to_string()))
        .unwrap();
    let receipt = next_receipt();
    let none = "a document needs its sheet";
    let another = "the sheet isn't the one of its document";
    // What waits for the end of the transaction, before it ends.
    let now = "set constraints all immediate";
    for (rows, table, before) in [
        (&document, "document_sheets", ""),
        (&receipt, "receipt_sheets", &*document),
    ] {
        let sheet = rows
            .split(';')
            .find(|it| it.contains(table))
            .unwrap()
            .to_string();
        for (rows, reason) in [
            (rows.replace(&sheet, ""), none),
            (
                rows.replace(&sheet, "")
                    .replace("sheet_hash_of('x')", "null"),
                none,
            ),
            (rows.replace(&sheet, &sheet.replace("'x'", "'y'")), another),
            (rows.replace("sheet_hash_of('x')", "null"), another),
        ] {
            refused(&mut owner, &format!("{before} {rows}; {now}"), reason).await;
        }
        accepted(
            &mut owner,
            &format!("{before} {rows}; {now}; select from companies"),
        )
        .await;
        if table == "document_sheets" {
            // The next receipt is of this document.
            let mut admin = server.connect(ADMIN).await;
            let undo = "set session_replication_role = replica;
                delete from documents where id = '{C}9'; delete from document_lines where document_id = '{C}9';
                delete from document_sheets where document_id = '{C}9';
                update series set last_number = 1 where id = '{C}3'";
            admin.execute(AssertSqlSafe(of('a', undo))).await.unwrap();
        }
    }
}

/// Only the documents that were there before the sheets have none, and the migration already said which ones.
#[tokio::test]
async fn nobody_says_that_a_document_is_from_before_the_sheets() {
    let server = two_companies().await;
    let new = "insert into series_before_sheets values ('{C}1', '{C}3', 1)";
    refused(&mut server.connect(APP).await, new, DENIED).await;
    for role in [OWNER, ADMIN] {
        let mut connection = server.connect(role).await;
        for write in [
            new,
            "update series_before_sheets set last_number = 2",
            "delete from series_before_sheets",
        ] {
            refused(&mut connection, write, IMMUTABLE).await;
        }
    }
}

/// A receipt and a document can have the same identifier.
#[tokio::test]
async fn a_receipt_is_not_the_recovered_document_with_its_identifier() {
    let server = two_companies().await;
    let mut admin = server.connect(ADMIN).await;
    let recovered = "set session_replication_role = replica;
        update documents set recovers_number = 'FT X/1', recovers_atcud = 'AAAA9999-1' where id = '{C}8';
        set session_replication_role = origin";
    let recovered = AssertSqlSafe(of('a', recovered));
    admin.execute(sqlx::raw_sql(recovered)).await.unwrap();
    let mut owner = server.connect(OWNER).await;
    let id = "is_document_about_a_recovered_one('{C}8') and not is_receipt_about_a_recovered_one('{C}8')";
    accepted(&mut owner, &format!("select from companies where {id}")).await;
    let next = next_document();
    let (document, _) = next.split_once("insert into cancellations").unwrap();
    let receipt = next_receipt();
    let sheet = receipt
        .split(';')
        .find(|it| it.contains("receipt_sheets"))
        .unwrap()
        .to_string();
    let receipt = receipt
        .replace(&sheet, "")
        .replace("sheet_hash_of('x')", "null")
        .replace("{C}f", "{C}8");
    let sql = format!("{document} {receipt}; set constraints all immediate");
    refused(&mut owner, &sql, "a document needs its sheet").await;
}

/// A database that is newer than the program isn't refused, and one from before would leave no sheet.
#[tokio::test]
async fn a_program_from_before_the_sheets_issues_nothing() {
    let server = two_companies().await;
    let mut app = server.connect(APP).await;
    for function in ["issue_document", "issue_receipt"] {
        let older = format!("select {function}('{{}}', null)");
        let denied = format!("permission denied for function {function}");
        refused(&mut app, &older, &denied).await;
    }
}

/// These have the privileges of the owner of the tables, so the rules of each table don't apply.
#[tokio::test]
async fn functions_with_more_privileges_also_need_a_session() {
    let server = two_companies().await;
    let mut admin = server.connect(ADMIN).await;
    let names: String = admin
        .fetch_one(
            "select string_agg(proname, ' ' order by proname) from pg_proc
             where pronamespace = 'public'::regnamespace and prosecdef
                 and proowner <> 'open_fatura_access'::regrole
                 and has_function_privilege('open_fatura_app', oid, 'execute')",
        )
        .await
        .unwrap()
        .get(0);
    // Whoever adds one has to try it here.
    assert_eq!(
        names,
        "cancel_document cancel_receipt create_series draft_fate hold_document \
         issue_document_with_sheet issue_receipt_with_sheet lock_document lock_receipt log_replacement"
    );
    let mut app = server.connect(APP).await;
    let set = of('a', "set local open_fatura.company_id = '{C}1';");
    for (call, works) in [
        ("select hold_document('{C}8')", true),
        ("select create_series('{C}9', 'FT', 'B', true, 0)", true),
        ("select draft_fate('{C}8')", true),
        ("select from lock_document('{C}8')", true),
        // Before looking at anything that they get.
        ("select issue_document_with_sheet('{}', null, null)", false),
        ("select cancel_document('{}')", false),
        ("select from lock_receipt('{C}e')", true),
        ("select issue_receipt_with_sheet('{}', null, null)", false),
        ("select cancel_receipt('{}')", false),
        ("select log_replacement('{C}8', '{}')", false),
    ] {
        let call = of('a', call);
        for (session, expected) in [(String::new(), NO_SESSION), (session_of('b'), STRANGER)] {
            let sql = format!("{set} {session} {call}");
            let error = run(&mut app, None, &sql).await.unwrap_err();
            assert_eq!(error, expected, "{call}");
        }
        if works {
            accepted(&mut app, &call).await;
        }
    }
}

/// Despacho n.º 8632/2014, 3.1.3. It reads what it needs of one company at a time, and nothing else.
#[tokio::test]
async fn the_daily_check_only_reads() {
    let server = two_companies().await;
    let mut checks = server.connect(CHECKS).await;
    for (table, column) in [
        ("series", "company_id"),
        ("documents", "company_id"),
        ("document_lines", "company_id"),
        ("document_payments", "company_id"),
        ("document_withholdings", "company_id"),
        ("document_sheets", "company_id"),
        ("cancellations", "company_id"),
        ("receipts", "company_id"),
        ("receipt_lines", "company_id"),
        ("receipt_payments", "company_id"),
        ("receipt_withholdings", "company_id"),
        ("receipt_sheets", "company_id"),
        ("receipt_cancellations", "company_id"),
        ("integrity_failures", "company_id"),
        ("failure_reports", "company_id"),
        ("audit_log", "company_id"),
    ] {
        let select = format!("select distinct {column} from {table}");
        accepted(&mut checks, &select).await;
        assert_eq!(run(&mut checks, None, &select).await, Ok(0), "{table}");
    }
    for denied in [
        "select from customers",
        "select from customer_emails",
        "select from drafts",
        "select from companies",
        "select from memberships",
        "select user_code from audit_log",
        "insert into documents select * from documents",
        "insert into cancellations select * from cancellations",
        "insert into audit_log (company_id, action) values ('{C}1', 'x')",
        "update integrity_failures set closed_at = now(), report = 'ok'",
        "update series set closed_at = now()",
        "select issue_document_with_sheet('{}', null, null)",
        // The one inside of it, which nobody calls by itself.
        "select issue_document('{}', null)",
        "select claim_key(9, '\\x00')",
        "insert into signing_keys (version) values (9)",
        "update signing_keys set public_key = null",
        "delete from signing_keys",
        "select cancel_document('{}')",
        "insert into receipts select * from receipts",
        "select issue_receipt_with_sheet('{}', null, null)",
        "select issue_receipt('{}', null)",
        "select cancel_receipt('{}')",
        "select lock_receipt('{C}e')",
        "select lock_document('{C}8')",
        "select hold_document('{C}8')",
        "select current_session()",
        "select sign_in_parameters('x')",
    ] {
        refused(&mut checks, denied, DENIED).await;
    }
    let stop = "insert into integrity_failures (company_id, problem) values ('{C}1', 'x')";
    accepted(&mut checks, stop).await;
}

/// The application says all of this before. These are for whatever saves a receipt in another way.
#[tokio::test]
async fn a_receipt_only_settles_what_it_can() {
    let server = two_companies().await;
    let mut owner = server.connect(OWNER).await;
    let documents = next_document();
    let (document, _) = documents.split_once("insert into cancellations").unwrap();
    let third = document
        .replace("'{C}9'", "'{C}a'")
        .replace("2, 'FT A/2', 'AAAA1111-2'", "3, 'FT A/3', 'AAAA1111-3'");
    let consumers = format!("{document} {third}").replace("'{C}5', 'C1'", "null, 'C1'");
    let receipt = next_receipt();
    let of_document = "a document can't be in this receipt";
    let adds_up = "the receipt doesn't add up";
    let change = |changes: &[(&str, &str)]| {
        let mut receipt = receipt.clone();
        for (from, to) in changes {
            assert!(receipt.contains(from), "{from}");
            receipt = receipt.replace(from, to);
        }
        receipt
    };
    let in_document = |from: &str, to: &str| {
        assert!(document.contains(from), "{from}");
        document.replace(from, to)
    };
    let day_before = [
        ("'2026-03-10', 12.30)", "'2026-03-10', 12.30) "),
        ("'AAAA3333-2', '2026-03-10'", "'AAAA3333-2', '2026-03-09'"),
        ("10.00, '2026-03-10'", "10.00, '2026-03-09'"),
    ];
    for (document, receipt, reason) in [
        (
            document.to_string(),
            change(&[("'TB', 10.00", "'TB', 9.99")]),
            adds_up,
        ),
        (
            document.to_string(),
            change(&[("'2026-03-10', 12.30)", "'2026-03-10', 12.29)")]),
            adds_up,
        ),
        (
            document.to_string(),
            change(&[("10.00, '2026-03-10'", "10.00, '2026-03-11'")]),
            "the receipt is older than a payment",
        ),
        (
            // A date after the day in which it was saved.
            document.to_string(),
            change(&[
                ("'AAAA3333-2', '2026-03-10'", "'AAAA3333-2', '2026-03-12'"),
                ("10.00, '2026-03-10'", "10.00, '2026-03-11'"),
            ]),
            "the receipt is older than a payment",
        ),
        (document.to_string(), change(&day_before), of_document),
        (
            document.to_string(),
            change(&[("'{C}5', 'C1'", "null, 'C1'")]),
            of_document,
        ),
        (
            document.to_string(),
            change(&[("'FT A/2'", "'FT A/1'")]),
            of_document,
        ),
        (
            document.to_string(),
            change(&[("'{C}9', 'FT A/2'", "'{C}8', 'FT A/1'")]),
            of_document,
        ),
        (
            in_document("'u1', false", "'u1', true"),
            receipt.clone(),
            of_document,
        ),
        (
            format!(
                "insert into series (company_id, id, kind, code, validation_code)
                     values ('{{C}}1', '{{C}}2', 'FS', 'A', 'AAAA5555'); {}",
                in_document(
                    "'{C}3', 2, 'FT A/2', 'AAAA1111-2'",
                    "'{C}2', 1, 'FS A/1', 'AAAA5555-1'"
                )
            ),
            change(&[("'FT A/2'", "'FS A/1'")]),
            of_document,
        ),
        (
            consumers,
            change(&[
                ("'{C}5', 'C1'", "null, 'C1'"),
                (
                    "'FT A/2', '2026-03-10', 12.30)",
                    "'FT A/2', '2026-03-10', 2.30),
                    ('{C}1', '{C}f', 2, '{C}a', 'FT A/3', '2026-03-10', 10.00)",
                ),
            ]),
            "nobody knows if two final consumers are the same",
        ),
        (
            document.to_string(),
            change(&[("12.30", "12.31"), ("'TB', 10.00", "'TB', 10.01")]),
            "the receipt has more than what is outstanding",
        ),
        (
            document.to_string(),
            change(&[("2, 'RG A/2', 'AAAA3333-2'", "3, 'RG A/3', 'AAAA3333-3'")]),
            "the number isn't the next one in the series",
        ),
        (
            in_document(
                "'{C}3', 2, 'FT A/2', 'AAAA1111-2'",
                "'{C}d', 2, 'RG A/2', 'AAAA3333-2'",
            ),
            String::new(),
            "documents_are_not_receipts",
        ),
    ] {
        refused(&mut owner, &format!("{document} {receipt}"), reason).await;
    }
    // The lines close it, also for the rest of the transaction.
    for late in [
        "insert into receipt_payments (company_id, receipt_id, line_number, mechanism, amount, date)
             values ('{C}1', '{C}f', 2, 'TB', 5.00, '2026-03-11')",
        "insert into receipt_withholdings (company_id, receipt_id, line_number, document_id, kind, description,
                 amount)
             values ('{C}1', '{C}f', 2, '{C}9', 'IRS', 'x', 5.00)",
    ] {
        let sql = format!("{document} {receipt} {late}");
        refused(&mut owner, &sql, "issued receipts don't take new lines").await;
    }
    accepted(&mut owner, &format!("{document} {receipt}")).await;
}

/// The checks of foreign keys don't follow the separation between companies.
#[tokio::test]
async fn rows_never_point_to_another_company() {
    let server = two_companies().await;
    let mut app = server.connect(APP).await;
    for (column, id) in [("series_id", "{C}3"), ("customer_id", "{C}5")] {
        let change = format!("update drafts set {column} = '{}'", of('b', id));
        refused(&mut app, &change, "violates foreign key constraint").await;
    }
    let change = format!("update draft_lines set product_id = '{}'", of('b', "{C}6"));
    refused(&mut app, &change, "violates foreign key constraint").await;
}

/// So that a new table can't be forgotten.
#[tokio::test]
async fn every_table_separates_companies() {
    let server = Server::new().await;
    let mut owner = server.connect(OWNER).await;
    let rows = owner
        .fetch_all(
            "select relname::text as name, relrowsecurity and relforcerowsecurity as separated
             from pg_class
             where relnamespace = 'public'::regnamespace and relkind in ('r', 'p')
                 and relname <> '_sqlx_migrations'",
        )
        .await
        .unwrap();
    let mut names: Vec<&str> = rows.iter().map(|row| row.get("name")).collect();
    names.sort_unstable();
    // The keys are of the installation, and the application can't read them.
    let mut expected = [
        &TABLES[..],
        &ACCESS_TABLES,
        &["signing_keys", "this_database"],
    ]
    .concat();
    expected.sort_unstable();
    assert_eq!(names, expected);
    for row in &rows {
        assert!(
            row.get::<bool, _>("separated"),
            "{}",
            row.get::<&str, _>("name")
        );
    }
}

#[tokio::test]
async fn a_series_only_moves_forward() {
    let server = two_companies().await;
    let mut owner = server.connect(OWNER).await;
    let gaps = "the numbers of a series have no gaps";
    let next = "update series set last_number = {n}, last_saved_at = now() where id = '{C}3'";
    refused(&mut owner, &next.replace("{n}", "3"), gaps).await;
    accepted(&mut owner, &next.replace("{n}", "2")).await;
    refused(&mut owner, &next.replace("{n}", "1"), gaps).await;
    refused(&mut owner, &next.replace("{n}", "4"), gaps).await;

    for change in ["kind = 'FR'", "code = 'B'", "validation_code = 'AAAA3333'"] {
        let change = format!("update series set {change} where id = '{{C}}3'");
        refused(
            &mut owner,
            &change,
            "the identity of a series never changes",
        )
        .await;
    }
    refused(
        &mut owner,
        "delete from series where id = '{C}4'",
        IMMUTABLE,
    )
    .await;

    // The application waits for a series, and doesn't change it.
    let mut app = server.connect(APP).await;
    let close = "update series set closed_at = now() where id = '{C}3'";
    refused(&mut app, close, "\"only_functions_change_it\"").await;
    let lock = "select from series where id = '{C}3' for no key update";
    accepted(&mut app, lock).await;
    accepted(&mut owner, close).await;
    let open = "update series set closed_at = null where id = '{C}3'";
    refused(&mut owner, open, "the series is closed").await;
    refused(
        &mut owner,
        &next.replace("{n}", "3"),
        "the series is closed",
    )
    .await;
}

#[tokio::test]
async fn series_have_identifiers_the_at_accepts() {
    let server = two_companies().await;
    let mut owner = server.connect(OWNER).await;
    let insert = "insert into series (company_id, kind, code, validation_code)
        values ('{C}1', 'FT', '{code}', '{validation}')";
    let longest = "a".repeat(35);
    let too_long = "a".repeat(36);
    // The database and the engine have to agree.
    for (number, code) in ["2026", "2026.A_b-1", &longest].into_iter().enumerate() {
        assert!(is_series_identifier(code));
        let insert = insert.replace("{validation}", &format!("AAAA333{number}"));
        accepted(&mut owner, &insert.replace("{code}", code)).await;
    }
    // Otherwise two documents would have the same ATCUD.
    let same_atcud = insert
        .replace("{validation}", "AAAA3330")
        .replace("{code}", "C");
    refused(
        &mut owner,
        &same_atcud,
        "series_company_id_validation_code_key",
    )
    .await;

    let insert = insert.replace("{validation}", "BBBB4444");
    for code in [
        "", "a b", "a/1", "é", "a..b", "-a", "a-", "AT1", "at1", "a\n", &too_long,
    ] {
        assert!(!is_series_identifier(code));
        refused(
            &mut owner,
            &insert.replace("{code}", code),
            "series_code_check",
        )
        .await;
    }
    // The AT doesn't tell upper from lower case.
    refused(&mut owner, &insert.replace("{code}", "a"), "series_code").await;
}

/// Despacho n.º 8632/2014, 3.3.6.
#[tokio::test]
async fn user_codes_are_never_used_again() {
    let server = two_companies().await;
    let mut owner = server.connect(OWNER).await;
    accepted(&mut owner, "update memberships set removed_at = now()").await;
    accepted(&mut owner, "insert into users (id) values ('{C}9')").await;
    for code in ["u1", "U1"] {
        let insert = format!(
            "insert into memberships values ('{{C}}1', '{{C}}9', '{code}', 'Outra', 'member')"
        );
        refused(&mut owner, &insert, "memberships_code").await;
    }
    let change = "update memberships set code = 'u2'";
    refused(&mut owner, change, "the code of a user never changes").await;
    refused(&mut owner, "delete from memberships", IMMUTABLE).await;
}

/// Despacho n.º 8632/2014, 3.3.3 and 3.3.4.
#[tokio::test]
async fn customers_with_documents_keep_their_identity() {
    let server = two_companies().await;
    let mut owner = server.connect(OWNER).await;
    let mut app = server.connect(APP).await;
    for new in ["null", "'999999990'", "'123456789'"] {
        let change = format!("update customers set nif = {new} where id = '{{C}}5'");
        let locked = "the NIF of a customer with documents never changes";
        refused(&mut app, &change, locked).await;
    }
    let move_away = "update customers set name = 'Novo', address = 'Outra' where id = '{C}5'";
    accepted(&mut app, move_away).await;

    // Everything can change until the first document.
    let insert = "insert into customers (company_id, id, code, nif, name, address, city,
        postal_code, country) values ('{C}1', '{C}9', 'C2', '599999993', '', '', '', '', 'PT')";
    accepted(&mut app, insert).await;
    let change = "update customers set nif = null, name = 'Outro' where id = '{C}9'";
    accepted(&mut app, change).await;
    let document = next_document().replace("'{C}5'", "'{C}9'");
    accepted(&mut owner, &document).await;

    let name = "update customers set name = 'Novo' where id = '{C}9'";
    let no_name = "the name of a customer with documents and no NIF never changes";
    refused(&mut app, name, no_name).await;
    // Something that isn't a NIF doesn't open the way.
    for blank in ["", "5*9", &"5".repeat(31)] {
        let change = name.replace("set", &format!("set nif = '{blank}',"));
        refused(&mut app, &change, "customers_nif_check").await;
    }
    // Nor one that nobody sees or that the PDF can't write. It could never be corrected, and this customer
    // never invoiced again.
    let unseen = "the NIF has a letter that is never in a NIF";
    for blank in [
        " ",
        "\t",
        "5 9",
        "\u{200b}",
        "599999993\u{200b}",
        "\u{a0}599999993",
        "599999993\u{80}",
        // A dash that looks like a hyphen, which the PDF could write.
        "ESX\u{2013}1234567",
        "５９９９９９９９３",
    ] {
        let change = name.replace("set", &format!("set nif = '{blank}',"));
        refused(&mut app, &change, unseen).await;
        let new = insert.replace("{C}9", "{C}8").replace("599999993", blank);
        refused(&mut app, &new, unseen).await;
    }
    // One from before this rule can still change in everything else.
    let mut admin = server.connect(ADMIN).await;
    let old = "set session_replication_role = replica;
        update customers set nif = E'599999993\\u200b' where id = '{C}5'";
    admin
        .execute(sqlx::raw_sql(AssertSqlSafe(of('a', old))))
        .await
        .unwrap();
    let same = "update customers set nif = E'599999993\\u200b', city = 'Faro' where id = '{C}5'";
    accepted(&mut app, same).await;

    let nif = "update customers set nif = '{nif}' where id = '{C}9'";
    accepted(&mut app, &nif.replace("{nif}", "999999990")).await;
    refused(&mut app, name, no_name).await;
    let address = "update customers set address = 'Nova' where id = '{C}9'";
    accepted(&mut app, address).await;
    accepted(&mut app, &nif.replace("{nif}", "599999993")).await;
    accepted(&mut app, name).await;

    let used = "the customer has documents";
    let code = "update customers set code = 'C3' where id = '{C}9'";
    refused(&mut app, code, used).await;
    refused(&mut app, "delete from customers where id = '{C}9'", used).await;
    refused(
        &mut owner,
        "update customers set has_documents = false",
        used,
    )
    .await;
}

/// Whatever the table takes, an invoice has to be able to show. If the font loses a letter, this fails.
#[tokio::test]
async fn a_nif_only_has_letters_that_can_be_printed() {
    let server = two_companies().await;
    let mut app = server.connect(APP).await;
    let sql = "select n from generate_series(1, 1114111) n
        where n not between 55296 and 57343 and nif_can_be_printed(chr(n)) order by n";
    let found: Vec<i32> = sqlx::query_scalar(sql).fetch_all(&mut app).await.unwrap();
    let found: Vec<char> = found
        .into_iter()
        .map(|it| char::from_u32(it.try_into().unwrap()).unwrap())
        .collect();
    for it in &found {
        let shows = can_print(*it) && !is_invisible(*it) && !it.is_whitespace();
        assert!(shows, "{:#06x}", u32::from(*it));
    }
    // The ones of other countries too: a Mexican one can have these two.
    for it in ('!'..='~').chain(['Ñ', '&', 'É', 'Ω', 'Б']) {
        assert!(found.contains(&it), "{it}");
    }
}

/// Despacho n.º 8632/2014, 3.3.5.
#[tokio::test]
async fn products_with_documents_keep_their_description() {
    let server = two_companies().await;
    let mut owner = server.connect(OWNER).await;
    let mut app = server.connect(APP).await;
    let insert = "insert into products (company_id, id, code, kind, description, unit)
        values ('{C}1', '{C}9', 'P2', 'S', 'Outra', 'h')";
    accepted(&mut app, insert).await;
    let change = "update products set description = 'Nova' where id = '{C}9'";
    accepted(&mut app, change).await;
    accepted(&mut app, "delete from products where id = '{C}9'").await;

    let locked = "the description of a product with documents never changes";
    refused(&mut app, "update products set description = 'Nova'", locked).await;
    refused(&mut app, "update products set code = 'P2'", locked).await;
    refused(
        &mut owner,
        "update products set has_documents = false",
        locked,
    )
    .await;
    refused(
        &mut app,
        "delete from products",
        "the product has documents",
    )
    .await;
    accepted(&mut app, "update products set unit = 'dia'").await;
}

/// Portaria n.º 302/2016, annex I, 2.2.1 and 2.4.2. Once there are documents, the codes can't be
/// corrected any more.
#[tokio::test]
async fn codes_fit_in_saft() {
    let server = two_companies().await;
    let mut app = server.connect(APP).await;
    for (table, longest) in [("customers", 30), ("products", 60)] {
        let insert = match table {
            "customers" => {
                "insert into customers (company_id, code, name, address, city, postal_code, country)
                    values ('{C}1', '{code}', '', '', '', '', 'PT')"
            }
            _ => {
                "insert into products (company_id, code, kind, description, unit)
                    values ('{C}1', '{code}', 'S', '', '')"
            }
        };
        accepted(&mut app, &insert.replace("{code}", &"é".repeat(longest))).await;
        for code in ["", &"é".repeat(longest + 1)] {
            let insert = insert.replace("{code}", code);
            refused(&mut app, &insert, &format!("{table}_code_check")).await;
        }
    }
    // The generic customer has this name in SAF-T.
    let generic = "update customers set code = 'Consumidor Final' where code <> 'C1'";
    refused(&mut app, generic, "customers_code_check").await;
}

#[tokio::test]
async fn drafts_can_be_incomplete() {
    let server = two_companies().await;
    let mut app = server.connect(APP).await;
    // Someone is still writing this one.
    let line = "insert into draft_lines (company_id, draft_id, line_number)
        values ('{C}1', '{C}7', 2)";
    accepted(&mut app, line).await;
    // This isn't a day, but Postgres would take it.
    for (table, column) in [
        ("drafts", "date"),
        ("draft_lines", "tax_point_date"),
        ("draft_payments", "date"),
    ] {
        let change = format!("update {table} set {column} = 'infinity'");
        let check = format!("{table}_{column}_check");
        refused(&mut app, &change, &check).await;
    }
}

/// A line without an amount is only incomplete. These would never be right.
#[tokio::test]
async fn amounts_in_drafts_are_numbers() {
    let server = two_companies().await;
    let mut app = server.connect(APP).await;
    for column in ["quantity", "unit_price", "discount_percent", "vat_percent"] {
        for value in ["NaN", "infinity", "-infinity"] {
            let change = format!("update draft_lines set {column} = '{value}'");
            refused(&mut app, &change, "draft_amounts_are_numbers").await;
        }
        // Issuing refuses it, but it's a number, and someone may be about to correct it.
        let change = format!("update draft_lines set {column} = -1");
        accepted(&mut app, &change).await;
    }
    for table in ["draft_payments", "draft_withholdings"] {
        for value in ["NaN", "infinity", "-infinity"] {
            let change = format!("update {table} set amount = '{value}'");
            refused(&mut app, &change, &format!("{table}_amount_check")).await;
        }
        let change = format!("update {table} set amount = -1");
        accepted(&mut app, &change).await;
    }
    let nothing = "update draft_lines set quantity = null, unit_price = null, vat_percent = null";
    accepted(&mut app, nothing).await;
}

/// A final consumer is a choice, and never comes together with a customer.
#[tokio::test]
async fn a_draft_has_one_customer() {
    let server = two_companies().await;
    let mut app = server.connect(APP).await;
    let both = "update drafts set final_consumer = true";
    refused(&mut app, both, "one_customer").await;
    accepted(&mut app, "update drafts set customer_id = null").await;
    accepted(&mut app, both).await;
    let note = "update drafts set corrects_document_id = '{C}8'";
    refused(&mut app, note, "one_customer").await;
}

/// A page that is still open can't bring back a draft that is already a document.
#[tokio::test]
async fn an_issued_draft_does_not_come_back() {
    let server = two_companies().await;
    let mut app = server.connect(APP).await;
    let again = "insert into drafts (company_id, id, series_id) values ('{C}1', '{C}8', '{C}3')";
    refused(&mut app, again, "the draft was already issued").await;
    let new = again.replace("{C}8", "{C}9");
    accepted(&mut app, &new).await;
}

/// Neither can a draft that someone deleted, whatever the account.
#[tokio::test]
async fn a_deleted_draft_does_not_come_back() {
    let server = two_companies().await;
    let again = "insert into drafts (company_id, id, series_id) values ('{C}1', '{C}a', '{C}3')";
    let mut app = server.connect(APP).await;
    let mut owner = server.connect(OWNER).await;
    for connection in [&mut app, &mut owner] {
        refused(connection, again, "the draft was deleted").await;
    }
    // What another company deleted has nothing to do with this one.
    let theirs = of('b', "'{C}a'");
    let theirs = again.replace("'{C}a'", &theirs);
    accepted(&mut app, &theirs).await;

    let insert = "insert into deleted_drafts (company_id, id) values ('{C}1', '{C}b')";
    refused(&mut app, insert, DENIED).await;
    for change in [
        "delete from deleted_drafts",
        "update deleted_drafts set id = '{C}b'",
        "truncate deleted_drafts",
    ] {
        refused(&mut app, change, DENIED).await;
        refused(&mut owner, change, IMMUTABLE).await;
    }
    // Nobody else asks what happened to a draft.
    let mut admin = server.connect(ADMIN).await;
    admin.execute("create role other login").await.unwrap();
    let mut other = server.connect("other").await;
    refused(&mut other, "select draft_fate('{C}a')", DENIED).await;
}

/// These run with the privileges of the owner of the tables or of the accesses, so an account that nobody
/// gave them to can't call any. What the application can call is in
/// `functions_with_more_privileges_also_need_a_session`.
#[tokio::test]
async fn nobody_calls_a_privileged_function_by_mistake() {
    let server = Server::new().await;
    let mut admin = server.connect(ADMIN).await;
    admin.execute("create role other login").await.unwrap();
    let callable = "select coalesce(string_agg(proname, ' ' order by proname), '') as names
        from pg_proc
        where pronamespace = 'public'::regnamespace and prosecdef
            and has_function_privilege('other', oid, 'execute')";
    let names: String = admin.fetch_one(callable).await.unwrap().get(0);
    assert_eq!(names, "");
}

/// Every column is something that someone wrote, except these. A new one counts by itself.
#[tokio::test]
async fn the_revision_of_a_record_counts_what_someone_writes() {
    let server = two_companies().await;
    let mut app = server.connect(APP).await;
    let mut admin = server.connect(ADMIN).await;
    let columns =
        "select attrelid::regclass::text || ' ' || attname || ' ' || format_type(atttypid, null)
        from pg_attribute
        where attrelid in ('customers'::regclass, 'products'::regclass) and attnum > 0
            and not attisdropped
            and attname not in ('company_id', 'id', 'has_documents', 'revision')
            -- When someone changed another column. The application can't write these.
            and attname not in ('usual_price_since', 'usual_vat_since', 'dropped_price')
            -- When it was added, which nobody can write either and never changes.
            and attname <> 'added_at'
            -- Nor these, which Postgres works out.
            and attgenerated = ''
        order by 1";
    let columns: Vec<String> = sqlx::query_scalar(columns)
        .fetch_all(&mut admin)
        .await
        .unwrap();
    assert!(columns.len() >= 12, "{columns:?}");
    // The first document locked some of them.
    let unlock = "set session_replication_role = replica;
        update customers set has_documents = false; update products set has_documents = false;
        set session_replication_role = origin";
    admin.execute(sqlx::raw_sql(unlock)).await.unwrap();
    for (number, column) in (1..).zip(&columns) {
        let [table, name, kind] = column.split(' ').collect::<Vec<_>>()[..] else {
            panic!("{column}")
        };
        let value = match (name, kind) {
            ("kind", _) => "'O'",
            // It can't be there without the category, which comes next.
            ("usual_exemption_code", _) => "'M07', usual_vat_category = 'ISE'",
            ("usual_vat_category", _) => "'NS'",
            (_, "boolean") => "true",
            _ => "'9'",
        };
        let before = columns[..number - 1]
            .iter()
            .filter(|it| it.starts_with(table))
            .count();
        let change = format!("update {table} set {name} = {value}");
        accepted(&mut app, &change).await;
        // The second time, nothing changes.
        accepted(&mut app, &change).await;
        let counted = format!("select from {table} where revision = {}", before + 2);
        accepted(&mut app, &counted).await;
    }
    for table in ["customers", "products"] {
        refused(
            &mut app,
            &format!("update {table} set revision = 1"),
            DENIED,
        )
        .await;
        // Not even whoever could write it. A document only changes the other one.
        let locks = format!("update {table} set has_documents = true, revision = 1");
        let mut owner = server.connect(OWNER).await;
        accepted(&mut owner, &locks).await;
        let kept = format!("select from {table} where has_documents and revision > 3");
        accepted(&mut app, &kept).await;
    }
}

#[tokio::test]
async fn where_a_draft_came_from_never_changes() {
    let server = two_companies().await;
    let mut app = server.connect(APP).await;
    let writer = "update drafts set changed_by = 'u1', changed_by_kind = 'person'";
    accepted(&mut app, writer).await;
    for change in [
        // It would get around the checks of the drafts that are gone.
        "id = '{C}8'",
        "created_at = now()",
        "created_by = 'u2'",
        "created_by_kind = 'service'",
    ] {
        let change = format!("update drafts set {change} where date is null");
        refused(&mut app, &change, "where a draft came from never changes").await;
    }
    // Whoever is signed in is the one who writes it. Without a session, only the owner of the tables does.
    let mut owner = server.connect(OWNER).await;
    let set = of('a', "set local open_fatura.company_id = '{C}1';");
    for wrong in [
        "changed_by = null",
        "changed_by_kind = 'robot'",
        "changed_by = ''",
        "changed_by = repeat('a', 101)",
    ] {
        let change = format!("{set} update drafts set {wrong}");
        let error = run(&mut owner, None, &change).await.unwrap_err();
        assert!(error.contains("drafts_say_who_wrote_them"), "{error}");
    }
    // These aren't moments, and a list couldn't put them in order.
    for column in ["created_at", "changed_at"] {
        let insert = format!(
            "insert into drafts (company_id, id, series_id, {column})
                 values ('{{C}}1', '{{C}}b', '{{C}}3', 'infinity')"
        );
        refused(&mut app, &insert, &format!("drafts_{column}_check")).await;
    }
    // Whoever writes it can't choose the revision.
    accepted(&mut app, "update drafts set revision = 1").await;
    accepted(&mut app, "select from drafts where revision = 3").await;
}

/// The SAF-T header only takes dates from 2000 on, so one document before that would be left out
/// of every file.
#[tokio::test]
async fn documents_have_dates_that_fit_in_saft() {
    let server = two_companies().await;
    let mut owner = server.connect(OWNER).await;
    for day in ["0202-03-10", "1999-12-31", "infinity"] {
        let document = next_document();
        let date = document.replace(
            "'AAAA1111-2', '2026-03-10'",
            &format!("'AAAA1111-2', '{day}'"),
        );
        refused(&mut owner, &date, "documents_date_check").await;
        let line = document.replace("23, '2026-03-10'", &format!("23, '{day}'"));
        refused(&mut owner, &line, "document_lines_tax_point_date_check").await;
    }
}

#[tokio::test]
async fn amounts_keep_every_digit() {
    let server = two_companies().await;
    let mut app = server.connect(APP).await;
    let exact = "0.1234567890123456789012345678";
    let change = format!("update draft_lines set quantity = {exact}");
    accepted(&mut app, &change).await;
    let check = format!("select from draft_lines where quantity::text = '{exact}'");
    accepted(&mut app, &check).await;

    let mut owner = server.connect(OWNER).await;
    let document = next_document();
    for (amounts, check) in [
        // Ten decimal places in all but the total, which is rounded once.
        ("10.0, 2.30, 12.30", "documents_net_check"),
        ("10.00000000001, 2.30, 12.30", "documents_net_check"),
        ("10.00, 2.29999999999, 12.30", "documents_vat_check"),
        ("10.00, 2.30, 12.31", "documents_total"),
        ("10.0024, 2.3025, 12.31", "documents_total"),
        ("10.0025, 2.3025, 12.30", "documents_total"),
        ("10.001, 2.299, 12.300", "documents_total"),
        ("-1.00, 2.30, 1.30", "documents_net_check"),
        ("'NaN', 0.00, 'NaN'", "documents_net_check"),
    ] {
        let changed = document.replace("10.00, 2.30, 12.30", amounts);
        refused(&mut owner, &changed, check).await;
    }
    // Only a document from before can say nothing about how it was rounded.
    for rule in ["null", "false"] {
        let changed = document.replace("true, repeat('a'", &format!("{rule}, repeat('a'"));
        refused(&mut owner, &changed, "documents_are_exact").await;
    }
    for quantity in ["-1", "'NaN'", "'infinity'"] {
        let changed = document.replace("'h', 1, 10", &format!("'h', {quantity}, 10"));
        refused(&mut owner, &changed, "document_lines_quantity_check").await;
    }
}

/// One over everything in this document, which is the second one of [`next_document`].
fn note_over(invoice: &str) -> String {
    invoice
        .replace(
            "'{C}9', '{C}3', 2, 'FT A/2', 'AAAA1111-2'",
            "'{C}a', '{C}4', 1, 'NC A/1', 'AAAA2222-1'",
        )
        .replace("'{C}9'", "'{C}a'")
        .replace(
            "tax_point_date)",
            "tax_point_date, corrects_document_id, corrects_document_number, corrects_line,
             correction_reason, units_returned)",
        )
        .replace(
            "23, '2026-03-10')",
            "23, '2026-03-10', '{C}9', 'FT A/2', 1, 'Engano', true)",
        )
}

/// What corrects a document is always something else.
#[tokio::test]
async fn a_credit_note_does_not_change_the_invoice() {
    let server = two_companies().await;
    let mut owner = server.connect(OWNER).await;
    let invoice = "select (documents.*)::text from documents where number = 1 and company_id::text
        like 'a%' and series_id::text like '%3'";
    let mut admin = server.connect(ADMIN).await;
    let before: String = admin.fetch_one(invoice).await.unwrap().get(0);
    // One that wasn't cancelled, with its rate: a note has the cents that are left at each one.
    let taxes = r#"'[{"tax_region": "PT", "vat_category": "NOR", "vat_percent": "23", "base": "10.00", "vat": "2.30"}]'"#;
    let next = next_document().replace("'[]', 10.00", &format!("{taxes}, 10.00"));
    let (next, _) = next.split_once("insert into cancellations").unwrap();
    accepted(&mut owner, next).await;
    let correction = note_over(next);
    accepted(&mut owner, &correction).await;
    let after: String = admin.fetch_one(invoice).await.unwrap().get(0);
    assert!(before == after);
}

/// No program issues an invoice like this one: it has a value, and doesn't say at which rate. Nothing was credited yet,
/// so that can't be why a note is refused.
#[tokio::test]
async fn an_invoice_without_its_rates_was_not_credited() {
    let server = two_companies().await;
    let mut owner = server.connect(OWNER).await;
    let next = next_document();
    let (next, _) = next.split_once("insert into cancellations").unwrap();
    accepted(&mut owner, next).await;
    let nothing = "'[]', 0.00, 0.00, 0.00";
    let note = note_over(next).replace("'[]', 10.00, 2.30, 12.30", nothing);
    refused(
        &mut owner,
        &note,
        "doesn't take what the ones before it left",
    )
    .await;
}

#[tokio::test]
async fn migrating_again_changes_nothing() {
    let server = two_companies().await;
    let mut owner = server.connect(OWNER).await;
    open_fatura_servidor::migrate(&mut owner).await.unwrap();
    accepted(
        &mut owner,
        "select from documents where number = 1 and document_number ~ '^FT'",
    )
    .await;
}

/// The separation between companies doesn't apply to a superuser.
#[tokio::test]
async fn refuses_accounts_with_too_many_privileges() {
    for (role, change) in [
        (ADMIN, "select"),
        (OWNER, "alter role open_fatura_app bypassrls"),
        (OWNER, "alter role open_fatura_owner superuser"),
    ] {
        let server = Server::empty().await;
        let mut admin = server.connect(ADMIN).await;
        admin.execute(change).await.unwrap();
        let mut connection = server.connect(role).await;
        let error = open_fatura_servidor::migrate(&mut connection)
            .await
            .unwrap_err();
        assert!(
            error.to_string().contains("can't be superusers"),
            "{change}: {error}"
        );
    }
}

/// The keys are of the installation. The application only adds one with the document that it signed, and
/// nobody changes what is there.
#[tokio::test]
async fn nobody_changes_which_key_a_version_is() {
    let server = two_companies().await;
    let hash = |digit: &str| format!("'\\x{}'", digit.repeat(64));
    let mut app = server.connect(APP).await;
    for denied in [
        "select from signing_keys",
        "insert into signing_keys (version) values (9)",
        "update signing_keys set public_key = null",
        "delete from signing_keys",
    ] {
        refused(&mut app, denied, DENIED).await;
    }
    for denied in [
        "select claim_key(9, '\\x00')",
        "select prove_key(9, '\\x00')",
    ] {
        refused(&mut app, denied, "permission denied for function").await;
    }
    let mut owner = server.connect(OWNER).await;
    let new = format!(
        "insert into signing_keys values (8, null), (9, {})",
        hash("a")
    );
    owner.execute(AssertSqlSafe(new)).await.unwrap();
    // The one that nobody knew can be known once. The check says it, and can't change the others.
    let mut checks = server.connect(CHECKS).await;
    for (version, digit) in [(8, "b"), (8, "c"), (9, "c"), (7, "c")] {
        let prove = format!("select prove_key({version}, {})", hash(digit));
        checks.execute(AssertSqlSafe(prove)).await.unwrap();
    }
    let kept =
        "select string_agg(version || left(encode(public_key, 'hex'), 1), ' ' order by version)
        from signing_keys where version in (7, 8, 9)";
    let kept: String = checks.fetch_one(kept).await.unwrap().get(0);
    assert_eq!(kept, "8b 9a");
    for change in [
        format!("update signing_keys set public_key = {}", hash("c")),
        "update signing_keys set public_key = null".into(),
        "update signing_keys set version = version + 10".into(),
        "delete from signing_keys".into(),
        "truncate signing_keys".into(),
    ] {
        assert!(
            owner.execute(AssertSqlSafe(change.clone())).await.is_err(),
            "{change}"
        );
    }
}
