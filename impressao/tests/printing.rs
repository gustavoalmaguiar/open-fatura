// SPDX-License-Identifier: AGPL-3.0-or-later
#![allow(clippy::unwrap_used, clippy::float_arithmetic)]
use hayro::hayro_interpret::InterpreterSettings;
use hayro::hayro_syntax::Pdf;
use hayro::{RenderCache, RenderSettings, render};
use open_fatura_impressao::{PrintError, Row, Sheet, can_print, print};
use sha2::{Digest, Sha256};
use std::time::{Duration, Instant};

const QR: &str = "A:599999993*B:999999990*C:PT*D:FT*E:N*F:20261227*G:FT FORM/1*H:FORM0001-1*I1:PT*\
                  I7:100.00*I8:23.00*N:23.00*O:123.00*Q:AbCd*R:0";
/// Pixels for each point when a page is drawn. It gives 288 per inch, close to what a printer does.
const SCALE: f32 = 4.0;

fn text(it: &str) -> String {
    it.to_string()
}

fn sheet(descriptions: &[&str]) -> Sheet {
    let rows = descriptions
        .iter()
        .zip(1..)
        .map(|(description, number)| Row {
            cells: vec![
                text(description),
                text("1"),
                text("10,00"),
                text("23%"),
                text("10,00"),
            ],
            carried: format!("{number}0,00 €"),
        });
    let titles = |it: &[&str]| it.iter().map(|it| text(it)).collect::<Vec<_>>();
    Sheet {
        title: text("Fatura"),
        number: text("FT FORM/1"),
        date: text("2026-12-27"),
        issuer: titles(&[
            "Produtor de Exemplo",
            "Rua A, 1",
            "1000-001 Lisboa",
            "NIF 599999993",
        ]),
        notices: titles(&["Documento emitido para fins de Formação"]),
        watermark: text("FORMAÇÃO"),
        customer: titles(&["Consumidor final"]),
        details: vec![],
        columns: titles(&["Descrição", "Qtd.", "Preço", "IVA", "Valor"]),
        rows: rows.collect(),
        nothing_carried: text("0,00 €"),
        taxes: vec![
            titles(&["Taxa", "Base", "IVA"]),
            titles(&["23%", "100,00", "23,00"]),
        ],
        reasons: titles(&["(1) Isento artigo 9.º do CIVA"]),
        totals: vec![
            (text("Total sem IVA"), text("100,00 €")),
            (text("Total"), text("123,00 €")),
        ],
        signature: text("AbCd"),
        atcud: text("ATCUD:FORM0001-1"),
        qr: text(QR),
    }
}

/// A note that corrects only the VAT, with these quantities and amounts.
fn wide(descriptions: &[&str], amounts: [&str; 7]) -> Sheet {
    let mut sheet = sheet(descriptions);
    let titles = [
        "Descrição",
        "Qtd.",
        "Base",
        "Taxa anterior",
        "IVA anterior",
        "Taxa corrigida",
        "IVA corrigido",
        "Diferença",
    ];
    sheet.columns = titles.map(text).to_vec();
    for row in &mut sheet.rows {
        row.cells.truncate(1);
        row.cells.extend(amounts.map(text));
    }
    sheet
}

const AMOUNTS: [&str; 7] = [
    "1\u{a0}000 Unidades",
    "100\u{a0}000,00\u{a0}€",
    "22% Madeira",
    "22\u{a0}000,00\u{a0}€",
    "12% Madeira",
    "12\u{a0}000,00\u{a0}€",
    "10\u{a0}000,00\u{a0}€",
];

/// The text of each page, with single spaces.
fn pages(pdf: &[u8]) -> Vec<String> {
    let pages = pdf_extract::extract_text_from_mem_by_pages(pdf).unwrap();
    let one_space = |it: String| it.split_whitespace().collect::<Vec<_>>().join(" ");
    pages.into_iter().map(one_space).collect()
}

/// A page as it's printed, in black and white. The watermark is lighter, and doesn't show.
struct Drawn {
    width: usize,
    height: usize,
    ink: Vec<bool>,
}

fn millimetres(pixels: usize) -> f32 {
    f32::from(u16::try_from(pixels).unwrap()) / SCALE / 72.0 * 25.4
}

impl Drawn {
    fn new(pdf: &[u8], page: usize) -> Self {
        let pdf = Pdf::new(pdf.to_vec()).unwrap();
        let settings = RenderSettings {
            x_scale: SCALE,
            y_scale: SCALE,
            ..Default::default()
        };
        let (cache, how) = (RenderCache::new(), InterpreterSettings::default());
        let image = render(&pdf.pages()[page], &cache, &how, &settings);
        let (pixels, _) = image.data_as_u8_slice().as_chunks::<4>();
        Self {
            width: image.width().into(),
            height: image.height().into(),
            ink: pixels.iter().map(|it| it[3] > 128 && it[0] < 100).collect(),
        }
    }

    /// How many millimetres from the left the ink goes, on the whole page.
    fn right_edge(&self) -> f32 {
        let inked = self.ink.iter().enumerate().filter(|(_, ink)| **ink);
        millimetres(inked.map(|(place, _)| place % self.width).max().unwrap())
    }

    /// For each line of text in a strip of the page, how many pieces it has with more than 2.2 mm
    /// between them. A space between two words is smaller.
    fn pieces(&self, top: f32, bottom: f32) -> Vec<usize> {
        let mut lines: Vec<Vec<bool>> = Vec::new();
        let mut is_new = true;
        for y in (0..self.height).filter(|y| (top..bottom).contains(&millimetres(*y))) {
            let row = &self.ink[y * self.width..][..self.width];
            if !row.contains(&true) {
                is_new = true;
                continue;
            }
            if is_new {
                lines.push(vec![false; self.width]);
                is_new = false;
            }
            let line = lines.last_mut().unwrap().iter_mut();
            line.zip(row).for_each(|(all, ink)| *all |= ink);
        }
        let pieces = |line: Vec<bool>| {
            let inked: Vec<_> = (0..self.width).filter(|x| line[*x]).collect();
            let gaps = inked.windows(2).map(|it| millimetres(it[1] - it[0]));
            gaps.filter(|gap| *gap > 2.2).count() + 1
        };
        lines.into_iter().map(pieces).collect()
    }

    /// The height of each line of text in a strip of the page.
    fn heights(&self, top: f32, bottom: f32) -> Vec<f32> {
        let rows = (0..self.height).filter(|y| (top..bottom).contains(&millimetres(*y)));
        let rows: Vec<_> = rows
            .map(|y| self.ink[y * self.width..][..self.width].contains(&true))
            .collect();
        let lines = rows.chunk_by(|one, other| one == other).filter(|it| it[0]);
        lines.map(|it| millimetres(it.len())).collect()
    }

    /// The widest white space between two inked columns, in a strip of the page from one height to
    /// another. All in millimetres.
    fn widest_gap(&self, top: f32, bottom: f32) -> f32 {
        let rows = (0..self.height).filter(|row| (top..bottom).contains(&millimetres(*row)));
        let rows: Vec<_> = rows.collect();
        let is_inked = |x: &usize| rows.iter().any(|y| self.ink[y * self.width + x]);
        let inked: Vec<_> = (0..self.width).filter(is_inked).collect();
        let gaps = inked.windows(2).map(|it| millimetres(it[1] - it[0]));
        gaps.fold(0.0, f32::max)
    }

    /// The text of the QR code and where it is: left, top, right and bottom, in millimetres.
    fn qr_code(&self) -> Option<(String, [f32; 4])> {
        let light = |x, y| if self.ink[y * self.width + x] { 0 } else { 255 };
        let mut image = rqrr::PreparedImage::prepare_from_greyscale(self.width, self.height, light);
        let grids = image.detect_grids();
        let grid = grids.first()?;
        let (_, content) = grid.decode().unwrap();
        let sides = [
            grid.bounds.iter().map(|it| it.x).min()?,
            grid.bounds.iter().map(|it| it.y).min()?,
            grid.bounds.iter().map(|it| it.x).max()?,
            grid.bounds.iter().map(|it| it.y).max()?,
        ];
        let sides = sides.map(|it| millimetres(it.try_into().unwrap()));
        Some((content, sides))
    }
}

#[test]
fn prints_everything_on_one_page() {
    let sheet = sheet(&["Consultoria"]);
    let pages = pages(&print(&sheet).unwrap());
    let [page] = &pages[..] else {
        panic!("{} pages", pages.len());
    };
    for expected in [
        "Fatura FT FORM/1",
        "2026-12-27",
        "Produtor de Exemplo",
        "NIF 599999993",
        "Documento emitido para fins de Formação",
        "FORMAÇÃO",
        "Consumidor final",
        "Consultoria 1 10,00 23% 10,00",
        "(1) Isento artigo 9.º do CIVA",
        "123,00 €",
        "AbCd",
        "ATCUD:FORM0001-1",
        "Página 1 de 1",
    ] {
        assert!(page.contains(expected), "{expected}: {page}");
    }
    // Nothing is carried in a single page.
    assert!(!page.contains("ransport"), "{page}");
}

/// Despacho n.º 8632/2014, 2.2.11, and Portaria n.º 195/2020, article 4(3).
#[test]
fn every_page_says_what_the_law_asks() {
    let sheet = sheet(&["Consultoria"; 120]);
    let pages = pages(&print(&sheet).unwrap());
    let count = pages.len();
    assert!(count > 2);
    let mut carried = 0;
    for (number, page) in (1..).zip(&pages) {
        for expected in [
            text("Fatura FT FORM/1"),
            text("Documento emitido para fins de Formação"),
            text("FORMAÇÃO"),
            text("ATCUD:FORM0001-1"),
            format!("Página {number} de {count}"),
        ] {
            assert!(page.contains(&expected), "{number}, {expected}: {page}");
        }
        // The last one may have only the totals.
        let has_lines = page.contains("Consultoria");
        assert!(has_lines || number == count, "{page}");
        let has_titles = page.contains("Descrição Qtd. Preço IVA Valor");
        assert_eq!(has_titles, has_lines, "{page}");
        let start = format!("Transportado {carried}0,00 €");
        assert_eq!(page.contains(&start), number > 1, "{start}: {page}");
        carried += page.matches("Consultoria").count();
        let end = format!("A transportar {carried}0,00 €");
        assert_eq!(page.contains(&end), number < count, "{end}: {page}");
        // The totals are only on the last one.
        for total in ["123,00 €", "Total sem IVA", "Taxa Base IVA"] {
            assert_eq!(page.contains(total), number == count, "{total}: {page}");
        }
    }
    assert_eq!(carried, 120);
}

/// Despacho n.º 8632/2014, 2.2.12: a printer may cut the first and the last line.
#[test]
fn nothing_the_law_asks_for_is_on_the_first_or_last_line() {
    let descriptions = ["Consultoria"; 60];
    for lines in [1, 60] {
        let pages = pages(&print(&sheet(&descriptions[..lines])).unwrap());
        for page in &pages {
            let place = |text: &str| page.find(text).unwrap();
            assert!(
                place("fins de Formação") < place("Fatura FT FORM/1"),
                "{page}"
            );
        }
        let last = pages.last().unwrap();
        assert!(
            last.find("AbCd").unwrap() < last.rfind("Página").unwrap(),
            "{last}"
        );
        let below = last.split("AbCd").nth(1).unwrap();
        assert!(below.contains("Página"), "{below}");
    }
}

/// Every number of lines, so that the totals fall in every place of a page.
#[test]
fn no_line_is_lost_wherever_the_page_ends() {
    for count in 1..=60 {
        let descriptions: Vec<_> = (0..count).map(|it| format!("Artigo-{it}.")).collect();
        let descriptions: Vec<_> = descriptions.iter().map(String::as_str).collect();
        let pages = pages(&print(&sheet(&descriptions)).unwrap());
        let all = pages.join(" ");
        for description in descriptions {
            assert_eq!(
                all.matches(description).count(),
                1,
                "{count}: {description}"
            );
        }
        let last = pages.last().unwrap();
        assert!(
            last.contains("Total sem IVA") && last.contains("ATCUD"),
            "{count}"
        );
        assert_eq!(all.matches("Total sem IVA").count(), 1, "{count}");
    }
}

/// The same with the description over the amounts. A page never ends between them.
#[test]
fn a_description_stays_with_its_amounts() {
    for count in 20..=50 {
        let sheet = wide(&vec!["Consultoria"; count], AMOUNTS);
        let pages = pages(&print(&sheet).unwrap());
        for page in &pages {
            let lines = page.matches("Consultoria").count();
            assert_eq!(
                page.matches("1 000 Unidades").count(),
                lines,
                "{count}: {page}"
            );
        }
        assert_eq!(pages.join(" ").matches("Consultoria").count(), count);
    }
}

/// Digits are wider in a table, and the room for the description is measured before.
#[test]
fn a_description_full_of_digits_does_not_cover_the_quantity() {
    let height = |description: &str| {
        let drawn = Drawn::new(&print(&wide(&[description], AMOUNTS)).unwrap(), 0);
        // After the titles, their line and the description. If something covers them, they aren't
        // seven pieces any more.
        let pieces = drawn.pieces(62.0, 100.0);
        let place = pieces.iter().rposition(|it| *it == 7).unwrap();
        assert!(place >= 3, "{description}: {pieces:?}");
        drawn.heights(62.0, 100.0)[place]
    };
    let normal = height("Livros");
    for count in (60..=130).step_by(5) {
        let description = "111-11 1".repeat(20);
        let found = height(&description[..count]);
        assert!((found - normal).abs() < 0.2, "{count}: {found} {normal}");
    }
}

/// In the normal layout too. With three lines or less, Typst never cuts it.
#[test]
fn a_long_description_is_never_cut_by_the_end_of_a_page() {
    let long = "Consultoria e instalação de equipamento, com deslocação e formação. ".repeat(3);
    let long = format!("INÍCIO {} FIM", long.trim());
    let mut cut = 0;
    // The page ends in another place of the description each time.
    for short in 0..=11 {
        let mut descriptions = vec!["Consultoria"; short];
        descriptions.resize(short + 12, &long);
        let mut sheet = sheet(&descriptions);
        sheet.columns.insert(3, text("Desc."));
        for row in &mut sheet.rows {
            row.cells[1] = text("100 Unidades");
            row.cells[2] = text("1\u{a0}234\u{a0}567,50\u{a0}€");
            row.cells.insert(3, text("12,5%"));
            row.cells[5] = text("123\u{a0}456\u{a0}789,00\u{a0}€");
        }
        let pages = pages(&print(&sheet).unwrap());
        assert!(pages.len() > 1);
        for page in &pages {
            cut += usize::from(page.matches("INÍCIO").count() != page.matches("FIM").count());
        }
    }
    assert_eq!(cut, 0, "pages that end in the middle of a description");
}

#[test]
fn large_amounts_do_not_touch() {
    for amounts in [
        AMOUNTS,
        [
            "1\u{a0}250,5 metros quadrados",
            "162\u{a0}525,00\u{a0}€",
            "22% Madeira",
            "35\u{a0}755,50\u{a0}€",
            "0% Madeira (1)",
            "0,00\u{a0}€",
            "35\u{a0}755,50\u{a0}€",
        ],
        [
            "1\u{a0}234\u{a0}567,123456 metros\u{202f}quadrados",
            "99\u{a0}999\u{a0}999,99\u{a0}€",
            "22% Madeira (1)",
            "21\u{a0}999\u{a0}999,99\u{a0}€",
            "12% Madeira (2)",
            "11\u{a0}999\u{a0}999,99\u{a0}€",
            "9\u{a0}999\u{a0}999,99\u{a0}€",
        ],
        [
            "12\u{a0}345,678 quilogramas-líquido",
            "99\u{a0}999\u{a0}999,99\u{a0}€",
            "22% Madeira (1)",
            "21\u{a0}999\u{a0}999,99\u{a0}€",
            "12% Madeira (2)",
            "11\u{a0}999\u{a0}999,99\u{a0}€",
            "9\u{a0}999\u{a0}999,99\u{a0}€",
        ],
    ] {
        let drawn = Drawn::new(&print(&wide(&["Livros"], amounts)).unwrap(), 0);
        let edge = drawn.right_edge();
        assert!((189.0..190.5).contains(&edge), "{edge}");
        // The titles, their line, the description, maybe the start of a long unit, and the amounts.
        let pieces = drawn.pieces(62.0, 100.0);
        let amounts_at = pieces.iter().rposition(|it| *it == 7).unwrap();
        assert!((3..=5).contains(&amounts_at), "{amounts:?}: {pieces:?}");
        let above = &pieces[..amounts_at];
        assert_eq!(above[0], 7, "{amounts:?}: {pieces:?}");
        assert!(
            above[1..].iter().all(|it| *it == 1),
            "{amounts:?}: {pieces:?}"
        );
    }
}

/// Technical specifications of the QR code, section 2, and frequently asked question 4125.
#[test]
fn the_qr_code_can_be_read_and_has_the_right_size() {
    let long = format!(
        "{QR}*S:{}",
        "TB;PT50000000000000000000000;1230.00;".repeat(5)
    );
    // The long one has 69 modules, and each one needs half a millimetre to be read by a phone.
    for (content, lines, side) in [(QR, 1, 30.0), (QR, 120, 30.0), (&long, 1, 34.5)] {
        let sheet = Sheet {
            qr: text(content),
            ..sheet(&vec!["Consultoria"; lines])
        };
        let pdf = print(&sheet).unwrap();
        let last = pages(&pdf).len() - 1;
        for page in 0..last {
            assert_eq!(Drawn::new(&pdf, page).qr_code(), None);
        }
        let found = Drawn::new(&pdf, last).qr_code();
        let (read, [left, top, right, bottom]) = found.expect(content);
        assert_eq!(read, content);
        // The drawing is measured in pixels, with an error of up to 0.2 mm.
        let smallest = f32::min(right - left, bottom - top);
        assert!(smallest > side - 0.2, "{smallest}");
        assert!(left > 9.0 && right < 201.0 && top > 9.0 && bottom < 288.0);
    }
}

/// It comes from customers, and from files of other programs.
#[test]
fn hostile_text_is_only_text() {
    for hostile in [
        "#read(\"/etc/passwd\")",
        "*Olá* _mundo_ $x^2$ #panic(\"fim\")",
        "= Título - lista <etiqueta> @ref",
        "]#[ \" \\u{41} // nada /* nada */ ` ~ --- ...",
        "https://exemplo.pt/?a=1&b=<script>",
        "<!-- --> ' \" &amp; %PDF-1.7 endstream",
    ] {
        let mut sheet = sheet(&[hostile]);
        sheet.customer = vec![text(hostile)];
        sheet.issuer = vec![text(hostile)];
        sheet.details = vec![(text("Motivo"), text(hostile))];
        sheet.reasons = vec![text(hostile)];
        let pdf = print(&sheet).unwrap();
        let page = pages(&pdf).join(" ");
        assert_eq!(page.matches(hostile).count(), 5, "{hostile}: {page}");
        // Decreto-Lei n.º 28/2019, article 29: nothing that can run.
        for code in ["/JavaScript", "/JS", "/Launch", "/EmbeddedFile", "/URI"] {
            let found = pdf.windows(code.len()).any(|it| it == code.as_bytes());
            assert!(!found, "{code}");
        }
    }
}

#[test]
fn long_text_stays_on_the_page() {
    let (words, word) = ("palavras compridas ".repeat(10), "x".repeat(200));
    // Copied from a web page.
    let stuck = words.trim().replace(' ', "\u{a0}");
    for long in [words.trim(), &stuck, &word] {
        let mut sheet = sheet(&[long, "Consultoria"]);
        sheet.customer = vec![text(long)];
        sheet.issuer = vec![text(long), text("Rua A, 1")];
        sheet.details = vec![(text("Motivo"), text(long))];
        let pdf = print(&sheet).unwrap();
        // The page has 210 mm, and a margin of 20.
        let edge = Drawn::new(&pdf, 0).right_edge();
        assert!((189.0..190.5).contains(&edge), "{edge}");
        let page = pages(&pdf).join(" ");
        let squeeze = |it: &str| it.replace(char::is_whitespace, "");
        let found = squeeze(&page).matches(&squeeze(long)).count();
        assert_eq!(found, 4, "{page}");
        // Only a word that is too long is cut, and never the ones of a sentence.
        let whole = long.matches("compridas").count();
        assert_eq!(page.matches("compridas").count(), whole * 4, "{page}");
    }
}

/// They come from other programs and from the browser, and SAF-T takes them. An issued document can't
/// be changed, so it could never be printed.
#[test]
fn characters_that_nobody_sees_do_not_stop_it() {
    let mut sheet = sheet(&[
        "Um\tdois\u{a0}três",
        "Con\u{ad}sul\u{200b}ta\u{200d}\u{feff}\u{7}\u{180e}\u{e0101}",
    ]);
    sheet.customer = vec![text("Rua Um\r\n2.º Esq\rPorto\u{2028}Fim\u{3000}\u{1b}Já")];
    // It would show the amounts in another order.
    sheet.reasons = vec![text("(1) \u{202e}Isento\u{2066}")];
    let page = pages(&print(&sheet).unwrap()).join(" ");
    // The words don't stick to each other either.
    assert!(page.contains("Um dois três"), "{page}");
    let page = page.replace(' ', "");
    for expected in [
        "Umdoistrês",
        "Consulta1",
        "RuaUm2.ºEsqPortoFimJá",
        "(1)Isento",
    ] {
        assert!(page.contains(expected), "{expected}: {page}");
    }
}

/// The white around the QR code can't hide the part of a letter that goes under the line, or a `j` would
/// look like an `i` to whoever copies the code.
#[test]
fn the_atcud_is_whole_with_small_letters() {
    let height = |atcud: &str| {
        let mut sheet = sheet(&["Consultoria"]);
        sheet.atcud = text(atcud);
        let drawn = Drawn::new(&print(&sheet).unwrap(), 0);
        let (_, [left, top, ..]) = drawn.qr_code().unwrap();
        let is_inked = |y: &usize| {
            let row = &drawn.ink[y * drawn.width..][..drawn.width];
            let place = |x: usize| (left..left + 30.0).contains(&millimetres(x));
            row.iter().enumerate().any(|(x, ink)| *ink && place(x))
        };
        let above = (0..drawn.height).filter(|y| (top - 8.0..top - 0.5).contains(&millimetres(*y)));
        let inked: Vec<_> = above.filter(is_inked).collect();
        millimetres(inked.last().unwrap() - inked[0])
    };
    let (capitals, small) = (height("ATCUD:HAMNEZ01-1"), height("ATCUD:japqyg01-1"));
    assert!(small > capitals + 0.4, "{small} {capitals}");
}

/// The database takes validation codes of up to 50 characters.
#[test]
fn a_long_atcud_stays_away_from_the_totals() {
    for length in [8, 20, 35, 50] {
        let atcud = format!("ATCUD:{}-1", "W".repeat(length));
        let mut sheet = sheet(&["Consultoria"]);
        sheet.atcud = atcud.clone();
        sheet.reasons = vec![];
        let pdf = print(&sheet).unwrap();
        let drawn = Drawn::new(&pdf, 0);
        let (_, [_, top, ..]) = drawn.qr_code().unwrap();
        // Between the QR code and the totals there is nothing, because there are no reasons.
        for y in (0..drawn.height).filter(|y| (top - 14.0..top).contains(&millimetres(*y))) {
            let row = &drawn.ink[y * drawn.width..][..drawn.width];
            let is_free = |x: usize| (72.0..117.0).contains(&millimetres(x));
            let covered = row.iter().enumerate().any(|(x, ink)| *ink && is_free(x));
            assert!(!covered, "{length}: {}", millimetres(y));
        }
        let page = pages(&pdf)[0].replace([' ', '\n'], "");
        assert!(page.contains(&atcud), "{page}");
    }
}

/// The paper has to say what was signed, and Inter turns some of these into other symbols.
#[test]
fn letters_are_drawn_as_they_were_written() {
    let drawn = |text: &str| Drawn::new(&print(&sheet(&[text])).unwrap(), 0).ink;
    for (written, similar) in [
        ("Voo LIS->OPO", "Voo LIS→OPO"),
        ("Congelados <-18 ºC", "Congelados ←18 ºC"),
        ("Caixa -->", "Caixa ⟶"),
        ("Placa 3x4", "Placa 3×4"),
    ] {
        assert!(drawn(written) != drawn(similar), "{written}");
    }
}

/// The server only asks about this list before it issues a document.
#[test]
fn everything_in_the_list_can_be_printed() {
    let all: Vec<char> = ('\0'..=char::MAX).filter(|it| can_print(*it)).collect();
    let texts: Vec<String> = all.chunks(100).map(|it| it.iter().collect()).collect();
    for texts in texts.chunks(500) {
        let texts: Vec<_> = texts.iter().map(String::as_str).collect();
        assert_eq!(print(&sheet(&texts)).err(), None);
    }
}

/// A description has up to 200 characters, and all of them can be ends of lines.
#[test]
fn many_short_lines_are_one_sentence() {
    let numbers: Vec<_> = (1..=60).map(|it| format!("A{it}")).collect();
    let mut sheet = wide(&[&numbers.join("\r\n")], AMOUNTS);
    sheet.customer = vec![numbers.join("\n")];
    let pages = pages(&print(&sheet).unwrap());
    let [page] = &pages[..] else {
        panic!("{} pages", pages.len());
    };
    let sentence = numbers.join("");
    assert_eq!(
        page.replace(' ', "").matches(&sentence).count(),
        2,
        "{page}"
    );
    assert!(page.contains("1 000 Unidades"), "{page}");
}

/// How far to the right the ink goes, in the part of the page above the lines.
#[test]
fn many_short_facts_do_not_reach_the_customer() {
    let mut sheet = sheet(&["Consultoria"]);
    let facts = [
        ("Corrige a fatura", "FT 2026/12"),
        ("Motivo", "Desconto"),
        ("Data da operação", "2026-12-20"),
    ];
    sheet.customer = vec![text(" ")];
    sheet.details = facts
        .map(|(name, value)| (text(name), text(value)))
        .to_vec();
    let drawn = Drawn::new(&print(&sheet).unwrap(), 0);
    // The customer starts at 118 mm, and only the word `Cliente` is there.
    assert!(drawn.widest_gap(35.0, 75.0) > 8.0);
}

#[test]
fn many_columns_leave_room_for_the_description() {
    let description = "Consultoria e instalação de equipamento";
    let sheet = wide(&[description; 20], AMOUNTS);
    let pdf = print(&sheet).unwrap();
    // In a few millimetres it would take a line for each letter.
    let pages = pages(&pdf);
    assert!(pages.len() <= 2, "{}", pages.len());
    let first = &pages[0];
    assert!(
        first.contains(&format!("{description} 1 000 Unidades")),
        "{first}"
    );
    let edge = Drawn::new(&pdf, 0).right_edge();
    assert!((189.0..190.5).contains(&edge), "{edge}");
}

/// The largest that the server issues. It stops waiting after 8 seconds, and this isn't even compiled
/// for speed.
#[test]
fn the_longest_document_is_printed_in_time() {
    let start = Instant::now();
    let pdf = print(&sheet(&vec!["Consultoria"; 2000])).unwrap();
    assert!(pdf.len() > 500_000);
    let limit = if cfg!(debug_assertions) { 60 } else { 6 };
    assert!(
        start.elapsed() < Duration::from_secs(limit),
        "{:?}",
        start.elapsed()
    );
}

/// What repeats on each page isn't read out loud, so the first heading can't be one of those.
#[test]
fn a_screen_reader_says_who_issued_it_and_that_it_is_for_training() {
    let pdf = print(&sheet(&["Consultoria"])).unwrap();
    let document = pdf_extract::Document::load_mem(&pdf).unwrap();
    let page = document.get_pages()[&1];
    let content = document.get_and_decode_page_content(page).unwrap();
    let (mut open, mut skipped, mut read) = (Vec::new(), 0, 0);
    for operation in content.operations {
        match operation.operator.as_str() {
            "BMC" | "BDC" => open.push(operation.operands[0].as_name().unwrap() == b"Artifact"),
            "EMC" => drop(open.pop()),
            "Tj" | "TJ" => {
                let shown = operation
                    .operands
                    .iter()
                    .flat_map(|it| match it.as_array() {
                        Ok(parts) => parts.clone(),
                        Err(_) => vec![it.clone()],
                    });
                // Two bytes for each letter.
                let letters: usize = shown
                    .filter_map(|it| Some(it.as_str().ok()?.len() / 2))
                    .sum();
                let is_skipped = open.contains(&true);
                *(if is_skipped { &mut skipped } else { &mut read }) += letters;
            }
            _ => {}
        }
    }
    // Only the watermark and `Página 1 de 1`.
    assert!(skipped <= 25, "{skipped}, {read}");
    assert!(read > 250, "{read}");
}

/// Two servers, or two years, have to give the same file.
#[test]
fn the_same_document_gives_the_same_bytes() {
    let sheet = sheet(&["Consultoria"; 40]);
    let first = print(&sheet).unwrap();
    assert!(first == print(&sheet).unwrap());
    let other = Sheet {
        date: text("2026-12-28"),
        ..sheet
    };
    assert!(first != print(&other).unwrap());
}

/// The CI runs this on Linux, and the value comes from a Mac. It changes when the design does.
#[test]
fn every_system_gives_the_same_bytes() {
    let pdf = print(&sheet(&["Consultoria"; 40])).unwrap();
    let hash: String = Sha256::digest(&pdf)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    assert_eq!(
        hash,
        "56623b96e37ee32744d8939b4b6852438fedcb05b51b7fbab73d32f1ff242207"
    );
}

/// The server doesn't issue these any more, but there are documents from before. They have a PDF, and it
/// shows that something is missing.
#[test]
fn shows_an_empty_box_for_what_it_cannot_print() {
    for (name, expected) in [
        (
            "Łódź Ñandú Дмитрий Ελλάς – “aspas” ½ m² €",
            "Łódź Ñandú Дмитрий Ελλάς – “aspas” ½ m² €",
        ),
        ("Loja 😀", "Loja □"),
        ("北京公司", "□□□□"),
        ("Vale 50\u{80} \u{e001}", "Vale 50□ □"),
        ("a北b\u{7}", "a□b"),
    ] {
        let mut sheet = sheet(&["Consultoria"]);
        sheet.customer = vec![text(name)];
        let page = &pages(&print(&sheet).unwrap())[0];
        let page = page.replace(' ', "");
        assert!(
            page.contains(&expected.replace(' ', "")),
            "{expected}: {page}"
        );
    }
}

/// In Portuguese a hyphen at the end of a line is written again in the next one. In a number that would
/// be another number.
#[test]
fn a_hyphen_is_never_written_twice() {
    for number in [
        "NC 2026-LOJA/1",
        "NC LOJA-DO-PORTO-2026-SERIE-LONGA-DE-FORMACAO/12",
    ] {
        for count in 1..=9 {
            let words = format!("{}111-11 guarda-chuva-azul ABC-1 -5 ºC", "x".repeat(count));
            let mut sheet = wide(&[&words.repeat(3)], AMOUNTS);
            sheet.title = text("Nota de crédito");
            sheet.number = text(number);
            sheet.customer = vec![text("Cliente"), words.clone()];
            sheet.details = vec![(text("Corrige a fatura"), number.repeat(2))];
            let page = pages(&print(&sheet).unwrap())[0].replace([' ', '\n'], "");
            for expected in [&words.repeat(3), &words, &number.repeat(2), number] {
                assert!(
                    page.contains(&expected.replace(' ', "")),
                    "{expected}: {page}"
                );
            }
        }
    }
}

#[test]
fn refuses_what_does_not_make_a_document() {
    let good = sheet(&["Consultoria"]);
    let refused = |change: &dyn Fn(&mut Sheet)| {
        let mut sheet = good.clone();
        change(&mut sheet);
        print(&sheet)
    };
    let invalid = |field| Err(PrintError::InvalidSheet(field));
    assert_eq!(refused(&|it| it.date = text("27-12-2026")), invalid("date"));
    assert_eq!(refused(&|it| it.date = text("2026-02-30")), invalid("date"));
    assert_eq!(refused(&|it| it.rows.clear()), invalid("rows"));
    assert_eq!(refused(&|it| drop(it.rows[0].cells.pop())), invalid("rows"));
    assert_eq!(refused(&|it| drop(it.taxes[1].pop())), invalid("taxes"));
    assert_eq!(refused(&|it| it.qr = "x".repeat(4000)), invalid("qr"));
    assert_eq!(refused(&|it| it.qr.clear()), invalid("qr"));
}
