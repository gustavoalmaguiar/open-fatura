// SPDX-License-Identifier: AGPL-3.0-or-later
// Amounts and quantities, as people write them and as the contract has them. They are always text or whole
// numbers: a `number` with a fraction would round them.
import type { Decimal } from './contract/types.ts'

export type ReadNumber =
  | { is: 'number'; value: Decimal }
  | { is: 'empty' }
  | { is: 'wrong'; why: 'not_a_number' | 'too_many_places' | 'too_big' }

/** More than any invoice, and less than what the server refuses. */
const MOST_DIGITS = 9

/**
 * Takes `40`, `40,5`, `40.50`, `1 234,50`, `1.234,50` and `1,234.50`. `1.234` is a thousand two hundred and
 * thirty four, because that's how it's written in Portugal, and the field shows how it was read.
 */
export function readNumber(text: string, places: number): ReadNumber {
  const written = text.replace(/[\s€]/gu, '')
  if (written === '') return { is: 'empty' }
  if (!/^\d[\d.,]*$/.test(written)) return { is: 'wrong', why: 'not_a_number' }
  const onlyThousands = /^[1-9]\d{0,2}(\.\d{3})+$/.test(written)
  const point = onlyThousands ? -1 : Math.max(written.lastIndexOf(','), written.lastIndexOf('.'))
  const whole = point < 0 ? written : written.slice(0, point)
  const fraction = point < 0 ? '' : written.slice(point + 1)
  if (/[.,]/.test(whole) && !/^\d{1,3}([.,]\d{3})+$/.test(whole)) return { is: 'wrong', why: 'not_a_number' }
  if (fraction.length > places) return { is: 'wrong', why: 'too_many_places' }
  const digits = whole.replace(/[.,]/g, '').replace(/^0+(?=\d)/, '')
  if (digits.length > MOST_DIGITS) return { is: 'wrong', why: 'too_big' }
  return { is: 'number', value: fraction === '' ? digits : `${digits}.${fraction}` }
}

const PLACES = 12

/** The same amount as a whole number, to compare it. `null` if it isn't an amount. */
export function units(amount: Decimal | null): bigint | null {
  const parts = /^(-?)(\d+)(?:\.(\d+))?$/.exec(amount ?? '')
  if (!parts) return null
  const [, sign, whole, fraction = ''] = parts
  if (fraction.length > PLACES) return null
  const value = BigInt(whole + fraction.padEnd(PLACES, '0'))
  return sign ? -value : value
}

/** The amount of a whole number that came from `units`. */
export function amountOf(value: bigint): Decimal {
  const digits = `${value < 0n ? -value : value}`.padStart(PLACES + 1, '0')
  const fraction = digits.slice(-PLACES).replace(/0+$/, '')
  return `${value < 0n ? '-' : ''}${digits.slice(0, -PLACES)}${fraction && `.${fraction}`}`
}

/** `10.50` is `10.5`. What isn't an amount is only the same as itself. */
export function isSameAmount(one: Decimal | null, other: Decimal | null): boolean {
  if (one === other) return true
  const [a, b] = [units(one), units(other)]
  return a !== null && a === b
}

/** How many times one is the other, from 1 up and with one decimal. `null` if one of them is zero. */
export function times(one: Decimal, other: Decimal): { more: boolean; times: Decimal } | null {
  const [a, b] = [units(one), units(other)]
  if (a === null || b === null || a <= 0n || b <= 0n) return null
  const [big, small] = a >= b ? [a, b] : [b, a]
  const tenths = (big * 20n + small) / (small * 2n)
  const fraction = tenths % 10n
  return { more: a >= b, times: fraction === 0n ? `${tenths / 10n}` : `${tenths / 10n}.${fraction}` }
}

/** Without the zeros at the end, but with the cents: `40.5` is `40.50`. */
export function withCents(amount: Decimal, least = 2): Decimal {
  const [whole = '0', fraction = ''] = amount.split('.')
  const kept = fraction.replace(/0+$/, '').padEnd(least, '0')
  return kept === '' ? whole : `${whole}.${kept}`
}

/**
 * To the cent, as the PDF shows it: from half a cent on, away from zero. It reads the text, because a `number` of 1.005 is less than
 * that. Only to show it: whoever added these up would have another total.
 */
export function toCents(amount: Decimal): Decimal {
  const parts = /^(-?)(\d+)(?:\.(\d+))?$/.exec(amount)
  if (!parts) return amount
  const [, sign, whole, fraction = ''] = parts
  const cents = (BigInt(whole + fraction.padEnd(3, '0').slice(0, 3)) + 5n) / 10n
  const digits = `${cents}`.padStart(3, '0')
  return `${cents === 0n ? '' : sign}${digits.slice(0, -2)}.${digits.slice(-2)}`
}

/** Compared as they are, without going through a number that loses cents. */
export const isLess = (a: Decimal, b: Decimal): boolean => (units(a) ?? 0n) < (units(b) ?? 0n)

/** With at most so many decimals, from half of the last one on away from zero. Only for people to read, or to know what they read. */
export function roundedTo(amount: Decimal, places: number): Decimal {
  const value = units(amount)
  if (value === null) return amount
  const step = 10n ** BigInt(PLACES - places)
  const whole = ((value < 0n ? -value : value) + step / 2n) / step
  return amountOf(value < 0n ? -whole * step : whole * step)
}
