// SPDX-License-Identifier: AGPL-3.0-or-later
// The saver against a made up server, which refuses and repeats as docs/contrato.md says.
import assert from 'node:assert/strict'
import { test, type TestContext } from 'node:test'
import { examples, problems } from '../contract/examples.ts'
import type { Code, Draft, Problem, SaveDraft } from '../contract/types.ts'
import { contentOf, emptyDraft, isSameContent, newKey, repeated, whose, writtenFrom, type Line, type Written } from './content.ts'
import { newWay, paidOf, type Received } from './received.ts'
import { Saver, type Requests } from './saver.ts'

const example = examples.getDraft.answer as Draft
const [firstLine] = writtenFrom(example).lines as [Line]
const refusal = (code: Code) => ({ ok: false, problem: problems[code] as Problem }) as const
const LOST = { ok: false, problem: null, outdated: false } as const
const OUTDATED = { ok: false, problem: null, outdated: true } as const

type Trick = 'lose the answer' | 'lose the request' | 'outdated' | Code

/** Keeps one draft. `tricks` is what goes wrong in the next requests to save. */
class Server implements Requests {
  draft: Draft | null
  gone: 'draft_deleted' | 'draft_issued' | null = null
  tricks: Trick[] = []
  sent: SaveDraft[] = []

  constructor(draft: Draft | null) {
    this.draft = draft
  }

  /** What the server would give back for this content. */
  put(content: SaveDraft, by = 'ana'): Draft {
    const lines = content.lines.map((line) => {
      const { product_id, ...rest } = line
      const product = product_id === null ? null : { ...example.lines[0]!.product!, id: product_id }
      return { ...example.lines[0]!, ...rest, product }
    })
    const id = typeof content.customer === 'object' ? content.customer.record : null
    this.draft = {
      ...example,
      revision: (this.draft?.revision ?? 0) + 1,
      changed_by: { kind: 'person', name: by },
      series_id: content.series_id,
      date: content.date,
      customer: id === null ? null : this.draft?.customer?.id === id ? this.draft.customer : { ...example.customer!, id },
      customer_missing: content.customer === 'missing',
      lines,
      payments: content.payments,
      withholdings: content.withholdings,
      waives_withholding: content.waives_withholding,
    }
    return this.draft
  }

  save = async (revision: number | null, content: SaveDraft) => {
    this.sent.push(content)
    const trick = this.tricks.shift()
    if (trick === 'lose the request') return LOST
    if (trick === 'outdated') return OUTDATED
    if (trick && trick !== 'lose the answer') return refusal(trick)
    const answer = this.#save(revision, content)
    return trick === 'lose the answer' ? LOST : answer
  }

  #save(revision: number | null, content: SaveDraft) {
    if (this.gone) return refusal(this.gone)
    const there = this.draft
    if (there && !isSameContent(contentOf(writtenFrom(there)), content)) {
      if (there.revision !== revision) return refusal('changed_meanwhile')
      this.put(content)
    } else if (!there) this.put(content)
    const { id, revision: now, changed_at } = this.draft!
    return { ok: true, body: { id, revision: now, changed_at } } as const
  }

  read = async () => {
    if (this.gone) return refusal(this.gone)
    return this.draft ? ({ ok: true, body: this.draft } as const) : refusal('not_found')
  }
}

const start = () => {
  const server = new Server(structuredClone(example))
  const saver = new Saver(server, server.draft!)
  return { server, saver }
}
const withPrice = (written: Written, price: string): Written => ({
  ...written,
  lines: written.lines.map((line, i) => (i === 0 ? { ...line, price } : line)),
})
const prices = (draft: Draft | null) => draft!.lines.map((it) => it.unit_price)

test('reads and sends the same thing', () => {
  const content = contentOf(writtenFrom(example))
  assert.deepEqual(content, {
    ...examples.saveDraft.body,
    // What the person saw, and not "the one of the product".
    lines: [{ ...content.lines[0], description: 'Hora de consultoria' }, content.lines[1]],
  })
  assert.equal(content.lines[1]!.unit_price, '19.905')
  assert.equal(content.lines[1]!.discount_percent, '10')
  assert.equal(content.lines[1]!.tax_point_date, '2026-12-20')
})

test('a number that nobody understands goes as nothing, and stays in the field', async () => {
  const { server, saver } = start()
  saver.write(withPrice(saver.state.written, 'quarenta'))
  await saver.flush()
  assert.equal(server.draft!.lines[0]!.unit_price, null)
  assert.equal(saver.state.written.lines[0]!.price, 'quarenta')
})

test('repeating a line leaves out the reason for not having VAT, and the day', () => {
  const line = { ...examples.getDocument.answer.lines[0]!, vat_category: 'ISE', vat_percent: '0', exemption_code: 'M07' } as const
  const again = repeated(line, 'Hora de consultoria, dezembro')
  assert.equal(again.exemption_code, null)
  assert.equal(again.tax_point_date, null)
  assert.deepEqual([again.quantity, again.price, again.product!.description], ['1', '45,00', 'Hora de consultoria'])
})

test('a new draft only exists after someone writes something', async () => {
  const server = new Server(null)
  const saver = new Saver(server, emptyDraft('a'))
  await saver.flush()
  assert.equal(server.sent.length, 0)
  saver.write({ ...saver.state.written, customer: { is: 'final_consumer' } })
  assert.equal(saver.state.saving.is, 'saving')
  await saver.flush()
  assert.equal(server.draft!.revision, 1)
  assert.deepEqual([saver.state.revision, saver.state.saving.is], [1, 'saved'])
})

test('waits for the person to stop, and saves once', async (t) => {
  t.mock.timers.enable({ apis: ['setTimeout'] })
  const { server, saver } = start()
  for (const price of ['4', '40', '40,5']) {
    saver.write(withPrice(saver.state.written, price))
    t.mock.timers.tick(300)
  }
  assert.equal(server.sent.length, 0)
  t.mock.timers.tick(600)
  await saver.flush()
  assert.deepEqual(server.sent.map((it) => it.lines[0]!.unit_price), ['40.5'])
})

test('what is written while it saves goes in the next request', async () => {
  const { server, saver } = start()
  saver.write(withPrice(saver.state.written, '41'))
  const saving = saver.flush()
  saver.write(withPrice(saver.state.written, '42'))
  await saving
  assert.deepEqual(server.sent.map((it) => it.lines[0]!.unit_price), ['41', '42'])
  assert.equal(server.draft!.revision, example.revision + 2)
  assert.equal(saver.state.saving.is, 'saved')
})

test('a lost answer never asks anything, even if the person went on writing', async () => {
  for (const trick of ['lose the answer', 'lose the request', 'internal_error', 'try_again', 'second_copy_stopped'] as const) {
    const { server, saver } = start()
    server.tricks = [trick]
    saver.write(withPrice(saver.state.written, '41'))
    await saver.flush()
    assert.equal(saver.state.saving.is, 'waiting', trick)
    saver.write(withPrice(saver.state.written, '42'))
    await saver.retry()
    assert.equal(saver.state.saving.is, 'saved', trick)
    assert.equal(saver.state.joinedFrom, null)
    assert.equal(prices(server.draft)[0], '42')
  }
})

test('two lost answers in a row, with other things written in between', async () => {
  const { server, saver } = start()
  server.tricks = ['lose the answer', 'lose the answer']
  saver.write(withPrice(saver.state.written, '41'))
  await saver.flush()
  saver.write(withPrice(saver.state.written, '42'))
  // It gets a 412 that nobody sees, because the draft there is the one of the first request.
  await saver.retry()
  await saver.retry()
  assert.equal(saver.state.saving.is, 'saved')
  assert.equal(prices(server.draft)[0], '42')
})

test('going back after a lost answer still has to reach the server', async () => {
  for (const trick of ['lose the answer', 'lose the request'] as const) {
    const server = new Server(example)
    server.tricks = [trick]
    const saver = new Saver(server, example)
    const start = saver.state.written
    saver.write({ ...start, date: '2026-12-31' })
    await saver.flush()
    // On the screen it's again what the page read, but the server may have the other one.
    saver.write({ ...saver.state.written, date: start.date })
    assert.deepEqual([saver.state.saving.is, saver.isDirty], ['saving', true])
    await saver.flush()
    assert.deepEqual([server.draft?.date, saver.state.saving.is, saver.isDirty], [start.date, 'saved', false])
    assert.equal(saver.state.joinedFrom, null)
  }
})

test('what is corrected while the server refuses goes by itself', async () => {
  let answer = (_: Awaited<ReturnType<Requests['save']>>) => {}
  const sent: (string | null)[] = []
  const saver = new Saver(
    { save: (_, { date }) => (sent.push(date), new Promise((resolve) => (answer = resolve))), read: async () => LOST },
    example,
  )
  const start = saver.state.written
  saver.write({ ...start, date: '2026-12-31' })
  const flushed = saver.flush()
  saver.write({ ...saver.state.written, date: '2026-12-30' })
  answer(refusal('invalid_fields'))
  await new Promise(setImmediate)
  assert.deepEqual(sent, ['2026-12-31', '2026-12-30'])
  answer({ ok: true, body: { revision: 9, changed_at: 1 } })
  await flushed
  assert.equal(saver.state.saving.is, 'saved')
})

test('tries again by itself, and each time it waits longer', async (t) => {
  t.mock.timers.enable({ apis: ['setTimeout'] })
  const { server, saver } = start()
  server.tricks = ['lose the request', 'lose the request']
  const turn = async (time: number) => {
    t.mock.timers.tick(time)
    for (let i = 0; i < 10; i += 1) await null
  }
  saver.write(withPrice(saver.state.written, '41'))
  await turn(600)
  await turn(1_999)
  assert.equal(server.sent.length, 1)
  await turn(1)
  assert.equal(server.sent.length, 2)
  await turn(4_999)
  assert.equal(server.sent.length, 2)
  await turn(1)
  assert.equal(prices(server.draft)[0], '41')
  assert.equal(saver.state.saving.is, 'saved')
})

test('joins what two people changed in different places', async () => {
  const { server, saver } = start()
  server.put({ ...contentOf(saver.state.written), date: '2026-12-30' }, 'rui')
  saver.write(withPrice(saver.state.written, '41'))
  await saver.flush()
  assert.equal(saver.state.saving.is, 'saved')
  assert.equal(server.draft!.date, '2026-12-30')
  assert.equal(prices(server.draft)[0], '41')
  assert.deepEqual(saver.state.joinedFrom?.fields, ['date'])
  assert.equal(saver.state.joinedFrom?.draft.changed_by?.name, 'rui')
})

test('never loses what was already received, even if these screens don\'t show it', async () => {
  const paid = {
    payments: [{ mechanism: 'TB', amount: '60', date: null }, { mechanism: null, amount: null, date: '2026-12-30' }],
    withholdings: [{ kind: 'IRS', description: 'Artigo 101.º', amount: '23' }],
    waives_withholding: true,
  } as const satisfies Partial<SaveDraft>
  const received = (draft: Draft | null) => {
    const { payments, withholdings, waives_withholding } = draft!
    return { payments, withholdings, waives_withholding }
  }
  // Someone else wrote it while this page was open.
  const { server, saver } = start()
  server.put({ ...contentOf(saver.state.written), ...paid }, 'rui')
  saver.write(withPrice(saver.state.written, '41'))
  await saver.flush()
  assert.equal(saver.state.saving.is, 'saved')
  assert.equal(prices(server.draft)[0], '41')
  assert.deepEqual(received(server.draft), paid)
  // And it stays the next time.
  saver.write(withPrice(saver.state.written, '42'))
  await saver.flush()
  assert.deepEqual(received(server.draft), paid)
})

test('someone else\'s payments aren\'t an answer that got lost', async () => {
  const { server, saver } = start()
  server.tricks.push('lose the request')
  saver.write(withPrice(saver.state.written, '41'))
  await saver.flush()
  // The same lines as the request that got lost, with something that came in.
  const payments = [{ mechanism: 'NU', amount: null, date: null }] as const satisfies SaveDraft['payments']
  server.put({ ...server.sent[0]!, payments }, 'rui')
  await saver.flush()
  saver.write({ ...saver.state.written, date: '2026-12-30' })
  await saver.flush()
  assert.equal(server.draft!.date, '2026-12-30')
  assert.equal(prices(server.draft)[0], '41.00')
  assert.deepEqual(server.draft!.payments, payments)
})

test('asks only about what both changed, and keeps the rest', async () => {
  for (const mine of [true, false]) {
    const { server, saver } = start()
    const theirs = contentOf(withPrice(saver.state.written, '99'))
    server.put({ ...theirs, date: '2026-12-30' }, 'rui')
    saver.write(withPrice(saver.state.written, '41'))
    await saver.flush()
    const { saving } = saver.state
    assert.ok(saving.is === 'conflict')
    assert.deepEqual(saving.fields, ['lines'])
    // What they go on writing isn't lost, and isn't sent.
    saver.write(withPrice(saver.state.written, '43'))
    assert.equal(server.sent.length, 1)
    await saver.choose({ lines: mine ? 'mine' : 'theirs' })
    assert.equal(saver.state.saving.is, 'saved')
    assert.equal(prices(server.draft)[0], mine ? '43' : '99')
    assert.equal(server.draft!.date, '2026-12-30')
  }
})

test('a third person in the middle of a choice is not erased', async () => {
  const { server, saver } = start()
  server.put(contentOf(withPrice(saver.state.written, '99')), 'rui')
  saver.write(withPrice(saver.state.written, '41'))
  await saver.flush()
  server.put(contentOf(withPrice(saver.state.written, '77')), 'eva')
  await saver.choose({ lines: 'mine' })
  const { saving } = saver.state
  assert.ok(saving.is === 'conflict')
  assert.equal(saving.theirs.changed_by?.name, 'eva')
  assert.equal(prices(server.draft)[0], '77')
})

test('decides field by field', () => {
  const read = contentOf(writtenFrom(example))
  const other = { ...read, date: '2026-12-30' }
  assert.equal(whose(read, read, other).date, 'theirs')
  assert.equal(whose(read, other, read).date, 'mine')
  assert.equal(whose(read, other, { ...read, date: '2026-12-31' }).date, 'both')
  // The same thing said by both isn't a question.
  assert.equal(whose(read, other, other).date, 'theirs')
  const [line, ...lines] = read.lines
  const sameNumber = { ...read, lines: [{ ...line!, unit_price: '45' }, ...lines] }
  assert.ok(isSameContent(read, sameNumber))
})

test('stops when there is nothing to save to, with what was written', async () => {
  for (const gone of ['draft_deleted', 'draft_issued'] as const) {
    const { server, saver } = start()
    server.gone = gone
    saver.write(withPrice(saver.state.written, '41'))
    await saver.flush()
    const { saving, written } = saver.state
    assert.ok(saving.is === 'refused')
    assert.equal(saving.problem.code, gone)
    assert.equal(written.lines[0]!.price, '41')
  }
})

test('an old page saves nothing more', async () => {
  const { server, saver } = start()
  server.tricks = ['outdated']
  saver.write(withPrice(saver.state.written, '41'))
  await saver.flush()
  saver.write(withPrice(saver.state.written, '42'))
  await saver.flush()
  assert.equal(saver.state.saving.is, 'outdated')
  assert.equal(server.sent.length, 1)
})

test('sees what changed while nobody was looking, but never over what is being written', async () => {
  const { server, saver } = start()
  server.put(contentOf(withPrice(saver.state.written, '99')), 'rui')
  await saver.refresh()
  assert.equal(saver.state.written.lines[0]!.price, '99,00')
  assert.deepEqual(saver.state.joinedFrom?.fields, ['lines'])

  server.put(contentOf(withPrice(saver.state.written, '77')), 'rui')
  const refreshing = saver.refresh()
  saver.write({ ...saver.state.written, lines: [...saver.state.written.lines, { ...firstLine, key: newKey() }] })
  await refreshing
  assert.equal(saver.state.written.lines.length, 3)
  await saver.flush()
  assert.equal(saver.state.saving.is, 'conflict')
})

test('a reading that arrives late never brings back what was there before', async () => {
  const server = new Server(example)
  let arrive = () => {}
  const late: Requests['read'] = () => new Promise((resolve) => (arrive = () => resolve({ ok: true, body: example })))
  const saver = new Saver({ save: server.save, read: late }, example)
  const reading = saver.refresh()
  saver.write({ ...saver.state.written, date: '2026-12-31' })
  await saver.flush()
  arrive()
  await reading
  assert.deepEqual([saver.state.written.date, saver.state.revision], ['2026-12-31', server.draft?.revision])
})

test('a customer record that was corrected shows, without being a change of the draft', async () => {
  const { server, saver } = start()
  server.draft = { ...server.draft!, customer: { ...example.customer!, address: 'Rua Nova, 2' } }
  await saver.refresh()
  const { customer } = saver.state.written
  assert.ok(customer.is === 'record' && customer.customer.address === 'Rua Nova, 2')
  assert.equal(saver.isDirty, false)
  assert.equal(saver.state.joinedFrom, null)
})

const living = ({ state: { written } }: Saver) => (written.customer.is === 'record' ? written.customer.customer.address : null)

test('a record that changed while something was being saved is read right after', async () => {
  for (const goesBack of [false, true]) {
    const { server, saver } = start()
    const before = saver.state.written
    saver.write(withPrice(before, '41'))
    server.draft = { ...server.draft!, customer: { ...example.customer!, address: 'Rua Nova, 2' } }
    await saver.refresh()
    assert.equal(living(saver), example.customer!.address)
    if (goesBack) saver.write(before)
    else await saver.flush()
    await new Promise((resolve) => setTimeout(resolve, 5))
    assert.equal(living(saver), 'Rua Nova, 2')
  }
})

test('a reading from before the record changed never takes the place of the next one', async () => {
  const answers: (() => void)[] = []
  const read: Requests['read'] = () => {
    const address = `Rua ${answers.length + 1}`
    return new Promise((resolve) => answers.push(() => resolve({ ok: true, body: { ...example, customer: { ...example.customer!, address } } })))
  }
  const saver = new Saver({ save: new Server(example).save, read }, example)
  const seen = new Set<string | null>()
  saver.subscribe(() => seen.add(living(saver)))
  const reading = saver.refresh()
  void saver.refresh()
  answers[0]!()
  await new Promise((resolve) => setTimeout(resolve, 5))
  answers[1]!()
  await reading
  assert.deepEqual([[...seen], answers.length], [['Rua 2'], 2])
})

/** Its record changes when `address` does, and each reading only ends when somebody says so. */
function slowly(t: TestContext) {
  t.mock.timers.enable({ apis: ['setTimeout'] })
  const server = new Server(example)
  const state = { address: 'Rua Velha, 1', fails: false, asked: 0, answers: [] as (() => void)[] }
  const read: Requests['read'] = () => {
    state.asked += 1
    // As it is now, and not as it is when it arrives.
    const body = { ...server.draft!, customer: { ...example.customer!, address: state.address } }
    return new Promise((resolve) => state.answers.push(() => resolve(state.fails ? LOST : { ok: true, body })))
  }
  const saver = new Saver({ save: server.save, read }, example)
  /** Whatever was waiting for an answer goes on. */
  const goes = async () => {
    for (let i = 0; i < 20; i += 1) await Promise.resolve()
  }
  return { state, saver, goes, arrives: async () => { state.answers.shift()?.(); await goes() }, waits: async (time: number) => { t.mock.timers.tick(time); await goes() } }
}

test('a reading that was thrown away, because something was saved meanwhile, is asked for again', async (t) => {
  const { state, saver, arrives, waits } = slowly(t)
  state.address = 'Rua Nova, 2'
  void saver.refresh()
  saver.write(withPrice(saver.state.written, '41'))
  await saver.flush()
  await arrives()
  assert.deepEqual([living(saver), state.asked], [example.customer!.address, 1])
  await waits(2_000)
  await arrives()
  assert.deepEqual([living(saver), saver.state.written.lines[0]!.price, state.asked], ['Rua Nova, 2', '41', 2])
  await waits(60_000)
  assert.equal(state.asked, 2)
})

test('whoever never stops writing is not followed by a reading each time that it saves', async (t) => {
  const { state, saver, arrives, waits } = slowly(t)
  state.address = 'Rua Nova, 2'
  void saver.refresh()
  // Two minutes, with something saved every second, and each reading only ending after the next one.
  for (let second = 0; second < 120; second += 1) {
    saver.write(withPrice(saver.state.written, `${second + 1}`))
    await saver.flush()
    await arrives()
    await waits(1_000)
  }
  assert.ok(state.asked > 4 && state.asked <= 12, `${state.asked}`)
  assert.equal(living(saver), example.customer!.address)
  // Once they stop, the page has it.
  for (let i = 0; i < 2; i += 1) {
    await arrives()
    await waits(15_000)
  }
  await arrives()
  assert.equal(living(saver), 'Rua Nova, 2')
})

test('a reading that fails is tried again a few times, and then waits for someone', async (t) => {
  const { state, saver, arrives, waits } = slowly(t)
  state.address = 'Rua Nova, 2'
  state.fails = true
  void saver.refresh()
  await arrives()
  for (const pause of [2_000, 5_000, 15_000, 60_000, 60_000]) {
    await waits(pause)
    await arrives()
  }
  assert.deepEqual([state.asked, living(saver), saver.state.saving.is], [4, example.customer!.address, 'saved'])
  // They come back to the page, and it's as in the beginning: one that fails is tried again.
  void saver.refresh()
  await arrives()
  state.fails = false
  await waits(2_000)
  await arrives()
  assert.equal(living(saver), 'Rua Nova, 2')
})

test('the same amount written in another way is not another answer', () => {
  const of = (amount: string | null) => ({ payments: [{ mechanism: 'NU', amount, date: null }], withholdings: [], waives_withholding: false }) as const
  const read = contentOf(writtenFrom(example))
  assert.ok(isSameContent({ ...read, ...of('60') }, { ...read, ...of('60.00') }))
  assert.ok(!isSameContent({ ...read, ...of('60') }, { ...read, ...of('61') }))
  assert.ok(!isSameContent({ ...read, ...of('60') }, { ...read, ...of(null) }))
})

test('what two people say of how it was paid is never replaced in silence', async () => {
  const paidIn = (how: 'NU' | 'CD'): Received => ({ is: 'all', ways: [newWay(how)], withheld: null, alsoWaived: false, kept: [] })
  const all = {
    nothing: null, 'not yet': { is: 'not_yet' }, part: { is: 'part', amount: '50' }, cash: paidIn('NU'), card: paidIn('CD'),
    // Someone chose another series, and an invoice has nothing else to say of it.
    'other series': null,
  } satisfies Record<string, Received | null>
  type Said = keyof typeof all
  const says = (written: Written, said: Said): Written => {
    const received = all[said]
    const { paid, wrong } = paidOf(received, { today: '2026-12-30' as never, company: { nif: '599999993' } })
    const series_id = received?.is === 'all' ? 'receipts' : said === 'other series' ? 'other' : 'invoices'
    return { ...written, series_id, paid, received, wrongReceived: wrong }
  }
  const nameOf = ({ received }: Written) => (received?.is !== 'all' ? (received?.is ?? null) : received.ways.map((it) => it.how).join())
  // What this person read, what they say, and what comes of what somebody else saved meanwhile.
  type Comes = 'mine' | 'theirs' | 'ask'
  const theirs = ['nothing', 'cash', 'card', 'other series'] as const
  const table: [Said, Said, [Comes, Comes, Comes, Comes]][] = [
    ['nothing', 'nothing', ['mine', 'theirs', 'theirs', 'theirs']],
    ['nothing', 'not yet', ['mine', 'ask', 'ask', 'mine']],
    ['nothing', 'part', ['mine', 'ask', 'ask', 'mine']],
    ['nothing', 'cash', ['mine', 'mine', 'ask', 'ask']],
    ['cash', 'cash', ['theirs', 'mine', 'theirs', 'theirs']],
    ['cash', 'not yet', ['mine', 'mine', 'ask', 'ask']],
    ['cash', 'part', ['mine', 'mine', 'ask', 'ask']],
    ['cash', 'card', ['ask', 'mine', 'mine', 'ask']],
  ]
  const meets = async (read: Said, mine: Said, other: Said) => {
    const server = new Server(null)
    server.put(contentOf(says(writtenFrom(example), read)))
    const saver = new Saver(server, server.draft!)
    server.put(contentOf(says(writtenFrom(example), other)), 'rui')
    if (mine !== read) saver.write(says(saver.state.written, mine))
    // As the page does before it reviews. Coming back to it does the second one alone.
    await saver.flush()
    await saver.refresh()
    await saver.retry()
    return { server, saver }
  }
  for (const [read, mine, comes] of table) {
    for (const [i, other] of theirs.entries()) {
      const name = `read ${read}, says ${mine}, somebody else saved ${other}`
      const expected = comes[i] as Comes
      const nameOfMine = nameOf(says(writtenFrom(example), mine))
      const nameOfTheirs = nameOf(says(writtenFrom(example), other))
      const { server, saver } = await meets(read, mine, other)
      if (expected !== 'ask') {
        assert.equal(saver.state.saving.is, 'saved', name)
        assert.equal(nameOf(saver.state.written), expected === 'mine' ? nameOfMine : nameOfTheirs, name)
        assert.ok(isSameContent(contentOf(saver.state.written), contentOf(writtenFrom(server.draft!))), name)
        continue
      }
      for (const choice of ['mine', 'theirs'] as const) {
        const { server, saver } = await meets(read, mine, other)
        const { saving } = saver.state
        assert.ok(saving.is === 'conflict' && saving.fields.join() === 'series_id', `${name}: ${saving.is}`)
        assert.equal(nameOf(saver.state.written), nameOfMine, name)
        await saver.choose({ series_id: choice })
        assert.equal(saver.state.saving.is, 'saved', name)
        assert.equal(nameOf(saver.state.written), choice === 'mine' ? nameOfMine : nameOfTheirs, `${name}, chooses ${choice}`)
        assert.ok(isSameContent(contentOf(saver.state.written), contentOf(writtenFrom(server.draft!))), name)
      }
    }
  }
})
