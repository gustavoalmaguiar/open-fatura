// SPDX-License-Identifier: AGPL-3.0-or-later
//! Turns the content of a document into a PDF.
//!
//! It knows nothing about tax. Whoever calls it decides every word, and it decides where they go.
//! It runs as a program of its own, so that a failure here never stops the one that issues
//! documents.
mod qr;
mod world;

use qr::QrDrawing;
use serde::{Deserialize, Serialize};
use std::fmt;

/// Everything that a document shows. It's all text that is printed as it is, and never code. Only what
/// nobody sees is left out, such as a tab or the end of a line written in another way.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sheet {
    /// The type, such as `Fatura`. It goes on every page with the number.
    pub title: String,
    pub number: String,
    /// `YYYY-MM-DD`. It's also the date of the file, so that the same document always gives the
    /// same bytes.
    pub date: String,
    pub issuer: Vec<String>,
    /// What every page says next to the number, such as that it's for training.
    pub notices: Vec<String>,
    /// Large letters behind the text.
    pub watermark: String,
    pub customer: Vec<String>,
    /// Other facts about the document, such as the invoice it corrects.
    pub details: Vec<(String, String)>,
    /// The first one is the description, and has the space that the others leave.
    pub columns: Vec<String>,
    pub rows: Vec<Row>,
    /// What the first pages carry over, if there is more than one.
    pub nothing_carried: String,
    /// The titles, and then a line for each rate.
    pub taxes: Vec<Vec<String>>,
    pub reasons: Vec<String>,
    /// The last one is the largest.
    pub totals: Vec<(String, String)>,
    /// The four characters of the signature.
    pub signature: String,
    pub atcud: String,
    /// The text inside the QR code.
    pub qr: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Row {
    pub cells: Vec<String>,
    /// The sum up to this line, in case the page ends here.
    pub carried: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PrintError {
    /// The font doesn't have these characters, and the document would show empty boxes.
    MissingCharacters(String),
    InvalidSheet(&'static str),
    Failed(String),
}

impl fmt::Display for PrintError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingCharacters(characters) => {
                write!(f, "the font doesn't have these characters: {characters}")
            }
            Self::InvalidSheet(field) => write!(f, "the field {field} isn't valid"),
            Self::Failed(why) => write!(f, "the PDF could not be made: {why}"),
        }
    }
}

impl std::error::Error for PrintError {}

/// Whether a document can have this character. The server has the same list, to ask before it issues
/// something that could never be printed.
pub fn can_print(character: char) -> bool {
    world::can_print(character)
}

/// Whether nobody would see this character in a document.
pub fn is_invisible(character: char) -> bool {
    world::is_invisible(character)
}

/// The PDF of a document. It's a PDF/A-2a, which has no code, brings its fonts and can be read out
/// loud. The law doesn't ask for that standard.
pub fn print(sheet: &Sheet) -> Result<Vec<u8>, PrintError> {
    let [year, month, day] = date(&sheet.date).ok_or(PrintError::InvalidSheet("date"))?;
    let columns = sheet.columns.len();
    let is_whole = sheet.rows.iter().all(|it| it.cells.len() == columns);
    if columns < 2 || sheet.rows.is_empty() || !is_whole {
        return Err(PrintError::InvalidSheet("rows"));
    }
    let columns = sheet.taxes.first().map_or(0, Vec::len);
    if !sheet.taxes.iter().all(|it| it.len() == columns) {
        return Err(PrintError::InvalidSheet("taxes"));
    }
    for (is_empty, field) in [
        (sheet.issuer.is_empty(), "issuer"),
        (sheet.customer.is_empty(), "customer"),
        (sheet.totals.is_empty(), "totals"),
    ] {
        if is_empty {
            return Err(PrintError::InvalidSheet(field));
        }
    }
    let qr = QrDrawing::new(&sheet.qr).ok_or(PrintError::InvalidSheet("qr"))?;

    let failed = |why: String| PrintError::Failed(why);
    let sheet = &with_places_to_break(sheet);
    let mut content = serde_json::to_value(sheet).map_err(|it| failed(it.to_string()))?;
    world::clean(&mut content);
    let missing = world::missing(&content);
    if !missing.is_empty() {
        return Err(PrintError::MissingCharacters(missing));
    }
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

/// The year, the month and the day, if the date exists.
fn date(date: &str) -> Option<[u16; 3]> {
    let bytes = date.as_bytes();
    let is_date = bytes.len() == 10
        && bytes.iter().enumerate().all(|(place, byte)| match place {
            4 | 7 => *byte == b'-',
            _ => byte.is_ascii_digit(),
        });
    if !is_date {
        return None;
    }
    let numbers = [&date[..4], &date[5..7], &date[8..]].map(|it| it.parse().unwrap_or(0));
    let [year, month, day] = numbers.map(|it: u16| it);
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let last = match month {
        2 => 28 + u16::from(leap),
        4 | 6 | 9 | 11 => 30,
        1..=12 => 31,
        _ => 0,
    };
    (year > 0 && (1..=last).contains(&day)).then_some(numbers)
}
