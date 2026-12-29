// SPDX-License-Identifier: AGPL-3.0-or-later
//! The cookies with the sessions, one for each company where this browser is signed in (docs/duvidas-at.md, 4.4).
//! A script can't read them (`HttpOnly`), they only go through HTTPS (`Secure`), and with this prefix a browser
//! refuses one that came from another name of the same domain. With `Lax`, whoever follows a link from an email is
//! still signed in. What keeps other sites from asking for anything is in `asked.rs`.
//!
//! The prefix needs `Path=/`, so every request brings all of them. Each one is only read for its own company.
//!
//! <https://developer.mozilla.org/docs/Web/HTTP/Reference/Headers/Set-Cookie>

use crate::answer::Failure;
use axum::http::header::COOKIE;
use axum::http::{HeaderMap, HeaderValue};
use open_fatura_servidor::Session;
use std::time::{SystemTime, UNIX_EPOCH};
use uuid::Uuid;

/// Then comes the company, with no hyphens.
const NAME: &str = "__Host-session-";
const ATTRIBUTES: &str = "Path=/; Secure; HttpOnly; SameSite=Lax";

/// How many companies a browser can be signed in to. All the cookies go in one header, and nginx refuses one with
/// more than 8 KB. These take up to 5 KB.
pub(crate) const MOST: usize = 40;

/// One of the sessions of a browser. It looks right, but nobody asked the database yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Open {
    pub company: Uuid,
    pub session: Session,
    /// When the person signed in, in seconds. The browser can change it, and it only says which one to forget
    /// first.
    since: u64,
}

/// Every one in the request. A browser never sends two for a company, so nobody chooses between them. The other
/// cookies can have any bytes, and the name has to be exactly ours, because that's the one that browsers protect.
pub(crate) fn all(headers: &HeaderMap) -> Vec<Open> {
    let found: Vec<(Uuid, Option<Open>)> = headers
        .get_all(COOKIE)
        .iter()
        .flat_map(|header| header.as_bytes().split(|byte| *byte == b';'))
        .filter_map(|cookie| cookie.trim_ascii().strip_prefix(NAME.as_bytes()))
        .filter_map(|rest| {
            let end = rest.iter().position(|byte| *byte == b'=')?;
            let company = company(&rest[..end])?;
            Some((company, open(company, &rest[end + 1..])))
        })
        .collect();
    let times = |company| found.iter().filter(|(it, _)| *it == company).count();
    let alone = found.iter().filter(|(company, _)| times(*company) == 1);
    alone.filter_map(|(_, open)| open.clone()).collect()
}

/// The one for this company.
pub(crate) fn read(headers: &HeaderMap, company: Uuid) -> Option<Session> {
    let mut open = all(headers).into_iter();
    open.find(|it| it.company == company).map(|it| it.session)
}

/// Only as [`start`] writes it, or two names would be the same company.
fn company(name: &[u8]) -> Option<Uuid> {
    let company = Uuid::try_parse_ascii(name).ok()?;
    (company.simple().to_string().as_bytes() == name).then_some(company)
}

fn open(company: Uuid, value: &[u8]) -> Option<Open> {
    let (since, session) = str::from_utf8(value).ok()?.split_once('.')?;
    let is_number = !since.is_empty() && since.bytes().all(|it| it.is_ascii_digit());
    Some(Open {
        company,
        session: Session::parse(session)?,
        since: is_number.then(|| since.parse().ok())??,
    })
}

/// Ends when the browser closes, and the database ends it before that if it isn't used. If there are too many with
/// this one, the browser also forgets the oldest. Those end by themselves, for not being used.
pub(crate) fn start(
    company: Uuid,
    session: &Session,
    before: &[Open],
) -> Result<Vec<HeaderValue>, Failure> {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    let now = now.map_or(0, |it| it.as_secs());
    let name = company.simple();
    let value = session.expose();
    let mut cookies = vec![cookie(&format!(
        "{NAME}{name}={now}.{value}; {ATTRIBUTES}"
    ))?];
    let mut others: Vec<_> = before.iter().filter(|it| it.company != company).collect();
    others.sort_by_key(|it| it.since);
    let too_many = (others.len() + 1).saturating_sub(MOST);
    for old in &others[..too_many] {
        cookies.push(end(old.company)?);
    }
    Ok(cookies)
}

pub(crate) fn end(company: Uuid) -> Result<HeaderValue, Failure> {
    let name = company.simple();
    cookie(&format!("{NAME}{name}=; {ATTRIBUTES}; Max-Age=0"))
}

/// If something writes headers in a log, this one doesn't show.
fn cookie(text: &str) -> Result<HeaderValue, Failure> {
    let value = HeaderValue::from_str(text);
    let mut value = value.map_err(|_| Failure::internal("the cookie isn't a header"))?;
    value.set_sensitive(true);
    Ok(value)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    const OURS: Uuid = Uuid::from_u128(0x0198_0000_0000_7000_8000_0000_0000_0001);
    const NAME: &str = "__Host-session-01980000000070008000000000000001";

    fn value() -> String {
        "0123456789abcdef".repeat(4)
    }

    fn headers(cookies: &[&str]) -> HeaderMap {
        let mut headers = HeaderMap::new();
        for cookie in cookies {
            let cookie = HeaderValue::from_bytes(cookie.as_bytes()).unwrap();
            headers.append(COOKIE, cookie);
        }
        headers
    }

    fn read_all(cookies: &[&str]) -> Option<Session> {
        read(&headers(cookies), OURS)
    }

    #[test]
    fn the_session_is_found_among_other_cookies() {
        let ours = format!("{NAME}=1767000000.{}", value());
        let expected = Session::parse(&value());
        assert!(expected.is_some());
        assert_eq!(read_all(&[&ours]), expected);
        assert_eq!(read_all(&[&format!("a=1; {ours};b=2")]), expected);
        // A proxy can bring them apart.
        assert_eq!(read_all(&["a=1", &ours]), expected);
    }

    /// The session of one company never serves another, whatever else the browser has.
    #[test]
    fn each_company_only_gets_its_own() {
        let other = Uuid::from_u128(7);
        let theirs = format!("__Host-session-{}=5.{}", other.simple(), "b".repeat(64));
        assert_eq!(read_all(&[&theirs]), None);
        let both = headers(&[&format!("{theirs}; {NAME}=1.{}", value())]);
        assert_eq!(read(&both, OURS), Session::parse(&value()));
        assert_eq!(read(&both, other), Session::parse(&"b".repeat(64)));
        assert_eq!(read(&both, Uuid::from_u128(8)), None);
        assert_eq!(all(&both).len(), 2);
        // Two for one of them say nothing about the other.
        let twice = headers(&[&format!("{theirs}; {NAME}=1.{}; {theirs}", value())]);
        assert_eq!(read(&twice, other), None);
        assert_eq!(read(&twice, OURS), Session::parse(&value()));
    }

    /// Other programs in the same address can have cookies with anything in them.
    #[test]
    fn only_our_cookie_has_to_be_right() {
        let read_as = |name: &str| {
            let cookies = format!("a=\u{e3}; {name}=1.{}; \u{e3}", value());
            read_all(&[&cookies])
        };
        assert_eq!(read_as(NAME), Session::parse(&value()));
        // The browser only protects the exact name.
        for name in [
            format!("\u{a0}{NAME}"),
            format!("\u{2003}{NAME}"),
            format!("{NAME} "),
            NAME.to_uppercase(),
            "__Host-session".into(),
            "__Host-session-01980000-0000-7000-8000-000000000001".into(),
            "__Host-session-{01980000-0000-7000-8000-000000000001}".into(),
        ] {
            assert_eq!(read_as(&name), None, "{name}");
        }
    }

    #[test]
    fn what_no_browser_sends_is_no_session() {
        let value = value();
        for wrong in [
            String::new(),
            NAME.into(),
            format!("{NAME}="),
            format!("{NAME}={value}"),
            format!("{NAME}=.{value}"),
            format!("{NAME}=+1.{value}"),
            format!("{NAME}=99999999999999999999999.{value}"),
            format!("{NAME}=1.{}", &value[1..]),
            format!("{NAME}=1.{value}0"),
            format!("{NAME}=\"1.{value}\""),
            format!("{NAME}=1.{}z", &value[1..]),
            format!("{NAME}=1.{value}; {NAME}=1.{}", "f".repeat(64)),
            format!("{NAME}=1.{value}; {NAME}=wrong"),
        ] {
            assert_eq!(read_all(&[&wrong]), None, "{wrong}");
        }
    }

    #[test]
    fn the_browser_keeps_the_session_to_itself() {
        let session = Session::parse(&"a".repeat(64)).unwrap();
        let cookies = super::start(OURS, &session, &[]).unwrap();
        assert_eq!(cookies.len(), 1);
        let text = cookies[0].to_str().unwrap();
        let (start, rest) = text.split_once('.').unwrap();
        let since: u64 = start
            .strip_prefix(&format!("{NAME}="))
            .unwrap()
            .parse()
            .unwrap();
        assert!(since > 1_767_000_000);
        let expected = format!("{}; Path=/; Secure; HttpOnly; SameSite=Lax", "a".repeat(64));
        assert_eq!(rest, expected);
        assert!(cookies[0].is_sensitive());
        assert_eq!(
            format!("{session:?} {:?}", cookies[0]),
            "Session(..) Sensitive"
        );
        assert_eq!(read_all(&[text.split_once(';').unwrap().0]), Some(session));
        let expected = format!("{NAME}=; Path=/; Secure; HttpOnly; SameSite=Lax; Max-Age=0");
        assert!(super::end(OURS).unwrap() == expected);
    }

    /// Or nginx would refuse every request of this browser.
    #[test]
    fn the_oldest_are_forgotten() {
        let session = Session::parse(&"a".repeat(64)).unwrap();
        // In no order.
        let open = |count: u128| -> Vec<Open> {
            let one = |it: u128| Open {
                company: Uuid::from_u128(it + 100),
                session: session.clone(),
                since: u64::try_from((it * 7) % count).unwrap() + 1_767_000_000,
            };
            (0..count).map(one).collect()
        };
        assert_eq!(super::start(OURS, &session, &open(39)).unwrap().len(), 1);
        let before = open(41);
        let cookies = super::start(OURS, &session, &before).unwrap();
        let oldest = |since: u64| {
            let mut found = before.iter().filter(|it| it.since == 1_767_000_000 + since);
            super::end(found.next().unwrap().company).unwrap()
        };
        assert!(cookies[1..] == [oldest(0), oldest(1)]);
        // Signing in again to one that is already there takes no more room.
        let again = super::start(before[3].company, &session, &before[..40]).unwrap();
        assert_eq!(again.len(), 1);
        // What a browser sends then, in one header.
        let all: usize = before[..MOST]
            .iter()
            .map(|it| super::start(it.company, &it.session, &[]).unwrap()[0].len())
            .map(|length| length - ATTRIBUTES.len())
            .sum();
        assert!(all < 5 * 1024, "{all}");
    }
}
