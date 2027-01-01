// SPDX-License-Identifier: AGPL-3.0-or-later
// The right invoice in the place of one with the wrong customer, who kept it.
import assert from 'node:assert/strict'
import { randomUUID } from 'node:crypto'
import { after, test } from 'node:test'
import type { Correctable, Customer, Document, DraftCheck } from '../src/contract/types.ts'
import { refusal } from './claims.ts'
import { another, close, first, goesOnOnceOpen, password, SECRET, signsOutElsewhere, Someone, stopsAfter, TAB } from './place.ts'

after(close)

const ISSUE = 'Emitir a nota e a fatura de teste'
const TITLE = 'A fatura certa, no lugar desta'
const at = `/empresas/${first.id}`
const app = `/app/companies/${first.id}`

/** Someone with a name of its own, so that no journey finds the customer of another one. */
async function customer(someone: Someone, name: string, nif: string | null = null): Promise<Customer> {
  const id = randomUUID()
  const body = { code: null, nif, name, address: 'Rua do Exemplo, 9', city: 'Porto', postal_code: '4000-009', country: 'PT', is_taxable_person: null }
  const saved = await someone.ask('PUT', `${app}/customers/${id}`, body, { 'If-None-Match': '*' })
  assert.ok(saved.status < 300, JSON.stringify(saved.body))
  return (await someone.ask<{ customer: Customer }>('GET', `${app}/customers/${id}`)).body.customer
}
type Line = { description?: string; quantity?: string; unit_price?: string }
async function invoice(someone: Someone, to: Customer | null, lines: Line[] = [{}]): Promise<Document> {
  const { items } = (await someone.ask<{ items: { id: string }[] }>('GET', `${app}/products?q=consultoria`)).body
  const id = await someone.makes({
    customer: to ? { record: to.id } : 'final_consumer',
    lines: lines.map((it) => ({ product_id: items[0]?.id, description: 'Livros', quantity: '2', unit_price: '50.00', discount_percent: '0', tax_region: 'PT', vat_category: 'NOR', vat_percent: '23', exemption_code: null, tax_point_date: null, proposed: null, ...it })),
  })
  return issue(someone, id)
}
async function issue(someone: Someone, draft: string): Promise<Document> {
  const { body } = await someone.ask<DraftCheck>('POST', `${app}/drafts/${draft}/check`)
  const issued = await someone.ask<Document>('POST', `${app}/drafts/${draft}/issue`, { fingerprint: body.fingerprint, confirmed: body.to_confirm })
  assert.equal(issued.status, 200, JSON.stringify(issued.body))
  return issued.body
}
/** A note as someone else would issue it. */
async function credit(someone: Someone, it: Document, correction: unknown = { everything: { units_returned: false } }, reason = 'Cliente errado'): Promise<Document> {
  const id = randomUUID()
  const saved = await someone.ask('PUT', `${app}/drafts/${id}/note`, { series_id: await someone.series('NC'), date: null, invoice_id: it.id, reason, correction }, { 'If-None-Match': '*' })
  assert.ok(saved.status < 300, JSON.stringify(saved.body))
  return issue(someone, id)
}
const reads = async (someone: Someone, id: string) => (await someone.ask<Document>('GET', `${app}/documents/${id}`)).body
const opens = async (someone: Someone, it: Document) => {
  await someone.goes(`${at}/documentos/${it.id}`)
  await someone.title(`Documento de teste ${it.document_number}`)
}
const newOf = (someone: Someone) => new URL(someone.page.url()).searchParams.get('fatura') ?? assert.fail('no invoice in the address')
/** From the invoice, as whoever can't get the original back. */
async function begins(someone: Someone, it: Document): Promise<void> {
  const { page } = someone
  await opens(someone, it)
  await page.getByRole('button', { name: 'Corrigir ou anular' }).click()
  await page.getByRole('link', { name: /^Os dados estão errados/ }).click()
  await page.getByLabel('O cliente recebeu-o.').check()
  await page.getByLabel('Sim, ainda o tem').check()
  await page.getByRole('button', { name: 'Não consigo recuperá-lo' }).click()
  await someone.title(TITLE)
}
async function chooses(someone: Someone, to: Customer, label = 'Quem é o cliente certo?'): Promise<void> {
  const { page } = someone
  // Every journey asks the same server. With the first of two, the journey goes on with the record of another one. The list still
  // changes while it's searched, so it's the server that says how many there are.
  const { items } = (await someone.ask<{ items: Customer[] }>('GET', `${app}/customers?q=${encodeURIComponent(to.name)}`)).body
  assert.deepEqual(items.map((it) => it.name), [to.name], `Someone else is also found with "${to.name}", and only one is of this journey. Give this one a name that no other has.`)
  await page.getByRole('combobox', { name: label }).fill(to.name)
  // It's marked once the list is of what was written, and only if there is no other.
  await page.getByRole('option', { name: new RegExp(`^${to.name}`), selected: true }).click()
}
/** The first press on a button that is new in the page can be of the one before, and it doesn't count. */
const presses = async (someone: Someone, name: string) => {
  await someone.page.waitForTimeout(1_600)
  await someone.page.getByRole('button', { name, exact: true }).click()
}

test('the customer kept the original, and the right invoice goes out with a note for the wrong one', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const [wrong, right] = [await customer(someone, 'Editora Trocada'), await customer(someone, 'Editora Certa')]
  const it = await invoice(someone, wrong)
  await opens(someone, it)
  await page.getByRole('button', { name: 'Corrigir ou anular' }).click()
  await page.getByRole('link', { name: /^Os dados estão errados/ }).click()
  await page.getByLabel('O cliente recebeu-o.').check()
  await page.getByLabel('Sim, ainda o tem').check()
  // Getting it back is still what is asked for first.
  await page.getByText('Foi por email? Peça-lhe que o apague e lho confirme por escrito. Se tiver dúvidas, fale com o contabilista.').waitFor()
  await page.getByText('A fatura errada não se anula: sai uma nota de crédito e uma fatura nova.').waitFor()
  await someone.looksRight('a0-ainda-o-tem')
  await page.getByRole('button', { name: 'Não consigo recuperá-lo' }).click()
  await someone.title(TITLE)
  await page.getByText('Só muda o cliente.').waitFor()
  assert.equal(await page.getByRole('radio', { checked: true }).count(), 0)
  await page.getByRole('button', { name: 'Rever' }).click()
  await page.getByText('Escolha uma resposta.').waitFor()
  await page.getByLabel('Não, a fatura era para outro').check()
  await chooses(someone, right)
  assert.equal(await page.getByLabel('Motivo', { exact: true }).inputValue(), 'Cliente errado')
  await someone.looksRight('a1-quem-e-o-certo')
  await page.getByRole('button', { name: 'Rever' }).click()
  await someone.title('Emitir estes dois documentos de teste?')
  await page.getByText('A nota é para Editora Trocada, e a fatura para Editora Certa.').waitFor()
  await page.getByText(`Sai uma nota de crédito que tira 123,00\u00a0€ a ${it.document_number}, que fica toda creditada.`).waitFor()
  await someone.looksRight('a2-rever')
  // Nothing here can be written.
  assert.equal(await page.locator('main input').count(), 0)
  const id = newOf(someone)
  await presses(someone, ISSUE)
  await someone.title(/^Documento de teste FT .* emitido$/)
  const [now, old] = [await reads(someone, id), await reads(someone, it.id)]
  assert.deepEqual([now.customer.name, now.replaces?.id, now.totals.gross, old.replaced_by?.id], ['Editora Certa', it.id, it.totals.gross, id])
  const { body } = await someone.ask<Correctable>('GET', `${app}/documents/${it.id}/correctable`)
  assert.deepEqual([body.credited, body.notes.length], [true, 1])
  const note = body.notes[0]?.document_number ?? ''
  // What to say to each one, and neither hears of the other.
  await page.getByText(`A ${it.document_number} não é sua. A nota de crédito ${note} credita-a toda, e não tem nada a pagar.`).waitFor()
  await page.getByText(`Responda, por favor, a confirmar que recebeu a nota de crédito ${note}.`).waitFor()
  await page.getByText('Esta é a fatura certa da sua compra. Se já pagou, não pague outra vez.').waitFor()
  const messages = await page.locator('.letter').allTextContents()
  assert.deepEqual([messages.length, messages[0]?.includes('Certa'), messages[1]?.includes('Trocada'), messages.some((text) => /anula/.test(text))], [2, false, false, false])
  await page
    .getByText('Guarde uma destas provas: a resposta de quem recebeu a fatura errada a confirmar que recebeu a nota, o duplicado da nota assinado, ou o comprovativo de que lhe devolveu o dinheiro, com o número da nota.', { exact: true })
    .waitFor()
  await page.getByText('Sem uma delas, perde os 23,00\u00a0€ de IVA da nota.', { exact: true }).waitFor()
  await someone.looksRight('a3-falta-enviar')
  // Another day nobody remembers, and with another record it can be the same customer.
  await page.reload()
  await page.getByText(`Quem recebeu a ${it.document_number} é este mesmo cliente?`).waitFor()
  assert.equal(await page.locator('.letter').count(), 0)
  await page.getByText('Não, a fatura era para outro').click()
  await page.locator('.letter').first().waitFor()
  assert.deepEqual(await page.locator('.letter').allTextContents(), messages)
  await page.getByRole('link', { name: it.document_number }).first().click()
  await page.getByText(`No lugar de ${it.document_number} saiu a`).waitFor()
  await page.getByRole('link', { name: now.document_number }).waitFor()
  assert.equal(await page.getByRole('button', { name: 'Passar a fatura certa' }).count(), 0)
  await someone.looksRight('a4-a-errada')
  await someone.leaves()
})

test('the same person with a wrong record has to have it corrected before anything goes out', async () => {
  const someone = await Someone.signedIn({ size: 'phone', look: 'dark' })
  const { page } = someone
  const same = await customer(someone, 'Papelaria Emgano')
  const it = await invoice(someone, same)
  await begins(someone, it)
  await page.getByLabel('É, mas o nome, o NIF ou a morada estão errados ou em falta').check()
  await chooses(someone, same, 'Quem é o cliente?')
  await page.getByText('Se o NIF da ficha está errado, crie outra com o certo, e não volte a usar a antiga.').waitFor()
  await page.getByText('Esta ficha tem os mesmos dados da fatura errada.').waitFor()
  assert.equal(await page.getByLabel('Motivo', { exact: true }).inputValue(), 'Dados do cliente errados')
  await someone.looksRight('a5-a-mesma-ficha')
  await page.getByRole('button', { name: 'Rever' }).click()
  await someone.title(TITLE)
  await page.getByRole('button', { name: 'Completar os dados' }).click()
  // Without a NIF the name is what tells customers apart, so it only changes with one.
  await page.getByLabel('NIF', { exact: true }).fill('599999985')
  await page.getByLabel('Nome', { exact: true }).fill('Papelaria Engano')
  await page.getByRole('button', { name: /^Gravar/ }).click()
  await page.getByText('Esta ficha tem os mesmos dados da fatura errada.').waitFor({ state: 'detached' })
  await page.getByRole('button', { name: 'Rever' }).click()
  await someone.title('Emitir estes dois documentos de teste?')
  await page.getByText('São os dois para o mesmo cliente.').waitFor()
  const id = newOf(someone)
  await presses(someone, ISSUE)
  await someone.title(/emitido$/)
  assert.equal((await reads(someone, id)).customer.name, 'Papelaria Engano')
  // One message with both documents.
  await page.getByText(/tinha os seus dados errados/).waitFor()
  assert.equal(await page.locator('.letter').count(), 1)
  await someone.looksRight('a6-uma-so-mensagem')
  await someone.leaves()
})

test('whoever already credited it all only issues the invoice, and says that the sale stands', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const [wrong, right] = [await customer(someone, 'Florista Trocada'), await customer(someone, 'Florista Certa')]
  const it = await invoice(someone, wrong)
  const note = await credit(someone, it)
  await opens(someone, it)
  await page.getByText('falta a fatura certa.').waitFor()
  await page.getByRole('button', { name: 'Passar a fatura certa' }).click()
  await someone.title(TITLE)
  await page.getByText(`A ${note.document_number} já creditou tudo.`).waitFor()
  await page.getByLabel('Não, a fatura era para outro').check()
  assert.equal(await page.getByLabel('Motivo', { exact: true }).count(), 0)
  await chooses(someone, right)
  await page.getByRole('button', { name: 'Rever' }).click()
  await someone.title('Emitir esta fatura de teste?')
  await presses(someone, 'Emitir a fatura de teste')
  await page.getByText('Marque primeiro o que tem de confirmar.').waitFor()
  await page.getByLabel('A venda aconteceu, e mantém-se.').check()
  await someone.looksRight('a7-so-a-fatura')
  const id = newOf(someone)
  await presses(someone, 'Emitir a fatura de teste')
  await someone.title(/emitido$/)
  const { body } = await someone.ask<Correctable>('GET', `${app}/documents/${it.id}/correctable`)
  assert.deepEqual([(await reads(someone, id)).replaces?.id, body.notes.length], [it.id, 1])
  await someone.leaves()
})

test('each note before is asked about, and what came back is not charged again', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const [wrong, right] = [await customer(someone, 'Mercearia Trocada'), await customer(someone, 'Mercearia Certa')]
  const it = await invoice(someone, wrong, [{ quantity: '4' }])
  // The original wasn't given back, and a note corrects it: it can't be cancelled either way.
  const note = await credit(someone, it, { lines: [{ line_number: 1, change: { returned: { unit_value: null } }, units: '1', description: null, tax_point_date: null }] }, 'Devolução')
  await opens(someone, it)
  await page.getByRole('button', { name: 'Corrigir ou anular' }).click()
  await page.getByRole('link', { name: /^Os dados estão errados/ }).click()
  await page.getByRole('button', { name: 'Passar a fatura certa' }).click()
  await someone.title(TITLE)
  await page.getByLabel('Não, a fatura era para outro').check()
  await chooses(someone, right)
  const asks = page.getByRole('group', { name: new RegExp(`^${note.document_number.replace('/', '\\/')}, de 61,50`) })
  await asks.waitFor()
  await page.getByRole('button', { name: 'Rever' }).click()
  await asks.getByText('Escolha uma resposta.').waitFor()
  // Nor when the server says that everything else is right.
  await page.waitForTimeout(1_000)
  assert.equal(await page.getByRole('heading', { level: 1 }).textContent(), TITLE)
  await asks.getByLabel('Não, só servia para corrigir a fatura').check()
  // It says that units came back, so that is another question.
  await page.getByText('Esta nota diz que o cliente devolveu 1 h de Livros. Não voltaram mesmo?').waitFor()
  await page.getByLabel('Voltaram', { exact: true }).check()
  await page.getByText('Então a nota conta').waitFor()
  await someone.looksRight('a8-notas-antes')
  await page.getByRole('button', { name: 'Rever' }).click()
  await someone.title('Emitir estes dois documentos de teste?')
  await page.getByText('3 h').first().waitFor()
  await page.getByLabel('Foram devoluções ou descontos verdadeiros.').check()
  await page.getByRole('button', { name: 'Voltar' }).click()
  // The answers are still there.
  await someone.title(TITLE)
  assert.equal(await page.getByLabel('Voltaram', { exact: true }).isChecked(), true)
  await page.getByLabel('Não voltaram', { exact: true }).check()
  await page.getByRole('button', { name: 'Rever' }).click()
  await page.getByText('4 h').first().waitFor()
  const id = newOf(someone)
  await presses(someone, ISSUE)
  await someone.title(/emitido$/)
  assert.equal(Number((await reads(someone, id)).lines[0]?.quantity), 4)
  await someone.leaves()
})

test('with a receipt it says why not, and where it is', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const it = await invoice(someone, await customer(someone, 'Talho Trocado'))
  const receipt = await someone.pays([it])
  await opens(someone, it)
  await page.getByRole('button', { name: 'Corrigir ou anular' }).click()
  await page.getByRole('link', { name: /^Os dados estão errados/ }).click()
  await page.getByText('Se tudo voltar, comece por anular o recibo').waitFor()
  await page.getByRole('link', { name: receipt.document_number }).waitFor()
  await someone.looksRight('a9-com-recibo')
  assert.equal(await page.getByRole('button', { name: 'Não consigo recuperá-lo' }).count(), 0)
  // By the address too, in the words of the server.
  await someone.goes(`${at}/documentos/${it.id}/substituir?fatura=${randomUUID()}&nota=${randomUUID()}`)
  await page.getByText('o programa ainda não sabe passar o que foi pago para a fatura nova').waitFor()
  await page.getByRole('link', { name: receipt.document_number }).waitFor()
  assert.equal(await page.getByRole('button', { name: 'Rever' }).count(), 0)
  await someone.leaves()
})

for (const then of ['asks again', 'loads the page again'] as const) {
  test(`with an answer that got lost, whoever ${then} finds the same two`, async () => {
    const someone = await Someone.signedIn()
    const { page } = someone
    const [wrong, right] = [await customer(someone, `Ourives Trocado ${then}`), await customer(someone, `Ourives Certo ${then}`)]
    const it = await invoice(someone, wrong)
    await begins(someone, it)
    await page.getByLabel('Não, a fatura era para outro').check()
    await chooses(someone, right)
    await page.getByRole('button', { name: 'Rever' }).click()
    await someone.title('Emitir estes dois documentos de teste?')
    const id = newOf(someone)
    // It gets there, and nothing that would prove it is ever heard.
    await page.route('**/replacements/*/issue', async (route) => {
      await route.fetch()
      await route.abort()
    })
    await page.route(`**/documents/${id}`, (route) => route.abort())
    await presses(someone, ISSUE)
    await page.getByRole('heading', { level: 1, name: 'Não sabemos se os dois documentos foram emitidos' }).waitFor({ timeout: 30_000 })
    await someone.looksRight('b0-nao-sabemos')
    await page.unroute('**/replacements/*/issue')
    await page.unroute(`**/documents/${id}`)
    if (then === 'asks again') {
      await presses(someone, 'Emitir')
      await someone.title(/emitido$/)
    } else {
      await page.reload()
      await someone.title(/^Documento de teste FT /)
    }
    const { body } = await someone.ask<Correctable>('GET', `${app}/documents/${it.id}/correctable`)
    assert.deepEqual([(await reads(someone, it.id)).replaced_by?.id, body.notes.length], [id, 1])
    await someone.leaves()
  })
}

test('what changed after the review is shown, and nothing goes out before they say that they saw it', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const [wrong, right] = [await customer(someone, 'Relojoeiro Trocado'), await customer(someone, 'Relojoeiro Certo')]
  const it = await invoice(someone, wrong)
  await begins(someone, it)
  await page.getByLabel('Não, a fatura era para outro').check()
  await chooses(someone, right)
  await page.getByRole('button', { name: 'Rever' }).click()
  await someone.title('Emitir estes dois documentos de teste?')
  // Someone else gives a discount in the meantime.
  await credit(someone, it, { lines: [{ line_number: 1, change: { less: { by: '10' } }, units: '2', description: null, tax_point_date: null }] }, 'Desconto')
  await presses(someone, ISSUE)
  assert.equal((await reads(someone, it.id)).replaced_by, null)
  // It's another note, and only they know what it was.
  await page.getByText('Saiu entretanto outra nota sobre a fatura errada.').waitFor()
  assert.equal(await page.getByRole('button', { name: ISSUE }).count(), 0)
  await someone.looksRight('b1-outra-nota')
  await page.getByRole('button', { name: 'Voltar' }).click()
  await someone.title(TITLE)
  await page.getByRole('group', { name: /^NC .*, de 24,60/ }).getByLabel('Sim', { exact: true }).check()
  await page.getByRole('button', { name: 'Rever' }).click()
  await page.getByLabel('Foram devoluções ou descontos verdadeiros.').check()
  // The record of the customer changes too, and this time there is nothing to answer.
  const { body: record } = await someone.ask<{ customer: Customer; revision: number }>('GET', `${app}/customers/${right.id}`)
  const { id: _, ...now } = record.customer
  const changed = await someone.ask('PUT', `${app}/customers/${right.id}`, { ...now, address: 'Rua do Exemplo, 10' }, { 'If-Match': `"${record.revision}"` })
  assert.ok(changed.status < 300, JSON.stringify(changed.body))
  await presses(someone, ISSUE)
  await page.getByLabel('Vi como está agora, e é isto que quero emitir').waitFor()
  // What is there is what goes out, and not what the search had found.
  await page.getByText('Rua do Exemplo, 10, 4000-009 Porto').waitFor()
  assert.equal(await page.getByText('Rua do Exemplo, 9,').count(), 0)
  await someone.looksRight('b2-mudou')
  await presses(someone, ISSUE)
  await page.getByText('Marque primeiro o que tem de confirmar.').waitFor()
  // Each one counts by itself.
  await page.getByLabel('Foram devoluções ou descontos verdadeiros.').check()
  await presses(someone, ISSUE)
  await page.getByText('Marque primeiro o que tem de confirmar.').waitFor()
  await someone.title('Emitir estes dois documentos de teste?')
  assert.equal((await reads(someone, it.id)).replaced_by, null)
  await page.getByLabel('Vi como está agora, e é isto que quero emitir').check()
  const id = newOf(someone)
  await presses(someone, ISSUE)
  await someone.title(/emitido$/)
  assert.equal((await reads(someone, id)).totals.gross, '98.40')
  await someone.leaves()
})

test('a note of the wrong invoice waits for the one that took its place', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const [wrong, right] = [await customer(someone, 'Padeiro Trocado'), await customer(someone, 'Padeiro Certo')]
  const it = await invoice(someone, wrong)
  await begins(someone, it)
  await page.getByLabel('Não, a fatura era para outro').check()
  await chooses(someone, right)
  await page.getByRole('button', { name: 'Rever' }).click()
  await someone.title('Emitir estes dois documentos de teste?')
  await presses(someone, ISSUE)
  await someone.title(/emitido$/)
  const now = (await reads(someone, it.id)).replaced_by ?? assert.fail('nothing')
  const { body } = await someone.ask<Correctable>('GET', `${app}/documents/${it.id}/correctable`)
  await someone.goes(`${at}/documentos/${body.notes[0]?.id}/corrigir?porque=engano`)
  await page.getByText('Só se anula depois de anular essa:').waitFor()
  await page.getByRole('link', { name: now.document_number }).waitFor()
  assert.equal(await page.getByRole('button', { name: /^Anular/ }).count(), 0)
  // Whoever goes back to where they began finds what already went out.
  await someone.goes(`${at}/documentos/${it.id}/substituir?fatura=${randomUUID()}&nota=${randomUUID()}`)
  await someone.title('Já saiu a fatura certa')
  await page.getByRole('link', { name: now.document_number }).waitFor()
  await someone.leaves()
})

test('whoever left before the answer sees what came of it', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const [wrong, right] = [await customer(someone, 'Vidreiro Trocado'), await customer(someone, 'Vidreiro Certo')]
  const it = await invoice(someone, wrong)
  await begins(someone, it)
  await page.getByLabel('Não, a fatura era para outro').check()
  await chooses(someone, right)
  await page.getByRole('button', { name: 'Rever' }).click()
  await someone.title('Emitir estes dois documentos de teste?')
  let arrives = () => {}
  const isMade = new Promise<void>((made) => {
    void page.route('**/replacements/*/issue', async (route) => {
      const response = await route.fetch()
      const arrived = new Promise<void>((resolve) => (arrives = resolve))
      made()
      await arrived
      await route.fulfill({ response }).catch(() => {})
    }, { times: 1 })
  })
  await presses(someone, ISSUE)
  await isMade
  await page.getByRole('link', { name: first.name }).click()
  await someone.title('Rascunhos')
  arrives()
  await page.waitForTimeout(400)
  // Without loading the page again.
  await page.getByRole('link', { name: new RegExp(`${it.document_number.replace('/', '\\/')},`) }).click()
  await page.getByRole('heading', { name: 'A fatura certa foi emitida' }).waitFor()
  await page.getByRole('button', { name: 'Ver o que aconteceu' }).click()
  await page.getByRole('button', { name: 'Ver a fatura certa' }).click()
  await page.getByText('Saiu no lugar de').waitFor()
  await someone.leaves()
})

test('whoever only reads has no way there, not even by the address', async () => {
  const admin = await Someone.signedIn()
  const it = await invoice(admin, await customer(admin, 'Sapateiro Trocado'))
  await credit(admin, it)
  await another(admin, 'telmo', 'reader')
  const someone = await (await Someone.arrives()).signIn('telmo', SECRET)
  await someone.title('Rascunhos')
  await opens(someone, it)
  await someone.page.getByRole('heading', { name: 'Esta fatura está toda creditada' }).waitFor()
  assert.equal(await someone.page.getByRole('button', { name: 'Passar a fatura certa' }).count(), 0)
  await someone.goes(`${at}/documentos/${it.id}/substituir?fatura=${randomUUID()}&nota=${randomUUID()}`)
  await someone.page.getByText('O seu acesso é só de consulta.').waitFor()
  assert.equal(await someone.page.getByRole('button', { name: 'Rever' }).count(), 0)
  await someone.leaves()
  await admin.context.close()
})

test('a final consumer who asked for the NIF later is the same person', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const it = await invoice(someone, null)
  await begins(someone, it)
  await page.getByLabel('É, mas o nome, o NIF ou a morada estão errados ou em falta').check()
  await chooses(someone, await customer(someone, 'Cliente Tardio'), 'Quem é o cliente?')
  assert.equal(await page.getByText('Esta ficha tem os mesmos dados da fatura errada.').count(), 0)
  await page.getByRole('button', { name: 'Rever' }).click()
  await someone.title('Emitir estes dois documentos de teste?')
  await page.getByText('São os dois para o mesmo cliente.').waitFor()
  const id = newOf(someone)
  await presses(someone, ISSUE)
  await someone.title(/emitido$/)
  assert.equal((await reads(someone, id)).customer.name, 'Cliente Tardio')
  await page.getByText(/tinha os seus dados errados/).waitFor()
  await someone.leaves()
})

test('whoever only gave the NIF gets the right invoice, and the page says that the name is missing', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  // Its last digit is wrong, so it's of nobody. Other journeys look for the right one, and expect no record with it.
  const nif = '123456787'
  const body = { code: null, nif, name: null, address: null, city: null, postal_code: null, country: null, is_taxable_person: false }
  const saved = await someone.ask('PUT', `${app}/customers/${randomUUID()}`, body, { 'If-None-Match': '*' })
  assert.ok(saved.status < 300, JSON.stringify(saved.body))
  const it = await invoice(someone, await customer(someone, 'Papelaria Engano'))
  await begins(someone, it)
  await page.getByLabel('Não, a fatura era para outro').check()
  await page.getByRole('combobox', { name: 'Quem é o cliente certo?' }).fill(nif)
  await page.getByRole('option', { name: /^NIF 123 ?456 ?787/, selected: true }).click()
  // Whoever goes on searching has to know why nothing happens.
  const field = page.getByRole('combobox', { name: 'Quem é o cliente certo?' })
  await field.fill('Ninguém com este nome')
  await page.getByRole('button', { name: 'Rever' }).click()
  const half = page.getByText('Procurou «Ninguém com este nome», mas falta carregar num cliente da lista.')
  await half.waitFor()
  await field.press('Escape')
  await half.waitFor({ state: 'detached' })
  await page.getByRole('button', { name: 'Rever' }).click()
  await someone.title('Emitir estes dois documentos de teste?')
  const paper = page.getByRole('region', { name: 'A fatura nova' })
  await paper.getByText('Este cliente só tem o NIF, sem nome.').waitFor()
  assert.equal((await paper.textContent())?.match(/123 ?456 ?787/g)?.length, 1)
  await someone.looksRight('so-o-nif')
  // It was for an activity after all, and the record opens where the name is missing.
  await paper.getByRole('button', { name: 'É para uma atividade? Juntar nome e morada' }).click()
  await page.getByRole('heading', { name: 'Dados do NIF 123 456 787' }).waitFor()
  assert.equal(await page.evaluate(() => document.activeElement?.id), 'customer-name')
  await page.getByRole('button', { name: 'Cancelar' }).click()
  await page.getByRole('button', { name: 'Rever' }).click()
  await paper.waitFor()
  const id = newOf(someone)
  await presses(someone, ISSUE)
  await someone.title(/emitido$/)
  const now = await reads(someone, id)
  assert.deepEqual([now.customer.name, now.customer.nif], [null, nif])
  await someone.leaves()
})

test('with the keyboard alone', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const [wrong, right] = [await customer(someone, 'Barbeiro Trocado'), await customer(someone, 'Barbeiro Certo')]
  const it = await invoice(someone, wrong)
  await begins(someone, it)
  await page.getByLabel('Não, a fatura era para outro').focus()
  await page.keyboard.press('Space')
  await page.keyboard.press(TAB)
  await page.keyboard.type(right.name)
  // While the list is still of what was written before, Enter takes nothing.
  await page.getByRole('option', { name: new RegExp(`^${right.name}`), selected: true }).waitFor()
  await page.keyboard.press('Enter')
  await page.getByText('Rua do Exemplo, 9').first().waitFor()
  await page.getByRole('button', { name: 'Rever' }).focus()
  await page.keyboard.press('Enter')
  await someone.title('Emitir estes dois documentos de teste?')
  await page.waitForTimeout(1_600)
  await page.getByRole('button', { name: ISSUE }).focus()
  await page.keyboard.press('Enter')
  await someone.title(/emitido$/)
  assert.equal((await reads(someone, it.id)).replaced_by !== null, true)
  await someone.leaves()
})

test('with the same record, what they answered still says who each message is for', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const it = await customer(someone, 'Ficha Reaproveitada')
  const wrong = await invoice(someone, it)
  await begins(someone, wrong)
  await page.getByLabel('Não, a fatura era para outro').check()
  await chooses(someone, it)
  await page.getByText('Esta ficha tem os mesmos dados da fatura errada.').waitFor()
  await page.getByRole('button', { name: 'Completar os dados' }).click()
  await page.getByLabel('Morada', { exact: true }).fill('Rua Inventada, 77')
  // With the record still open, the button says why nothing happens.
  await page.getByRole('button', { name: 'Rever' }).click()
  await page.getByText('Acabe primeiro esta ficha: grave ou cancele.').waitFor()
  await page.getByRole('button', { name: 'Gravar os dados' }).click()
  await page.getByRole('button', { name: 'Completar os dados' }).waitFor()
  await page.getByRole('button', { name: 'Rever' }).click()
  await someone.title('Emitir estes dois documentos de teste?')
  await presses(someone, ISSUE)
  await someone.title(/emitido$/)
  await page.locator('.letter').first().waitFor()
  assert.equal(await page.locator('.letter').count(), 2)
  // Another day, the same record isn't an answer.
  await page.reload()
  await page.getByText(`Quem recebeu a ${wrong.document_number} é este mesmo cliente?`).waitFor()
  assert.equal(await page.locator('.letter').count(), 0)
  await someone.leaves()
})

test('a note that was cancelled after they answered no longer counts, and nobody is stuck', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const [wrong, right] = [await customer(someone, 'Cordoeiro Trocado'), await customer(someone, 'Cordoeiro Certo')]
  const it = await invoice(someone, wrong, [{ quantity: '4' }])
  const note = await credit(someone, it, { lines: [{ line_number: 1, change: { less: { by: '10' } }, units: '4', description: null, tax_point_date: null }] }, 'Cliente errado')
  await someone.goes(`${at}/documentos/${it.id}/substituir?fatura=${randomUUID()}&nota=${randomUUID()}`)
  await someone.title(TITLE)
  await page.getByLabel('Não, a fatura era para outro').check()
  await chooses(someone, right)
  await page.getByLabel('Não, só servia para corrigir a fatura').check()
  await page.getByRole('button', { name: 'Rever' }).click()
  await someone.title('Emitir estes dois documentos de teste?')
  const cancelled = await someone.ask('POST', `${app}/documents/${note.id}/cancel`, { reason: 'Engano', original_printed: false, original_recovered: false, confirmed: [] })
  assert.equal(cancelled.status, 200, JSON.stringify(cancelled.body))
  await presses(someone, ISSUE)
  await page.getByLabel('Vi como está agora, e é isto que quero emitir').check()
  const id = newOf(someone)
  await presses(someone, ISSUE)
  await someone.title(/emitido$/)
  assert.equal(Number((await reads(someone, id)).totals.gross), 246)
  await someone.leaves()
})

test('a session that ends in the middle keeps the answers, and nothing goes out twice', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const [wrong, right] = [await customer(someone, 'Tanoeiro Trocado'), await customer(someone, 'Tanoeiro Certo')]
  const it = await invoice(someone, wrong)
  await begins(someone, it)
  await page.getByLabel('Não, a fatura era para outro').check()
  await chooses(someone, right)
  await page.getByRole('button', { name: 'Rever' }).click()
  await someone.title('Emitir estes dois documentos de teste?')
  const id = newOf(someone)
  await page.waitForTimeout(1_600)
  // In another tab, right before the button.
  await signsOutElsewhere(someone)
  await page.getByRole('button', { name: ISSUE, exact: true }).click()
  await someone.title('A sua sessão acabou')
  await page.getByLabel('Palavra-passe', { exact: true }).fill(password)
  await page.keyboard.press('Enter')
  await someone.title('Emitir estes dois documentos de teste?')
  await page.getByText('A nota é para Tanoeiro Trocado, e a fatura para Tanoeiro Certo.').waitFor()
  assert.equal((await reads(someone, it.id)).replaced_by, null)
  await presses(someone, ISSUE)
  await someone.title(/emitido$/)
  const { body } = await someone.ask<Correctable>('GET', `${app}/documents/${it.id}/correctable`)
  assert.deepEqual([(await reads(someone, it.id)).replaced_by?.id, body.notes.length], [id, 1])
  await someone.leaves()
})

test('on a phone, from the invoice to what is left to send', async () => {
  const someone = await Someone.signedIn({ size: 'phone' })
  const { page } = someone
  const [wrong, right] = [await customer(someone, 'Serralharia Trocada com um Nome Muito Comprido, Unipessoal, Lda.'), await customer(someone, 'Serralharia Certa com um Nome Muito Comprido, Unipessoal, Lda.')]
  const it = await invoice(someone, wrong, [{ description: 'Portão de ferro com fechadura, dobradiças e pintura em duas demãos' }, { description: 'Montagem', quantity: '1' }])
  await begins(someone, it)
  await page.getByLabel('Não, a fatura era para outro').check()
  await chooses(someone, right)
  // The header covers half of a button to choose, and nobody presses that half.
  await page.evaluate(() => scrollTo(0, 0))
  await someone.looksRight('b3-telemovel-certo')
  await page.getByRole('button', { name: 'Rever' }).click()
  await someone.title('Emitir estes dois documentos de teste?')
  // The name already ends in a full stop.
  await page.getByText(/e a fatura para Serralharia Certa .*, Lda\.$/).waitFor()
  await someone.looksRight('b4-telemovel-rever')
  await presses(someone, ISSUE)
  await someone.title(/emitido$/)
  await page.getByText('Guarde uma destas provas: a resposta de quem recebeu a fatura errada').waitFor()
  await someone.looksRight('b5-telemovel-enviar')
  await someone.leaves()
})

test('with the company stopped, it says why nothing can go out', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const it = await invoice(someone, await customer(someone, 'Moleiro Trocado'))
  await page.route(`**${app}`, async (route) => {
    const response = await route.fetch()
    await route.fulfill({ response, json: { ...(await response.json()), stopped: true } })
  })
  await someone.goes(`${at}/documentos/${it.id}/substituir?fatura=${randomUUID()}&nota=${randomUUID()}`)
  await page.getByRole('heading', { name: 'Nesta empresa não se pode emitir' }).waitFor()
  assert.equal(await page.getByRole('button', { name: 'Rever' }).count(), 0)
  await someone.leaves()
})

test('if what changed can not be read, it says so, and never that what is there is how it is', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const [wrong, right] = [await customer(someone, 'Calceteiro Trocado'), await customer(someone, 'Calceteiro Certo')]
  const it = await invoice(someone, wrong)
  await begins(someone, it)
  await page.getByLabel('Não, a fatura era para outro').check()
  await chooses(someone, right)
  await page.getByRole('button', { name: 'Rever' }).click()
  await someone.title('Emitir estes dois documentos de teste?')
  const { body: record } = await someone.ask<{ customer: Customer; revision: number }>('GET', `${app}/customers/${right.id}`)
  const { id: _, ...now } = record.customer
  const changed = await someone.ask('PUT', `${app}/customers/${right.id}`, { ...now, address: 'Rua do Exemplo, 11' }, { 'If-Match': `"${record.revision}"` })
  assert.ok(changed.status < 300, JSON.stringify(changed.body))
  await page.route('**/replacements/*/check', (route) => route.abort())
  await presses(someone, ISSUE)
  await page.getByRole('button', { name: 'Tentar outra vez' }).waitFor()
  assert.equal(await page.getByText('Está aqui como ficou.').count(), 0)
  assert.equal(await page.getByText('Rua do Exemplo, 9').count(), 0)
  assert.equal(await page.getByRole('button', { name: ISSUE }).count(), 0)
  await page.unroute('**/replacements/*/check')
  await page.getByRole('button', { name: 'Tentar outra vez' }).click()
  await page.getByText('Está aqui como ficou.').waitFor()
  await page.getByText('Rua do Exemplo, 11').waitFor()
  assert.equal((await reads(someone, it.id)).replaced_by, null)
  await someone.leaves()
})

test('if the company stops while they issue, it says it once, and there is nothing to press again', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const [wrong, right] = [await customer(someone, 'Ferrador Trocado'), await customer(someone, 'Ferrador Certo')]
  const it = await invoice(someone, wrong)
  await begins(someone, it)
  await page.getByLabel('Não, a fatura era para outro').check()
  await chooses(someone, right)
  await page.getByRole('button', { name: 'Rever' }).click()
  await someone.title('Emitir estes dois documentos de teste?')
  await page.route(`**${app}`, async (route) => {
    const response = await route.fetch()
    await route.fulfill({ response, json: { ...(await response.json()), stopped: true } })
  })
  await page.route('**/replacements/*/issue', (route) => route.fulfill(refusal('company_stopped')))
  await presses(someone, ISSUE)
  await page.getByText('é preciso um relatório técnico para continuar').waitFor()
  await page.waitForTimeout(500)
  assert.equal(await page.getByText(/foi alterado|está parada/).count(), 1)
  assert.equal(await page.getByRole('button', { name: ISSUE }).count(), 0)
  await someone.leaves()
})

test('the cents that the other notes left are said, and someone accepts them', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const [wrong, right] = [await customer(someone, 'Relvas Trocadas'), await customer(someone, 'Relvas Certas')]
  // Only the total of each document is rounded, so the last note moves for the one before it.
  const it = await invoice(someone, wrong, [{ quantity: '3', unit_price: '10.0425' }, { quantity: '1', unit_price: '5' }])
  await credit(someone, it, { lines: [{ line_number: 1, change: { returned: { unit_value: null } }, units: '1', description: null, tax_point_date: null }] }, 'Devolução')
  await someone.goes(`${at}/documentos/${it.id}/substituir?fatura=${randomUUID()}&nota=${randomUUID()}`)
  await someone.title(TITLE)
  await page.getByLabel('Não, a fatura era para outro').check()
  await chooses(someone, right)
  await page.getByLabel('Sim', { exact: true }).check()
  await page.getByRole('button', { name: 'Rever' }).click()
  await someone.title('Emitir estes dois documentos de teste?')
  await page.getByLabel('Foram devoluções ou descontos verdadeiros.').check()
  await presses(someone, ISSUE)
  await page.getByText('Marque primeiro o que tem de confirmar.').waitFor()
  await someone.looksRight('b6-centimos')
  await page.getByLabel('Vi a diferença, e é dos arredondamentos.').check()
  const id = newOf(someone)
  await presses(someone, ISSUE)
  await someone.title(/emitido$/)
  const { body } = await someone.ask<Correctable>('GET', `${app}/documents/${it.id}/correctable`)
  assert.equal(body.credited, true)
  assert.equal((await reads(someone, id)).lines[0]?.quantity.replace(/\.?0+$/, ''), '2')
  await someone.leaves()
})

test('if the company stops while nobody knows if both went out, it says to look before issuing anywhere else', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const [wrong, right] = [await customer(someone, 'Tecelagem Trocada'), await customer(someone, 'Tecelagem Certa')]
  const it = await invoice(someone, wrong)
  await begins(someone, it)
  await page.getByLabel('Não, a fatura era para outro').check()
  await chooses(someone, right)
  await page.getByRole('button', { name: 'Rever' }).click()
  await someone.title('Emitir estes dois documentos de teste?')
  await stopsAfter(someone, '**/replacements/*/issue')
  await presses(someone, ISSUE)
  await page.getByRole('heading', { level: 1, name: 'Não sabemos se os dois documentos foram emitidos' }).waitFor({ timeout: 40_000 })
  await page.getByRole('heading', { name: 'Não sabemos se os dois documentos saíram. Não fature outra vez antes de o confirmar.' }).waitFor()
  assert.equal(await page.getByText('Portal das Finanças').count(), 1)
  assert.equal(await page.getByRole('button', { name: 'Emitir', exact: true }).count(), 0)
  await someone.looksRight('b7-parada-sem-se-saber')
  // The same for whoever loads the page again, when nothing here remembers it.
  await page.route(`**${app}/documents/${it.id}`, async (route) => {
    const response = await route.fetch()
    await route.fulfill({ response, json: { ...(await response.json()), replaced_by: null } })
  })
  await page.reload()
  await someone.title('Nesta empresa não se pode emitir')
  await page.getByRole('heading', { name: 'Não sabemos se os dois documentos saíram.' }).waitFor()
  await page.unroute(`**${app}/documents/${it.id}`)
  // And they did.
  await page.getByRole('link', { name: `Ver ${it.document_number}` }).click()
  await page.getByText(`No lugar de ${it.document_number} saiu a`).waitFor()
  await someone.leaves()
})

test('whoever was issuing both when the company stopped goes on there once it is open again', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const [wrong, right] = [await customer(someone, 'Tecelão Trocado'), await customer(someone, 'Tecelão Certo')]
  await begins(someone, await invoice(someone, wrong))
  await page.getByLabel('Não, a fatura era para outro').check()
  await chooses(someone, right)
  await page.getByRole('button', { name: 'Rever' }).click()
  await someone.title('Emitir estes dois documentos de teste?')
  await goesOnOnceOpen(someone, '**/replacements/*/issue', ISSUE)
  await someone.title(/emitido$/)
  await someone.leaves()
})
