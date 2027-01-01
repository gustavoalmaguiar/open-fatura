// SPDX-License-Identifier: AGPL-3.0-or-later
//! The people and the data of a company, for its administrators. The database is what refuses everybody else.
//! docs/contrato.md says what happens when an answer gets lost.

use crate::answer::{Answer, Failure, invalid};
use crate::asked::{Asked, Revision};
use crate::documents::named;
use crate::people::{refused_here, role};
use crate::records::name_of;
use open_fatura_servidor::{
    Access, Colleague, CompanyDetails, Equity, Invitation, NewCode, Origin, Particulars,
    PendingInvitation, Registration, Role,
};
use open_fatura_servidor_contract as contract;
use open_fatura_servidor_contract::{Code, FieldCode, NewSecret};

/// The one that whoever asks had read.
pub(crate) fn read_revision(asked: &Asked) -> Result<i64, Failure> {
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

pub(crate) async fn review_rates(access: &Access, asked: &Asked) -> Result<Answer, Failure> {
    let contract::ReviewRates { year } = asked.body()?;
    let reviewed = access.review_rates(asked.company()?, asked.session()?, year);
    reviewed.await.map_err(refused_here)?;
    Ok(Answer::nothing())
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

/// Changes what the company says of itself.
pub(crate) async fn change_particulars(access: &Access, asked: &Asked) -> Result<Answer, Failure> {
    let contract::ChangeParticulars {
        particulars,
        confirms_equity,
    } = asked.body()?;
    let (company, session, revision) = (asked.company()?, asked.session()?, read_revision(asked)?);
    let new = sent_particulars(particulars)?;
    let changed = access.change_particulars(company, session, revision, &new, confirms_equity);
    let revision = changed.await.map_err(|error| {
        let mut failure = refused_here(error);
        // They are inside of it in the request.
        for problem in &mut failure.problem.errors {
            problem.pointer.insert_str(0, "/particulars");
        }
        failure
    })?;
    Answer::json(&contract::NewRevision { revision })
}

fn sent_particulars(sent: contract::Particulars) -> Result<Particulars, Failure> {
    let registration = |it: contract::Registration| -> Result<_, Failure> {
        let (activity, of) = match it.activity {
            contract::Activity::Producer(of) => ("producer".into(), Some(name_of(&of)?)),
            contract::Activity::LocalLodging(name) => ("local_lodging".into(), Some(name)),
            contract::Activity::Other(name) => ("other".into(), Some(name)),
            contract::Activity::Unknown(it) => (it.name, it.of),
            activity => (name_of(&activity)?, None),
        };
        let number = it.number;
        Ok(Registration {
            activity,
            of,
            number,
        })
    };
    let all = sent
        .registrations
        .map(|all| all.into_iter().map(registration).collect());
    Ok(Particulars {
        kind: sent.kind.as_ref().map(name_of).transpose()?,
        registry: sent.registry,
        capital: sent.capital.map(|it| it.0),
        paid_in: sent.paid_in.map(|it| it.0),
        equity: sent.equity.map(|it| match it {
            contract::Equity::AboveHalf => Equity::AboveHalf,
            contract::Equity::HalfOrLess(amount) => Equity::HalfOrLess(amount.0),
        }),
        in_liquidation: sent.in_liquidation,
        origin: sent.origin.map(|it| Origin {
            kind: it.kind,
            seat: it.seat,
            registry: it.registry,
            number: it.number,
        }),
        registrations: all.transpose()?,
    })
}

/// The other way around.
pub(crate) fn shown_particulars(kept: Particulars) -> Result<contract::Particulars, Failure> {
    // One of a newer version can't keep the company from opening, which is what every screen starts with.
    let registration = |it: Registration| {
        let known = match (&*it.activity, &it.of) {
            ("producer", Some(of)) => named(of).ok().map(contract::Activity::Producer),
            ("local_lodging", Some(name)) => Some(contract::Activity::LocalLodging(name.clone())),
            ("other", Some(name)) => Some(contract::Activity::Other(name.clone())),
            (activity, None) => named(activity).ok(),
            _ => None,
        };
        let unknown = contract::UnknownActivity {
            name: it.activity,
            of: it.of,
        };
        let activity = known.unwrap_or(contract::Activity::Unknown(unknown));
        let number = it.number;
        contract::Registration { activity, number }
    };
    let all = kept.registrations;
    let all = all.map(|all| all.into_iter().map(registration).collect());
    Ok(contract::Particulars {
        // The tables only take the ones that this version knows.
        kind: kept.kind.as_deref().map(named).transpose()?,
        registry: kept.registry,
        capital: kept.capital.map(contract::Decimal),
        paid_in: kept.paid_in.map(contract::Decimal),
        equity: kept.equity.map(|it| match it {
            Equity::AboveHalf => contract::Equity::AboveHalf,
            Equity::HalfOrLess(amount) => contract::Equity::HalfOrLess(contract::Decimal(amount)),
        }),
        in_liquidation: kept.in_liquidation,
        origin: kept.origin.map(|it| contract::Origin {
            kind: it.kind,
            seat: it.seat,
            registry: it.registry,
            number: it.number,
        }),
        registrations: all,
    })
}
