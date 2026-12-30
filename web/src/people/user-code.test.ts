// SPDX-License-Identifier: AGPL-3.0-or-later
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { isSameName, proposedCode } from './user-code.ts'

test('the first name, as the server takes it', () => {
  assert.equal(proposedCode('Conceição Exemplo', []), 'conceicao')
  assert.equal(proposedCode("  D'Artagnan  ", []), 'd')
  assert.equal(proposedCode('Ana-Rita Exemplo', []), 'ana')
  for (const name of ['', '   ', '—', '王']) assert.equal(proposedCode(name, []), '', name)
})

test('never one that someone has or had', () => {
  assert.equal(proposedCode('Rita Exemplo Modelo', ['Rita']), 'rita.modelo')
  assert.equal(proposedCode('Rita', ['rita', 'rita2']), 'rita3')
  assert.equal(proposedCode('Rita Modelo', ['rita', 'rita.modelo']), 'rita2')
})

test('it always fits', () => {
  const long = 'a'.repeat(40)
  const [one, two, three] = [proposedCode(long, []), proposedCode(`${long} Exemplo`, ['a'.repeat(30)]), proposedCode(`${'b'.repeat(29)} Exemplo`, ['b'.repeat(29)])]
  for (const it of [one, two, three]) {
    assert.ok(it.length <= 30, it)
    assert.match(it, /^[a-z0-9._@-]+$/)
  }
  assert.equal(two, `${'a'.repeat(29)}2`)
})

test('a name is the same however it is written, and nothing is not a name', () => {
  assert.ok(isSameName('Conceição  Exemplo', ' conceicao exemplo '))
  assert.ok(!isSameName('Rita Exemplo', 'Rita'))
  assert.ok(!isSameName('', ' '))
})
