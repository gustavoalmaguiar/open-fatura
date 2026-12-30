// SPDX-License-Identifier: AGPL-3.0-or-later
// How every request in contract/requests.ts is made. docs/contrato.md says which is the oldest browser
// that this has to work in.
import { commonCodes, invalidCharacters } from './contract/codes.ts'
import type { Code, ExportedFile, Problem } from './contract/types.ts'

type CommonCode = (typeof commonCodes)[number]
type AnyProblem<Errors extends Code> = Omit<Problem, 'code'> & {
  code: Errors | CommonCode
  /**
   * The request only asked for something to show, and would have changed nothing. When the server says that it did nothing, that is
   * what it speaks of, and someone who asked to issue before would take it for that one.
   */
  isReading?: true
  /** The same thing was asked before and got no answer, so it may have been done. This refusal isn't of that one. */
  isRepeat?: true
}

/**
 * What the server answered. Without a `problem`, nobody knows whether the request got there or what
 * it did:
 * - The connection failed, it took too long, or something in between answered. It can be made again.
 * - `outdated`: there was an answer, but this page doesn't know it, and maybe nothing was saved. It's
 *   no use asking again. Tell the person to copy what they wrote, reload, and look for what was asked.
 *   The page never reloads by itself.
 *
 * After asking to issue, only the document proves what happened. No refusal proves that a request whose
 * answer got lost didn't issue it. docs/contrato.md says what the screen does.
 */
export type Answer<Body, Errors extends Code> =
  | { ok: true; body: Body }
  | { ok: false; problem: AnyProblem<Errors> }
  | { ok: false; problem: null; outdated: boolean }

const NO_ANSWER = { ok: false, problem: null, outdated: false } as const

type Request<Body, Errors extends Code> = {
  method: string
  address: string
  /** The ones of a success. */
  statuses: number[]
  /** What the answer always has. */
  fields: (keyof Body & string)[]
  /** The ones that this request can have, besides `commonCodes`. */
  errors: readonly Errors[]
  /** Which session the screen is using, from `getSession`. */
  entry?: string | null
  /** The one that the answer has to have too. */
  id?: string
  query?: Record<string, string | number | null>
  /** The one that was read, or `null` to create. */
  revision?: number | null
  body?: object
  /** The fields of the body that are a password or a code. */
  secrets?: string[]
  /** For whoever asks to give up. The server may still do it. */
  signal?: AbortSignal | undefined
}

/**
 * How long a person waits, in milliseconds. The server can take longer, and giving up here doesn't
 * stop it. To issue, that's safe, because the same draft can be asked again. A PDF that nobody waited
 * for can still have been the original.
 */
export const PATIENCE = 90_000

/** How long a file can take to get here, after the server made it. The server ends a slow one much sooner. */
const DOWNLOAD = 3 * 60 * 60_000

/** An address whose parameters can't change the rest of it. */
export function path(parts: TemplateStringsArray, ...parameters: string[]): string {
  // The browser takes these away, together with what comes before them, even if they are escaped.
  if (parameters.some((it) => ['', '.', '..'].includes(it))) throw new Error('not an identifier')
  return String.raw({ raw: parts }, ...parameters.map((it) => encodeURIComponent(it.toWellFormed())))
}

/** Half an emoji, which is what is left if something cuts one, isn't valid in the JSON of the server. */
function wellFormed(_: string, value: unknown): unknown {
  return typeof value === 'string' ? value.toWellFormed() : value
}

function isObject(content: unknown): content is Record<string, unknown> {
  return typeof content === 'object' && content !== null && !Array.isArray(content)
}

function isListOf(content: unknown, is: (item: unknown) => boolean): boolean {
  return Array.isArray(content) && content.every(is)
}

const isText = (content: unknown) => typeof content === 'string'
const isTextOrNull = (content: unknown) => content === null || isText(content)
const isNumberOrNull = (content: unknown) => content === null || typeof content === 'number'

function isFieldProblem(content: unknown): boolean {
  return (
    isObject(content) &&
    [content.code, content.pointer, content.detail].every(isText) &&
    [content.field, content.value].every(isTextOrNull) &&
    isNumberOrNull(content.line)
  )
}

/** A page of something in between, or of another program, never looks like this. */
function isProblem(content: unknown, status: number, errors: readonly Code[]): content is Problem {
  return (
    isObject(content) &&
    content.status === status &&
    [...errors, ...commonCodes].some((code) => code === content.code) &&
    isText(content.detail) &&
    isListOf(content.errors, isFieldProblem) &&
    isListOf(content.to_confirm, isText) &&
    isNumberOrNull(content.retry_after) &&
    isTextOrNull(content.support_id)
  )
}

/** The same as the server says about a field, for what can't be sent. */
function refuse(field: string): Problem {
  const errors = invalidCharacters.errors.map((it) => ({ ...it, field, pointer: `/${field}` }))
  return { ...invalidCharacters, errors }
}

/** What a success has, or `null` if it isn't one. `wait` gives it this long from now on. */
type Read<Body> = (
  response: Response,
  type: string | undefined,
  wait: (time: number) => void,
) => Promise<{ ok: true; body: Body } | { ok: false; problem: null; outdated: boolean } | null>

/** How far this machine is from the clock of the server, in milliseconds. Every answer has its date, to the second. */
let ahead: number | null = null
/** Seconds since 1970, as the server counts them. This machine may be wrong, and a document has the day of the server. `null` until it says so. */
export const serverNow = (): number | null => (ahead === null ? null : (Date.now() + ahead) / 1000)
/** An answer that took longer waited for this machine to wake up, and its date is of before that. */
const FRESH = 60_000
/** What to do with the date once the answer is known to be of the server. Something in between can answer for it, with another one. */
function timeOf(response: Response, sentAt: number): () => void {
  const now = Date.now()
  const date = Date.parse(response.headers.get('Date') ?? '')
  return () => {
    if (!Number.isNaN(date) && (ahead === null || now - sentAt < FRESH)) ahead = date - now
  }
}

/** What was asked to change something, and nobody knows if it did. */
const unanswered = new Set<string>()

async function ask<Body, Got, Errors extends Code>(
  request: Request<Body, Errors>,
  read: Read<Got>,
  /** It changes nothing, whatever the method. */
  isReading = request.method === 'GET' || request.address.endsWith('/check'),
): Promise<Answer<Got, Errors>> {
  const { method, address } = request
  if (isReading) return marked(await send(request, read), { isReading: true })
  const name = `${method} ${address}`
  const isRepeat = unanswered.has(name)
  const answer = await send(request, read)
  if (answer.ok) unanswered.delete(name)
  else if (!answer.problem || answer.problem.code === 'internal_error') unanswered.add(name)
  return isRepeat ? marked(answer, { isRepeat }) : answer
}

const marked = <Got, Errors extends Code>(answer: Answer<Got, Errors>, mark: { isReading: true } | { isRepeat: true }): Answer<Got, Errors> =>
  !answer.ok && answer.problem ? { ...answer, problem: { ...answer.problem, ...mark } } : answer

async function send<Body, Got, Errors extends Code>(
  request: Request<Body, Errors>,
  read: Read<Got>,
): Promise<Answer<Got, Errors>> {
  const { method, statuses, errors, entry, query, revision, body, signal } = request
  // Whoever chose a password would get another one, and never know which.
  const broken = Object.entries(body ?? {}).find(
    ([name, value]) => request.secrets?.includes(name) && !String(value).isWellFormed(),
  )
  if (broken) return { ok: false, problem: refuse(broken[0]) as AnyProblem<Errors> }

  const headers = new Headers()
  // The server checks that it's the one of the cookie.
  if (entry != null) headers.set('Open-Fatura-Entry', entry)
  if (revision === null) headers.set('If-None-Match', '*')
  else if (revision !== undefined) headers.set('If-Match', `"${revision}"`)
  // Without a body too, because the server only changes something if it's asked in JSON, which
  // another site can't do without permission.
  if (method !== 'GET') headers.set('Content-Type', 'application/json')

  const parameters = new URLSearchParams()
  for (const [name, value] of Object.entries(query ?? {})) {
    if (value !== null) parameters.set(name, String(value).toWellFormed())
  }
  const search = parameters.toString()

  const giveUp = new AbortController()
  const stop = () => giveUp.abort()
  let timer = setTimeout(stop, PATIENCE)
  const wait = (time: number) => {
    clearTimeout(timer)
    timer = setTimeout(stop, time)
  }
  if (signal?.aborted) stop()
  signal?.addEventListener('abort', stop)

  try {
    const sentAt = Date.now()
    const response = await fetch(search === '' ? request.address : `${request.address}?${search}`, {
      method,
      headers,
      body: body === undefined ? null : JSON.stringify(body, wellFormed),
      cache: 'no-store',
      signal: giveUp.signal,
    })
    const hearTime = timeOf(response, sentAt)
    const { status } = response
    const type = response.headers.get('Content-Type')?.split(';')[0]?.trim().toLowerCase()
    if (statuses.includes(status)) {
      const answer = await read(response, type, wait)
      if (answer?.ok) hearTime()
      return answer ?? NO_ANSWER
    }

    const content: unknown = JSON.parse(await response.text())
    if (type === 'application/problem+json' && isProblem(content, status, errors)) {
      hearTime()
      return { ok: false, problem: content as AnyProblem<Errors> }
    }
    return NO_ANSWER
  } catch {
    return NO_ANSWER
  } finally {
    clearTimeout(timer)
    signal?.removeEventListener('abort', stop)
  }
}

/** The type of the body goes first, and the rest comes from the request. */
export const call =
  <Body>() =>
  <const Errors extends Code = never>(request: Request<Body, Errors>): Promise<Answer<Body, Errors>> =>
    ask<Body, Body, Errors>(request, async (response, type) => {
      const { fields, id } = request
      const text = await response.text()
      if (response.status === 204) return { ok: true, body: null as Body }

      const content: unknown = JSON.parse(text)
      if (type !== 'application/json' || !isObject(content)) return null
      if (!fields.every((name) => Object.hasOwn(content, name))) {
        return { ok: false, problem: null, outdated: true }
      }
      const isTheSame = id === undefined || String(content.id).toLowerCase() === id.toLowerCase()
      return isTheSame ? { ok: true, body: content as Body } : null
    })

/** To save with this name, exactly as it came. */
export type Download = ExportedFile & { content: Blob }

/**
 * A file, which can be large. If it doesn't get here whole, it's as if there was no answer, and nothing is
 * left to save.
 */
export const download = <const Errors extends Code = never>(
  request: Request<ExportedFile, Errors>,
): Promise<Answer<Download, Errors>> =>
  ask<ExportedFile, Download, Errors>(request, async (response, type, wait) => {
    const place = response.headers.get('Content-Disposition') ?? ''
    const name = /^attachment; filename="([\w.-]+)"$/.exec(place)?.[1]
    if (type !== 'application/xml' || name === undefined) return null
    // Making it had the time of any other request. Now it only depends on the network.
    wait(DOWNLOAD)
    const content = await response.blob()
    // Not every browser gives an error if the connection ends before the length that was promised, and something
    // in between can change it. Half of the invoices would look like all of them.
    const end = await content.slice(-64).text()
    return end.trimEnd().endsWith('</AuditFile>') ? { ok: true, body: { file_name: name, content } } : null
  }, true)
