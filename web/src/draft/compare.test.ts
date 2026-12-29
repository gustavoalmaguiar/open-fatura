// SPDX-License-Identifier: AGPL-3.0-or-later
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { examples } from '../contract/examples.ts'
import type { Document, DocumentSummary } from '../contract/types.ts'
import { doubts, lastInvoice, pairs, rateOn } from './compare.ts'
import { repeated, type Line } from './content.ts'

const line = {
  ...examples.getDocument.answer.lines[0]!, description: 'Consultoria, novembro', quantity: '10', unit_price: '40.00',
}
const last = {
  ...examples.getDocument.answer, kind: 'FT', document_number: 'FT FORMACAO/12', date: '2026-11-28', corrects: null, lines: [line],
} as unknown as Document
const summary = {
  ...examples.listDocuments.answer.items[1]!, date: '2026-11-28', gross: '492.00',
} as DocumentSummary
const day = '2026-12-27'

const found = (change: Partial<Line>, more: Partial<Parameters<typeof doubts>[0]> = {}) => {
  const lines = [{ ...repeated(line, 'Consultoria, dezembro'), ...change }]
  return doubts({ lines, day, last, documents: [summary], total: '492.00', ...more })
}
const names = (it: ReturnType<typeof found>) => it.map((doubt) => doubt.is).join(' ')

test('an invoice that is the same as every month gives no warning', () => {
  assert.deepEqual(found({}), [])
})

test('warns about what is far from the last one', () => {
  const [price] = found({ price: '400,00' })
  assert.ok(price?.is === 'amount')
  assert.deepEqual([price.field, price.now, price.before, price.times, price.isMore, price.line], ['price', '400.00', '40.00', '10', true, 1])
  assert.equal(names(found({ price: '4' })), 'amount')
  assert.equal(names(found({ price: '45' })), '')
  // The hours change every month.
  assert.equal(names(found({ quantity: '30' })), '')
  assert.equal(names(found({ quantity: '100' })), 'amount')
  assert.equal(names(found({ description: 'Consultoria, novembro' })), 'month')
  assert.equal(names(found({ vat_category: 'RED', vat_percent: '6' })), 'vat')
})

test('the rate of the law depends on the day and on the region', () => {
  assert.equal(rateOn(day, 'PT', 'NOR'), '23')
  assert.equal(rateOn('2024-09-30', 'PT-MA', 'RED'), null)
  assert.equal(rateOn(day, 'PT-MA', 'RED'), '4')
  assert.equal(rateOn(day, 'ES', 'NOR'), null)
})

test('the same total a few days ago may be the same sale', () => {
  const recent = { ...summary, date: '2026-12-22' }
  assert.deepEqual(found({}, { documents: [recent] }), [
    { is: 'repeated', id: recent.id, number: recent.document_number, day: recent.date },
  ])
  assert.equal(names(found({}, { documents: [recent], total: '500.00' })), '')
  assert.equal(names(found({}, { documents: [recent], total: null })), '')
  assert.equal(names(found({}, { documents: [{ ...recent, is_cancelled: true }] })), '')
})

test('two equal lines, and only the second one says it', () => {
  const lines = [repeated(line, 'Apoio'), repeated(line, 'Apoio'), repeated(line, 'Outra coisa')]
  const [doubt, ...others] = doubts({ lines, day, last: null, documents: [], total: null })
  assert.ok(doubt?.is === 'same_line' && doubt.line === 2 && doubt.as === 1)
  assert.deepEqual(others, [])
})

test('repeats the last one that still counts', () => {
  const documents = examples.listDocuments.answer.items as DocumentSummary[]
  // A credit note came after it, and the one before was credited.
  assert.equal(lastInvoice(documents)?.document_number, 'FT FORMACAO/7')
  assert.equal(lastInvoice(documents.map((it) => ({ ...it, is_cancelled: true }))), null)
})

test('each line of the last one is compared only once', () => {
  const lines = [repeated(line), repeated(line)]
  assert.deepEqual([...pairs(lines, [line]).keys()], [lines[0]!.key])
})
