// SPDX-License-Identifier: AGPL-3.0-or-later
// Two people in the same browser, or the same one twice: every tab shares the session, and only the server knows for
// sure whose it is. Run it with: scripts/try-screens.py -- pnpm --dir web journey
import assert from 'node:assert/strict'
import { after, before, test } from 'node:test'
import type { Document, Draft } from '../src/contract/types.ts'
import { another, close, lineOf, losesASale, password, SECRET, signsInElsewhere, Someone } from './place.ts'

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

const TRIED = (name: string) => `Alguém já tentou emitir este documento, e ele ainda não saiu. Se for emitido agora, sai em nome de ${name}.`

/** The normal review: a question, and nobody is told to press anything again. */
async function isJustAQuestion(someone: Someone, name: string): Promise<void> {
  const { page } = someone
  await someone.title(REVIEW)
  await page.getByText(TRIED(name)).waitFor()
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
