// SPDX-License-Identifier: AGPL-3.0-or-later
// Creating a series where one is missing (docs/contrato.md, "Criar uma série"). Nobody can delete one, and its code never serves again, so
// an answer that got lost is never a reason to create another.
import type { AsksIfUsed, CreateSeries, Problem, Series, SeriesKind, SeriesList, SeriesToCreate } from '../contract/types.ts'
import type { AnyAnswer } from '../draft/saver.ts'
import type { Refusal } from '../parts/refusal.ts'
import type { Still } from '../parts/turn.ts'

/** Simplified invoices aren't made here yet. */
export type Creatable = Exclude<SeriesKind, 'FS'>

/** Whether the code was ever used. Only a person knows it, and "I don't know" isn't a no. */
export type Used = 'no' | 'yes' | 'unsure'
/** `used` is about a code, and says nothing of another one. */
export type Written = { code: string; used: { is: Used; of: string } | null }

/** The AT ignores upper and lower case. */
const isSame = (one: string, other: string): boolean => one.trim().toUpperCase() === other.trim().toUpperCase()

export const usedOf = ({ code, used }: Written): Used | null => (used && isSame(used.of, code) ? used.is : null)

export const asksIfUsed = (asks: AsksIfUsed, code: string, offered: string): boolean => asks === 'always' || (asks === 'if_changed' && !isSame(code, offered))

export type Wrong = { code?: 'missing' | 'another'; used?: 'missing' }

/** Only what the server can't say better. */
export function wrongOf(written: Written, asks: AsksIfUsed, offered: string): Wrong {
  if (written.code.trim() === '') return { code: 'missing' }
  if (!asksIfUsed(asks, written.code, offered)) return {}
  const used = usedOf(written)
  return used === null ? { used: 'missing' } : used === 'no' ? {} : { code: 'another' }
}

export const bodyOf = (kind: Creatable, written: Written, asks: AsksIfUsed, offered: string): CreateSeries => ({
  kind,
  code: written.code.trim(),
  validation_code: null,
  confirms_never_used: asksIfUsed(asks, written.code, offered) && usedOf(written) === 'no',
})

type Requests = { create: () => Promise<AnyAnswer<Series>>; list: () => Promise<AnyAnswer<SeriesList>> }
export type Created =
  | { is: 'created'; series: Series }
  /** Someone else created one, or this page was older than it. Nobody needs another. */
  | { is: 'there'; series: Series }
  | { is: 'refused'; refusal: Refusal; toCreate: SeriesToCreate | null; mayBeThere: boolean }

/** These only say that one is there, and which one is in the list. */
const saysThere = ({ code, errors }: Problem): boolean => code === 'series_already_created' || errors.some((it) => it.code === 'series_already_open')

/**
 * After anything but a yes, what there is by now says what happened. `onRefused` is for what is already certain, because the list can take
 * long and nobody waits for it to hear that a code is wrong.
 */
export async function createSeries({ create, list }: Requests, id: string, isRight: (it: Series) => boolean, still: Still, onRefused: (refusal: Refusal) => void): Promise<Created> {
  const answer = await create()
  if (answer.ok) return { is: 'created', series: answer.body }
  if (answer.problem && !saysThere(answer.problem)) still(() => onRefused(answer))
  const now = await list()
  /** The first time may have created it, with nobody hearing of it. */
  const mayBeThere = !answer.problem && !answer.outdated
  if (!now.ok) return { is: 'refused', refusal: answer, toCreate: null, mayBeThere }
  const mine = now.body.items.find((it) => it.id === id)
  if (mine) return { is: 'created', series: mine }
  const other = now.body.items.find(isRight)
  if (other) return { is: 'there', series: other }
  return { is: 'refused', refusal: answer, toCreate: now.body.to_create, mayBeThere }
}
