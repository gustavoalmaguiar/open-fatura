// SPDX-License-Identifier: AGPL-3.0-or-later
// What the law asks of each kind of company, and what someone writes of it (docs/contrato.md, "Dados da empresa").
import type { Activity, ChangeParticulars, CompanyKind, Decimal, Origin, Particulars, Registration } from '../contract/types.ts'
import { inField } from '../draft/content.ts'
import { isSameAmount, readNumber, type ReadNumber } from '../numbers.ts'

/** `if_any` is what nobody misses if it's blank. */
type Asked = 'asked' | 'if_any' | null
type Asks = { registry: Exclude<Asked, null>; capital: Asked; equity: boolean; liquidation: boolean; origin: boolean }

const ALONE: Asks = { registry: 'if_any', capital: null, equity: false, liquidation: false, origin: false }
const REGISTERED: Asks = { registry: 'asked', capital: null, equity: false, liquidation: true, origin: false }
const WITH_CAPITAL: Asks = { ...REGISTERED, capital: 'asked', equity: true }

/** The server refuses what isn't of the kind (`not_of_this_kind`). A new kind doesn't compile until someone says what it has. */
const ASKS: Record<CompanyKind, Asks> = {
  sole_trader: ALONE,
  limited_by_quotas: WITH_CAPITAL,
  limited_by_shares: WITH_CAPITAL,
  general_partnership: REGISTERED,
  limited_partnership: REGISTERED,
  partnership_by_shares: WITH_CAPITAL,
  individual_establishment: REGISTERED,
  cooperative: { ...REGISTERED, capital: 'if_any' },
  foreign_branch: { ...REGISTERED, origin: true },
  other_entity: ALONE,
}
export const KINDS = Object.keys(ASKS) as CompanyKind[]
export const asksOf = (kind: CompanyKind): Asks => ASKS[kind]

/**
 * The law wants these in the invoices of a company. Nobody is kept from issuing without them. The equity doesn't count: a new company has no
 * balance yet, and `null` is also what someone who answered that has.
 */
export function isIncomplete({ kind, registry, capital, origin }: Particulars): boolean {
  if (kind === null) return true
  const asks = asksOf(kind)
  return (asks.registry === 'asked' && registry === null) || (asks.capital === 'asked' && capital === null) || (asks.origin && origin === null)
}

/** The name is the one of a company, for someone who says that they work in their own. The same as `is_odd_kind` in the server. */
export function isOddKind(kind: CompanyKind | null, name: string): boolean {
  const words = name.toLowerCase().split(/[^\p{L}\p{N}]+/u).filter((it) => it !== '')
  const end = words.slice(-2)
  const isLimited = words.some((it) => ['lda', 'limitada', 'unipessoal'].includes(it))
  return kind === 'sole_trader' && (isLimited || end.at(-1) === 'sa' || end.join(' ') === 's a')
}

export type EquityAnswer = 'above' | 'low' | 'unknown'
/** An answer, and the capital that it was about: of another one nobody said anything. */
type About<Answer> = { is: Answer; of: Decimal | null } | null
export type Written = {
  kind: CompanyKind | null
  registry: string
  capital: string
  /** `null` while nobody said it. */
  isAllPaid: About<boolean>
  paidIn: string
  /** `isNew` if someone said it now, and it isn't only what was there. */
  answer: (About<EquityAnswer> & { isNew: boolean }) | null
  equity: string
  inLiquidation: boolean
  origin: Origin
}

const NO_ORIGIN: Origin = { kind: '', seat: '', registry: '', number: '' }

export const writtenFrom = ({ kind, registry, capital, paid_in, equity, in_liquidation, origin }: Particulars): Written => ({
  kind,
  registry: registry ?? '',
  capital: capital === null ? '' : inField(capital, 2),
  isAllPaid: capital === null ? null : { is: paid_in === null, of: capital },
  paidIn: paid_in === null ? '' : inField(paid_in, 2),
  // Whoever is asked and saved a capital without an answer said that they don't know. A cooperative isn't asked.
  answer:
    equity !== null
      ? { is: equity === 'above_half' ? 'above' : 'low', of: capital, isNew: false }
      : capital !== null && kind !== null && asksOf(kind).equity
        ? { is: 'unknown', of: capital, isNew: false }
        : null,
  equity: equity === null || equity === 'above_half' ? '' : inField(equity.half_or_less, 2),
  inLiquidation: in_liquidation,
  origin: origin ?? NO_ORIGIN,
})

/** The equity can be less than nothing. */
export function readAmount(text: string, canBeNegative = false): ReadNumber {
  const [, minus, rest = ''] = /^\s*([-−–]?)(.*)$/s.exec(text) ?? []
  const read = readNumber(canBeNegative ? rest : text, 2)
  if (!canBeNegative || !minus) return read
  if (read.is === 'empty') return { is: 'wrong', why: 'not_a_number' }
  return read.is === 'number' && !isSameAmount(read.value, '0') ? { is: 'number', value: `-${read.value}` } : read
}
const amount = (text: string, canBeNegative = false): Decimal | null => {
  const read = readAmount(text, canBeNegative)
  return read.is === 'number' ? read.value : null
}

/**
 * Whoever doesn't know how much of the capital is paid leaves it blank: `paid_in` can't say that nobody knows, and the paper would say that
 * all of it is. Without a capital there is nothing to ask about it, and an answer from before isn't kept alone.
 */
export const hasCapital = (written: Written): boolean => written.kind !== null && asksOf(written.kind).capital !== null && written.capital.trim() !== ''

/** The same amount written in another way is the same capital. */
const isOf = (it: { of: Decimal | null } | null, { capital }: Written): boolean => it !== null && isSameAmount(it.of, amount(capital))

/** What is chosen now. With another capital both questions are others, and nobody answered them. */
export const paidOf = (written: Written): boolean | null => (isOf(written.isAllPaid, written) ? written.isAllPaid!.is : null)
export const equityOf = (written: Written): EquityAnswer | null => (isOf(written.answer, written) ? written.answer!.is : null)

/** There was an answer, and it was about another capital. */
export const hasOther = (written: Written, which: 'isAllPaid' | 'answer'): boolean => written[which] !== null && !isOf(written[which], written)

/** Nobody knows which capital the answer was about, so it's of none. */
export const asksEquityAgain = (written: Written): Written => ({ ...written, answer: written.answer && { ...written.answer, of: null } })

/** What someone says now. An amount that was part of another answer goes with it. */
export const saysPaid = (written: Written, is: boolean): Partial<Written> => ({ isAllPaid: { is, of: amount(written.capital) }, ...(hasOther(written, 'isAllPaid') && { paidIn: '' }) })
export const saysEquity = (written: Written, is: EquityAnswer): Partial<Written> => ({ answer: { is, of: amount(written.capital), isNew: true }, ...(hasOther(written, 'answer') && { equity: '' }) })

export type Field = 'kind' | 'registry' | 'capital' | 'is_all_paid' | 'paid_in' | 'answer' | 'equity' | `origin.${keyof Origin}`
export type Wrong = 'missing' | 'zero' | Extract<ReadNumber, { is: 'wrong' }>['why']

/** What has to be right before it's sent. What is only missing for the invoices is left blank, and the page says it. */
export function wrongOf(written: Written): Partial<Record<Field, Wrong>> {
  if (written.kind === null) return { kind: 'missing' }
  const asks = asksOf(written.kind)
  const wrong: Partial<Record<Field, Wrong>> = {}
  if (hasCapital(written)) {
    const [answer, isAllPaid] = [asks.equity ? equityOf(written) : null, paidOf(written)]
    const capital = readAmount(written.capital)
    if (capital.is !== 'number') wrong.capital = capital.is === 'empty' ? 'missing' : capital.why
    else if (isSameAmount(capital.value, '0')) wrong.capital = 'zero'
    if (isAllPaid === null) wrong.is_all_paid = 'missing'
    if (asks.equity && answer === null) wrong.answer = 'missing'
    const paidIn = readAmount(written.paidIn)
    if (isAllPaid === false && paidIn.is !== 'number') wrong.paid_in = paidIn.is === 'empty' ? 'missing' : paidIn.why
    const equity = readAmount(written.equity, true)
    if (answer === 'low' && equity.is !== 'number') wrong.equity = equity.is === 'empty' ? 'missing' : equity.why
  }
  if (asks.origin) {
    // All of it or nothing, as in the contract.
    const fields = Object.entries(written.origin) as [keyof Origin, string][]
    const isBlank = ([, it]: [string, string]) => it.trim() === ''
    if (!fields.every(isBlank)) for (const it of fields) if (isBlank(it)) wrong[`origin.${it[0]}`] = 'missing'
  }
  return wrong
}

/** What goes to the server. What isn't of this kind goes blank, and the registrations as they are now. */
export function changeOf(written: Written, saved: Particulars, now: Particulars): ChangeParticulars {
  const { kind } = written
  const asks = kind && asksOf(kind)
  const isAsked = hasCapital(written)
  const answer = asks?.equity && isAsked ? equityOf(written) : null
  // It can have come without a capital, from somewhere else, and this screen didn't show it.
  const isUnseen = asks?.equity && !isAsked && saved.capital === null && saved.equity === 'above_half'
  const low = answer === 'low' ? amount(written.equity, true) : null
  const { origin } = written
  const text = (it: string) => it.trim() || null
  return {
    particulars: {
      kind,
      registry: text(written.registry),
      capital: isAsked ? amount(written.capital) : null,
      paid_in: isAsked && paidOf(written) === false ? amount(written.paidIn) : null,
      equity: answer === 'above' || isUnseen ? 'above_half' : low === null ? null : { half_or_less: low },
      in_liquidation: (asks?.liquidation ?? false) && written.inLiquidation,
      origin:
        asks?.origin && text(origin.kind)
          ? { kind: origin.kind.trim(), seat: origin.seat.trim(), registry: origin.registry.trim(), number: origin.number.trim() }
          : null,
      registrations: now.registrations,
    },
    // Only what someone said now is of the last balance.
    confirms_equity: answer !== null && written.answer!.isNew,
  }
}

/** Without the registrations, which have a page of their own. */
export const isSameKind = ({ registrations: _, ...one }: Particulars, { registrations: __, ...other }: Particulars): boolean =>
  JSON.stringify(writtenFrom({ ...one, registrations: null })) === JSON.stringify(writtenFrom({ ...other, registrations: null })) &&
  one.equity === null === (other.equity === null) &&
  one.equity === 'above_half' === (other.equity === 'above_half')

/** The most that the server takes. */
export const MOST = 50

export type Trade = Extract<Activity, string> | 'producer' | 'local_lodging' | 'other'
/** `of` is what a producer produces, the name of a lodging, or the one of something else. */
export type Work = { trade: Trade; of: string }

/** `null` if a newer version of the program saved it. It's shown, and goes back as it came. */
export function workOf(activity: Activity): Work | null {
  if (typeof activity === 'string') return { trade: activity, of: '' }
  if ('producer' in activity) return { trade: 'producer', of: activity.producer }
  if ('local_lodging' in activity) return { trade: 'local_lodging', of: activity.local_lodging }
  return 'other' in activity ? { trade: 'other', of: activity.other } : null
}

export function activityOf({ trade, of }: Work): Activity {
  if (trade === 'producer') return { producer: of as Extract<Activity, { producer: unknown }>['producer'] }
  if (trade === 'local_lodging') return { local_lodging: of.trim() }
  return trade === 'other' ? { other: of.trim() } : trade
}

const keyOf = ({ activity, number }: Registration): string => {
  const work = workOf(activity)
  return JSON.stringify(work ? [work.trade, work.of, number] : [activity, number])
}
export const isSameOne = (one: Registration, other: Registration): boolean => keyOf(one) === keyOf(other)

/**
 * The list with `it` in the place of `was`. Without a `was` it goes to the end, and without an `it` it goes away. `null` if someone else
 * already changed or took out the one that was there.
 */
export function withOne(all: Registration[] | null, was: Registration | null, it: Registration | null): Registration[] | null {
  const list = all ?? []
  if (was === null) return it === null ? list : [...list, it]
  const at = list.findIndex((one) => isSameOne(one, was))
  return at < 0 ? null : list.flatMap((one, i) => (i !== at ? [one] : it === null ? [] : [it]))
}
