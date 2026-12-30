// SPDX-License-Identifier: AGPL-3.0-or-later
import assert from 'node:assert/strict'
import { globSync, readFileSync } from 'node:fs'
import { join } from 'node:path'
import { test } from 'node:test'
import { inThrees, isOfEntity, whoIs } from './who.ts'

test('whoever has no name is shown by the NIF', () => {
  assert.equal(whoIs({ name: null, nif: '123456789' }), 'NIF 123 456 789')
  assert.equal(whoIs({ name: 'Ana', nif: '123456789' }), 'Ana')
  assert.equal(whoIs({ name: 'Ana', nif: null }), 'Ana')
})

test('only a Portuguese NIF is divided, and only its first digit says that it is of an entity', () => {
  assert.deepEqual(['123456789', 'B12345678', '12345'].map(inThrees), ['123 456 789', 'B12345678', '12345'])
  assert.deepEqual(['123456789', '599999993', '999999990'].map(isOfEntity), [false, true, true])
})

test('nobody who gave the NIF is called a final consumer, because their name is missing and they are not', () => {
  // TypeScript says nothing of this one: `??` takes a customer without a name for no customer at all.
  const folder = join(import.meta.dirname, '..')
  const found = globSync('**/*.{ts,tsx}', { cwd: folder })
    .filter((it) => !it.endsWith('.test.ts'))
    .filter((it) => /customer\)?\??\.name\s*(\?\?|\|\|)|customer_name\s*(\?\?|\|\|)/.test(readFileSync(join(folder, it), 'utf8')))
  assert.deepEqual(found, [])
})
