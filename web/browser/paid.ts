// SPDX-License-Identifier: AGPL-3.0-or-later
// A sale that is paid at once. Only a company with a series of invoice-receipts is asked about it.
import assert from 'node:assert/strict'
import { randomUUID } from 'node:crypto'
import { after, test } from 'node:test'
import type { Document, Draft, Receipt } from '../src/contract/types.ts'
import { close, NOT_PAID, first, home, lineOf, login, others, password, Someone } from './place.ts'

after(close)

const bakery = others.at(-1) ?? assert.fail('only one company')
const ASK = 'Como recebeu?'
const NOW = 'Emitir documento de teste'

/** At the counter, with a product and a customer of this journey. */
async function atTheCounter(as: { size?: 'phone' | 'desk'; look?: 'light' | 'dark' } = {}): Promise<Someone> {
  const someone = await (await Someone.arrives({ ...as, path: home(bakery) })).signIn(login, password, bakery)
  await someone.title('Rascunhos')
  return someone
}
async function customer(someone: Someone, name: string, isCompany: boolean | null = true): Promise<{ record: string }> {
  const id = randomUUID()
  const saved = await someone.ask('PUT', `${someone.company}/customers/${id}`, {
    code: null, nif: null, name, address: null, city: null, postal_code: null, country: 'PT', is_taxable_person: isCompany,
  }, { 'If-None-Match': '*' })
  assert.ok(saved.status < 300, JSON.stringify(saved.body))
  return { record: id }
}
/** An open draft with one line. */
async function sale(someone: Someone, unit_price: string, who: unknown = 'final_consumer'): Promise<string> {
  const product_id = randomUUID()
  const product = { code: null, kind: 'S', description: `Encomenda ${product_id.slice(0, 8)}`, unit: 'un', usual: null }
  const saved = await someone.ask('PUT', `${someone.company}/products/${product_id}`, product, { 'If-None-Match': '*' })
  assert.ok(saved.status < 300, JSON.stringify(saved.body))
  const id = await someone.makes({
    customer: who,
    lines: [{
      product_id, description: 'Encomenda', quantity: '1', unit_price, discount_percent: '0', tax_region: 'PT', vat_category: 'NOR', vat_percent: '23',
      exemption_code: null, tax_point_date: null,
    }],
  })
  await someone.goes(`${home(bakery)}/rascunhos/${id}`)
  await someone.page.getByRole('group', { name: ASK }).waitFor()
  return id
}
const question = ({ page }: Someone) => page.getByRole('region', { name: ASK })
/** Where it's all in sight, and not behind the bar. */
const looksRight = async (someone: Someone, name: string) => {
  await question(someone).evaluate((it) => it.scrollIntoView({ block: 'center' }))
  await someone.looksRight(name)
}
const review = ({ page }: Someone) => page.getByRole('button', { name: 'Rever' }).first().click()
const draftOf = async (someone: Someone, id: string) => (await someone.ask<Draft>('GET', `${someone.company}/drafts/${id}`)).body
const documentOf = async (someone: Someone, id: string) => (await someone.ask<Document>('GET', `${someone.company}/documents/${id}`)).body

test('nobody answers how it was paid for them, and without an answer there is nothing to review', async () => {
  const someone = await atTheCounter({ size: 'phone' })
  const { page } = someone
  const id = await sale(someone, '100.00')
  assert.equal(await question(someone).getByRole('radio', { checked: true }).count(), 0)
  const answers = await question(someone).getByRole('radio').evaluateAll((all) => all.map((it) => it.closest('label')?.textContent))
  assert.deepEqual(answers, ['Dinheiro', 'MB WAY', 'Cartão de débito', 'Cartão de crédito', 'Transferência', 'Outra', 'Só uma parte', 'Ainda não recebi'])
  await looksRight(someone, '100-como-recebeu')
  await review(someone)
  await page.getByText('Diga como recebeu, ou que ainda não recebeu.').first().waitFor()
  await someone.title(/^Fatura/)
  await looksRight(someone, '101-sem-resposta')
  assert.equal((await draftOf(someone, id)).payments.length, 0)
  await someone.leaves()
})

test('it was all paid at the counter, and one document says so', async () => {
  const someone = await atTheCounter({ size: 'phone' })
  const { page } = someone
  const id = await sale(someone, '100.01')
  await page.getByLabel('MB WAY', { exact: true }).check()
  await page.getByText('Recebeu 123,01\u00a0€, hoje.').waitFor()
  await looksRight(someone, '102-recebeu')
  await review(someone)
  await someone.title('Emitir esta fatura-recibo de teste?')
  // The words of the paper, so that nobody asks which one is right.
  await page.getByText('Recebido por outro meio').waitFor()
  await page.getByText('É assim que o papel diz MB WAY.').waitFor()
  await page.getByText(/^Pago: .* Nada a pagar\.$/).waitFor()
  await someone.looksRight('103-rever-fatura-recibo')
  await page.getByRole('button', { name: NOW, exact: true }).click()
  await someone.title(/^Documento de teste FR .* emitido$/)
  await page.getByText('Recebido por outro meio').waitFor()
  assert.equal(await page.getByText('É assim que o papel diz MB WAY.').count(), 0)
  assert.equal(await page.getByRole('button', { name: 'Registar pagamento' }).count(), 0)
  await someone.looksRight('104-fatura-recibo')
  const issued = await documentOf(someone, id)
  assert.equal(issued.kind, 'FR')
  assert.deepEqual(issued.payments.map((it) => [it.mechanism, Number(it.amount)]), [['OU', 123.01]])
  await someone.leaves()
})

test('what was not paid yet is an invoice, and changing the answer takes the payment out, with a way back', async () => {
  const someone = await atTheCounter()
  const { page } = someone
  const id = await sale(someone, '100.02')
  await page.getByLabel('Dinheiro', { exact: true }).check()
  await page.getByText('Recebeu 123,02\u00a0€, hoje.').waitFor()
  await someone.saved()
  assert.equal((await draftOf(someone, id)).payments[0]?.mechanism, 'NU')
  await page.getByLabel('Ainda não recebi').check()
  await someone.saved()
  assert.equal((await draftOf(someone, id)).payments.length, 0)
  await page.getByRole('button', { name: /^Desfazer/ }).click()
  await page.getByText('Recebeu 123,02\u00a0€, hoje.').waitFor()
  assert.ok(await page.getByLabel('Dinheiro', { exact: true }).isChecked())
  await page.getByLabel('Ainda não recebi').check()
  await review(someone)
  await someone.title('Emitir este documento de teste?')
  assert.equal(await page.getByText('Como foi pago').count(), 0)
  await page.getByRole('button', { name: NOW, exact: true }).click()
  await someone.title(/^Documento de teste FT .* emitido$/)
  assert.equal((await documentOf(someone, id)).kind, 'FT')
  await someone.leaves()
})

test('of only a part there is an invoice, and its receipt comes next, already filled in', async () => {
  const someone = await atTheCounter({ size: 'phone', look: 'dark' })
  const { page } = someone
  const id = await sale(someone, '100.03', await customer(someone, 'Festa Exemplo, Lda.'))
  await page.getByLabel('Só uma parte').check()
  await review(someone)
  // Without the amount there is nothing to register after.
  await question(someone).getByText('Falta preencher.').first().waitFor()
  await page.getByLabel('Quanto?').fill('123,04')
  await question(someone).getByText('Isso é o total, ou mais.').waitFor()
  await page.getByLabel('Quanto?').fill('50')
  await someone.saved()
  await looksRight(someone, '105-so-uma-parte')
  // It never goes in the draft: an invoice takes no payments, and what goes out is what was reviewed.
  assert.equal((await draftOf(someone, id)).payments.length, 0)
  await review(someone)
  await someone.title('Emitir este documento de teste?')
  await page.getByText('Depois de emitir, regista os 50,00\u00a0€ que já recebeu.').waitFor()
  await someone.looksRight('106-rever-uma-parte')
  await page.getByRole('button', { name: NOW, exact: true }).click()
  await someone.title('Registar pagamento')
  const issued = await documentOf(someone, id)
  assert.equal(issued.kind, 'FT')
  await page.getByText(`${issued.document_number} já saiu. Falta o recibo dos 50,00\u00a0€ que recebeu.`).waitFor()
  assert.equal(await page.getByLabel(issued.document_number).inputValue(), '50,00')
  // They have the series, so nobody tells them to ask for it.
  assert.equal(await page.getByText('Recebe na hora?').count(), 0)
  await someone.looksRight('107-recibo-da-parte')
  await page.getByLabel('Dinheiro', { exact: true }).check()
  await page.getByLabel('Não. O resto ainda falta receber').check()
  // A sum that just appeared has to be seen before it goes out.
  await page.waitForTimeout(1_600)
  await page.getByRole('button', { name: 'Emitir recibo de teste' }).click()
  await someone.title(/^Recibo de teste RG .* emitido$/)
  assert.equal(Number((await documentOf(someone, id)).outstanding), 73.04)
  await someone.leaves()
})

test('whoever leaves while the invoice goes out still finds what came in of it', async () => {
  const someone = await atTheCounter({ size: 'phone' })
  const { page } = someone
  const id = await sale(someone, '100.12')
  await page.getByLabel('Só uma parte').check()
  await page.getByLabel('Quanto?').fill('50')
  await someone.saved()
  await review(someone)
  await someone.title('Emitir este documento de teste?')
  let arrives = () => {}
  const held = new Promise<void>((resolve) => { arrives = resolve })
  await page.route('**/issue', async (route) => {
    await held
    await route.continue()
  })
  await page.waitForTimeout(1_600)
  await page.getByRole('button', { name: NOW, exact: true }).click()
  await page.waitForTimeout(300)
  await page.goBack()
  await page.getByText('o pedido ainda vai a caminho').waitFor()
  arrives()
  await someone.title(/^Documento de teste FT /)
  const { document_number } = await documentOf(someone, id)
  await page.getByText(`${document_number} já saiu. Falta o recibo dos 50,00\u00a0€ que recebeu.`).waitFor()
  await someone.looksRight('115-falta-o-recibo')
  // It's what comes next, and the PDF can wait.
  assert.match((await page.locator('main .button.main').allInnerTexts()).join(), /^Registar os 50,00\u00a0€$/)
  await page.getByRole('button', { name: 'Registar os 50,00\u00a0€' }).click()
  await someone.title('Registar pagamento')
  assert.equal(await page.getByLabel(document_number).inputValue(), '50,00')
  await someone.leaves()
})

test('tax that was already written still shows when the customer keeps none', async () => {
  const someone = await atTheCounter()
  const { page } = someone
  const id = await sale(someone, '100.13', await customer(someone, 'Mudado Exemplo, Lda.'))
  await page.getByLabel('Transferência', { exact: true }).check()
  await page.getByRole('button', { name: 'O cliente reteve imposto' }).click()
  await page.getByLabel('Quanto ficou retido?').fill('25')
  await page.getByRole('combobox', { name: 'Porquê?' }).click()
  await page.getByRole('option').first().click()
  await page.getByText('Recebeu 98,16\u00a0€, hoje.').waitFor()
  await page.getByRole('combobox', { name: 'Para quem?' }).fill('Consumidor')
  await page.getByRole('option', { name: /Consumidor final/, selected: true }).waitFor()
  await page.keyboard.press('Enter')
  // Nobody can take out what they don't see, and the draft still had it.
  await page.getByRole('radio', { name: 'Não', exact: true }).check()
  await page.getByText('Recebeu 123,16\u00a0€, hoje.').waitFor()
  await someone.saved()
  assert.equal((await draftOf(someone, id)).withholdings.length, 0)
  // The question doesn't go away from under who answers it.
  assert.ok(await page.getByRole('radio', { name: 'Não', exact: true }).isChecked())
  await someone.leaves()
})

test('whoever loads the page again before issuing says again how it was paid', async () => {
  const someone = await atTheCounter()
  const { page } = someone
  const id = await sale(someone, '100.04')
  await page.getByLabel('Só uma parte').check()
  await page.getByLabel('Quanto?').fill('50')
  await someone.saved()
  await review(someone)
  await someone.title('Emitir este documento de teste?')
  await page.reload()
  // Not the review: what they said is gone, and the invoice would go out without its receipt.
  await page.getByRole('group', { name: ASK }).waitFor()
  assert.equal(await question(someone).getByRole('radio', { checked: true }).count(), 0)
  // What was all received is in the draft, and it's still there.
  await page.getByLabel('Transferência', { exact: true }).check()
  await someone.saved()
  await page.reload()
  await page.getByText('Recebeu 123,05\u00a0€, hoje.').waitFor()
  assert.ok(await page.getByLabel('Transferência', { exact: true }).isChecked())
  assert.equal((await draftOf(someone, id)).payments[0]?.mechanism, 'TB')
  await someone.leaves()
})

test('two ways of paying, on another day, have to give the total, as the server says', async () => {
  const someone = await atTheCounter({ size: 'phone' })
  const { page } = someone
  const id = await sale(someone, '100.05')
  await page.getByLabel('Dinheiro', { exact: true }).check()
  await page.getByText('Recebeu 123,06\u00a0€, hoje.').waitFor()
  await page.getByRole('button', { name: 'Pagou de mais do que uma maneira' }).click()
  await page.getByText('Ao todo, têm de dar 123,06\u00a0€.').waitFor()
  await page.getByLabel('Quanto, em dinheiro?').fill('23,06')
  await page.getByRole('combobox', { name: 'Qual?' }).click()
  await page.getByRole('option', { name: 'Cartão de crédito' }).click()
  await page.getByLabel('Quanto, por cartão de crédito?').fill('99')
  await review(someone)
  await question(someone).getByText(/^Faltam 1(,00)?\s€\./).waitFor()
  await looksRight(someone, '108-duas-maneiras')
  await page.getByLabel('Quanto, por cartão de crédito?').fill('100')
  await review(someone)
  await someone.title('Emitir esta fatura-recibo de teste?')
  await page.getByText('Recebido em numerário').waitFor()
  await page.getByText('Recebido por cartão de crédito').waitFor()
  await page.getByRole('button', { name: NOW, exact: true }).click()
  await someone.title(/^Documento de teste FR .* emitido$/)
  assert.equal((await documentOf(someone, id)).payments.length, 2)
  await someone.leaves()
})

test('a customer that keeps tax pays the rest, and whoever buys as a person is never asked', async () => {
  const someone = await atTheCounter()
  const { page } = someone
  await sale(someone, '100.06')
  await page.getByLabel('Dinheiro', { exact: true }).check()
  assert.equal(await page.getByRole('button', { name: 'O cliente reteve imposto' }).count(), 0)
  const id = await sale(someone, '100.06', await customer(someone, 'Retém Exemplo, Lda.'))
  await page.getByLabel('Transferência', { exact: true }).check()
  await page.getByRole('button', { name: 'O cliente reteve imposto' }).click()
  await page.getByLabel('Quanto ficou retido?').fill('25')
  await page.getByRole('combobox', { name: 'Porquê?' }).click()
  await page.getByRole('option').first().click()
  await page.getByText('Recebeu 98,07\u00a0€, hoje.').waitFor()
  await looksRight(someone, '109-com-retencao')
  await review(someone)
  await someone.title('Emitir esta fatura-recibo de teste?')
  // The customer still has to hand over the tax, so the paper doesn't say that there is nothing to pay.
  assert.equal(await page.getByText('Nada a pagar').count(), 0)
  await page.getByRole('button', { name: NOW, exact: true }).click()
  await someone.title(/^Documento de teste FR .* emitido$/)
  assert.equal((await documentOf(someone, id)).withholdings.length, 1)
  await someone.leaves()
})

test('it may be the money of an invoice that still waits for it, and that one comes first', async () => {
  const someone = await atTheCounter()
  const { page } = someone
  const who = await customer(someone, 'Conhecido Exemplo, Lda.')
  const before = await sale(someone, '100.07', who)
  await page.getByLabel('Ainda não recebi').check()
  await review(someone)
  await page.getByRole('button', { name: NOW, exact: true }).click()
  await someone.title(/^Documento de teste FT .* emitido$/)
  const { document_number } = await documentOf(someone, before)
  const id = await sale(someone, '100.07', who)
  await page.getByLabel('Transferência', { exact: true }).check()
  await review(someone)
  await someone.title('Emitir esta fatura-recibo de teste?')
  await page.getByText(`Este cliente tem por receber ${document_number}`).first().waitFor()
  await someone.looksRight('110-pode-ser-de-outra')
  await page.getByRole('button', { name: `Registar antes o pagamento da ${document_number}` }).click()
  await someone.title('Registar pagamento')
  assert.equal(await page.getByLabel(document_number).inputValue(), '123,09')
  await page.goBack()
  await someone.title('Emitir esta fatura-recibo de teste?')
  await page.getByLabel('É outra venda, e este dinheiro não é dessa.').check()
  await page.getByRole('button', { name: NOW, exact: true }).click()
  await someone.title(/^Documento de teste FR .* emitido$/)
  assert.equal((await documentOf(someone, id)).kind, 'FR')
  assert.equal((await someone.ask<{ items: Receipt[] }>('GET', `${someone.company}/receipts?document_id=${before}`)).body.items.length, 0)
  await someone.leaves()
})

/** One that went out, as if it had been at the counter. */
async function issued(someone: Someone, unit_price: string, who: unknown = 'final_consumer'): Promise<Document> {
  const { page } = someone
  const id = await sale(someone, unit_price, who)
  await page.getByLabel('Dinheiro', { exact: true }).check()
  await review(someone)
  await someone.title('Emitir esta fatura-recibo de teste?')
  await page.getByRole('button', { name: NOW, exact: true }).click()
  await someone.title(/^Documento de teste FR .* emitido$/)
  return documentOf(someone, id)
}

test('one that is wrong is cancelled, and the money that stayed still needs the right document', async () => {
  const someone = await atTheCounter({ size: 'phone' })
  const { page } = someone
  const it = await issued(someone, '100.08', await customer(someone, 'Trocado Exemplo, Lda.'))
  await page.getByRole('button', { name: 'Corrigir ou anular' }).click()
  await someone.title(`Corrigir ou anular ${it.document_number}`)
  // The money never came, and this document says that it did.
  await page.getByRole('link', { name: 'O cliente nunca pagou' }).click()
  await page.getByText('O dinheiro não chegou? Anule-a e passe uma fatura.').waitFor()
  assert.equal(await page.getByText('78.º-A').count(), 0)
  await someone.looksRight('111-o-dinheiro-nao-chegou')
  await page.getByRole('button', { name: 'Anular esta' }).click()
  await page.getByRole('button', { name: 'O dinheiro não chegou' }).click()
  await page.waitForTimeout(1_600)
  await page.getByRole('button', { name: `Anular ${it.document_number}`, exact: true }).click()
  await page.getByText('Motivo: O dinheiro não chegou').waitFor()
  await page.getByText('Se ficou com os 123,10\u00a0€, falta passar o documento certo.').waitFor()
  await someone.looksRight('112-anulada')
  // The other one begins with the same lines, and nobody answers again for them.
  await page.getByRole('button', { name: 'Fazer a fatura certa' }).click()
  await page.getByRole('group', { name: ASK }).waitFor()
  assert.equal(await question(someone).getByRole('radio', { checked: true }).count(), 0)
  await someone.saved()
  assert.equal((await draftOf(someone, someone.draft)).payments.length, 0)
  await someone.leaves()
})

test('what was paid does not move to another one in a single step, and the page says what to do', async () => {
  const someone = await atTheCounter()
  const { page } = someone
  const it = await issued(someone, '100.09', await customer(someone, 'Outro Exemplo, Lda.'))
  await someone.goes(`${home(bakery)}/documentos/${it.id}/substituir?fatura=${randomUUID()}&nota=${randomUUID()}`)
  await page.getByText('ainda não se troca por outra num só passo').waitFor()
  await page.getByText('Se não, fale com o contabilista.').waitFor()
  assert.equal(await page.getByRole('button', { name: 'Rever' }).count(), 0)
  await someone.leaves()
})

test('two people at the counter: what one says of the payment is not lost for the other', async () => {
  const [someone, other] = [await atTheCounter(), await atTheCounter()]
  const { page } = someone
  const id = await sale(someone, '100.10')
  await page.getByLabel('Dinheiro', { exact: true }).check()
  await someone.saved()
  await review(someone)
  await someone.title('Emitir esta fatura-recibo de teste?')
  // While this one reviews, the other says that it was with a card.
  await other.goes(`${home(bakery)}/rascunhos/${id}`)
  await other.page.getByLabel('Cartão de débito', { exact: true }).check()
  await other.saved()
  assert.equal((await draftOf(someone, id)).payments[0]?.mechanism, 'CD')
  await page.getByRole('button', { name: NOW, exact: true }).click()
  await page.getByRole('heading', { name: 'O que mudou desde que o reviu' }).waitFor()
  await page.getByText('Como foi pago', { exact: true }).waitFor()
  await page.getByText('Recebido por cartão de débito').waitFor()
  await someone.looksRight('113-mudou-como-foi-pago')
  assert.equal((await someone.ask('GET', `${someone.company}/documents/${id}`)).status, 404)
  await someone.leaves()
  await other.leaves()
})

test('without that series nobody is asked, and whoever registers money of today hears that it exists', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const id = await someone.makes(await lineOf(someone, '100.11'))
  await someone.goes(`${home(first)}/rascunhos/${id}`)
  await someone.total('123,14 €')
  assert.equal(await page.getByRole('group', { name: ASK }).count(), 0)
  await review(someone)
  await someone.title('Emitir este documento de teste?')
  await page.getByRole('button', { name: NOW, exact: true }).click()
  await someone.title(/^Documento de teste FT .* emitido$/)
  await page.getByRole('button', { name: 'Registar pagamento' }).click()
  await page.getByText('Recebe na hora? Peça uma série de faturas-recibo').waitFor()
  await someone.looksRight('114-recebe-na-hora')
  await someone.leaves()
})

test('with tax and a waiver it warns, stops nobody, and the paper says that the waiver is of the rest', async () => {
  const someone = await atTheCounter()
  const { page } = someone
  // Only how the number begins says that it's a person, who can have the waiver. This one is of nobody.
  await page.route(`**${someone.company}`, async (route) => {
    const response = await route.fetch()
    await route.fulfill({ response, json: { ...((await response.json()) as object), nif: '1' } })
  })
  const id = await sale(someone, '1000.00', await customer(someone, 'Despesas Exemplo, Lda.'))
  await page.getByLabel('Transferência', { exact: true }).check()
  await page.getByRole('button', { name: 'O cliente reteve imposto' }).click()
  await page.getByLabel('Quanto ficou retido?').fill('92')
  await page.getByRole('combobox', { name: 'Porquê?' }).click()
  await page.getByRole('option', { name: /Outros serviços, como cabeleireiro/ }).click()
  await page.getByText(/^Recebeu 1.?138,00/).waitFor()
  assert.equal(await question(someone).getByText('Tem retenção e também a dispensa.').count(), 0)
  await page.getByLabel('Outra parte não teve retenção, porque tenho dispensa').check()
  await question(someone).getByText('Tem retenção e também a dispensa.').waitFor()
  await looksRight(someone, '116-retencao-e-dispensa')
  await review(someone)
  await someone.title('Emitir esta fatura-recibo de teste?')
  const paid = page.getByRole('region', { name: 'Como foi pago' })
  await paid.getByText('Retenção na fonte de IRS').waitFor()
  await paid.getByText('Na parte restante: Sem retenção, nos termos do n.º 1 do artigo 101.º-B do Código do IRS.').waitFor()
  await paid.scrollIntoViewIfNeeded()
  await someone.looksRight('117-rever-com-dispensa')
  await page.getByRole('button', { name: NOW, exact: true }).click()
  await someone.title(/^Documento de teste FR .* emitido$/)
  await paid.getByText('Na parte restante:').waitFor()
  const issued = await documentOf(someone, id)
  assert.deepEqual([issued.waives_withholding, Number(issued.withheld)], [true, 92])
  await someone.leaves()
})

for (const mine of ['Ainda não recebi', 'Só uma parte'] as const) {
  test(`what was said here and is in no draft is never replaced in silence: ${mine}`, async () => {
    const [someone, other] = [await atTheCounter(), await atTheCounter()]
    const { page } = someone
    const id = await sale(someone, mine === 'Só uma parte' ? '100.14' : '100.15')
    await other.goes(`${home(bakery)}/rascunhos/${id}`)
    await other.page.getByLabel('Dinheiro', { exact: true }).check()
    await other.saved()
    // Without payments the draft is as this page read it, so there is nothing to save.
    await page.getByLabel(mine).check()
    if (mine === 'Só uma parte') await page.getByLabel('Quanto?').fill('50')
    await review(someone)
    await page.getByRole('heading', { name: /mudou este rascunho ao mesmo tempo|também noutro separador/ }).waitFor()
    // They pressed at the end of the page, and this is at the top of it.
    assert.equal(await page.evaluate(() => document.activeElement?.id), 'conflict')
    const conflict = page.getByRole('group', { name: 'Como recebeu', exact: true })
    await conflict.getByText(mine === 'Só uma parte' ? 'Só uma parte: 50,00\u00a0€' : 'Ainda não recebi').waitFor()
    await conflict.getByText('Tudo, em dinheiro').waitFor()
    // Asking again doesn't answer it for them.
    await review(someone)
    await conflict.waitFor()
    assert.equal(await page.evaluate(() => document.activeElement?.id), 'conflict')
    assert.equal((await draftOf(someone, id)).payments.length, 1)
    await someone.looksRight(`120-dois-disseram-${mine === 'Só uma parte' ? 'parte' : 'ainda-nao'}`)
    await conflict.getByRole('radio').first().check()
    await page.getByRole('button', { name: 'Ficar com isto' }).click()
    await someone.saved()
    assert.equal((await draftOf(someone, id)).payments.length, 0)
    assert.ok(await page.getByLabel(mine).isChecked())
    if (mine === 'Só uma parte') assert.equal(await page.getByLabel('Quanto?').inputValue(), '50')
    await review(someone)
    await someone.title('Emitir este documento de teste?')
    await page.waitForTimeout(1_600)
    await page.getByRole('button', { name: NOW, exact: true }).click()
    await someone.title(mine === 'Só uma parte' ? 'Registar pagamento' : /^Documento de teste FT .* emitido$/)
    assert.equal((await documentOf(someone, id)).kind, 'FT')
    await someone.leaves()
    await other.leaves()
  })
}

test('another answer goes back to the series where they were, and never to one of cash accounting', async () => {
  const someone = await atTheCounter()
  const { page } = someone
  await sale(someone, '100.16')
  // As a company that has one of each, and the one of cash accounting comes first.
  await page.route(`**${someone.company}/series`, async (route) => {
    const response = await route.fetch()
    const { items, ...rest } = (await response.json()) as { items: { id: string; kind: string; code: string; cash_vat: boolean }[] }
    const invoices = items.find((it) => it.kind === 'FT') ?? assert.fail('no series')
    const cash = { ...invoices, id: randomUUID(), code: 'CAIXA', cash_vat: true }
    const other = { ...invoices, id: randomUUID(), code: 'OUTRA' }
    await route.fulfill({ response, json: { ...rest, items: [cash, other, ...items] } })
  })
  await page.reload()
  const series = page.getByRole('combobox', { name: 'Série' })
  const before = await series.innerText()
  assert.match(before, /FORM2026/)
  await page.getByLabel('Dinheiro', { exact: true }).check()
  await page.getByText(/^Recebeu 123,20/).waitFor()
  await page.getByLabel('Ainda não recebi').check()
  await series.waitFor()
  assert.equal(await series.innerText(), before)
  // Whoever chose it hears that this document leaves it, before the review, and goes back to it.
  const leaves = page.getByText('Esta fatura-recibo sai fora do regime de IVA de caixa')
  await series.click()
  await page.getByRole('option', { name: /CAIXA/ }).click()
  assert.equal(await leaves.count(), 0)
  await page.getByLabel('Dinheiro', { exact: true }).check()
  await leaves.waitFor()
  await looksRight(someone, '118-iva-de-caixa')
  await page.getByLabel('Ainda não recebi').check()
  await series.waitFor()
  assert.match(await series.innerText(), /CAIXA/)

  // After loading the page again nobody knows which one it was. It can be the one of cash accounting, so it still says so, and asks.
  await page.getByLabel('Dinheiro', { exact: true }).check()
  await leaves.waitFor()
  await someone.saved()
  await page.reload()
  await leaves.waitFor()
  await page.getByLabel('Ainda não recebi').check()
  await page.getByText('Escolha a série desta fatura.').first().waitFor()
  assert.equal(await series.innerText(), 'Escolher')
  await review(someone)
  await page.locator('#series:focus').waitFor()
  assert.match(page.url(), /rascunhos\/[^/]+$/)
  await looksRight(someone, '119-escolher-a-serie')
  await series.click()
  await page.getByRole('option', { name: /FORM2026/ }).click()
  await review(someone)
  await someone.title('Emitir este documento de teste?')
  await someone.leaves()
})

test('going forward with the browser reviews nothing that still can not be reviewed', async () => {
  const someone = await atTheCounter()
  const { page } = someone
  const id = await sale(someone, '100.17')
  await page.getByLabel('Só uma parte').check()
  await page.getByLabel('Quanto?').fill('50')
  await someone.saved()
  await review(someone)
  await someone.title('Emitir este documento de teste?')
  await page.goBack()
  // Each time the page comes back by itself to where it is written.
  for (const [amount, says] of [['', 'Falta preencher.'], ['900', 'Isso é o total, ou mais.']] as const) {
    await page.getByLabel('Quanto?').fill(amount)
    await page.goForward()
    await page.waitForURL(/rascunhos\/[^/]+$/)
    await question(someone).getByText(says).first().waitFor()
    assert.equal(await page.getByRole('button', { name: NOW, exact: true }).count(), 0)
  }
  assert.equal((await someone.ask('GET', `${someone.company}/documents/${id}`)).status, 404)
  await someone.leaves()
})

test('after a lost answer and another load, the page says that it no longer knows what came in', async () => {
  const someone = await atTheCounter()
  const { page } = someone
  const id = await sale(someone, '100.18')
  await page.getByLabel('Só uma parte').check()
  await page.getByLabel('Quanto?').fill('50')
  await review(someone)
  await someone.title('Emitir este documento de teste?')
  await page.waitForTimeout(1_600)
  await page.clock.install()
  await page.route('**/issue', (route) => route.abort())
  await page.route(`**/documents/${id}`, (route) => route.abort())
  await page.getByRole('button', { name: NOW, exact: true }).click()
  for (const pause of [1_000, 3_000, 8_000]) {
    await page.waitForTimeout(100)
    await page.clock.runFor(pause + 100)
  }
  await someone.title(/^Não sabemos se/)
  await page.clock.resume()
  await page.unroute('**/issue')
  await page.unroute(`**/documents/${id}`)
  await page.reload()
  const forgotten = page.getByText('Esta página recarregou, e já não sabe como recebeu.')
  await forgotten.waitFor()
  await someone.looksRight('121-ja-nao-sabe')
  await page.waitForTimeout(1_600)
  await page.getByRole('button', { name: NOW, exact: true }).click()
  await someone.title(/^Documento de teste FT .* emitido$/)
  // The invoice is all there is, and what came in is still to be registered.
  await page.getByText('Se já recebeu uma parte, registe-a agora.').waitFor()
  await someone.leaves()
})

test('a wrong day does not hide that the amounts are not enough', async () => {
  const someone = await atTheCounter()
  const { page } = someone
  await sale(someone, '100.19')
  await page.getByLabel('Dinheiro', { exact: true }).check()
  await page.getByRole('button', { name: 'Recebi noutro dia' }).click()
  await page.getByLabel('Em que dia recebeu?').fill('28/12/2026')
  await page.getByRole('button', { name: 'Pagou de mais do que uma maneira' }).click()
  await page.getByLabel('Quanto, em dinheiro?').fill('23,23')
  await page.getByRole('combobox', { name: 'Qual?' }).click()
  await page.getByRole('option', { name: 'Cartão de crédito' }).click()
  await page.getByLabel('Quanto, por cartão de crédito?').fill('90')
  await review(someone)
  await question(someone).getByText(/Faltam 10(,00)?\s€\./).first().waitFor()
  await question(someone).getByText(/Recebeu antes do dia da venda\./).first().waitFor()
  await looksRight(someone, '122-dois-problemas')
  await someone.leaves()
})

test('if someone else already registered it, nobody hears that the receipt is missing', async () => {
  const someone = await atTheCounter()
  const { page } = someone
  const id = await sale(someone, '100.20')
  await page.getByLabel('Só uma parte').check()
  await page.getByLabel('Quanto?').fill('50')
  await review(someone)
  await someone.title('Emitir este documento de teste?')
  await page.getByRole('button', { name: NOW, exact: true }).click()
  await someone.title('Registar pagamento')
  const other = await atTheCounter()
  const it = await documentOf(other, id)
  await other.pays([it], '50.00')
  await page.getByRole('button', { name: 'Voltar', exact: true }).click()
  await someone.title(`Documento de teste ${it.document_number} emitido`)
  await page.getByText('Já tem um recibo').waitFor()
  assert.equal(await page.getByText('Falta o recibo dos').count(), 0)
  await page.getByText('Veja se é dos 50,00\u00a0€ que recebeu.').waitFor()
  // Whoever uses the keyboard goes on from the receipts, and isn't sent to the beginning of the page.
  await page.getByRole('button', { name: 'Já está registado' }).focus()
  await page.keyboard.press('Enter')
  await page.getByText('Veja se é dos').waitFor({ state: 'detached' })
  assert.equal(await page.evaluate(() => document.activeElement?.id), 'has-receipts')
  await someone.leaves()
  await other.leaves()
})

test('what the draft does not know is never said as if someone had said it: MB WAY has the code of the ones without a name', async () => {
  const someone = await atTheCounter()
  const { page } = someone
  const NAME = 'MB WAY, ou uma que não está aqui'
  await sale(someone, '100.21')
  const other = page.getByLabel('Outra', { exact: true })
  const mbWay = page.getByLabel('MB WAY', { exact: true })
  const which = page.getByRole('combobox', { name: 'Qual?' })
  await other.check()
  await which.click()
  await page.getByRole('option', { name: NAME }).click()
  await someone.saved()
  await page.reload()
  await question(someone).waitFor()
  assert.deepEqual([await other.isChecked(), await mbWay.isChecked(), await which.innerText()], [true, false, NAME])
  await mbWay.check()
  await someone.saved()
  await review(someone)
  await page.getByText('É assim que o papel diz MB WAY.').waitFor()
  // Then it's still true, and says no more than what the draft has.
  await page.reload()
  await someone.title('Emitir esta fatura-recibo de teste?')
  await page.getByText('Recebido por outro meio').waitFor()
  assert.equal(await page.getByText('É assim que o papel diz MB WAY.').count(), 0)
  await someone.leaves()
})

test('cash in a sale of 3000 euros or more asks to be confirmed, in the invoice-receipt and in a receipt, and stops nobody', async () => {
  const someone = await atTheCounter({ size: 'phone' })
  const { page } = someone
  const LAW = 'A lei proíbe pagar ou receber em numerário em transações de 3000 € ou mais.'
  const REALLY = 'Recebi mesmo em numerário, e é o que fica escrito.'
  await sale(someone, '2439.02')
  await page.getByLabel('Transferência', { exact: true }).check()
  await page.getByText(/^Recebeu 2.?999,99/).waitFor()
  await page.getByLabel('Dinheiro', { exact: true }).check()
  await page.getByText(/^Recebeu 2.?999,99/).waitFor()
  await someone.saved()
  assert.equal(await page.getByText(LAW).count(), 0)

  const id = await sale(someone, '2439.03')
  await page.getByLabel('Dinheiro', { exact: true }).check()
  // Where they still can choose another way.
  await question(someone).getByText(LAW).waitFor()
  await looksRight(someone, '123-numerario')
  await review(someone)
  await someone.title('Emitir esta fatura-recibo de teste?')
  const issue = page.getByRole('button', { name: NOW, exact: true })
  await page.waitForTimeout(1_600)
  await issue.click()
  assert.equal((await someone.ask('GET', `${someone.company}/documents/${id}`)).status, 404)
  await page.getByLabel(REALLY).check()
  await someone.looksRight('124-numerario-a-rever')
  await issue.click()
  await someone.title(/^Documento de teste FR .* emitido$/)
  assert.equal((await documentOf(someone, id)).payments[0]?.mechanism, 'NU')

  // A part of it in a receipt is of the same sale.
  await sale(someone, '2439.03')
  await page.getByLabel('Só uma parte').check()
  await page.getByLabel('Quanto?').fill('100')
  await review(someone)
  await someone.title('Emitir este documento de teste?')
  await page.waitForTimeout(1_600)
  await issue.click()
  await someone.title('Registar pagamento')
  await page.getByLabel('Dinheiro', { exact: true }).check()
  // A moment later, the page also says it to whoever can't see it, in another element.
  await page.locator('p').filter({ hasText: LAW }).waitFor()
  await page.getByLabel(REALLY).check()
  await someone.looksRight('125-numerario-no-recibo')
  await page.waitForTimeout(1_600)
  await page.getByRole('button', { name: 'Emitir recibo de teste' }).click()
  await someone.title(/^Recibo de teste .* emitido$/)
  await someone.leaves()
})

test('two answers without any payment say which series each one is in, also when both have the same name', async () => {
  const someone = await atTheCounter()
  const { page } = someone
  const id = await sale(someone, '100.22')
  await page.getByLabel('Dinheiro', { exact: true }).check()
  await someone.saved()
  // From another program, that takes out how it was paid and leaves the series.
  const before = await draftOf(someone, id)
  const { status, body } = await someone.ask('PUT', `${someone.company}/drafts/${id}`, {
    series_id: before.series_id, date: before.date, customer: 'final_consumer', ...NOT_PAID,
    lines: before.lines.map(({ product, description, quantity, unit_price, discount_percent, tax_region, vat_category, vat_percent, exemption_code, tax_point_date }) => ({
      product_id: product?.id ?? null, description, quantity, unit_price, discount_percent, tax_region, vat_category, vat_percent, exemption_code, tax_point_date,
    })),
  }, { 'If-Match': `"${before.revision}"` })
  assert.equal(status, 200, JSON.stringify(body))
  await page.getByLabel('Ainda não recebi').check()
  const conflict = page.getByRole('group', { name: 'Como recebeu', exact: true })
  await conflict.getByText('Ainda não recebi\nSérie FORM2026, de faturas').first().waitFor()
  await conflict.getByText('Ainda sem pagamento\nSérie FORM2026, de faturas-recibo').waitFor()
  await conflict.getByRole('radio').first().check()
  await page.getByRole('button', { name: 'Ficar com isto' }).click()
  await someone.saved()
  await review(someone)
  await someone.title('Emitir este documento de teste?')
  await someone.leaves()
})
