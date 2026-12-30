// SPDX-License-Identifier: AGPL-3.0-or-later
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { examples, problems } from '../contract/examples.ts'
import type { Session } from '../contract/types.ts'
import type { Answer } from '../call.ts'
import { Keeper, type Asks, type Pending } from './keeper.ts'
import { changePassword, redeemCode } from './lost.ts'

const ana: Session = { ...(examples.signIn.answer as Session), entry: 'ana-1' }
/** The same person, after signing in again. */
const anaAgain: Session = { ...ana, entry: 'ana-2' }
const rui: Session = { ...ana, login: 'rui', entry: 'rui-1' }
const ok = <Body>(body: Body) => ({ ok: true, body }) as const
const no = <C extends keyof typeof problems>(code: C) => ({ ok: false, problem: { ...problems[code], code } }) as const
const LOST = { ok: false, problem: null, outdated: false } as const
/** What the screen does before someone else goes on. */
const startsAgain = () => {}
const settle = () => new Promise(setImmediate)

type Visited = Awaited<ReturnType<Asks['visit']>>

async function signedIn() {
  let answer: Answer<Session, 'signed_out'> = ok(ana)
  let visited: Visited = no('signed_out')
  const visits: string[] = []
  const keeper = new Keeper({ session: async () => answer, visit: async (entry) => (visits.push(entry), visited) }, async () => {})
  await keeper.open()
  /** What the session says, and what everything else says to that entry. */
  const say = (it: typeof answer, other: Visited = no('signed_out')) => ([answer, visited] = [it, other])
  return { keeper, person: keeper.person(), say, visits }
}

/** They were removed: only reading the session says that there is none. */
const GONE = [no('signed_out'), no('not_found')] as const

/** A request that answers these in order, and remembers with which entry it was asked. */
function request<A>(...answers: A[]) {
  const entries: string[] = []
  const ask = async (entry: string) => (entries.push(entry), answers.length > 1 ? answers.shift()! : answers[0]!)
  return Object.assign(ask, { entries })
}

test('says who is signed in, or that nobody knows', async () => {
  assert.equal((await signedIn()).keeper.state.is, 'signed_in')
  for (const [answer, is] of [[no('signed_out'), 'signed_out'], [LOST, 'silent'], [no('try_again'), 'silent']] as const) {
    const keeper = new Keeper({ session: async () => answer, visit: async () => LOST })
    await keeper.open()
    assert.equal(keeper.state.is, is)
  }
})

test('a session that ends in the middle waits for the same person, and asks again as they are now', async () => {
  const { keeper, person } = await signedIn()
  const [one, two] = [request(no('signed_out'), ok(1)), request(no('signed_out'), ok(2))]
  const both = Promise.all([person.ask(one), person.ask(two)])
  await settle()
  assert.equal(keeper.state.is, 'ended')
  // What is asked while they are away doesn't go out either.
  const later = request(ok(3))
  const third = person.ask(later)
  await settle()
  assert.deepEqual(later.entries, [])
  keeper.signedIn(anaAgain)
  assert.deepEqual([...(await both), await third], [ok(1), ok(2), ok(3)])
  assert.deepEqual([one.entries, two.entries, later.entries], [['ana-1', 'ana-2'], ['ana-1', 'ana-2'], ['ana-2']])
})

test('a refusal from before signing in does not ask to sign in again', async () => {
  const { keeper, person } = await signedIn()
  let refuse = (_: Answer<number, 'signed_out'>) => {}
  const slow = new Promise<Answer<number, 'signed_out'>>((resolve) => (refuse = resolve))
  let times = 0
  const asking = person.ask(() => (times++ === 0 ? slow : Promise.resolve(ok(1))))
  await settle()
  keeper.signedIn(anaAgain)
  refuse(no('signed_out'))
  assert.deepEqual(await asking, ok(1))
  assert.equal(keeper.state.is, 'signed_in')
})

test('what a person has to decide again is not asked twice', async () => {
  for (const code of ['signed_out', 'other_entry'] as const) {
    const { keeper, person, say } = await signedIn()
    say(ok(anaAgain))
    const issue = request(no(code))
    let answer: Answer<never, 'signed_out' | 'other_entry'> | null = null
    void person.askOnce(issue).then((it) => (answer = it))
    await settle()
    // They hear about it only after they are back.
    assert.equal(answer, null, code)
    if (code === 'signed_out') keeper.signedIn(anaAgain)
    else await keeper.goOn(startsAgain)
    await settle()
    assert.deepEqual(answer, no(code))
    assert.deepEqual(issue.entries, ['ana-1'])
  }
})

test('another entry is never used by itself, not even by the same person', async () => {
  for (const now of [anaAgain, rui]) {
    const { keeper, person, say } = await signedIn()
    const save = request(no('other_entry'), ok(1))
    let isDone = false
    say(ok(now))
    void person.ask(save).then(() => (isDone = true))
    await settle()
    assert.deepEqual(keeper.state, { is: 'changed', session: ana, now })
    const later = request(ok(2))
    void person.ask(later)
    await settle()
    assert.deepEqual([save.entries, later.entries, isDone], [['ana-1'], [], false])
    await keeper.goOn(startsAgain)
    await settle()
    // The same person goes on with what they were doing. Someone else begins again.
    const isSame = now === anaAgain
    assert.deepEqual([save.entries, isDone], isSame ? [['ana-1', 'ana-2'], true] : [['ana-1'], false])
    assert.deepEqual(later.entries, isSame ? ['ana-2'] : [])
    assert.deepEqual(keeper.state, { is: 'signed_in', session: now })
  }
})

test('whoever was here first can come back, and finds what they wrote', async () => {
  const { keeper, person, say } = await signedIn()
  const mine = open(false)
  person.keep(() => mine)
  const save = request(no('other_entry'), ok(1))
  say(ok(rui))
  const saving = person.ask(save)
  await settle()
  assert.equal(keeper.hasUnsaved, true)
  // Someone else's password doesn't open it.
  keeper.signedIn({ ...rui, entry: 'rui-2' })
  assert.equal(keeper.state.is, 'changed')
  keeper.signedIn(anaAgain)
  assert.deepEqual(await saving, ok(1))
  assert.deepEqual(save.entries, ['ana-1', 'ana-2'])
  assert.equal(keeper.person().keep(() => open(true)), mine)
})

test('without an answer about whose entry it is, nothing is asked again', async () => {
  const { keeper, person, say } = await signedIn()
  say(LOST)
  const save = request(no('other_entry'))
  assert.deepEqual(await person.ask(save), LOST)
  assert.deepEqual([save.entries, keeper.state.is], [['ana-1'], 'signed_in'])
  // Two answers that contradict each other don't make it ask forever.
  say(ok(ana))
  const odd = request(no('other_entry'))
  assert.deepEqual(await person.ask(odd), LOST)
  assert.equal(odd.entries.length, 3)
})

test('what someone was doing stops with them, whoever comes next', async () => {
  const leaves = [
    (keeper: Keeper) => (keeper.signedOut(), keeper.signedIn(rui)),
    (keeper: Keeper) => (keeper.signedOut(), keeper.signedIn(anaAgain)),
    async (keeper: Keeper) => (keeper.signedIn(rui), await keeper.goOn(startsAgain)),
  ]
  for (const leave of leaves) {
    const { keeper, person, say } = await signedIn()
    say(ok(rui))
    const late: ((answer: Answer<number, 'signed_out'>) => void)[] = []
    const slow = () => new Promise<Answer<number, 'signed_out'>>((resolve) => late.push(resolve))
    let isDone = false
    for (const asking of [person.ask(slow), person.ask(slow), person.askOnce(slow), person.askOnce(slow)]) {
      void asking.then(() => (isDone = true))
    }
    await settle()
    await leave(keeper)
    // Neither what was on its way, whatever the answer is, nor what a timer asks for later.
    late.forEach((answer, index) => answer(index % 2 === 0 ? ok(1) : no('signed_out')))
    let times = 0
    const count = async () => (times++, ok(1))
    void person.ask(count).then(() => (isDone = true))
    void person.askOnce(count).then(() => (isDone = true))
    assert.equal(await person.look(), 'away')
    await settle()
    assert.deepEqual([late.length, times, isDone], [4, 0, false])
    // Whoever is here now asks as always.
    assert.deepEqual(await keeper.person().ask(count), ok(1))
  }
})

/** Something open in a company, that saves when it's told to. */
function open(saves: boolean) {
  const listeners = new Set<() => void>()
  const it = {
    hasUnsaved: true,
    stuck: null as Pending['stuck'],
    unsavedText: 'Apoio · 10,00 €',
    asked: 0,
    saveAll: async () => {
      it.asked += 1
      it.change({ hasUnsaved: !saves, stuck: saves ? null : 'waiting' })
      return saves
    },
    change: (change: Partial<Pick<Pending, 'hasUnsaved' | 'stuck'>>) => {
      Object.assign(it, change)
      for (const listener of listeners) listener()
    },
    subscribe: (listener: () => void) => (listeners.add(listener), () => listeners.delete(listener)),
  }
  return it
}

test('what is still to be saved stays for as long as the person, whatever is on the screen', async () => {
  const { keeper, person } = await signedIn()
  const mine = open(false)
  assert.equal(person.keep(() => mine), mine)
  // Coming back to the company finds the same thing, also through another object of the same person.
  assert.equal(keeper.person().keep(() => open(true)), mine)
  let told = 0
  keeper.subscribe(() => (told += 1))
  assert.deepEqual([keeper.hasUnsaved, keeper.stuck], [true, null])
  assert.equal(await keeper.saveAll(), false)
  assert.deepEqual([keeper.stuck, told > 0], [{ why: 'waiting', text: null }, true])
  mine.change({ stuck: 'person' })
  assert.deepEqual(keeper.stuck, { why: 'person', text: null })
  mine.change({ hasUnsaved: false, stuck: null })
  assert.deepEqual([keeper.hasUnsaved, keeper.stuck], [false, null])
})

test('what is still to be saved waits for the person to come back, and says so', async () => {
  const { keeper, person, say } = await signedIn()
  const mine = open(true)
  person.keep(() => mine)
  say(no('signed_out'))
  await person.look()
  assert.deepEqual([keeper.state.is, keeper.stuck], ['ended', { why: 'away', text: null }])
  keeper.signedIn(anaAgain)
  assert.deepEqual([keeper.stuck, await keeper.saveAll()], [null, true])
})

test('whoever was removed can take what they wrote, and goes on if they come back', async () => {
  // It's any other answer that says it: a draft that isn't there, or the session when they look.
  for (const way of ['asks', 'asks once', 'looks'] as const) {
    const { keeper, person, say, visits } = await signedIn()
    const mine = open(false)
    person.keep(() => mine)
    say(...GONE)
    const save = request<Answer<number, 'not_found'>>(no('not_found'), ok(1))
    let answer: unknown = null
    if (way === 'asks') void person.ask(save).then((it) => (answer = it))
    if (way === 'asks once') void person.askOnce(save).then((it) => (answer = it))
    if (way === 'looks') assert.equal(await person.look(), 'away')
    await settle()
    assert.deepEqual([keeper.state.is, keeper.stuck, visits], ['gone', { why: 'gone', text: mine.unsavedText }, ['ana-1']], way)
    // Nobody hears that the draft doesn't exist, because it does.
    assert.equal(answer, null)
    assert.equal(keeper.name, ana.company_name)
    say(ok(anaAgain))
    keeper.signedIn(anaAgain)
    await settle()
    if (way === 'asks') assert.deepEqual(answer, ok(1))
    if (way === 'asks once') assert.deepEqual(answer, no('not_found'))
  }
})

test('something that is not there is only that, while the person still is', async () => {
  const { keeper, person, say } = await signedIn()
  assert.deepEqual(await person.ask(request(no('not_found'))), no('not_found'))
  // Without an answer, nobody says that they were removed.
  say(LOST)
  assert.deepEqual(await person.askOnce(request(no('not_found'))), no('not_found'))
  for (const other of [LOST, no('try_again'), ok(null)] as Visited[]) {
    say(no('signed_out'), other)
    assert.equal(await person.look(), 'silent')
  }
  // The company doesn't open, and that isn't the connection of whoever is here.
  say(no('company_unavailable'))
  assert.equal(await person.look(), 'unavailable')
  assert.equal(keeper.state.is, 'signed_in')
})

test('what is still to be saved is never of whoever comes next', async () => {
  for (const leave of [(it: Keeper) => (it.signedOut(), it.signedIn(rui)), async (it: Keeper) => (it.signedIn(rui), await it.goOn(startsAgain))]) {
    const { keeper, person, say } = await signedIn()
    say(ok(rui))
    const mine = open(false)
    person.keep(() => mine)
    await leave(keeper)
    assert.deepEqual([keeper.hasUnsaved, keeper.stuck], [false, null])
    assert.equal(await keeper.saveAll(), true)
    assert.equal(mine.asked, 0)
    const theirs = open(true)
    assert.equal(keeper.person().keep(() => theirs), theirs)
    // Neither finds what is of the other one.
    assert.notEqual(person.keep(() => open(true)), theirs)
    assert.equal(keeper.person().keep(() => open(true)), theirs)
  }
})

test('coming back to a company finds whoever was already there, and looks if they still are', async () => {
  const { keeper, person, say } = await signedIn()
  const mine = open(false)
  person.keep(() => mine)
  say(ok(rui))
  await keeper.open()
  assert.deepEqual([keeper.state.is, keeper.hasUnsaved], ['changed', true])
  // Signing in while the page was still asking is newer than its answer.
  let answer = (_: Answer<Session, 'signed_out'>) => {}
  const slow = new Keeper({ session: () => new Promise((resolve) => (answer = resolve)), visit: async () => LOST })
  const opening = slow.open()
  slow.signedIn(anaAgain)
  answer(no('signed_out'))
  await opening
  assert.deepEqual(slow.state, { is: 'signed_in', session: anaAgain })
})

test('without a session nothing can be saved, and nobody waits for it', async () => {
  const { keeper, person } = await signedIn()
  const mine = open(true)
  person.keep(() => mine)
  keeper.signedIn({ ...ana, must_change_password: true })
  assert.equal(await keeper.saveAll(), false)
  assert.equal(mine.asked, 0)
})

test('looks at which entry the browser has now', async () => {
  const { keeper, person, say } = await signedIn()
  assert.equal(await person.look(), 'here')
  // A name or a role that changed is still the same entry.
  say(ok({ ...ana, membership: { ...ana.membership!, role: 'reader' } }))
  assert.equal(await person.look(), 'here')
  // Without an answer nobody knows who is there.
  say(LOST)
  assert.equal(await person.look(), 'silent')
  say(no('try_again'))
  assert.equal(await person.look(), 'silent')
  for (const now of [anaAgain, rui]) {
    const it = await signedIn()
    it.say(ok(now))
    assert.equal(await it.person.look(), 'away')
    assert.equal(it.keeper.state.is, 'changed')
  }
  say(no('signed_out'))
  assert.equal(await person.look(), 'away')
  assert.equal(keeper.state.is, 'ended')
})

test('someone else only goes on from the start, and the same person where they were', async () => {
  for (const [now, starts] of [[rui, 1], [anaAgain, 0]] as const) {
    const { keeper, person, say } = await signedIn()
    say(ok(now))
    await person.look()
    const seen: string[] = []
    // Before anything of the first one can be seen, or asked for, with the name of the other.
    await keeper.goOn(() => seen.push(keeper.state.is))
    assert.deepEqual(seen, Array(starts).fill('changed'))
    assert.deepEqual(keeper.state, { is: 'signed_in', session: now })
  }
})

test('the names that are on the screen are the ones of now, also right before choosing', async () => {
  const { keeper, person, say } = await signedIn()
  const mine = open(false)
  person.keep(() => mine)
  say(ok(rui))
  await person.look()
  // She came back in the other tab, and this page sees it without anyone asking for anything.
  say(ok(anaAgain))
  await keeper.look()
  assert.deepEqual(keeper.state, { is: 'changed', session: ana, now: anaAgain })
  // The choice was about a name that is no longer there, so nobody makes it for them.
  say(ok(rui))
  assert.equal(await keeper.goOn(startsAgain), 'away')
  assert.deepEqual([keeper.state, keeper.hasUnsaved], [{ is: 'changed', session: ana, now: rui }, true])
  // Without an answer nobody knows whose it is.
  say(LOST)
  assert.equal(await keeper.goOn(startsAgain), 'silent')
  say(no('company_unavailable'))
  assert.equal(await keeper.goOn(startsAgain), 'unavailable')
  await keeper.look()
  assert.equal(keeper.state.is, 'changed')
  say(no('signed_out'))
  assert.equal(await keeper.goOn(startsAgain), 'away')
  assert.deepEqual([keeper.state, keeper.hasUnsaved], [{ is: 'ended', session: ana }, true])
  // The same when it ended, and she signed in again in the other tab.
  say(ok(anaAgain))
  await keeper.look()
  assert.equal(await keeper.goOn(startsAgain), 'here')
  assert.deepEqual([keeper.state, keeper.hasUnsaved], [{ is: 'signed_in', session: anaAgain }, true])
})

test('an answer from before signing in does not end the new session', async () => {
  let answer = (_: Answer<Session, 'signed_out'>) => {}
  let isSlow = false
  const keeper = new Keeper({
    session: () => (isSlow ? new Promise((resolve) => (answer = resolve)) : Promise.resolve(ok(ana))),
    visit: async () => no('signed_out'),
  })
  await keeper.open()
  isSlow = true
  const ending = keeper.look()
  answer(no('signed_out'))
  await ending
  const looking = keeper.look()
  keeper.signedIn(anaAgain)
  answer(no('signed_out'))
  assert.equal(await looking, 'away')
  assert.deepEqual(keeper.state, { is: 'signed_in', session: anaAgain })
})

test('whoever was removed and came back in another tab also sees the name first', async () => {
  const { keeper, person, say } = await signedIn()
  say(...GONE)
  await person.look()
  await keeper.look()
  assert.equal(keeper.state.is, 'gone')
  say(ok(anaAgain))
  await keeper.look()
  assert.deepEqual(keeper.state, { is: 'changed', session: ana, now: anaAgain })
})

test('whoever has to change the password does it, and goes on', async () => {
  const { keeper, person } = await signedIn()
  const answers = [no('must_change_password'), ok(1)]
  const asking = person.ask(async () => answers.shift()!)
  await settle()
  assert.ok(keeper.state.is === 'signed_in' && keeper.state.session.must_change_password)
  keeper.signedIn(ana)
  assert.deepEqual(await asking, ok(1))
})

test('a busy server is asked again, and not forever', async () => {
  const waits: number[] = []
  const keeper = new Keeper({ session: async () => ok(ana), visit: async () => LOST }, async (time) => void waits.push(time))
  await keeper.open()
  const person = keeper.person()
  const answers = [no('try_again'), ok(1)]
  assert.deepEqual(await person.ask(async () => answers.shift()!), ok(1))
  let times = 0
  const busy = await person.ask(async () => (times++, no('try_again')))
  assert.ok(!busy.ok && busy.problem?.code === 'try_again')
  assert.equal(times, 3)
  assert.equal(waits.length, 3)
  // What a person decides is asked once.
  times = 0
  await person.askOnce(async () => (times++, no('try_again')))
  assert.equal(times, 1)
})

const passwords = { current: 'a antiga de sempre', new: 'uma nova bem comprida' }
/** Only this password works. */
const server = (works: string, answer: Answer<null, 'invalid_code' | 'login_taken'>) => ({
  changePassword: async () => (answer.ok ? ok({ entry: 'ana-2' }) : answer),
  redeemCode: async () => (answer.ok ? ok({ login: 'ana' }) : answer),
  getSession: async () => ok(ana),
  signIn: async (_: string, { password }: { password: string }) => (password === works ? ok(ana) : no('wrong_credentials')),
})

const nobody = { changePassword: async () => LOST, redeemCode: async () => LOST, getSession: async () => LOST, signIn: async () => LOST }

test('after a lost answer, the password that works says if it changed', async () => {
  assert.equal((await changePassword(server(passwords.new, LOST), ana, passwords)).is, 'done')
  // To know that the old one still works it has to sign in with it, and that is another entry.
  assert.deepEqual(await changePassword({ ...server(passwords.current, LOST), signIn: async (_, { password }) => (password === passwords.current ? ok(anaAgain) : no('wrong_credentials')) }, ana, passwords), { is: 'unchanged', session: anaAgain })
  // Nobody says that the old one still works without knowing it.
  assert.equal((await changePassword(nobody, ana, passwords)).is, 'silent')
  assert.equal((await changePassword(server('outra', LOST), ana, passwords)).is, 'sign_in')
  assert.equal((await changePassword(server(passwords.new, ok(null)), ana, passwords)).is, 'done')
})

test('after a lost answer, signing in says if the code was used', async () => {
  const join = { action: 'join', code: 'abcd', login: 'ana', password: passwords.new } as const
  assert.equal((await redeemCode(server(passwords.new, LOST), ana.company_id, join, 'ana')).is, 'done')
  assert.equal((await redeemCode(server('outra', LOST), ana.company_id, join, 'ana')).is, 'silent')
  assert.equal((await redeemCode(server(passwords.new, ok(null)), ana.company_id, join, 'ana')).is, 'done')
  // The first try used it, so the second one hears that it no longer works.
  assert.equal((await redeemCode(server(passwords.new, no('invalid_code')), ana.company_id, join, 'ana')).is, 'done')
  assert.equal((await redeemCode(server('outra', no('invalid_code')), ana.company_id, join, 'ana')).is, 'refused')
  assert.equal((await redeemCode({ ...nobody, redeemCode: async () => no('invalid_code') }, ana.company_id, join, 'ana')).is, 'silent')
  // A name that someone has proves nothing: it can be from before this code.
  assert.equal((await redeemCode(server(passwords.new, no('login_taken')), ana.company_id, join, 'ana')).is, 'refused')
})

test('what is only of whoever asked is given while the same entry is here, and to nobody else', async () => {
  const given = async (during: (it: Awaited<ReturnType<typeof signedIn>>) => void) => {
    const it = await signedIn()
    let signal: AbortSignal | undefined
    const answer = it.person.askMine(async (_, given) => {
      signal = given
      during(it)
      return ok('file')
    })
    await settle()
    return { ...it, answer, signal }
  }
  assert.deepEqual(await (await given(() => {})).answer, ok('file'))

  // This page still doesn't know it, and only the server says so.
  for (const says of [ok(rui), ok(anaAgain), no('signed_out')]) {
    const { keeper, answer, signal } = await given(({ say }) => say(says))
    assert.notEqual(keeper.state.is, 'signed_in')
    assert.equal(signal?.aborted, true)
    keeper.signedIn({ ...ana, entry: 'ana-3' })
    assert.deepEqual(await answer, LOST)
  }
})

test('it stops at once when the page already knows, also if the same person comes back meanwhile', async () => {
  const { keeper, person, say } = await signedIn()
  let arrives = () => {}
  const signals: AbortSignal[] = []
  const answer = person.askMine((_, signal) => {
    signals.push(signal)
    return new Promise((resolve) => (arrives = () => resolve(ok('file'))))
  })
  await settle()
  say(ok(anaAgain))
  await keeper.look()
  assert.equal(signals[0]?.aborted, true)
  keeper.signedIn(anaAgain)
  arrives()
  assert.deepEqual(await answer, LOST)
})

test('without a word from the server it waits, and only throws it away when someone else is there', async () => {
  for (const [then, gets] of [[ok(ana), ok('file')], [ok(rui), LOST]] as const) {
    const { keeper, person, say } = await signedIn()
    let looks = 0
    const held: boolean[] = []
    const ask = async () => (say(LOST), ok('file'))
    const answer = person.askMine(ask, { setHeld: (it) => (held.push(it), (looks += 1), say(then)) })
    await settle()
    if (gets === LOST) keeper.signedIn({ ...ana, entry: 'ana-3' })
    assert.deepEqual(await answer, gets)
    assert.deepEqual([held, looks], [[true], 1])
  }
})

test('and nobody gets it if the page is no longer where it was', async () => {
  const { person } = await signedIn()
  let isAnswered = false
  void person.askMine(async () => ok('file'), { isThere: () => false }).then(() => (isAnswered = true))
  await settle()
  await settle()
  assert.equal(isAnswered, false)
})

test('whoever keeps something is told once, as soon as it is no longer theirs', async () => {
  const { keeper, person, say } = await signedIn()
  let times = 0
  const never = person.whenAway(() => (times += 10))
  never()
  person.whenAway(() => (times += 1))
  await keeper.look()
  assert.equal(times, 0)
  say(ok(rui))
  await keeper.look()
  await keeper.look()
  assert.equal(times, 1)
  // They are already away, so there is nothing to wait for.
  person.whenAway(() => (times += 1))
  assert.equal(times, 2)
})

test('what is not allowed reads the session again, because the role may be another one now', async () => {
  const { keeper, person, say } = await signedIn()
  const member = { ...ana, membership: { ...ana.membership!, role: 'member' as const } }
  const refusal = no('not_allowed')
  for (const ask of [person.ask, person.askOnce, person.askMine]) {
    keeper.signedIn(ana)
    say(ok(member))
    const refused = request(refusal)
    assert.deepEqual(await ask(refused), refusal)
    assert.equal(refused.entries.length, 1)
    assert.ok(keeper.state.is === 'signed_in' && keeper.state.session.membership?.role === 'member')
  }
})

test('a connection that hangs is given up after ten seconds, and it asks again', async (t) => {
  t.mock.timers.enable({ apis: ['setTimeout'] })
  let hangs = false
  let looks = 0
  const keeper = new Keeper({
    session: (signal) => {
      looks += 1
      if (!hangs) return Promise.resolve(ok(ana))
      return new Promise((resolve) => signal?.addEventListener('abort', () => (hangs = false, resolve(LOST))))
    },
    visit: async () => no('signed_out'),
  }, async () => {})
  await keeper.open()
  const before = looks
  const answer = keeper.person().askMine(async () => (hangs = true, ok('file')))
  await settle()
  t.mock.timers.tick(9_999)
  await settle()
  assert.equal(looks, before + 1)
  t.mock.timers.tick(1)
  assert.deepEqual(await answer, ok('file'))
  assert.equal(looks, before + 2)
})
