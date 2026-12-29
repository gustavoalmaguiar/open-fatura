// SPDX-License-Identifier: AGPL-3.0-or-later
use crate::letters::{EMPTY_BOX, can_print};
use crate::printing::{LONGEST_QR, LONGEST_REASON, List, NO_ROOM, REFUSED, Row, Sheet, is_whole};
use hayro::hayro_interpret::InterpreterSettings;
use hayro::hayro_syntax::Pdf;
use hayro::{RenderCache, RenderSettings, render};
use rqrr::PreparedImage;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Output, Stdio};

/// How a program puts the QR code on the page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QrCode {
    /// A phone can read it. An invoice needs this one (Portaria n.º 195/2020, article 4).
    Drawn,
    /// Only the text inside it, after `QR:`, in what is only for tests.
    Written,
}

/// Checks a printing program.
pub fn printing_program(program: &Path, qr: QrCode) {
    let program = Program { path: program, qr };
    program.prints_every_word();
    program.the_qr_code_says_what_the_server_sent();
    program.every_page_says_what_the_law_asks();
    program.the_total_is_on_the_last_page_after_long_lists();
    program.prints_a_whole_list_or_refuses_it();
    program.text_is_only_text();
    program.leaves_out_what_nobody_sees();
    program.prints_every_letter_of_the_list();
    program.refuses_what_does_not_make_a_document();
    program.the_same_document_gives_the_same_bytes();
}

struct Program<'a> {
    path: &'a Path,
    qr: QrCode,
}

const QR: &str = "A:599999993*B:999999990*C:PT*D:FT*E:N*F:20261227*G:FT FORM/1*H:FORM0001-1*I1:PT*\
                  I7:100.00*I8:23.00*N:23.00*O:123.00*Q:AbCd*R:0";

fn texts(texts: &[&str]) -> Vec<String> {
    texts.iter().map(|it| (*it).into()).collect()
}

fn sheet(descriptions: &[&str]) -> Sheet {
    let cells = |it: &&str| texts(&[it, "1 h", "10,00 €", "23%", "10,00 €"]);
    let rows = descriptions.iter().zip(1..).map(|(it, number)| Row {
        cells: cells(it),
        carried: format!("{number}0,00 €"),
    });
    Sheet {
        title: "Fatura".into(),
        number: "FT FORM/1".into(),
        date: "2026-12-27".into(),
        issuer: texts(&[
            "Produtor de Exemplo",
            "Rua A, 1",
            "1000-001 Lisboa",
            "NIF 599999993",
        ]),
        notices: texts(&["Documento emitido para fins de Formação"]),
        watermark: "FORMAÇÃO".into(),
        customer: texts(&["Consumidor final"]),
        details: vec![("Motivo".into(), "Desconto combinado".into())],
        columns: texts(&["Descrição", "Qtd.", "Preço", "IVA", "Valor"]),
        rows: rows.collect(),
        nothing_carried: "0,00 €".into(),
        taxes: vec![
            texts(&["Taxa", "Base", "IVA"]),
            texts(&["23%", "100,00 €", "23,00 €"]),
        ],
        reasons: texts(&["(1) Isento artigo 9.º do CIVA"]),
        totals: vec![
            ("Total sem IVA".into(), "100,00 €".into()),
            ("Total".into(), "123,00 €".into()),
        ],
        after_total: vec![("Retenção de IRS".into(), "25,00 €".into())],
        payments: vec![("Cheque".into(), "98,00 €".into())],
        lists: vec![],
        signature: "AbCd".into(),
        atcud: "ATCUD:FORM0001-1".into(),
        qr: QR.into(),
    }
}

/// Without spaces, because what reads a PDF loses the ones between two lines.
fn squeeze(text: &str) -> String {
    text.replace(char::is_whitespace, "")
}

fn assert_has(page: &str, expected: &[&str]) {
    for expected in expected {
        assert!(page.contains(&squeeze(expected)), "{expected}: {page}");
    }
}

/// What a phone reads in each page.
fn drawn_codes(pdf: &[u8]) -> Vec<Option<String>> {
    // Close to what a printer does: 288 pixels per inch.
    let settings = RenderSettings {
        x_scale: 4.0,
        y_scale: 4.0,
        ..Default::default()
    };
    let (cache, how) = (RenderCache::new(), InterpreterSettings::default());
    let read = |page| {
        let image = render(page, &cache, &how, &settings);
        let (width, height): (usize, usize) = (image.width().into(), image.height().into());
        let (pixels, _) = image.data_as_u8_slice().as_chunks::<4>();
        // The watermark is lighter, and doesn't count.
        let light = |x: usize, y: usize| {
            let pixel = pixels[y * width + x];
            if pixel[3] > 128 && pixel[0] < 100 {
                0
            } else {
                255
            }
        };
        let mut image = PreparedImage::prepare_from_greyscale(width, height, light);
        let grids = image.detect_grids();
        assert!(grids.len() < 2, "{} QR codes in one page", grids.len());
        grids.first().map(|it| squeeze(&it.decode().unwrap().1))
    };
    let pdf = Pdf::new(pdf.to_vec()).unwrap();
    pdf.pages().iter().map(read).collect()
}

/// What each page has after `QR:`. It's the last of its texts, before the last line of the page.
fn written_codes(pdf: &[u8]) -> Vec<Option<String>> {
    let pages = pdf_extract::extract_text_from_mem_by_pages(pdf).unwrap();
    let written = |page: &String| {
        let page = squeeze(page);
        let (_, code) = page.split_once("QR:")?;
        Some(code.rsplit_once("ATCUD:")?.0.into())
    };
    pages.iter().map(written).collect()
}

impl Program<'_> {
    /// As the server runs it.
    fn run(&self, input: &[u8]) -> Output {
        let mut program = Command::new(self.path)
            .env_clear()
            .current_dir("/")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut stdin = program.stdin.take().unwrap();
        // All at once, or each one could be waiting for the other.
        std::thread::scope(|scope| {
            scope.spawn(move || {
                // If it stops before reading everything, its exit says why.
                let _ = stdin.write_all(input);
            });
            program.wait_with_output().unwrap()
        })
    }

    fn print(&self, sheet: &Sheet) -> Vec<u8> {
        let output = self.run(&serde_json::to_vec(sheet).unwrap());
        let why = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(0), "{why}");
        assert!(is_whole(&output.stdout), "it isn't a whole PDF");
        output.stdout
    }

    /// The text of each page.
    fn pages(&self, sheet: &Sheet) -> Vec<String> {
        let pages = pdf_extract::extract_text_from_mem_by_pages(&self.print(sheet)).unwrap();
        pages.iter().map(|it| squeeze(it)).collect()
    }

    fn assert_refuses(&self, input: &[u8], what: &str) -> String {
        let output = self.run(input);
        assert_eq!(output.status.code(), Some(REFUSED.into()), "{what}");
        assert!(output.stdout.is_empty(), "{what}");
        let why = String::from_utf8(output.stderr).unwrap();
        let length = u64::try_from(why.len()).unwrap();
        assert!((2..=LONGEST_REASON).contains(&length), "{what}: {why}");
        why
    }

    /// On the last page, with the totals.
    fn the_qr_code_says_what_the_server_sent(&self) {
        let long = format!(
            "{QR}*S:{}",
            "TB;PT50000000000000000000000;1230.00;".repeat(5)
        );
        for (content, lines) in [(QR, 1), (QR, 120), (&long, 1)] {
            let mut sheet = sheet(&vec!["Consultoria"; lines]);
            sheet.qr = content.into();
            let pdf = self.print(&sheet);
            let found: Vec<_> = match self.qr {
                QrCode::Drawn => drawn_codes(&pdf),
                QrCode::Written => written_codes(&pdf),
            };
            let (last, others) = found.split_last().unwrap();
            assert_eq!(last.as_deref(), Some(&*squeeze(content)), "{:?}", self.qr);
            assert!(others.iter().all(Option::is_none), "{others:?}");
        }
    }

    /// All but the QR code.
    fn prints_every_word(&self) {
        let page = self.pages(&sheet(&["Consultoria", "Reuniões"])).concat();
        assert_has(
            &page,
            &[
                "Fatura FT FORM/1",
                "2026-12-27",
                "Produtor de Exemplo",
                "Rua A, 1",
                "1000-001 Lisboa",
                "NIF 599999993",
                "Documento emitido para fins de Formação",
                "FORMAÇÃO",
                "Consumidor final",
                "Motivo Desconto combinado",
                "Descrição Qtd. Preço IVA Valor",
                "Consultoria 1 h 10,00 € 23% 10,00 €",
                "Reuniões 1 h 10,00 € 23% 10,00 €",
                "Taxa Base IVA",
                "23% 100,00 € 23,00 €",
                "(1) Isento artigo 9.º do CIVA",
                "Total sem IVA 100,00 €",
                "Total 123,00 €",
                "AbCd",
                "ATCUD:FORM0001-1",
                "Página 1 de 1",
            ],
        );
        // Nothing is carried in a single page.
        assert!(!page.contains("ransport"), "{page}");
        // It says nothing about a certificate that the server didn't say.
        assert!(!page.to_lowercase().contains("certificad"), "{page}");
    }

    /// Despacho n.º 8632/2014, 2.2.11, and Portaria n.º 195/2020, article 4(3). For the training notice,
    /// 1.5.
    fn every_page_says_what_the_law_asks(&self) {
        let sheet = sheet(&["Consultoria"; 120]);
        let pages = self.pages(&sheet);
        let count = pages.len();
        assert!(count > 2, "{count} pages");
        let mut lines = 0;
        for (page, number) in pages.iter().zip(1..) {
            assert_has(
                page,
                &[
                    "Fatura FT FORM/1",
                    "Produtor de Exemplo",
                    "Documento emitido para fins de Formação",
                    "FORMAÇÃO",
                    "ATCUD:FORM0001-1",
                    &format!("Página {number} de {count}"),
                ],
            );
            let carried = |lines: usize| match lines {
                0 => &sheet.nothing_carried,
                lines => &sheet.rows[lines - 1].carried,
            };
            let received = squeeze(&format!("Transportado {}", carried(lines)));
            assert_eq!(page.contains(&received), number > 1, "{number}: {page}");
            lines += page.matches("Consultoria").count();
            let is_last = number == count;
            let sent = squeeze(&format!("A transportar {}", carried(lines)));
            assert_eq!(page.contains(&sent), !is_last, "{number}: {page}");
            // Only on the last page.
            let totals = squeeze("Total sem IVA 100,00 €");
            assert_eq!(page.contains(&totals), is_last, "{number}: {page}");
            // After the total, or it would look like a part of it (2.2.7).
            let after = page.split_once(&squeeze("Total 123,00 €")).map(|it| it.1);
            let withheld = squeeze("Retenção de IRS 25,00 €");
            assert_eq!(
                after.is_some_and(|it| it.contains(&withheld)),
                is_last,
                "{page}"
            );
        }
        assert_eq!(lines, 120);
    }

    /// The same places of the law. They don't fit in one page, and nobody can read what goes over its end, even
    /// if it's in the text of the file.
    fn the_total_is_on_the_last_page_after_long_lists(&self) {
        for lines in [1, 25] {
            let mut sheet = sheet(&vec!["Consultoria"; lines]);
            let payment = |it| (format!("Cheque n.º {it}."), format!("{it},07 €"));
            sheet.payments = (1..=150).map(payment).collect();
            sheet.reasons = (1..=150).map(|it| format!("Motivo n.º {it}.")).collect();
            let pages = self.pages(&sheet);
            let (last, before) = pages.split_last().unwrap();
            assert!(before.len() > 1, "{} pages", pages.len());
            let total = squeeze("Total 123,00 €");
            assert!(before.iter().all(|it| !it.contains(&total)), "{before:?}");
            assert_has(last, &["Total 123,00 €", "Retenção de IRS 25,00 €", "AbCd"]);
            for page in &pages {
                assert_has(page, &["ATCUD:FORM0001-1"]);
                let shown = page.matches("Cheque").count() + page.matches("Motivo").count();
                assert!(shown < 100, "{page}");
            }
            let payments = sheet.payments.iter().map(|it| format!("{} {}", it.0, it.1));
            for text in payments.chain(sheet.reasons.iter().cloned()) {
                let count = |it: &String| it.matches(&squeeze(&text)).count();
                assert_eq!(pages.iter().map(count).sum::<usize>(), 1, "{text}");
            }
        }
    }

    /// The same place of the law, and 2.2.15: the server has to know what is on the paper.
    fn prints_a_whole_list_or_refuses_it(&self) {
        for (lines, payments, invoices) in [
            (1, 1, 5),
            (25, 1, 5),
            (25, 150, 5),
            (1, 1, 400),
            (25, 1, 400),
        ] {
            let mut sheet = sheet(&vec!["Consultoria"; lines]);
            let payment = |it| (format!("Cheque n.º {it}."), format!("{it},07 €"));
            sheet.payments = (1..=payments).map(payment).collect();
            sheet
                .after_total
                .push(("Recebido".into(), "98,00 €".into()));
            let items = |from: usize| {
                let item = |it| (format!("Da fatura n.º {it}."), format!("{it},03 €"));
                (from..from + invoices).map(item).collect()
            };
            let list = |name: &str, from| List {
                under: 0,
                name: name.into(),
                items: items(from),
            };
            sheet.lists = vec![list("Pela lei um", 1), list("", 1001)];
            if invoices > 100 {
                let sheet = serde_json::to_vec(&sheet).unwrap();
                // The server only prints it without them if it's for this.
                let why = self.assert_refuses(&sheet, "a list too long");
                assert_eq!(why.trim_end(), NO_ROOM);
                continue;
            }
            let pages = self.pages(&sheet);
            let (last, before) = pages.split_last().unwrap();
            let total = squeeze("Total 123,00 €");
            assert!(before.iter().all(|it| !it.contains(&total)), "{before:?}");
            // Under what they are of, and before what comes next.
            let (_, after) = last.split_once(&total).unwrap();
            let (_, after) = after
                .split_once(&squeeze("Retenção de IRS 25,00 €"))
                .unwrap();
            let (lists, _) = after.split_once(&squeeze("Recebido 98,00 €")).unwrap();
            assert_has(lists, &["Pela lei um"]);
            for (name, amount) in sheet.lists.iter().flat_map(|it| &it.items) {
                let item = squeeze(&format!("{name} {amount}"));
                assert_eq!(lists.matches(&item).count(), 1, "{item}: {last}");
            }
        }
    }

    /// It comes from customers, and from files of other programs.
    fn text_is_only_text(&self) {
        let hostile = [
            r#"#read("/etc/passwd")"#,
            "$x^2$ *a* _b_ `c` <d> @e",
            r"(a) Tj ET \) \101 \",
            "%%EOF endstream endobj",
            r#"{"rows": []}"#,
        ];
        let mut sheet = sheet(&hostile);
        sheet.customer = texts(&hostile);
        // What someone wrote about a note, or about a tax that was withheld.
        sheet.details = hostile.map(|it| ("Motivo".into(), it.into())).into();
        sheet.reasons = texts(&hostile);
        let page = self.pages(&sheet).concat();
        for text in hostile {
            assert_eq!(page.matches(&squeeze(text)).count(), 4, "{text}: {page}");
        }
    }

    /// An issued document can't be changed, so none of these can stop it.
    fn leaves_out_what_nobody_sees(&self) {
        let mut sheet = sheet(&["Con\u{fb01}guração\tdo\u{a0}servidor\r\n– 5 m²"]);
        sheet.customer = texts(&["Con\u{fb01}ança\u{200b}\u{202e}, \u{7}Lda."]);
        let page = self.pages(&sheet).concat();
        assert_has(
            &page,
            &["Configuração do servidor – 5 m²", "Confiança, Lda."],
        );
        for invisible in ["\u{fb01}", "\u{200b}", "\u{202e}", "\u{7}"] {
            assert!(!page.contains(invisible), "{invisible:?}: {page}");
        }
        // These aren't invisible. They are missing, and it shows.
        sheet.customer = texts(&["Loja 北", "Vale 50\u{80}"]);
        let page = self.pages(&sheet).concat();
        let is_marked = |text: &str| {
            let end = page.split_once(text).map(|(_, end)| end);
            end.is_some_and(|it| it.starts_with([EMPTY_BOX, '[']))
        };
        assert!(is_marked("Loja") && is_marked("Vale50"), "{page}");
    }

    /// The server only asks about this list before it issues a document.
    fn prints_every_letter_of_the_list(&self) {
        let all: Vec<char> = ('\0'..=char::MAX).filter(|it| can_print(*it)).collect();
        let descriptions: Vec<String> = all.chunks(100).map(|it| it.iter().collect()).collect();
        let descriptions: Vec<_> = descriptions.iter().map(String::as_str).collect();
        self.print(&sheet(&descriptions));
    }

    fn refuses_what_does_not_make_a_document(&self) {
        let refuses = |field: &str, change: &dyn Fn(&mut Sheet)| {
            let mut sheet = sheet(&["Consultoria"]);
            change(&mut sheet);
            self.assert_refuses(&serde_json::to_vec(&sheet).unwrap(), field);
        };
        refuses("another order", &|it| it.date = "27-12-2026".into());
        refuses("not a day", &|it| it.date = "2026-02-30".into());
        refuses("no lines", &|it| it.rows.clear());
        refuses("half a line", &|it| drop(it.rows[0].cells.pop()));
        refuses("half a rate", &|it| drop(it.taxes[1].pop()));
        refuses("nobody", &|it| it.issuer.clear());
        refuses("for nobody", &|it| it.customer.clear());
        refuses("no total", &|it| it.totals.clear());
        let list = |under, items: &[(&str, &str)]| {
            let items = items.iter().map(|it| (it.0.into(), it.1.into()));
            let (name, items) = (String::new(), items.collect());
            vec![List { under, name, items }]
        };
        refuses("a list of nothing", &|it| it.lists = list(0, &[]));
        refuses("a list under nothing", &|it| {
            it.lists = list(1, &[("A", "1")])
        });
        refuses("no QR code", &|it| it.qr.clear());
        refuses("long QR code", &|it| it.qr = "x".repeat(LONGEST_QR + 1));
        let good = serde_json::to_string(&sheet(&["Consultoria"])).unwrap();
        for (what, input) in [
            ("nothing", String::new()),
            ("half of it", good.chars().take(good.len() / 3).collect()),
            ("not JSON", "nonsense".into()),
            // Someone on the other side thinks that it's printed.
            ("unknown field", good.replacen('{', r#"{"new": "","#, 1)),
            (
                "missing field",
                good.replace(r#""watermark":"FORMAÇÃO","#, ""),
            ),
        ] {
            self.assert_refuses(input.as_bytes(), what);
        }
        let mut longest = sheet(&["Consultoria"]);
        longest.qr = "x".repeat(LONGEST_QR);
        self.print(&longest);
    }

    /// Two servers, or two years, have to give the same file.
    fn the_same_document_gives_the_same_bytes(&self) {
        let sheet = sheet(&["Consultoria"; 40]);
        assert!(self.print(&sheet) == self.print(&sheet), "the PDF changed");
    }
}
