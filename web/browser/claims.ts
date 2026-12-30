// SPDX-License-Identifier: AGPL-3.0-or-later
// From when someone asks for what can't be undone until the server says what came of it, nobody knows if it was done. Whoever reads
// that it wasn't does it again, in another way. These are the sentences that say it, taken from where they are written, so that a new
// one is here without anyone remembering it: the texts of the screens, and what the server says when it refuses.
import { readdirSync, readFileSync } from 'node:fs'
import { join } from 'node:path'
import { pt } from '../src/texts/pt.ts'

const contract = join(import.meta.dirname, '../../servidor/contract')

/** Every text, by its name. What a function writes is in its source, without what goes in the middle. */
function* written(texts: object, name = ''): Generator<[name: string, text: string]> {
  for (const [key, it] of Object.entries(texts)) {
    const at = name ? `${name}.${key}` : key
    if (typeof it === 'string') yield [at, it]
    else if (typeof it === 'function') {
      for (const [, , text = ''] of String(it).matchAll(/(['`])((?:(?!\1)[^\\]|\\.)*)\1/gs)) for (const part of text.split(/\$\{[^}]*\}/)) yield [at, part]
    } else if (it !== null && typeof it === 'object') yield* written(it, at)
  }
}
const texts = [...written(pt)]

/** Each refusal by its code, as the server writes it, and the text of each field. */
const problems = readFileSync(join(contract, 'src/problem.rs'), 'utf8')
const ofServer = [...problems.matchAll(/"((?:[^"\\]|\\.)*)"/g)].map(([, text = '']) => text)
function* details(it: unknown): Generator<string> {
  if (typeof it !== 'object' || it === null) return
  for (const [key, value] of Object.entries(it)) {
    if (key === 'detail' && typeof value === 'string') yield value
    else yield* details(value)
  }
}
const ofExamples = readdirSync(join(contract, 'examples'), { recursive: true, encoding: 'utf8' })
  .filter((it) => it.endsWith('.json'))
  .flatMap((it) => [...details(JSON.parse(readFileSync(join(contract, 'examples', it), 'utf8')))])

/** What the server says with this code, for a journey that needs it to refuse. */
export function refusal(code: string): { status: number; contentType: string; body: string } {
  const name = code.replace(/(?:^|_)([a-z])/g, (_, letter: string) => letter.toUpperCase())
  const found = new RegExp(`^ {4}${name} (\\d+) "((?:[^"\\\\]|\\\\.)*)"`, 'm').exec(problems)
  if (!found) throw new Error(`the server never says ${code}`)
  const status = Number(found[1])
  const body = { status, code, detail: found[2], errors: [], to_confirm: [], retry_after: null, support_id: null }
  return { status, contentType: 'application/problem+json', body: JSON.stringify(body) }
}

/** What someone reads as "it wasn't done": something that didn't happen, or a refusal. `não foi possível` and `não ficou com o original` aren't it. */
const NOTHING_DONE = /(^|[^\p{L}])(nada|não|nenhuma?)\s+(se\s+)?(foi|foram|saiu|saíram|ficou|ficaram|gravou|emitiu|anulou|registou|creditou|gastou)(?!\p{L}|\s+(possível|com)\b)|servidor recusou/iu

/** It says of the notes that they weren't a mistake, and nothing of what was asked for. By its name, so that no other one gets through. */
export const OF_THE_NOTES = 'correct.cancel.blockedBy.data.notes'

export const claims: readonly string[] = [
  ...new Set(
    [...texts.filter(([name]) => name !== OF_THE_NOTES).map(([, text]) => text), ...ofServer, ...ofExamples]
      .flatMap((text) => text.split(/(?<=[.!?:])\s+/))
      .map((it) => it.trim())
      .filter((it) => NOTHING_DONE.test(it)),
  ),
]

/** What says that something wasn't issued yet. Only whoever read the draft can say it. */
export const unissued: readonly string[] = texts.map(([, text]) => text).filter((it) => /(^|\s)por emitir(?!\p{L})/iu.test(it))

/** How every page that doesn't know what happened begins. */
export const NOBODY_KNOWS = 'Não sabemos se'
/** The names of those pages, and of the notices that lead to them. `Não sei` is only an answer about a customer. */
export const titles: readonly string[] = texts.filter(([name, text]) => /(^|\.)unknown(\.title)?$/.test(name) && text !== 'Não sei').map(([, text]) => text)

/** What each page tells the next one, in the same browser: who loads it again forgets what they asked for. */
export type Memory = { askedBefore: () => Promise<string[]>; stillAsked: (all: string[]) => Promise<void> }

/**
 * Runs in the page before anything else, and looks in each frame that it draws. It follows the requests on its own, without
 * believing what the page says of them: from when one leaves, while there is no answer, and after an answer that got lost. Until
 * the server gives what was asked for, no page of the same browser may say that it wasn't done. Nor right after it, when it's false: only
 * after they begin something else, which can be refused. And no page of a draft may say that it's still to be issued, also in the name
 * of the tab, before reading it.
 */
export function watch({ claims, unissued, nobodyKnows }: { claims: readonly string[]; unissued: readonly string[]; nobodyKnows: string }): void {
  const { askedBefore, stillAsked } = globalThis as unknown as Memory
  /** The documents and the receipts that would prove it, while nobody knows. */
  const asked = new Set<string>()
  const change = (act: () => void) => {
    act()
    void stillAsked([...asked])
  }
  /** It was done, and nothing else was asked for since then. It goes with the others, for the next page. */
  const DONE = 'done'
  void askedBefore().then((all) => all.forEach((it) => asked.add(it)))
  // What they write from here on is something else, and that one may not be done. A button can only go to another page.
  addEventListener('input', () => asked.has(DONE) && change(() => asked.delete(DONE)), true)
  /** What was asked to cancel, and not to issue. */
  const CANCEL = ' cancelled'
  /** Still on its way. */
  const going = new Set<string>()
  /** The drafts that the server said something about, to this page. */
  const known = new Set<string>()
  const send = globalThis.fetch
  // For what a journey asks by itself, as if it was someone else. The page doesn't know of it.
  Object.assign(globalThis, { unwatched: send })
  globalThis.fetch = async (to, how) => {
    const { pathname } = new URL(to instanceof Request ? to.url : to, location.href)
    const [, of, id, act] = /\/(drafts|documents|receipts|replacements)\/([^/]+)\/(issue|cancel)$/.exec(pathname) ?? []
    const proof = id === undefined ? null : `${of === 'receipts' ? 'receipts' : 'documents'}/${id}${act === 'cancel' ? CANCEL : ''}`
    // Another one doesn't answer the one before it.
    const wasAsked = proof !== null && asked.has(proof)
    const isReading = (how?.method ?? 'GET') === 'GET' || pathname.endsWith('/check')
    if (!isReading && asked.has(DONE)) change(() => asked.delete(DONE))
    if (proof) {
      change(() => asked.add(proof))
      going.add(proof)
    }
    const answer = await send(to, how).finally(() => proof && going.delete(proof))
    const draft = /\/drafts\/([^/]+)$/.exec(pathname)?.[1]
    if (draft && (answer.ok || answer.status === 404 || answer.status === 410)) known.add(draft)
    if (proof && answer.ok) change(() => asked.add(DONE))
    if (proof && (answer.ok || (answer.status !== 500 && !wasAsked))) change(() => asked.delete(proof))
    // Nothing can issue what was deleted, not even a request that is still on its way.
    const gone = how?.method === 'DELETE' && answer.ok && /\/drafts\/([^/]+)$/.exec(pathname)?.[1]
    if (gone && asked.has(`documents/${gone}`)) change(() => asked.delete(`documents/${gone}`))
    const read = /\/((?:documents|receipts)\/[^/]+)$/.exec(pathname)?.[1]
    if (read && asked.has(read) && answer.ok) change(() => asked.delete(read) && asked.add(DONE))
    // It's there whether or not it was cancelled, so only what it says proves it. If it wasn't, the page can say so, once nothing is on its way.
    const cancel = `${read}${CANCEL}`
    if (read && asked.has(cancel) && answer.ok) {
      const { cancellation } = (await answer.clone().json()) as { cancellation: object | null }
      if (cancellation !== null) change(() => asked.delete(cancel) && asked.add(DONE))
      else if (!going.has(cancel)) change(() => asked.delete(cancel))
    }
    return answer
  }
  const look = () => {
    const isUnknown = [...document.querySelectorAll('h1, h2')].some((it) => it.textContent?.startsWith(nobodyKnows))
    const said = (isUnknown || asked.size > 0) && document.getElementById('root')?.textContent
    const claim = said && claims.find((it) => said.includes(it))
    if (claim) console.error(`${asked.has(DONE) && asked.size === 1 ? 'it was done' : 'nobody knows what happened'}, and the page says «${claim}»: ${location.pathname}, ${document.querySelector('h1')?.textContent}`)
    const draft = /\/rascunhos\/([^/]+)/.exec(location.pathname)?.[1]
    const early = draft && !known.has(draft) && !location.search.includes('novo') && unissued.find((it) => document.title.includes(it) || document.getElementById('root')?.textContent?.includes(it))
    if (early) console.error(`nobody read this draft, and the page says «${early}»: ${location.pathname}`)
    if (!claim && !early) requestAnimationFrame(look)
  }
  requestAnimationFrame(look)
}
