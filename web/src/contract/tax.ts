// SPDX-License-Identifier: AGPL-3.0-or-later
// Made from servidor/contract. To change it, see docs/contrato.md.

import type { Day, Decimal, VatCategory } from './types.ts'

export type VatRate = {
  tax_region: string
  vat_category: VatCategory
  /** It applies until the next one of the same region and category. */
  since: Day
  vat_percent: Decimal
}

/** The VAT rates in motor/src/rates.rs, which says the law of each one. */
export const vatRates: readonly VatRate[] = [
  {"since":"2011-01-01","tax_region":"PT","vat_category":"RED","vat_percent":"6"},
  {"since":"2011-01-01","tax_region":"PT","vat_category":"INT","vat_percent":"13"},
  {"since":"2011-01-01","tax_region":"PT","vat_category":"NOR","vat_percent":"23"},
  {"since":"2021-07-01","tax_region":"PT-AC","vat_category":"RED","vat_percent":"4"},
  {"since":"2021-07-01","tax_region":"PT-AC","vat_category":"INT","vat_percent":"9"},
  {"since":"2021-07-01","tax_region":"PT-AC","vat_category":"NOR","vat_percent":"16"},
  {"since":"2024-10-01","tax_region":"PT-MA","vat_category":"RED","vat_percent":"4"},
  {"since":"2012-04-01","tax_region":"PT-MA","vat_category":"INT","vat_percent":"12"},
  {"since":"2012-04-01","tax_region":"PT-MA","vat_category":"NOR","vat_percent":"22"},
]

export type ExemptionReason = {
  code: string
  /** What the document says. */
  mention: string
  law: string
  /** `null`, as the last one, if it applies on any day. */
  first_day: Day | null
  last_day: Day | null
  /** It's about who buys, and not about what is sold: choose it in the line. The record of a product refuses it, with
   * the problem of the same name. */
  depends_on_customer: boolean
}

/** Why a line has no VAT, from motor/src/exemption.rs. The ones that can't be issued yet aren't here. */
export const exemptionReasons: readonly ExemptionReason[] = [
  {"code":"M01","depends_on_customer":false,"first_day":null,"last_day":null,"law":"Artigo 16.º n.º 6 alíneas a) a d) do CIVA","mention":"Artigo 16.º n.º 6 do CIVA"},
  {"code":"M02","depends_on_customer":false,"first_day":null,"last_day":null,"law":"Artigo 6.º do Decreto-Lei n.º 198/90, de 19 de junho","mention":"Artigo 6.º do Decreto-Lei n.º 198/90, de 19 de junho"},
  {"code":"M04","depends_on_customer":false,"first_day":null,"last_day":null,"law":"Artigo 13.º do CIVA","mention":"Isento artigo 13.º do CIVA"},
  {"code":"M05","depends_on_customer":true,"first_day":null,"last_day":null,"law":"Artigo 14.º do CIVA","mention":"Isento artigo 14.º do CIVA"},
  {"code":"M06","depends_on_customer":false,"first_day":null,"last_day":null,"law":"Artigo 15.º do CIVA","mention":"Isento artigo 15.º do CIVA"},
  {"code":"M07","depends_on_customer":false,"first_day":null,"last_day":null,"law":"Artigo 9.º do CIVA","mention":"Isento artigo 9.º do CIVA"},
  {"code":"M09","depends_on_customer":false,"first_day":null,"last_day":null,"law":"Artigo 62.º alínea b) do CIVA","mention":"IVA – não confere direito a dedução"},
  {"code":"M10","depends_on_customer":false,"first_day":null,"last_day":null,"law":"Artigo 53.º n.º 1 do CIVA","mention":"IVA – regime de isenção"},
  {"code":"M11","depends_on_customer":false,"first_day":null,"last_day":null,"law":"Decreto-Lei n.º 346/85, de 23 de agosto","mention":"Regime particular do tabaco"},
  {"code":"M16","depends_on_customer":true,"first_day":null,"last_day":null,"law":"Artigo 14.º do RITI","mention":"Isento artigo 14.º do RITI"},
  {"code":"M19","depends_on_customer":false,"first_day":null,"last_day":null,"law":"Isenções temporárias determinadas em diploma próprio","mention":"Outras isenções"},
  {"code":"M20","depends_on_customer":false,"first_day":null,"last_day":null,"law":"Artigo 59.º-D n.º 2 do CIVA","mention":"IVA – regime forfetário"},
  {"code":"M21","depends_on_customer":false,"first_day":null,"last_day":null,"law":"Artigo 72.º n.º 4 do CIVA","mention":"IVA – não confere direito à dedução"},
  {"code":"M25","depends_on_customer":false,"first_day":null,"last_day":null,"law":"Artigo 38.º n.º 1 alínea a) do CIVA","mention":"Mercadorias à consignação"},
  {"code":"M26","depends_on_customer":false,"first_day":"2023-04-18","last_day":"2024-01-04","law":"Lei n.º 17/2023, de 14 de abril","mention":"Isenção de IVA com direito à dedução no cabaz alimentar"},
  {"code":"M30","depends_on_customer":true,"first_day":null,"last_day":null,"law":"Artigo 2.º n.º 1 alínea i) do CIVA","mention":"IVA - autoliquidação"},
  {"code":"M31","depends_on_customer":true,"first_day":null,"last_day":null,"law":"Artigo 2.º n.º 1 alínea j) do CIVA","mention":"IVA - autoliquidação"},
  {"code":"M32","depends_on_customer":true,"first_day":null,"last_day":null,"law":"Artigo 2.º n.º 1 alínea l) do CIVA","mention":"IVA - autoliquidação"},
  {"code":"M33","depends_on_customer":true,"first_day":null,"last_day":null,"law":"Artigo 2.º n.º 1 alínea m) do CIVA","mention":"IVA - autoliquidação"},
  {"code":"M34","depends_on_customer":true,"first_day":null,"last_day":null,"law":"Artigo 2.º n.º 1 alínea n) do CIVA","mention":"IVA - autoliquidação"},
  {"code":"M35","depends_on_customer":true,"first_day":"2026-07-01","last_day":"9999-12-31","law":"Artigo 2.º n.º 1 alínea j) do CIVA – Verba 2.42 da Lista I","mention":"IVA - autoliquidação"},
  {"code":"M40","depends_on_customer":true,"first_day":null,"last_day":null,"law":"Artigo 6.º n.º 6 alínea a) do CIVA, a contrário","mention":"IVA - autoliquidação"},
  {"code":"M41","depends_on_customer":true,"first_day":null,"last_day":null,"law":"Artigo 8.º n.º 3 do RITI","mention":"IVA - autoliquidação"},
  {"code":"M42","depends_on_customer":true,"first_day":null,"last_day":null,"law":"Decreto-Lei n.º 21/2007, de 29 de janeiro","mention":"IVA - autoliquidação"},
  {"code":"M43","depends_on_customer":true,"first_day":null,"last_day":null,"law":"Decreto-Lei n.º 362/99, de 16 de setembro","mention":"IVA - autoliquidação"},
  {"code":"M44","depends_on_customer":true,"first_day":null,"last_day":null,"law":"Artigo 6.º do CIVA – Regras específicas","mention":"IVA – Regras específicas - artigo 6.º"},
  {"code":"M45","depends_on_customer":false,"first_day":null,"last_day":null,"law":"Artigo 58.º-A do CIVA","mention":"IVA – regime transfronteiriço de isenção"},
  {"code":"M46","depends_on_customer":true,"first_day":null,"last_day":null,"law":"Decreto-Lei n.º 19/2017, de 14 de fevereiro","mention":"IVA – e-TaxFree"},
  {"code":"M99","depends_on_customer":false,"first_day":null,"last_day":null,"law":"Outras situações de não liquidação do imposto","mention":"Não sujeito ou não tributado"},
]
