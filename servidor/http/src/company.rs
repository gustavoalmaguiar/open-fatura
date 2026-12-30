// SPDX-License-Identifier: AGPL-3.0-or-later
//! The people and the data of a company, for its administrators. The database is what refuses everybody else.
//! docs/contrato.md says what happens when an answer gets lost.

use crate::answer::{Answer, Failure, invalid};
use crate::asked::{Asked, Revision};
use crate::people::{refused_here, role};
use open_fatura_servidor::{
    Access, Colleague, CompanyDetails, Invitation, NewCode, PendingInvitation, Role,
};
use open_fatura_servidor_contract as contract;
use open_fatura_servidor_contract::{Code, FieldCode, NewSecret};

/// The one that whoever asks had read.
fn read_revision(asked: &Asked) -> Result<i64, Failure> {
    match asked.revision.ok_or(Code::PreconditionRequired)? {
        Revision::Read(revision) => Ok(revision),
        // Neither a person nor a company is created here.
        Revision::New => Err(invalid("", FieldCode::Invalid)),
    }
}

fn chosen_role(role: contract::Role) -> Role {
    match role {
        contract::Role::Admin => Role::Admin,
        contract::Role::Member => Role::Member,
        contract::Role::Reader => Role::Reader,
    }
}

/// The only answer that has the code.
fn new_code(new: &NewCode) -> Result<Answer, Failure> {
    Answer::json(&contract::NewCode {
        code: NewSecret::new(new.code.expose()),
        ends_at: new.ends_at,
    })
}

pub(crate) async fn list_people(access: &Access, asked: &Asked) -> Result<Answer, Failure> {
    let staff = access.people(asked.company()?, asked.session()?).await;
    let staff = staff.map_err(refused_here)?;
    let person = |it: Colleague| contract::Person {
        id: it.user,
        revision: it.revision,
        user_code: it.user_code,
        name: it.name,
        role: role(it.role),
        has_left: it.has_left,
        can_sign_in: it.can_sign_in,
        joined_at: it.joined_at,
        invited_by: it.invited_by,
    };
    let invitation = |it: PendingInvitation| contract::Invitation {
        id: it.id,
        user_code: it.user_code,
        name: it.name,
        role: role(it.role),
        ends_at: it.ends_at,
    };
    Answer::json(&contract::People {
        items: staff.people.into_iter().map(person).collect(),
        invitations: staff.invitations.into_iter().map(invitation).collect(),
    })
}

pub(crate) async fn invite_person(access: &Access, asked: &Asked) -> Result<Answer, Failure> {
    let contract::InvitePerson {
        user_code,
        name,
        role,
    } = asked.body()?;
    let person = Invitation {
        user_code: &user_code,
        name: &name,
        role: chosen_role(role),
    };
    let new = access.invite(asked.company()?, asked.session()?, person);
    new_code(&new.await.map_err(refused_here)?)
}

pub(crate) async fn withdraw_invitation(access: &Access, asked: &Asked) -> Result<Answer, Failure> {
    let (company, session, id) = (asked.company()?, asked.session()?, asked.id()?);
    let withdrawn = access.withdraw_invitation(company, session, id).await;
    withdrawn.map_err(refused_here)?;
    Ok(Answer::nothing())
}

pub(crate) async fn change_person(access: &Access, asked: &Asked) -> Result<Answer, Failure> {
    let contract::ChangePerson { name, role } = asked.body()?;
    let (company, session, id) = (asked.company()?, asked.session()?, asked.id()?);
    let revision = read_revision(asked)?;
    let changed = access.change_member(company, session, id, revision, &name, chosen_role(role));
    let revision = changed.await.map_err(refused_here)?;
    Answer::json(&contract::NewRevision { revision })
}

pub(crate) async fn remove_person(access: &Access, asked: &Asked) -> Result<Answer, Failure> {
    let (company, session, id) = (asked.company()?, asked.session()?, asked.id()?);
    let removed = access.remove_member(company, session, id, read_revision(asked)?);
    removed.await.map_err(refused_here)?;
    Ok(Answer::nothing())
}

pub(crate) async fn offer_recovery(access: &Access, asked: &Asked) -> Result<Answer, Failure> {
    let new = access.offer_recovery(asked.company()?, asked.session()?, asked.id()?);
    new_code(&new.await.map_err(refused_here)?)
}

pub(crate) async fn require_new_password(
    access: &Access,
    asked: &Asked,
) -> Result<Answer, Failure> {
    let required = access.require_new_password(asked.company()?, asked.session()?, asked.id()?);
    required.await.map_err(refused_here)?;
    Ok(Answer::nothing())
}

pub(crate) async fn change_company_email(
    access: &Access,
    asked: &Asked,
) -> Result<Answer, Failure> {
    let contract::ChangeCompanyEmail { email } = asked.body()?;
    let (company, session, revision) = (asked.company()?, asked.session()?, read_revision(asked)?);
    let changed = access.change_company_email(company, session, revision, email.as_deref());
    let revision = changed.await.map_err(refused_here)?;
    Answer::json(&contract::NewRevision { revision })
}

pub(crate) async fn change_company(access: &Access, asked: &Asked) -> Result<Answer, Failure> {
    let contract::ChangeCompany {
        name,
        address,
        city,
        postal_code,
        time_zone,
    } = asked.body()?;
    let details = CompanyDetails {
        name: &name,
        address: &address,
        city: &city,
        postal_code: &postal_code,
        time_zone: &time_zone,
    };
    let revision = read_revision(asked)?;
    let changed = access.change_company(asked.company()?, asked.session()?, revision, details);
    let revision = changed.await.map_err(refused_here)?;
    Answer::json(&contract::NewRevision { revision })
}
