// SPDX-License-Identifier: AGPL-3.0-or-later
//! What whoever runs the installation does with a command.
#![allow(clippy::unwrap_used)]

mod common;

use common::{ADMIN, DETAILS, OWNER, Server};
use open_fatura_servidor::{
    AccessError, CompanyDetails, Created, NewSeries, ProblemCode, SeriesError, check_administrator,
    check_company, check_series, create_company, create_company_once, create_series,
};
use sqlx::Executor;
use uuid::Uuid;

/// An installation can have another default. Then whoever waited would only see what was there before.
const OTHER_DEFAULT: &str = "set default_transaction_isolation = 'repeatable read'";

/// Both ask at the same time, such as when the first one seems to have stopped.
#[tokio::test]
async fn a_company_is_created_once() {
    let server = Server::new().await;
    // Each time in a database of its own. In the last ones, they ask for different companies.
    for time in 0..6 {
        let database = &format!("time_{time}");
        server.another_database(database).await;
        let mut one = server.connect_to(database, OWNER).await;
        let mut two = server.connect_to(database, OWNER).await;
        let nif = "599999993";
        let other = if time < 3 { nif } else { "599999990" };
        for connection in [&mut one, &mut two] {
            connection.execute(OTHER_DEFAULT).await.unwrap();
        }
        let (one, two) = tokio::join!(
            create_company_once(&mut one, nif, DETAILS, "sole_trader", "chefe", "Chefe"),
            create_company_once(&mut two, other, DETAILS, "sole_trader", "chefe", "Chefe"),
        );
        let new = [&one, &two].map(|it| matches!(it, Ok(Created::New(..))));
        let there = [&one, &two].map(|it| match it {
            Ok(Created::AlreadyThere(company)) => [nif, other].contains(&company.nif.as_str()),
            _ => false,
        });
        assert_eq!(new.iter().filter(|it| **it).count(), 1);
        assert_eq!(there.iter().filter(|it| **it).count(), 1);
        let mut owner = server.connect_to(database, OWNER).await;
        let companies = open_fatura_servidor::list_companies(&mut owner).await;
        assert_eq!(companies.unwrap().len(), 1);
    }
}

/// The AT doesn't accept shared tables (docs/duvidas-at.md, 4.4). Not even the owner of the tables gets a second
/// company in, with the function or without it.
#[tokio::test]
async fn a_database_has_only_one_company() {
    let server = Server::new().await;
    let mut owner = server.connect(OWNER).await;
    let first = create_company(&mut owner, "599999993", DETAILS, "chefe", "Chefe").await;
    let (first, _) = first.unwrap();
    for nif in ["599999993", "599999990"] {
        let second = create_company(&mut owner, nif, DETAILS, "chefe", "Chefe").await;
        assert!(matches!(second, Err(AccessError::AnotherCompany)));
    }
    let mut admin = server.connect(ADMIN).await;
    let by_hand = "insert into companies (nif, name, address, city, postal_code)
                   values ('599999990', 'Outra', 'Rua', 'Lisboa', '1000-001')";
    let refused = admin.execute(by_hand).await.unwrap_err();
    let refused = refused.into_database_error().unwrap();
    assert_eq!(refused.constraint(), Some("only_one_company"));
    let companies = open_fatura_servidor::list_companies(&mut owner).await;
    let companies: Vec<Uuid> = companies.unwrap().iter().map(|it| it.company).collect();
    assert_eq!(companies, [first]);
}

/// The tables have the last word, so this can never take what they refuse.
#[tokio::test]
async fn what_the_tables_refuse_is_refused_before() {
    let server = Server::new().await;
    server.let_companies_share().await;
    let mut owner = server.connect(OWNER).await;
    let zone = |time_zone| CompanyDetails {
        time_zone,
        ..DETAILS
    };
    let long = "a".repeat(31);
    for (nif, details, user_code, name) in [
        ("599999993", DETAILS, "chefe", "Chefe"),
        ("599999993", zone("Atlantic/Madeira"), "A.b_c@d-1", "Chefe"),
        ("599999993", zone("Atlantic/Azores"), &long[..30], "Chefe"),
        ("59999999", DETAILS, "chefe", "Chefe"),
        ("5999999930", DETAILS, "chefe", "Chefe"),
        ("099999993", DETAILS, "chefe", "Chefe"),
        ("59999999\u{663}", DETAILS, "chefe", "Chefe"),
        ("599999993\n", DETAILS, "chefe", "Chefe"),
        ("", DETAILS, "chefe", "Chefe"),
        ("599999993", zone("Europe/Madrid"), "chefe", "Chefe"),
        ("599999993", zone("Portugal"), "chefe", "Chefe"),
        ("599999993", DETAILS, &long, "Chefe"),
        ("599999993", DETAILS, "", "Chefe"),
        ("599999993", DETAILS, "chéfe", "Chefe"),
        ("599999993", DETAILS, "o chefe", "Chefe"),
        ("599999993", DETAILS, "chefe", ""),
        ("599999993", DETAILS, "chefe", " \t"),
        ("599999993", DETAILS, "chefe", "Che\0fe"),
    ] {
        let mut problems = check_company(nif, details);
        problems.extend(check_administrator(user_code, name));
        // Straight to the tables, because `create_company` looks at the same things first.
        let created = sqlx::query("select create_company($1, $2, $3, $4, $5, $6, $7, $8, $9)")
            .bind(nif)
            .bind(details.name)
            .bind(details.address)
            .bind(details.city)
            .bind(details.postal_code)
            .bind(details.time_zone)
            .bind(Uuid::new_v4().as_bytes().repeat(2))
            .bind(user_code)
            .bind(name)
            .execute(&mut owner)
            .await;
        assert_eq!(problems.is_empty(), created.is_ok(), "{problems:?}");
        let created = create_company(&mut owner, nif, details, user_code, name).await;
        assert_eq!(problems.is_empty(), created.is_ok(), "{problems:?}");
    }
}

/// Without a code of the AT, each one gets the next number.
#[tokio::test]
async fn two_series_at_once_are_both_created() {
    let server = Server::new().await;
    let (mut one, mut two) = (server.connect(OWNER).await, server.connect(OWNER).await);
    let created = create_company(&mut one, "599999993", DETAILS, "chefe", "Chefe").await;
    let (company, _) = created.unwrap();
    for connection in [&mut one, &mut two] {
        connection.execute(OTHER_DEFAULT).await.unwrap();
    }
    for time in 0..5 {
        let codes = [format!("A{time}"), format!("B{time}")];
        let series = codes.each_ref().map(|code| NewSeries {
            kind: "FT",
            code,
            validation_code: None,
            cash_vat: false,
            recovers_year: None,
        });
        let (first, second) = tokio::join!(
            create_series(&mut one, company, series[0]),
            create_series(&mut two, company, series[1]),
        );
        assert!(first.is_ok() && second.is_ok(), "{first:?} {second:?}");
    }
}

/// Such as when the answer got lost. With a code of the AT, more than one rule of the table refuses it, and the one
/// about that code would say that the mistake is there.
#[tokio::test]
async fn a_series_asked_again_already_exists() {
    let server = Server::new().await;
    let mut owner = server.connect(OWNER).await;
    let created = create_company(&mut owner, "599999993", DETAILS, "chefe", "Chefe").await;
    let (company, _) = created.unwrap();
    let series = NewSeries {
        kind: "FT",
        code: "2026A",
        validation_code: Some("ABCD1234"),
        cash_vat: false,
        recovers_year: None,
    };
    create_series(&mut owner, company, series).await.unwrap();
    for code in ["2026A", "2026a"] {
        let again = NewSeries { code, ..series };
        let again = create_series(&mut owner, company, again).await;
        assert!(matches!(again, Err(SeriesError::CodeTaken)), "{again:?}");
    }
    let other = NewSeries {
        code: "2026B",
        ..series
    };
    let other = create_series(&mut owner, company, other).await;
    assert!(
        matches!(other, Err(SeriesError::ValidationCodeTaken)),
        "{other:?}"
    );
}

/// These the tables take, and then no invoice could be issued or exported.
#[test]
fn a_company_has_everything_that_an_invoice_needs() {
    let problems = |details| {
        let problems = check_company("599999993", details);
        let problems = problems.into_iter().map(|it| (it.field.unwrap(), it.code));
        problems.collect::<Vec<_>>()
    };
    let long = "a".repeat(211);
    let blank = CompanyDetails {
        name: "",
        address: " ",
        city: "\u{200b}",
        postal_code: "",
        ..DETAILS
    };
    let fields = ["name", "address", "city", "postal_code"];
    assert_eq!(
        problems(blank),
        fields.map(|it| (it, ProblemCode::Required))
    );
    let too_long = CompanyDetails {
        name: &long[..101],
        address: &long,
        city: &long[..51],
        postal_code: &long[..9],
        ..DETAILS
    };
    assert_eq!(
        problems(too_long),
        fields.map(|it| (it, ProblemCode::TooLong))
    );
    let most = CompanyDetails {
        name: &long[..100],
        address: &long[..210],
        city: &long[..50],
        postal_code: &long[..8],
        ..DETAILS
    };
    assert_eq!(problems(most), []);
    let odd = CompanyDetails {
        name: "Loja 😀",
        ..DETAILS
    };
    assert_eq!(problems(odd), [("name", ProblemCode::CannotPrint)]);
}

/// The tables have the last word here too.
#[tokio::test]
async fn a_wrong_series_is_refused_before() {
    let server = Server::new().await;
    let mut owner = server.connect(OWNER).await;
    let created = create_company(&mut owner, "599999993", DETAILS, "chefe", "Chefe").await;
    let (company, _) = created.unwrap();
    let (long, longest) = ("a".repeat(36), "Z".repeat(51));
    for (kind, code, validation_code) in [
        ("FT", "A", None),
        ("NC", "2026.A-b_1", Some("ABCD1234")),
        ("ND", &long[..35], Some("ABCD12345")),
        ("XX", "B", None),
        ("", "B", None),
        ("FT", "", None),
        ("FT", &long, None),
        ("FT", "AT1", None),
        ("FT", "at1", None),
        ("FT", "B ", None),
        ("FT", "B/1", None),
        ("FT", "B.", None),
        ("FT", "É", None),
        ("FT", "C", Some("ABCD123")),
        ("FT", "C", Some("ABCD-1234")),
        ("FT", "C", Some("")),
        ("FT", "D", Some(&longest[..50])),
        ("FT", "E", Some(&longest)),
    ] {
        let series = NewSeries {
            kind,
            code,
            validation_code,
            cash_vat: false,
            recovers_year: None,
        };
        let problems = check_series(series);
        let created = create_series(&mut owner, company, series).await;
        assert_eq!(problems.is_empty(), created.is_ok(), "{series:?}");
    }
    // The tables take these, which would look like the ones that the program makes.
    for given in ["FORMACAO", "FORMACAOFT2", "formacao1234"] {
        let series = NewSeries {
            kind: "FT",
            code: "A",
            validation_code: Some(given),
            cash_vat: false,
            recovers_year: None,
        };
        let problems = check_series(series).into_iter().map(|it| it.field);
        assert_eq!(problems.collect::<Vec<_>>(), [Some("validation_code")]);
    }
    // Receipts, but not in the cash accounting scheme.
    for (cash_vat, expected) in [(false, vec![]), (true, vec![Some("cash_vat")])] {
        let series = NewSeries {
            kind: "RG",
            code: "R",
            validation_code: None,
            cash_vat,
            recovers_year: None,
        };
        let problems = check_series(series).into_iter().map(|it| it.field);
        assert_eq!(problems.collect::<Vec<_>>(), expected);
        let created = create_series(&mut owner, company, series).await;
        assert_eq!(created.is_ok(), !cash_vat, "{created:?}");
    }
    // Only invoices come back from their duplicates for now.
    for (kind, expected) in [
        ("FT", vec![]),
        ("FR", vec![Some("recovers_year")]),
        ("NC", vec![Some("recovers_year")]),
    ] {
        let series = NewSeries {
            kind,
            code: "D",
            validation_code: None,
            cash_vat: false,
            recovers_year: Some(2026),
        };
        let problems = check_series(series).into_iter().map(|it| it.field);
        assert_eq!(problems.collect::<Vec<_>>(), expected);
    }
    // The tables take a simplified invoice, and nobody can issue one yet.
    for (kind, problems) in [("FS", 1), ("FR", 0)] {
        let series = NewSeries {
            kind,
            code: "A",
            validation_code: None,
            cash_vat: false,
            recovers_year: None,
        };
        assert_eq!(check_series(series).len(), problems);
    }
}
