// SPDX-License-Identifier: AGPL-3.0-or-later
// What WebKit and Firefox do in another way, and people see. The CI only has Chrome, so here it does those few things as they do. In the
// WebKit and in the Firefox of Playwright (AGENTS.md) these journeys go as they are, and that is what says that this is really like them.
import assert from 'node:assert/strict'
import { after, test } from 'node:test'
import type { Locator } from 'playwright-core'
import type { Document } from '../src/contract/types.ts'
import { BROWSER, close, first, heardIn, hears, hiddenByBars, home, lineOf, login, others, password, Someone, TAB } from './place.ts'

after(close)

/**
 * What is pressed gets no focus, and takes it from whatever has it, also from itself. The cursor goes to where a field was pressed after
 * everything else, unless the page stops it.
 */
function asWebKit(): void {
  const PRESSED = 'button, input[type=checkbox], input[type=radio]'
  let isOfPage = false
  let isPressing = false
  let from = 0
  // It's how a page knows, because nothing says it before the first press.
  Object.defineProperty(Navigator.prototype, 'vendor', { get: () => 'Apple Computer, Inc.' })
  const { focus } = HTMLElement.prototype
  HTMLElement.prototype.focus = function (how) {
    isOfPage = true
    focus.call(this, how)
    isOfPage = false
  }
  addEventListener('mousedown', ({ clientX }) => {
    isPressing = true
    from = clientX
  }, true)
  addEventListener('mousedown', ({ target, defaultPrevented }) => {
    if (!defaultPrevented && target instanceof Element && target.closest(PRESSED) && document.activeElement instanceof HTMLElement) document.activeElement.blur()
  })
  addEventListener('mouseup', () => void (isPressing = false), true)
  addEventListener('focusin', ({ target }) => {
    if (isPressing && !isOfPage && target instanceof HTMLElement && target.matches(PRESSED)) target.blur()
  }, true)
  // Whoever goes over a part of it keeps that part chosen.
  addEventListener('mouseup', ({ target, defaultPrevented, clientX }) => {
    if (!defaultPrevented && Math.abs(clientX - from) < 8 && target instanceof HTMLInputElement && target.type === 'text') target.setSelectionRange(target.value.length, target.value.length)
  })
}

/** What gets the focus stays where it is if a part of it shows, also if the rest is below a bar. */
function asFirefox(): void {
  const shows = (it: Element) => {
    const { top, bottom } = it.getBoundingClientRect()
    return bottom > 0 && top < innerHeight
  }
  const { focus } = HTMLElement.prototype
  HTMLElement.prototype.focus = function (how) {
    focus.call(this, { ...how, preventScroll: how?.preventScroll || shows(this) })
  }
  let before: number | null = null
  addEventListener('keydown', ({ key }) => void (before = key === 'Tab' ? scrollY : null), true)
  addEventListener('focusin', ({ target }) => {
    if (before === null || !(target instanceof Element)) return
    const now = scrollY
    scrollTo(0, before)
    if (!shows(target)) scrollTo(0, now)
    before = null
  }, true)
}

/** An error that the page has while it reads the sizes, which Chrome doesn't write anywhere. */
const saysErrors = () => addEventListener('error', ({ message }) => console.error(message))

/** A draft, in a browser that does this as the other one. */
async function writes(as: 'WebKit' | 'Firefox' | null, size: 'desk' | 'phone', change: Record<string, unknown> = {}): Promise<Someone> {
  const someone = await Someone.signedIn({ size })
  if (as && BROWSER === 'chrome') await someone.context.addInitScript(as === 'WebKit' ? asWebKit : asFirefox)
  await someone.context.addInitScript(saysErrors)
  const { lines: [line] } = await lineOf(someone, '10.00')
  await someone.goes(`${home(first)}/rascunhos/${await someone.makes({ lines: [{ ...line, ...change }] })}`)
  await someone.total('12,30 €')
  return someone
}

/** As a hand does it: while it presses, it moves a little. */
async function presses(field: Locator, moves = 2): Promise<void> {
  const page = field.page()
  await field.scrollIntoViewIfNeeded()
  const { x, y, width, height } = (await field.boundingBox()) ?? assert.fail('it is not on the screen')
  // Near the end of what is written, where a hand goes to change it.
  const [atX, atY] = [x + width * 0.7, y + height / 2]
  await page.mouse.move(atX, atY)
  await page.mouse.down()
  await page.mouse.move(atX - moves / 2, atY)
  await page.mouse.move(atX - moves, atY + (moves < 6 ? 1 : 0))
  await page.mouse.up()
}

for (const how of ['a click', 'a tap', 'the keyboard'] as const) {
  test(`an amount takes the place of the one that was there, and never goes in the middle of it: with ${how}`, async () => {
    const someone = await writes('WebKit', how === 'a tap' ? 'phone' : 'desk')
    const { page } = someone
    const [quantity, price] = [page.getByRole('textbox', { name: 'Quantidade' }), page.getByRole('textbox', { name: 'Preço sem IVA' })]
    const goesTo = async (field: Locator) => {
      if (how === 'a click') return presses(field)
      if (how === 'a tap') return field.tap()
      await (field === price ? quantity : page.getByRole('textbox', { name: 'Descrição' })).focus()
      await page.keyboard.press(TAB)
    }
    const has = async (field: Locator, before: string) => {
      await field.fill(before)
      await field.blur()
    }
    for (const [field, before, written] of [[price, '', '7'], [price, '-5', '3'], [price, '1234,5', '-2'], [quantity, '12', '5'], [quantity, '2', '1'], [price, '10', '11,5']] as const) {
      await has(field, before)
      await goesTo(field)
      await page.keyboard.type(written, { delay: 20 })
      assert.equal(await field.inputValue(), written, `${written} over «${before}»`)
    }
    await price.blur()
    // This is what goes in the invoice.
    await someone.total('14,15 €')
    await someone.saved()
    const id = new URL(page.url()).pathname.split('/').at(-1)
    const { body } = await someone.ask<{ lines: { quantity: string; unit_price: string }[] }>('GET', `${someone.company}/drafts/${id}`)
    assert.deepEqual(body.lines.map((it) => [Number(it.quantity), Number(it.unit_price)]), [[1, 11.5]])
    // Whoever presses it again wants to correct a part of it.
    if (how !== 'the keyboard') {
      await goesTo(price)
      await goesTo(price)
      await page.keyboard.type('9')
      const now = await price.inputValue()
      assert.deepEqual([now.length, now.replace('9', '')], [6, '11,50'])
    }
    await someone.leaves()
  })
}

/** A company, which is who can withhold tax. */
async function buyer(someone: Someone, name: string): Promise<{ record: string }> {
  const record = crypto.randomUUID()
  const { status, body } = await someone.ask('PUT', `${someone.company}/customers/${record}`, {
    code: null, nif: null, name, address: 'Rua do Exemplo, 9', city: 'Porto', postal_code: '4000-009', country: 'PT', is_taxable_person: true,
  }, { 'If-None-Match': '*' })
  assert.ok(status < 300, JSON.stringify(body))
  return { record }
}

test('an amount is written whole in every page that asks for one', async () => {
  const someone = await writes('WebKit', 'desk')
  const { page } = someone
  /** All that there are, so that a new one that does it in another way is also found. */
  const takesWhole = async (where: string, many: number) => {
    const amounts = page.locator('main input[inputmode=decimal]')
    await amounts.first().waitFor()
    assert.equal(await amounts.count(), many, where)
    // From the end: what came in decides if there is something to ask below it.
    for (const field of (await amounts.all()).reverse()) {
      await field.fill('34')
      await field.blur()
      await presses(field)
      await page.keyboard.type('7')
      assert.equal(await field.inputValue(), '7', `${where}, ${await field.getAttribute('id')}`)
    }
  }
  const { lines: [line] } = await lineOf(someone, '100.00')
  const id = await someone.makes({ customer: await buyer(someone, 'Escreve Por Cima, Lda.'), lines: [{ ...line, quantity: '50' }] })
  const { body: check } = await someone.ask<{ fingerprint: string; to_confirm: string[] }>('POST', `${someone.company}/drafts/${id}/check`)
  const issued = await someone.ask<Document>('POST', `${someone.company}/drafts/${id}/issue`, { fingerprint: check.fingerprint, confirmed: check.to_confirm })
  assert.equal(issued.status, 200, JSON.stringify(issued.body))
  const { document_number: number } = issued.body

  await someone.goes(`${home(first)}/documentos/${id}`)
  await page.getByRole('button', { name: 'Registar pagamento' }).click()
  await page.getByLabel(number, { exact: true }).fill('100')
  await page.getByLabel(number, { exact: true }).blur()
  await page.getByLabel('Sim', { exact: true }).check()
  await page.getByRole('button', { name: 'Pagou de mais do que uma maneira' }).click()
  await takesWhole('a receipt: what came in, two payments and what was withheld', 4)

  for (const [why, where] of [['O preço mudou, ou há um desconto', 'the right price in a note'], ['O cliente devolveu, ou desistiu', 'the units of a note']] as const) {
    await someone.goes(`${home(first)}/documentos/${id}`)
    await page.getByRole('button', { name: 'Corrigir ou anular' }).click()
    await page.getByRole('link', { name: why }).click()
    await takesWhole(where, 1)
  }
  await someone.leaves()
})

test('and so are the ones of a sale that was paid at once', async () => {
  // Only this company has a series of invoice-receipts.
  const bakery = others.at(-1) ?? assert.fail('no company')
  const someone = await (await Someone.arrives({ path: home(bakery) })).signIn(login, password, bakery)
  await someone.title('Rascunhos')
  const { page } = someone
  if (BROWSER === 'chrome') await someone.context.addInitScript(asWebKit)
  await someone.goes(`${home(bakery)}/rascunhos/${await someone.makes({ customer: await buyer(someone, 'Paga Logo, Lda.'), lines: [] })}`)
  const waits = page.locator('main input[inputmode=decimal]')
  const isWhole = async (name: string) => {
    const field = page.getByLabel(name)
    await field.fill('34')
    await field.blur()
    await presses(field)
    await page.keyboard.type('7')
    assert.equal(await field.inputValue(), '7', name)
  }
  await page.getByLabel('Só uma parte').check()
  await isWhole('Quanto?')
  await page.getByLabel('Dinheiro', { exact: true }).check()
  await page.getByRole('button', { name: 'Pagou de mais do que uma maneira' }).click()
  await isWhole('Quanto, em dinheiro?')
  await page.getByRole('button', { name: 'O cliente reteve imposto' }).click()
  await isWhole('Quanto ficou retido?')
  assert.ok((await waits.count()) >= 3)
  await someone.leaves()
})

test('whoever goes over a part of an amount with the mouse changes only that part', async () => {
  const someone = await writes('WebKit', 'desk')
  const { page } = someone
  const price = page.getByRole('textbox', { name: 'Preço sem IVA' })
  await price.fill('1234,50')
  await price.blur()
  // From the end of the number, to the left.
  const { x, y, width, height } = (await price.boundingBox()) ?? assert.fail('it is not on the screen')
  const end = x + width - (await price.evaluate((it) => Number.parseFloat(getComputedStyle(it).paddingRight)))
  await page.mouse.move(end - 1, y + height / 2)
  await page.mouse.down()
  for (let moved = 4; moved <= 24; moved += 4) await page.mouse.move(end - moved, y + height / 2)
  await page.mouse.up()
  await page.keyboard.type('9')
  assert.match(await price.inputValue(), /^12\d{0,2},?\d?9$/)
  await someone.leaves()
})

test('whoever moves the mouse a lot, but over nothing that is written, writes another amount', async () => {
  const someone = await writes('WebKit', 'desk')
  const { page } = someone
  const quantity = page.getByRole('textbox', { name: 'Quantidade' })
  await quantity.fill('12')
  await quantity.blur()
  // The number is at the end of the field, and nothing is written at the beginning.
  const { x, y, height } = (await quantity.boundingBox()) ?? assert.fail('it is not on the screen')
  for (const [moves, down] of [[20, 0], [0, 9], [-3, 3]] as const) {
    await page.mouse.move(x + 14, y + height / 2 - 4)
    await page.mouse.down()
    await page.mouse.move(x + 14 + moves / 2, y + height / 2 - 4 + down / 2)
    await page.mouse.move(x + 14 + moves, y + height / 2 - 4 + down)
    await page.mouse.up()
    await page.keyboard.type('5')
    assert.equal(await quantity.inputValue(), '5', `${moves} and ${down}`)
    await quantity.fill('12')
    await quantity.blur()
  }
  await someone.leaves()
})

test('whoever let go outside of an amount, and goes to it by its name, writes another one', async () => {
  // Only a phone shows the name of each field of a line.
  const someone = await writes('WebKit', 'phone')
  const { page } = someone
  const price = page.getByRole('textbox', { name: 'Preço sem IVA' })
  await price.scrollIntoViewIfNeeded()
  const { x, y, width, height } = (await price.boundingBox()) ?? assert.fail('it is not on the screen')
  await page.mouse.move(x + width / 2, y + height / 2)
  await page.mouse.down()
  await page.mouse.move(x + width / 2, y - height * 2, { steps: 4 })
  await page.mouse.up()
  await page.getByRole('textbox', { name: 'Quantidade' }).focus()
  await page.locator('label[for^=price-]').click()
  await page.keyboard.type('8')
  assert.equal(await price.inputValue(), '8')
  await someone.leaves()
})

test('whoever comes back from another tab goes on where they were, in the middle of an amount', async () => {
  const someone = await writes('WebKit', 'desk')
  const { page } = someone
  /** What the browser says when they go to another tab and come back: who has the focus is the same all along. */
  const comesBack = () => page.evaluate(async () => {
    const field = document.activeElement
    const says = (type: string, bubbles: boolean, to: EventTarget | null) => to?.dispatchEvent(new FocusEvent(type, { bubbles }))
    says('blur', false, field), says('focusout', true, field), says('blur', false, window)
    await new Promise((resolve) => setTimeout(resolve, 300))
    says('focus', false, window), says('focus', false, field), says('focusin', true, field)
    await new Promise((resolve) => setTimeout(resolve, 300))
  })
  for (const name of ['Quantidade', 'Preço sem IVA']) {
    const field = page.getByRole('textbox', { name })
    await presses(field)
    await page.keyboard.type('12')
    await comesBack()
    await page.keyboard.type('3')
    assert.equal(await field.inputValue(), '123', name)
    // The next time that they press it, it's to write another one.
    await field.blur()
    await presses(field)
    await page.keyboard.type('4')
    assert.equal(await field.inputValue(), '4', name)
  }
  await someone.leaves()
})

test('the next key goes to what was pressed, and an open list closes when something else is', async () => {
  const someone = await writes('WebKit', 'desk')
  const { page } = someone
  const [vat, more, menu] = [page.getByRole('combobox', { name: 'IVA' }), page.locator('[id^=actions-]'), page.getByRole('menu')]
  const before = await vat.innerText()
  await vat.click()
  await page.getByRole('option').first().waitFor()
  await page.keyboard.press('ArrowDown')
  await page.keyboard.press('Enter')
  await page.getByRole('option').first().waitFor({ state: 'detached' })
  assert.notEqual(await vat.innerText(), before)
  await more.click()
  await menu.waitFor()
  await vat.click()
  await menu.waitFor({ state: 'detached' })
  // The button that opened it also closes it.
  await vat.click()
  await page.waitForTimeout(100)
  assert.equal(await page.getByRole('option').count(), 0, 'the list closes')
  await more.click()
  await menu.waitFor()
  await more.click()
  await page.waitForTimeout(100)
  assert.equal(await menu.count(), 0, 'the menu closes')
  await vat.click()
  await page.getByRole('option').first().waitFor()
  await page.keyboard.press('Escape')
  await page.getByRole('option').first().waitFor({ state: 'detached' })
  await page.keyboard.press('ControlOrMeta+Enter')
  await someone.title(/^Emitir est/)
  await someone.leaves()
})

for (const [width, height] of [[320, 568], [667, 375]] as const) {
  test(`whoever uses the keyboard sees all of what has the focus: ${width} x ${height}`, async () => {
    const someone = await writes('Firefox', 'phone')
    const { page } = someone
    await page.setViewportSize({ width, height })
    assert.deepEqual(await hiddenByBars(someone), [], 'in the draft')
    await page.getByRole('combobox', { name: 'Para quem?' }).fill('exemplar')
    await page.getByRole('option', { name: /Oficina Exemplar/ }).click()
    await page.getByRole('button', { name: 'Completar os dados' }).click()
    await page.getByLabel('Localidade').waitFor()
    assert.deepEqual(await hiddenByBars(someone), [], 'in the record')
    await someone.leaves()
  })
}

for (const [starts, where] of [['below the bar at the top', 'its first line'], ['far above', 'only its end']] as const) {
  test(`what has to be done first shows where it says so, when it is ${starts} and what shows is ${where}`, async () => {
    const someone = await writes('Firefox', 'desk')
    const { page } = someone
    await page.getByRole('combobox', { name: 'Para quem?' }).fill('exemplar')
    await page.getByRole('option', { name: /Oficina Exemplar/ }).click()
    await page.getByRole('button', { name: 'Completar os dados' }).click()
    await page.getByLabel('Localidade').waitFor()
    await page.setViewportSize({ width: 1280, height: 500 })
    await page.evaluate((isFar) => {
      const { top, bottom } = document.getElementById('customer')?.getBoundingClientRect() ?? { top: 0, bottom: 0 }
      // The reason comes in above the rest, and Chrome and Firefox move the page by its height for the rest to stay where it was.
      scrollTo(0, scrollY + (isFar ? bottom - 150 : top - 40))
    }, starts === 'far above')
    // It's in the bar, always in sight, and Playwright would move the page before it presses.
    const review = (await page.getByRole('button', { name: 'Rever' }).boundingBox()) ?? assert.fail('it is not on the screen')
    await page.mouse.click(review.x + review.width / 2, review.y + review.height / 2)
    const said = page.locator('main').getByText('Acabe primeiro esta ficha: grave ou cancele.').first()
    await said.waitFor()
    await page.waitForTimeout(300)
    const { y, height } = (await said.boundingBox()) ?? assert.fail('it is not on the screen')
    const [top, bottom] = [await page.locator('.top').boundingBox(), await page.locator('.bar').boundingBox()]
    assert.ok(top && bottom && y >= top.y + top.height && y + height <= bottom.y, `it is at ${y}`)
    await someone.leaves()
  })
}

test('a description that takes more lines in a narrow screen is no error of the page', async () => {
  const someone = await writes(null, 'desk', { description: 'Serviço de apoio '.repeat(12).trim() })
  const { page } = someone
  const field = page.getByRole('textbox', { name: 'Descrição' })
  const isWhole = () => field.evaluate((it) => [it.clientHeight, it.scrollHeight <= it.clientHeight] as const)
  const heights: number[] = []
  for (const width of [640, 375]) {
    await page.setViewportSize({ width, height: 800 })
    await page.waitForTimeout(300)
    const [height, isAll] = await isWhole()
    assert.ok(isAll, `${width}`)
    heights.push(height)
  }
  assert.ok(heights[1]! > heights[0]!, `${heights}`)
  await someone.leaves()
})

test('what stays of a page that failed never has what was written in it, also after they asked to see the password', async () => {
  const someone = await Someone.arrives()
  const { page, context } = someone
  await context.addInitScript(hears)
  const secret = 'inventada-e-nunca-usada'
  // A code that lets someone in, and a password that is there to be read.
  await someone.goes(`${home(first)}/codigo`)
  await page.getByLabel('Código').fill(secret)
  const heard = [await heardIn(page)]
  await someone.goes(home(first))
  await page.getByLabel('Nome de entrada').fill(login)
  const field = page.getByLabel('Palavra-passe', { exact: true })
  await field.fill(secret)
  await page.getByRole('button', { name: 'Mostrar' }).click()
  assert.equal(await field.getAttribute('type'), 'text')
  // One letter at a time, as people write: a line for each one would say how many they are.
  await field.pressSequentially('-e-mais')
  heard.push(await heardIn(page))
  await field.fill(password)
  await page.getByRole('button', { name: 'Entrar', exact: true }).click()
  await someone.title('Rascunhos')
  await page.getByRole('button', { name: 'Nova fatura' }).first().click()
  await page.getByRole('combobox', { name: 'Para quem?' }).fill('Pessoa Inventada')
  heard.push(await heardIn(page))
  // It says that the text got there, and how long it was.
  assert.match(heard[2] ?? '', /beforeinput customer, which has 0, with 16\n.*input customer, which has 16, with 16$/m)
  const all = heard.join('\n')
  for (const written of [secret, login, password, 'Pessoa', 'Inventada']) assert.ok(!all.includes(written), written)
  // Of these, not even that someone wrote there.
  const [code = '', signIn = '', customer = ''] = heard
  for (const it of [code, signIn]) assert.doesNotMatch(it, /input|, which has/)
  assert.match(customer, /beforeinput customer/)
  await someone.leaves()
})
