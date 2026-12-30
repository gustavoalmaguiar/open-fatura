// SPDX-License-Identifier: AGPL-3.0-or-later
// What call.ts does with each answer. There is no server yet, so `fetch` is made up.
import assert from 'node:assert/strict'
import { test, type TestContext } from 'node:test'
import { examples, problems } from './contract/examples.ts'
import { serverNow } from './call.ts'
import * as requests from './contract/requests.ts'

const [company, id] = examples.saveDraft.path.split('/').filter((it) => it.includes('-')) as [string, string]
const { entry } = examples.getSession.answer
const PROBLEM = 'application/problem+json'
const NO_ANSWER = { ok: false, problem: null, outdated: false }
const OUTDATED = { ok: false, problem: null, outdated: true }

/** Answers every request with this, and keeps what was asked. */
function server(t: TestContext, status: number, content: unknown, type = 'application/json') {
  const asked: { url: string; method: string; headers: Headers; body: unknown; signal: AbortSignal }[] = []
  t.mock.method(globalThis, 'fetch', async (url: string, options: RequestInit) => {
    const body = typeof options.body === 'string' ? JSON.parse(options.body) : null
    asked.push({ url, method: options.method!, headers: options.headers as Headers, body, signal: options.signal! })
    const text = typeof content === 'string' ? content : JSON.stringify(content)
    return new Response(status === 204 ? null : text, { status, headers: { 'Content-Type': type } })
  })
  return asked
}

test('saves a draft with the revision that was read', async (t) => {
  const { path, body, answer } = examples.saveDraft
  const asked = server(t, 200, answer)
  assert.deepEqual(await requests.saveDraft(entry, company, id, 3, body), { ok: true, body: answer })
  assert.equal(asked[0]!.url, path)
  assert.equal(asked[0]!.method, 'PUT')
  assert.equal(asked[0]!.headers.get('If-Match'), '"3"')
  assert.equal(asked[0]!.headers.get('If-None-Match'), null)
  assert.equal(asked[0]!.headers.get('Content-Type'), 'application/json')
  assert.deepEqual(asked[0]!.body, body)
})

test('says which session the screen is using', async (t) => {
  const asked = server(t, 200, examples.issueDraft.answer)
  await requests.issueDraft(entry, company, id, examples.issueDraft.body)
  // Whoever isn't signed in has none.
  await requests.redeemCode(company, examples.redeemCode.body)
  await requests.getSession(company)
  assert.deepEqual(asked.map((it) => it.headers.get('Open-Fatura-Entry')), [entry, null, null])
})

test('creates a draft only if there is none', async (t) => {
  const { body, answer } = examples.saveDraft
  const asked = server(t, 201, answer)
  assert.equal((await requests.saveDraft(entry, company, id, null, body)).ok, true)
  assert.equal(asked[0]!.headers.get('If-None-Match'), '*')
  assert.equal(asked[0]!.headers.get('If-Match'), null)
})

test('leaves out of the address what is not being looked for', async (t) => {
  const asked = server(t, 200, examples.listCustomers.answer)
  await requests.listCustomers(entry, company, { q: 'a&b=c', after: null, limit: 20 })
  await requests.listCustomers(entry, company, { q: null, after: null, limit: null })
  const address = `/app/companies/${company}/customers`
  assert.deepEqual(asked.map((it) => it.url), [`${address}?q=a%26b%3Dc&limit=20`, address])
})

test('a parameter never changes the rest of the address', async (t) => {
  const asked = server(t, 200, examples.getDraft.answer)
  await requests.getDraft(entry, company, '1/issue?x#y')
  assert.equal(asked[0]!.url, `/app/companies/${company}/drafts/1%2Fissue%3Fx%23y`)
  for (const id of ['', '.', '..']) assert.throws(() => requests.getDraft(entry, company, id))
  assert.equal(asked.length, 1)
})

test('only a 204 is a success without a body', async (t) => {
  server(t, 204, null)
  assert.deepEqual(await requests.signOut(entry, company), { ok: true, body: null })
  assert.deepEqual(await requests.getSession(company), NO_ANSWER)
  t.mock.restoreAll()
  for (const content of ['', 'null', '[]', '"ok"', '1', 'true', '<html>Sign in to the network</html>']) {
    server(t, 200, content)
    const issued = await requests.issueDraft(entry, company, id, examples.issueDraft.body)
    assert.deepEqual(issued, NO_ANSWER, content)
    t.mock.restoreAll()
  }
})

test('an answer without a field is for another version of this page', async (t) => {
  const { body, answer } = examples.issueDraft
  const { document_number: _, ...without } = answer
  // The last two are also what a network that wants a password could answer.
  for (const content of [without, {}, { status: 'ok' }]) {
    server(t, 200, content)
    assert.deepEqual(await requests.issueDraft(entry, company, id, body), OUTDATED)
    t.mock.restoreAll()
  }
  server(t, 200, answer, 'text/html')
  assert.deepEqual(await requests.issueDraft(entry, company, id, body), NO_ANSWER)
  t.mock.restoreAll()
  server(t, 200, answer, 'Application/JSON; charset=utf-8')
  assert.equal((await requests.issueDraft(entry, company, id, body)).ok, true)
})

test('a password or a code never changes in silence', async (t) => {
  const half = 'uma frase \ud83d'
  const asked = server(t, 200, examples.signIn.answer)
  for (const [field, asking] of [
    ['password', () => requests.signIn(company, { login: 'ana', password: half })],
    ['current', () => requests.changePassword(entry, company, { current: half, new: 'outra frase' })],
    ['new', () => requests.changePassword(entry, company, { current: 'uma frase', new: half })],
    ['code', () => requests.aboutCode(company, { code: half })],
    ['code', () => requests.redeemCode(company, { action: 'recover', code: half, password: 'uma frase' })],
    ['password', () => requests.redeemCode(company, { action: 'recover', code: 'abcd', password: half })],
  ] as const) {
    const answer = await asking()
    assert.ok(!answer.ok && answer.problem)
    assert.equal(answer.problem.code, 'invalid_fields')
    const [error, ...others] = answer.problem.errors
    assert.deepEqual([error!.code, error!.field, error!.pointer], ['invalid_characters', field, `/${field}`])
    assert.deepEqual(others, [])
    assert.ok(!JSON.stringify(answer).includes('uma frase'))
  }
  assert.equal(asked.length, 0)
  // A whole one goes as it is, and the name isn't a secret.
  await requests.signIn(company, { login: 'ana\ud83d', password: 'uma frase \u{1f600}' })
  assert.deepEqual(asked[0]!.body, { login: 'ana\ufffd', password: 'uma frase \u{1f600}' })
})

test('takes both uses of a code', async (t) => {
  const recovery = { for: 'recovery', login: 'ana' }
  server(t, 200, recovery)
  assert.deepEqual(await requests.aboutCode(company, { code: 'abcd' }), { ok: true, body: recovery })
})

test('the document is the one of the draft that was sent', async (t) => {
  const { body, answer } = examples.issueDraft
  server(t, 200, { ...answer, id: company })
  assert.deepEqual(await requests.issueDraft(entry, company, id, body), NO_ANSWER)
  t.mock.restoreAll()
  // The same identifier can be written in two ways.
  server(t, 200, answer)
  assert.equal((await requests.issueDraft(entry, company, id.toUpperCase(), body)).ok, true)
})

test('gives a problem as the server says it', async (t) => {
  const { invalid_draft, needs_confirmation, too_large, internal_error, try_again } = problems
  for (const type of [PROBLEM, `${PROBLEM}; charset=utf-8`]) {
    for (const problem of [invalid_draft, needs_confirmation, too_large, internal_error, try_again]) {
      server(t, problem.status, problem, type)
      // Each one about another draft: after a lost answer it says more, and that is tested below.
      const issued = await requests.issueDraft(entry, company, crypto.randomUUID(), examples.issueDraft.body)
      assert.deepEqual(issued, { ok: false, problem })
      t.mock.restoreAll()
    }
  }
})

test('a refusal says when it was only to read, and when the same thing was asked before without an answer', async (t) => {
  const { try_again: problem, internal_error, signed_out } = problems
  const one = crypto.randomUUID()
  const save = async (which = one) => {
    const { body } = examples.saveDraft
    return { answer: await requests.saveDraft(entry, company, which, 3, body) }
  }
  const markOf = async (asked: Promise<{ answer: { ok: boolean; problem?: object | null } }>) => {
    const { answer } = await asked
    return answer.ok || !answer.problem ? null : { isReading: 'isReading' in answer.problem, isRepeat: 'isRepeat' in answer.problem }
  }
  const [NONE, READING, REPEAT] = [{ isReading: false, isRepeat: false }, { isReading: true, isRepeat: false }, { isReading: false, isRepeat: true }]
  server(t, problem.status, problem, PROBLEM)
  assert.deepEqual(await markOf(save()), NONE)
  for (const read of [requests.getDraft, requests.checkDraft]) assert.deepEqual(await markOf(read(entry, company, one).then((answer) => ({ answer }))), READING)
  // Nobody asked twice for what was refused.
  assert.deepEqual(await markOf(save()), NONE)

  t.mock.restoreAll()
  t.mock.method(globalThis, 'fetch', async () => Promise.reject(new TypeError('the network went away')))
  await save()
  for (const refused of [problem, signed_out, problem]) {
    t.mock.restoreAll()
    server(t, refused.status, refused, PROBLEM)
    assert.deepEqual(await markOf(save()), REPEAT)
    assert.deepEqual(await markOf(save(crypto.randomUUID())), NONE)
  }
  // It has it now, so there is no doubt about the one before.
  t.mock.restoreAll()
  server(t, 200, { ...examples.saveDraft.answer, id: one })
  assert.equal((await save()).answer.ok, true)
  t.mock.restoreAll()
  server(t, problem.status, problem, PROBLEM)
  assert.deepEqual(await markOf(save()), NONE)

  // It may have been done, and the server doesn't know either.
  t.mock.restoreAll()
  server(t, 500, internal_error, PROBLEM)
  await save()
  t.mock.restoreAll()
  server(t, problem.status, problem, PROBLEM)
  assert.deepEqual(await markOf(save()), REPEAT)
})

test('a problem is whole, and one that the request can have', async (t) => {
  const { invalid_draft: problem, wrong_credentials } = problems
  const [error] = problem.errors
  for (const content of [
    wrong_credentials,
    { status: 422, code: 'invalid_draft' },
    { ...problem, detail: null },
    { ...problem, errors: null },
    { ...problem, errors: ['quantity'] },
    { ...problem, errors: [{ ...error, pointer: undefined }] },
    { ...problem, errors: [{ ...error, line: '2' }] },
    { ...problem, to_confirm: 'future_date' },
    { ...problem, retry_after: '5' },
    { ...problem, support_id: 7 },
  ]) {
    server(t, content.status, content, PROBLEM)
    const issued = await requests.issueDraft(entry, company, id, examples.issueDraft.body)
    assert.deepEqual(issued, NO_ANSWER, JSON.stringify(content))
    t.mock.restoreAll()
  }
})

test('half an emoji never spoils the rest', async (t) => {
  const half = '\ud83d'
  const asked = server(t, 200, examples.saveDraft.answer)
  const { body } = examples.saveDraft
  const [line] = body.lines
  const lines = [{ ...line!, description: `Livro ${half}` }, { ...line!, description: 'Livro \u{1f600}' }]
  await requests.saveDraft(entry, company, id, 3, { ...body, lines })
  const sent = asked[0]!.body as typeof body
  assert.deepEqual(sent.lines.map((it) => it.description), ['Livro \ufffd', 'Livro \u{1f600}'])
  await requests.listCustomers(entry, company, { q: half, after: null, limit: null })
  assert.match(asked[1]!.url, /\?q=%EF%BF%BD$/)
  await requests.getCustomer(entry, company, half)
  assert.match(asked[2]!.url, /%EF%BF%BD$/)
})

test('what is not from the server is never a problem to show', async (t) => {
  const { not_found: problem } = problems
  for (const [status, content, type] of [
    [502, '<html>Bad gateway</html>', 'text/html'],
    [500, '', PROBLEM],
    [404, 'null', PROBLEM],
    // It looks right, but nobody says that it's a problem.
    [404, problem, 'application/json'],
    // Another program, or a code from a newer version.
    [404, { ...problem, code: 'route_not_found' }, PROBLEM],
    [404, { message: 'Not found' }, PROBLEM],
    [500, problem, PROBLEM],
  ] as const) {
    server(t, status, content, type)
    assert.deepEqual(await requests.getSession(company), NO_ANSWER, `${status} ${type}`)
    t.mock.restoreAll()
  }
})

test('without an answer nobody knows what happened', async (t) => {
  t.mock.method(globalThis, 'fetch', async () => {
    throw new TypeError('fetch failed')
  })
  assert.deepEqual(await requests.getSession(company), NO_ANSWER)
})

/** The file of the server, with any other headers. */
function file(t: TestContext, content: BodyInit, headers: Record<string, string> = {}) {
  const { file_name } = examples.exportSaft.answer
  const usual = {
    'Content-Type': 'application/xml; charset=windows-1252',
    'Content-Disposition': `attachment; filename="${file_name}"`,
  }
  t.mock.method(globalThis, 'fetch', async () => new Response(content, { headers: { ...usual, ...headers } }))
}

test('a file comes with its name and not one byte changes', async (t) => {
  const { body, answer } = examples.exportSaft
  // In Windows-1252, which isn't valid as text in UTF-8.
  const bytes = new Uint8Array([0xe7, 0x80, ...new TextEncoder().encode('</AuditFile>\n')])
  file(t, bytes)
  const exported = await requests.exportSaft(entry, company, body)
  assert.ok(exported.ok)
  assert.equal(exported.body.file_name, answer.file_name)
  assert.deepEqual(new Uint8Array(await exported.body.content.arrayBuffer()), bytes)
})

test('what is not the file of the server is never saved', async (t) => {
  const { body } = examples.exportSaft
  const others: Record<string, string>[] = [
    { 'Content-Type': 'text/html' },
    { 'Content-Disposition': 'inline' },
    { 'Content-Disposition': 'attachment; filename="../a.xml"' },
  ]
  for (const headers of others) {
    file(t, '<html>Sign in to the network</html>', headers)
    assert.deepEqual(await requests.exportSaft(entry, company, body), NO_ANSWER)
    t.mock.restoreAll()
  }
  // The connection ended before the file did, and this browser didn't mind.
  file(t, '<AuditFile><Invoice>')
  assert.deepEqual(await requests.exportSaft(entry, company, body), NO_ANSWER)
  t.mock.restoreAll()
  server(t, 409, problems.nothing_to_export, PROBLEM)
  assert.deepEqual(await requests.exportSaft(entry, company, body), { ok: false, problem: { ...problems.nothing_to_export, isReading: true } })
})

test('a file has much longer than an answer, but not forever', async (t) => {
  t.mock.timers.enable({ apis: ['setTimeout'] })
  const { body } = examples.exportSaft
  const settle = () => new Promise(setImmediate)
  for (const [minutes, isWhole] of [[179, true], [181, false]] as const) {
    let end = () => {}
    let cut = (_: unknown) => {}
    const slow = new ReadableStream({
      start(controller) {
        end = () => {
          controller.enqueue(new TextEncoder().encode('</AuditFile>'))
          controller.close()
        }
        cut = (reason) => controller.error(reason)
      },
    })
    const { file_name } = examples.exportSaft.answer
    t.mock.method(globalThis, 'fetch', async (_: string, { signal }: RequestInit) => {
      signal!.addEventListener('abort', () => cut(signal!.reason))
      const headers = { 'Content-Type': 'application/xml', 'Content-Disposition': `attachment; filename="${file_name}"` }
      return new Response(slow, { headers })
    })
    const exporting = requests.exportSaft(entry, company, body)
    await settle()
    t.mock.timers.tick(minutes * 60_000)
    if (isWhole) end()
    assert.equal((await exporting).ok, isWhole, `${minutes}`)
    t.mock.restoreAll()
  }
})

/** Never answers. Ends only when the signal says so, as `fetch` does. */
function silence(t: TestContext) {
  t.mock.method(globalThis, 'fetch', (_: string, { signal }: RequestInit) => {
    return new Promise((_, reject) => {
      if (signal!.aborted) reject(signal!.reason)
      signal!.addEventListener('abort', () => reject(signal!.reason))
    })
  })
}

test('waits for a minute and a half', async (t) => {
  t.mock.timers.enable({ apis: ['setTimeout'] })
  silence(t)
  let issued: unknown
  requests.issueDraft(entry, company, id, examples.issueDraft.body).then((answer) => (issued = answer))
  t.mock.timers.tick(89_000)
  await new Promise(setImmediate)
  assert.equal(issued, undefined)
  t.mock.timers.tick(2_000)
  await new Promise(setImmediate)
  assert.deepEqual(issued, NO_ANSWER)
})

test('whoever asks can give up, before or after', async (t) => {
  silence(t)
  const query = { q: 'a', after: null, limit: null }
  const asking = new AbortController()
  const list = requests.listCustomers(entry, company, query, asking.signal)
  asking.abort()
  assert.deepEqual(await list, NO_ANSWER)
  assert.deepEqual(await requests.listCustomers(entry, company, query, asking.signal), NO_ANSWER)
})

// docs/contrato.md says which browsers this has to work in. They don't have these two.
test('works in the oldest browser that we support', async (t) => {
  t.mock.getter(URLSearchParams.prototype, 'size', () => undefined)
  t.mock.method(AbortSignal, 'any', () => assert.fail('AbortSignal.any'))
  const asked = server(t, 200, examples.listCustomers.answer)
  const query = { q: 'a', after: null, limit: null }
  const listed = await requests.listCustomers(entry, company, query, new AbortController().signal)
  assert.equal(listed.ok, true)
  assert.match(asked[0]!.url, /\?q=a$/)
})

test('finds the receipts of a document', async (t) => {
  const asked = server(t, 200, examples.listReceipts.answer)
  await requests.listReceipts(entry, company, { customer_id: null, document_id: id, after: null, limit: null })
  assert.equal(asked[0]!.url, `/app/companies/${company}/receipts?document_id=${id}`)
})

test('says what time it is for the server, and only the server says it', async (t) => {
  const answers = (status: number, content: unknown, type: string, date: string | null) =>
    t.mock.method(globalThis, 'fetch', async () => new Response(JSON.stringify(content), { status, headers: { 'Content-Type': type, ...(date && { Date: date }) } }))
  const is = (year: number) => assert.equal(new Date((serverNow() ?? assert.fail('nobody said it')) * 1000).getUTCFullYear(), year)
  const { answer } = examples.getSession
  answers(200, answer, 'application/json', 'Fri, 01 Jan 2027 00:00:05 GMT')
  await requests.getSession(company)
  assert.ok(Math.abs((serverNow() ?? 0) - Date.UTC(2027, 0, 1, 0, 0, 5) / 1000) < 1)
  // Without a date it says nothing, and neither does something in between, whatever it sends.
  answers(200, answer, 'application/json', null)
  await requests.getSession(company)
  for (const [status, content, type] of [[502, 'Bad gateway', 'text/html'], [200, {}, 'application/json'], [401, { status: 401 }, PROBLEM]] as const) {
    answers(status, content, type, 'Mon, 04 Mar 2024 10:00:00 GMT')
    await requests.getSession(company)
    is(2027)
  }
  // A refusal that is of the server counts as much as any other answer.
  answers(401, problems.signed_out, PROBLEM, 'Sat, 01 Jan 2028 10:00:00 GMT')
  await requests.getSession(company)
  is(2028)
})

test('an answer that waited for this machine to wake up says nothing of what time it is', async (t) => {
  let now = Date.UTC(2026, 11, 31, 23, 59)
  t.mock.method(Date, 'now', () => now)
  const answers = (sleep: number, date: number) =>
    t.mock.method(globalThis, 'fetch', async () => {
      now += sleep
      return new Response(JSON.stringify(examples.getSession.answer), { headers: { 'Content-Type': 'application/json', Date: new Date(date).toUTCString() } })
    })
  answers(0, now)
  await requests.getSession(company)
  answers(600_000, now)
  await requests.getSession(company)
  assert.equal(new Date((serverNow() ?? 0) * 1000).toISOString(), '2027-01-01T00:09:00.000Z')
})
