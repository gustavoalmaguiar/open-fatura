// SPDX-License-Identifier: AGPL-3.0-or-later
// From what a person says about an invoice to the note that says it. People think of what came back, or of the right
// price, and a note says the difference. Everything else comes from the invoice, and the server works out the totals.
import type { Correctable, CorrectableLine, Decimal, Document, DocumentKind, InvoiceAfter, NoteCorrection, NoteLine, VatCategory } from '../contract/types.ts'
import { amountOf, isLess, isSameAmount, readNumber, roundedTo, toCents, units } from '../numbers.ts'
import type { Why } from '../route.ts'
import { PRICE_PLACES, QUANTITY_PLACES } from '../draft/content.ts'

/** The rate that a line should have had. */
export type RightRate = { vat_category: VatCategory; vat_percent: Decimal; exemption_code: string | null }

/** What is in the fields, by the number of the line in the invoice. */
export type Changes = {
  units: Readonly<Record<number, string>>
  prices: Readonly<Record<number, string>>
  rates: Readonly<Record<number, RightRate>>
}
export const NOTHING: Changes = { units: {}, prices: {}, rates: {} }

export type Wrong = { line: number; why: 'not_a_number' | 'too_many_places' | 'too_big' | 'more_than_left' | 'no_reason' }

export type Change =
  | { is: 'nothing' }
  | { is: 'wrong'; wrong: Wrong[] }
  /** A note goes one way: it either takes or adds. */
  | { is: 'both_ways' }
  | { is: 'note'; kind: 'NC' | 'ND'; correction: NoteCorrection }

/** The VAT that is lost without the proof of a note. `amount` is `null` where nobody knows how much. */
export type AtRisk = { amount: Decimal | null }
/**
 * `null` if it doesn't get to a cent, as in a note of 0.02. In cash accounting it's only due once the customer pays, or a year later
 * (Decreto-Lei n.º 71/2013, annex, article 2), and the program doesn't know of that money yet.
 */
export function vatAtRisk(vat: Decimal, isCash: boolean): AtRisk | null {
  if (isSameAmount(toCents(vat), '0')) return null
  return { amount: isCash ? null : vat }
}

const noteLine = (line_number: number, change: NoteLine['change'], count: Decimal): NoteLine => ({
  line_number, change, units: count, description: null, tax_point_date: null,
})

/** What is left of a line, if something is. */
export const leftOf = (line: CorrectableLine): Decimal | null => ((units(line.units_left) ?? 0n) > 0n ? line.units_left : null)

/** Units that came back, or that never went. All of them are said as everything, because fewer notes leave fewer cents. */
export function returnOf({ lines }: Correctable, { units: written }: Changes): Change {
  const wrong: Wrong[] = []
  const chosen: NoteLine[] = []
  let isAll = true
  for (const line of lines) {
    const left = leftOf(line)
    if (left === null) continue
    const it = readNumber(written[line.line_number] ?? '', QUANTITY_PLACES)
    if (it.is === 'wrong') wrong.push({ line: line.line_number, why: it.why })
    const count = it.is === 'number' ? units(it.value) : 0n
    const most = units(left)
    if (count === null || most === null) continue
    if (count > most) wrong.push({ line: line.line_number, why: 'more_than_left' })
    if (count !== most) isAll = false
    if (count > 0n) chosen.push(noteLine(line.line_number, { returned: { unit_value: null } }, amountOf(count)))
  }
  if (wrong.length > 0) return { is: 'wrong', wrong }
  if (chosen.length === 0) return { is: 'nothing' }
  return { is: 'note', kind: 'NC', correction: isAll ? { everything: { units_returned: true } } : { lines: chosen } }
}

/** By how much each unit changes. `null` if it stays the same. */
export function differenceOf(now: Decimal, right: Decimal): { way: 'less' | 'more'; by: Decimal } | null {
  const [a, b] = [units(now), units(right)]
  if (a === null || b === null || a === b) return null
  return a > b ? { way: 'less', by: amountOf(a - b) } : { way: 'more', by: amountOf(b - a) }
}

/**
 * The price that people read. One that fits in the field, where someone wrote it, shows as it is. With a discount, or after a note of only
 * some units, it can have ten decimals, and nobody reads that.
 */
const READABLE_PLACES = 4
export function readable(price: Decimal): { price: Decimal; isExact: boolean } {
  const rounded = roundedTo(price, READABLE_PLACES)
  // Less than that isn't nothing.
  const isExact = isSameAmount(roundedTo(price, PRICE_PLACES), price) || isSameAmount(rounded, '0')
  return { price: isExact ? price : rounded, isExact }
}

/**
 * Whoever writes the price that they read is saying that it's right, and not asking for a note of what was rounded. With more decimals
 * than the ones that they read, it's exactly what they wrote.
 */
export function isAsItReads(now: Decimal, written: Decimal): boolean {
  const { price, isExact } = readable(now)
  return !isExact && isSameAmount(price, written) && (written.split('.')[1] ?? '').length <= READABLE_PLACES
}

export function priceOf({ lines }: Correctable, { prices }: Changes): Change {
  const wrong: Wrong[] = []
  const chosen: NoteLine[] = []
  const ways = new Set<'less' | 'more'>()
  for (const line of lines) {
    const left = leftOf(line)
    const it = readNumber(prices[line.line_number] ?? '', PRICE_PLACES)
    if (left === null || line.unit_price_now === null || it.is === 'empty') continue
    if (it.is === 'wrong') {
      wrong.push({ line: line.line_number, why: it.why })
      continue
    }
    const difference = differenceOf(line.unit_price_now, it.value)
    if (!difference || isAsItReads(line.unit_price_now, it.value)) continue
    const { way, by } = difference
    ways.add(way)
    chosen.push(noteLine(line.line_number, way === 'less' ? { less: { by } } : { more: { by } }, left))
  }
  if (wrong.length > 0) return { is: 'wrong', wrong }
  const [way] = ways
  if (!way) return { is: 'nothing' }
  if (ways.size > 1) return { is: 'both_ways' }
  return { is: 'note', kind: way === 'less' ? 'NC' : 'ND', correction: { lines: chosen } }
}

/** The reason of an exemption can be wrong and the tax right. A note doesn't correct that, and the server refuses it. */
const isSameRate = (line: CorrectableLine, right: RightRate): boolean => isSameAmount(line.vat_percent, right.vat_percent)

export function vatOf({ lines }: Correctable, { rates }: Changes): Change {
  const wrong: Wrong[] = []
  const chosen: { line: CorrectableLine; right: RightRate }[] = []
  for (const line of lines) {
    const right = rates[line.line_number]
    if (!right || leftOf(line) === null || isSameRate(line, right)) continue
    if ((right.vat_category === 'ISE' || right.vat_category === 'NS') && right.exemption_code === null) {
      wrong.push({ line: line.line_number, why: 'no_reason' })
    }
    chosen.push({ line, right })
  }
  if (wrong.length > 0) return { is: 'wrong', wrong }
  const ways = new Set(chosen.map(({ line, right }) => ((units(right.vat_percent) ?? 0n) > (units(line.vat_percent) ?? 0n) ? 'ND' : 'NC') as 'NC' | 'ND'))
  const [kind] = ways
  if (!kind) return { is: 'nothing' }
  if (ways.size > 1) return { is: 'both_ways' }
  return {
    is: 'note',
    kind,
    correction: {
      vat: {
        lines: chosen.map(({ line, right }) => ({ line_number: line.line_number, ...right, description: null, tax_point_date: null })),
        price_without_vat: false,
      },
    },
  }
}

export const isExempt = (line: CorrectableLine): boolean => isSameAmount(line.vat_percent, '0')

/** What a person can say that happened. The rest has no way out, and saying it only at the end would be a trap. */
export function whysOf(kind: DocumentKind, { cancelled, credited, lines }: Pick<Correctable, 'cancelled' | 'credited' | 'lines'>): Why[] {
  if (cancelled) return []
  if (kind === 'NC' || kind === 'ND') return ['mistake']
  // Without units left there is no line to say anything about.
  const hasUnits = lines.some((it) => leftOf(it) !== null)
  // It takes no other credit note, but the price of what the customer still has can go up (Despacho n.º 8632/2014, 3.3.7).
  if (credited) return hasUnits ? ['price'] : []
  const hasExemption = lines.some((it) => leftOf(it) !== null && isExempt(it))
  return [
    ...(hasUnits ? (['returned', 'price', 'units', 'vat'] as const) : []),
    ...(hasExemption ? (['exemption'] as const) : []),
    'data', 'mistake', 'unpaid',
  ]
}

/** The local time of an instant, as the documents have it. */
export function localTime(seconds: number, timeZone: string): string {
  const parts = new Intl.DateTimeFormat('en-GB', {
    timeZone, hourCycle: 'h23', year: 'numeric', month: '2-digit', day: '2-digit', hour: '2-digit', minute: '2-digit', second: '2-digit',
  }).formatToParts(seconds * 1000)
  const of = (type: Intl.DateTimeFormatPartTypes) => parts.find((it) => it.type === type)?.value ?? ''
  return `${of('year')}-${of('month')}-${of('day')}T${of('hour')}:${of('minute')}:${of('second')}`
}

/** What whoever wrote the draft of a note counted with: the notes that were there or, after loading the page again, when it was. */
export type Basis = { notes: readonly string[] } | { writtenAt: number | null; timeZone: string }

/**
 * The notes that nobody counted with when a draft was written, which can be for the same thing. The server rounds the
 * seconds, so one that is too close also counts. Without the time of the draft nobody knows, and they all do.
 */
export function cameAfter<Note extends { id: string; at: string }>(notes: readonly Note[], basis: Basis): Note[] {
  if ('notes' in basis) return notes.filter((it) => !basis.notes.includes(it.id))
  const { writtenAt, timeZone } = basis
  return writtenAt === null ? [...notes] : notes.filter((it) => it.at >= localTime(writtenAt - 1, timeZone))
}

/** Of a note that was saved, to say what it does before it goes out. */
export type Effect = 'returned' | 'less' | 'more' | 'vat_less' | 'vat_more' | 'replaced'

export function effectOf(
  kind: 'NC' | 'ND', lines: readonly { units_returned: boolean | null; vat_correction: unknown }[], correction: NoteCorrection | null = null,
): Effect {
  if (lines.some((it) => it.vat_correction !== null)) return kind === 'NC' ? 'vat_less' : 'vat_more'
  if (kind === 'ND') return 'more'
  if (lines.some((it) => it.units_returned)) return 'returned'
  // The customer keeps it all and pays nothing: either another invoice comes next, or it was given to them.
  return correction && 'everything' in correction ? 'replaced' : 'less'
}

/** What has no receipt, of an invoice and of all of its debit notes. */
export type Owed = Pick<InvoiceAfter, 'outstanding' | 'outstanding_in_debit_notes'>

/**
 * What a credit note takes of what has no receipt. If the customer had already paid it, and nobody registered it, that money goes back
 * too, and `to_return` doesn't count it. `all` if the note takes nothing else, and `rest` if it also takes something with a receipt.
 * The amounts are the ones of the server, and they are only compared.
 */
export function withoutReceipt(owed: Owed, gross: Decimal, after: InvoiceAfter): 'all' | 'rest' | null {
  if (isSameAmount(gross, '0')) return null
  if (isSameAmount(after.to_return, '0')) return 'all'
  return isLess(after.outstanding, owed.outstanding) || isLess(after.outstanding_in_debit_notes, owed.outstanding_in_debit_notes) ? 'rest' : null
}

export const isInvoice = ({ kind }: Pick<Document, 'kind'>): boolean => kind === 'FT' || kind === 'FS' || kind === 'FR'
