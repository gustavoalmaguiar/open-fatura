// SPDX-License-Identifier: AGPL-3.0-or-later
// The first invoice ever: a new installation has a company and a code, and nothing else. Run it with:
// scripts/try-screens.py --empty -- pnpm --dir web first-invoice
import assert from 'node:assert/strict'
import { after, test } from 'node:test'
import { address, close, first, password, Someone } from './place.ts'

after(close)

test('from the code of the administrator to the first PDF', async () => {
  const code = first.code ?? assert.fail('run it with --empty')
  // Whoever opens only the address of the program, with a code in their hand, reads where to go.
  const someone = await Someone.arrives({ look: 'dark', path: '/' })
  const { page } = someone
  await page.getByText('Se lhe deram um código, abra o endereço que veio com ele.').waitFor()
  // The one that the command says.
  assert.ok(first.code_address.startsWith(address))
  await page.goto(first.code_address)
  await someone.looksRight('16-codigo')
  await page.getByLabel('Código').fill(code)
  await page.keyboard.press('Enter')
  await someone.title('Convite para Atelier Modelo, Lda.')
  await page.getByLabel('Invente um nome de entrada').fill('rita')
  await page.getByLabel('Invente uma palavra-passe').fill(password)
  await page.keyboard.press('Enter')
  await someone.title('Rascunhos')
  await page.getByText('Ainda não há rascunhos.').waitFor()
  await page.getByText('Ainda não há documentos emitidos.').waitFor()
  // There is nothing to begin with yet, and one press is enough.
  assert.equal(await page.getByRole('button', { name: 'Nova fatura' }).count(), 0)
  const create = page.getByRole('button', { name: /^Criar a série das faturas: FORM\d{4}$/ })
  await create.waitFor()
  await someone.looksRight('16-empresa-vazia')
  await create.click()
  await page.getByRole('heading', { name: /^A série FORM\d{4} está criada$/ }).waitFor()
  await someone.looksRight('16-serie-criada')
  await page.getByRole('region', { name: /está criada$/ }).getByRole('button', { name: 'Nova fatura' }).click()
  await page.getByRole('option', { name: 'Cliente novo' }).waitFor()
  await someone.looksRight('16-primeiro-cliente')
  await page.keyboard.type('Oficina Exemplo')
  await page.getByRole('option', { selected: true }).waitFor()
  await page.keyboard.press('Enter')
  // The name is already there, and the NIF comes next.
  await page.getByLabel('NIF', { exact: true }).fill('599999993')
  assert.equal(await page.getByLabel('Nome', { exact: true }).inputValue(), 'Oficina Exemplo')
  await page.getByLabel('Morada').fill('Rua Exemplo, 1')
  await page.getByLabel('Código postal').fill('1000001')
  await page.getByLabel('Localidade').fill('Lisboa')
  await page.keyboard.press('Enter')
  await page.getByText('NIF 599999993 · Rua Exemplo, 1, 1000-001 Lisboa').waitFor()
  await page.getByText('Ainda não há serviços nem artigos.').waitFor()
  await someone.looksRight('16-primeiro-servico')
  await page.keyboard.type('Consultoria')
  await page.getByRole('option', { selected: true }).waitFor()
  await page.keyboard.press('Enter')
  await page.getByRole('button', { name: 'h', exact: true }).click()
  await page.getByRole('button', { name: 'Criar e juntar à fatura' }).click()
  await page.getByRole('textbox', { name: 'Quantidade' }).fill('10')
  await page.keyboard.press('Enter')
  await page.keyboard.type('40')
  await page.keyboard.press('Enter')
  await page.getByRole('combobox', { name: /^IVA/ }).click()
  await page.getByRole('option', { name: '23%' }).click()
  await someone.total('492,00 €')
  await page.getByRole('cell', { name: '400,00' }).waitFor()

  // Going back takes one step at a time.
  await page.getByRole('button', { name: /^Desfazer/ }).click()
  await page.getByRole('combobox', { name: /^IVA/ }).getByText('Escolher').waitFor()
  await page.getByRole('combobox', { name: /^IVA/ }).click()
  await page.getByRole('option', { name: '23%' }).click()
  await someone.total('492,00 €')

  await page.keyboard.press('ControlOrMeta+Enter')
  await someone.title('Emitir este documento de teste?')
  await page.getByRole('button', { name: 'Emitir documento de teste' }).click()
  // The code that is offered has the year.
  await someone.title(/^Documento de teste FT FORM\d{4}\/1 emitido$/)
  const [file] = await Promise.all([page.waitForEvent('download'), page.getByRole('button', { name: 'Descarregar PDF' }).click()])
  assert.match(file.suggestedFilename(), /^FT-FORM\d{4}-1\.pdf$/)
  await page.getByText('Descarregou o original').waitFor()
  await someone.leaves()
})
