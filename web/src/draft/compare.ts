// SPDX-License-Identifier: AGPL-3.0-or-later
// What may be a slip, seen by comparing with the last invoice of the same customer. Nothing here keeps anyone
// from issuing: it only says where to look. The server says what isn't allowed.
import { vatRates } from '../contract/tax.ts'
import type { Day, Decimal, Document, DocumentLine, DocumentSummary, VatCategory } from '../contract/types.ts'
import { daysBetween } from '../days.ts'
import { isSameAmount, readNumber, times, units } from '../numbers.ts'
import { PRICE_PLACES, QUANTITY_PLACES, type Line } from './content.ts'
import { monthDoubt, type MonthDoubt } from './months.ts'

export type LineField = 'description' | 'quantity' | 'price' | 'vat'

export type Doubt =
  /** The same total to the same customer, a few days ago. */
  | { is: 'repeated'; id: string; number: string; day: Day }
  | { is: 'same_line'; line: number; key: string; field: 'description'; as: number }
  | ({ line: number; key: string; field: 'description' } & MonthDoubt)
  | {
      is: 'amount'
      line: number
      key: string
      field: 'quantity' | 'price'
      now: Decimal
      before: Decimal
      times: Decimal
      isMore: boolean
    }
  | { is: 'vat'; line: number; key: string; field: 'vat'; before: DocumentLine }

/** Prices don't change that much. Quantities do, and a warning in every invoice is one that nobody reads. */
const ODD_PRICE = 2n
const ODD_QUANTITY = 5n
/** An invoice that is the same every month isn't a mistake. */
const RECENT = 7

export const priceOf = (line: Line): Decimal | null => {
  const it = readNumber(line.price, PRICE_PLACES)
  return it.is === 'number' ? it.value : null
}
export const quantityOf = (line: Line): Decimal | null => {
  const it = readNumber(line.quantity, QUANTITY_PLACES)
  return it.is === 'number' ? it.value : null
}

/** The one to repeat, which is the last that still counts. The list comes with the newest first. */
export function lastInvoice(documents: readonly DocumentSummary[]): DocumentSummary | null {
  const isInvoice = (it: DocumentSummary) => it.kind === 'FT' || it.kind === 'FS' || it.kind === 'FR'
  return documents.find((it) => isInvoice(it) && !it.is_cancelled && !it.is_credited) ?? null
}

/** The line of the last invoice with the same product, each one only once. By the key of the line. */
export function pairs(lines: readonly Line[], last: readonly DocumentLine[]): Map<string, DocumentLine> {
  const left = [...last]
  const found = new Map<string, DocumentLine>()
  for (const { key, product } of lines) {
    const index = product ? left.findIndex((it) => it.product_id === product.id) : -1
    const [line] = index < 0 ? [] : left.splice(index, 1)
    if (line) found.set(key, line)
  }
  return found
}

/** The rate of a day. `null` if the region or the category has none. */
export function rateOn(day: Day, tax_region: string, category: VatCategory): Decimal | null {
  if (category === 'ISE' || category === 'NS') return '0'
  const all = vatRates.filter((it) => it.tax_region === tax_region && it.vat_category === category && it.since <= day)
  return all.reduce<(typeof all)[number] | null>((a, b) => (a && a.since > b.since ? a : b), null)?.vat_percent ?? null
}

function isOdd(now: Decimal, before: Decimal, most: bigint): boolean {
  const [a, b] = [units(now), units(before)]
  return a !== null && b !== null && a > 0n && b > 0n && (a >= b * most || b >= a * most)
}

type Compared = {
  lines: readonly Line[]
  /** The one of the invoice. */
  day: Day
  /** The last one of the customer. */
  last: Document | null
  /** The documents of the customer, and the total of this one, if the server already said it. */
  documents: readonly DocumentSummary[]
  total: Decimal | null
}

export function doubts({ lines, day, last, documents, total }: Compared): Doubt[] {
  const found: Doubt[] = []
  if (total !== null && lines.length > 0) {
    const again = documents.find(
      (it) =>
        lastInvoice([it]) !== null &&
        isSameAmount(it.gross, total) &&
        units(total) !== 0n &&
        Math.abs(daysBetween(it.date, day)) <= RECENT,
    )
    if (again) found.push({ is: 'repeated', id: again.id, number: again.document_number, day: again.date })
  }
  const before = pairs(lines, last?.lines ?? [])
  const seen: string[] = []
  lines.forEach((line, index) => {
    const at = { line: index + 1, key: line.key }
    const [price, quantity] = [priceOf(line), quantityOf(line)]
    const same = JSON.stringify([
      line.product?.id, line.description.trim(), units(price)?.toString(), units(quantity)?.toString(),
      line.vat_category, line.tax_region,
    ])
    if (price !== null && quantity !== null && seen.includes(same)) {
      found.push({ is: 'same_line', ...at, field: 'description', as: seen.indexOf(same) + 1 })
    }
    seen.push(same)

    const was = before.get(line.key)
    const month = monthDoubt(line.description.trim(), day, was && last ? { description: was.description, day: last.date } : null)
    if (month) found.push({ ...month, ...at, field: 'description' })

    for (const [field, now, then, most] of [
      ['quantity', quantity, was?.quantity, ODD_QUANTITY],
      ['price', price, was?.unit_price, ODD_PRICE],
    ] as const) {
      const ratio = now && then && isOdd(now, then, most) ? times(now, then) : null
      if (now && then && ratio) {
        found.push({ is: 'amount', ...at, field, now, before: then, times: ratio.times, isMore: ratio.more })
      }
    }
    if (line.vat_category !== null && line.vat_percent !== null) {
      const isSameVat = !was || (was.vat_category === line.vat_category && isSameAmount(was.vat_percent, line.vat_percent))
      if (!isSameVat && was) found.push({ is: 'vat', ...at, field: 'vat', before: was })
    }
  })
  return found
}
