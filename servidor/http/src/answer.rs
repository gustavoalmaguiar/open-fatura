// SPDX-License-Identifier: AGPL-3.0-or-later
//! What goes back. docs/contrato.md says what each request can have.

use crate::log::{Cause, Entry};
use crate::serve::Limits;
use axum::body::{Body, Bytes, HttpBody};
use axum::http::header::{
    CACHE_CONTROL, CONTENT_DISPOSITION, CONTENT_SECURITY_POLICY, CONTENT_TYPE, HeaderName,
    REFERRER_POLICY, RETRY_AFTER, SET_COOKIE, X_CONTENT_TYPE_OPTIONS,
};
use axum::http::{HeaderValue, StatusCode};
use axum::response::Response;
use hyper::body::{Frame, SizeHint};
use open_fatura_servidor_contract::{Code, FieldCode, FieldProblem, Problem};
use serde::Serialize;
use std::fs::File;
use std::io::{self, ErrorKind};
use std::pin::Pin;
use std::task::{Context, Poll, ready};
use std::time::{Duration, Instant};
use tokio::io::{AsyncRead, ReadBuf};
use tokio::sync::OwnedSemaphorePermit;

/// Everything comes from here, no other site can show these pages inside its own, and a form never
/// sends itself, which would put a password in the address if the scripts didn't load.
const POLICY: &str = "default-src 'self'; object-src 'none'; base-uri 'none'; form-action 'none'; \
                      frame-ancestors 'none'";

/// A success.
#[derive(Debug)]
pub(crate) struct Answer {
    status: StatusCode,
    body: Content,
    cookies: Vec<HeaderValue>,
    /// Until all of it left.
    places: Vec<OwnedSemaphorePermit>,
}

#[derive(Debug)]
enum Content {
    Nothing,
    Json(Vec<u8>),
    File {
        file: File,
        length: u64,
        kind: &'static str,
        /// `Content-Disposition`, with the name.
        place: HeaderValue,
    },
}

impl Answer {
    pub fn json(content: &impl Serialize) -> Result<Self, Failure> {
        Self::json_with(StatusCode::OK, content)
    }

    pub fn json_with(status: StatusCode, content: &impl Serialize) -> Result<Self, Failure> {
        let body = serde_json::to_vec(content).map_err(|_| Failure::internal("not JSON"))?;
        Ok(Self {
            status,
            body: Content::Json(body),
            cookies: Vec::new(),
            places: Vec::new(),
        })
    }

    /// The name can't have quotes or anything that isn't ASCII.
    pub fn file(file: File, kind: &'static str, name: &str) -> io::Result<Self> {
        let place = HeaderValue::try_from(format!("attachment; filename=\"{name}\""));
        Ok(Self {
            status: StatusCode::OK,
            body: Content::File {
                length: file.metadata()?.len(),
                file,
                kind,
                place: place.map_err(io::Error::other)?,
            },
            cookies: Vec::new(),
            places: Vec::new(),
        })
    }

    pub fn nothing() -> Self {
        Self {
            status: StatusCode::NO_CONTENT,
            body: Content::Nothing,
            cookies: Vec::new(),
            places: Vec::new(),
        }
    }

    pub fn holding(self, places: Vec<OwnedSemaphorePermit>) -> Self {
        Self { places, ..self }
    }

    pub fn with_cookies(self, cookies: Vec<HeaderValue>) -> Self {
        Self { cookies, ..self }
    }

    fn into_response(self, limits: &Limits) -> Response {
        let mut response = Response::new(Body::empty());
        *response.status_mut() = self.status;
        match self.body {
            Content::Nothing => {}
            Content::Json(body) => {
                *response.body_mut() = body.into();
                set(&mut response, CONTENT_TYPE, "application/json");
            }
            Content::File {
                file,
                length,
                kind,
                place,
            } => {
                *response.body_mut() = Body::new(Download::new(file, length, limits));
                set(&mut response, CONTENT_TYPE, kind);
                response.headers_mut().insert(CONTENT_DISPOSITION, place);
                // Otherwise nginx would keep a copy of it on its disk.
                set(&mut response, NOT_KEPT_BY_PROXY, "no");
            }
        }
        for cookie in self.cookies {
            response.headers_mut().append(SET_COOKIE, cookie);
        }
        hold(response, self.places)
    }
}

/// Why there is no success.
#[derive(Debug)]
pub(crate) struct Failure {
    pub(crate) problem: Box<Problem>,
    /// What happened, for the log. It's never what an error says about itself.
    cause: Option<Cause>,
    /// Whoever asked doesn't hear it before this, and nothing is held meanwhile.
    pub(crate) until: Option<Instant>,
    /// It took too long. It isn't a result, so the log only has the first one of each request.
    gives_up: bool,
}

impl Failure {
    /// Nobody knows whether it was done, and asking again may not help.
    pub fn internal(cause: impl Into<Cause>) -> Self {
        Self::from(Code::InternalError).because(cause)
    }

    /// Whoever did it or whoever waited for it gave up, because it took too long.
    pub fn given_up(cause: impl Into<Cause>) -> Self {
        Self {
            gives_up: true,
            ..Self::internal(cause)
        }
    }

    /// The same, when there is more to say than that something failed.
    pub fn saying(self, code: Code) -> Self {
        Self {
            problem: Box::new(code.into()),
            ..self
        }
    }

    pub fn because(self, cause: impl Into<Cause>) -> Self {
        Self {
            cause: Some(cause.into()),
            ..self
        }
    }

    pub fn not_before(self, until: Instant) -> Self {
        Self {
            until: Some(until),
            ..self
        }
    }

    /// The fields to correct, if that's all it says.
    pub fn into_errors(self) -> Result<Vec<FieldProblem>, Self> {
        match self.problem.code {
            Code::InvalidFields => Ok(self.problem.errors),
            _ => Err(self),
        }
    }
}

impl From<Problem> for Failure {
    fn from(problem: Problem) -> Self {
        Self {
            problem: problem.into(),
            cause: None,
            until: None,
            gives_up: false,
        }
    }
}

impl From<Code> for Failure {
    fn from(code: Code) -> Self {
        Problem::from(code).into()
    }
}

/// Some fields have to be corrected, and these are all of them.
pub(crate) fn invalid_fields(errors: Vec<FieldProblem>) -> Failure {
    let problem = Problem {
        errors,
        ..Code::InvalidFields.into()
    };
    problem.into()
}

/// It can only be tried again after this many seconds.
pub(crate) fn too_many_attempts(seconds: u32) -> Failure {
    let problem = Problem {
        retry_after: Some(seconds),
        ..Code::TooManyAttempts.into()
    };
    problem.into()
}

/// The request isn't what the contract says. An empty field is all of it.
pub(crate) fn invalid(field: &str, code: FieldCode) -> Failure {
    let problem = Problem {
        errors: vec![FieldProblem::in_field(field, code)],
        ..Code::InvalidRequest.into()
    };
    problem.into()
}

/// Nothing was done, and it can be asked again.
pub(crate) fn busy() -> Failure {
    let problem = Problem {
        retry_after: Some(1),
        ..Code::TryAgain.into()
    };
    problem.into()
}

/// The database doesn't take connections, or isn't there. Postgres has too many, or is starting.
/// <https://www.postgresql.org/docs/18/errcodes-appendix.html>
const CANT_CONNECT: [&str; 4] = ["55000", "3D000", "53300", "57P03"];
const NO_SUCH_MACHINE: &str = "failed to lookup address information";

/// What a failure of Postgres means to whoever asked. Without a connection, nothing was done. After that,
/// nobody knows.
pub(crate) fn not_done(error: &sqlx::Error) -> Failure {
    match error {
        sqlx::Error::PoolTimedOut | sqlx::Error::PoolClosed => busy().because(error),
        // Only connecting gives this one: Postgres takes its socket away when it stops.
        sqlx::Error::Io(why) if why.kind() == ErrorKind::NotFound => busy().because(error),
        // And this one, when the name of its machine is gone, such as the one of a container that stopped.
        // There is no kind of error for it, only this text of the standard library.
        sqlx::Error::Io(why) if why.to_string().starts_with(NO_SUCH_MACHINE) => {
            busy().because(error)
        }
        // Nor with these, which only connecting gives.
        sqlx::Error::Database(why)
            if why
                .code()
                .is_some_and(|code| CANT_CONNECT.contains(&&*code)) =>
        {
            busy().because(error)
        }
        _ => Failure::internal(error),
    }
}

/// Writes it in the log and gives what goes back. A result always goes there, even if someone gave up before: it can
/// be the only one to say that a document was issued.
pub(crate) fn finish(entry: &Entry, result: Result<Answer, Failure>, limits: &Limits) -> Response {
    let Failure {
        mut problem,
        cause,
        gives_up,
        ..
    } = match result {
        Ok(answer) => {
            entry.end(answer.status.as_u16(), None, None);
            return answer.into_response(limits);
        }
        Err(failure) => failure,
    };
    if problem.code == Code::InternalError {
        problem.support_id = Some(entry.id.to_string());
    }
    if !gives_up || entry.is_first_to_give_up() {
        entry.end(problem.status, Some(problem.code), cause.as_ref());
    }
    refuse(&problem)
}

/// How much of an answer the connection gets at a time.
const PART: usize = 64 * 1024;

/// <https://nginx.org/en/docs/http/ngx_http_proxy_module.html#proxy_buffering>
const NOT_KEPT_BY_PROXY: HeaderName = HeaderName::from_static("x-accel-buffering");

/// A file on its way out, one part in memory at a time. If something fails, or it takes too long, the
/// connection ends before the length that was promised, so nobody takes it for a whole file.
struct Download {
    file: tokio::fs::File,
    left: u64,
    part: Box<[u8]>,
    until: Instant,
}

impl Download {
    fn new(file: File, length: u64, limits: &Limits) -> Self {
        let time = limits.download + Duration::from_secs(length / limits.slowest.max(1));
        Self {
            file: tokio::fs::File::from_std(file),
            left: length,
            part: vec![0; PART].into(),
            until: Instant::now() + time,
        }
    }
}

impl HttpBody for Download {
    type Data = Bytes;
    type Error = io::Error;

    fn poll_frame(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<io::Result<Frame<Bytes>>>> {
        let Self {
            file,
            left,
            part,
            until,
        } = self.get_mut();
        if *left == 0 {
            return Poll::Ready(None);
        }
        // Someone who reads just enough to keep the connection would keep the file, and a place, for days. Whoever
        // doesn't read at all never gets here, and `Limits::unread` ends that.
        if Instant::now() > *until {
            return Poll::Ready(Some(Err(ErrorKind::TimedOut.into())));
        }
        let mut read = ReadBuf::new(part);
        ready!(Pin::new(file).poll_read(cx, &mut read))?;
        let read = read.filled();
        *left = match left.checked_sub(read.len() as u64) {
            Some(rest) if !read.is_empty() => rest,
            _ => return Poll::Ready(Some(Err(ErrorKind::UnexpectedEof.into()))),
        };
        Poll::Ready(Some(Ok(Frame::data(Bytes::copy_from_slice(read)))))
    }

    fn is_end_stream(&self) -> bool {
        self.left == 0
    }

    fn size_hint(&self) -> SizeHint {
        SizeHint::with_exact(self.left)
    }
}

/// An answer that keeps the places of whoever asked until it left, because it takes memory until then. All
/// at once, the connection would keep the rest without anyone knowing.
struct Held {
    body: Body,
    part: Bytes,
    _places: Vec<OwnedSemaphorePermit>,
}

pub(crate) fn hold(response: Response, places: Vec<OwnedSemaphorePermit>) -> Response {
    if places.is_empty() {
        return response;
    }
    response.map(|body| {
        Body::new(Held {
            body,
            part: Bytes::new(),
            _places: places,
        })
    })
}

impl HttpBody for Held {
    type Data = Bytes;
    type Error = axum::Error;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, axum::Error>>> {
        if self.part.is_empty() {
            let frame = match ready!(Pin::new(&mut self.body).poll_frame(cx)) {
                Some(Ok(frame)) => frame,
                end => return Poll::Ready(end),
            };
            match frame.into_data() {
                Ok(data) => self.part = data,
                Err(frame) => return Poll::Ready(Some(Ok(frame))),
            }
        }
        let next = self.part.len().min(PART);
        Poll::Ready(Some(Ok(Frame::data(self.part.split_to(next)))))
    }

    fn is_end_stream(&self) -> bool {
        self.part.is_empty() && self.body.is_end_stream()
    }

    fn size_hint(&self) -> SizeHint {
        let part = self.part.len() as u64;
        match self.body.size_hint().exact() {
            Some(rest) => SizeHint::with_exact(rest + part),
            None => SizeHint::default(),
        }
    }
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
