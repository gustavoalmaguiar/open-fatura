// SPDX-License-Identifier: AGPL-3.0-or-later
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { examples } from '../contract/examples.ts'
import type { Draft, DraftCheck, FieldProblem } from '../contract/types.ts'
import { contentOf, emptyDraft, writtenFrom, type Line } from './content.ts'
import { at, netsOf, namelessOf, oddsOf, problemsOf } from './found.ts'
import { lineText } from './line-text.ts'

const example = writtenFrom(examples.getDraft.answer as Draft)
const [first] = example.lines as [Line]
const written = { ...example, lines: [{ ...first, price: '40', quantity: '1' }] }
const check = examples.checkDraft.answer as DraftCheck
const zero = { code: 'zero_price', pointer: '/lines/0/unit_price', line: 1, field: 'unit_price', value: null, detail: 'É zero.' } as unknown as FieldProblem
const checked = {
  check: { ...check, lines: [{ ...check.lines[0]!, net: '40.00' }], warnings: [zero], problems: [zero] },
  keys: [first.key],
  content: contentOf(written),
  customer: written.customer,
}
const priced = (price: string) => ({ ...written, lines: [{ ...written.lines[0]!, price }] })

test('the same number written in another way is still what the server checked', () => {
  // Leaving the field writes `40,00` where there was `40`.
  for (const [price, isSame] of [['40', true], ['40,00', true], ['40,000', true], ['41', false], ['', false]] as const) {
    const state = { checked, written: priced(price), saving: { is: 'saved' }, revision: 1 } as const
    assert.equal(netsOf(state).get(first.key), isSame ? '40.00' : undefined, price)
    assert.equal(oddsOf(state, []).length, isSame ? 1 : 0, price)
    assert.equal(problemsOf(state).length, isSame ? 1 : 0, price)
  }
})

test('an invoice that nobody began says what is missing, without asking the server', () => {
  const empty = { checked: null, written: emptyDraft('a'), saving: { is: 'saved' }, revision: null } as const
  assert.deepEqual(problemsOf(empty).map((it) => [it.at, it.isMissing]), [[at.customer, true], [at.newLine, true]])
  const withCustomer = { ...empty, written: { ...empty.written, customer: { is: 'final_consumer' } } } as const
  assert.deepEqual(problemsOf(withCustomer).map((it) => it.at), [at.newLine])
})

test('what is wrong with a discount is where it can be taken out, and goes away with it', () => {
  const line = { ...written.lines[0]!, discount_percent: '3.14159' }
  const discounted = { ...written, lines: [line] }
  const about = { ...zero, code: 'too_precise', field: 'discount_percent', detail: 'O valor tem demasiados algarismos.' } as unknown as FieldProblem
  const of = { ...checked, check: { ...checked.check, warnings: [], problems: [about] }, content: contentOf(discounted) }
  const state = { checked: of, written: discounted, saving: { is: 'saved' }, revision: 1 } as const
  assert.deepEqual(problemsOf(state), [
    { at: at.line('price', first.key), text: 'Linha 1, desconto: tem casas decimais a mais para se fazer a conta. Aqui só se consegue tirar o desconto todo, e o total muda.', isMissing: false },
  ])
  const without = { ...discounted, lines: [{ ...line, discount_percent: '0' }] }
  assert.deepEqual(problemsOf({ ...state, written: without }), [])
})

test('an odd VAT rate is said until the region, the kind or the rate changes', () => {
  const about = { ...zero, code: 'unusual_vat_rate', field: null, detail: 'Confirme a região.' } as unknown as FieldProblem
  const state = (change: Partial<Line>) => ({
    checked: { ...checked, check: { ...checked.check, warnings: [about] } }, written: { ...written, lines: [{ ...written.lines[0]!, ...change }] },
  })
  const said = (change: Partial<Line>) => oddsOf(state(change), []).map((it) => [it.at, it.text])
  assert.deepEqual(said({}), [[at.line('vat', first.key), 'Linha 1, IVA: confirme a região.']])
  assert.equal(said({ description: 'Outra' }).length, 1)
  for (const change of [{ tax_region: 'PT-AC' }, { vat_category: 'INT' }, { vat_percent: '13' }] as const) assert.deepEqual(said(change), [])
})

test('a free line is said once for each product', () => {
  const lines = ['a', 'b', 'c'].map((key, i): Line => ({ ...written.lines[0]!, key, product: { ...first.product!, id: i === 2 ? 'other' : 'same' } }))
  const free = { ...written, lines }
  const warnings = [1, 2, 3].map((line) => ({ ...zero, code: 'free_line', line, detail: 'Fica a zero.' }) as unknown as FieldProblem)
  const state = { checked: { ...checked, check: { ...checked.check, warnings }, keys: ['a', 'b', 'c'], content: contentOf(free) }, written: free }
  assert.deepEqual(oddsOf(state, []).map((it) => it.at), [at.line('price', 'a'), at.line('price', 'c')])
})

test('two versions of a line that are different never look the same', () => {
  const line = { ...first, vat_category: 'ISE', vat_percent: '0', exemption_code: 'M07' } as const
  const others: Partial<Line>[] = [
    { exemption_code: 'M10' }, { exemption_code: null }, { tax_point_date: '2026-12-01' }, { discount_percent: '10' },
    { price: '9' }, { quantity: '9' }, { description: 'Outra' }, { vat_category: 'NS' },
  ]
  const texts = [line, ...others.map((it) => ({ ...line, ...it }))].map(lineText)
  assert.equal(new Set(texts).size, texts.length, texts.join('\n'))
})

test('what was said about a record is not about the one that was corrected', () => {
  const customer = { is: 'record', customer: { ...(example.customer.is === 'record' ? example.customer.customer : assert.fail()) } } as const
  const about = { ...zero, code: 'customer_without_nif', field: 'customer.nif', line: null, detail: 'Precisa do NIF.' } as unknown as FieldProblem
  const state = { checked: { ...checked, check: { ...checked.check, warnings: [about] }, customer }, written: { ...written, customer } }
  assert.equal(oddsOf(state, []).length, 1)
  const corrected = { ...customer, customer: { ...customer.customer, is_taxable_person: false } }
  assert.equal(oddsOf({ ...state, written: { ...state.written, customer: corrected } }, []).length, 0)
})

test('of how it was paid, everything that the server found shows, and once', () => {
  const of = (code: string, pointer: string, detail: string) => ({ code, pointer, line: null, field: pointer.slice(1), value: null, detail }) as unknown as FieldProblem
  const day = of('paid_earlier', '/payments/0/date', 'Outro dia.')
  const less = of('paid_too_little', '/payments', 'Faltam 10,00 €.')
  const empty = of('required', '/payments/1/amount', 'Falta preencher isto.')
  const paid = { ...written, received: { is: 'part', amount: '5' } } as const
  const state = (problems: FieldProblem[], wrongReceived: (typeof written)['wrongReceived'] = []) =>
    ({ checked: { ...checked, check: { ...checked.check, problems, totals: null } }, written: { ...paid, wrongReceived }, saving: { is: 'saved' }, revision: 1 }) as const
  const texts = (...given: Parameters<typeof state>) => problemsOf(state(...given)).map((it) => it.text)
  assert.deepEqual(texts([day, day, less]), ['Outro dia.', 'Faltam 10,00 €.'])
  // The page says better what isn't a number, and the rest still shows.
  assert.deepEqual(texts([empty, day], [{ at: 'payments/1/amount', why: 'not_a_number' }]).length, 2)
  assert.ok(!texts([empty, day], [{ at: 'payments/1/amount', why: 'not_a_number' }]).includes('Falta preencher isto.'))
  assert.ok(texts([empty], [{ at: 'payments/0/amount', why: 'not_a_number' }]).includes('Falta preencher isto.'))
})

test('without knowing the series of the invoice it asks for it, and not again how it was paid', () => {
  const required = { code: 'required', pointer: '/payments', line: null, field: 'payments', value: null, detail: 'Falta preencher.' } as unknown as FieldProblem
  const state = { checked: { ...checked, check: { ...checked.check, problems: [required] } }, written: { ...written, received: { is: 'not_yet' } }, saving: { is: 'saved' }, revision: 1 } as const
  assert.deepEqual(problemsOf({ ...state, asksReceived: true, asksSeries: true }).map((it) => it.at), [at.series])
  assert.deepEqual(problemsOf({ ...state, asksReceived: true, asksSeries: false }).map((it) => it.at), [at.received])
})

test('that the customer has no name shows below them, and is not one of the things to look at', () => {
  const about = { code: 'customer_without_name', pointer: '/customer/name', line: null, field: 'customer.name', value: null, detail: 'Este cliente só tem o NIF.' } as unknown as FieldProblem
  const state = { checked: { ...checked, check: { ...checked.check, warnings: [about] } }, written }
  assert.deepEqual(oddsOf(state, []), [])
  assert.equal(namelessOf(state), 'Este cliente só tem o NIF.')
  assert.equal(namelessOf({ ...state, checked }), null)
  // It isn't about whoever they chose afterwards.
  assert.equal(namelessOf({ ...state, written: { ...written, customer: { is: 'final_consumer' } } }), null)
})
