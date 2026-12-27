// SPDX-License-Identifier: AGPL-3.0-or-later
use serde_json::Value as Json;
use std::sync::LazyLock;
use typst::diag::{FileError, FileResult, SourceDiagnostic};
use typst::foundations::{Bytes, Datetime, Dict, Duration, Str, Value};
use typst::syntax::{FileId, Source};
use typst::text::{Font, FontBook};
use typst::utils::LazyHash;
use typst::{Library, LibraryExt, World};
use typst_layout::PagedDocument;
use typst_pdf::{PdfOptions, PdfStandard, PdfStandards};

/// Inter 4.1, under the licence in `fonts/LICENSE.txt`.
static FONTS: LazyLock<Vec<Font>> = LazyLock::new(|| {
    let files: [&[u8]; 3] = [
        include_bytes!("../fonts/Inter-Regular.ttf"),
        include_bytes!("../fonts/Inter-Medium.ttf"),
        include_bytes!("../fonts/Inter-SemiBold.ttf"),
    ];
    let fonts = files.into_iter().map(|it| Font::new(Bytes::new(it), 0));
    fonts.flatten().collect()
});

/// All that the page can reach: its own text, its fonts and what it's given. No files, no network
/// and no clock.
struct Closed {
    library: LazyHash<Library>,
    book: LazyHash<FontBook>,
    page: Source,
}

impl Closed {
    fn new(inputs: Dict, page: &str) -> Self {
        Self {
            library: LazyHash::new(Library::builder().with_inputs(inputs).build()),
            book: LazyHash::new(FontBook::from_fonts(FONTS.iter())),
            page: Source::detached(page),
        }
    }
}

impl World for Closed {
    fn library(&self) -> &LazyHash<Library> {
        &self.library
    }

    fn book(&self) -> &LazyHash<FontBook> {
        &self.book
    }

    fn main(&self) -> FileId {
        self.page.id()
    }

    fn source(&self, id: FileId) -> FileResult<Source> {
        if id == self.page.id() {
            Ok(self.page.clone())
        } else {
            Err(FileError::AccessDenied)
        }
    }

    fn file(&self, _: FileId) -> FileResult<Bytes> {
        Err(FileError::AccessDenied)
    }

    fn font(&self, index: usize) -> Option<Font> {
        FONTS.get(index).cloned()
    }

    fn today(&self, _: Option<Duration>) -> Option<Datetime> {
        None
    }
}

/// Leaves out what nobody sees, and shows a box for what the font doesn't have. It comes from other programs and from the browser, SAF-T takes it. Some of it would even change the order of the letters on the page.
pub(crate) fn clean(content: &mut Json) {
    match content {
        Json::String(text) => {
            let mut text_of_page = text.replace("\r\n", " ");
            for (joined, letters) in JOINED {
                text_of_page = text_of_page.replace(joined, letters);
            }
            *text = text_of_page.chars().filter_map(printed).collect();
        }
        Json::Array(list) => list.iter_mut().for_each(clean),
        Json::Object(fields) => fields.values_mut().for_each(clean),
        _ => {}
    }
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

/// Whether nobody would miss this character. A tab is a space, and marks of direction or places to
/// divide a word say nothing.
pub(crate) fn is_invisible(character: char) -> bool {
    visible(character).is_none_or(|it| it == ' ') && !is_lost(character)
}

/// Letters read in the wrong way, and icons that only have a meaning in the page they were copied from.
/// PDF/A refuses them. Without them the paper would say less than what was signed.
fn is_lost(character: char) -> bool {
    let is_line_end = character == '\u{85}';
    let is_private = matches!(character, '\u{e000}'..='\u{f8ff}' | '\u{f0000}'..='\u{10ffff}');
    is_private || matches!(character, '\u{7f}'..='\u{9f}') && !is_line_end
}

/// Whether a new document can have this character. It may be one that nobody sees and is left out.
pub(crate) fn can_print(character: char) -> bool {
    let is_joined = JOINED.iter().any(|(joined, _)| *joined == character);
    is_joined || !is_lost(character) && visible(character).is_none_or(is_in_the_fonts)
}

fn is_in_the_fonts(character: char) -> bool {
    let covers = |font: &Font| font.info().coverage.contains(character.into());
    FONTS.iter().all(covers)
}

/// What goes on paper for a character. The server doesn't issue one that can't be printed, but it did
/// before, and those documents need a PDF too. An empty box shows that something is missing.
fn printed(character: char) -> Option<char> {
    if is_lost(character) {
        return Some(EMPTY_BOX);
    }
    let visible = visible(character)?;
    Some(if is_in_the_fonts(visible) {
        visible
    } else {
        EMPTY_BOX
    })
}

const EMPTY_BOX: char = '□';

fn visible(character: char) -> Option<char> {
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

pub(crate) fn pdf(content: &Json) -> Result<Vec<u8>, String> {
    let mut inputs = Dict::new();
    inputs.insert(Str::from("sheet"), Value::Str(content.to_string().into()));
    let world = Closed::new(inputs, include_str!("sheet.typ"));
    let compiled = typst::compile::<PagedDocument>(&world);
    let warnings: Vec<_> = compiled.warnings.into_iter().collect();
    if !warnings.is_empty() {
        return Err(explain(&warnings));
    }
    let document = compiled.output.map_err(|it| explain(&it))?;
    let options = PdfOptions {
        standards: PdfStandards::new(&[PdfStandard::A_2a])
            .map_err(|it| it.message().to_string())?,
        ..Default::default()
    };
    typst_pdf::pdf(&document, &options).map_err(|it| explain(&it))
}

fn explain(problems: &[SourceDiagnostic]) -> String {
    let problems: Vec<_> = problems.iter().map(|it| it.message.as_str()).collect();
    problems.join("; ")
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use typst::layout::Abs;
    use typst::text::{FontInstance, FontVariations};

    /// Otherwise a text could have only letters that leave the paper empty.
    #[test]
    fn every_letter_that_counts_as_visible_has_a_shape() {
        let normal = |font: &Font| {
            let variations = FontVariations::default();
            font.clone()
                .instantiate(font.info().variant, Abs::pt(10.0), &variations)
        };
        let fonts: Vec<FontInstance> = FONTS.iter().map(normal).collect();
        let mut empty = Vec::new();
        for character in ('\0'..=char::MAX).filter(|it| can_print(*it)) {
            if is_invisible(character) || character.is_whitespace() {
                continue;
            }
            // The ones in one piece are printed as normal letters.
            let Some(shown) = visible(character).filter(|it| is_in_the_fonts(*it)) else {
                continue;
            };
            let has_shape = |font: &FontInstance| {
                let glyph = font.ttf().glyph_index(shown);
                glyph.is_some_and(|it| font.ttf().glyph_bounding_box(it).is_some())
            };
            if !fonts.iter().all(has_shape) {
                empty.push(format!("{:#06x}", u32::from(character)));
            }
        }
        assert_eq!(empty, Vec::<String>::new());
    }

    /// The text of a customer is never code. If it were, it still couldn't reach anything.
    #[test]
    fn a_page_reaches_nothing() {
        for (page, expected) in [
            ("#read(\"/etc/passwd\")", "access denied"),
            ("#read(\"/etc/hosts\", encoding: none)", "access denied"),
            ("#include \"/etc/passwd\"", "access denied"),
            ("#image(\"/etc/passwd\")", "access denied"),
            ("#import \"@preview/cetz:0.3.0\"", "access denied"),
            ("#datetime.today()", "unable to get the current date"),
        ] {
            let world = Closed::new(Dict::new(), page);
            let result = typst::compile::<PagedDocument>(&world).output;
            let why = explain(&result.unwrap_err());
            assert!(why.contains(expected), "{page}: {why}");
        }
    }
}
