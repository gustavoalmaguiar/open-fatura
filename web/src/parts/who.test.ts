// SPDX-License-Identifier: AGPL-3.0-or-later
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { whoIs } from './who.ts'

test('whoever has no name is shown by the NIF', () => {
  assert.equal(whoIs({ name: null, nif: '599999993' }), 'NIF 599999993')
  assert.equal(whoIs({ name: 'Ana', nif: '599999993' }), 'Ana')
  assert.equal(whoIs({ name: 'Ana', nif: null }), 'Ana')
})
