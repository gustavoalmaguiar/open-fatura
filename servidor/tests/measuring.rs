// SPDX-License-Identifier: AGPL-3.0-or-later
//! Not tests. `scripts/measure-export.py` runs them to fill in the times in docs/base-de-dados.md.
#![allow(clippy::unwrap_used)]

mod common;

use common::{ADMIN, APP, CHECKS, Company, producer, setup};
use open_fatura_motor::PublicKey;
use open_fatura_servidor::{Checker, ExportRequest, Issuer, Keys, Period, Session, SigningProgram};
use sqlx::Executor;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use std::env::var;
use std::fs;
use std::io::Read;
use std::path::Path;
use std::sync::Arc;
use std::time::Instant;
use tokio::task::JoinSet;

const SERIES: usize = 20;
const CUSTOMERS: usize = 2000;

/// Issues many documents in 2025, cancels some, and leaves the server on until its input ends.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "only runs inside scripts/measure-export.py"]
async fn prepare() {
    let Ok(folder) = var("MEASURE_FOLDER") else {
        return;
    };
    let each = var("MEASURE_DOCUMENTS").unwrap().parse::<usize>().unwrap() / SERIES;
    let mut it = setup().await;
    let company = Company::another(&it.server, SERIES).await;
    let customers = format!(
        "insert into customers (company_id, code, nif, name, address, city, postal_code, country)
             select id, 'N' || n, '599999993', 'Cliente ' || n, 'Rua ' || n, 'Porto', '4000-001',
                 'PT'
             from companies, generate_series(1, {CUSTOMERS}) n"
    );
    company.run(&mut it.app, &customers).await.unwrap();
    let mut tasks = JoinSet::new();
    for series in 0..SERIES {
        let (company, issuer) = (company.clone(), Arc::clone(&it.issuer));
        let mut app = it.server.connect(APP).await;
        tasks.spawn(async move {
            for number in 0..each {
                let draft = company.draft_in(&mut app, series).await;
                let month = number * 12 / each + 1;
                let customer = (number * 7 + series) % CUSTOMERS + 1;
                let change = format!(
                    "update drafts set date = '2025-{month:02}-15', customer_id = (
                         select id from customers
                         where company_id = current_company() and code = 'N{customer}'
                     )
                     where company_id = current_company() and id = '{draft}'"
                );
                company.run(&mut app, &change).await.unwrap();
                company.issue(&issuer, draft).await.unwrap();
                if number % 20 == 0 {
                    company.cancel(&issuer, draft, "Engano").await.unwrap();
                }
            }
        });
    }
    tasks.join_all().await;
    let mut admin = it.server.connect(ADMIN).await;
    admin.execute("vacuum analyze").await.unwrap();
    let key = it.signing.private_key().with_file_name("public-key.txt");
    let folder = Path::new(&folder);
    fs::copy(key, folder.join("public-key.txt")).unwrap();
    let facts = [
        it.server.folder().display().to_string(),
        company.id.to_string(),
        company.chefe.expose(),
    ];
    fs::write(folder.join("facts.part"), facts.join("\n")).unwrap();
    // Whoever waits for it only sees it whole.
    fs::rename(folder.join("facts.part"), folder.join("facts")).unwrap();
    std::io::stdin().read_to_end(&mut Vec::new()).unwrap();
}

/// Checks the company, or exports a year or a month, in a process of its own.
#[tokio::test]
#[ignore = "only runs inside scripts/measure-export.py"]
async fn measure() {
    let Ok(folder) = var("MEASURE_FOLDER") else {
        return;
    };
    let folder = Path::new(&folder);
    let facts = fs::read_to_string(folder.join("facts")).unwrap();
    let [server, company, session] = facts.lines().collect::<Vec<_>>()[..] else {
        panic!("facts");
    };
    let company = company.parse().unwrap();
    let session = Session::parse(session).unwrap();
    let verifies = var("MEASURE").unwrap() == "verify";
    let options = PgConnectOptions::new_without_pgpass()
        .socket(server)
        .username(if verifies { CHECKS } else { APP })
        .database("open_fatura");
    let pool = PgPoolOptions::new().max_connections(2);
    let pool = pool.connect_with(options).await.unwrap();
    let key = fs::read_to_string(folder.join("public-key.txt")).unwrap();
    let keys = Keys::from([(1, PublicKey::from_pem(&key).unwrap())]);
    // Nothing is signed here.
    let signer = SigningProgram::new(folder.join("nobody"));
    let (issuer, checker) = if verifies {
        (None, Some(Checker::new(pool, keys).await.unwrap()))
    } else {
        let issuer = Issuer::new(pool, keys, signer, producer()).await;
        (Some(issuer.unwrap()), None)
    };
    let period = match var("MEASURE").unwrap().as_str() {
        "verify" => None,
        "month" => Some(Period::Month {
            year: 2025,
            month: 6,
        }),
        _ => Some(Period::Year(2025)),
    };
    let path = folder.join("saft.xml");
    let start = Instant::now();
    let documents = if let Some(period) = period {
        let request = ExportRequest {
            company,
            session: &session,
            period,
            path: &path,
        };
        issuer
            .unwrap()
            .export_saft(request)
            .await
            .unwrap()
            .documents
    } else {
        assert!(checker.unwrap().verify(company).await.unwrap().is_empty());
        0
    };
    let seconds = start.elapsed().as_secs_f64();
    fs::write(folder.join("result"), format!("{seconds} {documents}")).unwrap();
}
