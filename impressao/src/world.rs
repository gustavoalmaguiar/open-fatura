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

/// Noto Sans 2.015, under the licence in `fonts/OFL.txt`.
static FONTS: LazyLock<Vec<Font>> = LazyLock::new(|| {
    let files: [&[u8]; 2] = [
        include_bytes!("../fonts/NotoSans-Regular.ttf"),
        include_bytes!("../fonts/NotoSans-Bold.ttf"),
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

/// The characters that a font doesn't have, each one once.
pub(crate) fn missing(content: &Json) -> String {
    let mut missing = String::new();
    collect(content, &mut missing);
    missing
}

fn collect(content: &Json, missing: &mut String) {
    match content {
        Json::String(text) => {
            for it in text.chars() {
                let known = |font: &Font| font.info().coverage.contains(it.into());
                if it != '\n' && !FONTS.iter().all(known) && !missing.contains(it) {
                    missing.push(it);
                }
            }
        }
        Json::Array(list) => list.iter().for_each(|it| collect(it, missing)),
        Json::Object(fields) => fields.values().for_each(|it| collect(it, missing)),
        _ => {}
    }
}

pub(crate) fn pdf(content: &Json) -> Result<Vec<u8>, String> {
    let mut inputs = Dict::new();
    inputs.insert(Str::from("sheet"), Value::Str(content.to_string().into()));
    let world = Closed {
        library: LazyHash::new(Library::builder().with_inputs(inputs).build()),
        book: LazyHash::new(FontBook::from_fonts(FONTS.iter())),
        page: Source::detached(include_str!("sheet.typ")),
    };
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
