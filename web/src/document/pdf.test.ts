// SPDX-License-Identifier: AGPL-3.0-or-later
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { examples } from '../contract/examples.ts'
import { bytesOf } from './pdf.ts'

test('gives back the same bytes', () => {
  assert.equal(new TextDecoder().decode(bytesOf(examples.printDocument.answer.pdf)), '%PDF-1.7\n%%EOF\n')
  const all = Uint8Array.from({ length: 256 }, (_, i) => i)
  assert.deepEqual(bytesOf(Buffer.from(all).toString('base64')), all)
})
