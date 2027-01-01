// SPDX-License-Identifier: AGPL-3.0-or-later
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { problems } from '../contract/examples.ts'
import type { AsksIfUsed, Series, SeriesList } from '../contract/types.ts'
import { bodyOf, createSeries, usedOf, wrongOf, type Used, type Written } from './new-series.ts'

const OFFERED = 'FORM2027-R01051430'
const says = (code: string, is?: Used): Written => ({ code, used: is ? { is, of: code } : null })

test('who has to say if the code was ever used', () => {
  const asked = (asks: AsksIfUsed, code: string) => wrongOf(says(code), asks, OFFERED).used === 'missing'
  assert.deepEqual((['never', 'if_changed', 'always'] as const).map((it) => [asked(it, OFFERED), asked(it, 'LOJA')]), [[false, false], [false, true], [true, true]])
  // The AT ignores upper and lower case, and so does the server.
  assert.equal(asked('if_changed', ` ${OFFERED.toLowerCase()} `), false)
})

test('only a no goes on, and it is only of the code that it was about', () => {
  for (const it of ['yes', 'unsure'] as const) assert.deepEqual(wrongOf(says('LOJA', it), 'if_changed', OFFERED), { code: 'another' })
  assert.deepEqual(wrongOf(says('LOJA', 'no'), 'if_changed', OFFERED), {})
  const other: Written = { ...says('LOJA', 'no'), code: 'LOJA2' }
  assert.deepEqual([usedOf(other), wrongOf(other, 'if_changed', OFFERED)], [null, { used: 'missing' }])
  assert.deepEqual(wrongOf(says('  '), 'always', OFFERED), { code: 'missing' })
})

test('what nobody was asked is never confirmed', () => {
  const sent = (asks: AsksIfUsed, written: Written) => bodyOf('NC', written, asks, OFFERED)
  assert.deepEqual(sent('always', says(` ${OFFERED} `, 'no')), { kind: 'NC', code: OFFERED, validation_code: null, confirms_never_used: true })
  assert.equal(sent('never', says('LOJA', 'no')).confirms_never_used, false)
  // They answered about another one, and came back to the one that is offered.
  assert.equal(sent('if_changed', { ...says('LOJA', 'no'), code: OFFERED }).confirms_never_used, false)
})

const series = (id: string, kind: Series['kind'] = 'FT'): Series => ({ id, kind, code: 'FORM2027', cash_vat: false, training: true })
const said: unknown[] = []
const still = (act?: () => void) => (act?.(), true)
const LOST = { ok: false, problem: null } as const
const isInvoice = (it: Series) => it.kind === 'FT'
const by = (create: Parameters<typeof createSeries>[0]['create'], items: Series[]) =>
  createSeries({ create, list: async () => ({ ok: true, body: { items, to_create: { asks_if_used: 'always', codes: [] } } satisfies SeriesList }) }, 'mine', isInvoice, still, (it) => said.push(it.problem?.code))

test('after an answer that got lost, the list says if it was created', async () => {
  assert.deepEqual(await by(async () => LOST, [series('mine')]), { is: 'created', series: series('mine') })
  const { is, mayBeThere } = (await by(async () => LOST, [series('other', 'NC')])) as { is: string; mayBeThere: boolean }
  assert.deepEqual([is, mayBeThere], ['refused', true])
  // With another code the second time, it was the first one that stayed.
  assert.equal((await by(async () => ({ ok: false, problem: problems.series_already_created }), [series('mine')])).is, 'created')
})

test('one that someone else created meanwhile is enough', async () => {
  assert.deepEqual(await by(async () => ({ ok: false, problem: problems.invalid_fields }), [series('other')]), { is: 'there', series: series('other') })
})

test('a refusal brings what the page needs by now, or nothing if nobody could say it', async () => {
  const refused = await by(async () => ({ ok: false, problem: problems.invalid_fields }), [])
  assert.deepEqual(refused.is === 'refused' && [refused.toCreate?.asks_if_used, refused.mayBeThere], ['always', false])
  const silent = await createSeries({ create: async () => LOST, list: async () => LOST }, 'mine', isInvoice, still, () => {})
  assert.deepEqual(silent.is === 'refused' && [silent.toCreate, silent.mayBeThere], [null, true])
})

test('what is wrong is said before the list comes, and what only means that one is there is not', async () => {
  said.length = 0
  const open = { ...problems.invalid_fields, errors: [{ ...problems.invalid_fields.errors[0]!, code: 'series_already_open' as const, field: 'kind', value: 'FORM2027' }] }
  assert.equal((await by(async () => ({ ok: false, problem: open }), [series('other')])).is, 'there')
  await by(async () => ({ ok: false, problem: problems.series_already_created }), [series('mine')])
  await by(async () => LOST, [])
  assert.deepEqual(said, [])
  const refused: unknown[] = []
  void createSeries({ create: async () => ({ ok: false, problem: problems.invalid_fields }), list: () => new Promise(() => {}) }, 'mine', isInvoice, still, (it) => refused.push(it.problem?.code))
  await new Promise((resolve) => setImmediate(resolve))
  assert.deepEqual(refused, ['invalid_fields'])
})
