// SPDX-License-Identifier: AGPL-3.0-or-later
use crate::document::Document;
use open_fatura_servidor_protocol::letters::{can_print, is_invisible};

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
        if !can_print(character) && !missing.contains(character) {
            missing.push(character);
        }
    }
    missing
}

/// Whether nobody would see it. The table of the customers refuses these and more, in
/// `nif_can_be_printed`.
fn is_unseen(character: char) -> bool {
    character.is_whitespace() || is_invisible(character)
}

/// Whether nobody would see it, or it would change what is around it, such as the ones that turn the text
/// around. A space between words is what it looks like.
pub fn is_hidden(character: char) -> bool {
    character != ' ' && (character.is_control() || is_invisible(character))
}

/// The characters of a document that its PDF couldn't show, each one once. An issued document can't be
/// changed, and would always have an empty box there.
///
/// A note copies the customer and the unit from its invoice, which may be from before this rule. It
/// can't change them, so they aren't looked at, or that invoice could never be corrected. It also starts
/// with the descriptions of the invoice, which are in `copied`. An invoice in the place of another copies the lines, and
/// only the customer is new.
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
        let unit = (!copies && document.replaces_document_id.is_none()).then_some(&line.unit);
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
        if !can_print(character) && !missing.contains(character) {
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
    let new_unit = is_sale && document.replaces_document_id.is_none();
    let lines = document.lines.iter().flat_map(|line| {
        let description = Some(&line.description).filter(|it| !copied.contains(it));
        [
            ("Description", description),
            ("UnitOfMeasure", new_unit.then_some(&line.unit)),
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
