// SPDX-License-Identifier: AGPL-3.0-or-later
//! What is wrong with a draft, said without issuing it. Whatever passes has to be issued.
#![allow(clippy::unwrap_used)]

mod common;

use common::{ADMIN, Company, NAMELESS, OWNER, PERSON_NIF, Setup, message, setup};
use open_fatura_servidor::{
    Document, DocumentWarning as Warning, DraftCheck, DraftError, FieldProblem, IssueError,
    IssueRequest, LineAmounts, ProblemCode,
};
use sqlx::{AssertSqlSafe, Executor};
use std::collections::BTreeMap;
use std::time::Duration;
use tokio::time::timeout;
use uuid::Uuid;

async fn check(it: &Setup, draft: Uuid) -> DraftCheck {
    let checked = it
        .issuer
        .check_draft(it.company.id, &it.company.ana, draft)
        .await;
    checked.unwrap()
}

/// The code, the line and the field of each problem, by line.
fn told(problems: &[FieldProblem]) -> Vec<(&'static str, u16, &'static str)> {
    let mut told: Vec<_> = problems
        .iter()
        .map(|it| {
            (
                it.code.code(),
                it.line.unwrap_or(0),
                it.field.unwrap_or_default(),
            )
        })
        .collect();
    told.sort_by_key(|(_, line, _)| *line);
    told
}

async fn run(it: &mut Setup, sql: &str) {
    it.company.run(&mut it.app, sql).await.unwrap();
}

/// Issues exactly what was checked, confirming what it said that had to be confirmed.
async fn issue(it: &Setup, checked: &DraftCheck) -> Result<Document, IssueError> {
    let seen = checked.draft.shown.fingerprint();
    let request = IssueRequest {
        confirmed: &checked.to_confirm,
        ..it.company.request(checked.draft.saved.id, &seen)
    };
    Ok(it.issuer.issue(request).await?.document)
}

/// Whether the two agree. Gives the document, if there is one.
async fn agree(it: &Setup, draft: Uuid) -> (DraftCheck, Option<Document>) {
    let checked = check(it, draft).await;
    let found = told(&checked.problems);
    assert_eq!(checked.lines.len(), checked.draft.shown.lines.len());
    if checked.totals.is_some() {
        let is_missing = |it: &LineAmounts| it.net.is_none() && it.corrected_vat.is_none();
        assert!(!checked.lines.iter().any(is_missing), "{checked:#?}");
    }
    let refused = |it: &FieldProblem| it.code == ProblemCode::Refused;
    assert!(!checked.problems.iter().any(refused), "{checked:#?}");
    match issue(it, &checked).await {
        Ok(document) => {
            assert!(found.is_empty(), "{found:?} was issued: {document:#?}");
            let totals = checked.totals.clone().unwrap();
            assert_eq!(totals.taxes, document.taxes);
            assert_eq!(
                [totals.net, totals.vat, totals.gross],
                [&document.net, &document.vat, &document.gross].map(Clone::clone)
            );
            assert_eq!(checked.lines, document.line_amounts());
            assert_eq!(totals.lines_add_up, document.lines_add_up());
            assert_eq!(totals.totals_add_up, document.totals_add_up());
            assert_eq!(totals.settled, document.settled());
            (checked, Some(document))
        }
        Err(
            IssueError::Invalid(_)
            | IssueError::CannotPrint(_)
            | IssueError::CannotCorrect(_)
            | IssueError::CustomerMissing
            | IssueError::SeriesClosed
            | IssueError::UnsupportedType(_)
            | IssueError::Numbering(_)
            | IssueError::Qr(_),
        ) => {
            assert!(!found.is_empty(), "nothing was told: {checked:#?}");
            (checked, None)
        }
        Err(IssueError::Database(error)) => {
            // What the database refuses in a note without giving it a name.
            assert!(!found.is_empty(), "{}: {checked:#?}", message(error));
            (checked, None)
        }
        Err(error) => panic!("{error}: {found:?}"),
    }
}

#[tokio::test]
async fn a_draft_that_is_right_has_nothing_to_tell() {
    let mut it = setup().await;
    let draft = it.company.draft(&mut it.app).await;
    let checked = check(&it, draft).await;
    assert_eq!((checked.problems.len(), checked.warnings.len()), (0, 0));
    assert_eq!(checked.to_confirm, []);
    let totals = checked.totals.unwrap();
    assert_eq!(
        [totals.net, totals.vat, totals.gross],
        ["105.015", "24.15345", "129.17"]
    );
    // Nothing was issued.
    let left = "select count(*) from drafts";
    assert_eq!(it.company.get::<i64>(&mut it.app, left).await, 1);
    let (_, document) = agree(&it, draft).await;
    assert_eq!(document.unwrap().document_number, "FT A/1");
    let gone = it
        .issuer
        .check_draft(it.company.id, &it.company.ana, draft)
        .await;
    assert!(matches!(gone, Err(DraftError::Issued)));
}

/// What each line shows without VAT.
fn nets(checked: &DraftCheck) -> Vec<Option<&str>> {
    checked.lines.iter().map(|it| it.net.as_deref()).collect()
}

/// The screens can't work it out, and it has to be what the document says.
#[tokio::test]
async fn each_line_says_its_amount_even_if_another_is_wrong() {
    let mut it = setup().await;
    let draft = it.company.draft(&mut it.app).await;
    let lines = "delete from draft_lines;
        insert into draft_lines (company_id, draft_id, line_number, product_id, quantity, unit_price,
                discount_percent, vat_category, vat_percent, exemption_code)
            select d.company_id, d.id, l.number, p.id, l.quantity, l.price, l.discount, l.category, l.rate,
                l.reason
            from drafts d, products p, (values
                (1, 3, 0.335, 0, 'NOR', 23, null),
                (2, null, 5, 0, 'NOR', 23, null),
                (4, 2, 19.905, 10, 'RED', 6, null),
                (7, 1, 0, 0, 'NOR', 23, null),
                (8, 1, 7, 101, 'NOR', 23, null),
                (9, 1, 1000, 0, 'ISE', 0, 'M07')
            ) l (number, quantity, price, discount, category, rate, reason)";
    run(&mut it, lines).await;
    let (checked, _) = agree(&it, draft).await;
    let right = [
        Some("1.01"),
        None,
        Some("35.83"),
        Some("0.00"),
        None,
        Some("1000.00"),
    ];
    assert_eq!(nets(&checked), right);
    assert!(checked.lines.iter().all(|it| it.corrected_vat.is_none()));
    assert_eq!(checked.totals, None);

    let correct = "update draft_lines set quantity = coalesce(quantity, 1),
        discount_percent = least(discount_percent, 100)";
    run(&mut it, correct).await;
    let (checked, document) = agree(&it, draft).await;
    let right = ["1.01", "5.00", "35.83", "0.00", "0.00", "1000.00"];
    assert_eq!(nets(&checked), right.map(Some));
    // The lines show 1041.84, because each one is rounded.
    let totals = checked.totals.unwrap();
    assert_eq!(
        (totals.net.as_str(), totals.lines_add_up),
        ("1041.834", false)
    );
    assert!(document.is_some());
}

/// The VAT of one of them alone needs too many digits, but the document only has the one of both.
#[tokio::test]
async fn a_line_has_an_amount_even_if_its_vat_alone_has_too_many_digits() {
    let mut it = setup().await;
    let draft = it.company.draft(&mut it.app).await;
    run(&mut it, TOGETHER).await;
    let (checked, document) = agree(&it, draft).await;
    assert_eq!(nets(&checked), [Some("0.56"), Some("0.44")]);
    let totals = checked.totals.unwrap();
    assert_eq!((totals.net.as_str(), totals.lines_add_up), ("1.00", true));
    assert!(document.is_some());
}

/// The person has to know which line to correct, and never a line that is right.
#[tokio::test]
async fn says_which_line_has_too_many_digits() {
    let mut it = setup().await;
    let draft = it.company.draft(&mut it.app).await;
    let too_many = |line| ("too_precise", line, "unit_price");
    // The second line can't be added up yet. The first one may still be right, so nobody says otherwise.
    run(&mut it, TOGETHER).await;
    let unfinished = "update draft_lines set unit_price = null where line_number = 3";
    run(&mut it, unfinished).await;
    let (checked, _) = agree(&it, draft).await;
    assert_eq!(told(&checked.problems), [("required", 2, "unit_price")]);
    assert_eq!(nets(&checked), [Some("0.56"), None]);

    // Now the second one is right, and the VAT of both together still has too many digits.
    let other = "update draft_lines set unit_price = 1 where line_number = 3";
    run(&mut it, other).await;
    let (checked, _) = agree(&it, draft).await;
    assert_eq!(told(&checked.problems), [too_many(1)]);
    assert_eq!(nets(&checked), [Some("0.56"), Some("1.00")]);
    assert_eq!(checked.totals, None);

    // Nothing in the others can help this one, so it says it even if they aren't finished.
    let longer =
        "update draft_lines set quantity = 0.1234567890123456, unit_price = 0.1234567890123456
            where line_number = 1;
        update draft_lines set unit_price = null where line_number = 3";
    run(&mut it, longer).await;
    let (checked, _) = agree(&it, draft).await;
    assert_eq!(
        told(&checked.problems),
        [too_many(1), ("required", 2, "unit_price")]
    );
    assert_eq!(nets(&checked), [None, None]);
}

/// The VAT is worked out for each rate, so a line can only be wrong because of the ones with the same rate.
#[tokio::test]
async fn only_the_lines_to_round_have_too_many_digits() {
    let mut it = setup().await;
    let third = "insert into draft_lines (company_id, draft_id, line_number, product_id, quantity, unit_price,
            vat_category, vat_percent)
        select company_id, draft_id, 4, product_id, 1, 0.777777777777777777777777777, 'RED', 6
        from draft_lines where line_number = 1";
    let large_and_small = "update draft_lines set quantity = 1, discount_percent = 0,
        vat_category = 'NOR', vat_percent = 23,
        unit_price = case line_number when 1 then 1000000 else 0.0000000000000000000000001 end";
    // The first two are 1 euro together.
    for (change, line) in [
        (format!("{TOGETHER};{third}"), 3),
        (large_and_small.into(), 2),
    ] {
        let draft = it.company.draft(&mut it.app).await;
        run(&mut it, &change).await;
        let (checked, document) = agree(&it, draft).await;
        assert_eq!(
            told(&checked.problems),
            [("too_precise", line, "unit_price")]
        );
        assert!(document.is_none());
        run(&mut it, "delete from draft_lines; delete from drafts").await;
    }
}

/// Rounding any other field of the line changes nothing.
#[tokio::test]
async fn says_which_field_has_too_many_digits() {
    let mut it = setup().await;
    let draft = it.company.draft(&mut it.app).await;
    let long = "0.123456789012345678901234";
    for (quantity, price, discount, field) in [
        (
            "3.5",
            "12.345",
            "33.333333333333333333333333",
            "discount_percent",
        ),
        (long, "12.345", "33.3333", "quantity"),
        ("3.5678", long, "33.3333", "unit_price"),
    ] {
        let change = format!(
            "update draft_lines set quantity = {quantity}, unit_price = {price},
                 discount_percent = {discount} where line_number = 1"
        );
        run(&mut it, &change).await;
        let (checked, document) = agree(&it, draft).await;
        assert_eq!(told(&checked.problems), [("too_precise", 1, field)]);
        assert!(document.is_none());
    }
}

/// Two lines that are exactly 1 euro together.
const TOGETHER: &str = "update draft_lines set quantity = 1, discount_percent = 0,
    unit_price = case line_number when 1 then 0.555555555555555555555555556
        else 0.444444444444444444444444444 end";

/// Each one is rounded up, and the total only once.
#[tokio::test]
async fn says_if_the_lines_do_not_give_the_total() {
    let mut it = setup().await;
    let draft = it.company.draft(&mut it.app).await;
    let cheap = "update draft_lines set quantity = 1, unit_price = 0.335, discount_percent = 0";
    run(&mut it, cheap).await;
    let (checked, document) = agree(&it, draft).await;
    assert_eq!(nets(&checked), [Some("0.34"); 2]);
    let totals = checked.totals.unwrap();
    assert_eq!((totals.net.as_str(), totals.lines_add_up), ("0.67", false));
    // 0.67 and 0.15 are 0.82, so only the lines are away.
    assert!(totals.totals_add_up);
    assert!(document.is_some());
}

/// All of it at once, with the line and the field of each thing.
#[tokio::test]
async fn says_everything_that_is_wrong_with_a_draft() {
    let mut it = setup().await;
    let draft = it.company.draft(&mut it.app).await;
    let mistakes = "
        update customers set name = '', address = repeat('a', 211), country = 'Portugal';
        update products set unit = '';
        update drafts set date = '1999-12-31';
        update draft_lines set quantity = null, unit_price = -1, discount_percent = 101,
            vat_percent = 0, tax_point_date = '1999-12-31' where line_number = 1;
        update draft_lines set product_id = null, description = '', tax_region = 'XX',
            vat_category = 'X', vat_percent = 101, exemption_code = 'M00' where line_number = 3;
        insert into draft_lines (company_id, draft_id, line_number, product_id, quantity, unit_price,
                vat_category, vat_percent)
            select company_id, draft_id, 4, product_id, 0.1234567890123456, 0.1234567890123456,
                'ISE', 0
            from draft_lines where line_number = 1;
        insert into draft_lines (company_id, draft_id, line_number, product_id, quantity, unit_price,
                vat_category, vat_percent, exemption_code)
            select company_id, draft_id, 4 + n, product_id, 1, 1, category, percent, code
            from draft_lines, (values (1, 'NOR', 23, 'M07'), (2, 'ISE', 0, 'M12'),
                (3, 'ISE', 0, 'M26')) as v(n, category, percent, code)
            where line_number = 1";
    run(&mut it, mistakes).await;
    let close = "update series set closed_at = now() where code = 'A'";
    it.company.by_owner(close).await.unwrap();
    let checked = check(&it, draft).await;
    assert_eq!(checked.totals, None);
    let expected = [
        ("series_closed", 0, "series_id"),
        ("date_too_old", 0, "date"),
        ("required", 0, "customer.name"),
        ("too_long", 0, "customer.address"),
        ("invalid", 0, "customer.country"),
        ("required", 1, "product.unit"),
        ("date_too_old", 1, "tax_point_date"),
        ("vat_does_not_match_category", 1, "vat_percent"),
        ("required", 1, "quantity"),
        ("negative", 1, "unit_price"),
        ("out_of_range", 1, "discount_percent"),
        // The number is the place of the line, as in the document.
        ("required", 2, "product_id"),
        ("required", 2, "description"),
        ("invalid", 2, "tax_region"),
        ("invalid", 2, "vat_category"),
        ("out_of_range", 2, "vat_percent"),
        ("invalid", 2, "exemption_code"),
        ("required", 3, "product.unit"),
        ("required", 3, "exemption_code"),
        ("required", 4, "product.unit"),
        ("only_without_vat", 4, "exemption_code"),
        ("required", 5, "product.unit"),
        ("margin_scheme", 5, "exemption_code"),
        ("required", 6, "product.unit"),
        ("not_valid_on_date", 6, "exemption_code"),
    ];
    assert_eq!(told(&checked.problems), expected);
}

#[tokio::test]
async fn says_what_is_wrong_with_the_whole_draft() {
    let mut it = setup().await;
    for (kind, code) in [("FS", "S"), ("NC", "N")] {
        it.company.add_series(&mut it.app, kind, code).await;
    }
    let first = it.company.draft(&mut it.app).await;
    let future = "update drafts set date = '2999-01-01'";
    run(&mut it, future).await;
    assert!(agree(&it, first).await.1.is_some());
    let move_to = |code: &str| {
        format!("update drafts set series_id = (select id from series where code = '{code}')")
    };
    let regions = "update drafts set series_id = (select id from series where code = 'B');
        insert into draft_lines (company_id, draft_id, line_number, product_id, quantity, unit_price,
                tax_region, vat_category, vat_percent)
            select company_id, draft_id, 3 + n, product_id, 1, 1, region, 'NOR', 20
            from draft_lines, unnest(array['ES', 'FR', 'DE']) with ordinality as r(region, n)
            where line_number = 1";
    for (change, expected) in [
        (
            // The one before it has a date in the future.
            "select",
            ("date_before_last", "date"),
        ),
        (&move_to("S"), ("unsupported_type", "series_id")),
        (&move_to("N"), ("wrong_series", "series_id")),
        (
            &(move_to("B") + "; delete from draft_lines"),
            ("required", "lines"),
        ),
        (
            &(move_to("B") + "; update drafts set customer_id = null"),
            ("required", "customer"),
        ),
        (
            &(move_to("B") + "; update draft_lines set quantity = 99999999999999"),
            ("too_large", "lines"),
        ),
        (regions, ("too_many_regions", "lines")),
        (
            // Each line can be calculated, but not all of them together, and none has cents to round.
            &(move_to("B")
                + "; update draft_lines set quantity = 1, unit_price = 700000000000000000000000000,
                       discount_percent = 0;
                   insert into draft_lines (company_id, draft_id, line_number, product_id, quantity,
                           unit_price, vat_category, vat_percent)
                       select company_id, draft_id, 3 + n, product_id, 1, unit_price, 'NOR', 23
                       from draft_lines, generate_series(1, 4) n where line_number = 1"),
            ("too_precise", "lines"),
        ),
    ] {
        let draft = it.company.draft(&mut it.app).await;
        run(&mut it, change).await;
        let (checked, document) = agree(&it, draft).await;
        assert!(document.is_none());
        let (code, field) = expected;
        assert_eq!(told(&checked.problems), [(code, 0, field)], "{change}");
        // The first day that the series still takes.
        let day = (code == "date_before_last").then_some("2999-01-01");
        assert_eq!(checked.problems[0].value.as_deref(), day);
        run(&mut it, "delete from drafts").await;
    }
}

/// Despacho n.º 8632/2014, 3.4.2 and 3.4.3, and Código do IVA, article 36(5)(a).
#[tokio::test]
async fn warns_without_refusing() {
    let mut it = setup().await;
    it.issue_in(1).await;
    it.tamper("update series set last_saved_at = now() + interval '1 hour' where code = 'B'")
        .await;
    let other = "insert into customers (company_id, code, nif, name, address, city, postal_code,
            country)
        select id, 'C2', '599999992', 'Outro', 'Desconhecido', 'Porto', '4000-001', 'PT'
        from companies";
    run(&mut it, other).await;
    let draft = it.company.draft(&mut it.app).await;
    let odd = "update drafts set date = '2999-01-01',
        customer_id = (select id from customers where code = 'C2')";
    run(&mut it, odd).await;
    let checked = check(&it, draft).await;
    assert_eq!(checked.problems, []);
    assert_eq!(
        told(&checked.warnings),
        [
            ("future_date", 0, "date"),
            ("clock_behind", 0, ""),
            ("nif_check_digit", 0, "customer.nif"),
            ("customer_without_address", 0, "customer.address"),
        ]
    );
    assert_eq!(
        checked.to_confirm,
        [Warning::FutureDate, Warning::ClockBehind]
    );
    let consequence = checked.warnings[0].code.to_string();
    assert!(consequence.contains("refuses any other with a date before this one"));

    // If someone knows that the customer doesn't need the address in the invoice, the rest stays.
    let person = "update customers set is_taxable_person = false where code = 'C2'";
    run(&mut it, person).await;
    let checked = check(&it, draft).await;
    assert_eq!(
        told(&checked.warnings),
        [
            ("future_date", 0, "date"),
            ("clock_behind", 0, ""),
            ("nif_check_digit", 0, "customer.nif"),
        ]
    );

    // Whoever chooses a final consumer already knows that there is no NIF.
    run(
        &mut it,
        "update customers set nif = null, is_taxable_person = null where code = 'C2'",
    )
    .await;
    let checked = check(&it, draft).await;
    assert!(told(&checked.warnings).contains(&("customer_without_nif", 0, "customer.nif")));
    let consumer = "update drafts set customer_id = null, final_consumer = true";
    run(&mut it, consumer).await;
    let checked = check(&it, draft).await;
    assert_eq!(
        told(&checked.warnings),
        [("future_date", 0, "date"), ("clock_behind", 0, "")]
    );
    assert!(issue(&it, &checked).await.is_ok());
}

/// The customers that a sale can have, by what the invoice would say of them.
const BUYERS: [(&str, &str); 6] = [
    ("nobody", ""),
    ("company", "nif = '500000001'"),
    ("person", "nif = '123456789', is_taxable_person = false"),
    ("worker", "nif = '123456789', is_taxable_person = true"),
    ("without a NIF", "nif = null"),
    ("without a home", "nif = '500000002', city = 'Desconhecido'"),
];

/// A draft with something without VAT for this customer, in the second line.
async fn draft_for(it: &mut Setup, buyer: &str, reason: &str) -> Uuid {
    let (_, record) = BUYERS.iter().find(|(name, _)| *name == buyer).unwrap();
    let (company, draft) = (it.company.id, it.company.draft(&mut it.app).await);
    let customer = Uuid::now_v7();
    let code = &customer.simple().to_string()[12..];
    let chosen = match *record {
        "" => format!("update drafts set customer_id = null, final_consumer = true where id = '{draft}'"),
        record => format!(
            "insert into customers (company_id, id, code, name, address, city, postal_code, country)
                 values ('{company}', '{customer}', '{code}', 'Cliente', 'Rua B, 2', 'Porto', '4000-001', 'PT');
             update customers set {record} where id = '{customer}';
             update drafts set customer_id = '{customer}' where id = '{draft}'"
        ),
    };
    let sql = format!(
        "{chosen};
         update draft_lines set vat_category = 'ISE', vat_percent = 0, exemption_code = '{reason}'
             where draft_id = '{draft}' and line_number = 3"
    );
    run(it, &sql).await;
    draft
}

/// Whoever buys pays the VAT, or takes the goods away, so the law says who that can be (`Buyer`, in the engine). What is
/// refused here is also refused when issuing.
#[tokio::test]
async fn some_reasons_are_not_for_everyone() {
    let mut it = setup().await;
    let (taxable, nif, home) = (
        "needs_taxable_person",
        "needs_customer_nif",
        "needs_customer_address",
    );
    let nobody = |code| vec![("nobody", code)];
    let to_reverse = vec![
        ("nobody", taxable),
        ("person", taxable),
        ("without a NIF", taxable),
    ];
    for (reasons, refused) in [
        (
            vec![
                "M30", "M31", "M32", "M33", "M34", "M35", "M41", "M42", "M43",
            ],
            to_reverse.clone(),
        ),
        // Someone from abroad may have no NIF.
        (vec!["M40"], to_reverse[..2].to_vec()),
        (vec!["M16"], vec![("nobody", nif), ("without a NIF", nif)]),
        (
            vec!["M46"],
            [nobody(home), vec![("without a home", home)]].concat(),
        ),
        // A journey to another country, and what a person has done to a house abroad.
        (vec!["M05", "M44", "M07", "M10"], vec![]),
    ] {
        for reason in reasons {
            for (buyer, _) in BUYERS {
                let draft = draft_for(&mut it, buyer, reason).await;
                let (checked, _) = agree(&it, draft).await;
                let expected = refused.iter().filter(|(name, _)| *name == buyer);
                let expected: Vec<_> = expected
                    .map(|(_, code)| (*code, 2, "exemption_code"))
                    .collect();
                assert_eq!(told(&checked.problems), expected, "{reason}, {buyer}");
                for problem in &checked.problems {
                    assert_eq!(problem.value.as_deref(), Some(reason));
                }
            }
        }
    }
}

/// The same in an invoice-receipt. While nobody chose the customer, that is the only thing to say.
#[tokio::test]
async fn whoever_pays_at_once_can_not_reverse_the_vat_either() {
    let mut it = setup().await;
    let receipts = it.company.add_series(&mut it.app, "FR", "R").await;
    let paid = format!(
        "update drafts set series_id = '{receipts}' where series_id <> '{receipts}';
         insert into draft_payments select company_id, id, 1, 'NU' from drafts where not exists (
             select from draft_payments p where p.draft_id = drafts.id
         )"
    );
    for (buyer, expected) in [
        (
            "nobody",
            vec![("needs_taxable_person", 2, "exemption_code")],
        ),
        ("company", vec![]),
    ] {
        let draft = draft_for(&mut it, buyer, "M31").await;
        run(&mut it, &paid).await;
        assert_eq!(told(&agree(&it, draft).await.0.problems), expected);
    }
    let draft = draft_for(&mut it, "nobody", "M31").await;
    let not_chosen = format!("update drafts set final_consumer = false where id = '{draft}'");
    run(&mut it, &not_chosen).await;
    let checked = check(&it, draft).await;
    assert_eq!(told(&checked.problems), [("required", 0, "customer")]);
}

/// Whoever works for themselves has the NIF of a person, so only the record can say it. It asks, and refuses nothing.
#[tokio::test]
async fn asks_whether_a_person_has_a_business() {
    let mut it = setup().await;
    let asked = ("may_be_private", 0, "customer.nif");
    let nobody_knows = "update customers set is_taxable_person = null where nif = '123456789'";
    for (buyer, reason, is_asked) in [
        ("person", "M31", true),
        ("person", "M40", true),
        ("person", "M16", false),
        ("person", "M07", false),
        ("company", "M31", false),
    ] {
        let draft = draft_for(&mut it, buyer, reason).await;
        run(&mut it, nobody_knows).await;
        let (checked, document) = agree(&it, draft).await;
        assert!(document.is_some(), "{buyer}, {reason}");
        assert_eq!(
            told(&checked.warnings).contains(&asked),
            is_asked,
            "{buyer}, {reason}"
        );
        assert_eq!(checked.to_confirm, []);
    }
    let draft = draft_for(&mut it, "worker", "M31").await;
    let checked = check(&it, draft).await;
    assert!(!told(&checked.warnings).contains(&asked));
}

/// From VAT that was charged to a reverse charge, which someone has to be able to pay.
#[tokio::test]
async fn a_note_that_only_corrects_the_vat_asks_who_buys() {
    let mut it = setup().await;
    let credit = it.company.add_series(&mut it.app, "NC", "N").await;
    let debit = it.company.add_series(&mut it.app, "ND", "D").await;
    let with_vat =
        "update draft_lines set vat_category = 'NOR', vat_percent = 23, exemption_code = null";
    let reversed =
        "update draft_lines set vat_category = 'ISE', vat_percent = 0, exemption_code = 'M31'";
    let refused = [("needs_taxable_person", 1, "exemption_code")];
    let asked = ("may_be_private", 0, "customer.nif");
    for (buyer, may_pay) in [
        ("nobody", false),
        ("company", true),
        ("person", false),
        ("worker", true),
        ("without a NIF", false),
    ] {
        let draft = draft_for(&mut it, buyer, "M07").await;
        run(&mut it, with_vat).await;
        let invoice = agree(&it, draft).await.1.unwrap();
        let note = correct_vat(&mut it, credit, invoice.id, &[1]).await;
        run(&mut it, reversed).await;
        let (checked, issued) = agree(&it, note).await;
        assert_eq!(issued.is_some(), may_pay, "{buyer}");
        assert!(!told(&checked.warnings).contains(&asked), "{buyer}");
        if may_pay {
            continue;
        }
        assert_eq!(told(&checked.problems), refused, "{buyer}");
        assert_eq!(checked.problems[0].value.as_deref(), Some("M31"));
        // To give back what they bought is still possible, and so is another rate.
        let less =
            "update draft_lines set vat_category = 'RED', vat_percent = 6, exemption_code = null";
        run(&mut it, less).await;
        assert_eq!(told(&agree(&it, note).await.0.problems), [], "{buyer}");
        let back = it
            .company
            .note(&mut it.app, credit, invoice.id, &[(2, "1", "45")]);
        let back = back.await;
        assert_eq!(told(&agree(&it, back).await.0.problems), [], "{buyer}");
    }

    // Nobody said it yet, and the record can.
    let draft = draft_for(&mut it, "person", "M07").await;
    run(&mut it, with_vat).await;
    let nobody_knows = "update customers set is_taxable_person = null where nif = '123456789'";
    run(&mut it, nobody_knows).await;
    let invoice = agree(&it, draft).await.1.unwrap();
    let note = correct_vat(&mut it, credit, invoice.id, &[1]).await;
    run(&mut it, reversed).await;
    let (checked, issued) = agree(&it, note).await;
    assert!(told(&checked.warnings).contains(&asked));
    assert!(issued.is_some());

    // The VAT goes back to who sold, whoever bought.
    let private = "update customers set is_taxable_person = false where nif = '123456789'";
    let draft = draft_for(&mut it, "worker", "M31").await;
    let invoice = agree(&it, draft).await.1.unwrap();
    run(&mut it, private).await;
    let note = correct_vat(&mut it, debit, invoice.id, &[2]).await;
    let (checked, _) = agree(&it, note).await;
    assert_eq!(told(&checked.problems), []);
}

/// It's how what already came out is corrected, whatever the record says by now.
#[tokio::test]
async fn a_note_with_the_reason_of_its_invoice_does_not_ask_who_buys() {
    let mut it = setup().await;
    let credit = it.company.add_series(&mut it.app, "NC", "N").await;
    let draft = draft_for(&mut it, "company", "M31").await;
    let (_, invoice) = agree(&it, draft).await;
    let invoice = invoice.unwrap();
    let private = "update customers set is_taxable_person = false";
    run(&mut it, private).await;
    let lines = [(2, "1", "45")];
    let note = it.company.note(&mut it.app, credit, invoice.id, &lines);
    let note = note.await;
    let (checked, note) = agree(&it, note).await;
    assert_eq!(told(&checked.problems), []);
    assert_eq!(
        note.unwrap().lines[0].exemption_code.as_deref(),
        Some("M31")
    );
}

/// Despacho n.º 8632/2014, 3.4.1: the program says that the name wasn't filled in, and it isn't something to confirm.
#[tokio::test]
async fn says_that_the_customer_has_no_name() {
    let mut it = setup().await;
    run(&mut it, NAMELESS).await;
    let draft = it.company.draft(&mut it.app).await;
    let checked = check(&it, draft).await;
    assert_eq!(checked.problems, []);
    let without_name = ("customer_without_name", 0, "customer.name");
    assert_eq!(told(&checked.warnings), [without_name]);
    assert_eq!(checked.to_confirm, []);
    let document = issue(&it, &checked).await.unwrap();
    assert_eq!(document.customer_nif, PERSON_NIF);

    // A record from before could have that name, and then it isn't one.
    let drop = "alter table customers drop constraint customers_have_name";
    it.server.connect(OWNER).await.execute(drop).await.unwrap();
    for wrong in [
        "is_taxable_person = null",
        "is_taxable_person = true",
        "is_taxable_person = false, nif = null",
        "nif = '999999990'",
    ] {
        let draft = it.company.draft(&mut it.app).await;
        it.tamper(&format!("update customers set {wrong}")).await;
        let (checked, issued) = agree(&it, draft).await;
        assert_eq!(checked.problems[0].field, Some("customer.name"), "{wrong}");
        assert!(issued.is_none(), "{wrong}");
    }
}

/// Código do IVA, article 18. It's never a refusal, because our list may be missing a regional budget.
#[tokio::test]
async fn a_vat_rate_that_is_not_the_usual_one_needs_confirmation() {
    let mut it = setup().await;
    let draft = it.company.draft(&mut it.app).await;
    let october = "'2024-10-01'";
    for (tax, date, sold, usual) in [
        ("'PT', 'NOR', 23", "null", "null", None),
        (
            "'PT', 'NOR', 5",
            "null",
            "null",
            Some(("vat_percent", "23")),
        ),
        // The rate is right, and the kind of VAT stayed as it was.
        (
            "'PT', 'NOR', 13",
            "null",
            "null",
            Some(("vat_category", "INT")),
        ),
        (
            "'PT', 'INT', 6.0",
            "null",
            "null",
            Some(("vat_category", "RED")),
        ),
        (
            "'PT-MA', 'RED', 22",
            "null",
            "null",
            Some(("vat_category", "NOR")),
        ),
        (
            "'PT', 'INT', 12.5",
            "null",
            "null",
            Some(("vat_percent", "13")),
        ),
        // Neither the region nor the kind of VAT were changed.
        ("'PT', 'NOR', 9", "null", "null", Some(("", "PT-AC INT"))),
        ("'PT', 'NOR', 12", "null", "null", Some(("", "PT-MA INT"))),
        (
            "'PT', 'NOR', 4",
            "null",
            "null",
            Some(("", "PT-AC RED, PT-MA RED")),
        ),
        (
            "'PT-AC', 'NOR', 4",
            "null",
            "null",
            Some(("", "PT-AC RED, PT-MA RED")),
        ),
        // The one of another region, or of two.
        (
            "'PT-AC', 'NOR', 23",
            "null",
            "null",
            Some(("tax_region", "PT")),
        ),
        (
            "'PT', 'RED', 4",
            "null",
            "null",
            Some(("tax_region", "PT-AC, PT-MA")),
        ),
        (
            "'PT', 'INT', 12",
            "null",
            "null",
            Some(("tax_region", "PT-MA")),
        ),
        ("'PT-MA', 'NOR', 22", "null", "null", None),
        // It went down to 4% that day (Ofício Circulado n.º 25045/2024). We don't know the one before.
        (
            "'PT-MA', 'RED', 5",
            october,
            "null",
            Some(("vat_percent", "4")),
        ),
        ("'PT-MA', 'RED', 5", october, "'2024-09-30'", None),
        ("'PT-MA', 'RED', 5", "'2024-09-30'", october, None),
        ("'PT-MA', 'RED', 5", "'2024-09-30'", "null", None),
        // Nor the ones of other countries.
        ("'ES', 'NOR', 5", "null", "null", None),
        ("'PT', 'ISE', 0", "null", "null", None),
        // Already refused.
        ("'PT', 'NOR', 0", "null", "null", None),
        ("'PT', 'NOR', 101", "null", "null", None),
        ("'PT', 'ISE', 5", "null", "null", None),
    ] {
        let change = format!(
            "update drafts set date = {date};
             update draft_lines set (tax_region, vat_category, vat_percent) = ({tax}),
                 tax_point_date = {sold} where line_number = 3"
        );
        run(&mut it, &change).await;
        let checked = check(&it, draft).await;
        let odd: Vec<_> = usual
            .map(|(field, _)| ("unusual_vat_rate", 2, field))
            .into_iter()
            .collect();
        assert_eq!(told(&checked.warnings), odd, "{change}");
        let values: Vec<_> = checked
            .warnings
            .iter()
            .map(|it| it.value.as_deref())
            .collect();
        assert_eq!(
            values,
            usual
                .map(|(_, value)| Some(value))
                .into_iter()
                .collect::<Vec<_>>()
        );
        let expected: &[_] = if usual.is_some() {
            &[Warning::UnusualVatRate]
        } else {
            &[]
        };
        assert_eq!(checked.to_confirm, expected);
        // Issuing says the same, with the same lines, before it signs anything.
        if usual.is_some() {
            let Err(IssueError::NeedsConfirmation { warnings, details }) =
                it.try_issue(draft).await
            else {
                panic!("{change}");
            };
            assert_eq!(warnings, expected);
            assert_eq!(details, checked.warnings);
        }
    }
    // A line that still can't be calculated has no amount, but its rate is already there.
    let unfinished = "update drafts set date = null;
        update draft_lines set (tax_region, vat_category, vat_percent) = ('PT', 'NOR', 5),
            quantity = null, tax_point_date = null where line_number = 3";
    run(&mut it, unfinished).await;
    let checked = check(&it, draft).await;
    assert_eq!(told(&checked.problems), [("required", 2, "quantity")]);
    assert_eq!(checked.lines[1], LineAmounts::default());
    assert_eq!(
        told(&checked.warnings),
        [("unusual_vat_rate", 2, "vat_percent")]
    );
    run(&mut it, "update draft_lines set quantity = 2").await;
    let both = "update drafts set date = null;
        update draft_lines set (tax_region, vat_category, vat_percent) = ('PT', 'NOR', 5),
            tax_point_date = null";
    run(&mut it, both).await;
    let checked = check(&it, draft).await;
    assert_eq!(checked.problems, []);
    // Each line is there, and it's confirmed once.
    assert_eq!(
        told(&checked.warnings),
        [1, 2].map(|line| ("unusual_vat_rate", line, "vat_percent"))
    );
    assert_eq!(checked.to_confirm, [Warning::UnusualVatRate]);
    let clock = it
        .try_issue_confirming(draft, &[Warning::ClockBehind])
        .await;
    assert!(matches!(clock, Err(IssueError::NeedsConfirmation { .. })));
    let (_, document) = agree(&it, draft).await;
    assert_eq!(document.unwrap().document_number, "FT A/1");
    let log = "select string_agg(user_code || ' ' || action, ', ') from audit_log
        where action like 'confirmed%'";
    let log = it.company.get::<String>(&mut it.app, log).await;
    assert_eq!(log, "ana confirmed an unusual VAT rate");
}

/// It's legal, and someone may have forgotten the price. Nobody has to confirm it.
#[tokio::test]
async fn a_line_that_costs_nothing_is_only_told() {
    let mut it = setup().await;
    for (change, field) in [
        ("unit_price = 0", "unit_price"),
        ("unit_price = 0.00, discount_percent = 100", "unit_price"),
        ("discount_percent = 100", "discount_percent"),
    ] {
        let draft = it.company.draft(&mut it.app).await;
        let change = format!("update draft_lines set {change} where line_number = 3");
        run(&mut it, &change).await;
        let (checked, document) = agree(&it, draft).await;
        assert!(document.is_some());
        assert_eq!(told(&checked.warnings), [("free_line", 2, field)]);
        assert_eq!(checked.to_confirm, []);
    }
    let draft = it.company.draft(&mut it.app).await;
    let almost = "update draft_lines set unit_price = 0.01, discount_percent = 99.99";
    run(&mut it, almost).await;
    assert_eq!(check(&it, draft).await.warnings, []);
}

/// Its lines have the rate and the price of the invoice, and nobody can change them there.
#[tokio::test]
async fn a_note_says_nothing_about_the_rates_and_prices_of_its_invoice() {
    let mut it = setup().await;
    let sale = it.company.draft(&mut it.app).await;
    let odd = "update draft_lines set vat_percent = 5;
        update draft_lines set unit_price = 0 where line_number = 3";
    run(&mut it, odd).await;
    let (checked, invoice) = agree(&it, sale).await;
    assert_eq!(
        told(&checked.warnings),
        [
            ("unusual_vat_rate", 1, "vat_percent"),
            ("unusual_vat_rate", 2, "vat_percent"),
            ("free_line", 2, "unit_price"),
        ]
    );
    let invoice = invoice.unwrap().id;
    // After the credit note, half a unit is left of the first line. A debit note only has what costs more.
    let returned = [(1, "1", "10.01"), (2, "1", "0")];
    for (kind, code, lines) in [
        ("NC", "N", &returned[..]),
        ("ND", "D", &[(1, "0.5", "1")][..]),
    ] {
        let series = it.company.add_series(&mut it.app, kind, code).await;
        let note = it.company.note(&mut it.app, series, invoice, lines).await;
        let checked = check(&it, note).await;
        assert_eq!(
            (checked.problems, checked.warnings),
            (vec![], vec![]),
            "{kind}"
        );
        assert_eq!(checked.to_confirm, []);
        it.try_issue(note).await.unwrap();
    }
}

/// The new rate of a note that corrects only the VAT is the only one that someone writes in a note. It's the one of
/// the day of the invoice (Código do IVA, article 18(9)), and never of another region.
#[tokio::test]
async fn the_new_rate_of_a_note_is_also_looked_at() {
    let mut it = setup().await;
    let notes = it.company.add_series(&mut it.app, "NC", "N").await;
    for (date, sold, due, expected) in [
        ("null", "'PT', 'NOR', 23", "'INT', 13", None),
        // Madeira has it, but the note can't go there.
        (
            "null",
            "'PT', 'NOR', 23",
            "'NOR', 22",
            Some(("vat_percent", "23")),
        ),
        (
            "null",
            "'PT', 'NOR', 23",
            "'NOR', 13",
            Some(("vat_category", "INT")),
        ),
        // The day after, it was 4%. That day, we don't know.
        ("'2024-09-30'", "'PT-MA', 'NOR', 22", "'RED', 5", None),
        (
            "'2024-10-01'",
            "'PT-MA', 'NOR', 22",
            "'RED', 5",
            Some(("vat_percent", "4")),
        ),
    ] {
        let sale = it.company.draft(&mut it.app).await;
        let series = it
            .company
            .add_series(&mut it.app, "FT", &format!("S{}", sale.simple()))
            .await;
        let change = format!(
            "update drafts set date = {date}, series_id = '{series}';
             update draft_lines set (tax_region, vat_category, vat_percent) = ({sold})"
        );
        run(&mut it, &change).await;
        let invoice = it.try_issue(sale).await.unwrap();
        let note = Uuid::now_v7();
        let insert = format!(
            "insert into drafts (company_id, id, series_id, corrects_document_id, correction_reason)
                 values ('{0}', '{note}', '{notes}', '{1}', 'Taxa');
             insert into draft_lines (company_id, draft_id, line_number, corrects_line, corrects_vat,
                     vat_category, vat_percent)
                 values ('{0}', '{note}', 1, 1, true, {due})",
            it.company.id, invoice.id
        );
        run(&mut it, &insert).await;
        let checked = check(&it, note).await;
        assert_eq!(checked.problems, [], "{due}");
        let found: Vec<_> = checked
            .warnings
            .iter()
            .map(|it| (it.field.unwrap(), it.value.as_deref().unwrap()))
            .collect();
        assert_eq!(found, Vec::from_iter(expected), "{sold}: {due}");
        let alone = it.try_issue(note).await;
        let asked = matches!(alone, Err(IssueError::NeedsConfirmation { .. }));
        assert_eq!(asked, expected.is_some(), "{:?}", alone.err());
        if asked {
            assert!(issue(&it, &checked).await.is_ok());
        }
    }
}

/// Someone may be issuing in the same series, and that can take some seconds.
#[tokio::test]
async fn checking_waits_for_nobody() {
    let mut it = setup().await;
    let draft = it.company.draft(&mut it.app).await;
    let mut busy = it.server.connect(ADMIN).await;
    let lock = "begin; select from series for update; select from drafts for update";
    busy.execute(lock).await.unwrap();
    let company = it.company.id;
    let checking = it.issuer.check_draft(company, &it.company.ana, draft);
    let checked = timeout(Duration::from_secs(5), checking).await;
    assert_eq!(checked.unwrap().unwrap().problems, []);
}

#[tokio::test]
async fn a_changed_document_stops_the_company() {
    let mut it = setup().await;
    it.issue().await;
    let draft = it.company.draft(&mut it.app).await;
    let elsewhere = it.company.draft_in(&mut it.app, 1).await;
    it.tamper("update documents set customer_name = 'Outro'")
        .await;
    let result = it
        .issuer
        .check_draft(it.company.id, &it.company.ana, draft)
        .await;
    assert!(
        matches!(result, Err(DraftError::Other(IssueError::Stopped))),
        "{result:?}"
    );
    assert!(it.is_stopped().await);
    // From then on it's one more thing to tell, and whoever is writing sees the others too.
    run(&mut it, "update draft_lines set quantity = null").await;
    for draft in [draft, elsewhere] {
        let checked = check(&it, draft).await;
        assert_eq!(
            told(&checked.problems),
            [
                ("company_stopped", 0, ""),
                ("required", 1, "quantity"),
                ("required", 2, "quantity"),
            ]
        );
    }
}

#[tokio::test]
async fn a_company_only_checks_its_own_drafts() {
    let mut it = setup().await;
    let draft = it.company.draft(&mut it.app).await;
    let other = Company::another(&it.server, 1).await;
    let result = it.issuer.check_draft(other.id, &other.ana, draft).await;
    assert!(matches!(
        result,
        Err(DraftError::Other(IssueError::NotFound))
    ));
}

/// The database stops at the first thing that a note can't correct, whatever the line.
#[tokio::test]
async fn says_everything_that_is_wrong_with_a_note() {
    let mut it = setup().await;
    let invoice = it.issue().await;
    let notes = it.company.add_series(&mut it.app, "NC", "N").await;
    let lines = [
        (1, "2", "10"),
        (2, "1", "60"),
        (1, "0", "1"),
        (1, "1", "0"),
        (9, "1", "1"),
        (2, "1", "45"),
        (1, "1", "1"),
    ];
    let note = it.company.note(&mut it.app, notes, invoice.id, &lines);
    let note = note.await;
    let change = "update drafts set correction_reason = ' ', date = '2020-01-01';
        update draft_lines set units_returned = false where line_number = 4;
        update draft_lines set units_returned = null where line_number = 7";
    run(&mut it, change).await;
    let by_line = [
        ("too_much_quantity", 1, "quantity"),
        ("price_too_high", 2, "unit_price"),
        ("no_quantity", 3, "quantity"),
        ("changes_nothing", 4, "unit_price"),
        ("not_found", 5, "corrects_line"),
        ("return_or_discount", 7, "units_returned"),
    ];
    let mut expected = vec![
        ("required", 0, "corrects.reason"),
        ("before_invoice", 0, "date"),
    ];
    expected.extend(by_line);
    assert_eq!(told(&check(&it, note).await.problems), expected);

    // Only the lines are left.
    let fix = "update drafts set correction_reason = 'Devolução', date = null;
        delete from draft_lines where line_number not in (1, 2, 6)";
    run(&mut it, fix).await;
    let (checked, _) = agree(&it, note).await;
    assert_eq!(told(&checked.problems), by_line[..2]);

    // Each line fits, but not both.
    let halves = "delete from draft_lines where line_number = 2;
        update draft_lines set corrects_line = 1, quantity = 1, unit_price = 10";
    run(&mut it, halves).await;
    let (checked, _) = agree(&it, note).await;
    assert_eq!(
        told(&checked.problems),
        [("too_much_quantity", 2, "quantity")]
    );

    it.company
        .cancel(&it.issuer, invoice.id, "x")
        .await
        .unwrap();
    let (checked, _) = agree(&it, note).await;
    assert_eq!(
        told(&checked.problems),
        [
            ("invoice_cancelled", 0, "corrects.invoice_id"),
            ("too_much_quantity", 2, "quantity"),
        ]
    );
}

/// What only depends on the invoice shows even while the lines have other problems.
#[tokio::test]
async fn says_what_is_wrong_with_the_invoice_at_once() {
    let mut it = setup().await;
    let invoice = it.issue().await;
    let notes = it.company.add_series(&mut it.app, "NC", "N").await;
    let everything = [(1, "1.50", "10.01"), (2, "2", "45")];
    let note = it.company.note(&mut it.app, notes, invoice.id, &everything);
    let note = note.await;
    assert!(agree(&it, note).await.1.is_some());
    let unfinished = "update draft_lines set quantity = null";
    for (corrected, code) in [(invoice.id, "already_credited"), (note, "not_an_invoice")] {
        let line = [(1, "1", "1")];
        let draft = it.company.note(&mut it.app, notes, corrected, &line).await;
        run(&mut it, unfinished).await;
        let (checked, _) = agree(&it, draft).await;
        assert_eq!(
            told(&checked.problems),
            [
                (code, 0, "corrects.invoice_id"),
                ("required", 1, "quantity"),
            ]
        );
        run(&mut it, "delete from drafts").await;
    }
}

/// A long note is checked while someone writes it.
#[tokio::test]
async fn a_long_note_does_not_take_long() {
    let mut it = setup().await;
    let draft = it.company.draft(&mut it.app).await;
    let long = format!(
        "delete from draft_lines;
         insert into draft_lines (company_id, draft_id, line_number, product_id, quantity,
                 unit_price, vat_category, vat_percent)
             select '{}', '{draft}', n, '{}', 2, 10, 'NOR', 23 from generate_series(1, 1000) n",
        it.company.id, it.company.product
    );
    run(&mut it, &long).await;
    let invoice = it.try_issue(draft).await.unwrap();
    let notes = it.company.add_series(&mut it.app, "NC", "N").await;
    let lines: Vec<_> = (1..=1000).map(|line| (line, "3", "10")).collect();
    let note = it.company.note(&mut it.app, notes, invoice.id, &lines);
    let note = note.await;
    let reason = "update drafts set correction_reason = null";
    run(&mut it, reason).await;
    let limit = Duration::from_secs(8);
    let checked = timeout(limit, check(&it, note)).await.unwrap();
    let mut expected = vec![("required", 0, "corrects.reason")];
    expected.extend((1..=1000).map(|line| ("too_much_quantity", line, "quantity")));
    assert_eq!(told(&checked.problems), expected);
    run(&mut it, "update draft_lines set quantity = 1").await;
    let checked = timeout(limit, check(&it, note)).await.unwrap();
    assert_eq!(
        told(&checked.problems),
        [("required", 0, "corrects.reason")]
    );
}

/// The last note shows the cents that it takes from the ones before it, and they are the ones that it's issued
/// with (docs/duvidas-at.md, 7.1). If another one is issued in between, someone has to look again.
#[tokio::test]
async fn shows_the_cents_that_a_note_settles() {
    let mut it = setup().await;
    let draft = it.company.draft(&mut it.app).await;
    run(
        &mut it,
        "update draft_lines set quantity = 3, unit_price = 10.02, discount_percent = 0",
    )
    .await;
    run(&mut it, "delete from draft_lines where line_number = 3").await;
    let invoice = it.try_issue(draft).await.unwrap();
    let notes = it.company.add_series(&mut it.app, "NC", "N").await;
    let unit = [(1, "1", "10.02")];
    let first = it.company.note(&mut it.app, notes, invoice.id, &unit).await;
    let second = it.company.note(&mut it.app, notes, invoice.id, &unit).await;
    // Alone, each of them would have the same.
    let seen = check(&it, second).await;
    let totals = |checked: &DraftCheck| {
        let totals = checked.totals.clone().unwrap();
        (totals.net, totals.vat, totals.lines_add_up)
    };
    assert_eq!(totals(&seen), ("10.02".into(), "2.3046".into(), true));
    let settled = |checked: &DraftCheck| {
        let settled = checked.totals.clone().unwrap().settled;
        settled.map(|it| (it.net, it.vat, it.gross))
    };
    assert_eq!(settled(&seen), None);
    assert!(agree(&it, first).await.1.is_some());
    assert!(matches!(
        issue(&it, &seen).await,
        Err(IssueError::DraftChanged)
    ));
    let (checked, document) = agree(&it, second).await;
    assert_eq!(told(&checked.warnings), []);
    assert_eq!(totals(&checked), ("10.0204".into(), "2.3046".into(), true));
    // The same that the PDF says in words.
    assert_eq!(
        settled(&checked),
        Some(("0.00".into(), "0.00".into(), "0.01".into()))
    );
    assert_eq!(document.unwrap().lines[0].unit_price, "10.02");
}

/// The lines of a note may not add up to its total without any other note, and they may do it when the note
/// settles something. The screen can't guess one from the other.
#[tokio::test]
async fn settling_is_not_the_same_as_not_adding_up() {
    let mut it = setup().await;
    let notes = it.company.add_series(&mut it.app, "NC", "N").await;
    for (price, returned, expected) in [
        (
            "0.335",
            [&[(1, "1"), (2, "1")][..], &[(1, "1")]],
            [
                // 0.34 twice, and the base is 0.67.
                (false, Some(("0.00", "0.01"))),
                // 0.34, and the base is 0.33. What it settles already explains it.
                (true, Some(("-0.01", "0.00"))),
            ],
        ),
        (
            "0.002",
            [&[(1, "54")], &[(1, "1")]],
            [(true, None), (true, None)],
        ),
    ] {
        let draft = it.company.draft(&mut it.app).await;
        run(
            &mut it,
            &format!(
                "update draft_lines set quantity = 55, unit_price = {price}, discount_percent = 0,
                     vat_category = 'NOR', vat_percent = 23, exemption_code = null
                     where draft_id = '{draft}'"
            ),
        )
        .await;
        let invoice = it.try_issue(draft).await.unwrap();
        for (lines, (adds_up, settled)) in returned.into_iter().zip(expected) {
            let lines: Vec<_> = lines
                .iter()
                .map(|(line, units)| (*line, *units, price))
                .collect();
            let note = it
                .company
                .note(&mut it.app, notes, invoice.id, &lines)
                .await;
            let (checked, document) = agree(&it, note).await;
            assert!(document.is_some());
            let totals = checked.totals.unwrap();
            let found = totals.settled.as_ref();
            let found = found.map(|it| (it.net.as_str(), it.gross.as_str()));
            assert_eq!((totals.lines_add_up, found), (adds_up, settled), "{price}");
        }
    }
}

/// Units that come back count even without a cent. A lower price that takes nothing isn't a note, not even if the
/// notes before it are what already took its cent.
#[tokio::test]
async fn a_lower_price_that_takes_nothing_is_not_issued() {
    let mut it = setup().await;
    let draft = it.company.draft(&mut it.app).await;
    run(
        &mut it,
        "update draft_lines set quantity = 4, unit_price = 0.006 where line_number = 1",
    )
    .await;
    let invoice = it.try_issue(draft).await.unwrap();
    let notes = it.company.add_series(&mut it.app, "NC", "N").await;
    // With its VAT, 0.006 is a cent, and 0.003 isn't. A return can be worth nothing.
    for (returned, price, issued) in [
        (false, "0.003", false),
        (true, "0.003", true),
        (false, "0.006", true),
    ] {
        let unit = [(1, "1", price)];
        let note = it.company.note(&mut it.app, notes, invoice.id, &unit).await;
        run(
            &mut it,
            &format!(
                "update draft_lines set units_returned = {returned} where draft_id = '{note}'"
            ),
        )
        .await;
        let (checked, document) = agree(&it, note).await;
        assert_eq!(document.is_some(), issued);
        if !issued {
            assert_eq!(told(&checked.problems), [("too_little", 1, "unit_price")]);
        }
    }
}

/// The base is over, and the last unit still takes a cent of VAT. The check and the database have to agree that the
/// invoice wasn't credited in full, and then that it was.
#[tokio::test]
async fn the_last_cent_of_vat_is_still_left() {
    let mut it = setup().await;
    let draft = it.company.draft(&mut it.app).await;
    let cheap = "delete from draft_lines where line_number = 3;
        update draft_lines set quantity = 3, unit_price = 0.008, discount_percent = 0";
    run(&mut it, cheap).await;
    let invoice = it.try_issue(draft).await.unwrap();
    let notes = it.company.add_series(&mut it.app, "NC", "N").await;
    for (units, expected) in [
        ("2", Some(["0.016", "0.00368"])),
        ("1", Some(["0.008", "0.00184"])),
        ("1", None),
    ] {
        let lines = [(1, units, "0.008")];
        let note = it
            .company
            .note(&mut it.app, notes, invoice.id, &lines)
            .await;
        let (checked, document) = agree(&it, note).await;
        let found = document.as_ref().map(|it| [&*it.net, &*it.vat]);
        assert_eq!(found, expected);
        let is_over = told(&checked.problems)
            .iter()
            .any(|it| it.0 == "already_credited");
        assert_eq!(is_over, expected.is_none());
    }
}

/// The quantity and the price fit, but a discount already took some of the value.
#[tokio::test]
async fn says_which_line_has_no_value_left() {
    let mut it = setup().await;
    let draft = it.company.draft(&mut it.app).await;
    let sale = "update draft_lines set quantity = 10, unit_price = 100, discount_percent = 0";
    run(&mut it, sale).await;
    let invoice = it.try_issue(draft).await.unwrap();
    let notes = it.company.add_series(&mut it.app, "NC", "N").await;
    let discount = [(2, "10", "10")];
    let note = it.company.note(&mut it.app, notes, invoice.id, &discount);
    let note = note.await;
    let only_a_discount = "update draft_lines set units_returned = false";
    run(&mut it, only_a_discount).await;
    assert!(agree(&it, note).await.1.is_some());

    let all_of_it = [(1, "10", "100"), (2, "9.5", "100"), (2, "1", "1")];
    let note = it.company.note(&mut it.app, notes, invoice.id, &all_of_it);
    let note = note.await;
    let (checked, _) = agree(&it, note).await;
    assert_eq!(
        told(&checked.problems),
        [
            ("too_much_value", 2, "unit_price"),
            // The units of the line before still count.
            ("too_much_quantity", 3, "quantity"),
        ]
    );
    assert_eq!(checked.totals, None);

    // It asks for something, but nothing is left of that line. That isn't changing nothing.
    let rest = it
        .company
        .note(&mut it.app, notes, invoice.id, &[(2, "10", "90")]);
    let rest = rest.await;
    assert!(agree(&it, rest).await.1.is_some());
    let note = it
        .company
        .note(&mut it.app, notes, invoice.id, &[(2, "1", "5")]);
    let note = note.await;
    run(&mut it, only_a_discount).await;
    let (checked, _) = agree(&it, note).await;
    assert_eq!(
        told(&checked.problems),
        [("too_much_value", 1, "unit_price")]
    );
    assert_eq!(checked.totals, None);
}

/// A rule that only the database has still shows before issuing.
#[tokio::test]
async fn says_what_only_issuing_would_find() {
    let mut it = setup().await;
    let invoice = it.issue().await;
    let notes = it.company.add_series(&mut it.app, "NC", "N").await;
    let unit = [(1, "1", "1")];
    let note = it.company.note(&mut it.app, notes, invoice.id, &unit).await;
    assert_eq!(told(&check(&it, note).await.problems), []);

    let mut owner = it.server.connect(OWNER).await;
    let new_rule = "create or replace function check_correction(p_document jsonb) returns void
        language plpgsql as $$
        begin
            raise exception 'a new rule' using errcode = 'restrict_violation';
        end $$";
    owner.execute(new_rule).await.unwrap();
    let checked = check(&it, note).await;
    assert_eq!(told(&checked.problems), [("refused", 0, "")]);
    assert!(matches!(
        issue(&it, &checked).await,
        Err(IssueError::Database(_))
    ));
}

#[tokio::test]
async fn says_what_is_wrong_with_a_correction_of_vat() {
    let mut it = setup().await;
    let consumer = it.company.draft(&mut it.app).await;
    let change = "update drafts set customer_id = null, final_consumer = true";
    run(&mut it, change).await;
    let invoice = it.try_issue(consumer).await.unwrap();
    let debit = it.company.add_series(&mut it.app, "ND", "D").await;
    let note = Uuid::now_v7();
    let insert = format!(
        "insert into drafts (company_id, id, series_id, corrects_document_id, correction_reason)
             values ('{0}', '{note}', '{debit}', '{1}', 'Taxa');
         insert into draft_lines (company_id, draft_id, line_number, corrects_line, corrects_vat,
                 vat_category, vat_percent, quantity, unit_price)
             values ('{0}', '{note}', 1, 1, true, 'RED', 6, null, null),
                 ('{0}', '{note}', 2, 2, true, 'NOR', 23, null, null),
                 ('{0}', '{note}', 3, 2, true, 'ISE', 0, null, null),
                 ('{0}', '{note}', 4, 1, false, null, null, 1, 1)",
        it.company.id, invoice.id
    );
    run(&mut it, &insert).await;
    let (checked, _) = agree(&it, note).await;
    assert_eq!(
        told(&checked.problems),
        [
            ("vat_in_price", 0, "corrects.price_without_vat"),
            ("other_kind_of_note", 1, "vat_percent"),
            ("same_rate", 2, "vat_percent"),
            ("only_vat", 3, "corrects_line"),
            ("required", 3, "exemption_code"),
            ("other_kind_of_note", 3, "vat_percent"),
            ("only_vat", 4, "corrects_vat"),
        ]
    );
}

/// Whether the price was agreed without VAT has nothing to do with what the lines can correct.
#[tokio::test]
async fn a_question_about_the_price_hides_nothing() {
    let mut it = setup().await;
    let sale = it.company.draft(&mut it.app).await;
    let consumer = "update drafts set customer_id = null, final_consumer = true;
        update draft_lines set vat_category = 'RED', vat_percent = 6";
    run(&mut it, consumer).await;
    let invoice = it.try_issue(sale).await.unwrap();
    let debit = it.company.add_series(&mut it.app, "ND", "D").await;
    let more = it
        .company
        .note(&mut it.app, debit, invoice.id, &[(1, "1", "1")]);
    let more = more.await;
    assert!(agree(&it, more).await.1.is_some());
    let correction = correct_vat(&mut it, debit, invoice.id, &[1]).await;
    let (checked, _) = agree(&it, correction).await;
    assert_eq!(
        told(&checked.problems),
        [
            ("vat_in_price", 0, "corrects.price_without_vat"),
            ("debited_before", 1, "corrects_line"),
        ]
    );
}

/// There is nothing left to correct in a line that came back.
#[tokio::test]
async fn says_which_line_changes_nothing() {
    let mut it = setup().await;
    let sale = it.company.draft(&mut it.app).await;
    let reduced = "update draft_lines set vat_category = 'RED', vat_percent = 6";
    run(&mut it, reduced).await;
    let invoice = it.try_issue(sale).await.unwrap();
    let credit = it.company.add_series(&mut it.app, "NC", "N").await;
    let first = [(1, "1.50", "10.01")];
    let returned = it.company.note(&mut it.app, credit, invoice.id, &first);
    let returned = returned.await;
    assert!(agree(&it, returned).await.1.is_some());
    let debit = it.company.add_series(&mut it.app, "ND", "D").await;
    let correction = correct_vat(&mut it, debit, invoice.id, &[2, 1]).await;
    let (checked, _) = agree(&it, correction).await;
    assert_eq!(
        told(&checked.problems),
        [("changes_nothing", 2, "corrects_line")]
    );
}

/// A draft of a note that gives these lines the normal rate.
async fn correct_vat(it: &mut Setup, series: Uuid, invoice: Uuid, lines: &[u16]) -> Uuid {
    let (company, draft) = (it.company.id, Uuid::now_v7());
    let mut sql = format!(
        "insert into drafts (company_id, id, series_id, corrects_document_id, correction_reason)
             values ('{company}', '{draft}', '{series}', '{invoice}', 'Taxa')"
    );
    for (number, line) in (1..).zip(lines) {
        sql += &format!(
            ";insert into draft_lines (company_id, draft_id, line_number, corrects_line,
                     corrects_vat, vat_category, vat_percent)
                 values ('{company}', '{draft}', {number}, {line}, true, 'NOR', 23)"
        );
    }
    run(it, &sql).await;
    draft
}

/// Adding up is one more thing that can go wrong, whatever else is missing.
#[tokio::test]
async fn says_that_it_cannot_be_added_up_next_to_the_rest() {
    let mut it = setup().await;
    let draft = it.company.draft(&mut it.app).await;
    let change = "update drafts set customer_id = null;
        update draft_lines set unit_price = 1, discount_percent = 0,
            quantity = case line_number when 1 then 9999999999999 else 0.0000000000000001 end";
    run(&mut it, change).await;
    let (checked, _) = agree(&it, draft).await;
    assert_eq!(
        told(&checked.problems),
        [("required", 0, "customer"), ("too_precise", 2, "quantity")]
    );
}

/// The day changes after reading the draft and before reading the series.
#[tokio::test]
async fn checks_again_if_the_day_changes_meanwhile() {
    let mut it = setup().await;
    let draft = it.company.draft(&mut it.app).await;
    let mut owner = it.server.connect(OWNER).await;
    // The first time that someone reads the draft, it's still the day before. Nothing can be written then, so what says
    // that it was read is a lock, which stays with the connection.
    let yesterday = |lock: i32| {
        format!(
            "create or replace function shown_draft_json(p_draft uuid) returns jsonb language plpgsql volatile as $$
             declare
                 was_read boolean := exists (
                     select from pg_locks where locktype = 'advisory' and objid = {lock}
                 );
             begin
                 perform pg_try_advisory_lock({lock});
                 return draft_today(p_draft) || case when was_read then '{{}}' else '{{\"today\": \"2000-01-01\"}}' end::jsonb;
             end $$"
        )
    };
    let rename = "alter function shown_draft_json rename to draft_today";
    owner.execute(rename).await.unwrap();
    owner.execute(AssertSqlSafe(yesterday(1))).await.unwrap();
    let checked = check(&it, draft).await;
    assert_eq!(told(&checked.problems), []);
    assert_ne!(checked.draft.shown.today.as_deref(), Some("2000-01-01"));
    let read = "select count(*) from pg_locks where locktype = 'advisory' and objid = 1";
    assert_eq!(it.company.get::<i64>(&mut it.app, read).await, 1);
    // The other tests don't fail for this either.
    owner.execute(AssertSqlSafe(yesterday(2))).await.unwrap();
    assert!(it.try_issue(draft).await.is_ok());
}

/// Our limit. A document that is too long would never have a PDF.
#[tokio::test]
async fn says_that_there_are_too_many_lines() {
    let mut it = setup().await;
    let draft = it.company.draft(&mut it.app).await;
    let more = "insert into draft_lines (company_id, draft_id, line_number, product_id, quantity,
            unit_price, vat_category, vat_percent)
        select company_id, draft_id, 3 + n, product_id, 1, 1, 'NOR', 23
        from draft_lines, generate_series(1, 1999) n where line_number = 1";
    run(&mut it, more).await;
    let (checked, _) = agree(&it, draft).await;
    assert_eq!(told(&checked.problems), [("too_many_lines", 0, "lines")]);
    // Whoever is issuing in the same series doesn't wait for it.
    let mut busy = it.server.connect(ADMIN).await;
    let lock = "begin; select from series for update";
    busy.execute(lock).await.unwrap();
    let refused = timeout(Duration::from_secs(5), issue(&it, &checked)).await;
    assert!(matches!(refused, Ok(Err(IssueError::Invalid(_)))));
    busy.execute("rollback").await.unwrap();

    run(&mut it, "delete from draft_lines where line_number = 1").await;
    assert!(agree(&it, draft).await.1.is_some());
}

/// An invoice from before the limit can still be credited with all of its lines at once.
#[tokio::test]
async fn only_a_credit_note_with_each_line_once_can_be_longer() {
    let mut it = setup().await;
    it.issue().await;
    let invoice = it.old_invoice(2002, "").await.id;
    let credit = it.company.add_series(&mut it.app, "NC", "N").await;
    let debit = it.company.add_series(&mut it.app, "ND", "D").await;
    let each: Vec<_> = (1..=2002).map(|line| (line, "1", "1")).collect();
    let mut twice = each.clone();
    twice[2001] = (1, "1", "1");
    let mut wrong = each.clone();
    wrong[2001] = (3000, "1", "1");
    let mut half = vec![(1, "0.0001", "1"); 2000];
    half[0] = (2, "2", "1");
    let too_long = ("too_many_lines", 0, "lines");
    for (series, lines, expected) in [
        (debit, &each, &[too_long][..]),
        (credit, &half, &[("too_much_quantity", 1, "quantity")]),
        (
            credit,
            &twice,
            &[too_long, ("too_much_quantity", 2002, "quantity")],
        ),
        (
            credit,
            &wrong,
            &[too_long, ("not_found", 2002, "corrects_line")],
        ),
    ] {
        let note = it.company.note(&mut it.app, series, invoice, lines).await;
        let (checked, _) = agree(&it, note).await;
        assert_eq!(told(&checked.problems), expected);
    }
    let vat = correct_vat(&mut it, credit, invoice, &[]).await;
    let all = format!(
        "insert into draft_lines (company_id, draft_id, line_number, corrects_line, corrects_vat,
                 vat_category, vat_percent)
             select '{}', '{vat}', n, n, true, 'RED', 6 from generate_series(1, 2001) n",
        it.company.id
    );
    run(&mut it, &all).await;
    let (checked, _) = agree(&it, vat).await;
    assert_eq!(told(&checked.problems), [too_long]);
    let note = it.company.note(&mut it.app, credit, invoice, &each).await;
    assert!(agree(&it, note).await.1.is_some());
}

fn shown_name_or_nif(checked: &DraftCheck, field: &str) -> String {
    let customer = checked.draft.shown.customer.clone().unwrap();
    match field {
        "customer.nif" => customer.nif.unwrap(),
        _ => customer.name,
    }
}

/// What is wrong may be something that nobody sees, so the answer has to say what to do. With documents,
/// the NIF never changes, and the name only does once there is a NIF (Despacho n.º 8632/2014, 3.3.3 and
/// 3.3.4).
#[tokio::test]
async fn says_what_to_do_if_documents_locked_the_customer() {
    let mut it = setup().await;
    let draft = it.company.draft(&mut it.app).await;
    let nif = "customer.nif";
    let name = "customer.name";
    for (customer, has_documents, expected) in [
        (
            "nif = E'599999993\\u200b'",
            false,
            ("invalid_characters", 0, nif),
        ),
        ("nif = E'599999993\\u200b'", true, ("locked_nif", 0, nif)),
        ("nif = '5😀'", true, ("locked_nif", 0, nif)),
        (
            "name = 'Loja 😀', nif = '599999993'",
            true,
            ("cannot_print", 0, name),
        ),
        ("nif = null", false, ("cannot_print", 0, name)),
        ("nif = null", true, ("locked_name", 0, name)),
        (
            "name = '  ', nif = '999999990'",
            true,
            ("locked_name", 0, name),
        ),
    ] {
        // The table refuses some of these now, but may have them from before.
        let old = format!("update customers set {customer}, has_documents = {has_documents}");
        it.tamper(&old).await;
        let (checked, document) = agree(&it, draft).await;
        assert!(document.is_none());
        assert_eq!(told(&checked.problems), [expected], "{customer}");
        // What the PDF can't write is still said.
        let letters = checked.problems[0].value.as_deref();
        let in_text = Some("😀").filter(|it| shown_name_or_nif(&checked, expected.2).contains(it));
        assert_eq!(letters, in_text, "{customer}");
    }
    // With the NIF that was missing, the name can change too.
    let known = "update customers set nif = '599999993', name = 'Loja'";
    run(&mut it, known).await;
    let (checked, document) = agree(&it, draft).await;
    assert!(document.is_some(), "{:?}", checked.problems);

    // For a NIF, only another record is left.
    it.tamper("update customers set nif = E'599999993\\u200b'")
        .await;
    let draft = it.company.draft(&mut it.app).await;
    let another = "insert into customers (company_id, code, nif, name, address, city, postal_code,
                country)
            select company_id, 'C2', '599999993', name, address, city, postal_code, country
            from customers;
        update drafts set customer_id = (select id from customers where code = 'C2')";
    run(&mut it, another).await;
    let (checked, document) = agree(&it, draft).await;
    assert!(document.is_some(), "{:?}", checked.problems);
}

/// The PDF of a document has to show everything that it says.
#[tokio::test]
async fn says_which_letters_cannot_be_printed() {
    let mut it = setup().await;
    let draft = it.company.draft(&mut it.app).await;
    let odd = "update customers set name = 'Ana 😀 😀 北', address = E'\\u200b', city = '   ',
            postal_code = E'1000\\x7f';
        update products set description = 'Loja 🎂', unit = E'\\u3000';
        update draft_lines set description = E'\\u00ad' where line_number = 3";
    run(&mut it, odd).await;
    // The table refuses this one now, but may have it from before.
    it.tamper("update customers set nif = '5😀'").await;
    let (checked, _) = agree(&it, draft).await;
    assert_eq!(
        told(&checked.problems),
        [
            ("cannot_print", 0, "customer.nif"),
            ("cannot_print", 0, "customer.name"),
            ("required", 0, "customer.address"),
            ("required", 0, "customer.city"),
            ("cannot_print", 0, "customer.postal_code"),
            ("cannot_print", 1, "product.description"),
            ("required", 1, "product.unit"),
            ("required", 2, "description"),
            ("required", 2, "product.unit"),
        ]
    );
    let values: Vec<_> = checked.problems.iter().map(|it| it.value.clone()).collect();
    let letters = |it: &str| Some(it.to_string());
    assert_eq!(values[0..2], [letters("😀"), letters("😀北")]);
    assert_eq!(values[4..6], [letters("\u{7f}"), letters("🎂")]);
    // Whoever writes another description doesn't show the one of the product.
    let right = "update customers set name = 'Ana', address = 'Rua', city = 'Porto',
            postal_code = '4000', nif = '599999993';
        update products set unit = 'h';
        update draft_lines set description = 'Bolos'";
    run(&mut it, right).await;
    let (checked, document) = agree(&it, draft).await;
    assert!(document.is_some(), "{:?}", checked.problems);

    // A note takes the customer, the unit and the descriptions from an invoice that may be older than
    // this rule, and the rest is its own.
    let invoice = it.old_invoice(2, " 😀").await;
    let notes = it.company.add_series(&mut it.app, "NC", "N").await;
    let lines = [(1, "0.5", "1"), (2, "0.5", "1")];
    let note = it.company.note(&mut it.app, notes, invoice.id, &lines);
    let note = note.await;
    let own = "update drafts set correction_reason = E'\\u200b';
        update draft_lines set description = case line_number when 1 then 'Troca 😀'
            else 'Bolos 😀' end";
    run(&mut it, own).await;
    let (checked, _) = agree(&it, note).await;
    assert_eq!(
        told(&checked.problems),
        [
            ("required", 0, "corrects.reason"),
            ("cannot_print", 1, "description")
        ]
    );
    let right = "update drafts set correction_reason = 'Troca';
        update draft_lines set description = null where line_number = 1";
    run(&mut it, right).await;
    let (checked, document) = agree(&it, note).await;
    assert!(document.is_some(), "{:?}", checked.problems);
}

/// The units of a line count for the next ones, even if its price is wrong.
#[tokio::test]
async fn a_wrong_price_does_not_hide_the_units() {
    let mut it = setup().await;
    let invoice = it.issue().await;
    let notes = it.company.add_series(&mut it.app, "NC", "N").await;
    let lines = [(1, "1", "99"), (1, "1", "10")];
    let note = it.company.note(&mut it.app, notes, invoice.id, &lines);
    let note = note.await;
    let (checked, _) = agree(&it, note).await;
    assert_eq!(
        told(&checked.problems),
        [
            ("price_too_high", 1, "unit_price"),
            ("too_much_quantity", 2, "quantity"),
        ]
    );
    // Neither does one that isn't there, or that can't be one.
    for (change, code, field) in [
        ("unit_price = null", "required", "unit_price"),
        ("unit_price = -1", "negative", "unit_price"),
        (
            "unit_price = 10, discount_percent = 101",
            "out_of_range",
            "discount_percent",
        ),
    ] {
        let change = format!("update draft_lines set {change} where line_number = 1");
        run(&mut it, &change).await;
        let (checked, _) = agree(&it, note).await;
        assert_eq!(
            told(&checked.problems),
            [(code, 1, field), ("too_much_quantity", 2, "quantity")]
        );
    }
}

/// While a line doesn't say what it does, nobody knows whether the note changes nothing.
#[tokio::test]
async fn an_unfinished_line_may_still_change_something() {
    let mut it = setup().await;
    let invoice = it.issue().await;
    let notes = it.company.add_series(&mut it.app, "NC", "N").await;
    let lines = [(1, "0.0001", "0.01"), (2, "0.0001", "0.01")];
    let note = it.company.note(&mut it.app, notes, invoice.id, &lines);
    let note = note.await;
    let nothing = ("too_little", "unit_price");
    for (change, expected) in [
        (
            "update draft_lines set units_returned = case line_number when 1 then false end",
            &[("return_or_discount", 2, "units_returned")][..],
        ),
        (
            "update draft_lines set units_returned = false,
                quantity = case line_number when 1 then 0.0001 else 0 end",
            &[("no_quantity", 2, "quantity")],
        ),
        (
            "update draft_lines set quantity = 0.0001",
            &[(nothing.0, 1, nothing.1), (nothing.0, 2, nothing.1)],
        ),
    ] {
        run(&mut it, change).await;
        let (checked, _) = agree(&it, note).await;
        assert_eq!(told(&checked.problems), expected, "{change}");
    }
}

/// Around a correction of the VAT, the notes are in the order of their dates, whatever their series.
#[tokio::test]
async fn says_that_a_note_comes_too_early() {
    let mut it = setup().await;
    let draft = it.company.draft(&mut it.app).await;
    run(&mut it, "update drafts set date = '2026-06-01'").await;
    let invoice = it.try_issue(draft).await.unwrap();
    let first = it.company.add_series(&mut it.app, "NC", "N").await;
    let second = it.company.add_series(&mut it.app, "NC", "M").await;
    let correction = Uuid::now_v7();
    let insert = format!(
        "insert into drafts (company_id, id, series_id, corrects_document_id, correction_reason)
             values ('{0}', '{correction}', '{first}', '{1}', 'Taxa');
         insert into draft_lines (company_id, draft_id, line_number, corrects_line, corrects_vat,
                 vat_category, vat_percent)
             values ('{0}', '{correction}', 1, 1, true, 'RED', 6)",
        it.company.id, invoice.id
    );
    run(&mut it, &insert).await;
    assert!(agree(&it, correction).await.1.is_some());
    // The quantity is also wrong, and that shows at the same time.
    let lines = [(1, "2", "10")];
    let note = it
        .company
        .note(&mut it.app, second, invoice.id, &lines)
        .await;
    run(&mut it, "update drafts set date = '2026-06-02'").await;
    let (checked, _) = agree(&it, note).await;
    assert_eq!(
        told(&checked.problems),
        [
            ("before_other_notes", 0, "date"),
            ("too_much_quantity", 1, "quantity"),
        ]
    );
}

/// Numbers that look random and are the same every time.
struct Dice(u64);

impl Dice {
    /// From zero to `sides` - 1.
    fn roll(&mut self, sides: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        usize::try_from(self.0 % u64::try_from(sides).unwrap()).unwrap()
    }

    fn pick<'a>(&mut self, options: &[&'a str]) -> &'a str {
        options[self.roll(options.len())]
    }

    /// Something that is right, or one time in `rarity` something that may not be.
    fn usually<'a>(&mut self, rarity: usize, right: &[&'a str], odd: &[&'a str]) -> &'a str {
        let options = if self.roll(rarity) == 0 { odd } else { right };
        self.pick(options)
    }
}

/// Counts how many times each thing happened, to know that the cases are worth something.
#[derive(Default)]
struct Seen {
    issued: u32,
    refused: u32,
    codes: BTreeMap<&'static str, u32>,
}

impl Seen {
    fn add(&mut self, checked: &DraftCheck, document: Option<&Document>) {
        match document {
            Some(_) => self.issued += 1,
            None => self.refused += 1,
        }
        for problem in &checked.problems {
            *self.codes.entry(problem.code.code()).or_default() += 1;
        }
    }

    /// If the cases change, some of these may stop happening. Then they need other odds.
    fn assert_varied(&self, codes: &[&str]) {
        let Self {
            issued, refused, ..
        } = self;
        assert!(*issued > 50 && *refused > 50, "{issued} {refused}");
        for code in codes {
            assert!(self.codes.contains_key(code), "no {code}: {:?}", self.codes);
        }
    }
}

/// Texts of a length, one with a character that XML doesn't have, and some that a PDF can't show.
fn odd_text(dice: &mut Dice, longest: usize) -> String {
    let character = dice.pick(&["a", "ç", "😀"]);
    match dice.roll(8) {
        5 => "'a 😀 北'".into(),
        6 => dice
            .pick(&["'   '", "E'\\u200b'", "E' \\u00ad\\u3000'", "E'\\ufe0f'"])
            .into(),
        7 => dice
            .pick(&["E'a\\x7f'", "E'a\\u200bb'", "E'\\u1680'", "E'e\\u0301'"])
            .into(),
        0 => "''".into(),
        1 => "'a'".into(),
        2 => format!("repeat('{character}', {longest})"),
        3 => format!("repeat('{character}', {longest} + 1)"),
        _ => "E'a\\x01b'".into(),
    }
}

fn text_or(dice: &mut Dice, rarity: usize, right: &str, longest: usize) -> String {
    if dice.roll(rarity) == 0 {
        odd_text(dice, longest)
    } else {
        format!("'{right}'")
    }
}

#[tokio::test]
async fn whatever_passes_is_issued() {
    let mut it = setup().await;
    let mut dice = Dice(20261227);
    let mut seen = Seen::default();
    let company = it.company.id;
    let more = "insert into series (company_id, kind, code, validation_code, cash_vat)
        select id, kind, code, 'XXXX000' || n, n = 1
        from companies, (values (1, 'FT', 'CAIXA'), (2, 'FT', 'FIM'), (3, 'FS', 'S'), (4, 'NC', 'N'))
            as s(n, kind, code);
        update series set closed_at = now() where code = 'FIM'";
    it.company.by_owner(more).await.unwrap();
    for number in 0..900 {
        let rarity = [1000, 40, 12][dice.roll(3)];
        let (draft, customer) = (Uuid::now_v7(), Uuid::now_v7());
        if number % 25 == 0 {
            // A date in the future closes a series to all the others.
            let series = format!(
                "insert into series (company_id, kind, code, validation_code)
                     values ('{company}', 'FT', 'L{number}', 'LLLLL{number:03}')"
            );
            it.company.by_owner(&series).await.unwrap();
        }
        let latest = format!("L{}", number / 25 * 25);
        let series = dice.usually(rarity, &[&latest], &["CAIXA", "FIM", "S", "N"]);
        let nif = dice.usually(
            rarity,
            &["'599999993'", "null"],
            &[
                "'599999992'",
                "E'5\\x7f9'",
                "E'5\\u00809'",
                "'5９9'",
                "'5€'",
                "'ES—A1'",
                "E'5\\u00a09'",
                "'ES-A/1'",
                "'5😀'",
                "E'\\u200b'",
            ],
        );
        let country = dice.usually(
            rarity,
            &["PT", "ES", "Desconhecido"],
            &["", "XX", "PT-AC", "Portugal"],
        );
        let code = dice.usually(rarity, &["C"], &["-0123456789abcdef"]);
        let customer_row = format!(
            "insert into customers values ('{company}', '{customer}', 'C{number}{code}', {nif}, {},
                 {}, {}, {}, '{country}')",
            text_or(&mut dice, rarity, "Cliente", 100),
            text_or(&mut dice, rarity, "Rua Um", 210),
            text_or(&mut dice, rarity, "Porto", 50),
            text_or(&mut dice, rarity, "4000-001", 20),
        );
        // As it was before the table refused some of these.
        it.tamper(&customer_row).await;
        let who = match dice.roll(rarity.max(6)) {
            0 => "null, false".to_string(),
            1 | 2 => "null, true".to_string(),
            _ => format!("'{customer}', false"),
        };
        let date = dice.usually(
            rarity,
            &["null"],
            &[
                "'1999-12-31'",
                "'2000-01-01'",
                "'2026-06-01'",
                "'2999-01-01'",
                "'0044-03-15 BC'",
                "'12026-01-01'",
            ],
        );
        let mut sql = format!(
            "insert into drafts (company_id, id, series_id, customer_id, final_consumer, date)
                 select '{company}', '{draft}', id, {who}, {date} from series
                 where code = '{series}'"
        );
        let is_mixed = dice.roll(20) == 0;
        let lines = dice.usually(rarity, &["1", "2", "3"], &["0", "8"]);
        let lines = if is_mixed { "6" } else { lines };
        for line in 1..=lines.parse::<u32>().unwrap() {
            let product = Uuid::now_v7();
            let kind = dice.pick(&["P", "S", "O", "E", "I"]);
            let tax = dice.usually(
                rarity.min(25),
                &[
                    "'NOR', 23, null",
                    "'RED', 6, null",
                    "'ISE', 0, 'M07'",
                    "'NS', 0, 'M99'",
                ],
                &[
                    "'ISE', 0, null",
                    "'ISE', 0, 'M12'",
                    "'ISE', 0, 'M26'",
                    "'ISE', 0, 'M35'",
                    "'ISE', 23, 'M07'",
                    "'NOR', 0, null",
                    "'NOR', 23, 'M07'",
                    "'NOR', 23, 'M00'",
                    "'NOR', 100.01, null",
                    "'NOR', -1, null",
                    "'NOR', 0.12345678901234567890123456789, null",
                    "'X', 23, null",
                    "null, 0, 'M07'",
                    "null, null, null",
                    "'INT', null, null",
                ],
            );
            let odd_numbers = [
                "null",
                "0",
                "-1",
                "0.0000001",
                "0.1234567890123456",
                "99999999999999",
                "0.12345678901234567890123456789",
                "123456789012345678901234567890",
            ];
            let quantity = dice.usually(rarity, &["1", "1.50", "3"], &odd_numbers);
            let price = dice.usually(rarity, &["10.01", "0.335", "50"], &odd_numbers);
            let discount = dice.usually(rarity, &["0", "10"], &["100", "100.01", "-1", "33.333"]);
            let region = dice.usually(
                rarity,
                &["PT", "PT", "PT-MA"],
                &["PT-AC", "ES", "FR", "DE", "XX", ""],
            );
            let region = match is_mixed {
                true => dice.pick(&["PT", "PT-AC", "PT-MA", "ES", "FR"]),
                false => region,
            };
            let day = dice.usually(rarity, &["null"], &["'1999-12-31'", "'2000-01-01'"]);
            let used = dice.usually(rarity, &["id"], &["null::uuid"]);
            let description = match dice.roll(3) {
                0 => text_or(&mut dice, rarity, "Reuniões", 200),
                _ => "null".into(),
            };
            sql += &format!(
                ";insert into products values ('{company}', '{product}', 'P{number}-{line}', '{kind}',
                         {}, {});
                 insert into draft_lines (company_id, draft_id, line_number, product_id, description,
                         quantity, unit_price, discount_percent, tax_region, tax_point_date,
                         vat_category, vat_percent, exemption_code)
                     select '{company}', '{draft}', {line} * 2, {used}, {description}, {quantity},
                         {price}, {discount}, '{region}', {day}, {tax}
                     from products where id = '{product}'",
                text_or(&mut dice, rarity, "Consultoria", 200),
                text_or(&mut dice, rarity, "h", 20),
            );
        }
        run(&mut it, &sql).await;
        let (checked, document) = agree(&it, draft).await;
        seen.add(&checked, document.as_ref());
    }
    seen.assert_varied(&[
        "required",
        "invalid",
        "too_precise",
        "too_short",
        "too_long",
        "invalid_characters",
        "reserved",
        "series_closed",
        "unsupported_type",
        "wrong_series",
        "date_too_old",
        "date_before_last",
        "negative",
        "out_of_range",
        "vat_does_not_match_category",
        "only_without_vat",
        "not_valid_on_date",
        "margin_scheme",
        "too_many_regions",
        "too_large",
        "cannot_print",
    ]);
    let problems = it.checker.verify(company).await.unwrap();
    assert_eq!(problems, Vec::<String>::new());
}

/// Around the limit of lines, over invoices from before it.
#[tokio::test]
async fn whatever_long_note_passes_is_issued() {
    let mut dice = Dice(2000);
    let mut seen = Seen::default();
    for _ in 0..16 {
        // After a note like these, everything takes longer.
        let mut it = setup().await;
        it.issue().await;
        let invoice = it.old_invoice(2003, " 😀").await.id;
        let company = it.company.id;
        let credit = it.company.add_series(&mut it.app, "NC", "N").await;
        let debit = it.company.add_series(&mut it.app, "ND", "D").await;
        let series = [credit, credit, credit, debit][dice.roll(4)];
        let draft = Uuid::now_v7();
        let last = [2000, 2001, 2003, 2003][dice.roll(4)];
        // Sometimes one line comes twice, or isn't in the invoice.
        let corrects = dice.usually(
            5,
            &["n"],
            &["greatest(n, 2)", "case n when 5 then 9999 else n end"],
        );
        let quantity = dice.usually(9, &["0.1"], &["2", "null"]);
        let reason = dice.usually(9, &["Troca"], &["Troca 😀", ""]);
        let description = dice.usually(6, &["null", "'Consultoria 😀'"], &["'Bolo 😀'"]);
        let returned = if series == debit { "null" } else { "true" };
        let sql = format!(
            "insert into drafts (company_id, id, series_id, corrects_document_id, correction_reason)
                 values ('{company}', '{draft}', '{series}', '{invoice}', '{reason}');
             insert into draft_lines (company_id, draft_id, line_number, corrects_line, quantity,
                     unit_price, units_returned, description)
                 select '{company}', '{draft}', n, {corrects}, case n when 7 then {quantity} else 0.1 end,
                     1, {returned}, case n when 8 then {description} end
                 from generate_series(1, {last}) n"
        );
        run(&mut it, &sql).await;
        let mut admin = it.server.connect(ADMIN).await;
        admin.execute("analyze").await.unwrap();
        let (checked, document) = agree(&it, draft).await;
        seen.add(&checked, document.as_ref());
    }
    let Seen {
        issued,
        refused,
        codes,
    } = &seen;
    assert!(*issued > 2 && *refused > 2, "{issued} {refused}");
    for code in ["too_many_lines", "cannot_print", "not_found"] {
        assert!(codes.contains_key(code), "no {code}: {codes:?}");
    }
}

#[tokio::test]
async fn whatever_note_passes_is_issued() {
    let mut it = setup().await;
    let mut dice = Dice(8632);
    let mut seen = Seen::default();
    let company = it.company.id;
    let more = "insert into series (company_id, kind, code, validation_code, cash_vat)
        select id, kind, code, 'XXXX000' || n, n = 1
        from companies, (values (1, 'NC', 'CAIXA'), (2, 'NC', 'FIM'), (3, 'NC', 'C'), (4, 'ND', 'D'))
            as s(n, kind, code);
        update series set closed_at = now() where code = 'FIM'";
    it.company.by_owner(more).await.unwrap();
    let mut invoices = Vec::new();
    for number in 0..400 {
        if number % 12 == 0 {
            let draft = it.company.draft(&mut it.app).await;
            let change = dice.pick(&[
                "select",
                "update drafts set customer_id = null, final_consumer = true",
                "update draft_lines set quantity = 0.05, unit_price = 0.33",
                "update draft_lines set vat_category = 'ISE', vat_percent = 0, exemption_code = 'M07'
                     where line_number = 3",
                "update draft_lines set vat_category = 'RED', vat_percent = 6 where line_number = 1",
                "update draft_lines set discount_percent = 100",
            ]);
            let change = format!("{change}; update drafts set date = '2026-06-01'");
            run(&mut it, &change).await;
            invoices.push(it.try_issue(draft).await.unwrap().id);
            if number % 48 == 0 {
                invoices.push(it.old_invoice(3, " 😀").await.id);
            }
        }
        // Mostly the last ones, so that there are several notes over each.
        let back = dice.roll(3.min(invoices.len()));
        let invoice = invoices[invoices.len() - 1 - back];
        if dice.roll(40) == 0 {
            // It may have notes, and then it stays.
            let _ = it.company.cancel(&it.issuer, invoice, "x").await;
        }
        let rarity = [1000, 30, 8][dice.roll(3)];
        let draft = Uuid::now_v7();
        let series = dice.usually(rarity, &["C", "C", "D"], &["CAIXA", "FIM", "A"]);
        let reason = dice.usually(
            rarity,
            &["'Engano'"],
            &[
                "null",
                "' '",
                "repeat('a', 51)",
                "E'a\\x01'",
                "'Troca 😀'",
                "E'\\u200b'",
            ],
        );
        let date = dice.usually(
            rarity,
            &["null"],
            &["'2026-06-01'", "'2026-05-31'", "'1999-12-31'"],
        );
        let agreed = dice.pick(&["true", "false"]);
        let mut sql = format!(
            "insert into drafts (company_id, id, series_id, corrects_document_id, correction_reason,
                     price_without_vat, date)
                 select '{company}', '{draft}', id, '{invoice}', {reason}, {agreed}, {date}
                 from series where code = '{series}'"
        );
        let only_vat = dice.roll(4) == 0;
        let everything = dice.roll(12) == 0;
        let lines = dice.usually(rarity, &["1", "2"], &["0", "3"]);
        let lines = if everything { "0" } else { lines };
        if everything {
            sql += &format!(
                ";insert into draft_lines (company_id, draft_id, line_number, corrects_line, quantity,
                         unit_price, discount_percent, units_returned)
                     select company_id, '{draft}', line_number, line_number, quantity, unit_price,
                         discount_percent, true
                     from document_lines where document_id = '{invoice}'"
            );
        }
        for line in 1..=lines.parse::<usize>().unwrap() {
            let ordered = ["1", "2", "1"][line - 1];
            let corrects = dice.usually(rarity, &[ordered], &["null", "9", "1"]);
            let vat = corrects != "null" && only_vat != (dice.roll(rarity) == 0);
            let odd = ["null", "0", "-1", "5", "0.0001"];
            let values = if vat {
                let tax = dice.pick(&[
                    "'NOR', 23, null",
                    "'RED', 6, null",
                    "'INT', 13, null",
                    "'ISE', 0, 'M07'",
                    "'ISE', 0, null",
                    "'NOR', null, null",
                    "'ISE', 0, 'M26'",
                ]);
                format!("null, null, 0, null, {tax}")
            } else {
                let quantity = dice.usually(rarity, &["0.05", "0.5", "1"], &odd);
                let price =
                    dice.usually(rarity, &["0.33", "5", "10.01"], &["0", "60", "null", "-1"]);
                let discount = dice.usually(rarity, &["0", "10"], &["100", "101"]);
                // A debit note never says that something came back.
                let returned = match series {
                    "D" => dice.usually(rarity, &["null", "false"], &["true"]),
                    _ => dice.usually(rarity, &["true", "true", "false"], &["null"]),
                };
                format!("{quantity}, {price}, {discount}, {returned}, null, null, null")
            };
            let description = match dice.roll(3) {
                0 => text_or(&mut dice, rarity, "Consultoria", 200),
                1 => "'Consultoria 😀'".into(),
                _ => "null".into(),
            };
            sql += &format!(
                ";insert into draft_lines (company_id, draft_id, line_number, corrects_line,
                         corrects_vat, quantity, unit_price, discount_percent, units_returned,
                         vat_category, vat_percent, exemption_code, description)
                     values ('{company}', '{draft}', {line}, {corrects}, {vat}, {values},
                         {description})"
            );
        }
        run(&mut it, &sql).await;
        let (checked, document) = agree(&it, draft).await;
        seen.add(&checked, document.as_ref());
        run(&mut it, "delete from drafts").await;
    }
    seen.assert_varied(&[
        "required",
        "not_found",
        "wrong_series",
        "invoice_cancelled",
        "already_credited",
        "other_vat_scheme",
        "before_invoice",
        "return_or_discount",
        "no_quantity",
        "changes_nothing",
        "too_much_quantity",
        "price_too_high",
        "too_much_value",
        "only_vat",
        "same_rate",
        "other_kind_of_note",
        "debited_before",
        "vat_in_price",
        "cannot_print",
    ]);
    let problems = it.checker.verify(company).await.unwrap();
    assert_eq!(problems, Vec::<String>::new());
}
