// SPDX-License-Identifier: AGPL-3.0-or-later
// The answer to "Como recebeu?", the last thing that is asked of a sale. Only what was all received goes in the draft: an invoice takes
// no payments, so a part of it stays in this page, for the receipt that comes next (docs/contrato.md, "O que já se recebeu vai no
// rascunho"). The server says how much there is to receive, and nothing is added up here.
import { withholdingLaws } from '../contract/codes.ts'
import type { Company, Day, Decimal, PaymentMechanism, SaveDraft, Series } from '../contract/types.ts'
import { readDay, writeDay } from '../days.ts'
import { isLess, isSameAmount, readNumber, withCents } from '../numbers.ts'
import { INSURANCE, readAll, type Kept, type Wrong } from '../receive/content.ts'

/** What was already received, as the server keeps it. */
export type Paid = Pick<SaveDraft, 'payments' | 'withholdings' | 'waives_withholding'>
export const NOT_PAID: Paid = { payments: [], withholdings: [], waives_withholding: false }

/** The ones that people use at a counter. The others are one step away, so that nobody reads fourteen. What has no name in the list has the code of MB WAY. */
export const COMMON = ['NU', 'OU', 'CD', 'CC', 'TB'] as const satisfies readonly PaymentMechanism[]
export const RARE = ['MB', 'CH', 'CO', 'TR', 'DE', 'CS', 'LC', 'CI', 'PR', 'OU'] as const satisfies readonly PaymentMechanism[]

/** One way of paying. Alone and without an amount, it's all that there is to receive. Without a day, it's the one of the document. */
export type Way = { key: string; how: PaymentMechanism | null; /** They chose another one, and still didn't say which. */ isRare: boolean; amount: string; day: string }
export type Whole = { is: 'all'; ways: Way[]; /** With `no` the question stays where it was: whoever answered it with the keyboard is still there. */ withheld: 'no' | 'yes' | 'waived' | null; alsoWaived: boolean; kept: Kept[] }
export type Received = { is: 'not_yet' } | { is: 'part'; amount: string } | Whole

export const newWay = (how: PaymentMechanism | null, isRare = false): Way => ({ key: crypto.randomUUID(), how, isRare, amount: '', day: '' })

const CENTS = 2
const inEuros = (amount: Decimal) => withCents(amount, CENTS).replace('.', ',')

/** What a draft that was already saved says. Of an invoice it says nothing, so whoever comes back to it answers again. */
export function receivedFrom({ payments, withholdings, waives_withholding }: Paid): Received | null {
  if (payments.length === 0 && withholdings.length === 0) return null
  return {
    is: 'all',
    ways: payments.map((it) => ({
      // `OU` is MB WAY and also what has no code of its own, and the draft doesn't say which. The name that it has in the list serves both.
      key: crypto.randomUUID(), how: it.mechanism, isRare: it.mechanism === 'OU' || !COMMON.some((code) => code === it.mechanism),
      amount: it.amount === null ? '' : inEuros(it.amount), day: it.date === null ? '' : writeDay(it.date),
    })),
    withheld: withholdings.length > 0 ? 'yes' : waives_withholding ? 'waived' : null,
    alsoWaived: withholdings.length > 0 && waives_withholding,
    kept: withholdings.map((it): Kept => {
      const law = withholdingLaws.find((one) => one.kind === it.kind && one.description === it.description)?.name
      const isStamp = it.kind === 'IS'
      const reason = law ?? (isStamp ? (it.description === INSURANCE ? 'insurance' : 'stamp') : 'other')
      return {
        key: crypto.randomUUID(), document: '', amount: it.amount === null ? '' : inEuros(it.amount), law: reason, lawThen: reason,
        words: isStamp ? '' : (it.description ?? ''), item: isStamp ? (it.description ?? '') : '',
        // Whoever saved it already said so.
        isSure: true,
      }
    }),
  }
}

type Around = { today: Day; company: Pick<Company, 'nif'> }

/** What goes in the draft, and what is still to be written, in the words of the pointers of the server. */
export function paidOf(received: Received | null, { today, company }: Around): { paid: Paid; wrong: Wrong[] } {
  const wrong: Wrong[] = []
  const amountOf = (text: string, at: string): Decimal | null => {
    const read = readNumber(text, CENTS)
    if (read.is === 'number') return read.value
    wrong.push({ at, why: read.is === 'empty' ? 'empty' : read.why })
    return null
  }
  if (received?.is === 'part') {
    const amount = amountOf(received.amount, 'part')
    if (amount !== null && isSameAmount(amount, '0')) wrong.push({ at: 'part', why: 'empty' })
  }
  if (received?.is !== 'all') return { paid: NOT_PAID, wrong }
  const { ways, withheld, alsoWaived, kept } = received
  const payments = ways.map((it, i) => {
    if (it.how === null) wrong.push({ at: `payments/${i}/mechanism`, why: 'choose' })
    const day = it.day === '' ? null : readDay(it.day, today)
    if (it.day !== '' && day === null) wrong.push({ at: `payments/${i}/date`, why: 'day' })
    const isAll = ways.length === 1 && it.amount.trim() === ''
    return { mechanism: it.how, amount: isAll ? null : amountOf(it.amount, `payments/${i}/amount`), date: day }
  })
  // The rules of what is withheld are the ones of a receipt.
  const receipt = readAll(
    { lines: [{ document: 'this', received: '0' }], payments: [], withheld, about: '', alsoWaived, kept },
    { series: '', today, company, owedOf: null },
  )
  wrong.push(...receipt.wrong)
  const read = withheld === 'yes' ? kept.map((it, i) => withheldOf(it, i, receipt.withholdings)) : []
  return { paid: { payments, withholdings: read, waives_withholding: withheld === 'waived' || (withheld === 'yes' && alsoWaived) }, wrong }
}

const withheldOf = (kept: Kept, index: number, all: readonly { kind: 'IRS' | 'IRC' | 'IS'; description: string; amount: Decimal }[]) => {
  const it = all[index]
  // While something is missing it goes as nothing, and the server says that it is.
  const isWritten = readNumber(kept.amount, CENTS).is === 'number'
  return { kind: kept.law === null ? null : (it?.kind ?? null), description: it?.description || null, amount: isWritten ? (it?.amount ?? null) : null }
}

/**
 * Said here, and in no draft: an invoice keeps nothing of how it was paid. So the server can't say that somebody else answered
 * another thing, and this page has to compare them.
 */
export const isOnlyHere = (received: Received | null): boolean => received?.is === 'not_yet' || received?.is === 'part'

export const hasPayment = ({ payments, withholdings }: Paid): boolean => payments.length > 0 || withholdings.length > 0

type Kinds = Record<'series' | 'paidSeries', readonly Pick<Series, 'id' | 'cash_vat'>[]>
/**
 * The series goes with the answer: only what was all received is an invoice-receipt. Another answer goes back to the one `before` it. Only
 * this page knows that one, and the others can have another VAT, in cash accounting. So whoever loaded it again says which one it
 * is, and until then the draft keeps the one of `now` (`OpenState.asksSeries`).
 */
export function seriesFor(received: Received, { now, before }: { now: string; before: string | null }, { series, paidSeries }: Kinds): string {
  const all = received.is === 'all' ? paidSeries : series
  const known = [now, before ?? now].find((id) => all.some((it) => it.id === id))
  if (known !== undefined) return known
  // None of the ones of invoice-receipts is in cash accounting, and what they have is on the screen.
  return (received.is === 'all' || all.length === 1 ? all[0]?.id : undefined) ?? now
}

/**
 * Whether this invoice-receipt takes them out of cash accounting. Without knowing the series that it had, it's enough that the company
 * has one like that.
 */
export const leavesCashVat = (before: string | null, series: Kinds['series']): boolean =>
  series.find((it) => it.id === before)?.cash_vat ?? series.some((it) => it.cash_vat)

export const isWithheld = (received: Received | null): boolean => received?.is === 'all' && received.withheld !== null

/** What came in of an invoice, for its receipt. `null` in any other answer. */
export function partOf(received: Received | null): Decimal | null {
  if (received?.is !== 'part') return null
  const read = readNumber(received.amount, CENTS)
  return read.is === 'number' ? read.value : null
}

/** Whether what they say that is a part is all of it, or more. Nothing is worked out: only which one is bigger. */
export const isAllOfIt = (amount: string, total: Decimal | null): boolean => {
  const read = readNumber(amount, CENTS)
  return read.is === 'number' && total !== null && !isLess(read.value, total)
}
