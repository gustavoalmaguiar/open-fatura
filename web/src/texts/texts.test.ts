// SPDX-License-Identifier: AGPL-3.0-or-later
// The screens can be in another language without being written again: no text is outside this folder. And each code
// of the contract says what happened, to who can do something about it.
import assert from 'node:assert/strict'
import { globSync, readFileSync } from 'node:fs'
import { join } from 'node:path'
import { test } from 'node:test'
import { problems } from '../contract/examples.ts'
import type { Doubt } from '../draft/compare.ts'
import { t } from './index.ts'

const root = join(import.meta.dirname, '..')

test('no text is written in a screen', () => {
  const files = globSync('**/*.tsx', { cwd: root })
  assert.ok(files.length > 20)
  for (const file of files) {
    const code = readFileSync(join(root, file), 'utf8').replace(/\/\*[\s\S]*?\*\/|\/\/.*$/gm, '')
    // What is between two tags, and what is in quotes with an accent or with spaces between words.
    const loose = [...code.matchAll(/<\/?[A-Za-z][^<>{}]*>\s*([\p{L}][^<>{};:='()]*)</gu)].map((it) => it[1]?.trim())
    const quoted = [...code.matchAll(/'([^'\n]*[À-ÿ][^'\n]*)'|"([^"\n]*[À-ÿ][^"\n]*)"/g)].map((it) => it[0])
    assert.deepEqual([...loose, ...quoted], [], file)
  }
})

test('every refusal has a text that is a whole sentence', () => {
  for (const [code, problem] of Object.entries(problems)) {
    const text = t.problems[problem.code]?.(problem) ?? problem.detail
    assert.match(text, /^\p{Lu}.*[.?]$/u, code)
  }
})

test('the reasons why the totals do not add up are in the words of the PDF', () => {
  // The same cases as in servidor/src/print.rs. A sentence that takes two lines there is only one.
  const printed = readFileSync(join(root, '../../servidor/src/print.rs'), 'utf8').replace(/\\\n\s*/g, '')
  const settles = 'Esta nota acerta os cêntimos para que as notas somem o total da fatura'
  for (const words of [`"${settles}"`, `"${t.draft.totals.exact}"`, `"${t.draft.totals.rounded}"`, '{settles}, entre taxas de IVA.', '"a mais"', '"a menos"', '"valor sem IVA"', '"total"', '{way} no {of}', '{settles}: {} e {last}.']) {
    assert.ok(printed.includes(words), words)
  }
  const said = (net: string, vat: string, gross: string) => t.draft.totals.settled({ net, vat, gross }).replaceAll('\u00a0', ' ')
  // The most common one: a base that moves by less than a cent, and only the total shows it.
  assert.equal(said('0.00', '0.00', '0.01'), `${settles}: 0,01 € a mais no total.`)
  assert.equal(said('-0.01', '0.00', '-0.01'), `${settles}: 0,01 € a menos no valor sem IVA e 0,01 € a menos no total.`)
  assert.equal(said('0.02', '-0.01', '0.01'), `${settles}: 0,02 € a mais no valor sem IVA, 0,01 € a menos no IVA e 0,01 € a mais no total.`)
  assert.equal(said('0.00', '0', '0.00'), `${settles}, entre taxas de IVA.`)
})

test('writes amounts, days and the rest as people do here', () => {
  const space = '\u00a0'
  assert.equal(t.euros('1234567.8'), `1${space}234${space}567,80${space}€`)
  // As a number, it would end in 992.
  assert.equal(t.euros('9007199254740993.01'), `9${space}007${space}199${space}254${space}740${space}993,01${space}€`)
  // What something is worth shows with cents, as in the PDF, and what one unit costs as someone wrote it.
  assert.equal(t.euros('2.14974'), `2,15${space}€`)
  assert.equal(t.euros('19.905'), `19,91${space}€`)
  assert.equal(t.price('19.905'), `19,905${space}€`)
  assert.equal(t.price('0.123456789'), `0,123456789${space}€`)
  assert.equal(t.price('12.5'), `12,50${space}€`)
  assert.equal(t.day('2026-12-07'), '7 de dezembro de 2026')
  assert.equal(t.month(2026 * 12 + 11, true), 'dezembro de 2026')
  assert.equal(t.vat('NOR', '16', 'PT-AC'), '16% Açores')
  assert.equal(t.vat('NOR', '23', 'PT'), '23%')
  assert.equal(t.vat('ISE', '0', 'PT'), 'Isento')
})

test('a doubt says the line, the value and what it was', () => {
  const at = { line: 2, key: 'a' }
  const said = (it: Doubt) => t.doubt.text(it).replaceAll('\u00a0', ' ')
  assert.equal(
    said({ is: 'amount', ...at, field: 'price', now: '400', before: '40.00', times: '10', isMore: true }),
    'Preço da linha 2: 400,00 €. É 10 vezes mais do que na última fatura, que tinha 40,00 €.',
  )
  const month = { is: 'month', ...at, field: 'description', said: 'maio', month: 24316, now: 2026 * 12 + 11, change: null } as const
  assert.equal(said({ ...month, withYear: false, asInTheLast: true }), 'Linha 2 diz «maio», como a última fatura, e a data é de dezembro.')
  assert.equal(t.problem.inLine(3, 'price', 'Não pode ser negativo.'), 'Linha 3, preço: não pode ser negativo.')
  assert.equal(t.problem.inLine(3, 'description', 'O PDF não sabe escrever 😀.'), 'Linha 3, descrição: o PDF não sabe escrever 😀.')
})

test('an amount is never divided between two lines', () => {
  // `f.euros` already does it. What is written here by hand has to do the same.
  const found = readFileSync(join(import.meta.dirname, 'pt.ts'), 'utf8').split('\n')
    .filter((it) => !/^\s*(\*|\/\*|\/\/)/.test(it) && /[0-9}] (€|euros)/.test(it))
  assert.deepEqual(found, [])
})
