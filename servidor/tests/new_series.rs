// SPDX-License-Identifier: AGPL-3.0-or-later
//! A series that an administrator creates in the screen. Nobody can delete one, and its code never serves again (Despacho
//! n.º 8632/2014, 1.8 and 1.9).
#![allow(clippy::unwrap_used)]

mod common;

use common::made_up::made_up;
use common::{ADMIN, APP, Company, OWNER, Server, Signing, checker};
use open_fatura_servidor::{
    Access, AccessError, AsksIfUsed, RestoredCopy, SeriesToCreate, Session, SessionLimits,
    WantedSeries, use_restored_copy,
};
use sqlx::{AssertSqlSafe, Executor, Row};
use std::time::Duration;
use tokio::time::{sleep, timeout};
use uuid::Uuid;

struct Office {
    server: Server,
    company: Company,
    access: Access,
}

async fn office() -> Office {
    let server = Server::new().await;
    let company = Company::new(&server, 0).await;
    let access = Access::new(server.pool(APP).await, SessionLimits::default());
    Office {
        access: access.await.unwrap(),
        company,
        server,
    }
}

fn wanted<'a>(kind: &'a str, code: &'a str) -> WantedSeries<'a> {
    WantedSeries {
        id: Uuid::now_v7(),
        kind,
        code,
        validation_code: None,
        confirms_never_used: false,
    }
}

/// The code of each problem, its field and what it says besides.
type Told = Vec<(&'static str, &'static str, Option<String>)>;

impl Office {
    async fn create(&self, session: &Session, wanted: WantedSeries<'_>) -> Result<(), AccessError> {
        let created = self.access.create_series(self.company.id, session, wanted);
        let created = created.await?;
        assert_eq!(created.id, wanted.id);
        assert_eq!(
            (created.kind.as_str(), created.code.as_str()),
            (wanted.kind, wanted.code)
        );
        assert!(created.training && !created.cash_vat);
        Ok(())
    }

    async fn creates(&self, wanted: WantedSeries<'_>) {
        self.create(&self.company.chefe, wanted).await.unwrap();
    }

    async fn told(&self, wanted: WantedSeries<'_>) -> Told {
        match self.create(&self.company.chefe, wanted).await {
            Err(AccessError::Fields(problems)) => problems
                .into_iter()
                .map(|it| (it.code.code(), it.field.unwrap(), it.value))
                .collect(),
            other => panic!("{other:?}"),
        }
    }

    async fn count(&self, sql: &str) -> i64 {
        let mut owner = self.server.connect(OWNER).await;
        self.company.get(&mut owner, sql).await
    }

    /// So that another one can be created.
    async fn closes(&self) {
        let close = "update series set closed_at = now() where closed_at is null";
        self.company.by_owner(close).await.unwrap();
    }

    async fn offered(&self) -> SeriesToCreate {
        let chefe = &self.company.chefe;
        let offered = self.access.series_to_create(self.company.id, chefe).await;
        offered.unwrap().unwrap()
    }

    /// Everyone has to choose another password, so it also gives the administrator a session again.
    async fn put_back(&mut self) {
        let mut owner = self.server.connect(OWNER).await;
        let copy = RestoredCopy {
            company: self.company.id,
            before: 0,
            looks_original: true,
            administrator: &format!("chefe-{}", self.company.id),
            done_by: "Quem gere",
        };
        let restored = use_restored_copy(&mut owner, copy).await.unwrap().unwrap();
        let login = copy.administrator;
        self.access
            .recover(&restored.code, made_up("other"))
            .await
            .unwrap();
        let entered = self.access.sign_in(login, made_up("other")).await;
        self.company.chefe = entered.unwrap();
    }
}

const ALL: &str = "select count(*) from series";
const TAKEN: &str = "series_code_taken";

#[tokio::test]
async fn an_administrator_creates_the_series_of_a_new_company() {
    let it = office().await;
    let chefe = &it.company.chefe;
    let offered = it.access.series_to_create(it.company.id, chefe).await;
    let offered = offered.unwrap().unwrap();
    assert_eq!(offered.asks_if_used, AsksIfUsed::Never);
    let kinds: Vec<_> = offered
        .codes
        .iter()
        .map(|(kind, _)| kind.as_str())
        .collect();
    assert_eq!(kinds, ["FT", "FR", "NC", "ND", "RG"]);
    let mut owner = it.server.connect(OWNER).await;
    let year = "select extract(year from now() at time zone time_zone)::text from companies";
    let year: String = it.company.get(&mut owner, year).await;
    for (kind, code) in &offered.codes {
        assert_eq!(*code, format!("FORM{year}"));
        it.creates(wanted(kind, code)).await;
    }
    // The next one of the same year.
    let offered = it.access.series_to_create(it.company.id, chefe).await;
    for (_, code) in offered.unwrap().unwrap().codes {
        assert_eq!(code, format!("FORM{year}-2"));
    }
    // With who did it, and without a code that looks like one of the AT.
    let logged =
        "select count(*) from audit_log a join series s on s.id::text = a.details ->> 'series_id'
        where a.action = 'created a series' and a.user_code = 'chefe'
            and s.validation_code like 'FORMACAO' || s.kind || '%'";
    assert_eq!(it.count(logged).await, 5);
    // The check compares the log with the series.
    let signing = Signing::start(&it.server);
    let checker = checker(&it.server, signing.key()).await;
    assert_eq!(
        checker.verify(it.company.id).await.unwrap(),
        Vec::<String>::new()
    );
}

/// An answer that got lost is asked again.
#[tokio::test]
async fn asking_again_creates_nothing_else() {
    let it = office().await;
    let first = wanted("FT", "UM");
    it.creates(first).await;
    it.creates(first).await;
    assert_eq!(it.count(ALL).await, 1);
    for changed in [
        WantedSeries {
            code: "DOIS",
            ..first
        },
        WantedSeries {
            kind: "NC",
            ..first
        },
    ] {
        let refused = it.create(&it.company.chefe, changed).await;
        assert!(
            matches!(refused, Err(AccessError::SeriesAlreadyCreated)),
            "{refused:?}"
        );
    }
    // The ones that only the command creates aren't what was asked here.
    for (code, more) in [("CAIXA", "cash_vat"), ("PERDIDA", "recovers")] {
        let other = wanted("FT", code);
        let value = if more == "cash_vat" {
            "true"
        } else {
            "'duplicates', 2026"
        };
        let more = if more == "cash_vat" {
            more
        } else {
            "recovers, recovers_year"
        };
        let sql = format!(
            "insert into series (company_id, id, kind, code, validation_code, {more})
             values ('{}', '{}', 'FT', '{code}', '{code}000', {value})",
            it.company.id, other.id
        );
        it.company.by_owner(&sql).await.unwrap();
        let refused = it.create(&it.company.chefe, other).await;
        assert!(
            matches!(refused, Err(AccessError::SeriesAlreadyCreated)),
            "{code}: {refused:?}"
        );
    }
    // Nor does it say that it's there when nobody can use it.
    it.company
        .by_owner("update series set closed_at = now()")
        .await
        .unwrap();
    let refused = it.create(&it.company.chefe, first).await;
    assert!(
        matches!(refused, Err(AccessError::SeriesAlreadyCreated)),
        "{refused:?}"
    );
    assert_eq!(it.count(ALL).await, 3);
}

#[tokio::test]
async fn only_an_administrator_creates_one() {
    let it = office().await;
    let mut app = it.server.connect(APP).await;
    let reader = it.company.invite(&mut app, "contas", "reader").await;
    let company = it.company.id;
    for session in [&it.company.ana, &reader] {
        // Also with something wrong: they don't hear about it.
        for code in ["UM", ""] {
            let refused = it.create(session, wanted("FT", code)).await;
            assert!(
                matches!(refused, Err(AccessError::NotAllowed)),
                "{refused:?}"
            );
        }
        assert_eq!(
            it.access.series_to_create(company, session).await.unwrap(),
            None
        );
        // The application looks at it before, and the database by itself.
        let direct = format!(
            "select create_series('{}', 'FT', 'UM', true, 0)",
            Uuid::now_v7()
        );
        let refused = it
            .company
            .run_as(session, &mut app, &direct)
            .await
            .unwrap_err();
        assert_eq!(
            common::message(refused),
            "only an administrator can do this"
        );
    }
    let mut other = it.company.clone();
    other.id = Uuid::now_v7();
    let elsewhere = it
        .access
        .create_series(other.id, &other.chefe, wanted("FT", "UM"))
        .await;
    assert!(
        matches!(
            elsewhere,
            Err(AccessError::NotInCompany | AccessError::SignedOut)
        ),
        "{elsewhere:?}"
    );
    assert_eq!(it.count(ALL).await, 0);
}

#[tokio::test]
async fn a_code_never_serves_again() {
    let it = office().await;
    it.creates(wanted("FT", "Um.A")).await;
    // It's another one for each kind of document.
    it.creates(wanted("NC", "Um.A")).await;
    // The AT ignores upper and lower case.
    let taken = [(TAKEN, "code", None)];
    let told = it.told(wanted("FT", "uM.a")).await;
    assert_eq!((told.len(), &told[..1]), (2, &taken[..]));
    it.company
        .by_owner("update series set closed_at = now()")
        .await
        .unwrap();
    assert_eq!(it.told(wanted("FT", "Um.A")).await, taken);
    // Everything that is wrong in what the person wrote, at once.
    let wrong = WantedSeries {
        validation_code: Some("ABCD2345"),
        ..wanted("FS", "a b")
    };
    let expected = [
        ("invalid", "kind", None),
        ("series_code_characters", "code", None),
        ("only_with_certificate", "validation_code", None),
    ];
    assert_eq!(it.told(wrong).await, expected);
    // What to change, and not only that it's wrong.
    let long = "A".repeat(36);
    for (code, why) in [
        ("ATUAL", "series_code_of_the_at"),
        ("at-é", "series_code_of_the_at"),
        ("FATURAÇÃO", "series_code_characters"),
        ("A..B", "series_code_characters"),
        ("A/1", "series_code_characters"),
        (&long, "too_long"),
        ("", "required"),
    ] {
        assert_eq!(
            it.told(wanted("FT", code)).await,
            [(why, "code", None)],
            "{code}"
        );
    }
    assert_eq!(it.count(ALL).await, 2);
}

/// Each one stays for ever, also the ones that someone created by mistake.
#[tokio::test]
async fn two_people_never_leave_two_series_for_the_same_documents() {
    let it = office().await;
    // The first one didn't finish when the second one asks, with another code.
    let mut app = it.server.connect(APP).await;
    let begin = it.company.begin_as(&it.company.chefe);
    app.execute(AssertSqlSafe(begin)).await.unwrap();
    let id = Uuid::now_v7();
    let first = format!("select create_series('{id}', 'FT', 'A', false, 0)");
    app.execute(AssertSqlSafe(first)).await.unwrap();
    let late = it.told(wanted("FT", "B"));
    let first = async {
        let mut admin = it.server.connect(ADMIN).await;
        let waiting = "select exists (select from pg_locks where not granted)";
        while !admin.fetch_one(waiting).await.unwrap().get::<bool, _>(0) {
            sleep(Duration::from_millis(10)).await;
        }
        app.execute("commit").await.unwrap();
    };
    let both = async { tokio::join!(late, first).0 };
    let told = timeout(Duration::from_secs(20), both).await;
    let open = ("series_already_open", "kind", Some("A".to_string()));
    assert_eq!(told.expect("nobody waited"), std::slice::from_ref(&open));
    assert_eq!(it.count(ALL).await, 1);
    // With everything else that is wrong.
    let expected = [(TAKEN, "code", None), open.clone()];
    assert_eq!(it.told(wanted("FT", "a")).await, expected);
    // Whoever lost the answer still gets the same one.
    it.creates(WantedSeries {
        id,
        ..wanted("FT", "A")
    })
    .await;
    // Also after someone issues in it.
    let used = "update series set last_number = 1, last_saved_at = now()";
    it.company.by_owner(used).await.unwrap();
    assert_eq!(it.told(wanted("FT", "B")).await, [open]);
    // Other documents have their own.
    it.creates(wanted("NC", "A")).await;
    it.closes().await;
    it.creates(wanted("FT", "B")).await;
}

/// A company of the cash accounting scheme also has sales that aren't in it, and one that recovers what it lost goes on.
#[tokio::test]
async fn a_series_for_other_documents_does_not_count() {
    let it = office().await;
    let others = format!(
        "insert into series (company_id, kind, code, validation_code, cash_vat, recovers, recovers_year)
         values ('{0}', 'FT', 'CAIXA', 'CAIXA000', true, null, null),
             ('{0}', 'FT', 'PERDIDA', 'PERDIDA0', false, 'duplicates', 2026)",
        it.company.id
    );
    it.company.by_owner(&others).await.unwrap();
    it.creates(wanted("FT", "UM")).await;
}

const SAID: &str =
    "select count(*) from audit_log where action = 'confirmed that a code was never used'
    and user_code = 'chefe'";

/// The copy doesn't know which codes were used after it, and the customers have documents with them. The database that was
/// lost never offered one with the second when the copy was put back.
#[tokio::test]
async fn after_a_copy_only_the_code_that_is_offered_is_new_for_certain() {
    let mut it = office().await;
    it.creates(wanted("FT", "UM")).await;
    it.put_back().await;
    let offered = it.offered().await;
    assert_eq!(offered.asks_if_used, AsksIfUsed::IfChanged);
    let mut owner = it.server.connect(OWNER).await;
    let when = "select to_char(at at time zone 'UTC', 'MMDDHH24MISS') from restorations";
    let second: String = it.company.get(&mut owner, when).await;
    let (kind, code) = &offered.codes[0];
    assert!(
        code.starts_with("FORM") && code.ends_with(&format!("-R{second}")),
        "{code}"
    );
    it.creates(wanted(kind, code)).await;
    // The next one too, and nobody was asked.
    let next = it.offered().await.codes[0].1.clone();
    assert_eq!(next, format!("{code}-2"));
    it.closes().await;
    it.creates(wanted(kind, &next)).await;
    it.closes().await;
    assert_eq!(it.count(SAID).await, 0);

    // Whoever writes their own is asked, and it stays in the log even if this one had to be new.
    let own = format!("LOJA-R{second}");
    let own = WantedSeries {
        confirms_never_used: true,
        ..wanted(kind, &own)
    };
    it.creates(own).await;
    let said = format!("{SAID} and details ->> 'series_id' = '{}'", own.id);
    assert_eq!(it.count(&said).await, 1);

    it.closes().await;
    let two = wanted("FT", "DOIS");
    let asked = [("may_have_been_used", "confirms_never_used", None)];
    assert_eq!(it.told(two).await, asked);
    assert_eq!((it.count(ALL).await, it.count(SAID).await), (4, 1));
    it.creates(WantedSeries {
        confirms_never_used: true,
        ..two
    })
    .await;
    assert_eq!((it.count(ALL).await, it.count(SAID).await), (5, 2));
    // Whoever asks again already said it.
    it.creates(two).await;
    assert_eq!((it.count(ALL).await, it.count(SAID).await), (5, 2));
}

/// The second only says something if the clock was right.
#[tokio::test]
async fn a_clock_that_was_behind_says_nothing_about_a_code() {
    for later in [
        "insert into audit_log (company_id, at, action) values ('{C}', now() + '1 hour', 'exported SAF-T')",
        // An older version put it back, and didn't look at the clock.
        "",
    ] {
        let mut it = office().await;
        if !later.is_empty() {
            let later = later.replace("{C}", &it.company.id.to_string());
            it.company.by_owner(&later).await.unwrap();
        }
        it.put_back().await;
        if later.is_empty() {
            let mut admin = it.server.connect(ADMIN).await;
            let older = "set session_replication_role = replica;
                update audit_log set details = details - 'clock_is_right' where action = 'put back a copy'";
            admin.execute(older).await.unwrap();
        }
        let offered = it.offered().await;
        assert_eq!(offered.asks_if_used, AsksIfUsed::Always);
        let (kind, code) = &offered.codes[0];
        let asked = [("may_have_been_used", "confirms_never_used", None)];
        assert_eq!(it.told(wanted(kind, code)).await, asked);
        it.creates(WantedSeries {
            confirms_never_used: true,
            ..wanted(kind, code)
        })
        .await;
        assert_eq!(it.count(SAID).await, 1);
    }
}
