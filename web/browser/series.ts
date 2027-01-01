// SPDX-License-Identifier: AGPL-3.0-or-later
// A company without a series of a kind: an administrator creates it where it's missing. Nobody can delete one, so what is created here
// stays, and this file has a server of its own. Run it with: scripts/try-screens.py -- node --test web/browser/series.ts
import assert from 'node:assert/strict'
import { randomUUID } from 'node:crypto'
import { after, afterEach, test } from 'node:test'
import type { DraftCheck, Series, SeriesKind, SeriesList } from '../src/contract/types.ts'
import { another, close, databaseOf, first, home, lineOf, others, psql, SECRET, Someone, type Company } from './place.ts'

after(close)

const [counter = assert.fail('only one company')] = others
const app = (company: Company) => `/app/companies/${company.id}`

/** Nobody closes one from a screen. Whoever puts a copy back does it to all of them. */
const closes = (company: Company, ...kinds: SeriesKind[]) =>
  psql(databaseOf(company), `set session_replication_role = replica; update series set closed_at = now() where closed_at is null and kind in (${kinds.map((it) => `'${it}'`).join()})`)

/** As `use-restored-copy` leaves it. Without `isRight`, the clock was behind, and not even the code that is offered is new for certain. */
function putsBack(isRight: boolean): void {
  psql(databaseOf(first), `set session_replication_role = replica; insert into restorations (company_id, number, done_by, series) values ('${first.id}', 1, 'Quem gere', '[]');
    insert into audit_log (company_id, action, details) values ('${first.id}', 'put back a copy', '{"number": 1, "clock_is_right": ${isRight}}')`)
}
afterEach(() => psql(databaseOf(first), "set session_replication_role = replica; delete from restorations; delete from audit_log where action = 'put back a copy'"))

const listed = async (someone: Someone, company = first): Promise<SeriesList> => (await someone.ask<SeriesList>('GET', `${app(company)}/series`)).body
const open = async (someone: Someone, kind: SeriesKind, company = first) => (await listed(someone, company)).items.filter((it) => it.kind === kind).map((it) => it.code)
const offered = async (someone: Someone, kind: SeriesKind, company = first): Promise<string> =>
  (await listed(someone, company)).to_create?.codes.find((it) => it.kind === kind)?.code ?? assert.fail('nothing is offered')

/** An invoice of today, as another page would issue it. */
async function issued(someone: Someone, price: string): Promise<string> {
  const { items, to_create } = (await someone.ask<SeriesList>('GET', `${someone.company}/series`)).body
  if (!items.some((it) => it.kind === 'FT')) {
    const code = to_create?.codes.find((it) => it.kind === 'FT')?.code
    const series = await someone.ask('PUT', `${someone.company}/series/${randomUUID()}`, { kind: 'FT', code, validation_code: null, confirms_never_used: false })
    assert.equal(series.status, 200, JSON.stringify(series.body))
  }
  const id = await someone.makes(await lineOf(someone, price))
  const { body } = await someone.ask<DraftCheck>('POST', `${someone.company}/drafts/${id}/check`)
  const made = await someone.ask<{ id: string }>('POST', `${someone.company}/drafts/${id}/issue`, { fingerprint: body.fingerprint, confirmed: body.to_confirm })
  assert.equal(made.status, 200, JSON.stringify(made.body))
  return made.body.id
}

const FROM_A_COPY = 'Esta empresa foi reposta de uma cópia. Se ainda não fez o que está na lista que veio com o código, faça-o primeiro.'
const card = ({ page }: Someone, of = 'faturas') => page.getByRole('region', { name: of === 'faturas-recibo' ? 'Faturas-recibo' : `Falta uma série de ${of}` })
const creates = (someone: Someone, of = 'faturas') => card(someone, of).getByRole('button', { name: /^Criar a série / })
const isCreated = async ({ page }: Someone, code: string) => {
  const said = page.getByRole('region', { name: `A série ${code} está criada` })
  await said.waitFor()
  // The button is gone, and whoever uses only the keyboard goes on from here.
  await said.and(page.locator(':focus')).waitFor()
  return said
}

test('an administrator creates it with one press, and begins an invoice', async () => {
  for (const [i, as] of ([{ size: 'phone' }, { size: 'phone', look: 'dark' }, {}] as const).entries()) {
    const someone = await Someone.signedIn(as)
    const { page } = someone
    closes(first, 'FT')
    await someone.goes(home(first))
    const code = await offered(someone, 'FT')
    await card(someone).getByText(`É o princípio do número, como em FT ${code}/1.`).waitFor()
    assert.equal(await page.getByRole('button', { name: 'Nova fatura' }).count(), 0)
    // The company never came from a copy, so nobody is asked anything.
    assert.equal(await page.getByRole('radio').count(), 0)
    assert.equal(await page.getByText(FROM_A_COPY).count(), 0)
    await card(someone).getByText('Se está em IVA de caixa, peça-a antes a quem gere este programa.').waitFor()
    await someone.looksRight('240-falta-uma-serie')
    await creates(someone).focus()
    await page.keyboard.press('Enter')
    const said = await isCreated(someone, code)
    assert.equal(await page.getByRole('button', { name: 'Nova fatura' }).count(), 1)
    await someone.looksRight('241-criada')
    assert.deepEqual(await open(someone, 'FT'), [code])
    await said.getByRole('button', { name: 'Nova fatura' }).click()
    await someone.title('Nova fatura')
    if (i === 0) await page.getByRole('combobox', { name: 'Para quem?' }).waitFor()
    await someone.leaves()
  }
})

test('another code says what is wrong with it, and there is always a way back', async () => {
  const someone = await Someone.signedIn({ size: 'phone' })
  const { page } = someone
  closes(first, 'FT')
  await someone.goes(home(first))
  const mine = await offered(someone, 'FT')
  await card(someone).getByRole('button', { name: 'Mudar o código' }).click()
  const code = page.getByLabel('Código')
  await page.getByText('Uma série não se apaga, e o código não volta a servir.').waitFor()
  await someone.looksRight('242-mudar-o-codigo')
  for (const [written, said] of [
    ['', 'Escreva o código.'],
    ['loja açores', 'Só pode ter letras sem acentos e algarismos, com um ponto, um hífen ou um traço em baixo entre eles.'],
    ['AT2027', 'Não pode começar por AT, que é das Finanças. Escolha outro começo.'],
    ['L'.repeat(36), 'É demasiado longo. Encurte-o.'],
    // It's closed, and it never serves again.
    ['form2026', null],
  ] as const) {
    await code.fill(written)
    // The button never says a code that nobody wrote.
    if (written === '') await page.getByRole('button', { name: 'Criar a série das faturas', exact: true }).waitFor()
    await page.keyboard.press('Enter')
    await code.and(page.locator('[aria-invalid=true]:focus')).waitFor()
    if (said) await page.getByText(said).waitFor()
    // It was about what they had written.
    await code.fill('LOJA')
    assert.equal(await code.getAttribute('aria-invalid'), null)
  }
  await someone.looksRight('243-outro-codigo')
  await card(someone).getByRole('button', { name: `Usar ${mine}` }).click()
  await creates(someone).getByText(`Criar a série das faturas: ${mine}`).waitFor()
  await card(someone).getByRole('button', { name: 'Mudar o código' }).click()
  await code.fill('LOJA.2027')
  await page.keyboard.press('Enter')
  await isCreated(someone, 'LOJA.2027')
  assert.deepEqual(await open(someone, 'FT'), ['LOJA.2027'])
  await someone.leaves()
})

test('after a copy was put back, whoever changes the code says if it was ever used', async () => {
  const someone = await Someone.signedIn({ size: 'phone' })
  const { page } = someone
  closes(first, 'FT')
  putsBack(true)
  await someone.goes(home(first))
  const mine = await offered(someone, 'FT')
  assert.match(mine, /^FORM\d{4}-R\d{10}$/)
  // The database that was lost never had this one.
  await creates(someone).waitFor()
  assert.equal(await page.getByRole('radio').count(), 0)
  await card(someone).getByText(FROM_A_COPY).waitFor()
  await page.setViewportSize({ width: 320, height: 640 })
  await someone.looksRight('244-codigo-comprido')
  await card(someone).getByRole('button', { name: 'Mudar o código' }).click()
  assert.equal(await page.getByRole('radio').count(), 0)
  await page.getByLabel('Código').fill('LOJA')
  const question = page.getByRole('group', { name: 'Já usou este código noutro programa, ou antes de repor uma cópia?' })
  await question.getByText('Se já o usou, dois documentos diferentes ficam com o mesmo número, e isso não se corrige.').waitFor()
  await creates(someone).click()
  await question.getByText('Escolha uma resposta.').waitFor()
  await question.getByLabel('Não', { exact: true }).and(page.locator(':focus')).waitFor()
  await someone.looksRight('245-ja-usou')
  for (const answer of ['Sim', 'Não sei']) {
    await question.getByLabel(answer, { exact: true }).check()
    await question.getByText(`Então escolha outro código, ou use ${mine}.`).waitFor()
    await creates(someone).click()
    await page.waitForTimeout(200)
  }
  assert.deepEqual(await open(someone, 'FT'), [])
  await someone.looksRight('246-ja-o-usou')
  await question.getByLabel('Não', { exact: true }).check()
  // The answer was about another one.
  await page.getByLabel('Código').fill('LOJAS')
  assert.equal(await question.getByRole('radio', { checked: true }).count(), 0)
  await question.getByLabel('Não', { exact: true }).check()
  await creates(someone).click()
  await isCreated(someone, 'LOJAS')
  await someone.leaves()
})

test('when not even the code that is offered is certain, everyone is asked', async () => {
  const someone = await Someone.signedIn({ size: 'phone' })
  const { page } = someone
  closes(first, 'FT')
  putsBack(false)
  await someone.goes(home(first))
  const mine = await offered(someone, 'FT')
  await page.getByText('Não sabemos se este código é novo. Responda «Não» só se tiver a certeza de que nunca o usou. Se não tiver, escolha outro.').waitFor()
  await someone.looksRight('247-nao-sabemos')
  await page.getByLabel('Não sei', { exact: true }).check()
  // It isn't offered again to whoever doesn't know.
  await page.getByText('Então escolha outro código.').waitFor()
  await creates(someone).click()
  await page.getByLabel('Código').and(page.locator(':focus')).waitFor()
  await card(someone).getByRole('button', { name: `Usar ${mine}` }).click()
  await page.getByLabel('Não', { exact: true }).check()
  await creates(someone).click()
  await isCreated(someone, mine)
  await someone.leaves()
})

test('a page from before the copy was put back hears of it, and offers another code', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  closes(first, 'FT')
  await someone.goes(home(first))
  const before = await offered(someone, 'FT')
  await creates(someone).waitFor()
  putsBack(true)
  await creates(someone).click()
  await page.getByText(`O código ${before} já não serve. Agora propomos outro.`).waitFor()
  const now = await offered(someone, 'FT')
  assert.notEqual(now, before)
  await creates(someone).getByText(now).waitFor()
  await creates(someone).click()
  await isCreated(someone, now)
  await someone.leaves()
})

test('a page from before the copy says at once why a code is refused, and takes them to the question that comes', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  closes(first, 'FT')
  await someone.goes(home(first))
  await creates(someone).waitFor()
  const held: (() => void)[] = []
  await page.route(`**${app(first)}/series`, async (route) => {
    await new Promise<void>((resolve) => held.push(resolve))
    await route.continue()
  })
  putsBack(true)
  // With the code that was offered, and the list late.
  await creates(someone).click()
  const why = page.getByRole('alert').getByText('Confirme que este nunca foi usado, ou escolha outro.')
  await why.waitFor()
  assert.equal(await page.getByRole('radio').count(), 0)
  for (const release of held.splice(0)) release()
  await page.getByText(/já não serve\. Agora propomos outro\.$/).waitFor()
  await why.waitFor({ state: 'detached' })
  await page.unroute(`**${app(first)}/series`)

  // And with one of their own, in another page from before.
  psql(databaseOf(first), "set session_replication_role = replica; delete from restorations; delete from audit_log where action = 'put back a copy'")
  await page.reload()
  await card(someone).getByRole('button', { name: 'Mudar o código' }).click()
  await page.getByLabel('Código').fill('FILIAL.1')
  await page.route(`**${app(first)}/series`, async (route) => {
    await new Promise<void>((resolve) => held.push(resolve))
    await route.continue()
  })
  putsBack(true)
  await creates(someone).click()
  await why.waitFor()
  await someone.looksRight('255-recusa-antes-da-lista')
  for (const release of held.splice(0)) release()
  const question = page.getByRole('group', { name: 'Já usou este código noutro programa, ou antes de repor uma cópia?' })
  await question.getByLabel('Não', { exact: true }).and(page.locator(':focus')).waitFor()
  await why.waitFor({ state: 'detached' })
  await card(someone).getByText(FROM_A_COPY).waitFor()
  await page.unroute(`**${app(first)}/series`)
  await question.getByLabel('Não', { exact: true }).check()
  await creates(someone).click()
  await isCreated(someone, 'FILIAL.1')
  await someone.leaves()
})

test('an answer that gets lost never leaves two, also with another code', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  closes(first, 'FT')
  await someone.goes(home(first))
  const mine = await offered(someone, 'FT')
  // It gets there, and nobody hears of it. The list says that it's there.
  const lost = await someone.loses(`**${app(first)}/series/*`)
  await creates(someone).click()
  await isCreated(someone, mine)
  assert.equal(lost.reached, 1)

  closes(first, 'FT')
  await someone.goes(home(first))
  const next = await offered(someone, 'FT')
  // Nor the list, so nobody knows.
  let isDown = false
  await page.route(`**${app(first)}/series`, (route) => (isDown ? route.abort() : route.continue()))
  await someone.loses(`**${app(first)}/series/*`)
  isDown = true
  await creates(someone).click()
  await page.getByRole('alert').getByText('não sabemos se a série ficou criada').waitFor()
  await someone.looksRight('248-sem-resposta')
  isDown = false
  await card(someone).getByRole('button', { name: 'Mudar o código' }).click()
  await page.getByLabel('Código').fill('OUTRA')
  await creates(someone).click()
  // The first one is there, and it's the one.
  await isCreated(someone, next)
  assert.deepEqual(await open(someone, 'FT'), [next])
  await someone.leaves()
})

test('two administrators who create one with different codes end with the same one', async () => {
  const [one, two] = [await Someone.signedIn(), await Someone.signedIn({ size: 'phone' })]
  closes(first, 'FT')
  for (const it of [one, two]) {
    await it.goes(home(first))
    await card(it).getByRole('button', { name: 'Mudar o código' }).click()
  }
  await one.page.getByLabel('Código').fill('BALCAO.1')
  await two.page.getByLabel('Código').fill('BALCAO.2')
  await Promise.all([creates(one).click(), creates(two).click()])
  const codes = await Promise.all([one, two].map(async ({ page }) => {
    const said = page.getByRole('region', { name: /^A série BALCAO\.\d (está|já estava) criada$/ })
    await said.waitFor()
    return /BALCAO\.\d/.exec(await said.innerText())?.[0]
  }))
  assert.deepEqual([codes[0], await open(one, 'FT')], [codes[1], [codes[0]]])
  for (const it of [one, two]) await it.leaves()
})

test('what is wrong is said also while the list has no answer, and the longest code fits', async () => {
  const someone = await Someone.signedIn({ size: 'phone' })
  const { page } = someone
  closes(first, 'FT')
  await page.setViewportSize({ width: 320, height: 640 })
  await someone.goes(home(first))
  await card(someone).getByRole('button', { name: 'Mudar o código' }).click()
  const code = page.getByLabel('Código')
  await page.route(`**${app(first)}/series`, () => {})
  await code.fill('AT2027')
  await creates(someone).click()
  await page.getByText('Não pode começar por AT, que é das Finanças.').waitFor()
  await page.unroute(`**${app(first)}/series`)
  await code.fill('L'.repeat(35))
  await creates(someone).click()
  await isCreated(someone, 'L'.repeat(35))
  await someone.looksRight('253-o-mais-comprido')
  await someone.leaves()
})

test('a list that is late never says again what was already said, nor hides that one is there', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  closes(first, 'FT')
  await someone.goes(home(first))
  await creates(someone).waitFor()
  // Also what this journey asks for itself goes through the page.
  const code = await offered(someone, 'FT')
  const held: (() => void)[] = []
  await page.route(`**${app(first)}/series`, async (route) => {
    await new Promise<void>((resolve) => held.push(resolve))
    await route.continue()
  })
  const refused = async () => {
    await card(someone).getByRole('button', { name: 'Mudar o código' }).click()
    await page.getByLabel('Código').fill('AT2027')
    await creates(someone).click()
    await page.getByText('Não pode começar por AT, que é das Finanças.').waitFor()
  }
  await refused()
  await card(someone).getByRole('button', { name: `Usar ${code}` }).click()
  const answered = page.waitForResponse(`**${app(first)}/series`)
  for (const release of held.splice(0)) release()
  await answered
  await page.waitForTimeout(300)
  // They already gave up on that one.
  assert.equal(await page.getByText('AT2027').count(), 0)
  assert.equal(await page.getByRole('alert').count(), 0)

  await refused()
  const other = { kind: 'FT', code: 'OUTRA.1', validation_code: null, confirms_never_used: false }
  assert.equal((await someone.ask('PUT', `${app(first)}/series/${randomUUID()}`, other)).status, 200)
  await page.getByLabel('Código').fill('MINHA.1')
  await creates(someone).click()
  await page.waitForTimeout(300)
  for (const release of held.splice(0)) release()
  await page.getByRole('region', { name: 'A série OUTRA.1 já estava criada' }).waitFor()
  await page.unroute(`**${app(first)}/series`)
  assert.deepEqual(await open(someone, 'FT'), ['OUTRA.1'])
  await someone.leaves()
})

test('one that another administrator created meanwhile is enough', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  closes(first, 'FT')
  await someone.goes(home(first))
  await creates(someone).waitFor()
  const body = { kind: 'FT', code: await offered(someone, 'FT'), validation_code: null, confirms_never_used: false }
  const theirs = await someone.ask<Series>('PUT', `${app(first)}/series/${randomUUID()}`, body)
  assert.equal(theirs.status, 200, JSON.stringify(theirs.body))
  await creates(someone).click()
  await page.getByRole('region', { name: `A série ${body.code} já estava criada` }).waitFor()
  assert.deepEqual(await open(someone, 'FT'), [body.code])
  await someone.leaves()
})

test('whoever is not an administrator reads whom to ask, and goes on once it is there', async () => {
  const admin = await Someone.signedIn()
  await another(admin, 'member')
  await another(admin, 'reader', 'reader')
  closes(first, 'FT')
  const member = await (await Someone.arrives({ size: 'phone' })).signIn('member', SECRET)
  await member.page.getByText('Sem ela não se pode começar uma fatura. Peça-a a um administrador desta empresa.').waitFor()
  assert.equal(await member.page.getByRole('button', { name: /^Criar a série/ }).count(), 0)
  await member.looksRight('249-quem-nao-e-administrador')
  const again = member.page.getByRole('button', { name: 'Tentar outra vez' })
  // It was read, and there is none yet. They stay where they are, and hear of it.
  await again.focus()
  await member.page.keyboard.press('Enter')
  await member.page.getByRole('status').getByText('Falta uma série de faturas').waitFor()
  await again.and(member.page.locator(':focus')).waitFor()
  await member.page.route(`**${app(first)}/series`, (route) => route.abort())
  await again.click()
  await member.page.getByRole('alert').waitFor()
  await again.and(member.page.locator(':focus')).waitFor()
  await member.page.unroute(`**${app(first)}/series`)
  await admin.goes(home(first))
  await creates(admin).click()
  await admin.page.getByRole('region', { name: /está criada$/ }).waitFor()
  await again.click()
  await member.page.getByRole('button', { name: 'Nova fatura' }).waitFor()
  await member.page.locator('h1:focus').waitFor()
  closes(first, 'FT')
  const reader = await (await Someone.arrives()).signIn('reader', SECRET)
  await reader.title('Rascunhos')
  assert.equal(await reader.page.getByText('Falta uma série').count(), 0)
  await creates(admin).waitFor({ state: 'detached' })
  await admin.goes(home(first))
  await creates(admin).click()
  await admin.page.getByRole('region', { name: /está criada$/ }).waitFor()
  for (const it of [member, reader, admin]) await it.leaves()
})

test('a note creates its own, and keeps what was written in it', async () => {
  const someone = await Someone.signedIn({ size: 'phone' })
  const { page } = someone
  const invoice = await issued(someone, '50.00')
  closes(first, 'NC')
  await someone.goes(`${home(first)}/documentos/${invoice}/corrigir?porque=preco`)
  await page.getByLabel('Sim, saiu errado').check()
  await page.getByRole('textbox', { name: /Preço certo/ }).first().fill('40')
  await page.getByRole('textbox', { name: 'Motivo' }).fill('Preço errado')
  const code = await offered(someone, 'NC')
  await creates(someone, 'notas de crédito').getByText(`Criar a série das notas de crédito: ${code}`).waitFor()
  await someone.looksRight('250-na-nota')
  // Enter in the code creates the series, and doesn't ask for the note.
  await card(someone, 'notas de crédito').getByRole('button', { name: 'Mudar o código' }).click()
  await page.getByLabel('Código').fill('NOTAS')
  await page.keyboard.press('Enter')
  await isCreated(someone, 'NOTAS')
  assert.equal(await page.getByRole('textbox', { name: 'Motivo' }).inputValue(), 'Preço errado')
  await page.getByRole('button', { name: 'Rever a nota' }).click()
  await someone.title('Emitir esta nota de crédito de teste?')
  await someone.leaves()
})

test('the one of cash accounting is asked of whoever runs the program, who is right there', async () => {
  const someone = await Someone.signedIn({ size: 'phone' })
  const { page } = someone
  const invoice = await issued(someone, '30.00')
  // No company here is in cash accounting, so it's only said to be of it.
  await page.route(`**/documents/${invoice}/correctable`, async (route) => {
    const answer = await route.fetch()
    await route.fulfill({ response: answer, json: { ...((await answer.json()) as object), cash_vat: true } })
  })
  await someone.goes(`${home(first)}/documentos/${invoice}/corrigir?porque=preco`)
  await page.getByLabel('Sim, saiu errado').check()
  await page.getByRole('textbox', { name: /Preço certo/ }).first().fill('20')
  await page.getByText('Peça-a a quem gere este programa.').waitFor()
  await page.getByText('Apoio da Empresa de Exemplo').waitFor()
  assert.equal(await page.locator('.contact').count(), 1)
  // An administrator can't create it here either.
  assert.equal(await page.getByRole('button', { name: /^Criar a série/ }).count(), 0)
  await someone.looksRight('254-iva-de-caixa')
  await someone.leaves()
})

test('a receipt goes on to the payment, and an invoice in the place of another one to who the customer is', async () => {
  const someone = await Someone.signedIn({ size: 'phone' })
  const { page } = someone
  const invoice = await issued(someone, '30.00')
  closes(first, 'RG', 'FT')
  await someone.goes(`${home(first)}/documentos/${invoice}`)
  await page.getByRole('button', { name: 'Registar pagamento' }).click()
  const ofReceipts = await offered(someone, 'RG')
  await card(someone, 'recibos').getByText(`É o princípio do número, como em RG ${ofReceipts}/1.`).waitFor()
  await someone.looksRight('251-no-recibo')
  // It's created, and then nobody can read what is owed. Whoever is there can ask again.
  let isDown = false
  await page.route(`**${app(first)}/documents/*`, (route) => (isDown ? route.abort() : route.continue()))
  isDown = true
  await creates(someone, 'recibos').click()
  await page.getByRole('button', { name: 'Tentar outra vez' }).waitFor()
  isDown = false
  await page.getByRole('button', { name: 'Tentar outra vez' }).click()
  await page.getByRole('textbox', { name: 'Quando recebeu?' }).waitFor()
  assert.deepEqual(await open(someone, 'RG'), [ofReceipts])

  await someone.goes(`${home(first)}/documentos/${invoice}/substituir?fatura=${randomUUID()}&nota=${randomUUID()}`)
  await someone.title('A fatura certa, no lugar desta')
  await creates(someone).click()
  // The page was only about it being missing, and now it asks.
  await page.getByRole('group', { name: /cliente/ }).first().waitFor()
  await page.getByRole('heading', { level: 1 }).and(page.locator(':focus')).waitFor()
  await someone.leaves()
})

test('whoever gets paid on the day creates the one of invoice-receipts, and the next invoices ask', async () => {
  // In the company that nothing else here uses, because from now on it's asked in every invoice.
  const someone = await (await Someone.arrives({ path: home(counter) })).signIn(undefined, undefined, counter)
  const { page } = someone
  await someone.title('Rascunhos')
  const start = await someone.ask<{ id: string }>('PUT', `${app(counter)}/products/${randomUUID()}`, { code: null, kind: 'S', description: 'Consultoria', unit: 'h', usual: null }, { 'If-None-Match': '*' })
  assert.ok(start.status < 300, JSON.stringify(start.body))
  const invoice = await issued(someone, '25.00')
  await someone.goes(`${home(counter)}/documentos/${invoice}`)
  await page.getByRole('button', { name: 'Registar pagamento' }).click()
  await page.getByRole('button', { name: 'Criar essa série' }).click()
  // That button is gone, and they go on from what it opened.
  await card(someone, 'faturas-recibo').and(page.locator(':focus')).waitFor()
  const code = await offered(someone, 'FR', counter)
  await card(someone, 'faturas-recibo').getByText('Nas próximas faturas, perguntamos como recebeu. Uma série não se apaga.').waitFor()
  // The receipt is what they came for.
  assert.equal(await page.locator('main .button.main').count(), 1)
  await someone.looksRight('252-faturas-recibo')
  await creates(someone, 'faturas-recibo').click()
  await (await isCreated(someone, code)).getByText('Nas próximas faturas, perguntamos como recebeu.').waitFor()
  await someone.goes(`${home(counter)}/rascunhos/${await someone.makes(await lineOf(someone, '25.00'))}`)
  await page.getByRole('group', { name: 'Como recebeu?' }).waitFor()
  await someone.leaves()
})
