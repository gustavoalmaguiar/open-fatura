// SPDX-License-Identifier: AGPL-3.0-or-later
import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { Code, Problem } from '../src/contract/types.ts'
import { problemText } from '../src/parts/refusal.ts'
import { pt } from '../src/texts/pt.ts'
import { claims, NOBODY_KNOWS, OF_THE_NOTES, refusal, titles, unissued } from './claims.ts'

test('every sentence that says that nothing happened is watched, also the ones of the server', () => {
  for (const said of [
    'Esta empresa não abre, e nada foi emitido.', 'A sessão tinha acabado, e nada foi emitido.', 'O original ainda não saiu, e só sai uma vez.',
    'Isto não foi feito.', 'O servidor está ocupado, e este pedido não foi feito.', 'Nada foi anulado.',
  ]) assert.ok(claims.includes(said), said)
  // The ones that say when they looked are true whatever happened next, and so are the ones that only say that nobody knows.
  for (const said of claims) assert.doesNotMatch(said, /ainda não (estava|tinha)|sabemos se|ficou com|possível entrar/)
})

test('what the screens say of the last request never says what came of the one before it', () => {
  for (const [code, text] of Object.entries(pt.review.lastTry)) for (const said of claims) assert.ok(!text.includes(said), `${code}: ${said}`)
})

test('only one sentence is left out, and it is about the notes', () => {
  const { notes } = pt.correct.cancel.blockedBy.data
  assert.equal(OF_THE_NOTES.split('.').reduce<unknown>((at, name) => (at as Record<string, unknown>)[name], pt), notes)
  assert.match(notes, /^A venda existiu, e estas notas corrigem-na\. Não foram um engano/)
  assert.ok(!claims.some((it) => notes.includes(it)))
})

test('what says that a draft is still to be issued is watched', () => {
  assert.ok(unissued.includes(pt.draft.title), unissued.join(', '))
  assert.ok(!unissued.some((it) => pt.draft.unread.page.includes(it) || pt.draft.unread.text.includes(it)))
})

test('no refusal of a reading says that nothing was done, nor one after a lost answer, whatever its code', () => {
  const codes = Object.keys(pt.problem.reading) as Code[]
  assert.ok(codes.length > 40)
  for (const code of codes) {
    const problem = JSON.parse(refusal(code).body) as Problem
    const isClaim = (text: string) => claims.some((it) => text.includes(it))
    assert.ok(!isClaim(problemText({ problem: { ...problem, isReading: true } })), code)
    const again = problemText({ problem: { ...problem, isRepeat: true } })
    assert.ok(!isClaim(again), code)
    // Of the first one that was asked it's true, and it helps.
    if (isClaim(problemText({ problem }))) assert.match(again, /pode ter ficado feita/, code)
  }
  assert.match(problemText({ problem: JSON.parse(refusal('try_again').body) as Problem }), /este pedido não foi feito/)
})

test('a refusal is the one that the server writes', () => {
  const { status, body } = refusal('try_again')
  assert.deepEqual([status, JSON.parse(body).detail], [503, 'O servidor está ocupado, e este pedido não foi feito. Repita-o tal como estava.'])
  assert.throws(() => refusal('nothing_like_this'))
})

test('every page that does not know what happened says it with the same words', () => {
  assert.ok(titles.length > 0)
  for (const title of titles) assert.ok(title.startsWith(NOBODY_KNOWS), title)
})
