// SPDX-License-Identifier: AGPL-3.0-or-later
// The periods that a SAF-T file can have: a month or a year. Nobody can choose anything else (Portaria n.º 302/2016, annex I, 1(c)
// and 1(i), and Despacho n.º 8632/2014, 2.6.4).
import type { Day, ExportSaft } from '../contract/types.ts'
import { monthOf } from '../days.ts'

/** What the page asks. The month and the year are only of the answers that ask which one. */
export type Asked = { what: 'last_month' | 'month' | 'year' | null; month: number | null; year: number | null }

/** Three years of months, from this one back. Older ones come in the file of the year. */
const MONTHS = 36
/** Documents are kept for ten years (Decreto-Lei n.º 28/2019, article 19), and this one is still going on. */
const YEARS = 11

const upTo = (last: number, many: number): number[] => Array.from({ length: many }, (_, i) => last - i)
/** Counted from the year 0, as in `days.ts`. The one before this comes first in the page, so here it isn't again. */
export const monthsUntil = (today: Day): number[] => upTo(monthOf(today), MONTHS).filter((it) => it !== monthOf(today) - 1)
export const yearsUntil = (today: Day): number[] => upTo(Number(today.slice(0, 4)), YEARS)

/** `null` while someone still has to say which one. */
export function periodOf({ what, month, year }: Asked, today: Day): ExportSaft | null {
  if (what === null) return null
  if (what === 'year') return year === null ? null : { year, month: null }
  const count = what === 'last_month' ? monthOf(today) - 1 : month
  return count === null ? null : { year: Math.floor(count / 12), month: (count % 12) + 1 }
}

/** It isn't over yet, so the file only has what there is until today. */
export const isRunning = ({ year, month }: ExportSaft, today: Day): boolean =>
  month === null ? year === Number(today.slice(0, 4)) : year * 12 + month - 1 === monthOf(today)
