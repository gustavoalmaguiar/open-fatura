// SPDX-License-Identifier: AGPL-3.0-or-later
//! Signing in and out, codes and passwords. docs/contrato.md says what happens when an answer gets lost.

use crate::answer::{Answer, Failure, busy, invalid_fields, not_done, too_many_attempts};
use crate::asked::Asked;
use crate::log::Cause;
use crate::refusals::fields;
use crate::session;
use open_fatura_servidor::{Access, AccessError, Session, SignedIn, check_choices};
use open_fatura_servidor_contract as contract;
use open_fatura_servidor_contract::{Code, FieldCode, FieldProblem};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use tokio::time::timeout;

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
        AccessError::AlreadyMember => Code::AlreadyMember.into(),
        AccessError::InvalidLogin => field("login", FieldCode::InvalidLogin),
        AccessError::PasswordTooShort => {
            let problem = FieldProblem::in_field(chosen, FieldCode::TooShort);
            invalid_fields(vec![problem.with_value("15")])
        }
        AccessError::PasswordTooLong => field(chosen, FieldCode::TooLong),
        AccessError::SamePassword => field(chosen, FieldCode::SamePassword),
        AccessError::PasswordIsLogin => field(chosen, FieldCode::PasswordIsLogin),
        AccessError::Busy => busy().because("too many people at the same time"),
        AccessError::Failed(_) => Failure::internal("random numbers or Argon2id failed"),
        AccessError::Database(error) => not_done(&error),
        // The same as for someone of another company.
        AccessError::UnknownMember => Code::NotFound.into(),
        AccessError::UserCodeTaken => Code::UserCodeTaken.into(),
        AccessError::AlreadyInvited => Code::AlreadyInvited.into(),
        AccessError::InvitationUsed => Code::InvitationUsed.into(),
        AccessError::LastAdministrator => Code::LastAdministrator.into(),
        AccessError::OnlyInstallation => Code::OnlyInstallation.into(),
        AccessError::CodeForOneself => Code::CodeForOneself.into(),
        AccessError::NeedsInvitation => Code::NeedsInvitation.into(),
        AccessError::Changed => Code::ChangedMeanwhile.into(),
        AccessError::Fields(problems) => invalid_fields(fields(problems)),
        // Only for whoever runs the installation, and never through a request.
        AccessError::InvalidNif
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

pub(crate) async fn sign_in(access: &Access, asked: &Asked) -> Result<Answer, Failure> {
    let contract::SignIn { login, password } = asked.body()?;
    let signed_in = access.sign_in(&login, password.expose()).await;
    let session = signed_in.map_err(refused_here)?;
    // If this fails, nobody gets the new session, and signing in again is always possible.
    let answer = session_of(access, &session).await?;
    if let Some(old) = asked.old_session() {
        // The browser is about to forget it, and then nobody could end it. It ends by itself if this fails.
        let _ = access.sign_out(old).await;
    }
    Ok(answer.with_cookie(session::start(&session)?))
}

pub(crate) async fn get_session(access: &Access, asked: &Asked) -> Result<Answer, Failure> {
    session_of(access, asked.session()?).await
}

async fn session_of(access: &Access, session: &Session) -> Result<Answer, Failure> {
    let companies = access.companies(session).await.map_err(refused_here)?;
    // Afterwards, because someone whose session just ended has no companies, and that isn't an answer.
    let person = access.session(session).await.map_err(refused_here)?;
    let companies = companies.into_iter().map(|it| contract::Membership {
        company_id: it.company,
        company_name: it.company_name,
        user_code: it.user_code,
        role: role(it.role),
    });
    Answer::json(&contract::Session {
        entry: session.entry(),
        login: person.login,
        must_change_password: person.must_change_password,
        companies: companies.collect(),
    })
}

pub(crate) fn role(role: open_fatura_servidor::Role) -> contract::Role {
    match role {
        open_fatura_servidor::Role::Admin => contract::Role::Admin,
        open_fatura_servidor::Role::Member => contract::Role::Member,
        open_fatura_servidor::Role::Reader => contract::Role::Reader,
    }
}

/// The browser only forgets the session after it ended.
pub(crate) async fn sign_out(access: &Access, asked: &Asked) -> Result<Answer, Failure> {
    if let Some(session) = asked.old_session() {
        access.sign_out(session).await.map_err(refused_here)?;
    }
    Ok(Answer::nothing().with_cookie(session::end()?))
}

fn code(text: &contract::Secret) -> Result<open_fatura_servidor::Code, Failure> {
    let code = open_fatura_servidor::Code::parse(text.expose());
    code.ok_or(Code::InvalidCode.into())
}

pub(crate) async fn about_code(access: &Access, asked: &Asked) -> Result<Answer, Failure> {
    let about: contract::AboutCode = asked.body()?;
    let used_for = access.about(&code(&about.code)?).await;
    Answer::json(&match used_for.map_err(refused_here)? {
        open_fatura_servidor::CodeUse::Invitation { company_name, name } => {
            contract::CodeUse::Invitation { company_name, name }
        }
        open_fatura_servidor::CodeUse::Recovery { login } => contract::CodeUse::Recovery { login },
    })
}

/// It opens no session. Nothing can fail after the code is used, or someone would be told to try again with
/// one that doesn't work any more.
pub(crate) async fn redeem_code(access: &Access, asked: &Asked) -> Result<Answer, Failure> {
    let login = match asked.body()? {
        contract::RedeemCode::Join {
            code: text,
            login,
            password,
        } => {
            let problems = check_choices(&login, password.expose());
            if !problems.is_empty() {
                return Err(all_of(problems));
            }
            access.join(&code(&text)?, &login, password.expose()).await
        }
        contract::RedeemCode::Accept { code: text } => {
            access.accept(asked.same_session()?, &code(&text)?).await
        }
        contract::RedeemCode::Recover {
            code: text,
            password,
        } => access.recover(&code(&text)?, password.expose()).await,
    };
    let login = login.map_err(|error| refused(error, "password"))?;
    Answer::json(&contract::RedeemedCode { login })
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
    Ok(Answer::json(&contract::NewEntry { entry })?.with_cookie(session::start(&session)?))
}

/// For the log of what runs without anyone asking.
pub(crate) fn cause(error: &AccessError) -> Cause {
    match error {
        AccessError::Database(error) => error.into(),
        _ => "not an error of Postgres".into(),
    }
}
