// SPDX-License-Identifier: AGPL-3.0-or-later
//! Signing in, and who can change the people of a company.
#![allow(clippy::unwrap_used)]

mod common;

use common::made_up::made_up;
use common::{ADMIN, APP, CHECKS, Company, DETAILS, OWNER, Server, hash_of, message, new_code};
use open_fatura_servidor::{
    Access, AccessError, COMPANY_KINDS, Code, CodeUse, Colleague, CompanyDetails, Equity,
    FieldProblem, Invitation, Membership, Origin, Particulars, Passwords, Registration, Role,
    Session, SessionLimits, create_company, expire_password, invite_administrator, list_companies,
    reset_access,
};
use sqlx::postgres::{PgConnection, PgRow};
use sqlx::{AssertSqlSafe, Connection, Executor, Row};
use std::collections::BTreeMap;
use std::fs;
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};
use tokio::time::sleep;
use uuid::Uuid;

static PASSWORD: LazyLock<&str> = LazyLock::new(|| made_up("right"));
static OTHER_PASSWORD: LazyLock<&str> = LazyLock::new(|| made_up("other"));
const BIA: Invitation = Invitation {
    user_code: "bia",
    name: "Bia",
    role: Role::Member,
};

struct World {
    server: Server,
    owner: PgConnection,
    /// It sees and changes everything, to make time go by.
    admin: PgConnection,
    access: Arc<Access>,
}

async fn world() -> World {
    let server = Server::new().await;
    let pool = server.pool(APP).await;
    World {
        owner: server.connect(OWNER).await,
        admin: server.connect(ADMIN).await,
        access: Arc::new(Access::new(pool, SessionLimits::default()).await.unwrap()),
        server,
    }
}

impl World {
    /// A company whose first administrator already signed in.
    async fn company(&mut self, login: &str) -> (Uuid, Session) {
        let created = create_company(&mut self.owner, "599999993", DETAILS, "chefe", "Chefe").await;
        let (company, code) = created.unwrap();
        self.access.join(&code, login, *PASSWORD).await.unwrap();
        (company, self.sign_in(login, *PASSWORD).await.unwrap())
    }

    /// One more in the same tables. See [`Server::let_companies_share`].
    async fn another_company(&mut self, login: &str) -> (Uuid, Session) {
        self.server.let_companies_share().await;
        self.company(login).await
    }

    /// Someone new in a company, who already signed in.
    async fn person(
        &mut self,
        company: Uuid,
        chefe: &Session,
        login: &str,
        person: Invitation<'_>,
    ) -> (Uuid, Session) {
        let code = self
            .access
            .invite(company, chefe, person)
            .await
            .unwrap()
            .code;
        self.access.join(&code, login, *PASSWORD).await.unwrap();
        let session = self.sign_in(login, *PASSWORD).await.unwrap();
        (self.user(login).await, session)
    }

    async fn sign_in(&self, login: &str, password: &str) -> Result<Session, AccessError> {
        self.access.sign_in(login, password).await
    }

    async fn user(&mut self, login: &str) -> Uuid {
        let sql = format!("select user_id from sign_ins where login = '{login}'");
        self.row(&sql).await.get(0)
    }

    async fn row(&mut self, sql: &str) -> PgRow {
        self.admin
            .fetch_one(AssertSqlSafe(sql.to_string()))
            .await
            .unwrap()
    }

    async fn count(&mut self, what: &str) -> i64 {
        self.row(&format!("select count(*) from {what}"))
            .await
            .get(0)
    }

    /// Changes one or more rows without the protections.
    async fn change(&mut self, sql: &str) {
        let done = self.admin.execute(AssertSqlSafe(sql.to_string())).await;
        assert!(done.unwrap().rows_affected() > 0, "{sql}");
    }

    async fn is_signed_in(&self, session: &Session) -> bool {
        match self.access.session(session).await {
            Ok(_) => true,
            Err(AccessError::SignedOut) => false,
            Err(error) => panic!("{error}"),
        }
    }

    /// Waits until someone is waiting for a lock.
    async fn someone_waits(&mut self) {
        self.wait_for(1).await;
    }

    /// Waits until this many are waiting for a lock.
    async fn wait_for(&mut self, many: i64) {
        for _ in 0..500 {
            let waiting = "pg_stat_activity
                where wait_event_type = 'Lock' and usename = 'open_fatura_app'";
            if self.count(waiting).await >= many {
                return;
            }
            sleep(Duration::from_millis(10)).await;
        }
        panic!("nobody waits");
    }
}

/// Despacho n.º 8632/2014, 3.1.1: whoever hands the code over never knows the password.
#[tokio::test]
async fn a_company_starts_with_a_code_for_its_administrator() {
    let mut it = world().await;
    let created = create_company(&mut it.owner, "599999993", DETAILS, "chefe", "Chefe").await;
    let (company, code) = created.unwrap();
    assert_eq!(
        it.access.about(&code).await.unwrap(),
        CodeUse::Invitation {
            company_name: DETAILS.name.into(),
            name: "Chefe".into()
        }
    );
    let login = it.access.join(&code, " Rita@Exemplo.pt ", *PASSWORD).await;
    assert_eq!(login.unwrap(), "rita@exemplo.pt");
    let session = it.sign_in("rita@exemplo.PT", *PASSWORD).await.unwrap();
    let signed_in = it.access.session(&session).await.unwrap();
    assert_eq!(signed_in.login, "rita@exemplo.pt");
    assert!(!signed_in.must_change_password);
    let companies = it.access.companies(&session).await.unwrap();
    assert_eq!(
        companies,
        [Membership {
            company,
            company_name: DETAILS.name.into(),
            user_code: "chefe".into(),
            role: Role::Admin
        }]
    );
    // It only works once.
    let again = it.access.join(&code, "outra", *PASSWORD).await;
    assert!(matches!(again, Err(AccessError::InvalidCode)));
    assert!(matches!(
        it.access.accept(&session, &code).await,
        Err(AccessError::InvalidCode)
    ));
}

#[tokio::test]
async fn only_administrators_change_who_is_in_the_company() {
    let mut it = world().await;
    let (company, chefe) = it.company("rita").await;
    let (_, stranger) = it.another_company("outra").await;
    let (bia, session) = it.person(company, &chefe, "bia", BIA).await;
    let access = Arc::clone(&it.access);
    let details = CompanyDetails {
        name: "Outra",
        ..DETAILS
    };
    let ended = Session::parse(&"0".repeat(64)).unwrap();
    for (session, expected) in [
        (&session, "só um administrador"),
        (&stranger, "já não faz parte"),
        (&ended, "a sessão terminou"),
    ] {
        let carla = Invitation {
            user_code: "carla",
            ..BIA
        };
        for (what, result) in [
            (
                "invite",
                access.invite(company, session, carla).await.map(drop),
            ),
            (
                "change",
                access
                    .change_member(company, session, bia, 1, "Bia", Role::Admin)
                    .await
                    .map(drop),
            ),
            (
                "remove",
                access.remove_member(company, session, bia, 1).await,
            ),
            (
                "recover",
                access.offer_recovery(company, session, bia).await.map(drop),
            ),
            (
                "require",
                access.require_new_password(company, session, bia).await,
            ),
            ("list", access.people(company, session).await.map(drop)),
            (
                "withdraw",
                access
                    .withdraw_invitation(company, session, Uuid::now_v7())
                    .await,
            ),
            (
                "particulars",
                access
                    .change_particulars(company, session, 1, &limited(), false)
                    .await
                    .map(drop),
            ),
            (
                "company",
                access
                    .change_company(company, session, 1, details)
                    .await
                    .map(drop),
            ),
            (
                "email",
                access
                    .change_company_email(company, session, 1, Some("a@x.example"))
                    .await
                    .map(drop),
            ),
        ] {
            let error = result.unwrap_err().to_string();
            assert!(error.starts_with(expected), "{what}: {error}");
        }
    }
    // The same as for a company that was never there.
    let nowhere = access.invite(Uuid::now_v7(), &chefe, BIA).await;
    assert!(matches!(nowhere, Err(AccessError::NotInCompany)));
    access
        .change_company(company, &chefe, 1, details)
        .await
        .unwrap();
    let no_name = access
        .change_member(company, &chefe, bia, 1, " ", Role::Admin)
        .await;
    let error = no_name.unwrap_err().to_string();
    assert_eq!(error, "há campos por corrigir: nome");
    access
        .change_member(company, &chefe, bia, 1, "Beatriz", Role::Admin)
        .await
        .unwrap();
    let companies = access.companies(&session).await.unwrap();
    assert_eq!(companies[0].company_name, "Outra");
    assert_eq!(companies[0].role, Role::Admin);
    // Everything stays in the log, and who did it.
    let log = format!(
        "select string_agg(concat_ws(' ', user_code, action, details ->> 'user_code'), ', '
             order by at, id) from audit_log where company_id = '{company}'"
    );
    assert_eq!(
        it.row(&log).await.get::<String, _>(0),
        "created the company, invited a person chefe, chefe joined the company, \
         chefe invited a person bia, bia joined the company, chefe changed the company, \
         chefe changed a person bia"
    );
}

/// OWASP, Authentication Cheat Sheet. The answer, the work and the count are the same.
#[tokio::test]
async fn a_name_that_does_not_exist_looks_like_a_wrong_password() {
    let mut it = world().await;
    it.company("rita").await;
    for login in ["rita", "ninguem", "alguém com espaços"] {
        for attempt in 0..5 {
            let result = it.sign_in(login, *OTHER_PASSWORD).await;
            assert!(
                matches!(result, Err(AccessError::WrongCredentials)),
                "{login} {attempt}: {result:?}"
            );
        }
        // Not even with the right one.
        let result = it.sign_in(login, *PASSWORD).await;
        assert!(
            matches!(
                result,
                Err(AccessError::TooManyAttempts { seconds: 1..=60 })
            ),
            "{login}: {result:?}"
        );
    }
    let parameters = async |app: &mut PgConnection, login: &str| {
        let sql = format!("select sign_in_parameters(sha256(lower('{login}')::bytea))::text");
        app.fetch_one(AssertSqlSafe(sql))
            .await
            .unwrap()
            .get::<String, _>(0)
    };
    let mut app = it.server.connect(APP).await;
    let made_up = parameters(&mut app, "ninguem").await;
    assert_eq!(made_up, parameters(&mut app, "NINGUEM").await);
    assert_ne!(made_up, parameters(&mut app, "ninguem2").await);
    let real = parameters(&mut app, "rita").await;
    // The salts have the same length, and the rest is equal.
    assert_eq!(made_up.len(), real.len());
    assert_eq!(
        made_up.split_once(',').unwrap().1,
        real.split_once(',').unwrap().1
    );
    // People sometimes write the password in the place of the name.
    let kept = "select string_agg(f::text, ' ') from failed_sign_ins f";
    let kept: String = it.row(kept).await.get(0);
    assert!(!kept.contains("ninguem"));
}

#[tokio::test]
async fn waiting_grows_but_never_lasts() {
    let mut it = world().await;
    it.company("rita").await;
    for _ in 0..4 {
        it.sign_in("rita", *OTHER_PASSWORD).await.unwrap_err();
    }
    // Four in a row are nothing, and the right one starts again.
    it.sign_in("rita", *PASSWORD).await.unwrap();
    assert_eq!(it.count("failed_sign_ins").await, 0);
    for _ in 0..4 {
        it.sign_in("rita", *OTHER_PASSWORD).await.unwrap_err();
    }
    for minutes in [1, 2, 4, 8, 15, 15] {
        let result = it.sign_in("rita", *OTHER_PASSWORD).await;
        assert!(matches!(result, Err(AccessError::WrongCredentials)));
        let result = it.sign_in("rita", *PASSWORD).await;
        let Err(AccessError::TooManyAttempts { seconds }) = result else {
            panic!("{result:?}");
        };
        assert!((minutes * 60 - 10..=minutes * 60).contains(&seconds));
        it.change("update failed_sign_ins set blocked_until = now()")
            .await;
    }
    it.sign_in("rita", *PASSWORD).await.unwrap();
    // The ones of the day before don't count any more.
    for _ in 0..4 {
        it.sign_in("rita", *OTHER_PASSWORD).await.unwrap_err();
    }
    it.change("update failed_sign_ins set last_at = now() - interval '25 hours'")
        .await;
    it.sign_in("rita", *OTHER_PASSWORD).await.unwrap_err();
    it.sign_in("rita", *PASSWORD).await.unwrap();
}

#[tokio::test]
async fn attempts_at_the_same_time_all_count() {
    let mut it = world().await;
    it.company("rita").await;
    let pool = it.server.pool(APP).await;
    let attempts: Vec<_> = (0..10)
        .map(|_| {
            let pool = pool.clone();
            tokio::spawn(async move {
                let sql =
                    "select outcome from sign_in(sha256('rita'), sha256('errada'), sha256('x'),
                    '12 hours', '1 hour')";
                sqlx::query_scalar::<_, String>(sql).fetch_one(&pool).await
            })
        })
        .collect();
    let mut wrong = 0;
    for attempt in attempts {
        wrong += usize::from(attempt.await.unwrap().unwrap() == "wrong");
    }
    assert_eq!(wrong, 5);
}

#[tokio::test]
async fn a_name_is_only_of_one_person() {
    let mut it = world().await;
    let (company, chefe) = it.company("rita").await;
    let code = it.access.invite(company, &chefe, BIA).await.unwrap().code;
    for (login, password, expected) in [
        ("RITA", *PASSWORD, "esse nome"),
        ("é a bia", *PASSWORD, "o nome de entrada"),
        ("bi", *PASSWORD, "o nome de entrada"),
        (
            "bia",
            &PASSWORD[..0],
            "a palavra-passe tem de ter pelo menos 15",
        ),
        ("bia", &PASSWORD[..14], "a palavra-passe"),
    ] {
        let error = it.access.join(&code, login, password).await.unwrap_err();
        assert!(error.to_string().starts_with(expected), "{login}: {error}");
    }
    // The database says the same to whoever doesn't check first.
    let mut app = it.server.connect(APP).await;
    for login in ["é a bia", "bi", "um\ndois"] {
        let join = format!(
            "select join_company('\\x{}', '{login}', substring(sha256('') for 16), 19456, 2, 1,
                 sha256(''))",
            hash_of(&code.expose())
        );
        let error = app.execute(AssertSqlSafe(join)).await.unwrap_err();
        assert!(message(error).contains("sign_ins_login_check"), "{login}");
    }
    // The database says the same to whoever doesn't check first.
    let mut app = it.server.connect(APP).await;
    for login in ["é a bia", "bi", "um\ndois"] {
        let join = format!(
            "select join_company('\\x{}', '{login}', substring(sha256('') for 16), 19456, 2, 1,
                 sha256(''))",
            hash_of(&code.expose())
        );
        let error = app.execute(AssertSqlSafe(join)).await.unwrap_err();
        assert!(message(error).contains("sign_ins_login_check"), "{login}");
    }
    // The code is still good.
    it.access.join(&code, "bia", *PASSWORD).await.unwrap();
    assert_eq!(it.count("users").await, 2);
}

#[tokio::test]
async fn a_session_ends() {
    let mut it = world().await;
    let (company, first) = it.company("rita").await;
    let second = it.sign_in("rita", *PASSWORD).await.unwrap();
    assert!(first != second);
    it.access.sign_out(&first).await.unwrap();
    // The answer may have been lost.
    it.access.sign_out(&first).await.unwrap();
    assert!(!it.is_signed_in(&first).await);
    assert!(it.access.companies(&first).await.unwrap().is_empty());
    assert!(it.is_signed_in(&second).await);

    // Each use counts, but only up to 12 hours.
    let ends =
        "select ends_at > now() + interval '59 minutes' from sessions where ended_at is null";
    it.change("update sessions set ends_at = now() + interval '1 minute'")
        .await;
    assert!(it.is_signed_in(&second).await);
    assert!(it.row(ends).await.get::<bool, _>(0));
    it.change(
        "update sessions set started_at = now() - interval '11 hours 50 minutes',
             ends_at = now() + interval '1 minute', limit_at = now() + interval '10 minutes'",
    )
    .await;
    assert!(it.is_signed_in(&second).await);
    let limit = "select ends_at = limit_at from sessions where ended_at is null";
    assert!(it.row(limit).await.get::<bool, _>(0));
    it.change("update sessions set ends_at = now()").await;
    assert!(!it.is_signed_in(&second).await);
    assert!(it.access.companies(&second).await.unwrap().is_empty());
    let result = it.access.invite(company, &second, BIA).await;
    assert!(matches!(result, Err(AccessError::SignedOut)));
}

#[tokio::test]
async fn sessions_can_only_be_made_shorter() {
    let mut it = world().await;
    it.company("rita").await;
    let hours = |hours: u64| Duration::from_secs(hours * 60 * 60);
    let limits = |lasts, idle| SessionLimits { lasts, idle };
    let pool = it.server.pool(APP).await;
    for wrong in [
        limits(hours(13), hours(1)),
        limits(hours(12), hours(2)),
        limits(hours(12), Duration::ZERO),
        limits(Duration::ZERO, hours(1)),
    ] {
        assert!(Access::new(pool.clone(), wrong).await.is_err());
    }
    let mut app = it.server.connect(APP).await;
    let direct = |lasts: &str, idle: &str| {
        format!(
            "select sign_in(sha256('rita'), (select sha256('x')), sha256('{lasts}{idle}'),
                 '{lasts}', '{idle}')"
        )
    };
    it.change("update sign_ins set password_hash = sha256(sha256('x'))")
        .await;
    for (lasts, idle) in [("13 hours", "1 hour"), ("12 hours", "61 minutes")] {
        let error = app.execute(AssertSqlSafe(direct(lasts, idle))).await;
        assert!(message(error.unwrap_err()).contains("violates check constraint"));
    }
    app.execute(AssertSqlSafe(direct("12 hours", "60 minutes")))
        .await
        .unwrap();
}

#[tokio::test]
async fn a_new_password_ends_what_the_old_one_opened() {
    let mut it = world().await;
    let (_, first) = it.company("rita").await;
    let second = it.sign_in("rita", *PASSWORD).await.unwrap();
    let change = async |old: &str, new: &str| it.access.change_password(&first, old, new).await;
    assert!(matches!(
        change(*OTHER_PASSWORD, made_up("third")).await,
        Err(AccessError::WrongPassword)
    ));
    assert!(matches!(
        change(*PASSWORD, &PASSWORD[..14]).await,
        Err(AccessError::PasswordTooShort)
    ));
    assert!(matches!(
        change(*PASSWORD, *PASSWORD).await,
        Err(AccessError::SamePassword)
    ));
    assert!(it.is_signed_in(&second).await);
    let next = change(*PASSWORD, *OTHER_PASSWORD).await.unwrap();
    for old in [&first, &second] {
        assert!(!it.is_signed_in(old).await);
    }
    assert!(it.is_signed_in(&next).await);
    assert!(it.sign_in("rita", *PASSWORD).await.is_err());
    it.sign_in("rita", *OTHER_PASSWORD).await.unwrap();
    // Whoever takes a session can't try passwords without a limit.
    for _ in 0..5 {
        let result = it
            .access
            .change_password(&next, made_up("wrong"), *PASSWORD)
            .await;
        assert!(matches!(result, Err(AccessError::WrongPassword)));
    }
    let result = it
        .access
        .change_password(&next, *OTHER_PASSWORD, *PASSWORD)
        .await;
    assert!(matches!(result, Err(AccessError::TooManyAttempts { .. })));
}

/// Someone comes in with the old password at the moment in which it's being changed.
#[tokio::test]
async fn the_old_password_does_not_slip_in() {
    let mut it = world().await;
    let (company, chefe) = it.company("rita").await;
    let (bia, _) = it.person(company, &chefe, "bia", BIA).await;
    let code = it
        .access
        .offer_recovery(company, &chefe, bia)
        .await
        .unwrap()
        .code;
    let mut app = it.server.connect(APP).await;
    let recover = format!(
        "begin; select recover_access('\\x{}', substring(sha256('') for 16), 19456, 2, 1, sha256(''))",
        hash_of(&code.expose())
    );
    app.execute(AssertSqlSafe(recover)).await.unwrap();
    let late = tokio::spawn({
        let access = Arc::clone(&it.access);
        async move { access.sign_in("bia", *PASSWORD).await }
    });
    it.someone_waits().await;
    app.execute("commit").await.unwrap();
    let late = late.await.unwrap();
    assert!(matches!(late, Err(AccessError::WrongCredentials)));
    let open = format!("sessions where user_id = '{bia}' and ended_at is null");
    assert_eq!(it.count(&open).await, 0);
}

#[tokio::test]
async fn whoever_forgot_the_password_gets_a_code() {
    let mut it = world().await;
    let (company, chefe) = it.company("rita").await;
    let (bia, session) = it.person(company, &chefe, "bia", BIA).await;
    let access = Arc::clone(&it.access);
    let lost = access
        .offer_recovery(company, &chefe, bia)
        .await
        .unwrap()
        .code;
    let code = access
        .offer_recovery(company, &chefe, bia)
        .await
        .unwrap()
        .code;
    assert!(matches!(
        access.about(&lost).await,
        Err(AccessError::InvalidCode)
    ));
    assert_eq!(
        access.about(&code).await.unwrap(),
        CodeUse::Recovery {
            login: "bia".into()
        }
    );
    // It isn't an invitation.
    let result = access.join(&code, "outra", *PASSWORD).await;
    assert!(matches!(result, Err(AccessError::InvalidCode)));
    for _ in 0..5 {
        it.sign_in("bia", made_up("wrong")).await.unwrap_err();
    }
    assert!(it.is_signed_in(&session).await);
    assert!(matches!(
        access.recover(&code, &PASSWORD[..14]).await,
        Err(AccessError::PasswordTooShort)
    ));
    assert_eq!(access.recover(&code, *OTHER_PASSWORD).await.unwrap(), "bia");
    assert!(!it.is_signed_in(&session).await);
    // Without waiting for the failed attempts.
    it.sign_in("bia", *OTHER_PASSWORD).await.unwrap();
    assert!(matches!(
        access.recover(&code, *PASSWORD).await,
        Err(AccessError::InvalidCode)
    ));
    // An invitation isn't one of these either.
    let carla = Invitation {
        user_code: "carla",
        ..BIA
    };
    let invitation = access.invite(company, &chefe, carla).await.unwrap().code;
    assert!(matches!(
        access.recover(&invitation, *PASSWORD).await,
        Err(AccessError::InvalidCode)
    ));
    let log = format!(
        "audit_log where company_id = '{company}' and details ->> 'user_code' = 'bia'
             and action in ('offered a code to recover the access', 'recovered the access')"
    );
    assert_eq!(it.count(&log).await, 3);
}

/// Otherwise the administrator of one company could get into the others (docs/duvidas-at.md, 5.9).
#[tokio::test]
async fn an_administrator_never_gets_into_another_company() {
    let mut it = world().await;
    let (first, chefe) = it.company("rita").await;
    let (second, other_chefe) = it.another_company("nuno").await;
    let (bia, session) = it.person(first, &chefe, "bia", BIA).await;
    let access = Arc::clone(&it.access);
    let pending = access
        .offer_recovery(first, &chefe, bia)
        .await
        .unwrap()
        .code;
    let invitation = access.invite(second, &other_chefe, BIA).await.unwrap().code;
    let login = access.accept(&session, &invitation).await;
    assert_eq!(login.unwrap(), "bia");
    assert_eq!(access.companies(&session).await.unwrap().len(), 2);
    // Neither the code from before nor a new one.
    assert!(matches!(
        access.recover(&pending, *OTHER_PASSWORD).await,
        Err(AccessError::InvalidCode)
    ));
    for company_and_chefe in [(first, &chefe), (second, &other_chefe)] {
        let (company, chefe) = company_and_chefe;
        assert!(matches!(
            access.offer_recovery(company, chefe, bia).await,
            Err(AccessError::OnlyInstallation)
        ));
        assert!(matches!(
            access.require_new_password(company, chefe, bia).await,
            Err(AccessError::OnlyInstallation)
        ));
    }
    // Someone who was never here.
    let nuno = it.user("nuno").await;
    assert!(matches!(
        access.offer_recovery(first, &chefe, nuno).await,
        Err(AccessError::UnknownMember)
    ));
    assert!(matches!(
        access.remove_member(first, &chefe, nuno, 1).await,
        Err(AccessError::UnknownMember)
    ));
    // Whoever runs the installation can, and both companies know.
    let code = reset_access(&mut it.owner, " BIA ").await.unwrap();
    access.recover(&code, *OTHER_PASSWORD).await.unwrap();
    let log = "audit_log where action = 'recovered the access'";
    assert_eq!(it.count(log).await, 2);
    assert!(matches!(
        reset_access(&mut it.owner, "ninguem").await,
        Err(AccessError::UnknownLogin)
    ));
    let session = it.sign_in("bia", *OTHER_PASSWORD).await.unwrap();
    expire_password(&mut it.owner, "Bia ").await.unwrap();
    assert!(!it.is_signed_in(&session).await);
    let session = it.sign_in("bia", *OTHER_PASSWORD).await.unwrap();
    assert!(access.session(&session).await.unwrap().must_change_password);
    let log = "audit_log where action = 'required a new password'";
    assert_eq!(it.count(log).await, 2);
    assert!(matches!(
        expire_password(&mut it.owner, "ninguem").await,
        Err(AccessError::UnknownLogin)
    ));
    // After leaving one, the other can again.
    access.remove_member(first, &chefe, bia, 1).await.unwrap();
    access
        .offer_recovery(second, &other_chefe, bia)
        .await
        .unwrap();
}

/// The code is offered at the moment in which the person joins another company.
#[tokio::test]
async fn a_code_does_not_slip_in_while_someone_joins_another_company() {
    let mut it = world().await;
    let (first, chefe) = it.company("rita").await;
    let (second, other_chefe) = it.another_company("nuno").await;
    let (bia, session) = it.person(first, &chefe, "bia", BIA).await;
    let code = it
        .access
        .invite(second, &other_chefe, BIA)
        .await
        .unwrap()
        .code;
    let mut app = it.server.connect(APP).await;
    let accept = format!(
        "begin; select accept_invite('\\x{}', '\\x{}')",
        hash_of(&session.expose()),
        hash_of(&code.expose())
    );
    app.execute(AssertSqlSafe(accept)).await.unwrap();
    let offer = tokio::spawn({
        let (access, chefe) = (Arc::clone(&it.access), chefe.clone());
        async move { access.offer_recovery(first, &chefe, bia).await }
    });
    it.someone_waits().await;
    app.execute("commit").await.unwrap();
    let offer = offer.await.unwrap();
    assert!(matches!(offer, Err(AccessError::OnlyInstallation)));
}

#[tokio::test]
async fn a_code_works_once_even_at_the_same_time() {
    let mut it = world().await;
    let created = create_company(&mut it.owner, "599999993", DETAILS, "chefe", "Chefe").await;
    let (_, code) = created.unwrap();
    let joining: Vec<_> = (0..4)
        .map(|number| {
            let (access, code) = (Arc::clone(&it.access), code.clone());
            tokio::spawn(async move {
                let login = format!("pessoa{number}");
                access.join(&code, &login, *PASSWORD).await
            })
        })
        .collect();
    let mut joined = 0;
    for join in joining {
        match join.await.unwrap() {
            Ok(_) => joined += 1,
            Err(error) => assert!(matches!(error, AccessError::InvalidCode), "{error:?}"),
        }
    }
    assert_eq!(joined, 1);
    assert_eq!(it.count("users").await, 1);
}

#[tokio::test]
async fn codes_do_not_last() {
    let mut it = world().await;
    let (company, chefe) = it.company("rita").await;
    let (bia, _) = it.person(company, &chefe, "bia", BIA).await;
    let carla = Invitation {
        user_code: "carla",
        ..BIA
    };
    let access = Arc::clone(&it.access);
    let invitation = access.invite(company, &chefe, carla).await.unwrap().code;
    let recovery = access
        .offer_recovery(company, &chefe, bia)
        .await
        .unwrap()
        .code;
    let lasts =
        "select string_agg(extract(epoch from ends_at - created_at)::int / 3600 || ' h', ', '
        order by ends_at) from access_codes where used_at is null";
    assert_eq!(it.row(lasts).await.get::<String, _>(0), "24 h, 72 h");
    it.change("update access_codes set ends_at = now() where used_at is null")
        .await;
    for code in [&invitation, &recovery] {
        assert!(matches!(
            access.about(code).await,
            Err(AccessError::InvalidCode)
        ));
    }
    // The database says the same to whoever doesn't ask first.
    let mut app = it.server.connect(APP).await;
    for (function, code) in [
        ("join_company($, 'carla',", &invitation),
        ("recover_access($,", &recovery),
    ] {
        let code = format!("'\\x{}'", hash_of(&code.expose()));
        let sql = format!(
            "select {} substring(sha256('') for 16), 19456, 2, 1, sha256(''))",
            function.replace('$', &code)
        );
        let error = app.execute(AssertSqlSafe(sql)).await.unwrap_err();
        assert_eq!(message(error), "the code doesn't work any more");
    }
    let unknown = access.about(&new_code()).await;
    assert!(matches!(unknown, Err(AccessError::InvalidCode)));
}

/// Despacho n.º 8632/2014, 3.3.6.
#[tokio::test]
async fn the_code_of_a_user_is_never_of_someone_else() {
    let mut it = world().await;
    let (company, chefe) = it.company("rita").await;
    let access = Arc::clone(&it.access);
    // The first invitation was lost.
    let lost = access.invite(company, &chefe, BIA).await.unwrap().code;
    let (bia, session) = it.person(company, &chefe, "bia", BIA).await;
    assert!(matches!(
        access.about(&lost).await,
        Err(AccessError::InvalidCode)
    ));
    access.remove_member(company, &chefe, bia, 1).await.unwrap();
    assert!(access.companies(&session).await.unwrap().is_empty());
    for user_code in ["bia", "BIA"] {
        let again = Invitation { user_code, ..BIA };
        let result = access.invite(company, &chefe, again).await;
        assert!(matches!(result, Err(AccessError::UserCodeTaken)));
    }
    for (user_code, name, expected) in [
        (
            "com espaço",
            "Bia",
            "há campos por corrigir: código de utilizador (",
        ),
        (
            &"a".repeat(31),
            "Bia",
            "há campos por corrigir: código de utilizador (",
        ),
        ("b", " ", "há campos por corrigir: nome"),
    ] {
        let wrong = Invitation {
            user_code,
            name,
            ..BIA
        };
        let error = access.invite(company, &chefe, wrong).await.unwrap_err();
        assert!(error.to_string().starts_with(expected), "{error}");
    }
    // Whoever comes back keeps the one they had.
    let back = Invitation {
        user_code: "bia2",
        name: "Beatriz",
        role: Role::Admin,
    };
    let code = access.invite(company, &chefe, back).await.unwrap().code;
    access.accept(&session, &code).await.unwrap();
    let companies = access.companies(&session).await.unwrap();
    assert_eq!(
        (companies[0].user_code.as_str(), companies[0].role),
        ("bia", Role::Admin)
    );
    // And nobody is twice in the same company. The code isn't wasted.
    let code = access.invite(company, &chefe, back).await.unwrap().code;
    assert!(matches!(
        access.accept(&session, &code).await,
        Err(AccessError::AlreadyMember)
    ));
    access.join(&code, "carla", *PASSWORD).await.unwrap();
}

/// Whoever was invited first would only find out when the code didn't work.
#[tokio::test]
async fn an_invitation_never_takes_the_place_of_someone_else() {
    let mut it = world().await;
    let (company, chefe) = it.company("rita").await;
    let access = Arc::clone(&it.access);
    let first = access.invite(company, &chefe, BIA).await.unwrap().code;
    for other in [
        Invitation {
            name: "Beatriz",
            ..BIA
        },
        Invitation {
            role: Role::Admin,
            ..BIA
        },
        Invitation {
            user_code: "BIA",
            name: "Beatriz",
            ..BIA
        },
    ] {
        let result = access.invite(company, &chefe, other).await;
        assert!(matches!(result, Err(AccessError::AlreadyInvited)));
        assert!(access.about(&first).await.is_ok());
    }
    // The same one only needs another code.
    let again = access.invite(company, &chefe, BIA).await.unwrap().code;
    assert!(access.about(&first).await.is_err());
    assert!(access.about(&again).await.is_ok());
    assert_eq!(it.count("access_codes where member_code = 'bia'").await, 1);
    // Nobody can come in with one that ran out of time.
    it.change("update access_codes set ends_at = now() where member_code = 'bia'")
        .await;
    let other = Invitation {
        name: "Beatriz",
        ..BIA
    };
    access.invite(company, &chefe, other).await.unwrap();
}

/// Someone withdraws what an old list has, after someone else asked for another code.
#[tokio::test]
async fn a_new_code_is_still_the_same_invitation() {
    let mut it = world().await;
    let (company, chefe) = it.company("rita").await;
    let access = Arc::clone(&it.access);
    let pending = async || {
        let staff = access.people(company, &chefe).await.unwrap();
        assert_eq!(staff.invitations.len(), 1);
        staff.invitations[0].id
    };
    access.invite(company, &chefe, BIA).await.unwrap();
    let seen = pending().await;
    // Also in the case of the code, and after its time.
    it.change("update access_codes set ends_at = now() where used_at is null")
        .await;
    let again = Invitation {
        user_code: "BIA",
        ..BIA
    };
    let code = access.invite(company, &chefe, again).await.unwrap().code;
    assert_eq!(pending().await, seen);
    let withdrawn = access.withdraw_invitation(company, &chefe, seen).await;
    withdrawn.unwrap();
    assert!(access.join(&code, "bia", *PASSWORD).await.is_err());

    // Whoever runs the installation can do the same.
    let first = invite_administrator(&mut it.owner, company, "carla", "Carla").await;
    first.unwrap();
    let seen = pending().await;
    let code = invite_administrator(&mut it.owner, company, "carla", "Carla").await;
    assert_eq!(pending().await, seen);
    let withdrawn = access.withdraw_invitation(company, &chefe, seen).await;
    withdrawn.unwrap();
    assert!(access.about(&code.unwrap()).await.is_err());

    // Someone else has another one.
    invite_administrator(&mut it.owner, company, "carla", "Carla")
        .await
        .unwrap();
    let seen = pending().await;
    invite_administrator(&mut it.owner, company, "carla", "Carla Maria")
        .await
        .unwrap();
    assert_ne!(pending().await, seen);
}

/// If someone knew the password of an administrator, this is where another one sees who came in with it.
#[tokio::test]
async fn an_administrator_sees_who_came_in_and_who_invited_them() {
    let mut it = world().await;
    let (company, chefe) = it.company("rita").await;
    let now = async |it: &mut World| -> i64 {
        let now = "select floor(extract(epoch from clock_timestamp()))::bigint";
        it.row(now).await.get(0)
    };
    let seen = async |it: &World, company, session: &Session| {
        let staff = it.access.people(company, session).await.unwrap();
        let of = |it: Colleague| (it.user_code, (it.joined_at, it.invited_by));
        staff.people.into_iter().map(of).collect::<BTreeMap<_, _>>()
    };
    // Whoever runs the installation invited the first one.
    let (first, nobody) = seen(&it, company, &chefe).await["chefe"].clone();
    assert!((now(&mut it).await - 60..=now(&mut it).await).contains(&first.unwrap()));
    assert_eq!(nobody, None);

    // Someone else invited the same person before, and it wasn't that code that they used.
    let zita = Invitation {
        user_code: "Zita",
        name: "Zita",
        role: Role::Admin,
    };
    let (_, zita) = it.person(company, &chefe, "zita", zita).await;
    it.access.invite(company, &chefe, BIA).await.unwrap();
    let (bia, session) = it.person(company, &zita, "bia", BIA).await;
    let everyone = seen(&it, company, &chefe).await;
    assert_eq!(everyone["Zita"].1.as_deref(), Some("chefe"));
    assert_eq!(everyone["bia"].1.as_deref(), Some("Zita"));

    // An invitation says nothing before someone uses it, also of somebody who already left.
    let unprotected = "set session_replication_role = replica";
    it.admin.execute(unprotected).await.unwrap();
    it.change("update audit_log set at = at - interval '1 day'")
        .await;
    let before = seen(&it, company, &chefe).await["bia"].clone();
    it.access
        .remove_member(company, &chefe, bia, 1)
        .await
        .unwrap();
    let back = Invitation {
        user_code: "bia2",
        ..BIA
    };
    let code = it.access.invite(company, &chefe, back).await.unwrap().code;
    assert_eq!(seen(&it, company, &chefe).await["bia"], before);
    // Whoever comes back has the first code, so nobody can tell who invited them. It never says someone else.
    it.access.accept(&session, &code).await.unwrap();
    let (again, by) = seen(&it, company, &chefe).await["bia"].clone();
    assert!(again.unwrap() > before.0.unwrap() + 80_000, "{again:?}");
    assert_eq!(by, None);

    // The same code in another company is of somebody else.
    let (second, other) = it.another_company("nuno").await;
    it.person(second, &other, "outra", BIA).await;
    assert_eq!(seen(&it, company, &chefe).await["bia"], (again, None));
    let theirs = seen(&it, second, &other).await;
    assert_eq!(theirs["bia"].1.as_deref(), Some("chefe"));

    // From before anyone could sign in.
    it.change("delete from audit_log").await;
    assert_eq!(seen(&it, company, &chefe).await["bia"], (None, None));
    // Only for administrators, as everything in the list.
    let refused = it.access.people(company, &session).await;
    assert!(
        matches!(refused, Err(AccessError::NotAllowed)),
        "{refused:?}"
    );
}

/// The person comes in with the first code while someone asks for another one. Nobody could use that one.
#[tokio::test]
async fn inviting_again_waits_for_whoever_is_coming_in() {
    let mut it = world().await;
    let (company, chefe) = it.company("rita").await;
    let code = it.access.invite(company, &chefe, BIA).await.unwrap().code;
    let mut joining = it.server.connect(ADMIN).await;
    let join = format!(
        "begin; select join_company('\\x{}', 'bia', substring(sha256('') for 16), 19456, 2, 1,
             sha256(''))",
        hash_of(&code.expose())
    );
    joining.execute(AssertSqlSafe(join)).await.unwrap();
    let again = {
        let (access, session) = (Arc::clone(&it.access), chefe.clone());
        tokio::spawn(async move { access.invite(company, &session, BIA).await })
    };
    it.someone_waits().await;
    joining.execute("commit").await.unwrap();
    let result = again.await.unwrap();
    assert!(
        matches!(result, Err(AccessError::UserCodeTaken)),
        "{result:?}"
    );
    let staff = it.access.people(company, &chefe).await.unwrap();
    assert_eq!(staff.invitations, []);
}

#[tokio::test]
async fn a_withdrawn_invitation_opens_nothing() {
    let mut it = world().await;
    let (company, chefe) = it.company("rita").await;
    let (second, other_chefe) = it.another_company("nuno").await;
    let access = Arc::clone(&it.access);
    let code = access.invite(company, &chefe, BIA).await.unwrap().code;
    let theirs = access.invite(second, &other_chefe, BIA).await.unwrap().code;
    let pending = async |company: Uuid, session: &Session| {
        let staff = access.people(company, session).await.unwrap();
        staff.invitations[0].id
    };
    let (invitation, other) = (
        pending(company, &chefe).await,
        pending(second, &other_chefe).await,
    );
    // The second time, and one that is of another company or of nobody, look the same.
    for id in [invitation, invitation, other, Uuid::now_v7()] {
        let withdrawn = access.withdraw_invitation(company, &chefe, id).await;
        withdrawn.unwrap();
    }
    assert!(access.join(&code, "bia", *PASSWORD).await.is_err());
    assert!(access.about(&theirs).await.is_ok());
    let log = format!(
        "audit_log where company_id = '{company}' and action = 'withdrew an invitation'
             and user_code = 'chefe' and details = '{{\"user_code\": \"bia\", \"role\": \"member\"}}'"
    );
    assert_eq!(it.count(&log).await, 1);
    assert_eq!(
        it.count("audit_log where action = 'withdrew an invitation'")
            .await,
        1
    );

    // After someone came in with it, it has to say so.
    access.join(&theirs, "bia", *PASSWORD).await.unwrap();
    let late = access.withdraw_invitation(second, &other_chefe, other);
    assert!(matches!(late.await, Err(AccessError::InvitationUsed)));
    // A code to recover the access isn't an invitation.
    let bia = it.user("bia").await;
    let recovery = access.offer_recovery(second, &other_chefe, bia);
    let recovery = recovery.await.unwrap().code;
    let id = it
        .row("select id from access_codes where user_id is not null")
        .await
        .get(0);
    let nothing = access.withdraw_invitation(second, &other_chefe, id).await;
    nothing.unwrap();
    assert!(access.about(&recovery).await.is_ok());
}

/// Whoever withdraws it can't believe that nobody came in.
#[tokio::test]
async fn withdrawing_waits_for_whoever_is_using_it() {
    let mut it = world().await;
    let (company, chefe) = it.company("rita").await;
    let code = it.access.invite(company, &chefe, BIA).await.unwrap().code;
    let staff = it.access.people(company, &chefe).await.unwrap();
    let invitation = staff.invitations[0].id;
    let mut joining = it.server.connect(ADMIN).await;
    let take = format!(
        "begin; update access_codes set used_at = now() where code_hash = '\\x{}'",
        hash_of(&code.expose())
    );
    joining.execute(AssertSqlSafe(take)).await.unwrap();
    let withdraw = {
        let access = Arc::clone(&it.access);
        let session = chefe.clone();
        tokio::spawn(async move {
            access
                .withdraw_invitation(company, &session, invitation)
                .await
        })
    };
    it.someone_waits().await;
    joining.execute("commit").await.unwrap();
    let result = withdraw.await.unwrap();
    assert!(
        matches!(result, Err(AccessError::InvitationUsed)),
        "{result:?}"
    );
}

#[tokio::test]
async fn administrators_see_who_is_in_the_company() {
    let mut it = world().await;
    let (company, chefe) = it.company("rita").await;
    let (second, other_chefe) = it.another_company("nuno").await;
    let access = Arc::clone(&it.access);
    let person = |user_code: &'static str, role| Invitation {
        user_code,
        role,
        ..BIA
    };
    let (zita, _) = it
        .person(company, &chefe, "zita", person("Zita", Role::Reader))
        .await;
    let (bia, _) = it.person(company, &chefe, "bia", BIA).await;
    access
        .remove_member(company, &chefe, zita, 1)
        .await
        .unwrap();
    let carla = person("carla", Role::Admin);
    let invited = access.invite(company, &chefe, carla).await.unwrap();
    // Of another company, and a code that isn't an invitation.
    access.invite(second, &other_chefe, BIA).await.unwrap();
    access.offer_recovery(company, &chefe, bia).await.unwrap();
    // Someone from before there were names to sign in with.
    it.change(&format!(
        "with u as (insert into users values ('{0}'))
         insert into memberships values ('{company}', '{0}', 'antigo', 'Antigo', 'member')",
        Uuid::now_v7()
    ))
    .await;

    let list = async || {
        let staff = access.people(company, &chefe).await.unwrap();
        let people = staff.people.into_iter().map(|it| {
            let state = (it.has_left, it.can_sign_in);
            (it.user_code, it.role, it.revision, state)
        });
        (people.collect::<Vec<_>>(), staff.invitations)
    };
    let (people, invitations) = list().await;
    let one = |code: &str, role, revision, state| (code.to_string(), role, revision, state);
    let expected = [
        one("antigo", Role::Member, 1, (false, false)),
        one("bia", Role::Member, 1, (false, true)),
        one("chefe", Role::Admin, 1, (false, true)),
        one("Zita", Role::Reader, 2, (true, false)),
    ];
    assert_eq!(people, expected);
    assert_eq!(invitations.len(), 1);
    let waiting = &invitations[0];
    assert_eq!(
        (waiting.user_code.as_str(), waiting.role, waiting.ends_at),
        ("carla", Role::Admin, invited.ends_at)
    );

    // Until the code is used, the old password is good for nothing.
    reset_access(&mut it.owner, "bia").await.unwrap();
    let (people, _) = list().await;
    assert_eq!(people[1].3, (false, false));
    // It stays in the list after its time, so that someone sees that nobody came.
    it.change(
        "update access_codes set ends_at = now() - interval '1 day' where member_code = 'carla'",
    )
    .await;
    let (_, invitations) = list().await;
    assert_eq!(invitations.len(), 1);
    assert!(invitations[0].ends_at < invited.ends_at);
}

#[tokio::test]
async fn a_new_code_says_until_when_it_works() {
    let mut it = world().await;
    let (company, chefe) = it.company("rita").await;
    let (bia, _) = it.person(company, &chefe, "bia", BIA).await;
    let access = Arc::clone(&it.access);
    let carla = Invitation {
        user_code: "carla",
        ..BIA
    };
    let invited = access.invite(company, &chefe, carla).await.unwrap();
    let recovery = access.offer_recovery(company, &chefe, bia).await.unwrap();
    let now: i64 = it
        .row("select floor(extract(epoch from now()))::bigint")
        .await
        .get(0);
    for (new, hours) in [(invited, 72), (recovery, 24)] {
        let left = new.ends_at - now;
        assert!((hours * 3600 - 60..=hours * 3600).contains(&left), "{left}");
    }
}

/// Two administrators have the same list open, and one takes the role of someone away. The other one only
/// corrects the name.
#[tokio::test]
async fn an_old_screen_gives_no_role_back() {
    let mut it = world().await;
    let (company, chefe) = it.company("rita").await;
    let admin = Invitation {
        role: Role::Admin,
        ..BIA
    };
    let (bia, session) = it.person(company, &chefe, "bia", admin).await;
    let access = Arc::clone(&it.access);
    let change =
        |revision, name, role| access.change_member(company, &chefe, bia, revision, name, role);
    assert_eq!(change(1, "Bia", Role::Member).await.unwrap(), 2);
    let old = change(1, "Beatriz", Role::Admin).await;
    assert!(matches!(old, Err(AccessError::Changed)));
    let companies = access.companies(&session).await.unwrap();
    assert_eq!(companies[0].role, Role::Member);
    // The answer was lost, and nothing changes the second time.
    assert_eq!(change(1, "Bia", Role::Member).await.unwrap(), 2);
    assert_eq!(
        it.count("audit_log where action = 'changed a person'")
            .await,
        1
    );
    assert_eq!(change(2, "Beatriz", Role::Member).await.unwrap(), 3);

    // Whoever leaves and comes back isn't the same as before.
    access.remove_member(company, &chefe, bia, 3).await.unwrap();
    let left = change(3, "Beatriz", Role::Admin).await;
    assert!(matches!(left, Err(AccessError::UnknownMember)));
    let back = Invitation {
        user_code: "bia2",
        name: "Beatriz",
        role: Role::Reader,
    };
    let code = access.invite(company, &chefe, back).await.unwrap().code;
    access.accept(&session, &code).await.unwrap();
    let old = change(3, "Beatriz", Role::Admin).await;
    assert!(matches!(old, Err(AccessError::Changed)));
    // Not even the request that took them out, if it gets here again.
    let again = access.remove_member(company, &chefe, bia, 3).await;
    assert!(matches!(again, Err(AccessError::Changed)));
    assert_eq!(access.companies(&session).await.unwrap().len(), 1);
    access.remove_member(company, &chefe, bia, 5).await.unwrap();
}

#[tokio::test]
async fn removing_twice_is_right() {
    let mut it = world().await;
    let (company, chefe) = it.company("rita").await;
    let (bia, _) = it.person(company, &chefe, "bia", BIA).await;
    for _ in 0..2 {
        it.access
            .remove_member(company, &chefe, bia, 1)
            .await
            .unwrap();
    }
    assert_eq!(
        it.count("audit_log where action = 'removed a person'")
            .await,
        1
    );
    let nobody = it
        .access
        .remove_member(company, &chefe, Uuid::now_v7(), 1)
        .await;
    assert!(matches!(nobody, Err(AccessError::UnknownMember)));
}

#[tokio::test]
async fn an_old_screen_puts_no_address_back() {
    let mut it = world().await;
    let (company, chefe) = it.company("rita").await;
    let access = Arc::clone(&it.access);
    let change = |revision, details| access.change_company(company, &chefe, revision, details);
    let moved = CompanyDetails {
        address: "Rua Inventada, 10",
        ..DETAILS
    };
    assert_eq!(change(1, moved).await.unwrap(), 2);
    assert_eq!(change(1, moved).await.unwrap(), 2);
    let renamed = CompanyDetails {
        name: "Outra",
        ..DETAILS
    };
    assert!(matches!(
        change(1, renamed).await,
        Err(AccessError::Changed)
    ));
    let card = access.company(company, &chefe).await.unwrap();
    assert_eq!(
        (card.revision, card.name.as_str(), card.address.as_str()),
        (2, DETAILS.name, moved.address)
    );
    assert_eq!(
        it.count("audit_log where action = 'changed the company'")
            .await,
        1
    );
}

fn told(error: AccessError) -> Vec<String> {
    let AccessError::Fields(problems) = error else {
        panic!("{error:?}");
    };
    let told = |it: FieldProblem| {
        let line = it.line.map_or(String::new(), |line| format!(" {line}"));
        format!("{} {}{line}", it.field.unwrap(), it.code.code())
    };
    problems.into_iter().map(told).collect()
}

fn registration(activity: &str, of: Option<&str>, number: &str) -> Registration {
    Registration {
        activity: activity.into(),
        of: of.map(Into::into),
        number: number.into(),
    }
}

/// The company of a branch.
fn abroad() -> Origin {
    Origin {
        kind: "S.L.".into(),
        seat: "Calle Uno, 1, Madrid".into(),
        registry: "Madrid".into(),
        number: "M-1".into(),
    }
}

/// Everything that a company with a capital can have.
fn limited() -> Particulars {
    Particulars {
        kind: Some("limited_by_quotas".into()),
        registry: Some("Porto".into()),
        capital: Some("5000.00".into()),
        paid_in: Some("2500.00".into()),
        equity: Some(Equity::HalfOrLess("-120.50".into())),
        in_liquidation: true,
        origin: None,
        registrations: Some(vec![
            registration("producer", Some("packaging"), "PT01000000"),
            registration("producer", Some("tyres"), "PT04000000"),
            registration("local_lodging", Some("Casa de Exemplo"), "1/AL"),
            registration("local_lodging", Some("Outra Casa"), "2/AL"),
            registration("other", Some("Registo de Exemplo"), "3"),
        ]),
    }
}

/// Código das Sociedades Comerciais, article 171. It has a revision, as everything else in the company.
#[tokio::test]
async fn a_company_says_what_the_law_asks_of_it() {
    let mut it = world().await;
    let (company, chefe) = it.company("rita").await;
    let access = Arc::clone(&it.access);
    let card = access.company(company, &chefe).await.unwrap();
    assert_eq!(card.particulars, Particulars::default());
    assert!(!card.equity_due);
    let change = async |revision, new: &Particulars| {
        let changed = access.change_particulars(company, &chefe, revision, new, false);
        changed.await
    };
    let branch = Particulars {
        kind: Some("foreign_branch".into()),
        registry: Some("Lisboa".into()),
        origin: Some(abroad()),
        registrations: Some(Vec::new()),
        ..Particulars::default()
    };
    let nothing_known = Particulars {
        kind: Some("limited_by_shares".into()),
        ..Particulars::default()
    };
    for (new, revision) in [(limited(), 2), (branch, 3), (nothing_known, 4)] {
        assert_eq!(change(revision - 1, &new).await.unwrap(), revision);
        // Again, because the answer got lost.
        assert_eq!(change(revision - 1, &new).await.unwrap(), revision);
        let card = access.company(company, &chefe).await.unwrap();
        assert_eq!((card.revision, card.particulars), (revision, new));
    }
    assert!(matches!(
        change(2, &limited()).await,
        Err(AccessError::Changed)
    ));
    // All of the capital was paid, which is what it means to say nothing.
    let paid = Particulars {
        paid_in: Some("5000".into()),
        ..limited()
    };
    change(4, &paid).await.unwrap();
    let card = access.company(company, &chefe).await.unwrap();
    assert_eq!(card.particulars.paid_in, None);
    // What is somewhere else in the company doesn't touch it.
    access
        .change_company(company, &chefe, 5, DETAILS)
        .await
        .unwrap();
    let after = access.company(company, &chefe).await.unwrap();
    assert_eq!(after.particulars, card.particulars);
    let log =
        "audit_log where action = 'changed the particulars of the company' and user_code = 'chefe'";
    assert_eq!(it.count(log).await, 4);
}

#[tokio::test]
async fn each_kind_of_company_only_has_what_is_of_it() {
    let mut it = world().await;
    let (company, chefe) = it.company("rita").await;
    let access = Arc::clone(&it.access);
    let refused = async |new: Particulars| {
        let changed = access.change_particulars(company, &chefe, 1, &new, false);
        told(changed.await.unwrap_err())
    };
    assert_eq!(refused(Particulars::default()).await, ["kind required"]);
    let of = |kind: &str| Particulars {
        kind: Some(kind.into()),
        origin: Some(abroad()),
        registrations: None,
        ..limited()
    };
    assert_eq!(refused(of("lda")).await, ["kind invalid"]);
    let [liquidation, origin] = ["in_liquidation not_of_this_kind", "origin not_of_this_kind"];
    let money = [
        "capital not_of_this_kind",
        "paid_in not_of_this_kind",
        "equity not_of_this_kind",
    ];
    for (kind, last) in [
        ("sole_trader", vec![liquidation, origin]),
        ("other_entity", vec![liquidation, origin]),
        ("general_partnership", vec![origin]),
        ("limited_partnership", vec![origin]),
        ("individual_establishment", vec![origin]),
        ("foreign_branch", vec![]),
    ] {
        let expected = [money.to_vec(), last].concat();
        assert_eq!(refused(of(kind)).await, expected, "{kind}");
    }
    // It also has a capital, and the law doesn't ask it about the equity.
    assert_eq!(refused(of("cooperative")).await, [money[2], origin]);
    for kind in [
        "limited_by_quotas",
        "limited_by_shares",
        "partnership_by_shares",
    ] {
        assert_eq!(refused(of(kind)).await, [origin], "{kind}");
    }
    // What was refused above is all that they can't have.
    for (revision, kind) in (1..).zip(COMPANY_KINDS) {
        let has_equity = kind.ends_with("shares") || kind == "limited_by_quotas";
        let has_capital = has_equity || kind == "cooperative";
        let new = Particulars {
            kind: Some(kind.into()),
            capital: limited().capital.filter(|_| has_capital),
            paid_in: limited().paid_in.filter(|_| has_capital),
            equity: limited().equity.filter(|_| has_equity),
            in_liquidation: !["sole_trader", "other_entity"].contains(&kind),
            origin: (kind == "foreign_branch").then(abroad),
            ..limited()
        };
        let changed = access.change_particulars(company, &chefe, revision, &new, false);
        assert_eq!(changed.await.unwrap(), revision + 1, "{kind}");
        let card = access.company(company, &chefe).await.unwrap();
        assert_eq!(card.particulars, new);
    }
}

#[tokio::test]
async fn what_is_wrong_in_the_particulars_says_where_it_is() {
    let mut it = world().await;
    let (company, chefe) = it.company("rita").await;
    let access = Arc::clone(&it.access);
    let refused = async |new: Particulars| {
        let changed = access.change_particulars(company, &chefe, 1, &new, false);
        told(changed.await.unwrap_err())
    };
    let some = |text: &str| Some(text.to_string());
    let with = |change: &dyn Fn(&mut Particulars)| {
        let mut new = limited();
        change(&mut new);
        new
    };
    let low = |amount: &str| Some(Equity::HalfOrLess(amount.into()));
    for (new, expected) in [
        (with(&|it| it.registry = some(" ")), "registry required"),
        (
            with(&|it| it.registry = Some("a".repeat(41))),
            "registry too_long",
        ),
        (
            with(&|it| it.registry = some("北")),
            "registry cannot_print",
        ),
        // SAF-T doesn't take it there.
        (
            with(&|it| it.registry = some("Porto^")),
            "registry invalid_characters",
        ),
        (
            with(&|it| it.registry = some("Por\nto")),
            "registry invalid_characters",
        ),
        (with(&|it| it.capital = some("0")), "capital zero"),
        (with(&|it| it.capital = some("-1")), "capital negative"),
        (with(&|it| it.capital = some("1,5")), "capital invalid"),
        (
            with(&|it| it.capital = some("5000.001")),
            "capital not_an_amount",
        ),
        (
            with(&|it| it.capital = some("10000000000000")),
            "capital not_an_amount",
        ),
        (with(&|it| it.capital = None), "capital required"),
        (
            with(&|it| it.paid_in = some("5000.01")),
            "paid_in more_than_capital",
        ),
        (with(&|it| it.paid_in = some("-0.01")), "paid_in negative"),
        (
            with(&|it| it.equity = low("2500.01")),
            "equity more_than_half_capital",
        ),
        (with(&|it| it.equity = low("")), "equity invalid"),
    ] {
        assert_eq!(refused(new).await, [expected]);
    }
    type Part = fn(&mut Origin) -> &mut String;
    let parts: [(&str, usize, Part); 4] = [
        ("origin.kind", 40, |it| &mut it.kind),
        ("origin.seat", 200, |it| &mut it.seat),
        ("origin.registry", 40, |it| &mut it.registry),
        ("origin.number", 30, |it| &mut it.number),
    ];
    for (field, longest, part) in parts {
        for (text, code) in [
            (String::new(), "required"),
            ("a".repeat(longest + 1), "too_long"),
            ("a\nb".into(), "invalid_characters"),
            ("a\tb".into(), "invalid_characters"),
        ] {
            let mut origin = abroad();
            *part(&mut origin) = text;
            let new = Particulars {
                kind: some("foreign_branch"),
                origin: Some(origin),
                ..Particulars::default()
            };
            assert_eq!(refused(new).await, [format!("{field} {code}")]);
        }
    }
    let listed = |all: &[Registration]| Particulars {
        registrations: Some(all.to_vec()),
        ..limited()
    };
    let right = registration("construction", None, "1");
    let [activity, number] = ["registrations.activity", "registrations.number"];
    for (wrong, expected) in [
        (
            registration("sailing", None, "1"),
            format!("{activity} invalid 2"),
        ),
        (
            registration("producer", None, "1"),
            format!("{activity} invalid 2"),
        ),
        (
            registration("producer", Some("books"), "1"),
            format!("{activity} invalid 2"),
        ),
        (
            registration("construction", Some("x"), "1"),
            format!("{activity} invalid 2"),
        ),
        (
            registration("other", None, "1"),
            format!("{activity} invalid 2"),
        ),
        (
            registration("other", Some(&"a".repeat(41)), "1"),
            format!("{activity} too_long 2"),
        ),
        (
            registration("local_lodging", None, "1"),
            format!("{activity} invalid 2"),
        ),
        (
            registration("local_lodging", Some(""), "1"),
            format!("{activity} required 2"),
        ),
        (
            registration("local_lodging", Some(&"a".repeat(101)), "1"),
            format!("{activity} too_long 2"),
        ),
        (
            registration("construction", None, "1\n2"),
            format!("{number} invalid_characters 2"),
        ),
        (
            registration("construction", None, ""),
            format!("{number} required 2"),
        ),
        (
            registration("construction", None, &"1".repeat(21)),
            format!("{number} too_long 2"),
        ),
        (right.clone(), format!("{number} repeated_registration 2")),
    ] {
        assert_eq!(refused(listed(&[right.clone(), wrong])).await, [expected]);
    }
    let many = |how_many: u8| {
        let all = (0..how_many).map(|it| registration("construction", None, &it.to_string()));
        listed(&all.collect::<Vec<_>>())
    };
    assert_eq!(
        refused(many(51)).await,
        ["registrations too_many_registrations"]
    );
    access
        .change_particulars(company, &chefe, 1, &many(50), false)
        .await
        .unwrap();
}

/// Código das Sociedades Comerciais, article 65(5): from April, the last balance is another one.
#[tokio::test]
async fn an_answer_about_the_equity_is_of_one_year() {
    let mut it = world().await;
    let due = "select is_equity_due($1::date, $2::date)";
    for (told_on, today, is_due) in [
        ("2026-04-01", "2027-03-31", false),
        ("2026-04-01", "2027-04-01", true),
        ("2026-03-31", "2026-04-01", true),
        ("2026-03-31", "2026-12-31", true),
        ("2025-12-31", "2026-03-31", false),
        ("2027-01-01", "2027-03-31", false),
    ] {
        let found = sqlx::query_scalar(due).bind(told_on).bind(today);
        let found: bool = found.fetch_one(&mut it.admin).await.unwrap();
        assert_eq!(found, is_due, "{told_on} {today}");
    }
    let (company, chefe) = it.company("rita").await;
    let access = Arc::clone(&it.access);
    let change = async |revision, new: &Particulars, confirms| {
        let changed = access.change_particulars(company, &chefe, revision, new, confirms);
        changed.await.unwrap()
    };
    let is_due = async || access.company(company, &chefe).await.unwrap().equity_due;
    assert_eq!(change(1, &limited(), false).await, 2);
    assert!(!is_due().await);
    let old = "update companies set equity_told_on = equity_told_on - 400";
    it.admin.execute(old).await.unwrap();
    assert!(is_due().await);
    // Another change says nothing about it.
    let moved = Particulars {
        registry: Some("Braga".into()),
        ..limited()
    };
    assert_eq!(change(3, &moved, false).await, 4);
    assert!(is_due().await);
    assert_eq!(change(4, &moved, false).await, 4);
    // The same answer, of this year.
    assert_eq!(change(4, &moved, true).await, 5);
    assert!(!is_due().await);
    assert_eq!(change(5, &moved, true).await, 5);
    it.admin.execute(old).await.unwrap();
    let above = Particulars {
        equity: Some(Equity::AboveHalf),
        ..moved
    };
    assert_eq!(change(6, &above, false).await, 7);
    assert!(!is_due().await);
    // Half of another capital is another question, whatever the answer was.
    let mut before = above;
    let mut revision = 7;
    for (capital, equity) in [
        ("50000.00", Equity::AboveHalf),
        ("60000.00", Equity::HalfOrLess("10.00".into())),
        ("70000.00", Equity::HalfOrLess("10.00".into())),
        ("10.00", Equity::AboveHalf),
    ] {
        let new = Particulars {
            capital: Some(capital.into()),
            paid_in: None,
            equity: Some(equity),
            ..before.clone()
        };
        let is_same = new.equity == before.equity;
        if is_same {
            let changed = access.change_particulars(company, &chefe, revision, &new, false);
            assert_eq!(told(changed.await.unwrap_err()), ["equity capital_changed"]);
            // With an old screen, it can be the other person who changed it.
            let late = access.change_particulars(company, &chefe, revision - 1, &new, false);
            assert!(matches!(late.await, Err(AccessError::Changed)));
        }
        assert_eq!(change(revision, &new, is_same).await, revision + 1);
        (before, revision) = (new, revision + 1);
    }
    it.admin.execute(old).await.unwrap();
    let more = Particulars {
        capital: Some("20.00".into()),
        ..before.clone()
    };
    assert_eq!(change(revision + 1, &more, true).await, revision + 2);
    assert!(!is_due().await);
    // Whoever doesn't know any more can say so.
    let unknown = Particulars {
        capital: Some("30.00".into()),
        equity: None,
        ..before
    };
    assert_eq!(change(revision + 2, &unknown, false).await, revision + 3);
}

/// Another version of the program saved it, and this one can't say what it is.
#[tokio::test]
async fn a_registration_that_nobody_here_knows_stays_as_it_is() {
    let mut it = world().await;
    let (company, chefe) = it.company("rita").await;
    let access = Arc::clone(&it.access);
    let change = async |revision, all: &[Registration]| {
        let new = Particulars {
            registrations: Some(all.to_vec()),
            ..limited()
        };
        let changed = access.change_particulars(company, &chefe, revision, &new, false);
        changed.await
    };
    let mine = registration("construction", None, "1");
    assert_eq!(change(1, std::slice::from_ref(&mine)).await.unwrap(), 2);
    let newer = [
        registration("space_travel", None, "7"),
        registration("producer", Some("rockets"), "8"),
        registration("construction", Some("moon"), "9"),
    ];
    let all = [newer.to_vec(), vec![mine.clone()]].concat();
    let saved = serde_json::to_string(&all).unwrap();
    let sql = format!("update companies set registrations = '{saved}'");
    it.admin.execute(AssertSqlSafe(sql)).await.unwrap();
    let card = access.company(company, &chefe).await.unwrap();
    assert_eq!(card.particulars.registrations.as_ref(), Some(&all));
    let missing = "registrations unknown_registration";
    for (place, newer) in newer.iter().enumerate() {
        let mut without = all.clone();
        without.remove(place);
        let refused = change(card.revision, &without).await.unwrap_err();
        assert_eq!(told(refused), [missing]);
        // With another number, it's another one.
        let mut changed = all.clone();
        changed[place].number = "10".into();
        let refused = change(card.revision, &changed).await.unwrap_err();
        let line = place + 1;
        let invalid = format!("registrations.activity invalid {line}");
        assert_eq!(told(refused), [missing, &invalid], "{newer:?}");
        // Whoever has an old screen reads it again first.
        let late = change(card.revision - 1, &without).await;
        assert!(matches!(late, Err(AccessError::Changed)));
    }
    let nobody = Particulars {
        registrations: None,
        ..limited()
    };
    let refused = access.change_particulars(company, &chefe, card.revision, &nobody, false);
    assert_eq!(told(refused.await.unwrap_err()), [missing]);
    // The rest of the company still changes.
    let other = registration("other", Some("Registo de Exemplo"), "2");
    let more = [newer.to_vec(), vec![other]].concat();
    let revision = change(card.revision, &more).await.unwrap();
    assert_eq!(revision, card.revision + 1);
    let card = access.company(company, &chefe).await.unwrap();
    assert_eq!(card.particulars.registrations, Some(more.clone()));
    // The other version took them out, and an old screen still has them.
    let gone = "update companies set registrations = '[]'";
    it.admin.execute(gone).await.unwrap();
    let late = change(card.revision, &more).await;
    assert!(matches!(late, Err(AccessError::Changed)));
}

/// Whoever saves it in another way can't leave what no kind of company has.
#[tokio::test]
async fn the_tables_refuse_particulars_that_make_no_sense() {
    let mut it = world().await;
    let (company, chefe) = it.company("rita").await;
    it.access
        .change_particulars(company, &chefe, 1, &limited(), false)
        .await
        .unwrap();
    for change in [
        "company_kind = 'lda'",
        "company_kind = 'sole_trader'",
        "company_kind = null",
        // With only one of them.
        "company_kind = 'general_partnership', registry = null, paid_in = null, has_low_equity = null, equity = null,
            equity_told_on = null",
        "company_kind = 'other_entity', capital = null, paid_in = null, has_low_equity = null, equity = null,
            equity_told_on = null",
        "company_kind = null, capital = null, paid_in = null, has_low_equity = null, equity = null, equity_told_on = null,
            in_liquidation = false",
        "registry = ''",
        // This one has no answer about its equity (article 171(2)).
        "company_kind = 'cooperative'",
        "registry = 'Porto^'",
        "registry = E'Por\\nto'",
        "origin_registry = 'Madrid'",
        "origin_kind = 'S.L.', origin_seat = 'Madrid', origin_registry = 'Madrid', origin_number = 'M-1'",
        "capital = 0",
        "capital = null",
        "paid_in = 5000",
        "equity = 2500.01",
        "equity = null",
        "has_low_equity = false",
        "has_low_equity = null",
        "equity_told_on = null",
        "registrations = '{}'",
        "registrations = '[1]'",
        "registrations = '[{\"activity\": \"construction\", \"number\": \"\"}]'",
        "registrations = '[{\"activity\": \"construction\", \"number\": \"1\", \"more\": 1}]'",
        "registrations = '[{\"activity\": \"construction\", \"number\": \"1\\n2\"}]'",
        "registrations = registrations || registrations",
        "registrations = (select jsonb_agg(jsonb_build_object('activity', 'x', 'number', n::text))
            from generate_series(1, 51) n)",
    ] {
        let sql = format!("update companies set {change}");
        let error = it.admin.execute(AssertSqlSafe(sql)).await.unwrap_err();
        let code = error
            .as_database_error()
            .unwrap()
            .code()
            .unwrap()
            .into_owned();
        assert_eq!(code, "23514", "{change}: {error}");
    }
    // A branch has all of it, or nothing.
    let branch = "update companies set company_kind = 'foreign_branch', capital = null, paid_in = null, has_low_equity = null,
        equity = null, equity_told_on = null";
    it.admin.execute(branch).await.unwrap();
    let all = "origin_kind = 'S.L.', origin_seat = 'Madrid', origin_registry = 'Madrid', origin_number = 'M-1'";
    for missing in [
        "",
        "origin_kind",
        "origin_seat",
        "origin_registry",
        "origin_number",
    ] {
        let mut sql = format!("update companies set {all}");
        if !missing.is_empty() {
            let is_wanted = |it: &&str| !it.trim_start().starts_with(missing);
            let some: Vec<_> = all.split(',').filter(is_wanted).collect();
            sql = format!("update companies set {}, {missing} = null", some.join(","));
        }
        let changed = it.admin.execute(AssertSqlSafe(sql)).await;
        assert_eq!(changed.is_ok(), missing.is_empty(), "{missing}");
    }
    // Only an administrator changes it, and only through the function.
    let mut app = it.server.connect(APP).await;
    let direct = "update companies set registry = 'Faro'";
    let error = app.execute(direct).await.unwrap_err();
    assert!(message(error).contains("permission denied"));
}

/// Whoever changes it gets the answers of the customers.
#[tokio::test]
async fn only_an_administrator_says_where_the_customers_answer() {
    let mut it = world().await;
    let (company, chefe) = it.company("rita").await;
    let access = Arc::clone(&it.access);
    let card = access.company(company, &chefe).await.unwrap();
    assert_eq!(
        (card.revision, card.email, card.email_changed),
        (1, None, None)
    );
    let first = Some("geral@empresa.example");
    let change = |revision, email| access.change_company_email(company, &chefe, revision, email);
    assert_eq!(change(1, first).await.unwrap(), 2);
    // The first answer was lost.
    assert_eq!(change(1, first).await.unwrap(), 2);
    // An old screen doesn't put another one, and the other way around.
    let other = Some("outra@empresa.example");
    assert!(matches!(change(1, other).await, Err(AccessError::Changed)));
    let old = access.change_company(company, &chefe, 1, DETAILS).await;
    assert!(old.is_ok_and(|it| it == 2), "there was nothing to change");
    let moved = CompanyDetails {
        address: "Rua Inventada, 10",
        ..DETAILS
    };
    let old = access.change_company(company, &chefe, 1, moved).await;
    assert!(matches!(old, Err(AccessError::Changed)));
    assert_eq!(
        access
            .change_company(company, &chefe, 2, moved)
            .await
            .unwrap(),
        3
    );
    // Changing the rest leaves it there.
    let card = access.company(company, &chefe).await.unwrap();
    assert_eq!(card.email.as_deref(), first);
    let who = |card: open_fatura_servidor::CompanyCard| card.email_changed.map(|(who, _)| who);
    assert_eq!(who(card).as_deref(), Some("chefe"));

    // Another recipient, or another header.
    for wrong in [
        "",
        "geral",
        "a@x.example, b@x.example",
        "a@x.example\r\nBcc: b@x.example",
        "-a@x.example",
    ] {
        match change(3, Some(wrong)).await {
            Err(AccessError::Fields(problems)) => {
                let told = (problems[0].field, problems[0].code.code());
                assert_eq!(told, (Some("email"), "invalid_email"), "{wrong}");
            }
            other => panic!("{wrong}: {other:?}"),
        }
    }
    assert_eq!(change(3, None).await.unwrap(), 4);
    // Whoever takes it away is also someone to ask.
    let card = access.company(company, &chefe).await.unwrap();
    assert_eq!(card.email, None);
    assert_eq!(who(card).as_deref(), Some("chefe"));
    let log = "audit_log where action = 'changed the email of the company' and user_code = 'chefe'
                   and details = '{}'";
    assert_eq!(it.count(log).await, 2);
    // The address of the copy may be an old one, and only an administrator knows. Without one, there is nothing to say.
    let put_back = format!(
        "insert into restorations (company_id, number, done_by, series)
             select '{company}', coalesce(max(number), 0) + 1, 'Quem instala', '[]' from restorations"
    );
    let mut admin = it.server.connect(common::ADMIN).await;
    let is_old = async || {
        let card = access.company(company, &chefe).await.unwrap();
        card.email_is_from_a_copy
    };
    admin
        .execute(sqlx::AssertSqlSafe(put_back.clone()))
        .await
        .unwrap();
    assert!(!is_old().await);
    assert_eq!(change(4, first).await.unwrap(), 5);
    assert!(!is_old().await);
    admin.execute(sqlx::AssertSqlSafe(put_back)).await.unwrap();
    assert!(is_old().await);
    // Saying that it's right changes nothing else, and says who did it. Again, there is nothing to say.
    for _ in 0..2 {
        assert_eq!(change(5, first).await.unwrap(), 5);
        assert!(!is_old().await);
        let confirmed = "audit_log where action = 'confirmed the email of the company'
                             and user_code = 'chefe'";
        assert_eq!(it.count(confirmed).await, 1);
    }

    // Without the application in the way.
    let wrong = "update companies set email = E'a@x.example\\nBcc: b@x.example'";
    assert!(admin.execute(wrong).await.is_err());
}

/// One day these go in every document.
#[tokio::test]
async fn the_data_of_a_company_can_be_printed() {
    let mut it = world().await;
    let (company, chefe) = it.company("rita").await;
    let long = "a".repeat(211);
    let right = "a".repeat(210);
    let found = |error: AccessError| match error {
        AccessError::Fields(problems) => {
            let told = |it: FieldProblem| format!("{} {}", it.field.unwrap(), it.code.code());
            problems.into_iter().map(told).collect::<Vec<_>>()
        }
        error => panic!("{error:?}"),
    };
    let wrong = CompanyDetails {
        name: "",
        address: &long,
        city: " ",
        postal_code: "4000\u{0}",
        time_zone: "Europe/Madrid",
    };
    let expected = [
        "name required",
        "address too_long",
        "city required",
        "postal_code invalid_characters",
        "time_zone invalid",
    ];
    let refused = it.access.change_company(company, &chefe, 1, wrong).await;
    assert_eq!(found(refused.unwrap_err()), expected);
    let refused = create_company(&mut it.owner, "599999993", wrong, "chefe", "Chefe").await;
    assert_eq!(found(refused.unwrap_err()), expected);
    let refused = create_company(&mut it.owner, "599999993", DETAILS, "", " ").await;
    let expected = ["user_code required", "name required"];
    assert_eq!(found(refused.unwrap_err()), expected);
    let unseen = CompanyDetails {
        name: "公司",
        ..DETAILS
    };
    let refused = it.access.change_company(company, &chefe, 1, unseen).await;
    assert_eq!(found(refused.unwrap_err()), ["name cannot_print"]);
    // The header of a SAF-T file has no room for more.
    let too_long = CompanyDetails {
        postal_code: "4000-0011",
        ..DETAILS
    };
    let refused = it.access.change_company(company, &chefe, 1, too_long).await;
    assert_eq!(found(refused.unwrap_err()), ["postal_code too_long"]);
    let longest = CompanyDetails {
        address: &right,
        postal_code: "4000-001",
        time_zone: "Atlantic/Azores",
        ..DETAILS
    };
    let changed = it.access.change_company(company, &chefe, 1, longest).await;
    assert_eq!(changed.unwrap(), 2);
}

#[tokio::test]
async fn a_company_always_has_an_administrator() {
    let mut it = world().await;
    let (company, chefe) = it.company("rita").await;
    let access = Arc::clone(&it.access);
    let rita = it.user("rita").await;
    let last = |result| assert!(matches!(result, Err(AccessError::LastAdministrator)));
    last(access.remove_member(company, &chefe, rita, 1).await);
    last(
        access
            .change_member(company, &chefe, rita, 1, "Rita", Role::Member)
            .await
            .map(drop),
    );
    let second = Invitation {
        role: Role::Admin,
        ..BIA
    };
    let again = Invitation {
        user_code: "bia2",
        ..second
    };
    let (bia, session) = it.person(company, &chefe, "bia", second).await;
    // Someone who can't sign in isn't enough.
    it.change(&format!(
        "with u as (insert into users values ('{0}'))
         insert into memberships values ('{company}', '{0}', 'antigo', 'Antigo', 'admin')",
        Uuid::now_v7()
    ))
    .await;

    access.remove_member(company, &chefe, bia, 1).await.unwrap();
    last(access.remove_member(company, &chefe, rita, 1).await);
    let back = access.invite(company, &chefe, again).await.unwrap().code;
    access.accept(&session, &back).await.unwrap();

    // Each one removes the other at the same time.
    let mut busy = it.server.connect(ADMIN).await;
    busy.execute("begin; select from companies for update")
        .await
        .unwrap();
    let remove = |session: &Session, user: Uuid, revision: i64| {
        let (access, session) = (Arc::clone(&it.access), session.clone());
        tokio::spawn(async move {
            access
                .remove_member(company, &session, user, revision)
                .await
        })
    };
    // One of them left and came back before.
    let results = [remove(&chefe, bia, 3), remove(&session, rita, 1)];
    it.someone_waits().await;
    sleep(Duration::from_millis(200)).await;
    busy.execute("rollback").await.unwrap();
    let mut removed = 0;
    for result in results {
        match result.await.unwrap() {
            Ok(()) => removed += 1,
            Err(error) => assert!(matches!(error, AccessError::NotInCompany), "{error:?}"),
        }
    }
    assert_eq!(removed, 1);
    let left = format!(
        "memberships where company_id = '{company}' and removed_at is null and code <> 'antigo'"
    );
    assert_eq!(it.count(&left).await, 1);
}

/// While the access of one is being recovered, the company only has the other.
#[tokio::test]
async fn an_administrator_without_a_password_does_not_count() {
    let mut it = world().await;
    let (company, chefe) = it.company("rita").await;
    let access = Arc::clone(&it.access);
    let rita = it.user("rita").await;
    let admin = Invitation {
        role: Role::Admin,
        ..BIA
    };
    it.person(company, &chefe, "bia", admin).await;
    let code = reset_access(&mut it.owner, "bia").await.unwrap();

    let change = || access.change_member(company, &chefe, rita, 1, "Rita", Role::Member);
    for result in [
        change().await.map(drop),
        access.remove_member(company, &chefe, rita, 1).await,
    ] {
        assert!(
            matches!(result, Err(AccessError::LastAdministrator)),
            "{result:?}"
        );
    }
    access.recover(&code, *OTHER_PASSWORD).await.unwrap();
    change().await.unwrap();
}

#[tokio::test]
async fn an_administrator_who_leaves_takes_the_invitations_away() {
    let mut it = world().await;
    let (company, chefe) = it.company("rita").await;
    let second = Invitation {
        role: Role::Admin,
        ..BIA
    };
    let (bia, session) = it.person(company, &chefe, "bia", second).await;
    let access = Arc::clone(&it.access);
    let person = |user_code: &'static str| Invitation { user_code, ..BIA };
    let from_rita = access
        .invite(company, &chefe, person("carla"))
        .await
        .unwrap()
        .code;
    let from_bia = access
        .invite(company, &session, person("duarte"))
        .await
        .unwrap()
        .code;
    access
        .change_member(company, &chefe, bia, 1, "Bia", Role::Member)
        .await
        .unwrap();
    assert!(access.about(&from_bia).await.is_err());
    access
        .change_member(company, &chefe, bia, 2, "Bia", Role::Admin)
        .await
        .unwrap();
    let from_bia = access
        .invite(company, &session, person("duarte"))
        .await
        .unwrap()
        .code;
    access.remove_member(company, &chefe, bia, 3).await.unwrap();
    assert!(access.about(&from_bia).await.is_err());
    assert!(access.about(&from_rita).await.is_ok());
    // It works at once, with the session still open.
    assert!(it.is_signed_in(&session).await);
    let result = access.invite(company, &session, person("elsa")).await;
    assert!(matches!(result, Err(AccessError::NotInCompany)));
}

/// Despacho n.º 8632/2014, 3.1.1: "sempre que houver necessidade".
#[tokio::test]
async fn a_new_password_can_be_required() {
    let mut it = world().await;
    let (company, chefe) = it.company("rita").await;
    let (second, other_chefe) = it.another_company("nuno").await;
    let admin = Invitation {
        role: Role::Admin,
        ..BIA
    };
    let (bia, session) = it.person(company, &chefe, "bia", admin).await;
    let access = Arc::clone(&it.access);
    access
        .require_new_password(company, &chefe, bia)
        .await
        .unwrap();
    assert!(!it.is_signed_in(&session).await);
    let session = it.sign_in("bia", *PASSWORD).await.unwrap();
    assert!(access.session(&session).await.unwrap().must_change_password);
    assert!(access.companies(&session).await.unwrap().is_empty());
    let result = access.invite(company, &session, BIA).await;
    assert!(matches!(result, Err(AccessError::MustChangePassword)));
    let invitation = access.invite(second, &other_chefe, BIA).await.unwrap().code;
    let result = access.accept(&session, &invitation).await;
    assert!(matches!(result, Err(AccessError::MustChangePassword)));
    let changed = access
        .change_password(&session, *PASSWORD, *OTHER_PASSWORD)
        .await
        .unwrap();
    assert!(!access.session(&changed).await.unwrap().must_change_password);
    assert_eq!(access.companies(&changed).await.unwrap().len(), 1);
}

#[tokio::test]
async fn a_company_can_get_another_first_administrator() {
    let mut it = world().await;
    let created = create_company(&mut it.owner, "599999993", DETAILS, "chefe", "Chefe").await;
    let (company, lost) = created.unwrap();
    let code = invite_administrator(&mut it.owner, company, "chefe", "Chefe").await;
    assert!(it.access.about(&lost).await.is_err());
    it.access
        .join(&code.unwrap(), "rita", *PASSWORD)
        .await
        .unwrap();
    let nowhere = invite_administrator(&mut it.owner, Uuid::now_v7(), "chefe", "Chefe").await;
    assert!(matches!(nowhere, Err(AccessError::UnknownCompany)));
    let zone = CompanyDetails {
        time_zone: "Europe/Madrid",
        ..DETAILS
    };
    let wrong = create_company(&mut it.owner, "599999993", zone, "chefe", "Chefe").await;
    let error = wrong.unwrap_err().to_string();
    assert!(
        error.starts_with("há campos por corrigir: fuso horário"),
        "{error}"
    );
    let wrong = create_company(&mut it.owner, "099999993", DETAILS, "chefe", "Chefe").await;
    assert!(matches!(wrong, Err(AccessError::InvalidNif)));
    assert_eq!(it.count("companies").await, 1);
}

/// Whoever runs the installation needs the name of the person to reset the access, and the company to
/// invite another administrator.
#[tokio::test]
async fn whoever_runs_the_installation_finds_companies_and_people() {
    let mut it = world().await;
    let (company, chefe) = it.company("rita").await;
    let (bia, _) = it.person(company, &chefe, "bia", BIA).await;
    it.access
        .remove_member(company, &chefe, bia, 1)
        .await
        .unwrap();
    it.server.let_companies_share().await;
    let created = create_company(&mut it.owner, "599999993", DETAILS, "chefe", "Chefe").await;
    let (empty, _) = created.unwrap();
    // Without a person, and with one from before there were names to sign in with.
    let list = async |it: &mut World| {
        let companies = list_companies(&mut it.owner).await.unwrap();
        assert_eq!(companies[0].nif, "599999993");
        let companies = companies.into_iter().map(|it| {
            let people = it.people.into_iter().map(|it| {
                let login = it.login.unwrap_or_default();
                (login, it.user_code, it.role, it.has_left)
            });
            (it.company, people.collect::<Vec<_>>())
        });
        companies.collect::<Vec<_>>()
    };
    let person = |login: &str, code: &str, role, has_left| {
        (login.to_string(), code.to_string(), role, has_left)
    };
    let people = vec![
        person("bia", "bia", Role::Member, true),
        person("rita", "chefe", Role::Admin, false),
    ];
    let found = list(&mut it).await;
    assert_eq!(found, [(company, people.clone()), (empty, vec![])]);
    let old = Uuid::now_v7();
    it.change(&format!(
        "with u as (insert into users values ('{old}'))
         insert into memberships values ('{empty}', '{old}', 'antigo', 'Antigo', 'member')"
    ))
    .await;
    let old = vec![person("", "antigo", Role::Member, false)];
    assert_eq!(list(&mut it).await, [(company, people), (empty, old)]);
}

/// Someone can sign out, or change the password, while another request of theirs waits for a row.
#[tokio::test]
async fn whoever_signs_out_while_waiting_changes_nothing() {
    let mut it = world().await;
    let (company, chefe) = it.company("rita").await;
    let (second, other_chefe) = it.another_company("nuno").await;
    let (bia, _) = it.person(company, &chefe, "bia", BIA).await;
    let access = Arc::clone(&it.access);
    let carla = Invitation {
        user_code: "carla",
        ..BIA
    };
    access.invite(company, &chefe, carla).await.unwrap();
    let invitation = access.invite(second, &other_chefe, BIA).await.unwrap().code;
    let person = "select from sign_ins where login = 'bia' for update";
    let member = "select from memberships where code = 'bia' for update";
    let own = "select from sign_ins where login = 'rita' for update";
    let codes = "select from access_codes where used_at is null for update";
    for (operation, lock) in [
        ("offer", person),
        ("require", person),
        ("remove", member),
        ("change", member),
        ("invite", codes),
        ("accept", own),
        ("accept", codes),
        ("password", own),
    ] {
        let session = it.sign_in("rita", *PASSWORD).await.unwrap();
        let mut busy = it.server.connect(ADMIN).await;
        busy.execute(AssertSqlSafe(format!("begin; {lock}")))
            .await
            .unwrap();
        let waiting = tokio::spawn({
            let (access, session) = (Arc::clone(&access), session.clone());
            let invitation = invitation.clone();
            async move {
                match operation {
                    "offer" => access
                        .offer_recovery(company, &session, bia)
                        .await
                        .map(drop),
                    "require" => access.require_new_password(company, &session, bia).await,
                    "remove" => access.remove_member(company, &session, bia, 1).await,
                    "change" => {
                        let role = Role::Member;
                        access
                            .change_member(company, &session, bia, 1, "Outra", role)
                            .await
                            .map(drop)
                    }
                    "invite" => access.invite(company, &session, carla).await.map(drop),
                    "accept" => access.accept(&session, &invitation).await.map(drop),
                    _ => access
                        .change_password(&session, *PASSWORD, *OTHER_PASSWORD)
                        .await
                        .map(drop),
                }
            }
        });
        it.someone_waits().await;
        access.sign_out(&session).await.unwrap();
        busy.execute("rollback").await.unwrap();
        let result = waiting.await.unwrap();
        assert!(
            matches!(result, Err(AccessError::SignedOut)),
            "{operation}: {result:?}"
        );
    }
    assert!(access.about(&invitation).await.is_ok());
    let member = "memberships where code = 'bia' and name = 'Bia' and removed_at is null";
    assert_eq!(it.count(member).await, 1);
    assert_eq!(it.count("access_codes where used_at is null").await, 2);
    it.sign_in("rita", *PASSWORD).await.unwrap();
}

/// Everyone locks the person first, and then the place in the company. If not, two of them could wait for
/// each other.
#[tokio::test]
async fn nobody_waits_for_each_other() {
    let mut it = world().await;
    let (company, chefe) = it.company("rita").await;
    let (bia, _) = it.person(company, &chefe, "bia", BIA).await;
    let access = Arc::clone(&it.access);
    let again = Invitation {
        user_code: "bia2",
        ..BIA
    };
    let invitation = access.invite(company, &chefe, again).await.unwrap().code;
    for operation in ["offer", "require", "remove"] {
        let session = it.sign_in("bia", *PASSWORD).await.unwrap();
        let mut busy = it.server.connect(ADMIN).await;
        busy.execute("begin; select from sign_ins where login = 'bia' for update")
            .await
            .unwrap();
        let accept = tokio::spawn({
            let (access, session) = (Arc::clone(&access), session.clone());
            let invitation = invitation.clone();
            async move { access.accept(&session, &invitation).await }
        });
        it.wait_for(1).await;
        let other = tokio::spawn({
            let (access, chefe) = (Arc::clone(&access), chefe.clone());
            async move {
                match operation {
                    "offer" => access.offer_recovery(company, &chefe, bia).await.map(drop),
                    "require" => access.require_new_password(company, &chefe, bia).await,
                    _ => access.remove_member(company, &chefe, bia, 1).await,
                }
            }
        });
        it.wait_for(2).await;
        busy.execute("rollback").await.unwrap();
        let accept = accept.await.unwrap();
        assert!(
            matches!(accept, Err(AccessError::AlreadyMember)),
            "{operation}: {accept:?}"
        );
        other.await.unwrap().unwrap();
        it.change("update sign_ins set must_change = false").await;
    }
}

/// The session is read again after waiting for whoever is changing the password.
#[tokio::test]
async fn nobody_joins_a_company_while_the_password_changes() {
    let mut it = world().await;
    let (first, chefe) = it.company("rita").await;
    let (second, other_chefe) = it.another_company("nuno").await;
    let access = Arc::clone(&it.access);
    for (user_code, recovers) in [("bia", true), ("duarte", false)] {
        let person = Invitation { user_code, ..BIA };
        let (user, session) = it.person(first, &chefe, user_code, person).await;
        let invitation = access
            .invite(second, &other_chefe, person)
            .await
            .unwrap()
            .code;
        let mut app = it.server.connect(APP).await;
        let change = if recovers {
            let code = access
                .offer_recovery(first, &chefe, user)
                .await
                .unwrap()
                .code;
            format!(
                "begin; select recover_access('\\x{}', substring(sha256('') for 16), 19456, 2, 1,
                     sha256(''))",
                hash_of(&code.expose())
            )
        } else {
            format!(
                "begin; set local open_fatura.company_id = '{first}';
                 set local open_fatura.session = '{}'; select require_new_password('{user}')",
                hash_of(&chefe.expose())
            )
        };
        app.execute(AssertSqlSafe(change)).await.unwrap();
        let accept = tokio::spawn({
            let (access, invitation) = (Arc::clone(&access), invitation.clone());
            async move { access.accept(&session, &invitation).await }
        });
        it.someone_waits().await;
        app.execute("commit").await.unwrap();
        let accept = accept.await.unwrap();
        assert!(
            matches!(accept, Err(AccessError::SignedOut)),
            "{user_code}: {accept:?}"
        );
        let joined = format!("memberships where company_id = '{second}' and user_id = '{user}'");
        assert_eq!(it.count(&joined).await, 0);
        assert!(access.about(&invitation).await.is_ok());
    }
}

/// Changing one's own password always takes the old one.
#[tokio::test]
async fn nobody_makes_a_recovery_code_for_themselves() {
    let mut it = world().await;
    let (company, chefe) = it.company("rita").await;
    let rita = it.user("rita").await;
    let result = it.access.offer_recovery(company, &chefe, rita).await;
    assert!(matches!(result, Err(AccessError::CodeForOneself)));
    // This one is fine, because it still asks for the old one.
    it.access
        .require_new_password(company, &chefe, rita)
        .await
        .unwrap();
    let chefe = it.sign_in("rita", *PASSWORD).await.unwrap();
    let changed = it
        .access
        .change_password(&chefe, made_up("wrong"), *OTHER_PASSWORD);
    assert!(matches!(changed.await, Err(AccessError::WrongPassword)));
}

#[tokio::test]
async fn someone_from_before_needs_an_invitation() {
    let mut it = world().await;
    let (company, chefe) = it.company("rita").await;
    let old = Uuid::now_v7();
    it.change(&format!(
        "with u as (insert into users values ('{old}'))
         insert into memberships values ('{company}', '{old}', 'antigo', 'Antigo', 'member')"
    ))
    .await;
    let result = it.access.offer_recovery(company, &chefe, old).await;
    assert!(matches!(result, Err(AccessError::NeedsInvitation)));
    let result = it.access.require_new_password(company, &chefe, old).await;
    assert!(matches!(result, Err(AccessError::NeedsInvitation)));
}

/// Otherwise an invitation would tell who signs in.
#[tokio::test]
async fn an_invitation_only_tries_a_few_names() {
    let mut it = world().await;
    let (company, chefe) = it.company("rita").await;
    let access = Arc::clone(&it.access);
    let code = access.invite(company, &chefe, BIA).await.unwrap().code;
    for _ in 0..4 {
        let result = access.join(&code, "rita", *PASSWORD).await;
        assert!(matches!(result, Err(AccessError::LoginTaken)));
    }
    // Four are fine.
    access.join(&code, "bia", *PASSWORD).await.unwrap();
    let carla = Invitation {
        user_code: "carla",
        ..BIA
    };
    let code = access.invite(company, &chefe, carla).await.unwrap().code;
    for _ in 0..5 {
        let result = access.join(&code, "rita", *PASSWORD).await;
        assert!(matches!(result, Err(AccessError::LoginTaken)));
    }
    let result = access.join(&code, "carla", *PASSWORD).await;
    assert!(matches!(result, Err(AccessError::InvalidCode)));
}

/// Whatever the number of invitations: an administrator can make as many as they want.
#[tokio::test]
async fn a_company_only_tries_some_names_in_a_day() {
    let mut it = world().await;
    let (company, chefe) = it.company("rita").await;
    let (second, other_chefe) = it.another_company("nuno").await;
    let access = Arc::clone(&it.access);
    let mut taken = 0;
    let mut last = access.invite(company, &chefe, BIA).await.unwrap().code;
    loop {
        match access.join(&last, "rita", *PASSWORD).await {
            Err(AccessError::LoginTaken) => taken += 1,
            Err(AccessError::InvalidCode) => {
                last = access.invite(company, &chefe, BIA).await.unwrap().code;
            }
            Err(error) => {
                assert!(
                    matches!(
                        error,
                        AccessError::TooManyNames {
                            seconds: 86_000..=86_400
                        }
                    ),
                    "{error}"
                );
                break;
            }
            Ok(_) => panic!("the name exists"),
        }
        assert!(taken < 50);
    }
    assert_eq!(taken, 20);
    // It says the same for a name that doesn't exist, and the invitation isn't used.
    let error = access.join(&last, "bia", *PASSWORD).await.unwrap_err();
    assert!(error.to_string().ends_with("aguarde 24 horas"), "{error}");
    // Another company goes on.
    let code = access.invite(second, &other_chefe, BIA).await.unwrap().code;
    access.join(&code, "carla", *PASSWORD).await.unwrap();
    it.change("update taken_names set since = since - interval '25 hours'")
        .await;
    access.join(&last, "bia", *PASSWORD).await.unwrap();
}

/// Someone else may have made them, with the old password.
#[tokio::test]
async fn a_new_password_ends_the_invitations_of_that_person() {
    let mut it = world().await;
    let (company, chefe) = it.company("rita").await;
    let access = Arc::clone(&it.access);
    let admin = Invitation {
        role: Role::Admin,
        ..BIA
    };
    let (bia, session) = it.person(company, &chefe, "bia", admin).await;
    let person = |user_code: &'static str| Invitation { user_code, ..BIA };
    let kept = access
        .invite(company, &chefe, person("carla"))
        .await
        .unwrap()
        .code;
    let mut ended = access
        .invite(company, &session, person("duarte"))
        .await
        .unwrap()
        .code;
    let session = access
        .change_password(&session, *PASSWORD, *OTHER_PASSWORD)
        .await
        .unwrap();
    assert!(access.about(&ended).await.is_err());
    ended = access
        .invite(company, &session, person("duarte"))
        .await
        .unwrap()
        .code;
    let code = access
        .offer_recovery(company, &chefe, bia)
        .await
        .unwrap()
        .code;
    access.recover(&code, *PASSWORD).await.unwrap();
    assert!(access.about(&ended).await.is_err());
    assert!(access.about(&kept).await.is_ok());
}

/// Each command does one whole thing, and none of them undoes what another one did before.
#[tokio::test]
async fn each_command_does_the_same_in_any_order() {
    let mut it = world().await;
    let (company, chefe) = it.company("rita").await;
    let access = Arc::clone(&it.access);
    let admin = Invitation {
        role: Role::Admin,
        ..BIA
    };
    let (bia, _) = it.person(company, &chefe, "bia", admin).await;
    let carla = Invitation {
        user_code: "carla",
        ..BIA
    };
    let duarte = Invitation {
        user_code: "duarte",
        ..BIA
    };
    let kept = access.invite(company, &chefe, duarte).await.unwrap().code;
    for operations in [
        ["offer", "expire"],
        ["expire", "offer"],
        ["offer", "require"],
        ["require", "offer"],
        ["offer", "reset"],
        ["reset", "offer"],
        ["reset", "expire"],
        ["reset", "require"],
        ["offer", "offer"],
        ["reset", "reset"],
    ] {
        let session = it.sign_in("bia", *PASSWORD).await.unwrap();
        let invitation = access.invite(company, &session, carla).await.unwrap().code;
        let mut codes = Vec::new();
        for operation in operations {
            match operation {
                "offer" => {
                    codes.push(
                        access
                            .offer_recovery(company, &chefe, bia)
                            .await
                            .unwrap()
                            .code,
                    );
                }
                "reset" => codes.push(reset_access(&mut it.owner, "bia").await.unwrap()),
                "expire" => expire_password(&mut it.owner, "bia").await.unwrap(),
                _ => access
                    .require_new_password(company, &chefe, bia)
                    .await
                    .unwrap(),
            }
        }
        let only_offers = operations == ["offer", "offer"];
        let what = format!("{operations:?}");
        assert_eq!(it.is_signed_in(&session).await, only_offers, "{what}");
        assert_eq!(
            access.about(&invitation).await.is_ok(),
            only_offers,
            "{what}"
        );
        // The old one opens nothing after a reset, and only the change after the other two.
        match it.sign_in("bia", *PASSWORD).await {
            Ok(session) => {
                assert!(!operations.contains(&"reset"), "{what}");
                let signed_in = access.session(&session).await.unwrap();
                assert_eq!(signed_in.must_change_password, !only_offers, "{what}");
            }
            Err(AccessError::WrongCredentials) => {
                assert!(operations.contains(&"reset"), "{what}");
            }
            Err(error) => panic!("{what}: {error}"),
        }
        // A reset ends the codes from before, and so does another one of the same kind.
        if codes.len() == 2 {
            let first_works = operations == ["reset", "offer"];
            let first = access.about(&codes[0]).await;
            assert_eq!(first.is_ok(), first_works, "{what}");
        }
        let code = codes.last().unwrap();
        access.recover(code, *OTHER_PASSWORD).await.unwrap();
        let session = it.sign_in("bia", *OTHER_PASSWORD).await.unwrap();
        let signed_in = access.session(&session).await.unwrap();
        assert!(!signed_in.must_change_password, "{what}");
        for code in &codes {
            assert!(access.about(code).await.is_err(), "{what}");
        }
        access
            .change_password(&session, *OTHER_PASSWORD, *PASSWORD)
            .await
            .unwrap();
    }
    assert!(access.about(&kept).await.is_ok());
}

/// To whoever tries it, a password that was taken away is one that was never right.
#[tokio::test]
async fn a_password_that_was_taken_away_looks_wrong() {
    let mut it = world().await;
    it.company("rita").await;
    // The same work, because it's done with the same salt and the same cost.
    let parameters = "select sign_in_parameters(sha256('rita'))::text";
    let before: String = it.row(parameters).await.get(0);
    reset_access(&mut it.owner, "rita").await.unwrap();
    assert_eq!(before, it.row(parameters).await.get::<String, _>(0));
    for password in [
        *PASSWORD,
        *OTHER_PASSWORD,
        *PASSWORD,
        *OTHER_PASSWORD,
        *PASSWORD,
    ] {
        let result = it.sign_in("rita", password).await;
        assert!(matches!(result, Err(AccessError::WrongCredentials)));
    }
    // And they count the same.
    let result = it.sign_in("rita", *PASSWORD).await;
    assert!(matches!(result, Err(AccessError::TooManyAttempts { .. })));
}

/// Someone makes a code at the moment in which their own access ends.
#[tokio::test]
async fn no_code_outlives_the_access_of_who_is_making_it() {
    let mut it = world().await;
    let (company, chefe) = it.company("rita").await;
    let access = Arc::clone(&it.access);
    let admin = Invitation {
        role: Role::Admin,
        ..BIA
    };
    let carla = Invitation {
        user_code: "carla",
        ..BIA
    };
    let (bia, _) = it.person(company, &chefe, "bia", admin).await;
    let (carla, _) = it.person(company, &chefe, "carla", carla).await;
    for making in ["invite", "offer"] {
        for ending in ["expire", "reset", "recover", "change"] {
            let what = format!("{making} while {ending}");
            let session = it.sign_in("bia", *PASSWORD).await.unwrap();
            let recovery = access
                .offer_recovery(company, &chefe, bia)
                .await
                .unwrap()
                .code;
            let code = new_code();
            let hash = hash_of(&code.expose());
            let make = if making == "invite" {
                format!("invite('\\x{hash}', 'duarte', 'Duarte', 'admin')")
            } else {
                format!("offer_recovery('{carla}', '\\x{hash}')")
            };
            let mut app = it.server.connect(APP).await;
            let begin = format!(
                "begin; set local open_fatura.company_id = '{company}';
                 set local open_fatura.session = '{}'; select {make}",
                hash_of(&session.expose())
            );
            app.execute(AssertSqlSafe(begin)).await.unwrap();
            let end = tokio::spawn({
                let (access, session) = (Arc::clone(&access), session.clone());
                let mut owner = it.server.connect(OWNER).await;
                async move {
                    match ending {
                        "expire" => expire_password(&mut owner, "bia").await,
                        "reset" => reset_access(&mut owner, "bia").await.map(drop),
                        "recover" => access.recover(&recovery, *PASSWORD).await.map(drop),
                        _ => access
                            .change_password(&session, *PASSWORD, *OTHER_PASSWORD)
                            .await
                            .map(drop),
                    }
                }
            });
            let waiting = "pg_stat_activity where wait_event_type = 'Lock'";
            while !end.is_finished() && it.count(waiting).await == 0 {
                sleep(Duration::from_millis(10)).await;
            }
            app.execute("commit").await.unwrap();
            end.await.unwrap().unwrap();
            assert!(access.about(&code).await.is_err(), "{what}");
            // As it was, for the next one.
            let code = reset_access(&mut it.owner, "bia").await.unwrap();
            access.recover(&code, *PASSWORD).await.unwrap();
        }
    }
}

/// And the other way around: whoever waited to make a code asks again who is there.
#[tokio::test]
async fn nobody_makes_a_code_after_waiting_for_their_own_end() {
    let mut it = world().await;
    let (company, chefe) = it.company("rita").await;
    let access = Arc::clone(&it.access);
    let (bia, _) = it.person(company, &chefe, "bia", BIA).await;
    let carla = Invitation {
        user_code: "carla",
        ..BIA
    };
    for making in ["invite", "offer"] {
        let session = it.sign_in("rita", *PASSWORD).await.unwrap();
        let mut owner = it.server.connect(OWNER).await;
        owner
            .execute("begin; select expire_password('rita')")
            .await
            .unwrap();
        let make = tokio::spawn({
            let (access, session) = (Arc::clone(&access), session.clone());
            async move {
                if making == "invite" {
                    access.invite(company, &session, carla).await
                } else {
                    access.offer_recovery(company, &session, bia).await
                }
            }
        });
        let waiting = "pg_stat_activity where wait_event_type = 'Lock'";
        while !make.is_finished() && it.count(waiting).await == 0 {
            sleep(Duration::from_millis(10)).await;
        }
        owner.execute("commit").await.unwrap();
        let result = make.await.unwrap();
        assert!(
            matches!(result, Err(AccessError::SignedOut)),
            "{making}: {result:?}"
        );
        it.change("update sign_ins set must_change = false").await;
    }
}

#[tokio::test]
async fn whoever_leaves_has_no_code_left() {
    let mut it = world().await;
    let (company, chefe) = it.company("rita").await;
    let (bia, _) = it.person(company, &chefe, "bia", BIA).await;
    let code = it
        .access
        .offer_recovery(company, &chefe, bia)
        .await
        .unwrap()
        .code;
    it.access
        .remove_member(company, &chefe, bia, 1)
        .await
        .unwrap();
    assert!(it.access.about(&code).await.is_err());
    // The one from whoever runs the installation isn't of the company.
    let code = reset_access(&mut it.owner, "bia").await.unwrap();
    assert!(it.access.about(&code).await.is_ok());
}

/// The problem with the session comes first, or the person would ask for another code.
#[tokio::test]
async fn whoever_is_signed_out_is_told_so() {
    let mut it = world().await;
    let (_, chefe) = it.company("rita").await;
    it.access.sign_out(&chefe).await.unwrap();
    let result = it.access.accept(&chefe, &new_code()).await;
    assert!(matches!(result, Err(AccessError::SignedOut)), "{result:?}");
}

#[tokio::test]
async fn the_name_and_the_password_are_not_the_same() {
    let mut it = world().await;
    let (company, chefe) = it.company("rita").await;
    let access = Arc::clone(&it.access);
    let same = made_up("same as the name");
    let code = access.invite(company, &chefe, BIA).await.unwrap().code;
    let error = access.join(&code, "O-mesmo.que-o-nome ", same).await;
    let expected = "a palavra-passe não pode ser igual ao nome";
    let starts = |error: AccessError| error.to_string().starts_with(expected);
    assert!(starts(error.unwrap_err()));
    access.join(&code, same, *PASSWORD).await.unwrap();
    let session = it.sign_in(same, *PASSWORD).await.unwrap();
    let error = access.change_password(&session, *PASSWORD, same).await;
    assert!(starts(error.unwrap_err()));
    let code = reset_access(&mut it.owner, same).await.unwrap();
    assert!(starts(access.recover(&code, same).await.unwrap_err()));
}

/// The log says who changed the access of whom, so the application only writes what it has to.
#[tokio::test]
async fn the_application_only_logs_what_it_does() {
    let mut it = world().await;
    let company = Company::new(&it.server, 0).await;
    it.admin
        .execute(
            "create role other login; grant select on all tables in schema public to other;
             grant insert on audit_log to other",
        )
        .await
        .unwrap();
    let log = |action: &str| {
        format!(
            "insert into audit_log (company_id, user_code, action)
                 values ('{}', 'ana', '{action}')",
            company.id
        )
    };
    for role in [APP, "other"] {
        let mut connection = it.server.connect(role).await;
        for action in [
            "removed a person",
            "Removed a person",
            "removed a person ",
            "issued a document",
            "something new",
        ] {
            let error = company
                .run(&mut connection, &log(action))
                .await
                .unwrap_err();
            let error = message(error);
            assert!(error.contains("row-level security"), "{action}: {error}");
        }
    }
    let mut app = it.server.connect(APP).await;
    // And only in the name of whoever is signed in, who is `ana`.
    for wrong in ["'chefe'", "'nobody'", "null"] {
        let log = log("exported SAF-T").replace("'ana'", wrong);
        let error = company.run(&mut app, &log).await.unwrap_err();
        assert!(message(error).contains("row-level security"), "{wrong}");
    }
    for action in [
        "confirmed a date in the future",
        "confirmed a clock that is behind",
        "confirmed that the price had no VAT",
        "confirmed an unusual VAT rate",
        "confirmed a repeated receipt",
        "exported SAF-T",
        "printed the original",
        "printed the original receipt",
    ] {
        company.run(&mut app, &log(action)).await.unwrap();
    }
}

/// The tables themselves, and the functions that others use, whatever the application asks.
#[tokio::test]
async fn only_these_functions_see_how_people_sign_in() {
    let mut it = world().await;
    let (company, chefe) = it.company("rita").await;
    it.person(company, &chefe, "bia", BIA).await;
    let tables = "select array_agg(relname::text order by relname) from pg_class
        where relkind = 'r' and pg_get_userbyid(relowner) = 'open_fatura_owner'
            and oid in (select polrelid from pg_policy where polname = 'only_access')";
    let tables: Vec<String> = it.row(tables).await.get(0);
    assert_eq!(tables.len(), 6);
    for role in [APP, CHECKS] {
        let mut connection = it.server.connect(role).await;
        for table in &tables {
            for sql in ["select from", "delete from"] {
                let sql = format!("{sql} {table}");
                let error = connection.execute(AssertSqlSafe(sql)).await.unwrap_err();
                assert_eq!(
                    message(error),
                    format!("permission denied for table {table}")
                );
            }
        }
    }
    // Not even the owner of the tables, by mistake.
    for table in tables.iter().map(String::as_str).chain(["memberships"]) {
        let sql = AssertSqlSafe(format!("select from {table}"));
        let seen = it.owner.fetch_all(sql).await.unwrap();
        assert_eq!(seen.len(), 0, "{table}");
    }

    // Who can call each one. Whoever adds one has to say it here.
    let granted = "select string_agg(proname, ' ' order by proname) from pg_proc
        where proowner = 'open_fatura_access'::regrole
            and has_function_privilege($1, oid, 'execute')";
    for (role, expected) in [
        (
            APP,
            "about_code about_session accept_invite change_company change_company_email change_member \
             change_particulars change_password code_deadline company_people current_session end_session \
             erase_sent_address forget_old_access invite is_name_taken join_company \
             mark_email_mistake my_companies offer_recovery recover_access remove_member require_new_password sign_in \
             sign_in_parameters take_back_email_mistake use_session withdraw_invitation",
        ),
        (
            OWNER,
            "create_company current_session current_session_id expire_password has_first_rows \
             installation_people invite_administrator reset_access start_access_again",
        ),
        (
            CHECKS,
            "companies_to_check company_here rows_of_other_companies",
        ),
    ] {
        let functions: String = sqlx::query_scalar(granted)
            .bind(role)
            .fetch_one(&mut it.admin)
            .await
            .unwrap();
        assert_eq!(functions, expected, "{role}");
    }
    it.admin.execute("create role other login").await.unwrap();
    let functions: Option<String> = sqlx::query_scalar(granted)
        .bind("other")
        .fetch_one(&mut it.admin)
        .await
        .unwrap();
    assert_eq!(functions, None);

    let mut checks = it.server.connect(CHECKS).await;
    let companies: Uuid = checks
        .fetch_one("select companies_to_check()")
        .await
        .unwrap()
        .get(0);
    assert_eq!(companies, company);
}

/// Postgres can write each query in its log, and the parameters with it.
#[tokio::test]
async fn no_secret_gets_to_the_log_of_the_database() {
    secrets_stay_out_of_the_log(true).await;
}

/// Without a superuser to run `setup.sql`, the parameters of the application are there too.
#[tokio::test]
async fn no_secret_gets_to_a_log_with_the_parameters() {
    secrets_stay_out_of_the_log(false).await;
}

async fn secrets_stay_out_of_the_log(without_parameters: bool) {
    let mut it = world().await;
    if !without_parameters {
        it.admin
            .execute("alter role open_fatura_app reset all")
            .await
            .unwrap();
    }
    it.admin
        .execute("alter system set log_min_duration_statement = 0")
        .await
        .unwrap();
    it.admin.execute("select pg_reload_conf()").await.unwrap();
    // Only new connections are sure to have it.
    let pool = it.server.pool(APP).await;
    it.access = Arc::new(Access::new(pool, SessionLimits::default()).await.unwrap());
    it.owner = it.server.connect(OWNER).await;
    let (company, chefe) = it.company("rita").await;
    let access = Arc::clone(&it.access);
    // People sometimes write the password in the place of the name.
    let without_spaces = made_up("without spaces");
    for wrong in [*PASSWORD, without_spaces] {
        access.sign_in(wrong, &PASSWORD[..0]).await.unwrap_err();
    }
    let invitation = access.invite(company, &chefe, BIA).await.unwrap().code;
    access
        .join(&invitation, *PASSWORD, *OTHER_PASSWORD)
        .await
        .unwrap_err();
    access.about(&invitation).await.unwrap();
    // This password could be a name, so it gets to the database when joining.
    let could_be = made_up("could be a name");
    access.sign_in(could_be, &PASSWORD[..0]).await.unwrap_err();
    if without_parameters {
        let other = Invitation {
            user_code: "outra",
            ..BIA
        };
        let code = access.invite(company, &chefe, other).await.unwrap().code;
        access.join(&code, could_be, *PASSWORD).await.unwrap();
    }
    access.join(&invitation, "bia", *PASSWORD).await.unwrap();
    let bia = it.user("bia").await;
    let recovery = access
        .offer_recovery(company, &chefe, bia)
        .await
        .unwrap()
        .code;
    access.recover(&recovery, *OTHER_PASSWORD).await.unwrap();
    let session = access.sign_in("bia", *OTHER_PASSWORD).await.unwrap();
    access.session(&session).await.unwrap();
    access.companies(&session).await.unwrap();
    let next = access
        .change_password(&session, *OTHER_PASSWORD, *PASSWORD)
        .await
        .unwrap();
    access.sign_out(&next).await.unwrap();
    let reset = reset_access(&mut it.owner, "bia").await.unwrap();

    // Closing the connections is what makes sure that everything was written.
    it.owner.close().await.unwrap();
    let log = fs::read_to_string(it.server.folder().join("log")).unwrap();
    for session in [&chefe, &session, &next] {
        assert!(!log.contains(&session.expose()));
        // Otherwise the test would also pass without a log.
        let hash = hash_of(&session.expose());
        assert_eq!(log.contains(&hash), !without_parameters);
    }
    // This one is of the owner of the tables, whose parameters are always there.
    assert!(log.contains(&hash_of(&reset.expose())));
    for code in [&invitation, &recovery, &reset] {
        assert!(!log.contains(&code.expose()));
        assert!(!log.contains(&code.expose().replace('-', "")));
    }
    let log = log.to_lowercase();
    for password in [*PASSWORD, *OTHER_PASSWORD, without_spaces, could_be] {
        assert!(!log.contains(&password.to_lowercase()));
    }
}

/// These periods are our choice (docs/duvidas-at.md, 5.11).
#[tokio::test]
async fn old_records_go_away_but_the_log_stays() {
    let mut it = world().await;
    let (company, chefe) = it.company("rita").await;
    let (_, session) = it.person(company, &chefe, "bia", BIA).await;
    it.access.sign_out(&session).await.unwrap();
    it.sign_in("ninguem", *PASSWORD).await.unwrap_err();
    it.sign_in("rita", *OTHER_PASSWORD).await.unwrap_err();
    let logged = it.count("audit_log").await;
    it.access.forget_old().await.unwrap();
    let counts = async |it: &mut World| {
        let mut counts = Vec::new();
        for table in ["failed_sign_ins", "sessions", "access_codes", "audit_log"] {
            counts.push(it.count(table).await);
        }
        counts
    };
    assert_eq!(counts(&mut it).await, [2, 2, 2, logged]);
    let unknown = hash_of_text("ninguem");
    it.change(&format!(
        "update failed_sign_ins set last_at = now() - interval '25 hours'
         where login_hash = '\\x{unknown}'"
    ))
    .await;
    it.change(
        "update sessions set ended_at = now() - interval '91 days' where ended_at is not null",
    )
    .await;
    it.change(
        "update access_codes set used_at = now() - interval '91 days' where member_code = 'bia'",
    )
    .await;
    it.access.forget_old().await.unwrap();
    assert_eq!(counts(&mut it).await, [1, 1, 1, logged]);
    assert!(it.is_signed_in(&chefe).await);
}

fn hash_of_text(text: &str) -> String {
    let digits: String = text.bytes().map(|byte| format!("{byte:02x}")).collect();
    hash_of(&digits)
}

/// An installation from before the accounts of these functions.
#[tokio::test]
async fn the_migration_says_when_accounts_are_missing() {
    let missing = "an administrator has to run servidor/setup.sql again before this migration";
    for change in [
        "drop role open_fatura_checks",
        "drop role open_fatura_access",
        "revoke open_fatura_access from open_fatura_owner",
        "alter role open_fatura_access login",
        // The owner of the tables would see every company.
        "grant open_fatura_access to open_fatura_owner with inherit true",
    ] {
        let server = Server::empty().await;
        let mut admin = server.connect(ADMIN).await;
        admin.execute(change).await.unwrap();
        let mut owner = server.connect(OWNER).await;
        let error = open_fatura_servidor::migrate(&mut owner).await.unwrap_err();
        assert!(error.to_string().contains(missing), "{change}: {error}");
        // Running it again is enough.
        admin
            .execute(sqlx::raw_sql(include_str!("../setup.sql")))
            .await
            .unwrap();
        open_fatura_servidor::migrate(&mut owner).await.unwrap();
    }
    for account in ["open_fatura_checks", "open_fatura_access"] {
        let server = Server::empty().await;
        let mut admin = server.connect(ADMIN).await;
        let change = format!("alter role {account} bypassrls");
        admin.execute(AssertSqlSafe(change)).await.unwrap();
        let mut owner = server.connect(OWNER).await;
        let error = open_fatura_servidor::migrate(&mut owner).await.unwrap_err();
        assert!(error.to_string().contains("can't be superusers"));
    }
}

/// Whoever inherits from the account, or can become it, sees what it sees.
#[tokio::test]
async fn nobody_else_belongs_to_the_account_of_these_functions() {
    let missing = "only open_fatura_owner can belong to open_fatura_access";
    for (options, accepted) in [
        ("with inherit true, set false", false),
        ("with inherit false, set true", false),
        // Whoever creates an account can always give it to others, but doesn't see what it sees.
        ("with admin true, inherit false, set false", true),
    ] {
        let server = Server::empty().await;
        let mut admin = server.connect(ADMIN).await;
        let grant = format!("create role other login; grant open_fatura_access to other {options}");
        admin.execute(AssertSqlSafe(grant)).await.unwrap();
        let mut owner = server.connect(OWNER).await;
        match open_fatura_servidor::migrate(&mut owner).await {
            Ok(()) => assert!(accepted, "{options}"),
            Err(error) => assert!(error.to_string().contains(missing), "{options}: {error}"),
        }
    }
    // And later, when the application starts.
    for change in [
        "create role other login; grant open_fatura_access to other with inherit false",
        "alter role open_fatura_access login",
    ] {
        let mut it = world().await;
        it.admin.execute(change).await.unwrap();
        let pool = it.server.pool(APP).await;
        let result = Access::new(pool, SessionLimits::default()).await;
        assert!(result.is_err(), "{change}");
    }
}

/// Each check of `refuse_privileges` by itself, without the others that would also refuse the account.
#[tokio::test]
async fn each_kind_of_account_is_refused_by_itself() {
    for (role, change) in [
        // The owner of the tables, if it can't become the other account any more.
        (OWNER, "revoke open_fatura_access from open_fatura_owner"),
        // Someone who can only give the account to others, and so also to themselves.
        (
            "other",
            "create role other login;
             grant open_fatura_access to other with admin true, inherit false, set false",
        ),
        // The owner would see every company without asking.
        (
            APP,
            "grant open_fatura_access to open_fatura_owner with inherit true",
        ),
    ] {
        let mut it = world().await;
        it.admin.execute(change).await.unwrap();
        let pool = it.server.pool(role).await;
        let result = Access::new(pool, SessionLimits::default()).await;
        assert!(result.is_err(), "{role}: {change}");
    }
}

#[tokio::test]
async fn refuses_accounts_that_can_be_anyone() {
    let mut it = world().await;
    it.admin
        .execute("create role other login; grant open_fatura_access to other with inherit false")
        .await
        .unwrap();
    for role in [ADMIN, OWNER, "other"] {
        let pool = it.server.pool(role).await;
        let result = Access::new(pool, SessionLimits::default()).await;
        assert!(result.is_err(), "{role}");
    }
}

/// The people of the other tests come in without Argon2id, so this shows that it's the same.
#[tokio::test]
async fn the_people_of_the_other_tests_are_signed_in() {
    let it = world().await;
    let company = Company::new(&it.server, 0).await;
    for (session, code, role) in [
        (&company.ana, "ana", Role::Member),
        (&company.chefe, "chefe", Role::Admin),
    ] {
        let companies = it.access.companies(session).await.unwrap();
        assert_eq!(companies[0].company, company.id);
        assert_eq!(
            (companies[0].user_code.as_str(), companies[0].role),
            (code, role)
        );
    }
}

#[test]
fn a_code_is_easy_to_copy() {
    let code = Code::parse("0123-4567-89AB-cdef 0123456789abcdef").unwrap();
    assert_eq!(code.expose(), "0123-4567-89ab-cdef-0123-4567-89ab-cdef");
}

/// The program asks each database whose it is. Only the account of the checks can, and it gets nothing else.
#[tokio::test]
async fn a_database_says_whose_it_is() {
    let mut it = world().await;
    it.company("rita").await;
    let ask = "select nif from company_here()";
    let mut checks = it.server.connect(CHECKS).await;
    let nifs: Vec<String> = sqlx::query_scalar(ask)
        .fetch_all(&mut checks)
        .await
        .unwrap();
    assert_eq!(nifs, ["599999993"]);
    let mut app = it.server.connect(APP).await;
    assert!(sqlx::query(ask).fetch_all(&mut app).await.is_err());
    let names = sqlx::query("select name from companies").fetch_all(&mut checks);
    assert!(names.await.is_err());
}

/// Whoever only looks at the list of their companies isn't using all of them.
#[tokio::test]
async fn looking_at_a_session_does_not_make_it_last() {
    let mut it = world().await;
    let (company, session) = it.company("rita").await;
    let soon = "update sessions set ends_at = now() + interval '5 minutes'";
    it.admin.execute(soon).await.unwrap();
    let about = it.access.about_session(&session, company).await.unwrap();
    assert_eq!((&*about.login, &*about.company_nif), ("rita", "599999993"));
    assert_eq!(about.membership, Some(("chefe".into(), Role::Admin)));
    let lasts = "select max(ends_at) > now() + interval '10 minutes' from sessions";
    let lasts = async |admin: &mut PgConnection| -> bool {
        sqlx::query_scalar(lasts).fetch_one(admin).await.unwrap()
    };
    assert!(!lasts(&mut it.admin).await);
    it.access.session(&session).await.unwrap();
    assert!(lasts(&mut it.admin).await);
    // Of another company there is nothing, and nor of a session that ended.
    for (session, company) in [
        (&session, Uuid::now_v7()),
        (&Session::parse(&"a".repeat(64)).unwrap(), company),
    ] {
        let about = it.access.about_session(session, company).await;
        assert!(matches!(about, Err(AccessError::SignedOut)), "{about:?}");
    }
    let change = "update sign_ins set must_change = true";
    it.admin.execute(change).await.unwrap();
    let about = it.access.about_session(&session, company).await.unwrap();
    assert!(about.must_change_password && about.membership.is_none());
    assert_eq!(about.company_name, DETAILS.name);
}

/// Nobody finds out by the time that there is no such company, and nobody comes in.
#[tokio::test]
async fn a_company_that_does_not_exist_takes_the_same_work() {
    let passwords = Passwords::default();
    let (none, long) = (&PASSWORD[..0], PASSWORD.repeat(1000));
    for (login, password) in [("rita", *PASSWORD), ("", none), ("rita", &long)] {
        let error = passwords.pretend(login, password).await;
        assert!(matches!(error, AccessError::WrongCredentials), "{error:?}");
    }
    // As much as a wrong password in a company that exists. The best of some times, because the machine has more to do.
    let mut it = world().await;
    it.company("rita").await;
    let (mut real, mut pretended) = (Duration::MAX, Duration::MAX);
    for _ in 0..4 {
        let start = Instant::now();
        assert!(it.access.sign_in("nobody", *PASSWORD).await.is_err());
        real = real.min(start.elapsed());
        let start = Instant::now();
        passwords.pretend("nobody", *PASSWORD).await;
        pretended = pretended.min(start.elapsed());
    }
    assert!(pretended * 3 > real, "{pretended:?} instead of {real:?}");
    // All the companies wait for the same places, and whoever waits too long is told to ask again.
    let mut many = tokio::task::JoinSet::new();
    for _ in 0..40 {
        let passwords = passwords.clone();
        many.spawn(async move { passwords.pretend("rita", *PASSWORD).await });
    }
    while let Some(error) = many.join_next().await {
        let error = error.unwrap();
        let expected = matches!(error, AccessError::WrongCredentials | AccessError::Busy);
        assert!(expected, "{error:?}");
    }
}
