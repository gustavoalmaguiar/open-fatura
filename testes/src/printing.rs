// SPDX-License-Identifier: AGPL-3.0-or-later
//! A PDF written by hand, with nothing but text: every word that the server sent, in the same order. How a
//! real invoice looks isn't here.

use open_fatura_servidor_protocol::letters::{can_print, on_paper};
use open_fatura_servidor_protocol::printing::{NO_ROOM, Sheet};
use std::fmt::Write;

/// The first line of every page.
pub const WARNING: &str = "Impressor de testes: este documento não tem valor";
/// Next to the total, because the first line of a page is easy to cut.
const WITHOUT_VALUE: &str = "(sem valor)";

/// How many letters fit in a line. Courier has them all with the same width.
const WIDTH: usize = 95;
/// How many lines fit in a page, without the first and the last ones.
const LINES: usize = 60;

/// The PDF of a document, or why it can't be printed.
pub fn print(sheet: &Sheet) -> Result<Vec<u8>, String> {
    sheet
        .check()
        .map_err(|field| format!("the field {field} isn't valid"))?;
    let pages = pages(sheet)?;
    let count = pages.len();
    let numbered = pages.iter().zip(1..).map(|(lines, number)| {
        let mut page = String::new();
        // Behind the text.
        let watermark = encode(&shown(&sheet.watermark));
        let _ = writeln!(
            page,
            "0.88 g BT /B 84 Tf 0.7 0.7 -0.7 0.7 140 240 Tm <{watermark}> Tj ET"
        );
        let warning = encode(WARNING);
        let _ = writeln!(page, "0 g BT /B 16 Tf 40 800 Td <{warning}> Tj ET");
        let _ = writeln!(page, "BT /F 9 Tf 12 TL 40 776 Td");
        let place = format!("{}  Página {number} de {count}", shown(&sheet.atcud));
        for line in lines.iter().chain(&[String::new(), place]) {
            let _ = writeln!(page, "<{}> Tj T*", encode(line));
        }
        page + "ET"
    });
    Ok(file(&numbered.collect::<Vec<_>>()))
}

/// The pages as they are filled.
struct Pages<'a> {
    full: Vec<Vec<String>>,
    page: Vec<String>,
    /// What every page starts with.
    top: Vec<String>,
    /// The sum of the rows until now.
    carried: &'a str,
}

impl Pages<'_> {
    fn has_room(&self, lines: usize) -> bool {
        // Two more for what goes to the next page.
        self.page.len() + lines + 2 <= LINES
    }

    fn turn(&mut self) {
        let carried = shown(self.carried);
        self.page.push(format!("A transportar {carried}"));
        let received = [format!("Transportado {carried}"), String::new()];
        let next = [&self.top[..], &received].concat();
        self.full.push(std::mem::replace(&mut self.page, next));
    }

    fn add(&mut self, lines: Vec<String>) {
        if !self.has_room(lines.len()) {
            self.turn();
        }
        self.page.extend(lines);
    }
}

/// The lines of each page. A row is never divided. If there is more than one page, the last one only has the
/// totals.
fn pages(sheet: &Sheet) -> Result<Vec<Vec<String>>, String> {
    let named = |(name, value): &(String, String)| format!("{name} {value}");
    let mut top = sheet.issuer.clone();
    top.extend(sheet.notices.iter().cloned());
    top.push(format!("{} {}", sheet.title, sheet.number));
    top.push(String::new());
    let top = lines(&top);

    let mut start = vec![format!("Data {}", sheet.date)];
    start.extend(sheet.details.iter().map(named));
    start.extend([String::new(), "Cliente".into()]);
    start.extend(sheet.customer.iter().cloned());
    start.extend([String::new(), sheet.columns.join(" "), String::new()]);

    let mut end: Vec<_> = sheet.taxes.iter().map(|it| it.join(" ")).collect();
    end.extend(sheet.totals.iter().map(named));
    if let Some(total) = end.last_mut() {
        *total = format!("{total} {WITHOUT_VALUE}");
    }
    for (place, text) in sheet.after_total.iter().map(named).enumerate() {
        end.push(text);
        for list in sheet.lists.iter().filter(|it| it.under == place) {
            let items: Vec<_> = list.items.iter().map(named).collect();
            end.push(format!("{} {}", list.name, items.join(" ")));
        }
    }
    end.push(format!("Assinatura {}", sheet.signature));
    end.push(format!("QR: {}", sheet.qr));
    let end = lines(&end);
    // Two more for what comes from the page before, and two for the next one, as in `has_room`.
    if !sheet.lists.is_empty() && top.len() + 4 + end.len() > LINES {
        return Err(NO_ROOM.into());
    }

    let mut pages = Pages {
        full: Vec::new(),
        page: [top.clone(), lines(&start)].concat(),
        top,
        carried: &sheet.nothing_carried,
    };
    for row in &sheet.rows {
        pages.add(lines(&[row.cells.join(" "), String::new()]));
        pages.carried = &row.carried;
    }
    // Always before the total, so that it's on the last page however many there are.
    for text in sheet
        .payments
        .iter()
        .map(named)
        .chain(sheet.reasons.iter().cloned())
    {
        pages.add(lines(&[text]));
    }
    if !pages.full.is_empty() || !pages.has_room(end.len()) {
        pages.turn();
    }
    for line in end {
        pages.add(vec![line]);
    }
    pages.full.push(pages.page);
    Ok(pages.full)
}

/// Divides each text into lines that fit, at a space if there is one.
fn lines(texts: &[String]) -> Vec<String> {
    let mut lines = Vec::new();
    for text in texts {
        let text: Vec<char> = shown(text).chars().collect();
        let mut rest = &text[..];
        while rest.len() > WIDTH {
            let space = rest[..WIDTH].iter().rposition(|it| *it == ' ');
            let (line, after) = rest.split_at(space.map_or(WIDTH, |it| it + 1));
            lines.push(line.iter().collect());
            rest = after;
        }
        lines.push(rest.iter().collect());
    }
    lines
}

/// The letters that Courier doesn't have go as their number, so that nothing goes missing.
fn shown(text: &str) -> String {
    let mut shown = String::new();
    for character in on_paper(text, can_print).chars() {
        if byte(character).is_some() {
            shown.push(character);
        } else {
            let _ = write!(shown, "[U+{:04X}]", u32::from(character));
        }
    }
    shown
}

/// The letters that WinAnsi has in the place of control characters. The others are the same as in Unicode.
/// ISO 32000-2, annex D.
const WIN_ANSI: [(char, u8); 27] = [
    ('€', 0x80),
    ('‚', 0x82),
    ('ƒ', 0x83),
    ('„', 0x84),
    ('…', 0x85),
    ('†', 0x86),
    ('‡', 0x87),
    ('ˆ', 0x88),
    ('‰', 0x89),
    ('Š', 0x8a),
    ('‹', 0x8b),
    ('Œ', 0x8c),
    ('Ž', 0x8e),
    ('‘', 0x91),
    ('’', 0x92),
    ('“', 0x93),
    ('”', 0x94),
    ('•', 0x95),
    ('–', 0x96),
    ('—', 0x97),
    ('˜', 0x98),
    ('™', 0x99),
    ('š', 0x9a),
    ('›', 0x9b),
    ('œ', 0x9c),
    ('ž', 0x9e),
    ('Ÿ', 0x9f),
];

fn byte(character: char) -> Option<u8> {
    match character {
        ' '..='~' | '\u{a0}'..='\u{ff}' => u8::try_from(u32::from(character)).ok(),
        _ => WIN_ANSI
            .iter()
            .find_map(|(it, byte)| (*it == character).then_some(*byte)),
    }
}

/// In hexadecimal, so that no text can be taken for a part of the file.
fn encode(text: &str) -> String {
    let mut hex = String::new();
    for byte in text.chars().filter_map(byte) {
        let _ = write!(hex, "{byte:02x}");
    }
    hex
}

/// Puts the pages in a PDF, with the fonts that every reader has.
fn file(pages: &[String]) -> Vec<u8> {
    let places: Vec<_> = (0..pages.len())
        .map(|it| format!("{} 0 R", 5 + 2 * it))
        .collect();
    let font = |name| {
        format!("<< /Type /Font /Subtype /Type1 /BaseFont /{name} /Encoding /WinAnsiEncoding >>")
    };
    let mut objects = vec![
        "<< /Type /Catalog /Pages 2 0 R /Lang (pt-PT) >>".into(),
        format!(
            "<< /Type /Pages /Kids [{}] /Count {} >>",
            places.join(" "),
            pages.len()
        ),
        font("Courier"),
        font("Courier-Bold"),
    ];
    for page in pages {
        let content = objects.len() + 2;
        objects.push(format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Contents {content} 0 R \
             /Resources << /Font << /F 3 0 R /B 4 0 R >> >> >>"
        ));
        objects.push(format!(
            "<< /Length {} >>\nstream\n{page}\nendstream",
            page.len()
        ));
    }
    let mut file = String::from("%PDF-1.7\n");
    let mut index = String::new();
    for (object, number) in objects.iter().zip(1..) {
        let _ = writeln!(index, "{:010} 00000 n ", file.len());
        let _ = writeln!(file, "{number} 0 obj\n{object}\nendobj");
    }
    let (start, size) = (file.len(), objects.len() + 1);
    let _ = write!(
        file,
        "xref\n0 {size}\n0000000000 65535 f \n{index}trailer\n<< /Size {size} /Root 1 0 R >>\n\
         startxref\n{start}\n%%EOF\n"
    );
    file.into_bytes()
}
