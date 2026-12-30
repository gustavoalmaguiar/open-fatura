// SPDX-License-Identifier: AGPL-3.0-or-later
//! Whom people talk to when the program can't help them. Whoever installs it chooses, and anyone who opens the address
//! sees it. So a wrong one is refused when the program starts, and never gets to a page.

use crate::answer::set;
use axum::body::Bytes;
use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE};
use axum::response::Response;
use open_fatura_servidor::{is_address, is_hidden};
use open_fatura_servidor_contract::{Contact, Installation};

const LONGEST_NAME: usize = 60;

/// The most digits of a number, with the ones of the country (ITU-T E.164, 6). An extension has only some.
const DIGITS: std::ops::RangeInclusive<usize> = 3..=15;

/// For Unicode these are letters, and they look like nothing: they hold the place of a part of a Korean one.
const EMPTY_LETTERS: [char; 4] = ['\u{115f}', '\u{1160}', '\u{3164}', '\u{ffa0}'];

pub(crate) fn name(text: String) -> Result<String, String> {
    let says_something = |it: char| it.is_alphanumeric() && !EMPTY_LETTERS.contains(&it);
    let is_right = text.chars().any(says_something)
        && text.trim() == text
        && text.chars().count() <= LONGEST_NAME
        && !text.chars().any(is_hidden);
    is_right.then_some(text).ok_or_else(|| {
        format!(
            "OPEN_FATURA_CONTACT_NAME tem de ser um nome com {LONGEST_NAME} letras ou menos, numa só linha, e não só com sinais. Para não \
             haver nenhum, retire a variável."
        )
    })
}

/// In a link, some of the characters of an address would be something else, such as the subject or other people
/// (RFC 6068, 2). Only the ones that mean nothing there are taken.
pub(crate) fn email(text: String) -> Result<String, String> {
    let is_plain = |it: char| it.is_ascii_alphanumeric() || "@._+-".contains(it);
    let is_right = is_address(&text) && text.chars().all(is_plain);
    is_right.then_some(text).ok_or_else(|| {
        "OPEN_FATURA_CONTACT_EMAIL tem de ser um só email, como apoio@exemplo.pt, com letras sem acentos, algarismos, \
         ponto, _, + e -. Para não haver nenhum, retire a variável."
            .into()
    })
}

pub(crate) fn phone(text: String) -> Result<String, String> {
    let number = text.strip_prefix('+').unwrap_or(&text);
    let groups = || number.split(' ');
    let is_right = groups().all(|it| !it.is_empty() && it.bytes().all(|it| it.is_ascii_digit()))
        && DIGITS.contains(&groups().map(str::len).sum());
    is_right.then_some(text).ok_or_else(|| {
        "OPEN_FATURA_CONTACT_PHONE tem de ser um só número, como +351 200 000 000, com algarismos e um espaço entre \
         eles. Para não haver nenhum, retire a variável."
            .into()
    })
}

/// The answer, made only once. It has to be there when a company doesn't open, or when so many are asking that nobody
/// else gets in. So it takes no place, asks no database and writes nothing in the log.
pub(crate) struct Ready(Bytes);

impl Ready {
    pub fn new(contact: Option<Contact>) -> Self {
        Self(
            serde_json::to_vec(&Installation { contact })
                .unwrap_or_default()
                .into(),
        )
    }

    pub fn answer(&self) -> Response {
        let mut response = Response::new(self.0.clone().into());
        set(&mut response, CONTENT_TYPE, "application/json");
        // The same for everyone. Whoever changes it doesn't wait long for people to see it.
        set(&mut response, CACHE_CONTROL, "max-age=300");
        response
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_only_text_that_everyone_sees() {
        for right in [
            "Ana",
            "김",
            "24",
            "Apoio da Empresa de Exemplo, Lda.",
            "<b>Ana</b>",
        ] {
            assert_eq!(name(right.into()).unwrap(), right);
        }
        assert!(name("á".repeat(60)).is_ok());
        for wrong in [
            "",
            " ",
            " Ana",
            "Ana ",
            "Ana\nBruno",
            "Ana\u{202e}",
            "A\u{200b}na",
            "Ana\0",
            // These look empty.
            "\u{2800}",
            "\u{3164}",
            "\u{115f}\u{1160}",
            "\u{ffa0}",
            "-",
            &"á".repeat(61),
        ] {
            assert!(name(wrong.into()).is_err(), "{wrong:?}");
        }
    }

    #[test]
    fn an_email_can_not_be_more_than_that_in_a_link() {
        for right in ["apoio@exemplo.pt", "ana.b_c+faturas-1@mail.exemplo.pt"] {
            assert_eq!(email(right.into()).unwrap(), right);
        }
        for wrong in [
            "",
            "apoio",
            "apoio@exemplo",
            "Apoio <apoio@exemplo.pt>",
            "apoio@exemplo.pt,outro@exemplo.pt",
            "mailto:apoio@exemplo.pt",
            "javascript:alert(1)",
            "apoio@exemplo.pt?subject=a",
            // These are right, but not in a link.
            "apoio?subject=a@exemplo.pt",
            "apoio?bcc=outro%40exemplo.pt&a=b@exemplo.pt",
            "apoio%2Coutro@exemplo.pt",
            "apoio#a@exemplo.pt",
            "apoio/a@exemplo.pt",
            "apoio@exemplo.pt\n",
        ] {
            assert!(email(wrong.into()).is_err(), "{wrong:?}");
        }
    }

    #[test]
    fn a_phone_is_only_a_number() {
        for right in ["+351 200 000 000", "200000000", "112", "+123456789012345"] {
            assert_eq!(phone(right.into()).unwrap(), right);
        }
        for wrong in [
            "",
            "+",
            "12",
            "+1234567890123456",
            "+351  200",
            " 200000000",
            "200000000 ",
            "+ 351 200",
            "00351-200-000-000",
            "200000000;ext=1",
            "200+000",
            "*21*200000000#",
            "tel:200000000",
            "٢٠٠٠٠٠",
        ] {
            assert!(phone(wrong.into()).is_err(), "{wrong:?}");
        }
    }

    #[test]
    fn without_a_contact_the_answer_says_so() {
        assert_eq!(&Ready::new(None).0[..], br#"{"contact":null}"#);
    }
}
