// SPDX-License-Identifier: AGPL-3.0-or-later
// What was issued and is wrong: a note that takes or adds, or cancelling it. Run it with:
// scripts/try-screens.py -- pnpm --dir web journey
// It runs after the others, because its customers and invoices come first in the lists that they look at.
import assert from 'node:assert/strict'
import { after, test } from 'node:test'
import type { Locator, Route } from 'playwright-core'
import type { Correctable, Document, Draft, DraftCheck } from '../src/contract/types.ts'
import { claims, refusal } from './claims.ts'
import { another, close, goesOnOnceOpen, lineOf, SECRET, Someone, stopsAfter } from './place.ts'

after(close)

const home = (someone: Someone) => `/empresas/${someone.company.split('/').at(-1)}`
type Line = Record<string, unknown>

/** An invoice that is already out, made by another program. */
async function invoice(someone: Someone, lines: Line[], customer: unknown = 'final_consumer'): Promise<Document> {
  const { lines: [line] } = await lineOf(someone, '10.00')
  const id = await someone.makes({ lines: lines.map((it) => ({ ...line, ...it })), customer })
  const { body: check } = await someone.ask<{ fingerprint: string; to_confirm: string[] }>('POST', `${someone.company}/drafts/${id}/check`)
  const issued = await someone.ask<Document>('POST', `${someone.company}/drafts/${id}/issue`, { fingerprint: check.fingerprint, confirmed: check.to_confirm })
  assert.equal(issued.status, 200, JSON.stringify(issued.body))
  return issued.body
}

const opens = async (someone: Someone, { id, document_number }: Document) => {
  await someone.goes(`${home(someone)}/documentos/${id}`)
  await someone.title(`Documento de teste ${document_number}`)
  await someone.page.getByRole('button', { name: 'Corrigir ou anular' }).click()
  await someone.title(`Corrigir ou anular ${document_number}`)
}
const says = ({ page }: Someone, what: string) => page.getByRole('link', { name: what }).click()
/** What can't be undone is right where something else was a moment ago, so nobody presses it without looking. */
async function issues({ page }: Someone, name: string): Promise<void> {
  const button = page.getByRole('button', { name, exact: true })
  await button.waitFor()
  await page.waitForTimeout(1_600)
  await button.click()
}
/** Someone took the original, so it has to be asked about. */
const takes = async (someone: Someone, { id }: Document) => {
  const taken = await someone.ask('POST', `${someone.company}/documents/${id}/pdf`)
  assert.equal(taken.status, 200, JSON.stringify(taken.body))
}
const reads = async (someone: Someone, id: string) => (await someone.ask<Document>('GET', `${someone.company}/documents/${id}`)).body
const hereId = ({ page }: Someone) => /documentos\/([^/?]+)/.exec(page.url())?.[1] ?? assert.fail(page.url())

const TO_A_PERSON = 'Guarde uma destas provas: o duplicado da nota assinado pelo cliente, ou o comprovativo de que lhe devolveu o dinheiro, com o número da nota.'
const TO_A_COMPANY = 'Guarde uma destas provas: a resposta do cliente a confirmar que a recebeu, o duplicado da nota assinado por ele, ou o comprovativo de que lhe devolveu o dinheiro, com o número da nota.'

test('a part of an invoice comes back, chosen by units on a phone', async () => {
  const someone = await Someone.signedIn({ size: 'phone' })
  const { page } = someone
  const it = await invoice(someone, [{ description: 'Cadeiras', quantity: '4' }, { description: 'Mesa', unit_price: '50.00' }])
  await opens(someone, it)
  await someone.looksRight('40-o-que-aconteceu')
  await says(someone, 'O cliente devolveu, ou desistiu')
  await someone.title('O cliente devolveu, ou desistiu')
  await page.getByText('Restam 4 h').waitFor()
  await page.getByRole('button', { name: 'Mais uma unidade: Cadeiras' }).click()
  await page.getByRole('button', { name: 'Mais uma unidade: Cadeiras' }).click()
  assert.equal(await page.getByLabel('Unidades: Cadeiras').inputValue(), '2')
  await page.getByRole('button', { name: 'Rever a nota' }).click()
  await page.getByText('Escreva o motivo.').waitFor()
  await page.getByRole('button', { name: 'Devolução' }).click()
  await someone.looksRight('41-devolver-uma-parte')
  await page.getByRole('button', { name: 'Rever a nota' }).click()

  await someone.title('Emitir esta nota de crédito de teste?')
  // Nobody is told to send a test to a customer.
  await page.getByRole('heading', { name: 'O que aconteceria, se não fosse um teste' }).waitFor()
  await page.getByText('Emite: Atelier Modelo, Lda. · NIF 599999993').waitFor()
  await page.getByText(`${it.document_number} fica, e a nota tira-lhe 24,60\u00a0€.`).waitFor()
  await page.getByText('A fatura fica em 86,10\u00a0€. Falta receber 86,10\u00a0€. Se o cliente já pagou, devolva-lhe a diferença.', { exact: true }).waitFor()
  // At a counter nobody writes back.
  await page.getByText(TO_A_PERSON).waitFor()
  await page.getByText('Sem uma delas, perde os 4,60\u00a0€ de IVA desta nota.').waitFor()
  await someone.looksRight('42-rever-nota')
  await issues(someone, 'Emitir nota de crédito de teste')
  await someone.title(/^Nota de crédito de teste NC FORM2026\/\d+ emitida$/)
  const note = await reads(someone, hereId(someone))
  assert.deepEqual([note.totals.gross, note.corrects?.reason, note.lines.map((line) => [line.description, Number(line.quantity), line.units_returned])], ['24.60', 'Devolução', [['Cadeiras', 2, true]]])

  // The invoice says it, and the rest can still come back.
  await page.getByRole('link', { name: it.document_number }).click()
  await page.getByRole('heading', { name: 'Esta fatura já foi corrigida por' }).waitFor()
  await page.getByRole('link', { name: note.document_number }).waitFor()
  await someone.looksRight('43-fatura-corrigida')
  await page.getByRole('button', { name: 'Corrigir ou anular' }).click()
  await says(someone, 'O cliente devolveu, ou desistiu')
  await page.getByText('Restam 2 h').waitFor()
  await page.getByLabel('Unidades: Cadeiras').fill('3')
  await page.getByText('Só restam 2 h.').waitFor()
  await page.getByRole('button', { name: 'Sai tudo' }).click()
  await page.getByText('É tudo o que resta da fatura, por isso vai numa só nota.').waitFor()
  await page.getByRole('button', { name: 'Devolução' }).click()
  await page.getByRole('button', { name: 'Rever a nota' }).click()
  await issues(someone, 'Emitir nota de crédito de teste')
  await someone.title(/emitida$/)
  const { body } = await someone.ask<Correctable>('GET', `${someone.company}/documents/${it.id}/correctable`)
  assert.deepEqual([body.credited, body.notes.length], [true, 2])
  // Nothing else is offered, because nothing else is possible.
  await opens(someone, it)
  await page.getByText('Esta fatura já está toda creditada, e o cliente já não tem nada dela.').waitFor()
  assert.equal(await page.locator('main .rows a').count(), 0)
  // Not even by the address, where the form would have no lines.
  await someone.goes(`${home(someone)}/documentos/${it.id}/corrigir?porque=preco`)
  await page.getByText('Não há mais nada a corrigir.').waitFor()
  assert.equal(await page.getByRole('button', { name: 'Rever a nota' }).count(), 0)
  await someone.leaves()
})

/** What goes out is what the last page showed, also if they were still writing when they pressed. A screen reader doesn't take the cursor away. */
for (const how of ['the mouse', 'the cursor still there'] as const) {
  test(`what someone was still writing is on the page before it goes out: pressed with ${how}`, async () => {
    const someone = await Someone.signedIn({ size: 'phone' })
    const { page } = someone
    const writes = async (field: Locator, text: string, then: string) => {
      await field.fill('')
      await field.pressSequentially(text)
      const button = page.getByRole('button', { name: then, exact: true })
      await (how === 'the mouse' ? button.click() : button.evaluate((node) => (node as HTMLElement).click()))
    }
    // The price of an invoice.
    const id = await someone.makes({ customer: 'final_consumer' })
    await someone.goes(`${home(someone)}/rascunhos/${id}`)
    await writes(page.getByRole('textbox', { name: 'Preço sem IVA' }), '37', 'Rever')
    await someone.title('Emitir este documento de teste?')
    assert.equal(await page.locator('.paper .sums .gross dd').first().innerText(), '45,51\u00a0€')
    await issues(someone, 'Emitir documento de teste')
    await someone.title(/^Documento de teste .* emitido$/)
    assert.equal((await reads(someone, hereId(someone))).totals.gross, '45.51')

    // The right price, and how many units, of a note.
    const it = await invoice(someone, [{ description: 'Pintura', quantity: '10', unit_price: '50.00' }])
    await opens(someone, it)
    await says(someone, 'O preço mudou, ou há um desconto')
    await page.getByLabel('Sim, saiu errado').check()
    await page.getByRole('button', { name: 'Preço errado na fatura' }).click()
    await writes(page.getByLabel('Preço certo: Pintura'), '45', 'Rever a nota')
    await page.getByText(`${it.document_number} fica, e a nota tira-lhe 61,50\u00a0€.`).waitFor()
    await issues(someone, 'Emitir nota de crédito de teste')
    await someone.title(/^Nota de crédito de teste .* emitida$/)
    assert.equal((await reads(someone, hereId(someone))).totals.gross, '61.50')
    await opens(someone, it)
    await says(someone, 'O cliente devolveu, ou desistiu')
    await page.getByRole('button', { name: 'Devolução' }).click()
    await writes(page.getByLabel('Unidades: Pintura'), '2', 'Rever a nota')
    await page.getByText(`${it.document_number} fica, e a nota tira-lhe 110,70\u00a0€.`).waitFor()
    await issues(someone, 'Emitir nota de crédito de teste')
    await someone.title(/^Nota de crédito de teste .* emitida$/)
    assert.equal((await reads(someone, hereId(someone))).totals.gross, '110.70')

    // Why something is cancelled. There is no other page, so it goes as it's written there.
    const wrong = await invoice(someone, [{ description: 'Montagem', unit_price: '33.00' }])
    await opens(someone, wrong)
    await says(someone, 'Os dados estão errados')
    await page.waitForTimeout(1_600)
    await writes(page.getByRole('textbox', { name: 'Motivo' }), 'Morada trocada com outra', `Anular ${wrong.document_number}`)
    await someone.title(`Documento de teste ${wrong.document_number}`)
    await page.getByText('Motivo: Morada trocada com outra').waitFor()
    assert.equal((await reads(someone, wrong.id)).cancellation?.reason, 'Morada trocada com outra')
    await someone.leaves()
  })
}

test('the right price becomes a note that takes the difference, or one that adds it', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const it = await invoice(someone, [{ description: 'Pintura', quantity: '10', unit_price: '50.00' }, { description: 'Verniz', unit_price: '20.00' }])
  await opens(someone, it)
  await says(someone, 'O preço mudou, ou há um desconto')
  const price = (line: string) => page.getByLabel(`Preço certo: ${line}`)
  await price('Pintura').fill('45')
  await page.getByText('Cada unidade baixa 5,00\u00a0€, em 10 h.').waitFor()
  await price('Verniz').fill('25')
  await page.getByText('Uma nota só pode baixar ou só pode subir preços.').waitFor()
  await price('Verniz').fill('')
  await page.getByRole('button', { name: 'Rever a nota' }).click()
  // How long there is depends on it, so it's asked.
  await page.getByText('Escreva o motivo.').waitFor()
  assert.equal(await page.getByRole('heading', { name: 'Até quando' }).count(), 0)
  assert.equal(await page.evaluate(() => (document.activeElement as HTMLInputElement).type), 'radio')
  await page.getByLabel('Sim, saiu errado').check()
  await page.getByText('o IVA recupera-se em dois anos').waitFor()
  await page.getByLabel('Não. Mudou depois, por um desconto ou por acordo').check()
  await page.getByText('até ao fim do período de imposto seguinte').waitFor()
  await page.getByRole('button', { name: 'Desconto', exact: true }).click()
  await someone.looksRight('44-preco-certo')
  await page.getByRole('button', { name: 'Rever a nota' }).click()
  await page.getByText(`${it.document_number} fica, e a nota tira-lhe 61,50\u00a0€.`).waitFor()
  await issues(someone, 'Emitir nota de crédito de teste')
  await someone.title(/^Nota de crédito de teste/)
  assert.deepEqual((await reads(someone, hereId(someone))).lines.map((line) => [Number(line.quantity), Number(line.unit_price), line.units_returned]), [[10, 5, false]])

  // From the price that it has now, and up.
  await opens(someone, it)
  await says(someone, 'O preço mudou, ou há um desconto')
  await page.getByText('Agora é 45,00\u00a0€.').waitFor()
  // Exactly the one that it has now, with nothing rounded.
  await price('Pintura').fill('45')
  await page.getByText('É o preço de agora: esta linha não muda.', { exact: true }).waitFor()
  await price('Pintura').fill('')
  await price('Verniz').fill('22,5')
  await page.getByLabel('Sim, saiu errado').check()
  await page.getByText('Corrigir um valor a menos é obrigatório.').waitFor()
  await page.getByRole('button', { name: 'Preço errado na fatura' }).click()
  await page.getByRole('button', { name: 'Rever a nota' }).click()
  await someone.title('Emitir esta nota de débito de teste?')
  await page.getByText(`${it.document_number} fica, e a nota acrescenta-lhe 3,08\u00a0€.`).waitFor()
  await issues(someone, 'Emitir nota de débito de teste')
  await someone.title(/^Nota de débito de teste ND FORM2026\/\d+ emitida$/)
  await someone.leaves()
})

test('the price of a line with a discount is said so that nobody writes the other one', async () => {
  const someone = await Someone.signedIn({ size: 'phone' })
  const { page } = someone
  // Each one costs 0.0823042 with the discount.
  const sheets = { unit_price: '0.086636', discount_percent: '5' }
  const it = await invoice(someone, [{ description: 'Folhas', quantity: '31', ...sheets }])
  const many = await invoice(someone, [{ description: 'Etiquetas', quantity: '1000000', ...sheets }])
  await opens(someone, it)
  await says(someone, 'O preço mudou, ou há um desconto')
  const price = (line: string) => page.getByLabel(`Preço certo, já com o desconto: ${line}`)
  await page.getByText('Na fatura: 0,086636\u00a0€, com 5% de desconto. Agora fica em cerca de 0,0823\u00a0€. Escreva o preço já com o desconto, ou deixe em branco se está certo.').waitFor()
  assert.equal(await price('Folhas').getAttribute('placeholder'), '0,0823')
  await someone.looksRight('80-preco-com-desconto')
  await page.getByLabel('Sim, saiu errado').check()
  await page.getByRole('button', { name: 'Preço errado na fatura' }).click()

  // Whoever writes the price that they read says that it's right, and there is no note of what was rounded.
  await price('Folhas').fill('0,0823')
  await page.getByText('É o preço de agora, arredondado: esta linha não muda. Se forem muitas unidades e quiser exatamente 0,0823\u00a0€, escreva 0,082300.').waitFor()
  await someone.looksRight('81-preco-arredondado')
  await review(someone).click()
  await page.getByText('Escreva o preço certo de pelo menos uma linha.').waitFor()
  await price('Folhas').fill('0,082300')
  await page.getByText('Cada unidade baixa 0,0000042\u00a0€, em 31 h.').waitFor()
  // In 31 it isn't a cent, and the server says why there is no note.
  await review(someone).click()
  await page.getByText('Não muda nada na fatura: o valor é inferior a um cêntimo').first().waitFor()
  await someone.looksRight('83-menos-de-um-centimo')
  assert.equal((await notesOf(someone, it)).notes.length, 0)
  // In a million it is.
  await newPrice(someone, many, 'Etiquetas', '0,082300', 'Preço certo, já com o desconto')
  await review(someone).click()
  await issues(someone, 'Emitir nota de crédito de teste')
  await someone.title(/^Nota de crédito de teste .* emitida$/)
  assert.equal(Number((await reads(someone, hereId(someone))).totals.net), 4.2)
  await opens(someone, it)
  await says(someone, 'O preço mudou, ou há um desconto')
  await page.getByLabel('Sim, saiu errado').check()
  await page.getByRole('button', { name: 'Preço errado na fatura' }).click()

  // The one of the invoice, without the discount, is the easiest one to write by mistake.
  await price('Folhas').fill('0,086636')
  await page.getByText('É o preço sem o desconto de 5%. Se o desconto está certo, escreva o preço já com ele. Se não devia haver desconto, está bem assim. Cada unidade sobe cerca de 0,0043\u00a0€, em 31 h. A nota leva o valor exato.').waitFor()
  await someone.looksRight('82-preco-sem-o-desconto')
  await price('Folhas').fill('0,07')
  await page.getByText('Cada unidade baixa cerca de 0,0123\u00a0€, em 31 h. A nota leva o valor exato.').waitFor()
  await review(someone).click()
  await issues(someone, 'Emitir nota de crédito de teste')
  await someone.title(/^Nota de crédito de teste .* emitida$/)
  // What goes out is the exact difference, and not the one that people read.
  assert.deepEqual((await reads(someone, hereId(someone))).lines.map((line) => [Number(line.quantity), Number(line.unit_price)]), [[31, 0.0123042]])
  await someone.leaves()
})

test('a price that someone wrote with many decimals shows as they wrote it', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const it = await invoice(someone, [{ description: 'Parafusos', quantity: '1000', unit_price: '0.154321' }])
  await opens(someone, it)
  await says(someone, 'O preço mudou, ou há um desconto')
  await page.getByText('Agora é 0,154321\u00a0€. Deixe em branco se está certo.').waitFor()
  const price = page.getByLabel('Preço certo: Parafusos')
  assert.equal(await price.getAttribute('placeholder'), '0,154321')
  await price.fill('0,1543')
  await page.getByText('Cada unidade baixa 0,000021\u00a0€, em').waitFor()
  assert.equal(await page.getByText('cerca de').count(), 0)
  await price.fill('0,154321')
  await page.getByText('É o preço de agora: esta linha não muda.', { exact: true }).waitFor()
  await someone.leaves()
})

test('the average that a note leaves is said as about how much', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const it = await invoice(someone, [{ description: 'Candeeiro', quantity: '3', unit_price: '10.00' }])
  const less = { lines: [{ line_number: 1, units: '1', change: { less: { by: '1' } }, description: null, tax_point_date: null }] }
  await sent(someone, await noted(someone, it, less))
  await opens(someone, it)
  await says(someone, 'O preço mudou, ou há um desconto')
  // Without a discount there is nothing to say about one.
  await page.getByLabel('Preço certo: Candeeiro').waitFor()
  await page.getByText('Agora é cerca de 9,6667\u00a0€. Deixe em branco se está certo.').waitFor()
  await someone.leaves()
})

test('the proof of a note is what each customer can give, and without VAT there is nothing to prove', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const CASH = 'Caixa Que Espera, Lda.'
  const CHAIRS = { description: 'Cadeiras' }
  // Its VAT doesn't get to a cent, and in the screen it would be 0,00.
  const SCREW = { description: 'Parafuso', unit_price: '0.02' }
  const TRAINING = { description: 'Formação', vat_category: 'ISE', vat_percent: '0', exemption_code: 'M07' }
  const loses = page.getByText(/perde os .* de IVA desta nota|perder o IVA/)
  // Only the record says who buys as a person. While nobody wrote it, the text has to be right for both.
  const LOSES = 'Sem uma delas, perde os 2,30\u00a0€ de IVA desta nota.'
  for (const [name, nif, is_taxable_person, line, proof, lost] of [
    ['Confirma As Notas, Lda.', '599999993', true, CHAIRS, TO_A_COMPANY, LOSES],
    ['Ana Que Devolve', '123456789', false, CHAIRS, TO_A_PERSON, LOSES],
    ['Rui Que Ninguém Perguntou', '123456789', null, CHAIRS, TO_A_COMPANY, LOSES],
    // It's only due once the customer pays, and nobody knows if they did.
    [CASH, '599999993', true, CHAIRS, TO_A_COMPANY, 'Sem uma delas, pode perder o IVA desta nota.'],
    ['Um Parafuso, Lda.', '599999993', true, SCREW, null, null],
    ['Formação Isenta, Lda.', '599999993', true, TRAINING, null, null],
  ] as const) {
    const id = crypto.randomUUID()
    const made = await someone.ask('PUT', `${someone.company}/customers/${id}`, {
      code: null, nif, name, address: 'Rua do Exemplo, 9', city: 'Porto', postal_code: '4000-009', country: 'PT', is_taxable_person,
    }, { 'If-None-Match': '*' })
    assert.ok(made.status < 300, JSON.stringify(made.body))
    const sale = await invoice(someone, [line], { record: id })
    await opens(someone, sale)
    await says(someone, 'O cliente devolveu, ou desistiu')
    await page.getByRole('button', { name: `Mais uma unidade: ${line.description}` }).click()
    await page.getByRole('button', { name: 'Devolução' }).click()
    await page.getByRole('button', { name: 'Rever a nota' }).click()
    await someone.title('Emitir esta nota de crédito de teste?')
    if (name === CASH) {
      // No company here has a series of cash accounting for the note, so it's only said to be of it now.
      await page.route(`**/documents/${sale.id}/correctable`, async (route) => {
        const answer = await route.fetch()
        await route.fulfill({ response: answer, json: { ...((await answer.json()) as object), cash_vat: true } })
      })
      await page.reload()
      await someone.title('Emitir esta nota de crédito de teste?')
    }
    if (proof) await page.getByText(proof, { exact: true }).waitFor()
    // At a counter they already have it.
    assert.equal(await page.getByText('Envie a nota ao cliente.', { exact: true }).count(), proof === TO_A_PERSON ? 0 : 1, name)
    assert.deepEqual(await loses.allInnerTexts(), lost === null ? [] : [lost], name)
    await someone.looksRight(`42-prova-de-${name.slice(0, 5)}`)
  }
  await someone.leaves()
})

test('the right VAT is a note, unless a private customer would have to pay it', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  // One of its own. The others have a last invoice that other journeys count on.
  const creates = async (nif: string | null, is_taxable_person: boolean | null): Promise<string> => {
    const id = crypto.randomUUID()
    const created = await someone.ask('PUT', `${someone.company}/customers/${id}`, {
      code: null, nif, name: 'Alfarrabista Inventado', address: 'Rua Inventada, 9', city: 'Lisboa', postal_code: '1000-001', country: 'PT', is_taxable_person,
    }, { 'If-None-Match': '*' })
    assert.equal(created.status, 201, JSON.stringify(created.body))
    return id
  }
  const bookshop = await creates('599999993', true)
  const chooses = async (rate: string) => {
    await page.getByRole('combobox', { name: /^IVA certo/ }).click()
    await page.getByRole('option', { name: rate, exact: true }).click()
  }
  const high = await invoice(someone, [{ description: 'Livro', unit_price: '100.00' }])
  await opens(someone, high)
  await says(someone, 'A taxa de IVA está errada')
  await chooses('6%')
  await page.getByText('O IVA cobrado a mais recupera-se em quatro anos.').waitFor()
  await page.getByRole('button', { name: 'Taxa de IVA errada' }).click()
  await page.getByRole('button', { name: 'Rever a nota' }).click()
  await page.getByText(`O preço sem IVA de ${high.document_number} não muda. A nota tira-lhe 17,00\u00a0€ de IVA.`).waitFor()
  await someone.looksRight('45-iva')
  await issues(someone, 'Emitir nota de crédito de teste')
  await someone.title(/^Nota de crédito de teste/)

  const low = { description: 'Livro', unit_price: '100.00', vat_category: 'RED', vat_percent: '6' }
  // Whoever has a record but gave no NIF is a final consumer for the server too, and it would only say so at the end.
  for (const customer of ['final_consumer', { record: await creates(null, true) }]) {
    await opens(someone, await invoice(someone, [low], customer))
    await says(someone, 'A taxa de IVA está errada')
    await chooses('23%')
    await page.getByRole('heading', { name: 'Em regra, não se emite nada' }).waitFor()
    assert.equal(await page.getByRole('button', { name: 'Rever a nota' }).count(), 0)
  }
  // When nobody wrote whether they have an activity, it's asked.
  await opens(someone, await invoice(someone, [low], { record: await creates('599999993', null) }))
  await says(someone, 'A taxa de IVA está errada')
  await chooses('23%')
  await page.getByLabel('Sim, é um particular').check()
  await page.getByRole('heading', { name: 'Em regra, não se emite nada' }).waitFor()
  await page.getByLabel('Não, é uma empresa ou tem atividade').check()
  await page.getByRole('button', { name: 'Rever a nota' }).waitFor()
  // A company takes it off its own VAT.
  const business = await invoice(someone, [low], { record: bookshop })
  await opens(someone, business)
  await says(someone, 'A taxa de IVA está errada')
  await chooses('23%')
  await page.getByText('O imposto que falta entrega-se com uma declaração de substituição').waitFor()
  await page.getByRole('button', { name: 'Taxa de IVA errada' }).click()
  await page.getByRole('button', { name: 'Rever a nota' }).click()
  await page.getByText(`A nota acrescenta-lhe 17,00\u00a0€ de IVA.`).waitFor()
  await issues(someone, 'Emitir nota de débito de teste')
  await someone.title(/^Nota de débito de teste/)
  await someone.leaves()
})

test('an invoice with the wrong customer is cancelled, and the right one has the day of the sale', async () => {
  const someone = await Someone.signedIn({ look: 'dark' })
  const { page } = someone
  const it = await invoice(someone, [{ description: 'Montagem', unit_price: '33.00', tax_point_date: '2026-12-01' }])
  // The original went out, so someone has to say where it is.
  await someone.ask('POST', `${someone.company}/documents/${it.id}/pdf`)
  await opens(someone, it)
  await says(someone, 'Os dados estão errados')
  await page.getByLabel('Sim, ainda o tem').check()
  await page.getByText('A fatura errada não se anula: sai uma nota de crédito e uma fatura nova.').waitFor()
  assert.equal(await page.getByRole('button', { name: /^Anular/ }).count(), 0)
  await page.getByLabel('Já o devolveu ou apagou').check()
  await page.getByRole('button', { name: 'Dados do cliente errados' }).click()
  await page.getByText(`${it.document_number} deixa de valer. Não se pode voltar atrás.`).waitFor()
  await page.getByText('Só falta a fatura certa: faça-a a seguir.').waitFor()
  await someone.looksRight('46-anular')
  await issues(someone, `Anular ${it.document_number}`)
  await someone.title(`Documento de teste ${it.document_number}`)
  await page.getByText('Motivo: Dados do cliente errados').waitFor()
  assert.equal(await page.getByRole('button', { name: 'Corrigir ou anular' }).count(), 0)
  await someone.looksRight('47-anulada')
  await page.getByRole('button', { name: 'Fazer a fatura certa' }).click()
  await someone.title('Fatura por emitir')
  await someone.total('40,59 €')
  // It was delivered when it was, whenever the right invoice goes out.
  await someone.saved()
  assert.equal((await someone.ask<Draft>('GET', `${someone.company}/drafts/${someone.draft}`)).body.lines[0]?.tax_point_date, '2026-12-01')
  await page.goto(`${new URL(page.url()).origin}${home(someone)}/documentos/${it.id}/corrigir`)
  await page.getByText('Este documento já está anulado.').waitFor()
  await someone.leaves()
})

test('what is in the way of cancelling comes first, and only if it was also a mistake', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const it = await invoice(someone, [{ description: 'Repetida', quantity: '2' }])
  await opens(someone, it)
  await says(someone, 'O cliente devolveu, ou desistiu')
  await page.getByRole('button', { name: 'Mais uma unidade: Repetida' }).click()
  await page.getByRole('button', { name: 'Devolução' }).click()
  await page.getByRole('button', { name: 'Rever a nota' }).click()
  await issues(someone, 'Emitir nota de crédito de teste')
  await someone.title(/^Nota de crédito de teste/)
  const note = await reads(someone, hereId(someone))
  await opens(someone, it)
  await says(someone, 'Está repetida, ou a venda não existiu')
  await page.getByRole('heading', { name: `${it.document_number} ainda não se pode anular` }).waitFor()
  assert.equal(await page.getByRole('button', { name: /^Anular/ }).count(), 0)
  await page.getByRole('link', { name: note.document_number }).click()
  await someone.title(`Nota de crédito de teste ${note.document_number}`)
  await page.getByRole('button', { name: 'Corrigir ou anular' }).click()
  await says(someone, 'Esta nota foi um engano')
  await page.getByText('a nota está certa e não se anula').waitFor()
  await page.getByText('O cliente não pode ficar com ela.').waitFor()
  await page.getByText('Esta nota deixa de contar.').waitFor()
  await page.getByText('Se já declarou o IVA dela, fale com o contabilista.').waitFor()
  await page.getByRole('button', { name: 'Nota emitida por engano' }).click()
  await issues(someone, `Anular ${note.document_number}`)
  await page.getByText('Motivo: Nota emitida por engano').waitFor()
  await opens(someone, it)
  await says(someone, 'Está repetida, ou a venda não existiu')
  await page.getByRole('button', { name: 'Fatura repetida' }).click()
  // Every answer gets lost, also the one that says how it was left.
  const lost = await someone.loses('**/cancel', 9)
  await page.route(`**/documents/${it.id}`, (route) => (lost.reached > 0 ? route.abort() : route.continue()))
  await issues(someone, `Anular ${it.document_number}`)
  await page.getByRole('heading', { level: 1, name: 'Não sabemos se ficou anulado' }).waitFor({ timeout: 30_000 })
  assert.ok(lost.reached > 0)
  await page.unroute(`**/documents/${it.id}`)
  await page.unroute('**/cancel')
  await issues(someone, `Anular ${it.document_number}`)
  await page.getByText('Motivo: Fatura repetida').waitFor()
  // The sale already has the other invoice, so nobody is told to make one more.
  await page.getByText('Se esta venda não tem outra fatura e é desta empresa, falta a fatura certa.').waitFor()
  await page.getByText('O rascunho copia o cliente e a data da entrega desta, que podem ser o que estava errado').waitFor()
  assert.equal(await page.getByText('Se a venda existiu').count(), 0)
  await someone.leaves()
})

test('whoever is not an administrator goes the same way, and finds what to send at the end', async () => {
  const admin = await Someone.signedIn()
  await another(admin, 'gil')
  const it = await invoice(admin, [{ description: 'Engano' }])
  const someone = await (await Someone.arrives()).signIn('gil', SECRET)
  await someone.title('Rascunhos')
  const { page } = someone
  await opens(someone, it)
  await says(someone, 'Está repetida, ou a venda não existiu')
  await page.getByRole('heading', { name: 'Só um administrador pode anular' }).waitFor()
  assert.equal(await page.getByRole('button', { name: /^Anular/ }).count(), 0)
  assert.equal(await page.getByText(/nota de crédito/i).count(), 0)
  const address = (await page.locator('.written').innerText()).trim()
  await admin.page.goto(address)
  await admin.title('Está repetida, ou a venda não existiu')
  await admin.page.getByRole('button', { name: 'Fatura repetida' }).click()
  await issues(admin, `Anular ${it.document_number}`)
  await admin.page.getByText('Motivo: Fatura repetida').waitFor()
  await someone.leaves()
  await admin.leaves()
})

test('a note whose answer got lost is still one note, and never of whoever opens the address', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const it = await invoice(someone, [{ description: 'Perdida' }])
  await opens(someone, it)
  await says(someone, 'O cliente devolveu, ou desistiu')
  await page.getByRole('button', { name: 'Sai tudo' }).click()
  await page.getByRole('button', { name: 'Devolução' }).click()
  await page.getByRole('button', { name: 'Rever a nota' }).click()
  await someone.title('Emitir esta nota de crédito de teste?')
  await page.route('**/issue', (route) => route.abort())
  await issues(someone, 'Emitir nota de crédito de teste')
  await page.getByRole('heading', { level: 1, name: 'Não sabemos se a nota foi emitida' }).waitFor({ timeout: 30_000 })
  await page.getByText('Se não, sai em nome de rita.').waitFor()
  await page.unroute('**/issue')
  await page.reload()
  await someone.title('Emitir esta nota de crédito de teste?')
  await page.getByText('Alguém já carregou em «Emitir» neste documento. Pode estar a sair agora.').waitFor()
  assert.equal(await page.getByText('Carregue outra vez').count(), 0)
  await someone.loses('**/issue')
  await issues(someone, 'Emitir nota de crédito de teste')
  await someone.title(/^Nota de crédito de teste NC FORM2026\/\d+ emitida$/)
  const { body } = await someone.ask<Correctable>('GET', `${someone.company}/documents/${it.id}/correctable`)
  assert.equal(body.notes.length, 1)
  await someone.leaves()
})

test('the answers that correct nothing say what to do, and another choice leaves nothing behind', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const it = await invoice(someone, [{ description: 'Certa', quantity: '3' }])
  await opens(someone, it)
  await says(someone, 'O cliente nunca pagou')
  await page.getByText('não se anula nem se credita por não ter sido pago').waitFor()
  await page.getByRole('button', { name: 'Voltar' }).click()
  await someone.title(`Corrigir ou anular ${it.document_number}`)
  await says(someone, 'As quantidades estão erradas')
  await page.getByLabel('Ficaram unidades por faturar').check()
  await page.getByText('O que faltou vai noutra fatura, só com essas unidades.').waitFor()
  await page.getByText('no 5.º dia útil depois da entrega. Se já passou, faça-a na mesma').waitFor()
  await page.getByLabel('Faturei unidades a mais, que nunca foram entregues').check()
  await page.getByRole('button', { name: 'Continuar' }).click()
  await page.getByRole('button', { name: 'Mais uma unidade: Certa' }).click()
  await page.getByRole('button', { name: 'Unidades faturadas a mais' }).click()
  await page.getByRole('button', { name: 'Rever a nota' }).click()
  await someone.title('Emitir esta nota de crédito de teste?')
  const draft = someone.draft
  assert.equal((await someone.ask<Draft>('GET', `${someone.company}/drafts/${draft}`)).body.corrects?.reason, 'Unidades faturadas a mais')
  await page.getByRole('button', { name: 'Apagar e voltar a escolher' }).click()
  await someone.title(`Corrigir ou anular ${it.document_number}`)
  assert.equal((await someone.ask<{ code: string }>('GET', `${someone.company}/drafts/${draft}`)).body.code, 'draft_deleted')
  await someone.leaves()
})

test('an invoice with a receipt says which one, and that a true sale is not cancelled', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const it = await invoice(someone, [{ description: 'Paga' }])
  const receipt = await someone.pays([it])
  await opens(someone, it)
  await says(someone, 'Os dados estão errados')
  // The sale is true, so telling her to go back would only bring her here again.
  await page.getByText('Se tudo voltar, comece por anular o recibo').waitFor()
  await page.getByText(receipt.document_number).waitFor()
  assert.equal(await page.getByText('volte atrás').count(), 0)
  assert.equal(await page.getByRole('button', { name: /^Anular/ }).count(), 0)
  await page.getByRole('button', { name: 'Voltar' }).click()
  await says(someone, 'Está repetida, ou a venda não existiu')
  await page.getByText('Se estes recibos também foram um engano, anule-os primeiro:').waitFor()
  await page.getByText('volte atrás e diga o que aconteceu').waitFor()
  // With a true note there is no way out here, and it says why.
  await page.getByRole('button', { name: 'Voltar' }).click()
  await says(someone, 'O preço mudou, ou há um desconto')
  await page.getByLabel('Preço certo: Paga').fill('9')
  await page.getByLabel('Não. Mudou depois, por um desconto ou por acordo').check()
  await page.getByRole('button', { name: 'Desconto', exact: true }).click()
  await page.getByRole('button', { name: 'Rever a nota' }).click()
  await issues(someone, 'Emitir nota de crédito de teste')
  await someone.title(/^Nota de crédito de teste/)
  await opens(someone, it)
  await says(someone, 'Os dados estão errados')
  await page.getByText('A venda existiu, e estas notas corrigem-na.').waitFor()
  // What was paid can't go to another invoice yet, so there is no way out here.
  await page.getByText('os dados errados não se corrigem aqui. Fale com o seu contabilista.').waitFor()
  assert.equal(await page.getByRole('button', { name: 'Passar a fatura certa' }).count(), 0)
  assert.equal(await page.getByText('comece por anular o recibo').count(), 0)
  await someone.leaves()
})

test('whoever only reads finds no way to correct, not even by the address', async () => {
  const admin = await Someone.signedIn()
  const it = await invoice(admin, [{ description: 'Lida' }])
  const { body } = await admin.ask<{ code: string }>('POST', `${admin.company}/invitations`, { user_code: 'lea', name: 'Lea Exemplo', role: 'reader' })
  await admin.ask('POST', `${admin.company}/codes/redeem`, { action: 'join', code: body.code, login: 'lea', password: SECRET })
  const someone = await (await Someone.arrives()).signIn('lea', SECRET)
  await someone.title('Rascunhos')
  const { page } = someone
  await someone.goes(`${home(someone)}/documentos/${it.id}`)
  await someone.title(`Documento de teste ${it.document_number}`)
  assert.equal(await page.getByRole('button', { name: 'Corrigir ou anular' }).count(), 0)
  await someone.goes(`${home(someone)}/documentos/${it.id}/corrigir?porque=engano`)
  await page.getByText('O seu acesso é só de consulta.').waitFor()
  assert.equal(await page.getByRole('button', { name: /^Anular/ }).count(), 0)
  await someone.leaves()
  await admin.leaves()
})

test('a document that was not cancelled never looks as if it was', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const it = await invoice(someone, [{ description: 'Teimosa' }])
  await opens(someone, it)
  await says(someone, 'Está repetida, ou a venda não existiu')
  await page.getByRole('button', { name: 'Fatura repetida' }).click()
  // It never got there, and reading the document says that it's as it was.
  await page.route('**/cancel', (route) => route.abort())
  await issues(someone, `Anular ${it.document_number}`)
  await page.getByRole('heading', { level: 1, name: 'Não sabemos se ficou anulado' }).waitFor({ timeout: 30_000 })
  assert.equal((await reads(someone, it.id)).cancellation, null)
  await page.unroute('**/cancel')
  await issues(someone, `Anular ${it.document_number}`)
  await page.getByText('Motivo: Fatura repetida').waitFor()
  await someone.leaves()
})

/** Someone else with their own browser, in the same company. */
async function colleague(boss: Someone, name: string): Promise<Someone> {
  await another(boss, name)
  const someone = await (await Someone.arrives()).signIn(name, SECRET)
  await someone.title('Rascunhos')
  return someone
}
const notesOf = async (someone: Someone, { id }: Document) => (await someone.ask<Correctable>('GET', `${someone.company}/documents/${id}/correctable`)).body
const newPrice = async (someone: Someone, it: Document, line: string, price: string, name = 'Preço certo') => {
  await opens(someone, it)
  await says(someone, 'O preço mudou, ou há um desconto')
  await someone.page.getByLabel(`${name}: ${line}`).fill(price)
  await someone.page.getByLabel('Não. Mudou depois, por um desconto ou por acordo').check()
  await someone.page.getByRole('button', { name: 'Desconto', exact: true }).click()
}
const review = ({ page }: Someone) => page.getByRole('button', { name: 'Rever a nota' })
const ISSUE = 'Emitir nota de crédito de teste'
/** The page went to what there is to read, and it can be seen. */
async function isTold({ page }: Someone, title: string): Promise<void> {
  const heading = page.getByRole('heading', { name: title })
  await heading.waitFor()
  await page.waitForFunction(() => document.activeElement?.className === 'notices')
  const box = (await heading.boundingBox()) ?? assert.fail(title)
  assert.ok(box.y >= 0 && box.y < (page.viewportSize()?.height ?? 0), `${title} at ${box.y}`)
}

test('two people who give the same discount give it once, and see what the other did', async () => {
  const rita = await Someone.signedIn({ size: 'phone' })
  const alda = await colleague(rita, 'alda')
  const it = await invoice(rita, [{ description: 'Pintura', unit_price: '50.00' }])
  const { page } = rita
  await newPrice(rita, it, 'Pintura', '45')
  await newPrice(alda, it, 'Pintura', '45')
  await review(alda).click()
  await issues(alda, ISSUE)
  await alda.title(/^Nota de crédito de teste .* emitida$/)

  await review(rita).click()
  await isTold(rita, `Alguém mudou ${it.document_number} entretanto`)
  await page.getByText('tirou 6,15\u00a0€. Emitida por alda.').waitFor()
  await page.getByText('Agora é 45,00\u00a0€.').waitFor()
  await rita.looksRight('48-outra-pessoa-corrigiu')
  // With the right price already there, nothing is left to say.
  await page.waitForTimeout(1_600)
  await review(rita).click()
  await page.getByText('Escreva o preço certo de pelo menos uma linha.').waitFor()
  // Another discount is hers to give, from the price that it has now. But asking again isn't having seen what changed.
  await page.getByLabel('Preço certo: Pintura').fill('44')
  await page.getByText('Cada unidade baixa 1,00\u00a0€, em 1 h.').waitFor()
  await review(rita).click()
  await page.getByText('Marque primeiro o que tem de confirmar.').waitFor()
  await page.waitForTimeout(700)
  await rita.title('O preço mudou, ou há um desconto')
  assert.equal((await draftsOf(rita, it)).length, 0)
  await page.getByLabel('Já vi o que mudou, e quero corrigir mais do que isso.').check()
  await review(rita).click()
  await rita.title('Emitir esta nota de crédito de teste?')
  await page.getByRole('heading', { name: `${it.document_number} já tem notas` }).waitFor()
  await page.getByText('tirou 6,15\u00a0€. Emitida por alda.').waitFor()
  await issues(rita, ISSUE)
  await rita.title(/^Nota de crédito de teste .* emitida$/)
  assert.equal(Number((await notesOf(rita, it)).lines[0]?.unit_price_now), 44)
  await alda.leaves()
  await rita.leaves()
})

test('what someone had written is no answer after another person gives the same credit', async () => {
  const rita = await Someone.signedIn({ size: 'phone' })
  const iolanda = await colleague(rita, 'iolanda')
  const { page } = rita
  // Without a space to break it, as an address is.
  const name = 'https://exemplo.pt/cadeiras-de-escritorio-com-bracos-e-rodas'
  const it = await invoice(rita, [{ description: name, quantity: '10', unit_price: '10.00' }])
  await returns(rita, it, name)
  // She stops before issuing it, and Iolanda gives the same credit.
  await page.getByRole('link', { name: 'Atelier Modelo, Lda.' }).click()
  await returns(iolanda, it, name)
  await issues(iolanda, ISSUE)
  await iolanda.title(/^Nota de crédito de teste .* emitida$/)

  const there = `${home(rita)}/documentos/${it.id}/corrigir`
  const amount = page.getByLabel(`Unidades: ${name}`)
  for (const time of ['first', 'again']) {
    // Leaving without saying that she saw it doesn't make it hers either.
    await goesInside(rita, there)
    await says(rita, 'O cliente devolveu, ou desistiu')
    await page.getByRole('heading', { name: `Alguém mudou ${it.document_number} entretanto` }).waitFor()
    assert.equal(await amount.inputValue(), '', time)
    assert.equal(await page.getByRole('textbox', { name: 'Motivo' }).inputValue(), '', time)
    await page.getByText('tirou 12,30\u00a0€. Emitida por iolanda.').waitFor()
    await page.getByText(`${name}: 9 h, 90,00\u00a0€ sem IVA.`).waitFor()
  }
  await rita.looksRight('56-ja-foi-creditado')
  // The question is about the invoice, so another answer doesn't go around it.
  await goesInside(rita, there)
  await says(rita, 'As quantidades estão erradas')
  await page.getByLabel('Faturei unidades a mais, que nunca foram entregues').check()
  await page.getByRole('button', { name: 'Continuar' }).click()
  await page.getByRole('heading', { name: `Alguém mudou ${it.document_number} entretanto` }).waitFor()
  await page.getByText('tirou 12,30\u00a0€. Emitida por iolanda.').waitFor()
  assert.equal(await page.getByLabel('Já vi o que mudou, e quero corrigir mais do que isso.').isChecked(), false)
  await goesInside(rita, there)
  await says(rita, 'O cliente devolveu, ou desistiu')
  // What she writes now is still not enough by itself.
  await page.getByRole('button', { name: `Mais uma unidade: ${name}` }).click()
  await page.getByRole('button', { name: 'Devolução', exact: true }).click()
  await page.waitForTimeout(1_600)
  await review(rita).click()
  await page.getByText('Marque primeiro o que tem de confirmar.').waitFor()
  assert.equal((await notesOf(rita, it)).notes.length, 1)
  await page.getByLabel('Já vi o que mudou, e quero corrigir mais do que isso.').check()
  await review(rita).click()
  await rita.title('Emitir esta nota de crédito de teste?')
  // And it's the same draft as before, so there is no other one ready to go out.
  assert.equal((await draftsOf(rita, it)).length, 1)
  await issues(rita, ISSUE)
  await rita.title(/^Nota de crédito de teste .* emitida$/)
  assert.equal((await notesOf(rita, it)).notes.length, 2)
  assert.equal((await draftsOf(rita, it)).length, 0)
  await iolanda.leaves()
  await rita.leaves()
})

test('a long word makes no page wider than the phone', async () => {
  const someone = await Someone.signedIn({ size: 'phone' })
  const { page } = someone
  // Nothing in it lets a browser break it, as a hyphen would.
  const name = 'Supercalifragilisticoexpialidosoantidisestablishmentarianismo'
  const it = await invoice(someone, [{ description: name, quantity: '3' }])
  await opens(someone, it)
  for (const [i, why] of ['O cliente devolveu, ou desistiu', 'O preço mudou, ou há um desconto', 'A taxa de IVA está errada'].entries()) {
    await says(someone, why)
    await page.getByRole('textbox', { name: 'Motivo' }).waitFor()
    await someone.looksRight(`57-palavra-comprida-${i + 1}`)
    await page.goBack()
  }
  await returns(someone, it, name)
  await someone.looksRight('57-palavra-comprida-nota')
  await someone.leaves()
})

test('the same return in two screens is not issued twice by pressing again', async () => {
  const boss = await Someone.signedIn()
  const eva = await colleague(boss, 'eva')
  for (const [size, pause] of [['phone', 500], ['desk', 800], ['desk', 1_700]] as const) {
    const rita = await Someone.signedIn({ size })
    const { page } = rita
    const it = await invoice(rita, [{ description: 'Cadeira', quantity: '4' }])
    const back = async (someone: Someone) => {
      await opens(someone, it)
      await says(someone, 'O cliente devolveu, ou desistiu')
      await someone.page.getByRole('button', { name: 'Mais uma unidade: Cadeira' }).click()
      await someone.page.getByRole('button', { name: 'Devolução' }).click()
      await review(someone).click()
      await someone.title('Emitir esta nota de crédito de teste?')
    }
    await back(rita)
    await back(eva)
    await issues(eva, ISSUE)
    await eva.title(/^Nota de crédito de teste .* emitida$/)

    const button = page.getByRole('button', { name: ISSUE, exact: true })
    await page.waitForTimeout(1_600)
    await button.focus()
    for (let presses = 0; presses < 3; presses += 1) {
      await page.keyboard.press('Enter')
      if (presses === 0) await isTold(rita, `Alguém mudou ${it.document_number} entretanto`)
      await page.waitForTimeout(pause)
    }
    // Whoever goes back to the button finds what is missing.
    await button.click()
    await page.getByText('Marque primeiro o que tem de confirmar.').waitFor()
    assert.equal(await page.evaluate(() => document.activeElement?.id), 'confirm-changed')
    assert.equal((await notesOf(rita, it)).notes.length, 1)
    await page.getByText('Emitida por eva.').waitFor()
    if (size === 'phone') await rita.looksRight('49-nota-que-mudou')
    // After loading the page again she still has to see it.
    await page.reload()
    await isTold(rita, `Alguém mudou ${it.document_number} entretanto`)
    await page.getByLabel('Já vi o que mudou, e quero emitir mais esta nota.').check()
    await issues(rita, ISSUE)
    await rita.title(/^Nota de crédito de teste .* emitida$/)
    assert.equal((await notesOf(rita, it)).notes.length, 2)
    await rita.leaves()
  }
  await eva.leaves()
  await boss.leaves()
})

test('nobody says for her that the original is not with the customer', async () => {
  const rita = await Someone.signedIn({ size: 'phone' })
  const raul = await colleague(rita, 'raul')
  const it = await invoice(rita, [{ description: 'Enviada' }])
  const { page } = rita
  await opens(rita, it)
  await says(rita, 'Está repetida, ou a venda não existiu')
  // It never left, so nobody has to say that it came back.
  await page.getByText('Não há registo de alguém ter descarregado o original.').waitFor()
  assert.equal(await page.getByLabel('Não, nunca lhe chegou').count(), 0)
  const cancel = page.getByRole('button', { name: `Anular ${it.document_number}` })
  await page.getByRole('button', { name: 'Fatura repetida' }).click()
  // He sends it to the customer with her screen open.
  const pdf = await raul.ask('POST', `${raul.company}/documents/${it.id}/pdf`)
  assert.equal(pdf.status, 200, JSON.stringify(pdf.body))
  assert.equal((await reads(rita, it.id)).original_printed, true)
  await issues(rita, `Anular ${it.document_number}`)
  await isTold(rita, 'O original foi descarregado entretanto')
  assert.equal(await cancel.count(), 0)
  assert.equal(await page.getByLabel('Não, nunca lhe chegou').isChecked(), false)
  assert.equal((await reads(rita, it.id)).cancellation, null)
  await rita.looksRight('50-original-descarregado')
  await page.getByLabel('Sim, ainda o tem').check()
  await page.getByText('Enquanto o cliente o tiver, não se pode anular').waitFor()
  assert.equal(await cancel.count(), 0)
  // What she wrote is still there.
  await page.getByLabel('Já o devolveu ou apagou').check()
  await issues(rita, `Anular ${it.document_number}`)
  await page.getByText('Motivo: Fatura repetida').waitFor()
  await raul.leaves()
  await rita.leaves()
})

test('whoever knows that the original left is heard, also if the server does not know it', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const it = await invoice(someone, [{ description: 'Reposta' }])
  await opens(someone, it)
  await says(someone, 'Está repetida, ou a venda não existiu')
  const cancel = page.getByRole('button', { name: `Anular ${it.document_number}` })
  await cancel.waitFor()
  const left = page.getByLabel('O cliente recebeu-o. Se não marcar, diz que nunca o teve.')
  await left.check()
  // Now it has to be somewhere, and nothing answers for them.
  assert.equal(await cancel.count(), 0)
  assert.equal(await page.getByLabel('Não, nunca lhe chegou').count(), 0)
  await page.getByLabel('Sim, ainda o tem').check()
  await page.getByText('Se não der, fale com o contabilista antes de fazer outra coisa.').waitFor()
  assert.equal(await cancel.count(), 0)
  await someone.looksRight('53-original-que-saiu')
  // What was said goes with the box.
  await left.uncheck()
  await cancel.waitFor()
  await left.check()
  assert.equal(await page.getByLabel('Sim, ainda o tem').isChecked(), false)
  await page.getByLabel('Já o devolveu ou apagou').check()
  await page.getByRole('button', { name: 'Fatura repetida' }).click()
  const sent = page.waitForRequest('**/cancel')
  await issues(someone, `Anular ${it.document_number}`)
  assert.deepEqual((await sent).postDataJSON(), { reason: 'Fatura repetida', original_printed: true, original_recovered: true, confirmed: [] })
  await page.getByText('Motivo: Fatura repetida').waitFor()
  await someone.leaves()
})

test('after a lost answer, what the server says next is dealt with', async () => {
  const rita = await Someone.signedIn()
  const igor = await colleague(rita, 'igor')
  const { page } = rita
  const back = async (someone: Someone, it: Document) => {
    await opens(someone, it)
    await says(someone, 'O cliente devolveu, ou desistiu')
    await someone.page.getByRole('button', { name: 'Mais uma unidade: Banco' }).click()
    await someone.page.getByRole('button', { name: 'Devolução' }).click()
    await review(someone).click()
    await someone.title('Emitir esta nota de crédito de teste?')
  }
  const it = await invoice(rita, [{ description: 'Banco', quantity: '4' }])
  await back(rita, it)
  await page.route('**/issue', (route) => route.abort())
  await issues(rita, ISSUE)
  await page.getByRole('heading', { level: 1, name: 'Não sabemos se a nota foi emitida' }).waitFor({ timeout: 30_000 })
  await page.unroute('**/issue')
  await back(igor, it)
  await issues(igor, ISSUE)
  await igor.title(/^Nota de crédito de teste .* emitida$/)
  // Hers can still be on its way, so nobody says that it isn't. But she sees his, and goes on from here.
  await issues(rita, 'Emitir')
  await isTold(rita, `Alguém mudou ${it.document_number} entretanto`)
  await rita.title('Não sabemos se a nota foi emitida')
  await page.getByText('Emitida por igor.').waitFor()
  await page.getByLabel('Já vi o que mudou, e quero emitir mais esta nota.').check()
  await issues(rita, 'Emitir')
  await rita.title(/^Nota de crédito de teste .* emitida$/)
  assert.equal((await notesOf(rita, it)).notes.length, 2)

  // Cancelling can't be done twice, so there the refusal and the document say it all.
  const other = await invoice(rita, [{ description: 'Banco', quantity: '4' }])
  await opens(rita, other)
  await says(rita, 'Está repetida, ou a venda não existiu')
  await page.getByRole('button', { name: 'Fatura repetida' }).click()
  await page.route('**/cancel', (route) => route.abort())
  await issues(rita, `Anular ${other.document_number}`)
  await page.getByRole('heading', { level: 1, name: 'Não sabemos se ficou anulado' }).waitFor({ timeout: 30_000 })
  await page.unroute('**/cancel')
  await back(igor, other)
  await issues(igor, ISSUE)
  await igor.title(/^Nota de crédito de teste .* emitida$/)
  await issues(rita, `Anular ${other.document_number}`)
  await rita.title('Está repetida, ou a venda não existiu')
  await isTold(rita, `${other.document_number} ainda não se pode anular`)
  await page.getByText('Emitida por igor.').waitFor()
  assert.equal((await reads(rita, other.id)).cancellation, null)
  await igor.leaves()
  await rita.leaves()
})

test('while nobody knows if it was cancelled, nothing on the page says that it was not', async () => {
  const someone = await Someone.signedIn({ size: 'phone' })
  const { page } = someone
  const it = await invoice(someone, [{ description: 'Candeeiro' }])
  await opens(someone, it)
  await says(someone, 'Está repetida, ou a venda não existiu')
  await page.getByRole('button', { name: 'Fatura repetida' }).click()
  // Someone takes the original while they read, so the server cancels nothing, and says it.
  await takes(someone, it)
  await issues(someone, `Anular ${it.document_number}`)
  const wasRefused = page.getByRole('heading', { name: 'O original foi descarregado entretanto' })
  await wasRefused.waitFor()
  await page.getByLabel('Já o devolveu ou apagou').check()
  // Now it does, and the answer gets lost, and so does reading the invoice.
  await someone.loses('**/cancel', 9)
  const one = /documents\/[0-9a-f-]+$/
  await page.route(one, (route) => route.abort())
  await issues(someone, `Anular ${it.document_number}`)
  await page.getByRole('heading', { level: 1, name: 'Não sabemos se ficou anulado' }).waitFor({ timeout: 30_000 })
  assert.equal(await wasRefused.count(), 0)
  await someone.looksRight('54-nao-sabemos-se-anulou')
  await page.unroute(one)
  assert.notEqual((await reads(someone, it.id)).cancellation, null)
  await page.unroute('**/cancel')
  await issues(someone, `Anular ${it.document_number}`)
  await someone.title(`Documento de teste ${it.document_number}`)
  await someone.leaves()
})

/** What the page says now that only someone who knows what happened could say. */
const saidOf = async ({ page }: Someone) => {
  const said = await page.locator('main').innerText()
  return claims.filter((it) => said.includes(it))
}

// The first request did it, and its answer got lost. What the server says of the ones after it is only of them.
for (const { code, own } of [
  { code: 'try_again', own: 'O servidor está ocupado.' },
  { code: 'other_entry', own: 'Alguém entrou outra vez neste browser a meio.' },
  // Pressing does nothing until someone solves it.
  { code: 'company_unavailable', own: 'Depois de resolvido, carregue outra vez em «' },
]) {
  test(`after a lost answer, a refusal says nothing of the request before it, for a cancellation and for a note: ${code}`, async () => {
    const someone = await Someone.signedIn()
    const { page } = someone
    /** The first one gets there, and nothing of what comes back is of it. */
    const loses = async (path: string, proof: RegExp) => {
      let asked = 0
      await page.route(path, async (route) => {
        asked += 1
        if (asked > 1) return route.fulfill(refusal(code))
        await route.fetch()
        await route.abort()
      })
      await page.route(proof, (route) => route.abort())
    }
    const it = await invoice(someone, [{ description: 'Persiana', quantity: '2' }])
    await returns(someone, it, 'Persiana')
    const draft = /rascunhos\/([^/?]+)/.exec(page.url())?.[1] ?? assert.fail(page.url())
    await loses('**/issue', new RegExp(`/documents/${draft}$`))
    await issues(someone, ISSUE)
    await page.getByRole('heading', { level: 1, name: 'Não sabemos se a nota foi emitida' }).waitFor({ timeout: 30_000 })
    assert.deepEqual(await saidOf(someone), [])
    await page.getByText(own).waitFor()
    await someone.looksRight(`55-nota-${code}`)
    await page.unroute(new RegExp(`/documents/${draft}$`))
    assert.equal((await reads(someone, draft)).kind, 'NC')
    await page.unrouteAll()

    const other = await invoice(someone, [{ description: 'Estore' }])
    await opens(someone, other)
    await says(someone, 'Está repetida, ou a venda não existiu')
    await page.getByRole('button', { name: 'Fatura repetida' }).click()
    await loses('**/cancel', new RegExp(`/documents/${other.id}$`))
    await issues(someone, `Anular ${other.document_number}`)
    await page.getByRole('heading', { level: 1, name: 'Não sabemos se ficou anulado' }).waitFor({ timeout: 30_000 })
    assert.deepEqual(await saidOf(someone), [])
    await page.getByText(own).waitFor()
    await someone.looksRight(`55-anular-${code}`)
    await page.unrouteAll()
    assert.notEqual((await reads(someone, other.id)).cancellation, null)
    await issues(someone, `Anular ${other.document_number}`)
    await someone.title(`Documento de teste ${other.document_number}`)
    await someone.leaves()
  })
}

const BUSY = 'O servidor está ocupado. Tente outra vez daqui a pouco.'

test('whoever comes back and looks while the server is busy hears nothing of what they asked before', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const it = await invoice(someone, [{ description: 'Biombo', quantity: '2' }])
  const away = async () => {
    await page.getByText('Estamos a perguntar outra vez').waitFor()
    await page.getByRole('link', { name: 'Atelier Modelo, Lda.' }).click()
    await someone.title('Rascunhos')
    await goesInside(someone, `${home(someone)}/documentos/${it.id}/corrigir`)
  }
  // The note first, which stays in the way of cancelling until its draft is gone.
  await returns(someone, it, 'Biombo')
  const draft = /rascunhos\/([^/?]+)/.exec(page.url())?.[1] ?? assert.fail(page.url())
  await neverArrives(someone, '**/issue')
  await issues(someone, ISSUE)
  await away()
  await someone.title('Não sabemos se a nota foi emitida')
  await page.waitForTimeout(1_600)
  await page.route(new RegExp(`/documents/${draft}$`), (route) => route.fulfill(refusal('try_again')))
  await page.getByRole('button', { name: 'Ver agora' }).click()
  await page.getByText(BUSY).waitFor()
  assert.deepEqual(await saidOf(someone), [])
  // Deleting its draft is another request, and what is refused is only that.
  await page.route(new RegExp(`/drafts/${draft}$`), (route) => (route.request().method() === 'DELETE' ? route.fulfill(refusal('try_again')) : route.continue()))
  await page.unroute(new RegExp(`/documents/${draft}$`))
  await page.getByRole('button', { name: 'Ver agora' }).click()
  await page.getByText('já não pode sair').waitFor()
  await page.getByRole('button', { name: 'Escolher outra coisa' }).click()
  await page.getByText(BUSY).waitFor()
  assert.deepEqual(await saidOf(someone), [])
  await page.unrouteAll()
  await page.getByRole('button', { name: 'Escolher outra coisa' }).click()
  await someone.title(`Corrigir ou anular ${it.document_number}`)

  // Cancelled, and nobody heard it.
  await says(someone, 'Está repetida, ou a venda não existiu')
  await page.getByRole('button', { name: 'Fatura repetida' }).click()
  await someone.loses('**/cancel', 9)
  const own = new RegExp(`/documents/${it.id}$`)
  await page.route(own, (route) => route.abort())
  await issues(someone, `Anular ${it.document_number}`)
  await page.getByText('Estamos a perguntar outra vez').waitFor()
  await page.unroute(own)
  await page.getByRole('link', { name: 'Atelier Modelo, Lda.' }).click()
  await someone.title('Rascunhos')
  await goesInside(someone, `${home(someone)}/documentos/${it.id}/corrigir`)
  await someone.title('Não sabemos se ficou anulado')
  await page.waitForTimeout(1_600)
  await page.route(own, (route) => route.fulfill(refusal('try_again')))
  await page.getByRole('button', { name: 'Ver agora' }).click()
  await page.getByText(BUSY).waitFor()
  assert.deepEqual(await saidOf(someone), [])
  await someone.looksRight('55-ver-agora-ocupado')
  // Loading it again forgets what was asked.
  await page.reload()
  await page.getByText('Se já carregou em «Anular», pode ter ficado anulado.').waitFor()
  assert.deepEqual(await saidOf(someone), [])
  await page.unrouteAll()
  await page.getByRole('button', { name: 'Tentar outra vez' }).click()
  await page.getByText(BUSY).waitFor({ state: 'detached' })
  assert.notEqual((await reads(someone, it.id)).cancellation, null)
  await someone.leaves()
})

test('whoever loads the page of a note again while the request is slow gets there by themselves', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const it = await invoice(someone, [{ description: 'Cabide', quantity: '2' }])
  await returns(someone, it, 'Cabide')
  const draft = /rascunhos\/([^/?]+)/.exec(page.url())?.[1] ?? assert.fail(page.url())
  let sent: object | null = null
  await page.route('**/issue', (route) => {
    sent = route.request().postDataJSON() as object
  }, { times: 1 })
  const leaves = page.waitForRequest('**/issue')
  await issues(someone, ISSUE)
  await leaves
  await page.reload()
  await page.getByText('Alguém já carregou em «Emitir» neste documento. Pode estar a sair agora.').waitFor()
  assert.deepEqual(await saidOf(someone), [])
  assert.equal((await someone.ask('POST', `${someone.company}/drafts/${draft}/issue`, sent ?? assert.fail('nothing was asked'))).status, 200)
  await someone.title(/^Nota de crédito de teste NC FORM2026\/\d+$/)
  const { body } = await someone.ask<Correctable>('GET', `${someone.company}/documents/${it.id}/correctable`)
  assert.equal(body.notes.length, 1)
  await someone.leaves()
})

test('someone who left while it was being cancelled hears that the server refused it', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const it = await invoice(someone, [{ description: 'Candeeiro' }])
  await opens(someone, it)
  await says(someone, 'Está repetida, ou a venda não existiu')
  await page.getByRole('button', { name: 'Fatura repetida' }).click()
  // Someone takes the original while they read, so the server won't cancel it.
  await takes(someone, it)
  let arrives = () => {}
  const held = new Promise<void>((resolve) => { arrives = resolve })
  await page.route('**/cancel', async (route) => {
    await held
    await route.continue()
  })
  await issues(someone, `Anular ${it.document_number}`)
  await page.waitForTimeout(300)
  // The page reads the invoice, which isn't cancelled, and that proves nothing yet.
  await goesInside(someone, `${home(someone)}/documentos/${it.id}`)
  await page.getByRole('heading', { name: 'Ainda estamos a anular' }).waitFor()
  await page.waitForTimeout(500)
  arrives()
  await page.getByRole('heading', { name: 'Nada foi anulado' }).waitFor()
  await page.waitForTimeout(300)
  await someone.leaves()
})

test('while a cancellation is on its way, the refusal before it is no longer there', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const it = await invoice(someone, [{ description: 'Tapete' }])
  await opens(someone, it)
  await says(someone, 'Está repetida, ou a venda não existiu')
  await page.getByRole('button', { name: 'Fatura repetida' }).click()
  await takes(someone, it)
  await issues(someone, `Anular ${it.document_number}`)
  await page.getByText('Nada foi anulado.').waitFor()
  await page.getByLabel('Já o devolveu ou apagou').check()
  let arrives = () => {}
  const held = new Promise<void>((resolve) => { arrives = resolve })
  await page.route('**/cancel', async (route) => {
    const response = await route.fetch()
    await held
    await route.fulfill({ response })
  })
  await issues(someone, `Anular ${it.document_number}`)
  await page.getByRole('button', { name: 'A anular…' }).waitFor()
  await page.waitForTimeout(500)
  assert.notEqual((await reads(someone, it.id)).cancellation, null)
  assert.deepEqual(await saidOf(someone), [])
  arrives()
  await someone.title(`Documento de teste ${it.document_number}`)
  await someone.leaves()
})

/** Says that one unit came back, until the review. */
async function returns(someone: Someone, it: Document, line: string): Promise<void> {
  await opens(someone, it)
  await says(someone, 'O cliente devolveu, ou desistiu')
  await someone.page.getByRole('button', { name: `Mais uma unidade: ${line}` }).click()
  await someone.page.getByRole('button', { name: 'Devolução' }).click()
  await review(someone).click()
  await someone.title('Emitir esta nota de crédito de teste?')
}
type Listed = { items: { id: string; corrects: string | null }[] }
const draftsOf = async (someone: Someone, { document_number }: Document) =>
  (await someone.ask<Listed>('GET', `${someone.company}/drafts?limit=200`)).body.items.filter((it) => it.corrects === document_number)

const ROUNDED = 'As parcelas que aqui se mostram estão arredondadas ao cêntimo.'
/** A note that settles cents says it once, and never that its total is the one of the exact amounts. Only what that leaves out is rounded. */
async function saysWhatItSettles({ page }: Someone, isAll: boolean): Promise<void> {
  await page.getByText('Esta nota acerta os cêntimos para que as notas somem o total da fatura').waitFor()
  assert.equal(await page.getByText('Esta nota acerta os cêntimos').count(), 1)
  assert.equal(await page.getByText(ROUNDED).count(), isAll ? 0 : 1)
  assert.equal(await page.getByText('valores exatos').count(), 0)
  assert.equal(await page.getByText('O valor sem IVA desta nota fica a').count(), 0)
  assert.equal(await page.locator('.sums .why').count(), 0)
}

test('a note that moves its total by a cent says so, before and after it is issued', async () => {
  const someone = await Someone.signedIn({ size: 'phone' })
  const { page } = someone
  // The invoice is 36,94 €, and three notes of 12,31 € would leave a cent.
  const it = await invoice(someone, [{ description: 'Parafusos', quantity: '3', unit_price: '10.01' }])
  const settles = page.getByText('Esta nota acerta os cêntimos para que as notas somem o total da fatura: 0,01\u00a0€ a mais no total.')
  const totals: string[] = []
  for (const time of [1, 2, 3]) {
    await returns(someone, it, 'Parafusos')
    const isMoved = (await page.locator('.sums .gross dd').first().innerText()) === '12,32\u00a0€'
    assert.equal(await settles.count(), isMoved ? 1 : 0, `${time}`)
    if (isMoved) {
      await saysWhatItSettles(someone, true)
      await someone.looksRight('56-nota-que-acerta')
    }
    await issues(someone, ISSUE)
    await someone.title(/^Nota de crédito de teste .* emitida$/)
    assert.equal(await settles.count(), isMoved ? 1 : 0, `${time}, issued`)
    if (isMoved) await saysWhatItSettles(someone, true)
    totals.push((await reads(someone, hereId(someone))).totals.gross)
  }
  assert.deepEqual(totals.sort(), ['12.31', '12.31', '12.32'])
  await someone.leaves()
})

/** A note that another program writes, and that is only seen here. */
async function noted(someone: Someone, it: Document, correction: Record<string, unknown>): Promise<string> {
  const id = crypto.randomUUID()
  const saved = await someone.ask('PUT', `${someone.company}/drafts/${id}/note`, {
    series_id: await someone.series('NC'), date: null, invoice_id: it.id, reason: 'Acerto', correction,
  }, { 'If-None-Match': '*' })
  assert.equal(saved.status, 201, JSON.stringify(saved.body))
  return id
}
async function sent(someone: Someone, id: string): Promise<Document> {
  const { body: check } = await someone.ask<DraftCheck>('POST', `${someone.company}/drafts/${id}/check`)
  const issued = await someone.ask<Document>('POST', `${someone.company}/drafts/${id}/issue`, { fingerprint: check.fingerprint, confirmed: check.to_confirm })
  assert.equal(issued.status, 200, JSON.stringify(issued.body))
  return issued.body
}
const newVat = (line_number: number, vat_category: string, vat_percent: string) => ({ line_number, vat_category, vat_percent, exemption_code: null, description: null, tax_point_date: null })
const onlyVat = (...lines: unknown[]) => ({ vat: { lines, price_without_vat: false } })
const reviews = async (someone: Someone, id: string) => {
  await someone.goes(`${home(someone)}/rascunhos/${id}/rever`)
  await someone.title('Emitir esta nota de crédito de teste?')
  return (await someone.ask<DraftCheck>('POST', `${someone.company}/drafts/${id}/check`)).body
}

test('a note of the VAT of cheap lines says next to the VAT why they do not add up', async () => {
  const someone = await Someone.signedIn({ size: 'phone' })
  const { page } = someone
  const it = await invoice(someone, Array.from({ length: 10 }, (_, i) => ({ description: `Folha ${i + 1}`, unit_price: '0.02' })))
  const { totals } = await reviews(someone, await noted(someone, it, onlyVat(...it.lines.map((_, i) => newVat(i + 1, 'RED', '6')))))
  assert.deepEqual([totals?.lines_add_up, totals?.totals_add_up], [false, true])
  // Each one is less than half a cent, and all of them are three.
  assert.equal(await page.getByText('Diferença de IVA: 0,00\u00a0€').count(), 10)
  const row = page.locator('.sums > div').nth(1)
  assert.equal(await row.locator('dd').first().innerText(), '0,03\u00a0€')
  await row.getByText('Calculado com os valores exatos.').waitFor()
  assert.equal(await page.getByText('Calculado com os valores exatos.').count(), 1)
  await row.scrollIntoViewIfNeeded()
  await someone.looksRight('57-nota-so-de-iva')
  await issues(someone, ISSUE)
  await someone.title(/^Nota de crédito de teste .* emitida$/)
  await row.getByText('Calculado com os valores exatos.').waitFor()
  await someone.leaves()
})

/** What the server says of the totals, right below them, and neither at the top nor in a box to confirm. */
async function saysBelow({ page }: Someone, check: DraftCheck, codes: string[]): Promise<void> {
  assert.deepEqual(check.warnings.map((it) => it.code), codes)
  assert.deepEqual(check.to_confirm, [])
  // How far the base is from the lines is already in what the note settles.
  for (const { detail } of check.warnings.filter((it) => it.code !== 'base_moves')) {
    await page.locator('.paper .sums ~ *').getByText(detail).waitFor()
    assert.equal(await page.getByText(detail).count(), 1, detail)
  }
  for (const code of codes) assert.equal(await page.locator(`#confirm-${code}`).count(), 0)
}
/** The notes before this one were issued in the same minute, and then it may ask if they were seen. */
const sawTheOthers = async ({ page }: Someone) => {
  const seen = page.getByLabel('Já vi o que mudou, e quero emitir mais esta nota.')
  if (await seen.count()) await seen.check()
}

test('a note whose base is some cents away from its lines says it once', async () => {
  const someone = await Someone.signedIn({ size: 'phone' })
  const { page } = someone
  const it = await invoice(someone, Array.from({ length: 5 }, (_, i) => ({ description: `Peça ${i + 1}`, unit_price: '2.35' })))
  for (const line of [1, 2, 3, 4, 5]) await sent(someone, await noted(someone, it, onlyVat(newVat(line, 'INT', '13'))))
  const check = await reviews(someone, await noted(someone, it, { everything: { units_returned: true } }))
  await saysBelow(someone, check, ['base_moves'])
  // What it settles is all that is missing, and the server says so.
  assert.deepEqual([check.totals?.lines_add_up, check.totals?.totals_add_up], [true, true])
  await saysWhatItSettles(someone, true)
  await page.getByText('0,02\u00a0€ a menos no valor sem IVA e 0,03\u00a0€ a menos no total.').waitFor()
  await page.locator('.sums').scrollIntoViewIfNeeded()
  await someone.looksRight('58-base-que-se-mexe')
  await sawTheOthers(someone)
  await issues(someone, ISSUE)
  await someone.title(/^Nota de crédito de teste .* emitida$/)
  assert.equal((await reads(someone, it.id)).outstanding, '0.00')
  await someone.leaves()
})

test('a note whose cents are not all of what it settles says that the others are rounded', async () => {
  const someone = await Someone.signedIn({ size: 'phone' })
  const { page } = someone
  const [low, middle, high] = [{ vat_category: 'RED', vat_percent: '6' }, { vat_category: 'INT', vat_percent: '13' }, { vat_category: 'NOR', vat_percent: '23' }]
  // The first two as in servidor/tests/printing.rs. In the first one nothing adds up, in the second it's the VAT of each rate, and in
  // the last one it's the lines, which show 0.10 and 0.13 for 0.24.
  const cases = [
    { of: [{ quantity: '2', unit_price: '0.054', ...low }, { quantity: '3', unit_price: '0.863', ...low }], before: 1, addUp: [false, false] },
    { of: [{ quantity: '4', unit_price: '0.016', ...low }, { quantity: '3', unit_price: '0.572', ...middle }], before: 0, addUp: [true, false] },
    { of: [{ quantity: '2', unit_price: '0.104', ...high }, { quantity: '2', unit_price: '0.134', ...high }], before: 0, addUp: [false, true] },
  ]
  const one = { lines: [1, 2].map((line_number) => ({ line_number, units: '1', change: { returned: { unit_value: null } }, description: null, tax_point_date: null })) }
  for (const { of, before, addUp } of cases) {
    const it = await invoice(someone, of.map((line, i) => ({ description: `Etiqueta ${i + 1}`, ...line })))
    for (let i = 0; i < before; i += 1) await sent(someone, await noted(someone, it, one))
    const { totals } = await reviews(someone, await noted(someone, it, one))
    assert.deepEqual([totals?.lines_add_up, totals?.totals_add_up], addUp)
    const says = page.getByText(`Esta nota acerta os cêntimos para que as notas somem o total da fatura: 0,01\u00a0€ a mais no total. ${ROUNDED}`)
    await says.waitFor()
    await saysWhatItSettles(someone, false)
    if (before) await someone.looksRight('60-nota-arredondada')
    await sawTheOthers(someone)
    await issues(someone, ISSUE)
    await someone.title(/^Nota de crédito de teste .* emitida$/)
    await says.waitFor()
    await saysWhatItSettles(someone, false)
  }
  await someone.leaves()
})

test('a note with no room for all the VAT says how much is left out, and to tell the accountant', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  // As in servidor/tests/noting.rs: one by one until there is nothing, and then the ones that took nothing, and one more, go away.
  const it = await invoice(someone, [{ description: 'Etiquetas', quantity: '60', unit_price: '0.004' }])
  const one = { lines: [{ line_number: 1, units: '1', change: { returned: { unit_value: null } }, description: null, tax_point_date: null }] }
  const all = { everything: { units_returned: true } }
  const notes: Document[] = []
  for (let i = 0; i < 59; i += 1) notes.push(await sent(someone, await noted(someone, it, one)))
  notes.push(await sent(someone, await noted(someone, it, all)))
  const [some] = notes.filter((note) => Number(note.totals.gross) > 0)
  for (const { id } of [...notes.filter((note) => Number(note.totals.gross) === 0), some!]) {
    const cancelled = await someone.ask('POST', `${someone.company}/documents/${id}/cancel`, { reason: 'Engano', original_printed: false, original_recovered: false, confirmed: [] })
    assert.equal(cancelled.status, 200, JSON.stringify(cancelled.body))
  }
  const check = await reviews(someone, await noted(someone, it, all))
  await saysBelow(someone, check, ['base_moves', 'vat_does_not_fit'])
  await saysWhatItSettles(someone, true)
  await page.locator('.sums').scrollIntoViewIfNeeded()
  await someone.looksRight('59-iva-que-nao-cabe')
  await sawTheOthers(someone)
  await issues(someone, ISSUE)
  await someone.title(/^Nota de crédito de teste .* emitida$/)
  await someone.leaves()
})

test('going back from the review never leaves another note ready to go out', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const it = await invoice(someone, [{ description: 'Estante', quantity: '4' }])
  await returns(someone, it, 'Estante')
  const first = someone.draft
  await page.goBack()
  await someone.title('O cliente devolveu, ou desistiu')
  await page.getByLabel('Unidades: Estante').fill('3')
  await page.getByRole('button', { name: 'Devolução' }).click()
  await review(someone).click()
  await someone.title('Emitir esta nota de crédito de teste?')
  assert.equal(someone.draft, first)
  await page.getByText('tira-lhe 36,90\u00a0€').waitFor()
  assert.equal((await draftsOf(someone, it)).length, 1)
  await issues(someone, ISSUE)
  await someone.title(/^Nota de crédito de teste .* emitida$/)
  // That one is out, so whoever goes back to the form begins another.
  await page.goBack()
  await someone.title('O cliente devolveu, ou desistiu')
  await page.getByRole('button', { name: 'Mais uma unidade: Estante' }).click()
  await page.getByRole('button', { name: 'Devolução' }).click()
  await review(someone).click()
  await someone.title('Emitir esta nota de crédito de teste?')
  assert.notEqual(someone.draft, first)
  await page.getByRole('heading', { name: `${it.document_number} já tem notas` }).waitFor()
  assert.equal((await notesOf(someone, it)).notes.length, 1)
  await someone.leaves()
})

test('after saving with a lost answer, what changes in the form is what is saved', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const it = await invoice(someone, [{ description: 'Mesa', quantity: '4' }])
  await opens(someone, it)
  await says(someone, 'O cliente devolveu, ou desistiu')
  const count = page.getByLabel('Unidades: Mesa')
  await count.fill('1')
  await page.getByRole('button', { name: 'Devolução' }).click()
  const lost = await someone.loses('**/note')
  await review(someone).click()
  await page.getByText(/sem ligação|não respondeu/i).first().waitFor()
  assert.equal(lost.reached, 1)
  await count.fill('2')
  await review(someone).click()
  await someone.title('Emitir esta nota de crédito de teste?')
  await page.getByText('tira-lhe 24,60\u00a0€').waitFor()
  assert.equal((await draftsOf(someone, it)).length, 1)
  await someone.leaves()
})

test('whoever goes somewhere else while a note is saved stays there', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const it = await invoice(someone, [{ description: 'Porta', quantity: '2' }])
  await opens(someone, it)
  await says(someone, 'O cliente devolveu, ou desistiu')
  await page.getByRole('button', { name: 'Mais uma unidade: Porta' }).click()
  await page.getByRole('button', { name: 'Devolução' }).click()
  await page.route('**/note', async (route) => {
    await new Promise((resolve) => setTimeout(resolve, 1_500))
    await route.continue()
  })
  const isSaved = page.waitForResponse((answer) => answer.url().endsWith('/note'))
  await review(someone).click()
  await page.waitForTimeout(500)
  await page.goBack()
  await someone.title(`Corrigir ou anular ${it.document_number}`)
  await isSaved
  await page.waitForTimeout(1_000)
  await someone.title(`Corrigir ou anular ${it.document_number}`)
  await someone.leaves()
})

test('whoever changes the note while it is saved stays in it, and that is what goes to the review', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const it = await invoice(someone, [{ description: 'Janela', quantity: '4' }])
  await opens(someone, it)
  await says(someone, 'O cliente devolveu, ou desistiu')
  const count = page.getByLabel('Unidades: Janela')
  await count.fill('1')
  await page.getByRole('button', { name: 'Devolução' }).click()
  await page.route('**/note', async (route) => {
    await new Promise((resolve) => setTimeout(resolve, 1_500))
    await route.continue()
  })
  const isSaved = page.waitForResponse((answer) => answer.url().endsWith('/note'))
  await review(someone).click()
  await page.waitForTimeout(500)
  await count.fill('3')
  await isSaved
  await page.waitForTimeout(700)
  // The review would be of one, and what they see is three.
  await someone.title('O cliente devolveu, ou desistiu')
  assert.equal(await count.inputValue(), '3')
  await page.unroute('**/note')
  await review(someone).click()
  await someone.title('Emitir esta nota de crédito de teste?')
  await page.getByText('tira-lhe 36,90\u00a0€').waitFor()
  assert.equal((await draftsOf(someone, it)).length, 1)
  await someone.leaves()
})

test('whoever goes somewhere else while a note is deleted stays there', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const it = await invoice(someone, [{ description: 'Portão', quantity: '2' }])
  await returns(someone, it, 'Portão')
  await page.route(/\/drafts\/[^/?]+(\?|$)/, async (route) => {
    if (route.request().method() === 'DELETE') await new Promise((resolve) => setTimeout(resolve, 1_500))
    await route.continue()
  })
  const isDeleted = page.waitForResponse((answer) => answer.request().method() === 'DELETE')
  await page.getByRole('button', { name: 'Apagar e voltar a escolher' }).click()
  // Meanwhile it can't be issued either.
  assert.equal(await page.getByRole('button', { name: ISSUE, exact: true }).getAttribute('aria-disabled'), 'true')
  await page.getByRole('link', { name: 'Atelier Modelo, Lda.' }).click()
  await someone.title('Rascunhos')
  await isDeleted
  await page.waitForTimeout(700)
  await someone.title('Rascunhos')
  assert.equal((await draftsOf(someone, it)).length, 0)
  await someone.leaves()
})

test('only another tax makes a note, and the rate of the invoice shows as it is there', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const it = await invoice(someone, [
    { description: 'Isenta', vat_category: 'ISE', vat_percent: '0', exemption_code: 'M07' }, { description: 'Antiga', vat_percent: '22' },
  ])
  await opens(someone, it)
  await says(someone, 'A taxa de IVA está errada')
  const rate = (line: string) => page.getByRole('combobox', { name: new RegExp(`^IVA certo.*${line}`) })
  assert.match(await rate('Antiga').innerText(), /22%/)
  await page.getByText('O IVA está certo, e só o motivo é outro?').waitFor()
  assert.equal(await page.getByText('Porque não leva IVA?').count(), 0)
  await rate('Isenta').click()
  assert.equal(await page.getByRole('option').count(), 4)
  await page.keyboard.press('Escape')
  await rate('Antiga').click()
  await page.getByRole('option', { name: /23%/ }).click()
  await page.getByLabel('Não, é uma empresa ou tem atividade').or(page.getByRole('heading', { name: 'Em regra, não se emite nada' })).first().waitFor()
  await someone.leaves()
})

test('a note is of the kind that its series says, also when the page is older than the series', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const it = await invoice(someone, [{ description: 'Subida' }])
  const { items } = (await someone.ask<{ items: { id: string; kind: string }[] }>('GET', `${someone.company}/series`)).body
  const id = crypto.randomUUID()
  const saved = await someone.ask('PUT', `${someone.company}/drafts/${id}/note`, {
    series_id: items.find(({ kind }) => kind === 'ND')?.id, date: null, invoice_id: it.id, reason: 'Preço errado',
    correction: { lines: [{ line_number: 1, change: { more: { by: '1' } }, units: '1', description: null, tax_point_date: null }] },
  }, { 'If-None-Match': '*' })
  assert.equal(saved.status, 201, JSON.stringify(saved.body))
  let asked = 0
  await page.route('**/series', async (route) => {
    const answer = await route.fetch()
    asked += 1
    // Nobody had created it when the page opened.
    if (asked === 1) await route.fulfill({ response: answer, json: { ...(await answer.json()), items: items.filter(({ kind }) => kind !== 'ND') } })
    else await route.fulfill({ response: answer })
  })
  await someone.goes(`${home(someone)}/rascunhos/${id}`)
  await someone.title('Emitir esta nota de débito de teste?')
  await page.getByText(`${it.document_number} fica, e a nota acrescenta-lhe 1,23\u00a0€.`).waitFor()
  await page.unroute('**/series')

  // Without knowing if it can go out, it doesn't say that these screens can't do it.
  await page.route('**/check', (route) => route.abort())
  await page.reload()
  await page.getByRole('button', { name: 'Tentar outra vez' }).waitFor()
  assert.equal(await page.getByText('ainda não as mudam nem emitem').count(), 0)
  await page.unroute('**/check')
  await page.getByRole('button', { name: 'Tentar outra vez' }).click()
  await someone.title('Emitir esta nota de débito de teste?')
  await someone.leaves()
})

type Point = readonly [number, number]
const middle = async (what: Locator): Promise<Point> => {
  const box = (await what.boundingBox()) ?? assert.fail('nothing to press')
  return [box.x + box.width / 2, box.y + box.height / 2]
}
/** Moves the page of now, so that what is pressed is where something else will be. */
async function slides({ page }: Someone, what: Locator, [x, y]: Point): Promise<Point> {
  const [left, top] = await middle(what)
  await page.evaluate(([left, top]) => {
    const { style } = document.querySelector('main') as HTMLElement
    Object.assign(style, { position: 'relative', left: `${left}px`, top: `${top}px` })
  }, [x - left, y - top] as const)
  const [nowLeft, nowTop] = await middle(what)
  assert.ok(Math.hypot(nowLeft - x, nowTop - y) < 2)
  return [x, y]
}
const under = ({ page }: Someone, point: Point) =>
  page.evaluate(([x, y]) => document.elementFromPoint(x, y)?.closest('button, label')?.textContent, point)
/** More than a double tap, and all of them about what was there before. */
async function insists({ page }: Someone, point: Point): Promise<void> {
  for (let i = 0; i < 3; i += 1) {
    await page.waitForTimeout(400)
    await page.touchscreen.tap(...point)
  }
  await page.waitForTimeout(500)
}

/** Each press is still about the button that was there, however long someone goes on. */
for (const how of ['a finger', 'Enter'] as const) {
  test(`whoever goes on pressing "Rever a nota" once a second never issues a note: with ${how}`, async () => {
    const someone = await Someone.signedIn({ size: 'phone' })
    const { page } = someone
    // High enough for nothing to scroll.
    await page.setViewportSize({ width: 375, height: 3_000 })
    const it = await invoice(someone, [{ description: 'Candeeiro', quantity: '4' }])
    const issue = page.getByRole('button', { name: ISSUE, exact: true })
    await returns(someone, it, 'Candeeiro')
    const toIssue = await middle(issue)
    await page.goBack()
    await page.getByRole('button', { name: 'Mais uma unidade: Candeeiro' }).tap()
    await page.getByRole('button', { name: 'Devolução' }).tap()
    let press = () => page.keyboard.press('Enter')
    if (how === 'Enter') await review(someone).focus()
    else {
      const [x, y] = await slides(someone, review(someone), toIssue)
      press = () => page.touchscreen.tap(x, y)
    }
    await press()
    await issue.waitFor()
    if (how !== 'Enter') assert.equal(await under(someone, toIssue), ISSUE)
    for (let times = 0; times < 10; times += 1) {
      await page.waitForTimeout(1_000)
      await press()
    }
    await page.waitForTimeout(500)
    assert.equal((await notesOf(someone, it)).notes.length, 0)
    await issues(someone, ISSUE)
    await someone.title(/^Nota de crédito de teste .* emitida$/)
    assert.equal((await notesOf(someone, it)).notes.length, 1)
    await someone.leaves()
  })
}

test('two taps in the same place never issue a note, take an original, nor answer about it', async () => {
  const someone = await Someone.signedIn({ size: 'phone' })
  const { page } = someone
  // High enough for nothing to scroll.
  await page.setViewportSize({ width: 375, height: 3_000 })
  const it = await invoice(someone, [{ description: 'Candeeiro', quantity: '4' }])
  const issue = page.getByRole('button', { name: ISSUE, exact: true })
  const pdf = page.getByRole('button', { name: 'Descarregar PDF' })
  await returns(someone, it, 'Candeeiro')
  await issues(someone, ISSUE)
  await someone.title(/^Nota de crédito de teste .* emitida$/)
  const toPdf = await middle(pdf)

  // From the form to the review.
  await returns(someone, it, 'Candeeiro')
  const toIssue = await middle(issue)
  await page.goBack()
  await page.getByRole('button', { name: 'Mais uma unidade: Candeeiro' }).tap()
  await page.getByRole('button', { name: 'Devolução' }).tap()
  await page.touchscreen.tap(...(await slides(someone, review(someone), toIssue)))
  await issue.waitFor()
  assert.equal(await under(someone, toIssue), ISSUE)
  await insists(someone, toIssue)
  assert.equal((await notesOf(someone, it)).notes.length, 1)

  // From the review to the note.
  await page.waitForTimeout(1_600)
  await page.touchscreen.tap(...(await slides(someone, issue, toPdf)))
  await someone.title(/^Nota de crédito de teste .* emitida$/)
  assert.match((await under(someone, toPdf)) ?? '', /PDF/)
  await insists(someone, toPdf)
  assert.equal((await reads(someone, hereId(someone))).original_printed, false)

  // From what happened to where the original is, and from there to the document.
  const other = await invoice(someone, [{ description: 'Candeeiro' }])
  await takes(someone, other)
  await opens(someone, other)
  await says(someone, 'Está repetida, ou a venda não existiu')
  const never = page.getByText('Não, nunca lhe chegou')
  const toNever = await middle(never)
  await page.goBack()
  const row = page.getByRole('link', { name: 'Está repetida, ou a venda não existiu' })
  await row.waitFor()
  await page.touchscreen.tap(...(await slides(someone, row, toNever)))
  await never.waitFor()
  assert.equal(await under(someone, toNever), 'Não, nunca lhe chegou')
  await insists(someone, toNever)
  assert.equal(await page.getByLabel('Não, nunca lhe chegou').isChecked(), false)
  await page.waitForTimeout(1_600)
  await page.getByLabel('Não, nunca lhe chegou').check()
  await page.getByRole('button', { name: 'Fatura repetida' }).tap()
  const cancel = page.getByRole('button', { name: `Anular ${other.document_number}` })
  // A cancelled document has one more notice before the button.
  await cancel.tap()
  await page.getByText('Motivo: Fatura repetida').waitFor()
  const toCancelledPdf = await middle(pdf)
  const last = await invoice(someone, [{ description: 'Candeeiro' }])
  await opens(someone, last)
  await says(someone, 'Está repetida, ou a venda não existiu')
  await page.getByRole('button', { name: 'Fatura repetida' }).tap()
  await page.waitForTimeout(1_600)
  await page.touchscreen.tap(...(await slides(someone, page.getByRole('button', { name: `Anular ${last.document_number}` }), toCancelledPdf)))
  await page.getByText('Motivo: Fatura repetida').waitFor()
  assert.match((await under(someone, toCancelledPdf)) ?? '', /PDF/)
  await insists(someone, toCancelledPdf)
  const { cancellation, original_printed } = await reads(someone, last.id)
  assert.deepEqual([cancellation?.reason, original_printed], ['Fatura repetida', false])
  await someone.leaves()
})

test('the second half of a double click never issues a note', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const it = await invoice(someone, [{ description: 'Banco alto', quantity: '2' }])
  await opens(someone, it)
  await says(someone, 'O cliente devolveu, ou desistiu')
  await page.getByRole('button', { name: 'Mais uma unidade: Banco alto' }).click()
  await page.getByRole('button', { name: 'Devolução' }).click()
  await page.mouse.move(...(await middle(review(someone))))
  await page.mouse.down()
  await page.mouse.up()
  const issue = page.getByRole('button', { name: ISSUE, exact: true })
  await issue.waitFor()
  // Far from the first half, or being in the same place would be enough to ignore it.
  const [x, y] = await middle(issue)
  await page.mouse.move(...(await slides(someone, issue, [x, Math.max(100, y - 200)])))
  await page.mouse.down({ clickCount: 2 })
  await page.mouse.up({ clickCount: 2 })
  await page.waitForTimeout(1_200)
  assert.equal((await notesOf(someone, it)).notes.length, 0)
  await someone.leaves()
})

test('the draft of a note that was deleted after a lost answer is not asked for again', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const it = await invoice(someone, [{ description: 'Biombo', quantity: '2' }])
  await returns(someone, it, 'Biombo')
  const path = `${someone.company}/drafts/${someone.draft}`
  await page.route('**/issue', (route) => route.abort())
  await issues(someone, ISSUE)
  await page.getByRole('heading', { level: 1, name: 'Não sabemos se a nota foi emitida' }).waitFor({ timeout: 30_000 })
  await page.unroute('**/issue')
  const { revision } = (await someone.ask<Draft>('GET', path)).body
  assert.equal((await someone.ask('DELETE', path, undefined, { 'If-Match': `"${revision}"` })).status, 204)
  await issues(someone, 'Emitir')
  await someone.title('Este rascunho foi apagado')
  await someone.leaves()
})

test('a wrong reason for the exemption is cancelled and done again, and never if the original does not come back', async () => {
  const someone = await Someone.signedIn({ size: 'phone' })
  const { page } = someone
  const exempt = { description: 'Formação', unit_price: '80.00', vat_category: 'ISE', vat_percent: '0', exemption_code: 'M07', tax_point_date: '2026-12-02' }
  const it = await invoice(someone, [exempt])
  assert.equal((await someone.ask('POST', `${someone.company}/documents/${it.id}/pdf`)).status, 200)
  await opens(someone, it)
  await says(someone, 'A taxa de IVA está errada')
  await page.getByRole('link', { name: 'O motivo da isenção está errado' }).click()
  await someone.title('O motivo da isenção está errado')
  // It's with the customer, and doesn't come back. What comes next is for an accountant to say.
  await page.getByLabel('Sim, ainda o tem').check()
  await page.getByText('Se não der, fale com o contabilista antes de fazer outra coisa.').waitFor()
  assert.equal(await page.getByRole('button', { name: /^(Anular|Creditar)/ }).count(), 0)
  await someone.looksRight('51-motivo-da-isencao')
  await page.getByLabel('Já o devolveu ou apagou').check()
  await page.getByText('Anule e faça outra. Se já declarou o IVA, fale com o contabilista.').waitFor()
  await page.getByRole('button', { name: 'Motivo da isenção errado' }).click()
  await issues(someone, `Anular ${it.document_number}`)
  await page.getByText('Motivo: Motivo da isenção errado').waitFor()
  await page.getByRole('button', { name: 'Fazer a fatura certa' }).click()
  await someone.title('Fatura por emitir')
  await someone.saved()
  const [line] = (await someone.ask<Draft>('GET', `${someone.company}/drafts/${someone.draft}`)).body.lines
  assert.deepEqual([line?.description, Number(line?.unit_price), line?.exemption_code, line?.tax_point_date], ['Formação', 80, 'M07', '2026-12-02'])
  await someone.leaves()
})

test('an invoice that was all credited with nothing back says that the sale may have none', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const it = await invoice(someone, [{ description: 'Trocada', unit_price: '84.00' }])
  // No screen does it. A service, or someone with the requests of the program, can.
  const id = crypto.randomUUID()
  const saved = await someone.ask('PUT', `${someone.company}/drafts/${id}/note`, {
    series_id: await someone.series('NC'), date: null, invoice_id: it.id, reason: 'Troca', correction: { everything: { units_returned: false } },
  }, { 'If-None-Match': '*' })
  assert.equal(saved.status, 201, JSON.stringify(saved.body))
  await someone.goes(`${home(someone)}/rascunhos/${id}/rever`)
  await someone.title('Emitir esta nota de crédito de teste?')
  await page.getByText('Se é para a trocar por outra com o cliente certo, pare aqui.').waitFor()
  await issues(someone, ISSUE)
  await someone.title(/^Nota de crédito de teste .* emitida$/)
  await someone.goes(`${home(someone)}/documentos/${it.id}`)
  // The new one says which one it replaces.
  await page.getByRole('button', { name: 'Passar a fatura certa' }).waitFor()
  await someone.looksRight('52-falta-a-fatura-certa')
  await someone.leaves()
})

/** Every way out of a screen that is asking for something. Each one ends where the invoice can be opened again. */
const WAYS_OUT: Record<string, (someone: Someone) => Promise<unknown>> = {
  'the Back button of the browser': ({ page }) => page.goBack(),
  'a link': ({ page }) => page.getByRole('link', { name: 'Atelier Modelo, Lda.' }).click(),
  'another company': async ({ page }) => {
    await page.getByRole('button', { name: /A sua conta/ }).click()
    await page.getByRole('menuitem', { name: 'Escolher outra empresa' }).click()
    await page.getByRole('heading', { name: 'Há um pedido sem resposta em Atelier Modelo, Lda.' }).waitFor()
  },
  'signing out': async (someone) => {
    await someone.page.getByRole('button', { name: /A sua conta/ }).click()
    await someone.page.getByRole('menuitem', { name: 'Sair', exact: true }).click()
    await someone.signIn()
  },
}
/** Inside the page, because loading it again would forget everything. */
const goesInside = ({ page }: Someone, path: string) =>
  page.evaluate((to) => {
    history.pushState({}, '', to)
    dispatchEvent(new PopStateEvent('popstate'))
  }, path)
/** Requests that never get there, and how many were tried. */
async function neverArrives({ page }: Someone, path: string): Promise<{ tries: number }> {
  const seen = { tries: 0 }
  await page.route(path, (route) => {
    seen.tries += 1
    return route.abort()
  })
  return seen
}

for (const [way, leaves] of Object.entries(WAYS_OUT)) {
  test(`whoever leaves by ${way} cancels nothing behind their back`, async () => {
    const someone = await Someone.signedIn()
    const { page } = someone
    const it = await invoice(someone, [{ description: 'Deixada' }])
    const there = home(someone)
    await opens(someone, it)
    await says(someone, 'Está repetida, ou a venda não existiu')
    await page.getByRole('button', { name: 'Fatura repetida' }).click()
    const lost = await neverArrives(someone, '**/cancel')
    await issues(someone, `Anular ${it.document_number}`)
    await page.getByText('Estamos a perguntar outra vez').waitFor()
    // The one of the page waits. The ones of the browser can't, so leaving is what stops it.
    assert.equal(await page.getByRole('button', { name: 'Voltar' }).getAttribute('aria-disabled'), 'true')
    await leaves(someone)
    const { tries } = lost
    // The next ones would come after three and eight seconds.
    await page.waitForTimeout(12_000)
    assert.equal(lost.tries, tries)
    await page.unroute('**/cancel')
    if (way !== 'signing out') {
      // Nobody chooses another way before knowing how this one ended, not even by the address.
      for (const path of ['/corrigir', '/corrigir?porque=devolucao']) {
        await goesInside(someone, `${there}/documentos/${it.id}${path}`)
        await someone.title('Não sabemos se ficou anulado')
        assert.equal(await page.getByRole('link', { name: 'O preço mudou, ou há um desconto' }).count(), 0)
      }
      if (way === 'a link') await someone.looksRight('54-nao-sabemos-se-anulou')
      assert.equal(await page.getByRole('button', { name: 'Escolher outra coisa' }).count(), 0)
      await page.waitForTimeout(1_600)
      await page.getByRole('button', { name: 'Ver agora' }).click()
      await page.getByText('ainda não estava anulado').waitFor()
      await page.getByRole('button', { name: 'Escolher outra coisa' }).click()
      await someone.title(`Corrigir ou anular ${it.document_number}`)
    }
    assert.equal((await reads(someone, it.id)).cancellation, null)
    await opens(someone, it)
    await says(someone, 'O cliente devolveu, ou desistiu')
    await someone.title(/^O cliente devolveu/)
    await someone.leaves()
  })
}

test('a request that was already on its way is seen by whoever comes back', async () => {
  const someone = await Someone.signedIn({ size: 'phone' })
  const { page } = someone
  const it = await invoice(someone, [{ description: 'A caminho' }])
  await opens(someone, it)
  await says(someone, 'Está repetida, ou a venda não existiu')
  await page.getByRole('button', { name: 'Fatura repetida' }).click()
  let arrives = () => {}
  const held = new Promise<void>((resolve) => { arrives = resolve })
  await page.route('**/cancel', async (route) => {
    await held
    await route.continue()
  })
  await issues(someone, `Anular ${it.document_number}`)
  await page.waitForTimeout(300)
  await page.goBack()
  await someone.title('Ainda estamos a anular')
  assert.equal(await page.getByRole('button', { name: 'Escolher outra coisa' }).count(), 0)
  await goesInside(someone, `${home(someone)}/documentos/${it.id}`)
  await page.getByRole('heading', { name: 'Ainda estamos a anular' }).waitFor()
  arrives()
  await page.getByRole('heading', { name: 'Ficou anulado' }).waitFor()
  await page.getByRole('button', { name: 'Ver o que aconteceu' }).click()
  await someone.title('Ficou anulado')
  await someone.looksRight('55-afinal-anulou')
  await page.waitForTimeout(1_600)
  await page.getByRole('button', { name: 'Ver o documento anulado' }).click()
  await page.getByText('Motivo: Fatura repetida').waitFor()
  await someone.leaves()
})

test('whoever comes and goes while a note is on its way asks only once', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const it = await invoice(someone, [{ description: 'Pedida uma vez', quantity: '2' }])
  await returns(someone, it, 'Pedida uma vez')
  const note = new URL(page.url()).pathname
  const held: Route[] = []
  await page.route('**/issue', (route) => void held.push(route))
  await issues(someone, ISSUE)
  await page.waitForTimeout(300)
  const there = home(someone)
  // By its draft, by the invoice and by the list, whoever comes back finds the same request, and no button for another one.
  for (const path of [note, `${there}/documentos/${it.id}/corrigir`, note]) {
    await page.getByRole('link', { name: 'Atelier Modelo, Lda.' }).click()
    await someone.title('Rascunhos')
    await goesInside(someone, path)
    await page.waitForTimeout(1_800)
    const again = page.getByRole('button', { name: ISSUE, exact: true })
    if ((await again.count()) > 0) await again.click()
    await page.waitForTimeout(300)
    assert.equal(held.length, 1, path)
    await someone.title('Ainda estamos a emitir a nota')
  }
  // It gets lost, and its own page is where it can be asked for again.
  await held[0]!.abort()
  await someone.title('Não sabemos se a nota foi emitida')
  await page.unroute('**/issue')
  await issues(someone, 'Emitir')
  await someone.title(/^Nota de crédito de teste NC /)
  assert.equal((await notesOf(someone, it)).notes.length, 1)
  await someone.leaves()
})

test('asking again without an answer says when they asked, and not when it gave up', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const it = await invoice(someone, [{ description: 'Sem resposta duas vezes' }])
  await opens(someone, it)
  await says(someone, 'Está repetida, ou a venda não existiu')
  await page.getByRole('button', { name: 'Fatura repetida' }).click()
  await page.clock.install()
  await page.route('**/cancel', (route) => route.abort())
  await page.route(`**/documents/${it.id}`, (route) => route.abort())
  const nobodyAnswers = async () => {
    for (const pause of [1_000, 3_000, 8_000]) {
      await page.waitForTimeout(100)
      await page.clock.runFor(pause + 100)
    }
  }
  await issues(someone, `Anular ${it.document_number}`)
  await nobodyAnswers()
  await someone.title('Não sabemos se ficou anulado')
  await page.clock.runFor(2_000)
  await page.clock.setSystemTime(new Date('2026-12-30T10:15:55Z'))
  await page.getByRole('button', { name: `Anular ${it.document_number}`, exact: true }).click()
  await nobodyAnswers()
  await page.getByText('Às 10:15 voltámos a perguntar').waitFor()
  await someone.leaves()
})

test('whoever leaves before choosing something else stays where they went, and finds the same when they come back', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const it = await invoice(someone, [{ description: 'Por escolher' }])
  await opens(someone, it)
  await says(someone, 'Está repetida, ou a venda não existiu')
  await page.getByRole('button', { name: 'Fatura repetida' }).click()
  await neverArrives(someone, '**/cancel')
  await issues(someone, `Anular ${it.document_number}`)
  await page.getByText('Estamos a perguntar outra vez').waitFor()
  await page.getByRole('link', { name: 'Atelier Modelo, Lda.' }).click()
  await someone.title('Rascunhos')
  const there = `${home(someone)}/documentos/${it.id}/corrigir`
  await goesInside(someone, there)
  await someone.title('Não sabemos se ficou anulado')
  await page.waitForTimeout(1_600)
  // It's of when they asked, also if the answer is slow.
  await page.clock.setFixedTime(new Date('2026-12-30T10:15:50Z'))
  await page.route(`**/documents/${it.id}`, async (route) => {
    await page.clock.setFixedTime(new Date('2026-12-30T10:16:10Z'))
    await route.continue()
  })
  await page.getByRole('button', { name: 'Ver agora' }).click()
  await page.getByText('Às 10:15 ainda não estava anulado').waitFor()
  await page.unroute(`**/documents/${it.id}`)
  await page.route('**/correctable', async (route) => {
    await new Promise((resolve) => setTimeout(resolve, 1_500))
    await route.continue()
  })
  const isRead = page.waitForResponse((answer) => answer.url().endsWith('/correctable'))
  await page.getByRole('button', { name: 'Escolher outra coisa' }).click()
  await page.waitForTimeout(300)
  await page.getByRole('link', { name: 'Atelier Modelo, Lda.' }).click()
  await someone.title('Rascunhos')
  await isRead
  await page.waitForTimeout(700)
  await someone.title('Rascunhos')
  await page.unroute('**/correctable')
  await goesInside(someone, there)
  await someone.title('Não sabemos se ficou anulado')
  await someone.leaves()
})

test('what was never sent is not said to be on its way', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const it = await invoice(someone, [{ description: 'Por enviar' }])
  await opens(someone, it)
  await says(someone, 'Está repetida, ou a venda não existiu')
  await page.getByRole('button', { name: 'Fatura repetida' }).click()
  // Before asking, the page looks at who is here, and nobody answers.
  let answers = () => {}
  const held = new Promise<void>((resolve) => { answers = resolve })
  await page.route('**/session', async (route) => {
    await held
    await route.continue()
  })
  let heard = 0
  page.on('request', (sent) => { if (sent.url().endsWith('/cancel')) heard += 1 })
  await issues(someone, `Anular ${it.document_number}`)
  await page.waitForTimeout(300)
  await page.goBack()
  await someone.title(`Corrigir ou anular ${it.document_number}`)
  answers()
  await page.waitForTimeout(2_000)
  assert.equal(heard, 0)
  assert.equal((await reads(someone, it.id)).cancellation, null)
  // Nothing was asked, so nothing is left to say either.
  await goesInside(someone, `${home(someone)}/documentos/${it.id}`)
  await someone.title(/^Documento de teste FT /)
  assert.equal(await page.getByRole('heading', { name: 'Não sabemos se ficou anulado' }).count(), 0)
  await someone.leaves()
})

test('a note that someone left never goes out later, and another answer takes its place', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const it = await invoice(someone, [{ description: 'Largada', quantity: '3' }])
  await returns(someone, it, 'Largada')
  const lost = await neverArrives(someone, '**/issue')
  await issues(someone, ISSUE)
  await page.getByText('Estamos a perguntar outra vez').waitFor()
  assert.equal(await page.getByRole('button', { name: 'Ir para os rascunhos' }).getAttribute('aria-disabled'), 'true')
  await page.getByRole('link', { name: 'Atelier Modelo, Lda.' }).click()
  const { tries } = lost
  await page.waitForTimeout(12_000)
  assert.equal(lost.tries, tries)
  await page.unroute('**/issue')
  await goesInside(someone, `${home(someone)}/documentos/${it.id}/corrigir`)
  await someone.title('Não sabemos se a nota foi emitida')
  await page.waitForTimeout(1_600)
  await page.getByRole('button', { name: 'Ver agora' }).click()
  await page.getByText('já não pode sair').waitFor()
  await page.getByRole('button', { name: 'Escolher outra coisa' }).click()
  await someone.title(`Corrigir ou anular ${it.document_number}`)
  // Not even its draft is left.
  assert.equal((await draftsOf(someone, it)).length, 0)
  assert.equal((await notesOf(someone, it)).notes.length, 0)
  await someone.leaves()
})

test('what someone wrote is still there after the review, and another answer leaves no note behind', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const it = await invoice(someone, [{ description: 'Pensada', quantity: '5' }])
  await returns(someone, it, 'Pensada')
  await page.goBack()
  await someone.title(/^O cliente devolveu/)
  assert.equal(await page.getByLabel('Unidades: Pensada').inputValue(), '1')
  assert.notEqual(await page.getByRole('textbox', { name: 'Motivo' }).inputValue(), '')
  assert.equal((await draftsOf(someone, it)).length, 1)
  await page.getByRole('button', { name: 'Voltar' }).click()
  await page.getByText('Se escolher agora outra resposta, o rascunho dela apaga-se.').waitFor()
  await says(someone, 'O preço mudou, ou há um desconto')
  await page.getByLabel('Preço certo: Pensada').waitFor()
  await page.waitForTimeout(500)
  assert.equal((await draftsOf(someone, it)).length, 0)
  // The reason of a discount isn't the one of a price that was wrong from the start.
  await page.getByLabel('Não. Mudou depois, por um desconto ou por acordo').check()
  await page.getByRole('button', { name: 'Desconto', exact: true }).click()
  await page.getByLabel('Sim, saiu errado').check()
  assert.equal(await page.getByRole('textbox', { name: 'Motivo' }).inputValue(), '')
  await page.getByRole('textbox', { name: 'Motivo' }).fill('Tabela antiga')
  await page.getByLabel('Não. Mudou depois, por um desconto ou por acordo').check()
  assert.equal(await page.getByRole('textbox', { name: 'Motivo' }).inputValue(), 'Tabela antiga')
  await someone.leaves()
})

test('the invoice that is done again was delivered when the first one says', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const it = await invoice(someone, [{ description: 'Entregue hoje' }])
  await opens(someone, it)
  await says(someone, 'Os dados estão errados')
  await page.getByRole('button', { name: 'Data errada' }).click()
  await issues(someone, `Anular ${it.document_number}`)
  await page.getByRole('button', { name: 'Fazer a fatura certa' }).click()
  await someone.title('Fatura por emitir')
  // Also when it was delivered today: the new one can have another day.
  await page.getByText(/^Entregue a /).waitFor()
  await someone.saved()
  const [line] = (await someone.ask<Draft>('GET', `${someone.company}/drafts/${someone.draft}`)).body.lines
  assert.equal(line?.tax_point_date, it.date)
  await someone.leaves()
})

test('the clock that is behind is asked about, and not in silence', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const it = await invoice(someone, [{ description: 'Relógio' }])
  await opens(someone, it)
  await says(someone, 'As quantidades estão erradas')
  // Going on takes the cursor to the new question.
  await page.getByLabel('A mais', { exact: false }).first().check()
  await page.getByRole('button', { name: 'Continuar' }).click()
  assert.equal(await page.evaluate(() => document.activeElement?.tagName), 'H1')
  await opens(someone, it)
  await says(someone, 'Está repetida, ou a venda não existiu')
  await page.getByRole('button', { name: 'Fatura repetida' }).click()
  await page.route('**/cancel', (route) => {
    const { confirmed } = route.request().postDataJSON() as { confirmed: string[] }
    if (confirmed.length > 0) return route.continue()
    const errors = [{ code: 'clock_behind', pointer: '', line: null, field: null, value: null, detail: 'O relógio está atrasado.' }]
    return route.fulfill({
      status: 422, contentType: 'application/problem+json',
      body: JSON.stringify({ status: 422, code: 'needs_confirmation', detail: '', errors, to_confirm: ['clock_behind'], retry_after: null, support_id: null }),
    })
  })
  await issues(someone, `Anular ${it.document_number}`)
  const box = page.getByLabel(/o dia e a hora do servidor estão certos/)
  await box.waitFor()
  assert.equal(await page.getByText('Marque primeiro o que tem de confirmar.').count(), 0)
  await page.getByRole('button', { name: `Anular ${it.document_number}` }).click()
  await page.getByText('Marque primeiro o que tem de confirmar.').waitFor()
  assert.equal(await box.evaluate((node) => node === document.activeElement), true)
  await box.check()
  await page.getByRole('button', { name: `Anular ${it.document_number}` }).click()
  await page.getByText('Motivo: Fatura repetida').waitFor()
  await someone.leaves()
})

test('a company that does not open says whom to tell, and that nothing was issued nor cancelled', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const it = await invoice(someone, [{ description: 'Parada', quantity: '2' }])
  const stops = () => page.route('**/session', (route) => route.fulfill({
    status: 503, contentType: 'application/problem+json',
    body: JSON.stringify({ status: 503, code: 'company_unavailable', detail: 'Não abre.', errors: [], to_confirm: [], retry_after: null, support_id: null }),
  }))
  await returns(someone, it, 'Parada')
  await stops()
  await issues(someone, ISSUE)
  // At once: it doesn't try for twelve seconds what trying again doesn't solve.
  await page.getByText('Esta empresa não abre, e nada foi emitido.').waitFor({ timeout: 3_000 })
  await page.unroute('**/session')
  assert.equal((await notesOf(someone, it)).notes.length, 0)
  await opens(someone, it)
  await says(someone, 'Está repetida, ou a venda não existiu')
  await page.getByRole('button', { name: 'Fatura repetida' }).click()
  await stops()
  await issues(someone, `Anular ${it.document_number}`)
  await page.getByText('Esta empresa não abre, e nada foi anulado.').waitFor({ timeout: 3_000 })
  assert.equal(await page.getByText('Confirme a ligação à internet').count(), 0)
  await page.unroute('**/session')
  assert.equal((await reads(someone, it.id)).cancellation, null)
  await issues(someone, `Anular ${it.document_number}`)
  await page.getByText('Motivo: Fatura repetida').waitFor()
  await someone.leaves()
})

test('receipts that were cancelled keep nothing from being cancelled', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const it = await invoice(someone, [{ description: 'Recebida' }])
  const receipt = await someone.pays([it])
  await opens(someone, it)
  await says(someone, 'Está repetida, ou a venda não existiu')
  await page.getByRole('heading', { name: `${it.document_number} ainda não se pode anular` }).waitFor()
  const cancelled = await someone.ask('POST', `${someone.company}/receipts/${receipt.id}/cancel`, { reason: 'Engano', original_printed: false, original_recovered: false, confirmed: [] })
  assert.equal(cancelled.status, 200, JSON.stringify(cancelled.body))
  await opens(someone, it)
  await says(someone, 'Está repetida, ou a venda não existiu')
  await page.getByRole('button', { name: 'Fatura repetida' }).click()
  await issues(someone, `Anular ${it.document_number}`)
  await page.getByText('Motivo: Fatura repetida').waitFor()
  await someone.leaves()
})

test('a note that someone else issued first says whose it is', async () => {
  const rita = await Someone.signedIn()
  const hugo = await colleague(rita, 'hugo')
  const it = await invoice(rita, [{ description: 'Quadro', quantity: '2' }])
  await returns(rita, it, 'Quadro')
  await hugo.goes(`${home(hugo)}/rascunhos/${rita.draft}`)
  await hugo.title('Emitir esta nota de crédito de teste?')
  await issues(hugo, ISSUE)
  await hugo.title(/^Nota de crédito de teste .* emitida$/)
  await issues(rita, ISSUE)
  await rita.title(/^Nota de crédito de teste .* emitida$/)
  await rita.page.getByRole('heading', { name: 'Quem emitiu foi hugo' }).waitFor()
  assert.equal((await notesOf(rita, it)).notes.length, 1)
  await hugo.leaves()
  await rita.leaves()
})

test('the right price is for the units that the customer still has', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const it = await invoice(someone, [{ description: 'Azulejo', quantity: '10', unit_price: '50.00', discount_percent: '10' }])
  await returns(someone, it, 'Azulejo')
  await issues(someone, ISSUE)
  await someone.title(/^Nota de crédito de teste .* emitida$/)
  // With the discount each one costs 45, and there are nine.
  await newPrice(someone, it, 'Azulejo', '40', 'Preço certo, já com o desconto')
  await page.getByText('Cada unidade baixa 5,00\u00a0€, em 9 h.').waitFor()
  await review(someone).click()
  await page.getByText('a nota tira-lhe 55,35\u00a0€').waitFor()
  await issues(someone, ISSUE)
  await someone.title(/^Nota de crédito de teste .* emitida$/)
  assert.deepEqual((await reads(someone, hereId(someone))).lines.map((line) => [Number(line.quantity), Number(line.unit_price)]), [[9, 5]])
  assert.equal(Number((await notesOf(someone, it)).lines[0]?.unit_price_now), 40)
  await someone.leaves()
})

test('the review of a note says with how much the invoice stays, as whoever opens it reads it after', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const by = (kind: 'less' | 'more', value: string) => ({ lines: [{ line_number: 1, change: { [kind]: { by: value } }, units: '4', description: null, tax_point_date: null }] })
  const [ifPaid, ifAll, ifTheRest] = ['Se o cliente já pagou, devolva-lhe a diferença.', 'Se o cliente já pagou, devolva-lhe o dinheiro.', 'Se já pagou o resto, devolva-lhe também a diferença.']
  /**
   * 49,20 € in all. The note takes 12,30 €, or adds 4,92 €, and to 6% it's 42,40 €. Without a receipt of it all, the program doesn't
   * know whether it was paid.
   */
  const cases = [
    { paid: null, note: 'NC', correction: by('less', '2.50'), says: `A fatura fica em 36,90 €. Falta receber 36,90 €. ${ifPaid}` },
    { paid: '40.00', note: 'NC', correction: by('less', '2.50'), says: `A fatura fica em 36,90 €. Há 3,10 € a devolver, se ainda não os devolveu. ${ifTheRest}` },
    { paid: '36.90', note: 'NC', correction: by('less', '2.50'), says: `A fatura fica em 36,90 €. ${ifPaid}` },
    { paid: '49.20', note: 'NC', correction: { everything: { units_returned: true } }, says: `A fatura fica em 0,00 €. Há 49,20 € a devolver, se ainda não os devolveu.` },
    { paid: null, note: 'NC', correction: { everything: { units_returned: true } }, says: `A fatura fica em 0,00 €. ${ifAll}` },
    { paid: null, note: 'NC', correction: { everything: { units_returned: false } }, says: `Se não é, a fatura fica em 0,00 €. ${ifAll}` },
    { paid: '49.20', note: 'NC', correction: onlyVat(newVat(1, 'RED', '6')), says: `A fatura fica em 42,40 €. Há 6,80 € a devolver, se ainda não os devolveu.` },
    { paid: null, note: 'NC', correction: onlyVat(newVat(1, 'RED', '6')), says: `A fatura fica em 42,40 €. Falta receber 42,40 €. ${ifPaid}` },
    { paid: null, note: 'ND', at: '6', correction: { vat: { lines: [newVat(1, 'NOR', '23')], price_without_vat: true } }, says: 'A fatura fica em 49,20 €. Falta receber 42,40 €. Nas notas de débito faltam 6,80 €, que se recebem à parte.' },
    { paid: '49.20', note: 'ND', correction: by('more', '1'), says: 'A fatura fica em 54,12 €. Nas notas de débito faltam 4,92 €, que se recebem à parte.' },
  ] as const
  for (const { paid, note, correction, says: sentence, ...more } of cases) {
    const it = await invoice(someone, [{ description: 'Cadeiras', quantity: '4', ...('at' in more && { vat_category: 'RED', vat_percent: more.at }) }])
    if (paid) await someone.pays([it], paid)
    const id = crypto.randomUUID()
    const saved = await someone.ask('PUT', `${someone.company}/drafts/${id}/note`, { series_id: await someone.series(note), date: null, invoice_id: it.id, reason: 'Preço', correction }, { 'If-None-Match': '*' })
    assert.equal(saved.status, 201, JSON.stringify(saved.body))
    await someone.goes(`${home(someone)}/rascunhos/${id}/rever`)
    await someone.title(note === 'NC' ? 'Emitir esta nota de crédito de teste?' : 'Emitir esta nota de débito de teste?')
    await page.getByText(sentence.replaceAll(' €', '\u00a0€'), { exact: true }).waitFor()
    if (paid === '40.00') await someone.looksRight('60-com-quanto-fica')
    if (paid === null && 'everything' in correction) await someone.looksRight(`61-sem-recibo-${correction.everything.units_returned ? 'voltou' : 'sem-voltar'}`)
    // The server gives the same to whoever opens the invoice after it.
    const { body: check } = await someone.ask<DraftCheck>('POST', `${someone.company}/drafts/${id}/check`)
    await issues(someone, note === 'NC' ? 'Emitir nota de crédito de teste' : 'Emitir nota de débito de teste')
    await someone.title(/emitida$/)
    const now = await reads(someone, it.id)
    assert.deepEqual([now.outstanding, now.to_return], [check.invoice_after?.outstanding, check.invoice_after?.to_return])
  }
  await someone.leaves()
})

test('the tax that the customer withheld never came in, so nobody gives it back without asking', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const says = page.getByText('Nesta fatura, o cliente reteve 9,20\u00a0€ de imposto, que não lhe chegaram. Antes de devolver, fale com o contabilista.')
  const id = crypto.randomUUID()
  const who = await someone.ask('PUT', `${someone.company}/customers/${id}`, {
    code: null, nif: null, name: 'Retém E Devolve, Lda.', address: null, city: null, postal_code: null, country: 'PT', is_taxable_person: true,
  }, { 'If-None-Match': '*' })
  assert.equal(who.status, 201, JSON.stringify(who.body))
  const it = await invoice(someone, [{ description: 'Cadeiras', quantity: '4' }], { record: id })
  await someone.pays([it], '40.00', [{ document_id: it.id, kind: 'IRC', description: 'Artigo 94.º, n.º 1, alínea c), do Código do IRC', amount: '9.20' }])
  await reviews(someone, await noted(someone, it, { everything: { units_returned: true } }))
  await page.getByText('Há 49,20\u00a0€ a devolver').waitFor()
  await says.waitFor()
  await someone.looksRight('63-imposto-retido')
  await issues(someone, ISSUE)
  await someone.title(/emitida$/)
  await someone.goes(`${home(someone)}/documentos/${it.id}`)
  await says.waitFor()
  await someone.leaves()
})

test('a note with something to correct does not say with how much the invoice stays', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const it = await invoice(someone, [{ description: 'Cadeiras', quantity: '4' }])
  const id = crypto.randomUUID()
  const correction = { lines: [{ line_number: 1, change: { returned: { unit_value: null } }, units: '9', description: null, tax_point_date: null }] }
  const saved = await someone.ask('PUT', `${someone.company}/drafts/${id}/note`, { series_id: await someone.series('NC'), date: null, invoice_id: it.id, reason: 'Devolução', correction }, { 'If-None-Match': '*' })
  assert.equal(saved.status, 201, JSON.stringify(saved.body))
  await someone.goes(`${home(someone)}/rascunhos/${id}/rever`)
  await page.getByText('Corrija a nota para ver com quanto fica a fatura.').waitFor()
  assert.equal(await page.getByText(/^A fatura fica em/).count(), 0)
  assert.equal(await page.getByRole('button', { name: 'Emitir nota de crédito de teste' }).count(), 0)
  await someone.leaves()
})

test('a note of an invoice that was cancelled in the meantime does not send anyone to correct it', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const it = await invoice(someone, [{ description: 'Cadeiras', quantity: '4' }])
  const id = await noted(someone, it, { everything: { units_returned: true } })
  const cancelled = await someone.ask('POST', `${someone.company}/documents/${it.id}/cancel`, { reason: 'Fatura repetida', original_printed: false, original_recovered: false, confirmed: [] })
  assert.equal(cancelled.status, 200, JSON.stringify(cancelled.body))
  await someone.goes(`${home(someone)}/rascunhos/${id}/rever`)
  // Why it can't go out is said, and it's the only thing to say: nothing in the note solves it.
  await page.getByText(/foi anulad[ao]/).first().waitFor()
  assert.equal(await page.getByText('Corrija a nota').count(), 0)
  assert.equal(await page.getByRole('button', { name: ISSUE }).count(), 0)
  await someone.looksRight('62-fatura-anulada')
  await someone.leaves()
})

test('if the company stops while nobody knows if a note went out, it says to look before making another one', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const it = await invoice(someone, [{ description: 'Cadeiras', quantity: '4' }])
  const id = crypto.randomUUID()
  const saved = await someone.ask('PUT', `${someone.company}/drafts/${id}/note`, { series_id: await someone.series('NC'), date: null, invoice_id: it.id, reason: 'Devolução', correction: { everything: { units_returned: true } } }, { 'If-None-Match': '*' })
  assert.equal(saved.status, 201, JSON.stringify(saved.body))
  await someone.goes(`${home(someone)}/rascunhos/${id}/rever`)
  await someone.title('Emitir esta nota de crédito de teste?')
  await stopsAfter(someone, '**/issue')
  await issues(someone, ISSUE)
  await page.getByRole('heading', { level: 1, name: /^Não sabemos se/ }).waitFor({ timeout: 40_000 })
  await page.getByRole('heading', { name: 'Não sabemos se a nota saiu. Não faça outra antes de o confirmar.' }).waitFor()
  assert.equal(await page.getByRole('button', { name: 'Emitir', exact: true }).count(), 0)
  await page.getByText('Se não estiver, veja outra vez daqui a uns minutos').waitFor()
  // Nobody makes a note of this invoice anywhere else.
  assert.equal(await page.getByText('Portal das Finanças').count(), 0)
  await page.getByRole('link', { name: `Ver ${it.document_number}` }).click()
  // It did go out.
  await page.getByText(/^NC FORM2026\//).first().waitFor()
  await someone.leaves()
})

test('whoever was issuing a note when the company stopped goes on there once it is open again', async () => {
  const someone = await Someone.signedIn()
  const it = await invoice(someone, [{ description: 'Cadeiras', quantity: '4' }])
  await reviews(someone, await noted(someone, it, { everything: { units_returned: true } }))
  await goesOnOnceOpen(someone, '**/issue', ISSUE)
  await someone.title(/^Nota de crédito de teste .* emitida$/)
  await someone.leaves()
})
