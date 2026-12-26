// SPDX-License-Identifier: Apache-2.0

/// Code, mention on the document and law.
///
/// Source: "Códigos de Motivo de Isenção", version 4.0 of 18 June 2026, published by the AT.
/// Portaria n.º 302/2016, annex I, 4.1.4.19.17, refers to it.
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

/// Why a line has no VAT. The document prints the mention (Despacho n.º 8632/2014, 2.2.14).
///
/// Some reasons only apply to certain dates or taxpayers. The full conditions are in the source of
/// the table, and this module doesn't check them.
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
}
