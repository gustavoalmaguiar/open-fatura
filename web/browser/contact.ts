// SPDX-License-Identifier: AGPL-3.0-or-later
// Whom to talk to when the program can't help. The one of scripts/try-screens.py is made up.
import assert from 'node:assert/strict'
import { after, test } from 'node:test'
import type { Page } from 'playwright-core'
import { refusal } from './claims.ts'
import { close, first, home, lineOf, password, Someone } from './place.ts'

after(close)

const NAME = 'Apoio da Empresa de Exemplo'
const contact = (page: Page) => page.locator('.contact')
const app = `/app/companies/${first.id}`
/** Only one in the page, and only with these two links. */
async function isShown(page: Page): Promise<void> {
  await page.getByText(NAME).waitFor()
  assert.equal(await contact(page).count(), 1)
  assert.deepEqual(await contact(page).getByRole('link').evaluateAll((all) => all.map((it) => it.getAttribute('href'))), ['mailto:apoio%2Bprograma@exemplo.pt', 'tel:+351200000000'])
}

test('whoever can not sign in reads whom to talk to, before trying anything', async () => {
  const someone = await Someone.arrives({ size: 'phone' })
  const { page } = someone
  await page.getByText('Esqueceu-se da palavra-passe?').waitFor()
  await isShown(page)
  // As it was written, and not as the link has it.
  await page.getByRole('link', { name: 'apoio+programa@exemplo.pt', exact: true }).waitFor()
  await someone.looksRight('200-contacto-na-entrada')
  // Inside, nobody needs it.
  await someone.signIn()
  await someone.title('Rascunhos')
  assert.equal(await contact(page).count(), 0)
  await someone.leaves()
})

test('without a contact they know whom to ask, and without hearing of it nothing says that it failed', async () => {
  for (const answer of ['none', 'lost', 'refused'] as const) {
    const someone = await Someone.arrives({ path: '/entrar' })
    const { page, context } = someone
    let asked = 0
    await context.route('**/app/installation', (route) => {
      asked += 1
      if (answer === 'lost') return route.abort()
      return answer === 'none' ? route.fulfill({ status: 200, json: { contact: null } }) : route.fulfill(refusal('internal_error'))
    })
    await someone.goes('/entrar')
    await page.getByText('fale com quem gere este programa').waitFor()
    await page.waitForTimeout(500)
    assert.equal(await contact(page).count(), 0, answer)
    // It's only true if they didn't write one.
    assert.equal(await page.getByText('Se não sabe quem é, pergunte a quem lhe deu acesso.').count(), answer === 'none' ? 1 : 0, answer)
    if (answer === 'none') await someone.looksRight('204-sem-contacto')
    assert.equal(await page.getByRole('alert').count(), 0, answer)
    assert.equal(asked, 1, `${answer}: it's asked once`)
    await someone.leaves()
  }
})

test('only what there is of the contact is shown', async () => {
  const someone = await Someone.arrives()
  const { page, context } = someone
  let now = {}
  await context.route('**/app/installation', (route) => route.fulfill({ status: 200, json: { contact: { name: null, email: null, phone: null, ...now } } }))
  for (const [it, links] of [[{ name: '<b>Ana</b> & Rui' }, 0], [{ email: 'apoio@exemplo.pt' }, 1], [{ phone: '200 000 000' }, 1]] as const) {
    now = it
    await someone.goes(home(first))
    await contact(page).waitFor()
    // A name is only text.
    assert.equal((await contact(page).innerText()).replace(/\n+/g, '\n'), `Quem gere este programa:${'name' in it ? ` ${it.name}` : ''}${'email' in it ? `\n${it.email}` : ''}${'phone' in it ? `\n${it.phone}` : ''}`)
    assert.equal(await contact(page).getByRole('link').count(), links)
  }
  await someone.leaves()
})

test('a company that does not open says at once whom to talk to, also without a network by then', async () => {
  const someone = await Someone.signedIn({ size: 'phone', look: 'dark' })
  const { page } = someone
  await page.route(new RegExp(`${app}(/series)?$`), (route) => route.fulfill(refusal('company_unavailable')))
  // It was asked for when the page opened, and nothing asks again.
  await page.route('**/app/installation', () => assert.fail('it was asked for again'))
  await page.getByRole('button', { name: /^A sua conta/ }).click()
  await page.getByRole('menuitem', { name: 'Escolher outra empresa' }).click()
  await page.getByRole('link', { name: new RegExp(first.name) }).click()
  await page.getByRole('alert').waitFor()
  await isShown(page)
  await someone.looksRight('201-contacto-numa-empresa-que-nao-abre')
  await someone.leaves()
})

test('what can pass by itself says whom to talk to only when it happens again', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const id = await someone.makes(await lineOf(someone, '51.51'))
  await page.route(new RegExp(`/drafts/${id}$`), (route) => route.fulfill(refusal('internal_error')))
  await someone.goes(`${home(first)}/rascunhos/${id}`)
  await page.getByRole('alert').waitFor()
  assert.equal(await contact(page).count(), 0)
  await page.getByRole('button', { name: 'Tentar outra vez' }).click()
  await isShown(page)
  await someone.looksRight('202-contacto-a-segunda')
  await someone.leaves()
})

/** As the server says it, from the next time that the page reads the company. */
const isStopped = ({ page }: Someone) =>
  page.route(new RegExp(`${app}$`), async (route) => {
    const response = await route.fetch()
    await route.fulfill({ response, json: { ...(await response.json()), stopped: true } })
  })

test('what is hidden while someone signs in again does not count as the contact that they can see', async () => {
  const someone = await Someone.signedIn()
  const { page, context } = someone
  await isStopped(someone)
  await page.reload()
  await page.getByText('é preciso um relatório técnico').waitFor()
  await isShown(page)
  await context.clearCookies()
  await page.route(`**${app}/session`, (route) => (route.request().method() === 'POST' ? route.fulfill(refusal('company_unavailable')) : route.continue()))
  await page.getByRole('link', { name: 'Falta recibo' }).click()
  await page.getByLabel('Palavra-passe', { exact: true }).fill(password)
  await page.getByRole('button', { name: 'Entrar', exact: true }).click()
  await page.getByRole('alert').getByText(NAME).waitFor()
  await isShown(page)
  await someone.leaves()
})

test('a series is asked of an administrator, and with two reasons to call someone there is still one contact', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  // As for whoever isn't one.
  await page.route(`**${app}/series`, (route) => route.fulfill({ status: 200, json: { items: [], to_create: null } }))
  await page.reload()
  await page.getByText('Peça-a a um administrador desta empresa.').waitFor()
  assert.equal(await page.getByText(NAME).count(), 0)
  await isStopped(someone)
  await page.route(`**${app}/drafts?*`, (route) => route.fulfill(refusal('company_unavailable')))
  await page.reload()
  await page.getByText('é preciso um relatório técnico').waitFor()
  await page.getByRole('alert').waitFor()
  await isShown(page)
  await someone.looksRight('203-duas-razoes-e-um-contacto')
  await someone.leaves()
})
