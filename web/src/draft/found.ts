// SPDX-License-Identifier: AGPL-3.0-or-later
// Where each problem and each doubt is on the screen, with its text. The server says the number of the line that it
// checked, and in the meantime the person may have moved it or already corrected it.
import type { Decimal, FieldProblem, SaveDraft, SaveDraftLine } from '../contract/types.ts'
import { readNumber } from '../numbers.ts'
import { t } from '../texts/index.ts'
import type { Doubt } from './compare.ts'
import { contentOf, isSameCustomer, isSameIn, isSameLine, isSameReceived, PRICE_PLACES, QUANTITY_PLACES, type LineField, type Written } from './content.ts'
import type { Checked, OpenState } from './open.ts'
import { isAllOfIt } from './received.ts'

/** The `id` of a field in the page. */
export const at = {
  customer: 'customer',
  date: 'date',
  series: 'series',
  newLine: 'new-line',
  received: 'received',
  /** The notice of a company that stopped, when this may already be out. */
  stopped: 'stopped',
  /** What two people changed, and one has to choose. */
  conflict: 'conflict',
  /** The form of whoever only gave the NIF, to add what an invoice for an activity needs. */
  activity: 'customer-activity',
  line: (field: LinePlace, key: string) => `${field}-${key}`,
}
export type LinePlace = 'description' | 'quantity' | 'price' | 'vat' | 'exemption' | 'actions'

export type Found = {
  at: string
  text: string
  /** Nothing is there yet. It only shows after the person asks to review. */
  isMissing: boolean
}

/** What the person has to look at. It doesn't keep them from issuing. */
export type Odd = { at: string; text: string; doubt: Doubt | null; code: FieldProblem['code'] | null }

type LineRule = { place: LinePlace; name: 'quantity' | 'price' | 'discount' | 'vat' | 'exemption' | 'description' | 'product'; of: LineField[] }

const RULES: Record<string, LineRule> = {
  quantity: { place: 'quantity', name: 'quantity', of: ['quantity'] },
  unit_price: { place: 'price', name: 'price', of: ['unit_price', 'quantity'] },
  // It's next to the price, and all that these screens do with it is take it out.
  discount_percent: { place: 'price', name: 'discount', of: ['discount_percent', 'unit_price', 'quantity'] },
  vat_category: { place: 'vat', name: 'vat', of: ['vat_category', 'vat_percent', 'tax_region'] },
  vat_percent: { place: 'vat', name: 'vat', of: ['vat_category', 'vat_percent', 'tax_region'] },
  tax_region: { place: 'vat', name: 'vat', of: ['tax_region'] },
  exemption_code: { place: 'exemption', name: 'exemption', of: ['exemption_code', 'vat_category'] },
  product_id: { place: 'description', name: 'product', of: ['product_id'] },
}
/** It can be about the region, the kind or the rate, and changing any of them is an answer. */
const RATE: LineRule = { place: 'vat', name: 'vat', of: ['vat_category', 'vat_percent', 'tax_region'] }
const OTHER: LineRule = { place: 'description', name: 'description', of: ['description', 'product_id'] }

const CUSTOMER_FIELDS: Record<string, string> = {
  nif: t.draft.customerForm.nif,
  name: t.draft.customerForm.name,
  address: t.draft.customerForm.address,
  city: t.draft.customerForm.city,
  postal_code: t.draft.customerForm.postalCode,
  country: t.draft.customerForm.country,
}

type Place = { at: string; text: string }

/** `null` if the person already changed what this is about. */
function placeOf(problem: FieldProblem, checked: Checked, now: SaveDraft, written: Written): Place | null {
  const { line, field, code, detail, pointer } = problem
  const { missing } = t.problem
  if (/^\/(payments|withholdings|waives_withholding)/.test(pointer) || code === 'only_in_invoice_receipts') {
    // The days of the lines count too: they have to be the ones of the payment.
    const isSame = isSameReceived(checked.content, now) && checked.content.date === now.date && JSON.stringify(checked.content.lines) === JSON.stringify(now.lines)
    return isSame ? { at: at.received, text: detail } : null
  }
  if (line !== null) {
    const key = checked.keys[line - 1]
    const index = written.lines.findIndex((it) => it.key === key)
    const before = checked.content.lines[line - 1]
    const after = now.lines[index]
    if (key === undefined || !before || !after) return null
    const rule = code === 'unusual_vat_rate' ? RATE : (RULES[field ?? ''] ?? OTHER)
    if (!rule.of.every((it) => isSameIn(it, before, after))) return null
    const number = index + 1
    const text =
      code === 'required' && rule.name !== 'description' && rule.name !== 'discount'
        ? missing[rule.name](number)
        : code === 'too_precise' && rule.name === 'discount'
          ? t.problem.longDiscount(number)
          : t.problem.inLine(number, rule.name === 'product' ? null : rule.name, detail)
    return { at: at.line(rule.place, key), text }
  }
  if (field?.startsWith('customer')) {
    if (!isSameCustomer(checked.customer, written.customer)) return null
    const part = CUSTOMER_FIELDS[field.split('.')[1] ?? '']
    if (code === 'required' && !part) return { at: at.customer, text: missing.customer }
    const saysIt = code === 'customer_without_nif' || code === 'customer_without_address' || code === 'nif_check_digit'
    return { at: at.customer, text: part && !saysIt ? `${part}: ${detail}` : detail }
  }
  if (field === 'date') return checked.content.date === now.date ? { at: at.date, text: detail } : null
  if (field === 'series_id') return checked.content.series_id === now.series_id ? { at: at.series, text: detail } : null
  if (field === 'lines' && code === 'required') return now.lines.length === 0 ? { at: at.newLine, text: missing.lines } : null
  return { at: at.newLine, text: detail }
}

/** Of how it was paid, what only this page knows: a part of the total never goes in the draft, and what is half written goes as nothing. */
export function unsaidOf({ received, wrongReceived }: Written, gross: Decimal | null, asksReceived: boolean, asksSeries: boolean): Found | null {
  const [first] = wrongReceived
  if (first) return { at: at.received, text: t.receive.wrong[first.why], isMissing: first.why === 'empty' || first.why === 'choose' || first.why === 'sure' }
  if (asksReceived && received === null) return { at: at.received, text: t.received.missing, isMissing: true }
  if (asksSeries) return { at: at.series, text: t.received.whichSeries, isMissing: false }
  if (received?.is === 'part' && isAllOfIt(received.amount, gross)) return { at: at.received, text: t.received.isAll, isMissing: false }
  return null
}

/** The page says it better: what isn't understood goes to the server as nothing. */
const isSaidHere = ({ code, pointer }: FieldProblem, { wrongReceived }: Written, asksSeries: boolean): boolean => {
  if (code !== 'required') return false
  // They did say how it was paid. What is missing is the series of an invoice.
  if (asksSeries && pointer === '/payments') return true
  return wrongReceived.some((it) => pointer.startsWith(`/${it.at.split('/').slice(0, 2).join('/')}/`))
}

/** What is wrong, in the order of the page. */
export function problemsOf(state: Pick<OpenState, 'checked' | 'written' | 'saving' | 'revision'> & Partial<Pick<OpenState, 'asksReceived' | 'asksSeries' | 'mayBeOut'>>): Found[] {
  const { checked, written, saving, revision } = state
  const now = contentOf(written)
  const found: Found[] = []
  const add = (it: Found) => {
    // The first one says it better: what isn't a number goes to the server as nothing. How it was paid has many fields in the same place,
    // and with a wrong day the amounts can be wrong too.
    if (!found.some((other) => other.at === it.at && (it.at !== at.received || other.text === it.text))) found.push(it)
  }
  written.lines.forEach((line, index) => {
    for (const [field, places] of [['quantity', QUANTITY_PLACES], ['price', PRICE_PLACES]] as const) {
      const it = readNumber(line[field], places)
      if (it.is === 'wrong') {
        add({ at: at.line(field, line.key), text: t.problem.inLine(index + 1, field, t.problem.number[it.why]), isMissing: false })
      }
    }
  })
  const unsaid = unsaidOf(written, checked?.check.totals?.gross ?? null, state.asksReceived === true, state.asksSeries === true)
  if (unsaid) add(unsaid)
  // Nothing got to the server yet, so it can't say it.
  if (revision === null && written.customer.is === 'missing') add({ at: at.customer, text: t.problem.missing.customer, isMissing: true })
  if (revision === null && written.lines.length === 0) add({ at: at.newLine, text: t.problem.missing.lines, isMissing: true })
  const refused = saving.is === 'refused' ? saving.problem.errors : []
  const sent: Checked = { check: null as never, keys: written.lines.map((it) => it.key), content: now, customer: written.customer }
  for (const [problems, about] of [[refused, sent], [checked?.check.problems ?? [], checked]] as const) {
    for (const problem of problems) {
      if (isSaidHere(problem, written, state.asksSeries === true)) continue
      // What the server says tells where else to issue, and that is only for what can't have gone out.
      const isUnsure = problem.code === 'company_stopped' && state.mayBeOut === true
      const place = isUnsure ? { at: at.stopped, text: t.review.stoppedBut.invoice } : about && placeOf(problem, about, now, written)
      if (place) add({ ...place, isMissing: problem.code === 'required' })
    }
  }
  return inOrder(found, written)
}

const LINE_ORDER: LinePlace[] = ['description', 'quantity', 'price', 'vat', 'exemption', 'actions']

function inOrder<It extends { at: string }>(all: It[], written: Written): It[] {
  const rank = ({ at: place }: It) => {
    if (place === at.customer) return -1
    const [field = '', key] = place.split('-')
    const line = written.lines.findIndex((it) => it.key === key)
    return line < 0 ? 1e6 : line * 10 + LINE_ORDER.indexOf(field as LinePlace)
  }
  return all.map((it) => [rank(it), it] as const).sort((a, b) => a[0] - b[0]).map(([, it]) => it)
}

/**
 * That the customer has no name. It's in every invoice of theirs, so it shows below them and isn't one of the things to look at:
 * whoever always saw one there would stop reading the others.
 */
export function namelessOf({ checked, written }: Pick<OpenState, 'checked' | 'written'>): string | null {
  const warning = checked?.check.warnings.find((it) => it.code === 'customer_without_name')
  return warning && isSameCustomer(checked!.customer, written.customer) ? warning.detail : null
}

/** The warnings of the server, and what comes from comparing with the last invoice. */
export function oddsOf(state: Pick<OpenState, 'checked' | 'written'>, doubts: readonly Doubt[]): Odd[] {
  const { checked, written } = state
  const now = contentOf(written)
  /** Whoever always gives the same sample would stop reading it, and the others too. */
  const free = new Set<string | null>()
  const fromServer = (checked?.check.warnings ?? []).flatMap((problem): Odd[] => {
    if (problem.code === 'customer_without_name') return []
    const place = checked && placeOf(problem, checked, now, written)
    if (!place) return []
    if (problem.code === 'free_line' && problem.line !== null) {
      const product = checked.content.lines[problem.line - 1]?.product_id ?? null
      if (free.has(product)) return []
      free.add(product)
    }
    const text = problem.code === 'future_date' ? t.problem.futureDate(checked.check.date) : place.text
    return [{ at: place.at, text, doubt: null, code: problem.code }]
  })
  const compared = doubts.map((doubt): Odd => ({
    at: doubt.is === 'repeated' ? at.customer : at.line(doubt.field, doubt.key),
    text: t.doubt.text(doubt),
    doubt,
    code: null,
  }))
  // The same sale twice is the worst of all, so it comes first.
  const first = compared.filter((it) => it.doubt?.is === 'repeated')
  return [...first, ...inOrder([...fromServer, ...compared.filter((it) => !first.includes(it))], written)]
}

/** What each line is worth, by its key. A line that changed since the server said it has no value. */
export function netsOf({ checked, written }: Pick<OpenState, 'checked' | 'written'>): Map<string, Decimal> {
  const nets = new Map<string, Decimal>()
  if (!checked) return nets
  const now = contentOf(written).lines
  written.lines.forEach(({ key }, index) => {
    const before = checked.keys.indexOf(key)
    const net = checked.check.lines[before]?.net
    const [then, line] = [checked.content.lines[before], now[index]]
    if (net != null && then && line && isSameLine(then, line)) nets.set(key, net)
  })
  return nets
}
