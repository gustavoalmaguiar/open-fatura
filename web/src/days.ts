// SPDX-License-Identifier: AGPL-3.0-or-later
// Days, always as `YYYY-MM-DD`. The day of today is the one that the server says, never the one of this machine.
import type { Day } from './contract/types.ts'

/** The day of an instant, in seconds, where the company is. */
export function dayOf(seconds: number, timeZone: string): Day {
  // Swedish writes the days as we want them.
  return new Intl.DateTimeFormat('sv-SE', { timeZone, dateStyle: 'short' }).format(seconds * 1000)
}

const asDate = (day: Day) => new Date(`${day}T00:00:00Z`)

export function isDay(text: string): boolean {
  if (!/^\d{4}-\d\d-\d\d$/.test(text)) return false
  const date = asDate(text)
  return !Number.isNaN(date.valueOf()) && date.toISOString().startsWith(text)
}

/** Takes `27/12/2026`, `27-12-2026`, `27.12.2026` and `27/12`, which is in the year that is nearest to `today`. */
export function readDay(text: string, today: Day): Day | null {
  const parts = /^(\d{1,2})[/\-. ](\d{1,2})(?:[/\-. ](\d{4}))?$/.exec(text.trim())
  if (!parts) return null
  const [, day = '', month = '', year] = parts
  const inYear = (it: number | string) => `${it}-${month.padStart(2, '0')}-${day.padStart(2, '0')}`
  if (year) return isDay(inYear(year)) ? inYear(year) : null
  const now = Number(today.slice(0, 4))
  const near = [now - 1, now, now + 1].map(inYear).filter(isDay)
  const away = (it: Day) => Math.abs(daysBetween(today, it))
  return near.sort((a, b) => away(a) - away(b))[0] ?? null
}

/** How it's written in the field. */
export const writeDay = (day: Day): string => day.split('-').reverse().join('/')

export function daysBetween(from: Day, to: Day): number {
  return Math.round((asDate(to).valueOf() - asDate(from).valueOf()) / 86_400_000)
}

/** The months since the year 0, to count with them. */
export function monthOf(day: Day): number {
  return Number(day.slice(0, 4)) * 12 + Number(day.slice(5, 7)) - 1
}
