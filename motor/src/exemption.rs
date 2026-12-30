// SPDX-License-Identifier: Apache-2.0
use crate::dates::is_date;

/// Code, mention on the document and law.
///
/// Source: "Códigos de Motivo de Isenção", version 4.0 of 18 June 2026, published by the AT.
/// Portaria n.º 302/2016, annex I, 4.1.4.19.17, refers to it.
///
/// It still limits M31 to customers who can deduct VAT. From 1 January 2027 the law doesn't
/// (docs/duvidas-at.md, 3.7).
#[rustfmt::skip]
const REASONS: [(&str, &str, &str); 33] = [
    ("M01", "Artigo 16.º n.º 6 do CIVA", "Artigo 16.º n.º 6 alíneas a) a d) do CIVA"),
    ("M02", "Artigo 6.º do Decreto-Lei n.º 198/90, de 19 de junho", "Artigo 6.º do Decreto-Lei n.º 198/90, de 19 de junho"),
    ("M04", "Isento artigo 13.º do CIVA", "Artigo 13.º do CIVA"),
    ("M05", "Isento artigo 14.º do CIVA", "Artigo 14.º do CIVA"),
    ("M06", "Isento artigo 15.º do CIVA", "Artigo 15.º do CIVA"),
    ("M07", "Isento artigo 9.º do CIVA", "Artigo 9.º do CIVA"),
    ("M09", "IVA – não confere direito a dedução", "Artigo 62.º alínea b) do CIVA"),
    ("M10", "IVA – regime de isenção", "Artigo 53.º n.º 1 do CIVA"),
    ("M11", "Regime particular do tabaco", "Decreto-Lei n.º 346/85, de 23 de agosto"),
    ("M12", "Regime da margem de lucro – Agências de viagens", "Decreto-Lei n.º 221/85, de 3 de julho"),
    ("M13", "Regime da margem de lucro – Bens em segunda mão", "Decreto-Lei n.º 199/96, de 18 de outubro"),
    ("M14", "Regime da margem de lucro – Objetos de arte", "Decreto-Lei n.º 199/96, de 18 de outubro"),
    ("M15", "Regime da margem de lucro – Objetos de coleção e antiguidades", "Decreto-Lei n.º 199/96, de 18 de outubro"),
    ("M16", "Isento artigo 14.º do RITI", "Artigo 14.º do RITI"),
    ("M19", "Outras isenções", "Isenções temporárias determinadas em diploma próprio"),
    ("M20", "IVA – regime forfetário", "Artigo 59.º-D n.º 2 do CIVA"),
    ("M21", "IVA – não confere direito à dedução", "Artigo 72.º n.º 4 do CIVA"),
    ("M25", "Mercadorias à consignação", "Artigo 38.º n.º 1 alínea a) do CIVA"),
    ("M26", "Isenção de IVA com direito à dedução no cabaz alimentar", "Lei n.º 17/2023, de 14 de abril"),
    ("M30", "IVA - autoliquidação", "Artigo 2.º n.º 1 alínea i) do CIVA"),
    ("M31", "IVA - autoliquidação", "Artigo 2.º n.º 1 alínea j) do CIVA"),
    ("M32", "IVA - autoliquidação", "Artigo 2.º n.º 1 alínea l) do CIVA"),
    ("M33", "IVA - autoliquidação", "Artigo 2.º n.º 1 alínea m) do CIVA"),
    ("M34", "IVA - autoliquidação", "Artigo 2.º n.º 1 alínea n) do CIVA"),
    ("M35", "IVA - autoliquidação", "Artigo 2.º n.º 1 alínea j) do CIVA – Verba 2.42 da Lista I"),
    ("M40", "IVA - autoliquidação", "Artigo 6.º n.º 6 alínea a) do CIVA, a contrário"),
    ("M41", "IVA - autoliquidação", "Artigo 8.º n.º 3 do RITI"),
    ("M42", "IVA - autoliquidação", "Decreto-Lei n.º 21/2007, de 29 de janeiro"),
    ("M43", "IVA - autoliquidação", "Decreto-Lei n.º 362/99, de 16 de setembro"),
    ("M44", "IVA – Regras específicas - artigo 6.º", "Artigo 6.º do CIVA – Regras específicas"),
    ("M45", "IVA – regime transfronteiriço de isenção", "Artigo 58.º-A do CIVA"),
    ("M46", "IVA – e-TaxFree", "Decreto-Lei n.º 19/2017, de 14 de fevereiro"),
    ("M99", "Não sujeito ou não tributado", "Outras situações de não liquidação do imposto"),
];

/// The reasons that only apply on certain dates, with the first and the last day.
///
/// - M26: Lei n.º 17/2023, article 3.
/// - M35: the table says "faturas emitidas após 1 de julho de 2026". We include that day.
const PERIODS: [(&str, &str, &str); 2] = [
    ("M26", "2023-04-18", "2024-01-04"),
    ("M35", "2026-07-01", "9999-12-31"),
];

/// What the law asks of who buys, for a line to have some of the reasons.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Buyer {
    /// A taxable person, with the NIF in the invoice (Código do IVA, article 36(5)(a)).
    TaxablePerson,
    /// A taxable person who can be from anywhere.
    TaxablePersonAnywhere,
    /// Anyone, with their NIF or VAT number in the invoice.
    WithNif,
    /// Anyone, with their name and where they live in the invoice.
    WithAddress,
}

/// The reasons that ask something of who buys, with where the law says it.
///
/// The ones that aren't here also take a final consumer. That is our reading in two of them, which depend on where the buyer
/// is ([`ExemptionReason::depends_on_customer`]) but not on who they are: M05, as in a journey to another country (Código do
/// IVA, article 14(1)(r)), and M44, as in the work of an architect for a house abroad (article 6(7)(a)).
const BUYERS: [(&str, Buyer); 12] = [
    // Código do IVA, article 2(1), in this order: (i), (j), (l), (m) and (n). M35 is a rate of (j). In both of (j), a person
    // or a public body also has to say that the work is for what they do with VAT (Ofício-Circulado n.º 25117/2026, 24, 27
    // and 38), which nobody asks here.
    ("M30", Buyer::TaxablePerson),
    ("M31", Buyer::TaxablePerson),
    ("M32", Buyer::TaxablePerson),
    ("M33", Buyer::TaxablePerson),
    ("M34", Buyer::TaxablePerson),
    ("M35", Buyer::TaxablePerson),
    // Regime do IVA nas Transações Intracomunitárias, article 8(3)(b).
    ("M41", Buyer::TaxablePerson),
    // Decreto-Lei n.º 21/2007, annex, article 6(2). Article 3(1) says who can buy like that.
    ("M42", Buyer::TaxablePerson),
    // Decreto-Lei n.º 362/99, article 10(1).
    ("M43", Buyer::TaxablePerson),
    // Código do IVA, article 6(6)(a). By article 2(5), a legal person that is only registered for its intra-Community
    // acquisitions also counts. That a missing NIF isn't refused is our reading: a company from outside of the European
    // Union may not have one.
    ("M40", Buyer::TaxablePersonAnywhere),
    // Regime do IVA nas Transações Intracomunitárias, article 27(5). A new vehicle can be for a private person, and then
    // article 28(1)(a) asks for the NIF.
    ("M16", Buyer::WithNif),
    // Decreto-Lei n.º 19/2017, article 4.
    ("M46", Buyer::WithAddress),
];

/// Why a line has no VAT. The document prints the mention (Despacho n.º 8632/2014, 2.2.14).
///
/// Each reason has conditions in the law it cites. This module only knows the dates, and what some ask of who buys.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ExemptionReason {
    code: &'static str,
    mention: &'static str,
    law: &'static str,
}

impl ExemptionReason {
    pub fn all() -> impl Iterator<Item = Self> {
        REASONS
            .iter()
            .map(|&(code, mention, law)| Self { code, mention, law })
    }

    pub fn from_code(code: &str) -> Option<Self> {
        Self::all().find(|reason| reason.code == code)
    }

    pub fn code(self) -> &'static str {
        self.code
    }

    pub fn mention(self) -> &'static str {
        self.mention
    }

    pub fn law(self) -> &'static str {
        self.law
    }

    /// What goes in `TaxExemptionReason` in SAF-T, which takes 6 to 60 characters. It's the
    /// mention, or the law if the mention is too long. The AT accepts either (frequently asked
    /// question 2781).
    pub fn saft_text(self) -> &'static str {
        if self.mention.chars().count() <= 60 {
            self.mention
        } else {
            self.law
        }
    }

    /// Whether the line is under a profit margin scheme. The AT wants the tax code `OUT` in these
    /// lines (frequently asked question 2774), and [`crate::VatCategory`] doesn't have it yet.
    pub fn is_margin_scheme(self) -> bool {
        matches!(self.code, "M12" | "M13" | "M14" | "M15")
    }

    /// The first and the last day of a reason that only applies on certain dates.
    pub fn period(self) -> Option<(&'static str, &'static str)> {
        PERIODS
            .iter()
            .find(|(code, ..)| *code == self.code)
            .map(|&(_, first, last)| (first, last))
    }

    /// Whether it's about who buys, or where they are, and not about what is sold: the customer pays the VAT, the
    /// goods leave the country, or the service is taxed somewhere else. The same product has VAT in the next sale.
    pub fn depends_on_customer(self) -> bool {
        matches!(
            self.code,
            // Exports, sales to other countries of the EU, services under article 6, and travellers.
            "M05" | "M16" | "M44" | "M46"
            // Reverse charge.
            | "M30" | "M31" | "M32" | "M33" | "M34" | "M35" | "M40" | "M41" | "M42" | "M43"
        )
    }

    /// `None` if a final consumer can also buy it.
    pub fn buyer(self) -> Option<Buyer> {
        let theirs = BUYERS.iter().find(|(code, _)| *code == self.code);
        theirs.map(|&(_, buyer)| buyer)
    }

    /// Whether the reason can be used on a day, given as `YYYY-MM-DD`.
    pub fn is_valid_on(self, date: &str) -> bool {
        is_date(date)
            && PERIODS
                .iter()
                .filter(|(code, ..)| *code == self.code)
                .all(|(_, first, last)| (*first..=*last).contains(&date))
    }
}
