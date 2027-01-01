// SPDX-License-Identifier: AGPL-3.0-or-later
//! Invoices that a copy lost, and that come back from their duplicates (Despacho n.º 8632/2014, 2.5).
#![allow(clippy::unwrap_used)]

mod common;

use common::made_up::made_up;
use common::{ADMIN, APP, NAMELESS, OWNER, PERSON_NIF, Setup, assert_intact, made_up_nif, setup};
use open_fatura_servidor::{
    Access, CustomerChoice, Document, DocumentTax, DocumentWarning, EmailProblem, ExportRequest,
    Invitation, IssueError, IssueReplacement, IssueRequest, NewNote, NewSeries, Original,
    OriginalError, Period, PrintRequest, PrintingProgram, RecoverRequest, ReplacementContent,
    ReplacementNote, RestoredCopy, Role, SeriesError, Session, SessionLimits, WantedSeries,
    create_series, use_restored_copy,
};
use serde_json::json;
use sqlx::{AssertSqlSafe, Executor};
use std::process::Command;
use std::time::Duration;
use tokio::time::sleep;
use uuid::Uuid;

/// A company that lost an invoice, and has a series to recover it.
struct Lost {
    it: Setup,
    /// As the customer has it.
    invoice: Document,
    series: Uuid,
}

fn postgres(it: &Setup, program: &str, arguments: &[&str]) {
    let folder = it.server.folder();
    let mut command = Command::new(program);
    command.current_dir(folder).arg("--host").arg(folder);
    command.args(["--username", ADMIN]).args(arguments);
    assert!(command.status().unwrap().success());
}

async fn new_series(it: &Setup, code: &str, recovers_year: Option<i16>) -> Uuid {
    let series = NewSeries {
        kind: "FT",
        code,
        validation_code: None,
        cash_vat: false,
        recovers_year,
    };
    let mut owner = it.server.connect(OWNER).await;
    create_series(&mut owner, it.company.id, series)
        .await
        .unwrap()
}

fn year_of(document: &Document) -> i16 {
    document.date[..4].parse().unwrap()
}

/// Someone puts back a copy from before the second invoice.
async fn lose_an_invoice() -> Lost {
    let mut it = setup().await;
    // In training, what is on paper is the NIF of the producer (1.5).
    let mut admin = it.server.connect(ADMIN).await;
    let other_nif = format!("update companies set nif = '{}'", made_up_nif(4000));
    admin.execute(AssertSqlSafe(other_nif)).await.unwrap();
    it.issue().await;
    postgres(&it, "pg_dump", &["-Fc", "-f", "copy", "open_fatura"]);
    let invoice = it.issue().await;
    postgres(
        &it,
        "pg_restore",
        &["--clean", "--dbname", "open_fatura", "copy"],
    );
    let login = format!("chefe-{}", it.company.id);
    let copy = RestoredCopy {
        company: it.company.id,
        done_by: "Quem gere",
        administrator: &login,
        before: 0,
        looks_original: false,
    };
    let mut owner = it.server.connect(OWNER).await;
    let restored = use_restored_copy(&mut owner, copy).await.unwrap().unwrap();
    let access = Access::new(it.server.pool(APP).await, SessionLimits::default());
    let access = access.await.unwrap();
    let password = made_up("right");
    access.recover(&restored.code, password).await.unwrap();
    let session = access.sign_in(&login, password).await.unwrap();
    it.company.ana = session.clone();
    it.company.chefe = session;
    it.app = it.server.connect(APP).await;
    let series = new_series(&it, "R", Some(year_of(&invoice))).await;
    Lost {
        it,
        invoice,
        series,
    }
}

impl Lost {
    /// The same lines, in the series for it.
    async fn draft(&mut self, series: Uuid) -> Uuid {
        let draft = self.it.company.draft(&mut self.it.app).await;
        let move_it = format!(
            "update drafts set series_id = '{series}', date = '{}' where id = '{draft}'",
            self.invoice.date
        );
        self.it
            .company
            .run(&mut self.it.app, &move_it)
            .await
            .unwrap();
        draft
    }

    async fn someone_else(&mut self) -> Uuid {
        let (id, company) = (Uuid::now_v7(), &self.it.company);
        let sql = format!(
            "insert into customers (company_id, id, code, name, address, city, postal_code, country)
                 values ('{}', '{id}', 'C9', 'Outro Cliente', 'Rua B, 2', 'Porto', '4000-001', 'PT')",
            company.id
        );
        company.run(&mut self.it.app, &sql).await.unwrap();
        id
    }

    /// Issues another one in the place of it.
    async fn replace(&self, wrong: &Document, series: Uuid, notes: Uuid, customer: Uuid) -> Uuid {
        let content = ReplacementContent {
            invoice: wrong.id,
            series,
            customer: CustomerChoice::Record(customer),
            note: ReplacementNote::New(NewNote {
                id: Uuid::now_v7(),
                series: notes,
                reason: "Cliente errado".into(),
            }),
            undone_notes: Vec::new(),
        };
        let (company, issuer, invoice) = (&self.it.company, &self.it.issuer, Uuid::now_v7());
        let check = issuer.check_replacement(company.id, &company.ana, invoice, &content);
        let check = check.await.unwrap();
        let request = IssueReplacement {
            company: company.id,
            session: &company.ana,
            invoice,
            content: &content,
            seen: &check.fingerprint,
            confirmed: &check.to_confirm,
        };
        issuer.issue_replacement(request).await.unwrap();
        invoice
    }

    async fn set_date(&mut self, draft: Uuid, date: &str) {
        let sql = format!("update drafts set date = {date} where id = '{draft}'");
        let company = &self.it.company;
        company.run(&mut self.it.app, &sql).await.unwrap();
    }

    /// Someone who issues invoices, and isn't an administrator.
    async fn member(&self) -> Session {
        let pool = self.it.server.pool(APP).await;
        let access = Access::new(pool, SessionLimits::default()).await.unwrap();
        let rita = Invitation {
            user_code: "rita",
            name: "Rita",
            role: Role::Member,
        };
        let company = &self.it.company;
        let invited = access.invite(company.id, &company.chefe, rita).await;
        let password = made_up("right");
        let code = invited.unwrap().code;
        access.join(&code, "rita", password).await.unwrap();
        access.sign_in("rita", password).await.unwrap()
    }

    fn original(&self) -> Original {
        Original {
            issuer_nif: "599999993".into(),
            number: self.invoice.document_number.clone(),
            atcud: self.invoice.atcud.clone(),
            customer_nif: self.invoice.customer_nif.clone(),
            cash_vat: false,
            vat: "24.15".into(),
            gross: self.invoice.gross.clone(),
            is_of_a_new_series: false,
            taxes: None,
        }
    }

    async fn recover(&self, draft: Uuid, original: &Original) -> Result<Document, IssueError> {
        let confirmed = &[DocumentWarning::ClockBehind];
        self.recover_confirming(draft, original, confirmed).await
    }

    async fn recover_confirming(
        &self,
        draft: Uuid,
        original: &Original,
        confirmed: &[DocumentWarning],
    ) -> Result<Document, IssueError> {
        let company = &self.it.company;
        let seen = match self.it.issuer.draft(company.id, &company.ana, draft).await {
            Ok(draft) => draft.fingerprint(),
            Err(IssueError::NotFound) => String::new(),
            Err(error) => return Err(error),
        };
        let issue = IssueRequest {
            confirmed,
            ..company.request(draft, &seen)
        };
        let request = RecoverRequest { issue, original };
        Ok(self.it.issuer.recover(request).await?.document)
    }

    async fn refuses(&self, draft: Uuid, original: &Original, why: OriginalError) {
        match self.recover(draft, original).await {
            Err(IssueError::Original(said)) => assert_eq!(said, why, "{original:?}"),
            other => panic!("{why:?} {original:?}: {other:?}"),
        }
    }
}

#[tokio::test]
async fn an_invoice_comes_back_from_its_duplicate() {
    let mut lost = lose_an_invoice().await;
    let series = lost.series;
    // Someone who isn't sure, and the copy has it.
    let original = Original {
        is_of_a_new_series: true,
        ..lost.original()
    };
    let draft = lost.draft(series).await;
    let recovered = lost.recover(draft, &original).await.unwrap();
    assert_eq!(recovered.document_number, "FT R/1");
    assert_eq!(recovered.recovers_number.as_deref(), Some("FT A/2"));
    assert_eq!(recovered.recovers_atcud.as_ref(), Some(&lost.invoice.atcud));
    assert_eq!(recovered.date, lost.invoice.date);
    assert_eq!(recovered.gross, lost.invoice.gross);
    assert_ne!(recovered.signature, lost.invoice.signature);
    // Whoever asks again gets the same one.
    let again = lost.recover(draft, &original).await.unwrap();
    assert_eq!(again, recovered);
    assert_intact(&lost.it.server, &lost.it.signing, 2).await;
    let log = "select count(*) from audit_log
        where action = 'confirmed a series that the copy doesn''t know'";
    let mut admin = lost.it.server.connect(ADMIN).await;
    assert_eq!(lost.it.company.get::<i64>(&mut admin, log).await, 0);
    let company = lost.it.company.id;
    let checked = lost.it.checker.verify(company).await.unwrap();
    assert!(checked.is_empty(), "{checked:?}");
}

/// The duplicate only has the NIF, so that is all that anyone can write.
#[tokio::test]
async fn an_invoice_without_a_name_also_comes_back() {
    let mut lost = lose_an_invoice().await;
    let draft = lost.draft(lost.series).await;
    let someone = lost.someone_else().await;
    let chosen = format!(
        "{NAMELESS} where id = '{someone}';
         update drafts set customer_id = '{someone}' where id = '{draft}'"
    );
    let it = &mut lost.it;
    it.company.run(&mut it.app, &chosen).await.unwrap();
    lost.invoice.customer_nif = PERSON_NIF.into();
    let original = Original {
        is_of_a_new_series: true,
        ..lost.original()
    };
    let recovered = lost.recover(draft, &original).await.unwrap();
    assert_eq!(recovered.customer_name, "Omisso");
    assert_eq!(recovered.customer_nif, PERSON_NIF);
    assert_intact(&lost.it.server, &lost.it.signing, 2).await;
}

/// An older version didn't ask who buys. The customer has that invoice, and a note is what corrects it.
#[tokio::test]
async fn an_invoice_that_would_be_refused_today_also_comes_back() {
    let mut lost = lose_an_invoice().await;
    let draft = lost.draft(lost.series).await;
    let nobody = format!(
        "update drafts set customer_id = null, final_consumer = true where id = '{draft}';
         update draft_lines set vat_category = 'ISE', vat_percent = 0, exemption_code = 'M31'
             where draft_id = '{draft}'"
    );
    let it = &mut lost.it;
    it.company.run(&mut it.app, &nobody).await.unwrap();
    let check = it.issuer.check_draft(it.company.id, &it.company.ana, draft);
    assert_eq!(check.await.unwrap().problems, []);
    let original = Original {
        customer_nif: "999999990".into(),
        vat: "0".into(),
        gross: "105.02".into(),
        is_of_a_new_series: true,
        ..lost.original()
    };
    let recovered = lost.recover(draft, &original).await.unwrap();
    assert_eq!(recovered.lines[0].exemption_code.as_deref(), Some("M31"));

    let it = &mut lost.it;
    let credit = it.company.add_series(&mut it.app, "NC", "N").await;
    let lines = [(1, "1", "1")];
    let note = it
        .company
        .note(&mut it.app, credit, recovered.id, &lines)
        .await;
    let check = it.issuer.check_draft(it.company.id, &it.company.ana, note);
    assert_eq!(check.await.unwrap().problems, []);
}

#[tokio::test]
async fn refuses_what_does_not_match_the_duplicate() {
    let mut lost = lose_an_invoice().await;
    let (series, good) = (lost.series, lost.original());
    let draft = lost.draft(series).await;
    let code = good.atcud.rsplit_once('-').unwrap().0;
    let adds_up_to = OriginalError::OtherTotal {
        vat: "24.15".into(),
        gross: "129.17".into(),
    };
    let with = |change: fn(&mut Original)| {
        let mut original = good.clone();
        change(&mut original);
        original
    };
    for (original, why) in [
        (
            with(|it| it.issuer_nif = made_up_nif(4000)),
            OriginalError::OtherIssuer,
        ),
        (
            with(|it| it.customer_nif = "999999990".into()),
            OriginalError::OtherCustomer,
        ),
        (with(|it| it.cash_vat = true), OriginalError::OtherVatScheme),
        // Anyone would take it for another series, and the notes about it say this.
        (
            with(|it| it.number = "FT a/2".into()),
            OriginalError::WrittenAs("FT A/2".into()),
        ),
        (
            with(|it| it.atcud = "0-2".into()),
            OriginalError::WrongAtcud,
        ),
        (
            with(|it| it.number = "FT A".into()),
            OriginalError::InvalidNumber,
        ),
        (
            with(|it| it.number = "FT A/02".into()),
            OriginalError::InvalidNumber,
        ),
        (
            with(|it| it.number = "FT A/0".into()),
            OriginalError::InvalidNumber,
        ),
        (
            with(|it| it.number = "NC A/2".into()),
            OriginalError::OtherType,
        ),
        // Its duplicate also says how it was paid, and nobody writes that yet.
        (
            with(|it| it.number = "FR A/2".into()),
            OriginalError::OtherType,
        ),
        (
            with(|it| it.number = "FT A/3".into()),
            OriginalError::WrongAtcud,
        ),
        (
            with(|it| it.atcud = "ABCD1234-2".into()),
            OriginalError::WrongAtcud,
        ),
        (with(|it| it.gross = "1.00".into()), adds_up_to.clone()),
        (with(|it| it.vat = "24.16".into()), adds_up_to),
        // It has the code of the series that the copy knows, so the name is what is wrong.
        (
            with(|it| {
                it.number = "FT Z/2".into();
                it.is_of_a_new_series = true;
            }),
            OriginalError::WrittenAs("FT A/2".into()),
        ),
        // The copy doesn't have this series, and nobody said that it's right.
        (
            with(|it| {
                it.number = "FT Z/2".into();
                it.atcud = "ABCD1234-2".into();
            }),
            OriginalError::UnknownSeries,
        ),
    ] {
        lost.refuses(draft, &original, why).await;
    }
    // The copy has the first one.
    let first = Original {
        number: "FT A/1".into(),
        atcud: format!("{code}-1"),
        ..good.clone()
    };
    lost.refuses(draft, &first, OriginalError::NotLost).await;

    // Neither series takes what is for the other one.
    let plain = new_series(&lost.it, "N", None).await;
    let normal = lost.draft(plain).await;
    lost.refuses(normal, &good, OriginalError::OtherSeries)
        .await;
    let refused = lost.it.try_issue(draft).await;
    let missing = matches!(refused, Err(IssueError::Original(OriginalError::Missing)));
    assert!(missing, "{refused:?}");
    let year = year_of(&lost.invoice) - 1;
    let other_year = new_series(&lost.it, "O", Some(year)).await;
    let old = lost.draft(other_year).await;
    lost.refuses(old, &good, OriginalError::OtherYear(year))
        .await;
    // After all of that, nothing was used.
    assert_eq!(lost.recover(draft, &good).await.unwrap().number, 1);
}

/// The program rounded in another way when the invoice was issued, so today it adds up to something else. What counts is
/// the duplicate (3.3.2).
#[tokio::test]
async fn the_totals_of_the_duplicate_count() {
    let mut lost = lose_an_invoice().await;
    let series = lost.series;
    let draft = lost.draft(series).await;
    let good = lost.original();
    // The lines add up to 105.015 and 24.15345 of VAT.
    let of = |gross: &str, base: &str, vat: &str| Original {
        gross: gross.into(),
        vat: vat.into(),
        taxes: Some(vec![DocumentTax {
            tax_region: "PT".into(),
            vat_category: "NOR".into(),
            vat_percent: "23".into(),
            base: base.into(),
            vat: vat.into(),
        }]),
        ..good.clone()
    };
    let without = Original {
        gross: "129.18".into(),
        ..good.clone()
    };
    let shown = OriginalError::OtherTotal {
        vat: "24.15".into(),
        gross: "129.17".into(),
    };
    lost.refuses(draft, &without, shown.clone()).await;
    let too_far = shown.clone();
    let mut other_rate = of("129.18", "105.02", "24.16");
    other_rate.taxes.as_mut().unwrap()[0].vat_percent = "6".into();
    let mut twice = of("129.18", "105.02", "24.16");
    let same = twice.taxes.as_ref().unwrap()[0].clone();
    let same_rate = same.clone();
    twice.taxes.as_mut().unwrap().push(same);
    let mut none = of("129.18", "105.02", "24.16");
    none.taxes = Some(Vec::new());
    let mut one_more = of("129.18", "105.02", "24.16");
    let exempt = DocumentTax {
        vat_category: "ISE".into(),
        vat_percent: "0".into(),
        base: "0.00".into(),
        vat: "0.00".into(),
        ..same_rate
    };
    one_more.taxes.as_mut().unwrap().push(exempt);
    let mut other_vat = of("129.18", "105.02", "24.16");
    other_vat.vat = "24.15".into();
    for (original, why) in [
        (other_rate, OriginalError::OtherRates),
        (twice, OriginalError::OtherRates),
        (none, OriginalError::OtherRates),
        (one_more, OriginalError::OtherRates),
        (other_vat, OriginalError::DoesNotAddUp),
        // More than rounding explains, such as a line that nobody copied.
        (of("144.55", "117.52", "27.03"), shown),
        (of("129.20", "105.04", "24.16"), too_far),
        (of("129.18", "105.02", "24.15"), OriginalError::DoesNotAddUp),
        (
            of("129.18", "105.0200", "24.16"),
            OriginalError::InvalidAmount,
        ),
        (
            of("129.18", "-105.02", "234.20"),
            OriginalError::InvalidAmount,
        ),
        (of("129.18", "x", "24.16"), OriginalError::InvalidAmount),
    ] {
        lost.refuses(draft, &original, why).await;
    }

    let paper = of("129.18", "105.02", "24.16");
    let recovered = lost.recover(draft, &paper).await.unwrap();
    let totals = (&*recovered.net, &*recovered.vat, &*recovered.gross);
    assert_eq!(totals, ("105.02", "24.16", "129.18"));
    assert_eq!(Some(recovered.taxes.clone()), paper.taxes);
    assert_intact(&lost.it.server, &lost.it.signing, 2).await;
    let company = &lost.it.company;
    let checked = lost.it.checker.verify(company.id).await.unwrap();
    assert!(checked.is_empty(), "{checked:?}");
    // Who, when, and both.
    let log = "select details from audit_log where action = 'confirmed the totals of a duplicate'
        and user_code = 'chefe'";
    let mut admin = lost.it.server.connect(ADMIN).await;
    let log: serde_json::Value = company.get(&mut admin, log).await;
    assert_eq!(log["document_id"], json!(recovered.id));
    assert_eq!(log["atcud"], json!(paper.atcud));
    assert_eq!(
        (&log["gross"], &log["worked_out"]["gross"]),
        (&json!("129.18"), &json!("129.17"))
    );
    assert_eq!(log["worked_out"]["taxes"][0]["vat"], json!("24.15345"));
}

/// Someone writes it without the cents.
#[tokio::test]
async fn an_amount_without_cents_is_the_same() {
    let mut lost = lose_an_invoice().await;
    let series = lost.series;
    let draft = lost.draft(series).await;
    let mut tax = lost.invoice.taxes[0].clone();
    (tax.base, tax.vat) = ("105".into(), "24.1".into());
    let original = Original {
        vat: "24.1".into(),
        gross: "129.1".into(),
        taxes: Some(vec![tax.clone()]),
        ..lost.original()
    };
    let shown = OriginalError::OtherTotal {
        vat: "24.15".into(),
        gross: "129.17".into(),
    };
    lost.refuses(draft, &original, shown).await;
    tax.vat = "24.15".into();
    let original = Original {
        vat: "24.15".into(),
        gross: "129.15".into(),
        taxes: Some(vec![tax]),
        ..lost.original()
    };
    let recovered = lost.recover(draft, &original).await.unwrap();
    assert_eq!((&*recovered.net, &*recovered.gross), ("105.00", "129.15"));
}

/// Nothing to confirm if they are the same as on paper, where each rate only shows cents.
#[tokio::test]
async fn the_same_totals_need_no_confirmation() {
    let mut lost = lose_an_invoice().await;
    let series = lost.series;
    let draft = lost.draft(series).await;
    let taxes = lost.invoice.taxes.iter().map(|tax| DocumentTax {
        base: "105.02".into(),
        vat: "24.15".into(),
        ..tax.clone()
    });
    let original = Original {
        taxes: Some(taxes.collect()),
        ..lost.original()
    };
    let recovered = lost.recover(draft, &original).await.unwrap();
    // As exact as the one that was lost, and not as the paper shows it.
    assert_eq!(recovered.taxes, lost.invoice.taxes);
    let log = "select count(*) from audit_log where action = 'confirmed the totals of a duplicate'";
    let mut admin = lost.it.server.connect(ADMIN).await;
    assert_eq!(lost.it.company.get::<i64>(&mut admin, log).await, 0);
}

/// Only one that counts for each original (3.2.2), also in another series, and at the same time.
#[tokio::test]
async fn an_original_only_comes_back_once() {
    let mut lost = lose_an_invoice().await;
    let (series, original) = (lost.series, lost.original());
    let other = new_series(&lost.it, "R2", Some(year_of(&lost.invoice))).await;
    let (one, two) = (lost.draft(series).await, lost.draft(other).await);
    let (first, second) = tokio::join!(lost.recover(one, &original), lost.recover(two, &original));
    let (done, refused) = match (first, second) {
        (Ok(done), Err(refused)) | (Err(refused), Ok(done)) => (done, refused),
        both => panic!("{both:?}"),
    };
    let by = OriginalError::AlreadyRecovered(done.document_number.clone());
    let once = matches!(&refused, IssueError::Original(why) if *why == by);
    assert!(once, "{refused:?}");
    let third = lost.draft(series).await;
    lost.refuses(third, &original, by).await;
    // A cancelled one gives its place back.
    let company = &lost.it.company;
    company
        .cancel(&lost.it.issuer, done.id, "Engano")
        .await
        .unwrap();
    // Nothing here printed it, but the customer has the first one.
    let log = "select details ->> 'original' from audit_log where action = 'cancelled a document'";
    let mut admin = lost.it.server.connect(ADMIN).await;
    let log: String = company.get(&mut admin, log).await;
    assert_eq!(log, "the customer has FT A/2");
    lost.recover(third, &original).await.unwrap();
}

/// The copy doesn't know the series, so all that it has to compare is what someone wrote before.
#[tokio::test]
async fn a_series_that_the_copy_does_not_know_has_one_code() {
    let mut lost = lose_an_invoice().await;
    let series = lost.series;
    let of = |number: &str, atcud: &str| Original {
        number: number.into(),
        atcud: atcud.into(),
        is_of_a_new_series: true,
        ..lost.original()
    };
    let (good, same, mistaken, other_code, next) = (
        of("FT Z/1", "ABCD1234-1"),
        of("FT z/1", "ABCD1234-1"),
        of("FT Y/2", "ABCD1234-2"),
        of("FT Z/2", "EFGH5678-2"),
        of("FT Z/2", "ABCD1234-2"),
    );
    let draft = lost.draft(series).await;
    let done = lost.recover(draft, &good).await.unwrap();
    let by = || done.document_number.clone();
    let draft = lost.draft(series).await;
    lost.refuses(draft, &same, OriginalError::AlreadyRecovered(by()))
        .await;
    lost.refuses(draft, &mistaken, OriginalError::OtherCode(by()))
        .await;
    lost.refuses(draft, &other_code, OriginalError::OtherCode(by()))
        .await;
    lost.recover(draft, &next).await.unwrap();
    // Who said that the series was a new one.
    let log = "select count(*) from audit_log
        where action = 'confirmed a series that the copy doesn''t know' and user_code = 'chefe'";
    let mut admin = lost.it.server.connect(ADMIN).await;
    assert_eq!(lost.it.company.get::<i64>(&mut admin, log).await, 2);

    // Nor does anyone create it again, and issue the same numbers.
    let mut owner = lost.it.server.connect(OWNER).await;
    let mut again = NewSeries {
        kind: "FT",
        code: "z",
        validation_code: None,
        cash_vat: false,
        recovers_year: None,
    };
    let refused = create_series(&mut owner, lost.it.company.id, again).await;
    assert!(
        matches!(refused, Err(SeriesError::CodeTaken)),
        "{refused:?}"
    );
    (again.code, again.validation_code) = ("W", Some("abcd1234"));
    let refused = create_series(&mut owner, lost.it.company.id, again).await;
    let taken = matches!(refused, Err(SeriesError::ValidationCodeTaken));
    assert!(taken, "{refused:?}");
    // Nor in the screen.
    let access = Access::new(lost.it.server.pool(APP).await, SessionLimits::default());
    let wanted = WantedSeries {
        id: Uuid::now_v7(),
        kind: "FT",
        code: "z",
        validation_code: None,
        confirms_never_used: true,
    };
    let refused = access.await.unwrap();
    let refused = refused.create_series(lost.it.company.id, &lost.it.company.chefe, wanted);
    let refused = refused.await.unwrap_err().to_string();
    assert!(refused.contains("code"), "{refused}");
}

/// Only what was issued after the copy was made, in a series that ended when it was put back.
#[tokio::test]
async fn a_series_that_goes_on_lost_nothing() {
    let mut lost = lose_an_invoice().await;
    let series = lost.series;
    let open = new_series(&lost.it, "N", None).await;
    let code: String = {
        let code = format!("select validation_code from series where id = '{open}'");
        let mut admin = lost.it.server.connect(ADMIN).await;
        lost.it.company.get(&mut admin, &code).await
    };
    let draft = lost.draft(series).await;
    let original = Original {
        number: "FT N/1".into(),
        atcud: format!("{code}-1"),
        ..lost.original()
    };
    lost.refuses(draft, &original, OriginalError::OpenSeries)
        .await;
    let recovered = Original {
        number: "FT R/9".into(),
        atcud: "ABCD1234-9".into(),
        ..lost.original()
    };
    lost.refuses(draft, &recovered, OriginalError::WasRecoveredToo)
        .await;
}

/// The date is the one of the duplicate (2.5.6), and not the one of the day when someone writes it down.
#[tokio::test]
async fn the_date_is_the_one_of_the_duplicate() {
    let mut lost = lose_an_invoice().await;
    let (series, original) = (lost.series, lost.original());
    let draft = lost.draft(series).await;
    lost.set_date(draft, "null").await;
    lost.refuses(draft, &original, OriginalError::NoDate).await;
    // The copy has one of the same series from the day of the invoice. On the first day of a year, the one before it is
    // of another series.
    let day = lost.invoice.date.clone();
    if !day.ends_with("-01-01") {
        let before = format!("'{day}'::date - 1");
        lost.set_date(draft, &before).await;
        let why = OriginalError::DateBefore(day.clone());
        lost.refuses(draft, &original, why).await;
    }
    lost.set_date(draft, &format!("'{day}'")).await;

    // The copy was put back before the date that it has, which someone had confirmed (3.4.2).
    let mut admin = lost.it.server.connect(ADMIN).await;
    let sooner = "set session_replication_role = replica;
        update restorations set at = at - interval '3 days';
        insert into restorations (company_id, number, done_by, series)
            select company_id, number + 1, done_by, '[]' from restorations";
    admin.execute(sooner).await.unwrap();
    match lost.recover(draft, &original).await {
        Err(IssueError::NeedsConfirmation { warnings, .. }) => {
            assert_eq!(warnings, [DocumentWarning::FutureDate]);
        }
        other => panic!("{other:?}"),
    }
    let confirmed = &[DocumentWarning::FutureDate, DocumentWarning::ClockBehind];
    let done = lost.recover_confirming(draft, &original, confirmed).await;
    assert_eq!(done.unwrap().date, day);
}

/// A member issues invoices, but doesn't say what was lost.
#[tokio::test]
async fn only_an_administrator_recovers() {
    let mut lost = lose_an_invoice().await;
    let (series, original) = (lost.series, lost.original());
    let draft = lost.draft(series).await;
    lost.it.company.ana = lost.member().await;
    let refused = lost.recover(draft, &original).await;
    assert!(
        matches!(refused, Err(IssueError::NotAllowed)),
        "{refused:?}"
    );
}

/// Someone issued the draft before, as something else.
#[tokio::test]
async fn an_issued_draft_recovers_nothing() {
    let mut lost = lose_an_invoice().await;
    let (series, original) = (lost.series, lost.original());
    let draft = lost.draft(series).await;
    lost.recover(draft, &original).await.unwrap();
    let other = Original {
        number: "FT A/3".into(),
        ..original
    };
    let why = OriginalError::AlreadyIssued("FT R/1".into());
    lost.refuses(draft, &other, why).await;
}

/// SAF-T can't have it, and nothing can change it later, so nobody signs it.
#[tokio::test]
async fn an_original_that_no_file_can_have_is_refused() {
    let mut lost = lose_an_invoice().await;
    let series = lost.series;
    let draft = lost.draft(series).await;
    let original = Original {
        number: "FT Z\u{ffff}/1".into(),
        atcud: "ABCD1234-1".into(),
        is_of_a_new_series: true,
        ..lost.original()
    };
    let refused = lost.recover(draft, &original).await;
    assert!(
        matches!(refused, Err(IssueError::Invalid(_))),
        "{refused:?}"
    );
}

/// It has no sheet yet, which also has the QR code, so this is the only place that looks at it.
#[tokio::test]
async fn an_original_that_would_have_no_qr_code_is_refused() {
    let mut lost = lose_an_invoice().await;
    let mut owner = lost.it.server.connect(OWNER).await;
    let without = "alter table customers drop constraint customers_nif_check";
    owner.execute(without).await.unwrap();
    let series = lost.series;
    let draft = lost.draft(series).await;
    let someone = lost.someone_else().await;
    for (nif, is_refused) in [("59*9999993", true), (PERSON_NIF, false)] {
        let change = format!(
            "update customers set nif = '{nif}' where id = '{someone}';
             update drafts set customer_id = '{someone}' where id = '{draft}'"
        );
        let company = &lost.it.company;
        company.run(&mut lost.it.app, &change).await.unwrap();
        lost.invoice.customer_nif = nif.into();
        let original = Original {
            is_of_a_new_series: true,
            ..lost.original()
        };
        match lost.recover(draft, &original).await {
            Err(IssueError::Qr(_)) if is_refused => {}
            Ok(document) if !is_refused => assert_eq!(document.number, 1),
            other => panic!("{nif}: {other:?}"),
        }
    }
}

/// Without the application, and with the account that owns the tables.
#[tokio::test]
async fn the_database_keeps_the_rules_by_itself() {
    let mut lost = lose_an_invoice().await;
    let (series, original) = (lost.series, lost.original());
    let draft = lost.draft(series).await;
    let recovered = lost.recover(draft, &original).await.unwrap();
    let plain = new_series(&lost.it, "N", None).await;
    let mut owner = lost.it.server.connect(OWNER).await;
    let company = &lost.it.company;
    for change in [
        format!("update series set recovers = null, recovers_year = null where id = '{series}'"),
        format!("update series set recovers_year = 2001 where id = '{series}'"),
        format!(
            "update series set recovers = 'duplicates', recovers_year = 2001 where id = '{plain}'"
        ),
        format!(
            "update series set last_saved_at = '2020-01-01', last_number = 2 where id = '{series}'"
        ),
    ] {
        assert!(company.run(&mut owner, &change).await.is_err(), "{change}");
    }

    // Another document of the series, like the first one.
    let (code, _) = original.atcud.rsplit_once('-').unwrap();
    let insert = |series: Uuid, changes: serde_json::Value| {
        format!(
            "insert into documents select (jsonb_populate_record(d, jsonb_build_object(
                     'id', uuidv7(), 'series_id', s.id, 'number', s.last_number + 1,
                     'document_number', format('%s %s/%s', s.kind, s.code, s.last_number + 1),
                     'atcud', format('%s-%s', s.validation_code, s.last_number + 1),
                     'saved_at', clock_timestamp()
                 ) || '{changes}')).*
             from documents d, series s where d.id = '{}' and s.id = '{series}'",
            recovered.id
        )
    };
    let of = |number: &str, code: &str| {
        let (_, sequence) = number.rsplit_once('/').unwrap();
        json!({"recovers_number": number, "recovers_atcud": format!("{code}-{sequence}")})
    };
    let mut older = of("FT A/3", code);
    older["date"] = json!("2001-01-01");
    let nothing = json!({"recovers_number": null, "recovers_atcud": null});
    let mut half = nothing.clone();
    half["recovers_number"] = json!("FT A/3");
    // Another copy was put back since then, and it closed the ones for recovered documents too.
    let mut admin = lost.it.server.connect(ADMIN).await;
    let again = "insert into restorations (company_id, number, done_by, series)
        select company_id, number + 1, done_by, series || '[{\"kind\": \"FT\", \"code\": \"R\"}]'
        from restorations";
    admin.execute(again).await.unwrap();
    let mut codes = Vec::new();
    for id in [series, plain] {
        let sql = format!("select validation_code from series where id = '{id}'");
        codes.push(company.get::<String>(&mut admin, &sql).await);
    }
    let in_cash = NewSeries {
        kind: "FT",
        code: "C",
        validation_code: None,
        cash_vat: true,
        recovers_year: Some(year_of(&lost.invoice)),
    };
    let in_cash = create_series(&mut owner, company.id, in_cash)
        .await
        .unwrap();
    let mut other_scheme = of("FT A/3", code);
    other_scheme["cash_vat"] = json!(true);
    let mut by_a_member = of("FT A/3", code);
    by_a_member["user_code"] = json!("rita");
    let (member, sql) = (lost.member().await, insert(series, by_a_member));
    let refused = company.run_as(&member, &mut owner, &sql).await;
    let refused = refused.unwrap_err();
    let rule = refused.as_database_error().unwrap().constraint();
    assert_eq!(rule, Some("recovered_by_an_administrator"), "{refused:?}");
    for (series, changes, rule) in [
        (in_cash, other_scheme, Some("recovered_was_lost")),
        // Nobody closed this one, so it issues that number itself.
        (series, of("FT N/5", &codes[1]), Some("recovered_was_lost")),
        // The code is of a series that the copy has with another name, and this one isn't written like this.
        (series, of("FT Z/3", code), Some("recovered_was_lost")),
        (series, of("FT a/3", code), Some("recovered_was_lost")),
        (series, of("FT A/3", code), None),
        (series, of("FT Z/1", "ABCD1234"), None),
        (plain, nothing.clone(), None),
        (plain, of("FT A/3", code), Some("recovered_in_its_series")),
        (series, nothing, Some("recovered_in_its_series")),
        (series, older, Some("recovered_in_its_year")),
        (series, of("FT A/1", code), Some("recovered_was_lost")),
        (series, of("FT A/3", "ABCD1234"), Some("recovered_was_lost")),
        // A recovered one is never the original of another.
        (series, of("FT R/9", &codes[0]), Some("recovered_was_lost")),
        (series, of("FT A/2", code), Some("recovered_once")),
        (series, of("NC A/3", code), Some("recovers_one_document")),
        (series, half, Some("recovers_one_document")),
    ] {
        owner.execute(AssertSqlSafe(company.begin())).await.unwrap();
        let sql = insert(series, changes.clone());
        let result = owner.execute(AssertSqlSafe(sql)).await;
        let said = result.as_ref().err().and_then(|it| it.as_database_error());
        let said = said.and_then(|it| it.constraint().map(ToString::to_string));
        assert_eq!(said.as_deref(), rule, "{changes}: {result:?}");
        assert_eq!(result.is_ok(), rule.is_none(), "{changes}: {result:?}");
        owner.execute("rollback").await.unwrap();
    }

    // Someone already said which code that series has.
    let first = insert(series, of("FT Z/1", "ABCD1234"));
    for (changes, rule) in [
        (of("FT Z/2", "EFGH5678"), "recovered_series_has_one_code"),
        (of("FT Y/2", "ABCD1234"), "recovered_series_has_one_code"),
        (of("FT z/1", "EFGH5678"), "recovered_once"),
        (of("FT Y/1", "abcd1234"), "recovered_once"),
    ] {
        owner.execute(AssertSqlSafe(company.begin())).await.unwrap();
        owner.execute(AssertSqlSafe(first.clone())).await.unwrap();
        let second = insert(in_cash, changes.clone());
        let second = second.replace("|| '{", "|| '{\"cash_vat\": true, ");
        let refused = owner.execute(AssertSqlSafe(second)).await.unwrap_err();
        let said = refused.as_database_error().unwrap().constraint();
        assert_eq!(said, Some(rule), "{changes}: {refused:?}");
        owner.execute("rollback").await.unwrap();
    }

    // Nobody lost anything before a copy was put back.
    let forget = "set session_replication_role = replica; delete from restorations";
    admin.execute(forget).await.unwrap();
    let sql = insert(series, of("FT A/3", code));
    let refused = company.run(&mut owner, &sql).await.unwrap_err();
    let rule = refused.as_database_error().unwrap().constraint();
    assert_eq!(rule, Some("recovered_after_a_copy"));
}

/// Two people at the same time can't see what the other one did, so the second one waits.
#[tokio::test]
async fn whoever_recovers_waits_for_the_others() {
    let mut lost = lose_an_invoice().await;
    let (series, original) = (lost.series, lost.original());
    let draft = lost.draft(series).await;
    let first = lost.recover(draft, &original).await.unwrap();
    let other = new_series(&lost.it, "R2", Some(year_of(&lost.invoice))).await;
    let company = lost.it.company.clone();
    let insert = |series: Uuid, number: i64| {
        format!(
            "insert into documents select (jsonb_populate_record(d, jsonb_build_object(
                     'id', uuidv7(), 'series_id', s.id, 'number', {number},
                     'document_number', format('%s %s/%s', s.kind, s.code, {number}),
                     'atcud', format('%s-%s', s.validation_code, {number}),
                     'saved_at', clock_timestamp(), 'recovers_number', 'FT Z/1',
                     'recovers_atcud', 'ABCD1234-1'
                 ))).*
             from documents d, series s where d.id = '{}' and s.id = '{series}'",
            first.id
        )
    };
    let mut admin = lost.it.server.connect(ADMIN).await;
    let mut wait = async || {
        let waiting = "select count(*) from pg_stat_activity
            where wait_event_type = 'Lock' and usename = 'open_fatura_owner'";
        for _ in 0..500 {
            if company.get::<i64>(&mut admin, waiting).await > 0 {
                return;
            }
            sleep(Duration::from_millis(10)).await;
        }
        panic!("nobody waits");
    };
    let mut one = lost.it.server.connect(OWNER).await;
    one.execute(AssertSqlSafe(company.begin())).await.unwrap();
    let sql = insert(series, 2);
    one.execute(AssertSqlSafe(sql)).await.unwrap();

    let (mut two, owners, sql) = (
        lost.it.server.connect(OWNER).await,
        company.clone(),
        insert(other, 1),
    );
    let second = tokio::spawn(async move { owners.run(&mut two, &sql).await });
    wait().await;
    // Nor does anyone create the series that it says.
    let (mut three, id) = (lost.it.server.connect(OWNER).await, company.id);
    let again = tokio::spawn(async move {
        let again = NewSeries {
            kind: "FT",
            code: "Z",
            validation_code: None,
            cash_vat: false,
            recovers_year: None,
        };
        create_series(&mut three, id, again).await
    });
    sleep(Duration::from_millis(300)).await;
    assert!(!second.is_finished() && !again.is_finished());
    one.execute("commit").await.unwrap();
    let refused = second.await.unwrap().unwrap_err();
    let rule = refused.as_database_error().unwrap().constraint();
    assert_eq!(rule, Some("recovered_once"), "{refused:?}");
    let refused = again.await.unwrap();
    assert!(
        matches!(refused, Err(SeriesError::CodeTaken)),
        "{refused:?}"
    );
}

/// Someone who changes the tables by hand, without the rules.
#[tokio::test]
async fn the_check_finds_what_the_rules_would_refuse() {
    let mut lost = lose_an_invoice().await;
    let (series, original) = (lost.series, lost.original());
    let draft = lost.draft(series).await;
    lost.recover(draft, &original).await.unwrap();
    let company = lost.it.company.id;
    let mut admin = lost.it.server.connect(ADMIN).await;
    let begin = "set session_replication_role = replica";
    admin.execute(begin).await.unwrap();
    // Two of the same original, by the number and by the ATCUD, and one whose original is here.
    let other = new_series(&lost.it, "R2", Some(year_of(&lost.invoice))).await;
    for (number, atcud, said) in [
        ("FT a/2", "ABCD1234-2", "has the same original as"),
        ("FT Z/2", &*original.atcud, "has the same original as"),
        ("FT A/1", "ABCD1234-1", "recovers FT A/1, which is here"),
    ] {
        let add = format!(
            "insert into documents select (jsonb_populate_record(d, jsonb_build_object(
                     'id', uuidv7(), 'series_id', '{other}', 'recovers_number', '{number}',
                     'recovers_atcud', '{atcud}'
                 ))).*
             from documents d where d.recovers_number = 'FT A/2'"
        );
        admin.execute(AssertSqlSafe(add)).await.unwrap();
        let checked = lost.it.checker.verify(company).await.unwrap();
        assert!(checked.iter().any(|it| it.contains(said)), "{checked:?}");
        let remove = format!("delete from documents where series_id = '{other}'");
        admin.execute(AssertSqlSafe(remove)).await.unwrap();
    }
    for (change, undo) in [
        (
            "recovers = null, recovers_year = null",
            "recovers = 'duplicates', recovers_year = $",
        ),
        ("recovers_year = 2001", "recovers_year = $"),
    ] {
        // As if the series was from before the log said this.
        let forget = "update audit_log set details = details - 'recovers' - 'recovers_year'
            where action = 'created a series'";
        admin.execute(forget).await.unwrap();
        let sql = |change: &str| {
            let change = change.replace('$', &year_of(&lost.invoice).to_string());
            AssertSqlSafe(format!("update series set {change} where id = '{series}'"))
        };
        admin.execute(sql(change)).await.unwrap();
        let checked = lost.it.checker.verify(company).await.unwrap();
        assert_ne!(checked, Vec::<String>::new(), "{change}");
        admin.execute(sql(undo)).await.unwrap();
        let checked = lost.it.checker.verify(company).await.unwrap();
        assert!(checked.is_empty(), "{checked:?}");
    }
}

/// It was sold on the date of the duplicate, and not on the day when someone found it.
#[tokio::test]
async fn an_old_sale_is_not_the_last_one() {
    let mut lost = lose_an_invoice().await;
    let year = year_of(&lost.invoice) - 1;
    let old = new_series(&lost.it, "O", Some(year)).await;
    let draft = lost.draft(old).await;
    let date = format!("{year}-06-01");
    let change = format!("update drafts set date = '{date}' where id = '{draft}'");
    lost.it
        .company
        .run(&mut lost.it.app, &change)
        .await
        .unwrap();
    let original = Original {
        number: "FT Z/7".into(),
        atcud: "ABCD1234-7".into(),
        is_of_a_new_series: true,
        ..lost.original()
    };
    let recovered = lost.recover(draft, &original).await.unwrap();
    assert_eq!(recovered.date, date);
    let company = &lost.it.company;
    let last = format!(
        "select document_number from last_sale('{}', '{}', true, '{{}}')",
        company.product, company.customer
    );
    let number: String = company.get(&mut lost.it.app, &last).await;
    assert_eq!(number, "FT A/1");

    // Nor is it if it was for the wrong customer, and another one takes its place now.
    let company = lost.it.company.clone();
    let wrong = lost.someone_else().await;
    let draft = lost.draft(old).await;
    let change =
        format!("update drafts set date = '{date}', customer_id = '{wrong}' where id = '{draft}'");
    company.run(&mut lost.it.app, &change).await.unwrap();
    let original = Original {
        number: "FT Z/8".into(),
        atcud: "ABCD1234-8".into(),
        customer_nif: "999999990".into(),
        ..original
    };
    let recovered = lost.recover(draft, &original).await.unwrap();
    let plain = new_series(&lost.it, "N", None).await;
    let notes = company.add_series(&mut lost.it.app, "NC", "M").await;
    lost.replace(&recovered, plain, notes, company.customer)
        .await;
    let number: String = company.get(&mut lost.it.app, &last).await;
    assert_eq!(number, "FT A/1");
}

/// It was for the wrong customer, so another one takes its place. The file says the number that the customer has.
#[tokio::test]
async fn an_invoice_in_the_place_of_a_recovered_one() {
    let mut lost = lose_an_invoice().await;
    let (series, original) = (lost.series, lost.original());
    let draft = lost.draft(series).await;
    let recovered = lost.recover(draft, &original).await.unwrap();
    let plain = new_series(&lost.it, "N", None).await;
    let company = lost.it.company.clone();
    let notes = company.add_series(&mut lost.it.app, "NC", "M").await;
    let right = lost.someone_else().await;
    let invoice = lost.replace(&recovered, plain, notes, right).await;
    let issuer = &lost.it.issuer;
    let path = lost.it.server.folder().join("saft.xml");
    let request = ExportRequest {
        company: company.id,
        session: &company.chefe,
        period: Period::Year(u16::try_from(year_of(&lost.invoice)).unwrap()),
        path: &path,
    };
    issuer.export_saft(request).await.unwrap();
    let file = std::fs::read(&path).unwrap();
    let file = String::from_utf8_lossy(&file);
    for (element, number, times) in [
        ("OriginatingON", "FT A/2", 2),
        ("OriginatingON", "FT R/1", 0),
        ("Reference", "FT R/1", 0),
    ] {
        let text = format!("<{element}>{number}</{element}>");
        assert_eq!(file.matches(&text).count(), times, "{text}");
    }
    assert!(file.contains("<Reference>FT A/2</Reference>"));
    let program = PrintingProgram::new(lost.it.server.folder().join("nothing"));
    let print = PrintRequest {
        company: company.id,
        session: &company.ana,
        document: invoice,
    };
    let refused = issuer.print(&program, print).await;
    let why = matches!(
        refused,
        Err(IssueError::Original(OriginalError::CannotPrint))
    );
    assert!(why, "{refused:?}");
    // Nor by email, and the person hears why before trying.
    let emails = issuer.document_emails(None, print).await.unwrap();
    assert!(emails.problems.contains(&EmailProblem::Recovered));
    // They have the wrong number for the paper, so none is kept: it would be wrong for good.
    let mut admin = lost.it.server.connect(ADMIN).await;
    let without: Vec<String> = sqlx::query_scalar(
        "select document_number from documents d where sheet_hash is null and not exists (
             select from document_sheets where document_id = d.id
         ) order by 1",
    )
    .fetch_all(&mut admin)
    .await
    .unwrap();
    assert_eq!(without, ["FT N/1", "FT R/1", "NC M/1"]);
    let result = lost.it.checker.verify(company.id).await;
    assert!(result.unwrap().is_empty());
}
