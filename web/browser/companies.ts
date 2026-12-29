// SPDX-License-Identifier: AGPL-3.0-or-later
// More than one company in the same browser. Each one has its own accounts and its own session, so the same name in
// two of them is two accounts. Run it with: scripts/try-screens.py -- pnpm --dir web journey
import assert from 'node:assert/strict'
import { randomUUID } from 'node:crypto'
import { after, test } from 'node:test'
import type { Document, Draft, People } from '../src/contract/types.ts'
import type { Locator } from 'playwright-core'
import { refusal } from './claims.ts'
import { address, another, close, databaseOf, first, hasPrice, home, lineOf, losesASale, others, password, psql, SECRET, signsInElsewhere, Someone, type Company } from './place.ts'

after(close)

const [second = assert.fail(), third = assert.fail()] = others
const LIST = 'Escolher a empresa'
const app = (company: Company) => `/app/companies/${company.id}`

/** Its database takes no connections, as if it was broken. */
function closes(company: Company): { comesBack: () => void } {
  const database = databaseOf(company)
  psql('postgres', `alter database ${database} with allow_connections false`)
  psql('postgres', `select pg_terminate_backend(pid) from pg_stat_activity where datname = '${database}'`)
  return { comesBack: () => psql('postgres', `alter database ${database} with allow_connections true`) }
}

/**
 * The server only says that trying again is no use after it looked at every company, which it does each minute, or when
 * someone asks for one that it doesn't know.
 */
async function untilItSays(someone: Someone, text: Locator, tryAgain: () => Promise<void>): Promise<void> {
  for (let i = 0; i < 20 && !(await text.isVisible()); i += 1) {
    await someone.ask('POST', `/app/companies/${randomUUID()}/codes/about`, { code: 'ABCD' })
    await text.page().waitForTimeout(1_000)
    if (!(await text.isVisible())) await tryAgain()
  }
  await text.waitFor()
}

/** After its database is back, the server has to look at it once more. A wrong code says if it already did. */
async function opensAgain(someone: Someone, company: Company, status: 200 | 422): Promise<void> {
  const until = Date.now() + 90_000
  const asks = () =>
    status === 200 ? someone.ask('GET', `${app(company)}/session`) : someone.ask('POST', `${app(company)}/codes/about`, { code: 'ABCD' })
  while ((await asks()).status !== status) {
    assert.ok(Date.now() < until, `${company.name} is still closed`)
    await someone.ask('POST', `/app/companies/${randomUUID()}/codes/about`, { code: 'ABCD' })
    await someone.page.waitForTimeout(1_000)
  }
}

const rows = ({ page }: Someone) => page.getByRole('list', { name: LIST }).getByRole('listitem')
const row = ({ name, nif }: Company, who: string) => `${name} | NIF ${nif} · ${who}`
const texts = async (someone: Someone) => (await rows(someone).allInnerTexts()).map((it) => it.replace(/\s*\n\s*/g, ' | '))

async function choosesAnother({ page }: Someone): Promise<void> {
  await page.getByRole('button', { name: /A sua conta/ }).click()
  await page.getByRole('menuitem', { name: 'Escolher outra empresa' }).click()
}

/** `before` is what happens after the menu opens, and before they leave. */
async function leavesHere({ page }: Someone, before = async () => {}): Promise<void> {
  await page.getByRole('button', { name: /A sua conta/ }).click()
  const leave = page.getByRole('menuitem', { name: 'Sair desta empresa' })
  await leave.waitFor()
  await before()
  await leave.click()
}

/** Someone who signed in to all three, one at a time, and is in the list. */
async function accountant(as: { size?: 'phone'; look?: 'dark' } = {}): Promise<Someone> {
  const someone = await Someone.arrives({ ...as, path: '/' })
  await someone.title('Entrar')
  for (const company of [first, second, third]) {
    if (company !== first) await someone.page.getByRole('button', { name: 'Entrar noutra empresa' }).click()
    await someone.page.getByLabel('NIF da empresa').waitFor()
    await someone.signIn(undefined, undefined, company)
    await someone.title('Rascunhos')
    await someone.page.getByRole('link', { name: new RegExp(`^${company.name}`) }).waitFor()
    assert.equal(new URL(someone.page.url()).pathname, home(company))
    await choosesAnother(someone)
    await someone.title(LIST)
  }
  return someone
}

test('an accountant signs in to three companies, and leaves one and then all of them', async () => {
  const someone = await accountant()
  const { page, context } = someone
  // By name, and with who is there.
  assert.deepEqual(await texts(someone), [first, second, third].map((it) => row(it, 'rita · Administrador')))
  await someone.looksRight('27-tres-empresas')

  await rows(someone).filter({ hasText: second.name }).getByRole('link').click()
  await someone.title('Rascunhos')
  await leavesHere(someone)
  // At the door of the one that she left, where nobody has to know its NIF, or its name.
  await someone.title('Entrar')
  assert.equal(new URL(page.url()).pathname, home(second))
  assert.equal(await page.getByLabel('NIF da empresa').count(), 0)
  assert.equal(await page.getByText(second.name).count(), 0)
  await page.getByRole('button', { name: 'Escolher outra empresa' }).click()
  await someone.title(LIST)
  assert.deepEqual(await texts(someone), [first, third].map((it) => row(it, 'rita · Administrador')))
  assert.equal((await someone.ask('GET', `${app(first)}/series`)).status, 200)

  await page.getByRole('button', { name: 'Sair de todas' }).click()
  await page.getByLabel('NIF da empresa').waitFor()
  assert.deepEqual(await context.cookies(), [])
  for (const company of [first, third]) {
    await someone.goes(home(company))
    await someone.title('Entrar')
  }
  await someone.leaves()
})

test('every screen says that nothing here is real, also while it opens and when it fails', async () => {
  const someone = await accountant({ size: 'phone' })
  const { page } = someone
  const strip = page.locator('.test-strip', { hasText: 'Estes documentos não são faturas.' })
  const id = await (async () => {
    await someone.goes(home(first))
    await someone.title('Rascunhos')
    return someone.makes(await lineOf(someone, '10.00'))
  })()
  const inside = `${home(first)}/rascunhos/${id}`
  const screens = {
    '/': 'Escolher a empresa', '/entrar': 'Entrar', '/nada': 'Esta página não existe', [home(first)]: 'Rascunhos', [`${home(first)}/codigo`]: 'Tenho um código',
    [inside]: 'Fatura por emitir', [`${inside}/rever`]: 'Emitir este documento de teste?', [`${home(first)}/documentos/${randomUUID()}`]: 'Este documento não existe',
  }
  for (const [path, title] of Object.entries(screens)) {
    // Slow enough to see it opening, and then the company fails. Every frame of this counts.
    await page.route('**/app/**', async (route) => {
      await new Promise((resolve) => setTimeout(resolve, 150))
      await route.continue()
    })
    await someone.goes(path)
    await strip.waitFor()
    await someone.title(title)
    await strip.waitFor()
    await page.unrouteAll({ behavior: 'wait' })
  }
  await page.route(`**${app(first)}`, (route) => route.abort())
  await someone.goes(inside)
  await page.getByText('O servidor não respondeu.').waitFor()
  await strip.waitFor()
  await someone.looksRight('37-empresa-que-nao-abre')
  await page.unrouteAll({ behavior: 'wait' })
  await page.getByRole('button', { name: 'Tentar outra vez' }).click()
  await someone.title('Fatura por emitir')
  // Whoever has several open sees in the tab which one this is.
  assert.equal(await page.title(), `${first.name} · Fatura por emitir`)
  await someone.goes(`${inside}/rever`)
  await page.getByRole('region', { name: 'Emitir' }).getByText(`Emite: ${first.name} · NIF ${first.nif}`).waitFor()
  await someone.leaves()
})

test('a company that does not answer keeps nobody from the others, and nobody says that they left it', async () => {
  const someone = await accountant({ size: 'phone', look: 'dark' })
  const { page, context } = someone
  const { comesBack } = closes(third)
  try {
    // Whoever comes back to the page finds what is true now, with the name that it had before.
    await page.evaluate(() => dispatchEvent(new Event('focus')))
    await page.getByRole('heading', { name: `${third.name} não respondeu` }).waitFor({ timeout: 30_000 })
    assert.deepEqual(await texts(someone), [first, second].map((it) => row(it, 'rita · Administrador')))
    await someone.looksRight('28-uma-sem-responder')
    await rows(someone).filter({ hasText: first.name }).getByRole('link').click()
    await someone.title('Rascunhos')

    await choosesAnother(someone)
    await page.getByRole('button', { name: 'Sair de todas' }).click()
    await page.getByRole('heading', { name: `Não conseguimos sair de ${third.name}` }).waitFor({ timeout: 30_000 })
    await page.getByText('Se este computador não for seu, feche o browser.').waitFor()
    await someone.looksRight('33-nao-saiu-de-uma')
    assert.equal(await rows(someone).count(), 0)
    assert.equal((await context.cookies()).length, 1)
    // Her session is still there, and the page never says that it isn't.
    // It says who to tell, and offers no button to try again what trying again doesn't solve.
    await someone.goes(home(third))
    await someone.title('Não conseguimos saber se já entrou')
    await untilItSays(someone, page.getByText('Avise quem gere este programa'), () => page.getByRole('button', { name: 'Tentar outra vez' }).click())
    assert.equal(await page.getByRole('button', { name: 'Tentar outra vez' }).count(), 0)
  } finally {
    comesBack()
  }
  await someone.goes('/')
  const isBack = page.getByRole('button', { name: 'Sair', exact: true })
  await opensAgain(someone, third, 200)
  await someone.goes('/')
  // With only one, the page goes there.
  await someone.title('Rascunhos')
  await choosesAnother(someone)
  await isBack.click()
  await page.getByLabel('NIF da empresa').waitFor()
  assert.deepEqual(await context.cookies(), [])
  await someone.leaves()
})

test('two people in the same browser, each in a company, never get in the way of each other', async () => {
  const boss = await Someone.arrives({ path: home(second) })
  await (await boss.signIn()).title('Rascunhos')
  await another(boss, 'marta')
  await boss.leaves()

  const someone = await Someone.signedIn()
  const { page } = someone
  const id = await someone.makes(await lineOf(someone, '71.71'))
  await someone.goes(`${home(first)}/rascunhos/${id}`)
  await someone.total('88,20 €')
  await signsInElsewhere(someone, 'marta', SECRET, second)
  // Nothing changed here, and nobody asks who she is.
  await page.getByRole('textbox', { name: 'Preço sem IVA' }).fill('72')
  await someone.saved()
  await page.waitForTimeout(500)
  const { body } = await someone.ask<Draft>('GET', `${app(first)}/drafts/${id}`)
  assert.deepEqual([Number(body.lines[0]?.unit_price), body.changed_by?.name], [72, 'rita'])
  await page.keyboard.press('ControlOrMeta+Enter')
  await page.getByRole('button', { name: 'Emitir documento de teste' }).click()
  await someone.title(/^Documento de teste .* emitido$/)
  assert.equal((await someone.ask<Document>('GET', `${app(first)}/documents/${id}`)).body.user_code, 'rita')

  await choosesAnother(someone)
  await someone.title(LIST)
  assert.deepEqual(await texts(someone), [row(first, 'rita · Administrador'), row(second, 'marta · Passa faturas')])
  await rows(someone).filter({ hasText: second.name }).getByRole('link').click()
  await page.getByRole('button', { name: 'A sua conta: marta' }).waitFor()
  await leavesHere(someone)
  await someone.title('Entrar')
  // Only the other one is left.
  await someone.goes('/')
  await page.getByRole('button', { name: 'A sua conta: rita' }).waitFor()
  await someone.leaves()
})

test('a code only works in the company that gave it, and the page of the program says where', async () => {
  const boss = await Someone.arrives({ path: home(second) })
  await (await boss.signIn()).title('Rascunhos')
  const { body } = await boss.ask<{ code: string }>('POST', `${app(second)}/invitations`, { user_code: 'nora', name: 'Nora Exemplo', role: 'member' })
  await boss.leaves()

  const someone = await Someone.arrives({ path: '/' })
  const { page } = someone
  await page.getByText('Se lhe deram um código, abra o endereço que veio com ele.').waitFor()
  const uses = async (company: Company) => {
    await someone.goes(`${home(company)}/codigo`)
    await page.getByLabel('Código').fill(body.code)
    await page.keyboard.press('Enter')
  }
  await uses(first)
  await page.getByText('O código não existe').waitFor()
  await uses(second)
  await someone.title(`Convite para ${second.name}`)
  // The same name as someone in the other company is someone else here.
  await page.getByLabel('Invente um nome de entrada').fill('nora')
  await page.getByLabel('Invente uma palavra-passe').fill(SECRET)
  await page.keyboard.press('Enter')
  await someone.title('Rascunhos')
  assert.equal(new URL(page.url()).pathname, home(second))
  await someone.goes(home(first))
  await someone.signIn('nora', SECRET)
  await page.locator('.notice.bad').waitFor()
  assert.equal(await page.getByRole('heading', { name: 'Rascunhos' }).count(), 0)
  await someone.leaves()
})

/** Inside the page, because loading it again would forget what it was waiting for. */
const goesInside = ({ page }: Someone, path: string) =>
  page.evaluate((to) => {
    history.pushState({}, '', to)
    dispatchEvent(new PopStateEvent('popstate'))
  }, path)
const slow = (someone: Someone, path: RegExp, method: string) =>
  someone.page.route(path, async (route) => {
    if (route.request().method() === method) await new Promise((resolve) => setTimeout(resolve, 1_500))
    await route.continue()
  })
/** The ways into a company, up to the moment when only the answer is missing. */
const WAYS_IN: Record<string, (someone: Someone) => Promise<unknown>> = {
  'the page to sign in': async (someone) => {
    await someone.goes('/entrar')
    await slow(someone, /\/session$/, 'POST')
    await someone.signIn()
  },
  'a code': async (someone) => {
    const { page } = someone
    const boss = await Someone.signedIn()
    const { body } = await boss.ask<{ code: string }>('POST', `${boss.company}/invitations`, { user_code: 'odete', name: 'Odete Exemplo', role: 'member' })
    await boss.leaves()
    await someone.goes(`${home(first)}/codigo`)
    await page.getByLabel('Código').fill(body.code)
    await page.keyboard.press('Enter')
    await page.getByLabel('Invente um nome de entrada').fill('odete')
    await page.getByLabel('Invente uma palavra-passe').fill(SECRET)
    await slow(someone, /\/redeem$/, 'POST')
    await page.keyboard.press('Enter')
  },
  'the name that is there now': async (someone) => {
    const { page } = someone
    const boss = await Someone.signedIn()
    await another(boss, 'olivia')
    await boss.leaves()
    await someone.goes(home(first))
    await someone.signIn()
    await someone.title('Rascunhos')
    await signsInElsewhere(someone, 'olivia')
    await page.getByRole('button', { name: 'Nova fatura' }).first().click()
    await page.getByRole('button', { name: 'Continuar como olivia' }).waitFor()
    await slow(someone, /\/session$/, 'GET')
    await page.getByRole('button', { name: 'Continuar como olivia' }).click()
  },
}
test('a wrong password never takes the cursor from whoever is already correcting the name', async () => {
  const someone = await Someone.arrives()
  const { page } = someone
  await someone.title('Entrar')
  await slow(someone, /\/session$/, 'POST')
  await someone.signIn('rit', 'isto não é a palavra-passe')
  const name = page.getByLabel('Nome de entrada')
  await name.click()
  await name.press('End')
  await page.keyboard.type('a da silva exemplo', { delay: 120 })
  await page.locator('.notice.bad').waitFor()
  assert.deepEqual([await name.inputValue(), await page.getByLabel('Palavra-passe', { exact: true }).inputValue()], ['rita da silva exemplo', 'isto não é a palavra-passe'])
  // Whoever waits for it finds the password ready to be written again.
  await page.keyboard.press('Enter')
  await page.waitForTimeout(2_000)
  assert.equal(await page.evaluate(() => (document.activeElement as HTMLInputElement).name), 'password')
  await someone.leaves()
})

for (const [way, comesIn] of Object.entries(WAYS_IN)) {
  test(`whoever comes in with ${way} and goes to another company stays there`, async () => {
    const someone = await Someone.arrives({ path: '/entrar' })
    const { page } = someone
    await comesIn(someone)
    await page.waitForTimeout(200)
    await goesInside(someone, home(second))
    await page.waitForTimeout(3_500)
    assert.equal(new URL(page.url()).pathname, home(second))
    // The session is there all the same, for when they come back.
    await goesInside(someone, home(first))
    await someone.title('Rascunhos')
    await someone.leaves()
  })
}

test('with the NIF, whoever has to wait hears that it can be that, and nobody learns which companies there are', async () => {
  const boss = await Someone.arrives({ path: home(second) })
  await (await boss.signIn()).title('Rascunhos')
  await another(boss, 'tito')
  await boss.leaves()

  const someone = await Someone.arrives({ path: '/' })
  const { page } = someone
  const says = async (company: Pick<Company, 'nif'>, secret: string) => {
    await page.getByLabel('NIF da empresa').fill(company.nif)
    await page.getByLabel('Nome de entrada').fill('tito')
    await page.getByLabel('Palavra-passe', { exact: true }).fill(secret)
    const answered = page.waitForResponse((it) => it.request().method() === 'POST')
    await page.keyboard.press('Enter')
    await answered
    return page.locator('.notice.bad').innerText()
  }
  // The generic one of final consumers, which no company has.
  const nobody = await says({ nif: '999999990' }, SECRET)
  for (let i = 0; i < 5; i += 1) assert.equal(await says(second, 'não é esta'), nobody)
  assert.equal(await says(second, SECRET), nobody)
  for (const it of [/Confirme o NIF, o nome e a palavra-passe/, /é preciso esperar alguns minutos, mesmo com tudo certo/, /pode estar indisponível/]) assert.match(nobody, it)
  // What isn't a NIF is said in the field, before anyone thinks that the password is wrong.
  await page.getByLabel('NIF da empresa').fill('59999')
  await page.keyboard.press('Enter')
  await page.getByText('O NIF de uma empresa tem 9 algarismos.').waitFor()
  assert.equal(await page.locator('.notice.bad').count(), 0)
  await someone.looksRight('29-entrar-com-o-nif')
  // Whoever knows the address of the company hears how long.
  await someone.goes(home(second))
  await someone.signIn('tito', SECRET)
  await page.getByText(/Pode tentar daqui a/).waitFor()
  await someone.leaves()
})

test('whoever leaves a company hears where they are still signed in, also if it was in another tab', async () => {
  const someone = await Someone.arrives({ path: home(first) })
  await (await someone.signIn()).title('Rascunhos')
  const { page, context } = someone
  const account = page.getByRole('button', { name: /A sua conta/ })
  await account.click()
  await page.getByRole('menuitem', { name: 'Sair', exact: true }).waitFor()
  await page.keyboard.press('Escape')
  // Nothing tells this page, which only finds it out when someone opens the menu.
  await signsInElsewhere(someone, 'rita', password, second)
  await account.click()
  await page.getByRole('menuitem', { name: 'Sair desta empresa' }).click()
  await someone.title('Entrar')
  const still = page.getByRole('heading', { name: `Ainda há sessão aberta em ${second.name}` })
  await still.waitFor()
  await someone.looksRight('38-ainda-ha-sessao')
  assert.equal((await context.cookies()).length, 1)
  await page.getByRole('button', { name: 'Sair de todas' }).click()
  await still.waitFor({ state: 'detached' })
  assert.equal((await context.cookies()).length, 0)
  // Whoever just arrives at the door of a company left nothing, so nothing is said.
  await signsInElsewhere(someone, 'rita', password, second)
  await someone.goes(home(first))
  await someone.title('Entrar')
  await page.waitForTimeout(500)
  assert.equal(await still.count(), 0)
  await someone.leaves()
})

test('whoever leaves a company while another one does not answer hears that nobody knows', async () => {
  const someone = await Someone.arrives({ path: home(first) })
  await (await someone.signIn()).title('Rascunhos')
  const { page } = someone
  await signsInElsewhere(someone, 'rita', password, second)
  const unsure = page.getByRole('heading', { name: 'Não conseguimos confirmar se há outra empresa aberta neste browser' })
  const { comesBack } = closes(second)
  try {
    await leavesHere(someone)
    await someone.title('Entrar')
    await unsure.waitFor({ timeout: 30_000 })
    await page.getByText('Se não der, feche o browser.').waitFor()
    await someone.looksRight('40-nao-se-sabe-se-ha-outra')
  } finally {
    comesBack()
  }
  // Not even the list, and it says the same.
  await opensAgain(someone, second, 200)
  await (await someone.signIn()).title('Rascunhos')
  await leavesHere(someone, () => page.route('**/app/sessions', (route) => route.abort()))
  await unsure.waitFor()
  await page.unroute('**/app/sessions')
  await page.getByRole('button', { name: 'Sair de todas' }).click()
  await unsure.waitFor({ state: 'detached' })
  assert.equal((await someone.context.cookies()).length, 0)
  await someone.leaves()
})

test('a company that stops while someone issues says whom to tell, and that nothing went out', async () => {
  const someone = await Someone.arrives({ path: home(first) })
  await (await someone.signIn()).title('Rascunhos')
  const { page, company } = someone
  const id = await someone.makes(await lineOf(someone, '95.95'))
  await someone.goes(`${home(first)}/rascunhos/${id}/rever`)
  await someone.title('Emitir este documento de teste?')
  const issue = page.getByRole('button', { name: 'Emitir documento de teste' })
  await issue.waitFor()
  const { comesBack } = closes(first)
  try {
    const until = Date.now() + 60_000
    while ((await someone.ask<{ code?: string }>('GET', `${company}/session`)).body.code !== 'company_unavailable') {
      assert.ok(Date.now() < until, 'the server never said that it does not open')
      await someone.ask('POST', `/app/companies/${randomUUID()}/codes/about`, { code: 'ABCD' })
      await page.waitForTimeout(1_000)
    }
    const asked: string[] = []
    page.on('request', (it) => {
      const { pathname } = new URL(it.url())
      if (pathname.startsWith('/app/')) asked.push(`${it.method()} ${pathname.split('/').at(-1)}`)
    })
    await issue.click()
    await page.getByText('Esta empresa não abre, e nada foi emitido. Tentar outra vez não resolve: avise quem gere este programa.').waitFor({ timeout: 3_000 })
    await page.waitForTimeout(3_000)
    assert.deepEqual(asked, ['GET session'])
    assert.equal(await page.getByText('Confirme a ligação à internet').count(), 0)
    await someone.looksRight('39-empresa-parou-ao-emitir')
  } finally {
    comesBack()
  }
  await opensAgain(someone, first, 200)
  assert.equal((await someone.ask('GET', `${company}/documents/${id}`)).status, 404)
  await issue.click()
  await someone.title(/^Documento de teste FT .* emitido$/)
  await someone.leaves()
})

test('changing the password in one company changes it only there, and what waits elsewhere says where', async () => {
  const boss = await Someone.arrives({ path: home(second) })
  await (await boss.signIn()).title('Rascunhos')
  await another(boss, 'vera')
  const people = await boss.ask<{ items: { id: string; user_code: string }[] }>('GET', `${app(second)}/people`)
  const { id } = people.body.items.find((it) => it.user_code === 'vera') ?? assert.fail()
  const admin = await Someone.signedIn()
  await another(admin, 'vera')
  await admin.leaves()

  const someone = await (await Someone.arrives()).signIn('vera', SECRET)
  await someone.title('Rascunhos')
  const { page } = someone
  await signsInElsewhere(someone, 'vera', SECRET, second)
  assert.equal((await boss.ask('POST', `${app(second)}/people/${id}/new-password`)).status, 204)
  // It ended her sessions there, and only there.
  await choosesAnother(someone)
  await someone.title(LIST)
  assert.deepEqual(await texts(someone), [row(first, 'vera · Passa faturas')])
  await signsInElsewhere(someone, 'vera', SECRET, second)
  await page.reload()
  await rows(someone).nth(1).waitFor()
  assert.deepEqual(await texts(someone), [row(first, 'vera · Passa faturas'), row(second, 'vera · Tem de mudar a palavra-passe')])
  await rows(someone).nth(1).getByRole('link').click()
  await someone.title('Escolha outra palavra-passe')
  await page.getByText('Muda só nesta empresa.').waitFor()
  // Before writing another one, it's clear whose it is.
  await page.locator('main').getByText(second.name).waitFor()
  await page.getByText(`NIF ${second.nif}`).waitFor()
  await page.getByLabel('Palavra-passe atual', { exact: true }).fill(SECRET)
  await page.getByLabel('Palavra-passe nova', { exact: true }).fill('uma só para aqui dentro')
  await page.keyboard.press('Enter')
  await someone.title('Rascunhos')
  await page.getByRole('link', { name: new RegExp(`^${second.name}`) }).waitFor()
  // In the other one, the old one still works.
  const other = await (await Someone.arrives()).signIn('vera', SECRET)
  await other.title('Rascunhos')
  await other.leaves()
  await boss.leaves()
  await someone.leaves()
})

test('what is not saved in one company waits there while the person is in another', async () => {
  const someone = await Someone.signedIn()
  const { page, context } = someone
  await signsInElsewhere(someone, 'rita', password, second)
  const id = await someone.makes(await lineOf(someone, '10.00'))
  // Without loading the page again, or nothing would be left of what it knows.
  await page.reload()
  await page.locator(`a[href$="${id}"]`).first().click()
  await someone.total('12,30 €')
  const isDown = { now: true }
  await page.route(/\/drafts\/[^/?]+$/, async (route) => {
    if (route.request().method() !== 'PUT') return route.continue()
    if (isDown.now) return route.abort()
    // Slower than the page, or this would only sometimes see that it waits.
    await new Promise((resolve) => setTimeout(resolve, 800))
    return route.continue()
  })
  await page.getByRole('textbox', { name: 'Preço sem IVA' }).fill('12')
  await page.getByText('Sem ligação.').waitFor()
  await choosesAnother(someone)
  await page.getByRole('heading', { name: `Falta gravar o que escreveu em ${first.name}` }).waitFor()
  await rows(someone).filter({ hasText: second.name }).getByRole('link').click()
  await page.getByRole('link', { name: new RegExp(`^${second.name}`) }).waitFor()

  // Her session there ends, and the one here doesn't.
  await context.clearCookies({ name: new RegExp(first.id.replaceAll('-', '')) })
  isDown.now = false
  await choosesAnother(someone)
  await page.getByText('Tem de entrar outra vez nessa empresa.').waitFor()
  await page.getByRole('link', { name: 'Entrar', exact: true }).click()
  await someone.title('A sua sessão acabou')
  await page.getByLabel('Palavra-passe', { exact: true }).fill(password)
  await page.keyboard.press('Enter')
  await someone.title('Rascunhos')
  await hasPrice(someone, `${app(first)}/drafts/${id}`, 12)
  await someone.leaves()
})

test('a sale with a lost answer waits for her, whoever comes to another company', async () => {
  const boss = await Someone.arrives({ path: home(second) })
  await (await boss.signIn()).title('Rascunhos')
  await another(boss, 'dora')
  await boss.leaves()

  const someone = await Someone.signedIn()
  const { page } = someone
  const { id, status } = await losesASale(someone, '91.91')
  await signsInElsewhere(someone, 'dora', SECRET, second)
  await page.evaluate(() => dispatchEvent(new Event('focus')))
  await page.waitForTimeout(1_000)
  await someone.title('Não sabemos se o documento foi emitido')
  assert.equal(await status(), 404)
  await page.getByRole('button', { name: 'Emitir', exact: true }).click()
  await someone.title(/^Documento de teste .* emitido$/)
  assert.equal((await someone.ask<Document>('GET', `${app(first)}/documents/${id}`)).body.user_code, 'rita')
  await someone.leaves()
})

test('the names of a company are only about that one, and choosing there changes nothing in the others', async () => {
  const someone = await Someone.signedIn()
  const { page, context } = someone
  await another(someone, 'ivo')
  await signsInElsewhere(someone, 'rita', password, second)
  const beside = await context.newPage()
  await beside.goto(`${address}${home(second)}`)
  const hers = beside.getByRole('button', { name: 'A sua conta: rita' })
  await hers.waitFor()

  const { id } = await losesASale(someone, '92.92')
  await signsInElsewhere(someone, 'ivo')
  await page.getByRole('button', { name: 'Emitir', exact: true }).click()
  await someone.title('Entrou outra pessoa neste browser')
  // Rita comes back, but to the other company. Here it's still Ivo.
  await signsInElsewhere(someone, 'rita', password, second)
  await page.evaluate(() => dispatchEvent(new Event('focus')))
  await page.waitForTimeout(500)
  await someone.title('Entrou outra pessoa neste browser')
  await page.getByRole('button', { name: 'Continuar como ivo' }).click()
  await page.getByRole('button', { name: 'A sua conta: ivo' }).waitFor()
  await someone.title('Rascunhos')
  assert.equal(new URL(page.url()).pathname + new URL(page.url()).search, home(first))
  await page.waitForTimeout(1_000)
  assert.equal((await someone.ask('GET', `${app(first)}/documents/${id}`)).status, 404)
  await choosesAnother(someone)
  await someone.title(LIST)
  assert.deepEqual(await texts(someone), [row(first, 'ivo · Passa faturas'), row(second, 'rita · Administrador')])
  // In the other window she signed in again, so it asks her, and nobody else.
  await beside.evaluate(() => dispatchEvent(new Event('focus')))
  await beside.getByRole('button', { name: 'Continuar como rita' }).click()
  await hers.waitFor()
  await beside.close()
  await someone.leaves()
})

test('when a company is out of order, nobody hears that a password or a code is wrong', async () => {
  const boss = await Someone.arrives({ path: home(second) })
  await (await boss.signIn()).title('Rascunhos')
  const { body } = await boss.ask<{ code: string }>('POST', `${app(second)}/invitations`, { user_code: 'rosa', name: 'Rosa Exemplo', role: 'member' })
  await boss.leaves()
  const someone = await Someone.arrives({ path: home(second) })
  await someone.title('Entrar')
  const { page, context } = someone
  const beside = await context.newPage()
  await beside.goto(`${address}${home(second)}/codigo`)
  await beside.getByLabel('Código').fill(body.code)

  const { comesBack } = closes(second)
  try {
    const doesNotOpen = 'Esta empresa não está disponível, e tentar outra vez não resolve.'
    await someone.signIn()
    // It can be something that passes, and then it says to try later. It never says that the password is wrong.
    await page.getByText('O programa não conseguiu conferir o nome e a palavra-passe.').or(page.getByText(doesNotOpen)).waitFor({ timeout: 30_000 })
    await untilItSays(someone, page.getByText(doesNotOpen), () => page.getByRole('button', { name: 'Entrar', exact: true }).click())
    let asked = 0
    page.on('request', () => (asked += 1))
    const once = asked
    await page.waitForTimeout(3_000)
    assert.equal(asked, once)
    assert.equal(await page.getByText(/não estão certos/).count(), 0)
    assert.equal(await page.getByLabel('Palavra-passe', { exact: true }).inputValue(), password)
    await someone.looksRight('31-sem-conferir')
    await beside.keyboard.press('Enter')
    await beside.getByText(doesNotOpen).waitFor({ timeout: 30_000 })
    assert.equal(await beside.getByText('O código não existe').count(), 0)
  } finally {
    comesBack()
  }
  // The same code still works, as soon as the server finds the company again.
  await opensAgain(someone, second, 422)
  await beside.getByRole('button', { name: 'Continuar' }).click()
  await beside.getByRole('heading', { level: 1, name: `Convite para ${second.name}` }).waitFor()
  await beside.close()
  await someone.leaves()
})

test('an address that nobody knows can be of a company that the server never managed to read', async () => {
  const someone = await Someone.arrives({ path: `/empresas/${randomUUID()}` })
  const { page } = someone
  await someone.signIn()
  await page.getByText('O nome ou a palavra-passe não estão certos.').waitFor()
  // One with nothing inside, as a copy that was left halfway.
  const broken = `open_fatura_${randomUUID().replaceAll('-', '')}`
  psql('postgres', `create database ${broken} owner open_fatura_owner`)
  try {
    // The server looks for new ones at most every 5 seconds.
    await page.waitForTimeout(6_000)
    await someone.signIn()
    await page.getByText('Esta empresa não está disponível, e tentar outra vez não resolve.').waitFor({ timeout: 30_000 })
    assert.equal(await page.getByText(/não estão certos/).count(), 0)
    // It keeps nobody else from working.
    await someone.goes(home(first))
    await someone.signIn()
    await someone.title('Rascunhos')
  } finally {
    psql('postgres', `drop database ${broken} with (force)`)
  }
  await someone.leaves()
})

test('signing in with the NIF takes as people write it, and says that it is working', async () => {
  const someone = await Someone.arrives({ path: '/' })
  const { page } = someone
  await page.getByLabel('NIF da empresa').fill(`PT ${second.nif.replace(/(...)(...)(...)/, '$1 $2 $3')}`)
  await page.getByLabel('Nome de entrada').fill('rita')
  await page.getByLabel('Palavra-passe', { exact: true }).fill('não é esta')
  await page.keyboard.press('Enter')
  // The server takes 2 seconds to say no, so that nobody learns anything from the time.
  await page.getByRole('button', { name: 'A entrar…' }).waitFor()
  await page.locator('.notice.bad').waitFor()
  await page.getByLabel('Palavra-passe', { exact: true }).fill(password)
  await page.keyboard.press('Enter')
  await page.getByRole('link', { name: new RegExp(`^${second.name}`) }).waitFor()
  await someone.leaves()
})

test('a code that may be spent is never said to be unspent', async () => {
  const boss = await Someone.arrives({ path: home(second) })
  await (await boss.signIn()).title('Rascunhos')
  const { body } = await boss.ask<{ code: string }>('POST', `${app(second)}/invitations`, { user_code: 'nuno', name: 'Nuno Exemplo', role: 'member' })
  await boss.leaves()

  const someone = await Someone.arrives({ path: `${home(second)}/codigo` })
  const { page } = someone
  const says = async (text: string) => {
    await page.getByText(text).waitFor()
    assert.equal(await page.getByText('não se gastou').count(), 0)
  }
  await page.getByLabel('Código').fill(body.code)
  await page.keyboard.press('Enter')
  await page.getByLabel('Invente um nome de entrada').fill('nuno')
  await page.getByLabel('Invente uma palavra-passe').fill(SECRET)
  // It's used, and neither that nor signing in gets an answer.
  let asked = 0
  await page.route('**/codes/redeem', async (route) => {
    asked += 1
    if (asked > 1) return route.fulfill(refusal('try_again'))
    await route.fetch()
    await route.abort()
  })
  await page.route(/\/companies\/[^/]+\/session$/, (route) => route.abort())
  const button = page.getByRole('button', { name: 'Criar o acesso e entrar' })
  await button.click()
  await says('O código pode já ter servido. Tente outra vez, com o mesmo nome e a mesma palavra-passe.')
  await button.click()
  await says('O código pode já ter servido. Tente outra vez daqui a pouco, com o mesmo nome e a mesma palavra-passe.')
  await someone.looksRight('34-codigo-que-pode-ter-servido')
  // And it's true: the server says that it was used, and the page signs in with them.
  const other = await someone.context.newPage()
  await other.goto(page.url())
  await page.unrouteAll()
  await button.click()
  await someone.title('Rascunhos')
  await page.getByRole('button', { name: 'A sua conta: nuno' }).waitFor()
  // Whoever begins again has a page that remembers nothing.
  await other.route('**/codes/**', (route) => route.fulfill(refusal('try_again')))
  await other.getByLabel('Código').fill(body.code)
  await other.keyboard.press('Enter')
  await other.getByText('O programa não conseguiu conferir o código. Tente outra vez daqui a pouco.').waitFor()
  assert.equal(await other.getByText('não se gastou').count(), 0)
  await other.close()
  await someone.leaves()
})

test('whoever comes back with a password to change changes it, and still has the code', async () => {
  const boss = await Someone.arrives({ path: home(second) })
  await (await boss.signIn()).title('Rascunhos')
  await another(boss, 'iris')
  const people = (await boss.ask<People>('GET', `${app(second)}/people`)).body.items
  const iris = people.find((it) => it.user_code === 'iris') ?? assert.fail()
  assert.equal((await boss.ask('POST', `${app(second)}/people/${iris.id}/new-password`)).status, 204)
  const now = (await boss.ask<People>('GET', `${app(second)}/people`)).body.items.find((it) => it.user_code === 'iris') ?? assert.fail()
  const removed = await boss.ask('DELETE', `${app(second)}/people/${iris.id}`, undefined, { 'If-Match': `"${now.revision}"` })
  assert.ok(removed.status < 300, JSON.stringify(removed.body))
  const { body } = await boss.ask<{ code: string }>('POST', `${app(second)}/invitations`, { user_code: 'iris2', name: 'Iris Exemplo', role: 'member' })
  await boss.leaves()

  const someone = await Someone.arrives({ path: `${home(second)}/codigo` })
  const { page } = someone
  await page.getByLabel('Código').fill(body.code)
  await page.keyboard.press('Enter')
  await page.getByLabel('Invente um nome de entrada').fill('iris')
  await page.getByLabel('Invente uma palavra-passe').fill(SECRET)
  await page.keyboard.press('Enter')
  await someone.title('Escolha outra palavra-passe')
  await page.getByText(second.name).waitFor()
  assert.ok(!page.url().includes(body.code))
  await page.getByLabel('Palavra-passe atual', { exact: true }).fill(SECRET)
  await page.getByLabel('Palavra-passe nova', { exact: true }).fill('outra vez uma bem comprida')
  await page.keyboard.press('Enter')
  await someone.title(`Convite para ${second.name}`)
  await page.getByText('A palavra-passe mudou. Falta só usar o código, que ainda está aqui.').waitFor()
  await someone.looksRight('34-volta-ao-codigo')
  await page.getByRole('button', { name: 'Criar o acesso e entrar' }).click()
  await someone.title('Rascunhos')
  await page.getByRole('button', { name: 'A sua conta: iris' }).waitFor()
  await someone.leaves()
})
