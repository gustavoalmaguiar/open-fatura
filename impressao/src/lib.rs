// SPDX-License-Identifier: AGPL-3.0-or-later
//! Turns the content of a document into a PDF.
//!
//! It knows nothing about tax. Whoever calls it decides every word, and it decides where they go.
//! It runs as a program of its own, so that a failure here never stops the one that issues
//! documents.
mod qr;
mod world;

pub use open_fatura_servidor_protocol::printing::{Row, Sheet};
use qr::QrDrawing;
use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PrintError {
    InvalidSheet(&'static str),
    Failed(String),
}

impl fmt::Display for PrintError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidSheet(field) => write!(f, "the field {field} isn't valid"),
            Self::Failed(why) => write!(f, "the PDF could not be made: {why}"),
        }
    }
}

impl std::error::Error for PrintError {}

/// The PDF of a document. It's a PDF/A-2a, which has no code, brings its fonts and can be read out
/// loud. The law doesn't ask for that standard.
pub fn print(sheet: &Sheet) -> Result<Vec<u8>, PrintError> {
    sheet.check().map_err(PrintError::InvalidSheet)?;
    let [year, month, day] = sheet.day().ok_or(PrintError::InvalidSheet("date"))?;
    let qr = QrDrawing::new(&sheet.qr).ok_or(PrintError::InvalidSheet("qr"))?;

    let failed = |why: String| PrintError::Failed(why);
    let sheet = &with_places_to_break(sheet);
    let mut content = serde_json::to_value(sheet).map_err(|it| failed(it.to_string()))?;
    world::clean(&mut content);
    content["year"] = year.into();
    content["month"] = month.into();
    content["day"] = day.into();
    content["qr_image"] = qr.svg.into();
    content["qr_side"] = qr.millimetres.into();
    world::pdf(&content).map_err(failed)
}

/// What comes from a web page or from Word may have only spaces that never end a line. In a sentence
/// they become normal ones. The amounts keep theirs.
fn with_places_to_break(sheet: &Sheet) -> Sheet {
    let mut sheet = sheet.clone();
    let details = sheet.details.iter_mut().map(|(_, value)| value);
    let descriptions = sheet.rows.iter_mut().filter_map(|it| it.cells.first_mut());
    let sentences = sheet.issuer.iter_mut().chain(&mut sheet.customer);
    for text in sentences
        .chain(&mut sheet.reasons)
        .chain(details)
        .chain(descriptions)
    {
        *text = text.replace(['\u{a0}', '\u{2007}', '\u{202f}'], " ");
    }
    sheet
}
