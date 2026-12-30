// SPDX-License-Identifier: AGPL-3.0-or-later
import { exemptionReasons } from '../contract/tax.ts'
import { isSameAmount, withCents } from '../numbers.ts'
import { whoIs } from '../parts/who.ts'
import { t } from '../texts/index.ts'
import { priceOf, quantityOf } from './compare.ts'
import type { Line, Written, WrittenCustomer } from './content.ts'

/** A line in one text, to put next to another one. What is different between two lines has to be here. */
export const lineText = (line: Line): string => {
  const [quantity, price] = [quantityOf(line), priceOf(line)]
  return [
    line.description,
    // What nobody understands yet is still what the person wrote.
    quantity === null ? line.quantity.trim() : `${t.number(withCents(quantity, 0))} ${line.product?.unit ?? ''}`.trim(),
    price === null ? line.price.trim() : t.price(price),
    !isSameAmount(line.discount_percent, '0') && t.draft.line.discount(withCents(line.discount_percent, 0)),
    t.vat(line.vat_category, line.vat_percent, line.tax_region),
    line.exemption_code && (exemptionReasons.find((it) => it.code === line.exemption_code)?.mention ?? line.exemption_code),
    line.tax_point_date && t.draft.line.delivered(line.tax_point_date),
  ]
    .filter(Boolean)
    .join(' · ')
}

/** Everything that was written in an invoice, to copy it somewhere else. */
export const draftText = ({ customer, date, lines }: Written): string =>
  [customerText(customer), date && t.day(date), ...lines.map(lineText)].filter(Boolean).join('\n')

function customerText(customer: WrittenCustomer): string {
  if (customer.is === 'record') return [...new Set([whoIs(customer.customer), customer.customer.nif && t.draft.customer.nif(customer.customer.nif)])].filter(Boolean).join(' · ')
  return customer.is === 'final_consumer' ? t.draft.customer.final : t.company.noCustomer
}
