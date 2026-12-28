// SPDX-License-Identifier: AGPL-3.0-or-later
//! The cookie with the session. A script can't read it (`HttpOnly`), it only goes through HTTPS
//! (`Secure`), and with this prefix a browser refuses one that came from another name of the same
//! domain. With `Lax`, whoever follows a link from an email is still signed in. What keeps other sites
//! from asking for anything is in `asked.rs`.
//!
//! <https://developer.mozilla.org/docs/Web/HTTP/Reference/Headers/Set-Cookie>

use crate::answer::Failure;
use axum::http::header::COOKIE;
use axum::http::{HeaderMap, HeaderValue};
use open_fatura_servidor::Session;

const NAME: &str = "__Host-session";
const ATTRIBUTES: &str = "Path=/; Secure; HttpOnly; SameSite=Lax";

/// The one in the request. It looks right, but nobody asked the database yet. A browser never sends two,
/// so nobody chooses between them. The others can have any bytes, and the name has to be exactly ours,
/// because that's the one that browsers protect.
pub(crate) fn read(headers: &HeaderMap) -> Option<Session> {
    let mut values = headers
        .get_all(COOKIE)
        .iter()
        .flat_map(|header| header.as_bytes().split(|byte| *byte == b';'))
        .filter_map(|cookie| cookie.trim_ascii().strip_prefix(NAME.as_bytes()))
        .filter_map(|rest| rest.strip_prefix(b"="));
    let value = values.next()?;
    let value = str::from_utf8(value).ok()?;
    values.next().is_none().then(|| Session::parse(value))?
}

/// Ends when the browser closes, and the database ends it before that if it isn't used.
pub(crate) fn start(session: &Session) -> Result<HeaderValue, Failure> {
    cookie(&format!("{NAME}={}; {ATTRIBUTES}", session.expose()))
}

pub(crate) fn end() -> Result<HeaderValue, Failure> {
    cookie(&format!("{NAME}=; {ATTRIBUTES}; Max-Age=0"))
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

    fn read_all(cookies: &[&str]) -> Option<Session> {
        let mut headers = HeaderMap::new();
        for cookie in cookies {
            headers.append(COOKIE, cookie.parse().unwrap());
        }
        read(&headers)
    }

    #[test]
    fn the_session_is_found_among_other_cookies() {
        let value = "0123456789abcdef".repeat(4);
        let ours = format!("__Host-session={value}");
        let expected = Session::parse(&value);
        assert!(expected.is_some());
        assert_eq!(read_all(&[&ours]), expected);
        assert_eq!(read_all(&[&format!("a=1; {ours};b=2")]), expected);
        // A proxy can bring them apart.
        assert_eq!(read_all(&["a=1", &ours]), expected);
    }

    /// Other programs in the same address can have cookies with anything in them.
    #[test]
    fn only_our_cookie_has_to_be_right() {
        let value = "0123456789abcdef".repeat(4);
        let read_as = |name: &str| {
            let cookies = format!("a=\u{e3}; {name}={value}; \u{e3}");
            let mut headers = HeaderMap::new();
            headers.insert(COOKIE, HeaderValue::from_bytes(cookies.as_bytes()).unwrap());
            read(&headers)
        };
        assert_eq!(read_as("__Host-session"), Session::parse(&value));
        // The browser only protects the exact name.
        for name in [
            "\u{a0}__Host-session",
            "\u{2003}__Host-session",
            "__Host-session ",
        ] {
            assert_eq!(read_as(name), None);
        }
    }

    #[test]
    fn what_no_browser_sends_is_no_session() {
        let value = "0123456789abcdef".repeat(4);
        for wrong in [
            String::new(),
            "__Host-session".into(),
            "__Host-session=".into(),
            format!("session={value}"),
            format!("__host-session={value}"),
            format!("__Host-session={}", &value[1..]),
            format!("__Host-session={value}0"),
            format!("__Host-session=\"{value}\""),
            format!("__Host-session={}z", &value[1..]),
            format!("__Host-session={value}; __Host-session={}", "f".repeat(64)),
        ] {
            assert_eq!(read_all(&[&wrong]), None);
        }
    }

    #[test]
    fn the_browser_keeps_the_session_to_itself() {
        let session = Session::parse(&"a".repeat(64)).unwrap();
        let cookie = super::start(&session).unwrap();
        let expected = format!(
            "__Host-session={}; Path=/; Secure; HttpOnly; SameSite=Lax",
            "a".repeat(64)
        );
        assert!(cookie == expected);
        assert!(cookie.is_sensitive());
        assert_eq!(format!("{session:?} {cookie:?}"), "Session(..) Sensitive");
        let expected = "__Host-session=; Path=/; Secure; HttpOnly; SameSite=Lax; Max-Age=0";
        assert!(super::end().unwrap() == expected);
    }
}
