// SPDX-License-Identifier: AGPL-3.0-or-later
// The whole way, in a real browser and against the real program: signing in, writing, reviewing, issuing and
// getting the PDF, and what goes wrong in between. Run it with: scripts/try-screens.py -- pnpm --dir web journey
import assert from 'node:assert/strict'
import { readFile } from 'node:fs/promises'
import { after, test } from 'node:test'
import { address, another, close, databaseOf, first, issuedWith, lineOf, login, password, psql, signsInElsewhere, Someone, TAB } from './place.ts'

after(close)

const REVIEW = 'Emitir este documento de teste?'
const ISSUE = 'Emitir documento de teste'
const ISSUED = /^Documento de teste FT FORM2026\/\d+ emitido$/
const UNKNOWN = 'Não sabemos se o documento foi emitido'
const TEST = 'Só para desenvolver, com dados inventados. Estes documentos não são faturas.'

/** The name of whoever has the focus. */
const focused = (someone: Someone) => someone.page.evaluate(() => document.activeElement?.id || document.activeElement?.tagName)

test('repeats the last invoice and issues it, with only the keyboard', async () => {
  const someone = await Someone.arrives()
  const { page } = someone
  const { keyboard } = page
  await someone.title('Entrar')
  await page.getByText(TEST).waitFor()
  await keyboard.type(login)
  await keyboard.press(TAB)
  await keyboard.type(password)
  await keyboard.press('Enter')
  await someone.title('Rascunhos')
  // From the title, the first Tab is the main button.
  await keyboard.press(TAB)
  await keyboard.press('Enter')
  await page.getByRole('combobox', { name: 'Para quem?' }).waitFor()
  assert.equal(await focused(someone), 'customer')
  await keyboard.type('oficina exemplo')
  // Enter takes what is marked, and nothing is before the list comes.
  await page.getByRole('option', { selected: true }).waitFor()
  await keyboard.press('Enter')
  await page.getByRole('option', { name: /Repetir a FT FORM2026\/3/ }).waitFor()
  await keyboard.press('Enter')
  await someone.total('492,00 €')
  const lastMonth = await page.getByText(/^Era «/).innerText()
  assert.match(lastMonth, /na FT FORM2026\/3/)
  await keyboard.press('ControlOrMeta+Enter')
  await someone.title(REVIEW)
  assert.equal(await focused(someone), 'H1')

  // Whoever goes on pressing doesn't issue.
  for (let i = 0; i < 5; i += 1) await keyboard.press('Enter')
  await keyboard.press('ControlOrMeta+Enter')
  await page.waitForTimeout(300)
  await someone.title(REVIEW)
  assert.equal(await issuedWith(someone, '492.00'), 1)

  await page.getByRole('button', { name: ISSUE }).press('Enter')
  await someone.title(/Documento de teste FT FORM2026\/\d+ emitido/)
  assert.equal(await issuedWith(someone, '492.00'), 2)
  await keyboard.press('Enter')

  // The first one is the original, and the next one says that it isn't.
  const download = page.getByRole('button', { name: 'Descarregar PDF' })
  await page.getByText('Guarde-o antes de sair desta página.').waitFor()
  for (const said of ['Descarregou o original', 'Descarregou uma 2.ª via']) {
    const [file] = await Promise.all([page.waitForEvent('download'), download.click()])
    assert.match(file.suggestedFilename(), /^FT-FORM2026-\d+\.pdf$/)
    assert.equal((await readFile(await file.path())).subarray(0, 5).toString(), '%PDF-')
    await page.getByText(said).waitFor()
  }
  await someone.leaves()
})

test('a lost answer to issuing gives the same document, and never two', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const id = await someone.makes(await lineOf(someone, '111.11'))
  await someone.goes(`${new URL(page.url()).pathname}/rascunhos/${id}/rever`)
  await someone.title(REVIEW)
  const lost = await someone.loses('**/issue')
  await page.getByRole('button', { name: ISSUE }).click()
  await someone.title(ISSUED)
  assert.equal(lost.reached, 1)
  assert.equal(await issuedWith(someone, '136.67'), 1)
  await someone.leaves()
})

test('when nobody knows if it was issued, the screen says so until there is a document', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const id = await someone.makes(await lineOf(someone, '222.22'))
  const home = new URL(page.url()).pathname
  await someone.goes(`${home}/rascunhos/${id}/rever`)
  await someone.title(REVIEW)
  // Nothing gets there, and nothing comes back, also when it looks for the document.
  await page.clock.install()
  const isDown = { issuing: true, reading: true }
  await page.route(/\/issue$/, (route) => (isDown.issuing ? route.abort() : route.continue()))
  await page.route(/\/documents\/[^/?]+$/, (route) => (isDown.reading ? route.abort() : route.continue()))
  const again = page.getByRole('button', { name: 'Emitir', exact: true })
  const nobodyAnswers = async () => {
    for (const pause of [1_000, 3_000, 8_000]) {
      await page.waitForTimeout(100)
      await page.clock.runFor(pause + 100)
    }
    await again.waitFor()
  }
  await page.getByRole('button', { name: ISSUE }).click()
  await nobodyAnswers()
  // It's no longer a question, and there is only one thing to do, with the name that the text gives it.
  await someone.title(UNKNOWN)
  assert.equal(await focused(someone), 'H1')
  await page.getByText('Carregue outra vez em «Emitir». Se já saiu, aparece o mesmo documento, e nunca um segundo.').waitFor()
  assert.deepEqual(await page.locator('main').getByRole('button').allInnerTexts(), ['Voltar a editar', 'Emitir'])
  assert.match(page.url(), /sem-resposta/)
  await someone.looksRight('10-sem-resposta')
  // Asking again without an answer says that it was done.
  await page.clock.runFor(2_000)
  // It's of when they asked. The last answer comes a minute later, and by then it could have gone out.
  await page.clock.setSystemTime(new Date('2026-12-30T10:15:55Z'))
  await again.click()
  await nobodyAnswers()
  // A moment later, the page also says it to whoever can't see it, in another element.
  await page.locator('p').filter({ hasText: 'Às 10:15 voltámos a perguntar, e ainda não o encontrámos.' }).waitFor()

  // It may be out, so nobody writes in it before someone looks. Without an answer that's all there is to say.
  await page.getByRole('button', { name: 'Voltar a editar' }).click()
  await page.getByText('Não faça outra fatura desta venda.').waitFor()
  assert.equal(await page.getByRole('textbox').count(), 0)
  isDown.reading = false
  await page.getByRole('button', { name: 'Tentar outra vez' }).click()
  await someone.title('Fatura por emitir')
  // Not finding it proves nothing, and going to the list and back doesn't forget it.
  await page.getByRole('heading', { name: UNKNOWN }).waitFor()
  await page.getByRole('link', { name: 'Atelier Modelo, Lda.' }).click()
  await page.getByText('Não sabemos se foi emitido').click()
  await page.getByRole('button', { name: 'Rever' }).click()
  await someone.title(UNKNOWN)

  isDown.issuing = false
  await page.clock.runFor(2_000)
  await again.click()
  await someone.title(ISSUED)
  assert.equal(await issuedWith(someone, '273.33'), 1)
  await someone.leaves()
})

test('the session ends in the middle, and nothing that was written is lost', async () => {
  const someone = await Someone.signedIn()
  const { page, context } = someone
  await page.getByRole('button', { name: 'Nova fatura' }).click()
  await page.getByRole('option', { name: /Consumidor final/ }).click()
  await page.getByRole('option', { name: 'Consulta' }).click()
  await page.getByRole('textbox', { name: 'Quantidade' }).fill('3')
  await someone.saved()
  await context.clearCookies()
  await page.getByRole('textbox', { name: 'Preço sem IVA' }).fill('12,50')
  await someone.title('A sua sessão acabou')
  await someone.looksRight('11-sessao-acabou')
  // Nobody else sees what was there.
  assert.equal(await page.getByRole('textbox', { name: 'Quantidade' }).isVisible(), false)
  assert.equal(await page.getByLabel('Nome de entrada').inputValue(), login)
  await page.getByLabel('Palavra-passe', { exact: true }).fill(password)
  await page.keyboard.press('Enter')
  await page.getByRole('textbox', { name: 'Preço sem IVA' }).waitFor()
  assert.equal(await page.getByRole('textbox', { name: 'Preço sem IVA' }).inputValue(), '12,50')
  await someone.saved()
  const { body } = await someone.ask<{ lines: { unit_price: string }[] }>('GET', `${someone.company}/drafts/${someone.draft}`)
  assert.equal(body.lines[0]?.unit_price, '12.50')
  await someone.leaves()
})

test('leaving right after writing loses nothing, with or without a connection', async () => {
  const someone = await Someone.signedIn()
  const { page, context } = someone
  await page.getByRole('button', { name: 'Nova fatura' }).click()
  await page.getByRole('option', { name: /Padaria Exemplo/ }).click()
  await page.getByRole('link', { name: 'Atelier Modelo, Lda.' }).click()
  await page.getByRole('list', { name: 'Rascunhos' }).getByText('Padaria Exemplo').first().waitFor()

  await page.getByRole('button', { name: 'Nova fatura' }).click()
  const option = page.getByRole('option', { name: /Oficina Exemplar/ })
  await option.waitFor()
  await context.setOffline(true)
  await option.click()
  await page.getByText('Sem ligação.').waitFor()
  await page.getByRole('link', { name: 'Atelier Modelo, Lda.' }).click()
  await page.getByText('Tem alterações por gravar').click()
  await page.getByText('Sem ligação.').waitFor()
  assert.equal(await page.getByRole('combobox', { name: 'Para quem?' }).inputValue(), 'Oficina Exemplar, Lda.')
  await context.setOffline(false)
  await page.getByRole('button', { name: 'Tentar outra vez' }).click()
  await someone.saved()
  await someone.leaves()
})

test('two tabs with the same draft never erase each other', async () => {
  const someone = await Someone.signedIn()
  const id = await someone.makes()
  const path = `${new URL(someone.page.url()).pathname}/rascunhos/${id}`
  await someone.goes(path)
  const other = await someone.context.newPage()
  await other.goto(address + path)
  const price = 'Preço sem IVA'
  await other.getByRole('textbox', { name: price }).fill('20')
  await other.getByText('24,60').first().waitFor()

  // The date and the lines are different things, so nobody asks anything.
  const { page } = someone
  await page.getByRole('button', { name: 'Escolher outra data' }).click()
  await page.getByLabel('Data da fatura').fill('30/12/2026')
  await page.getByText('Mudou as linhas noutro separador.').waitFor()
  await someone.total('24,60 €')

  // Both change the price. The person chooses.
  await other.reload()
  await other.getByRole('textbox', { name: price }).fill('30')
  await other.getByText('36,90').first().waitFor()
  await page.getByRole('textbox', { name: price }).fill('40')
  await page.getByRole('heading', { name: 'Mudou este rascunho também noutro separador' }).waitFor()
  await someone.looksRight('12-duas-pessoas')
  await page.getByRole('radio', { name: /O que escreveu/ }).check()
  await page.getByRole('button', { name: 'Ficar com isto' }).click()
  await someone.total('49,20 €')
  await someone.leaves()
})

test('without a connection it waits, and saves when it comes back', async () => {
  const someone = await Someone.signedIn()
  const { page, context } = someone
  const id = await someone.makes()
  await someone.goes(`${new URL(page.url()).pathname}/rascunhos/${id}`)
  await someone.total('12,30 €')
  await context.setOffline(true)
  await page.getByRole('textbox', { name: 'Preço sem IVA' }).fill('50')
  await page.getByText('Sem ligação.').waitFor()
  // The old total is not of what is written.
  assert.equal(await page.locator('main, footer').getByText('12,30').count(), 0)
  await page.getByRole('textbox', { name: 'Preço sem IVA' }).fill('60')
  await context.setOffline(false)
  await someone.total('73,80 €')
  await someone.leaves()
})

test('creates a customer and a service without leaving the invoice, and issues it without VAT', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  await page.getByRole('button', { name: 'Nova fatura' }).click()
  const customer = page.getByRole('combobox', { name: 'Para quem?' })
  await customer.fill('599 999 993')
  await page.getByRole('option', { name: /Cliente novo com o NIF/ }).click()
  await page.getByLabel('Nome', { exact: true }).fill('Escola Inventada')
  await page.getByRole('button', { name: 'Criar o cliente' }).click()
  // A record is never deleted, so first they see the one that has the same NIF.
  await page.getByText('Este NIF já é de Oficina Exemplo, Lda.').waitFor()
  await someone.looksRight('5-cliente-novo')
  await page.getByRole('button', { name: 'Criar outra ficha à mesma' }).click()
  const warning = page.locator('#customer-odd').getByText('A fatura precisa da morada')
  await warning.waitFor()
  await page.getByRole('button', { name: 'Compra como particular' }).click()
  await warning.waitFor({ state: 'detached' })

  await page.getByRole('combobox', { name: 'Nova linha' }).fill('Explicações')
  await page.getByRole('option', { selected: true }).waitFor()
  await page.keyboard.press('Enter')
  await someone.looksRight('6-servico-novo')
  await page.keyboard.type('h')
  await page.keyboard.press('Enter')
  await page.getByRole('textbox', { name: 'Quantidade' }).waitFor()
  await page.keyboard.type('4')
  await page.keyboard.press('Enter')
  await page.keyboard.type('15')
  await page.keyboard.press('Enter')
  // The VAT is what is missing. "i" goes to "Isento".
  await page.keyboard.press('Enter')
  await page.keyboard.press('i')
  await page.keyboard.press('Enter')
  await page.getByRole('combobox', { name: /Motivo da isenção/ }).waitFor()
  await page.getByRole('button', { name: 'Rever' }).click()
  await page.locator('main').getByText('O motivo sai na fatura, por lei').first().waitFor()
  await someone.looksRight('7-falta-o-motivo')
  await page.getByRole('combobox', { name: /Motivo da isenção/ }).click()
  await page.getByRole('option', { name: /Isento artigo 9/ }).click()
  await someone.total('60,00 €')
  await page.getByRole('button', { name: 'Rever' }).click()
  await someone.title(REVIEW)
  await page.getByText('Isento artigo 9.º do CIVA').waitFor()
  await page.getByRole('button', { name: ISSUE }).click()
  await someone.title(ISSUED)
  await someone.leaves()
})

test('three mistakes are on the review, each one takes to its field, and a future date has to be confirmed', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  await page.getByRole('button', { name: 'Nova fatura' }).click()
  await page.getByRole('option', { name: /Oficina Exemplo/ }).click()
  await page.getByRole('option', { name: /Repetir a FT/ }).click()
  await page.getByRole('textbox', { name: 'Descrição' }).fill('Consultoria, maio')
  await page.getByRole('textbox', { name: 'Preço sem IVA' }).fill('400')
  await page.getByRole('button', { name: 'Escolher outra data' }).click()
  await page.getByLabel('Data da fatura').fill('31/12/2030')
  await page.keyboard.press(TAB)
  await page.locator('main').getByText(/É 10 vezes mais/).waitFor()
  await someone.looksRight('8-avisos')
  await page.getByRole('button', { name: 'Rever' }).click()
  await someone.title(REVIEW)
  await page.getByRole('heading', { name: 'Confira 3 coisas' }).waitFor()
  // What a screen reader hears also has it, for a few seconds.
  await page.locator('main').getByText('Se emitir assim, a próxima fatura desta série não pode ter data anterior a 31 de dezembro de 2030.').waitFor()
  await someone.looksRight('9-rever-com-avisos')

  await page.getByRole('button', { name: ISSUE }).click()
  await page.getByText('Marque primeiro o que tem de confirmar.').waitFor()
  assert.equal(await focused(someone), 'confirm-future_date')

  await page.getByRole('button', { name: /10 vezes mais/ }).click()
  await someone.title('Fatura por emitir')
  assert.match((await focused(someone)) ?? '', /^price-/)
  // The Back button also comes from the review to the invoice, and nothing is lost.
  await page.getByRole('button', { name: 'Rever' }).click()
  await someone.title(REVIEW)
  await page.goBack()
  await someone.title('Fatura por emitir')
  assert.equal(await page.getByRole('textbox', { name: 'Preço sem IVA' }).inputValue(), '400,00')
  await someone.leaves()
})

test('whoever confirms the hour of the server sees which day it thinks it is', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const id = await someone.makes(await lineOf(someone, '88.88'))
  // The clock of this machine is right, so this one only says that it isn't.
  await page.route('**/check', async (route) => {
    const response = await route.fetch()
    const check = await response.json()
    await route.fulfill({ response, json: { ...check, to_confirm: ['clock_behind'], warnings: [{ code: 'clock_behind', pointer: '', field: null, line: null, value: null, detail: 'O relógio está atrasado.' }] } })
  })
  await someone.goes(`${new URL(page.url()).pathname}/rascunhos/${id}/rever`)
  await someone.title(REVIEW)
  await page.getByRole('checkbox', { name: /^Para o servidor, hoje é \d.* de 20\d\d\. Confirmei/ }).waitFor()
  await someone.leaves()
})

type Said = { code: string; pointer: string; field: null; line: number | null; value: null; detail: string }
/** The server asks to confirm something that this one doesn't know how to ask, so it's said for it. */
async function asksAbout({ page }: Someone, ...said: Said[]): Promise<{ confirmed: string[][] }> {
  const codes = [...new Set(said.map((it) => it.code))]
  const seen: { confirmed: string[][] } = { confirmed: [] }
  await page.route('**/check', async (route) => {
    const response = await route.fetch()
    const check = await response.json()
    await route.fulfill({ response, json: { ...check, to_confirm: [...check.to_confirm, ...codes], warnings: [...check.warnings, ...said] } })
  })
  await page.route('**/issue', async (route) => {
    const body = route.request().postDataJSON() as { confirmed: string[] }
    seen.confirmed.push(body.confirmed)
    await route.continue({ postData: JSON.stringify({ ...body, confirmed: body.confirmed.filter((it) => !codes.includes(it)) }) })
  })
  return seen
}

test('a draft that came from a copy is looked for before it goes out', async () => {
  const someone = await Someone.signedIn({ size: 'phone' })
  const { page } = someone
  const id = await someone.makes(await lineOf(someone, '76.54'))
  const asked: string[][] = []
  page.on('request', (request) => {
    if (request.url().endsWith('/issue')) asked.push((request.postDataJSON() as { confirmed: string[] }).confirmed)
  })
  // As `use-restored-copy` marks every draft of a copy that was put back, and with the account that it uses.
  const marks = `set session authorization open_fatura_owner; set open_fatura.company_id = '${first.id}'; update drafts set is_from_a_copy = true where id = '${id}'`
  assert.match(psql(databaseOf(first), marks), /UPDATE 1$/)
  await someone.goes(`${new URL(page.url()).pathname}/rascunhos/${id}/rever`)
  await someone.title(REVIEW)
  // At the top with the others, and where it's confirmed. There is no field to go to.
  const { warnings: [warning = assert.fail()] } = (await someone.ask<{ warnings: { code: string; detail: string }[] }>('POST', `${someone.company}/drafts/${id}/check`)).body
  assert.equal(warning.code, 'from_a_copy')
  await page.getByText(warning.detail).first().waitFor()
  assert.equal(await page.getByText(warning.detail).count(), 2)
  assert.equal(await page.getByRole('button', { name: warning.detail }).count(), 0)
  const box = page.getByRole('checkbox', { name: 'Procurei no e-mail e nos PDF, e não o encontrei.' })
  await box.waitFor()
  await someone.looksRight('14-rascunho-de-uma-copia')
  await page.waitForTimeout(1_600)
  await page.getByRole('button', { name: ISSUE }).click()
  await page.getByText('Marque primeiro o que tem de confirmar.').waitFor()
  assert.deepEqual(asked, [])
  await box.check()
  await page.getByRole('button', { name: ISSUE }).click()
  await someone.title(ISSUED)
  assert.deepEqual(asked, [['from_a_copy']])
  await someone.leaves()
})

test('a warning of two lines that the screens do not know says both next to its box', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const { lines: [line] } = await lineOf(someone, '21.21')
  const about = (number: number, detail: string): Said => ({ code: 'something_new', pointer: `/lines/${number - 1}`, field: null, line: number, value: null, detail })
  const seen = await asksAbout(someone, about(1, 'A primeira tem uma regra nova.'), about(2, 'A segunda tem outra.'))
  const id = await someone.makes({ lines: [line, { ...line, description: 'Outra', unit_price: '12.12' }] })
  await someone.goes(`${new URL(page.url()).pathname}/rascunhos/${id}/rever`)
  await someone.title(REVIEW)
  const box = page.getByRole('checkbox', { name: 'Li este aviso, e quero continuar.' })
  await box.waitFor()
  const said = page.locator('#about-something_new li')
  // Each one says which line it's about.
  const texts = await said.allInnerTexts()
  assert.equal(texts.length, 2)
  assert.match(texts[0]!, /^Linha 1.*a primeira tem uma regra nova\.$/)
  assert.match(texts[1]!, /^Linha 2.*a segunda tem outra\.$/)
  assert.equal(await box.getAttribute('aria-describedby'), 'about-something_new')
  await box.check()
  await page.waitForTimeout(1_600)
  await page.getByRole('button', { name: ISSUE }).click()
  await someone.title(ISSUED)
  assert.deepEqual(seen.confirmed, [['something_new']])
  await someone.leaves()
})

test('issues on a phone, and two taps in the same place never issue nor take the original', async () => {
  const someone = await Someone.signedIn({ size: 'phone' })
  const { page } = someone
  await page.getByRole('button', { name: 'Nova fatura' }).tap()
  await page.getByRole('option', { name: /Padaria Exemplo/ }).tap()
  await page.getByRole('option', { name: /Repetir a FT/ }).tap()
  await someone.total('123,00 €')
  const before = await issuedWith(someone, '123.00')
  const review = page.getByRole('button', { name: 'Rever' })
  const issue = page.getByRole('button', { name: ISSUE })
  const middle = async (what: typeof review) => {
    const box = (await what.boundingBox()) ?? assert.fail('no button')
    return [box.x + box.width / 2, box.y + box.height / 2] as const
  }
  // A phone as high as it takes for "Emitir" to be right below the finger that pressed "Rever".
  await review.tap()
  await someone.title(REVIEW)
  const [, high] = await middle(issue)
  await page.getByRole('button', { name: 'Voltar a editar' }).tap()
  await someone.title('Fatura por emitir')
  await page.setViewportSize({ width: 375, height: Math.round(high) + 32 })
  await someone.total('123,00 €')
  const [x, y] = await middle(review)
  await page.touchscreen.tap(x, y)
  await issue.waitFor()
  const isBelow = await page.evaluate(([x, y]) => document.elementFromPoint(x, y)?.closest('button')?.textContent, [x, y] as const)
  assert.equal(isBelow, ISSUE)
  for (let i = 0; i < 4; i += 1) {
    // Further apart than a double tap, and each one is still about the button that was there.
    await page.waitForTimeout(400)
    await page.touchscreen.tap(x, y)
  }
  await page.waitForTimeout(800)
  await someone.title(REVIEW)
  assert.equal(await issuedWith(someone, '123.00'), before)

  await page.waitForTimeout(1_600)
  await issue.scrollIntoViewIfNeeded()
  const there = (await issue.boundingBox()) ?? assert.fail('no button')
  await page.touchscreen.tap(there.x + 20, there.y + 20)
  await page.touchscreen.tap(there.x + 20, there.y + 20)
  await someone.title(ISSUED)
  for (let i = 0; i < 3; i += 1) await page.touchscreen.tap(there.x + 20, there.y + 20)
  await page.getByText('Guarde-o antes de sair desta página.').waitFor()
  assert.equal(await issuedWith(someone, '123.00'), before + 1)
  await someone.leaves()
})

/** Each press is still about the button that was there, however long someone goes on. */
for (const how of ['a finger', 'Enter'] as const) {
  test(`whoever goes on pressing "Rever" once a second never issues an invoice: with ${how}`, async () => {
    const someone = await Someone.signedIn({ size: how === 'Enter' ? 'desk' : 'phone' })
    const { page } = someone
    // One total for each, because the other one also issues its own.
    const [price, gross, shown] = how === 'Enter' ? (['62.62', '77.02', '77,02 €'] as const) : (['61.61', '75.78', '75,78 €'] as const)
    const id = await someone.makes(await lineOf(someone, price))
    const address = `${new URL(page.url()).pathname}/rascunhos/${id}`
    const review = page.getByRole('button', { name: 'Rever' })
    const issue = page.getByRole('button', { name: ISSUE })
    const middle = async (what: typeof review) => {
      const box = (await what.boundingBox()) ?? assert.fail('no button')
      return [box.x + box.width / 2, box.y + box.height / 2] as const
    }
    let press = () => page.keyboard.press('Enter')
    if (how === 'Enter') {
      await someone.goes(address)
      await someone.total(shown)
      await review.focus()
    } else {
      // A phone as high as it takes for "Emitir" to be right below the finger that pressed "Rever".
      await someone.goes(`${address}/rever`)
      await someone.title(REVIEW)
      const [, high] = await middle(issue)
      await page.setViewportSize({ width: 375, height: Math.round(high) + 32 })
      await someone.goes(address)
      await someone.total(shown)
      const [x, y] = await middle(review)
      press = () => page.touchscreen.tap(x, y)
    }
    await press()
    await someone.title(REVIEW)
    for (let times = 0; times < 10; times += 1) {
      await page.waitForTimeout(1_000)
      await press()
    }
    await page.waitForTimeout(500)
    await someone.title(REVIEW)
    assert.equal(await issuedWith(someone, gross), 0)
    // And whoever stops, and then wants it, isn't kept from it.
    await page.waitForTimeout(1_600)
    await issue.click()
    await someone.title(ISSUED)
    assert.equal(await issuedWith(someone, gross), 1)
    await someone.leaves()
  })
}

test('lines with an odd VAT are said one by one, and confirmed all at once', async () => {
  const someone = await Someone.signedIn({ size: 'phone' })
  const { page, company } = someone
  const [line] = (await lineOf(someone, '10.00')).lines
  const free = { ...line, unit_price: '0', description: 'Amostra' }
  const id = await someone.makes({
    lines: [{ ...line, description: 'Almoço', vat_percent: '13' }, { ...line, description: 'Obra em Ponta Delgada', vat_percent: '16' }, free, { ...free, description: 'Outra amostra' }],
  })
  const address = `${new URL(page.url()).pathname}/rascunhos/${id}`
  await someone.goes(`${address}/rever`)
  await someone.title(REVIEW)
  const confirm = page.getByRole('region', { name: 'Emitir' })
  await confirm.getByText('Se não sabe, pergunte ao contabilista.').waitFor()
  const said = async () => (await confirm.locator('#rates li').allInnerTexts()).map((it) => it.replace(/\s+/g, ' '))
  await confirm.locator('#rates li').nth(1).waitFor()
  const [meal = '', work = '', ...more] = await said()
  assert.match(meal, /^Linha 1, IVA: .*intermédia/i)
  assert.match(work, /^Linha 2, IVA: .*Açores/)
  assert.deepEqual(more, [])
  assert.equal(await page.getByRole('checkbox').count(), 1)
  // The sample is only a warning, and once is enough.
  assert.equal(await page.getByRole('button', { name: /fica a zero/ }).count(), 1)
  await someone.looksRight('35-iva-por-confirmar')
  await page.waitForTimeout(1_600)
  await page.getByRole('button', { name: ISSUE }).click()
  await page.getByText('Marque primeiro o que tem de confirmar.').waitFor()
  assert.equal(await page.evaluate(() => document.activeElement?.id), 'confirm-unusual_vat_rate')
  await someone.looksRight('36-confirmar-o-iva')
  assert.equal((await someone.ask('GET', `${company}/documents/${id}`)).status, 404)

  // The region was wrong, and the rate of the meal is right.
  await page.getByRole('button', { name: /^Linha 2, IVA/ }).click()
  await someone.title('Fatura por emitir')
  await page.waitForTimeout(300)
  assert.match((await page.locator(':focus').getAttribute('id')) ?? '', /^vat-/)
  await page.locator(':focus').click()
  await page.getByRole('group', { name: 'Açores' }).getByRole('option', { name: /16%/ }).click()
  await someone.saved()
  await page.getByRole('button', { name: 'Rever' }).click()
  await someone.title(REVIEW)
  await page.getByLabel('Confirmei nesta linha a região, o tipo de IVA e a taxa').check()
  assert.equal((await said()).length, 1)
  await page.waitForTimeout(1_600)
  await page.getByRole('button', { name: ISSUE }).click()
  await someone.title(ISSUED)
  const { body } = await someone.ask<Document>('GET', `${company}/documents/${id}`)
  assert.deepEqual(body.lines.slice(0, 2).map((it) => [it.tax_region, Number(it.vat_percent)]), [['PT', 13], ['PT-AC', 16]])
  await someone.leaves()
})

test('a code lets someone in, who then has to change the password, and who only reads changes nothing', async () => {
  const admin = await Someone.signedIn()
  const draft = await admin.makes()
  const invited = await admin.ask<{ code: string }>('POST', `${admin.company}/invitations`, {
    user_code: 'joana', name: 'Joana Exemplo', role: 'reader',
  })
  assert.equal(invited.status, 200)

  const reader = await Someone.arrives()
  const { page } = reader
  await page.getByRole('button', { name: 'Tenho um código' }).click()
  await page.getByLabel('Código').fill('nada disto')
  await page.getByRole('button', { name: 'Continuar' }).click()
  await page.getByText('O código não existe').waitFor()
  await page.getByLabel('Código').fill(invited.body.code)
  await page.getByRole('button', { name: 'Continuar' }).click()
  await reader.title('Convite para Atelier Modelo, Lda.')
  assert.ok(!page.url().includes(invited.body.code))
  await reader.looksRight('2-convite')
  await page.getByLabel('Invente um nome de entrada').fill('joana')
  await page.getByLabel('Invente uma palavra-passe').fill('curta')
  await page.getByRole('button', { name: 'Criar o acesso e entrar' }).click()
  await page.getByText('Tem de ter pelo menos 15 caracteres.').waitFor()
  await page.getByLabel('Invente uma palavra-passe').fill('uma frase bem comprida')
  // The code works only once. If the answer gets lost, signing in proves that it worked.
  await reader.loses('**/codes/redeem')
  await page.getByRole('button', { name: 'Criar o acesso e entrar' }).click()
  await reader.title('Rascunhos')

  assert.equal(await page.getByRole('button', { name: 'Nova fatura' }).count(), 0)
  const home = new URL(page.url()).pathname
  await reader.goes(`${home}/rascunhos/${draft}`)
  await page.getByText('O seu acesso é só de consulta.').waitFor()
  assert.equal(await page.getByRole('button', { name: ISSUE }).count(), 0)
  // The original is for the customer, and whoever only reads hears it before taking it.
  const documents = await reader.ask<{ items: { id: string; document_number: string }[] }>('GET', `${reader.company}/documents?limit=200`)
  const first = documents.body.items.find((it) => it.document_number === 'FT FORM2026/1') ?? assert.fail()
  await reader.goes(`${home}/documentos/${first.id}`)
  await page.getByText('Antes de o descarregar, fale com a empresa.').waitFor()
  await page.getByRole('button', { name: 'Descarregar o original à mesma' }).waitFor()

  const people = await admin.ask<{ items: { id: string; user_code: string }[] }>('GET', `${admin.company}/people`)
  const { id } = people.body.items.find((it) => it.user_code === 'joana') ?? assert.fail()
  assert.equal((await admin.ask('POST', `${admin.company}/people/${id}/new-password`)).status, 204)
  await page.getByRole('link', { name: 'Atelier Modelo, Lda.' }).click()
  await reader.title('A sua sessão acabou')
  await page.getByLabel('Palavra-passe', { exact: true }).fill('uma frase bem comprida')
  await page.keyboard.press('Enter')
  await reader.title('Escolha outra palavra-passe')
  await reader.looksRight('3-palavra-passe-nova')
  await page.getByLabel('Palavra-passe atual', { exact: true }).fill('uma frase bem comprida')
  await page.getByLabel('Palavra-passe nova', { exact: true }).fill('outra frase bem comprida')
  // It never got there. To know it, the page signs in again with the old one, and goes on with that session.
  await page.route('**/companies/*/password', (route) => route.abort(), { times: 1 })
  await page.getByRole('button', { name: 'Mudar a palavra-passe' }).click()
  await page.getByText('a palavra-passe continua a ser a antiga').waitFor()
  await reader.loses('**/companies/*/password')
  await page.getByRole('button', { name: 'Mudar a palavra-passe' }).click()
  await reader.title('Rascunhos')

  await page.getByRole('button', { name: /A sua conta/ }).click()
  // With only one company, there is no other to tell it from.
  await page.getByRole('menuitem', { name: 'Sair', exact: true }).click()
  await reader.title('Entrar')
  await reader.leaves()
  await admin.leaves()
})

test('a draft that someone else issued or deleted says what happened', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const home = new URL(page.url()).pathname
  const company = someone.company
  const issued = await someone.makes()
  await someone.goes(`${home}/rascunhos/${issued}`)
  await someone.total('12,30 €')
  const check = await someone.ask<{ fingerprint: string }>('POST', `${company}/drafts/${issued}/check`)
  await someone.ask('POST', `${company}/drafts/${issued}/issue`, { fingerprint: check.body.fingerprint, confirmed: [] })
  await page.getByRole('textbox', { name: 'Preço sem IVA' }).fill('99')
  // What was written is nowhere else, so it's here before the document.
  await someone.title('Este documento já foi emitido')
  await page.getByRole('region', { name: 'O que tinha escrito' }).getByText('99,00\u00a0€').waitFor()
  await page.getByRole('button', { name: 'Ver o documento' }).click()
  await page.getByText('Este rascunho já tinha sido emitido.').waitFor()
  await someone.title(/^Documento de teste FT/)

  await someone.goes(home)
  const deleted = await someone.makes()
  await someone.goes(`${home}/rascunhos/${deleted}`)
  await someone.total('12,30 €')
  await someone.ask('DELETE', `${company}/drafts/${deleted}`, undefined, { 'If-Match': '"1"' })
  await page.getByRole('textbox', { name: 'Preço sem IVA' }).fill('99')
  await someone.title('Este rascunho foi apagado')
  // Only then is another draft the right way.
  await page.getByRole('button', { name: 'Continuar num rascunho novo' }).click()
  await someone.total('121,77 €')
  assert.notEqual(someone.draft, deleted)

  await page.getByRole('button', { name: 'Apagar o rascunho' }).click()
  await page.getByRole('button', { name: 'Apagar', exact: true }).click()
  await someone.title('Rascunhos')
  await someone.leaves()
})

test('a credit note never looks like an invoice', async () => {
  const someone = await Someone.signedIn()
  const { page, company } = someone
  const home = new URL(page.url()).pathname
  const invoice = await someone.makes(await lineOf(someone, '55.55'))
  const issue = async (id: string) => {
    const { body } = await someone.ask<{ fingerprint: string }>('POST', `${company}/drafts/${id}/check`)
    const issued = await someone.ask<{ document_number: string }>('POST', `${company}/drafts/${id}/issue`, { fingerprint: body.fingerprint, confirmed: [] })
    assert.equal(issued.status, 200, JSON.stringify(issued.body))
    return issued.body.document_number
  }
  const number = await issue(invoice)
  const note = crypto.randomUUID()
  const saved = await someone.ask('PUT', `${company}/drafts/${note}/note`, {
    series_id: await someone.series('NC'), date: null, invoice_id: invoice, reason: 'Hora que não foi feita',
    correction: { everything: { units_returned: true } },
  }, { 'If-None-Match': '*' })
  assert.equal(saved.status, 201, JSON.stringify(saved.body))
  await someone.goes(home)
  await page.getByText(`Nota sobre a ${number}`).click()
  await someone.title('Emitir esta nota de crédito de teste?')
  assert.equal(await page.getByRole('button', { name: ISSUE }).count(), 0)
  await issue(note)
  await someone.goes(home)
  await page.getByText(/^Nota de crédito · NC/).click()
  await someone.title(/^Nota de crédito de teste NC/)
  await page.getByText(`Corrige a ${number}. Motivo: Hora que não foi feita`).waitFor()
  await someone.goes(home)
  await page.getByText('Com nota de crédito').waitFor()
  await someone.leaves()
})

test('a customer whose name only looks like it is never chosen by pressing Enter', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const make = (name: string, nif: string | null, city: string | null) =>
    someone.ask('PUT', `${someone.company}/customers/${crypto.randomUUID()}`, {
      code: null, nif, name, address: null, city, postal_code: null, country: city && 'PT', is_taxable_person: null,
    }, { 'If-None-Match': '*' })
  assert.equal((await make('Sapataria Andorinha', null, 'Braga')).status, 201)
  assert.equal((await make('Relojoaria Cotovia', null, null)).status, 201)
  await page.getByRole('button', { name: 'Nova fatura' }).first().click()
  const field = page.getByRole('combobox', { name: 'Para quem?' })
  const nobody = async () => {
    await page.waitForTimeout(700)
    assert.equal(await page.getByRole('button', { name: 'Completar os dados' }).count(), 0, 'someone was chosen')
    assert.equal(await page.getByRole('option', { selected: true }).count(), 0)
  }

  // Whoever writes in a hurry presses it before the list, and there is only one that looks like it.
  await field.fill('sapatria andorinja')
  await field.press('Enter')
  await nobody()
  await page.getByText('Não há «sapatria andorinja». Parecidos:').waitFor()
  await field.press('Enter')
  await page.getByText('Confirme o NIF. Crie um cliente novo só se não for nenhum destes.').first().waitFor()
  await page.getByRole('option', { name: 'Sapataria Andorinha' }).getByText('Sem NIF · Braga').waitFor()
  await nobody()
  // Nor with the list already there, however many times.
  await field.press('Enter')
  await field.press('Enter')
  await nobody()
  await page.getByRole('option', { name: 'Cliente novo: «sapatria andorinja»' }).waitFor()
  await someone.looksRight('46-so-parecidos')

  // With a number nothing is guessed.
  await field.fill('sapataria 987')
  await page.getByText('Nenhum cliente com «sapataria 987». Experimente só o nome, ou só o número.').waitFor()
  await page.getByRole('option', { name: 'Cliente novo: «sapataria 987»' }).waitFor()

  // The whole name, and only one: Enter takes it, and it also says where it is.
  await field.fill('relojoaria cotovia')
  await page.getByRole('option', { name: 'Relojoaria Cotovia' }).getByText('Sem NIF · sem localidade').waitFor()
  await page.getByRole('option', { selected: true }).waitFor()
  await field.press('Enter')
  await page.getByRole('button', { name: 'Completar os dados' }).waitFor()

  // Going there with the arrows is choosing it.
  await field.fill('sapatria andorinja')
  await page.getByText('Não há «sapatria andorinja». Parecidos:').waitFor()
  await field.press('ArrowDown')
  await field.press('Enter')
  await page.getByRole('button', { name: 'Completar os dados' }).waitFor()
  assert.equal(await field.inputValue(), 'Sapataria Andorinha')
  // Opening it again is not that search any more: these are the last ones that were invoiced.
  await field.click()
  await page.getByRole('option', { name: /Oficina Exemplo/ }).waitFor()
  assert.equal(await page.getByText('Parecidos:').count(), 0)
  await someone.leaves()
})

test('a product that only looks like it is never added by pressing Enter', async () => {
  const someone = await Someone.signedIn({ size: 'phone' })
  const { page } = someone
  const id = await someone.makes()
  await someone.goes(`${new URL(page.url()).pathname}/rascunhos/${id}`)
  await someone.total('12,30 €')
  const field = page.getByRole('combobox', { name: 'Nova linha' })
  const lines = page.getByRole('textbox', { name: 'Descrição' })
  await field.fill('repraçao')
  await field.press('Enter')
  await page.waitForTimeout(700)
  assert.equal(await lines.count(), 1, 'something was added')
  await page.getByText('Não há «repraçao». Parecidos:').waitFor()
  await field.press('Enter')
  await page.getByText('Crie um novo só se não for nenhum destes.').first().waitFor()
  await field.press('Enter')
  await page.waitForTimeout(300)
  assert.equal(await lines.count(), 1)
  assert.equal(await page.getByRole('option', { selected: true }).count(), 0)
  await page.getByRole('option', { name: /repraçao/ }).waitFor()
  await someone.looksRight('47-artigos-parecidos')
  await page.getByRole('option', { name: 'Reparação' }).click()
  await lines.nth(1).waitFor()
  assert.equal(await lines.nth(1).inputValue(), 'Reparação')
  await someone.leaves()
})

test('if a record changes after the review nothing is issued, and the person sees what changed', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const customer = `${someone.company}/customers/${crypto.randomUUID()}`
  const record = {
    code: null, nif: null, name: 'Clube Inventado', address: 'Rua Inventada, 1', city: 'Lisboa', postal_code: '1000-001',
    country: 'PT', is_taxable_person: false,
  }
  await someone.ask('PUT', customer, record, { 'If-None-Match': '*' })
  const id = await someone.makes({ customer: { record: customer.split('/').at(-1) }, ...(await lineOf(someone, '333.33')) })
  await someone.goes(`${new URL(page.url()).pathname}/rascunhos/${id}/rever`)
  await someone.title(REVIEW)
  await page.getByText('Rua Inventada, 1').waitFor()
  await someone.ask('PUT', customer, { ...record, address: 'Rua Nova, 2' }, { 'If-Match': '"1"' })
  await page.getByRole('button', { name: ISSUE }).click()
  await page.getByRole('heading', { name: 'O que mudou desde que o reviu' }).waitFor()
  await page.getByText('Os dados do cliente').waitFor()
  await page.getByText('Rua Nova, 2').waitFor()
  assert.equal(await issuedWith(someone, '410.00'), 0)
  await page.getByRole('button', { name: 'Voltar a editar' }).click()
  await page.getByText('Rua Nova, 2').waitFor()
  await page.getByRole('button', { name: 'Rever' }).click()
  await page.getByRole('button', { name: ISSUE }).click()
  await someone.title(ISSUED)
  assert.equal(await issuedWith(someone, '410.00'), 1)
  await someone.leaves()
})

test('if someone else signs in meanwhile, nothing goes out with their name', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  await another(someone, 'rui')
  const id = await someone.makes(await lineOf(someone, '444.44'))
  await someone.goes(`${new URL(page.url()).pathname}/rascunhos/${id}/rever`)
  await someone.title(REVIEW)
  await signsInElsewhere(someone, 'rui')
  await page.getByRole('button', { name: ISSUE }).click()
  await someone.title('Entrou outra pessoa neste browser')
  assert.equal(await issuedWith(someone, '546.66'), 0)
  await someone.leaves()
})

test('the totals show the cents of the PDF, and say why they may not add up next to the one that does not', async () => {
  const someone = await Someone.signedIn({ size: 'phone' })
  const { page } = someone
  const home = new URL(page.url()).pathname
  const { lines: [line] } = await lineOf(someone, '0.335')
  const [ofLines, ofAll] = [page.getByText('Calculado com os valores exatos.'), page.getByText('Os totais são calculados com os valores exatos.')]
  // Alone, 0,34 and 0,08 are not 0,41. Two of them are 0,67 and not 0,68, and the rest adds up.
  for (const { lines, net, vat, gross, why, not, at } of [
    { lines: [line], net: '0,34', vat: '0,08', gross: '0,41', why: ofAll, not: ofLines, at: 'Total' },
    { lines: [line, { ...line, description: 'Outra' }], net: '0,67', vat: '0,15', gross: '0,82', why: ofLines, not: ofAll, at: 'Sem IVA' },
  ]) {
    const id = await someone.makes({ lines })
    const adds = async (sums: string) => {
      const row = (name: string) => page.locator(`${sums} > div`).filter({ has: page.locator('dt', { hasText: name }) })
      for (const [name, amount] of [['Sem IVA', net], ['IVA 23%', vat], ['Total', gross]] as const) {
        assert.equal(await row(name).locator('dd').first().innerText(), `${amount}\u00a0€`, `${sums} ${name}`)
      }
      await row(at).locator(why).waitFor()
      assert.deepEqual([await why.count(), await not.count()], [1, 0], sums)
    }
    await someone.goes(`${home}/rascunhos/${id}`)
    await page.locator('.totals .gross dd').getByText(gross).waitFor()
    await adds('.totals dl')
    // What one unit costs is what someone wrote.
    assert.equal(await page.getByRole('textbox', { name: 'Preço sem IVA' }).first().inputValue(), '0,335')
    await someone.looksRight(`16-centimos-${lines.length}`)
    await someone.goes(`${home}/rascunhos/${id}/rever`)
    await someone.title(REVIEW)
    await adds('.sums')
    await page.getByText('× 0,335\u00a0€').first().waitFor()
    await page.locator('.sums').scrollIntoViewIfNeeded()
    await someone.looksRight(`16-centimos-${lines.length}-rever`)
    await page.waitForTimeout(1_600)
    await page.getByRole('button', { name: ISSUE }).click()
    await someone.title(ISSUED)
    await adds('.sums')
    await someone.goes(home)
    await page.getByRole('list', { name: 'Últimos documentos' }).getByText(`${gross}\u00a0€`).first().waitFor()
  }
  await someone.leaves()
})

test('very long names, many lines and cents that do not add up still fit', async () => {
  for (const size of ['desk', 'phone'] as const) {
    const someone = await Someone.signedIn({ size, look: 'dark' })
    const { page } = someone
    const home = new URL(page.url()).pathname
    const word = 'Extraordinariamente'
    const customer = crypto.randomUUID()
    await someone.ask('PUT', `${someone.company}/customers/${customer}`, {
      code: null, nif: null, name: `${word} Comprida, Sociedade de ${word}s e Associados, Unipessoal, Lda.`,
      address: `Avenida ${word} ${'Grande'.repeat(8)}, 1000`, city: word, postal_code: '1000-001', country: 'PT', is_taxable_person: null,
    }, { 'If-None-Match': '*' })
    const { lines: [line] } = await lineOf(someone, '0.335')
    const long = { ...line, description: `${word.repeat(4)} ${'serviço de apoio '.repeat(6)}`.trim() }
    const big = { ...line, quantity: '99999', unit_price: '99999.123456', description: 'Valor grande' }
    const lines = [long, line, big, ...Array.from({ length: 9 }, (_, i) => ({ ...line, description: `Fase ${i + 1}` }))]
    const id = await someone.makes({ customer: { record: customer }, lines })
    await someone.goes(`${home}/rascunhos/${id}`)
    await page.locator('.totals .gross dd').getByText('€').waitFor()
    await someone.looksRight('15-nomes-compridos')
    await someone.goes(`${home}/rascunhos/${id}/rever`)
    await someone.title(REVIEW)
    // The sum of the lines isn't this one, so the reason is with it, and not with the total to pay.
    const net = page.locator('.sums > div', { hasText: 'Sem IVA' })
    await net.getByText('Calculado com os valores exatos.').waitFor()
    await someone.looksRight('15-nomes-compridos-rever')
    await someone.goes(home)
    await page.getByRole('list', { name: 'Rascunhos' }).waitFor()
    await someone.looksRight('15-nomes-compridos-lista')
    await someone.leaves()
  }
})

for (const size of ['desk', 'phone'] as const) {
  for (const look of ['light', 'dark'] as const) {
    test(`every screen can be read, ${size}, ${look}`, async () => {
      const someone = await Someone.arrives({ size, look })
      const { page } = someone
      await someone.title('Entrar')
      await someone.looksRight('1-entrar')
      await someone.signIn(login, 'errada')
      await page.getByText('O nome ou a palavra-passe não estão certos.').waitFor()
      await someone.looksRight('1-entrar-recusado')
      await someone.signIn()
      await someone.title('Rascunhos')
      const id = await someone.makes()
      await page.reload()
      await page.getByRole('list', { name: 'Últimos documentos' }).waitFor()
      await someone.looksRight('4-rascunhos')
      const home = new URL(page.url()).pathname

      await page.getByRole('button', { name: 'Nova fatura' }).click()
      await page.getByRole('option', { name: /Oficina Exemplar/ }).waitFor()
      await someone.looksRight('5-para-quem')
      await page.getByRole('option', { name: /Oficina Exemplo/ }).click()
      await page.getByRole('option', { name: /Repetir a FT/ }).waitFor()
      await someone.looksRight('6-proposta')
      await page.getByRole('option', { name: /Repetir a FT/ }).click()
      await page.locator('.totals .gross dd').getByText('€').waitFor()
      await someone.looksRight('7-escrever')
      await page.getByRole('combobox', { name: /IVA/ }).click()
      await someone.looksRight('7-iva')
      await page.keyboard.press('Escape')
      await page.getByRole('textbox', { name: 'Preço sem IVA' }).fill('')
      await page.getByRole('textbox', { name: 'Quantidade' }).fill('dez')
      await page.getByRole('button', { name: 'Rever' }).click()
      await page.getByRole('heading', { name: 'Faltam 2 coisas para rever' }).waitFor()
      await someone.looksRight('8-faltam-coisas')

      await someone.goes(`${home}/rascunhos/${id}/rever`)
      await someone.title(REVIEW)
      await someone.looksRight('9-rever')
      await page.getByRole('button', { name: ISSUE }).click()
      await someone.title(ISSUED)
      await someone.looksRight('13-emitido')
      await Promise.all([page.waitForEvent('download'), page.getByRole('button', { name: 'Descarregar PDF' }).click()])
      await page.getByText('Descarregou o original').waitFor()
      await someone.looksRight('14-descarregado')
      await someone.leaves()
    })
  }
}

test('writing in a long invoice answers at once', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const { lines: [line] } = await lineOf(someone, '1.00')
  const id = await someone.makes({ lines: Array.from({ length: 200 }, (_, i) => ({ ...line, description: `Fase ${i + 1}` })) })
  await someone.goes(`${new URL(page.url()).pathname}/rascunhos/${id}`)
  const price = page.getByRole('textbox', { name: 'Preço sem IVA' }).nth(100)
  await price.fill('')
  // From each key until the page shows it.
  const slowest = await price.evaluate(async (field: HTMLInputElement) => {
    const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')?.set
    let slowest = 0
    for (const text of ['1', '12', '12,', '12,3', '12,34']) {
      const start = performance.now()
      set?.call(field, text)
      field.dispatchEvent(new Event('input', { bubbles: true }))
      await new Promise(requestAnimationFrame)
      await new Promise((resolve) => setTimeout(resolve))
      slowest = Math.max(slowest, performance.now() - start)
      await new Promise((resolve) => setTimeout(resolve, 50))
    }
    return slowest
  })
  console.log(`200 lines: ${Math.round(slowest)} ms from a key to the screen`)
  assert.ok(slowest < 200, `${slowest} ms`)
  await someone.leaves()
})

test('an invoice is repeated from its page, and the one that it repeats is one click away', async () => {
  const someone = await Someone.signedIn()
  const { page, company } = someone
  // A customer of its own, so that the last invoice of the others stays the same. It's also the most recent one
  // from here on, and that's why this comes after the pictures.
  const customer = crypto.randomUUID()
  await someone.ask('PUT', `${company}/customers/${customer}`, {
    code: null, nif: null, name: 'Livraria Inventada', address: null, city: null, postal_code: null, country: 'PT', is_taxable_person: false,
  }, { 'If-None-Match': '*' })
  const id = await someone.makes({ customer: { record: customer }, ...(await lineOf(someone, '77.77')) })
  const { body } = await someone.ask<{ fingerprint: string }>('POST', `${company}/drafts/${id}/check`)
  const issued = await someone.ask<{ document_number: string }>('POST', `${company}/drafts/${id}/issue`, { fingerprint: body.fingerprint, confirmed: [] })
  assert.equal(issued.status, 200, JSON.stringify(issued.body))
  const number = issued.body.document_number
  await someone.goes(`${new URL(page.url()).pathname}/documentos/${id}`)
  await someone.title(`Documento de teste ${number}`)
  // What this is never leaves the screen, even when its sentence does.
  await page.setViewportSize({ width: 1280, height: 400 })
  await page.evaluate(() => scrollTo(0, document.body.scrollHeight))
  assert.ok(await page.locator('.top').getByText('Documentos de teste').isVisible())
  const top = await page.locator('.top').boundingBox()
  assert.equal(top?.y, 0)
  await page.setViewportSize({ width: 1280, height: 800 })

  await page.getByRole('button', { name: 'Repetir', exact: true }).click()
  await someone.total('95,66 €')
  await someone.saved()
  const open = page.getByRole('button', { name: `Abrir a ${number}` })
  await open.click()
  await someone.title(`Documento de teste ${number}`)
  await page.goBack()
  await someone.title('Fatura por emitir')
  await open.waitFor()
  await someone.looksRight('17-repetida')
  await page.getByRole('button', { name: 'Rever' }).click()
  await someone.title(REVIEW)
  await page.getByRole('button', { name: /Abrir\.$/ }).click()
  await someone.title(`Documento de teste ${number}`)
  await page.goBack()
  await someone.title(REVIEW)
  assert.equal(await issuedWith(someone, '95.66'), 1)
  await someone.leaves()
})

test('a discount that is too long to calculate says what can be done here', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const { lines: [line] } = await lineOf(someone, '12.345')
  const id = await someone.makes({ lines: [{ ...line, quantity: '3.5', discount_percent: '33.333333333333333333333333' }] })
  await someone.goes(`${new URL(page.url()).pathname}/rascunhos/${id}`)
  await page.getByText('Aqui só se consegue tirar o desconto todo, e o total muda.').first().waitFor()
  await page.getByRole('button', { name: 'Tirar o desconto' }).click()
  await page.getByText('Aqui só se consegue tirar o desconto todo').first().waitFor({ state: 'detached' })
  await someone.total('53,15 €')
  await someone.leaves()
})
