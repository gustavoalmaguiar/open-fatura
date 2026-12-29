// SPDX-License-Identifier: AGPL-3.0-or-later
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { examples, problems } from '../contract/examples.ts'
import type { SaveCustomer, SavedCustomer } from '../contract/types.ts'
import { contentOfRecord, RecordSaver } from './record.ts'

const start = examples.getCustomer.answer as SavedCustomer
const read = contentOfRecord(start.customer)
const LOST = { ok: false, problem: null, outdated: false } as const

/** One record, with the rules of the contract. */
function server(there: SavedCustomer | null) {
  const state = { there, loses: 0, saves: 0 }
  const put = (body: SaveCustomer) => {
    const customer = { ...body, id: start.customer.id, code: body.code ?? state.there?.customer.code ?? 'C9' }
    state.there = { ...start, customer, revision: (state.there?.revision ?? 0) + 1 }
  }
  return {
    state,
    put,
    requests: {
      save: async (revision: number | null, body: SaveCustomer) => {
        state.saves += 1
        const same = state.there && JSON.stringify(contentOfRecord(state.there.customer)) === JSON.stringify({ ...body, code: body.code ?? state.there.customer.code })
        if (!same) {
          if ((state.there?.revision ?? null) !== revision) return { ok: false, problem: problems.changed_meanwhile } as const
          put(body)
        }
        if (state.loses > 0) {
          state.loses -= 1
          return LOST
        }
        return { ok: true, body: state.there! } as const
      },
      read: async () => ({ ok: true, body: state.there! }) as const,
    },
  }
}

test('a lost answer never makes two customers, even if they went on writing', async () => {
  const { state, requests } = server(null)
  state.loses = 1
  const saver = new RecordSaver(requests, null)
  const mine = { ...read, code: null }
  assert.equal((await saver.save(mine)).is, 'silent')
  const again = await saver.save({ ...mine, city: 'Porto' })
  assert.ok(again.is === 'saved')
  assert.deepEqual([again.saved.customer.city, again.saved.customer.code], ['Porto', 'C9'])
})

test('what was saved from here is not of someone else when it is changed again', async () => {
  const { put, requests } = server(null)
  const saver = new RecordSaver(requests, null)
  const mine = { ...read, code: null }
  assert.equal((await saver.save(mine)).is, 'saved')
  const again = await saver.save({ ...mine, city: 'Porto' })
  assert.ok(again.is === 'saved')
  assert.equal(again.saved.customer.city, 'Porto')
  // Someone else did change it now, so they decide.
  put({ ...read, city: 'Braga' })
  assert.equal((await saver.save({ ...mine, city: 'Aveiro' })).is, 'conflict')
})

test('keeps what someone else corrected in another part', async () => {
  const { put, requests } = server(start)
  const saver = new RecordSaver(requests, start)
  put({ ...read, name: 'Outro Nome, Lda.' })
  const done = await saver.save({ ...read, city: 'Porto' })
  assert.ok(done.is === 'saved')
  assert.deepEqual([done.saved.customer.name, done.saved.customer.city], ['Outro Nome, Lda.', 'Porto'])
})

test('an address is never half of each one', async () => {
  for (const choice of ['mine', 'theirs'] as const) {
    const { put, requests } = server(start)
    const saver = new RecordSaver(requests, start)
    put({ ...read, address: 'Rua Nova, 5', city: 'Braga' })
    const mine = { ...read, postal_code: '4000-002', name: 'Outro Nome, Lda.' }
    const conflict = await saver.save(mine)
    assert.ok(conflict.is === 'conflict')
    assert.deepEqual(conflict.parts, ['address'])
    const done = await saver.choose(mine, conflict, choice)
    assert.ok(done.is === 'saved')
    const { address, city, postal_code, name } = done.saved.customer
    assert.equal(name, 'Outro Nome, Lda.')
    const expected = choice === 'mine' ? [read.address, read.city, '4000-002'] : ['Rua Nova, 5', 'Braga', read.postal_code]
    assert.deepEqual([address, city, postal_code], expected)
  }
})

test('a refusal in the middle does not lose what someone else corrected', async () => {
  const { put, state, requests } = server(start)
  const refuses = { ...requests, save: async (revision: number | null, body: SaveCustomer) => {
    const isOld = revision !== state.there!.revision
    return !isOld && body.country === 'XX' ? ({ ok: false, problem: problems.invalid_fields } as const) : requests.save(revision, body)
  } }
  const saver = new RecordSaver(refuses, start)
  put({ ...read, name: 'Outro Nome, Lda.' })
  // The form still has the old name, and only the country is wrong.
  const mine = { ...read, city: 'Porto', country: 'XX' }
  assert.equal((await saver.save(mine)).is, 'refused')
  const done = await saver.save({ ...mine, country: 'PT' })
  assert.ok(done.is === 'saved')
  assert.deepEqual([done.saved.customer.name, done.saved.customer.city], ['Outro Nome, Lda.', 'Porto'])
})

test('what was chosen stays chosen, until the person writes it again', async () => {
  const { put, state, requests } = server(start)
  const saver = new RecordSaver(requests, start)
  put({ ...read, name: 'Nome Deles' })
  const mine = { ...read, name: 'Nome Meu', city: 'Porto' }
  const conflict = await saver.save(mine)
  assert.ok(conflict.is === 'conflict')
  state.loses = 1
  // The answer gets lost, and the form still has what the person wrote.
  assert.equal((await saver.choose(mine, conflict, 'theirs')).is, 'silent')
  const again = await saver.save(mine)
  assert.ok(again.is === 'saved')
  assert.deepEqual([again.saved.customer.name, again.saved.customer.city], ['Nome Deles', 'Porto'])
  const last = await saver.save({ ...mine, name: 'Nome Final' })
  assert.ok(last.is === 'saved')
  assert.equal(last.saved.customer.name, 'Nome Final')
})
