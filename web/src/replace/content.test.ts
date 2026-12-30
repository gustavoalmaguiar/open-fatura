// SPDX-License-Identifier: AGPL-3.0-or-later
import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { EarlierNote } from '../contract/types.ts'
import { contentOf, isAnswered, nothing, placeOf, reasonOf, type Answers } from './content.ts'

const around = { invoice: 'wrong', series: 'ft', note: { new: { id: 'note', series_id: 'nc', reason: 'x' } }, earlier: null } as const
const proposed = { same: 'Dados do cliente errados', other: 'Cliente errado' }
const note = (returned: number): EarlierNote => ({
  id: 'one', document_number: 'NC A/1', date: '2026-12-28', gross: '100.00', reason: 'Cliente errado',
  returned: returned ? [{ description: 'Livro', unit: 'un', quantity: String(returned) }] : [],
})

test('the reason follows who got the wrong invoice, until someone writes one', () => {
  assert.equal(reasonOf(nothing, proposed), 'Cliente errado')
  assert.equal(reasonOf({ ...nothing, isSamePerson: 'yes' }, proposed), 'Dados do cliente errados')
  assert.equal(reasonOf({ ...nothing, isSamePerson: 'yes', reason: '' }, proposed), '')
})

test('a note only counts as undone if its units did not come back', () => {
  const undone = (notes: Answers['notes']) => contentOf({ ...nothing, notes }, around).undone_notes
  assert.deepEqual(undone({ b: { was: 'undone', cameBack: null }, a: { was: 'undone', cameBack: 'no' } }), ['a', 'b'])
  assert.deepEqual(undone({ a: { was: 'real', cameBack: null }, b: { was: 'undone', cameBack: 'yes' }, c: { was: null, cameBack: null } }), [])
  // Someone who changes their mind keeps nothing of the first answer.
  assert.deepEqual(undone({ a: { was: 'real', cameBack: 'no' } }), [])
})

test('a note that is no longer there does not go, whatever they answered of it', () => {
  const answers: Answers = { ...nothing, notes: { one: { was: 'undone', cameBack: null }, cancelled: { was: 'undone', cameBack: null } } }
  assert.deepEqual(contentOf(answers, around).undone_notes, ['cancelled', 'one'])
  assert.deepEqual(contentOf(answers, { ...around, earlier: [note(0)] }).undone_notes, ['one'])
  assert.deepEqual(contentOf(answers, { ...around, earlier: [] }).undone_notes, [])
})

test('every note needs an answer, and the units another one', () => {
  assert.equal(isAnswered(note(0), undefined), false)
  assert.equal(isAnswered(note(0), { was: null, cameBack: null }), false)
  assert.equal(isAnswered(note(0), { was: 'undone', cameBack: null }), true)
  assert.equal(isAnswered(note(3), { was: 'undone', cameBack: null }), false)
  assert.equal(isAnswered(note(3), { was: 'undone', cameBack: 'no' }), true)
  assert.equal(isAnswered(note(3), { was: 'real', cameBack: null }), true)
})

test('nobody is chosen by default, and a final consumer is a choice', () => {
  assert.equal(contentOf(nothing, around).customer, 'missing')
  assert.equal(contentOf({ ...nothing, customer: { is: 'final_consumer' } }, around).customer, 'final_consumer')
})

test('each problem is said where it can be solved', () => {
  assert.deepEqual(['customer', 'customer.nif', 'note.new.reason', 'invoice_id', 'series_id', null].map((field) => placeOf({ field })), ['customer', 'customer', 'reason', 'top', 'top', 'top'])
})
