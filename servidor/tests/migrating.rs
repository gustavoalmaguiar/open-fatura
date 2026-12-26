// SPDX-License-Identifier: AGPL-3.0-or-later
//! Documents that were issued before each migration have to stay as they were. This doesn't use the
//! code of the application to issue them, because it changes with the migrations.
#![allow(clippy::unwrap_used)]

mod common;

use common::{APP, Company, OWNER, Server, Signing, issuer};
use open_fatura_assinatura::{SignRequest, Signer};
use sha2::{Digest, Sha256};
use sqlx::migrate::{Migration, MigrationType, Migrator};
use sqlx::{Executor, SqlSafeStr};
use uuid::Uuid;

/// A document as the first version of the application wrote it. The content hash is the SHA-256 of
/// this text, so not even a space can change.
const DOCUMENT: &str = r#"{"company_id":"{company}","id":"{id}","series_id":"{series}","number":{number},"document_number":"FT A/{number}","atcud":"AAAAAAAA-{number}","date":"{date}","system_entry_date":"{time}","saved_at":{saved_at},"user_code":"ana","cash_vat":false,"issuer_nif":"599999993","issuer_name":"Produtor de Exemplo","issuer_address":"Rua do Exemplo","issuer_city":"Lisboa","issuer_postal_code":"1000-001","customer_id":"{customer}","customer_code":"C1","customer_nif":"599999993","customer_name":"Cliente de Exemplo","customer_address":"Rua Um","customer_city":"Porto","customer_postal_code":"4000-001","customer_country":"PT","taxes":[{"tax_region":"PT","vat_category":"NOR","vat_percent":"23","base":"105.02","vat":"24.15"}],"net":"105.02","vat":"24.15","gross":"129.17","signature":"{signature}","key_version":1,"lines":[{"line_number":1,"product_id":"{product}","product_code":"P1","product_kind":"S","product_description":"Consultoria","description":"Consultoria","unit":"h","quantity":"1.50","unit_price":"10.01","discount_percent":"0","tax_region":"PT","vat_category":"NOR","vat_percent":"23","exemption_code":null,"exemption_mention":null,"tax_point_date":"{date}"},{"line_number":2,"product_id":"{product}","product_code":"P1","product_kind":"S","product_description":"Consultoria","description":"Reuniões","unit":"h","quantity":"2","unit_price":"50","discount_percent":"10","tax_region":"PT","vat_category":"ISE","vat_percent":"0","exemption_code":"M07","exemption_mention":"Isento artigo 9.º do CIVA","tax_point_date":"{date}"}]}"#;

/// The tables before there were cancellations and corrections.
async fn first_tables(server: &Server) {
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
    ]
    .map(|(version, name, sql)| {
        Migration::new(version, name.into(), MigrationType::Simple, sql, false)
    });
    let mut owner = server.connect(OWNER).await;
    let migrator = Migrator::with_migrations(migrations.into());
    migrator.run(&mut owner).await.unwrap();
}

#[tokio::test]
async fn documents_from_before_the_migrations_are_still_intact() {
    let server = Server::empty().await;
    first_tables(&server).await;
    let signing = Signing::start(&server);
    let signer = Signer::load(&signing.private_key(), 1).unwrap();
    let mut app = server.connect(APP).await;
    let company = Company::new(&mut app, 1).await;
    let mut previous_signature = None;
    let mut drafts: Vec<Uuid> = Vec::new();
    for number in 1..=3 {
        let draft = company.draft(&mut app).await;
        let now = "select to_char(now() at time zone 'Europe/Lisbon', 'YYYY-MM-DD\"T\"HH24:MI:SS')
            || ' ' || floor(extract(epoch from now()))";
        let now: String = company.get(&mut app, now).await;
        let (time, saved_at) = now.split_once(' ').unwrap();
        let signature = signer
            .sign(&SignRequest {
                date: time[..10].into(),
                system_entry_date: time.into(),
                number: format!("FT A/{number}"),
                gross: "129.17".into(),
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
        let hash = Sha256::digest(&document);
        let hash: String = hash.iter().map(|byte| format!("{byte:02x}")).collect();
        // The time belongs to this transaction, so it's not the one above if a second went by.
        let save = format!(
            "do $$ begin
                 perform pg_sleep_until(to_timestamp({saved_at}));
                 perform issue_document('{document}'::jsonb || '{{\"content_hash\": \"{hash}\"}}');
             end $$"
        );
        let saved = company.run(&mut app, &save).await;
        if let Err(error) = saved {
            panic!("{number}: {error}");
        }
        previous_signature = Some(signature);
        drafts.push(draft);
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
    // The series goes on, and the old documents can be cancelled.
    let draft = company.draft(&mut app).await;
    let next = company.issue(&issuer, draft).await.unwrap();
    assert_eq!(next.document_number, "FT A/4");
    let cancelled = company.cancel(&issuer, drafts[1], "Engano").await;
    assert_eq!(cancelled.unwrap().document_id, drafts[1]);
    let problems = issuer.verify(company.id).await.unwrap();
    assert_eq!(problems, Vec::<String>::new());
}
