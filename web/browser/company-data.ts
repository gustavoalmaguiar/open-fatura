// SPDX-License-Identifier: AGPL-3.0-or-later
// What the company says of itself, and how it's going to be in its invoices. The server decides what the lines say, so each journey looks
// at what it wrote and not only at what the screen sent.
import assert from 'node:assert/strict'
import { after, test } from 'node:test'
import type { ChangeParticulars, Company, Particulars, Registration } from '../src/contract/types.ts'
import { another, close, first, lineOf, SECRET, Someone } from './place.ts'

after(close)

const TITLE = 'Dados da empresa'
const data = `/empresas/${first.id}/dados`
const app = `/app/companies/${first.id}`
const company = async (someone: Someone) => (await someone.ask<Company>('GET', app)).body

/** As someone else would, from somewhere else. */
async function sets(someone: Someone, change: Partial<Particulars>): Promise<void> {
  const { revision, particulars } = await company(someone)
  const answer = await someone.ask('PUT', `${app}/particulars`, { particulars: { ...particulars, ...change }, confirms_equity: false }, { 'If-Match': `"${revision}"` })
  assert.equal(answer.status, 200, JSON.stringify(answer.body))
}
const BLANK: Particulars = { kind: 'limited_by_quotas', registry: null, capital: null, paid_in: null, equity: null, in_liquidation: false, origin: null, registrations: null }
const opens = async (someone: Someone, path = '') => {
  await someone.goes(`${data}${path}`)
}
const card = ({ page }: Someone, name: string) => page.getByRole('region', { name })
const chooses = async ({ page }: Someone, field: string, option: string | RegExp) => {
  await page.getByRole('combobox', { name: field }).click()
  await page.getByRole('option', { name: option }).click()
}
const saves = async (someone: Someone, button = 'Gravar') => {
  await someone.page.getByRole('button', { name: button, exact: true }).click()
  await someone.title(TITLE)
  await someone.page.getByText('Ficou gravado.').waitFor()
}

test('someone alone has almost nothing to fill in, and says it once', async () => {
  const someone = await Someone.signedIn({ size: 'phone' })
  const { page } = someone
  await sets(someone, { ...BLANK, kind: 'sole_trader' })
  await page.getByRole('button', { name: /^A sua conta/ }).click()
  await page.getByRole('menuitem', { name: TITLE }).click()
  await someone.title(TITLE)
  await page.getByText('Não falta preencher nada.').waitFor()
  assert.equal(await page.getByText('Por preencher').count(), 0)
  assert.equal(await page.getByText('Como vai sair nas faturas').count(), 0)
  await someone.looksRight('160-empresa-individual')
  await page.getByRole('button', { name: 'Não tenho nenhum' }).click()
  await page.getByText('Não tem nenhum.').waitFor()
  assert.deepEqual((await company(someone)).particulars.registrations, [])
  // The button is gone, and the cursor didn't go with it.
  await page.waitForFunction(() => document.activeElement?.id === 'data-registrations')
  await page.reload()
  await page.getByText('Não tem nenhum.').waitFor()
  await someone.leaves()
})

test('a lodging and a producer are written in the invoices as the server says', async () => {
  const someone = await Someone.signedIn({ size: 'phone', look: 'dark' })
  const { page } = someone
  await sets(someone, { ...BLANK, kind: 'sole_trader' })
  await opens(someone)
  await page.getByRole('button', { name: 'Juntar um' }).click()
  await someone.title('Juntar uma licença ou um registo')
  await page.getByRole('button', { name: 'Juntar', exact: true }).click()
  await page.getByText('Escolha a atividade.').waitFor()
  await page.waitForFunction(() => document.activeElement?.id === 'data-trade')
  await chooses(someone, 'Para que atividade?', 'Alojamento local')
  await page.getByLabel('Nome do estabelecimento').fill('Casa do Exemplo')
  await page.getByLabel('Número', { exact: true }).fill('12345/AL')
  await someone.looksRight('161-alojamento')
  await saves(someone, 'Juntar')
  await page.getByRole('button', { name: 'Juntar outro' }).click()
  await chooses(someone, 'Para que atividade?', /^Produtor/)
  await page.getByText('Também o é quem embala o que vende').waitFor()
  await chooses(someone, 'De quê?', 'Embalagens')
  await page.getByLabel('Número de registo de produtor').fill('PT01000000')
  await someone.looksRight('162-produtor')
  await saves(someone, 'Juntar')
  const { lines } = await company(someone)
  assert.equal(lines.registrations.length, 2)
  for (const line of lines.registrations) await card(someone, 'Como vai sair nas faturas').getByText(line, { exact: true }).waitFor()
  await page.getByText('Os documentos de formação não as têm, porque não são faturas.').waitFor()
  await someone.looksRight('163-com-registos')

  // The same one twice is refused next to the number, and nothing that was written is lost.
  await page.getByRole('button', { name: 'Juntar outro' }).click()
  await chooses(someone, 'Para que atividade?', 'Alojamento local')
  await page.getByLabel('Nome do estabelecimento').fill('Casa do Exemplo')
  const number = page.getByLabel('Número', { exact: true })
  await number.fill('12345/AL')
  await page.getByRole('button', { name: 'Juntar', exact: true }).click()
  await page.locator('.field .error').waitFor()
  assert.equal(await number.getAttribute('aria-invalid'), 'true')
  assert.equal(await page.getByLabel('Nome do estabelecimento').inputValue(), 'Casa do Exemplo')
  await someone.leaves()
})

test('nobody takes a number out by missing the button next to it, and it always asks', async () => {
  const someone = await Someone.signedIn({ size: 'phone' })
  const { page } = someone
  await sets(someone, { ...BLANK, kind: 'sole_trader', registrations: [{ activity: 'construction', number: '111' }, { activity: 'travel_agency', number: '222' }] })
  await opens(someone)
  const row = page.getByRole('listitem').filter({ hasText: 'Obras' })
  const [correct, remove] = [row.getByRole('button', { name: 'Corrigir' }), row.getByRole('button', { name: 'Retirar' })]
  for (const width of [320, 375]) {
    await page.setViewportSize({ width, height: 667 })
    const [one, other] = [(await correct.boundingBox())!, (await remove.boundingBox())!]
    assert.ok(other.x - (one.x + one.width) >= 44, `${width}: ${other.x - one.x - one.width}`)
    assert.ok(one.height >= 44 && other.height >= 44, `${width}: ${one.height} ${other.height}`)
  }
  // With the finger, twice in the same place.
  const { x, y, width, height } = (await remove.boundingBox())!
  await page.mouse.dblclick(x + width / 2, y + height / 2)
  await page.getByText('Este número deixa de sair nas faturas novas.').waitFor()
  await page.waitForTimeout(500)
  assert.equal((await company(someone)).particulars.registrations?.length, 2)
  await someone.looksRight('164-retirar')
  await row.getByRole('button', { name: 'Deixar ficar' }).click()
  await correct.waitFor()
  // With the keyboard, Enter once more keeps it, and the cursor comes back to where it was.
  const focused = () => page.evaluate(() => document.activeElement?.id)
  assert.equal(await focused(), 'remove-0')
  await page.keyboard.press('Enter')
  assert.equal(await focused(), 'keep-0')
  await page.keyboard.press('Enter')
  assert.equal(await focused(), 'remove-0')
  await page.keyboard.press('Enter')
  await row.getByRole('button', { name: 'Retirar' }).click()
  await row.waitFor({ state: 'detached' })
  assert.deepEqual((await company(someone)).particulars.registrations, [{ activity: 'travel_agency', number: '222' }])
  await someone.leaves()
})

test('a company fills in what the law wants, and sees the line that comes out', async () => {
  const someone = await Someone.signedIn({ size: 'phone' })
  const { page } = someone
  await sets(someone, BLANK)
  await opens(someone)
  await page.getByText('A lei quer estes dados nas faturas de uma sociedade. Pode emitir na mesma').waitFor()
  await someone.looksRight('165-sociedade-por-preencher')
  await page.getByRole('button', { name: 'Preencher Tipo de empresa' }).click()
  await someone.title('Tipo de empresa')
  await page.getByLabel('Conservatória do registo comercial').fill('Lisboa')
  // What is about the capital only comes with one.
  assert.equal(await page.getByRole('radio').count(), 0)
  await page.getByLabel('Capital social').fill('7.500')
  await page.getByRole('button', { name: 'Gravar' }).click()
  assert.equal(await page.getByText('Escolha uma resposta.').count(), 2)
  await page.getByLabel('Ainda falta uma parte').check()
  await page.getByLabel('Quanto já pagaram?').fill('6000')
  await page.getByLabel('Não, era metade ou menos').check()
  await page.getByLabel('Quanto era o capital próprio?').fill('-1200')
  await someone.looksRight('166-sociedade')
  // Whoever goes back to an amount writes another one.
  await page.getByLabel('Quanto já pagaram?').click()
  await page.getByLabel('Quanto era o capital próprio?').click()
  await page.keyboard.type('-1300')
  assert.equal(await page.getByLabel('Quanto era o capital próprio?').inputValue(), '-1300')
  await saves(someone)
  const { particulars, lines } = await company(someone)
  assert.deepEqual([particulars.capital, particulars.paid_in, particulars.equity], ['7500.00', '6000.00', { half_or_less: '-1300.00' }])
  assert.ok(lines.company)
  await card(someone, 'Como vai sair nas faturas').getByText(lines.company, { exact: true }).waitFor()
  assert.equal(await page.getByText('A lei quer estes dados').count(), 0)
  await someone.looksRight('167-sociedade-completa')

  // Another capital asks again about half of it.
  await page.getByRole('button', { name: 'Corrigir Tipo de empresa' }).click()
  await page.getByLabel('Capital social').fill('50000')
  await page.getByText('Mudou o capital, e a pergunta é sobre metade dele.').waitFor()
  assert.equal(await page.getByRole('group', { name: /capital próprio/ }).getByRole('radio', { checked: true }).count(), 0)
  await page.getByRole('button', { name: 'Gravar' }).click()
  assert.equal(await page.locator('.radios .error').count(), 2)
  await page.getByLabel('Sim', { exact: true }).check()
  await page.getByLabel('Ainda não sei, ou ainda não há balanço').check()
  await saves(someone)
  assert.equal((await company(someone)).particulars.equity, null)
  // A new company has nothing else to answer, so nothing says that something is missing.
  await page.getByText('Ainda sem balanço, ou por saber').waitFor()
  assert.equal(await page.getByText('A lei quer estes dados').count(), 0)
  await page.getByRole('button', { name: 'Corrigir Tipo de empresa' }).waitFor()
  await someone.leaves()
})

const chosen = ({ page }: Someone) => page.getByRole('radio', { checked: true }).evaluateAll((all) => all.map((it) => it.closest('label')?.textContent))

test('another capital clears both answers, and says why, whoever gave them', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  await sets(someone, { ...BLANK, registry: 'Lisboa', capital: '5000.00', equity: 'above_half' })
  await opens(someone, '/tipo')
  await someone.title('Tipo de empresa')
  assert.deepEqual(await chosen(someone), ['Sim', 'Sim, passava de metade'])
  const capital = page.getByLabel('Capital social')
  // The one that was there, written in another way.
  await capital.fill('5000')
  assert.deepEqual(await chosen(someone), ['Sim', 'Sim, passava de metade'])
  const isAsked = async () => {
    assert.deepEqual(await chosen(someone), [])
    await page.getByText('Mudou o capital. Responda outra vez.').waitFor()
    await page.getByText('Mudou o capital, e a pergunta é sobre metade dele. Responda outra vez.').waitFor()
  }
  await capital.fill('50000')
  await isAsked()
  await page.getByRole('button', { name: 'Gravar' }).click()
  await page.waitForTimeout(300)
  assert.equal((await company(someone)).particulars.capital, '5000.00')
  await someone.looksRight('177-outro-capital')
  // What they just answered was about this one too.
  await page.getByLabel('Sim', { exact: true }).check()
  await page.getByLabel('Sim, passava de metade').check()
  await capital.fill('80000')
  await isAsked()
  await page.getByLabel('Ainda falta uma parte').check()
  await page.getByLabel('Quanto já pagaram?').fill('20000')
  await page.getByLabel('Sim, passava de metade').check()
  await saves(someone)
  const { capital: now, paid_in, equity } = (await company(someone)).particulars
  assert.deepEqual([now, paid_in, equity], ['80000.00', '20000.00', 'above_half'])
  await someone.leaves()
})

test('a cooperative that becomes another kind was never asked about its equity', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  await sets(someone, { ...BLANK, kind: 'cooperative', registry: 'Lisboa', capital: '5000.00' })
  await opens(someone, '/tipo')
  await chooses(someone, 'Que tipo de empresa é?', /^Sociedade por quotas/)
  assert.deepEqual(await chosen(someone), ['Sim'])
  await page.getByRole('button', { name: 'Gravar' }).click()
  await page.getByText('Escolha uma resposta.').waitFor()
  await someone.leaves()
})

test('a capital of zero is said in the words of a company', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  await sets(someone, { ...BLANK, registry: 'Lisboa' })
  await opens(someone, '/tipo')
  await page.getByLabel('Capital social').fill('0')
  await page.getByLabel('Sim', { exact: true }).check()
  await page.getByLabel('Sim, passava de metade').check()
  await page.getByRole('button', { name: 'Gravar' }).click()
  await page.getByText('O capital social não pode ser zero. Se não o sabe, deixe-o em branco.').waitFor()
  assert.equal(await page.getByText(/linha/).count(), 0)
  await someone.leaves()
})

test('taking out the only number says nothing for whoever never said that there are none', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  await sets(someone, { ...BLANK, kind: 'sole_trader' })
  await opens(someone)
  await page.getByRole('button', { name: 'Juntar um' }).click()
  await chooses(someone, 'Para que atividade?', 'Obras')
  await page.getByLabel('Número', { exact: true }).fill('555')
  await saves(someone, 'Juntar')
  await page.getByRole('button', { name: 'Retirar Obras' }).click()
  await page.getByRole('button', { name: 'Retirar Obras' }).click()
  await page.getByRole('button', { name: 'Não tenho nenhum' }).waitFor()
  assert.equal((await company(someone)).particulars.registrations, null)
  await someone.leaves()
})

test('whoever does not know how much of the capital is paid leaves it blank, and the rest is saved', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  await sets(someone, BLANK)
  await opens(someone, '/tipo')
  await someone.title('Tipo de empresa')
  await page.getByLabel('Conservatória do registo comercial').fill('Porto')
  await page.getByLabel('Capital social').fill('5000')
  await page.getByText('A resposta sobre o capital próprio também não se grava').waitFor()
  await page.getByLabel('Ainda falta uma parte').check()
  await page.getByLabel('Sim, passava de metade').check()
  await page.getByLabel('Capital social').fill('')
  assert.equal(await page.getByRole('radio').count(), 0)
  await saves(someone)
  const { particulars } = await company(someone)
  assert.deepEqual([particulars.registry, particulars.capital, particulars.paid_in, particulars.equity], ['Porto', null, null, null])
  await card(someone, 'Tipo de empresa').getByText('Por preencher').waitFor()
  await someone.leaves()
})

test('a branch says all of its company or nothing, and the notice counts with it', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  await sets(someone, { ...BLANK, registry: 'Porto', capital: '5000.00', equity: 'above_half' })
  await opens(someone, '/tipo')
  await chooses(someone, 'Que tipo de empresa é?', 'Sucursal de uma sociedade de outro país')
  assert.equal(await page.getByLabel('Capital social').count(), 0)
  await saves(someone)
  // What was of the other kind is gone, or the server would refuse it.
  assert.equal((await company(someone)).particulars.capital, null)
  await page.getByText('A lei quer estes dados').waitFor()
  await page.getByRole('button', { name: 'Preencher Tipo de empresa' }).click()
  await page.getByLabel('Tipo de sociedade').fill('S.L.')
  await page.getByRole('button', { name: 'Gravar' }).click()
  assert.equal(await page.getByText('Falta preencher isto.').count(), 3)
  await page.getByLabel('Sede').fill('Calle Inventada 1, 28001 Madrid, Espanha')
  await page.getByLabel('Onde está registada').fill('Registro Mercantil de Madrid')
  await page.getByLabel('Número do registo').fill('M-000000')
  await someone.looksRight('168-sucursal')
  await saves(someone)
  assert.equal(await page.getByText('A lei quer estes dados').count(), 0)
  await someone.leaves()
})

test('someone alone with the name of a company confirms both', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  await sets(someone, BLANK)
  const { name } = await company(someone)
  assert.match(name, /Lda\.$/)
  await opens(someone, '/tipo')
  await chooses(someone, 'Que tipo de empresa é?', /^Trabalho em nome individual/)
  await page.getByRole('button', { name: 'Gravar' }).click()
  await page.getByText('Confirme aqui, ou corrija o que está em cima.').waitFor()
  assert.equal((await company(someone)).particulars.kind, 'limited_by_quotas')
  await someone.looksRight('169-nome-de-sociedade')
  await page.getByLabel('Vi os dois, e estão certos').check()
  await saves(someone)
  assert.equal((await company(someone)).particulars.kind, 'sole_trader')
  await someone.leaves()
})

test('another address says what does not change, and what to do outside the program', async () => {
  const someone = await Someone.signedIn({ size: 'phone' })
  const { page } = someone
  const before = await company(someone)
  await opens(someone)
  await page.getByRole('button', { name: 'Corrigir Nome e morada' }).click()
  await someone.title('Nome e morada')
  await page.getByLabel('NIF').waitFor()
  assert.equal(await page.getByLabel('NIF').getAttribute('readonly'), '')
  await page.getByLabel('Morada').fill('')
  await page.getByRole('button', { name: 'Gravar' }).click()
  await page.locator('.field .error').waitFor()
  await page.getByLabel('Morada').fill('Rua Nova do Exemplo, 7')
  await page.getByLabel('Código postal').fill('1000002')
  await saves(someone)
  for (const said of ['Os documentos já emitidos não mudam.', 'o cabeçalho deles é de quem faz o programa', 'Pode ter de a comunicar também às Finanças']) await page.getByText(said).waitFor()
  await page.getByText('1000-002').waitFor()
  await someone.looksRight('170-gravou-a-morada')
  const now = await company(someone)
  assert.deepEqual([now.address, now.postal_code, now.nif], ['Rua Nova do Exemplo, 7', '1000-002', before.nif])
  // It's said once.
  await page.reload()
  await someone.title(TITLE)
  assert.equal(await page.getByText('Ficou gravado.').count(), 0)
  await someone.leaves()
})

test('nobody changes the hour of the company without reading what comes of it', async () => {
  const someone = await Someone.signedIn({ size: 'phone' })
  const { page } = someone
  await opens(someone, '/nome-e-morada')
  await chooses(someone, 'Hora', 'Açores')
  await page.getByText('Nos Açores é menos uma hora.').waitFor()
  await page.getByRole('button', { name: 'Gravar' }).click()
  await page.getByText('Confirme aqui').waitFor()
  assert.equal((await company(someone)).time_zone, 'Europe/Lisbon')
  await someone.looksRight('171-mudar-a-hora')
  await page.getByLabel('Percebi, e quero mudar a hora').check()
  // Another one is another thing to read.
  await chooses(someone, 'Hora', 'Madeira')
  assert.equal(await page.getByLabel('Percebi, e quero mudar a hora').isChecked(), false)
  assert.equal(await page.getByText('é menos uma hora').count(), 0)
  await page.getByLabel('Percebi, e quero mudar a hora').check()
  await saves(someone)
  assert.equal(await page.getByText('às Finanças').count(), 0)
  await page.getByText('Hora da Madeira').waitFor()
  await opens(someone, '/nome-e-morada')
  await chooses(someone, 'Hora', 'Continente')
  await page.getByLabel('Percebi, e quero mudar a hora').check()
  await saves(someone)
  await someone.leaves()
})

test('two people who change different things keep both, and the same thing is never erased in silence', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  await sets(someone, { ...BLANK, registry: 'Lisboa', registrations: [] })
  await opens(someone, '/tipo')
  await someone.title('Tipo de empresa')
  // Another part of it.
  await sets(someone, { registrations: [{ activity: 'construction', number: '333' }] })
  await page.getByLabel('Conservatória do registo comercial').fill('Porto')
  await saves(someone)
  const { particulars } = await company(someone)
  assert.deepEqual([particulars.registry, particulars.registrations?.length], ['Porto', 1])
  // The same one.
  await opens(someone, '/tipo')
  await someone.title('Tipo de empresa')
  await sets(someone, { registry: 'Braga' })
  await page.getByLabel('Conservatória do registo comercial').fill('Faro')
  await page.getByRole('button', { name: 'Gravar' }).click()
  await page.getByText('Alguém mudou estes dados entretanto').waitFor()
  await page.getByText('Braga', { exact: true }).waitFor()
  await page.getByText('O que escreveu não se gravou. Se é o que está certo, carregue outra vez em «Gravar».').waitFor()
  assert.equal((await company(someone)).particulars.registry, 'Braga')
  assert.equal(await page.getByLabel('Conservatória do registo comercial').inputValue(), 'Faro')
  await someone.looksRight('172-mudou-entretanto')
  await saves(someone)
  assert.equal((await company(someone)).particulars.registry, 'Faro')
  await someone.leaves()
})

test('what someone else answered meanwhile never takes the place of what the person has on the screen', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  await sets(someone, { ...BLANK, registry: 'Lisboa', capital: '5000.00', equity: 'above_half' })
  await opens(someone, '/tipo')
  await someone.title('Tipo de empresa')
  await sets(someone, { equity: { half_or_less: '1200.00' } })
  await page.getByLabel('Conservatória do registo comercial').fill('Porto')
  await page.getByRole('button', { name: 'Gravar' }).click()
  await page.getByText('Alguém mudou estes dados entretanto').waitFor()
  await page.getByText(/^1\s200,00\s€, metade do capital social ou menos$/).waitFor()
  assert.deepEqual(await chosen(someone), ['Sim', 'Sim, passava de metade'])
  await saves(someone)
  const { registry, equity } = (await company(someone)).particulars
  assert.deepEqual([registry, equity], ['Porto', 'above_half'])
  await someone.leaves()
})

test('whoever wants their capital back after someone else changed it answers again, and it is saved', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  await sets(someone, { ...BLANK, registry: 'Lisboa', capital: '5000.00', equity: 'above_half' })
  await opens(someone, '/tipo')
  await someone.title('Tipo de empresa')
  const { revision, particulars } = await company(someone)
  const theirs = await someone.ask('PUT', `${app}/particulars`, { particulars: { ...particulars, capital: '50000.00' }, confirms_equity: true }, { 'If-Match': `"${revision}"` })
  assert.equal(theirs.status, 200, JSON.stringify(theirs.body))
  const save = page.getByRole('button', { name: 'Gravar' })
  await save.click()
  await page.getByText('Alguém mudou estes dados entretanto').waitFor()
  await save.click()
  await page.getByText('Mudou o capital, e a pergunta é sobre metade dele. Responda outra vez.').waitFor()
  assert.deepEqual(await chosen(someone), ['Sim'])
  await page.getByLabel('Sim, passava de metade').check()
  await saves(someone)
  assert.equal((await company(someone)).particulars.capital, '5000.00')
  await someone.leaves()
})

test('an answer that gets lost is asked for again, and nothing is there twice', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  await sets(someone, { ...BLANK, registrations: [] })
  await opens(someone, '/licenca')
  await chooses(someone, 'Para que atividade?', 'Obras')
  await page.getByLabel('Número', { exact: true }).fill('444')
  await page.route('**/particulars', async (route) => {
    await route.fetch()
    await route.abort()
  }, { times: 1 })
  await page.getByRole('button', { name: 'Juntar', exact: true }).click()
  await page.getByText('não sabemos se ficou gravado').waitFor()
  assert.equal(await page.getByLabel('Número', { exact: true }).inputValue(), '444')
  await saves(someone, 'Juntar')
  assert.equal((await company(someone)).particulars.registrations?.length, 1)
  await someone.leaves()
})

test('what is saved but can not be read is said, and not shown as if it was old', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  await sets(someone, { ...BLANK, registry: 'Lisboa' })
  await opens(someone, '/tipo')
  await page.getByLabel('Conservatória do registo comercial').fill('Setúbal')
  await page.route(new RegExp(`${app}$`), (route) => route.abort())
  await page.getByRole('button', { name: 'Gravar' }).click()
  await someone.title(TITLE)
  await page.getByText('mas não conseguimos ler como ficou').waitFor()
  await page.unroute(new RegExp(`${app}$`))
  await page.getByRole('button', { name: 'Tentar outra vez' }).click()
  await page.getByText('Setúbal', { exact: true }).waitFor()
  assert.equal(await page.getByText('mas não conseguimos ler').count(), 0)
  await someone.leaves()
})

/** The page hears `change` of the company, as if it was another day or another version. What it sends goes on to `sent`, and is only answered here. */
async function hearsThat({ page }: Someone, change: (it: Company) => Company, sent: ChangeParticulars[] = []): Promise<void> {
  await page.route(new RegExp(`${app}$`), async (route) => {
    if (route.request().method() !== 'GET') return route.fallback()
    const response = await route.fetch()
    await route.fulfill({ response, json: change(await response.json()) })
  })
  await page.route('**/particulars', async (route) => {
    sent.push(route.request().postDataJSON())
    await route.fulfill({ status: 200, json: { revision: 1 } })
  })
}

test('the answer about the equity is asked for again each year, and until then it still counts', async () => {
  const someone = await Someone.signedIn({ size: 'phone' })
  const { page } = someone
  await sets(someone, { ...BLANK, registry: 'Lisboa', capital: '5000.00', equity: 'above_half' })
  const sent: ChangeParticulars[] = []
  await hearsThat(someone, (it) => ({ ...it, equity_due: sent.length === 0 }), sent)
  await opens(someone)
  await page.getByText('é de um balanço anterior').waitFor()
  await card(someone, 'Tipo de empresa').getByText('Passa de metade do capital social', { exact: true }).waitFor()
  await someone.looksRight('174-capital-proprio-de-outro-ano')
  await page.getByRole('button', { name: 'Mudou, ou ainda não sei' }).click()
  await someone.title('Tipo de empresa')
  await page.getByLabel('Conservatória do registo comercial').fill('Porto')
  await page.goBack()
  // Only pressing this says that someone was asked.
  await page.getByRole('button', { name: 'Sim, continua' }).click()
  await page.getByText('é de um balanço anterior').waitFor({ state: 'detached' })
  assert.deepEqual(sent.map(({ particulars: { registry, equity }, confirms_equity }) => [registry, equity, confirms_equity]), [['Lisboa', 'above_half', true]])
  await someone.leaves()
})

test('a registration of a newer version is there, nobody touches it here, and it goes back as it came', async () => {
  const someone = await Someone.signedIn({ size: 'phone' })
  const { page } = someone
  await sets(someone, { ...BLANK, kind: 'sole_trader', registrations: [{ activity: 'construction', number: '111' }] })
  const newer: Registration = { activity: { unknown: { name: 'something_new', of: 'x' } }, number: '98765' }
  const sent: ChangeParticulars[] = []
  await hearsThat(someone, (it) => ({ ...it, particulars: { ...it.particulars, registrations: [newer, ...(it.particulars.registrations ?? [])] } }), sent)
  await opens(someone)
  const row = page.getByRole('listitem').filter({ hasText: '98765' })
  await row.getByText('Registo que esta versão não conhece').waitFor()
  assert.equal(await row.getByRole('button').count(), 0)
  await someone.looksRight('175-registo-de-outra-versao')
  // Nor with its address.
  await opens(someone, '/licenca?linha=1')
  await someone.title(TITLE)
  await page.getByRole('button', { name: 'Corrigir Obras' }).click()
  await someone.title('Corrigir uma licença ou um registo')
  assert.equal(await page.getByLabel('Número', { exact: true }).inputValue(), '111')
  await page.getByLabel('Número', { exact: true }).fill('112')
  await page.getByRole('button', { name: 'Gravar' }).click()
  await someone.title(TITLE)
  assert.deepEqual(sent.map((it) => it.particulars.registrations), [[newer, { activity: 'construction', number: '112' }]])
  await someone.leaves()
})

test('with as many as the server takes, nobody is sent to write one more', async () => {
  const someone = await Someone.signedIn({ size: 'phone' })
  const { page } = someone
  const all = Array.from({ length: 50 }, (_, i): Registration => ({ activity: { local_lodging: `Casa do Exemplo ${i + 1}` }, number: `${i + 1}/AL` }))
  await sets(someone, { ...BLANK, kind: 'sole_trader', registrations: all })
  await opens(someone)
  await page.getByText('Tem 50, que é o máximo.').waitFor()
  assert.equal(await page.getByRole('button', { name: /^Juntar/ }).count(), 0)
  await someone.looksRight('176-cinquenta')
  // The last one is the one that is corrected, and not another.
  await page.getByRole('button', { name: 'Corrigir Alojamento local Casa do Exemplo 50' }).click()
  await page.getByLabel('Número', { exact: true }).fill('999/AL')
  await saves(someone)
  const now = (await company(someone)).particulars.registrations ?? []
  assert.deepEqual([now.length, now[49]?.number, now[48]?.number], [50, '999/AL', '49/AL'])
  await sets(someone, { registrations: [] })
  await someone.leaves()
})

test('whoever only reads sees it all and changes nothing, also with the address', async () => {
  const someone = await Someone.signedIn()
  await sets(someone, { ...BLANK, registry: 'Lisboa', capital: '5000.00' })
  await another(someone, 'contas', 'reader')
  const reader = await (await Someone.arrives({ size: 'phone' })).signIn('contas', SECRET)
  await reader.title('Rascunhos')
  const { page } = reader
  for (const path of ['', '/tipo', '/nome-e-morada', '/licenca']) {
    await opens(reader, path)
    await reader.title(TITLE)
    await page.getByText('Só um administrador muda estes dados.').waitFor()
    assert.deepEqual(await page.locator('main').getByRole('button').allTextContents(), ['Rascunhos e documentos'], path)
  }
  await page.getByText('Capital social 5').waitFor()
  await reader.looksRight('173-quem-so-ve')
  await reader.leaves()
  await someone.leaves()
})

test('the page shows what the company has when it opens, and not when they signed in', async () => {
  const someone = await Someone.signedIn()
  const { page } = someone
  await sets(someone, { ...BLANK, registry: 'Guarda' })
  await page.getByRole('button', { name: /^A sua conta/ }).click()
  await page.getByRole('menuitem', { name: TITLE }).click()
  await page.getByText('Guarda', { exact: true }).waitFor()
  await someone.leaves()
})

test('changing the company leaves an open draft as it is', async () => {
  const someone = await Someone.signedIn()
  const id = await someone.makes(await lineOf(someone, '12.34'))
  const draft = async () => (await someone.ask<{ revision: number; fingerprint: string }>('GET', `${app}/drafts/${id}`)).body
  const before = await draft()
  await opens(someone, '/nome-e-morada')
  await someone.page.getByLabel('Localidade').fill('Lisboa Nova')
  await saves(someone)
  assert.deepEqual(await draft(), before)
  await someone.leaves()
})
