// SPDX-License-Identifier: AGPL-3.0-or-later
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { hasOnlySums } from './laws.ts'

test('it says that the paper only has the sums when the laws do not fit in it', () => {
  const of = (kind: 'IRS' | 'IRC' | 'IS', ...laws: string[]) => laws.map((description) => ({ kind, description }))
  assert.equal(hasOnlySums([]), false)
  // The same law twice is one, and a tax with a single law takes no room.
  assert.equal(hasOnlySums(of('IRS', 'A', 'B', 'A', 'C')), false)
  assert.equal(hasOnlySums([...of('IRS', 'A', 'B', 'C'), ...of('IS', '22.2')]), false)
  assert.equal(hasOnlySums(of('IRS', 'A', 'B', 'C', 'D')), true)
  assert.equal(hasOnlySums([...of('IRS', 'A', 'B'), ...of('IS', '1', '2')]), true)
})
