// SPDX-License-Identifier: AGPL-3.0-or-later
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { examples, problems } from '../contract/examples.ts'
import type { Code, Document } from '../contract/types.ts'
import { issueForSure } from './issuing.ts'
import type { Presence } from '../session/keeper.ts'
import type { AnyAnswer } from './saver.ts'

const document = examples.issueDraft.answer as Document
const ISSUED = { ok: true, body: document } as const
const LOST = { ok: false, problem: null, outdated: false } as const
const OUTDATED = { ok: false, problem: null, outdated: true } as const
type Said = Code | typeof ISSUED | typeof LOST | typeof OUTDATED
const answer = (it: Said): AnyAnswer<Document> => (typeof it === 'string' ? { ok: false, problem: problems[it] } : it)

/** Answers in order, and repeats the last one. `leaves` is when the person goes somewhere else. */
async function issue(answers: Said[], found: Said = 'not_found', wasLost = false, people: Presence[] = ['here'], leaves: 'before' | 'asking' | 'waiting' | null = null) {
  const asked: string[] = []
  const leaving = new AbortController()
  if (leaves === 'before') leaving.abort()
  const waits: number[] = []
  const outcome = await issueForSure(
    {
      look: async () => (people.length > 1 ? people.shift()! : people[0]!),
      issue: async () => (asked.push('issue'), leaves === 'asking' && leaving.abort(), answer(answers.length > 1 ? answers.shift()! : answers[0]!)),
      find: async () => (asked.push('find'), answer(found)),
      // Whoever leaves in the middle doesn't wait for the end of it.
      wait: async (time) => {
        waits.push(time)
        if (leaves !== 'waiting') return
        setTimeout(() => leaving.abort(), 1)
        await new Promise(() => {})
      },
      left: leaving.signal,
    },
    wasLost,
  )
  return { outcome, asked: asked.join(' '), waits }
}

test('gives the document that came', async () => {
  const { outcome, asked } = await issue([ISSUED])
  assert.deepEqual([outcome, asked], [{ is: 'issued', document }, 'issue'])
})

test('a refusal is only shown alone if no answer got lost', async () => {
  for (const code of ['draft_changed', 'series_closed', 'signing_unavailable', 'signed_out', 'no_producer'] as const) {
    const alone = await issue([code])
    assert.deepEqual([alone.outcome, alone.asked], [{ is: 'refused', problem: problems[code] }, 'issue'])
    // The same refusal, after silence, proves nothing.
    const after = await issue([LOST, code])
    assert.deepEqual(after.outcome, { is: 'unknown', problem: problems[code], outdated: false })
    assert.equal(after.asked, 'issue issue find')
    // The answer got lost before, in another try.
    const before = await issue([code], 'not_found', true)
    assert.deepEqual([before.outcome.is, before.asked], ['unknown', 'issue find'])
  }
})

test('asks again a few times, and then looks for the document', async () => {
  for (const code of [LOST, 'internal_error'] as const) {
    const never = await issue([code])
    assert.equal(never.asked, 'issue issue issue issue find')
    assert.deepEqual(never.waits, [1_000, 3_000, 8_000])
    assert.equal(never.outcome.is, 'unknown')
    const found = await issue([code], ISSUED)
    assert.deepEqual(found.outcome, { is: 'issued', document })
    const later = await issue([code, ISSUED])
    assert.deepEqual([later.outcome.is, later.asked], ['issued', 'issue issue'])
  }
})

test('looks at who is here before each try, and never asks for someone else', async () => {
  const none = await issue([ISSUED], 'not_found', false, ['away'])
  assert.deepEqual([none.outcome, none.asked], [{ is: 'not_asked', why: 'away' }, ''])
  // The answer of the first one got lost, and then someone else came.
  const other = await issue([LOST, ISSUED], 'not_found', false, ['here', 'away'])
  assert.deepEqual([other.outcome, other.asked], [{ is: 'unknown', problem: null, outdated: false }, 'issue'])
})

test('no answer about who is here is not a yes', async () => {
  const later = await issue([ISSUED], 'not_found', false, ['silent', 'here'])
  assert.deepEqual([later.outcome.is, later.asked, later.waits], ['issued', 'issue', [1_000]])
  const never = await issue([ISSUED], 'not_found', false, ['silent'])
  assert.deepEqual([never.outcome, never.asked], [{ is: 'not_asked', why: 'silent' }, ''])
  // After a request that got lost, only the document says something.
  const after = await issue([LOST], ISSUED, false, ['here', 'silent'])
  assert.deepEqual([after.outcome.is, after.asked], ['issued', 'issue find'])
  assert.equal((await issue([ISSUED], 'not_found', true, ['silent'])).outcome.is, 'unknown')
})

test('a company that does not open is not asked again, and nothing goes out', async () => {
  const none = await issue([ISSUED], 'not_found', false, ['unavailable'])
  assert.deepEqual([none.outcome, none.asked, none.waits], [{ is: 'not_asked', why: 'unavailable' }, '', []])
  // Nobody can know what happened to the one that got lost, until someone looks at the company.
  const lost = await issue([LOST, ISSUED], ISSUED, false, ['here', 'unavailable'])
  assert.deepEqual([lost.outcome, lost.asked], [{ is: 'unknown', problem: null, outdated: false, isUnavailable: true }, 'issue'])
})

test('nothing is asked for whoever went somewhere else', async () => {
  const before = await issue([ISSUED], 'not_found', false, ['here'], 'before')
  assert.deepEqual([before.outcome, before.asked], [{ is: 'not_asked', why: 'away' }, ''])
  // It was already sent, and it can't be called back.
  const sent = await issue([ISSUED], 'not_found', false, ['here'], 'asking')
  assert.deepEqual([sent.outcome.is, sent.asked], ['issued', 'issue'])
  for (const when of ['asking', 'waiting'] as const) {
    const lost = await issue([LOST, ISSUED], ISSUED, false, ['here'], when)
    assert.deepEqual([lost.outcome, lost.asked], [{ is: 'unknown', problem: null, outdated: false }, 'issue'], when)
  }
  const busy = await issue(['try_again', ISSUED], 'not_found', false, ['here'], 'waiting')
  assert.deepEqual([busy.outcome, busy.asked], [{ is: 'not_asked', why: 'away' }, 'issue'])
})

test('a busy server did nothing, and says so', async () => {
  const { outcome, asked } = await issue(['try_again'])
  assert.deepEqual(outcome, { is: 'refused', problem: problems.try_again })
  assert.equal(asked, 'issue issue issue issue')
  // After an answer that got lost, it no longer says it about the first one.
  assert.equal((await issue([LOST, 'try_again'])).outcome.is, 'unknown')
})

test('waits as long as the server asks', async () => {
  const seconds = problems.try_again.retry_after ?? 0
  const { waits } = await issue(['try_again', ISSUED])
  assert.deepEqual(waits, [Math.max(1_000, seconds * 1000)])
})

test('an old page does not repeat, and looks for the document', async () => {
  const { outcome, asked } = await issue([OUTDATED])
  assert.deepEqual(outcome, { is: 'unknown', problem: null, outdated: true })
  assert.equal(asked, 'issue find')
})

test('not finding the document proves nothing, and asking again gives it', async () => {
  // The first request can still be waiting, so "it doesn't exist" isn't an answer.
  for (const found of ['not_found', 'company_stopped', LOST] as const) {
    assert.equal((await issue(['series_closed'], found, true)).outcome.is, 'unknown')
  }
  assert.equal((await issue([ISSUED], 'not_found', true)).outcome.is, 'issued')
  assert.equal((await issue(['series_closed'], ISSUED, true)).outcome.is, 'issued')
})
