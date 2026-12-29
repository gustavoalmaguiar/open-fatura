// SPDX-License-Identifier: AGPL-3.0-or-later
//! The program runs once for each document. It gets a [`Sheet`] in JSON on its input and writes the PDF
//! on its output.
//!
//! The server decides every word, and the program decides where they go. It runs without variables and in
//! the folder `/`, because it needs nothing from the server, which has passwords.

use serde::{Deserialize, Serialize};
use std::fmt::Display;
use std::io::{self, Read, Write};
use std::process::ExitCode;
use std::time::Duration;

/// No document gets near this. The longest that the server issues has 2000 lines.
pub const LARGEST_SHEET: u64 = 64 * 1024 * 1024;
/// The server reads no more than this.
pub const LARGEST_PDF: u64 = 64 * 1024 * 1024;
/// In bytes. The server reads no more than this.
pub const LONGEST_REASON: u64 = 2000;
/// How the program ends when it can't print a document, and would say the same again. The reason goes to
/// the other output. With any other number, or a signal, the server takes it that the program failed.
pub const REFUSED: u8 = 1;
/// The reason, word by word, when only the lists are the problem: with them, the total can't be on the last page.
pub const NO_ROOM: &str = "no room for the lists";
/// How long the server waits for a turn, and then for the PDF. The longest documents take 3.7 seconds in a
/// fast computer.
pub const PATIENCE: Duration = Duration::from_secs(20);
/// How many the server runs at once. The others wait.
pub const PROGRAMS: usize = 4;
/// In bytes: what fits in the largest QR code with the error correction that the AT asks for, M.
pub const LONGEST_QR: usize = 2331;

/// Everything that a document shows. It's all text that is printed as it is, and never code. Only what
/// nobody sees is left out, as [`on_paper`](crate::letters::on_paper) does.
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
    /// What goes after the total and isn't a part of it: the tax that the customer withheld, which the law wants
    /// there (Despacho n.º 8632/2014, 2.2.7), and in a receipt also how much came in.
    pub after_total: Vec<(String, String)>,
    /// In a receipt, how it came in. There can be more than fit in a page, and then they go before the total,
    /// which has to be on the last one (2.2.11).
    pub payments: Vec<(String, String)>,
    /// Long lists that go under what is after the total. Only the program knows how much a page takes, so it refuses the
    /// sheet with [`NO_ROOM`] if with them the total can't be on the last page (2.2.11). It never leaves out a part. That way the server
    /// always knows what is on the paper, and a second copy has to have the same (2.2.15). A program from before this
    /// also refuses it, as any other field that it doesn't know.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lists: Vec<List>,
    /// The four characters of the signature.
    pub signature: String,
    pub atcud: String,
    /// The text inside the QR code.
    pub qr: String,
}

/// Names and amounts for whoever looks for one of them, so they are easier to read in columns.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct List {
    /// The place in `after_total` of what it goes under, from 0. There can be several under the same one.
    pub under: usize,
    /// What comes before it. It can be empty.
    pub name: String,
    pub items: Vec<(String, String)>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Row {
    pub cells: Vec<String>,
    /// The sum up to this line, in case the page ends here.
    pub carried: String,
}

impl Sheet {
    /// The field that doesn't make a document, if there is one.
    pub fn check(&self) -> Result<(), &'static str> {
        self.day().ok_or("date")?;
        let columns = self.columns.len();
        let is_whole = self.rows.iter().all(|it| it.cells.len() == columns);
        if columns < 2 || self.rows.is_empty() || !is_whole {
            return Err("rows");
        }
        let columns = self.taxes.first().map_or(0, Vec::len);
        if !self.taxes.iter().all(|it| it.len() == columns) {
            return Err("taxes");
        }
        for (is_empty, field) in [
            (self.issuer.is_empty(), "issuer"),
            (self.customer.is_empty(), "customer"),
            (self.totals.is_empty(), "totals"),
        ] {
            if is_empty {
                return Err(field);
            }
        }
        let is_right = |it: &List| it.under < self.after_total.len() && !it.items.is_empty();
        if !self.lists.iter().all(is_right) {
            return Err("lists");
        }
        if self.qr.is_empty() || self.qr.len() > LONGEST_QR {
            return Err("qr");
        }
        Ok(())
    }

    /// The year, the month and the day, if the date exists.
    pub fn day(&self) -> Option<[u16; 3]> {
        let date = &self.date;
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
}

/// Whether it's a PDF from the start to the end, and not half of one.
pub fn is_whole(pdf: &[u8]) -> bool {
    pdf.starts_with(b"%PDF-") && pdf.trim_ascii_end().ends_with(b"%%EOF")
}

/// Whether the program would print the same sheet without its lists: it has no room for them, or it's from before there
/// were any. The words of the second one are how `serde` starts to say it, and nothing of the document comes before.
pub fn only_refuses_lists(why: &str) -> bool {
    why == NO_ROOM || why.starts_with("unknown field `lists`")
}

/// All that the program does, besides making the PDF.
pub fn run<E: Display>(print: impl FnOnce(&Sheet) -> Result<Vec<u8>, E>) -> ExitCode {
    // All of it or nothing, so that half a file never looks like a document.
    match read().and_then(|sheet| print(&sheet).map_err(|error| error.to_string())) {
        Ok(pdf) => match io::stdout().write_all(&pdf) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => refuse(&error),
        },
        Err(why) => refuse(&why),
    }
}

fn read() -> Result<Sheet, String> {
    let mut sheet = Vec::new();
    let mut input = io::stdin().take(LARGEST_SHEET);
    input
        .read_to_end(&mut sheet)
        .map_err(|error| error.to_string())?;
    serde_json::from_slice(&sheet).map_err(|error| error.to_string())
}

fn refuse(why: &dyn Display) -> ExitCode {
    let _ = writeln!(io::stderr(), "{why}");
    REFUSED.into()
}
