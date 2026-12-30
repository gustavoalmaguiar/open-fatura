// SPDX-License-Identifier: AGPL-3.0-or-later
// The SAF-T file of a month or of a year.
import assert from 'node:assert/strict'
import { readFile } from 'node:fs/promises'
import { after, test } from 'node:test'
import type { Download } from 'playwright-core'
import type { Document } from '../src/contract/types.ts'
import { refusal } from './claims.ts'
import { another, close, first, lineOf, password, SECRET, signsInElsewhere, signsOutElsewhere, Someone, stopsOnce, TAB } from './place.ts'

after(close)

const TITLE = 'Ficheiro para a AT (SAF-T)'
const MAKE = 'Fazer o ficheiro'
const page = `/empresas/${first.id}/saft`
/** In Lisbon, as the server counts it. */
const today = new Intl.DateTimeFormat('sv-SE', { timeZone: 'Europe/Lisbon', dateStyle: 'short' }).format()
const [year = '', month = ''] = today.split('-')
const nameOf = (withYear: string, count: number) =>
  new Intl.DateTimeFormat('pt-PT', { month: 'long', year: 'numeric', timeZone: 'UTC' }).format(new Date(Date.UTC(Number(withYear), count - 1, 1)))

/** So that this month has something. */
async function issues(someone: Someone): Promise<Document> {
  const id = await someone.makes(await lineOf(someone, '71.10'))
  const { body } = await someone.ask<{ fingerprint: string; to_confirm: string[] }>('POST', `${someone.company}/drafts/${id}/check`)
  const issued = await someone.ask<Document>('POST', `${someone.company}/drafts/${id}/issue`, { fingerprint: body.fingerprint, confirmed: body.to_confirm })
  assert.equal(issued.status, 200, JSON.stringify(issued.body))
  return issued.body
}
const opens = async (someone: Someone) => {
  await someone.goes(page)
  await someone.title(TITLE)
}
const choosesThisMonth = async (someone: Someone) => {
  await someone.page.getByLabel('Outro mês').check()
  await someone.page.getByRole('combobox', { name: 'Que mês?' }).click()
  await someone.page.getByRole('option', { name: nameOf(year, Number(month)), exact: true }).click()
}
const makes = async (someone: Someone): Promise<Download> => {
  const [file] = await Promise.all([someone.page.waitForEvent('download'), someone.page.getByRole('button', { name: MAKE }).click()])
  return file
}

test('the month that ended comes chosen, and a file of this one is told apart', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const it = await issues(someone)
  await page.reload()
  await page.getByRole('link', { name: TITLE }).click()
  await someone.title(TITLE)
  const last = nameOf(year, Number(month) - 1)
  assert.equal(await page.getByLabel(`O mês passado, ${last}`).isChecked(), true)
  await page.getByText('Este é de teste: não tem de fazer nada com ele.').waitFor()
  await page.getByText('Não o entregue à AT nem ao contabilista.').waitFor()
  await someone.looksRight('70-saft')
  // Which month is only asked if it's another one, and what is still going on is said before the file.
  assert.equal(await page.getByRole('combobox').count(), 0)
  await page.getByLabel('Outro mês').check()
  await page.getByRole('button', { name: MAKE }).click()
  await page.getByText('Escolha o mês.').waitFor()
  await choosesThisMonth(someone)
  await page.getByText('Este mês ainda não acabou. O ficheiro só leva os documentos até hoje.').waitFor()
  await someone.looksRight('71-saft-mes')
  const answer = page.waitForResponse('**/saft')
  const file = await makes(someone)
  assert.equal(file.suggestedFilename(), `TESTE-SAFT-${first.nif}-${year}-${month}.xml`)
  await page.getByText(`Descarregou ${file.suggestedFilename()}.`).waitFor()
  await someone.looksRight('72-saft-descarregado')
  // It's in Windows-1252, and reading it as text would spoil every accent.
  const saved = await readFile(await file.path())
  assert.equal((await answer).headers()['content-type']?.startsWith('application/xml'), true)
  const text = new TextDecoder('windows-1252').decode(saved)
  assert.match(text, /^<\?xml version="1\.0" encoding="Windows-1252"/i)
  assert.ok(text.includes(it.document_number))
  assert.match(text, /[ãçéõ]/)
  // Choosing another one takes away what is said of this file.
  await page.getByLabel(/^Um ano inteiro/).check()
  assert.equal(await page.getByText('Descarregou').count(), 0)
  await page.getByRole('combobox', { name: 'Que ano?' }).click()
  await page.getByRole('option', { name: year, exact: true }).click()
  await page.getByText('Este ano ainda não acabou.').waitFor()
  assert.equal((await makes(someone)).suggestedFilename(), `TESTE-SAFT-${first.nif}-${year}.xml`)
  await someone.leaves()
})

test('a month without documents gives no file, and says what the law asks', async () => {
  const someone = await Someone.signedIn({ size: 'phone', look: 'dark' })
  await opens(someone)
  let files = 0
  someone.page.on('download', () => (files += 1))
  // The oldest one there is.
  await someone.page.getByLabel('Outro mês').check()
  await someone.page.getByRole('combobox', { name: 'Que mês?' }).press('Enter')
  await someone.page.keyboard.press('End')
  await someone.page.keyboard.press('Enter')
  await someone.page.getByRole('button', { name: MAKE }).click()
  await someone.page.getByText('Não há documentos neste período, por isso não há ficheiro.').waitFor()
  await someone.looksRight('73-saft-sem-documentos')
  assert.equal(await someone.page.getByRole('button', { name: MAKE }).count(), 1)
  assert.equal(files, 0)
  await someone.leaves()
})

test('with an answer that got lost, asking again gives the file', async () => {
  const someone = await Someone.signedIn()
  await issues(someone)
  await opens(someone)
  await choosesThisMonth(someone)
  const lost = await someone.loses('**/saft')
  await someone.page.getByRole('button', { name: MAKE }).click()
  await someone.page.getByText('O ficheiro não chegou inteiro. Peça-o outra vez').waitFor()
  assert.equal(lost.reached, 1)
  await makes(someone)
  await someone.page.getByText('Descarregou TESTE-SAFT-').waitFor()
  assert.equal(await someone.page.getByText('O ficheiro não chegou').count(), 0)
  await someone.leaves()
})

test('what someone gave up never comes', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  await issues(someone)
  await opens(someone)
  await choosesThisMonth(someone)
  let files = 0
  page.on('download', () => (files += 1))
  let held: (() => void) | undefined
  const holds = () =>
    page.route('**/saft', async (route) => {
      const response = await route.fetch()
      await new Promise<void>((go) => (held = go))
      await route.fulfill({ response }).catch(() => {})
    }, { times: 1 })
  const waits = async () => {
    while (!held) await page.waitForTimeout(50)
    held()
    held = undefined
    await page.waitForTimeout(400)
  }
  // Another period.
  await holds()
  await page.getByRole('button', { name: MAKE }).click()
  await page.getByText('Um ano com muitos documentos pode demorar quase um minuto.').waitFor()
  await page.getByLabel(/^Um ano inteiro/).check()
  await waits()
  assert.equal(files, 0)
  await page.getByRole('button', { name: MAKE }).waitFor()
  // Another screen.
  await choosesThisMonth(someone)
  await holds()
  await page.getByRole('button', { name: MAKE }).click()
  await page.getByText('Um ano com muitos documentos pode demorar quase um minuto.').waitFor()
  await page.getByRole('button', { name: 'Rascunhos e documentos' }).click()
  await someone.title('Rascunhos')
  await waits()
  assert.equal(files, 0)
  await someone.leaves()
})

test('the file stays nowhere after it was given', async () => {
  const someone = await Someone.arrives()
  const { page } = someone
  await page.addInitScript(() => {
    const kept = new Set<string>()
    const [make, end] = [URL.createObjectURL.bind(URL), URL.revokeObjectURL.bind(URL)]
    URL.createObjectURL = (it) => {
      const address = make(it)
      kept.add(address)
      return address
    }
    URL.revokeObjectURL = (it) => {
      kept.delete(it)
      end(it)
    }
    Object.assign(globalThis, { kept })
  })
  const many = () => page.evaluate(() => (globalThis as unknown as { kept: Set<string> }).kept.size)
  await page.clock.install()
  await page.reload()
  await someone.signIn()
  await someone.title('Rascunhos')
  await issues(someone)
  await page.getByRole('link', { name: TITLE }).click()
  await choosesThisMonth(someone)
  await makes(someone)
  await page.getByText('Este programa não guarda nenhuma cópia.').waitFor()
  assert.equal(await many(), 1)
  // Also if they are already in another screen.
  await page.getByRole('button', { name: 'Rascunhos e documentos' }).click()
  await page.clock.fastForward(60_000)
  assert.equal(await many(), 0)
  await someone.leaves()
})

test('whoever issues invoices has no way there, and whoever only reads has', async () => {
  const admin = await Someone.signedIn()
  await issues(admin)
  await another(admin, 'mateus')
  await another(admin, 'clara', 'reader')
  const member = await (await Someone.arrives()).signIn('mateus', SECRET)
  await member.title('Rascunhos')
  await member.page.getByRole('link', { name: 'Falta recibo' }).waitFor()
  assert.equal(await member.page.getByRole('link', { name: TITLE }).count(), 0)
  await opens(member)
  await member.page.getByText('Peça-o a um administrador da empresa.').waitFor()
  assert.equal(await member.page.getByRole('button', { name: MAKE }).count(), 0)
  await member.looksRight('74-saft-quem-emite')
  await member.leaves()
  const reader = await (await Someone.arrives()).signIn('clara', SECRET)
  await reader.title('Rascunhos')
  await reader.page.getByRole('link', { name: TITLE }).click()
  await reader.title(TITLE)
  await choosesThisMonth(reader)
  await makes(reader)
  await reader.leaves()
  await admin.leaves()
})

test('an invoice that was changed never looks as if the network failed', async () => {
  const someone = await Someone.signedIn({ size: 'phone' })
  const { page } = someone
  await opens(someone)
  const isOpen = await stopsOnce(someone, '**/saft')
  await page.getByRole('button', { name: MAKE }).click()
  await page.getByRole('alert').getByRole('heading', { name: 'Este ficheiro não se pode fazer' }).waitFor()
  await page.getByText('Avise já quem lhe instalou ou aloja este programa, e o contabilista, por causa dos prazos.').waitFor()
  await someone.looksRight('75-saft-parada')
  // Nothing there says to try again, or lets anyone do it.
  assert.equal(await page.getByRole('button', { name: MAKE }).count(), 0)
  assert.equal(await page.getByText(/outra vez/).count(), 0)
  // Once it's open again, nobody has to load the page.
  const button = page.getByRole('button', { name: MAKE })
  // The page may still be reading the company, and whoever comes back to the tab before it knows has to come back once more.
  for (let tries = 0; tries < 30 && (await button.count()) === 0; tries += 1) {
    await isOpen()
    await page.waitForTimeout(200)
  }
  assert.equal(await button.count(), 1)
  await someone.leaves()
})

test('with the keyboard alone', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  await issues(someone)
  await opens(someone)
  await page.getByLabel(/^O mês passado/).focus()
  await page.keyboard.press('ArrowDown')
  await page.keyboard.press(TAB)
  await page.keyboard.press('Enter')
  await page.keyboard.press('Home')
  await page.keyboard.press('Enter')
  await page.getByText('Este mês ainda não acabou.').waitFor()
  await page.keyboard.press(TAB)
  const [file] = await Promise.all([page.waitForEvent('download'), page.keyboard.press('Enter')])
  assert.equal(file.suggestedFilename(), `TESTE-SAFT-${first.nif}-${year}-${month}.xml`)
  await someone.leaves()
})

test('with a certificate it speaks of the customers, and no longer of a test', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  // No company has one yet, so only this answer is changed.
  await page.route(`**/app/companies/${first.id}`, async (route) => {
    const response = await route.fetch()
    await route.fulfill({ response, json: { ...(await response.json()), training: false } })
  })
  await opens(someone)
  await page.getByText('Em vez de o enviar por email, convide o contabilista.').waitFor()
  assert.equal(await page.getByText('Não o entregue à AT').count(), 0)
  assert.equal(await page.getByText('Este é de teste').count(), 0)
  await someone.leaves()
})

for (const who of ['someone else came', 'nobody is here', 'another company'] as const) {
  test(`the file is only given to whoever asked for it: ${who}`, async () => {
    const someone = await Someone.signedIn()
    const { page } = someone
    await issues(someone)
    if (who === 'someone else came') await another(someone, 'marcia')
    // Accepting an invitation signs in, and the page is Rita's.
    await signsInElsewhere(someone, 'rita', password)
    await opens(someone)
    await choosesThisMonth(someone)
    let files = 0
    page.on('download', () => (files += 1))
    let arrives = () => {}
    const isMade = new Promise<void>((made) => {
      void page.route('**/saft', async (route) => {
        const response = await route.fetch()
        const arrived = new Promise<void>((resolve) => (arrives = resolve))
        made()
        await arrived
        await route.fulfill({ response }).catch(() => {})
      }, { times: 1 })
    })
    await page.getByRole('button', { name: MAKE }).click()
    await isMade
    if (who === 'another company') {
      await page.getByRole('button', { name: /^A sua conta/ }).click()
      await page.getByRole('menuitem', { name: 'Escolher outra empresa' }).click()
      await page.getByRole('listitem').first().waitFor()
    } else if (who === 'nobody is here') await signsOutElsewhere(someone)
    else await signsInElsewhere(someone, 'marcia')
    arrives()
    if (who !== 'another company') await page.locator('h1:visible', { hasText: /A sua sessão acabou|Entrou outra pessoa/ }).waitFor()
    await page.waitForTimeout(700)
    assert.equal(files, 0)
    if (who === 'nobody is here') {
      await page.getByLabel('Palavra-passe', { exact: true }).fill(password)
      await page.keyboard.press('Enter')
      await page.getByText('O ficheiro não chegou inteiro. Peça-o outra vez').waitFor()
      await makes(someone)
    }
    await someone.leaves()
  })
}

/** The server says that it's this moment, and this machine something else. In every answer, or one with the real day comes in between. */
async function saysThatItIs(someone: Someone, moment: { now: string }) {
  await someone.page.route('**/app/**', async (route) => {
    const response = await route.fetch()
    await route.fulfill({ response, headers: { ...response.headers(), date: new Date(moment.now).toUTCString() } })
  })
}

test('the month that is proposed is the one before the day of the server', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const moment = { now: '2026-12-31T23:30:00Z' }
  await saysThatItIs(someone, moment)
  // This machine is years behind.
  await page.clock.setFixedTime('2019-05-05T10:00:00Z')
  await opens(someone)
  await page.getByLabel('O mês passado, novembro de 2026').waitFor()
  // They come back to this tab in January.
  moment.now = '2027-01-01T09:00:00Z'
  await page.evaluate(() => dispatchEvent(new Event('focus')))
  await page.getByLabel('O mês passado, dezembro de 2026').waitFor()
  await someone.leaves()
})

for (const how of ['staying', 'coming back'] as const) {
  test(`and if it changed while they looked, nothing is asked for before they see it: ${how}`, async () => {
    const someone = await Someone.signedIn()
    const { page } = someone
    const moment = { now: '2026-12-31T23:59:00Z' }
    await saysThatItIs(someone, moment)
    await page.clock.install({ time: '2026-12-31T23:59:00Z' })
    await opens(someone)
    await page.getByLabel('O mês passado, novembro de 2026').waitFor()
    let asked: unknown[] = []
    page.on('request', (it) => void (it.url().endsWith('/saft') && it.method() === 'POST' && asked.push(it.postDataJSON())))
    moment.now = '2027-01-01T00:09:00Z'
    await page.clock.fastForward(10 * 60_000)
    // Whoever comes back by pressing the button right away finds it out in that same moment.
    if (how === 'coming back') {
      const answer = page.waitForResponse(/\/session$/)
      await page.evaluate(() => dispatchEvent(new Event('focus')))
      await answer
      await page.getByLabel('O mês passado, dezembro de 2026').waitFor()
    }
    await page.getByRole('button', { name: MAKE }).click()
    await page.getByText('Entretanto mudou o mês. Confirme o período antes de pedir o ficheiro.').waitFor()
    await page.getByLabel('O mês passado, dezembro de 2026').waitFor()
    assert.deepEqual(asked, [])
    await page.getByRole('button', { name: MAKE }).click()
    await page.getByText('Entretanto mudou o mês.').waitFor({ state: 'detached' })
    await page.getByText('Descarregou TESTE-SAFT-').waitFor()
    assert.deepEqual(asked, [{ year: 2026, month: 12 }])
    await someone.leaves()
  })
}

test('while the server ends another file, this one waits for its turn by itself, but not forever', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  await issues(someone)
  await page.clock.install()
  await opens(someone)
  await choosesThisMonth(someone)
  let busy = 2
  let asked = 0
  await page.route('**/saft', async (route) => {
    asked += 1
    busy -= 1
    return busy >= 0 ? route.fulfill(refusal('try_again')) : route.continue()
  })
  const file = page.waitForEvent('download')
  await page.getByRole('button', { name: MAKE }).click()
  await page.getByText('Ainda está a acabar outro ficheiro').waitFor()
  await someone.looksRight('76-saft-a-vez')
  await page.clock.runFor(10_000)
  await file
  assert.equal(asked, 3)
  assert.equal(await page.getByText('Ainda está a acabar outro ficheiro').count(), 0)
  // Always busy.
  busy = 1_000
  await page.getByRole('button', { name: MAKE }).click()
  await page.getByText('Ainda está a acabar outro ficheiro').waitFor()
  for (let i = 0; i < 20 && (await page.getByRole('alert').getByText('O servidor está ocupado').count()) === 0; i += 1) await page.clock.runFor(5_000)
  await page.getByRole('alert').getByText('O servidor está ocupado').waitFor()
  const until = asked
  assert.ok(until > 5 && until < 40, String(until))
  await page.clock.runFor(60_000)
  assert.equal(asked, until)
  // Another period gives up the wait too.
  await page.getByRole('button', { name: MAKE }).click()
  await page.getByText('Ainda está a acabar outro ficheiro').waitFor()
  await page.getByLabel(/^Um ano inteiro/).check()
  const then = asked
  await page.clock.runFor(20_000)
  assert.equal(asked, then)
  await someone.leaves()
})

test('the day comes only from an answer of the server itself', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const moment = { now: '2026-12-31T12:00:00Z' }
  await saysThatItIs(someone, moment)
  await opens(someone)
  await page.getByLabel('O mês passado, novembro de 2026').waitFor()
  // Something in between answers for it, years behind. Every answer, or a true one hides what this one did.
  await page.route('**/app/**', (route) => route.fulfill({ status: 502, contentType: 'text/html', headers: { date: 'Mon, 04 Mar 2024 10:00:00 GMT' }, body: '<h1>Bad gateway</h1>' }))
  const answer = page.waitForResponse(/\/session$/)
  await page.evaluate(() => dispatchEvent(new Event('focus')))
  assert.equal((await answer).status(), 502)
  await page.waitForTimeout(300)
  assert.equal(await page.getByLabel('O mês passado, novembro de 2026').isChecked(), true)
  await someone.leaves()
})

test('without a day from the server, no month is chosen for anyone', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  await page.route('**/app/**', async (route) => {
    const response = await route.fetch()
    const { date: _, ...headers } = response.headers()
    await route.fulfill({ response, headers })
  })
  await opens(someone)
  assert.equal(await page.getByRole('radio', { checked: true }).count(), 0)
  await page.getByRole('button', { name: MAKE }).click()
  await page.getByText('Escolha uma resposta.').waitFor()
  await page.getByLabel(/^O mês passado, /).check()
  await makes(someone)
  await someone.leaves()
})
