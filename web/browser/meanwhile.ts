// SPDX-License-Identifier: AGPL-3.0-or-later
// What happens while something else is happening: an answer that is slow or never comes, someone else who changes the
// same thing, and people who go on writing. Run it with: scripts/try-screens.py -- pnpm --dir web journey
import assert from 'node:assert/strict'
import { after, test } from 'node:test'
import type { Locator, Page, Route } from 'playwright-core'
import type { Draft, DraftCheck, People } from '../src/contract/types.ts'
import { claims, refusal, unissued } from './claims.ts'
import { another, close, goesOnOnceOpen, hasPrice, issuedWith, lineOf, losesASale, NOT_PAID, password, readsCopies, SECRET, signsInElsewhere, Someone, stopsAfter, stopsOnce, TAB } from './place.ts'

after(close)

const REVIEW = 'Emitir este documento de teste?'
const ISSUE = 'Emitir documento de teste'
const ISSUED = /^Documento de teste FT FORM2026\/\d+ emitido$/

const focused = (someone: Someone) => someone.page.evaluate(() => document.activeElement?.id || document.activeElement?.tagName)

/** Between the bar at the top and the bottom of the screen. */
async function isInView(someone: Someone, what: Locator): Promise<boolean> {
  const box = (await what.boundingBox()) ?? assert.fail('it is not on the screen')
  return box.y >= 48 && box.y + box.height <= someone.page.viewportSize()!.height
}

/** Each request to this address takes this long, in milliseconds. */
const slow = (someone: Someone, path: RegExp, method: string, time: number) =>
  someone.page.route(path, async (route) => {
    if (route.request().method() === method) await new Promise((resolve) => setTimeout(resolve, time))
    await route.continue()
  })

/** Until the record is on its way. Before that the page looks for one that is the same, and giving up then asks for nothing. */
async function sends(page: Page, button: string): Promise<void> {
  const isSent = page.waitForRequest((it) => it.method() === 'PUT' && /\/(customers|products)\//.test(it.url()))
  await page.getByRole('button', { name: button }).click()
  await isSent
}

const read = async (someone: Someone, id: string) => (await someone.ask<Draft>('GET', `${someone.company}/drafts/${id}`)).body

/** Someone else saves the same draft. */
async function changes(someone: Someone, id: string, change: object): Promise<void> {
  const { series_id, revision } = await read(someone, id)
  const body = { series_id, date: null, customer: 'final_consumer', ...NOT_PAID, ...change }
  const saved = await someone.ask('PUT', `${someone.company}/drafts/${id}`, body, { 'If-Match': `"${revision}"` })
  assert.equal(saved.status, 200, JSON.stringify(saved.body))
}

const opens = async (someone: Someone, id: string, step = '') => {
  await someone.goes(`${new URL(someone.page.url()).pathname}/rascunhos/${id}${step}`)
  await someone.title(step ? REVIEW : 'Fatura por emitir')
}

/** A tap right after the screen changes doesn't count, and a person takes longer than that. */
const looks = (someone: Someone) => someone.page.waitForTimeout(1_600)

test('each try to issue is of the person who is looking at it', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  await another(someone, 'nuno')
  const id = await someone.makes(await lineOf(someone, '414.14'))
  await opens(someone, id, '/rever')
  const { company } = someone
  let tries = 0
  await page.route('**/issue', async (route) => {
    tries += 1
    if (tries > 1) return route.continue()
    // The first one never gets there. Then, in another tab, someone else signs in.
    await route.abort()
    await signsInElsewhere(someone, 'nuno')
  })
  await page.getByRole('button', { name: ISSUE }).click()
  await page.locator('h1:visible', { hasText: /emitido$|Entrou outra pessoa/ }).waitFor()
  await page.waitForTimeout(3_000)
  assert.equal((await someone.ask('GET', `${company}/documents/${id}`)).status, 404)
  assert.equal(tries, 1)
  await someone.title('Entrou outra pessoa neste browser')
  await someone.leaves()
})

for (const from of ['the company', 'the list of companies'] as const) {
  test(`what someone left unsaved is not saved by whoever comes next, signing out from ${from}`, async () => {
    const someone = await Someone.signedIn()
    const { page } = someone
    const other = from === 'the company' ? 'olga' : 'otto'
    await another(someone, other)
    const id = await someone.makes(await lineOf(someone, '17.17'))
    await opens(someone, id)
    await someone.total('21,12 €')
    const { company } = someone
    await page.clock.install()
    const isDown = { now: true }
    await page.route(/\/drafts\/[^/]+$/, (route) => (isDown.now && route.request().method() === 'PUT' ? route.abort() : route.continue()))
    await page.getByRole('textbox', { name: 'Preço sem IVA' }).fill('18')
    await page.clock.runFor(700)
    await page.getByText('Sem ligação.').waitFor()
    if (from === 'the company') {
      await page.getByRole('button', { name: /A sua conta/ }).click()
      await page.getByRole('menuitem', { name: 'Sair' }).click()
    } else {
      await choosesAnother(someone)
      await page.getByRole('button', { name: 'Sair', exact: true }).click()
    }
    await page.getByText('Há alterações que ainda não conseguimos gravar.').waitFor()
    await page.getByRole('button', { name: 'Sair à mesma' }).click()
    await someone.title('Entrar')
    isDown.now = false
    await someone.signIn(other, SECRET)
    await someone.title('Rascunhos')
    for (let i = 0; i < 6; i += 1) {
      await page.clock.runFor(10_000)
      await page.waitForTimeout(100)
    }
    const { body } = await someone.ask<Draft>('GET', `${company}/drafts/${id}`)
    assert.deepEqual([body.lines[0]?.unit_price, body.changed_by?.name], ['17.17', 'rita'])
    await someone.leaves()
  })
}

for (const size of ['phone', 'desk'] as const) {
  test(`a version that nobody saw is not issued by pressing again, ${size}`, async () => {
    const someone = await Someone.signedIn({ size })
    const { page } = someone
    const price = size === 'phone' ? '101.01' : '102.02'
    const [line] = (await lineOf(someone, price)).lines
    const others = [{ ...line, unit_price: '1', description: 'Deslocação' }, { ...line, unit_price: '2', description: 'Material' }]
    const id = await someone.makes({ lines: [line, ...others] })
    await opens(someone, id, '/rever')
    await looks(someone)
    await changes(someone, id, { lines: [{ ...line, description: 'Outra coisa' }, ...others] })
    const issue = page.getByRole('button', { name: ISSUE })
    const place = async (what: Locator) => {
      await what.scrollIntoViewIfNeeded()
      const box = (await what.boundingBox()) ?? assert.fail('nothing to press')
      return [box.x + Math.min(30, box.width / 2), box.y + Math.min(20, box.height / 2)] as const
    }
    const press = async () => {
      const [x, y] = await place(issue)
      if (size === 'phone') await page.touchscreen.tap(x, y)
      else await page.mouse.click(x, y)
    }
    /** Says how many clicks in a row this is, because how the browser counts them depends on how fast this goes. */
    const clicks = async (what: Locator, clickCount: number) => {
      await page.mouse.move(...(await place(what)))
      await page.mouse.down({ clickCount })
      await page.mouse.up({ clickCount })
    }
    await press()
    const said = page.getByRole('heading', { name: 'O que mudou desde que o reviu' })
    await said.waitFor()
    await page.getByText('Outra coisa').waitFor()
    const wasInView = await isInView(someone, said)
    const focus = await page.evaluate(() => document.activeElement?.className)
    await looks(someone)
    await press()
    await page.waitForTimeout(1_000)
    assert.equal((await someone.ask('GET', `${someone.company}/documents/${id}`)).status, 404)
    assert.deepEqual([wasInView, focus], [true, 'notices'])
    await page.getByText('Marque primeiro o que tem de confirmar.').waitFor()
    assert.equal(await focused(someone), 'confirm-changed')
    if (size === 'phone') await someone.looksRight('18-mudou-entretanto')
    await looks(someone)
    const tick = page.getByLabel('Já revi esta versão, com o que mudou.')
    // At once: for the browser that's a double click, and for the person they are two things.
    await page.evaluate(() => {
      const counts: number[] = []
      Object.assign(window, { counts })
      addEventListener('click', (event) => counts.push(event.detail), true)
    })
    await clicks(tick, 1)
    await clicks(issue, 2)
    assert.deepEqual(await page.evaluate(() => (window as never as { counts: number[] }).counts), [1, 2])
    await someone.title(ISSUED)
    await page.getByText('Outra coisa').waitFor()
    await someone.leaves()
  })
}

test('a lost answer says so where it can be seen, and a draft that changed since then can still be issued', async () => {
  const someone = await Someone.signedIn({ size: 'phone' })
  const { page } = someone
  const [line] = (await lineOf(someone, '19.19')).lines
  const id = await someone.makes({ lines: [line, { ...line, unit_price: '1' }, { ...line, unit_price: '2' }] })
  await opens(someone, id, '/rever')
  await looks(someone)
  await page.clock.install()
  const isDown = { now: true }
  await page.route(/\/(issue|documents\/[^/?]+)$/, (route) => (isDown.now ? route.abort() : route.continue()))
  await page.getByRole('button', { name: ISSUE }).tap()
  for (const pause of [1_000, 3_000, 8_000]) {
    await page.waitForTimeout(100)
    await page.clock.runFor(pause + 100)
  }
  const title = page.getByRole('heading', { level: 1, name: 'Não sabemos se o documento foi emitido' })
  await title.waitFor()
  assert.ok(await isInView(someone, title))
  assert.ok(await isInView(someone, page.getByText('Carregue outra vez em «Emitir».')))

  isDown.now = false
  await changes(someone, id, await lineOf(someone, '20.20'))
  await page.clock.runFor(2_000)
  const again = page.getByRole('button', { name: 'Emitir', exact: true })
  await again.tap()
  await page.getByRole('heading', { name: 'O que mudou desde que o reviu' }).waitFor()
  await title.waitFor()
  await page.getByText('20,20').first().waitFor()
  await page.clock.runFor(2_000)
  await page.getByLabel('Já revi esta versão, com o que mudou.').check()
  await again.tap()
  await someone.title(ISSUED)
  assert.equal(await issuedWith(someone, '24.85'), 1)
  await someone.leaves()
})

/** What the page says now that only someone who knows what happened could say. */
const saidOf = async ({ page }: Someone) => {
  const said = await page.locator('main').innerText()
  return claims.filter((it) => said.includes(it))
}

// The first request issued it, and its answer got lost. What the server says of the ones after it is only of them.
for (const { code, own, amount, gross } of [
  { code: 'try_again', own: 'O servidor está ocupado.', amount: '23.01', gross: '28.30' },
  { code: 'other_entry', own: 'Alguém entrou outra vez neste browser a meio.', amount: '23.02', gross: '28.31' },
  { code: 'signing_unavailable', own: 'O programa que assina os documentos não respondeu.', amount: '23.03', gross: '28.33' },
  { code: 'signed_out', own: 'A sessão acabou a meio. Já entrou outra vez.', amount: '23.06', gross: '28.36' },
  // Pressing again does nothing until someone solves it, so nobody is told that it goes out.
  { code: 'company_unavailable', own: 'Depois de resolvido, carregue outra vez em «Emitir».', amount: '23.07', gross: '28.38' },
  { code: 'second_copy_stopped', own: 'a cópia de segurança noutra máquina parou', amount: '23.16', gross: '28.49' },
]) {
  test(`after a lost answer, a refusal says nothing of the request before it: ${code}`, async () => {
    const someone = await Someone.signedIn()
    const { page } = someone
    const id = await someone.makes(await lineOf(someone, amount))
    await opens(someone, id, '/rever')
    await someone.title(REVIEW)
    let asked = 0
    await page.route('**/issue', async (route) => {
      asked += 1
      if (code === 'signed_out' && asked > 1) await someone.context.clearCookies()
      if (asked > 1) return route.fulfill(refusal(code))
      await route.fetch()
      await route.abort()
    })
    await page.route(`**/documents/${id}`, (route) => route.abort())
    await page.waitForTimeout(1_600)
    await page.getByRole('button', { name: ISSUE }).click()
    if (code === 'signed_out') {
      await someone.title('A sua sessão acabou')
      await page.getByLabel('Palavra-passe', { exact: true }).fill(password)
      await page.keyboard.press('Enter')
    }
    await page.getByRole('heading', { level: 1, name: 'Não sabemos se o documento foi emitido' }).waitFor({ timeout: 30_000 })
    assert.deepEqual(await saidOf(someone), [])
    // What helps to know what to do is still there, in words that say nothing of the result.
    await page.getByText(own).waitFor()
    assert.equal(await page.getByText('sai em nome de').count(), code === 'company_unavailable' || code === 'second_copy_stopped' ? 0 : 1)
    await someone.looksRight(`46-nao-sabemos-${code}`)
    await page.unroute(`**/documents/${id}`)
    assert.equal(await issuedWith(someone, gross), 1)
    await page.unroute('**/issue')
    await page.waitForTimeout(1_600)
    await page.getByRole('button', { name: 'Emitir', exact: true }).click()
    await someone.title(ISSUED)
    assert.equal(await issuedWith(someone, gross), 1)
    await someone.leaves()
  })
}

test('whoever comes back to write is not told that nothing went out either', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const { id, place } = await asksInVain(someone, '23.05')
  // The server is busy when the page looks for the document, and that says nothing of whether there is one.
  await page.route(`**/documents/${id}`, (route) => route.fulfill(refusal('try_again')))
  await page.getByRole('link', { name: 'Atelier Modelo, Lda.' }).click()
  await someone.title('Rascunhos')
  await goesInside(someone, place)
  await someone.title('Não sabemos se o documento foi emitido')
  await page.getByText('O servidor está ocupado.').waitFor()
  assert.deepEqual(await saidOf(someone), [])
  await page.getByText('Pode ter sido emitido, como estava quando o reviu.').waitFor()
  await someone.looksRight('46-nao-sabemos-ao-voltar')
  await page.unroute(`**/documents/${id}`)
  await page.getByRole('button', { name: 'Tentar outra vez' }).click()
  await someone.title('Fatura por emitir')
  await someone.leaves()
})

test('while a request is on its way, nothing from before it says that the document did not go out', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const id = await someone.makes(await lineOf(someone, '23.04'))
  // As whoever opens the address that another page left.
  await someone.goes(`${new URL(page.url()).pathname}/rascunhos/${id}/rever?sem-resposta`)
  await someone.title(REVIEW)
  const before = page.getByText('Alguém já carregou em «Emitir» neste documento.')
  await before.waitFor()
  // It issues, and the answer takes its time.
  let arrives = () => {}
  const held = new Promise<void>((resolve) => { arrives = resolve })
  let goesOut = () => {}
  const isOut = new Promise<void>((resolve) => { goesOut = resolve })
  await page.route('**/issue', async (route) => {
    const response = await route.fetch()
    goesOut()
    await held
    await route.fulfill({ response })
  })
  await page.waitForTimeout(1_600)
  await page.getByRole('button', { name: ISSUE }).click()
  await page.getByRole('button', { name: 'A emitir…' }).waitFor()
  // However long the server takes.
  await isOut
  await page.waitForTimeout(500)
  assert.deepEqual([await issuedWith(someone, '28.34'), await saidOf(someone), await before.count()], [1, [], 0])
  arrives()
  await someone.title(ISSUED)
  await someone.leaves()
})

// Loading the page again forgets that it asked, and what the server says of reading isn't of what was asked before.
const BUSY = 'O servidor está ocupado. Tente outra vez daqui a pouco.'
// When it's busy, what comes first fails first.
const READINGS = [
  ['who is there', /\/session$/, 'Não conseguimos saber se já entrou'],
  ['the company', /\/app\/companies\/[^/]+$/, null],
  ['the draft', /\/drafts\/[^/]+$/, 'Não conseguimos abrir este rascunho agora'],
  ['what the server thinks of it', /\/check$/, 'Não conseguimos abrir este rascunho agora'],
] as const
for (const [what, path, heading] of READINGS) {
  test(`whoever loads the page again, and can't read ${what}, hears that it may be out`, async () => {
    const someone = await Someone.signedIn()
    const { page } = someone
    const id = await someone.makes(await lineOf(someone, '23.08'))
    await opens(someone, id, '/rever')
    await someone.title(REVIEW)
    // Once it's out there is no draft to check, so there the request is the one that got lost.
    if (what === 'what the server thinks of it') await page.route('**/issue', (route) => route.abort())
    else await someone.loses('**/issue', 9)
    await page.route(`**/documents/${id}`, (route) => route.abort())
    await page.waitForTimeout(1_600)
    await page.getByRole('button', { name: ISSUE }).click()
    await page.getByText('Estamos a perguntar outra vez').waitFor()
    await page.route(path, (route) => route.fulfill(refusal('try_again')))
    await page.reload()
    await page.getByText('Se já carregou em «Emitir», pode ter saído: não faça outra fatura nem outra nota desta venda.').waitFor()
    if (heading) await page.getByRole('heading', { name: heading }).waitFor()
    // The name of the page, the one of the tab, and what a screen reader says are the same.
    if (heading?.includes('rascunho')) {
      await someone.title('Documento')
      assert.match(await page.title(), /· Documento$/)
    }
    for (const it of unissued) assert.ok(!(await page.title()).includes(it) && !(await page.locator('body').innerText()).includes(it), it)
    assert.deepEqual(await saidOf(someone), [])
    if (what !== 'what the server thinks of it') {
      await someone.looksRight(`46-nao-se-le-${READINGS.findIndex(([it]) => it === what)}`)
      await page.unrouteAll()
      await page.getByRole('button', { name: 'Tentar outra vez' }).click()
      await page.getByText('Este rascunho já tinha sido emitido.').waitFor()
    }
    await someone.leaves()
  })
}

// The invoice is out, whether or not the page heard it, and these pages can't be read.
for (const isLost of [true, false]) {
  test(`right after an invoice goes out, a page that can't be read says nothing of it${isLost ? ', and the answer got lost' : ''}`, async () => {
    const someone = await Someone.signedIn()
    const { page } = someone
    const amount = isLost ? '23.11' : '23.12'
    const id = await someone.makes(await lineOf(someone, amount))
    const place = new URL(page.url()).pathname
    await opens(someone, id, '/rever')
    await someone.title(REVIEW)
    if (isLost) await someone.loses('**/issue', 9)
    await page.route(`**/documents/${id}`, (route) => (isLost ? route.abort() : route.fulfill(refusal('try_again'))))
    await page.waitForTimeout(1_600)
    await page.getByRole('button', { name: ISSUE }).click()
    if (isLost) await page.getByText('Estamos a perguntar outra vez').waitFor()
    else await page.getByText(BUSY).waitFor()
    assert.deepEqual(await saidOf(someone), [])
    await page.unroute(`**/documents/${id}`)
    await page.route(/\/(documents|drafts)(\/[^/]+)?(\?.*)?$/, (route) => (route.request().method() === 'GET' ? route.fulfill(refusal('try_again')) : route.fallback()))
    if (!isLost) {
      // A button that only goes to another page begins nothing else.
      await page.getByRole('button', { name: 'Rascunhos e documentos' }).click()
      await page.getByText(BUSY).first().waitFor()
      assert.deepEqual(await saidOf(someone), [])
    }
    for (const address of [place, `${place}/documentos/${id}`]) {
      await someone.goes(address)
      await page.getByText(BUSY).first().waitFor()
      assert.deepEqual(await saidOf(someone), [], address)
    }
    await page.unrouteAll()
    await page.getByRole('button', { name: 'Tentar outra vez' }).click()
    await someone.title(/^Documento de teste FT FORM2026\/\d+/)
    await someone.leaves()
  })
}

test('nobody goes back to write in what may be out, before the page looks', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  // Someone else had asked, and it only went out after this page was open.
  const id = await someone.makes(await lineOf(someone, '23.13'))
  const place = new URL(page.url()).pathname
  await someone.goes(`${place}/rascunhos/${id}/rever?sem-resposta`)
  await page.getByText('Pode estar a sair agora.').waitFor()
  await page.route(`**/documents/${id}`, (route) => route.fulfill(refusal('try_again')))
  await page.getByRole('button', { name: 'Voltar a editar' }).click()
  await someone.title('Não sabemos se o documento foi emitido')
  // Whoever reads it may not be who asked.
  await page.getByText('Alguém já carregou em «Emitir» neste documento, e pode ter saído.').waitFor()
  assert.equal(await page.getByText('quando o reviu').count(), 0)
  for (const it of unissued) assert.ok(!(await page.title()).includes(it) && !(await page.locator('body').innerText()).includes(it), it)
  assert.deepEqual(await saidOf(someone), [])
  await page.unrouteAll()
  await page.getByRole('button', { name: 'Tentar outra vez' }).click()
  await someone.title('Fatura por emitir')

  // Nobody had asked, and someone else issued it while it was being reviewed.
  const other = await someone.makes(await lineOf(someone, '23.14'))
  await someone.goes(`${place}/rascunhos/${other}/rever`)
  await someone.title(REVIEW)
  const { body: check } = await someone.ask<DraftCheck>('POST', `${someone.company}/drafts/${other}/check`)
  assert.equal((await someone.ask('POST', `${someone.company}/drafts/${other}/issue`, { fingerprint: check.fingerprint, confirmed: check.to_confirm })).status, 200)
  await page.getByRole('button', { name: 'Voltar a editar' }).click()
  await page.getByText('Este rascunho já tinha sido emitido.').waitFor()
  await someone.leaves()
})

test('whoever loads the page again while the request is slow gets there by themselves', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const id = await someone.makes(await lineOf(someone, '23.09'))
  await opens(someone, id, '/rever')
  await someone.title(REVIEW)
  // The server only gets to it after the page that asked is gone.
  let sent: object | null = null
  await page.route('**/issue', (route) => {
    sent = route.request().postDataJSON() as object
  }, { times: 1 })
  await page.waitForTimeout(1_600)
  // The button changes before anything leaves, because the page asks first who is there.
  const leaves = page.waitForRequest('**/issue')
  await page.getByRole('button', { name: ISSUE }).click()
  await leaves
  await page.reload()
  await page.getByText('Alguém já carregou em «Emitir» neste documento. Pode estar a sair agora.').waitFor()
  await someone.looksRight('46-pode-estar-a-sair')
  assert.equal((await someone.ask('POST', `${someone.company}/drafts/${id}/issue`, sent ?? assert.fail('nothing was asked'))).status, 200)
  await someone.title(/^Documento de teste FT FORM2026\/\d+$/)
  // Nobody was at the page when it changed, so it's also said.
  await page.locator('.only-read[role=status]').getByText('Já saiu, e está aberto.').waitFor({ state: 'attached' })
  assert.equal(await issuedWith(someone, '28.40'), 1)
  await someone.leaves()
})

test('after the time that a request can take, the page says what happens to whoever asks', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const id = await someone.makes(await lineOf(someone, '23.10'))
  await page.clock.install()
  await someone.goes(`${new URL(page.url()).pathname}/rascunhos/${id}/rever?sem-resposta`)
  await page.getByText('Pode estar a sair agora.').waitFor()
  /** Everything that a screen reader was told. */
  await page.evaluate(() => {
    const all: string[] = []
    Object.assign(globalThis, { told: all })
    const place = document.querySelector('.only-read[role=status]')
    if (place) new MutationObserver(() => all.push(place.textContent ?? '')).observe(place, { childList: true, characterData: true, subtree: true })
  })
  const said = () => page.evaluate(() => (globalThis as unknown as { told: string[] }).told.join(' '))
  const looked: string[] = []
  let answered = 0
  page.on('request', (request) => void (request.url().endsWith(`/documents/${id}`) && looked.push(request.url())))
  for (const end of ['requestfinished', 'requestfailed'] as const) page.on(end as 'requestfinished', (request) => void (request.url().endsWith(`/documents/${id}`) && (answered += 1)))
  for (let i = 0; i < 20; i += 1) {
    await page.clock.runFor(5_100)
    // The next look only begins to count after this one has its answer, however long it takes.
    for (let waits = 0; waits === 0 || answered < looked.length; waits += 1) {
      assert.ok(waits < 100, 'one of them never ends')
      await page.waitForTimeout(60)
    }
  }
  await page.getByText('Se carregar em «Emitir documento de teste», aparece o mesmo documento, e nunca um segundo. Se ainda não existir, sai em nome de rita.').waitFor()
  assert.equal(await page.getByText('Pode estar a sair agora.').count(), 0)
  // It shows at once, and it's said a moment later.
  await page.clock.runFor(1_000)
  assert.ok((await said()).includes('Se ainda não existir, sai em nome de rita.'))
  // Slowly, and not forever.
  assert.ok(looked.length >= 10 && looked.length <= 20, `${looked.length} times`)
  const { length } = looked
  await page.clock.runFor(30_000)
  assert.equal(looked.length, length)
  await someone.leaves()
})

test('a draft that was deleted after a lost answer is not asked for again, and what it had can go on', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const { id } = await losesASale(someone, '94.94')
  const { revision } = await read(someone, id)
  const deleted = await someone.ask('DELETE', `${someone.company}/drafts/${id}`, undefined, { 'If-Match': `"${revision}"` })
  assert.equal(deleted.status, 204)
  await looks(someone)
  await page.getByRole('button', { name: 'Emitir', exact: true }).click()
  // Nothing went out, and nothing can go out of that one any more.
  await someone.title('Este rascunho foi apagado')
  await page.getByRole('button', { name: 'Continuar num rascunho novo' }).click()
  await someone.title('Fatura por emitir')
  await someone.saved()
  assert.notEqual(someone.draft, id)
  await hasPrice(someone, `${someone.company}/drafts/${someone.draft}`, 94.94)
  assert.equal(await issuedWith(someone, '116.78'), 0)
  await someone.leaves()
})

test('nothing is chosen before the list is there, whatever comes after Enter', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const id = await someone.makes({ customer: 'missing', lines: [] })
  await opens(someone, id)
  await slow(someone, /\/customers\?/, 'GET', 1_000)
  const customer = page.getByRole('combobox', { name: 'Para quem?' })
  const isMissing = async (text: string) => {
    await page.waitForTimeout(1_800)
    assert.equal(await page.locator('#customer-details').count(), 0, text)
    assert.equal(await customer.inputValue(), text)
  }
  // One that has just that, and one that is always there.
  for (const text of ['oficina exemplo', 'consumidor final']) {
    await customer.fill(text)
    await customer.press('Enter')
    await customer.press('ArrowDown')
    await isMissing(text)
  }
  // While it's still coming, the page says so. It isn't an error once the list is there.
  await customer.fill('padaria')
  await customer.press('Enter')
  await page.getByText('Ainda estamos a procurar. Quando a lista aparecer, carregue outra vez.').first().waitFor()
  await page.getByRole('option', { selected: true }).waitFor()
  assert.equal(await page.locator('#customer-note').count(), 0)
  // What they went to with the arrows was of the list before, and this one doesn't have it.
  await customer.fill('formação de outra pessoa')
  await customer.press('ArrowDown')
  await page.waitForTimeout(1_800)
  await customer.press('Enter')
  await page.getByText('A lista mudou, e o que tinha marcado já não está nela. Escolha outra vez.').first().waitFor()
  await isMissing('formação de outra pessoa')
  await someone.leaves()
})

test('giving up a search never repeats the last invoice', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const id = await someone.makes({ customer: 'missing', lines: [] })
  await opens(someone, id)
  await page.getByRole('combobox', { name: 'Para quem?' }).fill('oficina exemplo')
  await page.getByRole('option', { name: /^Oficina Exemplo/ }).click()
  await slow(someone, /\/products\?/, 'GET', 1_000)
  // With no lines it's the first thing there, whole, and it's what Enter takes when nothing is written.
  const line = page.getByRole('combobox', { name: 'Nova linha' })
  const lines = page.getByRole('textbox', { name: 'Descrição' })
  await page.getByRole('option', { name: /Repetir a FT/ }).waitFor()
  for (const key of ['Escape', 'ArrowDown']) {
    await line.fill('consultoria')
    await line.press('Enter')
    await line.press(key)
    await page.waitForTimeout(1_800)
    assert.equal(await lines.count(), 0, key)
  }
  await someone.leaves()
})

test('a late answer never takes the place of what someone chose after it', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const id = await someone.makes({ customer: 'missing', ...(await lineOf(someone, '10.00')) })
  // As if there were too many customers for the ones that were invoiced last to be among them.
  await page.route(/\/customers\?/, (route) => route.fulfill({ json: { items: [], next: null, approximate: false } }))
  await slow(someone, /\/customers\/[^/?]+$/, 'GET', 2_000)
  await opens(someone, id)
  const customer = page.getByRole('combobox', { name: 'Para quem?' })
  const stays = async (value: string) => {
    await page.waitForTimeout(3_000)
    assert.equal(await customer.inputValue(), value)
  }
  await page.getByRole('option', { name: /Padaria Exemplo/ }).click()
  await page.getByRole('option', { name: /Consumidor final/ }).click()
  await stays('Consumidor final')
  await customer.click()
  await page.getByRole('option', { name: /Padaria Exemplo/ }).click()
  await customer.fill('outra coisa')
  await stays('outra coisa')
  // One that doesn't open says it where everyone can see it, until they do something else.
  await customer.fill('')
  await page.unroute(/\/customers\/[^/?]+$/)
  await page.route(/\/customers\/[^/?]+$/, (route) => route.abort())
  await page.getByRole('option', { name: /Padaria Exemplo/ }).click()
  await page.locator('.notice.bad').waitFor()
  assert.equal(await page.locator('#customer-details').count(), 0)
  await customer.fill('mais uma')
  await page.locator('.notice.bad').waitFor({ state: 'detached' })
  await someone.leaves()
})

test('while a draft can not be saved it says why, and it is saved by itself when it can', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const id = await someone.makes(await lineOf(someone, '10.00'))
  await opens(someone, id)
  const path = new RegExp(`/drafts/${id}$`)
  const price = page.getByRole('textbox', { name: 'Preço sem IVA' }).first()
  for (const [code, why, value] of [
    ['second_copy_stopped', 'Agora não se consegue gravar, porque a cópia de segurança noutra máquina parou. Avise quem gere este programa.', '12'],
    ['try_again', 'O servidor está ocupado.', '13'],
    ['internal_error', 'Algo falhou no servidor.', '14'],
    [null, 'Sem ligação.', '15'],
  ] as const) {
    await page.route(path, (route) => (route.request().method() !== 'PUT' ? route.fallback() : code ? route.fulfill(refusal(code)) : route.abort()))
    await price.fill(value)
    await page.getByText(`${why} O que escreveu está nesta página, e tentamos gravar outra vez.`, { exact: true }).waitFor()
    if (code) assert.equal(await page.getByText('Sem ligação').count(), 0, code)
    await someone.looksRight(`47-por-gravar-${code ?? 'sem-ligacao'}`)
    // Nobody presses anything.
    await page.unroute(path)
    await someone.saved()
    assert.equal(Number((await read(someone, id)).lines[0]?.unit_price), Number(value), code ?? 'no answer')
  }
  await someone.leaves()
})

test('giving up while the page still looks for the same customer creates nobody, and says nothing', async () => {
  const someone = await Someone.signedIn()
  const { page, company } = someone
  await opens(someone, await someone.makes({ customer: 'missing', ...(await lineOf(someone, '10.00')) }))
  await page.getByRole('combobox', { name: 'Para quem?' }).fill('Cliente Por Pedir')
  await page.getByRole('option', { name: /Cliente novo: «Cliente Por Pedir»/ }).click()
  await slow(someone, /\/customers\?/, 'GET', 800)
  const hasLooked = page.waitForResponse((it) => it.url().includes('/customers?'))
  await page.getByRole('button', { name: 'Criar o cliente' }).click()
  await page.getByRole('button', { name: 'Cancelar' }).click()
  await hasLooked
  await page.waitForTimeout(500)
  assert.equal(await page.getByText('pode ter ficado criada').count(), 0)
  assert.deepEqual((await someone.ask<{ items: unknown[] }>('GET', `${company}/customers?q=${encodeURIComponent('Cliente Por Pedir')}`)).body.items, [])
  await someone.leaves()
})

test('giving up while a customer is created chooses nobody later', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const id = await someone.makes({ customer: 'missing', ...(await lineOf(someone, '10.00')) })
  await opens(someone, id)
  await slow(someone, /\/customers\/[^/]+$/, 'PUT', 1_500)
  const customer = page.getByRole('combobox', { name: 'Para quem?' })
  await customer.fill('Cliente Desistido')
  await page.getByRole('option', { name: /Cliente novo: «Cliente Desistido»/ }).click()
  await sends(page, 'Criar o cliente')
  await page.getByRole('button', { name: 'Cancelar' }).click()
  await page.getByText('A ficha de «Cliente Desistido» pode ter ficado criada.').waitFor()
  await customer.fill('consumidor final')
  await page.getByRole('option', { name: /^Consumidor final/ }).click()
  await page.waitForTimeout(2_500)
  assert.equal(await customer.inputValue(), 'Consumidor final')
  await someone.leaves()
})

test('after a save got no answer, a refusal of the next one says that the first may have been done', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const id = await someone.makes({ customer: 'missing', ...(await lineOf(someone, '10.00')) })
  await opens(someone, id)
  const BEFORE = 'A tentativa anterior ficou sem resposta, e pode ter ficado feita.'
  /** It gets there and nobody hears it, and from then on the server is busy. */
  const loses = async (path: RegExp, method: string) => {
    let asked = 0
    await page.route(path, async (route) => {
      if (route.request().method() !== method) return asked > 0 ? route.fulfill(refusal('not_found')) : route.fallback()
      asked += 1
      if (asked > 1) return route.fulfill(refusal('try_again'))
      await route.fetch()
      await route.abort()
    })
  }
  const twice = async (button: string, first: string, again = button) => {
    await page.getByRole('button', { name: button, exact: true }).click()
    await page.getByText(first).waitFor()
    await page.getByRole('button', { name: again, exact: true }).click()
    await page.getByText(BEFORE).waitFor()
    assert.deepEqual(await saidOf(someone), [], button)
  }
  await loses(/\/customers\/[^/?]+$/, 'PUT')
  await page.getByRole('combobox', { name: 'Para quem?' }).fill('Cliente Sem Resposta')
  await page.getByRole('option', { name: /Cliente novo: «Cliente Sem Resposta»/ }).click()
  await twice('Criar o cliente', 'O servidor não respondeu, e não sabemos se ficou gravado.')
  await someone.looksRight('47-gravacao-repetida')
  await page.getByRole('button', { name: 'Cancelar' }).click()

  await loses(/\/products\/[^/?]+$/, 'PUT')
  await page.getByRole('combobox', { name: 'Nova linha' }).fill('Artigo sem resposta')
  await page.getByRole('option', { name: /Artigo sem resposta/ }).click()
  await page.getByRole('button', { name: 'h', exact: true }).click()
  await twice('Criar e juntar à fatura', 'O servidor não respondeu, e não sabemos se ficou gravado.')
  await page.getByRole('button', { name: 'Cancelar' }).click()

  await someone.saved()
  await loses(/\/drafts\/[^/?]+$/, 'DELETE')
  await page.getByRole('button', { name: 'Apagar o rascunho' }).click()
  await twice('Apagar', 'O servidor não respondeu.', 'Tentar outra vez')
  await someone.leaves()
})

test('whoever opens a record after asking to review stays with it', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const { items } = (await someone.ask<{ items: { id: string }[] }>('GET', `${someone.company}/customers?q=exemplar`)).body
  const id = await someone.makes({ customer: { record: items[0]?.id }, ...(await lineOf(someone, '51.51')) })
  await opens(someone, id)
  await someone.saved()
  await slow(someone, /\/drafts\/[^/]+$/, 'PUT', 1_500)
  const description = page.getByRole('textbox', { name: 'Descrição' })
  await description.fill('Mudada antes de rever')
  await page.getByRole('button', { name: 'Rever' }).click()
  await page.getByRole('button', { name: /^(Completar|Corrigir) os dados$/ }).click()
  await page.getByLabel('Morada').fill('Rua que ainda não acabei')
  await page.waitForTimeout(3_000)
  await someone.title('Fatura por emitir')
  assert.equal(await page.getByLabel('Morada').inputValue(), 'Rua que ainda não acabei')
  // Asking again, with nothing else in between, goes there.
  await page.getByRole('button', { name: 'Cancelar' }).click()
  await page.waitForTimeout(300)
  await page.getByRole('button', { name: 'Rever' }).click()
  await someone.title(REVIEW)
  await someone.leaves()
})

test('creating again what was given up on makes only one', async () => {
  const someone = await Someone.signedIn()
  const { page, company } = someone
  const id = await someone.makes({ customer: 'missing', ...(await lineOf(someone, '10.00')) })
  await opens(someone, id)
  await slow(someone, /\/(customers|products)\/[^/]+$/, 'PUT', 1_200)
  const many = async (what: string, q: string) => (await someone.ask<{ items: unknown[] }>('GET', `${company}/${what}?q=${encodeURIComponent(q)}`)).body.items.length
  const customer = page.getByRole('combobox', { name: 'Para quem?' })
  const writes = async () => {
    await customer.fill('Cliente Repetido')
    await page.getByRole('option', { name: /Cliente novo: «Cliente Repetido»/ }).click()
  }
  await writes()
  await sends(page, 'Criar o cliente')
  await page.getByRole('button', { name: 'Cancelar' }).click()
  await writes()
  await page.getByRole('button', { name: 'Criar o cliente' }).click()
  // The one of before is there by now, and it's the same.
  await page.getByText('Já tem um cliente chamado Cliente Repetido').waitFor()
  await someone.looksRight('48-cliente-que-ja-existe')
  assert.equal(await many('customers', 'Cliente Repetido'), 1)
  await page.getByRole('button', { name: 'Cancelar' }).click()

  const line = page.getByRole('combobox', { name: 'Nova linha' })
  const lines = page.getByRole('textbox', { name: 'Descrição' })
  for (const time of ['first', 'again']) {
    // What they wrote is still in the field.
    await line.click()
    await line.fill('Serviço Repetido')
    await page.getByRole('option', { name: /Criar «Serviço Repetido»/ }).click()
    await page.getByLabel('Unidade', { exact: true }).fill('un')
    if (time === 'again') {
      await page.getByRole('button', { name: 'Criar e juntar à fatura' }).click()
      continue
    }
    await sends(page, 'Criar e juntar à fatura')
    await page.getByRole('button', { name: 'Cancelar' }).click()
    await page.getByText('«Serviço Repetido» pode ter ficado criado. Se o criar outra vez, igual, fica só um.').waitFor()
  }
  await lines.nth(1).waitFor()
  await page.waitForTimeout(1_500)
  assert.equal(await lines.count(), 2)
  assert.equal(await many('products', 'Serviço Repetido'), 1)
  await someone.leaves()
})

test('a service that was refused never writes over another one', async () => {
  const someone = await Someone.signedIn()
  const { page, company } = someone
  await opens(someone, await someone.makes(await lineOf(someone, '10.00')))
  const line = page.getByRole('combobox', { name: 'Nova linha' })
  const lines = page.getByRole('textbox', { name: 'Descrição' })
  const unit = page.getByLabel('Unidade', { exact: true })
  const creates = page.getByRole('button', { name: 'Criar e juntar à fatura' })
  const begins = async (name: string) => {
    await line.click()
    await line.fill(name)
    await page.getByRole('option', { name: `Criar «${name}»` }).click()
  }
  // Without a unit it's refused, and she decides that it's another one.
  await begins('Corte')
  await creates.click()
  // The cursor goes to what is missing.
  await page.locator('.record [aria-invalid=true]:focus').waitFor()
  await page.locator('.record').getByLabel('Nome', { exact: true }).fill('Corte grande')
  await unit.fill('un')
  await creates.click()
  await lines.nth(1).waitFor()
  await begins('Corte')
  await unit.fill('un')
  await creates.click()
  await lines.nth(2).waitFor()
  assert.deepEqual([await lines.nth(1).inputValue(), await lines.nth(2).inputValue()], ['Corte grande', 'Corte'])
  const { items } = (await someone.ask<{ items: { description: string }[] }>('GET', `${company}/products?q=corte`)).body
  assert.deepEqual(items.map((it) => it.description).sort(), ['Corte', 'Corte grande'])

  // The answer gets lost after the server creates it. Asking again is the same one, and changing it is another one, and she hears it.
  const lost = await someone.loses(/\/products\/[^/]+$/ as unknown as string)
  await begins('Madeixas')
  await unit.fill('un')
  await creates.click()
  await page.locator('.record .notice').waitFor()
  assert.equal(lost.reached, 1)
  await page.locator('.record').getByLabel('Nome', { exact: true }).fill('Madeixas finas')
  await creates.click()
  await lines.nth(3).waitFor()
  await page.getByText('«Madeixas» pode ter ficado criado. Se o criar outra vez, igual, fica só um.').waitFor()
  await someone.leaves()
})

test('a refusal never takes the cursor from whoever is already writing somewhere else', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  await opens(someone, await someone.makes(await lineOf(someone, '10.00')))
  const form = page.locator('.record')
  const wrong = form.locator('[aria-invalid=true]')
  const here = () => page.evaluate(() => (document.activeElement as HTMLInputElement).value)
  // A service without its unit, which is what the server asks for.
  await slow(someone, /\/(products|customers)\/[^/?]+$/, 'PUT', 1_000)
  const line = page.getByRole('combobox', { name: 'Nova linha' })
  await line.fill('Pintura de portas')
  await page.getByRole('option', { name: 'Criar «Pintura de portas»' }).click()
  await page.getByRole('button', { name: 'Criar e juntar à fatura' }).click()
  const name = form.getByLabel('Nome', { exact: true })
  await name.click()
  await name.press('End')
  await page.keyboard.type(' e janelas de madeira', { delay: 90 })
  await wrong.waitFor()
  assert.equal(await here(), 'Pintura de portas e janelas de madeira')
  assert.equal(await form.getByLabel('Unidade', { exact: true }).inputValue(), '')
  // Whoever is waiting for it is taken there.
  await page.getByRole('button', { name: 'Criar e juntar à fatura' }).click()
  await form.locator('[aria-invalid=true]:focus').waitFor()
  await page.getByRole('button', { name: 'Cancelar' }).click()

  // The same with a customer.
  await page.getByRole('combobox', { name: 'Para quem?' }).fill('Porta Aberta')
  await page.getByRole('option', { name: 'Cliente novo: «Porta Aberta»' }).click()
  await form.getByLabel('Nome', { exact: true }).fill('')
  await form.getByRole('button', { name: 'Criar o cliente' }).click()
  await form.getByLabel('Localidade').click()
  await page.keyboard.type('Vila Nova de Exemplo', { delay: 90 })
  await wrong.first().waitFor()
  assert.equal(await here(), 'Vila Nova de Exemplo')
  assert.equal(await form.getByLabel('Nome', { exact: true }).inputValue(), '')
  await someone.leaves()
})

test('what someone goes on writing in a record after asking to save it is not lost', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const id = await someone.makes({ customer: 'missing', ...(await lineOf(someone, '10.00')) })
  await opens(someone, id)
  const form = page.locator('.record')
  const lines = page.getByRole('textbox', { name: 'Descrição' })
  await slow(someone, /\/(products|customers)\/[^/?]+$/, 'PUT', 1_000)
  await page.getByRole('combobox', { name: 'Para quem?' }).fill('Continua a Escrever')
  await page.getByRole('option', { name: 'Cliente novo: «Continua a Escrever»' }).click()
  await form.getByRole('button', { name: 'Criar o cliente' }).click()
  await form.getByLabel('Localidade').click()
  await page.keyboard.type('Vila Nova de Exemplo', { delay: 90 })
  // It's already saved, without the place, and the form is still there with it.
  await page.getByText('A ficha já ficou gravada, mas sem o que escreveu depois.').waitFor()
  assert.equal(await form.getByLabel('Localidade').inputValue(), 'Vila Nova de Exemplo')
  assert.equal(await page.getByRole('combobox', { name: 'Nova linha' }).inputValue(), '')
  await form.getByRole('button', { name: 'Gravar os dados' }).click()
  await page.locator('#customer-details').waitFor()
  await page.getByText('Vila Nova de Exemplo').first().waitFor()
  await someone.saved()
  const { items } = (await someone.ask<{ items: { name: string; city: string }[] }>('GET', `${someone.company}/customers?q=continua%20a%20escrever`)).body
  assert.deepEqual(items.map((it) => [it.name, it.city]), [['Continua a Escrever', 'Vila Nova de Exemplo']])

  // A service goes in the invoice as it was asked for, and what came after that stays in the line.
  await page.getByRole('combobox', { name: 'Nova linha' }).fill('Montagem')
  await page.getByRole('option', { name: 'Criar «Montagem»' }).click()
  await form.getByLabel('Unidade', { exact: true }).fill('un')
  await form.getByRole('button', { name: 'Criar e juntar à fatura' }).click()
  const name = form.getByLabel('Nome', { exact: true })
  await name.click()
  await name.press('End')
  await page.keyboard.type(' de duas estantes novas', { delay: 90 })
  await lines.nth(1).waitFor()
  const line = await lines.nth(1).inputValue()
  assert.match(line, /^Montagem de d/)
  await page.getByText('Foi criado como estava quando carregou no botão: «Montagem», em un.').waitFor()
  // None of it went to another field.
  assert.deepEqual([await page.getByRole('textbox', { name: 'Quantidade' }).nth(1).inputValue(), await page.getByRole('combobox', { name: 'Nova linha' }).inputValue()], ['', ''])
  await someone.leaves()
})

test('giving up on a record that is already being saved says so, and the invoice shows what stayed', async () => {
  const someone = await Someone.signedIn()
  const { page, company } = someone
  const made = await someone.ask('PUT', `${company}/customers/${crypto.randomUUID()}`, {
    code: null, name: 'Morada Antiga, Lda.', nif: null, address: 'Rua de Antes, 1', postal_code: '4000-001', city: 'Porto', country: 'PT', is_taxable_person: false,
  }, { 'If-None-Match': '*' })
  assert.equal(made.status, 201, JSON.stringify(made.body))
  await opens(someone, await someone.makes({ customer: 'missing', ...(await lineOf(someone, '10.00')) }))
  await page.getByRole('combobox', { name: 'Para quem?' }).fill('Morada Antiga')
  await page.getByRole('option', { name: /^Morada Antiga, Lda\./ }).click()
  await page.getByText('Rua de Antes, 1').waitFor()
  await page.getByRole('button', { name: /^(Corrigir|Completar) os dados$/ }).click()
  await page.locator('.record').getByLabel('Morada', { exact: true }).fill('Rua de Agora, 2')
  await slow(someone, /\/customers\/[^/?]+$/, 'PUT', 1_500)
  await page.getByRole('button', { name: 'Gravar os dados' }).click()
  await page.waitForTimeout(500)
  await page.getByRole('button', { name: 'Cancelar' }).click()
  await page.getByText('Já tinha mandado gravar a ficha de «Morada Antiga, Lda.»').waitFor()
  await page.getByText('Rua de Agora, 2').waitFor()
  await someone.leaves()
})

test('a service that already exists is not created again without asking', async () => {
  const someone = await Someone.signedIn()
  const { page, company } = someone
  await opens(someone, await someone.makes(await lineOf(someone, '10.00')))
  const form = page.locator('.record')
  const lines = page.getByRole('textbox', { name: 'Descrição' })
  const begins = async () => {
    await page.getByRole('combobox', { name: 'Nova linha' }).fill('Afinação de portas')
    await page.getByRole('option', { name: 'Criar «Afinação de portas»' }).click()
    await form.getByLabel('Unidade', { exact: true }).fill('un')
  }
  const many = async () => (await someone.ask<{ items: { description: string }[] }>('GET', `${company}/products?q=afinacao%20de%20portas`)).body.items.length
  await begins()
  // From another tab, after this one looked for it.
  const made = await someone.ask('PUT', `${company}/products/${crypto.randomUUID()}`, { code: null, kind: 'S', description: 'Afinação de Portas', unit: 'h', usual: null }, { 'If-None-Match': '*' })
  assert.equal(made.status, 201, JSON.stringify(made.body))
  assert.equal(await many(), 1)
  await form.getByRole('button', { name: 'Criar e juntar à fatura' }).click()
  await page.getByText('Já há um chamado «Afinação de Portas», em h.').waitFor()
  assert.equal(await many(), 1)
  await page.getByRole('button', { name: 'Usar esse' }).click()
  await lines.nth(1).waitFor()
  assert.deepEqual([await lines.nth(1).inputValue(), await many()], ['Afinação de Portas', 1])
  await someone.leaves()
})

test('giving up while a service is created adds nothing later', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  await opens(someone, await someone.makes(await lineOf(someone, '10.00')))
  await slow(someone, /\/products\/[^/]+$/, 'PUT', 1_500)
  await page.getByRole('combobox', { name: 'Nova linha' }).fill('Serviço Desistido')
  await page.getByRole('option', { name: /Criar «Serviço Desistido»/ }).click()
  await page.getByLabel('Unidade', { exact: true }).fill('un')
  await sends(page, 'Criar e juntar à fatura')
  await page.getByRole('button', { name: 'Cancelar' }).click()
  await page.waitForTimeout(2_500)
  assert.equal(await page.getByRole('textbox', { name: 'Descrição' }).count(), 1)
  await someone.leaves()
})

/** What is still going when the person goes somewhere else, whose answer used to take them back. */
const GOING: Record<string, (someone: Someone, id: string) => Promise<unknown>> = {
  'was going to the review': async (someone, id) => {
    const { page } = someone
    await opens(someone, id)
    await someone.saved()
    await slow(someone, /\/drafts\/[^/]+$/, 'PUT', 1_500)
    await page.getByRole('textbox', { name: 'Descrição' }).fill('Mudada à pressa')
    await page.getByRole('button', { name: 'Rever' }).click()
  },
  'was deleting a draft': async (someone, id) => {
    const { page } = someone
    await opens(someone, id)
    await slow(someone, /\/drafts\/[^/]+$/, 'DELETE', 1_500)
    await page.getByRole('button', { name: 'Apagar o rascunho' }).click()
    await page.getByRole('button', { name: 'Apagar', exact: true }).click()
  },
  'was signing out': async (someone) => {
    const { page } = someone
    await slow(someone, /\/session$/, 'DELETE', 1_500)
    await page.getByRole('button', { name: /A sua conta/ }).click()
    await page.getByRole('menuitem', { name: 'Sair', exact: true }).click()
  },
}
for (const [what, begins] of Object.entries(GOING)) {
  test(`whoever ${what} and went somewhere else stays there`, async () => {
    const someone = await Someone.signedIn()
    const { page } = someone
    const id = await someone.makes(await lineOf(someone, '48.48'))
    await begins(someone, id)
    await page.waitForTimeout(100)
    await goesInside(someone, '/entrar')
    await page.waitForTimeout(3_000)
    assert.equal(new URL(page.url()).pathname, '/entrar')
    await someone.leaves()
  })
}

test('what is written while a customer is created stays, and so does the focus', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const id = await someone.makes({ customer: 'missing', ...(await lineOf(someone, '10.00')) })
  await opens(someone, id)
  await page.getByRole('combobox', { name: 'Para quem?' }).fill('Cliente Lento')
  await page.getByRole('option', { name: /Cliente novo: «Cliente Lento»/ }).click()
  await slow(someone, /\/customers\/[^/]+$/, 'PUT', 2_500)
  await page.getByRole('button', { name: 'Criar o cliente' }).click()
  const quantity = page.getByRole('textbox', { name: 'Quantidade' })
  const price = page.getByRole('textbox', { name: 'Preço sem IVA' })
  await quantity.fill('7')
  await price.fill('55')
  await page.locator('#customer-details').waitFor()
  const focus = await focused(someone)
  assert.deepEqual([await quantity.inputValue(), await price.inputValue()], ['7', '55'])
  await someone.total('473,55 €')
  // The customer goes a moment later than the lines.
  await page.waitForTimeout(1_000)
  await someone.saved()
  const draft = await read(someone, id)
  assert.deepEqual([draft.customer?.name, Number(draft.lines[0]?.quantity)], ['Cliente Lento', 7])
  assert.match(focus ?? '', /^price-/)
  await someone.leaves()
})

test('what is written while a service is created stays, and so does the focus', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  await opens(someone, await someone.makes(await lineOf(someone, '10.00')))
  await page.getByRole('combobox', { name: 'Nova linha' }).fill('Serviço Lento')
  await page.getByRole('option', { name: /Criar «Serviço Lento»/ }).click()
  await page.getByLabel('Unidade', { exact: true }).fill('un')
  await slow(someone, /\/products\/[^/]+$/, 'PUT', 2_500)
  await page.getByRole('button', { name: 'Criar e juntar à fatura' }).click()
  const price = page.getByRole('textbox', { name: 'Preço sem IVA' }).first()
  await price.fill('99')
  await page.getByRole('textbox', { name: 'Descrição' }).nth(1).waitFor()
  const focus = await focused(someone)
  assert.equal(await price.inputValue(), '99')
  assert.match(focus ?? '', /^price-/)
  await someone.leaves()
})

test('correcting a customer never brings them back after another one was chosen', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const id = await someone.makes({ customer: 'missing', ...(await lineOf(someone, '10.00')) })
  await opens(someone, id)
  const customer = page.getByRole('combobox', { name: 'Para quem?' })
  await customer.fill('exemplar')
  await page.getByRole('option', { name: /Oficina Exemplar/ }).click()
  await slow(someone, /\/customers\/[^/]+$/, 'PUT', 2_000)
  const isSaved = page.waitForResponse((it) => it.request().method() === 'PUT' && it.url().includes('/customers/'))
  await page.getByRole('button', { name: 'Compra como particular' }).click()
  await customer.fill('padaria')
  await page.getByRole('option', { name: /Padaria Exemplo/ }).click()
  await isSaved
  await page.waitForTimeout(1_000)
  assert.equal(await customer.inputValue(), 'Padaria Exemplo')
  await someone.saved()
  assert.equal((await read(someone, id)).customer?.name, 'Padaria Exemplo')
  await someone.leaves()
})

test('going back to a customer shows what their record has by now, also if it was only saved after another one was chosen', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const id = crypto.randomUUID()
  const made = await someone.ask('PUT', `${someone.company}/customers/${id}`, {
    code: null, nif: null, name: 'Vidraria Que Muda', address: 'Rua do Exemplo, 9', city: 'Porto', postal_code: '4000-009', country: 'PT', is_taxable_person: false,
  }, { 'If-None-Match': '*' })
  assert.ok(made.status < 300, JSON.stringify(made.body))
  await opens(someone, await someone.makes({ customer: { record: id }, ...(await lineOf(someone, '10.00')) }))
  const details = page.locator('#customer-details')
  await details.getByText('Porto').waitFor()
  await page.getByRole('button', { name: 'Completar os dados' }).click()
  await page.getByLabel('Localidade').fill('Gaia')
  await slow(someone, /\/customers\/[^/]+$/, 'PUT', 2_000)
  const isSaved = page.waitForResponse((it) => it.request().method() === 'PUT' && it.url().includes('/customers/'))
  await sends(page, 'Gravar os dados')
  await page.getByRole('button', { name: 'Cancelar' }).click()
  const customer = page.getByRole('combobox', { name: 'Para quem?' })
  await customer.fill('padaria')
  await page.getByRole('option', { name: /Padaria Exemplo/ }).click()
  await isSaved
  await page.waitForTimeout(500)
  assert.equal(await customer.inputValue(), 'Padaria Exemplo')
  await page.getByRole('button', { name: /^Desfazer/ }).click()
  while ((await customer.inputValue()) !== 'Vidraria Que Muda') await page.waitForTimeout(50)
  // The invoice goes out with this one.
  assert.match(await details.innerText(), /Gaia/)
  await someone.leaves()
})

test('the draft shows what the record has by now, also if it changed in another tab while they were writing or had chosen someone else', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const id = crypto.randomUUID()
  const content = { code: null, nif: null, name: 'Tanoaria De Dois Lados', address: 'Rua do Exemplo, 9', city: 'Porto', postal_code: '4000-009', country: 'PT', is_taxable_person: false }
  const saves = async (city: string, revision: number | null) => {
    const { status, body } = await someone.ask<{ revision: number }>('PUT', `${someone.company}/customers/${id}`, { ...content, city }, revision === null ? { 'If-None-Match': '*' } : { 'If-Match': `"${revision}"` })
    assert.ok(status < 300, JSON.stringify(body))
    return body.revision
  }
  const first = await saves('Porto', null)
  await opens(someone, await someone.makes({ customer: { record: id }, ...(await lineOf(someone, '10.00')) }))
  const details = page.locator('#customer-details')
  await details.getByText('Porto').waitFor()
  // They come back from the other tab and write at once, before anything is read.
  const second = await saves('Gaia', first)
  await page.getByRole('textbox', { name: 'Preço sem IVA' }).fill('11')
  await page.evaluate(() => document.dispatchEvent(new Event('visibilitychange')))
  await details.getByText('Gaia').waitFor()
  await page.getByRole('combobox', { name: 'Para quem?' }).fill('padaria')
  await page.getByRole('option', { name: /Padaria Exemplo/ }).click()
  await someone.saved()
  await saves('Braga', second)
  await page.getByRole('button', { name: /^Desfazer/ }).click()
  await details.getByText('Braga').waitFor()
  await someone.leaves()
})

test('the last invoice of one customer is never offered to another one', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  await opens(someone, await someone.makes({ customer: 'missing', lines: [] }))
  const customer = page.getByRole('combobox', { name: 'Para quem?' })
  await customer.fill('oficina exemplo')
  await page.getByRole('option', { name: /Oficina Exemplo/ }).click()
  await page.getByRole('option', { name: /Repetir a FT/ }).waitFor()
  await page.route(/\/documents\?.*customer_id/, (route) => route.abort())
  await customer.fill('padaria')
  await page.getByRole('option', { name: /Padaria Exemplo/ }).click()
  await page.getByText('Não conseguimos ler a última fatura deste cliente.').waitFor()
  assert.equal(await page.getByRole('option', { name: /Repetir a FT/ }).count(), 0)
  await someone.leaves()
})

test('after a lost answer, going back is also saved', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const id = await someone.makes(await lineOf(someone, '10.00'))
  await opens(someone, id)
  await someone.total('12,30 €')
  const price = page.getByRole('textbox', { name: 'Preço sem IVA' })
  const lost = await someone.loses(`**/drafts/${id}`)
  await price.fill('77')
  await page.getByText('Sem ligação.').waitFor()
  assert.equal(lost.reached, 1)
  await price.fill('10')
  assert.equal(await page.getByText(/^Gravado às/).count(), 0)
  await someone.saved()
  assert.equal(Number((await read(someone, id)).lines[0]?.unit_price), 10)
  await someone.leaves()
})

/** From the list of companies into a draft, so that the Back button has somewhere to go. */
async function comesFromTheList(someone: Someone, price: string): Promise<string> {
  const { page } = someone
  const id = await someone.makes(await lineOf(someone, price))
  await choosesAnother(someone)
  await page.getByRole('link', { name: /Atelier Modelo/ }).click()
  await someone.title('Rascunhos')
  await page.locator(`a[href*="${id}"]`).click()
  await someone.title('Fatura por emitir')
  return id
}

const goesBack = (someone: Someone) => someone.page.evaluate(() => history.go(-2))
async function choosesAnother({ page }: Someone): Promise<void> {
  await page.getByRole('button', { name: /A sua conta/ }).click()
  await page.getByRole('menuitem', { name: 'Escolher outra empresa' }).click()
}

const STUCK = 'Falta gravar o que escreveu em Atelier Modelo, Lda.'

test('going back to the list of companies goes on saving, and only asks if the page closes', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const id = await comesFromTheList(someone, '10.00')
  const { company } = someone
  const asked: string[] = []
  page.on('dialog', (it) => {
    asked.push(it.type())
    void it.dismiss()
  })
  await slow(someone, new RegExp(`/drafts/${id}$`), 'PUT', 2_500)
  const saved = page.waitForResponse((it) => it.request().method() === 'PUT' && it.url().endsWith(id))
  await page.getByRole('textbox', { name: 'Preço sem IVA' }).fill('12')
  await goesBack(someone)
  await someone.title('Escolher a empresa')
  await page.waitForTimeout(500)
  // It's on its way, so there is nothing to decide, unless the page closes now.
  assert.equal(await page.locator('.notice').count(), 0)
  await page.evaluate(() => location.reload())
  await page.waitForTimeout(300)
  assert.deepEqual(asked, ['beforeunload'])
  assert.equal((await saved).status(), 200)
  await page.waitForTimeout(300)
  assert.equal(await page.locator('.notice').count(), 0)
  assert.equal(Number((await someone.ask<Draft>('GET', `${company}/drafts/${id}`)).body.lines[0]?.unit_price), 12)
  await page.reload()
  await someone.title('Rascunhos')
  assert.deepEqual(asked, ['beforeunload'])
  await someone.leaves()
})

for (const [way, goes] of [['the Back button', goesBack], ['the menu', choosesAnother]] as const) {
  test(`what could not be saved is not lost by going to the list of companies, with ${way}`, async () => {
    const someone = await Someone.signedIn()
    const { page } = someone
    const id = await comesFromTheList(someone, '10.00')
    const { company } = someone
    const inServer = async () => Number((await someone.ask<Draft>('GET', `${company}/drafts/${id}`)).body.lines[0]?.unit_price)
    await page.clock.install()
    const isDown = { now: true }
    await page.route(`**/drafts/${id}`, (route) => (isDown.now && route.request().method() === 'PUT' ? route.abort() : route.continue()))
    const price = page.getByRole('textbox', { name: 'Preço sem IVA' })
    await price.fill('12')
    await goes(someone)
    await someone.title('Escolher a empresa')
    const stuck = page.getByRole('heading', { name: STUCK })
    await stuck.waitFor()
    await page.getByText('Continuamos a tentar enquanto esta página estiver aberta.').waitFor()
    await someone.looksRight('20-falta-gravar')

    // Coming back finds what was written, and not what the server has.
    await page.getByRole('link', { name: 'Ver o que falta gravar' }).click()
    await someone.title('Rascunhos')
    await page.locator(`a[href*="${id}"]`).click()
    await someone.title('Fatura por emitir')
    assert.match(await price.inputValue(), /^12(,00)?$/)
    assert.equal(await inServer(), 10)

    // With a connection again, it's saved without anyone doing anything, and the list stops saying it.
    await choosesAnother(someone)
    await stuck.waitFor()
    isDown.now = false
    for (let i = 0; i < 4; i += 1) {
      await page.clock.runFor(10_000)
      await page.waitForTimeout(100)
    }
    await stuck.waitFor({ state: 'detached' })
    assert.equal(await inServer(), 12)
    await someone.leaves()
  })
}

/** Writes something that can't be saved, and leaves it behind. `goOn` is when the connection comes back. */
async function leavesUnsaved(someone: Someone, id: string): Promise<{ goOn: () => void }> {
  const { page } = someone
  const isDown = { now: true }
  await page.route(`**/drafts/${id}`, (route) => (isDown.now && route.request().method() === 'PUT' ? route.abort() : route.continue()))
  await page.getByRole('textbox', { name: 'Preço sem IVA' }).fill('12')
  await page.getByText('Sem ligação.').waitFor()
  return { goOn: () => (isDown.now = false) }
}

for (const what of ['issued', 'deleted'] as const) {
  test(`what is still to be saved in a draft that someone else ${what} can be found, and has an end`, async () => {
    const someone = await Someone.signedIn()
    const { page } = someone
    const id = await comesFromTheList(someone, '10.00')
    const { company } = someone
    const { goOn } = await leavesUnsaved(someone, id)
    if (what === 'issued') {
      const { body } = await someone.ask<{ fingerprint: string }>('POST', `${company}/drafts/${id}/check`)
      const issued = await someone.ask('POST', `${company}/drafts/${id}/issue`, { fingerprint: body.fingerprint, confirmed: [] })
      assert.equal(issued.status, 200, JSON.stringify(issued.body))
    } else {
      const { revision } = await read(someone, id)
      const deleted = await someone.ask('DELETE', `${company}/drafts/${id}`, undefined, { 'If-Match': `"${revision}"` })
      assert.ok(deleted.status < 300, JSON.stringify(deleted.body))
    }
    goOn()
    await choosesAnother(someone)
    await page.getByRole('heading', { name: STUCK }).waitFor()
    // Nothing goes on trying: only the person can say what happens to it.
    await page.getByText('Precisa de uma decisão sua: abra o rascunho para ver porquê.').waitFor()
    assert.equal(await page.getByText('Continuamos a tentar').count(), 0)
    if (what === 'issued') await someone.looksRight('22-espera-por-si')
    await page.getByRole('link', { name: 'Ver o que falta gravar' }).click()
    await someone.title('Rascunhos')
    const row = page.locator(`a[href*="${id}"]`).first()
    await row.waitFor()
    assert.equal(new URL(await row.evaluate((it: HTMLAnchorElement) => it.href)).search, '')
    await row.click()
    if (what === 'issued') {
      // It has nowhere to be saved, so it's here before the document.
      await someone.title('Este documento já foi emitido')
      await page.getByRole('region', { name: 'O que tinha escrito' }).getByText('12,00\u00a0€').waitFor()
      await page.getByRole('button', { name: 'Ver o documento' }).click()
      await someone.title(/^Documento de teste FT FORM2026/)
    } else {
      await someone.title('Este rascunho foi apagado')
      await page.getByRole('button', { name: 'Ir para os rascunhos' }).click()
      await someone.title('Rascunhos')
    }
    // It's solved, so nobody asks about it again.
    await choosesAnother(someone)
    await someone.title('Escolher a empresa')
    assert.equal(await page.locator('.notice').count(), 0)
    await page.getByRole('button', { name: 'Sair', exact: true }).click()
    await someone.title('Entrar')
    await someone.leaves()
  })
}

test('a draft that is still to be saved is on the page, even after the first twenty', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const id = await comesFromTheList(someone, '10.00')
  const { company } = someone
  const { goOn } = await leavesUnsaved(someone, id)
  for (let i = 0; i < 21; i += 1) await someone.makes()
  const { items } = (await someone.ask<{ items: { id: string }[] }>('GET', `${company}/drafts?limit=20`)).body
  assert.equal(items.some((it) => it.id === id), false)
  await page.getByRole('link', { name: /^Atelier Modelo, Lda/ }).click()
  await someone.title('Rascunhos')
  const row = page.locator(`a[href*="${id}"]`)
  await row.waitFor()
  assert.equal(await row.count(), 1)
  assert.equal(new URL(await row.evaluate((it: HTMLAnchorElement) => it.href)).search, '')
  // Once it's saved it's a draft like the others, without anyone reloading the page.
  goOn()
  await page.locator('.tag', { hasText: 'Tem alterações por gravar' }).waitFor({ state: 'detached', timeout: 20_000 })
  // In its own place, which is further down.
  const more = page.getByRole('button', { name: 'Mostrar mais' }).first()
  while ((await row.count()) === 0) {
    await more.click()
    await page.waitForTimeout(300)
  }
  assert.equal(await row.count(), 1)
  await row.click()
  await someone.title('Fatura por emitir')
  assert.match(await page.getByRole('textbox', { name: 'Preço sem IVA' }).inputValue(), /^12(,00)?$/)
  await someone.leaves()
})

test('a list with more pages open stays as it is when something is saved behind it', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  for (let i = 0; i < 24; i += 1) await someone.makes()
  const id = await comesFromTheList(someone, '10.00')
  const { goOn } = await leavesUnsaved(someone, id)
  await page.getByRole('link', { name: /^Atelier Modelo, Lda/ }).click()
  await someone.title('Rascunhos')
  const rows = page.getByRole('list', { name: 'Rascunhos' }).getByRole('listitem')
  await page.getByRole('button', { name: 'Mostrar mais' }).first().click()
  await page.waitForFunction(() => document.querySelectorAll('ul[aria-label="Rascunhos"] > li').length > 20)
  const many = await rows.count()
  const far = rows.nth(22).getByRole('link')
  await far.focus()
  const where = () => page.evaluate(() => [document.activeElement?.getAttribute('href'), Math.round(scrollY)])
  const before = await where()
  const isRead = page.waitForResponse((it) => /\/drafts\?/.test(it.url()) && it.url().includes('after='))
  goOn()
  await isRead
  await page.locator('.tag', { hasText: 'Tem alterações por gravar' }).waitFor({ state: 'detached' })
  await page.waitForTimeout(500)
  assert.equal(await rows.count(), many)
  assert.deepEqual(await where(), before)
  await someone.leaves()
})

test('drafts that take too long let the documents come, and move nothing when they arrive', async () => {
  const someone = await Someone.signedIn({ size: 'phone' })
  const { page } = someone
  await someone.makes()
  const home = page.url()
  await slow(someone, /\/drafts\?/, 'GET', 7_000)
  await page.goto(home)
  const documents = page.getByRole('list', { name: 'Últimos documentos' })
  await documents.waitFor({ timeout: 6_000 })
  await page.getByText('Os rascunhos estão a demorar.').waitFor()
  const before = await documents.boundingBox()
  await page.getByRole('list', { name: 'Rascunhos' }).waitFor()
  assert.deepEqual(await documents.boundingBox(), before)
  await someone.looksRight('26-rascunhos-tarde')
  await someone.leaves()
})

test('the documents never come before the drafts that are above them', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  await someone.makes()
  const home = page.url()
  await slow(someone, /\/drafts\?/, 'GET', 1_200)
  const documents = page.waitForResponse((it) => /\/documents\?/.test(it.url()))
  await page.goto(home)
  await documents
  await page.waitForTimeout(400)
  // Whoever was about to press one of them would press a draft instead.
  assert.equal(await page.getByRole('heading', { name: 'Últimos documentos', exact: true }).count(), 0)
  await page.getByRole('list', { name: 'Rascunhos' }).waitFor()
  await page.getByRole('heading', { name: 'Últimos documentos', exact: true }).waitFor()
  await someone.leaves()
})

test('asking for more while the list is read again still brings more', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  for (let i = 0; i < 24; i += 1) await someone.makes()
  const id = await comesFromTheList(someone, '10.00')
  const { goOn } = await leavesUnsaved(someone, id)
  await page.getByRole('link', { name: /^Atelier Modelo, Lda/ }).click()
  await someone.title('Rascunhos')
  let letGo = () => {}
  const held = new Promise<void>((resolve) => (letGo = resolve))
  await page.route(/\/drafts\?.*after=/, async (route) => (await held, route.continue()))
  await page.getByRole('button', { name: 'Mostrar mais' }).first().click()
  goOn()
  await page.locator('.tag', { hasText: 'Tem alterações por gravar' }).waitFor({ state: 'detached' })
  await page.waitForTimeout(500)
  letGo()
  await page.waitForFunction(() => document.querySelectorAll('ul[aria-label="Rascunhos"] > li').length > 20)
  await someone.leaves()
})

test('the next page is not lost when it comes right after the list was read again', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  for (let i = 0; i < 24; i += 1) await someone.makes()
  const id = await comesFromTheList(someone, '10.00')
  const { goOn } = await leavesUnsaved(someone, id)
  await page.getByRole('link', { name: /^Atelier Modelo, Lda/ }).click()
  await someone.title('Rascunhos')
  await page.getByRole('button', { name: 'Mostrar mais' }).first().waitFor()
  // The list is already read, with a single page, and doesn't show yet when the next one comes, which is of the list before.
  await page.evaluate(() => {
    const real = window.fetch
    const waiting: { isNext: boolean; letGo: () => void }[] = []
    window.fetch = async (input, init) => {
      const answer = await real(input, init)
      if (!/\/drafts\?/.test(String(input))) return answer
      const { status, headers } = answer
      const copy = new Response(await answer.text(), { status, headers })
      await new Promise<void>((letGo) => {
        waiting.push({ isNext: String(input).includes('after='), letGo })
        if (waiting.length < 2) return
        window.fetch = real
        const [list, next] = waiting.sort((a, b) => Number(a.isNext) - Number(b.isNext))
        list?.letGo()
        void (async () => {
          // Everything that waits for the list goes on, and nothing is drawn meanwhile.
          for (let i = 0; i < 50; i += 1) await null
          next?.letGo()
        })()
      })
      return copy
    }
  })
  await page.getByRole('button', { name: 'Mostrar mais' }).first().click()
  goOn()
  await page.waitForFunction(() => document.querySelectorAll('ul[aria-label="Rascunhos"] > li').length > 20)
  // It stays, whatever comes after.
  await page.waitForTimeout(500)
  assert.ok((await page.locator('ul[aria-label="Rascunhos"] > li').count()) > 20)
  await someone.leaves()
})

test('a draft that is saved for the first time goes to its place in the list that is on the screen', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const isDown = { now: true }
  await page.route(/\/drafts\/[^/?]+$/, (route) => (isDown.now && route.request().method() === 'PUT' ? route.abort() : route.continue()))
  await page.getByRole('button', { name: 'Nova fatura' }).click()
  await page.getByRole('combobox', { name: 'Para quem?' }).fill('padaria')
  await page.getByRole('option', { name: /Padaria Exemplo/ }).click()
  await page.getByText('Sem ligação.').waitFor()
  const id = someone.draft
  await page.getByRole('link', { name: /^Atelier Modelo, Lda/ }).click()
  await someone.title('Rascunhos')
  const row = page.locator(`a[href*="${id}"]`)
  await page.locator(`a[href$="${id}?novo"]`).waitFor()
  const inTheList = page.getByRole('list', { name: 'Rascunhos' }).locator(`a[href$="${id}"]`)
  assert.equal(await inTheList.count(), 0)
  isDown.now = false
  await inTheList.waitFor({ timeout: 20_000 })
  assert.equal(await row.count(), 1)
  await someone.leaves()
})

test('whoever lost access can take what they wrote, and finds it there if they come back', async () => {
  const admin = await Someone.signedIn()
  await another(admin, 'sara')
  const someone = await (await Someone.arrives()).signIn('sara', SECRET)
  await someone.title('Rascunhos')
  const { page, context } = someone
  const canRead = await readsCopies(context)
  await opens(someone, await someone.makes(await lineOf(someone, '10.00')))
  await someone.total('12,30 €')
  const { company, draft } = someone
  const { goOn } = await leavesUnsaved(someone, draft)
  const people = (await admin.ask<People>('GET', `${company}/people`)).body.items
  const sara = people.find((it) => it.user_code === 'sara') ?? assert.fail('nobody')
  const removed = await admin.ask('DELETE', `${company}/people/${sara.id}`, undefined, { 'If-Match': `"${sara.revision}"` })
  assert.ok(removed.status < 300, JSON.stringify(removed.body))
  goOn()
  const GONE = 'Já não tem acesso a Atelier Modelo, Lda.'
  await someone.title(GONE)
  await page.getByText('Isto não se gravou.').waitFor()
  // Nobody sends them to sign in again, because that never works.
  assert.equal(await page.getByLabel('Palavra-passe', { exact: true }).count(), 0)
  await someone.looksRight('25-sem-acesso')
  await page.getByRole('button', { name: 'Copiar' }).click()
  await page.getByRole('button', { name: 'Copiado' }).waitFor()
  if (canRead) {
    const copied = (await page.evaluate(() => navigator.clipboard.readText())).replaceAll('\u00a0', ' ')
    assert.match(copied, /Consumidor final\nApoio · 1 h · 12,00 € · 23%/)
  }
  // It's also in the list, which no longer has the company.
  await page.getByRole('button', { name: 'Escolher outra empresa' }).click()
  await page.getByRole('heading', { name: STUCK }).waitFor()
  assert.equal(await page.getByRole('link', { name: 'Ver o que falta gravar' }).count(), 0)
  assert.equal(await page.getByRole('listitem').count(), 0)
  await page.goBack()
  await someone.title(GONE)

  // Someone invites her again, with a code of her own. She comes back as who she was.
  const { body } = await admin.ask<{ code: string }>('POST', `${company}/invitations`, { user_code: 'sara2', name: 'Sara Exemplo', role: 'member' })
  await page.getByRole('button', { name: 'Tenho um código' }).click()
  await page.getByLabel('Código').fill(body.code)
  await page.keyboard.press('Enter')
  await page.getByText('Se já trabalhou nesta empresa, use o nome e a palavra-passe que tinha.').waitFor()
  await page.getByLabel('Invente um nome de entrada').fill('sara')
  await page.getByLabel('Invente uma palavra-passe').fill('outra que ela nunca teve')
  await page.keyboard.press('Enter')
  await page.getByText('Se já trabalhou aqui, use a palavra-passe que tinha.').waitFor()
  await someone.looksRight('26-volta-a-empresa')
  await page.getByLabel('Invente uma palavra-passe').fill(SECRET)
  await page.keyboard.press('Enter')
  await someone.title('Rascunhos')
  assert.equal((await hasPrice(someone, `${company}/drafts/${draft}`, 12)).changed_by?.name, 'sara')
  await someone.leaves()
  await admin.leaves()
})

/** A document that was just issued, in its page. */
async function issues(someone: Someone, price: string): Promise<Locator> {
  const { page } = someone
  await opens(someone, await someone.makes(await lineOf(someone, price)), '/rever')
  await page.getByRole('button', { name: ISSUE }).click()
  await someone.title(ISSUED)
  await looks(someone)
  return page.getByRole('button', { name: 'Descarregar PDF' })
}

test('a session that ends before the PDF says nothing about issuing', async () => {
  const someone = await Someone.signedIn()
  const { page, context } = someone
  const download = await issues(someone, '606.06')
  await context.clearCookies()
  await download.click()
  await someone.title('A sua sessão acabou')
  await page.getByLabel('Palavra-passe', { exact: true }).fill(password)
  await page.keyboard.press('Enter')
  await page.getByText('A sessão tinha acabado').waitFor()
  assert.equal(await page.getByText('nada foi emitido').count(), 0)
  await someone.leaves()
})

test('closing the page while the original is being made asks first', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const download = await issues(someone, '707.07')
  const asked: string[] = []
  page.on('dialog', (it) => {
    asked.push(it.type())
    void it.dismiss()
  })
  await page.route(/\/print$|\/pdf$/, async (route) => {
    const response = await route.fetch()
    await new Promise((resolve) => setTimeout(resolve, 1_500))
    await route.fulfill({ response })
  })
  const file = page.waitForEvent('download')
  file.catch(() => {})
  await download.click()
  await page.waitForTimeout(300)
  await page.evaluate(() => location.reload())
  await page.waitForTimeout(500)
  assert.deepEqual(asked, ['beforeunload'])
  await file
  await page.getByText('Descarregou o original').waitFor()
  await someone.leaves()
})

test('an empty invoice says what is missing, and not that the server is silent', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  await page.getByRole('button', { name: 'Nova fatura' }).click()
  const review = page.getByRole('button', { name: 'Rever' })
  await page.getByRole('option', { name: /Padaria/ }).waitFor()
  await review.click()
  await page.locator('.notice').first().waitFor()
  assert.equal(await page.getByText('O servidor não respondeu').count(), 0)
  await page.getByRole('heading', { name: /^Falta/ }).waitFor()
  assert.equal(await focused(someone), 'errors-title')
  await someone.leaves()
})

/** An invoice with one line, and the record of its customer open. */
async function opensRecord(someone: Someone): Promise<Locator> {
  const { page } = someone
  await opens(someone, await someone.makes({ customer: 'missing', lines: [] }))
  await page.getByRole('combobox', { name: 'Para quem?' }).fill('exemplar')
  await page.getByRole('option', { name: /Oficina Exemplar/ }).click()
  await page.getByRole('option', { name: /Repetir a FT/ }).click()
  await someone.saved()
  await page.getByRole('button', { name: 'Completar os dados' }).click()
  return page.getByLabel('Morada')
}

test('undoing in the record of a customer leaves the invoice as it is', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const street = await opensRecord(someone)
  const lines = page.getByRole('textbox', { name: 'Descrição' })
  assert.equal(await lines.count(), 1)
  await street.click()
  await page.keyboard.type('Rua X')
  await page.keyboard.press('ControlOrMeta+z')
  await page.waitForTimeout(200)
  assert.equal(await lines.count(), 1)
  await someone.leaves()
})

test('a record that is open has to be closed before reviewing, and the screen says so there', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const street = await opensRecord(someone)
  await street.fill('Rua Inventada, 3')
  // Opening and closing another form doesn't make this one be forgotten.
  await page.getByRole('combobox', { name: 'Nova linha' }).fill('Coisa nova')
  await page.getByRole('option', { name: /Criar «Coisa nova»/ }).click()
  await page.getByRole('button', { name: 'Cancelar' }).last().click()
  await page.getByRole('combobox', { name: 'Nova linha' }).fill('')
  await page.waitForTimeout(300)
  await page.getByRole('button', { name: 'Rever' }).click()
  await page.waitForTimeout(1_000)
  await someone.title('Fatura por emitir')
  const said = page.locator('main').getByText('Acabe primeiro esta ficha: grave ou cancele.').first()
  await said.waitFor()
  assert.ok(await isInView(someone, said))
  assert.equal(await street.inputValue(), 'Rua Inventada, 3')
  await someone.looksRight('19-ficha-aberta')
  await someone.leaves()
})

for (const size of ['desk', 'phone'] as const) {
  test(`a warning of the review takes to its field, however far it is, ${size}`, async () => {
    const someone = await Someone.signedIn({ size })
    const { page } = someone
    const [line] = (await lineOf(someone, '10.00')).lines
    const many = Array.from({ length: 17 }, (_, i) => ({ ...line, description: `Fase ${i}` }))
    const id = await someone.makes({ lines: [...many, { ...line, unit_price: '0', description: 'De graça' }] })
    await opens(someone, id, '/rever')
    await looks(someone)
    await page.getByRole('button', { name: /^Linha 18, preço: .*fica a zero/ }).click()
    await someone.title('Fatura por emitir')
    await page.waitForTimeout(300)
    const field = page.locator(':focus')
    assert.match((await field.getAttribute('id')) ?? '', /^price-/)
    assert.ok(await isInView(someone, field))
    await someone.leaves()
  })
}

test('a draft that changed can still be deleted, after seeing how it is', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const id = await someone.makes(await lineOf(someone, '10.00'))
  await opens(someone, id)
  await someone.total('12,30 €')
  await changes(someone, id, await lineOf(someone, '11.00'))
  await page.getByRole('button', { name: 'Apagar o rascunho' }).click()
  const yes = page.getByRole('button', { name: 'Apagar', exact: true })
  await yes.click()
  await page.getByText('Este rascunho mudou entretanto, e está aqui como ficou.').waitFor()
  await someone.total('13,53 €')
  await yes.click()
  await someone.title('Rascunhos')
  assert.equal((await someone.ask('GET', `${someone.company}/drafts/${id}`)).status, 410)
  await someone.leaves()
})

test('a customer that is already chosen is not a search', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const id = await someone.makes(await lineOf(someone, '10.00'))
  const home = new URL(page.url()).pathname
  const said: string[] = []
  await page.exposeFunction('heard', (text: string) => void said.push(text))
  await page.addInitScript(() => {
    new MutationObserver(() => {
      for (const it of document.querySelectorAll('[role=status]')) if (it.textContent) (window as never as { heard: (text: string) => void }).heard(it.textContent)
    }).observe(document, { subtree: true, childList: true, characterData: true })
  })
  await someone.goes(`${home}/rascunhos/${id}`)
  await someone.total('12,30 €')
  await page.waitForTimeout(500)
  assert.equal(await focused(someone), 'customer')
  assert.deepEqual(said.filter((it) => /cliente/i.test(it)), [])
  // Whoever writes hears how many there are.
  await page.getByRole('combobox', { name: 'Para quem?' }).fill('padaria')
  await page.getByRole('option', { name: /Padaria Exemplo/ }).waitFor()
  await page.waitForTimeout(500)
  assert.ok(said.some((it) => /cliente/i.test(it)), said.join(' | '))
  await someone.leaves()
})

test('repeating an invoice never takes someone away from where they already are', async () => {
  const someone = await Someone.signedIn()
  const { page, company } = someone
  const customer = crypto.randomUUID()
  await someone.ask('PUT', `${company}/customers/${customer}`, {
    code: null, nif: null, name: 'Papelaria Inventada', address: null, city: null, postal_code: null, country: 'PT', is_taxable_person: false,
  }, { 'If-None-Match': '*' })
  const id = await someone.makes({ customer: { record: customer }, ...(await lineOf(someone, '21.21')) })
  await opens(someone, id, '/rever')
  await page.getByRole('button', { name: ISSUE }).click()
  await someone.title(ISSUED)
  await slow(someone, /\/customers\/[^/]+$/, 'GET', 1_500)
  const isRead = page.waitForResponse((it) => it.url().endsWith(`/customers/${customer}`))
  await page.getByRole('button', { name: 'Repetir', exact: true }).click()
  await page.getByRole('button', { name: 'Nova fatura' }).click()
  await someone.title('Nova fatura')
  const here = page.url()
  await isRead
  await page.waitForTimeout(1_200)
  assert.equal(page.url(), here)
  const { items } = (await someone.ask<{ items: { customer_name: string }[] }>('GET', `${company}/drafts?limit=50`)).body
  assert.equal(items.filter((it) => it.customer_name === 'Papelaria Inventada').length, 0)
  await someone.leaves()
})

test('the total comes back by itself, however many times it failed', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  await opens(someone, await someone.makes(await lineOf(someone, '10.00')))
  await someone.total('12,30 €')
  await page.clock.install()
  const checks = { failed: 0, isDown: true }
  await page.route('**/check', (route) => {
    if (!checks.isDown) return route.continue()
    checks.failed += 1
    return route.abort()
  })
  await page.getByRole('textbox', { name: 'Preço sem IVA' }).fill('20')
  // As long as it takes, because a machine that is busy takes more to hear each refusal.
  for (let i = 0; i < 40 && checks.failed < 3; i += 1) {
    await page.clock.runFor(5_500)
    await page.waitForTimeout(150)
  }
  assert.ok(checks.failed >= 3, `asked ${checks.failed} times`)
  checks.isDown = false
  await page.clock.runFor(5_500)
  await someone.total('24,60 €')
  await someone.leaves()
})

test('opening a field never takes the cursor back from whoever is already writing in another one', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const id = await someone.makes(await lineOf(someone, '10.00'))
  // Whatever the page leaves for the next picture comes late, as in a machine that is busy.
  await page.addInitScript(() => {
    window.requestAnimationFrame = (what) => window.setTimeout(() => what(performance.now()), 300)
  })
  await opens(someone, id)
  await page.getByRole('button', { name: 'Escolher outra data' }).click()
  const focus = await focused(someone)
  const price = page.getByRole('textbox', { name: 'Preço sem IVA' })
  await price.click()
  for (const letter of '11,5') {
    await page.keyboard.type(letter)
    await page.waitForTimeout(100)
  }
  assert.equal(await price.inputValue(), '11,5')
  assert.equal(focus, 'date')
  await page.getByRole('button', { name: 'Usar o dia em que emitir' }).click()
  assert.equal(await focused(someone), 'date')
  await someone.leaves()
})

/** Every way out of the review while it asks. Each one ends where the draft can be opened again without loading the page. */
const WAYS_OUT: Record<string, (someone: Someone) => Promise<unknown>> = {
  'the Back button of the browser': ({ page }) => page.goBack(),
  'the name at the top': ({ page }) => page.getByRole('link', { name: 'Atelier Modelo, Lda.' }).click(),
  'another company': async ({ page }) => {
    await page.getByRole('button', { name: /A sua conta/ }).click()
    await page.getByRole('menuitem', { name: 'Escolher outra empresa' }).click()
    await page.getByRole('heading', { name: 'Não sabemos se uma fatura foi emitida em Atelier Modelo, Lda.' }).waitFor()
  },
}
/** Inside the page, because loading it again would forget everything. */
const goesInside = ({ page }: Someone, path: string) =>
  page.evaluate((to) => {
    history.pushState({}, '', to)
    dispatchEvent(new PopStateEvent('popstate'))
  }, path)
const LOOKING = 'A ver se este documento já saiu'

/** Reviewed, and asked for, with the server never hearing it. */
async function asksInVain(someone: Someone, price: string) {
  const { page, company } = someone
  const id = await someone.makes(await lineOf(someone, price))
  const place = `/empresas/${company.split('/').at(-1)}/rascunhos/${id}`
  await opens(someone, id)
  await page.getByRole('button', { name: 'Rever' }).click()
  await someone.title(REVIEW)
  const asked = { times: 0 }
  await page.route('**/issue', (route) => {
    asked.times += 1
    return route.abort()
  })
  await page.waitForTimeout(1_600)
  await page.getByRole('button', { name: ISSUE }).click()
  await page.getByText('Estamos a perguntar outra vez').waitFor()
  return { id, company, place, asked }
}

for (const [way, leaves] of Object.entries(WAYS_OUT)) {
  test(`nothing goes out for whoever left the review by ${way}`, async () => {
    const someone = await Someone.signedIn()
    const { page } = someone
    const { id, company, place, asked } = await asksInVain(someone, '14.14')
    // Coming back, what happened comes before writing. Without an answer nobody writes.
    await page.route(`**/documents/${id}`, (route) => route.abort())
    await leaves(someone)
    const { times } = asked
    // From here on the server hears it, and the next ones would come after three and eight seconds.
    await page.unroute('**/issue')
    let heard = 0
    page.on('request', (it) => { if (it.url().endsWith('/issue')) heard += 1 })
    await page.waitForTimeout(12_000)
    assert.deepEqual([asked.times, heard], [times, 0])
    await goesInside(someone, '/empresas')
    await goesInside(someone, place)
    await someone.title('Não sabemos se o documento foi emitido')
    assert.equal(await page.getByRole('textbox').count(), 0)
    if (way === 'the name at the top') await someone.looksRight('42-ver-antes-de-escrever')
    await page.unroute(`**/documents/${id}`)
    await page.getByRole('button', { name: 'Tentar outra vez' }).click()
    await someone.title('Fatura por emitir')
    await page.getByRole('heading', { name: 'Não sabemos se o documento foi emitido' }).waitFor()
    assert.equal((await someone.ask('GET', `${company}/documents/${id}`)).status, 404)
    await someone.leaves()
  })
}

test('nothing goes out for whoever closed the page, and the next one asks again', async () => {
  const someone = await Someone.signedIn()
  const { page, context } = someone
  const { id, company } = await asksInVain(someone, '15.15')
  const address = page.url()
  const other = await context.newPage()
  await page.close({ runBeforeUnload: false })
  await other.goto(address)
  await other.getByText('Alguém já carregou em «Emitir» neste documento. Pode estar a sair agora.').waitFor()
  await other.waitForTimeout(9_000)
  const status = await other.evaluate(async (path) => (await fetch(path)).status, `${company}/drafts/${id}`)
  assert.notEqual(status, 409)
  await other.getByRole('button', { name: 'Voltar a editar' }).click()
  await other.getByRole('heading', { level: 1, name: 'Fatura por emitir' }).waitFor()
  await context.close()
})

test('a request that was already on its way is seen before writing', async () => {
  const someone = await Someone.signedIn({ size: 'phone' })
  const { page } = someone
  const id = await someone.makes(await lineOf(someone, '42.42'))
  await opens(someone, id)
  await page.getByRole('button', { name: 'Rever' }).click()
  await someone.title(REVIEW)
  let arrives = () => {}
  const held = new Promise<void>((resolve) => { arrives = resolve })
  await page.route('**/issue', async (route) => {
    await held
    await route.continue()
  })
  await page.waitForTimeout(1_600)
  await page.getByRole('button', { name: ISSUE }).click()
  await page.waitForTimeout(300)
  await page.goBack()
  await someone.title(LOOKING)
  await page.getByText('o pedido ainda vai a caminho').waitFor()
  assert.equal(await page.getByRole('textbox').count(), 0)
  await someone.looksRight('43-pedido-a-caminho')
  arrives()
  await someone.title(/^Documento de teste FT /)
  await someone.leaves()
})

test('whoever issues is never told that it was already issued, whatever the page was reading meanwhile', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const home = new URL(page.url()).pathname
  const comesBack = () => page.evaluate(() => document.dispatchEvent(new Event('visibilitychange')))
  const isGone = (id: string) => page.waitForResponse((it) => it.url().endsWith(`/drafts/${id}`) && it.status() >= 400)
  const ways = ['tried again', 'on its way', 'asked for'] as const
  for (const [i, way] of ways.entries()) {
    const id = await someone.makes(await lineOf(someone, `${44 + i}.44`))
    await opens(someone, id)
    await page.getByRole('button', { name: 'Rever' }).click()
    await someone.title(REVIEW)
    await page.waitForTimeout(1_600)
    let wentOut = () => {}
    const isOut = new Promise<void>((resolve) => { wentOut = resolve })
    let reads = 0
    await page.route(`**/drafts/${id}`, async (route) => {
      reads += 1
      if (way === 'tried again' && reads === 1) return route.abort()
      if (way === 'on its way') await isOut
      await route.continue()
    })
    if (way !== 'asked for') {
      const asked = page.waitForRequest((it) => it.url().endsWith(`/drafts/${id}`))
      await comesBack()
      await asked
    }
    // The server has issued it, and the page only knows after reading that it's no longer a draft.
    await page.route('**/issue', async (route) => {
      const response = await route.fetch()
      const reading = isGone(id)
      wentOut()
      if (way === 'asked for') await comesBack()
      await reading
      await page.waitForTimeout(300)
      await route.fulfill({ response })
    })
    const reading = isGone(id)
    await page.getByRole('button', { name: ISSUE }).click()
    await reading
    // They still don't know, and nothing says otherwise.
    assert.equal(await page.getByText('já tinha sido emitido').count(), 0, way)
    await someone.title(ISSUED)
    assert.equal(await page.getByText('já tinha sido emitido').count(), 0, way)
    await page.unroute('**/issue')
    await page.unroute(`**/drafts/${id}`)
    await someone.goes(home)
    await someone.title('Rascunhos')
  }
  await someone.leaves()
})

test('whoever comes and goes while it is on its way asks only once', async () => {
  const someone = await Someone.signedIn()
  const { page, company } = someone
  const id = await someone.makes(await lineOf(someone, '43.43'))
  const place = `/empresas/${company.split('/').at(-1)}/rascunhos/${id}`
  await opens(someone, id)
  await page.getByRole('button', { name: 'Rever' }).click()
  await someone.title(REVIEW)
  const held: Route[] = []
  await page.route('**/issue', (route) => void held.push(route))
  await page.waitForTimeout(1_600)
  await page.getByRole('button', { name: ISSUE }).click()
  await page.waitForTimeout(300)
  for (const [way, leaves] of Object.entries(WAYS_OUT)) {
    await leaves(someone)
    await goesInside(someone, '/empresas')
    await goesInside(someone, `${place}/rever`)
    // Whoever finds a button here presses it, and there would be one more on its way.
    await page.waitForTimeout(1_800)
    const again = page.getByRole('button', { name: /^Emitir/ })
    if ((await again.count()) > 0) await again.click()
    await page.waitForTimeout(300)
    assert.equal(held.length, 1, way)
    await someone.title(LOOKING)
  }
  // That one gets lost on the way back. Nobody writes before looking, and the server still doesn't have it.
  await held[0]!.abort()
  await someone.title('Não sabemos se o documento foi emitido')
  await page.getByRole('button', { name: 'Voltar a editar' }).click()
  await someone.title('Fatura por emitir')
  await page.getByRole('heading', { name: 'Não sabemos se o documento foi emitido' }).waitFor()
  assert.equal(held.length, 1)
  await page.unroute('**/issue')
  // It arrives now, much later than anyone waited for.
  const { body } = await someone.ask<{ fingerprint: string }>('POST', `${company}/drafts/${id}/check`)
  const issued = await someone.ask('POST', `${company}/drafts/${id}/issue`, { fingerprint: body.fingerprint, confirmed: [] })
  assert.equal(issued.status, 200, JSON.stringify(issued.body))
  await page.getByRole('textbox', { name: 'Descrição' }).fill('Apoio de fevereiro')
  await someone.title('Este documento já foi emitido')
  await page.getByText('Foi emitido enquanto escrevia, a seu pedido. O que escreveu depois não está nele').waitFor()
  await page.getByRole('region', { name: 'O que tinha escrito' }).getByText('Apoio de fevereiro').waitFor()
  await someone.leaves()
})

test('what was never sent is not on its way, and never goes out', async () => {
  const someone = await Someone.signedIn()
  const { page, company } = someone
  const id = await someone.makes(await lineOf(someone, '44.44'))
  await opens(someone, id)
  await page.getByRole('button', { name: 'Rever' }).click()
  await someone.title(REVIEW)
  await page.waitForTimeout(1_600)
  // Before asking, the page looks at who is here, and nobody answers.
  let answers = () => {}
  const held = new Promise<void>((resolve) => { answers = resolve })
  await page.route('**/session', async (route) => {
    await held
    await route.continue()
  })
  let heard = 0
  page.on('request', (it) => { if (it.url().endsWith('/issue')) heard += 1 })
  await page.getByRole('button', { name: ISSUE }).click()
  await page.waitForTimeout(300)
  await page.goBack()
  await someone.title('Fatura por emitir')
  assert.equal(await page.getByText('vai a caminho').count(), 0)
  answers()
  await page.waitForTimeout(2_000)
  assert.equal(heard, 0)
  assert.equal((await someone.ask('GET', `${company}/documents/${id}`)).status, 404)
  await someone.leaves()
})

test('the list of the companies says what may be issued, and also what is not saved', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  await asksInVain(someone, '45.45')
  await page.goBack()
  await someone.title('Fatura por emitir')
  await leavesUnsaved(someone, someone.draft)
  await choosesAnother(someone)
  await page.getByRole('heading', { name: 'Não sabemos se uma fatura foi emitida em Atelier Modelo, Lda.' }).waitFor()
  await page.getByRole('heading', { name: STUCK }).waitFor()
  await page.getByText('Pediu para a emitir e mudou de página antes da resposta. Pode ter sido emitida.').waitFor()
  await someone.looksRight('45-duas-coisas-por-resolver')
  await someone.leaves()
})

test('whoever leaves while the page looks for the document stays where they went', async () => {
  const someone = await Someone.signedIn()
  const { page, company } = someone
  const { id } = await asksInVain(someone, '49.49')
  // Coming back finds it issued, but by then they are somewhere else.
  await page.unroute('**/issue')
  await slow(someone, new RegExp(`/documents/${id}$`), 'GET', 1_500)
  await page.goBack()
  await someone.title(LOOKING)
  const { body } = await someone.ask<{ fingerprint: string }>('POST', `${company}/drafts/${id}/check`)
  const issued = await someone.ask('POST', `${company}/drafts/${id}/issue`, { fingerprint: body.fingerprint, confirmed: [] })
  assert.equal(issued.status, 200, JSON.stringify(issued.body))
  await page.getByRole('link', { name: 'Atelier Modelo, Lda.' }).click()
  await page.waitForTimeout(3_000)
  await someone.title('Rascunhos')
  await someone.leaves()
})

test('what someone was writing when the invoice went out is still there to copy', async () => {
  const someone = await Someone.signedIn()
  const { page, company } = someone
  const id = await someone.makes(await lineOf(someone, '16.16'))
  await opens(someone, id)
  // From another tab, with this one open.
  const { body } = await someone.ask<{ fingerprint: string }>('POST', `${company}/drafts/${id}/check`)
  const issued = await someone.ask<{ document_number: string }>('POST', `${company}/drafts/${id}/issue`, { fingerprint: body.fingerprint, confirmed: [] })
  assert.equal(issued.status, 200, JSON.stringify(issued.body))
  // This one is in no line yet.
  await page.getByRole('combobox', { name: 'Nova linha' }).fill('Oficina de escrita')
  await page.getByRole('textbox', { name: 'Descrição' }).fill('Apoio de janeiro, com deslocação')
  await someone.title('Este documento já foi emitido')
  const written = page.getByRole('region', { name: 'O que tinha escrito' })
  await written.getByText('Apoio de janeiro, com deslocação').waitFor()
  await written.getByText('Oficina de escrita').waitFor()
  await page.getByText('Foi emitido enquanto escrevia, noutra página. O que escreveu depois não está nele').waitFor()
  await someone.looksRight('44-saiu-enquanto-escrevia')
  await page.getByRole('button', { name: 'Ver o documento' }).click()
  await someone.title(`Documento de teste ${issued.body.document_number}`)
  await someone.leaves()
})

test('what is only half written says what is left to do, and moves nothing under the finger', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  await opens(someone, await someone.makes({ customer: 'missing', ...(await lineOf(someone, '12.12')) }))
  await page.getByRole('combobox', { name: 'Para quem?' }).fill('Ofi')
  await page.getByRole('combobox', { name: 'Nova linha' }).fill('consul')
  // The field that they leave says what is left to do, and only after the finger comes up.
  await page.waitForTimeout(500)
  await page.getByRole('button', { name: 'Escolher outra data' }).click()
  await page.getByLabel('Data da fatura').fill('27/13/2026')
  await page.getByRole('button', { name: 'Rever' }).click()
  await page.getByText('Procurou «Ofi», mas falta carregar num cliente da lista.').first().waitFor()
  await page.getByText('Falta juntar «consul» à fatura. Carregue num resultado, ou limpe o texto.').first().waitFor()
  await page.getByText('Não percebemos esta data. Um exemplo: 27/01/2027.').first().waitFor()
  await someone.title('Fatura por emitir')
  await someone.looksRight('41-meio-escrito')
  await someone.leaves()
})

test('the menu of the right button does not silence what a field has to say', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  await opens(someone, await someone.makes(await lineOf(someone, '13.13')))
  const line = page.getByRole('combobox', { name: 'Nova linha' })
  await line.fill('consul')
  await page.waitForTimeout(500)
  // It goes down and never comes up, as with the menu of the system open.
  const box = await page.getByRole('textbox', { name: 'Preço sem IVA' }).boundingBox()
  assert.ok(box)
  await page.mouse.move(box.x + 10, box.y + 10)
  await page.mouse.down({ button: 'right' })
  await page.getByText('Falta juntar «consul» à fatura.').first().waitFor({ timeout: 3_000 })
  await page.mouse.up({ button: 'right' })
  await someone.leaves()
})

test('a wrong date that is no longer in the field keeps nobody from going on', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  // Never written down: a day before the last document of the series keeps them from going on, and it's another one tomorrow.
  const format = new Intl.DateTimeFormat('en-GB', { timeZone: 'Europe/Lisbon', dateStyle: 'short' })
  const [today, tomorrow] = [format.format(Date.now()), format.format(Date.now() + 24 * 60 * 60 * 1000)]
  await opens(someone, await someone.makes(await lineOf(someone, '10.00')))
  await page.getByRole('button', { name: 'Escolher outra data' }).click()
  const date = page.getByLabel('Data da fatura')
  await date.fill(today)
  // Something else in between, so that each date is a step of its own.
  await page.getByRole('textbox', { name: 'Preço sem IVA' }).fill('11')
  await date.fill(tomorrow)
  await date.fill('nada disto')
  await page.keyboard.press(TAB)
  const undo = page.getByRole('button', { name: /^Desfazer/ })
  await undo.click()
  assert.equal(await date.inputValue(), today)
  await page.getByRole('button', { name: 'Rever' }).click()
  await page.waitForTimeout(1_000)
  await someone.title(REVIEW)
  await page.getByRole('button', { name: 'Voltar a editar' }).click()
  // Back to the day in which it's issued, which is what was there first.
  await date.fill('nada disto')
  await page.keyboard.press(TAB)
  await undo.click()
  await undo.click()
  await page.getByRole('button', { name: 'Escolher outra data' }).waitFor()
  await someone.leaves()
})

test('without knowing if a customer already exists, nobody makes another one by accident', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  await opens(someone, await someone.makes({ customer: 'missing', lines: [] }))
  await page.getByRole('combobox', { name: 'Para quem?' }).fill('599999993')
  await page.getByRole('option', { name: /Cliente novo com o NIF/ }).click()
  await page.getByLabel('Nome', { exact: true }).fill('Outra Oficina')
  // What led here is in the form, and no longer a search to finish.
  assert.equal(await page.getByText('mas falta carregar num cliente').count(), 0)
  const isDown = { now: true }
  await page.route(/\/customers\?/, (route) => (isDown.now ? route.abort() : route.continue()))
  let saved = 0
  page.on('request', (it) => {
    if (it.method() === 'PUT' && it.url().includes('/customers/')) saved += 1
  })
  await page.getByRole('button', { name: 'Criar o cliente' }).click()
  await page.waitForTimeout(1_000)
  assert.equal(saved, 0)
  await page.getByText('Não conseguimos ver se já há um cliente com este NIF ou este nome.').waitFor()
  await someone.looksRight('21-nao-sabemos-se-existe')
  isDown.now = false
  await page.getByRole('button', { name: 'Tentar outra vez' }).click()
  // Which one it is depends on who created more with this NIF before.
  await page.getByText(/^Este NIF já é de /).waitFor()
  assert.equal(saved, 0)
  await someone.leaves()
})

for (const [typed, isRead] of [['77', false], ['1.234', true]] as const) {
  test(`leaving an amount never moves what is being pressed, after writing ${typed}`, async () => {
    const someone = await Someone.signedIn()
    const { page } = someone
    await opens(someone, await someone.makes(await lineOf(someone, '10.00')))
    await someone.total('12,30 €')
    const price = page.getByRole('textbox', { name: 'Preço sem IVA' })
    await price.click()
    await page.keyboard.type(typed)
    assert.equal((await page.getByText(/^Lido:/).count()) > 0, isRead)
    await page.waitForTimeout(1_200)
    const undo = page.getByRole('button', { name: /^Desfazer/ })
    const before = (await undo.boundingBox()) ?? assert.fail('no button')
    await page.mouse.move(before.x + before.width / 2, before.y + before.height / 2)
    await page.mouse.down()
    await page.waitForTimeout(80)
    const during = (await undo.boundingBox()) ?? assert.fail('no button')
    await page.mouse.up()
    assert.equal(during.y, before.y)
    await page.waitForTimeout(300)
    assert.equal(await price.inputValue(), '10,00')
    await someone.leaves()
  })
}

test('the second half of a double click never issues, not even in another place', async () => {
  const someone = await Someone.signedIn()
  const { page, company } = someone
  const id = await someone.makes(await lineOf(someone, '51.51'))
  await opens(someone, id)
  await someone.total('63,36 €')
  const middle = async (what: Locator) => {
    const box = (await what.boundingBox()) ?? assert.fail('no button')
    return [box.x + box.width / 2, box.y + box.height / 2] as const
  }
  await page.mouse.move(...(await middle(page.getByRole('button', { name: 'Rever' }))))
  await page.mouse.down()
  await page.mouse.up()
  const issue = page.getByRole('button', { name: ISSUE })
  await issue.waitFor()
  await page.mouse.move(...(await middle(issue)))
  await page.mouse.down({ clickCount: 2 })
  await page.mouse.up({ clickCount: 2 })
  await page.waitForTimeout(1_200)
  assert.equal((await someone.ask('GET', `${company}/documents/${id}`)).status, 404)
  await someone.leaves()
})

test('if the company stops while nobody knows if an invoice went out, it says to look before issuing anywhere else', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const id = await someone.makes(await lineOf(someone, '47.11'))
  await someone.goes(`/empresas/${someone.company.split('/').at(-1)}/rascunhos/${id}/rever`)
  await someone.title(REVIEW)
  await stopsAfter(someone, '**/issue')
  await page.getByRole('button', { name: ISSUE, exact: true }).click()
  await page.getByRole('heading', { level: 1, name: 'Não sabemos se o documento foi emitido' }).waitFor({ timeout: 40_000 })
  await page.getByRole('heading', { name: 'Não sabemos se a fatura saiu. Não fature outra vez antes de o confirmar.' }).waitFor()
  assert.equal(await page.getByText('Portal das Finanças').count(), 1)
  assert.equal(await page.getByRole('button', { name: 'Emitir', exact: true }).count(), 0)
  await page.getByText('Se continuar sem sair, use o Portal das Finanças').waitFor()
  await page.unroute(new RegExp(`/(documents|receipts)/${id}$`))
  await page.getByRole('button', { name: 'Ver se já saiu' }).click()
  // It did go out.
  await someone.title(/^Documento de teste FT /)
  await someone.leaves()
})

test('if it did not go out, whoever comes back to it is not sent to issue it there, and it is asked about again', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const home = `/empresas/${someone.company.split('/').at(-1)}`
  const id = await someone.makes(await lineOf(someone, '47.12'))
  await someone.goes(`${home}/rascunhos/${id}/rever`)
  await someone.title(REVIEW)
  await stopsAfter(someone, '**/issue', false)
  await page.getByRole('button', { name: ISSUE, exact: true }).click()
  await page.getByRole('heading', { level: 1, name: 'Não sabemos se o documento foi emitido' }).waitFor({ timeout: 40_000 })
  await page.unroute(new RegExp(`/(documents|receipts)/${id}$`))
  await page.getByRole('button', { name: 'Ver se já saiu' }).click()
  await page.getByText(/^Às .* ainda não tinha saído\. Veja outra vez daqui a uns minutos/).waitFor()
  await someone.looksRight('55-parada-ainda-nao-saiu')
  // From the list, before anything else.
  await page.getByRole('link', { name: 'Atelier Modelo, Lda.' }).click()
  await someone.title('Rascunhos')
  await page.getByText('Há uma fatura que talvez já tenha saído. Abra-a primeiro, para o confirmar.').waitFor()
  await page.locator(`a[href$="/rascunhos/${id}"]`).click()
  await page.getByRole('heading', { name: 'Não sabemos se a fatura saiu. Não fature outra vez antes de o confirmar.' }).waitFor()
  assert.equal(await page.getByText('emita este mesmo rascunho outra vez').count(), 0)
  assert.equal(await page.getByText('Portal das Finanças').count(), 1)
  // Also after loading the page here, and as many times as they do it.
  for (const _ of [1, 2]) {
    await page.reload()
    await page.getByRole('heading', { name: 'Não sabemos se a fatura saiu. Não fature outra vez antes de o confirmar.' }).waitFor()
  }
  // It ends later, and whoever comes back finds it without loading the page again.
  await page.getByRole('link', { name: 'Atelier Modelo, Lda.' }).click()
  await someone.title('Rascunhos')
  // The list still knows it, although it was asked for before the page was loaded.
  await page.getByText('Há uma fatura que talvez já tenha saído. Abra-a primeiro, para o confirmar.').waitFor()
  const { body: check } = await someone.ask<DraftCheck>('POST', `${someone.company}/drafts/${id}/check`)
  await page.unroute('**/issue')
  const issued = await someone.ask('POST', `${someone.company}/drafts/${id}/issue`, { fingerprint: check.fingerprint, confirmed: check.to_confirm })
  assert.equal(issued.status, 200, JSON.stringify(issued.body))
  await page.locator(`a[href$="/rascunhos/${id}"]`).click()
  await someone.title(/^Documento de teste FT /)
  await someone.leaves()
})

test('whoever loads the page again in a stopped company also hears first that it may be out', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const id = await someone.makes(await lineOf(someone, '47.13'))
  await page.route(`**${someone.company}`, async (route) => {
    const response = await route.fetch()
    await route.fulfill({ response, json: { ...(await response.json()), stopped: true } })
  })
  await page.route('**/check', async (route) => {
    const response = await route.fetch()
    const body = (await response.json()) as DraftCheck
    const { detail } = JSON.parse(refusal('company_stopped').body) as { detail: string }
    const stopped = { pointer: '', line: null, field: null, code: 'company_stopped', detail, value: null }
    await route.fulfill({ response, json: { ...body, problems: [stopped], to_confirm: [] } })
  })
  await someone.goes(`/empresas/${someone.company.split('/').at(-1)}/rascunhos/${id}/rever?sem-resposta`)
  await page.getByRole('heading', { name: 'Não sabemos se a fatura saiu. Não fature outra vez antes de o confirmar.' }).waitFor()
  assert.equal(await page.getByText('Portal das Finanças').count(), 1)
  // It's about when it was asked: whoever hears it late could already have it issued.
  await page.clock.setFixedTime(new Date('2026-12-30T10:15:50Z'))
  await page.route(`**/documents/${id}`, async (route) => {
    await page.clock.setFixedTime(new Date('2026-12-30T10:16:10Z'))
    await route.continue()
  })
  await page.getByRole('button', { name: 'Ver se já saiu' }).click()
  await page.getByText('Às 10:15 ainda não tinha saído.').waitFor()
  // Another content can't be what was asked for, so from then on it can be issued somewhere else.
  await page.getByLabel('Quantidade').fill('2')
  await someone.saved()
  await page.getByRole('heading', { name: 'Não sabemos se a fatura saiu.' }).waitFor({ state: 'detached' })
  await page.reload()
  await someone.title(/^Fatura/)
  await page.getByText('115,94\u00a0€').first().waitFor()
  assert.equal(await page.getByRole('heading', { name: 'Não sabemos se a fatura saiu.' }).count(), 0)
  await someone.leaves()
})

test('once the company is open again, nobody is sent to issue somewhere else', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  let [stopped, asked] = [true, 0]
  await page.route(`**${someone.company}`, async (route) => {
    asked += 1
    const response = await route.fetch()
    await route.fulfill({ response, json: { ...(await response.json()), stopped } })
  })
  const portal = page.getByText('Portal das Finanças')
  await page.reload()
  await portal.waitFor()
  // They come back to the tab.
  stopped = false
  await page.evaluate(() => document.dispatchEvent(new Event('visibilitychange')))
  await portal.waitFor({ state: 'detached' })
  // While it's open nobody asks, whatever they do.
  const before = asked
  const goes = async (name: string, title: string) => {
    await page.getByRole('link', { name }).first().click()
    await someone.title(title)
  }
  await goes('Falta recibo', 'Falta recibo')
  await goes('Atelier Modelo, Lda.', 'Rascunhos')
  await page.evaluate(() => document.dispatchEvent(new Event('visibilitychange')))
  await page.waitForTimeout(300)
  assert.equal(asked, before)
  // And when they only change to another screen.
  stopped = true
  await page.reload()
  await portal.waitFor()
  await goes('Falta recibo', 'Falta recibo')
  stopped = false
  await goes('Atelier Modelo, Lda.', 'Rascunhos')
  await portal.waitFor({ state: 'detached' })
  await someone.leaves()
})

test('whoever was reviewing when the company stopped goes on there once it is open again', async () => {
  const someone = await Someone.signedIn()
  const id = await someone.makes(await lineOf(someone, '47.14'))
  await someone.goes(`/empresas/${someone.company.split('/').at(-1)}/rascunhos/${id}/rever`)
  await someone.title(REVIEW)
  await goesOnOnceOpen(someone, '**/issue', ISSUE)
  await someone.title(/^Documento de teste FT /)
  await someone.leaves()
})

test('a company that is open again before the page knew that it stopped stops nobody', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const id = await someone.makes(await lineOf(someone, '47.15'))
  await someone.goes(`/empresas/${someone.company.split('/').at(-1)}/rascunhos/${id}/rever`)
  await someone.title(REVIEW)
  await stopsOnce(someone, '**/issue', false)
  const button = page.getByRole('button', { name: ISSUE, exact: true })
  await page.waitForTimeout(1_600)
  const isRefused = page.waitForResponse('**/issue')
  const isRead = page.waitForResponse((it) => new URL(it.url()).pathname === someone.company)
  await button.click()
  await isRefused
  await isRead
  await page.getByText('Portal das Finanças').waitFor({ state: 'detached' })
  await page.waitForTimeout(1_600)
  await button.click()
  await someone.title(/^Documento de teste FT /)
  await someone.leaves()
})

test('coming back to the tab asks again, also if only this page heard that the company stopped', async () => {
  const someone = await Someone.signedIn()
  const { page, company } = someone
  const comesBack = () => page.evaluate(() => document.dispatchEvent(new Event('visibilitychange')))
  // What was said to a screen reader stays there for a moment, outside of the page.
  const portal = page.locator('main').getByText('Portal das Finanças')
  const id = await someone.makes(await lineOf(someone, '47.16'))
  const address = `/empresas/${company.split('/').at(-1)}/rascunhos/${id}`
  // Only the check says it.
  let isStopped = true
  await page.route('**/check', async (route) => {
    const response = await route.fetch()
    const body = (await response.json()) as DraftCheck
    const { detail } = JSON.parse(refusal('company_stopped').body) as { detail: string }
    const problem = { pointer: '', line: null, field: null, code: 'company_stopped', detail, value: null }
    await route.fulfill({ response, json: isStopped ? { ...body, problems: [problem], to_confirm: [] } : body })
  })
  await someone.goes(address)
  await page.getByRole('button', { name: 'Rever' }).first().click()
  await portal.first().waitFor()
  isStopped = false
  await comesBack()
  await portal.first().waitFor({ state: 'detached' })
  // It was refused, and nobody could read the company after that.
  await page.getByRole('button', { name: 'Rever' }).first().click()
  await someone.title(REVIEW)
  await page.waitForTimeout(1_600)
  let isDown = true
  await page.route(`**${company}`, (route) => (isDown ? route.abort() : route.continue()))
  await page.route('**/issue', (route) => route.fulfill(refusal('company_stopped')))
  const wasLost = page.waitForEvent('requestfailed', (it) => new URL(it.url()).pathname === company)
  await page.getByRole('button', { name: ISSUE, exact: true }).click()
  await portal.waitFor()
  await wasLost
  isDown = false
  await comesBack()
  await portal.waitFor({ state: 'detached' })
  await page.getByRole('button', { name: ISSUE, exact: true }).waitFor()
  await someone.leaves()
})
