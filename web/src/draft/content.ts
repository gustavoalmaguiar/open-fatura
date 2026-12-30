// SPDX-License-Identifier: AGPL-3.0-or-later
// What someone is writing in an invoice, and what goes to the server. A draft can have a number that nobody
// understands yet: it stays in the field, and the server gets nothing in that place until it's right.
import type {
  Customer, CustomerChoice, Day, Decimal, DocumentLine, Draft, DraftLine, PaymentMechanism, Product, SaveDraft, SaveDraftLine,
  VatCategory, WithholdingKind,
} from '../contract/types.ts'
import { isSameAmount, readNumber, withCents } from '../numbers.ts'
import type { Wrong } from '../receive/content.ts'
import { hasPayment, isOnlyHere, NOT_PAID, receivedFrom, type Paid, type Received } from './received.ts'

/** What nobody here may lose, even if these screens don't let people change it: a discount, for example. */
type Kept = Pick<SaveDraftLine, 'discount_percent' | 'tax_region' | 'vat_percent' | 'exemption_code' | 'tax_point_date'>

export type Line = Kept & {
  /** Only for this page, to know which one it is after others come or go. */
  key: string
  product: Pick<Product, 'id' | 'description' | 'unit'> | null
  /** As it will be in the document. */
  description: string
  /** As people write them. */
  quantity: string
  price: string
  vat_category: VatCategory | null
}

export type WrittenCustomer = { is: 'missing' } | { is: 'final_consumer' } | { is: 'record'; customer: Customer }

export type Written = {
  series_id: string
  /** `null` for the day in which it's issued. */
  date: Day | null
  customer: WrittenCustomer
  lines: readonly Line[]
  /** What goes to the server of `received`. */
  paid: Paid
  /** How they say that they were paid. `null` until someone answers, and nobody answers for them. */
  received: Received | null
  /** What is still to be written in it. */
  wrongReceived: readonly Wrong[]
  /** The series that it had before the answer changed it. */
  seriesBefore: string | null
}

// The server is who decides. This only keeps out what is certainly a slip of the finger.
export const PRICE_PLACES = 6
export const QUANTITY_PLACES = 6

/** What a document has in the place of a NIF, if the customer didn't give it. */
export const NO_NIF = '999999990'

let lastKey = 0
export const newKey = (): string => `${++lastKey}`

export const emptyDraft = (series_id: string): Written => ({
  series_id, date: null, customer: { is: 'missing' }, lines: [], paid: NOT_PAID, received: null, wrongReceived: [], seriesBefore: null,
})

const MECHANISMS = [
  'CC', 'CD', 'CH', 'CI', 'CO', 'CS', 'DE', 'LC', 'MB', 'NU', 'OU', 'PR', 'TB', 'TR',
] as const satisfies readonly PaymentMechanism[]
const KINDS = ['IRS', 'IRC', 'IS'] as const satisfies readonly WithholdingKind[]

const VAT = ['ISE', 'RED', 'INT', 'NOR', 'NS'] as const satisfies readonly VatCategory[]

/** An amount in the field, as people write it. */
export const inField = (amount: Decimal, places: number): string => withCents(amount, places).replace('.', ',')

function lineOf(line: DraftLine): Line {
  return {
    key: newKey(),
    product: line.product,
    description: line.description ?? line.product?.description ?? '',
    quantity: line.quantity === null ? '' : inField(line.quantity, 0),
    price: line.unit_price === null ? '' : inField(line.unit_price, 2),
    discount_percent: line.discount_percent,
    tax_region: line.tax_region,
    vat_category: VAT.find((it) => it === line.vat_category) ?? null,
    vat_percent: line.vat_percent,
    exemption_code: line.exemption_code,
    tax_point_date: line.tax_point_date,
  }
}

export function writtenFrom(draft: Draft): Written {
  const { series_id, date, customer, customer_missing, lines, payments, withholdings, waives_withholding } = draft
  const paid: Paid = {
    // If another program wrote a code that nobody here knows, the server answers that it's missing.
    payments: payments.map((it) => ({ ...it, mechanism: MECHANISMS.find((code) => code === it.mechanism) ?? null })),
    withholdings: withholdings.map((it) => ({ ...it, kind: KINDS.find((code) => code === it.kind) ?? null })),
    waives_withholding,
  }
  return {
    series_id,
    date,
    customer: customer ? { is: 'record', customer } : { is: customer_missing ? 'missing' : 'final_consumer' },
    lines: lines.map(lineOf),
    paid,
    received: receivedFrom(paid),
    wrongReceived: [],
    seriesBefore: null,
  }
}

/** To repeat a line of an invoice. The day in which it was delivered was another one. */
export function repeated(line: DocumentLine, description = line.description): Line {
  return {
    key: newKey(),
    product: { id: line.product_id, description: line.description, unit: line.unit },
    description,
    quantity: inField(line.quantity, 0),
    price: inField(line.unit_price, 2),
    discount_percent: line.discount_percent,
    tax_region: line.tax_region,
    vat_category: line.vat_category,
    vat_percent: line.vat_percent,
    // The reason is something that a person says each time.
    exemption_code: null,
    tax_point_date: null,
  }
}

const amount = (text: string, places: number): Decimal | null => {
  const it = readNumber(text, places)
  return it.is === 'number' ? it.value : null
}

/** What the server saves. What isn't understood goes as nothing, and the screen says so. */
export function contentOf({ series_id, date, customer, lines, paid }: Written): SaveDraft {
  const choice: CustomerChoice = customer.is === 'record' ? { record: customer.customer.id } : customer.is
  return {
    series_id,
    date,
    customer: choice,
    lines: lines.map((line) => ({
      product_id: line.product?.id ?? null,
      // Always what the person sees. If the record changes later, this line doesn't change by itself.
      description: line.description.trim() === '' ? null : line.description.trim(),
      quantity: amount(line.quantity, QUANTITY_PLACES),
      unit_price: amount(line.price, PRICE_PLACES),
      discount_percent: line.discount_percent,
      tax_region: line.tax_region,
      vat_category: line.vat_category,
      vat_percent: line.vat_percent,
      exemption_code: line.exemption_code,
      tax_point_date: line.tax_point_date,
      // These screens don't keep who filled in a value yet.
      proposed: null,
    })),
    ...paid,
  }
}

/** Also what is in the record. */
export const isSameCustomer = (a: WrittenCustomer, b: WrittenCustomer): boolean => a === b || JSON.stringify(a) === JSON.stringify(b)

const isSameChoice = (a: CustomerChoice, b: CustomerChoice) =>
  typeof a === 'object' && typeof b === 'object' ? a.record === b.record : a === b

/** What someone sees in a line. Who filled it in isn't. */
export type LineField = Exclude<keyof SaveDraftLine, 'proposed'>

/** Each field of a line, and whether it's an amount: `40` and `40.00` are the same. */
const IS_AMOUNT: Record<LineField, boolean> = {
  product_id: false,
  description: false,
  quantity: true,
  unit_price: true,
  discount_percent: true,
  tax_region: false,
  vat_category: false,
  vat_percent: true,
  exemption_code: false,
  tax_point_date: false,
}

export const isSameIn = (field: LineField, a: SaveDraftLine, b: SaveDraftLine): boolean =>
  IS_AMOUNT[field] ? isSameAmount(a[field], b[field]) : a[field] === b[field]

export const isSameLine = (a: SaveDraftLine, b: SaveDraftLine): boolean =>
  (Object.keys(IS_AMOUNT) as LineField[]).every((field) => isSameIn(field, a, b))

/** What can be of one person or of the other. The lines are one thing, or a line that nobody wrote could come out. */
export const FIELDS = ['series_id', 'date', 'customer', 'lines'] as const
export type Field = (typeof FIELDS)[number]

const isSameField: { [F in Field]: (a: SaveDraft[F], b: SaveDraft[F]) => boolean } = {
  series_id: (a, b) => a === b,
  date: (a, b) => a === b,
  customer: isSameChoice,
  lines: (a, b) => a.length === b.length && a.every((it, i) => isSameLine(it, b[i] as SaveDraftLine)),
}

/** How it was paid goes with the series: one without the other can't be issued. */
const isSame = <F extends Field>(field: F, a: SaveDraft, b: SaveDraft): boolean => isSameField[field](a[field], b[field]) && (field !== 'series_id' || isSameReceived(a, b))

export const isSameReceived = (a: SaveDraft, b: SaveDraft): boolean => {
  // The server gives `60` back as `60.00`.
  const same = <It extends { amount: Decimal | null }>(all: readonly It[], others: readonly It[]) =>
    all.length === others.length && all.every((it, i) => {
      const other = others[i] as It
      return (Object.keys(it) as (keyof It)[]).every((key) => (key === 'amount' ? isSameAmount(it.amount, other.amount) : it[key] === other[key]))
    })
  return same(a.payments, b.payments) && same(a.withholdings, b.withholdings) && a.waives_withholding === b.waives_withholding
}

export const isSameContent = (a: SaveDraft, b: SaveDraft): boolean => FIELDS.every((field) => isSame(field, a, b))

/**
 * Of whom each field is, after someone else saved the same draft (docs/contrato.md): `read` is what this person
 * had read, `mine` is what they wrote, and `theirs` is what is there now. If only one of them changed it, it's
 * theirs. If both did, and don't say the same, the person chooses. `received` is what this person said of how it was paid,
 * because `mine` doesn't have all of it.
 */
export function whose(read: SaveDraft, mine: SaveDraft, theirs: SaveDraft, received: Received | null = null): Record<Field, 'mine' | 'theirs' | 'both'> {
  const of = (field: Field) => {
    if (field === 'series_id' && isOnlyHere(received) && hasPayment(theirs) && !isSame(field, read, theirs)) return 'both'
    if (isSame(field, mine, theirs) || isSame(field, read, mine)) return 'theirs'
    return isSame(field, read, theirs) ? 'mine' : 'both'
  }
  return { series_id: of('series_id'), date: of('date'), customer: of('customer'), lines: of('lines') }
}

const receivedOf = ({ received, wrongReceived }: Written) => ({ received, wrongReceived })

/** What only this page knows, such as that nothing came in yet, isn't in what the server sends back. */
const staysHere = (mine: Written, theirs: Written): boolean =>
  isSame('series_id', contentOf(mine), contentOf(theirs)) || (isOnlyHere(mine.received) && !hasPayment(theirs.paid))

/** Each field from where it was decided. What only this page knows, such as a number half written, stays if it's mine. */
export function joined(mine: Written, theirs: Written, choice: Record<Field, 'mine' | 'theirs'>): Written {
  const from = (field: Field) => (choice[field] === 'mine' ? mine : theirs)
  return {
    series_id: from('series_id').series_id,
    date: from('date').date,
    customer: from('customer').customer,
    lines: from('lines').lines,
    paid: from('series_id').paid,
    ...receivedOf(staysHere(mine, theirs) ? mine : from('series_id')),
    seriesBefore: from('series_id').series_id === mine.series_id ? mine.seriesBefore : mine.series_id,
  }
}

export const plain = (text: string) => text.normalize('NFD').replace(/\p{M}/gu, '').toLowerCase().replace(/[^\p{L}\p{N}]+/gu, ' ').trim()
