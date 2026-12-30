// SPDX-License-Identifier: AGPL-3.0-or-later
// Changing what someone may do, giving them access again, and taking them out of the company.
import assert from 'node:assert/strict'
import { after, test } from 'node:test'
import type { People, Person, Role } from '../src/contract/types.ts'
import { address, close, first, NOT_PAID, others, password, SECRET, signsInElsewhere, Someone, type Company } from './place.ts'

after(close)

/** Where nobody else administers, unless a journey says so. */
const [second = assert.fail('no company')] = others
const people = async (someone: Someone, company = first) => (await someone.ask<People>('GET', `/app/companies/${company.id}/people`)).body
const personOf = async (someone: Someone, code: string, company = first): Promise<Person> =>
  (await people(someone, company)).items.find((it) => it.user_code === code) ?? assert.fail(code)

/** Someone who already accepted an invitation. */
async function joins(admin: Someone, code: string, role: Role, company = first): Promise<Person> {
  const at = `/app/companies/${company.id}`
  const { body } = await admin.ask<{ code: string }>('POST', `${at}/invitations`, { user_code: code, name: `${code[0]?.toUpperCase()}${code.slice(1)} Exemplo`, role })
  const joined = await admin.ask('POST', `${at}/codes/redeem`, { action: 'join', code: body.code, login: code, password: SECRET })
  assert.equal(joined.status, 200, JSON.stringify(joined.body))
  return personOf(admin, code, company)
}
/** Accepting an invitation signs in, so whoever invited is no longer here. */
async function admin(who: string, role: Role, as: Parameters<typeof Someone.arrives>[0] = {}, company: Company = first) {
  const maker = await arrives(company)
  const person = await joins(maker, who, role, company)
  await maker.context.close()
  const someone = await (await Someone.arrives({ ...as, path: `/empresas/${company.id}` })).signIn('rita', undefined, company)
  await someone.title('Rascunhos')
  return { someone, page: someone.page, person }
}
const arrives = async (company = first, name = 'rita', secret?: string) => {
  const someone = await (await Someone.arrives({ path: `/empresas/${company.id}` })).signIn(name, secret, company)
  await someone.title('Rascunhos')
  return someone
}
const opens = async (someone: Someone, person: Person, company = first) => {
  await someone.goes(`/empresas/${company.id}/pessoas/${person.id}`)
  await someone.title(person.name)
}

test('what someone may do changes at once, also with a session open', async () => {
  const { someone, page, person } = await admin('adelia', 'member')
  const adelia = await arrives(first, 'adelia', SECRET)
  await someone.goes(`/empresas/${first.id}/pessoas`)
  await page.getByRole('link', { name: /^Adelia Exemplo/ }).click()
  await someone.title('Adelia Exemplo')
  assert.equal(await page.getByLabel('Passa faturas').isChecked(), true)
  await page.getByText(/^Entrou a .*, por convite seu\.$/).waitFor()
  await someone.looksRight('90-pessoa')
  assert.equal(await page.getByRole('button', { name: 'Gravar' }).getAttribute('aria-disabled'), 'true')
  await page.getByLabel('Só consulta').check()
  await page.getByText('Não emite nem muda nada').waitFor()
  await page.getByLabel('Nome da pessoa').fill('Adelia Modelo')
  await page.getByRole('button', { name: 'Gravar' }).click()
  await page.getByText('Ficou gravado, e já vale.').waitFor()
  await someone.title('Adelia Modelo')
  const now = await personOf(someone, 'adelia')
  assert.deepEqual([now.id, now.name, now.role], [person.id, 'Adelia Modelo', 'reader'])
  const refused = await adelia.ask<{ code: string }>('PUT', `/app/companies/${first.id}/drafts/${crypto.randomUUID()}`, { series_id: await adelia.series('FT'), date: null, customer: 'final_consumer', lines: [], ...NOT_PAID }, { 'If-None-Match': '*' })
  assert.equal(refused.body.code, 'not_allowed')
  await adelia.leaves()
  await someone.leaves()
})

test('what someone else changed meanwhile is shown, and nothing is saved over it', async () => {
  const { someone, page, person } = await admin('bento', 'member')
  await opens(someone, person)
  await page.getByLabel('Administrador').check()
  await page.getByText('Também pode tirar qualquer pessoa da empresa').waitFor()
  const other = await someone.ask('PUT', `/app/companies/${first.id}/people/${person.id}`, { name: 'Bento Modelo', role: 'reader' }, { 'If-Match': `"${person.revision}"` })
  assert.equal(other.status, 200)
  await page.getByRole('button', { name: 'Gravar' }).click()
  await page.getByText('Agora está assim: Bento Modelo, só consulta. O que pediu não ficou feito.').waitFor()
  assert.equal((await personOf(someone, 'bento')).role, 'reader')
  await someone.looksRight('91-mudou-entretanto')
  // What they wrote is still there, and the name is the one that it has now.
  assert.equal(await page.getByLabel('Administrador').isChecked(), true)
  assert.equal(await page.getByLabel('Nome da pessoa').inputValue(), 'Bento Modelo')
  await page.getByRole('button', { name: 'Gravar' }).click()
  await page.getByText('Ficou gravado, e já vale.').waitFor()
  const now = await personOf(someone, 'bento')
  assert.deepEqual([now.name, now.role], ['Bento Modelo', 'admin'])
  // Nothing of the one that wasn't done is still said.
  assert.equal(await page.getByText('Agora está assim').count(), 0)
  await page.getByLabel('Passa faturas').check()
  await page.getByText('Os convites que esta pessoa fez e ninguém usou deixam de servir.').waitFor()
  await page.getByRole('button', { name: 'Gravar' }).click()
  await page.getByText('Ficou gravado, e já vale.').waitFor()
  await someone.leaves()
})

test('the only one who administers is told before trying, and stays', async () => {
  const someone = await arrives(second)
  const { page } = someone
  const me = await personOf(someone, 'rita', second)
  await opens(someone, me, second)
  await page.getByRole('heading', { name: 'Mais ninguém administra esta empresa' }).waitFor()
  await page.getByText('A empresa não pode ficar sem ninguém que o tenha.').waitFor()
  await someone.looksRight('92-a-unica-pessoa')
  assert.equal(await page.getByRole('radio').count(), 0)
  assert.equal(await page.getByRole('heading', { name: 'Tirar da empresa' }).count(), 0)
  // Nobody gives themselves a code.
  assert.equal(await page.getByText('O que aconteceu?').count(), 0)
  await page.getByLabel('Nome da pessoa').fill('Rita Modelo')
  await page.getByRole('button', { name: 'Gravar' }).click()
  await page.getByText('Ficou gravado, e já vale.').waitFor()
  assert.equal((await personOf(someone, 'rita', second)).role, 'admin')
  await someone.leaves()
})

test('two who leave at the same time never leave the company with nobody', async () => {
  const { someone, page, person } = await admin('celeste', 'admin', {}, second)
  const me = await personOf(someone, 'rita', second)
  await opens(someone, me, second)
  await page.getByRole('button', { name: 'Sair desta empresa de vez' }).click()
  await page.getByText('Para voltar, precisa de um convite.').waitFor()
  // The other one is no longer an administrator, and this page doesn't know it.
  const other = await someone.ask('PUT', `/app/companies/${second.id}/people/${person.id}`, { name: person.name, role: 'member' }, { 'If-Match': `"${person.revision}"` })
  assert.equal(other.status, 200)
  await page.getByRole('button', { name: 'Sair da empresa', exact: true }).click()
  await page.getByText('A empresa tem de ficar com um administrador que consiga entrar.').waitFor()
  assert.equal((await personOf(someone, 'rita', second)).has_left, false)
  await someone.leaves()
})

test('whoever stops administering finds it out at once', async () => {
  const { someone, page } = await admin('dalila', 'admin', {}, second)
  await someone.context.close()
  const dalila = await arrives(second, 'dalila', SECRET)
  await opens(dalila, await personOf(dalila, 'dalila', second), second)
  await dalila.page.getByLabel('Passa faturas').check()
  await dalila.page.getByText('Deixa também de ver esta página.').waitFor()
  await dalila.page.getByRole('button', { name: 'Gravar' }).click()
  await dalila.page.getByText('Só quem administra a empresa vê e convida pessoas.').waitFor()
  await dalila.page.getByRole('button', { name: /^A sua conta/ }).click()
  await dalila.page.getByRole('menuitem', { name: 'Escolher outra empresa' }).waitFor()
  assert.equal(await dalila.page.getByRole('menuitem', { name: 'Pessoas da empresa' }).count(), 0)
  await dalila.leaves()
  assert.ok(page.isClosed())
})

test('whoever forgot the password gets in with a code, and nothing changes until then', async () => {
  const { someone, page, person } = await admin('edgar', 'member', { size: 'phone', look: 'dark' })
  const heard: string[] = []
  page.on('console', (it) => heard.push(it.text()))
  page.on('request', (it) => heard.push(it.url()))
  const edgar = await arrives(first, 'edgar', SECRET)
  await opens(someone, person)
  await page.getByLabel('Esqueceu-se da palavra-passe').check()
  await page.getByText('Até o usar, nada muda').waitFor()
  await someone.looksRight('93-esqueceu-se')
  const lost = await someone.loses('**/recovery')
  await page.getByRole('button', { name: 'Dar um código' }).click()
  await page.getByText('O servidor não respondeu. Carregue outra vez: recebe outro código').waitFor()
  assert.equal(lost.reached, 1)
  await page.getByRole('button', { name: 'Dar um código' }).click()
  await someone.title('Código para Edgar Exemplo')
  await someone.looksRight('94-codigo-de-recuperacao')
  const code = (await page.locator('.given code').textContent()) ?? ''
  const letter = (await page.locator('.letter').textContent()) ?? ''
  assert.ok(letter.includes('deu-lhe um código para escolher outra palavra-passe') && letter.includes(`${address}/empresas/${first.id}/codigo`) && letter.includes(code), letter)
  assert.equal((await edgar.ask('GET', `/app/companies/${first.id}/drafts`)).status, 200)
  const again = await Someone.arrives({ path: `/empresas/${first.id}/codigo` })
  await again.page.getByLabel('Código').fill(code)
  await again.page.keyboard.press('Enter')
  await again.title('Escolha outra palavra-passe')
  await again.page.getByText('O seu nome de entrada é edgar.').waitFor()
  await again.page.getByLabel(/[Pp]alavra-passe/).first().fill('quatro palavras bem ao acaso')
  await again.page.getByRole('button', { name: 'Mudar e entrar' }).click()
  await again.title('Rascunhos')
  assert.notEqual((await edgar.ask('GET', `/app/companies/${first.id}/drafts`)).status, 200)
  await again.leaves()
  await edgar.context.close()
  assert.deepEqual(heard.filter((it) => it.includes(code)), [])
  await page.getByRole('button', { name: 'Já o copiei' }).click()
  await someone.title('Edgar Exemplo')
  await someone.leaves()
})

test('when someone else may know it, no code is offered, and it says what to do', async () => {
  const { someone, page, person } = await admin('fausto', 'member')
  await opens(someone, person)
  await page.getByLabel('Outra pessoa pode sabê-la, ou perdeu o telemóvel').check()
  await page.getByRole('heading', { name: 'Um código não chega' }).waitFor()
  await page.getByText('Tire já esta pessoa da empresa, aqui em baixo.').waitFor()
  await someone.looksRight('95-outra-pessoa-sabe')
  assert.equal(await page.getByRole('button', { name: /^Dar um código|^Pedir outra/ }).count(), 0)
  await someone.leaves()
})

test('asking for another password ends the sessions, and the old one only serves to change it', async () => {
  const { someone, page, person } = await admin('gaspar', 'member')
  const gaspar = await arrives(first, 'gaspar', SECRET)
  await opens(someone, person)
  await page.getByLabel('É altura de a mudar').check()
  await page.getByText('As sessões abertas desta pessoa acabam já.').waitFor()
  await page.getByRole('button', { name: 'Pedir outra palavra-passe' }).click()
  await page.getByText('Ficou pedido.').waitFor()
  assert.notEqual((await gaspar.ask('GET', `/app/companies/${first.id}/drafts`)).status, 200)
  await gaspar.context.close()
  const back = await (await Someone.arrives()).signIn('gaspar', SECRET)
  await back.title(/outra palavra-passe/)
  await back.leaves()
  await someone.leaves()
})

test('whoever is taken out no longer gets in, and what they issued stays', async () => {
  const { someone, page, person } = await admin('heloisa', 'member')
  const heloisa = await arrives(first, 'heloisa', SECRET)
  await opens(someone, person)
  await page.getByRole('button', { name: 'Tirar esta pessoa da empresa' }).click()
  await page.getByText('Deixa já de entrar, mesmo com a sessão aberta.').waitFor()
  assert.equal(await page.getByText('Os convites que fez').count(), 0)
  await someone.looksRight('96-tirar')
  const lost = await someone.loses(`**/people/${person.id}`)
  await page.getByRole('button', { name: 'Tirar Heloisa Exemplo' }).click()
  await page.getByText('O servidor não respondeu, e pode já ter saído.').waitFor()
  assert.equal(lost.reached, 1)
  await page.getByRole('button', { name: 'Tirar Heloisa Exemplo' }).click()
  await someone.title('Heloisa Exemplo já não está na empresa')
  await page.getByText('abra cada documento: diz quem o emitiu').waitFor()
  await page.getByText('Só depois a convide, com outro código de utilizador.').waitFor()
  await someone.looksRight('97-ja-nao-esta')
  await heloisa.page.reload()
  await heloisa.title('Entrar')
  await heloisa.context.close()
  await page.getByRole('button', { name: 'Pessoas da empresa' }).click()
  await page.getByRole('heading', { name: 'Já saíram' }).waitFor()
  assert.equal(await page.getByRole('link', { name: /^Heloisa/ }).count(), 0)
  await someone.leaves()
})

test('whoever came back meanwhile is not taken out by a page that did not know', async () => {
  const { someone, page, person } = await admin('isaura', 'member')
  await opens(someone, person)
  await page.getByRole('button', { name: 'Tirar esta pessoa da empresa' }).click()
  const changed = await someone.ask('PUT', `/app/companies/${first.id}/people/${person.id}`, { name: person.name, role: 'reader' }, { 'If-Match': `"${person.revision}"` })
  assert.equal(changed.status, 200)
  await page.getByRole('button', { name: 'Tirar Isaura Exemplo' }).click()
  await page.getByText('Agora está assim: Isaura Exemplo, só consulta.').waitFor()
  assert.equal((await personOf(someone, 'isaura')).has_left, false)
  await page.getByRole('button', { name: 'Tirar Isaura Exemplo' }).click()
  await someone.title('Isaura Exemplo já não está na empresa')
  await someone.leaves()
})

test('whoever takes themselves out lands where it says so', async () => {
  const { someone } = await admin('jacinto', 'admin')
  await someone.context.close()
  const jacinto = await arrives(first, 'jacinto', SECRET)
  await opens(jacinto, await personOf(jacinto, 'jacinto'))
  await jacinto.page.getByRole('button', { name: 'Sair desta empresa de vez' }).click()
  await jacinto.page.getByText('Os convites que fez e ninguém usou deixam de servir.').waitFor()
  await jacinto.page.getByRole('button', { name: 'Sair da empresa', exact: true }).click()
  await jacinto.title(`Já não tem acesso a ${first.name}`)
  await jacinto.leaves()
})

/** The page finds out what the server did, and then nothing else can be read. */
const losesTheList = ({ page }: Someone) => page.route('**/people', (route) => route.abort())

test('after someone is taken out, it shows who is still in the company, and lets them be taken out too', async () => {
  await (await admin('otilia', 'member')).someone.context.close()
  const { someone, page, person } = await admin('katia', 'admin')
  // Whoever knew her password invited someone, and that one is already in.
  const katia = await arrives(first, 'katia', SECRET)
  const { body } = await katia.ask<{ code: string }>('POST', `/app/companies/${first.id}/invitations`, { user_code: 'virgilio', name: 'Virgilio Exemplo', role: 'admin' })
  await katia.context.close()
  const virgilio = await Someone.arrives()
  assert.equal((await virgilio.ask('POST', `/app/companies/${first.id}/codes/redeem`, { action: 'join', code: body.code, login: 'virgilio', password: SECRET })).status, 200)
  await opens(someone, person)
  await page.getByLabel('Outra pessoa pode sabê-la, ou perdeu o telemóvel').check()
  await page.getByText('Veja, na página que se segue, quem está na empresa.').waitFor()
  await page.getByRole('button', { name: 'Tirar esta pessoa da empresa' }).click()
  await page.getByRole('button', { name: 'Tirar Katia Exemplo' }).click()
  await someone.title('Katia Exemplo já não está na empresa')
  await page.getByText('Comece por quem administra: pode convidar outras pessoas e tirar qualquer uma.').waitFor()
  await someone.looksRight('98-quem-esta-na-empresa')
  // Whoever administers comes first.
  const roles = await page.getByRole('listitem').locator('.side').allInnerTexts()
  assert.ok(roles.length > 2 && roles.lastIndexOf('Administrador') < roles.findIndex((it) => it !== 'Administrador'), roles.join())
  // And of them, whoever came last, and not by name.
  const administrators = await page.getByRole('link', { name: /(Rita|Virgilio) Exemplo/ }).allInnerTexts()
  assert.deepEqual(administrators.map((it) => it.split(' ')[0]), ['Virgilio', 'Rita'])
  // Someone new stands out, and so does who invited them.
  const day = new Intl.DateTimeFormat('pt-PT', { timeZone: 'Europe/Lisbon', day: 'numeric', month: 'long' }).format()
  await page.getByRole('link', { name: /^Virgilio Exemplo/ }).getByText(`Entrou a ${day}, por convite de katia.`).waitFor()
  // Whoever set the program up came first, and nobody says that they don't know who invited her.
  assert.equal(await page.getByRole('link', { name: /^Rita Exemplo/ }).getByText('convite').count(), 0)
  await page.getByRole('link', { name: /^Virgilio Exemplo/ }).click()
  await someone.title('Virgilio Exemplo')
  await page.getByRole('button', { name: 'Tirar esta pessoa da empresa' }).click()
  await page.getByRole('button', { name: 'Tirar Virgilio Exemplo' }).click()
  await someone.title('Virgilio Exemplo já não está na empresa')
  assert.equal((await personOf(someone, 'virgilio')).has_left, true)
  await virgilio.context.close()
  await someone.leaves()
})

test('what was done is said, also if the list can not be read after it', async () => {
  const { someone, page, person } = await admin('mauro', 'member')
  await opens(someone, person)
  await page.getByLabel('Só consulta').check()
  await losesTheList(someone)
  await page.getByRole('button', { name: 'Gravar' }).click()
  await page.getByText('Ficou gravado, e já vale.').waitFor()
  assert.equal(await page.getByLabel('Só consulta').isChecked(), true)
  await page.getByRole('button', { name: 'Tirar esta pessoa da empresa' }).click()
  await page.getByRole('button', { name: 'Tirar Mauro Exemplo' }).click()
  await someone.title('Mauro Exemplo já não está na empresa')
  await page.unroute('**/people')
  assert.equal((await personOf(someone, 'mauro')).has_left, true)
  // The list is still what they need to see.
  await page.getByRole('button', { name: 'Tentar outra vez' }).click()
  await page.getByRole('link', { name: /^Rita Exemplo/ }).waitFor()
  await someone.leaves()
})

test('someone that another administrator took out is no longer shown as being there', async () => {
  const { someone, page, person } = await admin('norma', 'member')
  await opens(someone, person)
  const removed = await someone.ask('DELETE', `/app/companies/${first.id}/people/${person.id}`, undefined, { 'If-Match': `"${person.revision}"` })
  assert.equal(removed.status, 204)
  await page.getByLabel('É altura de a mudar').check()
  await page.getByRole('button', { name: 'Pedir outra palavra-passe' }).click()
  await someone.title('Norma Exemplo já não está na empresa')
  await someone.leaves()
})

test('what failed is said of what was asked for, whatever is chosen meanwhile', async () => {
  const { someone, page, person } = await admin('olavo', 'admin')
  await opens(someone, person)
  await page.getByLabel('É altura de a mudar').check()
  await page.getByText('Os convites que esta pessoa fez e ninguém usou deixam de servir.').waitFor()
  let fails = () => {}
  await page.route('**/new-password', async (route) => {
    await new Promise<void>((resolve) => (fails = resolve))
    await route.abort()
  }, { times: 1 })
  await page.getByRole('button', { name: 'Pedir outra palavra-passe' }).click()
  await page.waitForTimeout(200)
  await page.getByLabel('Esqueceu-se da palavra-passe').check()
  fails()
  const said = page.getByRole('alert').filter({ hasText: 'O servidor não respondeu, e o pedido pode ter ficado feito.' })
  await said.getByRole('heading', { name: 'Pedir outra palavra-passe' }).waitFor()
  await someone.looksRight('99-falhou-outra-coisa')
  await someone.leaves()
})

test('a name with a hundred letters fits in a phone, also to take them out', async () => {
  const { someone, page, person } = await admin('petra', 'member', { size: 'phone' })
  const name = 'W'.repeat(100)
  await opens(someone, person)
  await page.getByLabel('Nome da pessoa').fill(name)
  await page.getByRole('button', { name: 'Gravar' }).click()
  await someone.title(name)
  await page.getByRole('button', { name: 'Tirar esta pessoa da empresa' }).click()
  await someone.looksRight('99-nome-comprido')
  await page.getByRole('button', { name: `Tirar ${name}` }).click()
  await someone.title(`${name} já não está na empresa`)
  await someone.looksRight('99-nome-comprido-saiu')
  await someone.leaves()
})

test('a code to get in again also goes away with the session of whoever asked for it', async () => {
  const { someone, page, person } = await admin('raquel', 'member')
  await opens(someone, person)
  await page.getByLabel('Esqueceu-se da palavra-passe').check()
  await page.getByRole('button', { name: 'Dar um código' }).click()
  await someone.title('Código para Raquel Exemplo')
  const code = (await page.locator('.given code').textContent()) ?? assert.fail('no code')
  await signsInElsewhere(someone, 'raquel')
  await page.evaluate(() => dispatchEvent(new Event('focus')))
  await someone.title('Entrou outra pessoa neste browser')
  assert.equal((await page.content()).includes(code), false)
  await page.getByRole('button', { name: 'Entrar como rita' }).click()
  await page.getByLabel('Palavra-passe', { exact: true }).fill(password)
  await page.keyboard.press('Enter')
  await page.getByText('O código já não está nesta página.').waitFor()
  await someone.leaves()
})

test('whoever erases the user code that they wrote gets the proposed one back', async () => {
  const someone = await arrives()
  const { page } = someone
  await someone.goes(`/empresas/${first.id}/pessoas/convidar`)
  const [name, code] = [page.getByLabel('Nome da pessoa'), page.getByLabel('Código de utilizador')]
  await name.fill('Teodora Exemplo')
  await code.fill('teo')
  await name.fill('Teodora Modelo')
  assert.equal(await code.inputValue(), 'teo')
  await code.fill('')
  // Still theirs to write.
  assert.equal(await code.inputValue(), '')
  await name.focus()
  assert.equal(await code.inputValue(), 'teodora')
  await name.fill('Ursula Modelo')
  assert.equal(await code.inputValue(), 'ursula')
  await someone.leaves()
})
