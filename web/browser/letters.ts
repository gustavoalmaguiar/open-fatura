// SPDX-License-Identifier: AGPL-3.0-or-later
// Someone who chose bigger letters in the settings of the browser. It isn't the zoom of a page: only what has its size in `rem` grows, and
// with sizes in pixels nothing would change for whoever needs it (WCAG 2.2, 1.4.4).
import assert from 'node:assert/strict'
import { randomUUID } from 'node:crypto'
import { after, test } from 'node:test'
import type { Document, DraftCheck } from '../src/contract/types.ts'
import { close, first, home, lineOf, login, others, password, Someone } from './place.ts'

after(close)

/** What a page has with a size of its own, to be compared with the letters that were asked for. */
const lettersOf = ({ page }: Someone) =>
  page.evaluate(() =>
    Object.fromEntries(
      ['body', 'h1', 'button.main', '.input', '.note'].flatMap((it) => {
        const element = document.querySelector(it)
        return element ? [[it, Number.parseFloat(getComputedStyle(element).fontSize)]] : []
      }),
    ),
  )

/** What can't be read: a field or a button that is smaller than what is written in it. */
const cutOff = ({ page }: Someone) =>
  page.evaluate(() =>
    [...document.querySelectorAll<HTMLElement>('main .button, main input.input, .bar .button')].flatMap((it) =>
      it.offsetParent && !it.closest('.only-read') && (it.scrollHeight > it.clientHeight + 1 || it.scrollWidth > it.clientWidth + 1) && it.clientWidth > 0 && getComputedStyle(it).display !== 'inline'
        ? [`${it.tagName} ${it.className} ${it.textContent || (it as HTMLInputElement).value}: ${it.scrollWidth}x${it.scrollHeight} in ${it.clientWidth}x${it.clientHeight}`]
        : [],
    ),
  )

for (const [letters, size] of [[24, 'desk'], [32, 'desk'], [24, 'phone']] as const) {
  test(`with letters of ${letters} px in the browser everything grows, and nothing is cut: ${size}`, async () => {
    const someone = await Someone.signedIn({ letters, size })
    const { page } = someone
    const looks = async (name: string) => {
      const found = await lettersOf(someone)
      const usual = { body: 14, h1: 22, 'button.main': 14, '.input': size === 'phone' ? 16 : 14, '.note': 13 }
      for (const [it, now] of Object.entries(found)) assert.equal(now, (usual[it as keyof typeof usual] * letters) / 16, `${name}: ${it}`)
      assert.deepEqual(await cutOff(someone), [], name)
      await someone.looksRight(`${name}-letras-de-${letters}`)
    }
    await looks('130-inicio')
    const id = await someone.makes(await lineOf(someone, '12345.67'))
    await someone.goes(`${home(first)}/rascunhos/${id}`)
    await someone.total('15 185,17 €')
    await looks('131-rascunho')
    await page.getByRole('button', { name: 'Rever' }).first().click()
    await someone.title('Emitir este documento de teste?')
    await looks('132-rever')
    const { body } = await someone.ask<DraftCheck>('POST', `${someone.company}/drafts/${id}/check`)
    const issued = await someone.ask<Document>('POST', `${someone.company}/drafts/${id}/issue`, { fingerprint: body.fingerprint, confirmed: body.to_confirm })
    assert.equal(issued.status, 200, JSON.stringify(issued.body))
    for (const [path, name] of [
      [`documentos/${id}`, '133-documento'], [`documentos/${id}/corrigir?porque=preco`, '134-corrigir'], [`recibos/${randomUUID()}/registar?de=${id}`, '135-registar'],
      ['falta-recibo', '136-falta-recibo'], ['saft', '137-saft'], ['pessoas', '138-pessoas'], ['pessoas/convidar', '139-convidar'],
    ] as const) {
      await someone.goes(`${home(first)}/${path}`)
      await page.locator('main h1').waitFor()
      await page.locator('.skeleton').first().waitFor({ state: 'detached' })
      await looks(name)
    }
    await someone.leaves()
  })
}

/** A name or an address can be longer than any field. What always has the same size has to be all there. */
const isShort = (it: string) => !/Nome Comprido|Rua do Exemplo/.test(it)

/** Goes through the page with the keyboard, and says what stays below a bar (WCAG 2.2, 2.4.11). */
async function hiddenByBars({ page }: Someone): Promise<string[]> {
  const found: string[] = []
  await page.evaluate(() => {
    ;(document.activeElement as HTMLElement | null)?.blur()
    scrollTo(0, 0)
  })
  for (let presses = 0; presses < 80; presses += 1) {
    await page.keyboard.press('Tab')
    const at = await page.evaluate(() => {
      const it = document.activeElement
      if (!it || it === document.body) return null
      const mine = it.getBoundingClientRect()
      const bars = [...document.querySelectorAll('.top, .bar')].filter((bar) => !bar.contains(it) && getComputedStyle(bar).position === 'sticky')
      const isHidden = bars.some((bar) => {
        const { top, bottom } = bar.getBoundingClientRect()
        return mine.top < bottom - 1 && mine.bottom > top + 1
      })
      return `${isHidden ? 'hidden: ' : ''}${it.tagName} ${it.id} ${it.textContent?.slice(0, 40)}`
    })
    if (at === null) break
    if (at.startsWith('hidden')) found.push(at)
  }
  return found
}

/** Opens each list, with its field near the top of the screen and near the end, and says which one goes on below a bar. */
async function listsBelowBars({ page }: Someone): Promise<string[]> {
  const found: string[] = []
  // The customer is one of them, with nobody who has that name, so that there is also a text above the options.
  for (const field of await page.locator('main button[role=combobox], main #customer[role=combobox]').all()) {
    const isText = await field.evaluate((it) => it instanceof HTMLInputElement)
    for (const place of [0.3, 0.6]) {
      await field.evaluate((it, place) => scrollTo(0, scrollY + it.getBoundingClientRect().bottom - innerHeight * place), place)
      if (isText) await field.fill('Ninguém com este nome')
      else await field.click()
      const list = page.locator('.list.floating')
      await list.waitFor()
      if (isText) await list.getByText('Nenhum cliente com').waitFor()
      const hidden = await list.evaluate((it) => {
        const { top, bottom } = it.getBoundingClientRect()
        return [...document.querySelectorAll('.top, .bar')].filter((bar) => getComputedStyle(bar).position === 'sticky').some((bar) => {
          const mine = bar.getBoundingClientRect()
          return bottom > mine.top + 1 && top < mine.bottom - 1
        })
      })
      if (hidden) found.push(`${isText ? 'the customer' : await field.innerText()}, at ${place}`)
      await page.keyboard.press('Escape')
      await list.waitFor({ state: 'detached' })
    }
  }
  return found
}

// The last two are a phone that lies down, and what some browsers leave of it with the keyboard open.
for (const [letters, width, height] of [[20, 375, 667], [24, 360, 640], [32, 320, 568], [32, 375, 812], [16, 320, 568], [16, 667, 375], [16, 667, 200]] as const) {
  test(`the bars never hide where someone is, nor divide the total: letters of ${letters} px, in ${width} x ${height} px`, async () => {
    const someone = await Someone.signedIn({ letters, size: 'phone' })
    const { page } = someone
    await page.setViewportSize({ width, height })
    // A company without a NIF is something to look at, so the bar has one more button.
    const customer = randomUUID()
    const saved = await someone.ask('PUT', `${someone.company}/customers/${customer}`, {
      code: null, nif: null, name: `Sociedade Com Um Nome Comprido ${letters} ${width} ${height}, Lda.`, address: 'Rua do Exemplo, 9', city: 'Porto', postal_code: '4000-009', country: 'PT', is_taxable_person: true,
    }, { 'If-None-Match': '*' })
    assert.ok(saved.status < 300, JSON.stringify(saved.body))
    const id = await someone.makes({ customer: { record: customer }, ...(await lineOf(someone, '22497.06')) })
    await someone.goes(`${home(first)}/rascunhos/${id}`)
    await someone.total('27 671,38 €')
    const bar = page.locator('.bar')
    await bar.getByRole('button', { name: /^Confira 1/ }).waitFor()
    const total = bar.locator('b')
    const lines = await total.evaluate((it) => {
      const range = document.createRange()
      range.selectNodeContents(it)
      return new Set([...range.getClientRects()].map(({ top }) => Math.round(top))).size
    })
    assert.equal(lines, 1, 'the total is in one line')
    assert.deepEqual((await cutOff(someone)).filter(isShort), [])
    // Both stay there or both go with the page, also where one of the rules comes after the other.
    const positions = await page.evaluate(() => [...document.querySelectorAll('.top, .bar')].map((it) => getComputedStyle(it).position))
    assert.equal(positions.length, 2)
    assert.equal(new Set(positions).size, 1, `the bars are ${positions}`)
    // The ones that stay there leave most of the screen for writing.
    const taken = await page.evaluate(() =>
      [...document.querySelectorAll('.top, .bar')].filter((it) => getComputedStyle(it).position === 'sticky').reduce((all, it) => all + it.getBoundingClientRect().height, 0),
    )
    assert.ok(taken < height * 0.45, `the bars take ${taken} of ${height} px`)
    assert.deepEqual(await hiddenByBars(someone), [], 'in the draft')
    assert.deepEqual(await listsBelowBars(someone), [], 'the lists of the draft')
    // There the bar at the bottom is over nothing. Anywhere else, what is half below it counts as too small to be pressed.
    await page.evaluate(() => scrollTo(0, document.documentElement.scrollHeight))
    await someone.looksRight(`147-barra-${letters}-em-${width}x${height}`)
    // The record of the customer has the most fields.
    await page.getByRole('button', { name: 'Completar os dados' }).click()
    await page.getByLabel('Localidade').waitFor()
    assert.deepEqual((await cutOff(someone)).filter(isShort), [], 'in the record')
    assert.deepEqual(await hiddenByBars(someone), [], 'in the record')
    await someone.looksRight(`148-ficha-${letters}-em-${width}x${height}`)
    await someone.goes(home(first))
    await someone.title('Rascunhos')
    assert.deepEqual(await hiddenByBars(someone), [], 'in the list')
    await someone.leaves()
  })
}

for (const [letters, width, height] of [[20, 375, 667], [24, 360, 640], [32, 320, 568], [32, 1280, 800]] as const) {
  test(`the answers to how it was paid are all there: letters of ${letters} px, in ${width} px`, async () => {
    // Only this one has a series of invoice-receipts.
    const bakery = others.at(-1) ?? assert.fail('no company')
    const someone = await (await Someone.arrives({ letters, size: width < 700 ? 'phone' : 'desk', path: home(bakery) })).signIn(login, password, bakery)
    const { page } = someone
    await someone.title('Rascunhos')
    await page.setViewportSize({ width, height })
    const product = randomUUID()
    const made = await someone.ask('PUT', `${someone.company}/products/${product}`, { code: null, kind: 'S', description: `Encomenda ${letters} ${width}`, unit: 'un', usual: null }, { 'If-None-Match': '*' })
    assert.ok(made.status < 300, JSON.stringify(made.body))
    const lines = (await lineOf(someone, '22497.06')).lines.map((it) => ({ ...it, product_id: product }))
    const id = await someone.makes({ lines })
    await someone.goes(`${home(bakery)}/rascunhos/${id}`)
    const question = page.getByRole('region', { name: 'Como recebeu?' })
    const right = async (name: string) => {
      assert.deepEqual(await cutOff(someone), [], name)
      assert.deepEqual(await hiddenByBars(someone), [], name)
      assert.deepEqual(await listsBelowBars(someone), [], name)
      await question.evaluate((it) => it.scrollIntoView({ block: 'start' }))
      await someone.looksRight(`${name}-${letters}-em-${width}`)
    }
    await question.waitFor()
    assert.equal(await question.getByRole('radio').count(), 8)
    await right('149-como-recebeu')
    // The longest one: two ways, and more than what may be paid in cash.
    await question.getByLabel('Dinheiro', { exact: true }).check()
    await question.getByRole('button', { name: 'Pagou de mais do que uma maneira' }).click()
    await question.getByLabel('Quanto, em dinheiro?').fill('12671,38')
    await question.getByRole('combobox', { name: 'Qual?' }).click()
    await page.getByRole('option', { name: 'Transferência ou débito direto' }).click()
    await question.getByLabel(/^Quanto, por transferência/).fill('15000')
    await question.getByText('A lei proíbe pagar ou receber em numerário').waitFor()
    await right('150-duas-maneiras')
    await page.getByRole('button', { name: 'Rever' }).first().click()
    await someone.title('Emitir esta fatura-recibo de teste?')
    assert.deepEqual(await cutOff(someone), [])
    assert.deepEqual(await hiddenByBars(someone), [])
    await someone.looksRight(`151-rever-${letters}-em-${width}`)
    await someone.leaves()
  })
}

test('the choices of whoever only gives the NIF are all there: letters of 32 px, in 320 px', async () => {
  const someone = await Someone.signedIn({ letters: 32, size: 'phone' })
  const { page } = someone
  await page.setViewportSize({ width: 320, height: 568 })
  const right = async (name: string) => {
    assert.deepEqual(await cutOff(someone), [], name)
    assert.deepEqual(await hiddenByBars(someone), [], name)
    await someone.looksRight(name)
  }
  await page.getByRole('button', { name: 'Nova fatura' }).first().click()
  const field = page.getByRole('combobox', { name: 'Para quem?' })
  await field.fill('123456789')
  await page.getByText('Nenhuma ficha tem o NIF 123 456 789.').waitFor()
  const cut = await page.getByRole('option').evaluateAll((all) => all.filter((it) => it.scrollWidth > it.clientWidth + 1 || it.scrollHeight > it.clientHeight + 1).map((it) => it.textContent))
  assert.deepEqual(cut, [])
  await someone.looksRight('152-escolhas-do-nif')
  await page.getByRole('option', { name: /^Particular/ }).click()
  await page.getByRole('button', { name: 'É para uma atividade? Juntar nome e morada' }).waitFor()
  await right('153-so-o-nif')
  await page.getByRole('button', { name: 'É para uma atividade? Juntar nome e morada' }).click()
  await page.getByRole('heading', { name: 'Dados do NIF 123 456 789' }).waitFor()
  await right('154-e-para-uma-atividade')
  await someone.leaves()
})

test('a postal code is never divided between two lines', async () => {
  const someone = await Someone.signedIn({ size: 'phone' })
  const { page } = someone
  const customer = randomUUID()
  const saved = await someone.ask('PUT', `${someone.company}/customers/${customer}`, {
    code: null, nif: null, name: 'Morada Comprida, Lda.', address: 'Rua do Exemplo, 9', city: 'Porto', postal_code: '4000-009', country: 'PT', is_taxable_person: true,
  }, { 'If-None-Match': '*' })
  assert.ok(saved.status < 300, JSON.stringify(saved.body))
  const id = await someone.makes({ customer: { record: customer }, ...(await lineOf(someone, '31.17')) })
  for (const [path, title] of [[id, 'Fatura por emitir'], [`${id}/rever`, 'Emitir este documento de teste?']] as const) {
    await someone.goes(`${home(first)}/rascunhos/${path}`)
    await someone.title(title)
    const code = page.getByText('4000-009').first()
    await code.waitFor()
    for (let width = 320; width <= 480; width += 4) {
      await page.setViewportSize({ width, height: 700 })
      const lines = await code.evaluate((it) => {
        const texts = document.createTreeWalker(it, NodeFilter.SHOW_TEXT)
        for (let text = texts.nextNode(); text; text = texts.nextNode()) {
          const at = text.textContent?.indexOf('4000-009') ?? -1
          if (at < 0) continue
          const range = document.createRange()
          range.setStart(text, at)
          range.setEnd(text, at + '4000-009'.length)
          return new Set([...range.getClientRects()].map(({ top }) => Math.round(top))).size
        }
        return 0
      })
      assert.equal(lines, 1, `${title}, with ${width} px`)
    }
    // Whoever copies it takes it as it is.
    assert.match(await page.locator('main').innerText(), /9, 4000-009 Porto/)
  }
  await someone.leaves()
})
