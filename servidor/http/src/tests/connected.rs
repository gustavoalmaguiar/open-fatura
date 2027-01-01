// SPDX-License-Identifier: AGPL-3.0-or-later
//! What the requests do, with a database and through a real connection.

mod companies;
mod correcting;
mod drafting;
mod exporting;
mod leaving;
mod managing;
mod proposing;
mod receiving;
mod replacing;
mod restoring;
mod second_copy;
mod sending;
mod trying;

pub(super) use self::second_copy::at_the_lock;
use super::common::made_up::made_up;
use super::common::{ADMIN, APP, DETAILS, IssueAsSeen, OWNER, PERSON_NIF};
use super::*;
use open_fatura_servidor::{
    CancelReceiptRequest, CancelRequest, Document, Issuer, ReceiptContent, ReceiptContentLine,
    ReceiptContentPayment, ReceiptRequest, create_company,
};
use sqlx::postgres::PgConnection;
use sqlx::{AssertSqlSafe, Executor};

/// What is outstanding in a document, and what there is to give back.
async fn owed(ana: &mut Browser<'_>, id: Uuid) -> Value {
    let got = ana.ask_about(Request::GetDocument, id, Value::Null).await;
    let shown = got.answers(Request::GetDocument);
    json!([shown["outstanding"], shown["to_return"]])
}

/// The request, for this company and with this identifier.
fn asking(company: Uuid, request: Request, id: Uuid, body: &Value) -> Asking {
    let spec = request.spec();
    let path = spec.path.replace("{company}", &company.to_string());
    let path = path.replace("{id}", &id.to_string());
    let asking = Asking::new(spec.method.name(), &path).without("Cookie");
    match body {
        Value::Null => asking,
        body => asking.body(body.to_string()),
    }
}

/// One browser, which keeps its cookie as a real one does.
struct Browser<'a> {
    server: &'a Connected,
    cookie: Option<String>,
}

impl<'a> Browser<'a> {
    fn new(server: &'a Connected) -> Self {
        Self {
            server,
            cookie: None,
        }
    }

    fn with(server: &'a Connected, session: &Session) -> Self {
        Self {
            server,
            cookie: Some(cookie_of(server.company.id, session)),
        }
    }

    async fn ask_about(&mut self, request: Request, id: Uuid, body: Value) -> Got {
        let mut asking = asking(self.server.company.id, request, id, &body);
        if let Some(cookie) = &self.cookie {
            asking = asking.cookie(cookie);
        }
        let got = self.server.send(&asking).await;
        let content = got.answers(request);
        if let Some(cookie) = got.header("set-cookie") {
            let (value, attributes) = cookie.split_once("; ").unwrap();
            assert!(attributes.starts_with("Path=/; Secure; HttpOnly; SameSite=Lax"));
            self.cookie = (!attributes.contains("Max-Age=0")).then(|| value.into());
            // Whatever changes the cookie says which session it is now, or the page would be refused from then on.
            if let Some(cookie) = &self.cookie {
                assert_eq!(content["entry"], json!(entry_in(cookie)), "{request:?}");
            }
        }
        got
    }

    async fn ask(&mut self, request: Request, body: Value) -> Got {
        self.ask_about(request, Uuid::nil(), body).await
    }

    async fn sign_in(&mut self, login: &str, password: &str) -> Got {
        let body = json!({"login": login, "password": password});
        self.ask(Request::SignIn, body).await
    }

    async fn get_session(&mut self) -> Got {
        self.ask(Request::GetSession, Value::Null).await
    }

    async fn change_password(&mut self, current: &str, new: &str) -> Got {
        let body = json!({"current": current, "new": new});
        self.ask(Request::ChangePassword, body).await
    }

    async fn redeem(&mut self, body: Value) -> Got {
        self.ask(Request::RedeemCode, body).await
    }
}

fn join(code: &str, login: &str, password: &str) -> Value {
    json!({"action": "join", "code": code, "login": login, "password": password})
}

fn pointers(problem: &Problem) -> Vec<&str> {
    let errors = problem.errors.iter();
    errors.map(|error| error.pointer.as_str()).collect()
}

/// What the screen reads, which is never the session itself.
fn entry_in(cookie: &str) -> String {
    let entry = session_in(cookie).unwrap().entry();
    assert!(!cookie.contains(&entry));
    entry
}

/// A name that no other test uses.
fn name(start: &str) -> String {
    format!("{start}-{}", Uuid::new_v4())
}

/// From creating the company until the first person leaves.
#[tokio::test]
async fn someone_new_comes_in_and_leaves() {
    let mut server = Connected::usual().await;
    let mut owner = server.place.postgres.connect(OWNER).await;
    let created = create_company(&mut owner, "599999993", DETAILS, "rita", "Rita").await;
    let (company, code) = created.unwrap();
    server.company.id = company;
    server.companies.look_everywhere().await;
    let server = server;
    let (code, login) = (code.expose(), name("rita"));
    let (right, other) = (made_up("right"), made_up("other"));
    let mut rita = Browser::new(&server);

    let about = json!({"code": code});
    let got = rita.ask(Request::AboutCode, about.clone()).await;
    let expected =
        json!({"for": "invitation", "company_name": "Empresa de Exemplo", "name": "Rita"});
    assert_eq!(got.answers(Request::AboutCode), expected);
    // Everything to correct, in one answer.
    let got = rita.redeem(join(&code, "ã", made_up("wrong"))).await;
    let problem = got.refuses(Request::RedeemCode, Code::InvalidFields);
    assert_eq!(pointers(&problem), ["/login", "/password"]);
    let got = rita.redeem(join(&code, &login, right)).await;
    let expected = json!({"login": login});
    assert_eq!(got.answers(Request::RedeemCode), expected);
    // It opens no session, and works once.
    assert_eq!(rita.cookie, None);
    for got in [
        rita.redeem(join(&code, &name("rita"), right)).await,
        rita.redeem(join("not a code", &name("rita"), right)).await,
    ] {
        got.refuses(Request::RedeemCode, Code::InvalidCode);
    }
    let got = rita.ask(Request::AboutCode, about).await;
    got.refuses(Request::AboutCode, Code::InvalidCode);

    let got = rita.sign_in(&login, other).await;
    got.refuses(Request::SignIn, Code::WrongCredentials);
    assert_eq!(rita.cookie, None);
    let got = rita.sign_in(&login, right).await;
    let session = json!({
        "entry": entry_in(rita.cookie.as_ref().unwrap()),
        "company_id": company,
        "company_name": "Empresa de Exemplo",
        "company_nif": "599999993",
        "login": login,
        "must_change_password": false,
        "membership": {"user_code": "rita", "role": "admin"},
    });
    assert_eq!(got.answers(Request::SignIn), session);
    let got = rita.get_session().await;
    assert_eq!(got.answers(Request::GetSession), session);
    let got = rita.ask(Request::GetCompany, Value::Null).await;
    assert_eq!(got.answers(Request::GetCompany)["id"], json!(company));
    let got = rita.ask(Request::ListSeries, Value::Null).await;
    let series = got.answers(Request::ListSeries);
    assert_eq!(series["items"], json!([]));
    // Whoever starts a company creates the first one, and nobody has to run a command.
    assert_eq!(series["to_create"]["asks_if_used"], "never");

    for (current, new, code) in [
        (other, made_up("third"), Code::WrongPassword),
        (right, right, Code::InvalidFields),
        (right, made_up("wrong"), Code::InvalidFields),
    ] {
        let got = rita.change_password(current, new).await;
        let problem = got.refuses(Request::ChangePassword, code);
        let expected = ["/new"].iter().take(problem.errors.len());
        assert!(pointers(&problem).iter().eq(expected));
    }
    let before = rita.cookie.clone();
    let got = rita.change_password(right, other).await;
    assert_eq!(got.status, 200);
    assert_ne!(rita.cookie, before);
    // The page goes on with what this answer said.
    let entry = got.answers(Request::ChangePassword)["entry"].clone();
    let get = rita
        .asking(Request::GetCompany, company, &Value::Null)
        .without(ENTRY);
    let got = server.send(&get.with(ENTRY, entry.as_str().unwrap())).await;
    assert_eq!(got.status, 200);
    assert_eq!(rita.get_session().await.status, 200);
    // The one from before is gone, wherever it was.
    let mut old = Browser {
        server: &server,
        cookie: before,
    };
    let got = old.get_session().await;
    got.refuses(Request::GetSession, Code::SignedOut);

    let last = rita.cookie.clone();
    let got = rita.ask(Request::SignOut, Value::Null).await;
    assert_eq!((got.status, &rita.cookie), (204, &None));
    // Also for whoever kept the cookie, and leaving again changes nothing.
    rita.cookie = last;
    let got = rita.get_session().await;
    got.refuses(Request::GetSession, Code::SignedOut);
    let got = rita.ask(Request::SignOut, Value::Null).await;
    assert_eq!((got.status, &rita.cookie), (204, &None));
    let got = rita.ask(Request::SignOut, Value::Null).await;
    assert_eq!(got.status, 204);
}

/// The person doesn't know if it was done, and docs/contrato.md says what the screen does.
#[tokio::test]
async fn an_answer_that_was_lost_locks_nobody_out() {
    let server = Connected::usual().await;
    let (code, login) = (invite(&server, "rita").await, name("rita"));
    let (right, other) = (made_up("right"), made_up("other"));
    // It does what was asked, and nobody reads what it says.
    let lost = async |asking: &Asking| {
        let mut connection = server.connect().await;
        connection.write_all(&asking.bytes()).await.unwrap();
        timeout(LONG, connection.readable()).await.unwrap().unwrap();
    };
    let id = server.company.id;
    let body = join(&code, &login, right);
    let redeem = asking(id, Request::RedeemCode, id, &body);
    lost(&redeem).await;
    let got = server.send(&redeem).await;
    got.refuses(Request::RedeemCode, Code::InvalidCode);
    let mut rita = Browser::new(&server);
    assert_eq!(rita.sign_in(&login, right).await.status, 200);

    let body = json!({"current": right, "new": other});
    let change = asking(id, Request::ChangePassword, id, &body);
    let change = change.cookie(rita.cookie.as_ref().unwrap());
    lost(&change).await;
    // The session from before ended with it, and the new one never got here.
    let got = server.send(&change).await;
    got.refuses(Request::ChangePassword, Code::SignedOut);
    assert_eq!(rita.sign_in(&login, other).await.status, 200);
    let got = rita.sign_in(&login, right).await;
    got.refuses(Request::SignIn, Code::WrongCredentials);
}

/// A code to join the company of the test.
async fn invite(server: &Connected, user_code: &str) -> String {
    let invitation = open_fatura_servidor::Invitation {
        user_code,
        name: "Pessoa",
        role: open_fatura_servidor::Role::Member,
    };
    let Company { id, chefe, .. } = &server.company;
    let code = server.services.access.invite(*id, chefe, invitation).await;
    code.unwrap().code.expose()
}

/// Someone who already signs in, with the first of the made-up passwords.
async fn person(server: &Connected, user_code: &str) -> String {
    let (code, login) = (invite(server, user_code).await, name(user_code));
    let mut browser = Browser::new(server);
    let got = browser.redeem(join(&code, &login, made_up("right"))).await;
    assert_eq!(got.status, 200);
    login
}

/// In the same company.
#[tokio::test]
async fn someone_new_does_not_take_a_name() {
    let server = Connected::usual().await;
    let login = person(&server, "rita").await;
    let code = invite(&server, "rui").await;
    let mut rui = Browser::new(&server);
    let got = rui.redeem(join(&code, &login, made_up("right"))).await;
    got.refuses(Request::RedeemCode, Code::LoginTaken);
    // The code still works.
    let got = rui
        .redeem(join(&code, &name("rui"), made_up("right")))
        .await;
    assert_eq!(got.status, 200);
}

async fn user(server: &Connected, user_code: &str) -> Uuid {
    let app = &mut server.place.postgres.connect(APP).await;
    let find = format!("select user_id from memberships where code = '{user_code}'");
    server.company.get(app, &find).await
}

#[tokio::test]
async fn whoever_forgot_the_password_chooses_another() {
    let server = Connected::usual().await;
    let login = person(&server, "rita").await;
    let Company { id, chefe, .. } = &server.company;
    let access = &server.services.access;
    let rita = user(&server, "rita").await;
    let code = access.offer_recovery(*id, chefe, rita).await.unwrap().code;
    let mut browser = Browser::new(&server);
    let about = json!({"code": code.expose()});
    let got = browser.ask(Request::AboutCode, about).await;
    let expected = json!({"for": "recovery", "login": login});
    assert_eq!(got.answers(Request::AboutCode), expected);
    let recover =
        |password: &str| json!({"action": "recover", "code": code.expose(), "password": password});
    let got = browser.redeem(recover(made_up("wrong"))).await;
    let problem = got.refuses(Request::RedeemCode, Code::InvalidFields);
    assert_eq!(problem.errors[0].value.as_deref(), Some("15"));
    let got = browser.redeem(recover(made_up("other"))).await;
    assert_eq!(got.answers(Request::RedeemCode), json!({"login": login}));
    assert_eq!(browser.sign_in(&login, made_up("other")).await.status, 200);
}

/// Whether the name exists or not.
#[tokio::test]
async fn too_many_attempts_have_to_wait() {
    let server = Connected::usual().await;
    for login in [person(&server, "rita").await, name("nobody")] {
        let mut browser = Browser::new(&server);
        for _ in 0..5 {
            let got = browser.sign_in(&login, made_up("other")).await;
            got.refuses(Request::SignIn, Code::WrongCredentials);
        }
        // Not even the right one.
        let got = browser.sign_in(&login, made_up("right")).await;
        let problem = got.refuses(Request::SignIn, Code::TooManyAttempts);
        assert!((1..=60).contains(&problem.retry_after.unwrap()));
    }
}

#[tokio::test]
async fn whoever_has_to_change_the_password_only_does_that() {
    let server = Connected::usual().await;
    let login = person(&server, "rita").await;
    let Company { id, chefe, .. } = &server.company;
    let access = &server.services.access;
    let rita = user(&server, "rita").await;
    let mut browser = Browser::new(&server);
    browser.sign_in(&login, made_up("right")).await;
    access.require_new_password(*id, chefe, rita).await.unwrap();
    let got = browser.get_session().await;
    got.refuses(Request::GetSession, Code::SignedOut);
    let got = browser.sign_in(&login, made_up("right")).await;
    let session = got.answers(Request::SignIn);
    assert_eq!(session["must_change_password"], json!(true));
    assert_eq!(session["membership"], Value::Null);
    // Nobody changes it without knowing of which company it is.
    assert_eq!(session["company_name"], json!("Empresa de Exemplo"));
    assert_eq!(browser.get_session().await.status, 200);
    // Everything else, from the table.
    for &request in Request::ALL {
        if request.spec().errors.contains(&Code::MustChangePassword)
            && request != Request::RedeemCode
        {
            let cookie = browser.cookie.as_ref().unwrap();
            let got = server.send(&server.example(request).cookie(cookie)).await;
            got.refuses(request, Code::MustChangePassword);
        }
    }
    let (right, other) = (made_up("right"), made_up("other"));
    assert_eq!(browser.change_password(right, other).await.status, 200);
    let got = browser.ask(Request::GetCompany, Value::Null).await;
    assert_eq!(got.status, 200);
}

/// Neither a code nor time change the cookie, so whoever has a page open goes on with the same entry.
#[tokio::test]
async fn the_entry_only_changes_with_the_cookie() {
    let server = Connected::usual().await;
    let login = person(&server, "rita").await;
    let mut rita = Browser::new(&server);
    rita.sign_in(&login, made_up("right")).await;
    let cookie = rita.cookie.clone();
    let entry = async |rita: &mut Browser<'_>| {
        let session = rita.get_session().await.answers(Request::GetSession);
        session["entry"].clone()
    };
    let before = entry(&mut rita).await;
    let used = join(
        &invite(&server, "rui").await,
        &name("rui"),
        made_up("right"),
    );
    assert_eq!(rita.redeem(used).await.status, 200);
    // Almost at the end of an hour without asking for anything. Asking gives another one.
    let ends = "update sessions set ends_at = now() + interval '1 minute'";
    drafting::change(&server, ends).await;
    assert_eq!(rita.ask(Request::GetCompany, Value::Null).await.status, 200);
    let mut admin = server.place.postgres.connect(ADMIN).await;
    let renewed = "select max(ends_at) > now() + interval '10 minutes' from sessions";
    let renewed: bool = sqlx::query_scalar(renewed)
        .fetch_one(&mut admin)
        .await
        .unwrap();
    assert!(renewed);
    assert_eq!((entry(&mut rita).await, &rita.cookie), (before, &cookie));
}

/// The entry has to be the one of the cookie to issue, print, read, sign out and accept an invitation. A refusal
/// changes nothing.
#[tokio::test]
async fn only_the_entry_of_the_cookie_does_anything() {
    let server = Connected::usual().await;
    let login = person(&server, "rita").await;
    let mut browser = Browser::new(&server);
    browser.sign_in(&login, made_up("right")).await;
    let draft = browser.draft().await;
    let seen = browser.seen(draft).await;
    // Of a session that works, and that isn't this one.
    let other = server.company.ana.entry();
    let wrong = |browser: &Browser<'_>, request, body: &Value| {
        let asking = browser.asking(request, draft, body);
        asking.without(ENTRY).with(ENTRY, &other)
    };
    let issue = wrong(&browser, Request::IssueDraft, &seen);
    let got = server.send(&issue).await;
    got.refuses(Request::IssueDraft, Code::OtherEntry);
    assert_eq!(browser.numbers().await, Vec::<String>::new());

    // With the right entry it goes on, and the first PDF is still the original.
    assert_eq!(browser.issue(draft, &seen).await.status, 200);
    for (request, body) in [
        (Request::PrintDocument, &Value::Null),
        (Request::ListDocuments, &Value::Null),
        (Request::SignOut, &Value::Null),
    ] {
        let got = server.send(&wrong(&browser, request, body)).await;
        got.refuses(request, Code::OtherEntry);
    }
    let printed = browser.gets(Request::PrintDocument, draft).await;
    assert_eq!(printed["is_original"], json!(true));
    assert_eq!(browser.numbers().await, ["FT A/1"]);

    // Signing in again gives another entry, even to the same person.
    let before = browser.cookie.clone().unwrap();
    browser.sign_in(&login, made_up("right")).await;
    assert_ne!(
        entry_in(&before),
        entry_in(browser.cookie.as_ref().unwrap())
    );
}

/// They are the same browser, so they have the same cookie.
#[tokio::test]
async fn two_tabs_have_one_session() {
    let server = Connected::usual().await;
    let (rita, rui) = (person(&server, "rita").await, person(&server, "rui").await);
    let mut browser = Browser::new(&server);
    browser.sign_in(&rita, made_up("right")).await;
    let before = browser.cookie.clone();
    // Someone else signs in without leaving first. Nobody could end the other session any more.
    browser.sign_in(&rui, made_up("right")).await;
    let session = browser.get_session().await.answers(Request::GetSession);
    assert_eq!(session["login"], json!(rui));
    let mut old = Browser {
        server: &server,
        cookie: before,
    };
    let got = old.get_session().await;
    got.refuses(Request::GetSession, Code::SignedOut);
    // A wrong password ends nothing.
    browser.sign_in(&rita, made_up("other")).await;
    assert_eq!(browser.get_session().await.status, 200);
}

#[tokio::test]
async fn a_company_is_only_for_its_people() {
    let server = Connected::usual().await;
    let elsewhere = Connected::usual().await;
    let theirs = Issuing::new(&elsewhere).await.issue().await;
    // It knows both, so what refuses is in the database.
    server.companies.look_everywhere().await;
    for request in [
        Request::GetCompany,
        Request::ListSeries,
        Request::GetDocument,
        Request::PrintDocument,
    ] {
        // Neither with the company that is theirs, nor with the one of the person who asks.
        for company in [&elsewhere.company, &server.company] {
            let ask = asking(company.id, request, theirs.id, &Value::Null);
            if company.id == elsewhere.company.id || request.spec().path.contains("{id}") {
                let got = server.send(&ask.signed_in(&server.company.ana)).await;
                got.refuses(request, Code::NotFound);
            }
        }
    }
    let mut ana = Browser::with(&server, &server.company.ana);
    let got = ana.ask(Request::ListSeries, Value::Null).await;
    let series = got.answers(Request::ListSeries);
    let id = |index: usize| json!(server.company.series[index]);
    let expected = json!({"items": [
        {"id": id(0), "kind": "FT", "code": "A", "cash_vat": false, "training": true},
        {"id": id(1), "kind": "FT", "code": "B", "cash_vat": false, "training": true},
    ], "to_create": null});
    assert_eq!(series, expected);
    // Nobody can issue in one that is closed.
    let close = format!(
        "update series set closed_at = now() where id = '{}'",
        server.company.series[0]
    );
    server.company.by_owner(&close).await.unwrap();
    let got = ana.ask(Request::ListSeries, Value::Null).await;
    let series = got.answers(Request::ListSeries);
    assert_eq!(series["items"].as_array().unwrap().len(), 1);
}

/// Issues in the company of the test, as the library does.
struct Issuing<'a> {
    server: &'a Connected,
    issuer: Issuer,
    app: PgConnection,
}

impl<'a> Issuing<'a> {
    async fn new(server: &'a Connected) -> Self {
        let Place {
            postgres, signing, ..
        } = &*server.place;
        Self {
            server,
            issuer: common::issuer(postgres, signing.key(), signing.program()).await,
            app: postgres.connect(APP).await,
        }
    }

    async fn issue(&mut self) -> Document {
        let draft = self.server.company.draft(&mut self.app).await;
        self.issue_this(draft).await
    }

    async fn issue_this(&self, draft: Uuid) -> Document {
        let issued = self.server.company.issue(&self.issuer, draft).await;
        issued.unwrap()
    }

    /// Changes a document as someone with full access to the server would, without the protections.
    async fn change(&self, document: Uuid) {
        let mut admin = self.server.place.postgres.connect(ADMIN).await;
        let change = format!(
            "set session_replication_role = replica;
             update documents set customer_name = 'Outro' where id = '{document}'"
        );
        admin.execute(AssertSqlSafe(change)).await.unwrap();
    }
}

#[tokio::test]
async fn a_document_is_shown_as_it_was_issued() {
    let server = Connected::usual().await;
    let mut it = Issuing::new(&server).await;
    let invoice = it.issue().await;
    let mut ana = Browser::with(&server, &server.company.ana);
    let got = ana
        .ask_about(Request::GetDocument, invoice.id, Value::Null)
        .await;
    let shown = got.answers(Request::GetDocument);
    assert_eq!(shown["id"], json!(invoice.id));
    assert_eq!(shown["kind"], json!("FT"));
    assert_eq!(shown["document_number"], json!("FT A/1"));
    assert_eq!(shown["training"], json!(true));
    assert_eq!(shown["customer"]["city"], json!("Porto"));
    assert_eq!(shown["totals"]["gross"], json!("129.17"));
    assert_eq!(shown["lines"].as_array().unwrap().len(), 2);
    assert_eq!(shown["corrects"], Value::Null);
    assert_eq!(shown["cancellation"], Value::Null);
    assert_eq!(shown["original_printed"], json!(false));
    assert_eq!(owed(&mut ana, invoice.id).await, json!(["129.17", "0.00"]));

    // Only the first PDF is the original.
    for is_original in [true, false] {
        let got = ana
            .ask_about(Request::PrintDocument, invoice.id, Value::Null)
            .await;
        let printed = got.answers(Request::PrintDocument);
        assert_eq!(printed["pdf"], json!("JVBERi0xLjcKJSVFT0YK"));
        assert_eq!(printed["is_original"], json!(is_original));
        assert_eq!(printed["file_name"], json!("FT-A-1.pdf"));
    }

    let company = &server.company;
    let notes = company.add_series(&mut it.app, "NC", "N").await;
    let lines = [(1, "1", "10.01")];
    let note = company.note(&mut it.app, notes, invoice.id, &lines).await;
    let note = it.issue_this(note).await;
    let got = ana
        .ask_about(Request::GetDocument, note.id, Value::Null)
        .await;
    let shown = got.answers(Request::GetDocument);
    assert_eq!(shown["kind"], json!("NC"));
    let corrects = json!({"id": invoice.id, "document_number": "FT A/1", "reason": "Devolução"});
    assert_eq!(shown["corrects"], corrects);
    assert_eq!(shown["lines"][0]["corrects_line"], json!(1));
    assert_eq!(shown["lines"][0]["units_returned"], json!(true));

    // Nobody pays a credit note, and the invoice has less to pay.
    assert_eq!(owed(&mut ana, note.id).await, json!([null, null]));
    assert_eq!(owed(&mut ana, invoice.id).await, json!(["116.86", "0.00"]));

    let cancelled = company.cancel(&it.issuer, note.id, "Não é este").await;
    cancelled.unwrap();
    // Until the note doesn't count any more.
    assert_eq!(owed(&mut ana, note.id).await, json!([null, null]));
    assert_eq!(owed(&mut ana, invoice.id).await, json!(["129.17", "0.00"]));
    let got = ana
        .ask_about(Request::GetDocument, note.id, Value::Null)
        .await;
    let shown = got.answers(Request::GetDocument);
    assert_eq!(shown["cancellation"]["reason"], json!("Não é este"));
    assert_eq!(shown["cancellation"]["user_code"], json!("chefe"));
    // Someone took this one before, and saw it.
    let request = CancelRequest {
        original_printed: true,
        original_recovered: true,
        ..company.cancel_request(invoice.id, "Não é este")
    };
    it.issuer.cancel(request).await.unwrap();
    assert_eq!(owed(&mut ana, invoice.id).await, json!([null, null]));
}

/// What was received also counts, and a receipt that was cancelled doesn't.
#[tokio::test]
async fn an_invoice_that_was_paid_is_not_owed() {
    let server = Connected::usual().await;
    let mut it = Issuing::new(&server).await;
    let invoice = it.issue().await;
    let mut ana = Browser::with(&server, &server.company.ana);
    assert_eq!(owed(&mut ana, invoice.id).await, json!(["129.17", "0.00"]));
    let company = &server.company;
    let series = company.add_series(&mut it.app, "RG", "R").await;
    let content = ReceiptContent {
        series_id: series,
        date: Some(invoice.date.clone()),
        lines: vec![ReceiptContentLine {
            document_id: invoice.id,
            received: "129.17".into(),
        }],
        payments: vec![ReceiptContentPayment {
            mechanism: "TB".into(),
            amount: Some("129.17".into()),
            date: invoice.date.clone(),
        }],
        withholdings: Vec::new(),
        waives_withholding: false,
    };
    let request = ReceiptRequest {
        company: company.id,
        session: &company.ana,
        receipt: Uuid::now_v7(),
        content: &content,
        seen: None,
        confirmed: &[],
    };
    it.issuer.issue_as_seen(request).await.unwrap();
    assert_eq!(owed(&mut ana, invoice.id).await, json!(["0.00", "0.00"]));
    // The screens also know the series of the receipts.
    let got = ana.ask(Request::ListSeries, Value::Null).await;
    let series = got.answers(Request::ListSeries).to_string();
    assert!(series.contains("\"RG\""), "{series}");
    let request = CancelReceiptRequest {
        company: company.id,
        session: &company.chefe,
        receipt: request.receipt,
        reason: "Engano",
        original_printed: false,
        original_recovered: false,
        confirmed: &[],
    };
    it.issuer.cancel_receipt(request).await.unwrap();
    assert_eq!(owed(&mut ana, invoice.id).await, json!(["129.17", "0.00"]));
}

/// A document that was changed isn't shown to anyone, and the company stops.
#[tokio::test]
async fn a_changed_document_stops_the_company() {
    let server = Connected::usual().await;
    let mut it = Issuing::new(&server).await;
    let (first, second) = (it.issue().await, it.issue().await);
    let mut ana = Browser::with(&server, &server.company.ana);
    it.change(first.id).await;
    for (request, was_stopped) in [
        (Request::GetDocument, false),
        (Request::PrintDocument, true),
    ] {
        let got = ana.ask(Request::GetCompany, Value::Null).await;
        let company = got.answers(Request::GetCompany);
        assert_eq!(company["stopped"], json!(was_stopped));
        assert_eq!(company["role"], json!("member"));
        let got = ana.ask_about(request, first.id, Value::Null).await;
        got.refuses(request, Code::CompanyStopped);
    }
    // The others are still there to see.
    let got = ana
        .ask_about(Request::GetDocument, second.id, Value::Null)
        .await;
    assert_eq!(got.status, 200);
}

/// Without anyone asking for that document.
#[tokio::test]
async fn the_daily_check_stops_the_company() {
    let server = Connected::usual().await;
    let mut it = Issuing::new(&server).await;
    let (first, _) = (it.issue().await, it.issue().await);
    let mut ana = Browser::with(&server, &server.company.ana);
    let is_stopped = async |ana: &mut Browser<'_>| {
        let got = ana.ask(Request::GetCompany, Value::Null).await;
        got.answers(Request::GetCompany)["stopped"] == json!(true)
    };
    server.companies.check_all(LONG).await;
    assert!(!is_stopped(&mut ana).await);
    it.change(first.id).await;
    // It runs by itself as soon as the program starts.
    let companies = Companies::open(&server.place.outside, common::producer());
    let companies = companies.await.unwrap();
    let watching = tokio::spawn(async move { companies.watch(Rhythm::default()).await });
    let start = Instant::now();
    while !is_stopped(&mut ana).await {
        assert!(start.elapsed() < LONG);
        sleep(SHORT).await;
    }
    watching.abort();
}

/// Every day, and what is too old goes away with it.
#[tokio::test]
async fn the_check_comes_back() {
    let day = Rhythm::default();
    assert_eq!(day.day, Duration::from_secs(86_400));
    assert!(day.soon < day.day / 24);
    let server = Connected::start_in(
        Arc::new(Place::new().await),
        Limits::default(),
        Screens::default(),
    );
    let server = server.await;
    let mut it = Issuing::new(&server).await;
    let (first, _) = (it.issue().await, it.issue().await);
    let mut admin = server.place.postgres.connect(ADMIN).await;
    let companies = Arc::clone(&server.companies);
    let rhythm = Rhythm {
        day: SHORT,
        soon: LONG,
        ..day
    };
    let watching = tokio::spawn(async move { companies.watch(rhythm).await });
    sleep(5 * SHORT).await;
    // After the first time.
    it.change(first.id).await;
    let old = "insert into failed_sign_ins (login_hash, failures, last_at)
        values (sha256('old'), 1, now() - interval '25 hours')";
    admin.execute(old).await.unwrap();
    let is_done = "select (select count(*) from failed_sign_ins) = 0
        and (select count(*) from integrity_failures) = 1";
    let start = Instant::now();
    while !sqlx::query_scalar::<_, bool>(is_done)
        .fetch_one(&mut admin)
        .await
        .unwrap()
    {
        assert!(start.elapsed() < LONG);
        sleep(SHORT).await;
    }
    watching.abort();
}

/// The connection of the check is cut in the middle. No company stops, and it doesn't wait for a day.
#[tokio::test]
async fn a_company_that_was_not_checked_is_checked_again_soon() {
    let place = Arc::new(Place::new().await);
    let server = Connected::start_in(place, Limits::default(), Screens::default()).await;
    Issuing::new(&server).await.issue().await;
    let mut admin = server.place.postgres.connect(ADMIN).await;
    let lock = "begin; lock table cancellations in access exclusive mode";
    admin.execute(lock).await.unwrap();
    let companies = Arc::clone(&server.companies);
    let checking = tokio::spawn(async move { companies.check_all(LONG).await });
    until_they_wait(&mut admin, 1).await;
    let cut = "select pg_terminate_backend(pid) from pg_stat_activity
        where usename = 'open_fatura_checks'";
    admin.execute(cut).await.unwrap();
    assert!(!timeout(LONG, checking).await.unwrap().unwrap());
    admin.execute("rollback").await.unwrap();
    let mut app = server.place.postgres.connect(APP).await;
    let stopped = "select count(*) from integrity_failures";
    assert_eq!(server.company.get::<i64>(&mut app, stopped).await, 0);
    assert!(server.companies.check_all(LONG).await);
    // The same if nobody can say which companies there are.
    let revoke = "revoke execute on function companies_to_check from open_fatura_checks";
    admin.execute(revoke).await.unwrap();
    assert!(!server.companies.check_all(LONG).await);
}

/// Between the program and Postgres, as another machine. After `cut`, it disappears: the connections stay
/// open, and nothing goes through any more.
async fn another_machine(folder: &std::path::Path) -> (String, tokio::sync::watch::Sender<bool>) {
    let socket = folder.join(".s.PGSQL.5432");
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("postgres://{}/open_fatura", listener.local_addr().unwrap());
    let (cut, is_cut) = tokio::sync::watch::channel(false);
    tokio::spawn(async move {
        loop {
            let (mut near, _) = listener.accept().await.unwrap();
            let (socket, mut is_cut) = (socket.clone(), is_cut.clone());
            tokio::spawn(async move {
                let mut far = tokio::net::UnixStream::connect(socket).await.unwrap();
                let is_cut = async { is_cut.wait_for(|it| *it).await.is_ok() };
                tokio::select! {
                    _ = tokio::io::copy_bidirectional(&mut near, &mut far) => return,
                    _ = is_cut => {}
                }
                std::future::pending::<()>().await;
            });
        }
    });
    (address, cut)
}

/// Checking has no time limit, because a company can have any number of documents.
#[tokio::test]
async fn the_check_only_gives_up_if_postgres_is_gone() {
    let place = Place::new().await;
    let (address, cut) = another_machine(place.postgres.folder()).await;
    let variables = [("OPEN_FATURA_DATABASE".into(), address.into())];
    let outside = Outside {
        database: crate::config::Database::read(variables).unwrap(),
        ..place.outside.clone()
    };
    Company::new(&place.postgres, 1).await;
    let companies = Companies::open(&outside, common::producer()).await;
    let companies = Arc::new(companies.unwrap());
    let mut admin = place.postgres.connect(ADMIN).await;
    let lock = "begin; lock table cancellations in access exclusive mode";
    admin.execute(lock).await.unwrap();
    let pulse = 10 * SHORT;
    let check = || {
        let companies = Arc::clone(&companies);
        tokio::spawn(async move { companies.check_all(pulse).await })
    };
    // Something takes long, and it's still there.
    let checking = check();
    sleep(6 * pulse).await;
    assert!(!checking.is_finished());
    admin.execute("rollback").await.unwrap();
    assert!(timeout(LONG, checking).await.unwrap().unwrap());
    admin.execute(lock).await.unwrap();
    let checking = check();
    sleep(pulse).await;
    cut.send(true).unwrap();
    assert!(!timeout(LONG, checking).await.unwrap().unwrap());
    // The machine comes back, and the connection from before is still open and says nothing.
    admin.execute("rollback").await.unwrap();
    cut.send(false).unwrap();
    let start = Instant::now();
    while !companies.check_all(LONG).await {
        assert!(start.elapsed() < LONG);
    }
}

/// The machine disappears while the requests have every connection, and they are given up. When it comes back, those
/// connections are still open and say nothing, and the next requests need their places.
#[tokio::test]
async fn requests_work_again_when_the_machine_comes_back() {
    let place = Place::new().await;
    let company = Company::new(&place.postgres, 1).await;
    let (address, cut) = another_machine(place.postgres.folder()).await;
    let variables = [("OPEN_FATURA_DATABASE".into(), address.into())];
    let outside = Outside {
        database: crate::config::Database::read(variables).unwrap(),
        ..place.outside.clone()
    };
    let companies = Companies::open(&outside, common::producer()).await;
    let services = companies.unwrap().of(company.id).await.unwrap();
    let mut admin = place.postgres.connect(ADMIN).await;
    let lock = "begin; lock table sessions in access exclusive mode";
    admin.execute(lock).await.unwrap();
    let mut asked = tokio::task::JoinSet::new();
    for _ in 0..crate::services::CONNECTIONS {
        let (services, ana) = (Arc::clone(&services), company.ana.clone());
        asked.spawn(async move { services.access.session(&ana).await.is_ok() });
    }
    let start = Instant::now();
    let waiting = "select count(*) from pg_locks where not granted";
    while i64::from(crate::services::CONNECTIONS)
        > sqlx::query_scalar::<_, i64>(waiting)
            .fetch_one(&mut admin)
            .await
            .unwrap()
    {
        assert!(start.elapsed() < LONG, "they never got there");
        sleep(SHORT).await;
    }
    cut.send(true).unwrap();
    asked.shutdown().await;
    admin.execute("rollback").await.unwrap();
    cut.send(false).unwrap();
    let start = Instant::now();
    while services.access.session(&company.ana).await.is_err() {
        assert!(start.elapsed() < LONG, "the places never came back");
    }
}

/// Such as the one of a container that stopped. Nothing was done, so it can be asked again.
#[tokio::test]
async fn the_name_of_a_machine_can_go_away() {
    use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
    let options = PgConnectOptions::new_without_pgpass().host("base.invalid");
    let pool = PgPoolOptions::new().connect_lazy_with(options);
    let error = pool.acquire().await.unwrap_err();
    assert!(matches!(error, sqlx::Error::Io(_)), "{error:?}");
    let failure = format!("{:?}", crate::answer::not_done(&error));
    assert!(failure.contains("TryAgain"));
}

/// With its own Postgres, because the others would stop too. Killed, or as an administrator stops it.
#[tokio::test]
async fn a_database_that_goes_away_comes_back() {
    let place = Arc::new(Place::new().await);
    let limits = Limits::default();
    let mut server = Connected::start_in(place, limits, Screens::default()).await;
    let session = server.company.ana.clone();
    let ask = |request, body: &Value| asking(server.company.id, request, Uuid::nil(), body);
    let get = ask(Request::GetSession, &Value::Null).signed_in(&session);
    let sign_in = json!({"login": "ana", "password": made_up("right")});
    let sign_in = ask(Request::SignIn, &sign_in);
    let sign_out = ask(Request::SignOut, &Value::Null).signed_in(&session);
    for go_away in [common::Server::crash, common::Server::stop] {
        assert_eq!(server.send(&get).await.status, 200);
        // Nothing else holds it in this test.
        go_away(&mut Arc::get_mut(&mut server.place).unwrap().postgres);
        for (request, asking) in [(Request::GetSession, &get), (Request::SignIn, &sign_in)] {
            let got = server.send(asking).await;
            let problem = got.refuses(request, Code::TryAgain);
            assert!(problem.retry_after.is_some());
        }
        // And whoever leaves keeps the cookie, because the session didn't end.
        let got = server.send(&sign_out).await;
        got.refuses(Request::SignOut, Code::TryAgain);
        assert_eq!(got.header("set-cookie"), None);
        // The next check doesn't wait for a whole day.
        assert!(!server.companies.check_all(LONG).await);
        Arc::get_mut(&mut server.place).unwrap().postgres.restart();
        server.send_until(&get, 200).await;
        assert!(server.companies.check_all(LONG).await);
    }
}

/// Another tab leaves after the first look at the session, and before the answer.
#[tokio::test]
async fn a_session_that_ends_meanwhile_is_no_answer() {
    let server = Connected::usual().await;
    let session = &server.company.ana;
    let get = server.example(Request::GetSession);
    let mut slow = server.connect().await;
    let head = format!("{}Transfer-Encoding: chunked\r\n\r\n", get.head());
    slow.write_all(head.as_bytes()).await.unwrap();
    sleep(5 * SHORT).await;
    server.services.access.sign_out(session).await.unwrap();
    slow.write_all(b"0\r\n\r\n").await.unwrap();
    let got = read_all(&mut slow).await.remove(0);
    got.refuses(Request::GetSession, Code::SignedOut);
}

/// The first line of the log promises another one. If nothing ever comes back, that one says so, with the same
/// `support_id` that the person has.
#[tokio::test]
async fn what_never_ends_is_in_the_log_with_its_request() {
    let place = Arc::new(Place::new().await);
    let limits = Limits {
        answer: 10 * SHORT,
        // Long after, or a machine that stops for a moment would see the two at the same time.
        longest: 40 * SHORT,
        ..Limits::default()
    };
    let server = Connected::start_in(place, limits, Screens::default()).await;
    let invoice = Issuing::new(&server).await.issue().await;
    let mut admin = server.place.postgres.connect(ADMIN).await;
    let lock = "begin; lock table documents in access exclusive mode";
    admin.execute(lock).await.unwrap();
    let request = Request::GetDocument;
    let ask = asking(server.company.id, request, invoice.id, &Value::Null);
    let got = server.send(&ask.signed_in(&server.company.ana)).await;
    let problem = got.refuses(request, Code::InternalError);
    let id = problem.support_id.unwrap();
    let of_it = || -> Vec<String> {
        let lines = log::WRITTEN.with_borrow(Vec::clone).into_iter();
        lines.filter(|it| it.starts_with(&id)).collect()
    };
    let limit = Instant::now() + LONG;
    while of_it().len() < 2 && Instant::now() < limit {
        sleep(SHORT).await;
    }
    let [first, second] = &of_it()[..] else {
        panic!("{:?}", of_it());
    };
    assert!(first.ends_with("another line says how it ends"), "{first}");
    assert!(
        second.ends_with("it never ended, and was given up"),
        "{second}"
    );
}

/// Looking at the session and answering have one time for both, or a proxy would give up first.
#[tokio::test]
async fn nobody_waits_twice() {
    let place = Arc::new(Place::new().await);
    let limits = Limits {
        answer: 20 * SHORT,
        ..Limits::default()
    };
    let server = Connected::start_in(place, limits, Screens::default()).await;
    let invoice = Issuing::new(&server).await.issue().await;
    let print = server.place.postgres.folder().join("print");
    fs::write(&print, "#!/bin/sh\ncat >/dev/null\nsleep 5\n").unwrap();
    let mut admin = server.place.postgres.connect(ADMIN).await;
    let lock = "begin; lock table sessions in access exclusive mode";
    admin.execute(lock).await.unwrap();
    let request = Request::PrintDocument;
    let ask = asking(server.company.id, request, invoice.id, &Value::Null);
    let ask = ask.signed_in(&server.company.ana);
    let start = Instant::now();
    let (got, ()) = tokio::join!(server.send(&ask), async {
        sleep(limits.answer * 3 / 4).await;
        admin.execute("rollback").await.unwrap();
    });
    got.refuses(request, Code::InternalError);
    assert!(start.elapsed() < limits.answer * 3 / 2);
    // While nothing that was asked for started, it can be asked again.
    admin.execute(lock).await.unwrap();
    server.send(&ask).await.refuses(request, Code::TryAgain);
    admin.execute("rollback").await.unwrap();
}

/// Whoever signed in always has the other places.
#[tokio::test]
async fn requests_without_a_session_have_places_of_their_own() {
    let place = Arc::new(Place::new().await);
    let limits = Limits {
        requests: 4,
        strangers: 2,
        checks: 1,
        room: 2 * SHORT,
        ..Limits::default()
    };
    let all = Limits::default();
    assert!(all.strangers + all.checks <= all.requests as usize / 2);
    let server = Connected::start_in(place, limits, Screens::default()).await;
    let mut admin = server.place.postgres.connect(ADMIN).await;
    let lock = async |admin: &mut PgConnection, table: &str| {
        let lock = format!("begin; lock table {table} in access exclusive mode");
        admin.execute(AssertSqlSafe(lock)).await.unwrap();
    };
    // More than there are places, and none of them ends.
    lock(&mut admin, "failed_sign_ins").await;
    let mut waiting = Vec::new();
    for _ in 0..limits.requests + 1 {
        let body = json!({"login": name("nobody"), "password": made_up("right")});
        let ask = asking(server.company.id, Request::SignIn, Uuid::nil(), &body);
        let mut one = server.connect().await;
        one.write_all(&ask.bytes()).await.unwrap();
        waiting.push(one);
    }
    // Until each one has a place or was refused. With only some of them there, one place too many wouldn't be noticed. Whoever
    // signed in looks every time, also right after the others are refused.
    let get = server.example(Request::GetCompany);
    let limit = Instant::now() + 3 * LONG;
    loop {
        let mut answered = 0;
        for one in &waiting {
            let said = timeout(SHORT / 100, one.peek(&mut [0])).await;
            answered += i64::from(said.is_ok());
        }
        let there = at_the_lock(&mut admin).await;
        assert_eq!(server.send(&get).await.status, 200);
        if there + answered == waiting.len() as i64 {
            assert_eq!(there, limits.strangers as i64);
            break;
        }
        assert!(
            Instant::now() < limit,
            "{there} got to the lock and {answered} were answered, of {}",
            waiting.len()
        );
        sleep(SHORT / 10).await;
    }
    let about = server.example(Request::AboutCode);
    let got = server.send(&about).await;
    got.refuses(Request::AboutCode, Code::TryAgain);
    admin.execute("rollback").await.unwrap();
    drop(waiting);
    let mut left = LONG;
    while server.send(&about).await.status == 503 {
        left = left.checked_sub(SHORT).unwrap();
        sleep(SHORT).await;
    }

    // The sessions that are being looked at also have theirs.
    lock(&mut admin, "sessions").await;
    let mut first = server.connect().await;
    let ask = get.clone().cookie(&made_up_cookie(server.company.id));
    first.write_all(&ask.bytes()).await.unwrap();
    until_they_wait(&mut admin, limits.checks as i64).await;
    let got = server.send(&get).await;
    got.refuses(Request::GetCompany, Code::TryAgain);
    let got = server.send(&server.example(Request::SignOut)).await;
    got.refuses(Request::SignOut, Code::TryAgain);
    admin.execute("rollback").await.unwrap();
    assert_eq!(server.send_until(&get, 200).await.status, 200);
}

/// It takes memory until it leaves, so whoever doesn't read it has fewer places.
#[tokio::test]
async fn an_answer_keeps_its_place_until_it_leaves() {
    let place = Arc::new(Place::new().await);
    let limits = Limits {
        person: 1,
        room: SHORT,
        ..Limits::default()
    };
    let server = Connected::start_in(place, limits, Screens::default()).await;
    let invoice = Issuing::new(&server).await.issue().await;
    let print = server.place.postgres.folder().join("print");
    let script = "#!/bin/sh\ncat >/dev/null\nprintf '%%PDF-1.7\\n'\n\
                  head -c 20000000 /dev/zero\nprintf '%%%%EOF\\n'\n";
    fs::write(&print, script).unwrap();
    let request = Request::PrintDocument;
    let ask = asking(server.company.id, request, invoice.id, &Value::Null);
    let ask = ask.signed_in(&server.company.ana);
    let mut reader = server.connect().await;
    reader.write_all(&ask.bytes()).await.unwrap();
    timeout(LONG, reader.readable()).await.unwrap().unwrap();
    let get = server.example(Request::GetCompany);
    let got = server.send(&get).await;
    got.refuses(Request::GetCompany, Code::TryAgain);
    let got = read_all(&mut reader).await.remove(0);
    let printed = got.answers(request);
    assert!(printed["pdf"].as_str().unwrap().len() > 20_000_000 * 4 / 3);
    assert_eq!(server.send_until(&get, 200).await.status, 200);
}

/// The places are of the person, however many times they signed in.
#[tokio::test]
async fn nobody_takes_all_the_places() {
    let limits = Limits {
        person: 1,
        room: SHORT,
        ..Limits::default()
    };
    assert!(Limits::default().person < limits.requests as usize / 4);
    let server = Connected::start(limits, Screens::default()).await;
    let login = person(&server, "rita").await;
    let access = &server.services.access;
    let again = async || access.sign_in(&login, made_up("right")).await.unwrap();
    let (first, second) = (again().await, again().await);
    let request = Request::SaveDraft;
    let draft = server.example(request).signed_in(&first);
    // One that is still getting here.
    let mut slow = server.connect().await;
    let head = format!("{}Content-Length: 1000\r\n\r\n{{", draft.head());
    slow.write_all(head.as_bytes()).await.unwrap();
    server.send_until(&draft, 503).await;
    for session in [&first, &second] {
        let get = server.example(Request::GetSession).signed_in(session);
        let got = server.send(&get).await;
        got.refuses(Request::GetSession, Code::TryAgain);
    }
    // Someone else has their own.
    let get = server.example(Request::GetSession);
    assert_eq!(server.send(&get).await.status, 200);
    drop(slow);
    let get = server.example(Request::GetSession).signed_in(&second);
    assert_eq!(server.send_until(&get, 200).await.status, 200);
}

/// A cookie that only looks right has no place for a draft, and no memory.
#[tokio::test]
async fn only_who_is_signed_in_sends_a_draft() {
    let server = Connected::usual().await;
    let draft = server.example(Request::SaveDraft);
    let made_up = draft.cookie(&made_up_cookie(server.company.id));
    let got = server.send(&made_up.body(longest_draft())).await;
    got.refuses(Request::SaveDraft, Code::SignedOut);
}
