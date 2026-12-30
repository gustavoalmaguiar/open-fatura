// SPDX-License-Identifier: AGPL-3.0-or-later
// Two people in the same browser, or the same one twice: every tab shares the session, and only the server knows for
// sure whose it is. Run it with: scripts/try-screens.py -- pnpm --dir web journey
import assert from 'node:assert/strict'
import { after, before, test } from 'node:test'
import type { Document, Draft } from '../src/contract/types.ts'
import { another, close, lineOf, losesASale, password, SECRET, signsInElsewhere, signsOutElsewhere, Someone } from './place.ts'

after(close)

const REVIEW = 'Emitir este documento de teste?'
const ISSUE = 'Emitir documento de teste'
const ISSUED = /^Documento de teste FT FORM2026\/\d+ emitido$/

before(async () => {
  const someone = await Someone.signedIn()
  await another(someone, 'lia')
  await someone.leaves()
})

const signsInAs = async ({ page }: Someone, name: string, secret: string) => {
  await page.getByRole('button', { name: `Entrar como ${name}` }).click()
  await page.getByLabel('Palavra-passe', { exact: true }).fill(secret)
  await page.keyboard.press('Enter')
}

test('what is written after someone else signs in waits for the one who wrote it', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const id = await someone.makes(await lineOf(someone, '10.00'))
  const { company } = someone
  await someone.goes(`${new URL(page.url()).pathname}/rascunhos/${id}`)
  await someone.total('12,30 €')
  const saved = async () => {
    const { body } = await someone.ask<Draft>('GET', `${company}/drafts/${id}`)
    return [Number(body.lines[0]?.unit_price), body.changed_by?.name]
  }
  await signsInElsewhere(someone, 'lia')
  // This page still thinks that it's Rita's.
  await page.getByRole('textbox', { name: 'Preço sem IVA' }).fill('12')
  await someone.title('Entrou outra pessoa neste browser')
  await page.getByText('Esta página estava com rita, e o browser está agora com lia.').waitFor()
  assert.equal(await page.getByRole('textbox', { name: 'Preço sem IVA' }).isVisible(), false)
  assert.deepEqual(await saved(), [10, 'rita'])
  await someone.looksRight('23-outra-pessoa')

  // The names are a choice that can be taken back.
  await page.getByRole('button', { name: 'Entrar como rita' }).click()
  await page.getByRole('button', { name: 'Voltar' }).click()
  await signsInAs(someone, 'rita', password)
  await someone.title('Fatura por emitir')
  assert.match(await page.getByRole('textbox', { name: 'Preço sem IVA' }).inputValue(), /^12(,00)?$/)
  await someone.saved()
  await page.waitForTimeout(500)
  assert.deepEqual(await saved(), [12, 'rita'])
  await someone.leaves()
})

test('whoever goes on as the other person begins again, and takes nothing with them', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const id = await someone.makes(await lineOf(someone, '10.00'))
  const { company } = someone
  await someone.goes(`${new URL(page.url()).pathname}/rascunhos/${id}`)
  await someone.total('12,30 €')
  await signsInElsewhere(someone, 'lia')
  await page.getByRole('textbox', { name: 'Preço sem IVA' }).fill('12')
  await page.getByText('Há alterações de rita por gravar. Perdem-se, com o que tiver a meio, se continuar como lia.').waitFor()
  await page.getByRole('button', { name: 'Continuar como lia' }).click()
  // From the start, and never where Rita was.
  await someone.title('Rascunhos')
  assert.equal(new URL(page.url()).pathname.split('/').length, 3)
  await page.locator(`a[href$="${id}"]`).first().click()
  await someone.title('Fatura por emitir')
  assert.equal(await page.getByRole('textbox', { name: 'Preço sem IVA' }).inputValue(), '10,00')
  await page.getByRole('button', { name: 'A sua conta: lia' }).waitFor()
  await page.waitForTimeout(1_500)
  const { body } = await someone.ask<Draft>('GET', `${company}/drafts/${id}`)
  assert.deepEqual([Number(body.lines[0]?.unit_price), body.changed_by?.name], [10, 'rita'])
  await someone.leaves()
})

test('an invoice never goes out in the name of someone that the page does not know about', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const id = await someone.makes(await lineOf(someone, '616.16'))
  const { company } = someone
  await someone.goes(`${new URL(page.url()).pathname}/rascunhos/${id}/rever`)
  await someone.title(REVIEW)
  const document = () => someone.ask<Document>('GET', `${company}/documents/${id}`)
  // Right between the last look of the page and the request that issues. Only the server can see this one.
  let asked = 0
  await page.route('**/issue', async (route) => {
    asked += 1
    if (asked === 1) await signsInElsewhere(someone, 'lia')
    await route.continue()
  })
  await page.getByRole('button', { name: ISSUE }).click()
  await page.locator('h1:visible', { hasText: /emitido$|Entrou outra pessoa/ }).waitFor()
  await page.waitForTimeout(1_500)
  assert.equal((await document()).status, 404)
  assert.equal(asked, 1)

  await signsInAs(someone, 'rita', password)
  await someone.title(REVIEW)
  await page.getByText('Entretanto, alguém entrou outra vez neste browser, e nada foi emitido.').waitFor()
  await page.waitForTimeout(1_600)
  // It isn't asked again until she says so.
  assert.equal(asked, 1)
  await page.getByRole('button', { name: ISSUE }).click()
  await someone.title(ISSUED)
  assert.equal((await document()).body.user_code, 'rita')
  await someone.leaves()
})

test('the same person who signed in again sees the name, and goes on where they were', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const id = await someone.makes(await lineOf(someone, '10.00'))
  await someone.goes(`${new URL(page.url()).pathname}/rascunhos/${id}`)
  await someone.total('12,30 €')
  await signsInElsewhere(someone, 'rita', password)
  const sent: (string | undefined)[] = []
  page.on('request', (it) => {
    if (it.method() === 'PUT') sent.push(it.headers()['open-fatura-entry'])
  })
  await page.getByRole('textbox', { name: 'Preço sem IVA' }).fill('12')
  await someone.title('Entrou outra vez neste browser')
  await page.waitForTimeout(3_000)
  // The refused one is the only one, until the person sees the name.
  assert.equal(sent.length, 1)
  await someone.looksRight('24-entrou-outra-vez')
  await page.getByRole('button', { name: 'Continuar como rita' }).click()
  await someone.title('Fatura por emitir')
  await someone.saved()
  assert.match(await page.getByRole('textbox', { name: 'Preço sem IVA' }).inputValue(), /^12(,00)?$/)
  await page.waitForTimeout(500)
  assert.equal(new Set(sent).size, 2)
  await someone.leaves()
})

for (const way of ['goes on', 'signs in after the session ended'] as const) {
  test(`a sale with a lost answer is never of whoever ${way} next`, async () => {
    const someone = await Someone.signedIn()
    const { page, context } = someone
    const { id, status } = await losesASale(someone, way === 'goes on' ? '81.81' : '82.82')
    const { company } = someone
    if (way === 'goes on') {
      await signsInElsewhere(someone, 'lia')
      await page.getByRole('button', { name: 'Emitir', exact: true }).click()
      await page.getByRole('button', { name: 'Continuar como lia' }).click()
    } else {
      await context.clearCookies()
      await page.getByRole('button', { name: 'Emitir', exact: true }).click()
      await someone.title('A sua sessão acabou')
      await page.getByRole('button', { name: 'Entrar com outro nome' }).click()
      await someone.signIn('lia', SECRET)
    }
    await someone.title('Rascunhos')
    await page.getByRole('button', { name: 'A sua conta: lia' }).waitFor()
    assert.doesNotMatch(page.url(), /rascunhos|sem-resposta/)
    await page.waitForTimeout(1_500)
    assert.equal(await status(), 404)

    // It's still there for Rita, and goes out with her name.
    await signsInElsewhere(someone, 'rita', password)
    await someone.goes(`/empresas/${company.split('/').at(-1)}/rascunhos/${id}/rever`)
    await someone.title(REVIEW)
    await page.getByRole('button', { name: ISSUE }).click()
    await someone.title(ISSUED)
    assert.equal((await someone.ask<Document>('GET', `${company}/documents/${id}`)).body.user_code, 'rita')
    await someone.leaves()
  })
}

const TRIED = 'Alguém já carregou em «Emitir» neste documento. Pode estar a sair agora.'

/** The normal review: a question, and nobody is told to press anything again. */
async function isJustAQuestion(someone: Someone, name: string): Promise<void> {
  const { page } = someone
  await someone.title(REVIEW)
  await page.getByText(TRIED).waitFor()
  await page.getByRole('button', { name: `A sua conta: ${name}` }).waitFor()
  assert.equal(await page.getByText('Carregue outra vez').count(), 0)
  assert.equal(await page.getByRole('button', { name: 'Emitir', exact: true }).count(), 0)
  await page.getByRole('button', { name: ISSUE }).waitFor()
}

for (const [how, price] of [['loads the page again', '83.83'], ['writes the address', '84.84'], ['signs in after loading it without a session', '85.85']] as const) {
  test(`nobody tells someone else who ${how} to issue the sale again`, async () => {
    const someone = await Someone.signedIn()
    const { page, context } = someone
    const { status } = await losesASale(someone, price)
    const path = new URL(page.url()).pathname + new URL(page.url()).search
    assert.match(path, /sem-resposta/)
    if (how === 'signs in after loading it without a session') {
      await context.clearCookies()
      await page.reload()
      await someone.title('Entrar')
      await someone.signIn('lia', SECRET)
    } else {
      await signsInElsewhere(someone, 'lia')
      if (how === 'loads the page again') await page.reload()
      else {
        await someone.goes('/')
        await someone.goes(path)
      }
    }
    await isJustAQuestion(someone, 'lia')
    if (how === 'loads the page again') await someone.looksRight('30-alguem-tentou')
    await page.waitForTimeout(1_000)
    assert.equal(await status(), 404)
    await someone.leaves()
  })
}

test('whoever loads the page again hears that someone else issued it', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const { id } = await losesASale(someone, '93.93')
  const lia = await (await Someone.arrives()).signIn('lia', SECRET)
  await lia.title('Rascunhos')
  await lia.goes(new URL(page.url()).pathname)
  await lia.title(REVIEW)
  await lia.page.getByRole('button', { name: ISSUE }).click()
  await lia.title(ISSUED)
  await page.reload()
  await page.getByText('Este rascunho já tinha sido emitido por lia. Este é o documento.').waitFor()
  assert.equal(new URL(page.url()).pathname.split('/').at(-1), id)
  await lia.leaves()
  await someone.leaves()
})

test('whoever tried can load the page again and still finish', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const { id } = await losesASale(someone, '86.86')
  const { company } = someone
  await page.reload()
  await isJustAQuestion(someone, 'rita')
  // This time it goes out, and all the answers get lost.
  await someone.loses('**/issue', 9)
  await page.route(`**/documents/${id}`, (route) => route.abort())
  await page.getByRole('button', { name: ISSUE }).click()
  await page.getByRole('heading', { level: 1, name: 'Não sabemos se o documento foi emitido' }).waitFor({ timeout: 30_000 })
  await page.unroute(`**/documents/${id}`)
  // What the server knows comes first.
  await page.reload()
  await page.getByText('Este rascunho já tinha sido emitido. Este é o documento.').waitFor()
  const { body } = await someone.ask<Document>('GET', `${company}/documents/${id}`)
  assert.equal(body.user_code, 'rita')
  await someone.leaves()
})

test('whoever presses second reads in whose name the document went out', async () => {
  const rita = await Someone.signedIn()
  const id = await rita.makes(await lineOf(rita, '87.87'))
  const { company } = rita
  const path = `${new URL(rita.page.url()).pathname}/rascunhos/${id}/rever`
  await rita.goes(path)
  await rita.title(REVIEW)
  const lia = await (await Someone.arrives({ path })).signIn('lia', SECRET)
  await lia.title(REVIEW)
  // Both press, and Rita's gets there first.
  await lia.page.route('**/issue', async (route) => {
    await rita.page.getByRole('button', { name: ISSUE }).click()
    await rita.title(ISSUED)
    await route.continue()
  })
  await lia.page.getByRole('button', { name: ISSUE }).click()
  await lia.title(ISSUED)
  await lia.page.getByRole('heading', { name: 'Quem emitiu foi rita' }).waitFor()
  assert.equal(await rita.page.getByText('Quem emitiu foi').count(), 0)
  assert.equal((await lia.ask<Document>('GET', `${company}/documents/${id}`)).body.user_code, 'rita')
  await lia.looksRight('32-quem-emitiu')
  await lia.leaves()
  await rita.leaves()
})

test('if she comes back in the other tab, this page says so before anyone chooses', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  const id = await someone.makes(await lineOf(someone, '10.00'))
  const { company } = someone
  await someone.goes(`${new URL(page.url()).pathname}/rascunhos/${id}`)
  await someone.total('12,30 €')
  await signsInElsewhere(someone, 'lia')
  await page.getByRole('textbox', { name: 'Preço sem IVA' }).fill('12')
  await someone.title('Entrou outra pessoa neste browser')
  await signsInElsewhere(someone, 'rita', password)
  // The page still says that it's Lia. Choosing her now would lose what Rita wrote, and she is the one who is there.
  await page.getByRole('button', { name: 'Continuar como lia' }).click()
  await someone.title('Entrou outra vez neste browser')
  // And it also sees it by itself, when someone comes back to this window.
  await signsInElsewhere(someone, 'lia')
  await page.evaluate(() => dispatchEvent(new Event('focus')))
  await someone.title('Entrou outra pessoa neste browser')
  await signsInElsewhere(someone, 'rita', password)
  // Nobody asks for the password of someone who already came back.
  await page.getByRole('button', { name: 'Entrar como rita' }).click()
  await page.getByRole('button', { name: 'Continuar como rita' }).click()
  await someone.title('Fatura por emitir')
  await someone.saved()
  await page.waitForTimeout(500)
  const { body } = await someone.ask<Draft>('GET', `${company}/drafts/${id}`)
  assert.deepEqual([Number(body.lines[0]?.unit_price), body.changed_by?.name], [12, 'rita'])
  await someone.leaves()
})

test('with two windows side by side, what is of one person goes away when the other comes', async () => {
  const someone = await Someone.signedIn()
  const { page, context } = someone
  const id = await someone.makes(await lineOf(someone, '10.00'))
  await someone.goes(`${new URL(page.url()).pathname}/rascunhos/${id}`)
  await someone.total('12,30 €')
  const price = page.getByRole('textbox', { name: 'Preço sem IVA' })
  const beside = await context.newPage()
  await beside.goto(page.url())
  await beside.getByRole('button', { name: /A sua conta/ }).click()
  await beside.getByRole('menuitem', { name: 'Sair' }).click()
  // Nobody touched this window.
  await someone.title('A sua sessão acabou')
  assert.equal(await price.isVisible(), false)
  await beside.getByLabel('Nome de entrada').fill('lia')
  await beside.getByLabel('Palavra-passe', { exact: true }).fill(SECRET)
  await beside.keyboard.press('Enter')
  await beside.getByRole('heading', { level: 1, name: 'Rascunhos' }).waitFor()
  await someone.title('Entrou outra pessoa neste browser')
  await page.getByText('O que rita tiver a meio, como uma ficha de cliente, perde-se se continuar como lia.').waitFor()
  assert.equal(await price.isVisible(), false)
  await beside.close()
  await someone.leaves()
})

const issues = async (someone: Someone, price: string): Promise<Document> => {
  const id = await someone.makes(await lineOf(someone, price))
  const { body } = await someone.ask<{ fingerprint: string; to_confirm: string[] }>('POST', `${someone.company}/drafts/${id}/check`)
  const issued = await someone.ask<Document>('POST', `${someone.company}/drafts/${id}/issue`, { fingerprint: body.fingerprint, confirmed: body.to_confirm })
  assert.equal(issued.status, 200, JSON.stringify(issued.body))
  return issued.body
}

for (const [what, price] of [['an invoice', '518.10'], ['a receipt', '519.10']] as const) {
  for (const who of ['someone else came', 'nobody is here', 'someone else came, and the page still does not know'] as const) {
    test(`a file is only given to whoever asked for it: ${what}, and ${who}`, async () => {
      const someone = await Someone.signedIn()
      const { page } = someone
      const home = new URL(page.url()).pathname
      const document = await issues(someone, price)
      const at = what === 'an invoice' ? `documentos/${document.id}` : `recibos/${(await someone.pays([document])).id}`
      await someone.goes(`${home}/${at}`)
      const download = page.getByRole('button', { name: 'Descarregar PDF' })
      await download.waitFor()
      let files = 0
      page.on('download', () => (files += 1))
      let arrived: (() => void) | undefined
      const isMade = new Promise<void>((resolve) => {
        void page.route(/\/pdf$/, async (route) => {
          const response = await route.fetch()
          resolve()
          await new Promise<void>((go) => (arrived = go))
          await route.fulfill({ response }).catch(() => {})
        }, { times: 1 })
      })
      await download.click()
      await isMade
      if (who === 'nobody is here') await signsOutElsewhere(someone)
      else await signsInElsewhere(someone, 'lia')
      if (who !== 'someone else came, and the page still does not know') {
        // As when they come back to this tab.
        await page.evaluate(() => dispatchEvent(new Event('focus')))
        await someone.title(who === 'nobody is here' ? 'A sua sessão acabou' : 'Entrou outra pessoa neste browser')
      }
      arrived?.()
      await page.locator('h1:visible', { hasText: /A sua sessão acabou|Entrou outra pessoa/ }).waitFor()
      await page.waitForTimeout(700)
      assert.equal(files, 0)
      // Whoever asked for it finds out that it may have been made, and the next one isn't the original.
      if (who === 'nobody is here') {
        await page.getByLabel('Palavra-passe', { exact: true }).fill(password)
        await page.keyboard.press('Enter')
      } else await signsInAs(someone, 'rita', password)
      await page.getByText('O PDF não chegou, mas pode ter sido feito.').waitFor()
      assert.equal(files, 0)
      await Promise.all([page.waitForEvent('download'), download.click()])
      await page.getByText('Descarregou uma 2.ª via').waitFor()
      await someone.leaves()
    })
  }
}

/** An invoice whose PDF is made, and only gets to the page when the journey says so. */
async function asksForThePdf(price: string) {
  const someone = await Someone.signedIn()
  const { page } = someone
  const home = new URL(page.url()).pathname
  const document = await issues(someone, price)
  await someone.goes(`${home}/documentos/${document.id}`)
  const files: string[] = []
  page.on('download', (it) => files.push(it.suggestedFilename()))
  let arrives = () => {}
  const isMade = new Promise<void>((made) => {
    void page.route(/\/pdf$/, async (route) => {
      const response = await route.fetch()
      const arrived = new Promise<void>((resolve) => (arrives = resolve))
      made()
      await arrived
      await route.fulfill({ response }).catch(() => {})
    }, { times: 1 })
  })
  await page.getByRole('button', { name: 'Descarregar PDF' }).click()
  await isMade
  return { someone, page, home, document, files, arrives: () => arrives() }
}

test('an original waits for the network, and is only thrown away when it is no longer theirs', async () => {
  const { someone, page, files, arrives } = await asksForThePdf('520.10')
  await page.route(/\/session$/, (route) => route.abort())
  arrives()
  await page.getByText('O PDF está pronto, mas falhou a ligação.').waitFor()
  assert.deepEqual(files, [])
  await someone.looksRight('26-pdf-a-espera')
  await page.unroute(/\/session$/)
  await page.getByText('Descarregou o original').waitFor()
  await page.waitForTimeout(300)
  assert.equal(files.length, 1)
  assert.equal(await page.getByText('O PDF está pronto, mas falhou a ligação.').count(), 0)
  await someone.leaves()
})

test('and if they left while it waited, nobody gets it', async () => {
  const { someone, page, files, arrives } = await asksForThePdf('521.10')
  await page.route(/\/session$/, (route) => route.abort())
  arrives()
  await page.getByText('O PDF está pronto, mas falhou a ligação.').waitFor()
  await signsInElsewhere(someone, 'lia')
  await page.unroute(/\/session$/)
  await someone.title('Entrou outra pessoa neste browser')
  await page.waitForTimeout(700)
  assert.deepEqual(files, [])
  await signsInAs(someone, 'rita', password)
  await page.getByText('O PDF não chegou, mas pode ter sido feito.').waitFor()
  assert.equal(await page.getByText('O PDF está pronto, mas falhou a ligação.').count(), 0)
  await someone.leaves()
})

test('another company is another session, and another screen of the same one is not', async () => {
  const other = await asksForThePdf('522.10')
  // Without loading the page again, as with the menu.
  await other.page.getByRole('button', { name: /^A sua conta/ }).click()
  await other.page.getByRole('menuitem', { name: 'Escolher outra empresa' }).click()
  await other.page.getByRole('listitem').first().waitFor()
  other.arrives()
  await other.page.waitForTimeout(1_000)
  assert.deepEqual(other.files, [])
  await other.someone.leaves()

  const same = await asksForThePdf('523.10')
  await same.page.getByRole('button', { name: 'Rascunhos e documentos' }).click()
  await same.someone.title('Rascunhos')
  const file = same.page.waitForEvent('download')
  same.arrives()
  await file
  await same.someone.leaves()
})

test('what was given to someone is no longer there for whoever comes next', async () => {
  const { someone, page, arrives } = await asksForThePdf('524.10')
  const again = page.getByRole('link', { name: 'Guardar outra vez este mesmo ficheiro', includeHidden: true })
  arrives()
  await again.waitFor()
  await signsInElsewhere(someone, 'lia')
  await page.evaluate(() => dispatchEvent(new Event('focus')))
  await someone.title('Entrou outra pessoa neste browser')
  assert.equal(await again.count(), 0)
  await signsInAs(someone, 'rita', password)
  await page.getByRole('button', { name: 'Descarregar PDF' }).waitFor()
  assert.equal(await again.count(), 0)
  // A browser can bring a page back as it was.
  await page.getByRole('button', { name: 'Descarregar PDF' }).click()
  await again.waitFor()
  await page.evaluate(() => dispatchEvent(new Event('pagehide')))
  await page.waitForTimeout(100)
  assert.equal(await again.count(), 0)
  await someone.leaves()
})

test('a connection that hangs is said soon, and it goes on trying', async () => {
  const { someone, page, files, arrives } = await asksForThePdf('525.10')
  const hung: (() => void)[] = []
  await page.route(/\/session$/, (route) => new Promise<void>((resolve) => hung.push(() => (void route.abort().catch(() => {}), resolve()))))
  arrives()
  await page.getByText('O PDF está pronto, mas falhou a ligação.').waitFor({ timeout: 13_000 })
  assert.deepEqual(files, [])
  await page.unroute(/\/session$/, undefined)
  await page.getByText('Descarregou o original').waitFor({ timeout: 20_000 })
  assert.equal(files.length, 1)
  for (const end of hung) end()
  await someone.leaves()
})

test('someone whose role changes still has the file that they already got', async () => {
  const admin = await Someone.signedIn()
  await another(admin, 'noa')
  const it = await issues(await Someone.signedIn(), '526.10')
  const noa = await (await Someone.arrives()).signIn('noa', SECRET)
  await noa.title('Rascunhos')
  const { page } = noa
  await page.clock.install()
  await noa.goes(`${new URL(page.url()).pathname}/documentos/${it.id}`)
  await page.getByRole('button', { name: 'Descarregar PDF' }).click()
  const again = page.getByRole('link', { name: 'Guardar outra vez este mesmo ficheiro' })
  await again.waitFor()
  const boss = await Someone.signedIn()
  const { items } = (await boss.ask<{ items: { id: string; user_code: string; name: string; revision: number }[] }>('GET', `${boss.company}/people`)).body
  const person = items.find((one) => one.user_code === 'noa') ?? assert.fail('nobody')
  assert.equal((await boss.ask('PUT', `${boss.company}/people/${person.id}`, { name: person.name, role: 'reader' }, { 'If-Match': `"${person.revision}"` })).status, 200)
  const session = page.waitForResponse(/\/session$/)
  await page.evaluate(() => dispatchEvent(new Event('focus')))
  await session
  await page.clock.runFor(60_000)
  const [file] = await Promise.all([page.waitForEvent('download'), again.click()])
  assert.equal(await file.failure(), null)
  await noa.leaves()
  await boss.leaves()
  await admin.context.close()
})
