// SPDX-License-Identifier: AGPL-3.0-or-later
// Amounts, days and hours as the language of the screens writes them.
import type { Day, Decimal } from '../contract/types.ts'
import { toCents } from '../numbers.ts'

/** `Intl` takes the text of an amount as it is, without rounding it as a `number` would. */
const exact = (amount: Decimal) => amount as `${number}`

export function formats(locale: string) {
  const euros = new Intl.NumberFormat(locale, {
    style: 'currency', currency: 'EUR', useGrouping: 'always', minimumFractionDigits: 2, maximumFractionDigits: 20,
  })
  const number = new Intl.NumberFormat(locale, { useGrouping: 'always', maximumFractionDigits: 20 })
  const day = (options: Intl.DateTimeFormatOptions) => {
    const format = new Intl.DateTimeFormat(locale, { timeZone: 'UTC', ...options })
    return (it: Day) => format.format(new Date(`${it}T00:00:00Z`))
  }
  const month = day({ month: 'long' })
  const monthAndYear = day({ month: 'long', year: 'numeric' })
  /** Counted from the year 0. */
  const firstDay = (count: number): Day => `${Math.floor(count / 12)}-${String((count % 12) + 1).padStart(2, '0')}-01`
  return {
    /** What something is worth. The server has up to ten decimals of it, and people see the cents, as in the PDF. */
    euros: (amount: Decimal) => euros.format(exact(toCents(amount))),
    /** What one unit costs, with the decimals that someone wrote, and never fewer than the cents. Nothing is rounded here. */
    price: (amount: Decimal) => euros.format(exact(amount)),
    number: (amount: Decimal) => number.format(exact(amount)),
    percent: (amount: Decimal) => `${number.format(exact(amount))}%`,
    list: (names: string[]) => new Intl.ListFormat(locale).format(names),
    day: day({ day: 'numeric', month: 'long', year: 'numeric' }),
    dayAndMonth: day({ day: 'numeric', month: 'long' }),
    month: (count: number, withYear = false) => (withYear ? monthAndYear : month)(firstDay(count)),
    /** Of an instant in seconds, where the company is. */
    hour: (seconds: number, timeZone: string) =>
      new Intl.DateTimeFormat(locale, { timeZone, hour: '2-digit', minute: '2-digit' }).format(seconds * 1000),
    country: (code: string) => {
      try {
        return new Intl.DisplayNames(locale, { type: 'region' }).of(code) ?? null
      } catch {
        return null
      }
    },
  }
}
