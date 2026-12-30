// SPDX-License-Identifier: AGPL-3.0-or-later
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { addressOf, readRoute, type Route } from './route.ts'

const company = '01980000-0000-7000-8000-000000000001'
const id = '01980000-0000-7000-a000-000000000001'

test('an address brings back the same place', () => {
  const places: Exclude<Route, { at: 'nowhere' }>[] = [
    { at: 'companies' },
    { at: 'sign_in' },
    { at: 'code', company },
    { at: 'company', company },
    { at: 'draft', company, id, isNew: true },
    { at: 'draft', company, id, isNew: false },
    { at: 'draft', company, id, isNew: false, wasLost: true },
    { at: 'review', company, id, wasLost: true },
    { at: 'review', company, id, wasLost: false },
    { at: 'document', company, id },
    { at: 'correct', company, id, why: null },
    { at: 'correct', company, id, why: 'returned' },
    { at: 'receive', company, id, of: [id], wasLost: false },
    { at: 'receive', company, id, of: [id, company], wasLost: true },
    { at: 'receipt', company, id },
    { at: 'cancel_receipt', company, id, why: null },
    { at: 'cancel_receipt', company, id, why: 'bounced' },
    { at: 'outstanding', company, customer: null, credited: false },
    { at: 'outstanding', company, customer: id, credited: true },
    { at: 'saft', company },
    { at: 'people', company },
    { at: 'invite', company },
    { at: 'person', company, id },
    { at: 'company_data', company, part: null },
    { at: 'company_data', company, part: 'name' },
    { at: 'company_data', company, part: 'kind' },
    { at: 'company_data', company, part: 'registration', line: null },
    { at: 'company_data', company, part: 'registration', line: 12 },
    { at: 'replace', company, id, invoice: company, note: id, step: 'answer', wasLost: false },
    { at: 'replace', company, id, invoice: company, note: id, step: 'review', wasLost: true },
  ]
  for (const place of places) assert.deepEqual(readRoute(addressOf(place)), place)
  assert.deepEqual(readRoute(`/empresas/${company}/`), { at: 'company', company })
  // Without the identifiers there is no telling what went out.
  assert.deepEqual(readRoute(`/empresas/${company}/documentos/${id}/substituir`), { at: 'document', company, id })
  assert.deepEqual(readRoute(`/empresas/${company.toUpperCase()}`), { at: 'company', company })
})

test('what is not an address of ours goes nowhere', () => {
  for (const address of ['/empresas', '/empresas/1', '/codigo', `/empresas/${company}/rascunhos`, '/x', `/empresas/${company}/rascunhos/..`]) {
    assert.equal(readRoute(address).at, 'nowhere', address)
  }
})
