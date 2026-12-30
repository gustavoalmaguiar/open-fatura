// SPDX-License-Identifier: AGPL-3.0-or-later
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { examples } from '../contract/examples.ts'
import type { Correctable, CorrectableLine } from '../contract/types.ts'
import { type Basis, cameAfter, differenceOf, effectOf, isAsItReads, localTime, NOTHING, priceOf, readable, returnOf, vatAtRisk, vatOf, whysOf } from './change.ts'

const example = examples.getCorrectable.answer as Correctable
const line = (line_number: number, change: Partial<CorrectableLine> = {}): CorrectableLine => ({
  ...example.lines[0]!, line_number, quantity: '4', unit_price: '10.00', discount_percent: '0', units_left: '4', unit_price_now: '10.00',
  vat_category: 'NOR', vat_percent: '23', exemption_code: null, ...change,
})
const invoice = (...lines: CorrectableLine[]): Correctable => ({ ...example, cancelled: false, credited: false, notes: [], lines })
const said = (it: ReturnType<typeof returnOf>) => (it.is === 'note' ? [it.kind, it.correction] : it.is === 'wrong' ? it.wrong : it.is)

test('what came back is said by units, and all of it as everything', () => {
  const two = invoice(line(1), line(2, { units_left: '2.5' }), line(3, { units_left: '0', unit_price_now: null }))
  const back = (units: Record<number, string>) => said(returnOf(two, { ...NOTHING, units }))
  assert.equal(back({}), 'nothing')
  assert.equal(back({ 1: '0', 2: '' }), 'nothing')
  assert.deepEqual(back({ 1: '1,5' }), ['NC', { lines: [{ line_number: 1, change: { returned: { unit_value: null } }, units: '1.5', description: null, tax_point_date: null }] }])
  // The one with nothing left doesn't count, and `2,50` is `2.5`.
  assert.deepEqual(back({ 1: '4', 2: '2,50' }), ['NC', { everything: { units_returned: true } }])
  assert.deepEqual(back({ 1: '5', 2: 'x' }), [{ line: 1, why: 'more_than_left' }, { line: 2, why: 'not_a_number' }])
})

test('the right price becomes the exact difference, for the units that are left', () => {
  assert.deepEqual(differenceOf('10.00', '9.9'), { way: 'less', by: '0.1' })
  assert.deepEqual(differenceOf('0.3', '0.1'), { way: 'less', by: '0.2' })
  assert.deepEqual(differenceOf('3.3333333333', '3.5'), { way: 'more', by: '0.1666666667' })
  assert.equal(differenceOf('10.00', '10'), null)
  const two = invoice(line(1, { units_left: '3' }), line(2))
  const right = (prices: Record<number, string>) => said(priceOf(two, { ...NOTHING, prices }))
  assert.equal(right({}), 'nothing')
  assert.equal(right({ 1: '10,00' }), 'nothing')
  assert.deepEqual(right({ 1: '8' }), ['NC', { lines: [{ line_number: 1, change: { less: { by: '2' } }, units: '3', description: null, tax_point_date: null }] }])
  assert.deepEqual(right({ 2: '12,5' }), ['ND', { lines: [{ line_number: 2, change: { more: { by: '2.5' } }, units: '4', description: null, tax_point_date: null }] }])
  assert.equal(right({ 1: '8', 2: '12' }), 'both_ways')
  assert.deepEqual(right({ 1: 'oito' }), [{ line: 1, why: 'not_a_number' }])
  // For free is also a price.
  assert.deepEqual((right({ 1: '0' }) as unknown[])[0], 'NC')
})

test('the price that people read is enough to say that it is right', () => {
  assert.deepEqual(readable('45.00'), { price: '45.00', isExact: true })
  assert.deepEqual(readable('0.0823042'), { price: '0.0823', isExact: false })
  assert.deepEqual(readable('3.3333333333'), { price: '3.3333', isExact: false })
  // Someone wrote it, and it fits in the field.
  assert.deepEqual(['0.154321', '0.1543210000'].map((it) => readable(it).isExact), [true, true])
  // From half on it goes up, and less than what they read isn't nothing.
  assert.deepEqual(readable('9.66666666'), { price: '9.6667', isExact: false })
  assert.deepEqual(readable('0.00004'), { price: '0.00004', isExact: true })
  const now = '0.0823042'
  assert.deepEqual(['0.0823', '0.08230', '0.082300', '0.0824', '0.08'].map((it) => isAsItReads(now, it)), [true, false, false, false, false])
  // Of one that shows with all of its decimals there is nothing to guess.
  assert.equal(isAsItReads('45.00', '45'), false)
  const few = line(1, { units_left: '31', unit_price_now: now })
  const right = (it: CorrectableLine, price: string) => said(priceOf(invoice(it), { ...NOTHING, prices: { 1: price } }))
  assert.equal(right(few, '0,0823'), 'nothing')
  assert.deepEqual(right(few, '0,08'), ['NC', { lines: [{ line_number: 1, change: { less: { by: '0.0023042' } }, units: '31', description: null, tax_point_date: null }] }])
  // Whoever wants exactly that one writes all of the decimals, however many units there are.
  assert.deepEqual(right(few, '0,082300'), ['NC', { lines: [{ line_number: 1, change: { less: { by: '0.0000042' } }, units: '31', description: null, tax_point_date: null }] }])
})

test('the right rate says which way the note goes', () => {
  const two = invoice(line(1), line(2, { vat_category: 'RED', vat_percent: '6' }))
  const rate = (vat_category: 'NOR' | 'RED' | 'ISE', vat_percent: string, exemption_code: string | null = null) => ({ vat_category, vat_percent, exemption_code })
  assert.equal(said(vatOf(two, { ...NOTHING, rates: { 1: rate('NOR', '23.0') } })), 'nothing')
  const down = vatOf(two, { ...NOTHING, rates: { 1: rate('RED', '6') } })
  assert.ok(down.is === 'note' && down.kind === 'NC' && 'vat' in down.correction)
  assert.deepEqual(down.correction.vat.lines, [{ line_number: 1, vat_category: 'RED', vat_percent: '6', exemption_code: null, description: null, tax_point_date: null }])
  const up = vatOf(two, { ...NOTHING, rates: { 2: rate('NOR', '23') } })
  assert.ok(up.is === 'note' && up.kind === 'ND')
  assert.equal(said(vatOf(two, { ...NOTHING, rates: { 1: rate('RED', '6'), 2: rate('NOR', '23') } })), 'both_ways')
  assert.deepEqual(said(vatOf(two, { ...NOTHING, rates: { 1: rate('ISE', '0') } })), [{ line: 1, why: 'no_reason' }])
  assert.equal(vatOf(two, { ...NOTHING, rates: { 1: rate('ISE', '0', 'M07') } }).is, 'note')
})

test('only what is still possible is a choice', () => {
  const now = { cancelled: false, credited: false, lines: [line(1), line(2, { units_left: '0' })] }
  const none = [line(1, { units_left: '0', unit_price_now: null })]
  assert.equal(whysOf('FT', now).length, 7)
  assert.deepEqual(whysOf('FT', { ...now, credited: true }), ['price'])
  assert.ok(whysOf('FT', { ...now, lines: [line(1, { vat_category: 'ISE', vat_percent: '0', exemption_code: 'M07' })] }).includes('exemption'))
  // There is no price of what the customer no longer has.
  assert.deepEqual(whysOf('FT', { ...now, credited: true, lines: none }), [])
  assert.deepEqual(whysOf('FT', { ...now, lines: none }), ['data', 'mistake', 'unpaid'])
  assert.deepEqual(whysOf('FT', { ...now, cancelled: true }), [])
  // A note that is true is never cancelled to tidy things up.
  assert.deepEqual(whysOf('NC', { ...now, lines: [] }), ['mistake'])
})

test('says what a note does by what it has', () => {
  const it = (units_returned: boolean | null, vat_correction: unknown = null) => [{ units_returned, vat_correction }]
  assert.deepEqual(
    [effectOf('NC', it(false), { everything: { units_returned: false } }), effectOf('NC', it(true), { everything: { units_returned: true } }), effectOf('NC', it(true)), effectOf('NC', it(false)), effectOf('ND', it(false)), effectOf('NC', it(null, {})), effectOf('ND', it(null, {}))],
    ['replaced', 'returned', 'returned', 'less', 'more', 'vat_less', 'vat_more'],
  )
})

test('a note that nobody counted with when a draft was written has to be seen', () => {
  // 28 December 2026, 19:20:30 in Lisbon and 18:20:30 in the Azores.
  const writtenAt = Date.UTC(2026, 11, 28, 19, 20, 30) / 1000
  const notes = ['18:20:28', '18:20:29', '19:20:28', '19:20:31'].map((at) => ({ id: at, at: `2026-12-28T${at}` }))
  const after = (basis: Basis) => cameAfter(notes, basis).map((it) => it.id)
  assert.equal(localTime(writtenAt, 'Europe/Lisbon'), '2026-12-28T19:20:30')
  assert.deepEqual(after({ writtenAt, timeZone: 'Europe/Lisbon' }), ['19:20:31'])
  assert.deepEqual(after({ writtenAt, timeZone: 'Atlantic/Azores' }), ['18:20:29', '19:20:28', '19:20:31'])
  // In summer, and at midnight.
  assert.equal(localTime(Date.UTC(2026, 6, 1, 23, 0, 5) / 1000, 'Europe/Lisbon'), '2026-07-02T00:00:05')
  // A draft from before the time was kept.
  assert.equal(after({ writtenAt: null, timeZone: 'Europe/Lisbon' }).length, 4)
  // While the page is open it's exact, however quick everyone is.
  assert.deepEqual(after({ notes: ['18:20:28', '18:20:29', '19:20:28'] }), ['19:20:31'])
})

test('says how much VAT is lost without a proof only if it gets to a cent, and if it is due', () => {
  assert.deepEqual(vatAtRisk('2.3', false), { amount: '2.3' })
  assert.deepEqual(vatAtRisk('0.0046', false), null)
  assert.deepEqual(vatAtRisk('0.005', false), { amount: '0.005' })
  assert.deepEqual(vatAtRisk('0', true), null)
  assert.deepEqual(vatAtRisk('2.3', true), { amount: null })
})
