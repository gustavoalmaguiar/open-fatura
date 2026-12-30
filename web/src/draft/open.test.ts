// SPDX-License-Identifier: AGPL-3.0-or-later
// What the server says about a draft is always about what is saved, and never about what is still on the way.
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { examples, problems } from '../contract/examples.ts'
import type { Draft, DraftCheck, SaveDraft } from '../contract/types.ts'
import { emptyDraft, writtenFrom, type Written } from './content.ts'
import { OpenDraft } from './open.ts'
import type { AnyAnswer } from './saver.ts'

const example = examples.getDraft.answer as Draft

/** Its total is the number of lines that are saved, to see which ones were checked. */
function server() {
  const state = { draft: null as SaveDraft | null, revision: 0, checks: 0, silent: false }
  const later = <Body>(body: Body) => new Promise<Body>((resolve) => setTimeout(() => resolve(body), 5))
  return {
    state,
    save: async (_: number | null, content: SaveDraft) => {
      await later(null)
      state.draft = content
      state.revision += 1
      return { ok: true, body: { id: example.id, revision: state.revision, changed_at: 0 } } as const
    },
    read: async () => ({ ok: true, body: { ...example, revision: state.revision } }) as const,
    check: async () => {
      state.checks += 1
      const [lines, revision] = [state.draft?.lines.length ?? 0, state.revision]
      await later(null)
      if (state.silent) return { ok: false, problem: null, outdated: false } as const
      if (!state.draft) return { ok: false, problem: problems.not_found } as const
      const totals = { taxes: [], net: '0.00', vat: '0.00', gross: `${lines}.00`, lines_add_up: true, settled: null }
      return { ok: true, body: { ...examples.checkDraft.answer, revision, totals } as DraftCheck } as const
    },
  }
}

const lines = writtenFrom(example).lines
const empty = emptyDraft('a')
const withLines = (many: number): Written => ({ ...empty, customer: { is: 'final_consumer' }, lines: lines.slice(0, many) })
const gross = (draft: OpenDraft) => draft.state.checked?.check.totals?.gross

test('the total is of the lines that are on the screen, or says that it is not', async () => {
  const draft = new OpenDraft(example.id, server(), empty)
  draft.write(withLines(0))
  assert.equal(await draft.settle(), true)
  assert.equal(gross(draft), '0.00')
  const seen: string[] = []
  draft.subscribe(() => draft.state.isCurrent && seen.push(`${draft.state.written.lines.length} ${gross(draft)}`))
  draft.write(withLines(1))
  assert.equal(draft.state.isCurrent, false)
  draft.write(withLines(2))
  assert.equal(await draft.settle(), true)
  assert.equal(gross(draft), '2.00')
  assert.deepEqual([...new Set(seen)], ['2 2.00'])
})

test('settles only when the server said what it thinks', async () => {
  const requests = server()
  const draft = new OpenDraft(example.id, requests, empty)
  draft.write(withLines(1))
  requests.state.silent = true
  assert.equal(await draft.settle(), false)
  assert.ok(draft.state.checkFailures > 0)
  requests.state.silent = false
  assert.equal(await draft.settle(), true)
})

test('another customer record needs another check, with the same draft', async () => {
  const requests = server()
  const draft = new OpenDraft(example.id, requests, empty)
  draft.write(withLines(1))
  await draft.settle()
  const { checks } = requests.state
  draft.recordChanged()
  assert.equal(draft.state.isCurrent, false)
  assert.equal(await draft.settle(), true)
  assert.equal(requests.state.checks, checks + 1)
})

test('what was said before a record changed is never current again, not even if the answer gets lost', async () => {
  const requests = server()
  const draft = new OpenDraft(example.id, requests, empty)
  draft.write(withLines(1))
  await draft.settle()
  requests.state.silent = true
  draft.recordChanged()
  await draft.check()
  assert.equal(draft.state.isCurrent, false)
  requests.state.silent = false
  await draft.check()
  assert.equal(draft.state.isCurrent, true)
})

test('a record that someone else corrected is checked again', async () => {
  const requests = server()
  const [customer] = [writtenFrom(example).customer]
  assert.ok(customer.is === 'record')
  const draft = new OpenDraft(example.id, requests, empty)
  draft.write({ ...withLines(1), customer })
  await draft.settle()
  const { checks } = requests.state
  // It comes with the draft when the page looks at it again, and the draft is the same.
  draft.saver.take({ ...example, revision: requests.state.revision, customer: { ...customer.customer, address: 'Outra rua, 9' } })
  assert.equal(draft.state.isCurrent, false)
  await draft.settle()
  assert.equal(requests.state.checks, checks + 1)
})

test('each check without an answer counts, so that someone can try again after each one', async () => {
  const requests = server()
  const draft = new OpenDraft(example.id, requests, empty)
  draft.write(withLines(1))
  requests.state.silent = true
  await draft.saver.flush()
  await draft.check()
  const first = draft.state.checkFailures
  await draft.check()
  assert.deepEqual([first > 0, draft.state.checkFailures], [true, first + 1])
  requests.state.silent = false
  await draft.check()
  assert.deepEqual([draft.state.checkFailures, draft.state.isCurrent], [0, true])
})

test('goes back one thing at a time, and letters in the same field are one', () => {
  const draft = new OpenDraft(example.id, server(), withLines(1))
  const [line] = draft.state.written.lines
  const price = (text: string): Written => ({ ...draft.state.written, lines: [{ ...line!, price: text }] })
  draft.write(price('4'), 'preço', 'price-1')
  draft.write(price('41'), 'preço', 'price-1')
  draft.endGroup()
  draft.write(price('5'), 'preço', 'price-1')
  assert.equal(draft.undo(), 'preço')
  assert.equal(draft.state.written.lines[0]!.price, '41')
  draft.undo()
  assert.equal(draft.state.written.lines[0]!.price, line!.price)
  assert.equal(draft.undo(), null)
})

test('going back never brings what a record had before someone corrected it', () => {
  const before = { id: 'one', code: null, nif: '123456788', name: null, address: null, city: null, postal_code: null, country: null, is_taxable_person: false }
  const draft = new OpenDraft(example.id, server(), { ...withLines(1), customer: { is: 'record', customer: before } })
  draft.write({ ...draft.state.written, lines: [] }, 'linha')
  const now = { ...before, nif: '123456789' }
  draft.write({ ...draft.state.written, customer: { is: 'record', customer: now } })
  draft.recordChanged(now)
  assert.equal(draft.undo(), 'linha')
  // The lines come back, and the customer is as the invoice goes out.
  assert.deepEqual([draft.state.written.lines.length, draft.state.written.customer], [1, { is: 'record', customer: now }])
  // Also when the answer only comes after someone else was chosen, who stays.
  draft.write({ ...draft.state.written, customer: { is: 'final_consumer' } }, 'cliente')
  const last = { ...now, name: 'Rui Exemplo' }
  draft.recordChanged(last)
  assert.deepEqual(draft.state.written.customer, { is: 'final_consumer' })
  assert.equal(draft.undo(), 'cliente')
  assert.deepEqual(draft.state.written.customer, { is: 'record', customer: last })
})

/** With the record as it is in another tab. */
function withRecord(address: string) {
  const requests = server()
  const now = { ...example.customer!, address }
  return { now, requests: { ...requests, read: async () => ({ ok: true, body: { ...example, revision: requests.state.revision, customer: now } }) as const } }
}
const settled = async (draft: OpenDraft) => {
  await draft.saver.flush()
  await new Promise((resolve) => setTimeout(resolve, 20))
}

test('going back to a customer whose record changed in another tab shows what it has now', async () => {
  const { requests, now } = withRecord('Rua Nova, 2')
  const draft = new OpenDraft(example.id, requests, { ...withLines(1), customer: { is: 'record', customer: example.customer! } })
  draft.write({ ...draft.state.written, customer: { is: 'final_consumer' } }, 'cliente')
  await settled(draft)
  draft.undo()
  await settled(draft)
  assert.deepEqual(draft.state.written.customer, { is: 'record', customer: now })
})

test('of two answers about a record that come in another order, the page ends with what the server has', async () => {
  const { requests, now } = withRecord('Rua Nova, 2')
  const draft = new OpenDraft(example.id, requests, { ...withLines(1), customer: { is: 'record', customer: example.customer! } })
  draft.write({ ...draft.state.written, lines: [] }, 'linha')
  await settled(draft)
  for (const customer of [now, { ...now, address: 'Rua Velha, 1' }]) {
    draft.write({ ...draft.state.written, customer: { is: 'record', customer } })
    draft.recordChanged(customer)
  }
  await settled(draft)
  assert.deepEqual(draft.state.written.customer, { is: 'record', customer: now })
  // And so does what going back brings.
  draft.undo()
  assert.deepEqual(draft.state.written.customer, { is: 'record', customer: now })
})

const LOST = { ok: false, problem: null, outdated: false } as const

/** Requests to issue that are answered when the test says. */
function asking(draft: OpenDraft) {
  const answers: ((answer: AnyAnswer<string>) => void)[] = []
  return { answers, ask: () => draft.asks(() => new Promise<AnyAnswer<string>>((resolve) => answers.push(resolve))) }
}

test('it is on its way until the last request has an answer, and not only the newest one', async () => {
  const draft = new OpenDraft(example.id, server(), example)
  const { answers, ask } = asking(draft)
  assert.deepEqual([draft.state.isAsking, draft.wasSent], [false, false])
  const all = [ask(), ask(), ask()]
  assert.deepEqual([draft.state.isAsking, draft.wasSent], [true, true])
  answers[2]!(LOST)
  answers[0]!({ ok: false, problem: problems.try_again })
  await Promise.all([all[0], all[2]])
  assert.deepEqual([draft.state.isAsking, draft.state.wasLost], [true, true])
  answers[1]!({ ok: true, body: 'document' })
  await all[1]
  assert.deepEqual([draft.state.isAsking, draft.state.isIssued], [false, true])
})

test('what someone asked for from another page is in doubt until something else is saved', async () => {
  const draft = new OpenDraft(example.id, server(), withLines(1))
  await draft.settle()
  assert.equal(draft.state.mayBeOut, false)
  draft.setAskedBefore()
  // Not finding it now isn't knowing that it never goes out.
  draft.setLooked()
  assert.deepEqual([draft.state.mayBeOut, draft.state.wasLost], [true, false])
  draft.write(withLines(2))
  await draft.settle()
  assert.equal(draft.state.mayBeOut, false)
  draft.write(withLines(1))
  await draft.settle()
  assert.equal(draft.state.mayBeOut, true)
})

test('what had no answer may still go out for as long as that is what is saved', async () => {
  const draft = new OpenDraft(example.id, server(), withLines(1))
  await draft.settle()
  const { answers, ask } = asking(draft)
  // The server goes on with it after this answer too.
  const first = ask()
  answers[0]!({ ok: false, problem: problems.internal_error })
  await first
  draft.setLooked()
  assert.deepEqual([draft.state.wasLost, draft.state.wasLooked], [true, true])
  // Still on its way to the server, which would issue the old one.
  draft.write(withLines(2))
  assert.equal(draft.state.wasLost, true)
  await draft.settle()
  assert.equal(draft.state.wasLost, false)
  // A refusal of this one says nothing about that one, which is good again once everything is as it was.
  const second = ask()
  answers[1]!({ ok: false, problem: problems.draft_changed })
  await second
  assert.equal(draft.state.wasLost, false)
  draft.write(withLines(1))
  await draft.settle()
  assert.equal(draft.state.wasLost, true)
  const third = ask()
  answers[2]!(LOST)
  await third
  assert.equal(draft.state.wasLooked, false)
})
