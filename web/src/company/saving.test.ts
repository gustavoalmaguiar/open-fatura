// SPDX-License-Identifier: AGPL-3.0-or-later
// All that a company says of itself has one revision, and people change different parts of it.
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { examples, problems } from '../contract/examples.ts'
import type { Company } from '../contract/types.ts'
import { savePart } from './saving.ts'

const example = examples.getCompany.answer as Company

/** `others` is what someone else saves right before each request. */
function server(others: Partial<Company>[]) {
  const state = { company: { ...example, revision: 1 }, saves: 0 }
  return {
    state,
    save: async (revision: number, name: string) => {
      state.saves += 1
      const other = others.shift()
      if (other) state.company = { ...state.company, ...other, revision: state.company.revision + 1 }
      if (revision !== state.company.revision) return { ok: false, problem: problems.changed_meanwhile } as const
      state.company = { ...state.company, name, revision: revision + 1 }
      return { ok: true, body: { revision: revision + 1 } } as const
    },
    read: async () => ({ ok: true, body: state.company }) as const,
  }
}
const isSame = (one: Company, other: Company) => one.name === other.name
const FROM = { ...example, revision: 1 }

test('someone who changes another part at the same time is not in the way, and loses nothing', async () => {
  const { state, ...requests } = server([{ city: 'Braga' }, { address: 'Rua Nova, 2' }])
  assert.deepEqual(await savePart(requests, FROM, () => 'Nome Novo', isSame), { is: 'saved', revision: 4 })
  assert.deepEqual([state.company.name, state.company.city, state.company.address, state.saves], ['Nome Novo', 'Braga', 'Rua Nova, 2', 3])
})

test('someone who changes the same part is never erased without the person seeing it', async () => {
  const { state, ...requests } = server([{ name: 'De Outra Pessoa' }])
  const answer = await savePart(requests, FROM, () => 'Nome Novo', isSame)
  assert.ok(answer.is === 'changed')
  assert.deepEqual([answer.now.name, state.company.name, state.saves], ['De Outra Pessoa', 'De Outra Pessoa', 1])
  // They saw it, and want theirs.
  assert.equal((await savePart(requests, answer.now, () => 'Nome Novo', isSame)).is, 'saved')
  assert.equal(state.company.name, 'Nome Novo')
})

test('it stops when what it was about is gone, when it is refused, and when there is always someone else', async () => {
  const gone = server([])
  assert.equal((await savePart(gone, FROM, () => null, isSame)).is, 'changed')
  assert.equal(gone.state.saves, 0)
  const refused = { save: async () => ({ ok: false, problem: problems.not_allowed }) as const, read: gone.read }
  assert.deepEqual(await savePart(refused, FROM, () => 'x', isSame), { is: 'refused', refusal: { ok: false, problem: problems.not_allowed } })
  const busy = server(Array.from({ length: 20 }, (_, i) => ({ city: `Cidade ${i}` })))
  const answer = await savePart(busy, FROM, () => 'x', isSame)
  assert.ok(answer.is === 'refused' && answer.refusal.problem?.code === 'changed_meanwhile')
  assert.equal(busy.state.saves, 4)
})
