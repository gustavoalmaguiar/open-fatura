// SPDX-License-Identifier: AGPL-3.0-or-later
// What the journeys need: a browser of their own, with a profile that goes away, and the real program, which
// scripts/try-screens.py started. Nothing here pretends to be the server. To lose an answer, the request goes
// there, and only the answer is thrown away.
import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { randomUUID } from 'node:crypto'
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs'
import { createRequire } from 'node:module'
import { join } from 'node:path'
import { afterEach } from 'node:test'
import type { Document, Draft, Receipt, ReceiptCheck, Withholding } from '../src/contract/types.ts'
import { chromium, firefox, webkit, type Browser, type BrowserContext, type Page, type Route } from 'playwright-core'
import { claims, NOBODY_KNOWS, refusal, unissued, watch, type Memory } from './claims.ts'

const given = process.env.OPEN_FATURA_TRY
if (!given) throw new Error('run it with: scripts/try-screens.py -- pnpm --dir web journey')
export type Company = { id: string; name: string; nif: string; code_address: string; code?: string }
type Given = { address: string; folder: string; login: string | null; password: string; companies: Company[] }
const { address, folder, password, companies, login: known } = JSON.parse(given) as Given
/** Where the journeys happen, unless they are about more than one. */
export const [first = assert.fail('no company'), ...others] = companies
/** With `--empty` nobody is there yet, and there is a code for the first one. */
export const login = known ?? 'rita'
export { address, companies, password }

/** What no person can do from a screen, such as a copy that was put back or a database that doesn't answer. */
export const psql = (database: string, command: string) =>
  execFileSync('psql', ['-X', '-A', '-t', '-h', folder, '-U', 'postgres', '-d', database, '-c', command], { encoding: 'utf8' }).trim()

export const databaseOf = ({ nif }: Company): string =>
  psql('postgres', "select datname from pg_database where datname like 'open_fatura_%'").split('\n')
    .find((it) => psql(it, 'select nif from companies') === nif) ?? assert.fail(nif)
export const home = (company: Company): string => `/empresas/${company.id}`

/** Where to leave a picture of each screen. Without it, there are none. */
const pictures = process.env.OPEN_FATURA_PICTURES
/** Where to leave a picture of each page that was open when a journey failed. Without it, there are none. */
const failed = process.env.OPEN_FATURA_FAILED
const axe = readFileSync(createRequire(import.meta.url).resolve('axe-core/axe.min.js'), 'utf8')

/** By the size of the letters, which each person chooses in the settings of the browser, for all of the pages. */
const browsers = new Map<number, Browser>()
const USUAL = 16

/** The Chrome of the machine, but never with the profile of whoever uses it. `webkit` and `firefox` are the ones that Playwright brings. */
export const BROWSER = process.env.OPEN_FATURA_BROWSER ?? 'chrome'
/** In a Mac, WebKit only stops at the buttons with this one, unless the person changes it in the settings. */
export const TAB = BROWSER === 'webkit' && process.platform === 'darwin' ? 'Alt+Tab' : 'Tab'
/** Why a journey with bigger letters doesn't run, or `false`: nothing from outside changes their size in WebKit. */
export const noLetters = (letters: number): string | false => BROWSER === 'webkit' && letters !== USUAL && 'the size of the letters can not be asked for in this browser'
/** Whether a journey can see what was copied. Firefox lets nobody read it, and copies the same. */
export async function readsCopies(context: BrowserContext): Promise<boolean> {
  if (BROWSER === 'firefox') return false
  await context.grantPermissions(BROWSER === 'webkit' ? ['clipboard-read'] : ['clipboard-read', 'clipboard-write'])
  return true
}
function launch(letters: number): Promise<Browser> {
  if (BROWSER === 'firefox') {
    // In a Mac it also looks in the folder of whoever uses the machine, whatever the profile. This one is of these programs, and goes with them.
    const home = join(folder, 'firefox')
    mkdirSync(home, { recursive: true })
    return firefox.launch({ headless: true, env: { ...process.env, CFFIXED_USER_HOME: home }, firefoxUserPrefs: { 'font.size.variable.x-western': letters } })
  }
  if (BROWSER === 'webkit') {
    assert.equal(letters, USUAL, 'nothing here changes the size of the letters of WebKit')
    return webkit.launch({ headless: true })
  }
  return chromium.launch({ channel: BROWSER, headless: true, args: letters === USUAL ? [] : [`--blink-settings=defaultFontSize=${letters}`] })
}

/**
 * Still not explained: in WebKit, now and then, a text that is written right after a press never gets to its field. If a journey fails, what
 * its page heard stays next to the picture, and says if the page got the text and lost it, or never got it. Anyone can read what stays, so
 * it only has how many letters there were. A field for a password or a code leaves no line, because one for each letter would say how many
 * they are. Its type doesn't say which ones are, because it changes when someone asks to see what they wrote.
 */
const keepsWhatIsHeard = failed !== undefined && BROWSER === 'webkit'
export function hears(): void {
  const heard: string[] = []
  Object.assign(globalThis, { heard })
  for (const type of ['beforeinput', 'input', 'focusin', 'focusout', 'click'] as const) {
    addEventListener(type, (event) => {
      const it = event.target
      if (!(it instanceof HTMLElement)) return
      const isField = it instanceof HTMLInputElement || it instanceof HTMLTextAreaElement
      if (isField && !(it.type.startsWith('text') && it.autocomplete === 'off')) return
      const has = isField ? `, which has ${it.value.length}` : ''
      const gets = event instanceof InputEvent ? `, with ${event.data?.length ?? 0}` : ''
      heard.push(`${Math.round(performance.now())} ${type} ${it.id || it.tagName}${has}${gets}`)
      if (heard.length > 300) heard.shift()
    }, true)
  }
}
export const heardIn = (page: Page): Promise<string> => page.evaluate(() => (globalThis as unknown as { heard: string[] }).heard.join('\n'))

export async function open(letters = USUAL): Promise<Browser> {
  const known = browsers.get(letters)
  if (known) return known
  const browser = await launch(letters)
  browsers.set(letters, browser)
  return browser
}

export async function close(): Promise<void> {
  await Promise.all([...browsers.values()].map((it) => it.close()))
}

afterEach(async (journey) => {
  if (!('passed' in journey) || journey.passed) return
  const contexts = [...browsers.values()].flatMap((it) => it.contexts())
  const name = journey.name.replace(/[^\p{L}\p{N}]+/gu, '-').slice(0, 80)
  for (const [number, page] of contexts.flatMap((it) => it.pages()).entries()) {
    // The journey already says why it failed, and a page that doesn't answer has nothing to add.
    if (failed) await page.screenshot({ path: join(failed, `${name}-${number + 1}.png`), timeout: 5_000 }).catch(() => {})
    if (failed && keepsWhatIsHeard) {
      const heard = await heardIn(page).catch(() => 'the page no longer answers')
      writeFileSync(join(failed, `${name}-${number + 1}.txt`), `${heard}\n`)
    }
  }
  // What it left open would go on asking the server while the next ones run, and be in their pictures.
  await Promise.all(contexts.map((it) => it.close()))
})

type Size = 'desk' | 'phone'
type Look = 'light' | 'dark'

/** Every draft of a sale says what was already received. */
export const NOT_PAID = { payments: [], withholdings: [], waives_withholding: false }

/** Someone with their own browser. Any error in the page, or anything that the policy refuses, ends the test. */
export class Someone {
  readonly page: Page
  readonly context: BrowserContext
  readonly errors: string[] = []

  private constructor(context: BrowserContext, page: Page) {
    this.context = context
    this.page = page
    page.setDefaultTimeout(10_000)
    page.on('pageerror', (it) => this.errors.push(it.message))
    page.on('console', (it) => {
      // A refusal of the server is also written there, and the screen deals with it.
      if (it.type() === 'error' && !it.text().startsWith('Failed to load resource')) this.errors.push(it.text())
    })
  }

  /** At the door of the company, or somewhere else. */
  static async arrives({ size = 'desk', look = 'light', path = home(first), letters }: { size?: Size; look?: Look; path?: string; letters?: number } = {}): Promise<Someone> {
    const isPhone = size === 'phone'
    const context = await (await open(letters)).newContext({
      viewport: isPhone ? { width: 375, height: 667 } : { width: 1280, height: 800 },
      hasTouch: isPhone,
      // Firefox doesn't have it: there, a phone is only a small screen that can be touched.
      ...(BROWSER !== 'firefox' && { isMobile: isPhone }),
      deviceScaleFactor: isPhone ? 2 : 1,
      colorScheme: look,
      locale: 'pt-PT',
      // Without movement, so that a picture is never of the middle of something.
      reducedMotion: 'reduce',
      acceptDownloads: true,
      // With `--https`, the certificate is made here and nobody signs it.
      ignoreHTTPSErrors: address.startsWith('https:'),
    })
    // In each frame that the page draws, whatever the journey is about. It goes to the errors, which end the journey.
    await context.addInitScript(() => {
      const isThere = () =>
        [...document.querySelectorAll('.test-strip')].some((it) => it.getClientRects().length > 0 && it.textContent?.includes('Só para desenvolver, com dados inventados.'))
      const look = () => {
        if (document.getElementById('root')?.childElementCount && !isThere()) {
          console.error(`nothing says that this is only a test: ${location.pathname}, ${document.querySelector('h1')?.textContent ?? 'still without a title'}`)
        } else requestAnimationFrame(look)
      }
      requestAnimationFrame(look)
    })
    await context.addInitScript(axe)
    if (keepsWhatIsHeard) await context.addInitScript(hears)
    // Here, and not in the browser, where nothing can stay.
    let asked: string[] = []
    const memory: Memory = { askedBefore: async () => asked, stillAsked: async (all) => void (asked = all) }
    for (const [name, act] of Object.entries(memory)) await context.exposeFunction(name, act)
    await context.addInitScript(watch, { claims, unissued, nobodyKnows: NOBODY_KNOWS })
    const someone = new Someone(context, await context.newPage())
    await someone.page.goto(address + path)
    return someone
  }

  /** At the door of a company, or with its NIF. */
  async signIn(name = login, secret = password, company = first): Promise<this> {
    const { page } = this
    await page.getByLabel('Nome de entrada').fill(name)
    const nif = page.getByLabel('NIF da empresa')
    if (await nif.count()) await nif.fill(company.nif)
    await page.getByLabel('Palavra-passe', { exact: true }).fill(secret)
    await page.getByRole('button', { name: 'Entrar', exact: true }).click()
    return this
  }

  static async signedIn(as: { size?: Size; look?: Look; letters?: number } = {}): Promise<Someone> {
    const someone = await (await Someone.arrives(as)).signIn()
    await someone.title('Rascunhos')
    return someone
  }

  async title(name: string | RegExp): Promise<void> {
    await this.page.getByRole('heading', { level: 1, name }).waitFor()
  }

  /** The same request that the screens make, from the page itself, as whoever the browser has now in that company. */
  ask<Body = unknown>(method: string, path: string, body?: unknown, headers: Record<string, string> = {}) {
    return this.page.evaluate(
      async ({ method, path, body, headers }) => {
        const { unwatched: fetch } = globalThis as unknown as { unwatched: typeof globalThis.fetch }
        const session = await fetch(`${/^\/app\/companies\/[^/]+/.exec(path)?.[0]}/session`)
        const { entry } = session.ok ? await session.json() : { entry: null }
        const answer = await fetch(path, {
          method,
          headers: { 'Content-Type': 'application/json', ...(entry && { 'Open-Fatura-Entry': entry }), ...headers },
          body: body === undefined ? null : JSON.stringify(body),
        })
        const text = await answer.text()
        return { status: answer.status, body: (text ? JSON.parse(text) : null) as Body }
      },
      { method, path, body, headers },
    ) as Promise<{ status: number; body: Body }>
  }

  /** `/app/companies/…` of where the person is. */
  get company(): string {
    return `/app${new URL(this.page.url()).pathname.replace(/^\/empresas\/([^/]+).*/, '/companies/$1')}`
  }

  get draft(): string {
    return /rascunhos\/([^/?]+)/.exec(this.page.url())?.[1] ?? assert.fail('no draft')
  }

  async series(kind: 'FT' | 'NC'): Promise<string> {
    const { items } = (await this.ask<{ items: { id: string; kind: string }[] }>('GET', `${this.company}/series`)).body
    return items.find((it) => it.kind === kind)?.id ?? assert.fail(`no ${kind} series`)
  }

  /** A receipt of everything in these documents, or of `received` in each one, as if someone else had already registered it. */
  async pays(documents: Document[], received?: string, withholdings: Withholding[] = []): Promise<Receipt> {
    const id = randomUUID()
    const payment = { mechanism: 'TB', date: documents[0]?.date }
    const body = {
      series_id: await this.series('RG'), date: null, lines: documents.map((it) => ({ document_id: it.id, received: received ?? it.totals.gross })),
      payments: [{ ...payment, amount: null }], withholdings, waives_withholding: false, seen: null, confirmed: [],
    }
    const { body: check } = await this.ask<ReceiptCheck>('POST', `${this.company}/receipts/${id}/check`, body)
    const issued = await this.ask<Receipt>('POST', `${this.company}/receipts/${id}/issue`, {
      ...body, date: check.date, payments: [{ ...payment, amount: check.totals?.received }], seen: check.fingerprint,
    })
    assert.equal(issued.status, 200, JSON.stringify(issued.body))
    return issued.body
  }

  /** A draft made by another program, to start from. */
  async makes(change: Record<string, unknown> = {}): Promise<string> {
    const { items: products } = (await this.ask<{ items: { id: string }[] }>('GET', `${this.company}/products?q=consultoria`)).body
    const line = {
      product_id: products[0]?.id, description: `Apoio ${randomUUID().slice(0, 8)}`, quantity: '1', unit_price: '10.00',
      discount_percent: '0', tax_region: 'PT', vat_category: 'NOR', vat_percent: '23', exemption_code: null, tax_point_date: null, proposed: null,
    }
    const id = randomUUID()
    const body = {
      series_id: await this.series('FT'), date: null, customer: 'final_consumer', lines: [line], ...NOT_PAID, ...change,
    }
    const saved = await this.ask('PUT', `${this.company}/drafts/${id}`, body, { 'If-None-Match': '*' })
    assert.equal(saved.status, 201, JSON.stringify(saved.body))
    return id
  }

  async goes(path: string): Promise<void> {
    await this.page.goto(address + path)
  }

  async saved(): Promise<void> {
    await this.page.getByText(/^Gravado às/).waitFor()
  }

  /** What the total says, when it's there. */
  async total(is: string): Promise<void> {
    await this.page.locator('.totals .gross dd', { hasText: is.replace(' ', '\u00a0') }).waitFor()
  }

  /** The answers of these requests get lost, after the server did what they asked. */
  async loses(path: string, times = 1): Promise<{ reached: number }> {
    const seen = { reached: 0 }
    const lose = async (route: Route) => {
      if (seen.reached >= times) return route.continue()
      seen.reached += 1
      await route.fetch()
      await route.abort()
    }
    await this.page.route(path, lose)
    return seen
  }

  /** What leaves its own panel, or the screen. */
  #outside(): Promise<string[]> {
    return this.page.evaluate(() => {
      const { scrollWidth, clientWidth } = document.documentElement
      const beyond = [...document.querySelectorAll('*')].filter((it) => it.getBoundingClientRect().right > clientWidth + 1)
      const found = scrollWidth > clientWidth ? [`the page, ${scrollWidth} px: ${beyond.map((it) => `${it.tagName} ${it.className}`)}`] : []
      for (const box of document.querySelectorAll('.panel, .notice, .looks, .top, .bar')) {
        const limit = box.getBoundingClientRect()
        for (const it of box.querySelectorAll('*')) {
          if (it.closest('.only-read, .floating, kbd, svg') || !(it as HTMLElement).offsetParent) continue
          const { left, right, width } = it.getBoundingClientRect()
          if (width > 0 && (right > limit.right + 1 || left < limit.left - 1)) found.push(`${it.tagName} ${it.className} ${it.textContent?.slice(0, 40)}`)
        }
      }
      return found
    })
  }

  /**
   * What a machine can say about accessibility, and whether the page is wider than the screen. With a folder, it
   * also leaves a picture.
   */
  async looksRight(name: string): Promise<void> {
    const { page } = this
    await page.waitForTimeout(150)
    assert.deepEqual(await this.#outside(), [], name)
    const size = page.viewportSize()
    if (size && size.width < 400) {
      // As a page of 1280 at 400% (WCAG 2.2, 1.4.10).
      await page.setViewportSize({ ...size, width: 320 })
      assert.deepEqual(await this.#outside(), [], `${name}, with 320 px`)
      await page.setViewportSize(size)
    }
    // With what comes from outside the page, as `eval` in it is what the policy refuses.
    const violations = await page.evaluate(async () => {
      const { axe } = globalThis as unknown as { axe: { run: (it: Document, how: { runOnly: string[] }) => Promise<{ violations: { id: string; nodes: { target: unknown; failureSummary?: string }[] }[] }> } }
      const found = await axe.run(document, { runOnly: ['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa', 'wcag22aa'] })
      return found.violations.map((v) => `${v.id}: ${v.nodes.map((n) => `${n.target} ${n.failureSummary}`).join(' | ')}`)
    })
    assert.deepEqual(violations, [], name)
    if (!pictures) return
    mkdirSync(pictures, { recursive: true })
    const { width } = page.viewportSize() ?? { width: 0 }
    const look = await page.evaluate(() => (matchMedia('(prefers-color-scheme: dark)').matches ? 'escuro' : 'claro'))
    await page.screenshot({ path: join(pictures, `${name}-${width}-${look}.png`), animations: 'disabled' })
  }

  /** Nothing stays in the browser, except for the cookie of the session, which no script can read. */
  async leaves(): Promise<void> {
    const { errors, page } = this
    const kept = await page.evaluate(async () => [
      localStorage.length, sessionStorage.length, (await indexedDB.databases()).length, (await caches.keys()).length, document.cookie,
    ])
    assert.deepEqual(kept, [0, 0, 0, 0, ''])
    // The page can still be reading something through one of the journey, and from here on nobody is there to be answered.
    await page.unrouteAll({ behavior: 'ignoreErrors' })
    await this.context.close()
    assert.deepEqual(errors, [])
  }
}

/** How many documents have this total. A sale never has two. */
export async function issuedWith(someone: Someone, gross: string): Promise<number> {
  const { body } = await someone.ask<{ items: { gross: string }[] }>('GET', `${someone.company}/documents?limit=200`)
  return body.items.filter((it) => it.gross === gross).length
}

/** One line with this price, so that its total is of no other. */
export async function lineOf(someone: Someone, unit_price: string) {
  const { items } = (await someone.ask<{ items: { id: string }[] }>('GET', `${someone.company}/products?q=consultoria`)).body
  return {
    lines: [{
      product_id: items[0]?.id, description: 'Apoio', quantity: '1', unit_price, discount_percent: '0', tax_region: 'PT',
      vat_category: 'NOR', vat_percent: '23', exemption_code: null, tax_point_date: null, proposed: null,
    }],
  }
}

export const SECRET = 'mais uma frase comprida'

/** Someone else with access to the same company. */
export async function another(someone: Someone, name: string, role: 'member' | 'reader' = 'member'): Promise<void> {
  const { status, body } = await someone.ask<{ code: string }>('POST', `${someone.company}/invitations`, { user_code: name, name: `${name} Exemplo`, role })
  // Every journey asks the same server, so each one needs people of its own.
  assert.equal(status, 200, `${name}: ${JSON.stringify(body)}`)
  const joined = await someone.ask('POST', `${someone.company}/codes/redeem`, { action: 'join', code: body.code, login: name, password: SECRET })
  assert.equal(joined.status, 200, JSON.stringify(joined.body))
}

/** In another tab of the same browser, which shares the cookie. The page that was open doesn't know. */
export async function signsInElsewhere({ context }: Someone, name: string, secret = SECRET, company = first): Promise<void> {
  const signedIn = await context.request.post(`${address}/app/companies/${company.id}/session`, { data: { login: name, password: secret }, headers: { Origin: address } })
  assert.equal(signedIn.status(), 200)
}

/** In another tab of the same browser. */
export const signsOutElsewhere = async (someone: Someone) => {
  const { entry } = (await someone.ask<{ entry: string }>('GET', `${someone.company}/session`)).body
  const out = await someone.context.request.delete(`${address}${someone.company}/session`, { headers: { Origin: address, 'Content-Type': 'application/json', 'Open-Fatura-Entry': entry } })
  assert.ok(out.ok(), String(out.status()))
}
/** Nobody knows if this sale went out, and it didn't. The address says it, for whoever loads the page again. */
export async function losesASale(someone: Someone, price: string): Promise<{ id: string; status: () => Promise<number> }> {
  const { page } = someone
  const id = await someone.makes(await lineOf(someone, price))
  const { company } = someone
  await someone.goes(`${new URL(page.url()).pathname}/rascunhos/${id}/rever`)
  await someone.title('Emitir este documento de teste?')
  await page.route('**/issue', (route) => route.abort())
  await page.getByRole('button', { name: 'Emitir documento de teste' }).click()
  // It tries for 12 seconds.
  await page.getByRole('heading', { level: 1, name: 'Não sabemos se o documento foi emitido' }).waitFor({ timeout: 30_000 })
  await page.getByText('Se não, sai em nome de rita.').waitFor()
  await page.unroute('**/issue')
  return { id, status: async () => (await someone.ask('GET', `${company}/documents/${id}`)).status }
}

/** The price that the server has in a draft, once it's this one. What is on its way doesn't say so in the page. */
export async function hasPrice(someone: Someone, path: string, price: number): Promise<Draft> {
  const until = Date.now() + 10_000
  for (;;) {
    const { body } = await someone.ask<Draft>('GET', path)
    const now = Number(body.lines[0]?.unit_price)
    if (now === price) return body
    assert.ok(Date.now() < until, `it's still ${now}`)
    await someone.page.waitForTimeout(100)
  }
}

/**
 * The company stops right when someone issues, and the first request is refused. It gives what opens it again. Without `isRead`, it was
 * already open when the page went to see.
 */
export async function stopsOnce({ page, company }: Someone, path: string, isRead = true): Promise<() => Promise<void>> {
  let [isStopped, wasRefused] = [isRead, false]
  await page.route(`**${company}`, async (route) => {
    const response = await route.fetch()
    await route.fulfill({ response, json: { ...(await response.json()), stopped: isStopped && wasRefused } })
  })
  await page.route(path, (route) => {
    if (wasRefused) return route.continue()
    wasRefused = true
    return route.fulfill(refusal('company_stopped'))
  })
  return async () => {
    isStopped = false
    await page.evaluate(() => document.dispatchEvent(new Event('visibilitychange')))
  }
}
/** What every page says of a stopped company. */
const STOPPED = 'é preciso um relatório técnico para continuar'

/** They press, hear that it stopped, and once it's open again they press the same button. */
export async function goesOnOnceOpen(someone: Someone, path: string, button: string): Promise<void> {
  const { page } = someone
  const opens = await stopsOnce(someone, path)
  const it = page.getByRole('button', { name: button, exact: true })
  await page.waitForTimeout(1_600)
  await it.click()
  await page.getByText(STOPPED).waitFor()
  assert.equal(await it.count(), 0)
  // The refusal already says that it stopped, and the page may still be reading the company. Whoever comes back to the tab before it
  // knows has to come back once more.
  for (let tries = 0; tries < 30 && (await page.getByText(STOPPED).count()) > 0; tries += 1) {
    await opens()
    await page.waitForTimeout(200)
  }
  assert.equal(await page.getByText(STOPPED).count(), 0)
  // Pressing in the same place right after the page changed isn't a decision.
  await page.waitForTimeout(1_600)
  await it.click()
}

/** It gets there, unless `isThere` is `false`, and nobody hears of it. From then on the company issues nothing, and what would prove it isn't heard either. */
export async function stopsAfter({ page, company }: Someone, path: string, isThere = true): Promise<void> {
  let asked = 0
  await page.route(path, async (route) => {
    asked += 1
    if (asked > 1) return route.fulfill(refusal('company_stopped'))
    const id = new URL(route.request().url()).pathname.split('/').at(-2)
    await page.route(new RegExp(`/(documents|receipts)/${id}$`), (other) => other.abort())
    if (isThere) await route.fetch()
    await route.abort()
  })
  await page.route(`**${company}`, async (route) => {
    const response = await route.fetch()
    await route.fulfill({ response, json: { ...(await response.json()), stopped: asked > 0 } })
  })
}

/** Goes through the page with the keyboard, and says what stays below a bar (WCAG 2.2, 2.4.11). */
export async function hiddenByBars({ page }: Someone): Promise<string[]> {
  const found: string[] = []
  await page.evaluate(() => {
    ;(document.activeElement as HTMLElement | null)?.blur()
    scrollTo(0, 0)
  })
  for (let presses = 0; presses < 80; presses += 1) {
    await page.keyboard.press(TAB)
    const at = await page.evaluate(() => {
      const it = document.activeElement
      if (!it || it === document.body) return null
      const mine = it.getBoundingClientRect()
      const bars = [...document.querySelectorAll('.top, .bar')].filter((bar) => !bar.contains(it) && getComputedStyle(bar).position === 'sticky')
      const isHidden = bars.some((bar) => {
        const { top, bottom } = bar.getBoundingClientRect()
        return mine.top < bottom - 1 && mine.bottom > top + 1
      })
      return `${isHidden ? 'hidden: ' : ''}${it.tagName} ${it.id} ${it.textContent?.slice(0, 40)}`
    })
    if (at === null) break
    if (at.startsWith('hidden')) found.push(at)
  }
  return found
}
