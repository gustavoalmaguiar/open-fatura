// SPDX-License-Identifier: AGPL-3.0-or-later
//! Reads a request. What it needs is in the table of the contract, so that a new one can't come in
//! without the same checks.

use crate::answer::{Failure, busy, invalid};
use crate::config::Origin;
use crate::serve::Limits;
use crate::session::{self, Open};
use axum::body::{Body, HttpBody};
use axum::http::header::{AsHeaderName, CONTENT_TYPE, IF_MATCH, IF_NONE_MATCH, ORIGIN};
use axum::http::request::Parts;
use axum::http::{HeaderMap, Method};
use open_fatura_servidor::Session;
use open_fatura_servidor_contract::{Code, FieldCode, Problem, Request, read};
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};
use std::future::poll_fn;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use tokio::time::timeout;
use uuid::Uuid;

/// A draft with 2000 lines, which is the most that a document can have, with 200 letters in each one.
const LONGEST_DRAFT: usize = 2 * 1024 * 1024;
const LONGEST_BODY: usize = 64 * 1024;
/// How much of a body that is too long is read, without keeping it.
const MOST_IGNORED: usize = 16 * 1024 * 1024;
/// A body gets memory in blocks of this size.
const BLOCK: usize = 64 * 1024;

/// The memory that all the bodies share. The first block of each one doesn't count, because there is
/// always room for one in every connection. Only drafts need more. They have their part while they arrive
/// and until there is an answer, and give it back however that ends.
#[derive(Debug, Clone)]
pub(crate) struct Memory {
    free: Arc<Semaphore>,
    patience: Duration,
}

/// The body of a request, and its part of the memory that is shared.
#[derive(Default)]
pub(crate) struct Content {
    bytes: Vec<u8>,
    part: Option<OwnedSemaphorePermit>,
}

impl Memory {
    pub fn new(bytes: usize, patience: Duration) -> Self {
        Self {
            free: Arc::new(Semaphore::new(bytes)),
            patience,
        }
    }

    /// Adds to a body, or says that others have all the memory.
    async fn add(&self, content: &mut Content, data: &[u8], longest: usize) -> Result<(), Failure> {
        let (now, length) = (content.bytes.capacity(), content.bytes.len() + data.len());
        if length > now {
            let size = length.next_multiple_of(BLOCK).min(longest);
            let more = size.saturating_sub(now.max(BLOCK));
            if more > 0 {
                let more = u32::try_from(more).map_err(|_| Code::TooLarge)?;
                let part = Arc::clone(&self.free).acquire_many_owned(more);
                let Ok(Ok(part)) = timeout(self.patience, part).await else {
                    return Err(busy());
                };
                match &mut content.part {
                    Some(all) => all.merge(part),
                    none => *none = Some(part),
                }
            }
            content.bytes.reserve_exact(size - content.bytes.len());
        }
        content.bytes.extend_from_slice(data);
        Ok(())
    }
}

/// The version of what someone is changing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Revision {
    /// It can't exist yet.
    New,
    Read(i64),
}

/// A request that can be answered. It has no `Debug`, because it has passwords.
pub(crate) struct Asked {
    /// The ones in the address, in the same order. First comes the company.
    ids: Vec<Uuid>,
    pub revision: Option<Revision>,
    query: String,
    /// The one of the company in the address.
    session: Option<Session>,
    /// All the ones that the browser has.
    pub open: Vec<Open>,
    /// Of the person who asks, if the request needs a session. Held until the whole answer left.
    pub places: Vec<OwnedSemaphorePermit>,
    body: Content,
}

/// Where the screens say which session they are using, from what `GetSession` answered. It has to be the one of the
/// cookie.
const ENTRY: &str = "open-fatura-entry";

/// Whether nobody can ask it without a session.
pub(crate) fn needs_session(request: Request) -> bool {
    request.spec().errors.contains(&Code::SignedOut)
}

impl Asked {
    /// Everything that can be seen before the body.
    pub fn check(request: Request, parts: &Parts, origin: &Origin) -> Result<Self, Failure> {
        let (spec, headers) = (request.spec(), &parts.headers);
        let reads = parts.method == Method::GET || parts.method == Method::HEAD;
        if !is_from_here(headers, reads, origin) {
            return Err(Code::OtherSite.into());
        }
        // A form of another site can't send this without asking first, and nobody answers that.
        if !reads && !is_json(headers) {
            return Err(invalid("", FieldCode::Invalid));
        }
        let ids = ids(spec.path, parts.uri.path());
        // Each cookie only counts for its own company, whatever else the browser sends.
        let company = ids.as_ref().and_then(|ids| ids.first().copied());
        let session = company.and_then(|company| session::read(headers, company));
        let entry = only(headers, ENTRY).map_err(|()| invalid("", FieldCode::Invalid))?;
        // Before everything else that can be wrong with it.
        if spec.errors.contains(&Code::OtherEntry)
            && let Some(session) = &session
        {
            match entry {
                Some(entry) if entry == session.entry() => {}
                Some(_) => return Err(Code::OtherEntry.into()),
                // A page from before this. Without a cookie, it isn't what is wrong.
                None => return Err(invalid("", FieldCode::Invalid)),
            }
        }
        let query = parts.uri.query().unwrap_or_default();
        if spec.query == "()" && !query.is_empty() {
            return Err(invalid("", FieldCode::Invalid));
        }
        Ok(Self {
            ids: ids.ok_or(Code::NotFound)?,
            revision: match spec.needs_revision {
                true => Some(revision(headers)?),
                false => None,
            },
            query: query.into(),
            session,
            open: session::all(headers),
            places: Vec::new(),
            body: Content::default(),
        })
    }

    pub fn with_body(self, request: Request, body: Content) -> Result<Self, Failure> {
        if request.spec().body == "()" && !body.bytes.is_empty() {
            return Err(invalid("", FieldCode::Invalid));
        }
        Ok(Self { body, ..self })
    }

    pub fn body<T: DeserializeOwned>(&self) -> Result<T, Failure> {
        Ok(read(&self.body.bytes)?)
    }

    pub fn session(&self) -> Result<&Session, Failure> {
        self.session.as_ref().ok_or(Code::SignedOut.into())
    }

    /// The one in the cookie, whether or not it still works.
    pub fn old_session(&self) -> Option<&Session> {
        self.session.as_ref()
    }

    /// The one in the address.
    pub fn company(&self) -> Result<Uuid, Failure> {
        self.ids.first().copied().ok_or(Code::NotFound.into())
    }

    /// The draft, the document or the record in the address.
    pub fn id(&self) -> Result<Uuid, Failure> {
        self.ids.get(1).copied().ok_or(Code::NotFound.into())
    }

    /// What someone is looking for. As in a body, nothing can be there twice or without anyone knowing
    /// it. The mistake never repeats what was sent.
    pub fn query<T: DeserializeOwned>(&self) -> Result<T, Failure> {
        let mut fields = Map::new();
        for (name, value) in form_urlencoded::parse(self.query.as_bytes()) {
            let value = if name == "limit" {
                let limit = value.parse::<u8>().ok().filter(|it| (1..=200).contains(it));
                limit
                    .ok_or_else(|| invalid("limit", FieldCode::Invalid))?
                    .into()
            } else {
                // Postgres can't have it in a text.
                if value.contains('\0') {
                    return Err(invalid("", FieldCode::InvalidCharacters));
                }
                Value::from(value.into_owned())
            };
            if fields.insert(name.into_owned(), value).is_some() {
                return Err(invalid("", FieldCode::Invalid));
            }
        }
        serde_json::from_value(fields.into()).map_err(|_| invalid("", FieldCode::Invalid))
    }
}

/// How a body can get here.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Pace {
    /// In bytes. The rest is only taken out of the way.
    pub longest: usize,
    /// How long it can take.
    pub whole: Duration,
    /// How long it can go without any part of it getting here.
    pub pause: Duration,
    /// What to say if it's too long, for whoever can do something about it.
    pub too_long: &'static str,
}

/// With the longest law of the ones that the screens suggest, and amounts of less than 100 000 euros.
const LONG_RECEIPT: &str = "O recibo tem demasiados documentos. Cabem pelo menos 260 com uma só retenção em cada um, \
    ou 800 sem retenções. Com mais retenções, cabem menos. Divida-o em vários recibos.";

impl Pace {
    /// Nobody will use the body, so it only has the time that is needed to give an answer.
    pub fn refused(limits: &Limits) -> Self {
        Self {
            longest: 0,
            whole: limits.body,
            pause: limits.body,
            too_long: Code::TooLarge.detail(),
        }
    }

    pub fn of(request: Request, limits: &Limits) -> Self {
        match request {
            Request::SaveDraft | Request::SaveNote => Self {
                longest: LONGEST_DRAFT,
                whole: limits.draft,
                pause: limits.pause,
                too_long: Code::TooLarge.detail(),
            },
            _ => Self {
                longest: LONGEST_BODY,
                whole: limits.body,
                pause: limits.body,
                too_long: match request {
                    Request::CheckReceipt | Request::IssueReceipt => LONG_RECEIPT,
                    _ => Code::TooLarge.detail(),
                },
            },
        }
    }
}

/// Reads the body, or only takes it out of the way if there is no use for it. Without that, the browser
/// could still be sending it when the connection closes, and never read the answer.
pub(crate) async fn read_body(body: Body, pace: Pace, memory: &Memory) -> Result<Content, Failure> {
    let content = timeout(pace.whole, read_parts(body, pace, memory)).await;
    content.unwrap_or_else(|_| Err(busy()))
}

async fn read_parts(mut body: Body, pace: Pace, memory: &Memory) -> Result<Content, Failure> {
    let longest = pace.longest;
    let (mut content, mut length) = (Ok(Content::default()), 0);
    loop {
        let frame = poll_fn(|cx| Pin::new(&mut body).poll_frame(cx));
        let Some(frame) = timeout(pace.pause, frame).await.map_err(|_| busy())? else {
            break;
        };
        // The connection was cut, or what came isn't HTTP.
        let frame = frame.map_err(|_| invalid("", FieldCode::Invalid))?;
        let Ok(data) = frame.into_data() else {
            continue;
        };
        length += data.len();
        if length > longest {
            let mut problem = Problem::from(Code::TooLarge);
            problem.detail = pace.too_long.into();
            content = Err(problem.into());
        }
        if length > MOST_IGNORED {
            break;
        }
        if let Ok(kept) = &mut content
            && let Err(full) = memory.add(kept, &data, longest).await
        {
            content = Err(full);
        }
    }
    content
}

/// The value of a header that can only be there once. The error is when it's there more times, or has
/// something that isn't text.
fn only(headers: &HeaderMap, name: impl AsHeaderName) -> Result<Option<&str>, ()> {
    let mut values = headers.get_all(name).iter();
    match (values.next(), values.next()) {
        (None, _) => Ok(None),
        (Some(value), None) => value.to_str().map(Some).map_err(|_| ()),
        _ => Err(()),
    }
}

/// Whether it comes from the screens. Browsers say it in these two headers, and no page can change them.
/// All the ones in docs/contrato.md send at least one, unless it's to read, so without them nothing
/// changes. <https://cheatsheetseries.owasp.org/cheatsheets/Cross-Site_Request_Forgery_Prevention_Cheat_Sheet.html>
fn is_from_here(headers: &HeaderMap, reads: bool, here: &Origin) -> bool {
    let (Ok(site), Ok(origin)) = (only(headers, "sec-fetch-site"), only(headers, ORIGIN)) else {
        return false;
    };
    let site_is_right = match site {
        // Someone wrote the address.
        Some("none") => reads,
        Some(site) => site == "same-origin",
        None => reads || origin.is_some(),
    };
    site_is_right && origin.is_none_or(|origin| origin == here.as_str())
}

fn is_json(headers: &HeaderMap) -> bool {
    let Ok(Some(value)) = only(headers, CONTENT_TYPE) else {
        return false;
    };
    let kind = value.split(';').next().unwrap_or_default();
    kind.trim().eq_ignore_ascii_case("application/json")
}

/// `If-Match: "3"` for the revision that was read, or `If-None-Match: *` to create.
fn revision(headers: &HeaderMap) -> Result<Revision, Failure> {
    let wrong = || invalid("", FieldCode::Invalid);
    let read = |name| only(headers, name).map_err(|()| wrong());
    match (read(IF_MATCH)?, read(IF_NONE_MATCH)?) {
        (None, None) => Err(Code::PreconditionRequired.into()),
        (None, Some("*")) => Ok(Revision::New),
        (Some(revision), None) => {
            let digits = revision
                .strip_prefix('"')
                .and_then(|it| it.strip_suffix('"'));
            let digits = digits.filter(|it| it.bytes().all(|byte| byte.is_ascii_digit()));
            let number = digits.and_then(|it| it.parse().ok());
            number.map(Revision::Read).ok_or_else(wrong)
        }
        _ => Err(wrong()),
    }
}

/// What the address has in the place of each parameter.
fn ids(template: &str, path: &str) -> Option<Vec<Uuid>> {
    template
        .split('/')
        .zip(path.split('/'))
        .filter(|(name, _)| name.starts_with('{'))
        .map(|(_, value)| Uuid::try_parse(value).ok())
        .collect()
}
