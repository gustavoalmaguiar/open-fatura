// SPDX-License-Identifier: AGPL-3.0-or-later
//! Signing in and out, codes and passwords. docs/contrato.md says what happens when an answer gets lost.

use crate::answer::{Answer, Failure, busy, invalid_fields, not_done, too_many_attempts};
use crate::asked::Asked;
use crate::companies::{Companies, Glance, NoCompany};
use crate::log::Cause;
use crate::refusals::fields;
use crate::services::Services;
use crate::session::{self, Open};
use open_fatura_servidor::{Access, AccessError, Session, SignedIn, check_choices};
use open_fatura_servidor_contract as contract;
use open_fatura_servidor_contract::{Code, FieldCode, FieldProblem};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use tokio::task::JoinSet;
use tokio::time::timeout;
use uuid::Uuid;

/// Some places for each person, so that nobody takes the ones of everybody. By person and not by session,
/// because anyone can sign in many times.
#[derive(Debug)]
pub(crate) struct Places {
    each: usize,
    patience: Duration,
    /// Only the people who are asking for something now.
    people: Mutex<HashMap<String, Arc<Semaphore>>>,
}

impl Places {
    pub fn new(each: usize, patience: Duration) -> Self {
        Self {
            each,
            patience,
            people: Mutex::default(),
        }
    }

    /// Waits a little for one of their other requests to end.
    pub async fn one_for(&self, person: &str) -> Result<OwnedSemaphorePermit, Failure> {
        let theirs = {
            let mut people = self.people.lock().unwrap_or_else(PoisonError::into_inner);
            // Whoever has a place, or waits for one, also has the semaphore.
            people.retain(|_, places| Arc::strong_count(places) > 1);
            let theirs = people
                .entry(person.into())
                .or_insert_with(|| Arc::new(Semaphore::new(self.each)));
            Arc::clone(theirs)
        };
        match timeout(self.patience, theirs.acquire_owned()).await {
            Ok(Ok(place)) => Ok(place),
            _ => Err(busy().because("this person has too many requests")),
        }
    }
}

/// What the library says, in the codes of the contract. Without a `_`, so that a new error doesn't compile
/// until someone chooses its code. `chosen` is the name of the field with the new password.
pub(crate) fn refused(error: AccessError, chosen: &str) -> Failure {
    let field = |field: &str, code| invalid_fields(vec![FieldProblem::in_field(field, code)]);
    match error {
        AccessError::WrongCredentials => Code::WrongCredentials.into(),
        AccessError::WrongPassword => Code::WrongPassword.into(),
        AccessError::TooManyAttempts { seconds } | AccessError::TooManyNames { seconds } => {
            too_many_attempts(seconds)
        }
        AccessError::SignedOut => Code::SignedOut.into(),
        AccessError::MustChangePassword => Code::MustChangePassword.into(),
        AccessError::NotInCompany => Code::NotFound.into(),
        AccessError::NotAllowed => Code::NotAllowed.into(),
        AccessError::InvalidCode => Code::InvalidCode.into(),
        AccessError::LoginTaken => Code::LoginTaken.into(),
        AccessError::InvalidLogin => field("login", FieldCode::InvalidLogin),
        AccessError::PasswordTooShort => {
            let problem = FieldProblem::in_field(chosen, FieldCode::TooShort);
            invalid_fields(vec![problem.with_value("15")])
        }
        AccessError::PasswordTooLong => field(chosen, FieldCode::TooLong),
        AccessError::SamePassword => field(chosen, FieldCode::SamePassword),
        AccessError::PasswordIsLogin => field(chosen, FieldCode::PasswordIsLogin),
        AccessError::RestoredCopy => Failure::from(Code::CompanyUnavailable)
            .because("the database is a copy that was put back"),
        AccessError::NewerDatabase => Failure::from(Code::CompanyUnavailable)
            .because("the tables are of a newer version of the program"),
        AccessError::Busy => busy().because("too many people at the same time"),
        AccessError::Failed(_) => Failure::internal("random numbers or Argon2id failed"),
        AccessError::Database(error) => not_done(&error),
        // The same as for someone of another company.
        AccessError::UnknownMember => Code::NotFound.into(),
        AccessError::UserCodeTaken => Code::UserCodeTaken.into(),
        AccessError::AlreadyInvited => Code::AlreadyInvited.into(),
        AccessError::InvitationUsed => Code::InvitationUsed.into(),
        AccessError::LastAdministrator => Code::LastAdministrator.into(),
        AccessError::CodeForOneself => Code::CodeForOneself.into(),
        AccessError::NeedsInvitation => Code::NeedsInvitation.into(),
        AccessError::Changed => Code::ChangedMeanwhile.into(),
        AccessError::SeriesAlreadyCreated => Code::SeriesAlreadyCreated.into(),
        AccessError::Fields(problems) => invalid_fields(fields(problems)),
        // Only for whoever runs the installation, and never through a request. Nobody works in two companies of a
        // database any more.
        AccessError::AlreadyMember
        | AccessError::OnlyInstallation
        | AccessError::InvalidNif
        | AccessError::UnknownLogin
        | AccessError::UnknownCompany
        | AccessError::AnotherCompany => Failure::internal("an error of running the installation"),
        AccessError::Invalid(_) => Failure::internal("a rule of the tables refused it"),
    }
}

/// For the requests that choose no password.
pub(crate) fn refused_here(error: AccessError) -> Failure {
    refused(error, "")
}

/// Who it is, for a request that needs a session. Whoever has to choose another password can only do
/// that, see who they are and leave.
pub(crate) async fn who_asks(
    access: &Access,
    session: &Session,
    request: contract::Request,
) -> Result<SignedIn, Failure> {
    let person = access.session(session).await.map_err(refused_here)?;
    let waits_for_password = request.spec().errors.contains(&Code::MustChangePassword);
    if person.must_change_password && waits_for_password {
        return Err(Code::MustChangePassword.into());
    }
    Ok(person)
}

/// The least that a wrong password takes. The work is the same if there is no such company, and this hides what is
/// left: asking its database takes a few milliseconds.
const WRONG_TAKES: Duration = Duration::from_millis(400);
/// The same with a NIF, where even a company that doesn't answer can't be told apart from one that doesn't exist.
const WRONG_NIF_TAKES: Duration = Duration::from_millis(2000);
/// So whatever is only of that company has to end before that.
const NIF_TAKES: Duration = Duration::from_millis(1500);

pub(crate) async fn sign_in(companies: &Companies, asked: &Asked) -> Result<Answer, Failure> {
    let until = Instant::now() + WRONG_TAKES;
    let contract::SignIn { login, password } = asked.body()?;
    let company = asked.company()?;
    let password = password.expose();
    let entered = match companies.of(company).await {
        Ok(services) => enter(company, &services.access, &login, password, asked).await,
        Err(NoCompany::Unknown) => Err(companies.passwords().pretend(&login, password).await),
        Err(why) => return Err(why.into()),
    };
    entered.map_err(|error| {
        let is_wrong = matches!(error, AccessError::WrongCredentials);
        let failure = refused_here(error);
        match is_wrong {
            true => failure.not_before(until),
            false => failure,
        }
    })
}

/// Nobody finds out here which companies use the program, by the answer or by how long it takes. Whatever is only of
/// one company is a wrong password: having to wait after too many attempts, or a database that doesn't answer.
pub(crate) async fn sign_in_by_nif(
    companies: &Companies,
    asked: &Asked,
) -> Result<Answer, Failure> {
    let start = Instant::now();
    let contract::SignInByNif {
        nif,
        login,
        password,
    } = asked.body()?;
    let nif = company_nif(&nif).ok_or_else(|| {
        let problem = FieldProblem::in_field("nif", FieldCode::InvalidCompanyNif);
        invalid_fields(vec![problem])
    })?;
    // The same for every NIF, so it can be said.
    if !companies.is_there().await {
        return Err(busy().because("nobody could reach Postgres"));
    }
    let password = password.expose();
    let entering = async {
        let company = companies.with_nif(&nif)?;
        let services = companies.of(company).await.ok()?;
        let entered = enter(company, &services.access, &login, password, asked).await;
        if matches!(
            entered,
            Err(AccessError::Database(_) | AccessError::RestoredCopy)
        ) {
            companies.doubt(company);
        }
        Some(entered)
    };
    let entered = match timeout(NIF_TAKES, entering).await {
        Ok(Some(entered)) => entered,
        // The work of a wrong password, as with any other NIF.
        _ => Err(companies.passwords().pretend(&login, password).await),
    };
    entered.map_err(|error| match error {
        // Every company has the same places for passwords.
        AccessError::Busy => refused_here(AccessError::Busy),
        _ => Failure::from(Code::WrongCredentials).not_before(start + WRONG_NIF_TAKES),
    })
}

/// As people write it: with spaces or with the country. `None` if it can't be the one of a company here.
fn company_nif(text: &str) -> Option<String> {
    let text: String = text.split_whitespace().collect();
    let nif = match text.get(..2) {
        Some(country) if country.eq_ignore_ascii_case("PT") => &text[2..],
        _ => &text,
    };
    let is_nif = nif.len() == 9 && nif.bytes().all(|it| it.is_ascii_digit());
    is_nif.then(|| nif.into())
}

async fn enter(
    company: Uuid,
    access: &Access,
    login: &str,
    password: &str,
    asked: &Asked,
) -> Result<Answer, AccessError> {
    let session = access.sign_in(login, password).await?;
    // If this fails, nobody gets the new session, and signing in again is always possible.
    let content = match session_of(company, access, &session).await {
        // Someone who left the company.
        Err(AccessError::SignedOut) => {
            let _ = access.sign_out(&session).await;
            return Err(AccessError::WrongCredentials);
        }
        content => content?,
    };
    if let Some(old) = asked.open.iter().find(|it| it.company == company) {
        // The browser is about to forget it, and then nobody could end it. It ends by itself if this fails.
        let _ = access.sign_out(&old.session).await;
    }
    let failed = |_| AccessError::Failed("the answer couldn't be written".into());
    let cookies = session::start(company, &session, &asked.open).map_err(failed)?;
    Ok(Answer::json(&content)
        .map_err(failed)?
        .with_cookies(cookies))
}

pub(crate) async fn get_session(access: &Access, asked: &Asked) -> Result<Answer, Failure> {
    let content = session_of(asked.company()?, access, asked.session()?).await;
    Answer::json(&content.map_err(refused_here)?)
}

async fn session_of(
    company: Uuid,
    access: &Access,
    session: &Session,
) -> Result<contract::Session, AccessError> {
    let about = access.about_session(session, company).await?;
    if about.membership.is_none() && !about.must_change_password {
        return Err(AccessError::SignedOut);
    }
    Ok(contract::Session {
        entry: session.entry(),
        company_id: company,
        company_name: about.company_name,
        company_nif: about.company_nif,
        login: about.login,
        must_change_password: about.must_change_password,
        membership: about
            .membership
            .map(|(user_code, is)| contract::Membership {
                user_code,
                role: role(is),
            }),
    })
}

/// Asks the companies of all these sessions, some at a time.
async fn ask_all<T: Send + 'static, F: Future<Output = Result<T, AccessError>> + Send>(
    companies: &Arc<Companies>,
    asked: &Asked,
    ask: impl Fn(Access, Open) -> F + Clone + Send + Sync + 'static,
) -> Vec<(Uuid, Glance<T>)> {
    let mut asking = JoinSet::new();
    // A browser never has more, because `session::start` makes it forget the others.
    for open in asked.open.iter().take(session::MOST).cloned() {
        let (companies, ask) = (Arc::clone(companies), ask.clone());
        asking.spawn(async move {
            let company = open.company;
            (
                company,
                companies.glance(company, |access| ask(access, open)).await,
            )
        });
    }
    asking.join_all().await
}

/// Where this browser is signed in. A session that ended isn't there, and its cookie does no harm.
pub(crate) async fn list_sessions(
    companies: &Arc<Companies>,
    asked: &Asked,
) -> Result<Answer, Failure> {
    let ask =
        async |access: Access, open: Open| session_of(open.company, &access, &open.session).await;
    let (mut items, mut unanswered) = (Vec::new(), Vec::new());
    for (company, answer) in ask_all(companies, asked, ask).await {
        match answer {
            Glance::Said(Ok(session)) => items.push(session),
            Glance::Said(Err(AccessError::SignedOut)) | Glance::Unknown => {}
            _ => unanswered.push(company),
        }
    }
    items.sort_by_cached_key(|it| {
        (
            it.must_change_password,
            it.company_name.to_lowercase(),
            it.company_id,
        )
    });
    unanswered.sort();
    Answer::json(&contract::Sessions { items, unanswered })
}

/// The browser only forgets the ones that ended.
pub(crate) async fn sign_out_of_all(
    companies: &Arc<Companies>,
    asked: &Asked,
) -> Result<Answer, Failure> {
    let ask = async |access: Access, open: Open| access.sign_out(&open.session).await;
    let (mut cookies, mut unanswered) = (Vec::new(), Vec::new());
    for (company, answer) in ask_all(companies, asked, ask).await {
        match answer {
            // Nobody can have a session in a company that doesn't exist.
            Glance::Said(Ok(())) | Glance::Unknown => cookies.push(session::end(company)?),
            _ => unanswered.push(company),
        }
    }
    unanswered.sort();
    Ok(Answer::json(&contract::SignedOutOfAll { unanswered })?.with_cookies(cookies))
}

pub(crate) fn role(role: open_fatura_servidor::Role) -> contract::Role {
    match role {
        open_fatura_servidor::Role::Admin => contract::Role::Admin,
        open_fatura_servidor::Role::Member => contract::Role::Member,
        open_fatura_servidor::Role::Reader => contract::Role::Reader,
    }
}

/// The browser only forgets the session after it ended.
pub(crate) async fn sign_out(companies: &Companies, asked: &Asked) -> Result<Answer, Failure> {
    let company = asked.company()?;
    if let Some(session) = asked.old_session() {
        match companies.of(company).await {
            Ok(services) => services
                .access
                .sign_out(session)
                .await
                .map_err(refused_here)?,
            // Nobody can have a session there.
            Err(NoCompany::Unknown) => {}
            Err(why) => return Err(why.into()),
        }
    }
    Ok(Answer::nothing().with_cookies(vec![session::end(company)?]))
}

/// For a code, which a company that doesn't exist never has.
async fn with_code(companies: &Companies, asked: &Asked) -> Result<Arc<Services>, Failure> {
    companies
        .of(asked.company()?)
        .await
        .map_err(|why| match why {
            NoCompany::Unknown => Code::InvalidCode.into(),
            why => why.into(),
        })
}

fn code(text: &contract::Secret) -> Result<open_fatura_servidor::Code, Failure> {
    let code = open_fatura_servidor::Code::parse(text.expose());
    code.ok_or(Code::InvalidCode.into())
}

pub(crate) async fn about_code(companies: &Companies, asked: &Asked) -> Result<Answer, Failure> {
    let about: contract::AboutCode = asked.body()?;
    let services = with_code(companies, asked).await?;
    let used_for = services.access.about(&code(&about.code)?).await;
    Answer::json(&match used_for.map_err(refused_here)? {
        open_fatura_servidor::CodeUse::Invitation { company_name, name } => {
            contract::CodeUse::Invitation { company_name, name }
        }
        open_fatura_servidor::CodeUse::Recovery { login } => contract::CodeUse::Recovery { login },
    })
}

/// It opens no session. Nothing can fail after the code is used, or someone would be told to try again with
/// one that doesn't work any more.
pub(crate) async fn redeem_code(companies: &Companies, asked: &Asked) -> Result<Answer, Failure> {
    let content = asked.body()?;
    let services = with_code(companies, asked).await?;
    let access = &services.access;
    let joining = async {
        let login = match content {
            contract::RedeemCode::Join {
                code: text,
                login,
                password,
            } => {
                let problems = check_choices(&login, password.expose());
                if !problems.is_empty() {
                    return Err(all_of(problems));
                }
                let (code, password) = (code(&text)?, password.expose());
                // First, because `join` counts a name that is taken against the code.
                match come_back(access, &code, &login, password).await {
                    Some(back) => back,
                    None => access.join(&code, &login, password).await,
                }
            }
            contract::RedeemCode::Recover {
                code: text,
                password,
            } => access.recover(&code(&text)?, password.expose()).await,
        };
        login.map_err(|error| refused(error, "password"))
    };
    let login = services.save(true, joining).await?;
    Answer::json(&contract::RedeemedCode { login })
}

/// Someone who left the company and was invited again. With the name and the password that they had, they are the
/// same person as before, with the same user code in SAF-T. `None` for anyone else, who can only choose a new name.
async fn come_back(
    access: &Access,
    code: &open_fatura_servidor::Code,
    login: &str,
    password: &str,
) -> Option<Result<String, AccessError>> {
    // Without a code that works, nobody tries passwords here.
    match access.about(code).await {
        Ok(open_fatura_servidor::CodeUse::Invitation { .. }) => {}
        Ok(_) => return Some(Err(AccessError::InvalidCode)),
        Err(error) => return Some(Err(error)),
    }
    // Otherwise the first thing that a new account had would be a wrong password.
    match access.is_taken(code, login).await {
        Ok(true) => {}
        Ok(false) => return None,
        Err(error) => return Some(Err(error)),
    }
    let session = match access.sign_in(login, password).await {
        Ok(session) => session,
        Err(AccessError::WrongCredentials) => return None,
        Err(error) => {
            // The name is taken, so this only counts against the code. Otherwise it would say who is here for ever.
            let _ = access.join(code, login, password).await;
            return Some(Err(error));
        }
    };
    let accepted = access.accept(&session, code).await;
    // Whoever uses a code signs in next, as everybody else.
    let _ = access.sign_out(&session).await;
    Some(accepted.map_err(|error| match error {
        // They never left.
        AccessError::AlreadyMember => AccessError::LoginTaken,
        error => error,
    }))
}

/// Everything to correct, in one answer.
fn all_of(problems: Vec<AccessError>) -> Failure {
    let mut errors = Vec::new();
    for problem in problems {
        let failure = refused(problem, "password");
        match failure.into_errors() {
            Ok(more) => errors.extend(more),
            Err(other) => return other,
        }
    }
    invalid_fields(errors)
}

/// Every session of the person ends, also in other browsers. This one gets another.
pub(crate) async fn change_password(access: &Access, asked: &Asked) -> Result<Answer, Failure> {
    let contract::ChangePassword { current, new } = asked.body()?;
    let session = asked.session()?;
    let changed = access.change_password(session, current.expose(), new.expose());
    let session = changed.await.map_err(|error| refused(error, "new"))?;
    // Nothing here asks the database again: the password already changed.
    let entry = session.entry();
    let cookies = session::start(asked.company()?, &session, &asked.open)?;
    Ok(Answer::json(&contract::NewEntry { entry })?.with_cookies(cookies))
}

impl From<NoCompany> for Failure {
    fn from(why: NoCompany) -> Self {
        match why {
            // Whoever has something better to say never gets here.
            NoCompany::Unknown => Code::NotFound.into(),
            NoCompany::Broken => Code::CompanyUnavailable.into(),
            NoCompany::Unavailable => busy().because("nobody could connect to the company"),
            NoCompany::Busy => busy().because("other companies have all the connections"),
        }
    }
}

/// For the log of what runs without anyone asking.
pub(crate) fn cause(error: &AccessError) -> Cause {
    match error {
        AccessError::Database(error) => error.into(),
        _ => "not an error of Postgres".into(),
    }
}
