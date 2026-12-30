// SPDX-License-Identifier: AGPL-3.0-or-later
//! Customers and products, as screens and other programs save them.
#![allow(clippy::unwrap_used)]

mod common;

use common::{ADMIN, APP, Company, NAMELESS, OWNER, PERSON_NIF, Setup, message, setup};
use open_fatura_servidor::{
    Access, AccessError, CustomerContent, FieldProblem, Found, IssueError, ProductContent,
    RecordError, SavedCustomer, SavedProduct, SessionLimits, UsualTerms,
};
use sqlx::{AssertSqlSafe, Executor};
use std::sync::Arc;
use std::time::Duration;
use tokio::task::JoinSet;
use tokio::time::{sleep, timeout};
use uuid::Uuid;

/// The one of `Company::new`, with another code.
fn customer(code: &str) -> CustomerContent {
    CustomerContent {
        code: Some(code.into()),
        nif: Some("599999993".into()),
        name: Some("Cliente de Exemplo".into()),
        address: Some("Rua Um".into()),
        city: Some("Porto".into()),
        postal_code: Some("4000-001".into()),
        country: Some("PT".into()),
        is_taxable_person: Some(None),
    }
}

fn product(code: &str) -> ProductContent {
    ProductContent {
        code: Some(code.into()),
        kind: "S".into(),
        description: "Consultoria".into(),
        unit: "h".into(),
        usual: Some(UsualTerms::default()),
    }
}

async fn create(it: &Setup, id: Uuid, content: &CustomerContent) -> CustomerResult {
    let company = it.company.id;
    it.issuer
        .create_customer(company, &it.company.ana, id, content)
        .await
}

/// The revision that is there now, or 1 if there is no such record.
async fn revision(it: &Setup, table: &str, id: Uuid) -> i64 {
    let mut admin = it.server.connect(ADMIN).await;
    let sql = format!("select revision from {table} where id = '{id}'");
    let found = sqlx::query_scalar(AssertSqlSafe(sql));
    found.fetch_optional(&mut admin).await.unwrap().unwrap_or(1)
}

/// Changes a customer that someone just read.
async fn change(it: &Setup, id: Uuid, content: &CustomerContent) -> CustomerResult {
    let revision = revision(it, "customers", id).await;
    change_from(it, id, revision, content).await
}

async fn change_from(
    it: &Setup,
    id: Uuid,
    revision: i64,
    content: &CustomerContent,
) -> CustomerResult {
    let company = it.company.id;
    it.issuer
        .change_customer(company, &it.company.ana, id, revision, content)
        .await
}

async fn change_product(it: &Setup, id: Uuid, content: &ProductContent) -> ProductResult {
    let revision = revision(it, "products", id).await;
    change_product_from(it, id, revision, content).await
}

async fn change_product_from(
    it: &Setup,
    id: Uuid,
    revision: i64,
    content: &ProductContent,
) -> ProductResult {
    let company = it.company.id;
    it.issuer
        .change_product(company, &it.company.ana, id, revision, content)
        .await
}

type CustomerResult = Result<SavedCustomer, RecordError<SavedCustomer>>;
type ProductResult = Result<SavedProduct, RecordError<SavedProduct>>;

fn told(problems: &[FieldProblem]) -> Vec<(&'static str, &'static str)> {
    problems
        .iter()
        .map(|it| (it.code.code(), it.field.unwrap()))
        .collect()
}

fn problems<T: std::fmt::Debug>(
    result: Result<T, RecordError<T>>,
) -> Vec<(&'static str, &'static str)> {
    match result {
        Err(RecordError::Invalid(problems)) => told(&problems),
        result => panic!("{result:?}"),
    }
}

#[tokio::test]
async fn creates_and_changes_a_customer() {
    let it = setup().await;
    let id = Uuid::now_v7();
    let first = create(&it, id, &customer("C2")).await.unwrap();
    assert_eq!((first.id, first.has_documents), (id, false));
    assert_eq!(first.content, customer("C2"));
    assert_eq!(first.warnings, []);
    // The answer got lost.
    assert_eq!(create(&it, id, &customer("C2")).await.unwrap(), first);
    let result = create(&it, id, &customer("C3")).await;
    assert!(matches!(result, Err(RecordError::Changed(saved)) if *saved == first));
    let taken = [("taken", "code")];
    let other = Uuid::now_v7();
    assert_eq!(problems(create(&it, other, &customer("C1")).await), taken);
    assert_eq!(problems(change(&it, id, &customer("C1")).await), taken);

    let moved = CustomerContent {
        nif: None,
        address: Some("Rua Nova".into()),
        ..customer("C3")
    };
    let saved = change(&it, id, &moved).await.unwrap();
    assert_eq!(saved.content, moved);
    let result = change(&it, other, &moved).await;
    assert!(matches!(
        result,
        Err(RecordError::Other(IssueError::NotFound))
    ));
}

#[tokio::test]
async fn creates_and_changes_a_product() {
    let mut it = setup().await;
    let (company, id) = (it.company.id, Uuid::now_v7());
    let content = product("P2");
    let create = async |id: Uuid, content: &ProductContent| -> ProductResult {
        it.issuer
            .create_product(company, &it.company.ana, id, content)
            .await
    };
    let first = create(id, &content).await.unwrap();
    assert_eq!(first.content, content);
    assert_eq!(create(id, &content).await.unwrap(), first);
    let result = create(id, &product("P3")).await;
    assert!(matches!(result, Err(RecordError::Changed(saved)) if *saved == first));
    let taken = [("taken", "code")];
    let other = Uuid::now_v7();
    assert_eq!(problems(create(other, &product("P1")).await), taken);
    let nothing = ProductContent {
        code: Some(String::new()),
        kind: "X".into(),
        description: "A".into(),
        unit: "a".repeat(21),
        usual: None,
    };
    assert_eq!(
        problems(create(other, &nothing).await),
        [
            ("required", "code"),
            ("invalid", "kind"),
            ("too_short", "description"),
            ("too_long", "unit"),
        ]
    );
    // Whoever explains it says how many characters it needs.
    let Err(RecordError::Invalid(found)) = create(other, &nothing).await else {
        panic!("it was saved");
    };
    let values: Vec<_> = found.iter().map(|it| it.value.as_deref()).collect();
    assert_eq!(values, [None, None, Some("2"), None]);

    // Despacho n.º 8632/2014, 3.3.5: after the first document, the description is locked.
    it.issue().await;
    let change = async |id: Uuid, content: &ProductContent| change_product(&it, id, content).await;
    assert_eq!(problems(change(id, &product("P1")).await), taken);
    let id = it.company.product;
    let other_unit = ProductContent {
        unit: "dia".into(),
        kind: "O".into(),
        ..product("P1")
    };
    let saved = change(id, &other_unit).await.unwrap();
    assert!(saved.has_documents);
    assert_eq!(saved.content, other_unit);
    let locked = [("has_documents", "code")];
    assert_eq!(problems(change(id, &product("P9")).await), locked);
    let renamed = ProductContent {
        description: "Outra".into(),
        ..other_unit
    };
    let locked = [("has_documents", "description")];
    assert_eq!(problems(change(id, &renamed).await), locked);
}

/// Whoever writes an invoice in a hurry doesn't have to think of a code.
#[tokio::test]
async fn the_server_chooses_the_codes_that_nobody_wrote() {
    let mut it = setup().await;
    let company = it.company.id;
    let nameless = CustomerContent {
        code: None,
        ..customer("")
    };
    let code = |saved: &SavedCustomer| saved.content.code.clone().unwrap();
    let id = Uuid::now_v7();
    let first = create(&it, id, &nameless).await.unwrap();
    assert_eq!(code(&first), "1");
    // The answer got lost.
    assert_eq!(create(&it, id, &nameless).await.unwrap(), first);
    let other = CustomerContent {
        name: Some("Outro".into()),
        ..nameless.clone()
    };
    let result = create(&it, id, &other).await;
    assert!(matches!(result, Err(RecordError::Changed(saved)) if *saved == first));
    // It counts by itself, and only skips the ones that someone wrote. Some of them have the size of a
    // NIF, which could be the one of another person.
    for written in [
        "3",
        "7",
        "0001",
        "X100",
        "41",
        "599999993",
        "999999990",
        "999999999",
        "9999999999",
    ] {
        let written = create(&it, Uuid::now_v7(), &customer(written)).await;
        assert!(written.is_ok());
    }
    for expected in ["2", "4"] {
        let next = create(&it, Uuid::now_v7(), &nameless).await.unwrap();
        assert_eq!(code(&next), expected);
    }
    // Neither does it give one again.
    let gone = "delete from customers where code = '4'";
    assert_eq!(it.company.run(&mut it.app, gone).await.unwrap(), 1);
    // Changing something else leaves it as it is.
    let changed = change(&it, id, &other).await.unwrap();
    assert_eq!(
        (code(&changed).as_str(), changed.content.name.as_deref()),
        ("1", Some("Outro"))
    );

    // Many at the same time never get the same one.
    let mut writers = JoinSet::new();
    for _ in 0..8 {
        let (issuer, content) = (Arc::clone(&it.issuer), nameless.clone());
        let ana = it.company.ana.clone();
        writers.spawn(async move {
            let id = Uuid::now_v7();
            issuer.create_customer(company, &ana, id, &content).await
        });
    }
    let mut codes: Vec<u32> = writers
        .join_all()
        .await
        .into_iter()
        .map(|saved| saved.unwrap().content.code.unwrap().parse().unwrap())
        .collect();
    codes.sort_unstable();
    assert_eq!(codes, [5, 6, 8, 9, 10, 11, 12, 13]);
    // Another program can have numbered all of them.
    for code in 14..=30 {
        let written = customer(&code.to_string());
        assert!(create(&it, Uuid::now_v7(), &written).await.is_ok());
    }
    let next = create(&it, Uuid::now_v7(), &nameless).await.unwrap();
    assert_eq!(code(&next), "31");

    let nameless = ProductContent {
        code: None,
        ..product("")
    };
    let id = Uuid::now_v7();
    let create = async |id| -> SavedProduct {
        it.issuer
            .create_product(company, &it.company.ana, id, &nameless)
            .await
            .unwrap()
    };
    let many = (2..=15).map(|code| code.to_string());
    let others = ["0001", "999999990", "999999999", "9999999999"].map(String::from);
    for written in many.chain(others) {
        let (id, content) = (Uuid::now_v7(), product(&written));
        let written = it
            .issuer
            .create_product(company, &it.company.ana, id, &content);
        assert!(written.await.is_ok());
    }
    let first = create(id).await;
    assert_eq!(first.content.code.as_deref(), Some("1"));
    assert_eq!(create(id).await, first);
    let second = create(Uuid::now_v7()).await;
    assert_eq!(second.content.code.as_deref(), Some("16"));
    let changed = change_product_from(&it, id, 1, &nameless).await;
    assert_eq!(changed.unwrap(), first);
}

/// Whoever left the code empty can't do anything about a code that exists.
#[tokio::test]
async fn the_server_chooses_again_if_someone_takes_the_code() {
    let it = setup().await;
    let company = it.company.id;
    let nameless = CustomerContent {
        code: None,
        ..customer("")
    };
    // Two people are writing the next two codes, and haven't finished.
    let mut writing = Vec::new();
    for code in ["1", "2"] {
        let mut other = it.server.connect(APP).await;
        let insert = format!(
            "{};
             insert into customers (company_id, code, name, address, city, postal_code, country)
                 values ('{company}', '{code}', 'Outro', 'Rua', 'Porto', '4000-001', 'PT')",
            it.company.begin()
        );
        other.execute(sqlx::AssertSqlSafe(insert)).await.unwrap();
        writing.push(other);
    }
    let (issuer, content) = (Arc::clone(&it.issuer), nameless.clone());
    let ana = it.company.ana.clone();
    let creating = tokio::spawn(async move {
        let id = Uuid::now_v7();
        issuer.create_customer(company, &ana, id, &content).await
    });
    let mut admin = it.server.connect(ADMIN).await;
    for mut other in writing {
        let is_waiting = "select pid from pg_stat_activity
            where wait_event_type = 'Lock' and usename = 'open_fatura_app'";
        while admin.fetch_optional(is_waiting).await.unwrap().is_none() {
            assert!(!creating.is_finished());
            sleep(Duration::from_millis(10)).await;
        }
        other.execute("commit").await.unwrap();
        // Until it stops waiting for this one.
        sleep(Duration::from_millis(200)).await;
    }
    let saved = creating.await.unwrap().unwrap();
    assert_eq!(saved.content.code.as_deref(), Some("3"));

    // It doesn't try forever.
    let mut owner = it.server.connect(OWNER).await;
    let never = "create function save_nothing() returns trigger language plpgsql
            as $$ begin return null; end $$;
        create trigger saves_nothing before insert on customers
            for each row execute function save_nothing()";
    owner.execute(never).await.unwrap();
    let trying = create(&it, Uuid::now_v7(), &nameless);
    let result = timeout(Duration::from_secs(10), trying).await.unwrap();
    assert!(
        matches!(result, Err(RecordError::Other(IssueError::Busy))),
        "{result:?}"
    );
}

/// Something that only knew the fields from before doesn't erase what someone wrote.
#[tokio::test]
async fn a_field_that_is_missing_stays_as_it_was() {
    let it = setup().await;
    let id = Uuid::now_v7();
    let read = |written: serde_json::Value| -> CustomerContent {
        serde_json::from_value(written).unwrap()
    };
    let known = serde_json::json!({ "code": "C2", "name": "Um", "is_taxable_person": false });
    create(&it, id, &read(known)).await.unwrap();
    let is_person = |saved: &SavedCustomer| {
        let content = serde_json::to_value(&saved.content).unwrap();
        content["is_taxable_person"].clone()
    };
    let older = read(serde_json::json!({ "code": "C2", "name": "Dois" }));
    let saved = change(&it, id, &older).await.unwrap();
    assert_eq!(saved.content.name.as_deref(), Some("Dois"));
    assert_eq!(is_person(&saved), false);
    // Someone else may already have written it when the answer gets lost.
    assert_eq!(create(&it, id, &older).await.unwrap(), saved);
    // Nobody knows any more, and says so.
    let unknown = serde_json::json!({ "code": "C2", "name": "Dois", "is_taxable_person": null });
    let saved = change(&it, id, &read(unknown)).await.unwrap();
    assert!(is_person(&saved).is_null());
}

/// Portaria n.º 302/2016, annex I, 2.2. Everything at once, and before any draft uses it.
#[tokio::test]
async fn refuses_customers_that_no_document_could_have() {
    let it = setup().await;
    let empty = CustomerContent {
        code: Some(String::new()),
        nif: Some(String::new()),
        name: Some(String::new()),
        address: Some(String::new()),
        city: Some(String::new()),
        postal_code: Some(String::new()),
        country: Some(String::new()),
        is_taxable_person: Some(None),
    };
    let long = CustomerContent {
        code: Some("é".repeat(31)),
        nif: Some("5".repeat(31)),
        name: Some("é".repeat(101)),
        address: Some("é".repeat(211)),
        city: Some("é".repeat(51)),
        postal_code: Some("0".repeat(21)),
        country: Some("Portugal".into()),
        is_taxable_person: Some(None),
    };
    let fields = [
        "code",
        "nif",
        "name",
        "address",
        "city",
        "postal_code",
        "country",
    ];
    let id = Uuid::now_v7();
    for (content, code, exception) in [(empty, "required", "nif"), (long, "too_long", "country")] {
        let expected =
            fields.map(|field| (if field == exception { "invalid" } else { code }, field));
        assert_eq!(problems(create(&it, id, &content).await), expected);
    }
    let with = |change: fn(&mut CustomerContent)| {
        let mut content = customer("C2");
        change(&mut content);
        content
    };
    for (content, expected) in [
        (
            with(|it| it.code = Some("Consumidor Final".into())),
            ("reserved", "code"),
        ),
        (
            with(|it| it.code = Some("C2-9f3a12bc45de6789".into())),
            ("reserved", "code"),
        ),
        (
            with(|it| it.nif = Some("599 999 993".into())),
            ("invalid_characters", "nif"),
        ),
        (
            with(|it| it.nif = Some("59*999993".into())),
            ("invalid_characters", "nif"),
        ),
        (
            with(|it| it.nif = Some("5999\u{85}9993".into())),
            ("invalid_characters", "nif"),
        ),
        (
            with(|it| it.name = Some("a\0b".into())),
            ("invalid_characters", "name"),
        ),
        (
            with(|it| it.country = Some("XX".into())),
            ("invalid", "country"),
        ),
        (
            with(|it| it.country = Some("PT-AC".into())),
            ("invalid", "country"),
        ),
        (
            with(|it| it.country = Some("pt".into())),
            ("invalid", "country"),
        ),
    ] {
        assert_eq!(problems(create(&it, id, &content).await), [expected]);
    }
    // The longest and the oddest that fit.
    let odd = CustomerContent {
        code: Some("é".repeat(30)),
        nif: Some("ESX-1234567/L".into()),
        name: Some("ł".repeat(100)),
        address: Some("\t\n☀".repeat(70)),
        city: Some("é".repeat(50)),
        postal_code: Some("0".repeat(20)),
        country: Some("ES".into()),
        is_taxable_person: Some(None),
    };
    assert_eq!(create(&it, id, &odd).await.unwrap().warnings, []);
}

/// After the first document it can be too late to correct them.
#[tokio::test]
async fn refuses_letters_that_no_pdf_could_show() {
    let it = setup().await;
    let id = Uuid::now_v7();
    let odd = CustomerContent {
        nif: Some("5😀".into()),
        name: Some("Ana 😀 北 😀".into()),
        address: Some("\u{200b}".into()),
        city: Some("  ".into()),
        postal_code: Some("1000\u{7f}".into()),
        ..customer("C2")
    };
    let Err(RecordError::Invalid(found)) = create(&it, id, &odd).await else {
        panic!("it was saved");
    };
    assert_eq!(
        told(&found),
        [
            ("cannot_print", "nif"),
            ("cannot_print", "name"),
            ("required", "address"),
            ("required", "city"),
            ("cannot_print", "postal_code"),
        ]
    );
    let values = found.iter().map(|it| it.value.as_deref());
    let expected = [Some("😀"), Some("😀北"), None, None, Some("\u{7f}")];
    assert_eq!(values.collect::<Vec<_>>(), expected);
    let odd = ProductContent {
        description: "Bolo 🎂".into(),
        unit: "\u{3000}".into(),
        ..product("P2")
    };
    let result = it
        .issuer
        .create_product(it.company.id, &it.company.ana, id, &odd);
    assert_eq!(
        problems(result.await),
        [("cannot_print", "description"), ("required", "unit")]
    );
}

/// Nobody would see the difference between two of these on paper.
#[tokio::test]
async fn refuses_a_nif_with_characters_that_nobody_sees() {
    let it = setup().await;
    for (number, nif) in [
        "\u{200b}",
        "599999993\u{200b}",
        "5999\u{ad}99993",
        "\u{feff}599999993",
    ]
    .into_iter()
    .enumerate()
    {
        // The database would only say the first one.
        let odd = CustomerContent {
            nif: Some(nif.into()),
            name: Some("a".repeat(101)),
            ..customer("C2")
        };
        let result = create(&it, Uuid::now_v7(), &odd).await;
        assert_eq!(
            problems(result),
            [("invalid_characters", "nif"), ("too_long", "name")],
            "{number}"
        );
    }
}

/// The table takes fewer letters in a NIF than a PDF can write (0010_nif.sql).
#[tokio::test]
async fn says_which_field_it_is_if_only_the_database_refuses_a_nif() {
    let it = setup().await;
    let odd = |code: &str, nif: &str| CustomerContent {
        nif: Some(nif.into()),
        ..customer(code)
    };
    let refused = [("invalid_characters", "nif")];
    // The second one has a dash instead of a hyphen.
    for text in ["5€", "ES—A1"] {
        let created = create(&it, Uuid::now_v7(), &odd("C2", text)).await;
        assert_eq!(problems(created), refused, "{text}");
        let changed = change(&it, it.company.customer, &odd("C1", text)).await;
        assert_eq!(problems(changed), refused, "{text}");
    }

    // The rest of what a NIF can't have was already looked for, unless the table changes.
    let mut owner = it.server.connect(OWNER).await;
    let stricter = "alter table customers drop constraint customers_nif_check,
        add constraint customers_nif_check check (nif <> '5-5') not valid";
    owner.execute(stricter).await.unwrap();
    let created = create(&it, Uuid::now_v7(), &odd("C2", "5-5")).await;
    assert_eq!(problems(created), refused);
}

/// What a document locked stays as it is, so refusing it would only stop the rest from changing.
#[tokio::test]
async fn an_old_record_can_still_change() {
    let mut it = setup().await;
    let old = ProductContent {
        description: "Bolo 🎂".into(),
        unit: "cx 😀".into(),
        ..product("P1")
    };
    let set = "update products set description = 'Bolo 🎂', unit = 'cx 😀'";
    it.company.run(&mut it.app, set).await.unwrap();
    let letters = [("cannot_print", "description"), ("cannot_print", "unit")];
    let id = it.company.product;
    let result = change_product(&it, id, &old).await;
    assert_eq!(problems(result), letters);
    it.tamper("update products set has_documents = true").await;
    // The unit can still change, so it has to.
    let result = change_product(&it, id, &old).await;
    assert_eq!(problems(result), letters[1..]);
    let right = ProductContent {
        unit: "cx".into(),
        ..old
    };
    let result = change_product(&it, id, &right).await;
    assert_eq!(result.unwrap().content, right);
    let other = ProductContent {
        description: "Bolos 🎂".into(),
        ..right
    };
    let result = change_product(&it, id, &other).await;
    assert_eq!(problems(result), letters[..1]);

    // Without a NIF, the name is what is locked, until someone adds one.
    let id = it.company.customer;
    let set = "update customers set name = 'Loja 😀', nif = null, has_documents = true";
    it.tamper(set).await;
    let nameless = CustomerContent {
        nif: None,
        name: Some("Loja 😀".into()),
        address: Some("Rua Nova".into()),
        ..customer("C1")
    };
    let saved = change(&it, id, &nameless).await.unwrap();
    assert_eq!(saved.content.address, nameless.address);
    let with_nif = CustomerContent {
        nif: Some("599999993".into()),
        ..nameless.clone()
    };
    let name = [("cannot_print", "name")];
    assert_eq!(problems(change(&it, id, &with_nif).await), name);
    // With one, it's the NIF that is locked, and the name isn't.
    let set = "update customers set name = 'Loja', nif = E'5\\u200b'";
    it.tamper(set).await;
    let odd = CustomerContent {
        nif: Some("5\u{200b}".into()),
        ..nameless
    };
    assert_eq!(problems(change(&it, id, &odd).await), name);
    let renamed = CustomerContent {
        name: Some("Loja Nova".into()),
        ..odd
    };
    let saved = change(&it, id, &renamed).await.unwrap();
    assert_eq!(saved.content.name.as_deref(), Some("Loja Nova"));
}

/// None of these is certainly wrong, so none is refused.
#[tokio::test]
async fn warns_about_customers_that_may_be_wrong() {
    let it = setup().await;
    let without_nif = ("customer_without_nif", "nif");
    let mistake = ("nif_check_digit", "nif");
    for (nif, country, expected) in [
        (Some("599999993"), "PT", &[][..]),
        (Some("599999992"), "PT", &[mistake]),
        (Some("59999999"), "PT", &[mistake]),
        // No first digit is refused, because the AT adds new ones.
        (Some("400000001"), "PT", &[mistake]),
        (Some("400000000"), "PT", &[mistake]),
        // Other countries have other sums.
        (Some("599999992"), "ES", &[]),
        // The same as not having it.
        (
            Some("599999992"),
            "Desconhecido",
            &[("customer_without_address", "address")],
        ),
        (None, "PT", &[without_nif]),
        (None, "ES", &[without_nif]),
        (Some("999999990"), "PT", &[without_nif]),
    ] {
        let id = Uuid::now_v7();
        let content = CustomerContent {
            nif: nif.map(Into::into),
            country: Some(country.into()),
            ..customer(&id.simple().to_string()[..30])
        };
        let saved = create(&it, id, &content).await.unwrap();
        assert_eq!(told(&saved.warnings), expected, "{country}");
        assert_eq!(create(&it, id, &content).await.unwrap(), saved);
    }
    let id = Uuid::now_v7();
    let nowhere = CustomerContent {
        nif: None,
        address: None,
        city: None,
        postal_code: None,
        country: None,
        ..customer("C2")
    };
    let saved = create(&it, id, &nowhere).await.unwrap();
    let without_address = ("customer_without_address", "address");
    assert_eq!(told(&saved.warnings), [without_nif, without_address]);
    assert_eq!(saved.content, nowhere);
    // Whoever writes what documents have says the same.
    let written = CustomerContent {
        address: Some("Desconhecido".into()),
        ..nowhere.clone()
    };
    assert_eq!(create(&it, id, &written).await.unwrap(), saved);

    // An invoice only needs them for a taxable person (Código do IVA, article 36(5)(a)).
    for (known, expected) in [
        (Some(true), &[without_nif, without_address][..]),
        (Some(false), &[]),
    ] {
        let content = CustomerContent {
            is_taxable_person: Some(known),
            ..nowhere.clone()
        };
        let saved = change(&it, id, &content).await.unwrap();
        assert_eq!(told(&saved.warnings), expected, "{known:?}");
        assert_eq!(saved.content.is_taxable_person, Some(known));
    }
    // A mistake is still a mistake.
    let person = CustomerContent {
        nif: Some("599999992".into()),
        is_taxable_person: Some(Some(false)),
        ..customer("C2")
    };
    let saved = change(&it, id, &person).await.unwrap();
    assert_eq!(told(&saved.warnings), [mistake]);
}

/// Someone who asked for their NIF in the invoice, and said nothing else.
fn nameless() -> CustomerContent {
    CustomerContent {
        code: None,
        nif: Some(PERSON_NIF.into()),
        name: None,
        address: None,
        city: None,
        postal_code: None,
        country: None,
        is_taxable_person: Some(Some(false)),
    }
}

/// Código do IVA, article 36(5)(a) and (16): the name is only mandatory for a taxable person.
#[tokio::test]
async fn whoever_is_not_a_taxable_person_can_have_only_a_nif() {
    let it = setup().await;
    let id = Uuid::now_v7();
    let without_name = ("customer_without_name", "name");
    let saved = create(&it, id, &nameless()).await.unwrap();
    let as_saved = CustomerContent {
        code: Some("1".into()),
        ..nameless()
    };
    assert_eq!(saved.content, as_saved);
    // Nobody filled in something that SAF-T has to have (Despacho n.º 8632/2014, 3.4.1).
    assert_eq!(told(&saved.warnings), [without_name]);
    // Whoever writes what documents have says the same.
    let written = CustomerContent {
        name: Some("Omisso".into()),
        ..nameless()
    };
    assert_eq!(create(&it, id, &written).await.unwrap(), saved);
    // The NIF is all there is, so a mistake in it counts even without the country.
    let mistaken = CustomerContent {
        nif: Some("123456788".into()),
        ..nameless()
    };
    let other = create(&it, Uuid::now_v7(), &mistaken).await.unwrap();
    let mistake = ("nif_check_digit", "nif");
    assert_eq!(told(&other.warnings), [mistake, without_name]);

    let without = |change: fn(&mut CustomerContent)| {
        let mut content = nameless();
        change(&mut content);
        content
    };
    for content in [
        without(|it| it.nif = None),
        without(|it| it.nif = Some("999999990".into())),
        // A company, someone with a business, and nobody knows, who hears of both ways out.
        without(|it| it.is_taxable_person = Some(Some(true))),
        without(|it| it.is_taxable_person = Some(None)),
        without(|it| it.is_taxable_person = None),
        without(|it| it.name = Some(String::new())),
        without(|it| {
            it.name = Some("Omisso".into());
            it.nif = None;
        }),
    ] {
        let new = create(&it, Uuid::now_v7(), &content).await;
        let nobody_knows = content.is_taxable_person.flatten().is_none() && content.name.is_none();
        let code = if nobody_knows {
            "name_unless_private"
        } else {
            "required"
        };
        let refused = [(code, "name")];
        assert_eq!(problems(new), refused, "{content:?}");
        assert_eq!(
            problems(change(&it, id, &content).await),
            refused,
            "{content:?}"
        );
    }
    // Then they say the name, and it can go away again.
    let named = CustomerContent {
        name: Some("Pessoa de Exemplo".into()),
        ..nameless()
    };
    let saved = change(&it, id, &named).await.unwrap();
    assert_eq!(
        (told(&saved.warnings), saved.content.name),
        (vec![], named.name)
    );
    let saved = change(&it, id, &nameless()).await.unwrap();
    assert_eq!(saved.content, as_saved);
}

/// Despacho n.º 8632/2014, 3.3.3 and 3.3.4: with a NIF, the name can always change, and the NIF never does.
#[tokio::test]
async fn the_name_can_come_after_the_first_invoice() {
    let mut it = setup().await;
    let id = it.company.customer;
    it.company.run(&mut it.app, NAMELESS).await.unwrap();
    let invoice = it.issue().await;
    assert_eq!(invoice.customer_name, "Omisso");
    let without_nif = CustomerContent {
        nif: None,
        name: Some("Pessoa de Exemplo".into()),
        ..nameless()
    };
    let refused = change(&it, id, &without_nif).await;
    assert_eq!(problems(refused), [("has_documents", "nif")]);
    let named = CustomerContent {
        nif: Some(PERSON_NIF.into()),
        ..without_nif
    };
    let saved = change(&it, id, &named).await.unwrap();
    assert_eq!(saved.content.name.as_deref(), Some("Pessoa de Exemplo"));
    let company = &it.company;
    let shown = it.issuer.document(company.id, &company.ana, invoice.id);
    assert_eq!(shown.await.unwrap().issued.document, invoice);
}

/// The application can write in the table without going through any of this.
#[tokio::test]
async fn the_database_keeps_a_name_for_whoever_needs_it() {
    let mut it = setup().await;
    it.company.run(&mut it.app, NAMELESS).await.unwrap();
    for wrong in [
        "nif = null",
        "nif = '999999990'",
        "is_taxable_person = true",
        "is_taxable_person = null",
    ] {
        let sql = format!("update customers set {wrong}");
        let refused = it.company.run(&mut it.app, &sql).await.unwrap_err();
        assert!(message(refused).contains("customers_have_name"), "{wrong}");
        let named = format!("update customers set {wrong}, name = 'Com Nome'; rollback");
        it.company.run(&mut it.app, &named).await.unwrap();
    }
}

/// Despacho n.º 8632/2014, 3.3.3 and 3.3.4.
#[tokio::test]
async fn says_what_a_document_locked_in_a_customer() {
    let mut it = setup().await;
    let id = it.company.customer;
    // Until the first document, everything can change.
    let nameless = CustomerContent {
        nif: None,
        ..customer("C1")
    };
    change(&it, id, &nameless).await.unwrap();
    assert!(!it.issue().await.customer_nif.is_empty());

    let renamed = CustomerContent {
        name: Some("Outro".into()),
        ..nameless.clone()
    };
    let locked = |field| [("has_documents", field)];
    assert_eq!(problems(change(&it, id, &renamed).await), locked("name"));
    let recoded = CustomerContent {
        code: Some("C9".into()),
        ..nameless
    };
    assert_eq!(problems(change(&it, id, &recoded).await), locked("code"));
    // The NIF can be added, and with it the name can change.
    let named = CustomerContent {
        nif: Some("599999993".into()),
        ..renamed
    };
    assert!(change(&it, id, &named).await.unwrap().has_documents);
    let other = CustomerContent {
        nif: Some("999999990".into()),
        ..named
    };
    assert_eq!(problems(change(&it, id, &other).await), locked("nif"));
}

/// Someone corrected the address while another person had the old one open.
#[tokio::test]
async fn never_puts_back_what_someone_else_corrected() {
    let it = setup().await;
    let id = it.company.customer;
    let old = customer("C1");
    let corrected = CustomerContent {
        address: Some("Rua Certa".into()),
        ..old.clone()
    };
    let saved = change_from(&it, id, 1, &corrected).await.unwrap();
    assert_eq!(saved.revision, 2);
    // Only the NIF of the other one changed, but the request has every field.
    let theirs = CustomerContent {
        nif: Some("599999992".into()),
        ..old
    };
    for wrong in [1, 0, -1, 3, i64::MAX] {
        let result = change_from(&it, id, wrong, &theirs).await;
        assert!(
            matches!(&result, Err(RecordError::Changed(now)) if **now == saved),
            "{wrong}: {result:?}"
        );
    }
    let both = CustomerContent {
        nif: theirs.nif,
        ..corrected
    };
    let saved = change_from(&it, id, 2, &both).await.unwrap();
    assert_eq!((saved.revision, saved.content), (3, both));

    let id = it.company.product;
    let unit = |unit: &str| ProductContent {
        unit: unit.into(),
        ..product("P1")
    };
    let saved = change_product_from(&it, id, 1, &unit("dia")).await.unwrap();
    assert_eq!(saved.revision, 2);
    for wrong in [1, 3] {
        let result = change_product_from(&it, id, wrong, &unit("mês")).await;
        assert!(
            matches!(&result, Err(RecordError::Changed(now)) if **now == saved),
            "{wrong}: {result:?}"
        );
    }
    let saved = change_product_from(&it, id, 2, &unit("mês")).await.unwrap();
    assert_eq!((saved.revision, saved.content), (3, unit("mês")));
}

/// What someone sees is old, so the first thing to know is that, and not what is wrong with it.
#[tokio::test]
async fn an_old_revision_comes_before_what_is_wrong() {
    let it = setup().await;
    let id = it.company.customer;
    let moved = CustomerContent {
        city: Some("Faro".into()),
        ..customer("C1")
    };
    change_from(&it, id, 1, &moved).await.unwrap();
    let wrong = CustomerContent {
        name: Some(String::new()),
        ..customer("C1")
    };
    let result = change_from(&it, id, 1, &wrong).await;
    assert!(matches!(result, Err(RecordError::Changed(_))), "{result:?}");
    let required = [("required", "name")];
    assert_eq!(problems(change_from(&it, id, 2, &wrong).await), required);
}

/// The answer got lost, and whoever asked can't tell whether it was saved.
#[tokio::test]
async fn asking_twice_for_the_same_change_is_a_success() {
    let it = setup().await;
    let id = it.company.customer;
    // Without the fields that stay as they are.
    let moved = CustomerContent {
        code: None,
        is_taxable_person: None,
        city: Some("Faro".into()),
        ..customer("C1")
    };
    let first = change_from(&it, id, 1, &moved).await.unwrap();
    assert_eq!(first.revision, 2);
    assert_eq!(change_from(&it, id, 1, &moved).await.unwrap(), first);
    // Nothing changes, so nobody else has to look at it again.
    assert_eq!(change_from(&it, id, 2, &moved).await.unwrap(), first);
    // Nobody can have read this one.
    let result = change_from(&it, id, 3, &moved).await;
    assert!(matches!(result, Err(RecordError::Changed(_))), "{result:?}");
    // It was saved, but someone changed it afterwards.
    let away = CustomerContent {
        city: Some("Évora".into()),
        ..moved.clone()
    };
    let last = change_from(&it, id, 2, &away).await.unwrap();
    let result = change_from(&it, id, 1, &moved).await;
    assert!(
        matches!(&result, Err(RecordError::Changed(now)) if **now == last),
        "{result:?}"
    );

    let id = it.company.product;
    let day = ProductContent {
        code: None,
        unit: "dia".into(),
        ..product("P1")
    };
    let first = change_product_from(&it, id, 1, &day).await.unwrap();
    assert_eq!(first.revision, 2);
    let again = change_product_from(&it, id, 1, &day).await.unwrap();
    assert_eq!(again, first);
}

/// Creating is the same: the second one with the same identifier either has the same or is refused.
#[tokio::test]
async fn a_new_record_starts_with_the_first_revision() {
    let it = setup().await;
    let id = Uuid::now_v7();
    let first = create(&it, id, &customer("C2")).await.unwrap();
    assert_eq!(first.revision, 1);
    let moved = CustomerContent {
        city: Some("Faro".into()),
        ..customer("C2")
    };
    let changed = change_from(&it, id, 1, &moved).await.unwrap();
    // The first request, that comes late.
    let result = create(&it, id, &customer("C2")).await;
    assert!(
        matches!(&result, Err(RecordError::Changed(now)) if **now == changed),
        "{result:?}"
    );
    assert_eq!(create(&it, id, &moved).await.unwrap(), changed);
}

/// Only what someone writes counts. If not, issuing would refuse the work of whoever has the record open.
#[tokio::test]
async fn a_document_locks_a_record_without_changing_its_revision() {
    let mut it = setup().await;
    let (customer_id, product_id) = (it.company.customer, it.company.product);
    it.issue().await;
    assert_eq!(revision(&it, "customers", customer_id).await, 1);
    assert_eq!(revision(&it, "products", product_id).await, 1);
    let moved = CustomerContent {
        city: Some("Faro".into()),
        ..customer("C1")
    };
    let saved = change_from(&it, customer_id, 1, &moved).await.unwrap();
    assert_eq!((saved.revision, saved.has_documents), (2, true));
    // What it locked is still refused, and says why.
    let recoded = CustomerContent {
        code: Some("C9".into()),
        ..moved
    };
    let locked = [("has_documents", "code")];
    assert_eq!(
        problems(change_from(&it, customer_id, 2, &recoded).await),
        locked
    );
    assert_eq!(revision(&it, "customers", customer_id).await, 2);
}

/// Each one waits for the one before, and then sees that it changed.
#[tokio::test]
async fn only_one_of_many_changes_at_the_same_time_is_saved() {
    let it = setup().await;
    let id = it.company.customer;
    let mut tasks = JoinSet::new();
    for number in 0..8 {
        let (issuer, company) = (Arc::clone(&it.issuer), it.company.clone());
        let content = CustomerContent {
            address: Some(format!("Rua {number}")),
            ..customer("C1")
        };
        tasks.spawn(async move {
            issuer
                .change_customer(company.id, &company.ana, id, 1, &content)
                .await
        });
    }
    let (mut saved, mut refused) = (Vec::new(), Vec::new());
    for result in tasks.join_all().await {
        match result {
            Ok(it) => saved.push(it),
            Err(RecordError::Changed(now)) => refused.push(*now),
            Err(error) => panic!("{error:?}"),
        }
    }
    assert_eq!((saved.len(), refused.len()), (1, 7));
    assert_eq!(saved[0].revision, 2);
    assert!(refused.iter().all(|now| *now == saved[0]));

    let id = it.company.product;
    let mut tasks = JoinSet::new();
    for number in 0..8 {
        let (issuer, company) = (Arc::clone(&it.issuer), it.company.clone());
        let content = ProductContent {
            unit: format!("h{number}"),
            ..product("P1")
        };
        tasks.spawn(async move {
            issuer
                .change_product(company.id, &company.ana, id, 1, &content)
                .await
        });
    }
    let results = tasks.join_all().await;
    assert_eq!(results.iter().filter(|it| it.is_ok()).count(), 1);
    assert_eq!(revision(&it, "products", id).await, 2);
}

#[tokio::test]
async fn a_company_only_changes_its_own_records() {
    let it = setup().await;
    let other = Company::another(&it.server, 1).await;
    let (id, content) = (it.company.customer, customer("C1"));
    let missing = it
        .issuer
        .change_customer(other.id, &other.ana, id, 1, &content)
        .await;
    assert!(matches!(
        missing,
        Err(RecordError::Other(IssueError::NotFound))
    ));
    // The other company can have a customer with the same identifier.
    let theirs = customer("C2");
    let create = it
        .issuer
        .create_customer(other.id, &other.ana, id, &theirs)
        .await;
    assert!(create.is_ok());
    assert!(change(&it, id, &content).await.is_ok());
}

/// Every page of the customers, with what goes between them. Pages of each size give the same, or two with the
/// same name would only be apart by chance.
async fn customers_by_name(it: &Setup, search: Option<&str>) -> Vec<String> {
    let all = pages_of(it, search, 1).await;
    for limit in 2..=3 {
        assert_eq!(pages_of(it, search, limit).await, all, "{limit}");
    }
    all
}

async fn pages_of(it: &Setup, search: Option<&str>, limit: u16) -> Vec<String> {
    let (company, ana) = (it.company.id, &it.company.ana);
    let (mut names, mut after) = (Vec::new(), None::<String>);
    for _ in 0..20 {
        let page = it
            .issuer
            .list_customers(company, ana, search, after.as_deref(), limit)
            .await;
        let page = page.unwrap();
        assert!(page.items.len() <= limit.into());
        names.extend(page.items.into_iter().map(|it| it.content.name.unwrap()));
        after = page.next;
        if after.is_none() {
            return names;
        }
    }
    panic!("the pages never end");
}

#[tokio::test]
async fn finds_customers_by_part_of_the_name_the_code_or_the_nif() {
    let it = setup().await;
    // The same name three times, and the order that a person expects, whatever the language of the database.
    let names = [
        "Zulmira",
        "Álvaro",
        "bruno",
        "Cátia 100%",
        "Bruno",
        "Ângela",
        "BRUNO",
    ];
    for (number, name) in (2..).zip(names) {
        let content = CustomerContent {
            nif: (name == "Zulmira").then(|| "501234567".into()),
            name: Some(name.into()),
            ..customer(&format!("Loja{number}"))
        };
        create(&it, Uuid::now_v7(), &content).await.unwrap();
    }
    let mut all = customers_by_name(&it, None).await;
    let same = all.iter().position(|it| it.to_lowercase() == "bruno");
    all[same.unwrap()..][..3].sort();
    let expected = [
        "Álvaro",
        "Ângela",
        "BRUNO",
        "Bruno",
        "bruno",
        "Cátia 100%",
        "Cliente de Exemplo",
        "Zulmira",
    ];
    assert_eq!(all, expected);
    for (search, expected) in [
        ("ALVARO", &["Álvaro"][..]),
        ("cátia", &["Cátia 100%"]),
        // As it's written, and not a pattern.
        ("0%", &["Cátia 100%"]),
        ("%", &["Cátia 100%"]),
        ("_", &[]),
        ("  loja2 ", &["Zulmira"]),
        ("0123", &["Zulmira"]),
        // Each word by itself, in any order and in any of the three.
        ("exemplo CLIENTE", &["Cliente de Exemplo"]),
        ("599 999 993 c1", &["Cliente de Exemplo"]),
        ("cliente zulmira", &[]),
        // More words than the ones that are looked for apart: the rest is as it's written.
        ("c l i e n t e de exemplo", &["Cliente de Exemplo"]),
        ("c l i e n t e exemplo de", &[]),
        (r"\", &[]),
        ("ninguém", &[]),
    ] {
        assert_eq!(
            customers_by_name(&it, Some(search)).await,
            expected,
            "{search}"
        );
    }
    assert_eq!(customers_by_name(&it, Some("  ")).await.len(), 8);
    // Nothing has more letters than this.
    let longest = format!("cliente{}", " ".repeat(293));
    let long = format!("{longest} ");
    for (search, found) in [(&longest, 1), (&long, 0)] {
        let page = it
            .issuer
            .list_customers(it.company.id, &it.company.ana, Some(search), None, 2);
        assert_eq!(page.await.unwrap().items.len(), found, "{}", search.len());
    }
}

/// The end of a page comes between them.
#[tokio::test]
async fn products_with_the_same_description_are_all_listed() {
    let it = setup().await;
    let (company, ana) = (it.company.id, &it.company.ana);
    let mut ids = Vec::new();
    for code in ["X", "Y", "Z"] {
        let (id, content) = (Uuid::now_v7(), product(code));
        let created = it.issuer.create_product(company, ana, id, &content);
        assert!(created.await.is_ok());
        ids.push(id);
    }
    // The one of `Company::new` has the same description too.
    ids.push(it.company.product);
    ids.sort();
    let (mut found, mut after) = (Vec::new(), None::<String>);
    for _ in 0..=ids.len() {
        let page = it
            .issuer
            .list_products(company, ana, None, None, after.as_deref(), 1)
            .await;
        let page = page.unwrap();
        found.extend(page.items.iter().map(|it| it.id));
        after = page.next;
        if after.is_none() {
            break;
        }
    }
    assert_eq!(found, ids);
}

/// The page only says which one was the last, because the name of a customer would stay in other logs.
#[tokio::test]
async fn a_list_of_records_goes_on_from_where_it_was() {
    let it = setup().await;
    let (company, ana) = (it.company.id, &it.company.ana);
    let mut ids = Vec::new();
    for name in ["A", "B", "C", "D"] {
        let id = Uuid::now_v7();
        let content = ProductContent {
            description: format!("Artigo {name}"),
            ..product(name)
        };
        let created = it.issuer.create_product(company, ana, id, &content).await;
        assert!(created.is_ok());
        ids.push(id);
    }
    let list = async |after: Option<&str>| {
        let page = it
            .issuer
            .list_products(company, ana, Some("artigo"), None, after, 2);
        page.await.unwrap()
    };
    let found = |page: &Found<SavedProduct>| page.items.iter().map(|it| it.id).collect::<Vec<_>>();
    let first = list(None).await;
    assert_eq!(found(&first), ids[..2]);
    assert_eq!(first.next, Some(ids[1].to_string()));
    let second = list(first.next.as_deref()).await;
    assert_eq!((found(&second), &second.next), (ids[2..].to_vec(), &None));
    // If someone changes its name meanwhile, the list goes on from there.
    let content = ProductContent {
        description: "Artigo Z".into(),
        ..product("B")
    };
    let changed = change_product_from(&it, ids[1], 1, &content).await.unwrap();
    assert!(found(&list(first.next.as_deref()).await).is_empty());
    // Whoever reads it gets the revision to save it with.
    assert_eq!(changed.revision, 2);
    let read = it.issuer.product(company, ana, ids[1]).await;
    assert_eq!(read.unwrap(), changed);
    let last = list(Some(&ids[3].to_string())).await;
    assert_eq!(last.items, [changed]);
    let nobody = Uuid::now_v7().to_string();
    for wrong in ["", "x", &nobody, &it.company.product.to_string()[..35]] {
        let page = it
            .issuer
            .list_products(company, ana, None, None, Some(wrong), 2)
            .await;
        assert!(matches!(page, Err(IssueError::InvalidCursor)), "{wrong}");
        let page = it
            .issuer
            .list_customers(company, ana, None, Some(wrong), 2)
            .await;
        assert!(matches!(page, Err(IssueError::InvalidCursor)), "{wrong}");
    }
}

#[tokio::test]
async fn a_company_only_reads_its_own_records() {
    let it = setup().await;
    let other = Company::another(&it.server, 1).await;
    let ana = &other.ana;
    let result = it.issuer.customer(other.id, ana, it.company.customer).await;
    assert!(matches!(result, Err(IssueError::NotFound)));
    let result = it.issuer.product(other.id, ana, it.company.product).await;
    assert!(matches!(result, Err(IssueError::NotFound)));
    let page = it
        .issuer
        .list_customers(other.id, ana, None, None, 10)
        .await;
    let ids: Vec<_> = page.unwrap().items.iter().map(|it| it.id).collect();
    assert_eq!(ids, [other.customer]);
    let counts = it.issuer.count_products(other.id, ana, None).await;
    assert_eq!(counts.unwrap(), [(None, 1)]);
    let theirs = it.issuer.customer(other.id, ana, other.customer).await;
    let theirs = theirs.unwrap();
    assert_eq!((theirs.content, theirs.warnings), (customer("C1"), vec![]));
    let theirs = it.issuer.product(other.id, ana, other.product).await;
    assert_eq!(theirs.unwrap().content, product("P1"));
}

/// Nobody can wait for January, so the question takes the time. Everything is in the time of the company.
#[tokio::test]
async fn the_rates_are_to_review_once_a_year_starts() {
    let mut it = setup().await;
    let mut admin = it.server.connect(ADMIN).await;
    let company = it.company.clone();
    let with_a_rate = "update products set usual_vat_category = 'NOR'";
    company.run(&mut admin, with_a_rate).await.unwrap();
    let mut asks = async |zone: &str, added: Option<&str>, now: &str| {
        let set = match added {
            Some(added) => format!("update products set added_at = '{added}'"),
            None => "delete from products".into(),
        };
        let zone = format!("update companies set time_zone = '{zone}'");
        company.run(&mut admin, &zone).await.unwrap();
        company.run(&mut admin, &set).await.unwrap();
        let ask = format!("select vat_rates_to_review('{now}')");
        company.get::<Option<i32>>(&mut admin, &ask).await
    };
    let (lisbon, azores) = ("Europe/Lisbon", "Atlantic/Azores");
    for (zone, added, now, expected) in [
        (lisbon, "2027-11-05 10:00Z", "2027-12-31 23:59Z", None),
        (lisbon, "2027-11-05 10:00Z", "2028-01-01 00:00Z", Some(2028)),
        // It's still December there.
        (azores, "2027-11-05 10:00Z", "2028-01-01 00:59Z", None),
        (azores, "2027-11-05 10:00Z", "2028-01-01 01:00Z", Some(2028)),
        // Someone who only comes back in March, or years later, is asked about the year that it is.
        (lisbon, "2027-11-05 10:00Z", "2028-03-20 10:00Z", Some(2028)),
        (lisbon, "2027-11-05 10:00Z", "2031-03-20 10:00Z", Some(2031)),
        // Of this year, as in a company that started in March.
        (lisbon, "2028-03-01 10:00Z", "2028-03-20 10:00Z", None),
        (lisbon, "2028-01-01 00:00Z", "2028-03-20 10:00Z", None),
        (azores, "2028-01-01 00:30Z", "2028-03-20 10:00Z", Some(2028)),
    ] {
        let year = asks(zone, Some(added), now).await;
        assert_eq!(year, expected, "{zone}: added {added}, now {now}");
    }
    assert_eq!(asks(lisbon, None, "2028-03-20 10:00Z").await, None);
    // The application can't say when a record is from.
    let company = &it.company;
    let mine = "update products set added_at = '2020-01-01'";
    let refused = company.run(&mut it.app, mine).await.unwrap_err();
    assert!(message(refused).contains("permission denied"));
}

/// Someone takes the role away after the application looked at it, and before anything is saved.
#[tokio::test]
async fn whoever_loses_the_role_half_way_reviews_nothing() {
    let it = setup().await;
    let access = Access::new(it.server.pool(APP).await, SessionLimits::default());
    let access = access.await.unwrap();
    let company = it.company.clone();
    let mut admin = it.server.connect(ADMIN).await;
    let hold = "begin; lock table audit_log in share mode";
    admin.execute(sqlx::raw_sql(hold)).await.unwrap();
    let reviewing =
        tokio::spawn(async move { access.review_rates(company.id, &company.chefe, 2026).await });
    let mut other = it.server.connect(ADMIN).await;
    let waits = "select exists (select from pg_locks where relation = 'audit_log'::regclass and not granted)";
    timeout(Duration::from_secs(20), async {
        while !sqlx::query_scalar::<_, bool>(waits)
            .fetch_one(&mut other)
            .await
            .unwrap()
        {
            sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    let demoted = "update memberships set role = 'member' where code = 'chefe'";
    it.as_owner(demoted).await;
    admin.execute("rollback").await.unwrap();
    let refused = reviewing.await.unwrap();
    assert!(
        matches!(refused, Err(AccessError::NotAllowed)),
        "{refused:?}"
    );
    let saved = "select count(*) from audit_log where action = 'reviewed the VAT rates'";
    let saved: i64 = sqlx::query_scalar(saved)
        .fetch_one(&mut other)
        .await
        .unwrap();
    assert_eq!(saved, 0);
}

/// Nothing to look at, so nobody is asked. The other records of the company don't matter: one is enough.
#[tokio::test]
async fn only_whoever_has_a_rate_is_asked_to_review_it() {
    let mut it = setup().await;
    let mut admin = it.server.connect(ADMIN).await;
    let company = &it.company;
    let more = "update products set added_at = '2020-06-01';
        insert into products (company_id, id, code, kind, description, unit, added_at)
            select company_id, gen_random_uuid(), 'P9', kind, description, unit, added_at from products";
    company.run(&mut admin, more).await.unwrap();
    let ask = "select vat_rates_to_review('2028-01-02')";
    for (category, reason, expected) in [
        ("null", "null", None),
        ("'ISE'", "'M07'", None),
        ("'NS'", "'M99'", None),
        ("'RED'", "null", Some(2028)),
        ("'INT'", "null", Some(2028)),
        ("'NOR'", "null", Some(2028)),
    ] {
        let set = format!(
            "update products set usual_vat_category = {category}, usual_exemption_code = {reason} where code = 'P9'"
        );
        company.run(&mut admin, &set).await.unwrap();
        let year: Option<i32> = company.get(&mut admin, ask).await;
        assert_eq!(year, expected, "{category}");
    }
    // A stopped company can't do anything with it, and hears of it again afterwards.
    let stop =
        "insert into integrity_failures (company_id, problem) values (current_company(), 'x')";
    company.run(&mut it.app, stop).await.unwrap();
    assert_eq!(company.get::<Option<i32>>(&mut admin, ask).await, None);
    let close = "update integrity_failures set closed_at = now(), report = 'x'";
    company.run(&mut admin, close).await.unwrap();
    assert_eq!(
        company.get::<Option<i32>>(&mut admin, ask).await,
        Some(2028)
    );
}

/// The ones that were already there when this came: an update in December asks nothing about the year that is ending.
#[tokio::test]
async fn an_older_record_is_never_from_after_2026() {
    let it = setup().await;
    let migration = include_str!("../migrations/0045_review_rates.sql");
    let start = migration.find("least(").unwrap();
    let end = start + migration[start..].find(";\n").unwrap();
    let mut admin = it.server.connect(ADMIN).await;
    for (now, expected) in [
        ("2026-12-30 10:00Z", "2026-12-30 10:00Z"),
        ("2027-02-10 10:00Z", "2026-12-31 12:00Z"),
        ("2028-06-10 10:00Z", "2026-12-31 12:00Z"),
    ] {
        let sql = migration[start..end].replace("now()", &format!("'{now}'::timestamptz"));
        let sql = format!("select {sql} = '{expected}'");
        let is_it: bool = it.company.get(&mut admin, &sql).await;
        assert!(is_it, "{now}");
    }
}

#[tokio::test]
async fn an_administrator_says_that_the_rates_were_reviewed() {
    let mut it = setup().await;
    let access = Access::new(it.server.pool(APP).await, SessionLimits::default());
    let access = Arc::new(access.await.unwrap());
    let company = it.company.clone();
    let accountant = company.invite(&mut it.app, "conta", "reader").await;
    let (chefe, ana) = (&company.chefe, &company.ana);
    let sees = async |session| {
        let card = access.company(company.id, session).await.unwrap();
        card.rates_to_review
    };
    assert_eq!(sees(chefe).await, None, "every record is new");
    let mut admin = it.server.connect(ADMIN).await;
    let older = "update products set added_at = '2020-06-01', usual_vat_category = 'NOR'";
    company.run(&mut admin, older).await.unwrap();
    let year = "select extract(year from now() at time zone 'Europe/Lisbon')::integer";
    let year: i32 = company.get(&mut admin, year).await;
    let this_year = u16::try_from(year).unwrap();
    assert_eq!(sees(chefe).await, Some(year));
    assert_eq!(sees(&accountant).await, Some(year));
    assert_eq!(sees(ana).await, None);

    // Whoever can't correct the records doesn't hide it from who can. That comes first, also when the year is wrong:
    // another one would do no good.
    for session in [&accountant, ana] {
        for year in [this_year, this_year + 1] {
            let refused = access.review_rates(company.id, session, year).await;
            assert!(
                matches!(refused, Err(AccessError::NotAllowed)),
                "{year}: {refused:?}"
            );
        }
    }
    // Neither does a year that nobody could have seen, nor the page of last December.
    for wrong in [this_year + 1, 1999] {
        let refused = access.review_rates(company.id, chefe, wrong).await;
        let Err(AccessError::Fields(fields)) = refused else {
            panic!("{refused:?}");
        };
        assert_eq!(fields[0].field, Some("year"));
    }
    access
        .review_rates(company.id, chefe, this_year - 1)
        .await
        .unwrap();
    assert_eq!(sees(chefe).await, Some(year));

    // Two people at once, and someone who presses it again.
    let mut tasks = JoinSet::new();
    for _ in 0..4 {
        let (access, company) = (Arc::clone(&access), company.clone());
        tasks.spawn(async move {
            access
                .review_rates(company.id, &company.chefe, this_year)
                .await
        });
    }
    for result in tasks.join_all().await {
        result.unwrap();
    }
    assert_eq!(sees(chefe).await, None);
    assert_eq!(sees(&accountant).await, None);
    let logged = "select string_agg(user_code || ' ' || (details ->> 'year'), ', ' order by details ->> 'year')
        from audit_log where action = 'reviewed the VAT rates'";
    let logged: String = company.get(&mut admin, logged).await;
    assert_eq!(logged, format!("chefe {}, chefe {year}", year - 1));
    // Next year it starts again.
    let next = format!("select vat_rates_to_review('{}-01-02')", year + 1);
    let next: Option<i32> = company.get(&mut admin, &next).await;
    assert_eq!(next, Some(year + 1));

    // The database refuses it too, whatever the application asks.
    let log = "insert into audit_log (company_id, user_code, action, details)
        values (current_company(), session_code(), 'reviewed the VAT rates', '{\"year\": 2001}')";
    let refused = company.run(&mut it.app, log).await.unwrap_err();
    assert!(message(refused).contains("only an administrator can do this"));
}

/// In the older records it's a day when nothing happened. So only this question reads it, and nothing that is shown or
/// exported. `draft_json` copies the whole record, and the program drops it there: what a draft has of a product has a
/// name for each thing.
#[tokio::test]
async fn nothing_else_reads_when_a_record_was_added() {
    let mut it = setup().await;
    let mut admin = it.server.connect(ADMIN).await;
    let functions = |what: &str| {
        format!(
            "select coalesce(array_agg(proname::text order by proname), '{{}}') from pg_proc
             where pronamespace = 'public'::regnamespace and prokind = 'f' and {what}"
        )
    };
    let named = functions("pg_get_functiondef(oid) ~ 'added_at'");
    let whole = functions(
        "(pg_get_functiondef(oid) ~* 'to_jsonb\\((\\w+)(\\.\\*)?\\)[^()]*from products \\1'
             or prorettype = 'products'::regtype)",
    );
    for (readers, expected) in [(named, "vat_rates_to_review"), (whole, "draft_json")] {
        let readers: Vec<String> = it.company.get(&mut admin, &readers).await;
        assert_eq!(readers, [expected]);
    }
    let draft = it.company.draft(&mut it.app).await;
    let session = &it.company.ana;
    let shown = it
        .issuer
        .draft(it.company.id, session, draft)
        .await
        .unwrap();
    let shown = serde_json::to_string(&shown).unwrap();
    assert!(shown.contains("\"product\""), "{shown}");
    assert!(!shown.contains("added_at"), "{shown}");
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/src");
    for file in std::fs::read_dir(folder).unwrap() {
        let path = file.unwrap().path();
        if path.is_file() {
            let code = std::fs::read_to_string(&path).unwrap();
            assert!(!code.contains("added_at"), "{}", path.display());
        }
    }
}
