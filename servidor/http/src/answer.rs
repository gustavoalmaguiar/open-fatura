// SPDX-License-Identifier: AGPL-3.0-or-later
//! What goes back. docs/contrato.md says what each request can have.

use crate::log::Entry;
use axum::body::Body;
use axum::http::header::{
    CACHE_CONTROL, CONTENT_SECURITY_POLICY, CONTENT_TYPE, HeaderName, REFERRER_POLICY, RETRY_AFTER,
    SET_COOKIE, X_CONTENT_TYPE_OPTIONS,
};
use axum::http::{HeaderValue, StatusCode};
use axum::response::Response;
use open_fatura_servidor_contract::{Code, FieldCode, FieldProblem, Problem};
use serde::Serialize;

/// Everything comes from here, no other site can show these pages inside its own, and a form never
/// sends itself, which would put a password in the address if the scripts didn't load.
const POLICY: &str = "default-src 'self'; object-src 'none'; base-uri 'none'; form-action 'none'; \
                      frame-ancestors 'none'";

/// A success.
#[derive(Debug)]
pub(crate) struct Answer {
    status: StatusCode,
    body: Option<Vec<u8>>,
    cookie: Option<HeaderValue>,
}

#[cfg_attr(not(test), expect(dead_code, reason = "no request is connected yet"))]
impl Answer {
    pub fn json(status: StatusCode, content: &impl Serialize) -> Result<Self, Failure> {
        let body = serde_json::to_vec(content).map_err(|_| Failure::Internal("not JSON"))?;
        Ok(Self {
            status,
            body: Some(body),
            cookie: None,
        })
    }

    pub fn nothing() -> Self {
        Self {
            status: StatusCode::NO_CONTENT,
            body: None,
            cookie: None,
        }
    }

    pub fn with_cookie(self, cookie: Option<HeaderValue>) -> Self {
        Self { cookie, ..self }
    }

    fn into_response(self) -> Response {
        let mut response = Response::new(Body::empty());
        *response.status_mut() = self.status;
        if let Some(body) = self.body {
            *response.body_mut() = body.into();
            set(&mut response, CONTENT_TYPE, "application/json");
        }
        if let Some(cookie) = self.cookie {
            response.headers_mut().insert(SET_COOKIE, cookie);
        }
        response
    }
}

/// Why there is no success.
#[derive(Debug)]
pub(crate) enum Failure {
    Refused(Box<Problem>),
    /// What happened, for the log. It's never what an error says about itself, because the ones of
    /// Postgres can have the row that failed, with the data of a customer.
    Internal(&'static str),
}

impl From<Problem> for Failure {
    fn from(problem: Problem) -> Self {
        Self::Refused(problem.into())
    }
}

impl From<Code> for Failure {
    fn from(code: Code) -> Self {
        Problem::from(code).into()
    }
}

/// The request isn't what the contract says. An empty field is all of it.
pub(crate) fn invalid(field: &str, code: FieldCode) -> Failure {
    let problem = Problem {
        errors: vec![FieldProblem::in_field(field, code)],
        ..Code::InvalidRequest.into()
    };
    problem.into()
}

/// Nothing was done, because there is no place now.
pub(crate) fn busy() -> Failure {
    let problem = Problem {
        retry_after: Some(1),
        ..Code::TryAgain.into()
    };
    problem.into()
}

/// Writes it in the log and gives what goes back.
pub(crate) fn finish(entry: &Entry, result: Result<Answer, Failure>) -> Response {
    let (mut problem, cause) = match result {
        Ok(answer) => {
            entry.end(answer.status.as_u16(), None, None);
            return answer.into_response();
        }
        Err(Failure::Refused(problem)) => (*problem, None),
        Err(Failure::Internal(cause)) => (Code::InternalError.into(), Some(cause)),
    };
    if problem.code == Code::InternalError {
        problem.support_id = Some(entry.id.to_string());
    }
    entry.end(problem.status, Some(problem.code), cause);
    refuse(&problem)
}

pub(crate) fn refuse(problem: &Problem) -> Response {
    let body = serde_json::to_vec(problem).unwrap_or_default();
    let mut response = Response::new(body.into());
    *response.status_mut() =
        StatusCode::from_u16(problem.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    set(&mut response, CONTENT_TYPE, "application/problem+json");
    if let Some(seconds) = problem.retry_after {
        response.headers_mut().insert(RETRY_AFTER, seconds.into());
    }
    response
}

pub(crate) fn set(response: &mut Response, name: HeaderName, value: &'static str) {
    let value = HeaderValue::from_static(value);
    response.headers_mut().insert(name, value);
}

/// What every answer has, whoever made it.
/// <https://cheatsheetseries.owasp.org/cheatsheets/HTTP_Headers_Cheat_Sheet.html>
pub(crate) fn protect(response: &mut Response) {
    // Only the screens say otherwise. Anything else has what is only for one person.
    if !response.headers().contains_key(CACHE_CONTROL) {
        set(response, CACHE_CONTROL, "no-store");
    }
    for (name, value) in [
        (CONTENT_SECURITY_POLICY, POLICY),
        (X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (REFERRER_POLICY, "no-referrer"),
        (
            HeaderName::from_static("cross-origin-opener-policy"),
            "same-origin",
        ),
        (
            HeaderName::from_static("cross-origin-resource-policy"),
            "same-origin",
        ),
    ] {
        set(response, name, value);
    }
}
