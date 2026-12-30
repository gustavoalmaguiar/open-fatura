// SPDX-License-Identifier: AGPL-3.0-or-later
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { problems } from '../contract/examples.ts'
import { Creations } from './creations.ts'
import type { AnyAnswer } from './saver.ts'

const LOST = { ok: false, problem: null, outdated: false } as const
const refused = (code: keyof typeof problems) => ({ ok: false, problem: problems[code] }) as const

/** What the server has, by its identifier. `says` is what comes back each time, and `null` is the truth. */
function server(...says: (AnyAnswer<string> | null)[]) {
  const has = new Map<string, string>()
  const asked: string[] = []
  /** What reading gives, before the truth. */
  const reads: AnyAnswer<string>[] = []
  let ids = 0
  const creations = new Creations<string, string>(() => `id ${(ids += 1)}`)
  const create = (content: string) =>
    creations.create(content, {
      create: async (id) => {
        asked.push(`${id}: ${content}`)
        const said = says.shift() ?? null
        if (said && !said.ok && said.problem) return said
        if (has.has(id)) return refused('changed_meanwhile')
        has.set(id, content)
        return said ?? { ok: true, body: content }
      },
      read: async (id) => reads.shift() ?? { ok: true, body: has.get(id) ?? '' },
    })
  return { create, creations, has, asked, reads }
}

test('a refusal proves that nothing was created, so its identifier is never used again', async () => {
  const { create, creations, has, asked } = server(refused('invalid_fields'))
  assert.equal((await create('Corte')).ok, false)
  assert.equal(creations.mayExist('Corte'), false)
  assert.deepEqual(await create('Corte grande'), { ok: true, body: 'Corte grande' })
  creations.taken('Corte grande')
  // The first one again, and it writes over nothing.
  await create('Corte')
  assert.deepEqual(asked, ['id 1: Corte', 'id 2: Corte grande', 'id 3: Corte'])
  assert.deepEqual([...has.values()], ['Corte grande', 'Corte'])
})

test('without an answer the identifier stays, and only for the same content', async () => {
  const { create, creations, has, asked } = server(LOST)
  assert.deepEqual(await create('Corte'), LOST)
  assert.equal(creations.mayExist('Corte'), true)
  await create('Corte grande')
  // It had arrived. It's read, and not written again.
  assert.deepEqual(await create('Corte'), { ok: true, body: 'Corte' })
  assert.deepEqual(asked, ['id 1: Corte', 'id 2: Corte grande', 'id 1: Corte'])
  assert.equal(has.size, 2)
  // The server may still do it after this answer.
  const slow = server(refused('internal_error'))
  await slow.create('Corte')
  assert.equal(slow.creations.mayExist('Corte'), true)
  await slow.create('Corte')
  assert.deepEqual(slow.asked, ['id 1: Corte', 'id 1: Corte'])
})

test('a server that is busy says nothing about the request that got lost before', async () => {
  const { create, creations, has, asked } = server(LOST, refused('try_again'), refused('invalid_fields'))
  for (const _ of [1, 2, 3]) {
    assert.equal((await create('Corte')).ok, false)
    assert.equal(creations.mayExist('Corte'), true)
  }
  assert.deepEqual(await create('Corte'), { ok: true, body: 'Corte' })
  assert.deepEqual([new Set(asked).size, has.size], [1, 1])
  // Busy the first time, nothing was created, and there is nothing to say.
  const busy = server(refused('try_again'))
  await busy.create('Corte')
  assert.equal(busy.creations.mayExist('Corte'), false)
})

test('what was created and nobody took is the same one, and is not asked for again', async () => {
  const { create, creations, has, asked } = server()
  await create('Corte')
  assert.deepEqual(await create('Corte'), { ok: true, body: 'Corte' })
  assert.deepEqual([asked.length, has.size], [1, 1])
  // Once they have it, one more like it is another one, with another identifier.
  creations.taken('Corte')
  await create('Corte')
  assert.deepEqual(asked, ['id 1: Corte', 'id 2: Corte'])
})

test('asking again while the first one is on its way waits for it', async () => {
  let arrives = (_: AnyAnswer<string>) => {}
  let times = 0
  const creations = new Creations<string, string>()
  const requests = {
    create: () => {
      times += 1
      return new Promise<AnyAnswer<string>>((resolve) => (arrives = resolve))
    },
    read: async () => LOST,
  }
  const both = [creations.create('Corte', requests), creations.create('Corte', requests)]
  await Promise.resolve()
  arrives({ ok: true, body: 'Corte' })
  assert.deepEqual(await Promise.all(both), [{ ok: true, body: 'Corte' }, { ok: true, body: 'Corte' }])
  assert.equal(times, 1)
})

test('a refusal after a request without an answer is only about itself', async () => {
  const { create, creations, has, asked } = server(refused('internal_error'), refused('second_copy_stopped'))
  await create('Corte')
  await create('Corte')
  assert.equal(creations.mayExist('Corte'), true)
  // The server did the first one in the meantime.
  has.set('id 1', 'Corte')
  assert.deepEqual(await create('Corte'), { ok: true, body: 'Corte' })
  assert.deepEqual(asked, ['id 1: Corte', 'id 1: Corte', 'id 1: Corte'])
  assert.equal(has.size, 1)
})

test('an identifier that the server already has stays, also when it could not be read', async () => {
  const { create, creations, has, asked, reads } = server()
  // It got there by a request that this page knows nothing of.
  has.set('id 1', 'Corte')
  reads.push(refused('try_again'))
  assert.equal((await create('Corte')).ok, false)
  assert.equal(creations.mayExist('Corte'), true)
  assert.deepEqual(await create('Corte'), { ok: true, body: 'Corte' })
  assert.deepEqual(asked, ['id 1: Corte', 'id 1: Corte'])
  assert.equal(has.size, 1)
})
