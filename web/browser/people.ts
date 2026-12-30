// SPDX-License-Identifier: AGPL-3.0-or-later
// Who is in the company, and inviting someone. A code gives access to whoever has it, so every journey here also looks for it where it can't be.
import assert from 'node:assert/strict'
import { after, test } from 'node:test'
import type { Page, Route } from 'playwright-core'
import type { People } from '../src/contract/types.ts'
import { refusal } from './claims.ts'
import { address, another, close, first, password, readsCopies, SECRET, signsInElsewhere, Someone, TAB } from './place.ts'

after(close)

const TITLE = 'Pessoas da empresa'
const list = `/empresas/${first.id}/pessoas`
const people = async (someone: Someone) => (await someone.ask<People>('GET', `/app/companies/${first.id}/people`)).body

/** Everything that the page writes in the console, and every address that it goes to. */
function listens({ page }: Someone): string[] {
  const heard: string[] = []
  page.on('console', (it) => heard.push(it.text()))
  page.on('request', (it) => heard.push(it.url()))
  page.on('framenavigated', (it) => heard.push(it.url()))
  return heard
}
const opens = async (someone: Someone) => {
  await someone.goes(list)
  await someone.title(TITLE)
}
const invites = async (someone: Someone) => {
  await opens(someone)
  await someone.page.getByRole('button', { name: 'Convidar' }).click()
  await someone.title('Convidar uma pessoa')
}
const codeOf = async (page: Page): Promise<string> => (await page.locator('.given code').textContent()) ?? assert.fail('no code')
const uses = async (code: string): Promise<Someone> => {
  const someone = await Someone.arrives({ path: `/empresas/${first.id}/codigo` })
  await someone.page.getByLabel('Código').fill(code)
  await someone.page.getByRole('button', { name: 'Continuar' }).click()
  return someone
}
const REFUSED = 'O código não existe, já foi usado, passou do prazo ou é de outra empresa.'

test('the accountant gets in with what the administrator sent, and only reads', async () => {
  const someone = await Someone.signedIn()
  const { page, context } = someone
  const canRead = await readsCopies(context)
  const heard = listens(someone)
  await page.getByRole('button', { name: /^A sua conta/ }).click()
  await page.getByRole('menuitem', { name: TITLE }).click()
  await someone.title(TITLE)
  // Nobody else can give her another password.
  await page.getByRole('heading', { name: 'Mais ninguém administra esta empresa' }).waitFor()
  await someone.looksRight('80-pessoas')
  await page.getByRole('button', { name: 'Convidar' }).click()
  await someone.title('Convidar uma pessoa')
  await page.getByRole('button', { name: 'Convidar' }).click()
  await page.getByText('Escolha uma resposta.').waitFor()
  assert.equal(await page.getByRole('radio', { checked: true }).count(), 0)
  await page.getByLabel(/^Sim, ou alguém que só precisa/).check()
  await page.getByText('Não emite nem muda nada').waitFor()
  assert.equal(await page.getByText('Também pode anular faturas').count(), 0)
  await page.getByLabel('Nome da pessoa').fill('Tomás Exemplo')
  assert.equal(await page.getByLabel('Código de utilizador').inputValue(), 'tomas')
  await someone.looksRight('81-convidar')
  await page.getByRole('button', { name: 'Convidar' }).click()
  await someone.title('Convite para Tomás Exemplo')
  await page.getByText('quem o tiver entra no lugar dela.').waitFor()
  await someone.looksRight('82-o-codigo')
  const code = await codeOf(page)
  const letter = (await page.locator('.letter').textContent()) ?? ''
  assert.ok(letter.startsWith(`Rita Exemplo, de ${first.name}, deu-lhe acesso ao programa`), letter)
  assert.ok(letter.includes(`1. Abra ${address}/empresas/${first.id}/codigo `), letter)
  assert.ok(letter.includes(`2. Escreva o código: ${code}\n`), letter)
  assert.ok(letter.includes(`${address}/entrar, com o NIF de cada uma`), letter)
  assert.ok(letter.includes('o primeiro PDF que alguém descarrega'), letter)
  assert.ok(letter.endsWith('Só para desenvolver, com dados inventados. Os documentos não são faturas.'), letter)
  await page.getByRole('button', { name: 'Copiar Texto para enviar' }).click()
  if (canRead) assert.equal(await page.evaluate(() => navigator.clipboard.readText()), letter)
  // Closing it now would lose the code, so the browser asks.
  const asked = page.waitForEvent('dialog')
  const reload = page.reload({ timeout: 1_000 }).catch(() => {})
  await (await asked).dismiss()
  await reload
  assert.equal(await codeOf(page), code)
  await page.getByRole('button', { name: 'Já o copiei' }).click()
  await someone.title(TITLE)
  await page.getByText(/^tomas · o código serve até /).waitFor()
  assert.equal(await page.getByText(code).count(), 0)
  await someone.looksRight('83-convite-por-aceitar')

  const accountant = await uses(code)
  await accountant.title(`Convite para ${first.name}`)
  await accountant.page.getByText('Este convite é para Tomás Exemplo.').waitFor()
  await accountant.page.getByLabel('Invente um nome de entrada').fill('tomas')
  await accountant.page.getByLabel('Invente uma palavra-passe').fill(SECRET)
  await accountant.page.getByRole('button', { name: 'Criar o acesso e entrar' }).click()
  await accountant.title('Rascunhos')
  assert.equal(await accountant.page.getByRole('button', { name: 'Nova fatura' }).count(), 0)
  await accountant.leaves()

  await page.reload()
  await someone.title(TITLE)
  assert.equal(await page.getByText('Convites por aceitar').count(), 0)
  await page.getByRole('listitem').filter({ hasText: 'Tomás Exemplo' }).getByText('Só consulta').waitFor()
  assert.deepEqual(heard.filter((it) => it.includes(code) || it.includes(encodeURIComponent(code))), [])
  await someone.leaves()
})

test('whoever invites someone to issue is asked if they also manage, and nothing is chosen for them', async () => {
  const someone = await Someone.signedIn({ size: 'phone', look: 'dark' })
  const { page } = someone
  await invites(someone)
  await page.getByLabel('Não, vai passar faturas').check()
  assert.equal(await page.getByRole('radio', { checked: true }).count(), 1)
  await page.getByLabel('Nome da pessoa').fill('Valentina Exemplo')
  await page.getByRole('button', { name: 'Convidar' }).click()
  await page.getByText('Escolha uma resposta.').waitFor()
  await page.getByLabel('Não', { exact: true }).check()
  await page.getByText('Vê toda a faturação da empresa, e não só a sua.').waitFor()
  await page.getByLabel('Sim', { exact: true }).check()
  await page.getByText('Também pode tirar qualquer pessoa da empresa, incluindo quem lhe deu este acesso.').waitFor()
  await someone.looksRight('84-convidar-quem-administra')
  await page.getByRole('button', { name: 'Convidar' }).click()
  await someone.title('Convite para Valentina Exemplo')
  await someone.looksRight('85-o-codigo')
  // Only whoever reads has to be careful with the original.
  assert.equal(await page.getByText('o primeiro PDF que alguém descarrega').count(), 0)
  const code = await codeOf(page)
  await page.getByRole('button', { name: 'Já o copiei' }).click()
  await page.getByRole('heading', { name: 'Mais ninguém administra esta empresa' }).waitFor()
  const joined = await someone.ask('POST', `/app/companies/${first.id}/codes/redeem`, { action: 'join', code, login: 'valentina', password: SECRET })
  assert.equal(joined.status, 200)
  // Now that she can sign in, there are two.
  const again = await (await Someone.arrives()).signIn()
  await again.title('Rascunhos')
  await opens(again)
  await again.page.getByText('Valentina Exemplo').waitFor()
  assert.equal(await again.page.getByRole('heading', { name: 'Mais ninguém administra esta empresa' }).count(), 0)
  await again.leaves()
  await someone.context.close()
})

test('a user code is never of two people, and whoever wrote one keeps it', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  await another(someone, 'ondina')
  await invites(someone)
  await page.getByLabel(/^Sim, ou alguém/).check()
  const code = page.getByLabel('Código de utilizador')
  await page.getByLabel('Nome da pessoa').fill('Ondina Modelo')
  await page.waitForFunction(() => [...document.querySelectorAll('input')].some((it) => it.value === 'ondina.modelo'))
  await code.fill('ondina')
  await page.getByRole('button', { name: 'Convidar' }).click()
  await page.getByText('Esse código de utilizador já foi usado nesta empresa.').waitFor()
  await page.waitForFunction(() => document.activeElement?.getAttribute('aria-invalid') === 'true')
  assert.equal(await code.evaluate((it) => it === document.activeElement), true)
  await code.fill('ondina nova')
  await page.getByRole('button', { name: 'Convidar' }).click()
  await page.getByText('Use entre 1 e 30 caracteres: letras sem acentos').waitFor()
  await code.fill('ondina-m')
  await page.getByLabel('Nome da pessoa').fill('Ondina Exemplo Modelo')
  assert.equal(await code.inputValue(), 'ondina-m')
  await page.getByRole('button', { name: 'Convidar' }).click()
  await someone.title('Convite para Ondina Exemplo Modelo')
  await page.getByRole('button', { name: 'Já o copiei' }).click()
  assert.ok((await people(someone)).invitations.some((it) => it.user_code === 'ondina-m'))
  await someone.leaves()
})

test('with an answer that got lost, asking again gives a code that works, and the first no longer does', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const heard = listens(someone)
  await invites(someone)
  await page.getByLabel(/^Sim, ou alguém/).check()
  await page.getByLabel('Nome da pessoa').fill('Ivone Exemplo')
  let lost = ''
  await page.route('**/invitations', async (route: Route) => {
    lost = ((await (await route.fetch()).json()) as { code: string }).code
    await route.abort()
  }, { times: 1 })
  await page.getByRole('button', { name: 'Convidar' }).click()
  await page.getByText('O servidor não respondeu, e o convite pode já existir.').waitFor()
  await someone.looksRight('86-sem-resposta')
  assert.equal((await page.locator('body').innerText()).includes(lost), false)
  await page.getByRole('button', { name: 'Convidar' }).click()
  await someone.title('Convite para Ivone Exemplo')
  const code = await codeOf(page)
  assert.notEqual(code, lost)
  assert.equal((await people(someone)).invitations.filter((it) => it.name === 'Ivone Exemplo').length, 1)
  const old = await uses(lost)
  await old.page.getByText(REFUSED).waitFor()
  assert.equal((await old.page.getByRole('alert').innerText()).includes(lost), false)
  await old.leaves()
  const now = await uses(code)
  await now.title(`Convite para ${first.name}`)
  await now.leaves()
  assert.deepEqual(heard.filter((it) => it.includes(lost) || it.includes(code)), [])
  await page.getByRole('button', { name: 'Já o copiei' }).click()
  await someone.leaves()
})

test('a code that went to the wrong person stops working', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const invite = async (user_code: string, name: string) =>
    (await someone.ask<{ code: string }>('POST', `/app/companies/${first.id}/invitations`, { user_code, name, role: 'member' })).body.code
  const lost = await invite('caio', 'Caio Exemplo')
  await opens(someone)
  const row = page.getByRole('listitem').filter({ hasText: 'Caio Exemplo' })
  // It says what happens before doing it.
  await row.getByRole('button', { name: 'Dar outro código Caio Exemplo' }).click()
  await row.getByText('O código anterior deixa logo de servir.').waitFor()
  await someone.looksRight('87-outro-codigo')
  await row.getByRole('button', { name: 'Dar outro código' }).click()
  await someone.title('Convite para Caio Exemplo')
  const code = await codeOf(page)
  const old = await uses(lost)
  await old.page.getByText(REFUSED).waitFor()
  await old.leaves()
  await page.getByRole('button', { name: 'Já o copiei' }).click()
  await row.getByRole('button', { name: 'Retirar o convite Caio Exemplo' }).click()
  await row.getByText('Faça isto se ele foi parar à pessoa errada').waitFor()
  await row.getByRole('button', { name: 'Cancelar' }).click()
  await row.getByRole('button', { name: 'Retirar o convite Caio Exemplo' }).click()
  await someone.looksRight('88-retirar')
  await row.getByRole('button', { name: 'Retirar o convite' }).click()
  await page.getByText('Retirou o convite de Caio Exemplo. O código já não serve.').waitFor()
  assert.equal(await row.count(), 0)
  const late = await uses(code)
  await late.page.getByText(REFUSED).waitFor()
  await late.leaves()
  await someone.leaves()
})

test('withdrawing says when the person is already in, and when there is another invitation', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const invite = (user_code: string, name: string) =>
    someone.ask<{ code: string }>('POST', `/app/companies/${first.id}/invitations`, { user_code, name, role: 'member' })
  const { code } = (await invite('duarte', 'Duarte Exemplo')).body
  await invite('elsa', 'Elsa Exemplo')
  await opens(someone)
  const row = (name: string) => page.getByRole('listitem').filter({ hasText: name })
  await row('Duarte Exemplo').getByRole('button', { name: /^Retirar o convite/ }).click()
  // He used it while she was reading.
  const joined = await (await Someone.arrives()).ask('POST', `/app/companies/${first.id}/codes/redeem`, { action: 'join', code, login: 'duarte', password: SECRET })
  assert.equal(joined.status, 200)
  await row('Duarte Exemplo').getByRole('button', { name: 'Retirar o convite' }).click()
  await page.getByText('Duarte Exemplo já entrou com este convite, e está na lista de cima.').waitFor()
  await row('Duarte Exemplo').getByText('Passa faturas').waitFor()
  assert.equal(await row('Duarte Exemplo').count(), 1)
  // It's the person, and not the invitation that was there before.
  assert.equal(await page.getByText(/^duarte · o código serve até/).count(), 0)
  assert.equal(await page.getByText('O código já não serve.').count(), 0)
  // Another administrator invited her again in the same moment.
  await page.route('**/invitations/*', async (route) => {
    const response = await route.fetch()
    await invite('elsa', 'Elsa Exemplo')
    await route.fulfill({ response })
  }, { times: 1 })
  await row('Elsa Exemplo').getByRole('button', { name: /^Retirar o convite/ }).click()
  await row('Elsa Exemplo').getByRole('button', { name: 'Retirar o convite' }).click()
  await page.getByText('Mas esta pessoa tem outro convite, feito entretanto.').waitFor()
  await someone.leaves()
})

test('an invitation that nobody used in time says so, and can be given again', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  await someone.ask('POST', `/app/companies/${first.id}/invitations`, { user_code: 'leonor', name: 'Leonor Exemplo', role: 'reader' })
  await page.route('**/people', async (route) => {
    const response = await route.fetch()
    const body = (await response.json()) as People
    await route.fulfill({ response, json: { ...body, invitations: body.invitations.map((it) => (it.user_code === 'leonor' ? { ...it, ends_at: it.ends_at - 80 * 3600 } : it)) } })
  })
  await opens(someone)
  await page.getByText(/^leonor · o código deixou de servir a .*, e ninguém o usou$/).waitFor()
  const row = page.getByRole('listitem').filter({ hasText: 'Leonor Exemplo' })
  await row.getByRole('button', { name: /^Dar outro código/ }).click()
  await row.getByRole('button', { name: 'Dar outro código' }).click()
  await someone.title('Convite para Leonor Exemplo')
  await page.getByText('o primeiro PDF que alguém descarrega').waitFor()
  await page.getByRole('button', { name: 'Já o copiei' }).click()
  await someone.leaves()
})

test('whoever left is apart, and keeps the user code', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  await another(someone, 'gilda')
  const gilda = (await people(someone)).items.find((it) => it.user_code === 'gilda') ?? assert.fail('nobody')
  const removed = await someone.ask('DELETE', `/app/companies/${first.id}/people/${gilda.id}`, undefined, { 'If-Match': `"${gilda.revision}"` })
  assert.equal(removed.status, 204)
  await opens(someone)
  await page.getByRole('heading', { name: 'Já saíram' }).waitFor()
  await someone.looksRight('89-ja-sairam')
  await page.getByRole('button', { name: 'Convidar' }).click()
  await page.getByLabel('Nome da pessoa').fill('Gilda')
  await page.waitForFunction(() => [...document.querySelectorAll('input')].some((it) => it.value === 'gilda2'))
  await someone.leaves()
})

test('only administrators have a way there', async () => {
  const admin = await Someone.signedIn()
  await another(admin, 'nadia')
  await another(admin, 'ambrosio', 'reader')
  for (const name of ['nadia', 'ambrosio']) {
    const someone = await (await Someone.arrives()).signIn(name, SECRET)
    await someone.title('Rascunhos')
    await someone.page.getByRole('button', { name: /^A sua conta/ }).click()
    await someone.page.getByRole('menuitem', { name: 'Escolher outra empresa' }).waitFor()
    assert.equal(await someone.page.getByRole('menuitem', { name: TITLE }).count(), 0)
    let asked = 0
    someone.page.on('request', (it) => (asked += Number(it.url().endsWith('/people'))))
    for (const path of [list, `${list}/convidar`]) {
      await someone.goes(path)
      await someone.page.getByText('Peça-o a um administrador.').waitFor()
      assert.equal(await someone.page.getByRole('button', { name: 'Convidar' }).count(), 0)
    }
    assert.equal(asked, 0)
    await someone.leaves()
  }
  await admin.leaves()
})

test('a refusal never takes what was written, and says what failed', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  await invites(someone)
  await page.getByLabel(/^Sim, ou alguém/).check()
  await page.getByLabel('Nome da pessoa').fill('Horacio Exemplo')
  await page.route('**/invitations', (route) => route.fulfill(refusal('try_again')))
  await page.getByRole('button', { name: 'Convidar' }).click()
  await page.getByRole('alert').getByText('e este pedido não foi feito').waitFor()
  assert.equal(await page.getByLabel('Nome da pessoa').inputValue(), 'Horacio Exemplo')
  await page.unroute('**/invitations')
  await page.getByLabel('Nome da pessoa').press('Enter')
  await someone.title('Convite para Horacio Exemplo')
  await page.getByRole('button', { name: 'Já o copiei' }).click()
  await someone.leaves()
})

test('with the keyboard alone', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  await invites(someone)
  await page.keyboard.press(TAB)
  await page.keyboard.press('Space')
  await page.keyboard.press(TAB)
  await page.keyboard.type('Zita Exemplo')
  await page.keyboard.press('Enter')
  await someone.title('Convite para Zita Exemplo')
  await page.getByRole('button', { name: 'Já o copiei' }).focus()
  await page.keyboard.press('Enter')
  await someone.title(TITLE)
  await someone.leaves()
})

/** Someone else has the browser now, and this page finds out as it always does: when they come back to it. */
const leavesTo = async (someone: Someone, name: string) => {
  await signsInElsewhere(someone, name)
  await someone.page.evaluate(() => dispatchEvent(new Event('focus')))
  await someone.title('Entrou outra pessoa neste browser')
}
const comesBack = async ({ page }: Someone) => {
  await page.getByRole('button', { name: 'Entrar como rita' }).click()
  await page.getByLabel('Palavra-passe', { exact: true }).fill(password)
  await page.keyboard.press('Enter')
}
/** Rita again, in this browser: accepting an invitation signs in. */
const admin = async () => {
  const someone = await Someone.signedIn()
  return { someone, page: someone.page }
}
const invited = async (someone: Someone, user_code: string, name: string) =>
  (await someone.ask<{ code: string }>('POST', `/app/companies/${first.id}/invitations`, { user_code, name, role: 'member' })).body.code

test('the code goes away with the session of whoever asked for it', async () => {
  const maker = await admin()
  await another(maker.someone, 'marta')
  await maker.someone.context.close()
  const { someone, page } = await admin()
  await invites(someone)
  await page.getByLabel(/^Sim, ou alguém/).check()
  await page.getByLabel('Nome da pessoa').fill('Nicolau Exemplo')
  await page.getByRole('button', { name: 'Convidar' }).click()
  await someone.title('Convite para Nicolau Exemplo')
  const code = await codeOf(page)
  await leavesTo(someone, 'marta')
  assert.equal((await page.content()).includes(code), false)
  await comesBack(someone)
  // What was written is still there, and it says why there is no code.
  await page.getByText('O código já não está nesta página.').waitFor()
  assert.equal(await page.getByLabel('Nome da pessoa').inputValue(), 'Nicolau Exemplo')
  await someone.looksRight('87-o-codigo-ja-nao-esta')
  await page.getByRole('button', { name: 'Convidar' }).click()
  await someone.title('Convite para Nicolau Exemplo')
  const second = await codeOf(page)
  // A browser can bring a page back as it was when they left it.
  await page.evaluate(() => dispatchEvent(new Event('pagehide')))
  await page.getByText('O código já não está nesta página.').waitFor()
  assert.equal((await page.content()).includes(second), false)
  assert.equal((await people(someone)).invitations.filter((it) => it.name === 'Nicolau Exemplo').length, 1)
  await someone.leaves()
})

test('and one that arrives after they left is never shown', async () => {
  const { someone, page } = await admin()
  await invited(someone, 'oscar', 'Oscar Exemplo')
  for (const where of ['invite', 'list'] as const) {
    if (where === 'invite') {
      await invites(someone)
      await page.getByLabel(/^Sim, ou alguém/).check()
      await page.getByLabel('Nome da pessoa').fill('Paula Exemplo')
    } else {
      await opens(someone)
      await page.getByRole('button', { name: 'Dar outro código Oscar Exemplo' }).click()
    }
    let code = ''
    let arrives = () => {}
    const isMade = new Promise<void>((made) => {
      void page.route('**/invitations', async (route) => {
        const response = await route.fetch()
        code = ((await response.json()) as { code: string }).code
        const arrived = new Promise<void>((resolve) => (arrives = resolve))
        made()
        await arrived
        await route.fulfill({ response }).catch(() => {})
      }, { times: 1 })
    })
    if (where === 'invite') await page.getByRole('button', { name: 'Convidar' }).click()
    else await page.getByRole('listitem').filter({ hasText: 'Oscar Exemplo' }).getByRole('button', { name: 'Dar outro código' }).click()
    await isMade
    await signsInElsewhere(someone, 'marta')
    arrives()
    await someone.title('Entrou outra pessoa neste browser')
    await page.waitForTimeout(500)
    assert.equal((await page.content()).includes(code), false, where)
    await comesBack(someone)
    await page.getByText(/O servidor não respondeu/).waitFor()
    assert.equal((await page.content()).includes(code), false, where)
  }
  await someone.leaves()
})

test('what failed is said of the invitation that it is about', async () => {
  const { someone, page } = await admin()
  await invited(someone, 'quim', 'Quim Exemplo')
  await invited(someone, 'rosalina', 'Rosalina Exemplo')
  await opens(someone)
  const row = (name: string) => page.getByRole('listitem').filter({ hasText: name })
  let fails = () => {}
  await page.route('**/invitations/*', async (route) => {
    await new Promise<void>((resolve) => (fails = resolve))
    await route.abort()
  })
  await row('Quim Exemplo').getByRole('button', { name: /^Retirar o convite/ }).click()
  await row('Quim Exemplo').getByRole('button', { name: 'Retirar o convite' }).click()
  await page.waitForTimeout(200)
  await row('Rosalina Exemplo').getByRole('button', { name: /^Dar outro código/ }).click()
  fails()
  await row('Quim Exemplo').getByText('O servidor não respondeu, e o código ainda pode servir.').waitFor()
  assert.equal(await row('Rosalina Exemplo').getByText('O servidor não respondeu').count(), 0)
  await someone.leaves()
})

test('whoever no longer administers finds it out with the first refusal', async () => {
  const maker = await admin()
  const code = (await maker.someone.ask<{ code: string }>('POST', `/app/companies/${first.id}/invitations`, { user_code: 'tania', name: 'Tania Exemplo', role: 'admin' })).body.code
  await maker.someone.ask('POST', `/app/companies/${first.id}/codes/redeem`, { action: 'join', code, login: 'tania', password: SECRET })
  await maker.someone.context.close()
  const boss = await admin()
  await invited(boss.someone, 'urbano', 'Urbano Exemplo')
  const tania = await (await Someone.arrives()).signIn('tania', SECRET)
  await tania.title('Rascunhos')
  await opens(tania)
  const now = (await people(boss.someone)).items.find((it) => it.user_code === 'tania') ?? assert.fail('nobody')
  const changed = await boss.someone.ask('PUT', `/app/companies/${first.id}/people/${now.id}`, { name: now.name, role: 'member' }, { 'If-Match': `"${now.revision}"` })
  assert.equal(changed.status, 200)
  const row = tania.page.getByRole('listitem').filter({ hasText: 'Urbano Exemplo' })
  await row.getByRole('button', { name: /^Retirar o convite/ }).click()
  await row.getByRole('button', { name: 'Retirar o convite' }).click()
  await tania.page.getByText('Só quem administra a empresa vê e convida pessoas.').waitFor()
  assert.equal(await tania.page.getByText('Urbano Exemplo').count(), 0)
  await tania.leaves()
  await boss.someone.leaves()
})

test('another code is only for an invitation that is still there', async () => {
  const maker = await admin()
  const [one] = [await invited(maker.someone, 'vasco', 'Vasco Exemplo'), await invited(maker.someone, 'xavier', 'Xavier Exemplo')]
  const { someone, page } = maker
  await opens(someone)
  const row = (name: string) => page.getByRole('listitem').filter({ hasText: name })
  await row('Vasco Exemplo').getByRole('button', { name: /^Dar outro código/ }).click()
  const joined = await (await Someone.arrives()).ask('POST', `/app/companies/${first.id}/codes/redeem`, { action: 'join', code: one, login: 'vasco', password: SECRET })
  assert.equal(joined.status, 200)
  await row('Vasco Exemplo').getByRole('button', { name: 'Dar outro código' }).click()
  await page.getByText('Vasco Exemplo já entrou com este convite, e está na lista de cima.').waitFor()
  assert.equal(await page.getByText('Escolha outro').count(), 0)
  // Another administrator withdrew this one, and nobody makes it again without knowing.
  await row('Xavier Exemplo').getByRole('button', { name: /^Dar outro código/ }).click()
  const { id } = (await people(someone)).invitations.find((it) => it.user_code === 'xavier') ?? assert.fail('nobody')
  assert.equal((await someone.ask('DELETE', `/app/companies/${first.id}/invitations/${id}`)).status, 204)
  await row('Xavier Exemplo').getByRole('button', { name: 'Dar outro código' }).click()
  await page.getByText('O convite de Xavier Exemplo já não existe: alguém o retirou.').waitFor()
  assert.equal((await people(someone)).invitations.some((it) => it.user_code === 'xavier'), false)
  await someone.leaves()
})

test('asking again after a lost answer is always the same invitation, also if the list came late', async () => {
  const { someone, page } = await admin()
  let comes = () => {}
  await page.route('**/people', async (route) => {
    await new Promise<void>((resolve) => (comes = resolve))
    await route.continue()
  }, { times: 1 })
  await someone.goes(`${list}/convidar`)
  await someone.title('Convidar uma pessoa')
  await page.getByLabel(/^Sim, ou alguém/).check()
  await page.getByLabel('Nome da pessoa').fill('Zulmira Modelo')
  await someone.loses('**/invitations')
  await page.getByRole('button', { name: 'Convidar' }).click()
  await page.getByText('O servidor não respondeu, e o convite pode já existir.').waitFor()
  // Now it has the invitation that got lost.
  const read = page.waitForResponse('**/people')
  comes()
  await read
  await page.waitForTimeout(200)
  await page.getByRole('button', { name: 'Convidar' }).click()
  await someone.title('Convite para Zulmira Modelo')
  assert.equal((await people(someone)).invitations.filter((it) => it.name === 'Zulmira Modelo').length, 1)
  await page.getByRole('button', { name: 'Já o copiei' }).click()
  await someone.leaves()
})

test('two people can have the same name, and it asks if they are the same one', async () => {
  const { someone, page } = await admin()
  await invited(someone, 'yara', 'Yara Exemplo')
  await invites(someone)
  await page.getByLabel(/^Sim, ou alguém/).check()
  await page.getByLabel('Nome da pessoa').fill('rita  exemplo')
  await page.getByText('Já há alguém com este nome na empresa, com o código rita.').waitFor()
  await someone.looksRight('88-o-mesmo-nome')
  await page.getByLabel('Nome da pessoa').fill('Yara Exemplo')
  await page.getByText('Já há um convite por aceitar com este nome, com o código yara.').waitFor()
  // It only asks.
  await page.getByRole('button', { name: 'Convidar' }).click()
  await someone.title('Convite para Yara Exemplo')
  await page.getByRole('button', { name: 'Já o copiei' }).click()
  await someone.leaves()
})

test('a name with a hundred letters fits in a phone', async () => {
  const someone = await Someone.signedIn({ size: 'phone' })
  const { page } = someone
  const name = 'W'.repeat(100)
  await invites(someone)
  await page.getByLabel(/^Sim, ou alguém/).check()
  await page.getByLabel('Nome da pessoa').fill(name)
  await page.getByRole('button', { name: 'Convidar' }).click()
  await someone.title(`Convite para ${name}`)
  await someone.looksRight('89-nome-comprido')
  await page.getByRole('button', { name: 'Já o copiei' }).click()
  await page.getByRole('listitem').filter({ hasText: name }).waitFor()
  await someone.looksRight('89-nome-comprido-na-lista')
  await page.getByRole('button', { name: `Retirar o convite ${name}` }).click()
  await page.getByRole('listitem').filter({ hasText: name }).getByRole('button', { name: 'Retirar o convite' }).click()
  await page.getByText(`Retirou o convite de ${name}.`).waitFor()
  // From the top, or a link can be half under the header.
  await page.evaluate(() => scrollTo(0, 0))
  await someone.looksRight('89-nome-comprido-retirado')
  await someone.leaves()
})

test('the user code follows the name after a refusal, and it is only kept for the same person', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  await invites(someone)
  await page.getByLabel(/^Sim, ou alguém/).check()
  const [name, code] = [page.getByLabel('Nome da pessoa'), page.getByLabel('Código de utilizador')]
  await name.fill('Baltasar Exemplo')
  await page.route('**/invitations', (route) => route.fulfill(refusal('company_stopped')))
  await page.getByRole('button', { name: 'Convidar' }).click()
  await page.getByRole('alert').waitFor()
  await name.fill('Rosália Exemplo')
  assert.equal(await code.inputValue(), 'rosalia')
  await page.unroute('**/invitations')
  // After an answer that got lost it's still the same one, until they write another name.
  await someone.loses('**/invitations')
  await page.getByRole('button', { name: 'Convidar' }).click()
  await page.getByText('O servidor não respondeu, e o convite pode já existir.').waitFor()
  assert.equal(await code.inputValue(), 'rosalia')
  await name.fill('Benedita Exemplo')
  assert.equal(await code.inputValue(), 'benedita')
  await name.fill('Rosália Exemplo')
  assert.equal(await code.inputValue(), 'rosalia')
  await page.getByRole('button', { name: 'Convidar' }).click()
  await someone.title('Convite para Rosália Exemplo')
  assert.deepEqual((await people(someone)).invitations.filter((it) => /^(Rosá|Bene|Balt)/.test(it.name)).map((it) => it.user_code), ['rosalia'])
  await page.getByRole('button', { name: 'Já o copiei' }).click()
  await someone.leaves()
})

test('what became of an invitation is in view, on a phone with many of them', async () => {
  const someone = await Someone.signedIn({ size: 'phone' })
  const { page } = someone
  for (const name of ['a', 'b', 'c', 'd', 'e', 'f']) await invited(someone, `zz-${name}`, `Zz ${name} Exemplo`)
  await opens(someone)
  const row = page.getByRole('listitem').filter({ hasText: 'Zz f Exemplo' })
  await row.getByRole('button', { name: /^Retirar o convite/ }).click()
  await row.getByRole('button', { name: 'Retirar o convite' }).click()
  const said = page.getByText('Retirou o convite de Zz f Exemplo.')
  await said.waitFor()
  const [box, header] = [await said.boundingBox(), await page.locator('header.top').boundingBox()]
  assert.ok(box && header && box.y >= header.y + header.height && box.y + box.height <= 667, JSON.stringify([box, header]))
  await someone.leaves()
})
