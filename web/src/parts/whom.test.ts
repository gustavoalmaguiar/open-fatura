// SPDX-License-Identifier: AGPL-3.0-or-later
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { examples, problems } from '../contract/examples.ts'
import { callTo, mailTo, needsSomeone } from './whom.ts'

test('the links are only the address and the number, as each program reads them', () => {
  assert.equal(mailTo('apoio+faturas@exemplo.pt'), 'mailto:apoio%2Bfaturas@exemplo.pt')
  const { contact } = examples.getInstallation.answer
  assert.equal(callTo(contact.phone), 'tel:+351200000000')
})

test('somebody else is named at once only when asking again solves nothing', () => {
  const refusal = (code: keyof typeof problems) => ({ ...problems[code] })
  for (const code of ['company_unavailable', 'company_stopped', 'key_reused', 'second_copy_stopped', 'newer_document'] as const) assert.ok(needsSomeone(refusal(code)), code)
  for (const code of ['invalid_fields', 'changed_meanwhile', 'try_again', 'wrong_credentials'] as const) assert.ok(!needsSomeone(refusal(code)) && !needsSomeone(refusal(code)), code)
  assert.ok(needsSomeone({ code: 'invalid_replacement', errors: [{ code: 'required' }, { code: 'not_the_same_amount' }] }))
  assert.ok(!needsSomeone(null))
})

test('what can pass by itself only names somebody the second time', () => {
  for (const code of ['internal_error', 'signing_unavailable', 'month_takes_too_long'] as const) {
    const [one, two] = [{ ...problems[code] }, { ...problems[code] }]
    // The same refusal is drawn as many times as the page is.
    assert.deepEqual([needsSomeone(one), needsSomeone(one), needsSomeone(two), needsSomeone(two)], [false, false, true, true], code)
  }
})
