// SPDX-License-Identifier: AGPL-3.0-or-later
import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { ReceiptCheck } from '../contract/types.ts'
import { canWaive, contentOf, dutyOf, isOther, isPerson, lawsOf, lessIn, needsSure, saidOf, toIssue, whyAsk, withoutDocuments, withoutPayment, type Written } from './content.ts'

const COMPANY = { nif: '599999993' }
// Only how it begins counts, so this is nobody's.
const PERSON = { nif: '1' }
const paid = { key: 'a', how: 'TB', amount: '', day: '28/12/2026', saysAmount: false } as const
const written: Written = { lines: [{ document: 'one', received: '492,00' }], payments: [paid], withheld: null, about: '', alsoWaived: false, kept: [] }
const around = { series: 'rg', today: '2026-12-29', company: COMPANY, owedOf: () => '492.00' }
/** Unless it says something else, what they said is about the amounts that are there. */
const read = (change: Partial<Written>, company = COMPANY) => {
  const all = { ...written, ...change }
  return contentOf({ ...all, about: change.about || lessIn(all, around.owedOf) }, { ...around, company })
}
const kept = { key: 'k', document: 'one', amount: '100', law: null, lawThen: null, words: '', item: '', isSure: false }

test('one payment says when and how, and the server says how much', () => {
  assert.deepEqual(read({}), {
    content: {
      series_id: 'rg', date: null, lines: [{ document_id: 'one', received: '492.00' }], payments: [{ mechanism: 'TB', amount: null, date: '2026-12-28' }],
      withholdings: [], waives_withholding: false, seen: null, confirmed: [],
    },
    wrong: [],
    isTooLong: false,
  })
  // Each of two has its own.
  const two = read({ payments: [{ ...paid, amount: '400' }, { ...paid, key: 'b', how: 'NU', amount: '92,00', day: '27/12' }] })
  assert.deepEqual(two.content?.payments, [{ mechanism: 'TB', amount: '400', date: '2026-12-28' }, { mechanism: 'NU', amount: '92.00', date: '2026-12-27' }])
})

test('says everything that is missing at once, and where', () => {
  const { content, wrong } = read({
    lines: [{ document: 'one', received: '' }, { document: 'two', received: '1,234' }],
    payments: [{ ...paid, how: null, day: 'ontem' }, { ...paid, day: '' }],
    withheld: 'yes', kept: [{ ...kept, amount: 'x' }, { ...kept, law: 'other' }],
  })
  assert.equal(content, null)
  assert.deepEqual(wrong.map((it) => `${it.at} ${it.why}`), [
    'lines/0/received empty', 'lines/1/received too_many_places',
    'payments/0/mechanism choose', 'payments/0/date day', 'payments/0/amount empty', 'payments/1/date empty', 'payments/1/amount empty',
    'withholdings/0/law choose', 'withholdings/0/amount not_a_number', 'withholdings/1/description empty',
  ])
})

test('a receipt can be only of what was withheld, and then nothing came in', () => {
  const only = read({ lines: [{ document: 'one', received: '0' }], payments: [{ ...paid, how: null }], withheld: 'yes', kept: [{ ...kept, law: 'company_rent' }] })
  assert.deepEqual([only.wrong, only.content?.payments], [[], []])
  // Without a withholding, zero is a payment of nothing, and the server says so.
  assert.equal(read({ lines: [{ document: 'one', received: '0' }], withheld: 'no' }).content?.payments.length, 1)
})

test('with less than what is missing, nothing goes before someone says why', () => {
  const lines = [{ document: 'one', received: '400' }]
  assert.deepEqual([read({ lines }).content, read({ lines }).wrong], [null, [{ at: 'withheld', why: 'choose' }]])
  for (const withheld of ['no', 'waived'] as const) assert.deepEqual(read({ lines, withheld }).wrong, [])
  // A final consumer keeps no tax.
  assert.deepEqual(contentOf({ ...written, lines }, { ...around, owedOf: null }).wrong, [])
  // Everything came in, so there is nothing to ask.
  assert.deepEqual(read({}).wrong, [])
})

test('what someone said about some amounts is not said of others', () => {
  const owed = (it: string) => (it === 'one' ? '1230.00' : '615.00')
  const [all, some, two] = [{ document: 'one', received: '1230' }, { document: 'one', received: '980' }, { document: 'two', received: '500' }]
  const about = lessIn({ lines: [all, two] }, owed)
  for (const withheld of ['no', 'yes', 'waived'] as const) {
    assert.equal(saidOf({ withheld, about }, about), withheld)
    // With another invoice, or with another amount of the same one, they have to say it again.
    for (const lines of [[some], [some, two], [{ ...two, received: '499.99' }]]) assert.equal(saidOf({ withheld, about }, lessIn({ lines }, owed)), null)
    // The same amount written in another way, and an invoice that comes with all of its money, change nothing.
    assert.equal(saidOf({ withheld, about }, lessIn({ lines: [{ ...two, received: '500,00' }] }, owed)), withheld)
  }
  // Someone else received a part, so what is missing is another amount.
  assert.equal(saidOf({ withheld: 'no', about }, lessIn({ lines: [two] }, () => '600.00')), null)
  // When it all came in nobody kept anything, and whoever has the waiver still has it.
  assert.deepEqual((['no', 'yes', 'waived'] as const).map((withheld) => saidOf({ withheld, about }, '')), [null, null, 'waived'])
  // Nothing goes out with an answer about something else.
  assert.deepEqual(read({ lines: [{ document: 'one', received: '400' }], withheld: 'no', about: 'one 300 of 492' }).wrong, [{ at: 'withheld', why: 'choose' }])
})

test('what someone wrote before saying that nothing was withheld does not go', () => {
  for (const withheld of ['no', 'waived'] as const) {
    const { content } = read({ withheld, kept: [{ ...kept, law: 'other', words: 'x' }] })
    assert.deepEqual([content?.withholdings, content?.waives_withholding], [[], withheld === 'waived'])
  }
})

test('a part with tax withheld and a part with the waiver go in the same receipt', () => {
  const { content } = read({ withheld: 'yes', alsoWaived: true, kept: [{ ...kept, law: 'services' }] }, PERSON)
  assert.deepEqual([content?.withholdings.length, content?.waives_withholding], [1, true])
  // It's only of who said that something was withheld.
  assert.equal(read({ withheld: 'no', alsoWaived: true }, PERSON).content?.waives_withholding, false)
  assert.deepEqual(['1', '2', '3', '45', '5', '6', '7', '8', '9'].filter((nif) => canWaive({ nif })), ['1', '2', '3', '7'])
})

test('the laws of who receives come first, and none is hidden', () => {
  assert.deepEqual(['1', '2', '3', '4', '5', '6', '7', '8', '9'].filter((nif) => isPerson({ nif })), ['1', '2', '3', '4'])
  assert.deepEqual([PERSON, COMPANY].map((it) => lawsOf(it).map(({ kind }) => kind)), [['IRS', 'IRC'], ['IRC', 'IRS']])
  for (const it of [PERSON, COMPANY]) assert.equal(lawsOf(it).flatMap(({ laws }) => laws).length, 7)
  const mine = read({ withheld: 'yes', kept: [{ ...kept, law: 'services' }] }, PERSON).content?.withholdings[0]
  assert.deepEqual([mine?.kind, mine?.description], ['IRS', 'Artigo 101.º, n.º 1, alínea c), do Código do IRS'])
  const other = read({ withheld: 'yes', kept: [{ ...kept, law: 'other', words: ' Artigo 94.º ' }] }).content?.withholdings[0]
  // Stamp duty has the code of an item, whoever receives, and never the article that someone had written for another reason.
  for (const [law, item, description] of [['insurance', '', '22.2'], ['stamp', ' 17.3.4 ', '17.3.4'], ['stamp', '17,1', '17.1']] as const) {
    for (const who of [PERSON, undefined]) {
      const stamp = read({ withheld: 'yes', kept: [{ ...kept, law, item, words: 'Artigo 94.º' }] }, who).content?.withholdings[0]
      assert.deepEqual([stamp?.kind, stamp?.description], ['IS', description])
    }
  }
  assert.deepEqual(read({ withheld: 'yes', kept: [{ ...kept, law: 'stamp', words: 'Artigo 94.º' }] }).wrong, [{ at: 'withholdings/0/description', why: 'empty' }])
  assert.deepEqual([other?.kind, other?.description], ['IRC', 'Artigo 94.º'])
})

test('says that it does not fit before someone fills it all in', () => {
  const documents = (many: number) => Array.from({ length: many }, () => crypto.randomUUID())
  const lines = (many: number) => documents(many).map((document) => ({ document, received: '1234,56' }))
  assert.equal(read({ lines: lines(600) }).isTooLong, false)
  assert.equal(read({ lines: lines(900) }).isTooLong, true)
  // With something withheld in each one, there is room for less than half. Nothing else is filled in yet.
  const withKept = (many: number) => {
    const all = lines(many)
    return read({ lines: all, withheld: 'yes', kept: all.map(({ document }) => ({ ...kept, key: document, document, amount: '', law: 'company_rent' as const })) })
  }
  assert.deepEqual([withKept(200).isTooLong, withKept(400).isTooLong, withKept(400).content], [false, true, null])
})

test('a company has to be sure before a law of people goes in its receipt', () => {
  assert.deepEqual([needsSure(COMPANY, 'services'), needsSure(COMPANY, 'company_rent'), needsSure(COMPANY, 'other'), needsSure(PERSON, 'services'), needsSure(PERSON, 'company_rent')], [true, false, false, false, false])
  const services = { ...kept, law: 'services' } as const
  assert.deepEqual(read({ withheld: 'yes', kept: [services] }).wrong, [{ at: 'withholdings/0/sure', why: 'sure' }])
  // Nobody is refused: they may be right.
  assert.equal(read({ withheld: 'yes', kept: [{ ...services, isSure: true }] }).content?.withholdings[0]?.kind, 'IRS')
})

test('taking a way of paying away never raises another one', () => {
  const [transfer, cash] = [{ ...paid, amount: '150' }, { ...paid, key: 'b', how: 'NU', amount: '96' }] as const
  const one = { ...written, lines: [{ document: 'one', received: '246,00' }], payments: [transfer, cash], withheld: 'no' as const }
  const left = { ...one, ...withoutPayment(one, 'b') }
  // What came in is what the other one says, and the rest stays to be received.
  assert.deepEqual([left.lines, left.payments], [[{ document: 'one', received: '150' }], [{ ...transfer, amount: '' }]])
  assert.deepEqual(read(left).content?.payments, [{ mechanism: 'TB', amount: null, date: '2026-12-28' }])
  // With two documents nobody knows whose it was, so the amount goes as it is, and the server says that they don't match.
  const two = { ...one, lines: [{ document: 'one', received: '146' }, { document: 'two', received: '100' }] }
  const still = { ...two, ...withoutPayment(two, 'b') }
  // Also while they clear it to write another one: it's still asked, and the server doesn't fill it in.
  const cleared = { ...still, payments: still.payments.map((it) => ({ ...it, amount: '' })) }
  assert.deepEqual(read(cleared).wrong, [{ at: 'payments/0/amount', why: 'empty' }])
  assert.deepEqual([still.lines, read(still).content?.payments], [two.lines, [{ mechanism: 'TB', amount: '150', date: '2026-12-28' }]])
  // Before anyone writes how much each one was, there is nothing to take away.
  const blank = { ...one, payments: [paid, { ...cash, amount: '' }] }
  assert.deepEqual(withoutPayment(blank, 'b'), { lines: one.lines, payments: [paid] })
})

test('a document that goes away takes what was withheld of it', () => {
  const [one, two] = [{ document: 'one', received: '10' }, { document: 'two', received: '20' }]
  const all = { ...written, lines: [one, two], kept: [{ ...kept, document: 'two' }, { ...kept, key: 'b', document: 'one' }, { ...kept, key: 'c', document: '' }] }
  assert.deepEqual(withoutDocuments(all, ['two']), { lines: [one], kept: all.kept.slice(1) })
  // They said that tax was kept, so without the only one of it they are asked again, and nothing goes out without it.
  const only = { ...all, withheld: 'yes' as const, kept: all.kept.slice(0, 1) }
  assert.deepEqual(read({ ...only, ...withoutDocuments(only, ['two']) }).wrong.map((it) => `${it.at} ${it.why}`), ['withholdings/0/law choose', 'withholdings/0/amount empty'])
  assert.deepEqual(withoutDocuments({ ...only, withheld: 'no' }, ['two']).kept, [])
})

test('with several documents, someone says of which one the tax was', () => {
  const two = { lines: [{ document: 'one', received: '10' }, { document: 'two', received: '10' }], withheld: 'yes' as const }
  const mine = { ...kept, law: 'services' as const }
  assert.deepEqual(read({ ...two, kept: [{ ...mine, document: '', isSure: true }] }).wrong, [{ at: 'withholdings/0/document', why: 'choose' }])
  assert.equal(read({ ...two, kept: [{ ...mine, document: 'two', isSure: true }] }).content?.withholdings[0]?.document_id, 'two')
  // With only one there is nothing to ask.
  assert.equal(read({ withheld: 'yes', kept: [{ ...mine, document: '', isSure: true }] }).content?.withholdings[0]?.document_id, 'one')
})

test('the same money is asked about in each document, whatever the day', () => {
  const none = { hasChanged: false, isRepeated: false, receipts: [], amounts: ['100.00', null] }
  assert.equal(whyAsk(none), null)
  assert.equal(whyAsk({ ...none, receipts: ['40.00', '100'] }), 'same')
  // With another amount it shows, and nobody has to answer.
  assert.equal(whyAsk({ ...none, receipts: ['40.00'] }), null)
  // With what the customer kept it can be the same, also if what came in isn't.
  assert.equal(whyAsk({ ...none, receipts: ['125'], amounts: ['100.00', '125.00'] }), 'same')
  assert.equal(whyAsk({ ...none, receipts: ['40.00'], isRepeated: true }), 'same')
  assert.equal(whyAsk({ ...none, hasChanged: true }), 'changed')
})

test('a receipt that was cancelled and made again is another one', () => {
  const seen = { outstanding: '200.00', receipts: ['a', 'b'] }
  assert.equal(isOther(seen, { outstanding: '200', receipts: ['b', 'a'] }), false)
  assert.equal(isOther(seen, { outstanding: '200.00', receipts: ['a', 'c'] }), true)
  assert.equal(isOther(seen, { outstanding: '200.00', receipts: ['a'] }), true)
  assert.equal(isOther(seen, { outstanding: '199.99', receipts: ['a', 'b'] }), true)
  // One that nobody had looked at yet has nothing to compare with.
  assert.equal(isOther({ ...seen, receipts: null }, { outstanding: '200.00', receipts: ['a'] }), false)
})

test('nothing received does not leave out what was written about how it was paid', () => {
  const none = { lines: [{ document: 'one', received: '0' }], withheld: 'yes' as const, kept: [{ ...kept, law: 'services' as const, isSure: true }] }
  assert.deepEqual(read(none).content?.payments, [])
  const said = read({ ...none, payments: [{ ...paid, amount: '100', saysAmount: true }] })
  assert.deepEqual(said.content?.payments, [{ mechanism: 'TB', amount: '100', date: '2026-12-28' }])
  assert.deepEqual(read({ ...none, payments: [{ ...paid, amount: '0,00', saysAmount: true }] }).content?.payments, [])
})

test('less than what is missing is noticed, to the cent', () => {
  const owed = () => '1000.00'
  const received = (it: string) => lessIn({ lines: [{ document: 'one', received: it }] }, owed) !== ''
  assert.deepEqual(['770', '999,99', '1000', '1000,00', '', 'abc'].map(received), [true, true, false, false, false, false])
})

test('who has to give a receipt without being asked depends on the NIF', () => {
  assert.deepEqual(['1', '2', '45', '5', '6', '7', '9'].map((nif) => dutyOf({ nif })), ['person', 'person', 'person', 'company', 'both', 'both', 'both'])
})

test('what goes out is what the person saw', () => {
  const { content } = read({})
  assert.ok(content)
  const check: ReceiptCheck = {
    fingerprint: 'abc', date: '2026-12-29', problems: [], warnings: [], to_confirm: [],
    lines: [{ document_id: 'one', settled: '492.00', outstanding_after: '0.00' }], totals: { total: '492.00', received: '492.00', withheld: '0.00' },
  }
  const out = toIssue(content, check, ['repeated_receipt'])
  assert.deepEqual([out?.date, out?.payments[0]?.amount, out?.seen, out?.confirmed], ['2026-12-29', '492.00', 'abc', ['repeated_receipt']])
  // Nothing that the server refuses, or that it couldn't work out.
  assert.equal(toIssue(content, { ...check, totals: null }, []), null)
  assert.equal(toIssue(content, { ...check, date: null }, []), null)
  const problem = { code: 'zero', pointer: '/lines/0/received', line: 1, field: 'received', value: null, detail: '' } as const
  assert.equal(toIssue(content, { ...check, problems: [problem] }, []), null)
})
