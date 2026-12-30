// SPDX-License-Identifier: AGPL-3.0-or-later
// Registering what someone paid, and what happens to the invoices.
import assert from 'node:assert/strict'
import { after, test } from 'node:test'
import type { Route } from 'playwright-core'
import type { Document, Receipt } from '../src/contract/types.ts'
import { claims, refusal } from './claims.ts'
import { close, goesOnOnceOpen, lineOf, Someone, stopsAfter } from './place.ts'

after(close)

const ISSUE = 'Emitir recibo de teste'
const home = (someone: Someone) => `/empresas/${someone.company.split('/').at(-1)}`

/** An invoice that is waiting to be paid. */
async function invoice(someone: Someone, price: string, customer: unknown = 'final_consumer', quantity = '1'): Promise<Document> {
  const { lines } = await lineOf(someone, price)
  const id = await someone.makes({ customer, lines: lines.map((it) => ({ ...it, quantity })) })
  const { body } = await someone.ask<{ fingerprint: string; to_confirm: string[] }>('POST', `${someone.company}/drafts/${id}/check`)
  const issued = await someone.ask<Document>('POST', `${someone.company}/drafts/${id}/issue`, { fingerprint: body.fingerprint, confirmed: body.to_confirm })
  assert.equal(issued.status, 200, JSON.stringify(issued.body))
  return issued.body
}
const opens = async (someone: Someone, { id, document_number }: Document) => {
  await someone.goes(`${home(someone)}/documentos/${id}`)
  await someone.title(`Documento de teste ${document_number}`)
}
const reads = async (someone: Someone, { id }: Document) => (await someone.ask<Document>('GET', `${someone.company}/documents/${id}`)).body
const receiptsOf = async (someone: Someone, { id }: Document) =>
  (await someone.ask<{ items: Receipt[] }>('GET', `${someone.company}/receipts?document_id=${id}`)).body.items

test('someone paid it all, and three answers later there is a receipt', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const it = await invoice(someone, '40.65')
  await opens(someone, it)
  await page.getByText('Sem recibo: 50,00\u00a0€.').waitFor()
  await page.getByRole('button', { name: 'Registar pagamento' }).click()
  await someone.title('Registar pagamento')
  // What is missing is already there, and so is the day. Nobody chooses how for them.
  assert.equal(await page.getByLabel(it.document_number).inputValue(), '50,00')
  assert.equal(await page.getByText('O cliente descontou-lhe imposto').count(), 0)
  await page.getByRole('button', { name: ISSUE }).click()
  await page.getByText('Escolha uma resposta.').waitFor()
  await page.getByLabel('Transferência ou débito direto').check()
  await page.getByText(`Ainda sem recibo em ${it.document_number}`).waitFor()
  await someone.looksRight('60-registar')
  await page.getByRole('button', { name: ISSUE }).click()
  await someone.title(/^Recibo de teste RG .* emitido$/)
  await someone.looksRight('61-recibo')
  const now = await reads(someone, it)
  assert.equal(Number(now.outstanding), 0)
  await page.getByRole('link', { name: it.document_number }).click()
  await someone.title(`Documento de teste ${it.document_number}`)
  await page.getByText('Já tem um recibo').waitFor()
  assert.equal(await page.getByRole('button', { name: 'Registar pagamento' }).count(), 0)
  assert.equal((await receiptsOf(someone, it)).length, 1)
  await someone.leaves()
})

/** A customer of its own, so that what is outstanding is only what this journey made. */
async function customer(someone: Someone, name: string): Promise<{ record: string }> {
  const id = crypto.randomUUID()
  const saved = await someone.ask('PUT', `${someone.company}/customers/${id}`, {
    code: null, nif: null, name, address: null, city: null, postal_code: null, country: 'PT', is_taxable_person: true,
  }, { 'If-None-Match': '*' })
  assert.ok(saved.status < 300, JSON.stringify(saved.body))
  return { record: id }
}
const registers = async (someone: Someone, it: Document) => {
  await opens(someone, it)
  await someone.page.getByRole('button', { name: 'Registar pagamento' }).click()
  await someone.title('Registar pagamento')
}
const summary = ({ page }: Someone) => page.getByRole('region', { name: 'O que vai no recibo' })
const issue = ({ page }: Someone) => page.getByRole('button', { name: ISSUE }).click()
/** What the page has about one document: how much came in, the receipts that it has, and the box. */
const part = ({ page }: Someone, { document_number }: Document) => page.locator('.receive .one').filter({ has: page.getByLabel(document_number, { exact: true }) })
/** Less came in than what is missing, and it wasn't tax. Nothing goes out before someone says it. */
const isPart = async ({ page }: Someone) => {
  // The question waits until they leave the field.
  await page.evaluate(() => (document.activeElement as HTMLElement | null)?.blur())
  await page.getByLabel('Não. O resto ainda falta receber').check()
}
const isTax = async ({ page }: Someone) => {
  await page.evaluate(() => (document.activeElement as HTMLElement | null)?.blur())
  await page.getByLabel('Sim', { exact: true }).check()
}
const SEEN = 'Já vi, e este dinheiro ainda não tem recibo.'
const LIMIT =
  'Por esse limite, quem já lá chegou no ano passado não a pode usar, e quem lá chegar durante este ano deixa de a poder usar no mês seguinte. Nas despesas, o limite não conta.'
const CHANGED = 'Entretanto, alguma coisa mudou nestes documentos'
const OTHER_MONEY = 'Vi os recibos que já existem, e este é de outro dinheiro'

test('a customer keeps tax, and the server says what is paid', async () => {
  const someone = await Someone.signedIn({ size: 'phone' })
  const { page } = someone
  const it = await invoice(someone, '700.00', await customer(someone, 'Senhorio Exemplo, Lda.'))
  await registers(someone, it)
  await page.getByLabel('Referência Multibanco').check()
  // Everything came in, so nobody asks.
  assert.equal(await page.getByText('O cliente descontou-lhe imposto').count(), 0)
  await page.getByLabel(it.document_number).fill('686')
  await isTax(someone)
  await page.getByText('Só o que entrou na conta. Com o que ficou retido, não passa de 861,00\u00a0€.').waitFor()
  await page.getByText('Em regra, se a retenção de IRS ou IRC desse menos de 25 euros, não se faz.').waitFor()
  await page.getByLabel('Quanto ficou retido?').fill('175')
  await issue(someone)
  await page.getByText('Escolha uma resposta.').waitFor()
  assert.ok(await page.getByText('Porquê?', { exact: true }).isVisible())
  await page.getByRole('combobox', { name: 'Porquê?' }).click()
  // The ones of a company come first, and the others are still there. One of those is asked about, and never refused.
  assert.match(await page.getByRole('option').first().innerText(), /Renda de um imóvel/)
  await page.getByRole('option', { name: /Outros serviços, como cabeleireiro/ }).click()
  await page.getByRole('heading', { name: 'Esta lei é para pessoas' }).waitFor()
  await issue(someone)
  await page.getByText('Confirme primeiro que é mesmo esta lei.').waitFor()
  await someone.looksRight('69-lei-de-pessoas')
  await page.getByRole('combobox', { name: 'Porquê?' }).click()
  await page.getByRole('option', { name: /Renda de um imóvel/ }).first().click()
  assert.equal(await page.getByRole('heading', { name: 'Esta lei é para pessoas' }).count(), 0)
  await summary(someone).getByText('861,00\u00a0€').waitFor()
  await someone.looksRight('62-retencao')
  await issue(someone)
  await someone.title(/^Recibo de teste RG .* emitido$/)
  await page.getByText('Entraram 686,00\u00a0€.').waitFor()
  await page.getByText('Artigo 94.º, n.º 1, alínea c), do Código do IRC').waitFor()
  // It's of a single invoice, whose number is already above.
  assert.equal(await page.locator('.sums').getByRole('link').count(), 0)
  assert.equal(Number((await reads(someone, it)).outstanding), 0)
  await someone.leaves()
})

test('a person keeps a waiver for a part, and the customer keeps tax of the other', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  // Only how the number begins says that it's a person. This one is of nobody.
  await page.route(/\/app\/companies\/[0-9a-f-]+$/, async (route) => {
    const answer = await route.fetch()
    await route.fulfill({ response: answer, json: { ...((await answer.json()) as object), nif: '1' } })
  })
  const it = await invoice(someone, '1000.00', await customer(someone, 'Serviço E Despesas, Lda.'))
  await registers(someone, it)
  await page.getByLabel('Transferência ou débito direto').check()
  // Whoever has the waiver gets it all, so there is nothing to ask, and it says what marking it does.
  const waives = page.getByRole('checkbox', { name: 'Tenho dispensa de retenção' })
  assert.deepEqual([await waives.isChecked(), await page.getByText('O cliente descontou-lhe imposto').count()], [false, 0])
  await page.getByText('Só para quem trabalha por conta própria ou recebe rendas, e prevê receber no ano menos do que o limite da isenção de IVA. Não serve para comissões.').waitFor()
  await page.getByText('Também para despesas com documento, pagas a terceiros por conta deste cliente.').waitFor()
  await page.getByText('Se marcar, o documento leva a frase que a lei manda: «Sem retenção, nos termos do n.º 1 do artigo 101.º-B do Código do IRS.»').waitFor()
  await waives.check()
  await page.getByText(LIMIT).waitFor()
  // It's a box, and not a question, so nothing sends them to an answer that isn't there.
  await page.getByText('por dar menos de 25 euros, desmarque.').waitFor()
  assert.equal(await page.getByText('escolha antes «Não»').count(), 0)
  await someone.looksRight('70-dispensa')
  await page.getByLabel(it.document_number).fill('1138')
  await isTax(someone)
  await page.getByText('Em regra, não há retenção na venda de bens').waitFor()
  await page.getByLabel('Quanto ficou retido?').fill('92')
  await page.getByRole('combobox', { name: 'Porquê?' }).click()
  await page.getByRole('option', { name: /Outros serviços, como cabeleireiro/ }).click()
  // It's of a person, so nobody asks if it's sure.
  assert.equal(await page.getByRole('heading', { name: 'Esta lei é para pessoas' }).count(), 0)
  // The two can go together, and it can also be a slip. Only the server says so, and nobody has to confirm it.
  await summary(someone).getByText('92,00\u00a0€').waitFor()
  const both = page.getByRole('main').getByText('Tem retenção e também a dispensa. Só combinam se uma parte for reembolso de despesas ou comissões.')
  assert.equal(await both.count(), 0)
  await page.getByLabel('Outra parte não teve retenção, porque tenho dispensa').check()
  await both.waitFor()
  await page.getByText('não tem de explicar a diferença').waitFor()
  // The same words as in the box.
  await page.getByText('Não serve para comissões por mediar contratos.').waitFor()
  await page.getByText(LIMIT).waitFor()
  await summary(someone).getByText('1230,00\u00a0€').or(summary(someone).getByText('1\u00a0230,00\u00a0€')).waitFor()
  await page.evaluate(() => scrollTo(0, 0))
  await someone.looksRight('70-dispensa-e-retencao')
  // The warning is next to the button.
  await page.evaluate(() => scrollTo(0, document.documentElement.scrollHeight))
  await someone.looksRight('70-aviso-das-duas')
  await issue(someone)
  await someone.title(/^Recibo de teste RG .* emitido$/)
  // Without the first words, it would say that nothing was withheld right below what was.
  await page.getByText('Na parte restante: Sem retenção, nos termos do n.º 1 do artigo 101.º-B do Código do IRS.').waitFor()
  await page.getByText('Artigo 101.º, n.º 1, alínea c), do Código do IRS').waitFor()
  await someone.looksRight('70-dispensa-e-retencao-no-recibo')
  await someone.leaves()
})

test('a receipt says how it was paid with the words of the paper, and that this is how it says MB WAY', async () => {
  const someone = await Someone.signedIn({ size: 'phone' })
  const { page } = someone
  const it = await invoice(someone, '100.00', await customer(someone, 'Paga Pelo Telemóvel, Lda.'))
  await registers(someone, it)
  await page.getByLabel('Outra, como MB WAY').check()
  // Whoever presses before the sum is there only sees it.
  await summary(someone).getByText('Fica pago').waitFor()
  await issue(someone)
  await someone.title(/^Recibo de teste RG .* emitido$/)
  const paper = page.locator('.paper')
  await paper.getByText(/^Recebido por outro meio, \d+ de \p{L}+\. É assim que o papel diz MB WAY\.$/u).waitFor()
  await someone.looksRight('72-mb-way-no-recibo')
  await someone.leaves()
})

test('the same money pays two invoices, in two ways', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const who = await customer(someone, 'Duas Faturas, Lda.')
  const [one, other] = [await invoice(someone, '100.00', who), await invoice(someone, '200.00', who)]
  await registers(someone, one)
  await page.getByLabel(`${other.document_number}, com 246,00\u00a0€ sem recibo`).check()
  await page.getByLabel(other.document_number, { exact: true }).fill('77')
  await page.getByLabel('Transferência ou débito direto').check()
  await isPart(someone)
  await page.getByRole('button', { name: 'Pagou de mais do que uma maneira' }).click()
  const [first, second] = [page.getByRole('region', { name: '1.º pagamento' }), page.getByRole('region', { name: '2.º pagamento' })]
  await first.getByLabel('Quanto, desta maneira?').fill('150')
  await second.getByLabel('Quanto, desta maneira?').fill('10')
  await second.getByLabel('Dinheiro', { exact: true }).check()
  // They don't add up to what was paid, and the server says so.
  await page.getByRole('main').getByText('os pagamentos têm de dar o mesmo').waitFor()
  // Whoever can't see it hears it, and doesn't hear that it is paid.
  const heard = page.locator('.only-read[role=status]').filter({ hasText: 'os pagamentos têm de dar o mesmo' })
  await heard.waitFor({ state: 'attached' })
  assert.ok(!(await heard.innerText()).includes('Fica pago'))
  await second.getByLabel('Quanto, desta maneira?').fill('50')
  await summary(someone).getByText('169,00\u00a0€').waitFor()
  // Where the page was left, the bar at the top covered half of an answer.
  await page.evaluate(() => scrollTo(0, 0))
  await someone.looksRight('63-duas-faturas')
  await issue(someone)
  await someone.title(/^Recibo de teste RG .* emitido$/)
  assert.deepEqual([(await reads(someone, one)).outstanding, (await reads(someone, other)).outstanding].map(Number), [0, 169])
  // What is left of the same customer, and not of everyone, where it could be pages away.
  await page.getByRole('button', { name: 'Falta recibo' }).click()
  await someone.title('Falta recibo')
  const row = page.getByRole('listitem').filter({ hasText: other.document_number })
  await row.getByText('77,00\u00a0€ já pagos').waitFor()
  assert.equal(await page.getByRole('list', { name: 'Falta recibo' }).getByRole('listitem').count(), 1)
  await page.getByText('Só de Duas Faturas, Lda.').waitFor()
  await someone.looksRight('64-falta-recibo')
  const third = await invoice(someone, '5.00', await customer(someone, 'Mais Ninguém, Lda.'))
  await page.getByRole('link', { name: 'Ver todos os clientes' }).click()
  const more = page.getByRole('button', { name: 'Mostrar mais' })
  const newest = page.getByRole('listitem').filter({ hasText: `${third.document_number},` })
  await page.getByText('Só de Duas Faturas, Lda.').waitFor({ state: 'detached' })
  await page.getByRole('list', { name: 'Falta recibo' }).waitFor()
  while ((await newest.count()) === 0) {
    await more.click()
    await page.waitForTimeout(300)
  }
  await someone.leaves()
})

test('two people register the same money, and only one receipt goes out', async () => {
  const rita = await Someone.signedIn({ size: 'phone' })
  const raul = await Someone.signedIn()
  const { page } = rita
  const it = await invoice(rita, '300.00', await customer(rita, 'Paga Uma Vez, Lda.'))
  for (const who of [rita, raul]) {
    await registers(who, it)
    await who.page.getByLabel('Transferência ou débito direto').check()
  }
  // He writes only a part, so the two would still fit in what is missing.
  await raul.page.getByLabel(it.document_number).fill('100')
  await isPart(raul)
  await page.getByLabel(it.document_number).fill('200')
  await isPart(rita)
  await summary(rita).getByText('169,00\u00a0€').waitFor()
  await issue(raul)
  await raul.title(/^Recibo de teste RG .* emitido$/)
  await issue(rita)
  await page.getByRole('heading', { name: 'Entretanto, alguma coisa mudou nestes documentos' }).waitFor()
  await page.getByText('com 100,00\u00a0€ deste documento').waitFor()
  await rita.looksRight('65-mudou-entretanto')
  assert.equal((await receiptsOf(rita, it)).length, 1)
  // Another amount is missing now, so what she said about the other one doesn't count. With that said, only the box is missing.
  await isPart(rita)
  await summary(rita).getByText('69,00\u00a0€').waitFor()
  // Pressing again isn't having seen it, and a second tap in the same place isn't even pressing.
  await page.waitForTimeout(1_600)
  await issue(rita)
  await page.getByText('Marque primeiro o que tem de confirmar.').first().waitFor()
  assert.equal((await receiptsOf(rita, it)).length, 1)
  await page.getByLabel('Já vi, e este dinheiro ainda não tem recibo.').check()
  await issue(rita)
  await rita.title(/^Recibo de teste RG .* emitido$/)
  assert.equal(Number((await reads(rita, it)).outstanding), 69)
  await raul.leaves()
  await rita.leaves()
})

test('a receipt whose answer got lost is still one receipt', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const it = await invoice(someone, '60.00', await customer(someone, 'Rede Fraca, Lda.'))
  await registers(someone, it)
  await page.getByLabel('Dinheiro', { exact: true }).check()
  await summary(someone).getByText('73,80\u00a0€').first().waitFor()
  const lost = await someone.loses('**/issue', 9)
  await page.route('**/receipts/*', (route) => route.abort())
  await issue(someone)
  // It asks for twelve seconds before it says that it doesn't know.
  await page.getByRole('heading', { name: 'Não sabemos se o recibo foi emitido' }).waitFor({ timeout: 25_000 })
  // Not even that something changed: what the server has now may be this same receipt.
  assert.equal(await page.getByRole('heading', { name: CHANGED }).count(), 0)
  await someone.looksRight('66-nao-sabemos')
  assert.equal((await receiptsOf(someone, it)).length, 1)
  await page.unroute('**/receipts/*')
  await page.unroute('**/issue')
  assert.equal(lost.reached, 4)
  // Whoever loads the page again finds the receipt, and never the form.
  const copy = await someone.context.newPage()
  await copy.goto(page.url())
  await copy.getByText('Este pagamento já tinha recibo. É este.').waitFor()
  await copy.close()
  // And so does whoever asks again from the same page.
  await page.getByRole('button', { name: 'Emitir', exact: true }).click()
  await someone.title(/^Recibo de teste RG/)
  assert.equal((await receiptsOf(someone, it)).length, 1)
  await someone.leaves()
})

test('the same amount on the same day asks if it is other money', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const it = await invoice(someone, '90.00', await customer(someone, 'Duas Prestações, Lda.'))
  for (const time of [1, 2]) {
    await registers(someone, it)
    await page.getByLabel(it.document_number).fill('50')
    await page.getByLabel('Dinheiro', { exact: true }).check()
    await isPart(someone)
    await summary(someone).getByText('50,00\u00a0€').first().waitFor()
    if (time === 2) {
      await page.getByText('Já tem um recibo').waitFor()
      const same = page.getByLabel('Vi os recibos que já existem, e este é de outro dinheiro')
      await same.waitFor()
      await issue(someone)
      await page.getByText('Marque primeiro o que tem de confirmar.').first().waitFor()
      assert.equal((await receiptsOf(someone, it)).length, 1)
      await same.check()
      // It was about this amount. With another one nobody confirmed anything, also after coming back to the first.
      await page.getByLabel(it.document_number).fill('50,70')
      await isPart(someone)
      await summary(someone).getByText('50,70\u00a0€').first().waitFor()
      assert.equal(await same.count(), 0)
      await page.getByLabel(it.document_number).fill('50,00')
      await isPart(someone)
      assert.equal(await same.isChecked(), false)
      await same.check()
      await summary(someone).getByText('50,00\u00a0€').first().waitFor()
    }
    await issue(someone)
    await someone.title(/^Recibo de teste RG .* emitido$/)
  }
  assert.equal(Number((await reads(someone, it)).outstanding), 10.7)
  await someone.leaves()
})

test('what someone had written is no answer after the same money gets a receipt', async () => {
  const rita = await Someone.signedIn({ size: 'phone' })
  const raul = await Someone.signedIn()
  const { page } = rita
  const it = await invoice(rita, '200.00', await customer(rita, 'Paga Aos Poucos, Lda.'))
  for (const who of [rita, raul]) {
    await registers(who, it)
    await who.page.getByLabel(it.document_number).fill('100')
    await who.page.getByLabel('Transferência ou débito direto').check()
    await isPart(who)
    await summary(who).getByText('100,00\u00a0€').first().waitFor()
  }
  await page.goBack()
  await rita.title(`Documento de teste ${it.document_number}`)
  await issue(raul)
  await raul.title(/^Recibo de teste RG .* emitido$/)
  const amount = page.getByLabel(it.document_number)
  for (const time of ['first', 'again']) {
    // What she wrote would still fit in what is missing. Leaving without saying that she saw it changes nothing.
    await page.goForward()
    await page.getByRole('heading', { name: 'Entretanto, alguma coisa mudou nestes documentos' }).waitFor()
    await page.getByText('com 100,00\u00a0€ deste documento').waitFor()
    assert.equal(await amount.inputValue(), '146,00', time)
    assert.equal(await page.getByLabel('Transferência ou débito direto').isChecked(), false, time)
    if (time === 'first') await page.goBack()
  }
  await rita.looksRight('66-ja-tem-recibo')
  // The question is about the invoice, so beginning again doesn't go around it.
  await page.goBack()
  await page.getByRole('button', { name: 'Registar pagamento' }).click()
  await page.getByRole('heading', { name: 'Entretanto, alguma coisa mudou nestes documentos' }).waitFor()
  await page.getByLabel('Transferência ou débito direto').check()
  await summary(rita).getByText('146,00\u00a0€').first().waitFor()
  await page.waitForTimeout(1_600)
  await issue(rita)
  await page.getByText('Marque primeiro o que tem de confirmar.').first().waitFor()
  assert.equal((await receiptsOf(rita, it)).length, 1)
  await page.getByLabel('Já vi, e este dinheiro ainda não tem recibo.').check()
  await issue(rita)
  await rita.title(/^Recibo de teste RG .* emitido$/)
  assert.equal(Number((await reads(rita, it)).outstanding), 0)
  await raul.leaves()
  await rita.leaves()
})

test('while nobody knows if a receipt went out, what someone else registers is shown without saying that it did not', async () => {
  const rita = await Someone.signedIn({ size: 'phone' })
  const raul = await Someone.signedIn()
  const { page } = rita
  const it = await invoice(rita, '200.00', await customer(rita, 'Rede E Colega, Lda.'))
  await registers(rita, it)
  await page.getByLabel(it.document_number).fill('100')
  await page.getByLabel('Dinheiro', { exact: true }).check()
  await isPart(rita)
  await summary(rita).getByText('146,00\u00a0€').first().waitFor()
  // The request never gets there, and she can't know it.
  await page.route('**/issue', (route) => route.abort())
  await page.route('**/receipts/*', (route) => route.abort())
  await issue(rita)
  const nobodyKnows = page.getByRole('heading', { level: 1, name: 'Não sabemos se o recibo foi emitido' })
  await nobodyKnows.waitFor({ timeout: 25_000 })
  const other = await raul.pays([it], '40.00')
  await page.unroute('**/receipts/*')
  await page.unroute('**/issue')
  // She asks again, and the server refuses, because it's no longer what she saw.
  await page.waitForTimeout(1_600)
  await page.getByRole('button', { name: 'Emitir', exact: true }).click()
  await page.getByRole('heading', { name: CHANGED }).waitFor()
  await part(rita, it).getByRole('link', { name: other.document_number }).waitFor()
  assert.equal(await nobodyKnows.count(), 1)
  assert.equal(await page.getByText('Nada foi emitido').count(), 0)
  assert.equal((await receiptsOf(rita, it)).length, 1)
  await rita.looksRight('75-nao-sabemos-e-mudou')
  await part(rita, it).getByLabel(SEEN).check()
  await isPart(rita)
  await page.waitForTimeout(1_600)
  await page.getByRole('button', { name: 'Emitir', exact: true }).click()
  await rita.title(/^Recibo de teste RG .* emitido$/)
  assert.equal((await receiptsOf(rita, it)).length, 2)
  await raul.leaves()
  await rita.leaves()
})

test('while nobody knows if a receipt was cancelled, nothing on the page says that it was not', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const it = await invoice(someone, '35.00', await customer(someone, 'Anular Sem Rede, Lda.'))
  const receipt = await someone.pays([it])
  await someone.goes(`${home(someone)}/recibos/${receipt.id}/anular?porque=nao-chegou`)
  await page.getByRole('button', { name: 'O dinheiro não chegou' }).click()
  // Someone takes the original while they read, so the server cancels nothing, and says it.
  assert.equal((await someone.ask('POST', `${someone.company}/receipts/${receipt.id}/pdf`)).status, 200)
  const button = page.getByRole('button', { name: `Anular ${receipt.document_number}` })
  await page.waitForTimeout(1_600)
  await button.click()
  const wasRefused = page.getByRole('heading', { name: 'O original foi descarregado entretanto' })
  await wasRefused.waitFor()
  await page.getByLabel('Já o devolveu ou apagou').check()
  await someone.loses('**/cancel', 9)
  const one = /receipts\/[0-9a-f-]+$/
  await page.route(one, (route) => route.abort())
  await page.waitForTimeout(1_600)
  await button.click()
  await page.getByRole('heading', { level: 1, name: 'Não sabemos se ficou anulado' }).waitFor({ timeout: 30_000 })
  assert.equal(await wasRefused.count(), 0)
  await page.unroute(one)
  await page.unroute('**/cancel')
  await page.waitForTimeout(1_600)
  await button.click()
  await someone.title(`Recibo de teste ${receipt.document_number}`)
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
  { code: 'company_unavailable', own: 'Depois de resolvido, carregue outra vez em «' },
]) {
  test(`after a lost answer, a refusal says nothing of the receipt that was asked for before it, nor of cancelling it: ${code}`, async () => {
    const someone = await Someone.signedIn()
    const { page } = someone
    const loses = async (path: string) => {
      let asked = 0
      await page.route(path, async (route) => {
        asked += 1
        if (asked > 1) return route.fulfill(refusal(code))
        await route.fetch()
        await route.abort()
      })
      await page.route(/\/receipts\/[0-9a-f-]+$/, (route) => route.abort())
    }
    const it = await invoice(someone, '45.00', await customer(someone, `Recusa ${code}, Lda.`))
    await registers(someone, it)
    await page.getByLabel('Dinheiro', { exact: true }).check()
    await summary(someone).getByText('55,35\u00a0€').first().waitFor()
    await loses('**/issue')
    await issue(someone)
    await page.getByRole('heading', { level: 1, name: 'Não sabemos se o recibo foi emitido' }).waitFor({ timeout: 30_000 })
    await page.getByText(own).waitFor()
    assert.deepEqual(await saidOf(someone), [])
    await someone.looksRight(`68-recibo-${code}`)
    await page.unrouteAll()
    const [receipt, ...others] = await receiptsOf(someone, it)
    assert.ok(receipt && others.length === 0)

    await someone.goes(`${home(someone)}/recibos/${receipt.id}/anular?porque=nao-chegou`)
    await page.getByRole('button', { name: 'O dinheiro não chegou' }).click()
    await page.waitForTimeout(1_600)
    await loses('**/cancel')
    const button = page.getByRole('button', { name: `Anular ${receipt.document_number}` })
    await button.click()
    await page.getByRole('heading', { level: 1, name: 'Não sabemos se ficou anulado' }).waitFor({ timeout: 30_000 })
    await page.getByText(own).waitFor()
    assert.deepEqual(await saidOf(someone), [])
    await page.unrouteAll()
    await page.waitForTimeout(1_600)
    await button.click()
    await someone.title(`Recibo de teste ${receipt.document_number}`)
    await someone.leaves()
  })
}

test('whoever loads the page again before the receipt is out hears that it may be, and gets there by themselves', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const it = await invoice(someone, '46.00', await customer(someone, 'Recarregar, Lda.'))
  await registers(someone, it)
  await page.getByLabel('Dinheiro', { exact: true }).check()
  await summary(someone).getByText('56,58\u00a0€').first().waitFor()
  let sent: object | null = null
  await page.route('**/issue', (route) => {
    sent = route.request().postDataJSON() as object
  }, { times: 1 })
  const leaves = page.waitForRequest('**/issue')
  await issue(someone)
  const receipt = /receipts\/([^/]+)\/issue/.exec((await leaves).url())?.[1] ?? assert.fail('no receipt')
  // It can't even be read, and nobody says what came of it.
  await page.route(/\/documents\/[^/]+$/, (route) => route.fulfill(refusal('try_again')))
  await page.reload()
  await page.getByText('Se já carregou em «Emitir», o recibo pode ter saído: não registe este pagamento noutra página.').waitFor()
  assert.deepEqual(await saidOf(someone), [])
  await page.unroute(/\/documents\/[^/]+$/)
  await page.getByRole('button', { name: 'Tentar outra vez' }).click()
  await page.getByText('Alguém já carregou em «Emitir» neste recibo. Pode estar a sair agora.').waitFor()
  assert.deepEqual(await saidOf(someone), [])
  await someone.looksRight('68-recibo-pode-estar-a-sair')
  assert.equal((await someone.ask('POST', `${someone.company}/receipts/${receipt}/issue`, sent ?? assert.fail('nothing was asked'))).status, 200)
  await someone.title(/^Recibo de teste RG/)
  assert.equal((await receiptsOf(someone, it)).length, 1)
  await someone.leaves()
})

test('without reading the receipts again, nobody is told that the ones on the page are all of them', async () => {
  const rita = await Someone.signedIn()
  const raul = await Someone.signedIn()
  const { page } = rita
  const it = await invoice(rita, '200.00', await customer(rita, 'Lista Antiga, Lda.'))
  await raul.pays([it], '10.00')
  await registers(rita, it)
  const mine = part(rita, it)
  await mine.getByRole('heading', { name: 'Já tem um recibo' }).waitFor()
  await page.getByLabel(it.document_number, { exact: true }).fill('50')
  await page.getByLabel('Dinheiro', { exact: true }).check()
  await isPart(rita)
  await summary(rita).getByText('50,00\u00a0€').first().waitFor()
  const second = await raul.pays([it], '20.00')
  await page.route('**/receipts?*', (route) => route.abort())
  await page.getByLabel('Quando recebeu?').fill('28/12/2026')
  const unsure = mine.getByText('Não conseguimos confirmar se já há outros. Tente outra vez, em baixo.')
  await unsure.waitFor()
  assert.equal(await mine.getByRole('heading', { name: 'Já tem um recibo' }).count(), 0)
  assert.equal(await mine.getByText('Falta recibo de').count(), 0)
  // Writing says nothing of what the server has.
  for (const written of ['', '5', '50']) {
    await page.getByLabel(it.document_number, { exact: true }).fill(written)
    await page.waitForTimeout(400)
    assert.deepEqual([await unsure.count(), await mine.getByRole('heading', { name: 'Já tem um recibo' }).count()], [1, 0], `with «${written}»`)
  }
  await rita.looksRight('76-recibos-por-confirmar')
  await issue(rita)
  await page.waitForTimeout(500)
  assert.equal((await reads(rita, it)).outstanding, '216.00')
  await page.unroute('**/receipts?*')
  await page.getByRole('button', { name: 'Tentar outra vez' }).click()
  await mine.getByRole('heading', { name: 'Já tem 2 recibos' }).waitFor()
  await mine.getByRole('link', { name: second.document_number }).waitFor()
  assert.equal(await unsure.count(), 0)
  assert.equal(await mine.getByLabel(SEEN).isChecked(), false)
  await raul.leaves()
  await rita.leaves()
})

test('adding an invoice asks only about that one, and the others are looked at once, before it goes out', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const who = await customer(someone, 'Muitas Em Aberto, Lda.')
  const plain = await invoice(someone, '10.00', who)
  const others: { it: Document; receipt: Receipt }[] = []
  for (let i = 0; i < 24; i += 1) {
    const it = await invoice(someone, '30.00', who)
    others.push({ it, receipt: await someone.pays([it], '5.00') })
  }
  const asked: string[] = []
  page.on('request', (request) => void (request.url().includes('/app/companies/') && asked.push(new URL(request.url()).pathname.replace(/.*\/companies\/[^/]+\//, '') + new URL(request.url()).search)))
  const since = async (act: () => Promise<void>) => {
    asked.length = 0
    await act()
    await page.waitForTimeout(700)
    return [...asked]
  }
  await opens(someone, plain)
  const onOpening = await since(async () => {
    await page.getByRole('button', { name: 'Registar pagamento' }).click()
    await someone.title('Registar pagamento')
  })
  assert.ok(onOpening.length <= 6, `opening: ${onOpening.length}, ${onOpening.join(' ')}`)
  await page.getByLabel('Dinheiro', { exact: true }).check()
  const [second, third] = others.slice(-2) as [(typeof others)[number], (typeof others)[number]]
  for (const { it, receipt } of [second, third]) {
    const onAdding = await since(async () => {
      await page.getByLabel(new RegExp(`^${it.document_number}, com `)).check()
      await part(someone, it).getByRole('link', { name: receipt.document_number }).waitFor()
    })
    const ofReceipts = onAdding.filter((url) => url.startsWith('receipts?'))
    assert.deepEqual([ofReceipts.length, ofReceipts[0]?.includes(it.id)], [1, true], ofReceipts.join(' '))
    // With the one that adds it up.
    assert.ok(onAdding.length <= 3, `adding: ${onAdding.length}, ${onAdding.join(' ')}`)
  }
  await summary(someone).getByText('76,10\u00a0€').first().waitFor()
  const onIssuing = await since(async () => {
    await issue(someone)
    await someone.title(/^Recibo de teste RG .* emitido$/)
  })
  const again = onIssuing.filter((url) => url.startsWith('receipts?document_id'))
  assert.equal(new Set(again).size, again.length, 'the same one twice')
  assert.ok([plain, second.it, third.it].every(({ id }) => again.some((url) => url.includes(id))), again.join(' '))
  await someone.leaves()
})

test('adding an invoice takes nothing away from what the others already show', async () => {
  const someone = await Someone.signedIn({ size: 'phone' })
  const { page } = someone
  const who = await customer(someone, 'Uma De Cada Vez, Lda.')
  const [it, other] = [await invoice(someone, '200.00', who), await invoice(someone, '80.00', who)]
  const first = await someone.pays([it], '100.00')
  const second = await someone.pays([other], '30.00')
  await registers(someone, it)
  await page.getByLabel(it.document_number, { exact: true }).fill('100')
  await page.getByLabel('Dinheiro', { exact: true }).check()
  await isPart(someone)
  const box = part(someone, it).getByRole('checkbox', { name: OTHER_MONEY })
  await box.check()
  await summary(someone).getByText('100,00\u00a0€').first().waitFor()
  let arrives = () => {}
  const held = new Promise<void>((resolve) => { arrives = resolve })
  await page.route(`**/receipts?*${other.id}*`, async (route) => {
    await held
    await route.continue()
  })
  await page.getByLabel(new RegExp(`^${other.document_number}, com `)).check()
  await part(someone, other).getByText('A ver quais são…').waitFor()
  await page.waitForTimeout(600)
  // The first one is as it was, with what was said about it.
  assert.deepEqual([await box.isChecked(), await part(someone, it).getByRole('link', { name: first.document_number }).count()], [true, 1])
  const before = await part(someone, other).boundingBox()
  arrives()
  await part(someone, other).getByRole('link', { name: second.document_number }).waitFor()
  assert.equal(await box.isChecked(), true)
  // Its receipts take the room that was already kept for them, and nothing moves under the finger.
  const now = await part(someone, other).boundingBox()
  assert.ok(before && now && Math.abs(now.height - before.height) <= 24, `${before?.height} and ${now?.height}`)
  await someone.leaves()
})

test('an invoice whose receipt may be out opens that one, and never another', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const it = await invoice(someone, '50.00')
  await registers(someone, it)
  await page.getByLabel(it.document_number).fill('20')
  await page.getByLabel('Transferência ou débito direto').check()
  // A final consumer keeps no tax, so nobody asks.
  assert.equal(await page.getByText('O cliente descontou-lhe imposto').count(), 0)
  await summary(someone).getByText('20,00\u00a0€').first().waitFor()
  const held: Route[] = []
  await page.route('**/issue', (route) => void held.push(route))
  await page.waitForTimeout(1_600)
  await issue(someone)
  await page.waitForTimeout(300)
  await page.goBack()
  await someone.title(`Documento de teste ${it.document_number}`)
  await page.getByRole('heading', { name: 'Ainda estamos a emitir o recibo' }).waitFor()
  await page.getByRole('button', { name: 'Registar pagamento' }).click()
  await someone.title('Ainda estamos a emitir o recibo')
  assert.equal(await page.getByRole('button', { name: /^Emitir/ }).count(), 0)
  await someone.looksRight('67-recibo-a-caminho')
  await held[0]!.abort()
  // Now nobody knows, and it's this same one that can be asked for again.
  await someone.title('Não sabemos se o recibo foi emitido')
  await page.getByRole('link', { name: 'Atelier Modelo, Lda.' }).click()
  await someone.title('Rascunhos')
  // Inside the page, because loading it again would forget everything.
  await page.evaluate((to) => {
    history.pushState({}, '', to)
    dispatchEvent(new PopStateEvent('popstate'))
  }, `${home(someone)}/documentos/${it.id}`)
  await page.getByRole('heading', { name: 'Não sabemos se o recibo foi emitido' }).waitFor()
  await page.getByRole('button', { name: 'Registar pagamento' }).click()
  await someone.title('Não sabemos se o recibo foi emitido')
  assert.equal(await page.getByLabel(it.document_number).inputValue(), '20')
  await page.unroute('**/issue')
  await page.waitForTimeout(1_600)
  await page.getByRole('button', { name: /^Emitir/ }).click()
  await someone.title(/^Recibo de teste RG .* emitido$/)
  assert.equal((await receiptsOf(someone, it)).length, 1)
  assert.equal(held.length, 1)
  await someone.leaves()
})

test('money that someone else registers meanwhile is never taken in silence', async () => {
  const rita = await Someone.signedIn()
  const raul = await Someone.signedIn()
  const { page } = rita
  const who = await customer(rita, 'Dois Ao Balcão, Lda.')
  const [it, other] = [await invoice(rita, '300.00', who), await invoice(rita, '50.00', who)]
  await registers(rita, it)
  await page.getByLabel(it.document_number, { exact: true }).fill('100')
  await page.getByLabel('Transferência ou débito direto').check()
  await isPart(rita)
  await summary(rita).getByText('269,00\u00a0€').waitFor()
  await registers(raul, it)
  await raul.page.getByLabel(it.document_number, { exact: true }).fill('100')
  await raul.page.getByLabel('Dinheiro', { exact: true }).check()
  await isPart(raul)
  await summary(raul).getByText('100,00\u00a0€').first().waitFor()
  await issue(raul)
  await raul.title(/^Recibo de teste RG .* emitido$/)
  // Another day is enough for the page to ask the server again, and now it knows something else.
  const day = page.getByLabel('Quando recebeu?')
  await day.fill('28/12/2026')
  await page.getByRole('heading', { name: 'Entretanto, alguma coisa mudou nestes documentos' }).waitFor()
  await page.getByText('com 100,00\u00a0€ deste documento').waitFor()
  await page.getByText('Falta recibo de 269,00\u00a0€.').waitFor()
  // With the question answered, only the box is missing.
  await isPart(rita)
  await summary(rita).getByText('169,00\u00a0€').waitFor()
  await page.waitForTimeout(1_600)
  await issue(rita)
  await page.getByText('Marque primeiro o que tem de confirmar.').first().waitFor()
  assert.equal((await receiptsOf(rita, it)).length, 1)
  await rita.looksRight('69-mudou-ao-escrever')

  // The same for one that she adds after someone else received it.
  await registers(raul, other)
  await raul.page.getByLabel(other.document_number, { exact: true }).fill('20')
  await raul.page.getByLabel('Dinheiro', { exact: true }).check()
  await isPart(raul)
  await summary(raul).getByText('20,00\u00a0€').first().waitFor()
  await issue(raul)
  await raul.title(/^Recibo de teste RG .* emitido$/)
  await part(rita, it).getByLabel(SEEN).check()
  await page.getByLabel(`${other.document_number}, com 61,50\u00a0€ sem recibo`).check()
  await page.getByLabel(`${other.document_number}, com 41,50\u00a0€ sem recibo`).waitFor()
  // What there is of that one, and next to it. What she said about the first is still true.
  await part(rita, other).getByText('com 20,00\u00a0€ deste documento').waitFor()
  assert.equal(await part(rita, other).getByLabel(SEEN).isChecked(), false)
  assert.equal(await part(rita, it).getByLabel(SEEN).isChecked(), true)
  await issue(rita)
  await page.waitForTimeout(500)
  assert.equal((await receiptsOf(rita, other)).length, 1)
  // Once she says it, it goes out, and only what she wrote.
  await page.getByLabel(`${other.document_number}, com 41,50\u00a0€ sem recibo`).uncheck()
  await summary(rita).getByText('169,00\u00a0€').waitFor()
  await page.waitForTimeout(1_600)
  await issue(rita)
  await rita.title(/^Recibo de teste RG .* emitido$/)
  assert.equal(Number((await reads(rita, it)).outstanding), 169)
  await raul.leaves()
  await rita.leaves()
})

/** A receipt that is cancelled and made again, with the same amount, by someone else. */
async function makesAgain(someone: Someone, it: Document, receipt: { id: string }): Promise<void> {
  const { original_printed } = (await someone.ask<{ original_printed: boolean }>('GET', `${someone.company}/receipts/${receipt.id}`)).body
  const done = await someone.ask('POST', `${someone.company}/receipts/${receipt.id}/cancel`, { reason: 'Engano', original_printed, original_recovered: original_printed, confirmed: [] })
  assert.equal(done.status, 200, JSON.stringify(done.body))
  await someone.pays([it], '40.00')
}

test('a receipt that was made again with the same amount is news too', async () => {
  const rita = await Someone.signedIn()
  const raul = await Someone.signedIn()
  const { page } = rita
  const who = await customer(rita, 'Refeito Igual, Lda.')
  const [it, other] = [await invoice(rita, '200.00', who), await invoice(rita, '50.00', who)]
  const first = await raul.pays([it], '40.00')
  await registers(rita, it)
  await page.getByLabel(it.document_number, { exact: true }).fill('60')
  await page.getByLabel('Dinheiro', { exact: true }).check()
  await isPart(rita)
  await summary(rita).getByText('146,00\u00a0€').first().waitFor()
  await makesAgain(raul, it, first)
  // What is missing is the same, so nothing shows it until all of them are looked at, before the receipt goes out.
  await page.getByLabel(new RegExp(`^${other.document_number}, com `)).check()
  await summary(rita).getByText('Fica').first().waitFor()
  await page.waitForTimeout(1_600)
  await issue(rita)
  const news = page.getByRole('heading', { name: 'Entretanto, alguma coisa mudou nestes documentos' })
  const seen = page.getByLabel('Já vi, e este dinheiro ainda não tem recibo.')
  await news.waitFor()
  assert.equal((await receiptsOf(rita, other)).length, 0)
  assert.equal(await seen.isChecked(), false)
  await seen.check()
  await summary(rita).getByText('Fica').first().waitFor()
  // The same for whoever left it half written and comes back.
  await page.getByRole('button', { name: 'Voltar' }).click()
  const [again] = (await receiptsOf(rita, it)).filter((one) => !one.is_cancelled)
  await makesAgain(raul, it, again!)
  await page.getByRole('button', { name: 'Registar pagamento' }).click()
  await news.waitFor()
  assert.equal(await seen.isChecked(), false)
  await raul.leaves()
  await rita.leaves()
})

test('what someone registers right before the receipt goes out is seen at once, with what is left now, and asked about once', async () => {
  const rita = await Someone.signedIn()
  const raul = await Someone.signedIn()
  const { page } = rita
  const who = await customer(rita, 'À Última Hora, Lda.')
  const [it, other] = [await invoice(rita, '200.00', who), await invoice(rita, '50.00', who)]
  await registers(rita, it)
  await page.getByLabel(it.document_number, { exact: true }).fill('50')
  await page.getByLabel('Dinheiro', { exact: true }).check()
  await isPart(rita)
  await page.getByLabel(new RegExp(`^${other.document_number}, com `)).check()
  const left = (amount: string) => summary(rita).getByText(`${amount}\u00a0€`).first()
  await left('196,00').waitFor()
  await page.waitForTimeout(1_000)
  await raul.pays([it], '50.00')
  const asked: string[] = []
  page.on('request', (request) => void (request.url().endsWith('/issue') && asked.push(request.url())))
  await page.waitForTimeout(700)
  await issue(rita)
  await page.getByRole('heading', { name: CHANGED }).waitFor()
  // The sum is of what was just read, and nobody has to say that they saw the old one.
  await isPart(rita)
  await left('146,00').waitFor()
  assert.equal(await left('196,00').count(), 0)
  assert.equal(asked.length, 0)
  // Only the one that changed is asked about.
  assert.deepEqual([await part(rita, it).getByRole('checkbox').count(), await part(rita, other).getByRole('checkbox').count()], [1, 0])
  await part(rita, it).getByRole('checkbox').check()
  await page.waitForTimeout(1_600)
  await issue(rita)
  await rita.title(/^Recibo de teste RG .* emitido$/)
  assert.equal(asked.length, 1)
  await raul.leaves()
  await rita.leaves()
})

test('an invoice that is read does not hide that another one could not be', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const who = await customer(someone, 'Uma Falha, Lda.')
  const [it, broken, fine] = [await invoice(someone, '20.00', who), await invoice(someone, '30.00', who), await invoice(someone, '40.00', who)]
  const receipt = await someone.pays([broken], '5.00')
  await someone.pays([fine], '6.00')
  await registers(someone, it)
  await page.getByLabel('Dinheiro', { exact: true }).check()
  const path = new RegExp(`/receipts\\?.*${broken.id}`)
  await page.route(path, (route) => route.abort())
  await page.getByLabel(new RegExp(`^${broken.document_number}, com `)).check()
  const again = page.getByRole('button', { name: 'Tentar outra vez' })
  await again.waitFor()
  await page.getByLabel(new RegExp(`^${fine.document_number}, com `)).check()
  await part(someone, fine).getByRole('link', { name: /^RG / }).waitFor()
  await page.waitForTimeout(500)
  assert.equal(await again.count(), 1)
  await page.unroute(path)
  await again.click()
  await part(someone, broken).getByRole('link', { name: receipt.document_number }).waitFor()
  await again.waitFor({ state: 'detached' })
  await someone.leaves()
})

test('taking an invoice away and adding it again is no news', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const who = await customer(someone, 'Tira E Põe, Lda.')
  const [it, other, last] = [await invoice(someone, '10.00', who), await invoice(someone, '20.00', who), await invoice(someone, '30.00', who)]
  await registers(someone, it)
  await page.getByLabel('Dinheiro', { exact: true }).check()
  const [second, third] = [other, last].map((one) => page.getByLabel(new RegExp(`^${one.document_number}, com `)))
  await second!.check()
  await third!.check()
  await summary(someone).getByText('73,80\u00a0€').first().waitFor()
  await second!.uncheck()
  await summary(someone).getByText('49,20\u00a0€').first().waitFor()
  await second!.check()
  await summary(someone).getByText('73,80\u00a0€').first().waitFor()
  assert.equal(await page.getByRole('heading', { name: 'Entretanto, alguma coisa mudou nestes documentos' }).count(), 0)
  await issue(someone)
  await someone.title(/^Recibo de teste RG .* emitido$/)
  await someone.leaves()
})

test('what someone else received all of goes away, and it is said', async () => {
  const rita = await Someone.signedIn()
  const raul = await Someone.signedIn()
  const { page } = rita
  const who = await customer(rita, 'Já Recebido, Lda.')
  const [it, other] = [await invoice(rita, '30.00', who), await invoice(rita, '60.00', who)]
  const when = page.getByLabel('Quando recebeu?')
  await registers(rita, it)
  await page.getByLabel(new RegExp(`^${other.document_number}, com `)).check()
  await page.getByLabel('Transferência ou débito direto').check()
  await summary(rita).getByText('110,70\u00a0€').first().waitFor()
  const first = await raul.pays([other])
  // The other one can't be received any more. It would stay here without a field, and without a way to take it out.
  await when.fill('28/12/2026')
  await page.getByText(`${other.document_number} já não está à espera de recibo, e saiu daqui.`).waitFor()
  await page.getByText(`Recibos que ${other.document_number} já tem:`).waitFor()
  await page.getByRole('link', { name: first.document_number }).waitFor()
  assert.equal(await page.getByLabel(other.document_number, { exact: true }).count(), 0)
  await summary(rita).getByText('36,90\u00a0€').first().waitFor()
  assert.equal(await page.getByLabel(it.document_number, { exact: true }).inputValue(), '36,90')
  await rita.looksRight('72-um-ja-recebido')
  // And now this one. There is nothing left to write down.
  const receipt = await raul.pays([it])
  await when.fill('27/12/2026')
  await page.getByText('Entretanto, alguém registou o que faltava ou anulou o documento.').waitFor()
  await page.getByText('Neste documento, nada está à espera de recibo.').waitFor()
  await page.getByRole('link', { name: receipt.document_number }).waitFor()
  assert.equal(await page.getByRole('button', { name: 'Emitir recibo' }).count(), 0)
  assert.equal((await receiptsOf(rita, it)).length, 1)
  await rita.looksRight('73-ja-recebido')
  await raul.leaves()
  await rita.leaves()
})

test('every receipt of an invoice shows, however many pages they take', async () => {
  const someone = await Someone.signedIn({ size: 'phone' })
  const { page } = someone
  const it = await invoice(someone, '300.00', await customer(someone, 'Muitas Prestações, Lda.'))
  const receipts = []
  for (const amount of ['10.00', '20.00', '30.00']) receipts.push(await someone.pays([it], amount))
  // Two hundred of them would take minutes to make, and a page of one asks for the next one in the same way.
  const pages: string[] = []
  await page.route('**/receipts?*', (route) => {
    const url = route.request().url().replace('limit=200', 'limit=1')
    if (url.includes('limit=1&') || url.endsWith('limit=1')) pages.push(url)
    return route.continue({ url })
  })
  await registers(someone, it)
  const mine = part(someone, it)
  await mine.getByRole('heading', { name: 'Já tem 3 recibos' }).waitFor()
  for (const { document_number } of receipts) await mine.getByRole('link', { name: document_number, exact: true }).waitFor()
  assert.ok(pages.length >= 3, `${pages.length} pages`)
  await someone.looksRight('74-varios-recibos')
  await page.getByLabel(it.document_number, { exact: true }).fill('10')
  await mine.getByRole('checkbox', { name: OTHER_MONEY }).waitFor()
  await someone.leaves()
})

/** What the page began with, one that was added, and one that went away and came back. The rule is of the document, not of how it got there. */
for (const how of ['from the start', 'added', 'back again'] as const) {
  test(`an invoice that already has a receipt shows it, and asks if it is the same money: ${how}`, async () => {
    const someone = await Someone.signedIn({ size: how === 'added' ? 'phone' : 'desk' })
    const { page } = someone
    const who = await customer(someone, `Segunda Prestação ${how}, Lda.`)
    const [it, plain] = [await invoice(someone, '200.00', who), await invoice(someone, '10.00', who)]
    const first = await someone.pays([it], '100.00')
    await registers(someone, how === 'from the start' ? it : plain)
    const box = page.getByLabel(new RegExp(`^${it.document_number}, com `))
    if (how !== 'from the start') await box.check()
    const mine = part(someone, it)
    // With another amount it shows, with its day and its amount, and there is nothing to answer.
    await mine.getByRole('heading', { name: 'Já tem um recibo' }).waitFor()
    await mine.getByRole('link', { name: first.document_number }).waitFor()
    await mine.getByText('com 100,00\u00a0€ deste documento').waitFor()
    assert.equal(await mine.getByRole('checkbox', { name: OTHER_MONEY }).count(), 0)
    // The one that has none says nothing.
    if (how !== 'from the start') assert.equal(await part(someone, plain).getByRole('heading').count(), 0)
    const amount = page.getByLabel(it.document_number, { exact: true })
    await amount.fill('100')
    // Another day is not another amount of money.
    await page.getByLabel('Quando recebeu?').fill('28/12/2026')
    await page.getByLabel('Transferência ou débito direto').check()
    await isPart(someone)
    const same = mine.getByRole('checkbox', { name: OTHER_MONEY })
    await same.waitFor()
    if (how === 'back again') {
      await same.check()
      await box.uncheck()
      await box.check()
      await amount.fill('100')
      await isPart(someone)
      await same.waitFor()
      assert.equal(await same.isChecked(), false)
    }
    await summary(someone).getByText(how === 'from the start' ? '100,00\u00a0€' : '112,30\u00a0€').first().waitFor()
    await page.waitForTimeout(1_600)
    await issue(someone)
    await mine.getByText('Marque primeiro o que tem de confirmar.').waitFor()
    assert.equal(await same.evaluate((node) => node === document.activeElement), true)
    assert.equal((await receiptsOf(someone, it)).length, 1)
    // Where the page was left, the bar at the top can cover half of an answer.
    await page.evaluate(() => scrollTo(0, 0))
    await someone.looksRight(`70-ja-tem-recibo-${how.replaceAll(' ', '-')}`)
    await same.check()
    await issue(someone)
    await someone.title(/^Recibo de teste RG .* emitido$/)
    assert.equal((await receiptsOf(someone, it)).length, 2)
    await someone.leaves()
  })
}

test('a way of paying that is taken away leaves its part to be received', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const it = await invoice(someone, '200.00', await customer(someone, 'Duas Maneiras, Lda.'))
  await registers(someone, it)
  await page.getByLabel('Transferência ou débito direto').check()
  await page.getByRole('button', { name: 'Pagou de mais do que uma maneira' }).click()
  const [first, second] = [page.getByRole('region', { name: '1.º pagamento' }), page.getByRole('region', { name: '2.º pagamento' })]
  await first.getByLabel('Quanto, desta maneira?').fill('150')
  await second.getByLabel('Quanto, desta maneira?').fill('96')
  await second.getByLabel('Dinheiro', { exact: true }).check()
  await summary(someone).getByText('246,00\u00a0€').first().waitFor()
  await page.getByRole('button', { name: 'Tirar o 2.º pagamento' }).click()
  // The transfer is still of 150, and the rest is what is missing.
  await isPart(someone)
  await summary(someone).getByText('96,00\u00a0€').waitFor()
  await issue(someone)
  await someone.title(/^Recibo de teste RG .* emitido$/)
  assert.equal(Number((await reads(someone, it)).outstanding), 96)
  await someone.leaves()
})

test('a way of paying that is taken away from two invoices leaves nobody guessing', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const who = await customer(someone, 'Duas E Duas, Lda.')
  const [it, other] = [await invoice(someone, '100.00', who), await invoice(someone, '200.00', who)]
  await registers(someone, it)
  await page.getByLabel(new RegExp(`^${other.document_number}, com `)).check()
  await page.getByLabel('Transferência ou débito direto').check()
  await page.getByRole('button', { name: 'Pagou de mais do que uma maneira' }).click()
  const [first, second] = [page.getByRole('region', { name: '1.º pagamento' }), page.getByRole('region', { name: '2.º pagamento' })]
  await first.getByLabel('Quanto, desta maneira?').fill('300')
  await second.getByLabel('Quanto, desta maneira?').fill('69')
  await second.getByLabel('Dinheiro', { exact: true }).check()
  await summary(someone).getByText('369,00\u00a0€').first().waitFor()
  await page.getByRole('button', { name: 'Tirar o 2.º pagamento' }).click()
  // Nobody said of which invoice those 69 were, so the server says that it doesn't add up, and nothing goes out.
  await page.getByRole('main').getByText('os pagamentos têm de dar o mesmo').waitFor()
  await page.waitForTimeout(1_600)
  await issue(someone)
  await page.waitForTimeout(500)
  assert.equal((await receiptsOf(someone, it)).length, 0)
  // The amount can be erased and written again, and the field stays there.
  const amount = page.getByLabel('Quanto, desta maneira?')
  await amount.fill('')
  assert.equal(await amount.evaluate((field) => field === document.activeElement), true)
  await amount.fill('300')
  await page.getByRole('textbox', { name: other.document_number, exact: true }).fill('177')
  await isPart(someone)
  await summary(someone).getByText('69,00\u00a0€').waitFor()
  await issue(someone)
  await someone.title(/^Recibo de teste RG .* emitido$/)
  assert.deepEqual([Number((await reads(someone, it)).outstanding), Number((await reads(someone, other)).outstanding)], [0, 69])
  await someone.leaves()
})

test('with two invoices, someone says of which one the tax was', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const who = await customer(someone, 'Retém Uma, Lda.')
  const [it, other] = [await invoice(someone, '100.00', who), await invoice(someone, '200.00', who)]
  await registers(someone, it)
  await page.getByLabel(new RegExp(`^${other.document_number}, com `)).check()
  await page.getByLabel('Transferência ou débito direto').check()
  await page.getByRole('textbox', { name: it.document_number, exact: true }).fill('123')
  await page.getByRole('textbox', { name: other.document_number, exact: true }).fill('196')
  await isTax(someone)
  await page.getByLabel('Quanto ficou retido?').fill('50')
  await page.getByRole('combobox', { name: 'Porquê?' }).click()
  await page.getByRole('option', { name: 'Cargo nos órgãos sociais de outra empresa' }).click()
  // Nobody said it, so nothing is chosen, and nothing goes out.
  const which = page.getByRole('group', { name: 'De que documento?' })
  assert.equal(await which.getByRole('radio', { checked: true }).count(), 0)
  await page.waitForTimeout(1_600)
  await issue(someone)
  await page.getByText('Escolha uma resposta.').waitFor()
  assert.equal((await receiptsOf(someone, it)).length + (await receiptsOf(someone, other)).length, 0)
  await which.getByLabel(other.document_number).check()
  await summary(someone).getByText('IRC retido').waitFor()
  // The tax was of that one, and all of the money of the other came in, so without it there is nothing to ask.
  const also = page.getByLabel(new RegExp(`^${other.document_number}, com `))
  await also.uncheck()
  await page.getByText('Entrou menos do que falta').waitFor({ state: 'detached' })
  await summary(someone).getByText('123,00\u00a0€').first().waitFor()
  assert.equal(await summary(someone).getByText('IRC retido').count(), 0)
  // When it comes back nobody said how much was kept of it, so it's asked again.
  await also.check()
  await page.getByRole('textbox', { name: other.document_number, exact: true }).fill('196')
  await isTax(someone)
  assert.equal(await page.getByLabel('Quanto ficou retido?').inputValue(), '')
  assert.equal(await which.getByRole('radio', { checked: true }).count(), 0)
  await which.getByLabel(other.document_number).check()
  await page.waitForTimeout(1_600)
  await issue(someone)
  // The cursor goes to what is missing, and what is wrong stays there to be read.
  await page.locator('[aria-invalid=true]:focus').waitFor()
  await page.getByText('Falta preencher.').first().waitFor()
  assert.equal((await receiptsOf(someone, it)).length, 0)
  await page.getByLabel('Quanto ficou retido?').fill('50')
  await page.getByRole('combobox', { name: 'Porquê?' }).click()
  await page.getByRole('option', { name: 'Cargo nos órgãos sociais de outra empresa' }).click()
  await summary(someone).getByText('IRC retido').waitFor()
  await issue(someone)
  await someone.title(/^Recibo de teste RG .* emitido$/)
  assert.deepEqual([Number((await reads(someone, it)).outstanding), Number((await reads(someone, other)).outstanding)], [0, 0])
  // The customer can ask whoever issued it how much was withheld of each invoice.
  await page.locator('.sums dt', { hasText: `IRC retido na ${other.document_number}` }).waitFor()
  await someone.looksRight('91-retencao-de-cada-fatura')
  await page.locator('.sums').getByRole('link', { name: other.document_number }).click()
  await someone.title(`Documento de teste ${other.document_number}`)
  await someone.leaves()
})

test('stamp duty is chosen by words, or by the code of another item, and the receipt says which', async () => {
  const someone = await Someone.signedIn({ size: 'phone' })
  const { page } = someone
  const who = await customer(someone, 'Seguradora Exemplo, S. A.')
  const chooses = async (option: string) => {
    await page.getByRole('combobox', { name: 'Porquê?' }).click()
    await page.getByRole('option', { name: option }).click()
  }
  const starts = async () => {
    const it = await invoice(someone, '100.00', who)
    await registers(someone, it)
    await page.getByLabel('Transferência ou débito direto').check()
    await page.getByLabel(it.document_number, { exact: true }).fill('121')
    await isTax(someone)
    await page.getByLabel('Quanto ficou retido?').fill('2')
    return it
  }
  const it = await starts()
  await chooses('Comissões de mediação de seguros, menos Vida (verba 22.2)')
  await summary(someone).getByText('Imposto do selo retido verba 22.2').waitFor()
  assert.equal(await page.getByLabel('Código da verba').count(), 0)
  await someone.looksRight('70-selo')
  await issue(someone)
  await someone.title(/^Recibo de teste RG .* emitido$/)
  await page.getByText('Imposto do selo retido verba 22.2').waitFor()
  const [receipt] = await receiptsOf(someone, it)
  const { body } = await someone.ask<Receipt>('GET', `${someone.company}/receipts/${receipt?.id}`)
  assert.deepEqual(body.withholdings.map(({ kind, description }) => [kind, description]), [['IS', '22.2']])

  // Another one is only its number, and the server says when it isn't one.
  await starts()
  await chooses('Outra verba do imposto do selo')
  const item = page.getByLabel('Código da verba')
  await item.fill('Artigo 7.º do Código do Selo')
  await item.press('Tab')
  await page.getByText('Isto não é o código de uma verba. Escreva só o número dela, com pontos, como 22.2.').waitFor()
  await someone.looksRight('70-selo-outra-verba')
  await issue(someone)
  await someone.title('Registar pagamento')
  await item.fill('17,3,4')
  await summary(someone).getByText('Imposto do selo retido verba 17.3.4').waitFor()
  await issue(someone)
  await someone.title(/^Recibo de teste RG .* emitido$/)
  await page.getByText('Imposto do selo retido verba 17.3.4').waitFor()
  await someone.leaves()
})

test('the two rents are told apart, and an amount of another reason is said', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const it = await invoice(someone, '100.00', await customer(someone, 'Arrenda, Lda.'))
  await registers(someone, it)
  await page.getByLabel('Transferência ou débito direto').check()
  await page.getByLabel(it.document_number).fill('98')
  await isTax(someone)
  await page.getByLabel('Quanto ficou retido?').fill('25')
  const law = page.getByRole('combobox', { name: 'Porquê?' })
  await law.click()
  await page.getByRole('option', { name: /^Renda de um imóvel/ }).first().click()
  const first = await law.innerText()
  await summary(someone).getByText('IRC retido').waitFor()
  // The amount was written before there was any reason, so there is nothing to say yet.
  const said = page.getByText('Este valor foi escrito com outra razão. Confirme se é mesmo o que ficou retido por esta.')
  assert.equal(await said.count(), 0)
  // From the first one to another, it's still the amount of the first.
  await law.click()
  await page.getByRole('option', { name: /^Renda de um imóvel/ }).last().click()
  assert.notEqual(await law.innerText(), first)
  await said.waitFor()
  // It can be the same amount all the same, and then they only say so.
  await page.getByRole('button', { name: 'O valor é este' }).click()
  await said.waitFor({ state: 'detached' })
  await law.click()
  await page.getByRole('option', { name: /^Renda de um imóvel/ }).first().click()
  await said.waitFor()
  await page.getByLabel('Quanto ficou retido?').fill('24')
  await said.waitFor({ state: 'detached' })
  await someone.leaves()
})

test('a mistake that shows up while someone presses the button does not move it away', async () => {
  const someone = await Someone.signedIn({ size: 'phone' })
  const { page } = someone
  const it = await invoice(someone, '100.00', await customer(someone, 'Carrega Logo, Lda.'))
  await registers(someone, it)
  await page.getByLabel('Dinheiro', { exact: true }).check()
  await page.getByLabel(it.document_number).fill('98')
  await isTax(someone)
  const button = page.getByRole('button', { name: 'Emitir recibo de teste' })
  await button.scrollIntoViewIfNeeded()
  const amount = page.getByLabel('Quanto ficou retido?')
  await amount.evaluate((field) => field.focus({ preventScroll: true }))
  await page.keyboard.type('25,5x')
  const { x, y } = (await button.boundingBox())!
  // Close to the top of it, where a line more above is enough to miss it.
  await page.mouse.move(x + 20, y + 4)
  await page.mouse.down()
  await page.waitForTimeout(150)
  // It shrinks a little while it's pressed, which is less than a pixel or two.
  assert.ok(Math.abs((await button.boundingBox())!.y - y) < 2)
  await page.mouse.up()
  await page.getByText('Não percebemos este número.').waitFor()
  await page.locator('[aria-invalid=true]:focus').waitFor()
  await someone.leaves()
})

test('less than the invoice asks if the rest was tax, and nothing goes out without an answer', async () => {
  const someone = await Someone.signedIn({ size: 'phone' })
  const { page } = someone
  const it = await invoice(someone, '1000.00', await customer(someone, 'Recebi Menos, Lda.'))
  await registers(someone, it)
  await page.getByLabel('Outra, como MB WAY').check()
  const question = page.getByRole('group', { name: 'Entrou menos do que falta. O cliente descontou-lhe imposto (retenção na fonte)?' })
  const amount = page.getByLabel(it.document_number)
  assert.equal(await question.count(), 0)
  // While they write it, nothing comes up under their finger.
  await amount.fill('')
  await amount.pressSequentially('1000', { delay: 60 })
  assert.equal(await question.count(), 0)
  await amount.press('Tab')
  await question.waitFor()
  assert.equal(await question.getByRole('radio', { checked: true }).count(), 0)
  await issue(someone)
  await question.getByText('Escolha uma resposta.').waitFor()
  await page.waitForTimeout(300)
  assert.equal(await page.evaluate(() => document.activeElement?.closest('fieldset')?.querySelector('legend')?.textContent), 'Entrou menos do que falta. O cliente descontou-lhe imposto (retenção na fonte)?')
  assert.equal((await receiptsOf(someone, it)).length, 0)
  await someone.looksRight('71-recebi-menos')
  // With all of it, there is nothing to answer.
  await amount.fill('1230')
  await amount.press('Tab')
  await question.waitFor({ state: 'detached' })
  await amount.fill('1000')
  await amount.press('Tab')
  await isPart(someone)
  await summary(someone).getByText('230,00\u00a0€').first().waitFor()
  await issue(someone)
  await someone.title(/^Recibo de teste RG .* emitido$/)
  assert.equal(Number((await reads(someone, it)).outstanding), 230)
  const [listed] = await receiptsOf(someone, it)
  const { body: receipt } = await someone.ask<Receipt>('GET', `${someone.company}/receipts/${listed?.id}`)
  assert.deepEqual(receipt.payments.map(({ mechanism }) => mechanism), ['OU'])
  await someone.leaves()
})

test('what someone said about one amount is not said of another one', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const who = await customer(someone, 'Mudou De Conta, Lda.')
  const [it, other] = [await invoice(someone, '1000.00', who), await invoice(someone, '500.00', who)]
  await registers(someone, it)
  await page.getByLabel('Transferência ou débito direto').check()
  const question = page.getByRole('group', { name: 'Entrou menos do que falta. O cliente descontou-lhe imposto (retenção na fonte)?' })
  const answered = question.getByRole('radio', { checked: true })
  const amount = page.getByRole('textbox', { name: it.document_number, exact: true })
  const box = page.getByLabel(new RegExp(`^${other.document_number}, com `))
  // It was about the other one, which goes away.
  await box.check()
  await page.getByRole('textbox', { name: other.document_number, exact: true }).fill('500')
  await isPart(someone)
  await box.uncheck()
  await question.waitFor({ state: 'detached' })
  await amount.fill('980')
  await amount.press('Tab')
  await question.waitFor()
  assert.equal(await answered.count(), 0)
  await issue(someone)
  await question.getByText('Escolha uma resposta.').waitFor()
  assert.equal((await receiptsOf(someone, it)).length, 0)
  // The same with another amount of the same one. While they write it, the question stays where it is.
  await isPart(someone)
  await amount.fill('')
  await amount.pressSequentially('970', { delay: 60 })
  assert.equal(await question.count(), 1)
  await amount.press('Tab')
  assert.equal(await answered.count(), 0)
  // One that comes with all of its money isn't what they were asked about.
  await isPart(someone)
  await box.check()
  await summary(someone).getByText('585,00\u00a0€').first().waitFor()
  assert.equal(await answered.count(), 1)
  await issue(someone)
  await someone.title(/^Recibo de teste RG .* emitido$/)
  assert.deepEqual([Number((await reads(someone, it)).outstanding), Number((await reads(someone, other)).outstanding)], [260, 0])
  await someone.leaves()
})

/** With the mouse, with something that presses without taking the cursor from where it was, such as a screen reader, and with the key. */
for (const how of ['the mouse', 'the cursor still there', 'Enter'] as const) {
  test(`what someone was still writing changes nothing behind them: pressed with ${how}`, async () => {
    const someone = await Someone.signedIn({ size: 'phone' })
    const { page } = someone
    const it = await invoice(someone, '1000.00', await customer(someone, `Escreve E Carrega ${how.length}, Lda.`))
    await registers(someone, it)
    await page.getByLabel('Transferência ou débito direto').check()
    const amount = page.getByLabel(it.document_number)
    await amount.fill('980')
    await isTax(someone)
    await page.getByLabel('Quanto ficou retido?').fill('250')
    await page.getByRole('combobox', { name: 'Porquê?' }).click()
    await page.getByRole('option', { name: 'Cargo nos órgãos sociais de outra empresa' }).click()
    await summary(someone).getByText('IRC retido').waitFor()
    const asked: string[] = []
    page.on('request', (request) => void (request.url().endsWith('/issue') && asked.push(request.postData() ?? '')))
    const button = page.getByRole('button', { name: ISSUE })
    // They write that it all came in, and what they said of the tax is still on the page.
    await amount.focus()
    await page.keyboard.press('ControlOrMeta+a')
    await page.keyboard.type('1230')
    await page.waitForTimeout(1_200)
    assert.equal(await page.getByLabel('Quanto ficou retido?').inputValue(), '250')
    if (how === 'Enter') {
      await page.keyboard.press('Enter')
      await page.waitForTimeout(600)
      assert.deepEqual([asked, await page.getByLabel('Quanto ficou retido?').count()], [[], 1])
      // On the button, they already left the field, and it's as with anything else that they wrote.
      await amount.press('Tab')
      await button.focus()
      await page.keyboard.press('Enter')
    } else if (how === 'the mouse') {
      // Writing took the page back to the field.
      await button.scrollIntoViewIfNeeded()
      const { x, y, width, height } = (await button.boundingBox())!
      await page.mouse.click(x + width / 2, y + height / 2)
      await page.waitForTimeout(600)
      // The other half of a slow double tap isn't having seen it.
      await page.mouse.click(x + width / 2, y + height / 2)
    } else await button.evaluate((node) => (node as HTMLElement).click())
    // Nothing went out, and what changed is shown first, without the tax.
    await page.waitForTimeout(1_000)
    assert.deepEqual([asked, (await receiptsOf(someone, it)).length], [[], 0])
    await page.getByLabel('Quanto ficou retido?').waitFor({ state: 'detached' })
    await summary(someone).getByText('1\u00a0230,00\u00a0€').first().waitFor()
    assert.equal(await summary(someone).getByText('IRC retido').count(), 0)
    await page.getByText('O recibo ainda não foi emitido: as contas acabaram de mudar. Confira-as e carregue outra vez.').waitFor()
    if (how === 'the mouse') await someone.looksRight('77-mudou-com-o-valor')
    // And then what goes out is what they saw.
    await page.waitForTimeout(1_600)
    await issue(someone)
    await someone.title(/^Recibo de teste RG .* emitido$/)
    assert.equal(asked.length, 1)
    assert.deepEqual((JSON.parse(asked[0]!) as { withholdings: unknown[] }).withholdings, [])
    assert.equal(Number((await reads(someone, it)).outstanding), 0)
    await someone.leaves()
  })
}

/** Right after writing how much, before the server says what it comes to. Then the page has what changed, and nothing went out. */
const pressesTooSoon = async (someone: Someone, press: () => Promise<void>): Promise<{ it: Document; asked: string[] }> => {
  const { page } = someone
  const it = await invoice(someone, '100.00')
  await registers(someone, it)
  await page.getByLabel('Transferência ou débito direto').check()
  await summary(someone).getByText('123,00\u00a0€').first().waitFor()
  const asked: string[] = []
  page.on('request', (request) => void (request.url().endsWith('/issue') && asked.push(request.url())))
  await page.getByLabel(it.document_number).fill('100')
  await press()
  await page.getByText('O recibo ainda não foi emitido').waitFor()
  assert.deepEqual(asked, [])
  return { it, asked }
}

test('whoever presses once a second issues the receipt, once the new sum was there for a moment', async () => {
  const someone = await Someone.signedIn({ size: 'phone' })
  const { page } = someone
  const button = page.getByRole('button', { name: ISSUE })
  const press = async () => {
    await button.scrollIntoViewIfNeeded()
    const { x, y, width, height } = (await button.boundingBox())!
    await page.mouse.click(x + width / 2, y + height / 2)
  }
  const { it, asked } = await pressesTooSoon(someone, press)
  // The first one is too soon to have seen it. The wait is of what appeared, and pressing doesn't make it longer.
  await page.waitForTimeout(1_000)
  await press()
  await page.waitForTimeout(100)
  assert.deepEqual(asked, [])
  await page.waitForTimeout(900)
  await press()
  await someone.title(/^Recibo de teste RG .* emitido$/)
  assert.deepEqual([asked.length, Number((await reads(someone, it)).outstanding)], [1, 23])
  await someone.leaves()
})

test('with the keyboard, pressing again right away is not having seen the new sum', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const button = page.getByRole('button', { name: ISSUE })
  const { it, asked } = await pressesTooSoon(someone, async () => {
    await button.focus()
    await page.keyboard.press('Enter')
  })
  await page.waitForTimeout(400)
  await page.keyboard.press('Enter')
  await page.waitForTimeout(500)
  assert.deepEqual([asked, (await receiptsOf(someone, it)).length], [[], 0])
  await page.waitForTimeout(900)
  await page.keyboard.press('Enter')
  await someone.title(/^Recibo de teste RG .* emitido$/)
  assert.deepEqual([asked.length, Number((await reads(someone, it)).outstanding)], [1, 23])
  await someone.leaves()
})

test('with all of the money there, nobody reads that less came in', async () => {
  const someone = await Someone.signedIn({ size: 'phone' })
  const { page } = someone
  const it = await invoice(someone, '1000.00', await customer(someone, 'Afinal Foi Tudo, Lda.'))
  await registers(someone, it)
  await page.getByLabel('Transferência ou débito direto').check()
  const amount = page.getByLabel(it.document_number)
  await amount.fill('1000')
  await isTax(someone)
  await page.getByLabel('Quanto ficou retido?').fill('230')
  await amount.fill('1230')
  await amount.press('Tab')
  await page.getByText('Entrou menos do que falta').waitFor({ state: 'detached' })
  assert.equal(await page.getByLabel('Quanto ficou retido?').count(), 0)
  // Whoever says it again finds what they wrote.
  await amount.fill('1000')
  await isTax(someone)
  assert.equal(await page.getByLabel('Quanto ficou retido?').inputValue(), '230')
  await amount.fill('1230')
  await amount.press('Tab')
  await summary(someone).getByText('1\u00a0230,00\u00a0€').first().waitFor()
  await issue(someone)
  await someone.title(/^Recibo de teste RG .* emitido$/)
  const [listed] = await receiptsOf(someone, it)
  const { body: receipt } = await someone.ask<Receipt>('GET', `${someone.company}/receipts/${listed?.id}`)
  assert.deepEqual([receipt.withholdings, Number((await reads(someone, it)).outstanding)], [[], 0])
  await someone.leaves()
})

test('what a receipt pays is the total that the invoice shows, also when its cents do not add up', async () => {
  const someone = await Someone.signedIn({ size: 'phone' })
  const { page } = someone
  const who = await customer(someone, 'Paga Os Cêntimos, Lda.')
  const exact = page.getByText('Os totais são calculados com os valores exatos.')
  // 0.335 and its VAT show as 0.34 and 0.08, and the total is 0.41.
  const small = await invoice(someone, '0.335', who)
  await opens(someone, small)
  await exact.waitFor()
  await page.getByText('Sem recibo: 0,41\u00a0€.').waitFor()
  await someone.looksRight('78-centimos-por-receber')
  await page.getByRole('button', { name: 'Registar pagamento' }).click()
  await someone.title('Registar pagamento')
  assert.equal(await page.getByLabel(small.document_number).inputValue(), '0,41')
  await page.getByLabel('Transferência ou débito direto').check()
  await summary(someone).getByText('0,41\u00a0€').first().waitFor()
  // It all came in, so nobody asks why it's less, and nothing here needs explaining.
  assert.deepEqual([await page.getByText('Entrou menos do que falta').count(), await exact.count()], [0, 0])
  await issue(someone)
  await someone.title(/^Recibo de teste RG .* emitido$/)
  assert.equal(await exact.count(), 0)
  assert.equal(Number((await reads(someone, small)).outstanding), 0)

  // Of 36.94, a note of one of the three takes 12.32, with the cent that it settles, and what is left is 24.62.
  const three = await invoice(someone, '10.01', who, '3')
  const note = crypto.randomUUID()
  const back = { lines: [{ line_number: 1, units: '1', change: { returned: { unit_value: null } }, description: null, tax_point_date: null }] }
  const saved = await someone.ask('PUT', `${someone.company}/drafts/${note}/note`, {
    series_id: await someone.series('NC'), date: null, invoice_id: three.id, reason: 'Devolução', correction: back,
  }, { 'If-None-Match': '*' })
  assert.equal(saved.status, 201, JSON.stringify(saved.body))
  const { body: check } = await someone.ask<{ fingerprint: string; to_confirm: string[] }>('POST', `${someone.company}/drafts/${note}/check`)
  const { body: credit } = await someone.ask<Document>('POST', `${someone.company}/drafts/${note}/issue`, { fingerprint: check.fingerprint, confirmed: check.to_confirm })
  assert.deepEqual([credit.totals.gross, credit.totals.settled?.gross], ['12.32', '0.01'])
  await registers(someone, three)
  assert.equal(await page.getByLabel(three.document_number).inputValue(), '24,62')
  await page.getByLabel('Transferência ou débito direto').check()
  await summary(someone).getByText('24,62\u00a0€').first().waitFor()
  await issue(someone)
  await someone.title(/^Recibo de teste RG .* emitido$/)
  assert.equal(Number((await reads(someone, three)).outstanding), 0)
  await someone.leaves()
})

test('what was written about a payment is still there for whoever comes back', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const it = await invoice(someone, '33.00')
  await registers(someone, it)
  await page.getByLabel(it.document_number).fill('12,5')
  await page.goBack()
  await someone.title(`Documento de teste ${it.document_number}`)
  await page.goForward()
  await someone.title('Registar pagamento')
  assert.equal(await page.getByLabel(it.document_number).inputValue(), '12,5')
  // A day that isn't one is said, and nothing goes out.
  await page.getByLabel('Quando recebeu?').fill('31/02/2027')
  await page.keyboard.press('Tab')
  await page.getByText('Não percebemos esta data. Um exemplo: 27/01/2027.').waitFor()
  await issue(someone)
  assert.equal((await receiptsOf(someone, it)).length, 0)
  await someone.leaves()
})

const says = ({ page }: Someone, what: string) => page.getByRole('link', { name: what }).click()
/** Cancelling is right where something else was a moment ago. */
async function cancels({ page }: Someone, number: string): Promise<void> {
  const button = page.getByRole('button', { name: `Anular ${number}`, exact: true })
  await button.waitFor()
  await page.waitForTimeout(1_600)
  await button.click()
}

test('a receipt with a mistake is cancelled, and only what was really paid gets another one', async () => {
  const someone = await Someone.signedIn({ size: 'phone' })
  const { page } = someone
  const who = await customer(someone, 'Pagou Só Uma, Lda.')
  const [one, other] = [await invoice(someone, '10.00', who), await invoice(someone, '20.00', who)]
  const receipt = await someone.pays([one, other])
  await opens(someone, one)
  await page.getByRole('link', { name: receipt.document_number }).click()
  await someone.title(`Recibo de teste ${receipt.document_number}`)
  await page.getByRole('button', { name: 'Anular recibo' }).click()
  await someone.title(`Anular ${receipt.document_number}`)
  // The money was given back, so the receipt is true, and it's the invoice that changes.
  await says(someone, 'Dei o dinheiro de volta')
  await someone.title('Dei o dinheiro de volta')
  assert.equal(await page.getByRole('button', { name: /^Anular/ }).count(), 0)
  assert.equal(await page.getByRole('link', { name: other.document_number }).getAttribute('href'), `${home(someone)}/documentos/${other.id}/corrigir`)
  await page.getByRole('button', { name: 'Voltar' }).click()
  await says(someone, 'Tem um engano')
  await page.getByRole('button', { name: 'Fatura errada' }).click()
  // Everything that is left without a receipt, and not only the one that led here.
  const again = page.getByRole('region', { name: 'O dinheiro não se mexe. Volta a ficar por receber:' })
  assert.deepEqual(await again.getByRole('listitem').allInnerTexts().then((all) => all.map((it) => it.replace(/\s+/g, ' '))), [
    `${one.document_number} 12,30 €`, `${other.document_number} 24,60 €`,
  ])
  await someone.looksRight('67-anular-recibo')
  await cancels(someone, receipt.document_number)
  await page.getByRole('heading', { name: 'Recibo anulado' }).waitFor()
  await page.getByText('Motivo: Fatura errada').waitFor()
  assert.deepEqual([(await reads(someone, one)).outstanding, (await reads(someone, other)).outstanding].map(Number), [12.3, 24.6])
  // Nobody chooses for them which one was really paid.
  const register = page.getByRole('button', { name: 'Registar o pagamento certo' })
  assert.equal(await register.getAttribute('aria-disabled'), 'true')
  await page.getByLabel(`${other.document_number}, 24,60\u00a0€`).check()
  await someone.looksRight('68-recibo-anulado')
  await register.click()
  await someone.title('Registar pagamento')
  assert.equal(await page.getByLabel(other.document_number, { exact: true }).inputValue(), '24,60')
  assert.equal(await page.getByLabel(one.document_number, { exact: true }).count(), 0)
  await someone.leaves()
})

test('whoever leaves while a receipt is being cancelled sees what came of it', async () => {
  const someone = await Someone.signedIn({ size: 'phone' })
  const { page } = someone
  const it = await invoice(someone, '46.00')
  const receipt = await someone.pays([it])
  const there = `${home(someone)}/recibos/${receipt.id}/anular`
  await someone.goes(`${there}?porque=nao-chegou`)
  await someone.title('O dinheiro afinal não entrou')
  await page.getByRole('button', { name: 'O dinheiro não chegou' }).click()
  const held: Route[] = []
  await page.route('**/cancel', (route) => void held.push(route))
  await cancels(someone, receipt.document_number)
  await page.waitForTimeout(300)
  assert.equal(await page.getByRole('button', { name: 'Voltar', exact: true }).getAttribute('aria-disabled'), 'true')
  await page.getByRole('link', { name: 'Atelier Modelo, Lda.' }).click()
  await someone.title('Rascunhos')
  await page.evaluate((to) => {
    history.pushState({}, '', to)
    dispatchEvent(new PopStateEvent('popstate'))
  }, there)
  await someone.title('Ainda estamos a anular')
  assert.equal(await page.getByRole('link', { name: 'O dinheiro afinal não entrou' }).count(), 0)
  await someone.looksRight('68-recibo-a-anular')
  await held[0]!.continue()
  await someone.title('Ficou anulado')
  await page.waitForTimeout(1_600)
  await page.getByRole('button', { name: 'Ver o documento anulado' }).click()
  await page.getByText('Motivo: O dinheiro não chegou').waitFor()
  assert.equal(held.length, 1)
  await someone.leaves()
})

test('a repeated receipt that is cancelled does not ask for another one', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const who = await customer(someone, 'Pago Duas Vezes, Lda.')
  const it = await invoice(someone, '47.00', who)
  const receipt = await someone.pays([it])
  await someone.goes(`${home(someone)}/recibos/${receipt.id}/anular?porque=repetido`)
  await page.getByRole('button', { name: 'Recibo repetido' }).click()
  await cancels(someone, receipt.document_number)
  await page.getByText('Estava repetido: o recibo certo deste dinheiro é o outro, e não falta fazer nenhum.').waitFor()
  assert.equal(await page.getByRole('button', { name: 'Registar o pagamento certo' }).count(), 0)
  // What someone owes nothing of isn't what nobody owes.
  const paid = await invoice(someone, '1.00', await customer(someone, 'Já Pagou Tudo, Lda.'))
  await someone.pays([paid])
  await someone.goes(`${home(someone)}/documentos/${paid.id}`)
  await someone.goes(`${home(someone)}/falta-recibo?cliente=${paid.customer.id}`)
  await page.getByText('Deste cliente, nada está à espera de recibo.').waitFor()
  // This company is one, so it only hears what is for it.
  await page.getByText('Uma sociedade só tem de passar recibo se o cliente o pedir, ou se estiver em IVA de caixa.').waitFor()
  assert.equal(await page.getByText('Por conta própria').count(), 0)
  await page.getByRole('link', { name: 'Ver todos os clientes' }).click()
  // Others do, whichever they are: the oldest ones come first, and this one can be pages away.
  await page.getByRole('list', { name: 'Falta recibo' }).getByRole('listitem').first().waitFor()
  assert.equal(await page.getByText('Deste cliente, nada está à espera de recibo.').count(), 0)
  await someone.leaves()
})

test('the original of a receipt can not stay with the customer', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const it = await invoice(someone, '45.00')
  const receipt = await someone.pays([it])
  const printed = await someone.ask('POST', `${someone.company}/receipts/${receipt.id}/pdf`)
  assert.equal(printed.status, 200, JSON.stringify(printed.body))
  await someone.goes(`${home(someone)}/recibos/${receipt.id}/anular?porque=nao-chegou`)
  await someone.title('O dinheiro afinal não entrou')
  await page.getByLabel('Sim, ainda o tem').check()
  await page.getByText('Enquanto o cliente o tiver, não se pode anular').waitFor()
  assert.equal(await page.getByRole('button', { name: /^Anular/ }).count(), 0)
  await page.getByLabel('Já o devolveu ou apagou').check()
  await page.getByText('O IVA não muda: vem da fatura, e não do recibo.').waitFor()
  await page.getByRole('button', { name: 'O dinheiro não chegou' }).click()
  await cancels(someone, receipt.document_number)
  await page.getByText('Motivo: O dinheiro não chegou').waitFor()
  // With only one, it's one step away.
  await page.getByRole('button', { name: 'Registar o pagamento certo' }).click()
  await someone.title('Registar pagamento')
  await someone.leaves()
})

test('an invoice that a receipt keeps from being cancelled leads there, and back', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const it = await invoice(someone, '46.00')
  const receipt = await someone.pays([it])
  await opens(someone, it)
  await page.getByRole('button', { name: 'Corrigir ou anular' }).click()
  await says(someone, 'Está repetida, ou a venda não existiu')
  await page.getByRole('link', { name: receipt.document_number }).click()
  await page.getByRole('button', { name: 'Anular recibo' }).click()
  await says(someone, 'O dinheiro afinal não entrou')
  await page.getByRole('button', { name: 'O dinheiro não chegou' }).click()
  await cancels(someone, receipt.document_number)
  await page.getByRole('heading', { name: 'Recibo anulado' }).waitFor()
  await page.getByRole('link', { name: it.document_number }).click()
  await page.getByRole('button', { name: 'Corrigir ou anular' }).click()
  await says(someone, 'Está repetida, ou a venda não existiu')
  await page.getByRole('button', { name: 'Fatura repetida' }).click()
  await cancels(someone, it.document_number)
  await page.getByText('Motivo: Fatura repetida').waitFor()
  assert.equal(await page.getByRole('button', { name: 'Registar pagamento' }).count(), 0)
  await someone.leaves()
})

test('if the company stops while nobody knows if a receipt went out, nothing sends them to make it somewhere else', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const it = await invoice(someone, '41.35')
  await opens(someone, it)
  await page.getByRole('button', { name: 'Registar pagamento' }).click()
  await someone.title('Registar pagamento')
  await page.getByLabel('Transferência ou débito direto').check()
  await summary(someone).getByText('Fica pago').waitFor()
  await stopsAfter(someone, '**/receipts/*/issue')
  await page.getByRole('button', { name: ISSUE, exact: true }).click()
  await page.getByRole('heading', { level: 1, name: 'Não sabemos se o recibo foi emitido' }).waitFor({ timeout: 40_000 })
  await page.getByText('Não registe este pagamento noutra página.').waitFor()
  await page.getByRole('heading', { name: 'Não sabemos se o recibo saiu.' }).waitFor()
  assert.equal(await page.getByText('Portal das Finanças').count(), 0)
  // Whoever loads it again reads the same, before why nothing can be done.
  await page.route('**/receipts/*/check', (route) => route.fulfill(refusal('company_stopped')))
  await page.reload()
  await page.getByRole('heading', { name: 'Não sabemos se o recibo saiu.' }).waitFor()
  assert.equal(await page.getByText('Portal das Finanças').count(), 0)
  await someone.looksRight('90-parada-recibo')
  await page.getByRole('link', { name: 'Ver o documento e os recibos dele' }).click()
  await page.getByText('Já tem um recibo').waitFor()
  await someone.leaves()
})

test('whoever was registering a payment when the company stopped goes on there once it is open again', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const it = await invoice(someone, '41.36')
  await registers(someone, it)
  await page.getByLabel('Transferência ou débito direto').check()
  await summary(someone).getByText('Fica pago').waitFor()
  await goesOnOnceOpen(someone, '**/receipts/*/issue', ISSUE)
  await someone.title(/^Recibo de teste RG .* emitido$/)
  await someone.leaves()
})
