// SPDX-License-Identifier: AGPL-3.0-or-later
//! Many companies in one program, each with a database of its own.

use super::common::{CHECKS, OTHER_NIF, THIRD_NIF, made_up_nif};
use super::*;
use crate::companies::NoCompany;
use crate::services::Patience;
use open_fatura_servidor_contract::FieldCode;
use std::collections::{BTreeSet, HashMap};

/// One more company, in its own database. Someone called `login` can sign in there, with this password.
pub(super) async fn add_company(
    postgres: &common::Server,
    number: u128,
    nif: &str,
    login: &str,
    password: &str,
) -> Uuid {
    let name = format!("open_fatura_{number:032x}");
    postgres.another_database(&name).await;
    let mut owner = postgres.connect_to(&name, OWNER).await;
    let details = open_fatura_servidor::CompanyDetails {
        name: "Outra Empresa",
        ..DETAILS
    };
    let created = create_company(&mut owner, nif, details, "chefe", "Chefe").await;
    let (company, code) = created.unwrap();
    let pool = postgres.pool_in(&name, APP).await;
    let access = open_fatura_servidor::Access::new(pool, Default::default());
    let access = access.await.unwrap();
    access.join(&code, login, password).await.unwrap();
    company
}

/// Two companies, where the same name signs in with a different password.
struct Two {
    server: Connected,
    login: String,
    other: Uuid,
}

impl Two {
    async fn new() -> Self {
        Self::with(Limits::default()).await
    }

    async fn with(limits: Limits) -> Self {
        let place = Arc::new(Place::new().await);
        let server = Connected::start_in(place, limits, Screens::default()).await;
        let login = person(&server, "rita").await;
        let postgres = &server.place.postgres;
        let other = add_company(postgres, 1, OTHER_NIF, &login, made_up("other")).await;
        // By itself it takes up to a minute, or the next time that someone asks for a company that it doesn't know.
        server.companies.look(Patience::Little).await.unwrap();
        Self {
            server,
            login,
            other,
        }
    }

    /// Nobody can connect to it any more. Gives back who can open it again.
    async fn close_the_other(&self) -> PgConnection {
        let mut admin = self
            .server
            .place
            .postgres
            .connect_to("postgres", ADMIN)
            .await;
        let name = format!("open_fatura_{:032x}", 1);
        let close = format!(
            "alter database {name} allow_connections false;
             select pg_terminate_backend(pid) from pg_stat_activity where datname = '{name}'"
        );
        admin.execute(AssertSqlSafe(close)).await.unwrap();
        admin
    }

    async fn sign_in(&self, company: Uuid, password: &str, cookies: &[String]) -> Got {
        let body = json!({"login": self.login, "password": password});
        let ask = asking(company, Request::SignIn, Uuid::nil(), &body);
        self.server.send(&with_all(ask, cookies)).await
    }

    async fn sign_in_by_nif(&self, nif: &str, login: &str, password: &str) -> Got {
        let body = json!({"nif": nif, "login": login, "password": password});
        let ask = asking(Uuid::nil(), Request::SignInByNif, Uuid::nil(), &body);
        self.server.send(&ask).await
    }

    /// A browser with a session in each one.
    async fn in_both(&self) -> [String; 2] {
        let first = self
            .sign_in(self.server.company.id, made_up("right"), &[])
            .await;
        let first = cookie(&first);
        let second = self
            .sign_in(self.other, made_up("other"), std::slice::from_ref(&first))
            .await;
        [first, cookie(&second)]
    }

    async fn sessions(&self, cookies: &[String]) -> Value {
        let ask = asking(
            Uuid::nil(),
            Request::ListSessions,
            Uuid::nil(),
            &Value::Null,
        );
        let got = self.server.send(&with_all(ask, cookies)).await;
        got.answers(Request::ListSessions)
    }
}

/// What the browser sends back.
pub(super) fn cookie(got: &Got) -> String {
    let cookie = got.header("set-cookie").unwrap();
    cookie.split_once(';').unwrap().0.into()
}

/// As a browser does, with every cookie in one header.
fn with_all(ask: Asking, cookies: &[String]) -> Asking {
    ask.without("Cookie")
        .without(ENTRY)
        .with("Cookie", &cookies.join("; "))
}

fn companies(sessions: &Value) -> Vec<&str> {
    let items = sessions["items"].as_array().unwrap();
    items
        .iter()
        .map(|it| it["company_id"].as_str().unwrap())
        .collect()
}

#[tokio::test]
async fn each_company_has_its_own_sign_in() {
    let two = Two::new().await;
    let ours = two.server.company.id;
    // The password of the other one.
    for (company, password) in [(ours, made_up("other")), (two.other, made_up("right"))] {
        let got = two.sign_in(company, password, &[]).await;
        got.refuses(Request::SignIn, Code::WrongCredentials);
        assert_eq!(got.header("set-cookie"), None);
    }
    let both = two.in_both().await;
    let [first, second] = [0, 1].map(|it| session_in(&both[it]).unwrap());
    let get = |company, entry: &str| {
        let ask = asking(company, Request::GetCompany, Uuid::nil(), &Value::Null);
        with_all(ask, &both).with(ENTRY, entry)
    };
    for (company, session) in [(ours, &first), (two.other, &second)] {
        let got = two.server.send(&get(company, &session.entry())).await;
        assert_eq!(got.answers(Request::GetCompany)["id"], json!(company));
    }
    // The page of one can't do anything in the other.
    let got = two.server.send(&get(ours, &second.entry())).await;
    got.refuses(Request::GetCompany, Code::OtherEntry);
    // Someone who writes the session of one in the cookie of the other.
    let moved = cookie_of(two.other, &first);
    let ask = asking(two.other, Request::GetCompany, Uuid::nil(), &Value::Null).cookie(&moved);
    let got = two.server.send(&ask).await;
    got.refuses(Request::GetCompany, Code::SignedOut);
    // Another password in one is still the same in the other.
    let body = json!({"current": made_up("right"), "new": made_up("third")});
    let change = asking(ours, Request::ChangePassword, Uuid::nil(), &body).cookie(&both[0]);
    assert_eq!(two.server.send(&change).await.status, 200);
    let got = two.sign_in(two.other, made_up("other"), &[]).await;
    assert_eq!(got.status, 200);
}

/// Whoever tries never finds out which companies use the program.
#[tokio::test]
async fn a_nif_says_nothing_about_who_uses_the_program() {
    let two = Two::new().await;
    let (login, right) = (&*two.login, made_up("other"));
    for nif in [OTHER_NIF, "PT 599 999 985", "pt599999985 "] {
        let got = two.sign_in_by_nif(nif, login, right).await;
        let session = got.answers(Request::SignInByNif);
        assert_eq!(session["company_id"], json!(two.other));
        assert_eq!(session["company_nif"], json!(OTHER_NIF));
        assert!(cookie(&got).contains(&two.other.simple().to_string()));
    }
    // It never blames the password for what isn't a NIF.
    for nif in ["", "not a NIF", "59999998", "5999999850", "ES599999985"] {
        let got = two.sign_in_by_nif(nif, login, right).await;
        let problem = got.refuses(Request::SignInByNif, Code::InvalidFields);
        assert_eq!(problem.errors[0].code, FieldCode::InvalidCompanyNif);
    }

    // The same answer, and as late, whatever is behind each one.
    let is_the_same = async |cases: &[(&str, &str, &str)]| {
        let mut asking = tokio::task::JoinSet::new();
        for (nif, login, password) in cases {
            let body = json!({"nif": nif, "login": login, "password": password});
            let ask = super::asking(Uuid::nil(), Request::SignInByNif, Uuid::nil(), &body);
            let address = two.server.address;
            asking.spawn(async move {
                let mut connection = TcpStream::connect(address).await.unwrap();
                let start = Instant::now();
                connection.write_all(&ask.bytes()).await.unwrap();
                let got = read_all(&mut connection).await.remove(0);
                (start.elapsed(), got)
            });
        }
        for (took, got) in asking.join_all().await {
            got.refuses(Request::SignInByNif, Code::WrongCredentials);
            assert_eq!(got.header("retry-after"), None);
            let late = Duration::from_millis(2000)..Duration::from_millis(2600);
            assert!(late.contains(&took), "{took:?}");
        }
    };
    let wrong = made_up("third");
    let everyone = [
        (OTHER_NIF, login, wrong),
        (OTHER_NIF, "nobody", wrong),
        (THIRD_NIF, login, wrong),
    ];
    for _ in 0..3 {
        is_the_same(&everyone).await;
    }
    // Now this name has to wait, and whoever knows the address of the company hears it.
    for _ in 0..3 {
        two.sign_in(two.other, wrong, &[]).await;
    }
    let got = two.sign_in(two.other, right, &[]).await;
    got.refuses(Request::SignIn, Code::TooManyAttempts);
    is_the_same(&[(OTHER_NIF, login, right), (THIRD_NIF, login, right)]).await;
    // Its database makes everyone wait, for longer than an answer takes.
    let name = format!("open_fatura_{:032x}", 1);
    slow_down(&two.server.place.postgres, &name, true).await;
    is_the_same(&[(OTHER_NIF, login, right), (THIRD_NIF, login, right)]).await;
    slow_down(&two.server.place.postgres, &name, false).await;
    // It stopped answering a moment ago, and the program doesn't know it yet.
    two.close_the_other().await;
    is_the_same(&[(OTHER_NIF, login, right), (THIRD_NIF, login, right)]).await;
    // And now it does.
    two.server.companies.look(Patience::Little).await.unwrap();
    is_the_same(&[(OTHER_NIF, login, right), (THIRD_NIF, login, right)]).await;
}

#[tokio::test]
async fn a_company_that_does_not_exist_is_like_a_wrong_password() {
    let two = Two::new().await;
    let nowhere = Uuid::from_u128(7);
    for company in [nowhere, two.other] {
        let start = Instant::now();
        let got = two.sign_in(company, made_up("third"), &[]).await;
        got.refuses(Request::SignIn, Code::WrongCredentials);
        assert!(
            start.elapsed() >= Duration::from_millis(400),
            "{:?}",
            start.elapsed()
        );
    }
    let ask = |request, body: &Value| asking(nowhere, request, Uuid::nil(), body);
    let code = json!({"code": "0123-4567-89ab-cdef-0123-4567-89ab-cdef"});
    let got = two.server.send(&ask(Request::AboutCode, &code)).await;
    got.refuses(Request::AboutCode, Code::InvalidCode);
    let cookie = made_up_cookie(nowhere);
    let got = two
        .server
        .send(&ask(Request::GetCompany, &Value::Null).cookie(&cookie))
        .await;
    got.refuses(Request::GetCompany, Code::SignedOut);
    let got = two
        .server
        .send(&ask(Request::SignOut, &Value::Null).cookie(&cookie))
        .await;
    assert_eq!(got.status, 204);
}

#[tokio::test]
async fn a_browser_leaves_one_company_or_all() {
    let two = Two::new().await;
    let ours = two.server.company.id;
    assert_eq!(
        two.sessions(&[]).await,
        json!({"items": [], "unanswered": []})
    );
    let both = two.in_both().await;
    let (here, there) = (ours.to_string(), two.other.to_string());
    // By name: "Empresa de Exemplo" and "Outra Empresa".
    assert_eq!(companies(&two.sessions(&both).await), [&*here, &*there]);
    let leave = asking(ours, Request::SignOut, Uuid::nil(), &Value::Null);
    let entry = session_in(&both[0]).unwrap().entry();
    let got = two
        .server
        .send(&with_all(leave, &both).with(ENTRY, &entry))
        .await;
    assert_eq!(got.status, 204);
    assert!(
        got.header("set-cookie")
            .unwrap()
            .contains(&ours.simple().to_string())
    );
    assert_eq!(companies(&two.sessions(&both).await), [&*there]);

    let both = two.in_both().await;
    let all = asking(
        Uuid::nil(),
        Request::SignOutOfAll,
        Uuid::nil(),
        &Value::Null,
    );
    let got = two.server.send(&with_all(all, &both)).await;
    assert_eq!(
        got.answers(Request::SignOutOfAll),
        json!({"unanswered": []})
    );
    assert_eq!(got.cookies.len(), 2);
    assert!(got.cookies.iter().all(|it| it.contains("Max-Age=0")));
    assert_eq!(two.sessions(&both).await["items"], json!([]));
}

/// What is wrong with one keeps nobody else from working, and nobody forgets a session that didn't end.
#[tokio::test]
async fn a_database_that_is_wrong_only_stops_its_company() {
    let two = Two::new().await;
    let ours = two.server.company.id;
    let both = two.in_both().await;
    let mut admin = two.close_the_other().await;
    let name = format!("open_fatura_{:032x}", 1);
    let got = two.sign_in(two.other, made_up("other"), &[]).await;
    got.refuses(Request::SignIn, Code::TryAgain);
    // After looking at it, the program knows that asking again doesn't help.
    two.server.companies.look(Patience::Little).await.unwrap();
    let got = two.sign_in(two.other, made_up("other"), &[]).await;
    got.refuses(Request::SignIn, Code::CompanyUnavailable);
    let got = two.sign_in(ours, made_up("right"), &[]).await;
    assert_eq!(got.status, 200);
    let sessions = two.sessions(&both).await;
    assert_eq!(companies(&sessions), [&*ours.to_string()]);
    assert_eq!(sessions["unanswered"], json!([two.other]));
    let all = asking(
        Uuid::nil(),
        Request::SignOutOfAll,
        Uuid::nil(),
        &Value::Null,
    );
    let got = two.server.send(&with_all(all, &both)).await;
    let answer = got.answers(Request::SignOutOfAll);
    assert_eq!(answer, json!({"unanswered": [two.other]}));
    // The browser keeps the other one.
    assert_eq!(got.cookies.len(), 1);
    assert!(
        got.header("set-cookie")
            .unwrap()
            .contains(&ours.simple().to_string())
    );
    // A program that started meanwhile doesn't know whose that database is, and says the same.
    let outside = &two.server.place.outside;
    let started = Companies::open(outside, common::producer()).await.unwrap();
    assert_eq!(started.of(two.other).await.err(), Some(NoCompany::Broken));
    assert!(started.of(ours).await.is_ok());
    // By NIF it says nothing, as with any other.
    assert_eq!(started.with_nif(OTHER_NIF), None);
    // It works again without starting the program again.
    let open = format!("alter database {name} allow_connections true");
    admin.execute(AssertSqlSafe(open)).await.unwrap();
    two.server.companies.look(Patience::Little).await.unwrap();
    let got = two.sign_in(two.other, made_up("other"), &[]).await;
    assert_eq!(got.status, 200);
}

/// What keeps a company from opening also closes it later, when its documents are checked.
#[tokio::test]
async fn a_company_that_is_wrong_closes_without_stopping_the_others() {
    let name = format!("open_fatura_{:032x}", 1);
    for (change, undo) in [
        (
            "insert into signing_keys (version, public_key) values (9, 'another')",
            "delete from signing_keys where version = 9",
        ),
        (
            "create table kept as select * from companies; delete from companies",
            "insert into companies select * from kept",
        ),
    ] {
        let two = Two::new().await;
        let companies = &two.server.companies;
        assert!(companies.check_all(LONG).await);
        let postgres = &two.server.place.postgres;
        let mut admin = postgres.connect_to(&name, ADMIN).await;
        let change = format!("set session_replication_role = replica; {change}");
        admin.execute(AssertSqlSafe(change)).await.unwrap();
        assert!(!companies.check_all(LONG).await);
        // At once, and also after looking at it again.
        for _ in 0..2 {
            let got = two.sign_in(two.other, made_up("other"), &[]).await;
            got.refuses(Request::SignIn, Code::CompanyUnavailable);
            let mut ana = Browser::with(&two.server, &two.server.company.ana);
            let draft = ana.draft().await;
            let seen = ana.seen(draft).await;
            ana.issue(draft, &seen).await.did(Request::IssueDraft);
            assert!(companies.check_all(LONG).await);
            companies.look(Patience::Little).await.unwrap();
        }
        // Also when the program can't even get there to see what is wrong. It doesn't forget whose it is, or a copy
        // would open in its place.
        let away = format!(
            "grant connect on database {name} to {CHECKS};
             revoke connect on database {name} from public"
        );
        for change in ["select", &away] {
            admin.execute(AssertSqlSafe(change)).await.unwrap();
            companies.look(Patience::Little).await.unwrap();
            let got = two.sign_in(two.other, made_up("other"), &[]).await;
            got.refuses(Request::SignIn, Code::CompanyUnavailable);
            assert_eq!(companies.with_nif(OTHER_NIF), Some(two.other));
            let outside = &two.server.place.outside;
            let started = Companies::open(outside, common::producer()).await.unwrap();
            assert_eq!(started.of(two.other).await.err(), Some(NoCompany::Broken));
            assert!(started.of(two.server.company.id).await.is_ok());
            started.close().await;
        }
        let back = format!("grant connect on database {name} to public");
        admin.execute(AssertSqlSafe(back)).await.unwrap();
        let stopped = "select count(*) from integrity_failures";
        let stopped: i64 = sqlx::query_scalar(stopped)
            .fetch_one(&mut admin)
            .await
            .unwrap();
        assert_eq!(stopped, 0);
        // It works again without starting the program again.
        admin.execute(undo).await.unwrap();
        companies.look(Patience::Little).await.unwrap();
        let got = two.sign_in(two.other, made_up("other"), &[]).await;
        assert_eq!(got.status, 200, "{undo}");
    }
}

/// With the wrong one, the numbers would repeat.
#[tokio::test]
async fn a_company_in_two_databases_opens_in_none() {
    let two = Two::new().await;
    two.in_both().await;
    let mut admin = two.close_the_other().await;
    let [original, copy] = [1, 2].map(|it| format!("open_fatura_{it:032x}"));
    let run = async |admin: &mut PgConnection, sql: String| {
        admin.execute(AssertSqlSafe(sql)).await.unwrap();
    };
    let allow =
        |name: &str, is_open: bool| format!("alter database {name} allow_connections {is_open}");
    run(
        &mut admin,
        format!("create database {copy} template {original} owner {OWNER}"),
    )
    .await;
    run(&mut admin, allow(&original, true)).await;
    let outside = &two.server.place.outside;
    let companies = Companies::open(outside, common::producer()).await.unwrap();
    let ours = two.server.company.id;
    let is_closed = async || {
        companies.look(Patience::Little).await.unwrap();
        // Also if it's read again, because something failed.
        companies.look_everywhere().await;
        assert!(companies.of(ours).await.is_ok());
        assert_eq!(companies.of(two.other).await.err(), Some(NoCompany::Broken));
        assert_eq!(companies.with_nif(OTHER_NIF), None);
    };
    is_closed().await;
    // The original can't be read for a moment, and the copy still doesn't take its place.
    run(&mut admin, allow(&original, false)).await;
    is_closed().await;
    run(&mut admin, allow(&original, true)).await;
    is_closed().await;
    // The copy goes away, and it isn't needed to start the program again.
    let let_go =
        format!("select pg_terminate_backend(pid) from pg_stat_activity where datname = '{copy}'");
    run(&mut admin, let_go).await;
    run(&mut admin, format!("alter database {copy} rename to kept")).await;
    companies.look(Patience::Little).await.unwrap();
    assert!(companies.of(two.other).await.is_ok());
    // Another company with the same NIF is the same taxpayer, and would have the same numbers.
    let twin = add_company(
        &two.server.place.postgres,
        3,
        OTHER_NIF,
        "rui",
        made_up("right"),
    )
    .await;
    companies.look(Patience::Little).await.unwrap();
    for company in [two.other, twin] {
        assert_eq!(companies.of(company).await.err(), Some(NoCompany::Broken));
    }
    assert!(companies.of(ours).await.is_ok());
}

/// Each key has a number that is only its own, in all the companies.
#[tokio::test]
async fn a_new_key_with_an_old_number_is_not_used_by_anyone() {
    let two = Two::new().await;
    let ours = two.server.company.id;
    let postgres = &two.server.place.postgres;
    let outside = &two.server.place.outside;
    let another = Signing::with_version(postgres, 2);
    let name = format!("open_fatura_{:032x}", 1);
    // Someone wrote another key in a database, and nothing there was signed with it. Only that company is wrong.
    let mut owner = postgres.connect_to(&name, OWNER).await;
    let add = format!(
        "insert into signing_keys (version, public_key) values (1, '{}')",
        another.key_text()
    );
    owner.execute(AssertSqlSafe(add)).await.unwrap();
    let companies = Companies::open(outside, common::producer()).await.unwrap();
    assert!(companies.of(ours).await.is_ok());
    assert_eq!(companies.of(two.other).await.err(), Some(NoCompany::Broken));

    // Ours signs a document, and then someone puts a new key in the place of the old one. Nobody else starts using it.
    Issuing::new(&two.server).await.issue().await;
    let third = add_company(postgres, 3, THIRD_NIF, "rui", made_up("right")).await;
    let keys = postgres.folder().join("new-key");
    fs::create_dir(&keys).unwrap();
    fs::copy(another.keys().join("2.txt"), keys.join("1.txt")).unwrap();
    let wrong = Outside {
        keys,
        ..outside.clone()
    };
    // While some company has the new one too, whoever has another is the one that is wrong, and only that one closes.
    let companies = Companies::open(&wrong, common::producer()).await.unwrap();
    assert!(companies.of(third).await.is_ok());
    assert!(companies.of(two.other).await.is_ok());
    assert_eq!(companies.of(ours).await.err(), Some(NoCompany::Broken));
    // Without it, nobody confirms the new one.
    let mut admin = postgres.connect_to("postgres", ADMIN).await;
    let away =
        format!("select pg_terminate_backend(pid) from pg_stat_activity where datname = '{name}'");
    drop(owner);
    admin.execute(AssertSqlSafe(away)).await.unwrap();
    let away = format!("alter database {name} rename to kept");
    admin.execute(AssertSqlSafe(away)).await.unwrap();
    let refused = Companies::open(&wrong, common::producer()).await;
    let reason = refused.err().unwrap();
    let denies = "A base de dados open_fatura conhece a versão 1 com outra chave";
    assert!(reason.contains(denies), "{reason}");
    assert!(reason.contains("dê-lhe um número novo"), "{reason}");

    // With the right one, everyone works, except whoever has another.
    let back = "alter database kept rename to ".to_string() + &name;
    admin.execute(AssertSqlSafe(back)).await.unwrap();
    let companies = Companies::open(outside, common::producer()).await.unwrap();
    assert!(companies.of(third).await.is_ok());
    assert!(companies.of(ours).await.is_ok());
    assert_eq!(companies.of(two.other).await.err(), Some(NoCompany::Broken));
}

/// Its connections, or whoever looks at it, wait for something that doesn't come.
#[tokio::test]
async fn a_slow_company_only_makes_its_own_people_wait() {
    let two = Two::new().await;
    let ours = two.server.company.id;
    let mut admin = two
        .server
        .place
        .postgres
        .connect_to("postgres", ADMIN)
        .await;
    let name = format!("open_fatura_{:032x}", 1);
    let full = format!(
        "alter database {name} connection limit 0;
         select pg_terminate_backend(pid) from pg_stat_activity where datname = '{name}'"
    );
    admin.execute(AssertSqlSafe(full)).await.unwrap();
    let fast = async |companies: &Companies| {
        let start = Instant::now();
        assert!(companies.of(ours).await.is_ok());
        assert!(
            start.elapsed() < Duration::from_secs(3),
            "{:?}",
            start.elapsed()
        );
    };
    let slow = async || {
        let start = Instant::now();
        assert!(two.server.companies.of(two.other).await.is_err());
        start.elapsed()
    };
    let (took, ()) = tokio::join!(slow(), async {
        sleep(5 * SHORT).await;
        fast(&two.server.companies).await;
    });
    assert!(took > 5 * SHORT, "it wasn't slow: {took:?}");
    let more = format!("alter database {name} connection limit -1");
    admin.execute(AssertSqlSafe(more)).await.unwrap();
    // Someone locks the table that says whose it is, and nobody can look at it.
    let mut inside = two.server.place.postgres.connect_to(&name, ADMIN).await;
    let lock = "begin; lock table companies in access exclusive mode";
    inside.execute(lock).await.unwrap();
    let companies = Arc::clone(&two.server.companies);
    let looking = tokio::spawn(async move { companies.look_everywhere().await });
    sleep(5 * SHORT).await;
    fast(&two.server.companies).await;
    let got = two.sign_in(ours, made_up("right"), &[]).await;
    assert_eq!(got.status, 200);
    assert!(!looking.is_finished());
    inside.execute("rollback").await.unwrap();
    timeout(LONG, looking).await.unwrap().unwrap();
}

/// Postgres only sees that nobody waits any more when it has something to say. Behind something that is locked it never
/// does, and each new attempt would take one more of its places, which are of every company.
#[tokio::test]
async fn giving_up_leaves_no_connection_behind() {
    let two = Two::new().await;
    let name = format!("open_fatura_{:032x}", 1);
    let place = two.server.place.outside.database.named(&name);
    let postgres = &two.server.place.postgres;
    let mut inside = postgres.connect_to(&name, ADMIN).await;
    let lock = "begin; lock table companies in access exclusive mode";
    inside.execute(lock).await.unwrap();
    for account in [common::APP, CHECKS] {
        for _ in 0..3 {
            let mut connection = crate::services::connect(&place, account, Patience::Little)
                .await
                .unwrap();
            let asked = connection.execute("select count(*) from companies");
            assert!(timeout(SHORT, asked).await.is_err());
        }
    }
    let mut admin = postgres.connect(ADMIN).await;
    let left = "select count(*) from pg_stat_activity
        where datname = $1 and query = 'select count(*) from companies'";
    let mut last = -1_i64;
    for _ in 0..100 {
        last = sqlx::query_scalar(left)
            .bind(&name)
            .fetch_one(&mut admin)
            .await
            .unwrap();
        if last == 0 {
            return;
        }
        sleep(SHORT).await;
    }
    panic!("{last} are still there");
}

/// Many people have a session in a company where nothing answers, and each one asks again as soon as it can.
#[tokio::test]
async fn looking_at_a_slow_company_keeps_to_its_places() {
    let two = Two::new().await;
    let name = format!("open_fatura_{:032x}", 1);
    let postgres = &two.server.place.postgres;
    let mut inside = postgres.connect_to(&name, ADMIN).await;
    let lock = "begin; lock table sessions in access exclusive mode";
    inside.execute(lock).await.unwrap();
    let mut asking = tokio::task::JoinSet::new();
    for _ in 0..24 {
        let (companies, other) = (Arc::clone(&two.server.companies), two.other);
        let session = two.server.company.ana.clone();
        asking.spawn(async move {
            loop {
                let session = session.clone();
                let ask = async |access: open_fatura_servidor::Access| {
                    access.session(&session).await.map(drop)
                };
                companies.glance(other, ask).await;
            }
        });
    }
    let mut admin = postgres.connect(ADMIN).await;
    let count =
        "select count(*) from pg_stat_activity where datname = $1 and usename = 'open_fatura_app'";
    let (start, mut most) = (Instant::now(), 0_i64);
    // The first ones are given up after five seconds, and then come the next.
    while start.elapsed() < Duration::from_secs(9) {
        let there: i64 = sqlx::query_scalar(count)
            .bind(&name)
            .fetch_one(&mut admin)
            .await
            .unwrap();
        most = most.max(there);
        sleep(Duration::from_millis(20)).await;
    }
    assert!((2..=8).contains(&most), "{most}");
}

/// Of someone who only saw the list, or of a company that is gone.
#[tokio::test]
async fn the_list_keeps_nothing_alive() {
    let two = Two::new().await;
    let both = two.in_both().await;
    let name = format!("open_fatura_{:032x}", 1);
    let mut admin = two.server.place.postgres.connect_to(&name, ADMIN).await;
    let soon = "update sessions set ends_at = now() + interval '5 minutes'";
    admin.execute(soon).await.unwrap();
    assert_eq!(companies(&two.sessions(&both).await).len(), 2);
    let lasts = "select max(ends_at) > now() + interval '10 minutes' from sessions";
    let lasts: bool = sqlx::query_scalar(lasts)
        .fetch_one(&mut admin)
        .await
        .unwrap();
    assert!(!lasts);
    // The browser forgets it, instead of saying for ever that it didn't answer.
    let gone = cookie_of(Uuid::from_u128(7), &session_in(&both[0]).unwrap());
    let cookies = [both[0].clone(), gone];
    assert_eq!(two.sessions(&cookies).await["unanswered"], json!([]));
    let all = asking(
        Uuid::nil(),
        Request::SignOutOfAll,
        Uuid::nil(),
        &Value::Null,
    );
    let got = two.server.send(&with_all(all, &cookies)).await;
    assert_eq!(
        got.answers(Request::SignOutOfAll),
        json!({"unanswered": []})
    );
    assert_eq!(got.cookies.len(), 2);
}

/// Of each connection, by its number and when Postgres started it: its database, and the last time that it began or ended
/// a query. The times are in microseconds.
type Uses = HashMap<(i32, i64), (String, i64)>;

/// Postgres still shows a connection for a while after the program let go of it, and with a busy machine that can be
/// long. But it only does something while the program is there, waiting for the answer.
async fn look_at_uses(admin: &mut PgConnection, used: &mut Uses) {
    let look = "select pid, (extract(epoch from backend_start) * 1000000)::bigint, datname::text,
            (extract(epoch from state_change) * 1000000)::bigint
        from pg_stat_activity
        where usename in ('open_fatura_app', 'open_fatura_checks') and datname like 'open\\_fatura\\_%'
            and state_change is not null";
    let seen: Vec<(i32, i64, String, i64)> = sqlx::query_as(look).fetch_all(admin).await.unwrap();
    let seen = seen.into_iter();
    used.extend(seen.map(|(pid, start, name, last)| ((pid, start), (name, last))));
}

/// In how many databases the program was at the same time.
fn most_together(used: &Uses) -> usize {
    let at = |moment: i64| {
        let there = used
            .iter()
            .filter(|((_, start), (_, last))| (*start..=*last).contains(&moment));
        BTreeSet::from_iter(there.map(|(_, (name, _))| name)).len()
    };
    let starts = used.keys().map(|(_, start)| at(*start));
    starts.max().unwrap_or_default()
}

/// More than can be open at once. Nobody waits, and Postgres never has more connections than we said.
#[tokio::test]
async fn the_connections_have_a_limit_for_all_the_companies() {
    let place = Arc::new(Place::new().await);
    let limits = Limits {
        checks: 2,
        ..Limits::default()
    };
    let mut all = Vec::new();
    for number in 1..12 {
        let nif = made_up_nif(number);
        let company = add_company(
            &place.postgres,
            number.into(),
            &nif,
            "rita",
            made_up("right"),
        );
        all.push(company.await);
    }
    let server = Connected::start_in(Arc::clone(&place), limits, Screens::default()).await;
    let companies = &server.companies;
    all.push(server.company.id);
    // Only some are looked at together, or starting would take every connection.
    let mut admin = place.postgres.connect(ADMIN).await;
    let outside = place.outside.clone();
    let starting = tokio::spawn(async move {
        let companies = Companies::open(&outside, common::producer()).await;
        companies.map(drop)
    });
    let mut used = Uses::new();
    while !starting.is_finished() {
        look_at_uses(&mut admin, &mut used).await;
        sleep(Duration::from_millis(2)).await;
    }
    starting.await.unwrap().unwrap();
    let most = most_together(&used);
    assert!((2..=8).contains(&most), "{most}");
    let mut most = 0;
    for _ in 0..2 {
        for company in &all[..11] {
            let services = companies.of(*company).await.unwrap();
            assert!(
                services
                    .access
                    .sign_in("nobody", made_up("other"))
                    .await
                    .is_err()
            );
            let count = "select count(distinct datname) from pg_stat_activity
                where usename = 'open_fatura_app'";
            // Whoever has a connection now keeps it, so the ones that the program let go of are the only ones that go
            // away. Postgres can take a while to end them.
            let asked = Instant::now();
            let open: i64 = loop {
                let open = sqlx::query_scalar(count)
                    .fetch_one(&mut admin)
                    .await
                    .unwrap();
                if open <= 9 || asked.elapsed() > Duration::from_secs(5) {
                    break open;
                }
                sleep(SHORT).await;
            };
            most = most.max(open);
        }
    }
    assert!((8..=9).contains(&most), "{most}");
    // Whoever is still sending something, or waits for a wrong password, holds none of them.
    let mut cookies = Vec::new();
    for company in &all[..10] {
        let body = json!({"login": "rita", "password": made_up("right")});
        let ask = asking(*company, Request::SignIn, Uuid::nil(), &body);
        cookies.push(cookie(&server.send(&ask).await));
    }
    let mut sending = Vec::new();
    for (company, cookie) in all.iter().zip(&cookies).take(9) {
        let draft = asking(
            *company,
            Request::SaveDraft,
            Uuid::from_u128(1),
            &Value::Null,
        );
        let draft = draft.cookie(cookie).with("If-None-Match", "*");
        let head = format!("{}Content-Length: 1000\r\n\r\n{{", draft.head());
        let mut slow = server.connect().await;
        slow.write_all(head.as_bytes()).await.unwrap();
        sending.push(slow);
    }
    sleep(10 * SHORT).await;
    let start = Instant::now();
    let get = asking(all[9], Request::GetCompany, Uuid::nil(), &Value::Null).cookie(&cookies[9]);
    assert_eq!(server.send(&get).await.status, 200);
    assert!(
        start.elapsed() < Duration::from_secs(2),
        "{:?}",
        start.elapsed()
    );
    drop(sending);
    // Held by requests that didn't end, there is no place for another. The server of the test has one.
    let mut held = Vec::new();
    for company in &all[..8] {
        held.push(companies.of(*company).await.unwrap());
    }
    let busy = companies.of(all[10]).await;
    assert_eq!(busy.err(), Some(NoCompany::Busy));
    held.pop();
    assert!(companies.of(all[10]).await.is_ok());
}

/// All of them use the same keys.
#[tokio::test]
async fn lost_keys_come_from_every_company() {
    let two = Two::new().await;
    let postgres = &two.server.place.postgres;
    let (first, second) = (
        Signing::with_version(postgres, 2),
        Signing::with_version(postgres, 3),
    );
    let add = async |database: &str, version: u32, key: &str| {
        let mut owner = postgres.connect_to(database, OWNER).await;
        let add =
            format!("insert into signing_keys (version, public_key) values ({version}, '{key}')");
        owner.execute(AssertSqlSafe(add)).await.unwrap();
    };
    let other = format!("open_fatura_{:032x}", 1);
    add("open_fatura", 2, &first.key_text()).await;
    add(&other, 3, &second.key_text()).await;
    let keys = postgres.folder().join("lost");
    fs::create_dir(&keys).unwrap();
    let place = crate::config::KeyPlace {
        database: two.server.place.outside.database.clone(),
        keys: keys.clone(),
    };
    let said = crate::keys::recover(&place).await.unwrap();
    for version in [2, 3] {
        assert!(said.contains(&format!("{version}.por-confirmar")), "{said}");
    }
    // Someone changed one of them, and nobody can tell which.
    add(&other, 2, &second.key_text()).await;
    let reason = crate::keys::recover(&place).await.unwrap_err();
    assert!(reason.contains("chaves diferentes na versão 2"), "{reason}");
    assert!(reason.contains(&other), "{reason}");
}

/// Not a proof of anything: it writes what docs/base-de-dados.md says. Run it alone, with the profile `servidor`:
/// `cargo test --profile servidor -p open-fatura-servidor-http --lib measure_many_companies -- --ignored --nocapture`
#[tokio::test]
#[ignore = "measures, and takes a minute"]
async fn measure_many_companies() {
    let count: u128 = std::env::var("COMPANIES").map_or(300, |it| it.parse().unwrap());
    let place = Arc::new(Place::new().await);
    let postgres = &place.postgres;
    postgres.another_database("model").await;
    let mut admin = postgres.connect_to("postgres", ADMIN).await;
    let mut cookies = Vec::new();
    for number in 1..=count {
        let name = format!("open_fatura_{number:032x}");
        let create = format!("create database {name} template model owner {OWNER}");
        admin.execute(AssertSqlSafe(create)).await.unwrap();
        let mut owner = postgres.connect_to(&name, OWNER).await;
        let nif = made_up_nif(number.try_into().unwrap());
        let created = create_company(&mut owner, &nif, DETAILS, "chefe", "Chefe").await;
        let (company, code) = created.unwrap();
        if number <= 40 {
            let pool = postgres.pool_in(&name, APP).await;
            let access = open_fatura_servidor::Access::new(pool, Default::default());
            let access = access.await.unwrap();
            access.join(&code, "rita", made_up("right")).await.unwrap();
            let session = access.sign_in("rita", made_up("right")).await.unwrap();
            cookies.push(cookie_of(company, &session));
            access.close().await;
        }
    }
    let start = Instant::now();
    let server = Connected::start_in(place.clone(), Limits::default(), Screens::default()).await;
    println!("start with {count} companies: {:?}", start.elapsed());
    let start = Instant::now();
    server.companies.look(Patience::Little).await.unwrap();
    println!("look again: {:?}", start.elapsed());
    for _ in 0..3 {
        let ask = asking(
            Uuid::nil(),
            Request::ListSessions,
            Uuid::nil(),
            &Value::Null,
        );
        let start = Instant::now();
        let got = server.send(&with_all(ask, &cookies)).await;
        let took = start.elapsed();
        let answer = got.answers(Request::ListSessions);
        let (items, unanswered) = (&answer["items"], &answer["unanswered"]);
        let length = |it: &Value| it.as_array().unwrap().len();
        println!(
            "{} sessions, {} unanswered: {took:?}",
            length(items),
            length(unanswered)
        );
    }
    // One request in each, when more companies than there are places take turns.
    let start = Instant::now();
    for cookie in &cookies {
        let company = cookie.strip_prefix("__Host-session-").unwrap()[..32]
            .parse()
            .unwrap();
        let ask = asking(company, Request::GetCompany, Uuid::nil(), &Value::Null).cookie(cookie);
        assert_eq!(server.send(&ask).await.status, 200);
    }
    println!("a request in each of 40: {:?}", start.elapsed());
    let ask = asking(
        Uuid::nil(),
        Request::ListSessions,
        Uuid::nil(),
        &Value::Null,
    );
    assert_eq!(server.send(&with_all(ask, &cookies[..1])).await.status, 200);
    let start = Instant::now();
    assert!(server.companies.check_all(LONG).await);
    println!("the daily check: {:?}", start.elapsed());
}

/// The same name in another company is someone else, and has their own places.
#[tokio::test]
async fn nobody_has_fewer_places_because_of_a_name_in_another_company() {
    let limits = Limits {
        person: 1,
        room: SHORT,
        ..Limits::default()
    };
    let two = Two::with(limits).await;
    let ours = two.server.company.id;
    let [here, there] = two.in_both().await;
    let get = |company, cookie: &str| {
        asking(company, Request::GetCompany, Uuid::nil(), &Value::Null).cookie(cookie)
    };
    let draft = asking(ours, Request::SaveDraft, Uuid::from_u128(1), &Value::Null);
    let draft = draft.cookie(&here).with("If-None-Match", "*");
    let mut slow = two.server.connect().await;
    let head = format!("{}Content-Length: 1000\r\n\r\n{{", draft.head());
    slow.write_all(head.as_bytes()).await.unwrap();
    two.server.send_until(&get(ours, &here), 503).await;
    assert_eq!(two.server.send(&get(two.other, &there)).await.status, 200);
}

/// Whatever is only so much, however many companies there are.
#[tokio::test]
async fn the_companies_share_what_is_limited() {
    let two = Two::new().await;
    let companies = &two.server.companies;
    for company in [two.server.company.id, two.other] {
        let services = companies.of(company).await.unwrap();
        assert!(services.access.passwords() == companies.passwords());
    }
    // Looking at many companies, when none of them answers.
    let postgres = &two.server.place.postgres;
    postgres.let_companies_share().await;
    let mut cookies = Vec::new();
    for _ in 0..12 {
        let one = Company::new(postgres, 1).await;
        cookies.push(cookie_of(one.id, &one.ana));
    }
    companies.look_everywhere().await;
    let mut admin = postgres.connect(ADMIN).await;
    let lock = "begin; lock table sessions in access exclusive mode";
    admin.execute(lock).await.unwrap();
    let count = "select count(*) from pg_stat_activity
        where wait_event_type = 'Lock' and usename = 'open_fatura_app'";
    let mut most = 0;
    let watching = async {
        for _ in 0..20 {
            sleep(SHORT).await;
            let waiting: i64 = sqlx::query_scalar(count)
                .fetch_one(&mut admin)
                .await
                .unwrap();
            most = most.max(waiting);
        }
        admin.execute("rollback").await.unwrap();
    };
    let (sessions, ()) = tokio::join!(two.sessions(&cookies), watching);
    assert_eq!(most, 8);
    assert_eq!(sessions["items"].as_array().unwrap().len(), 12);
}

/// Anyone can ask for one, as many times as they want.
#[tokio::test]
async fn a_company_that_nobody_knows_is_not_always_looked_for() {
    let two = Two::new().await;
    let companies = Arc::clone(&two.server.companies);
    let watching = tokio::spawn({
        let companies = Arc::clone(&companies);
        async move { companies.watch(Rhythm::default()).await }
    });
    sleep(Duration::from_millis(5200)).await;
    let before = companies.looks();
    let start = Instant::now();
    for number in 0..20 {
        let nowhere = Uuid::from_u128(number);
        companies.meet(nowhere).await.unwrap();
        let nowhere = companies.of(nowhere).await;
        assert_eq!(nowhere.err(), Some(NoCompany::Unknown));
    }
    assert!(
        start.elapsed() < Duration::from_secs(3),
        "{:?}",
        start.elapsed()
    );
    assert_eq!(companies.looks(), before + 1);
    watching.abort();
}

/// So that connecting to it takes as long as the pool waits.
async fn slow_down(postgres: &common::Server, name: &str, is_slow: bool) {
    let mut admin = postgres.connect_to("postgres", ADMIN).await;
    let limit = if is_slow { 0 } else { -1 };
    let limit = format!("alter database {name} connection limit {limit}");
    admin.execute(AssertSqlSafe(limit)).await.unwrap();
    if is_slow {
        let end = format!(
            "select pg_terminate_backend(pid) from pg_stat_activity where datname = '{name}'"
        );
        admin.execute(AssertSqlSafe(end)).await.unwrap();
    }
}

/// Its people insist, for longer than it takes to give up. Nothing stops for the others, and no place gets lost.
#[tokio::test]
async fn many_requests_to_a_slow_company_stop_nobody_else() {
    let two = Two::new().await;
    let ours = two.server.company.id;
    let name = format!("open_fatura_{:032x}", 1);
    slow_down(&two.server.place.postgres, &name, true).await;
    let cookie = made_up_cookie(two.other);
    let get = asking(two.other, Request::GetCompany, Uuid::nil(), &Value::Null).cookie(&cookie);
    let body = json!({"login": "rita", "password": made_up("other")});
    let sign_in = asking(two.other, Request::SignIn, Uuid::nil(), &body);
    let by_nif = json!({"nif": OTHER_NIF, "login": "rita", "password": made_up("other")});
    let by_nif = asking(Uuid::nil(), Request::SignInByNif, Uuid::nil(), &by_nif);
    let mut asked = tokio::task::JoinSet::new();
    let mut ask_many = |ask: &Asking, times: usize| {
        for _ in 0..times {
            let (address, bytes) = (two.server.address, ask.bytes());
            asked.spawn(async move {
                let mut connection = TcpStream::connect(address).await.unwrap();
                connection.write_all(&bytes).await.unwrap();
                read_all(&mut connection).await.remove(0).status
            });
        }
    };
    // As many as there are places for everyone, all at once.
    ask_many(&get, 70);
    sleep(4 * SHORT).await;
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(8) {
        ask_many(&get, 4);
        ask_many(&sign_in, 1);
        ask_many(&by_nif, 1);
        let healthy = Instant::now();
        let ask = asking(ours, Request::GetCompany, Uuid::nil(), &Value::Null);
        let got = two
            .server
            .send(&ask.signed_in(&two.server.company.ana))
            .await;
        assert_eq!(got.status, 200);
        assert!(
            healthy.elapsed() < Duration::from_secs(2),
            "{:?}",
            healthy.elapsed()
        );
        sleep(3 * SHORT).await;
    }
    for status in asked.join_all().await {
        assert!([401, 503].contains(&status), "{status}");
    }
    let companies = &two.server.companies;
    assert!(companies.free_rooms() >= 7, "{}", companies.free_rooms());
    slow_down(&two.server.place.postgres, &name, false).await;
    companies.look(Patience::Little).await.unwrap();
    let got = two.sign_in(two.other, made_up("other"), &[]).await;
    assert_eq!(got.status, 200);
}

/// `create-company` can stop halfway, and the next one uses the same database.
#[tokio::test]
async fn a_company_created_in_an_empty_database_is_found() {
    let two = Two::new().await;
    let postgres = &two.server.place.postgres;
    let name = format!("open_fatura_{:032x}", 3);
    postgres.another_database(&name).await;
    let companies = &two.server.companies;
    companies.look(Patience::Little).await.unwrap();
    let mut owner = postgres.connect_to(&name, OWNER).await;
    let created = create_company(&mut owner, THIRD_NIF, DETAILS, "chefe", "Chefe").await;
    let (company, _) = created.unwrap();
    companies.look(Patience::Little).await.unwrap();
    assert!(companies.of(company).await.is_ok());
}

/// Someone locks something in one of them, and forgets it. The others are still checked, and only once.
#[tokio::test]
async fn a_company_that_is_locked_does_not_hold_the_check() {
    let two = Two::new().await;
    let name = format!("open_fatura_{:032x}", 1);
    let mut inside = two.server.place.postgres.connect_to(&name, ADMIN).await;
    let lock = "begin; lock table companies in access exclusive mode";
    inside.execute(lock).await.unwrap();
    let companies = Arc::clone(&two.server.companies);
    let rhythm = Rhythm {
        lock: 10 * SHORT,
        // Postgres is there, so this isn't what ends it.
        pulse: LONG,
        look: SHORT,
        soon: LONG,
        ..Rhythm::default()
    };
    let watching = tokio::spawn({
        let companies = Arc::clone(&companies);
        async move { companies.watch(rhythm).await }
    });
    let start = Instant::now();
    while companies.due() > 0 {
        assert!(start.elapsed() < LONG, "it's still waiting");
        sleep(SHORT).await;
    }
    inside.execute("rollback").await.unwrap();
    // Looking meanwhile doesn't make anyone check them again.
    companies.look_everywhere().await;
    assert_eq!(companies.due(), 0);
    watching.abort();
}

/// Someone locks what says whose a database is, and anyone asks for companies that they made up.
#[tokio::test]
async fn made_up_companies_stop_nobody() {
    let two = Two::new().await;
    let name = format!("open_fatura_{:032x}", 3);
    two.server.place.postgres.another_database(&name).await;
    let mut inside = two.server.place.postgres.connect_to(&name, ADMIN).await;
    inside
        .execute("begin; lock table companies in access exclusive mode")
        .await
        .unwrap();
    let companies = Arc::clone(&two.server.companies);
    let watching = tokio::spawn(async move { companies.watch(Rhythm::default()).await });
    // So long after the last look that each one waits for another.
    sleep(Duration::from_millis(5200)).await;
    let mut asked = tokio::task::JoinSet::new();
    for round in 0..15_u128 {
        for number in 0..20 {
            let made_up = Uuid::from_u128(round * 100 + number);
            let cookie = made_up_cookie(made_up);
            let get = asking(made_up, Request::GetCompany, Uuid::nil(), &Value::Null);
            let (address, bytes) = (two.server.address, get.cookie(&cookie).bytes());
            asked.spawn(async move {
                let mut connection = TcpStream::connect(address).await.unwrap();
                connection.write_all(&bytes).await.unwrap();
                read_all(&mut connection).await.remove(0).status
            });
        }
        sleep(4 * SHORT).await;
        let healthy = Instant::now();
        let ours = two.server.company.id;
        let ask = asking(ours, Request::GetCompany, Uuid::nil(), &Value::Null);
        let got = two
            .server
            .send(&ask.signed_in(&two.server.company.ana))
            .await;
        assert_eq!(got.status, 200);
        assert!(
            healthy.elapsed() < Duration::from_secs(1),
            "{:?}",
            healthy.elapsed()
        );
    }
    // Only some of them wait for the look, and the others are told to ask again.
    let refused = asked
        .join_all()
        .await
        .iter()
        .filter(|it| **it == 503)
        .count();
    assert!(refused > 100, "{refused}");
    watching.abort();
}

/// Someone sees where they are signed in, again and again, and one of the companies is slow.
#[tokio::test]
async fn a_list_with_a_slow_company_stops_nobody() {
    let two = Two::new().await;
    let both = two.in_both().await;
    let name = format!("open_fatura_{:032x}", 1);
    slow_down(&two.server.place.postgres, &name, true).await;
    let list = asking(
        Uuid::nil(),
        Request::ListSessions,
        Uuid::nil(),
        &Value::Null,
    );
    let list = with_all(list, &both).bytes();
    let mut asked = tokio::task::JoinSet::new();
    for _ in 0..40 {
        let (address, bytes) = (two.server.address, list.clone());
        asked.spawn(async move {
            let mut connection = TcpStream::connect(address).await.unwrap();
            connection.write_all(&bytes).await.unwrap();
            read_all(&mut connection).await.remove(0).status
        });
    }
    sleep(5 * SHORT).await;
    let start = Instant::now();
    let got = two
        .sign_in_by_nif("599999993", &two.login, made_up("right"))
        .await;
    assert_eq!(got.status, 200);
    let ours = asking(
        two.server.company.id,
        Request::GetCompany,
        Uuid::nil(),
        &Value::Null,
    );
    let got = two
        .server
        .send(&ours.signed_in(&two.server.company.ana))
        .await;
    assert_eq!(got.status, 200);
    assert!(
        start.elapsed() < Duration::from_secs(2),
        "{:?}",
        start.elapsed()
    );
    asked.join_all().await;
}

/// The machine of Postgres disappears just after connecting. When it comes back, so does everything else.
#[tokio::test]
async fn a_machine_that_disappears_halfway_takes_no_place() {
    let place = Place::new().await;
    let company = Company::new(&place.postgres, 1).await;
    let (address, cut) = another_machine(place.postgres.folder()).await;
    let variables = [("OPEN_FATURA_DATABASE".into(), address.into())];
    let outside = Outside {
        database: crate::config::Database::read(variables).unwrap(),
        ..place.outside.clone()
    };
    let companies = Companies::open(&outside, common::producer()).await.unwrap();
    let companies = Arc::new(companies);
    // It answers when connecting, and then waits for a lock, which is when the machine goes away.
    let mut admin = place.postgres.connect(ADMIN).await;
    admin
        .execute("begin; lock table pg_catalog.pg_auth_members in access exclusive mode")
        .await
        .unwrap();
    let opening = {
        let companies = Arc::clone(&companies);
        tokio::spawn(async move { companies.of(company.id).await.is_ok() })
    };
    sleep(5 * SHORT).await;
    cut.send(true).unwrap();
    admin.execute("rollback").await.unwrap();
    assert!(!opening.await.unwrap());
    let look = timeout(Duration::from_secs(60), companies.look(Patience::None));
    assert!(look.await.unwrap().is_err());
    cut.send(false).unwrap();
    let start = Instant::now();
    while companies.look(Patience::None).await.is_err() || companies.of(company.id).await.is_err() {
        assert!(
            start.elapsed() < Duration::from_secs(40),
            "it never came back"
        );
        sleep(SHORT).await;
    }
    assert_eq!(companies.free_rooms(), 8);
}

/// Postgres has no more connections for a moment. Whoever is working goes on with the ones that are open.
#[tokio::test]
async fn a_company_that_works_is_not_closed_for_a_moment() {
    let two = Two::new().await;
    let postgres = &two.server.place.postgres;
    let companies = &two.server.companies;
    let held = companies.of(two.other).await.unwrap();
    let mut admin = postgres.connect_to("postgres", ADMIN).await;
    let name = format!("open_fatura_{:032x}", 1);
    let limit = format!("alter database {name} connection limit 0");
    admin.execute(AssertSqlSafe(limit)).await.unwrap();
    companies.doubt(two.other);
    companies.look(Patience::None).await.unwrap();
    assert!(companies.of(two.other).await.is_ok());
    assert!(
        held.access
            .sign_in("nobody", made_up("other"))
            .await
            .is_err()
    );
    // Without any that answers, whoever asks would only wait. It says so at once.
    slow_down(postgres, &name, true).await;
    companies.doubt(two.other);
    companies.look(Patience::None).await.unwrap();
    let start = Instant::now();
    assert_eq!(
        companies.of(two.other).await.err(),
        Some(NoCompany::Unavailable)
    );
    assert!(
        start.elapsed() < Duration::from_secs(1),
        "{:?}",
        start.elapsed()
    );
    // One that can't take connections any more is closed, also with some open.
    let close = format!("alter database {name} allow_connections false connection limit -1");
    admin.execute(AssertSqlSafe(close)).await.unwrap();
    companies.look(Patience::None).await.unwrap();
    assert_eq!(companies.of(two.other).await.err(), Some(NoCompany::Broken));
}

/// Postgres answers, and disappears as soon as someone asks which databases there are.
#[tokio::test]
async fn a_look_that_nobody_answers_ends() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let place = Place::new().await;
    Company::new(&place.postgres, 1).await;
    let socket = place.postgres.folder().join(".s.PGSQL.5432");
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("postgres://{}/open_fatura", listener.local_addr().unwrap());
    let is_silent = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let silent = Arc::clone(&is_silent);
    tokio::spawn(async move {
        loop {
            let (near, _) = listener.accept().await.unwrap();
            let far = tokio::net::UnixStream::connect(&socket).await.unwrap();
            let silent = Arc::clone(&silent);
            tokio::spawn(async move {
                let (mut from_us, mut to_us) = near.into_split();
                let (mut from_postgres, mut to_postgres) = far.into_split();
                tokio::spawn(async move { tokio::io::copy(&mut from_postgres, &mut to_us).await });
                let mut part = vec![0; 64 * 1024];
                while let Ok(length @ 1..) = from_us.read(&mut part).await {
                    let asks = part[..length].windows(11).any(|it| it == b"pg_database");
                    if asks && silent.load(std::sync::atomic::Ordering::Relaxed) {
                        std::future::pending::<()>().await;
                    }
                    if to_postgres.write_all(&part[..length]).await.is_err() {
                        break;
                    }
                }
            });
        }
    });
    let variables = [("OPEN_FATURA_DATABASE".into(), address.into())];
    let outside = Outside {
        database: crate::config::Database::read(variables).unwrap(),
        ..place.outside.clone()
    };
    let companies = Companies::open(&outside, common::producer()).await.unwrap();
    is_silent.store(true, std::sync::atomic::Ordering::Relaxed);
    let look = timeout(LONG, companies.look(Patience::None)).await;
    assert!(look.unwrap().is_err());
    is_silent.store(false, std::sync::atomic::Ordering::Relaxed);
    companies.look(Patience::None).await.unwrap();
}

/// The program before this one still has its connections. Nobody hears that asking again doesn't help.
#[tokio::test]
async fn a_full_database_when_the_program_starts_is_only_busy() {
    let two = Two::new().await;
    let postgres = &two.server.place.postgres;
    let name = format!("open_fatura_{:032x}", 1);
    slow_down(postgres, &name, true).await;
    let outside = &two.server.place.outside;
    let companies = Companies::open(outside, common::producer()).await.unwrap();
    assert!(companies.of(two.server.company.id).await.is_ok());
    assert_eq!(
        companies.of(two.other).await.err(),
        Some(NoCompany::Unavailable)
    );
    slow_down(postgres, &name, false).await;
    companies.look(Patience::None).await.unwrap();
    assert!(companies.of(two.other).await.is_ok());
}

/// Someone deleted a database while the program was stopped. Nothing in Postgres can say it.
#[tokio::test]
async fn a_company_that_disappeared_is_missed() {
    let two = Two::new().await;
    let ours = two.server.company.id;
    let list = two.server.place.postgres.folder().join("empresas");
    let outside = Outside {
        companies: Some(list.clone()),
        ..two.server.place.outside.clone()
    };
    let start = async || {
        let companies = Companies::open(&outside, common::producer()).await;
        companies.unwrap()
    };
    let of = |ids: &[Uuid]| BTreeSet::from_iter(ids.iter().copied());
    // Nobody counts without the file, and everyone works.
    let companies = start().await;
    assert!(companies.counted().not_counted.is_some());
    assert!(companies.of(ours).await.is_ok());
    companies.close().await;

    // One that nobody wrote down.
    crate::listed::add(&list, two.other).unwrap();
    let companies = start().await;
    let count = companies.counted();
    assert_eq!((count.lost, count.not_listed), (of(&[]), of(&[ours])));
    assert_eq!(count.not_counted, None);
    crate::listed::add(&list, ours).unwrap();
    companies.look(Patience::None).await.unwrap();
    let count = companies.counted();
    assert_eq!((count.lost, count.not_listed), (of(&[]), of(&[])));
    companies.close().await;

    let mut admin = two.close_the_other().await;
    let name = format!("open_fatura_{:032x}", 1);
    let away = format!("alter database {name} rename to kept");
    admin.execute(AssertSqlSafe(away)).await.unwrap();
    let companies = start().await;
    assert_eq!(companies.counted().lost, of(&[two.other]));
    // Not a wrong password. Of one that never was here, nobody says anything.
    companies.meet(two.other).await.unwrap();
    assert_eq!(companies.of(two.other).await.err(), Some(NoCompany::Broken));
    let nobody = Uuid::from_u128(7);
    assert_eq!(companies.of(nobody).await.err(), Some(NoCompany::Unknown));
    assert_eq!(companies.with_nif(OTHER_NIF), None);
    assert!(companies.of(ours).await.is_ok());

    // Half a file doesn't make anyone forget it.
    let whole = fs::read_to_string(&list).unwrap();
    fs::write(&list, &whole[..20]).unwrap();
    companies.look(Patience::None).await.unwrap();
    assert_eq!(companies.counted().lost, of(&[two.other]));
    assert!(companies.counted().not_counted.is_some());

    let back = format!("alter database kept rename to {name}");
    admin.execute(AssertSqlSafe(back)).await.unwrap();
    let open = format!("alter database {name} allow_connections true");
    admin.execute(AssertSqlSafe(open)).await.unwrap();
    companies.look(Patience::None).await.unwrap();
    // Also while nobody can read the file.
    assert_eq!(companies.counted().lost, of(&[]));
    assert!(companies.of(two.other).await.is_ok());
    fs::write(&list, whole).unwrap();
    companies.look(Patience::None).await.unwrap();
    assert_eq!(companies.counted().not_counted, None);
}

/// With only one company, the reason why the program doesn't start is all that anyone sees.
#[tokio::test]
async fn nobody_is_told_to_create_a_missing_company_again() {
    let place = Place::new().await;
    let company = Company::new(&place.postgres, 1).await;
    let list = place.postgres.folder().join("empresas");
    crate::listed::add(&list, company.id).unwrap();
    let mut admin = place.postgres.connect_to("postgres", ADMIN).await;
    let away =
        "select pg_terminate_backend(pid) from pg_stat_activity where datname = 'open_fatura'";
    admin.execute(away).await.unwrap();
    admin
        .execute("alter database open_fatura rename to kept")
        .await
        .unwrap();
    let outside = Outside {
        companies: Some(list),
        ..place.outside.clone()
    };
    let refused = Companies::open(&outside, common::producer()).await;
    let reason = refused.err().unwrap();
    assert!(reason.contains(&company.id.to_string()), "{reason}");
    assert!(!reason.contains("create-company"), "{reason}");
    // Nobody knows which ones are missing.
    fs::write(outside.companies.as_ref().unwrap(), "0123").unwrap();
    let refused = Companies::open(&outside, common::producer()).await;
    let reason = refused.err().unwrap();
    assert!(
        reason.contains("linha 1") && reason.contains("não as crie outra vez"),
        "{reason}"
    );
}

/// A file that only answers when someone writes in it, as in a disk that stopped.
fn stuck_file(folder: &std::path::Path) -> std::path::PathBuf {
    let path = folder.join("stuck");
    let made = std::process::Command::new("mkfifo").arg(&path).status();
    assert!(made.unwrap().success());
    path
}

#[tokio::test]
async fn a_list_that_does_not_answer_stops_nobody() {
    let two = Two::new().await;
    let list = stuck_file(two.server.place.postgres.folder());
    let outside = Outside {
        companies: Some(list.clone()),
        ..two.server.place.outside.clone()
    };
    let opening = Companies::open(&outside, common::producer());
    let companies = timeout(LONG, opening).await.unwrap().unwrap();
    assert!(companies.counted().not_counted.is_some());
    // The first one still waits, and nobody waits behind it.
    let start = Instant::now();
    companies.look(Patience::None).await.unwrap();
    assert!(
        start.elapsed() < Duration::from_secs(4),
        "{:?}",
        start.elapsed()
    );
    assert!(companies.of(two.server.company.id).await.is_ok());
    // It lets go of the thread.
    fs::write(&list, "").unwrap();
}

/// It's written down after it has a database, so whoever looks reads the file first.
#[tokio::test]
async fn a_company_created_meanwhile_is_not_missing() {
    let two = Two::new().await;
    let folder = two.server.place.postgres.folder().to_path_buf();
    let mut admin = two.close_the_other().await;
    let name = format!("open_fatura_{:032x}", 1);
    let rename = format!("alter database {name} rename to later");
    admin.execute(AssertSqlSafe(rename)).await.unwrap();
    let list = stuck_file(&folder);
    let outside = Outside {
        companies: Some(list.clone()),
        ..two.server.place.outside.clone()
    };
    let opening = tokio::spawn(async move {
        let companies = Companies::open(&outside, common::producer()).await;
        companies.unwrap()
    });
    sleep(5 * SHORT).await;
    let create = format!("alter database later rename to {name}");
    admin.execute(AssertSqlSafe(create)).await.unwrap();
    let open = format!("alter database {name} allow_connections true");
    admin.execute(AssertSqlSafe(open)).await.unwrap();
    fs::write(&list, format!("{}\n{}\n", two.server.company.id, two.other)).unwrap();
    let count = opening.await.unwrap().counted();
    assert_eq!(count, Default::default());
}

/// Whoever works there doesn't see it disappear, and keeps the session for when it comes back.
#[tokio::test]
async fn a_missing_company_does_not_leave_the_list_of_sessions() {
    let two = Two::new().await;
    let list = two.server.place.postgres.folder().join("empresas");
    for company in [two.server.company.id, two.other] {
        crate::listed::add(&list, company).unwrap();
    }
    let mut admin = two.close_the_other().await;
    let name = format!("open_fatura_{:032x}", 1);
    let away = format!("alter database {name} rename to kept");
    admin.execute(AssertSqlSafe(away)).await.unwrap();
    let outside = Outside {
        companies: Some(list),
        ..two.server.place.outside.clone()
    };
    let companies = Companies::open(&outside, common::producer()).await.unwrap();
    let ask = async |company| companies.glance(company, async |_| Ok(())).await;
    use crate::companies::Glance;
    assert!(matches!(ask(two.other).await, Glance::Silent));
    assert!(matches!(ask(Uuid::from_u128(7)).await, Glance::Unknown));
}

/// An old copy, put back with the program running, only says the identifier. The company still has the same NIF.
#[tokio::test]
async fn an_old_copy_does_not_make_anyone_forget_a_nif() {
    let two = Two::new().await;
    let companies = &two.server.companies;
    assert_eq!(companies.with_nif(OTHER_NIF), Some(two.other));
    let name = format!("open_fatura_{:032x}", 1);
    let mut admin = two.server.place.postgres.connect_to(&name, ADMIN).await;
    admin.execute("drop function company_here").await.unwrap();
    companies.doubt(two.other);
    companies.look(Patience::None).await.unwrap();
    assert_eq!(companies.with_nif(OTHER_NIF), Some(two.other));
}

/// A database that is wrong and says no company could be the one that is missing. Nobody puts back a copy before that.
#[tokio::test]
async fn a_wrong_database_without_a_company_could_be_the_missing_one() {
    let two = Two::new().await;
    let list = two.server.place.postgres.folder().join("empresas");
    for company in [two.server.company.id, two.other] {
        crate::listed::add(&list, company).unwrap();
    }
    let name = format!("open_fatura_{:032x}", 1);
    let mut admin = two.server.place.postgres.connect_to(&name, ADMIN).await;
    // Its company is gone, and the documents stay.
    let lose = "set session_replication_role = replica; delete from companies";
    admin.execute(lose).await.unwrap();
    let outside = Outside {
        companies: Some(list),
        ..two.server.place.outside.clone()
    };
    let companies = Companies::open(&outside, common::producer()).await.unwrap();
    let count = companies.counted();
    assert_eq!(count.lost, BTreeSet::from([two.other]));
    assert!(count.is_there_unread());
}
