// SPDX-License-Identifier: AGPL-3.0-or-later
import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { Day } from '../contract/types.ts'
import { newKept } from '../receive/content.ts'
import { t } from '../texts/index.ts'
import { isAllOfIt, leavesCashVat, newWay, NOT_PAID, paidOf, partOf, receivedFrom, seriesFor, type Paid, type Received, type Whole } from './received.ts'

const today = '2026-12-30' as Day
const around = { today, company: { nif: '599999993' } }
const whole = (change: Partial<Whole> = {}): Whole => ({ is: 'all', ways: [newWay('NU')], withheld: null, alsoWaived: false, kept: [], ...change })

test('only what was all received goes in the draft, and one way needs nothing else', () => {
  for (const received of [null, { is: 'not_yet' }, { is: 'part', amount: '50' }] as (Received | null)[]) {
    assert.deepEqual(paidOf(received, around), { paid: NOT_PAID, wrong: [] })
  }
  const { paid, wrong } = paidOf(whole(), around)
  assert.deepEqual([paid.payments, wrong], [[{ mechanism: 'NU', amount: null, date: null }], []])
})

test('what is half written is said, and goes as nothing', () => {
  const wrongOf = (received: Received) => paidOf(received, around).wrong.map((it) => `${it.at} ${it.why}`)
  assert.deepEqual(wrongOf({ is: 'part', amount: '' }), ['part empty'])
  assert.deepEqual(wrongOf({ is: 'part', amount: '0,00' }), ['part empty'])
  assert.deepEqual(wrongOf({ is: 'part', amount: 'x' }), ['part not_a_number'])
  assert.deepEqual(wrongOf(whole({ ways: [newWay(null, true)] })), ['payments/0/mechanism choose'])
  assert.deepEqual(wrongOf(whole({ ways: [{ ...newWay('NU'), amount: '20' }, newWay(null)] })), ['payments/1/mechanism choose', 'payments/1/amount empty'])
  assert.deepEqual(wrongOf(whole({ ways: [{ ...newWay('NU'), day: '31/02/2026' }] })), ['payments/0/date day'])
  const half = paidOf(whole({ withheld: 'yes', kept: [newKept()] }), around)
  assert.deepEqual([half.paid.withholdings, half.wrong.length > 0], [[{ kind: null, description: null, amount: null }], true])
})

test('what the server has is what someone finds when they come back', () => {
  assert.equal(receivedFrom(NOT_PAID), null)
  const paid = {
    payments: [{ mechanism: 'CH' as const, amount: '20.00', date: today }, { mechanism: 'OU' as const, amount: '3.50', date: today }],
    withholdings: [{ kind: 'IS' as const, description: '22.2', amount: '1.00' }], waives_withholding: false,
  }
  const received = receivedFrom(paid)
  assert.ok(received?.is === 'all')
  assert.deepEqual(received.ways.map((it) => [it.how, it.isRare, it.amount, it.day]), [['CH', true, '20,00', '30/12/2026'], ['OU', true, '3,50', '30/12/2026']])
  const again = paidOf(received, around)
  assert.deepEqual(again.wrong, [])
  assert.deepEqual([again.paid.payments.map((it) => [it.mechanism, Number(it.amount), it.date]), again.paid.withholdings.map((it) => [it.kind, it.description, Number(it.amount)])], [
    [['CH', 20, today], ['OU', 3.5, today]], [['IS', '22.2', 1]],
  ])
})

test('a part is less than the total', () => {
  assert.deepEqual(['122,99', '123', '124', '', 'x'].map((it) => isAllOfIt(it, '123.00')), [false, true, true, false, false])
  assert.equal(isAllOfIt('200', null), false)
  assert.deepEqual([partOf({ is: 'part', amount: '50,5' }), partOf({ is: 'part', amount: '' }), partOf(whole()), partOf(null)].map((it) => it && Number(it)), [50.5, null, null, null])
})

test('another answer goes back to the series that it had, and nobody chooses one for them', () => {
  const of = (...ids: string[]) => ids.map((id) => ({ id, cash_vat: id.startsWith('cash') }))
  const both = { series: of('cash', 'shop', 'web'), paidSeries: of('paid', 'paid 2') }
  const onlyCash = { series: of('cash', 'cash 2'), paidSeries: of('paid') }
  // The answer, the series now, the one before, and the one that it stays with.
  const table: ['paid' | 'not', string, string | null, string, typeof both][] = [
    ['paid', 'shop', null, 'paid', both],
    ['paid', 'shop', 'paid 2', 'paid 2', both],
    ['paid', 'paid 2', 'shop', 'paid 2', both],
    ['paid', 'cash', null, 'paid', both],
    ['not', 'paid', 'shop', 'shop', both],
    ['not', 'paid', 'web', 'web', both],
    // Whoever chose it goes back to it.
    ['not', 'paid', 'cash', 'cash', both],
    // The page loaded again, or it was somebody else, so nobody knows which one it was. It stays where it is, and the page asks.
    ['not', 'paid', null, 'paid', both],
    ['not', 'paid', 'gone', 'paid', both],
    ['not', 'paid', 'paid 2', 'paid', both],
    ['not', 'web', 'shop', 'web', both],
    ['not', 'cash', 'paid', 'cash', both],
    ['not', 'paid', null, 'paid', onlyCash],
    // With only one there is nothing to choose, whatever its VAT.
    ['not', 'paid', null, 'cash', { ...both, series: of('cash') }],
    ['not', 'paid', null, 'shop', { ...both, series: of('shop') }],
    ['not', 'paid', 'cash 2', 'cash 2', onlyCash],
    ['not', 'paid', null, 'paid', { ...both, series: [] }],
  ]
  for (const [answer, now, before, expected, kinds] of table) {
    const answers: Received[] = answer === 'paid' ? [whole()] : [{ is: 'not_yet' }, { is: 'part', amount: '50' }]
    for (const received of answers) assert.equal(seriesFor(received, { now, before }, kinds), expected, `${received.is}, now ${now}, before ${before}`)
  }
})

test('whoever leaves cash accounting hears it, also when nobody knows the series that they had', () => {
  const of = (...ids: string[]) => ids.map((id) => ({ id, cash_vat: id.startsWith('cash') }))
  for (const [before, all, expected] of [
    ['cash', of('cash', 'shop'), true], ['shop', of('cash', 'shop'), false], [null, of('cash', 'shop'), true], [null, of('shop', 'web'), false], [null, of(), false],
  ] as const) assert.equal(leavesCashVat(before, all), expected, `${before} of ${all.map((it) => it.id)}`)
})

test('two answers that are not the same never read the same', () => {
  const cash = { mechanism: 'NU', amount: null, date: null } as const
  const law = { kind: 'IRS', description: 'Artigo 101.º, n.º 1, alínea b)', amount: '23' } as const
  const all: Paid[] = [
    { payments: [cash] }, { payments: [{ ...cash, mechanism: 'CD' }] }, { payments: [{ ...cash, mechanism: null }] }, { payments: [{ ...cash, amount: '60' }] }, { payments: [{ ...cash, date: today }] },
    { payments: [{ ...cash, amount: '40' }, { ...cash, amount: '60', mechanism: 'CD' }] }, { payments: [{ ...cash, amount: '60' }, { ...cash, amount: '40', mechanism: 'CD' }] },
    { payments: [cash], withholdings: [law] }, { payments: [cash], withholdings: [{ ...law, amount: '24' }] }, { payments: [cash], withholdings: [{ ...law, amount: null }] },
    { payments: [cash], withholdings: [{ ...law, description: 'Artigo 101.º, n.º 1, alínea c)' }] }, { payments: [cash], withholdings: [{ ...law, description: null }] },
    { payments: [cash], withholdings: [{ ...law, kind: 'IRC' }] }, { payments: [cash], withholdings: [{ ...law, kind: 'IS' }] }, { payments: [cash], withholdings: [law, law] },
    { payments: [cash], waives_withholding: true }, { payments: [cash], withholdings: [law], waives_withholding: true },
  ].map((it) => ({ ...NOT_PAID, ...it }))
  assert.equal(new Set(all.map(t.received.everything)).size, all.length)
  assert.equal(t.received.everything({ ...NOT_PAID, payments: [cash] }), 'Tudo, em dinheiro')
})
