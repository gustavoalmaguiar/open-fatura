// SPDX-License-Identifier: AGPL-3.0-or-later
//! Which letters a PDF can have, and what happens to the others.

/// The characters that every printing program has to know what to do with, from the first to the last of
/// each run. The server asks before it issues a document, because an issued one can't be changed. The font
/// of the program that draws the invoices decides, and a test there compares both.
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

/// Whether a new document can have this character. It may be one that nobody sees and is left out.
pub fn can_print(character: char) -> bool {
    let code = u32::from(character);
    let after = PRINTABLE.partition_point(|(first, _)| *first <= code);
    after > 0 && code <= PRINTABLE[after - 1].1
}

/// Letters that some PDF have in one piece, and that come along when someone copies from them.
const JOINED: [(char, &str); 7] = [
    ('\u{fb00}', "ff"),
    ('\u{fb01}', "fi"),
    ('\u{fb02}', "fl"),
    ('\u{fb03}', "ffi"),
    ('\u{fb04}', "ffl"),
    ('\u{fb05}', "st"),
    ('\u{fb06}', "st"),
];

/// Whether it's written as more than one letter.
pub fn is_joined(character: char) -> bool {
    JOINED.iter().any(|(joined, _)| *joined == character)
}

/// Whether nobody would miss this character. A tab is a space, and marks of direction or places to
/// divide a word say nothing.
pub fn is_invisible(character: char) -> bool {
    visible(character).is_none_or(|it| it == ' ') && !is_lost(character)
}

/// Letters read in the wrong way, and icons that only have a meaning in the page they were copied from.
/// PDF/A refuses them. Without them the paper would say less than what was signed.
pub fn is_lost(character: char) -> bool {
    let is_line_end = character == '\u{85}';
    let is_private = matches!(character, '\u{e000}'..='\u{f8ff}' | '\u{f0000}'..='\u{10ffff}');
    is_private || matches!(character, '\u{7f}'..='\u{9f}') && !is_line_end
}

/// What shows that something is missing.
pub const EMPTY_BOX: char = '□';

/// What goes on paper for a text, with a font that has only some letters. It comes from other programs and
/// from the browser, and SAF-T takes all of it. Some would even change the order of the letters on the page.
///
/// The server doesn't issue what can't be printed, but it did before, and those documents need a PDF too.
pub fn on_paper(text: &str, has: impl Fn(char) -> bool) -> String {
    let mut page = text.replace("\r\n", " ");
    for (joined, letters) in JOINED {
        page = page.replace(joined, letters);
    }
    let printed = |character| {
        if is_lost(character) {
            return Some(EMPTY_BOX);
        }
        let visible = visible(character)?;
        Some(if has(visible) { visible } else { EMPTY_BOX })
    };
    page.chars().filter_map(printed).collect()
}

/// What a character looks like, or `None` if nobody sees it.
pub fn visible(character: char) -> Option<char> {
    match character {
        // Everything is one sentence. A description can have a hundred ends of lines, and would take
        // more than a page.
        '\n' | '\r' | '\u{85}' | '\u{2028}' | '\u{2029}' => Some(' '),
        '\t' | '\u{3000}' => Some(' '),
        // Soft hyphens, joiners, marks of direction and of byte order, and variants of a letter.
        '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{180b}'..='\u{180e}' | '\u{200b}'..='\u{200f}' => {
            None
        }
        '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{fe00}'..='\u{fe0f}' => None,
        '\u{feff}' | '\u{e0000}'..='\u{e0fff}' => None,
        // SAF-T takes some of these, which come from a file read with the wrong letters.
        character if character.is_control() => None,
        character => Some(character),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn everyone_agrees_on_what_nobody_sees() {
        let invisible = [
            ('\0', ' '),
            ('\u{85}', '\u{85}'),
            ('\u{ad}', '\u{ad}'),
            ('\u{34f}', '\u{34f}'),
            ('\u{61c}', '\u{61c}'),
            ('\u{180b}', '\u{180e}'),
            ('\u{200b}', '\u{200f}'),
            ('\u{2028}', '\u{202e}'),
            ('\u{2060}', '\u{206f}'),
            ('\u{3000}', '\u{3000}'),
            ('\u{fe00}', '\u{fe0f}'),
            ('\u{feff}', '\u{feff}'),
            ('\u{e0000}', '\u{e0fff}'),
        ];
        for character in '\0'..=char::MAX {
            let is_there = |(first, last)| (first..=last).contains(&character);
            let expected = invisible.into_iter().any(is_there);
            let code = u32::from(character);
            assert_eq!(is_invisible(character), expected, "{code:#06x}");
        }
    }

    /// Without them the paper would say less than what was signed.
    #[test]
    fn what_is_lost_leaves_a_box_and_is_never_issued() {
        for character in [
            '\u{80}',
            '\u{9f}',
            '\u{7f}',
            '\u{e001}',
            '\u{f8ff}',
            '\u{f0000}',
        ] {
            let code = u32::from(character);
            assert!(!can_print(character), "{code:#06x}");
            assert_eq!(on_paper(&character.to_string(), |_| true), "□");
        }
    }

    #[test]
    fn a_text_is_one_sentence_with_normal_letters() {
        let written = "Con\u{fb01}ança\tde\r\n5\u{3000}m²\u{200b}\u{202e}\u{7} 北 fim\u{85}";
        let page = on_paper(written, |it| it != '北');
        assert_eq!(page, "Confiança de 5 m² □ fim ");
    }

    /// A document that was issued with a letter has to be printed again with the same one (Despacho n.º 8632/2014,
    /// 2.2.15). So these can only get more, and nobody takes one out of the file.
    #[test]
    fn no_letter_is_ever_taken_out() {
        let first = include_str!("first-letters.txt").split_whitespace();
        let mut count = 0;
        for run in first {
            let (from, to) = run.split_once('-').unwrap_or((run, run));
            let [from, to] = [from, to].map(|it| u32::from_str_radix(it, 16).unwrap());
            for character in (from..=to).filter_map(char::from_u32) {
                assert!(can_print(character), "{:#06x}", u32::from(character));
                count += 1;
            }
        }
        assert_eq!(count, 6292);
    }

    /// Whoever draws does it again to what the server already did.
    #[test]
    fn doing_it_twice_changes_nothing() {
        for character in '\0'..=char::MAX {
            let once = on_paper(&format!("a{character}b\r\n"), can_print);
            assert_eq!(
                on_paper(&once, can_print),
                once,
                "{:#06x}",
                u32::from(character)
            );
        }
    }
}
