// SPDX-License-Identifier: AGPL-3.0-or-later
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { dayOf, daysBetween, isDay, monthOf, readDay, writeDay } from './days.ts'

const today = '2026-12-27'

test('reads the day that people write', () => {
  for (const text of ['5/1/2027', '05-01-2027', ' 5.1.2027 ']) assert.equal(readDay(text, today), '2027-01-05')
  assert.equal(readDay('28/11', today), '2026-11-28')
  // The nearest one, on both sides of the new year.
  assert.equal(readDay('2/1', today), '2027-01-02')
  assert.equal(readDay('30/12', '2027-01-02'), '2026-12-30')
  assert.equal(readDay('29/2', '2028-01-10'), '2028-02-29')
  for (const text of ['', 'hoje', '31/2/2026', '29/2', '1/13/2026', '27/12/26']) {
    assert.equal(readDay(text, today), null, text)
  }
})

test('writes it back', () => {
  assert.equal(writeDay('2026-12-07'), '07/12/2026')
  assert.equal(readDay(writeDay(today), '2020-01-01'), today)
})

test('counts days and months', () => {
  assert.equal(daysBetween('2026-12-27', '2027-01-02'), 6)
  // The hour changes in between.
  assert.equal(daysBetween('2026-03-28', '2026-03-30'), 2)
  assert.equal(monthOf('2027-01-01') - monthOf('2026-12-31'), 1)
  assert.ok(isDay('2028-02-29') && !isDay('2026-02-29') && !isDay('2026-2-9'))
})

test('the day is the one where the company is', () => {
  const midnight = Date.parse('2026-12-28T00:30:00Z') / 1000
  assert.equal(dayOf(midnight, 'Europe/Lisbon'), '2026-12-28')
  assert.equal(dayOf(midnight, 'Atlantic/Azores'), '2026-12-27')
})
