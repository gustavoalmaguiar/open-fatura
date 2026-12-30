// SPDX-License-Identifier: AGPL-3.0-or-later
// What someone writes about a payment, and what goes to the server. Nothing is added up here: the server says what each
// invoice settles and what is still missing.
import { withholdingLaws } from '../contract/codes.ts'
import type { Company, Day, Decimal, PaymentMechanism, ReceiptCheck, ReceiptContent } from '../contract/types.ts'
import { readDay } from '../days.ts'
import { isLess, isSameAmount, readNumber, units } from '../numbers.ts'

export type Law = (typeof withholdingLaws)[number]['name']
/** `saysAmount` if it says how much even alone, because it was one of several and nobody knows what the others paid. */
export type Paid = { key: string; how: PaymentMechanism | null; amount: string; day: string; saysAmount: boolean }
/** `other` when none of ours fits. In stamp duty there is no law to choose, but an item of its table: the one that we know, or another. */
export type Reason = Law | 'insurance' | 'stamp' | 'other'
/** The item for mediating insurance, except of life (Código do Imposto do Selo, Tabela Geral). */
export const INSURANCE = '22.2'
/** `words` has the article of `other`, and `item` the code of `stamp`, where a comma is a dot written by a hand used to amounts. `isSure` answers `needsSure`. */
/** `document` is empty until someone says which one, if there are several. `lawThen` is the one that the amount is of. */
export type Kept = { key: string; document: string; amount: string; law: Reason | null; lawThen: Reason | null; words: string; item: string; isSure: boolean }
export type Written = {
  lines: { document: string; received: string }[]
  payments: Paid[]
  /** `null` until someone answers. It's only asked if less came in than what is missing, and then nothing goes out without it. */
  withheld: 'no' | 'yes' | 'waived' | null
  /** What `withheld` was said about, as `lessIn` gives it. */
  about: string
  /** With `yes`: another part had no withholding because of the waiver. */
  alsoWaived: boolean
  kept: Kept[]
}

export type WrongWhy = 'empty' | 'not_a_number' | 'too_many_places' | 'too_big' | 'day' | 'choose' | 'sure'
/** Where it is, in the words of the pointers of the server: `lines/0/received`. */
export type Wrong = { at: string; why: WrongWhy }

/** What the first digit of the NIF says (Decreto-Lei n.º 14/2013, article 4(2)). It doesn't prove everything. */
export const isPerson = ({ nif }: Pick<Company, 'nif'>): boolean => /^[1-4]/.test(nif)

/** Who has to give a receipt even if nobody asks (docs/fontes-da-lei.md). With another first digit nobody knows, so both are said. */
export const dutyOf = ({ nif }: Pick<Company, 'nif'>): 'person' | 'company' | 'both' => (/^[1-3]/.test(nif) || /^45/.test(nif) ? 'person' : /^5/.test(nif) ? 'company' : 'both')

const kindOf = (company: Pick<Company, 'nif'>): 'IRS' | 'IRC' => (isPerson(company) ? 'IRS' : 'IRC')
/**
 * The waiver is of who pays the IRS and lives here: people, and the ones that begin with 7, such as an inheritance that wasn't
 * divided yet (Decreto-Lei n.º 14/2013, article 16, and Código do IRS, article 19). `45` is of who lives abroad.
 */
export const canWaive = ({ nif }: Pick<Company, 'nif'>): boolean => /^([1-37]|4(?!5))/.test(nif)

/** The ones of who receives come first, and the others are never hidden. */
export const lawsOf = (company: Pick<Company, 'nif'>) => {
  const kinds = isPerson(company) ? (['IRS', 'IRC'] as const) : (['IRC', 'IRS'] as const)
  return kinds.map((kind) => ({ kind, laws: withholdingLaws.filter((it) => it.kind === kind) }))
}
/** A company that chooses a law of people is almost always wrong (docs/duvidas-at.md, 5.19). */
export const needsSure = (company: Pick<Company, 'nif'>, law: Kept['law']): boolean =>
  !isPerson(company) && withholdingLaws.some((it) => it.name === law && it.kind === 'IRS')

const CENTS = 2
/** The longest that SAF-T takes (Portaria n.º 302/2016, annex I, 4.4.4.16.2). */
export const LONGEST_LAW = 60

const isZero = (text: string): boolean => {
  const read = readNumber(text, CENTS)
  return read.is === 'number' && isSameAmount(read.value, '0')
}

/** `owedOf` is `null` for whoever keeps no tax, such as a final consumer, and then nobody asks why less came in. */
type Around = { series: string; today: Day; company: Pick<Company, 'nif'>; owedOf: ((document: string) => Decimal) | null }

/** What the server reads of one request, less what issuing adds to checking (docs/contrato.md). */
const MOST_BYTES = 64 * 1024 - 1024

type Read = {
  /** `null` if something is missing, and then `wrong` says where. */
  content: ReceiptContent | null
  wrong: Wrong[]
  /** Also while something is missing, so that nobody fills it all in before hearing it. */
  isTooLong: boolean
}

export function contentOf(written: Written, around: Around): Read {
  const { withholdings: _, ...read } = readAll(written, around)
  return read
}

/** Also what was withheld, while something else is missing. */
export function readAll(written: Written, { series, today, company, owedOf }: Around): Read & { withholdings: ReceiptContent['withholdings'] } {
  const wrong: Wrong[] = []
  const amount = (text: string, at: string): Decimal => {
    const read = readNumber(text, CENTS)
    if (read.is === 'number') return read.value
    wrong.push({ at, why: read.is === 'empty' ? 'empty' : read.why })
    return '0'
  }
  const lines = written.lines.map((it, i) => ({ document_id: it.document, received: amount(it.received, `lines/${i}/received`) }))
  // Nothing came in, so there is no way in which it did. With an amount written in one of them it goes, and the server says that they
  // don't match: nobody's words are left out in silence.
  const hasPaid = written.payments.some((it) => it.amount.trim() !== '' && !isZero(it.amount))
  const less = owedOf ? lessIn(written, owedOf) : ''
  const withheld = saidOf(written, less)
  const isOnlyKept = withheld === 'yes' && wrong.length === 0 && !hasPaid && lines.every((it) => isSameAmount(it.received, '0'))
  const payments = (isOnlyKept ? [] : written.payments).map((it, i, all) => {
    const day = readDay(it.day, today)
    if (it.how === null) wrong.push({ at: `payments/${i}/mechanism`, why: 'choose' })
    if (day === null) wrong.push({ at: `payments/${i}/date`, why: it.day.trim() === '' ? 'empty' : 'day' })
    // With only one, the server says how much it is.
    return { mechanism: it.how ?? 'OU', amount: all.length === 1 && !it.saysAmount ? null : amount(it.amount, `payments/${i}/amount`), date: day ?? today }
  })
  if (withheld === null && less !== '') wrong.push({ at: 'withheld', why: 'choose' })
  const withholdings = (withheld === 'yes' ? written.kept : []).map((it, i) => {
    const law = withholdingLaws.find(({ name }) => name === it.law)
    const isStamp = it.law === 'insurance' || it.law === 'stamp'
    const words = it.law === 'insurance' ? INSURANCE : (it.law === 'stamp' ? it.item.replaceAll(',', '.') : it.words).trim()
    const [only, ...others] = lines
    const document = only && others.length === 0 ? only.document_id : it.document
    if (!lines.some((line) => line.document_id === document)) wrong.push({ at: `withholdings/${i}/document`, why: 'choose' })
    if (it.law === null) wrong.push({ at: `withholdings/${i}/law`, why: 'choose' })
    if ((it.law === 'other' || it.law === 'stamp') && words === '') wrong.push({ at: `withholdings/${i}/description`, why: 'empty' })
    if (needsSure(company, it.law) && !it.isSure) wrong.push({ at: `withholdings/${i}/sure`, why: 'sure' })
    const kept = amount(it.amount, `withholdings/${i}/amount`)
    return { document_id: document, kind: law?.kind ?? (isStamp ? ('IS' as const) : kindOf(company)), description: law?.description ?? words, amount: kept }
  })
  const content: ReceiptContent = {
    series_id: series, date: null, lines, payments, withholdings, waives_withholding: withheld === 'waived' || (withheld === 'yes' && written.alsoWaived), seen: null, confirmed: [],
  }
  const isTooLong = new TextEncoder().encode(JSON.stringify(content)).length > MOST_BYTES
  return { content: wrong.length === 0 && !isTooLong ? content : null, wrong, withholdings, isTooLong }
}

/** What goes out is what the check showed: its day, its amounts and what was still missing. */
export function toIssue(content: ReceiptContent, check: ReceiptCheck, confirmed: ReceiptContent['confirmed']): ReceiptContent | null {
  const { date, totals, fingerprint } = check
  if (date === null || totals === null || check.problems.length > 0) return null
  const payments = content.payments.map((it) => ({ ...it, amount: it.amount ?? totals.received }))
  return { ...content, date, payments, seen: fingerprint, confirmed }
}

/** `/lines/0/received` in the words of `Wrong`. The law and its text are one field here. */
export const placeOf = (pointer: string): string => pointer.replace(/^\//, '')

/**
 * Without one of the ways of paying. What came in that way never moves to another one: with one document it's what the others
 * say, and with several the amounts stay, and the server says that they don't add up until someone decides whose it was.
 */
export function withoutPayment(written: Written, key: string): Pick<Written, 'lines' | 'payments'> {
  const { lines } = written
  const payments = written.payments.filter((it) => it.key !== key)
  const [last, ...more] = payments
  if (!last || more.length > 0 || last.amount.trim() === '') return { lines, payments }
  if (lines.length > 1) return { lines, payments: [{ ...last, saysAmount: true }] }
  return { lines: lines.map((it) => ({ ...it, received: last.amount })), payments: [{ ...last, amount: '', saysAmount: false }] }
}

export const newPaid = (day: string): Paid => ({ key: crypto.randomUUID(), how: null, amount: '', day, saysAmount: false })
/** With several documents, only who received knows of which one it was. */
export const newKept = (): Kept => ({ key: crypto.randomUUID(), document: '', amount: '', law: null, lawThen: null, words: '', item: '', isSure: false })

/** Without some of the documents, nor what was withheld of them. Whoever said that there was tax still has to say how much. */
export function withoutDocuments(written: Written, out: readonly string[]): Pick<Written, 'lines' | 'kept'> {
  const kept = written.kept.filter((it) => !out.includes(it.document))
  return { lines: written.lines.filter((it) => !out.includes(it.document)), kept: written.withheld === 'yes' && kept.length === 0 ? [newKept()] : kept }
}

/**
 * The documents where less came in than what is missing, with both amounts: it's what the question about the tax is about, and
 * it's empty if there is none. Nothing is worked out: only which one is bigger.
 */
export const lessIn = ({ lines }: Pick<Written, 'lines'>, owedOf: (document: string) => Decimal): string =>
  lines
    .flatMap((it) => {
      const read = readNumber(it.received, CENTS)
      const owed = owedOf(it.document)
      return read.is === 'number' && isLess(read.value, owed) ? [`${it.document} ${units(read.value)} of ${units(owed)}`] : []
    })
    .join(', ')

/**
 * What they said of the tax, for what is there now. It was about those amounts, and of others nobody said anything. Only whoever
 * has the waiver still has it when it all came in, and the receipt has to say so.
 */
export const saidOf = ({ withheld, about }: Pick<Written, 'withheld' | 'about'>, less: string): Written['withheld'] =>
  about === less || (withheld === 'waived' && less === '') ? withheld : null

/** What someone saw of a document. `receipts` has their identifiers, or `null` if nobody looked. */
export type Seen = { outstanding: Decimal; receipts: readonly string[] | null }

/**
 * Whether it changed since then. The receipts are compared one by one, and not by what they add up to: one that was cancelled and
 * made again is another one, also with the same amount.
 */
export function isOther(before: Seen, now: Seen): boolean {
  const [old, all] = [before.receipts, now.receipts]
  return !isSameAmount(before.outstanding, now.outstanding) || (old !== null && all !== null && (old.length !== all.length || old.some((it) => !all.includes(it))))
}

/** Why someone has to say that they saw the receipts of a document before anything goes out. */
export type Ask = 'changed' | 'same'
/**
 * The one rule against two receipts of the same money, for each document of a payment and however it got there: from the start, added,
 * or back again. What it already has always shows. If it changed since they began, or if one of its receipts is of the same amount,
 * whatever its day, it may be the same money. `isRepeated` is what the server says.
 */
export function whyAsk(it: { hasChanged: boolean; isRepeated: boolean; receipts: readonly Decimal[]; amounts: readonly (Decimal | null)[] }): Ask | null {
  if (it.hasChanged) return 'changed'
  return it.isRepeated || it.receipts.some((one) => it.amounts.some((other) => other !== null && isSameAmount(one, other))) ? 'same' : null
}
/** What was written as an amount, or `null` while it isn't one. */
export const amountIn = (text: string): Decimal | null => {
  const read = readNumber(text, CENTS)
  return read.is === 'number' ? read.value : null
}
