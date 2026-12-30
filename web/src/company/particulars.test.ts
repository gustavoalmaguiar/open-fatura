// SPDX-License-Identifier: AGPL-3.0-or-later
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { examples } from '../contract/examples.ts'
import type { CompanyKind, Particulars, Registration } from '../contract/types.ts'
import { activityOf, asksOf, changeOf, equityOf, hasOther, isIncomplete, isOddKind, isSameKind, KINDS, paidOf, readAmount, saysEquity, saysPaid, withOne, workOf, writtenFrom, wrongOf, type EquityAnswer, type Written } from './particulars.ts'

const EMPTY: Particulars = { kind: null, registry: null, capital: null, paid_in: null, equity: null, in_liquidation: false, origin: null, registrations: null }
const ORIGIN = { kind: 'S.L.', seat: 'Calle Inventada, 1', registry: 'Registro de Exemplo', number: 'M-1' }
const LIMITED: Particulars = { ...EMPTY, kind: 'limited_by_quotas', registry: 'Lisboa', capital: '5000.00', equity: 'above_half' }
const ALL: Written = {
  kind: null, registry: ' Lisboa ', capital: '5 000,00', isAllPaid: { is: false, of: '5000' }, paidIn: '2.500', answer: { is: 'low', of: '5000', isNew: true }, equity: '-1200', inLiquidation: true, origin: ORIGIN,
}
const sent = (written: Written, saved = EMPTY) => changeOf(written, saved, saved)

test('each kind only sends what is of it, whatever was written before', () => {
  const has = (kind: CompanyKind) => {
    const { particulars: it } = sent({ ...ALL, kind })
    return [it.capital && 'capital', it.paid_in && 'paid_in', it.equity && 'equity', it.in_liquidation && 'liquidation', it.origin && 'origin'].filter(Boolean).join(' ')
  }
  const society = 'capital paid_in equity liquidation'
  assert.deepEqual(Object.fromEntries(KINDS.map((it) => [it, has(it)])), {
    sole_trader: '',
    limited_by_quotas: society,
    limited_by_shares: society,
    general_partnership: 'liquidation',
    limited_partnership: 'liquidation',
    partnership_by_shares: society,
    individual_establishment: 'liquidation',
    cooperative: 'capital paid_in liquidation',
    foreign_branch: 'liquidation origin',
    other_entity: '',
  })
  assert.deepEqual(sent({ ...ALL, kind: 'limited_by_quotas' }), {
    particulars: { kind: 'limited_by_quotas', registry: 'Lisboa', capital: '5000.00', paid_in: '2500', equity: { half_or_less: '-1200' }, in_liquidation: true, origin: null, registrations: null },
    confirms_equity: true,
  })
})

test('what is read and saved again stays the same, and is nobody\'s new answer', () => {
  const example = examples.changeParticulars.body.particulars as Particulars
  const all = [LIMITED, example, { ...LIMITED, equity: null }, { ...EMPTY, kind: 'foreign_branch', origin: ORIGIN }, { ...EMPTY, kind: 'sole_trader', registrations: [] }] as Particulars[]
  for (const it of all) {
    const { particulars, confirms_equity } = sent(writtenFrom(it), it)
    assert.ok(isSameKind(particulars, it), JSON.stringify(particulars))
    assert.deepEqual([particulars.registrations, confirms_equity], [it.registrations, false])
    assert.deepEqual(wrongOf(writtenFrom(it)), {})
  }
  assert.ok(!isSameKind(LIMITED, { ...LIMITED, equity: null }))
  assert.ok(!isSameKind(LIMITED, { ...LIMITED, capital: '5001.00' }))
  assert.ok(isSameKind(LIMITED, { ...LIMITED, registrations: [] }))
})

test('without a capital nothing about it is asked, refused or kept', () => {
  const blank: Written = { ...ALL, kind: 'limited_by_quotas', capital: '  ', paidIn: '', equity: '' }
  for (const saved of [EMPTY, LIMITED]) {
    assert.deepEqual(wrongOf(blank), {})
    const { particulars, confirms_equity } = sent(blank, saved)
    assert.deepEqual([particulars.registry, particulars.capital, particulars.paid_in, particulars.equity, confirms_equity], ['Lisboa', null, null, null, false])
  }
  // This one didn't come from this screen, which doesn't show it.
  const alone: Particulars = { ...LIMITED, capital: null }
  assert.equal(sent(writtenFrom(alone), alone).particulars.equity, 'above_half')
})

/** What someone does in the form, one thing after the other. */
const writes = (written: Written, capital: string): Written => ({ ...written, capital })
const answers = (written: Written, isAllPaid: boolean, equity: EquityAnswer): Written => {
  const paid = { ...written, ...saysPaid(written, isAllPaid) }
  return { ...paid, ...saysEquity(paid, equity) }
}
const said = (it: Written) => [paidOf(it), equityOf(it)]

test('a capital needs both answers, and nothing is chosen for anyone', () => {
  const written = writes(writtenFrom({ ...EMPTY, kind: 'limited_by_quotas' }), '5000')
  assert.deepEqual(wrongOf(written), { is_all_paid: 'missing', answer: 'missing' })
  assert.deepEqual(wrongOf(answers(written, true, 'unknown')), {})
  assert.deepEqual(wrongOf({ ...answers(writes(written, 'cinco'), false, 'low'), equity: '1,234' }), { capital: 'not_a_number', paid_in: 'missing', equity: 'too_many_places' })
  assert.deepEqual(wrongOf(answers(writes(written, '0,00'), true, 'above')), { capital: 'zero' })
  // A cooperative isn't asked about its equity.
  assert.deepEqual(wrongOf({ ...written, kind: 'cooperative', ...saysPaid(written, true) }), {})
})

test('another capital is another two questions, whoever answered the ones before', () => {
  const part = { ...LIMITED, paid_in: '2000.00', equity: { half_or_less: '900.00' } }
  for (const before of [writtenFrom(LIMITED), writtenFrom(part), answers(writes(writtenFrom({ ...EMPTY, kind: 'limited_by_quotas' }), '5000'), true, 'above')]) {
    assert.ok(said(before).every((it) => it !== null))
    const other = writes(before, '80 000')
    assert.deepEqual([said(other), hasOther(other, 'isAllPaid'), hasOther(other, 'answer')], [[null, null], true, true])
    assert.deepEqual(wrongOf(other), { is_all_paid: 'missing', answer: 'missing' })
    // Back to the one that they are about, they are true again.
    assert.deepEqual(said(writes(other, '5000,00')), said(before))
    // The amounts were of the other answers too.
    const again = answers(other, false, 'low')
    assert.deepEqual([again.paidIn, again.equity], ['', ''])
  }
})

test('the same capital written in another way changes nothing', () => {
  for (const capital of ['5000', '5.000', '5 000,00', '5000.0']) {
    const it = writes(writtenFrom(LIMITED), capital)
    assert.deepEqual([said(it), hasOther(it, 'answer'), sent(it, LIMITED).confirms_equity], [[true, 'above'], false, false], capital)
  }
})

test('only what someone says now is of the last balance', () => {
  const written = writtenFrom(LIMITED)
  assert.equal(sent(written, LIMITED).confirms_equity, false)
  assert.equal(sent({ ...written, registry: 'Porto' }, LIMITED).confirms_equity, false)
  // The same answer again, and the same one about another capital (`capital_changed`).
  for (const it of [written, writes(written, '80000')]) {
    const { particulars, confirms_equity } = sent(answers(it, true, 'above'), LIMITED)
    assert.deepEqual([particulars.equity, particulars.paid_in, confirms_equity], ['above_half', null, true])
  }
})

test('whoever is asked and saved no answer said that they do not know, and whoever was not asked said nothing', () => {
  assert.equal(equityOf(writtenFrom({ ...LIMITED, equity: null })), 'unknown')
  const cooperative = writtenFrom({ ...LIMITED, kind: 'cooperative', equity: null })
  assert.deepEqual([equityOf(cooperative), wrongOf({ ...cooperative, kind: 'limited_by_quotas' })], [null, { answer: 'missing' }])
})

test('the equity can be less than nothing, and nothing else can', () => {
  const read = (text: string, canBeNegative = true) => {
    const it = readAmount(text, canBeNegative)
    return it.is === 'number' ? it.value : it.is
  }
  assert.deepEqual(['-1 200,50', '−3', '- 4', '5', '-0', '-', '', '--1'].map((it) => read(it)), ['-1200.50', '-3', '-4', '5', '0', 'wrong', 'empty', 'wrong'])
  assert.equal(read('-5', false), 'wrong')
})

test('a branch says all of its company or nothing', () => {
  const written: Written = { ...writtenFrom({ ...EMPTY, kind: 'foreign_branch' }), registry: 'Porto' }
  assert.deepEqual(wrongOf(written), {})
  assert.equal(sent(written).particulars.origin, null)
  assert.deepEqual(wrongOf({ ...written, origin: { ...ORIGIN, seat: ' ', number: '' } }), { 'origin.seat': 'missing', 'origin.number': 'missing' })
})

test('what the law wants is missing only where the law wants it', () => {
  const missing = (it: Partial<Particulars>) => isIncomplete({ ...EMPTY, ...it })
  assert.equal(missing({}), true)
  for (const kind of ['sole_trader', 'other_entity'] as const) assert.equal(missing({ kind }), false)
  for (const kind of KINDS.filter((it) => asksOf(it).registry === 'asked')) assert.equal(missing({ kind }), true, kind)
  for (const kind of ['general_partnership', 'cooperative', 'individual_establishment'] as const) assert.equal(missing({ kind, registry: 'Porto' }), false, kind)
  assert.equal(isIncomplete(LIMITED), false)
  // It has no balance yet, or nobody knows.
  assert.equal(isIncomplete({ ...LIMITED, equity: null }), false)
  assert.equal(isIncomplete({ ...LIMITED, capital: null }), true)
  assert.equal(missing({ kind: 'foreign_branch', registry: 'Porto' }), true)
  assert.equal(missing({ kind: 'foreign_branch', registry: 'Porto', origin: ORIGIN }), false)
})

test('a name of a company is odd for someone alone, as in the server', () => {
  // The same names as in servidor/src/particulars.rs.
  for (const name of ['Exemplo, Lda.', 'Exemplo,Lda.', 'Exemplo LDA', 'Exemplo, Lda. ', 'Exemplo, Limitada', 'Exemplo, S.A.', 'Exemplo, S. A.', 'Exemplo SA', 'Exemplo Unipessoal', 'Exemplo, Unipessoal, Lda']) {
    assert.ok(isOddKind('sole_trader', name), name)
    assert.ok(!isOddKind('limited_by_quotas', name), name)
  }
  for (const name of ['Ana de Sá', 'Rita Alda', 'SA Exemplo', 'Rita S.', '']) assert.ok(!isOddKind('sole_trader', name), name)
})

const WORKS: Registration = { activity: 'construction', number: '12345' }
const HOUSE: Registration = { activity: { local_lodging: 'Casa do Exemplo' }, number: '1/AL' }
const UNKNOWN: Registration = { activity: { unknown: { name: 'circus', of: null } }, number: '7' }

test('a registration that this version does not know goes back as it came', () => {
  assert.equal(workOf(UNKNOWN.activity), null)
  const list = [UNKNOWN, WORKS, HOUSE]
  assert.deepEqual(withOne(list, WORKS, null), [UNKNOWN, HOUSE])
  assert.deepEqual(withOne(list, HOUSE, { ...HOUSE, number: '2/AL' }), [UNKNOWN, WORKS, { ...HOUSE, number: '2/AL' }])
  assert.deepEqual(withOne(list, null, WORKS), [...list, WORKS])
  assert.deepEqual(withOne(null, null, WORKS), [WORKS])
  // Someone else took it out, or changed it.
  assert.equal(withOne([UNKNOWN], WORKS, null), null)
  for (const it of [WORKS.activity, HOUSE.activity, { producer: 'tyres' }, { other: 'Licença inventada' }] as Registration['activity'][]) {
    assert.deepEqual(activityOf(workOf(it) ?? assert.fail()), it)
  }
})
