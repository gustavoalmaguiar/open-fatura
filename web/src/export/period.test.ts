// SPDX-License-Identifier: AGPL-3.0-or-later
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { isRunning, monthsUntil, periodOf, yearsUntil } from './period.ts'

const nothing = { month: null, year: null }

test('the month before this one is the one of who tells the AT, also in January', () => {
  assert.deepEqual(periodOf({ what: 'last_month', ...nothing }, '2026-12-30'), { year: 2026, month: 11 })
  assert.deepEqual(periodOf({ what: 'last_month', ...nothing }, '2027-01-02'), { year: 2026, month: 12 })
})

test('which month or which year has to be said', () => {
  assert.equal(periodOf({ what: 'month', ...nothing }, '2026-12-30'), null)
  assert.equal(periodOf({ what: 'year', ...nothing }, '2026-12-30'), null)
  assert.equal(periodOf({ what: null, ...nothing }, '2026-12-30'), null)
  // What was chosen in the other answer isn't of this one.
  assert.deepEqual(periodOf({ what: 'year', month: 2026 * 12, year: 2025 }, '2026-12-30'), { year: 2025, month: null })
  for (const month of monthsUntil('2027-01-02')) {
    const period = periodOf({ what: 'month', month, year: null }, '2027-01-02')
    assert.equal((period?.year ?? 0) * 12 + (period?.month ?? 0) - 1, month)
  }
})

test('nothing that has not begun is a choice', () => {
  const months = monthsUntil('2027-01-02')
  assert.deepEqual([months[0], months[1], months.length], [2027 * 12, 2026 * 12 + 10, 35])
  assert.deepEqual([yearsUntil('2027-01-02')[0], yearsUntil('2027-01-02').at(-1)], [2027, 2017])
})

test('a period that is still going on is said', () => {
  const is = (year: number, month: number | null) => isRunning({ year, month }, '2026-12-30')
  assert.deepEqual([is(2026, 12), is(2026, 11), is(2025, 12), is(2026, null), is(2025, null)], [true, false, false, true, false])
})
