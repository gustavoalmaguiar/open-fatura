// SPDX-License-Identifier: AGPL-3.0-or-later
//! Documents that were issued before each migration have to stay as they were. This doesn't use the
//! code of the application to issue them, because it changes with the migrations.
#![allow(clippy::unwrap_used)]

mod common;

use common::{APP, Company, OWNER, Server, Signing, issuer};
use open_fatura_assinatura::{SignRequest, Signer};
use sha2::{Digest, Sha256};
use sqlx::migrate::{Migration, MigrationType, Migrator};
use sqlx::{AssertSqlSafe, Executor, Row, SqlSafeStr};
use uuid::Uuid;

/// A document as the first version of the application wrote it. The content hash is the SHA-256 of
/// this text, so not even a space can change.
const DOCUMENT: &str = r#"{"company_id":"{company}","id":"{id}","series_id":"{series}","number":{number},"document_number":"FT A/{number}","atcud":"AAAAAAAA-{number}","date":"{date}","system_entry_date":"{time}","saved_at":{saved_at},"user_code":"ana","cash_vat":false,"issuer_nif":"599999993","issuer_name":"Produtor de Exemplo","issuer_address":"Rua do Exemplo","issuer_city":"Lisboa","issuer_postal_code":"1000-001","customer_id":"{customer}","customer_code":"C1","customer_nif":"599999993","customer_name":"Cliente de Exemplo","customer_address":"Rua Um","customer_city":"Porto","customer_postal_code":"4000-001","customer_country":"PT","taxes":[{"tax_region":"PT","vat_category":"NOR","vat_percent":"23","base":"15.02","vat":"3.45"},{"tax_region":"PT","vat_category":"ISE","vat_percent":"0","base":"90.00","vat":"0.00"}],"net":"105.02","vat":"3.45","gross":"108.47","signature":"{signature}","key_version":1,"lines":[{"line_number":1,"product_id":"{product}","product_code":"P1","product_kind":"S","product_description":"Consultoria","description":"Consultoria","unit":"h","quantity":"1.50","unit_price":"10.01","discount_percent":"0","tax_region":"PT","vat_category":"NOR","vat_percent":"23","exemption_code":null,"exemption_mention":null,"tax_point_date":"{date}"},{"line_number":2,"product_id":"{product}","product_code":"P1","product_kind":"S","product_description":"Consultoria","description":"Reuniões","unit":"h","quantity":"2","unit_price":"50","discount_percent":"10","tax_region":"PT","vat_category":"ISE","vat_percent":"0","exemption_code":"M07","exemption_mention":"Isento artigo 9.º do CIVA","tax_point_date":"{date}"}]}"#;

/// The local time and the seconds since 1970 of the current transaction.
const NOW: &str = "select to_char(now() at time zone 'Europe/Lisbon', 'YYYY-MM-DD\"T\"HH24:MI:SS')
    || ' ' || floor(extract(epoch from now()))";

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
    ]
    .map(|(version, name, sql)| {
        Migration::new(version, name.into(), MigrationType::Simple, sql, false)
    });
    let mut owner = server.connect(OWNER).await;
    let migrator = Migrator::with_migrations(migrations[..count].to_vec());
    migrator.run(&mut owner).await.unwrap();
}

#[tokio::test]
async fn documents_from_before_cancelling_are_still_intact() {
    documents_are_still_intact(2).await;
}

#[tokio::test]
async fn documents_from_before_notes_are_still_intact() {
    documents_are_still_intact(3).await;
}

fn sha256(text: &str) -> String {
    let hash = Sha256::digest(text);
    hash.iter().map(|byte| format!("{byte:02x}")).collect()
}

async fn documents_are_still_intact(migrations: usize) {
    let server = Server::empty().await;
    first_tables(&server, migrations).await;
    let signing = Signing::start(&server);
    let signer = Signer::load(&signing.private_key(), 1).unwrap();
    let mut app = server.connect(APP).await;
    let company = Company::new(&mut app, 1).await;
    let mut previous_signature = None;
    let mut drafts: Vec<Uuid> = Vec::new();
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

    let mut owner = server.connect(OWNER).await;
    open_fatura_servidor::migrate(&mut owner).await.unwrap();
    owner.execute("analyze").await.unwrap();
    let issuer = issuer(&server, signing.key(), signing.program()).await;
    let problems = issuer.verify(company.id).await.unwrap();
    assert_eq!(problems, Vec::<String>::new());
    for (number, draft) in (1..).zip(&drafts) {
        let document = company.issue(&issuer, *draft).await.unwrap();
        assert_eq!(document.number, number);
    }
    let request = company.request(drafts[0], "");
    let first = issuer.issue(request).await.unwrap();
    assert_eq!(first.cancellation.is_some(), migrations > 2);
    // The series goes on, and the old documents can be corrected and cancelled.
    let draft = company.draft(&mut app).await;
    let next = company.issue(&issuer, draft).await.unwrap();
    assert_eq!(next.document_number, "FT A/4");
    let cancelled = company.cancel(&issuer, drafts[1], "Engano").await;
    assert_eq!(cancelled.unwrap().document_id, drafts[1]);
    let notes = company.add_series(&mut app, "NC", "N").await;
    let lines = [(1, "1.50", "10.01"), (2, "2", "45")];
    let note = company.note(&mut app, notes, drafts[2], &lines).await;
    let note = company.issue(&issuer, note).await.unwrap();
    assert_eq!(note.gross, "108.47");
    let problems = issuer.verify(company.id).await.unwrap();
    assert_eq!(problems, Vec::<String>::new());
}
