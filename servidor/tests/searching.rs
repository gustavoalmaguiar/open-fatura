// SPDX-License-Identifier: AGPL-3.0-or-later
//! Looking for a customer or a product whose name was written with a mistake.
#![allow(clippy::unwrap_used)]

mod common;

use common::{ADMIN, APP, Company, OWNER, Setup, made_up_nif, setup};
use open_fatura_servidor::{
    CustomerContent, Found, IssueError, ProductContent, SavedCustomer, finds_mistakes, migrate,
};
use sqlx::{AssertSqlSafe, Executor};
use uuid::Uuid;

fn customer(name: &str) -> CustomerContent {
    CustomerContent {
        code: None,
        nif: None,
        name: Some(name.into()),
        address: None,
        city: None,
        postal_code: None,
        country: None,
        is_taxable_person: None,
    }
}

async fn add(it: &Setup, names: &[&str]) {
    for name in names {
        let (company, id) = (it.company.id, Uuid::now_v7());
        let content = customer(name);
        let created = it
            .issuer
            .create_customer(company, &it.company.ana, id, &content);
        created.await.unwrap();
    }
}

async fn search(it: &Setup, text: &str) -> Found<SavedCustomer> {
    let company = &it.company;
    let found = it
        .issuer
        .list_customers(company.id, &company.ana, Some(text), None, 50);
    found.await.unwrap()
}

/// The names, and whether they only look like it. Of whoever has none, the NIF: nobody that was found can be left out.
async fn names(it: &Setup, text: &str) -> (Vec<String>, bool) {
    let found = search(it, text).await;
    assert!(!found.approximate || found.next.is_none());
    let who = |it: SavedCustomer| it.content.name.or(it.content.nif).unwrap();
    (
        found.items.into_iter().map(who).collect(),
        found.approximate,
    )
}

#[tokio::test]
async fn a_name_with_a_mistake_is_found() {
    let it = setup().await;
    add(
        &it,
        &[
            "Oficina do Zé, Lda",
            "Auto-Oficina Silva",
            "Padaria São João",
            "Serralharia Gonçalves",
            "Silvana Costa",
            "Tapeçarias Reunidas",
            "Ana Silvana",
        ],
    )
    .await;
    let both = &["Auto-Oficina Silva", "Oficina do Zé, Lda"][..];
    for (text, expected) in [
        // One letter is missing, is there twice, is another, or two are in the other order.
        ("oficna", both),
        ("offficina", both),
        ("OFICIMA", both),
        ("ofciina", both),
        ("pdaaria", &["Padaria São João"]),
        // The longer ones can have two.
        ("seralharria", &["Serralharia Gonçalves"]),
        ("goncalvez", &["Serralharia Gonçalves"]),
        // Someone is still writing it.
        ("ofocin", both),
        ("oficn", both),
        ("tapecria", &["Tapeçarias Reunidas"]),
        ("tapecc", &["Tapeçarias Reunidas"]),
        // The words can be in any order, and what is right has to be there.
        ("silva oficna", &["Auto-Oficina Silva"]),
        ("oficna do ze", &["Oficina do Zé, Lda"]),
        ("oficna do rui", &[]),
        ("oficna, lda", &["Oficina do Zé, Lda"]),
        // The nearest comes first: the whole word, and then what only starts like it.
        (
            "silvq",
            &["Auto-Oficina Silva", "Ana Silvana", "Silvana Costa"],
        ),
        ("xyzt", &[]),
        ("oxxxina", &[]),
        // More words than the ones that someone writes to look for a name.
        ("oficna do ze lda a b c", &[]),
    ] {
        let found = names(&it, text).await;
        assert_eq!(
            found,
            (
                expected.to_vec().iter().map(|it| it.to_string()).collect(),
                !expected.is_empty()
            ),
            "{text}"
        );
    }
    // What is there as it was written never comes with anything else.
    assert_eq!(
        names(&it, "silva").await,
        (
            vec![
                "Ana Silvana".into(),
                "Auto-Oficina Silva".into(),
                "Silvana Costa".into()
            ],
            false
        )
    );
    assert_eq!(names(&it, "oficina").await.0, both);
    // Products too.
    let (company, ana) = (it.company.id, &it.company.ana);
    let found = it
        .issuer
        .list_products(company, ana, Some("consutloria"), None, None, 50)
        .await;
    let found = found.unwrap();
    assert!(found.approximate && found.items[0].content.description == "Consultoria");
}

/// The name, the code and the NIF. Products have no NIF.
async fn add_with(it: &Setup, records: &[(&str, &str, Option<&str>)]) {
    let (company, ana) = (it.company.id, &it.company.ana);
    for (name, code, nif) in records {
        let content = CustomerContent {
            code: Some((*code).into()),
            nif: nif.map(Into::into),
            ..customer(name)
        };
        let created = it
            .issuer
            .create_customer(company, ana, Uuid::now_v7(), &content);
        created.await.unwrap();
        let content = ProductContent {
            code: Some((*code).into()),
            kind: "P".into(),
            description: (*name).into(),
            unit: "un".into(),
            usual: None,
        };
        let created = it
            .issuer
            .create_product(company, ana, Uuid::now_v7(), &content);
        created.await.unwrap();
    }
}

/// Another number is another person, or another product. What has digits is right and whole, or finds nothing.
#[tokio::test]
async fn what_has_digits_is_never_guessed() {
    let it = setup().await;
    // `Company::new` has a customer with the NIF 599999993 and the code C1.
    add_with(
        &it,
        &[
            ("Parafina", "PARA-10", None),
            ("Oficina do Rui", "509123456", None),
            ("Café Central", "912345678", None),
            ("Parafuso M8", "XPT0", None),
            ("Tubo 15", "T-15", None),
            ("Tubo 10050", "T-16", None),
            ("Pastelaria Sol 21 345 67 89", "P7", None),
        ],
    )
    .await;
    for wrong in [
        // The ones that were found, each one from a number with its pieces in other places.
        "PARE-10",
        "parafna 10-PARA",
        "clinte 599.999.599",
        "oficna 456 123 509",
        "cafee 912 678 345",
        // A word never looks like something with digits, and the other way around.
        "xpta",
        "xpto",
        "parafsuo M6",
        "parafsuo M",
        "parafsuo 8",
        "tuob 1.5",
        "tuob 1,5",
        "tuob 100.50",
        "tuob 100 50",
        "tuob 5",
        // Only the beginning of the number in the name.
        "tuob 1",
        "tuob 100",
        "pastelria 21345",
        // One digit too many, too few, or another.
        "599999994",
        "59999993",
        "C2",
        "c11",
        "cliente 599999994",
        "clinte 599999994",
        "clinte 5999999933",
        "clinte 99999993",
        "clinte 599 999 994",
        "clinte PT599999994",
        "clinte PT 599 999 994",
        "clinte ES599999993",
        "clinte 599999993 509123456",
        "clinte 599999993 7",
        "cafee +351 912 345 679",
        "cafee +34 912 345 678",
        "cafee 351 912 345 678",
        "pastelria 21 345 89 67",
        "pastelria 21 345 67",
    ] {
        assert_eq!(names(&it, wrong).await, (vec![], false), "{wrong}");
        let (company, ana) = (it.company.id, &it.company.ana);
        let found = it
            .issuer
            .list_products(company, ana, Some(wrong), None, None, 50)
            .await;
        assert_eq!(found.unwrap().items, [], "{wrong}");
    }
    for (right, name) in [
        ("clinte 599999993", "Cliente de Exemplo"),
        ("clinte 599 999 993", "Cliente de Exemplo"),
        ("599.999.993 clinte", "Cliente de Exemplo"),
        ("clinte 599-999-993,", "Cliente de Exemplo"),
        ("clinte PT599999993", "Cliente de Exemplo"),
        ("clinte PT 599 999 993", "Cliente de Exemplo"),
        ("clinte (pt599.999.993)", "Cliente de Exemplo"),
        // Someone is still writing it.
        ("clinte 59999", "Cliente de Exemplo"),
        ("clinte c1", "Cliente de Exemplo"),
        ("parafna para-10", "Parafina"),
        ("parafna PARA-1", "Parafina"),
        ("cafee 912 345 678", "Café Central"),
        ("cafee +351 912 345 678", "Café Central"),
        ("cafee +351912345678", "Café Central"),
        ("cafee (+351) 912.345.678", "Café Central"),
        ("cafee 00351 912 345 678", "Café Central"),
        ("parafsuo M8", "Parafuso M8"),
        ("parafsuo m8.", "Parafuso M8"),
        ("tuob 15", "Tubo 15"),
        ("pastelria 213456789", "Pastelaria Sol 21 345 67 89"),
        ("pastelria 21 345 67 89", "Pastelaria Sol 21 345 67 89"),
        ("pastelria +351 213 456 789", "Pastelaria Sol 21 345 67 89"),
    ] {
        assert_eq!(
            names(&it, right).await,
            (vec![name.into()], true),
            "{right}"
        );
    }
    // Right from the start, it's still found as before.
    let one = vec!["Cliente de Exemplo".to_string()];
    assert_eq!(names(&it, "599999993").await, (one, false));
}

/// There are many ways of writing a number, and none of them can be left out as if nobody had written it.
#[tokio::test]
async fn a_number_in_another_writing_is_never_guessed() {
    let it = setup().await;
    add_with(
        &it,
        &[
            ("Tubo 15", "T-15", None),
            ("Tubo 102", "T-16", None),
            ("Tubo 11/2", "T-17", None),
            ("Parafuso M8", "XPT⁰", None),
            ("Azulejo m²", "A", None),
            ("Garrafa ½", "B", None),
            ("Torneira 1½", "D", None),
            ("Capítulo Ⅷ", "E", None),
            ("Caderno ①", "F", None),
            ("Sant´Ana 1.ª Oficina…", "H", None),
            ("Иванов", "PARA-10", None),
        ],
    )
    .await;
    for wrong in [
        // The last digit is another, in Japanese keyboards, in Arabic, in Persian and in Hindi.
        "clinte ５９９９９９９９４",
        "clinte ٥٩٩٩٩٩٩٩٤",
        "clinte ۵۹۹۹۹۹۹۹۴",
        "clinte ५९९९९९९९४",
        "clinte ＰＴ５９９９９９９９４",
        "clinte 59999999４",
        "clinte 59999999³",
        "clinte 599999993 ²",
        "tuob ½",
        "tuob １６",
        "tuob ⅩⅤ",
        "tuob ①⑤",
        "tuob ⑮",
        "tuob 〇",
        "tuob 🔟",
        // Letters are never left out either, whatever the language of the database, which is none in these tests.
        "clinte 五九九九九九九九四",
        "clinte Клиент",
        "clinte Ивaнов",
        "clinte \u{1E6C0}",
        // Each piece is how the NIF starts.
        "clinte 599 – 599 – 599",
        "clinte 599 - 599 - 599",
        "clinte 599 / 599 / 599",
        "clinte 599 599",
        "clinte 599 59",
        "clinte 599 – 999 – 994",
        // Not the same as 102, 11/2 and M8.
        "tuob 10²",
        "tuob 1½",
        "tuob 1¹⁄₂",
        "parafsuo M⑧",
        "parafsuo Ⅷ",
        "xpta",
        "azuljeo m³",
        "garrfa ¼",
        "garrfa ¹⁄2",
        "garrfa 1",
        "torneria 11⁄2",
        "captulo Ⅶ",
        "captulo viii",
        "cadreno ②",
    ] {
        assert_eq!(names(&it, wrong).await, (vec![], false), "{wrong}");
    }
    for (right, name) in [
        ("clinte ５９９９９９９９３", "Cliente de Exemplo"),
        ("clinte ＰＴ ５９９ ９９９ ９９３", "Cliente de Exemplo"),
        ("clinte 59999999３", "Cliente de Exemplo"),
        ("clinte 599 – 999 – 993", "Cliente de Exemplo"),
        ("clinte 599—999—993", "Cliente de Exemplo"),
        ("clinte 599 − 999 - 993", "Cliente de Exemplo"),
        ("clinte 599999993, 599", "Cliente de Exemplo"),
        ("tuob 15 t-1", "Tubo 15"),
        ("ивнов", "Иванов"),
        ("ивнов para–10", "Иванов"),
        ("tuob １５", "Tubo 15"),
        ("tuob 𝟏𝟓", "Tubo 15"),
        ("azuljeo m²", "Azulejo m²"),
        ("azuljeo", "Azulejo m²"),
        ("garrfa ½", "Garrafa ½"),
        ("torneria 1½", "Torneira 1½"),
        ("captulo Ⅷ", "Capítulo Ⅷ"),
        ("cadreno ①", "Caderno ①"),
        ("ofcina sant´ana 1.ª", "Sant´Ana 1.ª Oficina…"),
        ("ofcina sant'ana", "Sant´Ana 1.ª Oficina…"),
    ] {
        assert_eq!(
            names(&it, right).await,
            (vec![name.into()], true),
            "{right}"
        );
    }
}

/// The pieces of a number are together, and two numbers are apart. A right one is found by itself.
#[tokio::test]
async fn numbers_that_are_side_by_side_are_not_one() {
    let it = setup().await;
    add_with(
        &it,
        &[
            ("Canalizador 912345678 - 913456789", "A", None),
            ("Pintor 912345678 913456789", "B", None),
            ("Eletricista 912345678/913456789", "D", None),
            ("Vidraceiro 912 345 678 913 456 789", "E", None),
            ("Jardineiro 912 345 678 – 913 456 789", "F", None),
            ("Obra 123 - 25/11/2026", "G", None),
            ("Reforma 1 - 25/11/2026", "H", None),
            ("Armazém 1000 - 20000", "I", None),
            ("Pedreiro 15 912 345 678 25-11-2026", "J", None),
            ("Marceneiro 2026 – 21-345-67-89 – 4", "K", None),
            ("Estofador 2026 – 912 – 345 – 678", "L", None),
            // By chance, some of these make nine digits.
            ("Telhado 1234 - 56 789 - 30", "M", None),
            ("Alpendre 1 25-11-2026", "N", None),
            ("Caixilho 123, 456789", "O", None),
            ("Latoeiro 912345678-79", "P", None),
            ("Garagem 52", "Q", Some("521234565")),
            ("Mercearia", "50", Some("501234560")),
            ("Tabacaria", "51-A", Some("511234562")),
        ],
    )
    .await;
    for (right, name) in [
        ("canalizdor 912345678", "Canalizador 912345678 - 913456789"),
        (
            "canalizdor 913 456 789",
            "Canalizador 912345678 - 913456789",
        ),
        (
            "canalizdor 912 – 345 – 678",
            "Canalizador 912345678 - 913456789",
        ),
        (
            "canalizdor +351 912 – 345 – 678",
            "Canalizador 912345678 - 913456789",
        ),
        (
            "canalizdor 912345678 - 913456789",
            "Canalizador 912345678 - 913456789",
        ),
        (
            "canalizdor 913456789 912345678",
            "Canalizador 912345678 - 913456789",
        ),
        ("pintro 913456789", "Pintor 912345678 913456789"),
        ("eletrcista 913456789", "Eletricista 912345678/913456789"),
        ("vidraciro 913456789", "Vidraceiro 912 345 678 913 456 789"),
        (
            "jardneiro 912345678",
            "Jardineiro 912 345 678 – 913 456 789",
        ),
        ("obar 123", "Obra 123 - 25/11/2026"),
        ("obar 25/11/2026", "Obra 123 - 25/11/2026"),
        // With the date it has nine digits, and it isn't a NIF.
        ("refroma 1", "Reforma 1 - 25/11/2026"),
        ("armzaém 1000 – 20000", "Armazém 1000 - 20000"),
        (
            "canalizdor 912 – 345 678",
            "Canalizador 912345678 - 913456789",
        ),
        ("pedrero 912345678", "Pedreiro 15 912 345 678 25-11-2026"),
        (
            "pedrero 25-11-2026 15",
            "Pedreiro 15 912 345 678 25-11-2026",
        ),
        ("marcneiro 213456789", "Marceneiro 2026 – 21-345-67-89 – 4"),
        ("marcneiro 4", "Marceneiro 2026 – 21-345-67-89 – 4"),
        ("estofadro 912345678", "Estofador 2026 – 912 – 345 – 678"),
        ("tehlado 1234", "Telhado 1234 - 56 789 - 30"),
        ("alpnedre 1", "Alpendre 1 25-11-2026"),
        ("caixliho 123", "Caixilho 123, 456789"),
        ("latoiero 912345678", "Latoeiro 912345678-79"),
        ("garagme 52 521", "Garagem 52"),
        // Each one is the beginning of something else.
        ("mercaria 50 501", "Mercearia"),
        ("mercaria 501 50", "Mercearia"),
        ("tabcaria 51 511", "Tabacaria"),
    ] {
        assert_eq!(
            names(&it, right).await,
            (vec![name.into()], true),
            "{right}"
        );
    }
    for wrong in [
        "canalizdor 912345679",
        "canalizdor 912345678 - 913456780",
        "canalizdor 912 – 345 – 679",
        "canalizdor 345678913",
        "vidraciro 345678913",
        "vidraciro 912 345 678 913 456 780",
        "pedrero 912",
        "pedrero 15 912 345 679",
        "pedrero 15912345678",
        "obar 12",
        "obar 124",
        "obar 123 - 25/11/2025",
        "obar 25",
        "mercaria 501 5012",
        "mercaria 50 502",
        "mercaria 50 501 5012",
        "tabcaria 511 5112",
        "tabcaria 5 51 511",
        "tabcaria 5 5 5",
    ] {
        assert_eq!(names(&it, wrong).await, (vec![], false), "{wrong}");
    }
}

/// Some numbers side by side make nine digits by chance, and then a search with a mistake in a word doesn't find them.
/// Without a mistake it does, if each number is written as in the record.
#[tokio::test]
async fn without_a_mistake_every_number_is_found() {
    let it = setup().await;
    add_with(
        &it,
        &[
            ("Hospedaria 101 912 345 678", "A", None),
            ("Obra 2026 - 12345", "B", None),
            ("Reforma 2026/123", "D", None),
            ("Pensão", "101", Some("501234560")),
        ],
    )
    .await;
    for (text, name) in [
        ("hospedaria 101", "Hospedaria 101 912 345 678"),
        ("hospedaria 912 345 678", "Hospedaria 101 912 345 678"),
        ("obra 2026", "Obra 2026 - 12345"),
        ("obra 12345", "Obra 2026 - 12345"),
        ("reforma 2026", "Reforma 2026/123"),
        ("reforma 123", "Reforma 2026/123"),
        ("pensao 101", "Pensão"),
        ("pensao 101 501234560", "Pensão"),
        ("pensao 101 501 234 560", "Pensão"),
    ] {
        assert_eq!(names(&it, text).await, (vec![name.into()], false), "{text}");
    }
}

/// The list in the migration is the one of Unicode. If this fails after an update of Rust, there are new numbers, and
/// they need a new migration. A letter that this Postgres doesn't know yet is still a letter.
#[tokio::test]
async fn every_number_of_unicode_is_a_number() {
    let it = setup().await;
    let mut app = it.server.connect(APP).await;
    let all = |are: fn(char) -> bool| -> Vec<String> {
        let all = (' '..=char::MAX).filter(|&it| are(it));
        all.map(String::from).collect()
    };
    let forgotten = "select coalesce(string_agg(it, ' '), '') from unnest($1::text[]) as it
        where without_numbers('x' || it) <> '' or cardinality(only_numbers('x ' || it)) <> 1";
    let mistaken = "select coalesce(string_agg(it, ' '), '') from unnest($1::text[]) as it
        where cardinality(only_numbers('x' || it)) <> 0";
    let ignored = "select coalesce(string_agg(it, ' '), '') from unnest($1::text[]) as it
        where one_writing(it) <> '' and without_numbers(it) = ''";
    // Only another shape of the same digit is that digit.
    let digits = "select string_agg(it, '') from unnest($1::text[]) as it
        where it > '9' and only_numbers(it)::text ~ '^[{][0-9]+[}]$'";
    let shapes = "０１２３４５６７８９𝟎𝟏𝟐𝟑𝟒𝟓𝟔𝟕𝟖𝟗𝟘𝟙𝟚𝟛𝟜𝟝𝟞𝟟𝟠𝟡𝟢𝟣𝟤𝟥𝟦𝟧𝟨𝟩𝟪𝟫𝟬𝟭𝟮𝟯𝟰𝟱𝟲𝟳𝟴𝟵𝟶𝟷𝟸𝟹𝟺𝟻𝟼𝟽𝟾𝟿🯰🯱🯲🯳🯴🯵🯶🯷🯸🯹";
    for (question, are, expected) in [
        (forgotten, char::is_numeric as fn(char) -> bool, ""),
        (mistaken, |it| it.is_alphabetic() && !it.is_numeric(), ""),
        // Marks with nothing under them aren't letters.
        (ignored, |it| it.is_alphabetic() && !it.is_numeric(), "ͺ ﾞ ﾟ"),
        (digits, char::is_numeric, shapes),
    ] {
        let found: String = sqlx::query_scalar(question)
            .bind(all(are))
            .fetch_one(&mut app)
            .await
            .unwrap();
        assert_eq!(found, expected, "{question}");
    }
}

/// One mistake can't hide what a right word finds, wherever it is.
#[tokio::test]
async fn a_right_word_can_be_in_the_code_or_inside_another() {
    let it = setup().await;
    add_with(
        &it,
        &[
            ("Consultoria", "HORA", None),
            ("Manutenção de eletrodomésticos", "MAN", None),
            ("Consultoria ao dia", "DIA2", None),
        ],
    )
    .await;
    for (text, name) in [
        ("hora consultoria", "Consultoria"),
        ("hora consutloria", "Consultoria"),
        ("domesticos manutencoa", "Manutenção de eletrodomésticos"),
        ("man eletrodomestcios", "Manutenção de eletrodomésticos"),
    ] {
        let found = names(&it, text).await;
        assert_eq!(found.0, [name], "{text}");
    }
    // The code that has it also has a digit, so it isn't a word.
    assert_eq!(names(&it, "horas dia2x consutloria").await.0, [""; 0]);
}

/// No text can have it, and Postgres would only say that something is wrong.
#[tokio::test]
async fn a_null_character_is_refused() {
    let it = setup().await;
    let (company, ana) = (it.company.id, &it.company.ana);
    for text in ["\0", "ofic\0na", "Cliente\0"] {
        let customers = it
            .issuer
            .list_customers(company, ana, Some(text), None, 5)
            .await;
        assert!(
            matches!(customers, Err(IssueError::InvalidSearch)),
            "{customers:?}"
        );
        let products = it
            .issuer
            .list_products(company, ana, Some(text), None, None, 5)
            .await;
        assert!(
            matches!(products, Err(IssueError::InvalidSearch)),
            "{products:?}"
        );
    }
}

#[tokio::test]
async fn only_the_nearest_ten_come_and_never_a_second_page() {
    let it = setup().await;
    let many: Vec<_> = (0..12)
        .map(|it| format!("Oficina {}", char::from(b'a' + it)))
        .collect();
    let many: Vec<_> = many.iter().map(String::as_str).collect();
    add(&it, &many).await;
    assert_eq!(
        names(&it, "oficna").await,
        (many[..10].iter().map(|it| it.to_string()).collect(), true)
    );
    let (company, ana) = (it.company.id, &it.company.ana);
    let few = it
        .issuer
        .list_customers(company, ana, Some("oficna"), None, 3)
        .await
        .unwrap();
    assert_eq!(
        (few.items.len(), few.next, few.approximate),
        (3, None, true)
    );
    // The nearest ones, and not the first ones by name.
    add(&it, &["Abrilhantar", "Zebrilhante", "Brilhante"]).await;
    let nearest = it
        .issuer
        .list_customers(company, ana, Some("brilhnate"), None, 1)
        .await
        .unwrap();
    assert_eq!(nearest.items[0].content.name.as_deref(), Some("Brilhante"));
    add(&it, &["Aurorazinha", "Aurora"]).await;
    let nearest = it
        .issuer
        .list_customers(company, ana, Some("auroar"), None, 1)
        .await
        .unwrap();
    assert_eq!(nearest.items[0].content.name.as_deref(), Some("Aurora"));
    // After the last page there is nothing, and nothing that only looks like it.
    let last = search(&it, "oficina l").await.items[0].id.to_string();
    let after = it
        .issuer
        .list_customers(company, ana, Some("oficina"), Some(&last), 50)
        .await;
    let after = after.unwrap();
    assert_eq!((after.items, after.approximate), (vec![], false));
}

/// They are found by their NIF, and the word that documents have isn't a name. Without it, a search for `mis` had all of
/// them.
#[tokio::test]
async fn whoever_has_no_name_is_found_by_the_nif() {
    let it = setup().await;
    add(&it, &["Zulmira", "Omisso, Lda.", "Ωmega"]).await;
    let nifs = [2, 1].map(made_up_nif);
    for nif in &nifs {
        let content = CustomerContent {
            nif: Some(nif.clone()),
            name: None,
            is_taxable_person: Some(Some(false)),
            ..customer("")
        };
        let (company, id) = (it.company.id, Uuid::now_v7());
        let created = it
            .issuer
            .create_customer(company, &it.company.ana, id, &content);
        created.await.unwrap();
    }
    let named = ["Omisso, Lda."].map(String::from).to_vec();
    for (texts, approximate) in [
        (["omisso", "omiss", "mis", "OMI"], false),
        // A letter missing, two in the other order, a wrong one, and one that is there twice.
        (["omiso", "omsiso", "omipso", "ommisso"], true),
    ] {
        for text in texts {
            assert_eq!(
                names(&it, text).await,
                (named.clone(), approximate),
                "{text}"
            );
        }
    }
    for nif in &nifs {
        // Not even with the right number, which by itself finds them.
        assert_eq!(names(&it, &format!("omisso {nif}")).await, (vec![], false));
        for text in [nif, &nif[..8], &nif[2..]] {
            let found = search(&it, text).await;
            let of: Vec<_> = found.items.into_iter().map(|it| it.content).collect();
            assert_eq!(of.len(), 1, "{text}");
            assert_eq!((&of[0].nif, &of[0].name), (&Some(nif.clone()), &None));
        }
    }
    // After everybody who has one, by the NIF, and the pages go on from there.
    for limit in 1..=7 {
        let (mut all, mut after) = (Vec::new(), None::<String>);
        for _ in 0..=6 {
            let company = &it.company;
            let page = it
                .issuer
                .list_customers(company.id, &company.ana, None, after.as_deref(), limit)
                .await
                .unwrap();
            let who = |it: SavedCustomer| it.content.name.or(it.content.nif).unwrap();
            all.extend(page.items.into_iter().map(who));
            after = page.next;
            if after.is_none() {
                break;
            }
        }
        let expected = [
            "Cliente de Exemplo",
            "Omisso, Lda.",
            "Zulmira",
            "Ωmega",
            &nifs[1],
            &nifs[0],
        ];
        assert_eq!(all, expected, "{limit}");
    }
}

#[tokio::test]
async fn nobody_finds_the_customers_of_another_company() {
    let it = setup().await;
    add(&it, &["Oficina Silva"]).await;
    let other = Company::another(&it.server, 1).await;
    let found = it
        .issuer
        .list_customers(other.id, &other.ana, Some("oficna"), None, 50)
        .await;
    let found = found.unwrap();
    assert_eq!((found.items, found.approximate), (vec![], false));
    assert_eq!(names(&it, "oficna").await.0, ["Oficina Silva"]);
}

/// Some systems leave the extensions of Postgres in another package. Everything else works without it, and it's
/// enough to run the same command again.
#[tokio::test]
async fn without_the_extension_only_the_mistakes_are_not_found() {
    let it = setup().await;
    add(&it, &["Oficina Silva"]).await;
    let mut owner = it.server.connect(OWNER).await;
    let mut admin = it.server.connect(ADMIN).await;
    let mut app = it.server.connect(APP).await;
    assert!(finds_mistakes(&mut app).await.unwrap());
    admin.execute("drop extension fuzzystrmatch").await.unwrap();
    assert!(!finds_mistakes(&mut app).await.unwrap());
    assert_eq!(names(&it, "oficna").await, (vec![], false));
    assert_eq!(
        names(&it, "oficina").await,
        (vec!["Oficina Silva".into()], false)
    );

    // Whoever updates the tables can't add it here, and that stops nothing.
    let name: String = sqlx::query_scalar("select current_database()")
        .fetch_one(&mut admin)
        .await
        .unwrap();
    let (deny, allow) = (
        AssertSqlSafe(format!("revoke create on database {name} from {OWNER}")),
        AssertSqlSafe(format!("grant create on database {name} to {OWNER}")),
    );
    admin.execute(deny).await.unwrap();
    migrate(&mut owner).await.unwrap();
    assert!(!finds_mistakes(&mut app).await.unwrap());
    // Or Postgres refuses it for some other reason.
    admin.execute(allow).await.unwrap();
    let refuse = "create function refuse() returns event_trigger language plpgsql as
             $$ begin raise exception 'not here'; end $$;
         create event trigger refuses on ddl_command_start when tag in ('CREATE EXTENSION')
             execute function refuse()";
    admin.execute(sqlx::raw_sql(refuse)).await.unwrap();
    migrate(&mut owner).await.unwrap();
    assert!(!finds_mistakes(&mut app).await.unwrap());
    admin.execute("drop event trigger refuses").await.unwrap();
    // In another place nobody finds it.
    let elsewhere = "create schema others; create extension fuzzystrmatch schema others";
    admin.execute(sqlx::raw_sql(elsewhere)).await.unwrap();
    migrate(&mut owner).await.unwrap();
    assert!(!finds_mistakes(&mut app).await.unwrap());
    assert_eq!(names(&it, "oficna").await, (vec![], false));
    admin
        .execute("alter extension fuzzystrmatch set schema public")
        .await
        .unwrap();
    assert!(finds_mistakes(&mut app).await.unwrap());
    admin.execute("drop extension fuzzystrmatch").await.unwrap();

    // The owner of the database can, and isn't an administrator.
    migrate(&mut owner).await.unwrap();
    migrate(&mut owner).await.unwrap();
    assert_eq!(
        names(&it, "oficna").await,
        (vec!["Oficina Silva".into()], true)
    );
}

/// Old records can have a name that nobody could save now.
#[tokio::test]
async fn a_name_with_a_word_that_never_ends_breaks_nothing() {
    let mut it = setup().await;
    let long = "oficina".repeat(100);
    let sql = format!("update customers set name = '{long}'");
    it.company.run(&mut it.app, &sql).await.unwrap();
    assert_eq!(names(&it, "oficna").await, (vec![long], true));
    let search_long = "x".repeat(290);
    assert_eq!(names(&it, &search_long).await, (vec![], false));
}

/// What separates words isn't part of them, and the order doesn't depend on the language of the database.
#[tokio::test]
async fn the_columns_for_searching_follow_the_name() {
    let mut it = setup().await;
    let name = "A\u{301}LVARO,b.c;d:e-f/g&h(i)j\"k''l\tm\nn  o";
    let sql = format!(
        "update customers set name = E'{}'",
        name.replace('\t', "\\t").replace('\n', "\\n")
    );
    it.company.run(&mut it.app, &sql).await.unwrap();
    let read = "select array_to_string(words, '|') from customers";
    let words: String = it.company.get(&mut it.app, read).await;
    assert_eq!(words, "alvaro|b|c|d|e|f|g|h|i|j|k|l|m|n|o");
    let order = "select string_agg(distinct c.collname, ',') from pg_attribute a
        join pg_collation c on c.oid = a.attcollation
        where a.attname = 'sorted_by' and attrelid in ('customers'::regclass, 'products'::regclass)";
    let order: String = it.company.get(&mut it.app, order).await;
    assert_eq!(order, "pg_c_utf8");
    // A backup is restored without any schema to look in.
    let read = "select set_config('search_path', '', false)";
    let mut admin = it.server.connect(ADMIN).await;
    admin.execute(read).await.unwrap();
    let again =
        "update public.customers set name = 'Loja 24 PT 599 999 993, 7, 21 345 67 89 M6 1.5 - x'
        returning array_to_string(numbers, '|') || ' ' || letters";
    let numbers: String = sqlx::query_scalar(again)
        .fetch_one(&mut admin)
        .await
        .unwrap();
    assert_eq!(numbers, "24|599999993|7|213456789|m6|1.5 loja x");
    // Nobody writes them.
    let write = "update customers set words = '{}'";
    assert!(it.company.run(&mut it.app, write).await.is_err());
}
