// SPDX-License-Identifier: AGPL-3.0-or-later
//! An administrator manages the people and the data of a company.

use super::drafting::{alone, lose, since};
use super::*;
use open_fatura_servidor_contract::FieldCode;

const ABOUT_PEOPLE: [Request; 9] = [
    Request::ListPeople,
    Request::InvitePerson,
    Request::WithdrawInvitation,
    Request::ChangePerson,
    Request::RemovePerson,
    Request::OfferRecovery,
    Request::RequireNewPassword,
    Request::ChangeCompany,
    Request::ReviewRates,
];

fn invited(user_code: &str, name: &str, role: &str) -> Value {
    json!({"user_code": user_code, "name": name, "role": role})
}

fn is_now(name: &str, role: &str) -> Value {
    json!({"name": name, "role": role})
}

fn text(value: &Value) -> &str {
    value.as_str().unwrap()
}

fn id_of(value: &Value) -> Uuid {
    text(&value["id"]).parse().unwrap()
}

impl Browser<'_> {
    async fn change_person(&self, id: Uuid, revision: i64, body: &Value) -> Got {
        let asking = self.asking(Request::ChangePerson, id, body);
        let got = self.server.send(&since(asking, Some(revision))).await;
        got.answers(Request::ChangePerson);
        got
    }

    async fn change_company(&self, revision: i64, body: &Value) -> Got {
        let asking = self.asking(Request::ChangeCompany, Uuid::nil(), body);
        let got = self.server.send(&since(asking, Some(revision))).await;
        got.answers(Request::ChangeCompany);
        got
    }

    async fn remove_person(&self, id: Uuid, revision: i64) -> Got {
        let asking = self.asking(Request::RemovePerson, id, &Value::Null);
        let got = self.server.send(&since(asking, Some(revision))).await;
        got.answers(Request::RemovePerson);
        got
    }

    /// Without a body, and for one person or one invitation.
    async fn about(&mut self, request: Request, id: Uuid) -> Got {
        self.ask_about(request, id, Value::Null).await
    }

    /// The code that an administrator hands over.
    async fn new_code(&mut self, request: Request, id: Uuid, body: Value) -> String {
        let got = self.ask_about(request, id, body).await;
        assert_eq!(got.status, 200, "{request:?}");
        text(&got.answers(request)["code"]).into()
    }

    async fn invite(&mut self, user_code: &str, role: &str) -> String {
        let body = invited(user_code, "Pessoa", role);
        self.new_code(Request::InvitePerson, Uuid::nil(), body)
            .await
    }

    async fn people(&mut self) -> Value {
        self.gets(Request::ListPeople, Uuid::nil()).await
    }

    /// One of the people, by user code.
    async fn person(&mut self, user_code: &str) -> Value {
        let people = self.people().await;
        let mut items = people["items"].as_array().unwrap().iter();
        let person = items.find(|it| it["user_code"] == user_code);
        person.unwrap().clone()
    }
}

/// Someone new, who already signed in.
async fn comes_in<'a>(
    server: &'a Connected,
    code: &str,
    user_code: &str,
) -> (Browser<'a>, String, Uuid) {
    let login = name(user_code);
    let mut browser = Browser::new(server);
    let got = browser.redeem(join(code, &login, made_up("right"))).await;
    assert_eq!(got.status, 200);
    let got = browser.sign_in(&login, made_up("right")).await;
    assert_eq!(got.status, 200);
    let id = user(server, user_code).await;
    (browser, login, id)
}

/// Everything that an administrator does with one person, and what that person sees each time.
#[tokio::test]
async fn a_person_from_the_invitation_until_they_leave() {
    let server = Connected::usual().await;
    let mut chefe = Browser::with(&server, &server.company.chefe);
    let (right, other) = (made_up("right"), made_up("other"));
    let body = invited("rita", "Rita Exemplo", "member");
    let got = chefe.ask(Request::InvitePerson, body).await;
    let new = got.answers(Request::InvitePerson);
    let code = text(&new["code"]);
    let people = chefe.people().await;
    let waiting = &people["invitations"][0];
    assert_eq!(people["invitations"].as_array().unwrap().len(), 1);
    assert_eq!(
        *waiting,
        json!({
            "id": waiting["id"], "user_code": "rita", "name": "Rita Exemplo", "role": "member",
            "ends_at": new["ends_at"],
        })
    );
    // Nobody can read the code again.
    assert!(!people.to_string().contains(code));

    let (mut rita, login, id) = comes_in(&server, code, "rita").await;
    let people = chefe.people().await;
    assert_eq!(people["invitations"], json!([]));
    let there = chefe.person("rita").await;
    assert_eq!(
        there,
        json!({
            "id": id, "revision": 1, "user_code": "rita", "name": "Rita Exemplo", "role": "member",
            "has_left": false, "can_sign_in": true, "joined_at": there["joined_at"],
            "invited_by": "chefe",
        })
    );
    // The invitation works for 72 hours, so she came in after it was made.
    let invited_at = new["ends_at"].as_i64().unwrap() - 72 * 3600;
    let joined_at = there["joined_at"].as_i64().unwrap();
    assert!((invited_at..invited_at + 3600).contains(&joined_at));
    // The name to sign in with is only hers.
    assert!(!people.to_string().contains(&login));
    let got = rita.about(Request::ListPeople, Uuid::nil()).await;
    got.refuses(Request::ListPeople, Code::NotAllowed);

    // It counts at once, with the session that was already open.
    let got = chefe.change_person(id, 1, &is_now("Rita", "admin")).await;
    assert_eq!(got.answers(Request::ChangePerson), json!({"revision": 2}));
    assert_eq!(rita.person("rita").await["name"], json!("Rita"));
    let got = chefe.change_person(id, 2, &is_now("Rita", "reader")).await;
    assert_eq!(got.status, 200);
    let session = rita.get_session().await.answers(Request::GetSession);
    assert_eq!(session["membership"]["role"], json!("reader"));
    let customer = server.example(Request::SaveCustomer);
    let customer = customer.cookie(rita.cookie.as_ref().unwrap());
    let got = server.send(&customer).await;
    got.refuses(Request::SaveCustomer, Code::NotAllowed);

    // She forgot the password. Nothing ends until she uses the code.
    let code = chefe
        .new_code(Request::OfferRecovery, id, Value::Null)
        .await;
    assert_eq!(rita.get_session().await.status, 200);
    let got = rita
        .redeem(json!({"action": "recover", "code": code, "password": other}))
        .await;
    assert_eq!(got.answers(Request::RedeemCode), json!({"login": login}));
    let got = rita.get_session().await;
    got.refuses(Request::GetSession, Code::SignedOut);
    let got = rita.sign_in(&login, right).await;
    got.refuses(Request::SignIn, Code::WrongCredentials);
    assert_eq!(rita.sign_in(&login, other).await.status, 200);

    // The time to change it came.
    let got = chefe.about(Request::RequireNewPassword, id).await;
    assert_eq!(got.status, 204);
    let got = rita.get_session().await;
    got.refuses(Request::GetSession, Code::SignedOut);
    let session = rita.sign_in(&login, other).await.answers(Request::SignIn);
    assert_eq!(session["must_change_password"], json!(true));
    let got = rita.about(Request::GetCompany, Uuid::nil()).await;
    got.refuses(Request::GetCompany, Code::MustChangePassword);
    assert_eq!(rita.change_password(other, right).await.status, 200);
    let got = rita.about(Request::GetCompany, Uuid::nil()).await;
    assert_eq!(got.status, 200);

    // She leaves, and there is nothing left here for her.
    let got = chefe.remove_person(id, 3).await;
    assert_eq!(got.status, 204);
    let got = rita.about(Request::GetCompany, Uuid::nil()).await;
    got.refuses(Request::GetCompany, Code::NotFound);
    let got = rita.get_session().await;
    got.refuses(Request::GetSession, Code::SignedOut);
    let got = rita.sign_in(&login, right).await;
    got.refuses(Request::SignIn, Code::WrongCredentials);
    let got = rita.about(Request::GetCompany, Uuid::nil()).await;
    got.refuses(Request::GetCompany, Code::NotFound);

    // Whoever leaves stays in the list, and so does the user code.
    let left = chefe.person("rita").await;
    assert_eq!(
        (&left["has_left"], &left["can_sign_in"]),
        (&json!(true), &json!(false))
    );
    let body = invited("RITA", "Outra", "member");
    let got = chefe.ask(Request::InvitePerson, body).await;
    got.refuses(Request::InvitePerson, Code::UserCodeTaken);
    // Coming back with another code, she keeps the one she had.
    let code = chefe.invite("rita2", "member").await;
    // Someone else can't take her place. She gets it right in the last attempt, and the code still works.
    for _ in 0..4 {
        let got = rita.redeem(join(&code, &login, other)).await;
        got.refuses(Request::RedeemCode, Code::LoginTaken);
    }
    let got = rita.redeem(join(&code, &login, right)).await;
    assert_eq!(got.answers(Request::RedeemCode), json!({"login": login}));
    assert_eq!(rita.sign_in(&login, right).await.status, 200);
    let session = rita.get_session().await.answers(Request::GetSession);
    assert_eq!(session["membership"]["user_code"], json!("rita"));
    // Someone who left before choosing another password, as they were asked to, hears what is missing.
    let revision = chefe.person("rita").await["revision"].as_i64().unwrap();
    let got = chefe.about(Request::RequireNewPassword, id).await;
    assert_eq!(got.status, 204);
    assert_eq!(chefe.remove_person(id, revision).await.status, 204);
    let code = chefe.invite("rita4", "member").await;
    let got = rita.redeem(join(&code, &login, right)).await;
    got.refuses(Request::RedeemCode, Code::MustChangePassword);
    rita.sign_in(&login, right).await;
    assert_eq!(rita.change_password(right, other).await.status, 200);
    let got = rita.redeem(join(&code, &login, other)).await;
    assert_eq!(got.status, 200);
    let right = other;
    // Whoever is here already doesn't use another one.
    let code = chefe.invite("rita3", "member").await;
    let got = rita.redeem(join(&code, &login, right)).await;
    got.refuses(Request::RedeemCode, Code::LoginTaken);
}

/// Whatever the two do, and whoever gets there first.
#[tokio::test]
async fn two_administrators_who_leave_at_the_same_time() {
    let leave = Request::RemovePerson;
    let step_down = Request::ChangePerson;
    let server = alone().await;
    let mut admin = server.place.postgres.connect(ADMIN).await;
    let mut busy = server.place.postgres.connect(ADMIN).await;
    let mut chefe = Browser::with(&server, &server.company.chefe);
    for (round, doing) in [[leave, leave], [step_down, step_down], [leave, step_down]]
        .into_iter()
        .enumerate()
    {
        // Two who are only for this round, after which nobody else is an administrator.
        let mut people = Vec::new();
        for which in ["a", "b"] {
            let user_code = format!("{which}{round}");
            let code = chefe.invite(&user_code, "admin").await;
            people.push(comes_in(&server, &code, &user_code).await);
        }
        let me = server.company.admin;
        let mine = chefe.person("chefe").await["revision"].as_i64().unwrap();
        let body = is_now("Chefe", "member");
        assert_eq!(chefe.change_person(me, mine, &body).await.status, 200);

        let asking = |index: usize| {
            let (browser, _, id) = &people[index];
            let body = match doing[index] {
                Request::ChangePerson => is_now("Pessoa", "member"),
                _ => Value::Null,
            };
            let asking = browser.asking(doing[index], *id, &body);
            match doing[index] {
                Request::ChangePerson | Request::RemovePerson => since(asking, Some(1)),
                _ => asking,
            }
        };
        let (first, second) = (asking(0), asking(1));
        busy.execute("begin; select from companies for update")
            .await
            .unwrap();
        let both_wait = async {
            // The second one can wait for the first one, and not for this lock.
            let waiting = "select count(*) from pg_stat_activity
                where wait_event_type = 'Lock' and usename = 'open_fatura_app'";
            let limit = Instant::now() + LONG;
            loop {
                let many: i64 = sqlx::query_scalar(waiting)
                    .fetch_one(&mut admin)
                    .await
                    .unwrap();
                if many == 2 {
                    break;
                }
                assert!(Instant::now() < limit, "they don't wait");
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            busy.execute("rollback").await.unwrap();
        };
        let (first, second, ()) =
            tokio::join!(server.send(&first), server.send(&second), both_wait);
        let mut done = 0;
        for (got, request) in [(first, doing[0]), (second, doing[1])] {
            got.answers(request);
            if got.status < 300 {
                done += 1;
            } else {
                got.refuses(request, Code::LastAdministrator);
            }
        }
        assert_eq!(done, 1, "{doing:?}");

        // The one who stayed can still do everything, such as giving the role back.
        let mut stayed = None;
        for (mut browser, _, _) in people {
            let got = browser.about(Request::ListPeople, Uuid::nil()).await;
            if got.status == 200 {
                stayed = Some(browser);
            }
        }
        let stayed = stayed.unwrap();
        let body = is_now("Chefe", "admin");
        let got = stayed.change_person(me, mine + 1, &body).await;
        assert_eq!(got.status, 200);
        // Then the ones of this round go, so that the next one starts alone.
        for which in ["a", "b"] {
            let person = chefe.person(&format!("{which}{round}")).await;
            let revision = person["revision"].as_i64().unwrap();
            let got = chefe.remove_person(id_of(&person), revision).await;
            assert_eq!(got.status, 204);
        }
    }
}

/// Nobody reads the first answer, and docs/contrato.md says that asking again is enough.
#[tokio::test]
async fn an_answer_about_people_that_was_lost_is_asked_again() {
    let server = Connected::usual().await;
    let mut chefe = Browser::with(&server, &server.company.chefe);
    let body = invited("rita", "Pessoa", "member");
    let nobody = Uuid::nil();
    lose(&server, &chefe.asking(Request::InvitePerson, nobody, &body)).await;
    let first = chefe.invite("rita", "member").await;
    let code = chefe.invite("rita", "member").await;
    let people = chefe.people().await;
    assert_eq!(people["invitations"].as_array().unwrap().len(), 1);
    // Only the last one works.
    let got = chefe.ask(Request::AboutCode, json!({"code": first})).await;
    got.refuses(Request::AboutCode, Code::InvalidCode);
    let (_, login, rita) = comes_in(&server, &code, "rita").await;

    let first = chefe
        .new_code(Request::OfferRecovery, rita, Value::Null)
        .await;
    let code = chefe
        .new_code(Request::OfferRecovery, rita, Value::Null)
        .await;
    let got = chefe.ask(Request::AboutCode, json!({"code": first})).await;
    got.refuses(Request::AboutCode, Code::InvalidCode);
    let got = chefe.ask(Request::AboutCode, json!({"code": code})).await;
    assert_eq!(got.status, 200);

    let body = is_now("Rita", "reader");
    let asking = chefe.asking(Request::ChangePerson, rita, &body);
    lose(&server, &since(asking, Some(1))).await;
    let got = chefe.change_person(rita, 1, &body).await;
    assert_eq!(got.answers(Request::ChangePerson), json!({"revision": 2}));
    let body = moved();
    let asking = chefe.asking(Request::ChangeCompany, nobody, &body);
    lose(&server, &since(asking, Some(1))).await;
    let got = chefe.change_company(1, &body).await;
    assert_eq!(got.answers(Request::ChangeCompany), json!({"revision": 2}));

    chefe.invite("rui", "member").await;
    let invitation = id_of(&chefe.people().await["invitations"][0]);
    for (request, id) in [
        (Request::WithdrawInvitation, invitation),
        (Request::RequireNewPassword, rita),
    ] {
        lose(&server, &chefe.asking(request, id, &Value::Null)).await;
        assert_eq!(chefe.about(request, id).await.status, 204, "{request:?}");
    }
    let asking = chefe.asking(Request::RemovePerson, rita, &Value::Null);
    let remove = since(asking, Some(2));
    lose(&server, &remove).await;
    assert_eq!(chefe.remove_person(rita, 2).await.status, 204);
    // She comes back, and the same request gets here once more.
    let code = chefe.invite("rita2", "member").await;
    let mut browser = Browser::new(&server);
    let (right, other) = (made_up("right"), made_up("other"));
    // Until then, there is nothing here for her.
    let got = browser.sign_in(&login, right).await;
    assert_eq!(got.answers(Request::SignIn)["membership"], Value::Null);
    let access = &server.services.access;
    let session = access.sign_in(&login, right).await.unwrap();
    let session = access
        .change_password(&session, right, other)
        .await
        .unwrap();
    let code = open_fatura_servidor::Code::parse(&code).unwrap();
    access.accept(&session, &code).await.unwrap();
    let mut browser = Browser::with(&server, &session);
    let got = server.send(&remove).await;
    got.refuses(Request::RemovePerson, Code::ChangedMeanwhile);
    let got = browser.about(Request::GetCompany, Uuid::nil()).await;
    assert_eq!(got.status, 200);
    assert_eq!(chefe.people().await["invitations"], json!([]));
}

/// Everyone sees what they can do something about, and one answer is for the whole company.
#[tokio::test]
async fn the_rates_are_reviewed_once_a_year() {
    let server = Connected::usual().await;
    let mut chefe = Browser::with(&server, &server.company.chefe);
    let code = chefe.invite("contabilidade", "reader").await;
    let (mut reader, _, _) = comes_in(&server, &code, "contabilidade").await;
    let mut ana = Browser::with(&server, &server.company.ana);
    let mut admin = server.place.postgres.connect(ADMIN).await;
    let older = "update products set added_at = '2020-06-01', usual_vat_category = 'NOR'";
    server.company.run(&mut admin, older).await.unwrap();
    let nobody = Uuid::nil();
    let year = chefe.gets(Request::GetCompany, nobody).await["rates_to_review"].clone();
    assert!(year.is_i64(), "{year}");
    let seen = reader.gets(Request::GetCompany, nobody).await;
    assert_eq!(seen["rates_to_review"], year);
    let seen = ana.gets(Request::GetCompany, nobody).await;
    assert_eq!(seen["rates_to_review"], Value::Null);

    let review = Request::ReviewRates;
    let ahead = json!({"year": year.as_i64().unwrap() + 1});
    let got = chefe.ask_about(review, nobody, ahead).await;
    let problem = got.refuses(review, Code::InvalidFields);
    assert_eq!(json!(problem.errors)[0]["pointer"], json!("/year"));
    // An answer that got lost.
    for _ in 0..2 {
        let got = chefe.ask_about(review, nobody, json!({"year": year})).await;
        assert_eq!(got.status, 204);
    }
    for browser in [&mut chefe, &mut reader] {
        let seen = browser.gets(Request::GetCompany, nobody).await;
        assert_eq!(seen["rates_to_review"], Value::Null);
    }
}

/// What someone else may know about the people of a company: nothing, not even who they are.
#[tokio::test]
async fn only_administrators_manage_a_company() {
    let server = Connected::usual().await;
    let elsewhere = Connected::usual().await;
    server.companies.look_everywhere().await;
    let mut chefe = Browser::with(&server, &server.company.chefe);
    let code = chefe.invite("contabilidade", "reader").await;
    let (reader, _, _) = comes_in(&server, &code, "contabilidade").await;
    chefe.invite("rui", "member").await;
    let invitation = id_of(&chefe.people().await["invitations"][0]);
    let ana = server.company.user;
    for request in ABOUT_PEOPLE {
        let id = match request {
            Request::WithdrawInvitation => invitation,
            _ => ana,
        };
        let path = asking(server.company.id, request, id, &Value::Null).path;
        let example = server.example(request);
        let asking = Asking { path, ..example };
        for (cookie, code) in [
            (&reader.cookie, Code::NotAllowed),
            (
                &Browser::with(&server, &server.company.ana).cookie,
                Code::NotAllowed,
            ),
            // Whoever manages another company, as if they changed the name of their cookie.
            (
                &Some(cookie_of(server.company.id, &elsewhere.company.chefe)),
                Code::NotFound,
            ),
        ] {
            let asking = asking.clone().cookie(cookie.as_ref().unwrap());
            server.send(&asking).await.refuses(request, code);
        }
    }
    let people = chefe.people().await;
    assert_eq!(people["invitations"].as_array().unwrap().len(), 1);
    assert_eq!(chefe.person("ana").await["revision"], json!(1));

    // An administrator with someone of another company.
    let theirs = elsewhere.company.user;
    for request in [Request::OfferRecovery, Request::RequireNewPassword] {
        let got = chefe.about(request, theirs).await;
        got.refuses(request, Code::NotFound);
    }
    let got = chefe.remove_person(theirs, 1).await;
    got.refuses(Request::RemovePerson, Code::NotFound);
    let got = chefe
        .change_person(theirs, 1, &is_now("Ana", "admin"))
        .await;
    got.refuses(Request::ChangePerson, Code::NotFound);
}

#[tokio::test]
async fn each_refusal_about_people_has_its_code() {
    let server = Connected::usual().await;
    let mut chefe = Browser::with(&server, &server.company.chefe);
    let (me, ana) = (server.company.admin, server.company.user);

    let got = chefe.remove_person(me, 1).await;
    got.refuses(Request::RemovePerson, Code::LastAdministrator);
    let got = chefe.change_person(me, 1, &is_now("Chefe", "member")).await;
    got.refuses(Request::ChangePerson, Code::LastAdministrator);
    let got = chefe.about(Request::OfferRecovery, me).await;
    got.refuses(Request::OfferRecovery, Code::CodeForOneself);

    let code = chefe.invite("rita", "member").await;
    let invitation = id_of(&chefe.people().await["invitations"][0]);
    let body = invited("rita", "Outra", "member");
    let got = chefe.ask(Request::InvitePerson, body).await;
    got.refuses(Request::InvitePerson, Code::AlreadyInvited);
    comes_in(&server, &code, "rita").await;
    let got = chefe.about(Request::WithdrawInvitation, invitation).await;
    got.refuses(Request::WithdrawInvitation, Code::InvitationUsed);

    // From before there were names to sign in with.
    let old = Uuid::now_v7();
    let mut admin = server.place.postgres.connect(ADMIN).await;
    let company = server.company.id;
    let add = format!(
        "insert into users values ('{old}');
         insert into memberships values ('{company}', '{old}', 'antigo', 'Antigo', 'member')"
    );
    admin.execute(AssertSqlSafe(add)).await.unwrap();
    for request in [Request::OfferRecovery, Request::RequireNewPassword] {
        let got = chefe.about(request, old).await;
        got.refuses(request, Code::NeedsInvitation);
    }

    // Everything to correct comes together.
    let body = invited("com espaço", " ", "reader");
    let got = chefe.ask(Request::InvitePerson, body).await;
    let problem = got.refuses(Request::InvitePerson, Code::InvalidFields);
    assert_eq!(pointers(&problem), ["/user_code", "/name"]);
    assert_eq!(problem.errors[0].code, FieldCode::InvalidUserCode);
    let got = chefe.change_person(ana, 1, &is_now("", "member")).await;
    let problem = got.refuses(Request::ChangePerson, Code::InvalidFields);
    assert_eq!(pointers(&problem), ["/name"]);
    let body = invited("rui", "Rui", "dono");
    let got = chefe.ask(Request::InvitePerson, body).await;
    got.refuses(Request::InvitePerson, Code::InvalidRequest);

    // An old screen, one that says nothing, and one that thinks that it's creating.
    let body = is_now("Ana", "admin");
    let got = chefe.change_person(ana, 7, &body).await;
    got.refuses(Request::ChangePerson, Code::ChangedMeanwhile);
    let asking = chefe.asking(Request::ChangePerson, ana, &body);
    let got = server.send(&asking).await;
    got.refuses(Request::ChangePerson, Code::PreconditionRequired);
    let got = server.send(&since(asking, None)).await;
    got.refuses(Request::ChangePerson, Code::InvalidRequest);
    let got = chefe.remove_person(ana, 7).await;
    got.refuses(Request::RemovePerson, Code::ChangedMeanwhile);
    let got = chefe.about(Request::RemovePerson, ana).await;
    got.refuses(Request::RemovePerson, Code::PreconditionRequired);
    assert_eq!(chefe.person("ana").await["role"], json!("member"));
}

/// The company of the test, in another place.
fn moved() -> Value {
    json!({
        "name": "Outro Nome, Lda.", "address": "Rua Inventada, 10", "city": "Funchal",
        "postal_code": "9000-001", "time_zone": "Atlantic/Madeira",
    })
}

/// While a draft is open, and with a document that was already issued.
#[tokio::test]
async fn new_data_of_a_company_changes_no_document() {
    let server = Connected::usual().await;
    let chefe = Browser::with(&server, &server.company.chefe);
    let mut ana = Browser::with(&server, &server.company.ana);
    let issued = ana.draft().await;
    let seen = ana.seen(issued).await;
    assert_eq!(ana.issue(issued, &seen).await.status, 200);
    let before = ana.gets(Request::GetDocument, issued).await;
    let open = ana.draft().await;
    let seen = ana.seen(open).await;

    let body = moved();
    let got = chefe.change_company(1, &body).await;
    assert_eq!(got.answers(Request::ChangeCompany), json!({"revision": 2}));
    let company = ana.gets(Request::GetCompany, Uuid::nil()).await;
    for (field, value) in body.as_object().unwrap() {
        assert_eq!(company[field], *value, "{field}");
    }
    assert_eq!(
        (&company["revision"], &company["nif"]),
        (&json!(2), &json!("599999993"))
    );
    assert_eq!(ana.gets(Request::GetDocument, issued).await, before);
    // Training documents have the data of who makes the program, so what was reviewed is still right. Madeira has
    // the same time as Lisbon.
    assert_eq!(ana.issue(open, &seen).await.status, 200);

    // Where the customers answer is by itself, and `ChangeCompany` leaves it there.
    let email = json!({"email": "geral@empresa.example"});
    let asking = chefe.asking(Request::ChangeCompanyEmail, Uuid::nil(), &email);
    let got = server.send(&since(asking, Some(2))).await;
    assert_eq!(
        got.answers(Request::ChangeCompanyEmail),
        json!({"revision": 3})
    );
    let company = ana.gets(Request::GetCompany, Uuid::nil()).await;
    assert_eq!(company["email"], email["email"]);
    assert_eq!(company["email_changed"]["user_code"], "chefe");

    // The NIF isn't something that a request can say.
    let mut with_nif = body.clone();
    with_nif["nif"] = json!("599999993");
    let got = chefe.change_company(2, &with_nif).await;
    got.refuses(Request::ChangeCompany, Code::InvalidRequest);
    let mut wrong = body;
    wrong["name"] = json!("");
    wrong["time_zone"] = json!("Europe/Madrid");
    let got = chefe.change_company(2, &wrong).await;
    let problem = got.refuses(Request::ChangeCompany, Code::InvalidFields);
    assert_eq!(pointers(&problem), ["/name", "/time_zone"]);
    wrong["name"] = json!("Terceiro Nome");
    wrong["time_zone"] = json!("Europe/Lisbon");
    let got = chefe.change_company(1, &wrong).await;
    got.refuses(Request::ChangeCompany, Code::ChangedMeanwhile);
}

/// Every kind of company and every trade of the contract is one that the server knows, and comes back as it was sent.
#[tokio::test]
async fn a_company_reads_the_particulars_that_it_sent() {
    let server = Connected::usual().await;
    let chefe = Browser::with(&server, &server.company.chefe);
    let mut ana = Browser::with(&server, &server.company.ana);
    let send = async |revision, particulars: &Value| {
        let body = json!({"particulars": particulars, "confirms_equity": false});
        let asking = chefe.asking(Request::ChangeParticulars, Uuid::nil(), &body);
        server.send(&since(asking, Some(revision))).await
    };
    let mut new = json!({
        "kind": "limited_by_shares", "registry": "Porto", "capital": "50000.00", "paid_in": "20000.00",
        "equity": {"half_or_less": "-10.00"}, "in_liquidation": true, "origin": null, "registrations": [],
    });
    let mut all = vec![new.clone()];
    new["equity"] = json!("above_half");
    new["registrations"] = json!([
        "private_security", "construction", "real_estate", "travel_agency", {"local_lodging": "Casa de Exemplo"}, "freight_forwarder",
        "tourist_activities", {"other": "Registo de Exemplo"}, {"producer": "packaging"},
        {"producer": "electrical_equipment"}, {"producer": "batteries"}, {"producer": "tyres"}, {"producer": "oils"},
        {"producer": "vehicles"}, {"producer": "fishing_gear"}, {"producer": "tobacco"}, {"producer": "plastic_cups"},
        {"producer": "wet_wipes"}, {"producer": "balloons"}, {"producer": "furniture"}, {"producer": "self_care"},
    ]);
    for registration in new["registrations"].as_array_mut().unwrap() {
        *registration = json!({"activity": registration.take(), "number": "1"});
    }
    all.push(new.clone());
    for (field, nothing) in [
        ("registry", Value::Null),
        ("capital", Value::Null),
        ("paid_in", Value::Null),
        ("equity", Value::Null),
        ("in_liquidation", json!(false)),
        ("registrations", Value::Null),
    ] {
        new[field] = nothing;
    }
    for kind in [
        "sole_trader",
        "limited_by_quotas",
        "partnership_by_shares",
        "general_partnership",
        "limited_partnership",
        "individual_establishment",
        "cooperative",
        "other_entity",
        "foreign_branch",
    ] {
        new["kind"] = json!(kind);
        all.push(new.clone());
    }
    new["origin"] = json!({"kind": "S.L.", "seat": "Calle Uno, 1, Madrid", "registry": "Madrid", "number": "M-1"});
    all.push(new);
    for (revision, new) in (1..).zip(&all) {
        let got = send(revision, new)
            .await
            .answers(Request::ChangeParticulars);
        assert_eq!(got, json!({"revision": revision + 1}), "{new}");
        let company = ana.gets(Request::GetCompany, Uuid::nil()).await;
        assert_eq!(
            (&company["particulars"], &company["equity_due"]),
            (new, &json!(false))
        );
        // And in the words of the paper, if there is something to say.
        let nothing = ["sole_trader", "individual_establishment", "other_entity"];
        let has_line = !nothing.contains(&text(&new["kind"]));
        assert_eq!(company["lines"]["company"].is_string(), has_line, "{new}");
        let written = company["lines"]["registrations"].as_array().unwrap().len();
        let sent = new["registrations"].as_array().map_or(0, Vec::len);
        assert_eq!(written, sent.min(2), "{new}");
    }
    let mut wrong = all[1].clone();
    wrong["origin"] = json!({"kind": "S.L.", "seat": "Calle Uno, 1, Madrid", "registry": "Madrid", "number": "M-1"});
    wrong["registrations"][3]["number"] = json!("");
    wrong["registrations"][7]["activity"]["other"] = json!("");
    let last = i64::try_from(all.len()).unwrap() + 1;
    let problem = send(last, &wrong)
        .await
        .refuses(Request::ChangeParticulars, Code::InvalidFields);
    let places = [
        "/particulars/origin",
        "/particulars/registrations/3/number",
        "/particulars/registrations/7/activity",
    ];
    assert_eq!(pointers(&problem), places);
    let mut wrong = all[0].clone();
    wrong["registry"] = json!("Porto^");
    let problem = send(last, &wrong)
        .await
        .refuses(Request::ChangeParticulars, Code::InvalidFields);
    assert_eq!(pointers(&problem), ["/particulars/registry"]);
    let got = send(1, &all[0]).await;
    got.refuses(Request::ChangeParticulars, Code::ChangedMeanwhile);
}

/// Every screen starts with the company, and a newer version of the program can have saved what this one doesn't know.
#[tokio::test]
async fn a_company_opens_with_a_registration_that_nobody_here_knows() {
    let server = Connected::usual().await;
    let chefe = Browser::with(&server, &server.company.chefe);
    let mut ana = Browser::with(&server, &server.company.ana);
    let newer = "update companies set company_kind = 'sole_trader', registrations = '[
        {\"activity\": \"space_travel\", \"of\": null, \"number\": \"7\"},
        {\"activity\": \"producer\", \"of\": \"rockets\", \"number\": \"8\"},
        {\"activity\": \"construction\", \"of\": null, \"number\": \"9\"}]' where id = $1";
    let id = server.company.id;
    let mut admin = server.place.postgres.connect(ADMIN).await;
    let changed = sqlx::query(newer).bind(id).execute(&mut admin).await;
    assert_eq!(changed.unwrap().rows_affected(), 1);
    let company = ana.gets(Request::GetCompany, Uuid::nil()).await;
    let expected = json!([
        {"activity": {"unknown": {"name": "space_travel", "of": null}}, "number": "7"},
        {"activity": {"unknown": {"name": "producer", "of": "rockets"}}, "number": "8"},
        {"activity": "construction", "number": "9"},
    ]);
    let mut particulars = company["particulars"].clone();
    assert_eq!(particulars["registrations"], expected);
    let lines = &company["lines"]["registrations"];
    let unknown = "Outro registo n.º 7 · Outro registo n.º 8";
    assert!(text(&lines[0]).starts_with(unknown), "{lines}");
    let send = async |particulars: &Value| {
        let body = json!({"particulars": particulars, "confirms_equity": false});
        let asking = chefe.asking(Request::ChangeParticulars, Uuid::nil(), &body);
        server
            .send(&since(asking, company["revision"].as_i64()))
            .await
    };
    let mut without = particulars.clone();
    without["registrations"].as_array_mut().unwrap().remove(0);
    let problem = send(&without)
        .await
        .refuses(Request::ChangeParticulars, Code::InvalidFields);
    assert_eq!(pointers(&problem), ["/particulars/registrations"]);
    assert_eq!(problem.errors[0].code, FieldCode::UnknownRegistration);
    particulars["registry"] = json!("Porto");
    let got = send(&particulars).await;
    got.answers(Request::ChangeParticulars);
    let company = ana.gets(Request::GetCompany, Uuid::nil()).await;
    assert_eq!(company["particulars"], particulars);
}

/// The Azores are one hour behind. The order is the one of UTC, so nobody has to confirm a clock that is right
/// (docs/duvidas-at.md, 4.1).
#[tokio::test]
async fn the_local_time_goes_back_when_the_company_moves() {
    let server = Connected::usual().await;
    let chefe = Browser::with(&server, &server.company.chefe);
    let mut ana = Browser::with(&server, &server.company.ana);
    let first = ana.draft().await;
    let seen = ana.seen(first).await;
    let first = ana.issue(first, &seen).await.answers(Request::IssueDraft);
    let mut body = moved();
    body["time_zone"] = json!("Atlantic/Azores");
    assert_eq!(chefe.change_company(1, &body).await.status, 200);
    let second = ana.draft().await;
    let check = ana.gets(Request::CheckDraft, second).await;
    assert_eq!(check["to_confirm"], json!([]));
    let seen = ana.seen(second).await;
    let got = ana.issue(second, &seen).await;
    let before = text(&first["system_entry_date"]);
    if got.status == 200 {
        let second = got.answers(Request::IssueDraft);
        assert!(text(&second["system_entry_date"]) < before);
    } else {
        // In the first hour of the day, the Azores are still in the day before.
        assert!(before.contains("T00:"));
        let problem = got.refuses(Request::IssueDraft, Code::InvalidDraft);
        assert_eq!(problem.errors[0].code, FieldCode::DateBeforeLast);
    }
}

/// A new company has no series, and nothing goes out without one. Whoever runs the program doesn't have to do anything.
#[tokio::test]
async fn an_administrator_creates_a_series_and_someone_issues_in_it() {
    let server = Connected::usual().await;
    let mut chefe = Browser::with(&server, &server.company.chefe);
    let mut ana = Browser::with(&server, &server.company.ana);
    let create = |id: Uuid, code: &str| {
        let body = json!({"kind": "NC", "code": code, "validation_code": null, "confirms_never_used": false});
        (Request::CreateSeries, id, body)
    };
    let list = chefe.gets(Request::ListSeries, Uuid::nil()).await;
    let offered = &list["to_create"]["codes"][2];
    assert_eq!(offered["kind"], "NC");
    let code = offered["code"].as_str().unwrap().to_string();

    let id = Uuid::now_v7();
    let (request, _, body) = create(id, &code);
    let got = ana.ask_about(request, id, body.clone()).await;
    got.refuses(request, Code::NotAllowed);
    // Twice, as if the first answer got lost.
    for _ in 0..2 {
        let got = chefe.ask_about(request, id, body.clone()).await;
        let expected =
            json!({"id": id, "kind": "NC", "code": code, "cash_vat": false, "training": true});
        assert_eq!(got.answers(request), expected);
    }
    let list = ana.gets(Request::ListSeries, Uuid::nil()).await;
    let created =
        json!({"id": id, "kind": "NC", "code": code, "cash_vat": false, "training": true});
    assert!(list["items"].as_array().unwrap().contains(&created));
    assert_eq!(list["to_create"], Value::Null);

    let (_, _, other) = create(id, "OUTRO");
    let got = chefe.ask_about(request, id, other).await;
    got.refuses(request, Code::SeriesAlreadyCreated);
    let (_, again, mut wrong) = create(Uuid::now_v7(), &code.to_lowercase());
    let got = chefe.ask_about(request, again, wrong.clone()).await;
    let problem = got.refuses(request, Code::InvalidFields);
    assert_eq!(json!(problem.errors[0].code), "series_code_taken");
    wrong["validation_code"] = json!("ABCD2345");
    let got = chefe.ask_about(request, again, wrong).await;
    let problem = got.refuses(request, Code::InvalidFields);
    assert_eq!(pointers(&problem), ["/validation_code"]);
    // One is enough for the same documents, and the screen goes on with it.
    let (_, second, body) = create(Uuid::now_v7(), "OUTRO");
    let got = chefe.ask_about(request, second, body).await;
    let problem = got.refuses(request, Code::InvalidFields);
    assert_eq!(pointers(&problem), ["/kind"]);
    assert_eq!(json!(problem.errors[0].code), "series_already_open");
    assert_eq!(problem.errors[0].value, Some(code));
}
