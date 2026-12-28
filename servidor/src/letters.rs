// SPDX-License-Identifier: AGPL-3.0-or-later
use crate::document::Document;

/// The characters that a PDF can have, from the first to the last of each run. The font decides, and
/// it's in the printing program, which is too large to depend on. A test compares both.
#[rustfmt::skip]
const PRINTABLE: [(u32, u32); 181] = [
    (0x0000, 0x007e), (0x0085, 0x0085), (0x00a0, 0x0148), (0x014a, 0x01c3),
    (0x01c5, 0x0254), (0x0256, 0x027b), (0x027e, 0x0284), (0x0286, 0x0290),
    (0x0292, 0x02a4), (0x02a6, 0x0304), (0x0306, 0x030a), (0x030c, 0x030c),
    (0x030f, 0x030f), (0x0313, 0x0313), (0x0315, 0x0315), (0x031b, 0x031b),
    (0x0323, 0x0323), (0x0326, 0x0328), (0x032c, 0x032c), (0x0337, 0x0338),
    (0x0342, 0x0343), (0x0346, 0x036f), (0x0374, 0x0376), (0x037a, 0x037f),
    (0x0384, 0x038a), (0x038c, 0x038c), (0x038e, 0x03a1), (0x03a3, 0x03d7),
    (0x03dc, 0x03dd), (0x03f0, 0x03f6), (0x03f9, 0x03fa), (0x03fc, 0x0479),
    (0x0480, 0x049d), (0x04a0, 0x04ff), (0x052f, 0x052f), (0x061c, 0x061c),
    (0x0e3f, 0x0e3f), (0x180b, 0x180e), (0x1d00, 0x1d00), (0x1d0d, 0x1d0d),
    (0x1d1b, 0x1d1b), (0x1d43, 0x1d43), (0x1d47, 0x1d49), (0x1d4d, 0x1d4d),
    (0x1d4f, 0x1d50), (0x1d52, 0x1d52), (0x1d56, 0x1d58), (0x1d5b, 0x1d5b),
    (0x1d62, 0x1d65), (0x1d9c, 0x1d9c), (0x1da0, 0x1da0), (0x1dbb, 0x1dbb),
    (0x1dbf, 0x1df5), (0x1dfc, 0x1e9b), (0x1e9d, 0x1f15), (0x1f18, 0x1f1d),
    (0x1f20, 0x1f45), (0x1f48, 0x1f4d), (0x1f50, 0x1f57), (0x1f59, 0x1f59),
    (0x1f5b, 0x1f5b), (0x1f5d, 0x1f5d), (0x1f5f, 0x1f7d), (0x1f80, 0x1fb4),
    (0x1fb6, 0x1fc4), (0x1fc6, 0x1fd3), (0x1fd6, 0x1fdb), (0x1fdd, 0x1fef),
    (0x1ff2, 0x1ff4), (0x1ff6, 0x1ffe), (0x2000, 0x2055), (0x2057, 0x2057),
    (0x205f, 0x2071), (0x2074, 0x208e), (0x2090, 0x209c), (0x20a0, 0x20af),
    (0x20b1, 0x20b5), (0x20b8, 0x20ba), (0x20bc, 0x20c0), (0x20db, 0x20de),
    (0x20e8, 0x20e8), (0x20f0, 0x20f0), (0x2100, 0x2101), (0x2103, 0x2103),
    (0x2105, 0x2106), (0x2109, 0x2109), (0x2113, 0x2113), (0x2116, 0x2117),
    (0x211e, 0x2122), (0x2126, 0x2126), (0x212a, 0x212b), (0x212e, 0x212e),
    (0x2132, 0x2132), (0x213b, 0x213b), (0x214d, 0x214d), (0x2150, 0x217f),
    (0x2183, 0x2186), (0x2189, 0x2189), (0x2190, 0x2199), (0x21a9, 0x21aa),
    (0x21b0, 0x21b1), (0x21b3, 0x21b5), (0x21ba, 0x21bb), (0x21d0, 0x21d0),
    (0x21d2, 0x21d2), (0x21d4, 0x21d4), (0x21de, 0x21df), (0x21e4, 0x21e5),
    (0x21e7, 0x21e7), (0x21ea, 0x21ea), (0x2202, 0x2202), (0x2205, 0x2206),
    (0x220f, 0x220f), (0x2211, 0x2212), (0x221a, 0x221a), (0x221e, 0x221e),
    (0x222b, 0x222b), (0x2236, 0x2236), (0x2248, 0x2248), (0x2260, 0x2260),
    (0x2264, 0x2265), (0x2295, 0x2298), (0x2303, 0x2305), (0x2318, 0x2318),
    (0x2325, 0x2327), (0x232b, 0x232b), (0x2380, 0x2380), (0x2387, 0x2387),
    (0x238b, 0x238b), (0x23ce, 0x23cf), (0x2423, 0x2423), (0x2460, 0x2468),
    (0x24b6, 0x24cf), (0x24ea, 0x24ea), (0x25a0, 0x25a2), (0x25aa, 0x25aa),
    (0x25b2, 0x25b3), (0x25b6, 0x25b7), (0x25ba, 0x25bd), (0x25c0, 0x25c1),
    (0x25c4, 0x25c7), (0x25ca, 0x25cb), (0x25cf, 0x25cf), (0x25e6, 0x25e6),
    (0x25ef, 0x25ef), (0x2600, 0x2600), (0x2605, 0x2606), (0x263c, 0x263c),
    (0x2661, 0x2661), (0x2665, 0x2665), (0x266a, 0x266b), (0x26a0, 0x26a0),
    (0x2713, 0x2713), (0x2717, 0x2717), (0x2756, 0x2756), (0x2764, 0x2764),
    (0x2780, 0x2788), (0x27ef, 0x27ef), (0x27f5, 0x27fa), (0x2913, 0x2913),
    (0x2a38, 0x2a38), (0x2b06, 0x2b06), (0x2b12, 0x2b13), (0x2b1c, 0x2b1c),
    (0x2b24, 0x2b24), (0x2c7c, 0x2c7c), (0x2c7f, 0x2c7f), (0x2dff, 0x2dff),
    (0x2e18, 0x2e18), (0x3000, 0x3000), (0xa69f, 0xa69f), (0xa7ff, 0xa7ff),
    (0xa92e, 0xa92e), (0xfb00, 0xfb06), (0xfe00, 0xfe0f), (0xfeff, 0xfeff),
    (0x1f12f, 0x1f149), (0x1f16a, 0x1f16b), (0x1f850, 0x1f850), (0x1f852, 0x1f852),
    (0xe0000, 0xe0fff),
];

/// The ones among them that nobody sees, such as a space or a place to divide a word.
#[rustfmt::skip]
const INVISIBLE: [(u32, u32); 13] = [
    (0x0000, 0x0020), (0x0085, 0x0085), (0x00ad, 0x00ad), (0x034f, 0x034f),
    (0x061c, 0x061c),
    (0x180b, 0x180e), (0x200b, 0x200f), (0x2028, 0x202e), (0x2060, 0x206f),
    (0x3000, 0x3000), (0xfe00, 0xfe0f), (0xfeff, 0xfeff), (0xe0000, 0xe0fff),
];

fn is_in(runs: &[(u32, u32)], character: char) -> bool {
    let code = u32::from(character);
    let after = runs.partition_point(|(first, _)| *first <= code);
    after > 0 && code <= runs[after - 1].1
}

/// Whether it corrects an invoice.
fn is_note(document: &Document) -> bool {
    document
        .lines
        .iter()
        .any(|line| line.corrects_line.is_some())
}

/// Whether there is something that nobody sees, spaces included.
pub(crate) fn has_unseen(text: &str) -> bool {
    text.chars().any(is_unseen)
}

/// Whether the paper would show nothing.
pub(crate) fn is_blank(text: &str) -> bool {
    !text.is_empty() && text.chars().all(is_unseen)
}

/// The characters of a text that a PDF couldn't show, each one once.
pub(crate) fn missing_from_font(text: &str) -> String {
    let mut missing = String::new();
    for character in text.chars() {
        if !is_in(&PRINTABLE, character) && !missing.contains(character) {
            missing.push(character);
        }
    }
    missing
}

/// Whether nobody would see it. The table of the customers refuses these and more, in
/// `nif_can_be_printed`.
fn is_unseen(character: char) -> bool {
    character.is_whitespace() || is_in(&INVISIBLE, character)
}

/// Whether nobody would see it, or it would change what is around it, such as the ones that turn the text
/// around. A space between words is what it looks like.
pub fn is_hidden(character: char) -> bool {
    character != ' ' && (character.is_control() || is_in(&INVISIBLE, character))
}

/// The characters of a document that its PDF couldn't show, each one once. An issued document can't be
/// changed, and would always have an empty box there.
///
/// A note copies the customer and the unit from its invoice, which may be from before this rule. It
/// can't change them, so they aren't looked at, or that invoice could never be corrected. It also starts
/// with the descriptions of the invoice, which are in `copied`.
pub(crate) fn unprintable(document: &Document, copied: &[String]) -> String {
    let own_texts = [
        &document.issuer_name,
        &document.issuer_address,
        &document.issuer_city,
        &document.issuer_postal_code,
        &document.issuer_nif,
        &document.document_number,
        &document.atcud,
    ];
    let customer = [
        &document.customer_name,
        &document.customer_address,
        &document.customer_city,
        &document.customer_postal_code,
        &document.customer_country,
        &document.customer_nif,
    ];
    let copies = is_note(document);
    let line_texts = document.lines.iter().flat_map(|line| {
        let description = Some(&line.description).filter(|it| !copied.contains(it));
        let sometimes = [
            &line.exemption_mention,
            &line.corrects_document_number,
            &line.correction_reason,
        ];
        let unit = (!copies).then_some(&line.unit);
        let sometimes = sometimes.into_iter().flatten();
        [&line.tax_region]
            .into_iter()
            .chain(sometimes)
            .chain(description)
            .chain(unit)
    });
    let customer = customer.into_iter().filter(|_| !copies);
    let texts = own_texts.into_iter().chain(customer).chain(line_texts);
    missing_letters(texts.map(String::as_str))
}

/// The characters that a PDF couldn't show, each one once.
pub(crate) fn missing_letters<'a>(texts: impl IntoIterator<Item = &'a str>) -> String {
    let mut missing = String::new();
    for character in texts.into_iter().flat_map(str::chars) {
        if !is_in(&PRINTABLE, character) && !missing.contains(character) {
            missing.push(character);
        }
    }
    missing
}

/// The field that would show nothing on paper, with the name that it has in SAF-T. In a NIF, one letter
/// that nobody sees is enough: it would be another NIF, and nobody could tell.
pub(crate) fn blank_field(document: &Document, copied: &[String]) -> Option<&'static str> {
    let is_sale = !is_note(document);
    if is_sale && document.customer_nif.chars().any(is_unseen) {
        return Some("CustomerTaxID");
    }
    let customer = [
        ("CompanyName", &document.customer_name),
        ("AddressDetail", &document.customer_address),
        ("City", &document.customer_city),
        ("PostalCode", &document.customer_postal_code),
    ];
    let lines = document.lines.iter().flat_map(|line| {
        let description = Some(&line.description).filter(|it| !copied.contains(it));
        [
            ("Description", description),
            ("UnitOfMeasure", is_sale.then_some(&line.unit)),
            ("Reason", line.correction_reason.as_ref()),
        ]
    });
    [("CompanyName", &document.issuer_name)]
        .into_iter()
        .chain(customer.into_iter().filter(|_| is_sale))
        .chain(lines.filter_map(|(field, text)| Some((field, text?))))
        .find(|(_, text)| is_blank(text))
        .map(|(field, _)| field)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn they_are_the_same_lists_as_in_the_printing_program() {
        for character in '\0'..=char::MAX {
            let code = u32::from(character);
            let other = open_fatura_impressao::can_print(character);
            assert_eq!(is_in(&PRINTABLE, character), other, "{code:#06x}");
            let other = open_fatura_impressao::is_invisible(character);
            assert_eq!(is_in(&INVISIBLE, character), other, "{code:#06x}");
        }
    }
}
