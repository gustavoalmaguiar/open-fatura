// SPDX-License-Identifier: AGPL-3.0-or-later
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { examples } from '../contract/examples.ts'
import type { Document, DocumentLine, Draft, DraftCheck } from '../contract/types.ts'
import { differences, howItWentOut, isWhatWasReviewed, type Reviewed } from './reviewed.ts'

const draft = examples.getDraft.answer as Draft
const check = examples.checkDraft.answer as DraftCheck
const example = examples.issueDraft.answer as Document
const customer = { ...draft.customer!, nif: null }
const reviewed: Reviewed = { draft: { ...draft, customer }, check }

/** What the server issues from this draft. */
const lines = draft.lines.map((it): DocumentLine => ({
  ...(example.lines[0] as DocumentLine),
  product_id: it.product!.id,
  description: it.description ?? it.product!.description,
  // The same number, written in another way.
  quantity: `${it.quantity ?? '0'}${it.quantity?.includes('.') ? '0' : '.0'}`,
  unit_price: it.unit_price ?? '0',
  discount_percent: it.discount_percent,
  tax_region: it.tax_region,
  vat_category: it.vat_category as DocumentLine['vat_category'],
  vat_percent: it.vat_percent ?? '0',
  exemption_code: it.exemption_code,
  tax_point_date: it.tax_point_date ?? check.date,
}))
const { code: _, is_taxable_person: __, ...given } = customer
const issued: Document = {
  ...example,
  series_id: draft.series_id,
  date: check.date,
  customer: { ...given, nif: '999999990' },
  lines,
  totals: check.totals ?? example.totals,
}

test('a document that says the same is the one that was reviewed', () => {
  assert.equal(isWhatWasReviewed(reviewed, issued), true)
})

test('anything else that goes in the document makes it another one', () => {
  const [first, ...others] = lines as [DocumentLine]
  const line = (change: Partial<DocumentLine>): Partial<Document> => ({ lines: [{ ...first, ...change }, ...others] })
  const changes: Partial<Document>[] = [
    // The lines without a day of their own have the one of the document.
    { date: '2020-01-01', lines: lines.map((it) => ({ ...it, tax_point_date: it.tax_point_date === check.date ? '2020-01-01' : it.tax_point_date })) },
    { series_id: 'outra' },
    { customer: { ...issued.customer, nif: '599999993' } },
    ...(['id', 'name', 'address', 'city', 'postal_code', 'country'] as const).map((it) => ({ customer: { ...issued.customer, [it]: 'outra' } })),
    { customer: { ...issued.customer, id: null } },
    { lines: [] },
    line({ product_id: 'outro' }),
    line({ description: 'Outra coisa' }),
    line({ vat_category: first.vat_category === 'RED' ? 'NOR' : 'RED' }),
    line({ quantity: '99' }),
    line({ unit_price: '99' }),
    line({ discount_percent: '9' }),
    line({ vat_percent: '9' }),
    line({ tax_region: 'PT-MA' }),
    line({ exemption_code: 'M99' }),
    line({ tax_point_date: '2020-01-01' }),
    { totals: { ...issued.totals, gross: '1' } },
  ]
  for (const change of changes) assert.equal(isWhatWasReviewed(reviewed, { ...issued, ...change }), false, JSON.stringify(change))
})

test('how it was paid is also what was reviewed', () => {
  const one = { mechanism: 'TB', amount: '123.00', date: check.date } as const
  const kept = { kind: 'IRS', description: 'artigo 101.º', amount: '23.00' } as const
  // Without an amount or a day, it's all that there was to receive, on the day of the document.
  const paid: Reviewed = {
    draft: { ...reviewed.draft, payments: [{ mechanism: 'TB', amount: null, date: null }], withholdings: [kept] }, check: { ...check, to_receive: '123.0' },
  }
  const same = { ...issued, payments: [one], withholdings: [kept] }
  assert.equal(isWhatWasReviewed(paid, same), true)
  const changes: Partial<Document>[] = [
    { payments: [] }, { payments: [one, one] }, { payments: [{ ...one, mechanism: 'NU' }] }, { payments: [{ ...one, amount: '122.99' }] }, { payments: [{ ...one, date: '2020-01-01' }] },
    { withholdings: [] }, { withholdings: [{ ...kept, kind: 'IRC' }] }, { withholdings: [{ ...kept, amount: '1' }] }, { withholdings: [{ ...kept, description: 'outro' }] },
    { waives_withholding: true },
  ]
  for (const change of changes) assert.equal(isWhatWasReviewed(paid, { ...same, ...change }), false, JSON.stringify(change))
  const said = (after: Partial<Draft>) => differences(paid, { ...paid, draft: { ...paid.draft, ...after } })
  assert.deepEqual(said({ payments: [{ mechanism: 'NU', amount: null, date: null }] }), ['Como foi pago'])
  // The same thing, written by whoever chose it one by one.
  assert.deepEqual(said({ payments: [{ mechanism: 'TB', amount: '123.0', date: check.date }] }), ['Os dados de uma ficha'])
})

test('a document that someone else issued first says so, even if it is the same', () => {
  const by = (user_code: string, change: Partial<Document> = {}) => howItWentOut(reviewed, { ...issued, user_code, ...change }, 'lia')
  assert.equal(by('lia'), 'issued')
  assert.equal(by('rita'), 'by_other')
  // What is different in it matters more than who it was.
  assert.equal(by('rita', { lines: [] }), 'different')
  assert.equal(by('lia', { lines: [] }), 'different')
  assert.equal(howItWentOut(null, { ...issued, user_code: 'rita' }, 'lia'), 'by_other')
})
