// SPDX-License-Identifier: AGPL-3.0-or-later
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { mentions, monthDoubt, nextMonth } from './months.ts'

const LAST = '2026-11-28'
const NOW = '2026-12-27'
const next = (description: string, last = LAST, now = NOW) => nextMonth(description, last, now)?.description ?? null

test('moves the month of the work to the next one', () => {
  for (const [before, after] of [
    ['Tradução, novembro', 'Tradução, dezembro'],
    ['Quota de novembro de 2026', 'Quota de dezembro de 2026'],
    ['Quota de Novembro', 'Quota de Dezembro'],
    ['QUOTA DE NOVEMBRO', 'QUOTA DE DEZEMBRO'],
    ['Quota Novembro 2026', 'Quota Dezembro 2026'],
    ['Manutenção (novembro)', 'Manutenção (dezembro)'],
    ['Rega - novembro.', 'Rega - dezembro.'],
    ['Novembro 2026', 'Dezembro 2026'],
    // The street and the contract stay as they are.
    ['Poda na Rua 24 de Julho, n.º 8, novembro', 'Poda na Rua 24 de Julho, n.º 8, dezembro'],
    ['Adenda 11/2026, rega, novembro', 'Adenda 11/2026, rega, dezembro'],
    // Written with the accent apart, as some systems do.
    ['Quota de marc\u0327o'.normalize('NFD'), null],
  ] as const) assert.equal(next(before), after, before)
  assert.equal(next('Quota, dezembro de 2026', '2026-12-28', '2027-01-15'), 'Quota, janeiro de 2027')
  assert.equal(next('Ensaios, março', '2026-03-31', '2026-04-30'), 'Ensaios, abril')
})

test('it is the month after the last one, and not the one of today', () => {
  // On the 2nd of December they invoiced November. On the 2nd of January it's the turn of December.
  assert.equal(next('Tradução, novembro', '2026-12-02', '2027-01-02'), 'Tradução, dezembro')
  // Never one that is still to come, nor when the last one was of another time.
  assert.equal(next('Tradução, dezembro', '2026-12-10', '2026-12-27'), null)
  assert.equal(next('Tradução, setembro'), null)
  assert.equal(next('Tradução, novembro de 2025'), null)
})

test('changes nothing that may be something else', () => {
  for (const text of [
    'Poda na Avenida 24 de Julho', 'Jardinagem, Rua 1.º de Maio', 'Jardinagem, Escola Secundária 25 de Abril',
    'Jardinagem, Rua Vinte e Cinco de Abril', 'Protocolo de novembro', 'Proposta n.º 11/2026', 'Visita de 12 de novembro',
    'Rega desde novembro', 'Pintura concluída em novembro', 'Outubro e novembro', 'Renda de outubro, paga em novembro',
    'Tradução nov/2026', 'Tradução, 1.ª quinzena de novembro', 'Tradução de novembro, segunda parte',
    'Retrato de Joana de Abril', 'Ensaio com o Marco', 'Touca e maiô', 'Fotografias do Rio de Janeiro', 'Check-out', 'Quota mensal',
  ]) assert.equal(next(text, '2026-11-28', NOW), null, text)
})

test('a street or a contract never gives a warning', () => {
  for (const text of [
    'Avenida 5 de Outubro', 'Praça 25 de Abril', 'Protocolo 11/2026', 'Processo n.º 11/2026', 'Rio de Janeiro',
    'Passeio no mar', 'Dez sacos de terra', 'Quota mensal',
  ]) {
    assert.deepEqual(mentions(text), [], text)
    assert.equal(monthDoubt(text, NOW, { description: text, day: LAST }), null, text)
  }
})

test('warns about a month that is not the one of the invoice', () => {
  const doubt = (text: string, last: string | null = text, day = NOW, lastDay = LAST) => {
    const it = monthDoubt(text, day, last === null ? null : { description: last, day: lastDay })
    return it && (it.is === 'period' ? [it.said] : [it.said, it.change?.to ?? null])
  }
  assert.deepEqual(doubt('Tradução, novembro'), ['novembro', 'dezembro'])
  assert.deepEqual(doubt('Tradução, novembro de 2025'), ['novembro de 2025', 'dezembro de 2026'])
  assert.deepEqual(doubt('Visita de 12 de novembro'), ['12 de novembro', null])
  assert.deepEqual(doubt('Vistoria de 25/11/2026'), ['25/11/2026', null])
  assert.deepEqual(doubt('Tradução 2026-11'), ['2026-11', null])
  assert.deepEqual(doubt('Tradução, nov.'), ['nov.', null])
  assert.deepEqual(doubt('Tradução, outubro a novembro'), ['outubro a novembro', null])
  assert.deepEqual(doubt('Tradução, 4.º trimestre'), ['4.º trimestre'])
  assert.equal(doubt('Tradução, 4.º trimestre', null), null)
  assert.equal(doubt('Tradução, dezembro'), null)
  // An appointment that is still to come.
  assert.equal(doubt('Sinal para 5 de janeiro'), null)
})

test('whoever invoices in the month after the work does not hear it every time', () => {
  const day = '2027-01-02'
  const last = { description: 'Tradução, novembro', day: '2026-12-02' }
  assert.equal(monthDoubt('Tradução, dezembro', day, last), null)
  // But repeating the same month is a mistake, also for them.
  const again = monthDoubt('Tradução, novembro', day, last)
  assert.equal(again?.is === 'month' && again.change?.to, 'dezembro')
})
