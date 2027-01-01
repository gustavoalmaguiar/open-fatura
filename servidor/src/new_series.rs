// SPDX-License-Identifier: AGPL-3.0-or-later
//! A series that an administrator creates in the screen. Whoever runs the installation also can, with a command
//! (`installing.rs`), and only that one takes the cash accounting scheme and the documents that a copy lost.

use crate::access::{Access, AccessError, Session, begin_for, begin_to_change, refuse_newer};
use crate::installing::{NewSeries, SERIES_KINDS, check_series};
use crate::mode::CERTIFICATE;
use crate::problem::{FieldProblem, ProblemCode};
use crate::reading::OpenSeries;
use serde::Deserialize;
use sqlx::types::Json;
use uuid::Uuid;

/// What an administrator needs to create a series in the screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeriesToCreate {
    pub asks_if_used: AsksIfUsed,
    /// For each kind, a code that this company never used for it. After a copy was put back, that is only certain without
    /// [`AsksIfUsed::Always`].
    pub codes: Vec<(String, String)>,
}

/// A database that came from a copy doesn't know the codes that were used after it. Only a person does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AsksIfUsed {
    /// It never came from a copy.
    Never,
    /// If the person doesn't take the code that is offered. That one has the second when the copy was put back, and the
    /// database that was lost is from before it.
    IfChanged,
    /// Also about the code that is offered: the clock was behind when the copy was put back.
    Always,
}

/// What the person wrote. The identifier is theirs, so that asking again doesn't create another one.
#[derive(Debug, Clone, Copy)]
pub struct WantedSeries<'a> {
    pub id: Uuid,
    /// One of [`SERIES_KINDS`].
    pub kind: &'a str,
    pub code: &'a str,
    /// What the AT gives when a series is communicated. Only a real one has it, so it's refused until the program is
    /// certified.
    pub validation_code: Option<&'a str>,
    /// Someone said that the company never used this code. It only counts after a copy was put back.
    pub confirms_never_used: bool,
}

impl Access {
    /// `None` for whoever can't create one. A code never comes back, not even in another program (Despacho n.º 8632/2014,
    /// 1.8). So the ones for training say that they are, and leave the short ones, such as `2027`, for the real series.
    pub async fn series_to_create(
        &self,
        company: Uuid,
        session: &Session,
    ) -> Result<Option<SeriesToCreate>, AccessError> {
        let mut tx = begin_for(&self.pool, company, session).await?;
        let is_admin: bool = sqlx::query_scalar("select (current_session()).role = 'admin'")
            .fetch_one(&mut *tx)
            .await?;
        if !is_admin {
            return Ok(None);
        }
        let copy = sqlx::query_as("select stamp, is_certain from codes_after_a_copy()");
        let copy: Option<(String, bool)> = copy.fetch_optional(&mut *tx).await?;
        let asks_if_used = match copy {
            None => AsksIfUsed::Never,
            Some((_, true)) => AsksIfUsed::IfChanged,
            Some((_, false)) => AsksIfUsed::Always,
        };
        let codes = sqlx::query_as(
            "with start as (
                 select 'FORM' || extract(year from now() at time zone time_zone) || coalesce($2, '') as code
                 from companies where id = current_company()
             ), taken as (
                 select lower(kind || ' ' || code) as name from series where company_id = current_company()
                 union
                 select lower(split_part(recovers_number, '/', 1)) from documents
                 where company_id = current_company() and recovers_number is not null
             )
             select k.kind, free.code
             from unnest($1::text[]) with ordinality as k(kind, place) cross join start cross join lateral (
                 -- One more than all of them, so there is always one.
                 select start.code || case when n = 1 then '' else '-' || n end as code
                 from generate_series(1, (select count(*) from taken) + 1) as n
                 where lower(k.kind || ' ' || start.code || case when n = 1 then '' else '-' || n end)
                     not in (select name from taken)
                 order by n limit 1
             ) as free
             order by k.place",
        )
        .bind(&SERIES_KINDS[..])
        .bind(copy.map(|(stamp, _)| stamp))
        .fetch_all(&mut *tx)
        .await?;
        Ok(Some(SeriesToCreate {
            asks_if_used,
            codes,
        }))
    }

    /// Creates a series for training, asked by an administrator. Asking again gives the same one. [`crate::create_series`] is
    /// for whoever runs the installation, and both write with the same function of the database.
    pub async fn create_series(
        &self,
        company: Uuid,
        session: &Session,
        wanted: WantedSeries<'_>,
    ) -> Result<OpenSeries, AccessError> {
        let WantedSeries { id, kind, code, .. } = wanted;
        // First, so that whoever can't do it doesn't hear what is wrong.
        let mut tx = begin_to_change(&self.pool, company, session).await?;
        let mut problems = check_series(NewSeries {
            kind,
            code,
            validation_code: None,
            cash_vat: false,
            recovers_year: None,
        });
        let is_admin: bool = sqlx::query_scalar("select (current_session()).role = 'admin'")
            .fetch_one(&mut *tx)
            .await?;
        if !is_admin {
            return Err(AccessError::NotAllowed);
        }
        if wanted.validation_code.is_some() {
            let problem = ProblemCode::OnlyWithCertificate;
            problems.push(FieldProblem::new(problem, "validation_code"));
        }
        if !problems.is_empty() {
            return Err(AccessError::Fields(problems));
        }
        let Json(found): Json<Vec<Refusal>> =
            sqlx::query_scalar("select create_series($1, $2, $3, $4, $5)")
                .bind(id)
                .bind(kind)
                .bind(code)
                .bind(wanted.confirms_never_used)
                .bind(i32::from(CERTIFICATE))
                .fetch_one(&mut *tx)
                .await?;
        if !found.is_empty() {
            let problems = found.into_iter().map(FieldProblem::from);
            return Err(AccessError::Fields(problems.collect()));
        }
        // The tables may have been updated while this waited.
        refuse_newer(&mut tx).await?;
        tx.commit().await?;
        Ok(OpenSeries {
            id,
            kind: kind.into(),
            code: code.into(),
            cash_vat: false,
            training: true,
        })
    }
}

/// Why the function `create_series` of the database created nothing.
#[derive(Deserialize)]
#[serde(tag = "problem", content = "value", rename_all = "snake_case")]
enum Refusal {
    Taken,
    /// The code of the one that is open.
    AlreadyOpen(String),
    NeverUsed,
}

impl From<Refusal> for FieldProblem {
    fn from(refusal: Refusal) -> Self {
        match refusal {
            Refusal::Taken => Self::new(ProblemCode::SeriesCodeTaken, "code"),
            Refusal::AlreadyOpen(code) => Self {
                value: Some(code),
                ..Self::new(ProblemCode::SeriesAlreadyOpen, "kind")
            },
            Refusal::NeverUsed => Self::new(ProblemCode::MayHaveBeenUsed, "confirms_never_used"),
        }
    }
}
