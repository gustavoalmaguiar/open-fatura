// SPDX-License-Identifier: AGPL-3.0-or-later
// Someone at the counter who gives their NIF and nothing else. The number is the one that the AT has in the examples of the QR code, so
// it's of nobody. A record is never deleted, so each company of the ones that are here can begin without it only once.
import assert from 'node:assert/strict'
import { after, test } from 'node:test'
import type { Customer } from '../src/contract/types.ts'
import { close, companies, type Company, home, lineOf, login, password, Someone, TAB } from './place.ts'

after(close)

const NIF = '123456789'
const [first, second, third] = companies as [Company, Company, Company]
const IN_THREES = '123 456 789'
const WHO = `NIF ${IN_THREES}`
const FOR_ACTIVITY = 'É para uma atividade? Juntar nome e morada'
const WHICH_ONE = 'Escolha se o cliente é um particular, ou se compra para uma empresa ou atividade.'
const HALF = /^Procurou/

async function writing(company: Company, as: Parameters<typeof Someone.arrives>[0] = {}): Promise<Someone> {
  const someone = await (await Someone.arrives({ ...as, path: home(company) })).signIn(login, password, company)
  await someone.title('Rascunhos')
  await someone.page.getByRole('button', { name: 'Nova fatura' }).first().click()
  await field(someone).waitFor()
  return someone
}
const field = ({ page }: Someone) => page.getByRole('combobox', { name: 'Para quem?' })
const option = ({ page }: Someone, name: string | RegExp) => page.getByRole('option', { name })
/** What the list offers, once it's about what was written. */
const offers = async (someone: Someone) => {
  await someone.page.getByText(`Nenhuma ficha tem o ${WHO}.`).waitFor()
  return someone.page.locator('[role=option] b').allInnerTexts()
}
const recordsWith = async (someone: Someone, nif = NIF) =>
  (await someone.ask<{ items: Customer[] }>('GET', `${someone.company}/customers?q=${nif}`)).body.items.filter((it) => it.nif === nif)
const service = async (someone: Someone): Promise<string> => {
  const product = crypto.randomUUID()
  const made = await someone.ask('PUT', `${someone.company}/products/${product}`, { code: null, kind: 'S', description: `Arranjo ${product.slice(0, 8)}`, unit: 'un', usual: null }, { 'If-None-Match': '*' })
  assert.ok(made.status < 300, JSON.stringify(made.body))
  return product
}
const sells = async (someone: Someone) => {
  const { page } = someone
  const product = await service(someone)
  await page.getByRole('combobox', { name: /Nova linha|O que vendeu/ }).fill(product.slice(0, 8))
  // The list of before is still there while the next one comes, and a new service is always in it.
  await page.getByRole('option', { name: new RegExp(`^Arranjo ${product.slice(0, 8)}`), selected: true }).click()
  await page.getByRole('textbox', { name: 'Quantidade' }).fill('1')
  await page.getByRole('textbox', { name: 'Preço sem IVA' }).fill('24,39')
  await page.getByRole('combobox', { name: 'IVA' }).click()
  await page.getByRole('option', { name: /^23%/ }).click()
}

test('someone who only gives the NIF is a customer in one press, also if the answer gets lost, and it is on the paper as it is', async () => {
  const someone = await writing(second, { size: 'phone' })
  const { page } = someone
  await field(someone).fill(IN_THREES)
  assert.deepEqual(await offers(someone), [`Particular: usar só o ${WHO}`, 'Empresa ou atividade: juntar nome e morada', 'Consumidor final'])
  await page.getByText('Para quem é a compra?').waitFor()
  await someone.looksRight('140-so-o-nif')
  // Nobody answers for them, so Enter alone chooses none.
  assert.equal(await page.getByRole('option', { selected: true }).count(), 0)
  await field(someone).press('Enter')
  await page.getByText(WHICH_ONE).first().waitFor()
  assert.deepEqual(await recordsWith(someone), [])

  // Nobody answers, and the request only gets there after the next one.
  const asked: { path: string; body: unknown }[] = []
  await page.route('**/customers/*', async (route) => {
    const request = route.request()
    if (request.method() !== 'PUT') return route.continue()
    asked.push({ path: new URL(request.url()).pathname, body: request.postDataJSON() })
    return asked.length > 1 ? route.continue() : route.abort()
  })
  await option(someone, /^Particular/).click()
  await page.getByRole('button', { name: 'Tentar outra vez' }).click()
  await page.getByRole('button', { name: FOR_ACTIVITY }).waitFor()
  assert.equal(await field(someone).inputValue(), WHO)
  await page.unroute('**/customers/*')
  const [late] = asked
  assert.ok(late)
  // It's the same record, so the server makes no other.
  await someone.ask('PUT', late.path, late.body, { 'If-None-Match': '*' })
  const [record, ...more] = await recordsWith(someone)
  assert.deepEqual([record?.name, record?.is_taxable_person, record?.address, more], [null, false, null, []])

  await sells(someone)
  await someone.total('30,00 €')
  // The server says it in each sale, and it's below them, and never one of the things to look at.
  const warning = page.getByText('Este cliente só tem o NIF, sem nome.')
  await warning.waitFor()
  assert.equal(await page.getByRole('button', { name: /^Confira/ }).count(), 0)
  await someone.looksRight('141-escolhido')
  if (await page.getByLabel('Dinheiro', { exact: true }).count()) await page.getByLabel('Ainda não recebi').check()
  await page.getByRole('button', { name: 'Rever' }).first().click()
  await someone.title('Emitir este documento de teste?')
  await warning.waitFor()
  assert.equal(await page.getByText(/^Confira \d/).count(), 0)
  assert.equal(await page.getByText('Consumidor final').count(), 0)
  await someone.looksRight('142-rever')

  // It was for an activity after all, and they still can say it.
  await page.getByRole('button', { name: FOR_ACTIVITY }).click()
  await page.getByRole('heading', { name: `Dados do ${WHO}` }).waitFor()
  assert.equal(await page.evaluate(() => document.activeElement?.id), 'customer-name')
  assert.ok(await page.getByLabel('Empresa ou com atividade aberta').isChecked())
  await someone.looksRight('143-e-para-uma-atividade')
  await page.getByRole('button', { name: 'Cancelar' }).click()
  await page.getByRole('button', { name: 'Rever' }).first().click()
  await someone.title('Emitir este documento de teste?')
  await page.waitForTimeout(1_600)
  await page.getByRole('button', { name: 'Emitir documento de teste', exact: true }).click()
  await someone.title(/emitido$/)
  await page.locator('.paper .name').getByText(WHO, { exact: true }).waitFor()
  await page.getByRole('button', { name: 'Rascunhos e documentos' }).click()
  await someone.title('Rascunhos')
  await page.getByRole('link', { name: new RegExp(WHO) }).first().waitFor()

  // The next time the number finds them, and nothing there makes another record.
  await page.getByRole('button', { name: 'Nova fatura' }).first().click()
  await field(someone).fill(NIF)
  await page.getByRole('option', { name: new RegExp(`^${WHO}`), selected: true }).waitFor()
  assert.deepEqual(await page.locator('[role=option] b').allInnerTexts(), [WHO, FOR_ACTIVITY, 'Consumidor final'])
  await someone.looksRight('144-da-proxima-vez')
  await option(someone, FOR_ACTIVITY).click()
  await page.getByLabel('Nome', { exact: true }).fill('Ana Exemplo')
  await page.getByLabel('Morada').fill('Rua do Exemplo, 9')
  await page.getByLabel('Código postal').fill('1000-001')
  await page.getByLabel('Localidade').fill('Lisboa')
  await page.getByRole('button', { name: 'Gravar os dados' }).click()
  await page.getByText(`NIF ${NIF} · Rua do Exemplo, 9, 1000-001 Lisboa`).waitFor()
  assert.equal(await field(someone).inputValue(), 'Ana Exemplo')
  const now = await recordsWith(someone)
  assert.deepEqual(now.map((it) => [it.id, it.name, it.is_taxable_person]), [[record?.id, 'Ana Exemplo', true]])
  await someone.leaves()
})

test('a number that may be wrong stops there, and the right one goes in the same record', async () => {
  // The check digit of 12345678 is 9, so this is never the NIF of anybody. Another number could be of a real person.
  const WRONG = '123456788'
  const someone = await writing(third)
  const { page } = someone
  await field(someone).fill(WRONG)
  await page.getByText('Nenhuma ficha tem o NIF 123 456 788.').waitFor()
  await option(someone, /^Particular/).click()
  const doubt = page.getByRole('alert').filter({ hasText: 'Este NIF pode ter um engano. Confirme-o com o cliente.' })
  await doubt.waitFor()
  assert.equal(await page.getByRole('button', { name: FOR_ACTIVITY }).count(), 0)
  assert.equal(await page.getByRole('option').count(), 0)
  await someone.looksRight('145-pode-ter-um-engano')
  const [made] = await recordsWith(someone, WRONG)
  assert.ok(made)
  await page.getByRole('button', { name: 'Corrigir o número' }).click()
  assert.equal(await page.evaluate(() => document.activeElement?.id), 'customer')
  // Whoever begins the form and gives up on it still corrects the same one.
  await field(someone).fill(NIF)
  await offers(someone)
  await option(someone, /^Empresa ou atividade/).click()
  assert.equal(await page.getByLabel('NIF', { exact: true }).inputValue(), NIF)
  await page.getByRole('button', { name: 'Cancelar' }).click()
  await field(someone).fill(NIF)
  await offers(someone)
  // The first time it never gets there, and the second one only the answer gets lost.
  let tries = 0
  await page.route('**/customers/*', async (route) => {
    if (route.request().method() !== 'PUT') return route.continue()
    tries += 1
    if (tries === 2) await route.fetch()
    return tries > 2 ? route.continue() : route.abort()
  })
  await option(someone, /^Particular/).click()
  const retry = page.getByRole('button', { name: 'Tentar outra vez' })
  await retry.click()
  while (tries < 2) await page.waitForTimeout(50)
  await retry.waitFor()
  await page.unroute('**/customers/*')
  // It got there, so the list finds it now, and that is another way of ending the same correction.
  await field(someone).fill('123456')
  await option(someone, new RegExp(`^${WHO}`)).click()
  await page.getByRole('button', { name: FOR_ACTIVITY }).waitFor()
  assert.equal(await field(someone).inputValue(), WHO)
  assert.equal(await doubt.count(), 0)
  // A record is never deleted, so there is none with the wrong number.
  assert.deepEqual([(await recordsWith(someone)).map((it) => it.id), await recordsWith(someone, WRONG)], [[made.id], []])

  // The next customer is someone else, and the record of the first one stays as it is. The number may be right after all, such as one that
  // the program doesn't know, and then the person says so.
  await field(someone).fill(WRONG)
  await page.getByText('Nenhuma ficha tem o NIF 123 456 788.').waitFor()
  await option(someone, /^Particular/).click()
  await doubt.waitFor()
  await page.getByRole('button', { name: 'Está certo: usar o NIF 123 456 788' }).click()
  await page.getByRole('button', { name: FOR_ACTIVITY }).waitFor()
  assert.equal(await field(someone).inputValue(), 'NIF 123 456 788')
  const [next, ...more] = await recordsWith(someone, WRONG)
  assert.deepEqual([(await recordsWith(someone)).map((it) => it.id), next?.id === made.id, more], [[made.id], false, []])

  // Once there is an invoice with the wrong number, that record can't change, and the right number is another one. Two more of nobody.
  const [USED, RIGHT] = ['123456787', '123456786'] as const
  await field(someone).fill(USED)
  await page.getByText('Nenhuma ficha tem o NIF 123 456 787.').waitFor()
  await option(someone, /^Particular/).click()
  await doubt.waitFor()
  const [used] = await recordsWith(someone, USED)
  assert.ok(used)
  const product = await service(someone)
  const { lines } = await lineOf(someone, '12.34')
  const sale = await someone.makes({ customer: { record: used.id }, lines: lines.map((it) => ({ ...it, product_id: product })) })
  const { body: check } = await someone.ask<{ fingerprint: string; to_confirm: string[] }>('POST', `${someone.company}/drafts/${sale}/check`)
  assert.equal((await someone.ask('POST', `${someone.company}/drafts/${sale}/issue`, { fingerprint: check.fingerprint, confirmed: check.to_confirm })).status, 200)
  await page.getByRole('button', { name: 'Corrigir o número' }).click()
  await field(someone).fill(RIGHT)
  await page.getByText('Nenhuma ficha tem o NIF 123 456 786.').waitFor()
  await option(someone, /^Particular/).click()
  await page.getByRole('button', { name: 'Está certo: usar o NIF 123 456 786' }).click()
  await page.getByRole('button', { name: FOR_ACTIVITY }).waitFor()
  assert.equal(await field(someone).inputValue(), 'NIF 123 456 786')
  assert.deepEqual([(await recordsWith(someone, USED)).map((it) => it.id), (await recordsWith(someone, RIGHT)).length], [[used.id], 1])
  await someone.leaves()
})

test('the page never says that nobody was chosen while it asks if the number is right, and why Enter chose nobody is not below the list', async () => {
  const WRONG = '123456788'
  const someone = await writing(first, { size: 'phone' })
  const { page } = someone
  // With someone already there, the list is over the page.
  await option(someone, /^Consumidor final/).click()
  await field(someone).fill(NIF)
  await offers(someone)
  await field(someone).press('Enter')
  const why = page.locator('#customer-note')
  await why.getByText(WHICH_ONE).waitFor()
  const isOnTop = await why.evaluate((it) => {
    const { left, top, width, height } = it.getBoundingClientRect()
    return it.contains(document.elementFromPoint(left + width / 2, top + height / 2))
  })
  assert.ok(isOnTop, 'nothing is over the text that says why')
  await someone.looksRight('155-porque-nao-escolheu')

  await field(someone).fill(WRONG)
  await page.getByText('Nenhuma ficha tem o NIF 123 456 788.').waitFor()
  await option(someone, /^Particular/).click()
  const right = page.getByRole('button', { name: 'Está certo: usar o NIF 123 456 788' })
  await right.waitFor()
  await field(someone).press(TAB)
  assert.equal(await page.evaluate(() => document.activeElement?.textContent), 'Corrigir o número')
  // The invoice still has who was there before, and the bar would say that name.
  await page.locator('.bar').getByText('NIF por confirmar').waitFor()
  assert.equal(await page.locator('.bar').getByText('Consumidor final').count(), 0)
  await page.waitForTimeout(300)
  assert.equal(await page.getByText(HALF).count(), 0)
  await page.getByRole('button', { name: 'Rever' }).first().click()
  await page.locator('#customer-note').getByText('Falta dizer se o NIF está certo.').waitFor()
  assert.equal(await page.getByText(HALF).count(), 0)
  await someone.looksRight('156-falta-dizer')
  await right.click()
  await page.getByRole('button', { name: FOR_ACTIVITY }).waitFor()
  assert.deepEqual(await page.locator('#customer-note').allInnerTexts(), [])
  await page.locator('.bar').getByText('NIF 123 456 788').waitFor()
  await someone.leaves()
})

test('for an activity the form opens with what is known, an entity is never asked if it is a person, and who someone else made is not made again', async () => {
  const someone = await writing(first)
  const { page } = someone
  // It can be of a condominium or of an association, so it isn't said to be a company either.
  await field(someone).fill('599999977')
  await page.getByText('Nenhuma ficha tem o NIF 599 999 977.').waitFor()
  assert.deepEqual(await page.locator('[role=option] b').allInnerTexts(), ['Juntar nome e morada', 'Consumidor final'])
  assert.equal(await page.getByText('Para quem é a compra?').count(), 0)
  await someone.looksRight('146-entidade')
  await field(someone).press('Enter')
  await page.getByRole('heading', { name: 'Cliente novo' }).waitFor()
  assert.ok(await page.getByLabel('Não sei').isChecked())
  await page.getByRole('button', { name: 'Cancelar' }).click()

  // The number of whoever doesn't give theirs is the final consumer, and never a record.
  await field(someone).fill('999999990')
  await page.getByText('999 999 990 é o número de quem não dá o NIF.').waitFor()
  assert.deepEqual(await page.locator('[role=option] b').allInnerTexts(), ['Consumidor final'])
  await page.getByRole('option', { selected: true }).waitFor()
  await field(someone).press('Enter')
  await page.locator('#customer-details').getByText('Sem NIF').waitFor()
  assert.equal(await field(someone).inputValue(), 'Consumidor final')

  await field(someone).fill(NIF)
  await offers(someone)
  await option(someone, /^Empresa ou atividade/).click()
  assert.equal(await page.getByLabel('NIF', { exact: true }).inputValue(), NIF)
  assert.ok(await page.getByLabel('Empresa ou com atividade aberta').isChecked())
  await page.getByRole('button', { name: 'Cancelar' }).click()

  // Someone else makes the record while the list is open. The number is still there, and the list opens when they go to it.
  await field(someone).click()
  await offers(someone)
  const id = crypto.randomUUID()
  const made = await someone.ask('PUT', `${someone.company}/customers/${id}`, { code: null, nif: NIF, name: 'Rui Exemplo', address: null, city: null, postal_code: null, country: null, is_taxable_person: false }, { 'If-None-Match': '*' })
  assert.ok(made.status < 300, JSON.stringify(made.body))
  await option(someone, /^Particular/).click()
  await page.getByText(`NIF ${NIF} · sem morada · particular`).waitFor()
  assert.equal(await field(someone).inputValue(), 'Rui Exemplo')
  assert.deepEqual((await recordsWith(someone)).map((it) => it.id), [id])

  // Going back takes the last line, and never what the record had: the invoice goes out with what it has now.
  await sells(someone)
  await page.getByRole('button', { name: 'Completar os dados' }).click()
  await page.getByLabel('Nome', { exact: true }).fill('Rui Exemplo Novo')
  await page.getByRole('button', { name: 'Gravar os dados' }).click()
  await page.getByRole('button', { name: 'Completar os dados' }).waitFor()
  await page.getByRole('button', { name: /^Desfazer/ }).click()
  await page.getByRole('combobox', { name: 'IVA' }).getByText('Escolher').waitFor()
  assert.equal(await field(someone).inputValue(), 'Rui Exemplo Novo')
  await someone.leaves()
})
