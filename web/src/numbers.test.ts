// SPDX-License-Identifier: AGPL-3.0-or-later
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { isSameAmount, readNumber, roundedTo, times, toCents, withCents } from './numbers.ts'

const read = (text: string, places = 6) => {
  const it = readNumber(text, places)
  return it.is === 'number' ? it.value : it.is === 'empty' ? '' : it.why
}

test('reads what people write', () => {
  for (const [text, value] of [
    ['40', '40'], ['40,5', '40.5'], ['40.50', '40.50'], ['0,05', '0.05'], ['007', '7'], ['0', '0'],
    ['1 234,50', '1234.50'], ['1\u202f234,50 €', '1234.50'], ['1.234,56', '1234.56'], ['1,234.56', '1234.56'],
    ['1.234', '1234'], ['1.234.567', '1234567'], ['0.123', '0.123'], ['1,234', '1.234'], ['', ''], ['  ', ''],
  ] as const) assert.equal(read(text), value, text)
})

test('says why it did not understand', () => {
  for (const text of ['abc', '-5', '1..2', '12,34,5', '1.23.456', ',5', '5 h', '1e3', '0x10']) {
    assert.equal(read(text), 'not_a_number', text)
  }
  assert.equal(read('40,505', 2), 'too_many_places')
  assert.equal(read('1234567890'), 'too_big')
  // A number would have lost the last digits.
  assert.equal(read('123456789,123456'), '123456789.123456')
})

test('compares amounts and never texts', () => {
  assert.ok(isSameAmount('10.5', '10.50'))
  assert.ok(isSameAmount(null, null))
  assert.ok(!isSameAmount('10', null))
  assert.ok(!isSameAmount('0.1', '0.10000000001'))
  assert.ok(!isSameAmount('abc', '0'))
})

test('shows the cents as the PDF does, reading the text', () => {
  for (const [exact, shown] of [
    ['0.335', '0.34'], ['0.07705', '0.08'], ['105.64974', '105.65'], ['2.3023', '2.30'], ['0.0149999999', '0.01'], ['0.004', '0.00'],
    ['0.995', '1.00'], ['9.999', '10.00'], ['12', '12.00'], ['12.5', '12.50'], ['12.50', '12.50'], ['0', '0.00'],
    // As a `number`, the first is less than half a cent more, and the second loses its last digits.
    ['1.005', '1.01'], ['90071992547409.935', '90071992547409.94'], ['0.00500000000000000001', '0.01'],
    // Away from zero, and nothing is less than nothing.
    ['-0.005', '-0.01'], ['-1.234', '-1.23'], ['-0.004', '0.00'], ['nada', 'nada'],
  ] as const) assert.equal(toCents(exact), shown, exact)
})

test('says how many times one is the other', () => {
  assert.deepEqual(times('400.00', '40'), { more: true, times: '10' })
  assert.deepEqual(times('4', '40.00'), { more: false, times: '10' })
  assert.deepEqual(times('45', '40'), { more: true, times: '1.1' })
  assert.deepEqual(times('40', '40'), { more: true, times: '1' })
  assert.equal(times('0', '40'), null)
})

test('keeps the cents', () => {
  assert.deepEqual(['40', '40.5', '40.500', '19.905'].map((it) => withCents(it)), ['40.00', '40.50', '40.50', '19.905'])
  assert.deepEqual(['10', '10.50', '0.000'].map((it) => withCents(it, 0)), ['10', '10.5', '0'])
})

test('rounds to the decimals that people read', () => {
  assert.deepEqual(['0.0823042', '3.3333333333', '9.66666666', '45', '-0.00005'].map((it) => roundedTo(it, 4)), ['0.0823', '3.3333', '9.6667', '45', '-0.0001'])
  assert.equal(roundedTo('x', 4), 'x')
})
