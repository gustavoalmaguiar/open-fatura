// SPDX-License-Identifier: AGPL-3.0-or-later
import assert from 'node:assert/strict'
import { globSync, readFileSync } from 'node:fs'
import { join } from 'node:path'
import { test } from 'node:test'

test('nothing runs again only because the company was read again', () => {
  // Each time, the lists of series are other ones, also with the same series. In the review that read the invoice again while it was being
  // issued, and nobody heard what came of it.
  const folder = join(import.meta.dirname, '..')
  const found = globSync('**/*.{ts,tsx}', { cwd: folder }).flatMap((file) =>
    [...readFileSync(join(folder, file), 'utf8').matchAll(/\},\s*\[([^\]]*)\]\s*,?\s*\)/g)]
      .map((it) => it[1] ?? '')
      .filter((it) => /\b(series|paidSeries|allSeries)\b(?!\.length)/.test(it))
      .map((it) => `${file}: [${it}]`),
  )
  assert.deepEqual(found, [])
})
