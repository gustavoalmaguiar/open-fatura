// SPDX-License-Identifier: AGPL-3.0-or-later
// Who is signed in to a company, and what happens when the session ends in the middle of something, or changes in
// another tab. Every request that needs a session goes through `ask`, which says which entry it's from, so no other
// screen has to know about it. Each company has its own session, and one of these (keepers.ts).
import type { Answer } from '../call.ts'
import type { Code, Problem, Session } from '../contract/types.ts'

export type SessionState =
  | { is: 'reading' }
  /** Nobody could say if there is a session. `problem` is what the server said, if it said something. */
  | { is: 'silent'; problem: Problem | null }
  | { is: 'signed_out' }
  | { is: 'signed_in'; session: Session }
  /** It ended while this person was here. What they were doing waits for them. */
  | { is: 'ended'; session: Session }
  /**
   * Someone signed in in another tab, and it can be the same person. Nothing goes out with the new entry, and what was
   * written waits, until whoever is here sees the names and says how to go on.
   */
  | { is: 'changed'; session: Session; now: Session }
  /** They no longer work here, and signing in again wouldn't help. */
  | { is: 'gone'; session: Session }

/** What the server can say about this company. */
export type Asks = {
  session: (signal?: AbortSignal) => Promise<Answer<Session, 'signed_out'>>
  /** Anything that is only for whoever works there, with the entry that they had. */
  visit: (entry: string, signal?: AbortSignal) => Promise<Answer<unknown, SessionCode | 'not_found'>>
}

type SessionCode = 'signed_out' | 'must_change_password' | 'other_entry'
type Refused<Errors extends Code> = Extract<Answer<unknown, Errors>, { ok: false }>

/** What is left to deal with after the session. `call.ts` already checked that the code is one of them. */
export type Asked<Body, Errors extends Code> = { ok: true; body: Body } | Refused<Exclude<Errors, SessionCode>>

/** A request that says which entry it's from. The server refuses it if the browser already has another one. */
type Request<Body, Errors extends Code> = (entry: string) => Promise<Answer<Body, Errors>>

/** The same, and it stops as soon as whoever asked is no longer here. */
type Stoppable<Body, Errors extends Code> = (entry: string, signal: AbortSignal) => Promise<Answer<Body, Errors>>

export type Around = {
  /** Something else that has to be the same when it comes, such as the company of the page. */
  isThere?: () => boolean
  /** It came, and nobody can say whether they are still here: the network failed right then. It waits, and nothing of it is lost. */
  setHeld?: (isHeld: true) => void
}

/** Whoever is signed in when it's asked for. After they leave, or someone else goes on, nothing of it goes out. */
export type Person = {
  /** The name that they sign in with. */
  login: string
  /** Asks, and if the session ended waits for the person to come back. */
  ask: <Body, Errors extends Code>(request: Request<Body, Errors>) => Promise<Asked<Body, Errors>>
  /** The same, but never asks twice without the person. */
  askOnce: <Body, Errors extends Code>(request: Request<Body, Errors>) => Promise<Answer<Body, Errors>>
  /**
   * For what is only of whoever asks for it, such as a file. It's asked once, and before giving it the server says that they are still
   * here, with the same entry. If the session ended or is another one, nobody gets it, and it's as if there was no answer.
   */
  askMine: <Body, Errors extends Code>(request: Stoppable<Body, Errors>, around?: Around) => Promise<Answer<Body, Errors>>
  /** Runs it once, as soon as they are no longer here with the entry that they have now. It gives how to stop waiting for that. */
  whenAway: (letGo: () => void) => () => void
  /** Whether it's still the same entry, before each request that puts their name somewhere forever. */
  look: () => Promise<Presence>
  /** The same thing each time, for as long as this person is here, whatever is on the screen. */
  keep: <Kept extends Pending>(make: () => Kept) => Kept
}

/** `silent` is when nobody could say, and that isn't the same as `here`. */
export type Presence = 'here' | 'away' | 'silent' | 'unavailable'

/** Why something couldn't be saved: there was no answer, and it's tried again, or it's for the person to decide. */
export type Stuck = 'waiting' | 'person'

/** What a person has open here, and the server may still not have. */
export type Pending = {
  readonly hasUnsaved: boolean
  /** While it's only on its way, there is nothing to say. */
  readonly stuck: Stuck | null
  /** Someone asked to issue something here, and nobody knows if it went out. */
  readonly isUnsure: boolean
  /** Someone asked to cancel something or to issue a note, and left before the answer. */
  readonly hasAsked: boolean
  /** What isn't saved, to copy it by hand if there is nowhere else to take it. */
  readonly unsavedText: string
  /** `false` if something couldn't be saved. */
  saveAll: () => Promise<boolean>
  subscribe: (listener: () => void) => () => void
}

/** `away` is when the person has to come back first, and `gone` when they can't, so they need the text. */
export type StuckHere = { why: Stuck | 'away'; text: null } | { why: 'gone'; text: string }

type IsHere = () => boolean
const never = () => new Promise<never>(() => {})

export class Keeper {
  #state: SessionState = { is: 'reading' }
  #asks: Asks
  #listeners = new Set<() => void>()
  /** The requests that wait for the person to come back. */
  #waiting: (() => void)[] = []
  /** Goes up each time that a person leaves, even if it's to come back. */
  #people = 0
  /** Of whoever is here now. */
  #pending: Pending | null = null
  /** Nobody hears it without a session, and people still have to know which one it was. */
  #name: string | null = null

  #wait: (milliseconds: number) => Promise<void>

  constructor(asks: Asks, wait = pause) {
    this.#asks = asks
    this.#wait = wait
  }

  get state(): SessionState {
    return this.#state
  }

  /** Of the company. */
  get name(): string | null {
    return this.#name
  }

  subscribe = (listener: () => void): (() => void) => {
    this.#listeners.add(listener)
    return () => this.#listeners.delete(listener)
  }

  #tell(): void {
    for (const listener of this.#listeners) listener()
  }

  #set(state: SessionState): void {
    this.#state = state
    if ('session' in state) this.#name = state.session.company_name
    this.#tell()
  }

  /** When someone comes to this company. Whoever was already here is still here. */
  async open(): Promise<void> {
    if ('session' in this.#state) return void (await this.look())
    this.#set({ is: 'reading' })
    const answer = await this.#asks.session()
    // They signed in before it answered, and that is newer.
    if (this.#state.is !== 'reading') return
    if (answer.ok) this.#set({ is: 'signed_in', session: answer.body })
    else if (answer.problem?.code === 'signed_out') this.#set({ is: 'signed_out' })
    else this.#set({ is: 'silent', problem: answer.problem })
  }

  /** The person did something here: signed in, used an invitation or changed the password. */
  signedIn(session: Session): void {
    const before = 'session' in this.#state ? this.#state.session : null
    if (before && before.login !== session.login) return this.#set({ is: 'changed', session: before, now: session })
    this.#set({ is: 'signed_in', session })
    if (session.must_change_password) return
    for (const goOn of this.#waiting.splice(0)) goOn()
  }

  /** The person said that they are someone else, or left. Nothing of the one before stays. */
  signedOut(): void {
    this.#leave()
    this.#set({ is: 'signed_out' })
  }

  /** What was of this person ends here. */
  #leave(): void {
    this.#people += 1
    this.#pending = null
  }

  /** Closing the page now would lose something. */
  get hasUnsaved(): boolean {
    return this.#pending?.hasUnsaved ?? false
  }

  /** What couldn't be saved here, and why. */
  get stuck(): StuckHere | null {
    if (!this.#pending) return null
    const { stuck, hasUnsaved, unsavedText } = this.#pending
    if (this.#isHere) return stuck && { why: stuck, text: null }
    if (!hasUnsaved) return null
    return this.#state.is === 'gone' ? { why: 'gone', text: unsavedText } : { why: 'away', text: null }
  }

  get isUnsure(): boolean {
    return this.#pending?.isUnsure ?? false
  }

  get hasAsked(): boolean {
    return this.#pending?.hasAsked ?? false
  }

  /** Someone is here, and the server does what they ask. */
  get #isHere(): boolean {
    return this.#state.is === 'signed_in' && !this.#state.session.must_change_password
  }

  /** The one that the requests say now. `null` if nobody is here. */
  get entry(): string | null {
    return this.#state.is === 'signed_in' ? this.#state.session.entry : null
  }

  /** `false` if something couldn't be saved. Without a session nothing can, so it doesn't wait for one. */
  async saveAll(): Promise<boolean> {
    if (this.#isHere) await this.#pending?.saveAll()
    return !this.hasUnsaved
  }

  /**
   * The person saw the names, and goes on with the entry that the browser has now. If it's no longer the one that they
   * saw, they see the new names, and choose again. Someone else never goes on from where the first one was: `starts`
   * takes them to the beginning, before anything is theirs.
   */
  async goOn(starts: () => void): Promise<Presence> {
    if (this.#state.is !== 'changed') return 'away'
    const seen = this.#state.now.entry
    const answer = await this.#asks.session()
    if (this.#state.is !== 'changed' || this.#state.now.entry !== seen) return 'away'
    if (!answer.ok && answer.problem?.code !== 'signed_out') return answer.problem?.code === 'company_unavailable' ? 'unavailable' : 'silent'
    if (!answer.ok || answer.body.entry !== seen) {
      this.#hear(answer)
      return 'away'
    }
    const { session } = this.#state
    if (session.login === answer.body.login) this.signedIn(answer.body)
    else {
      starts()
      this.#leave()
      this.#set({ is: 'signed_in', session: answer.body })
    }
    return 'here'
  }

  /** The requests of whoever is here now. */
  person(): Person {
    if (!('session' in this.#state)) throw new Error('nobody is here')
    const mine = this.#people
    const { login } = this.#state.session
    const isHere = () => mine === this.#people
    return {
      login,
      ask: (request) => this.#ask(request, isHere),
      askOnce: (request) => this.#askOnce(request, isHere),
      askMine: (request, around = {}) => this.#askMine(request, isHere, around),
      whenAway: (letGo) => this.#whenAway(letGo, isHere),
      look: async () => {
        if (!isHere()) return 'away'
        const presence = await this.look()
        return isHere() ? presence : 'away'
      },
      keep: (make) => {
        // Only one thing is kept, and always of the same kind.
        if (this.#pending && isHere()) return this.#pending as ReturnType<typeof make>
        const made = make()
        if (!isHere()) return made
        this.#pending = made
        made.subscribe(() => this.#tell())
        return made
      },
    }
  }

  /**
   * Reads the session again, to know if it's still the same entry and the person can go on. While they can't, it's to
   * know if someone signed in again in the meantime.
   */
  async look(signal?: AbortSignal): Promise<Presence> {
    const before = this.#state
    if (!('session' in before)) return 'away'
    const answer = await this.#asks.session(signal)
    const isOut = !answer.ok && answer.problem?.code === 'signed_out'
    const left = isOut && before.is === 'signed_in' ? await this.#whyNot(before.session, signal) : 'ended'
    const now = this.#state
    // The person did something in the meantime, and that is newer than this answer.
    if (!('session' in now) || now.is !== before.is || now.session.entry !== before.session.entry) return 'away'
    return left === 'silent' ? 'silent' : this.#hear(answer, left)
  }

  /** Whoever was removed also hears that there is no session, but everything else says that it isn't theirs. */
  async #whyNot(session: Session, signal?: AbortSignal): Promise<'ended' | 'gone' | 'silent'> {
    const answer = await this.#asks.visit(session.entry, signal)
    const code = answer.ok ? undefined : answer.problem?.code
    return code === 'signed_out' ? 'ended' : code === 'not_found' ? 'gone' : 'silent'
  }

  /** What the browser has now, for a page where someone is or was. `left` is why, if there is nobody. */
  #hear(answer: Answer<Session, 'signed_out'>, left: 'ended' | 'gone' = 'ended'): Presence {
    if (!('session' in this.#state)) return 'away'
    const { is, session } = this.#state
    const isHere = is === 'signed_in'
    if (!answer.ok) {
      const code = answer.problem?.code
      if (code !== 'signed_out') return !isHere ? 'away' : code === 'company_unavailable' ? 'unavailable' : 'silent'
      if (isHere || is === 'changed') this.#set({ is: left, session })
      return 'away'
    }
    const now = answer.body
    if (now.entry !== session.entry) {
      const isKnown = this.#state.is === 'changed' && this.#state.now.entry === now.entry
      if (!isKnown) this.#set({ is: 'changed', session, now })
      return 'away'
    }
    // A new object would draw everything again.
    if (!isHere) this.signedIn(now)
    else if (JSON.stringify(session) !== JSON.stringify(now)) this.#set({ is: 'signed_in', session: now })
    return now.must_change_password ? 'away' : 'here'
  }

  /** The entry to ask with. While the person is away, it waits for them, and nothing goes out. */
  async #entry(isHere: IsHere): Promise<string> {
    for (;;) {
      if (!isHere()) return never()
      if (this.#state.is === 'signed_in' && !this.#state.session.must_change_password) return this.#state.session.entry
      await new Promise<void>((resolve) => this.#waiting.push(resolve))
    }
  }

  /** What a refusal says about the session. If it changed since then, it says nothing about this one. */
  async #deal(code: SessionCode, entry: string): Promise<Presence> {
    if (this.#state.is !== 'signed_in' || this.#state.session.entry !== entry) return 'away'
    const { session } = this.#state
    if (code === 'other_entry') return this.look()
    if (code === 'signed_out') this.#set({ is: 'ended', session })
    else this.#set({ is: 'signed_in', session: { ...session, must_change_password: true } })
    return 'away'
  }

  /**
   * Asks, and if the session ended waits for the person to come back and asks again. That's safe, because the
   * request that was refused did nothing. With another entry, it's also the person who says it. If they leave, it
   * never ends. A busy server also did nothing, so it asks twice more before anyone has to know.
   */
  async #ask<Body, Errors extends Code>(request: Request<Body, Errors>, isHere: IsHere): Promise<Asked<Body, Errors>> {
    for (let tries = 1; ; ) {
      const entry = await this.#entry(isHere)
      const answer = await request(entry)
      if (!isHere()) return never()
      // Something that isn't there can also be a person who no longer is, and what isn't allowed a role that changed.
      if (mayBeAboutThem(answer) && (await this.look()) === 'away') continue
      const code = sessionCode(answer)
      const isBusy = !answer.ok && answer.problem?.code === 'try_again'
      if (!code && !(isBusy && tries < 3)) return answer as Asked<Body, Errors>
      if (code) {
        const presence = await this.#deal(code, entry)
        if (presence === 'away') continue
        // Nobody could say whose the entry is, or it's still this one. Either way, it isn't for a loop to find out.
        if (presence !== 'here' || tries >= 3) return NO_ANSWER
      }
      await this.#wait(Math.max(tries * 500, (answer.ok ? 0 : (answer.problem?.retry_after ?? 0)) * 1000))
      tries += 1
    }
  }

  /** The same, but after the person comes back it gives the refusal: for what nobody should do twice on their own. */
  async #askOnce<Body, Errors extends Code>(request: Request<Body, Errors>, isHere: IsHere): Promise<Answer<Body, Errors>> {
    const entry = await this.#entry(isHere)
    const answer = await request(entry)
    if (!isHere()) return never()
    const code = sessionCode(answer)
    const presence = code ? await this.#deal(code, entry) : mayBeAboutThem(answer) ? await this.look() : 'here'
    if (presence === 'away') await this.#entry(isHere)
    return answer
  }

  #whenAway(letGo: () => void, isHere: IsHere): () => void {
    const { entry } = this
    const isStill = () => entry !== null && isHere() && this.#isHere && this.entry === entry
    if (!isStill()) {
      letGo()
      return () => {}
    }
    const stop = this.subscribe(() => {
      if (isStill()) return
      stop()
      letGo()
    })
    return stop
  }

  /** For what is already here and waits: a connection that hangs says as little as one that fails, and takes much longer. */
  async #lookSoon(): Promise<Presence> {
    const giveUp = new AbortController()
    const timer = setTimeout(() => giveUp.abort(), SOON)
    const presence = await this.look(giveUp.signal)
    clearTimeout(timer)
    return presence
  }

  /** What `askMine` in `Person` says. Another tab may have changed the session, and this one doesn't always know it yet. */
  async #askMine<Body, Errors extends Code>(
    request: Stoppable<Body, Errors>,
    isPerson: IsHere,
    { isThere = () => true, setHeld }: Around,
  ): Promise<Answer<Body, Errors>> {
    const isHere = () => isPerson() && isThere()
    const entry = await this.#entry(isHere)
    const giveUp = new AbortController()
    const stop = this.#whenAway(() => giveUp.abort(), isHere)
    const answer = await request(entry, giveUp.signal)
    if (!isHere()) return never()
    const code = sessionCode(answer)
    const came = performance.now()
    let presence = code ? await this.#deal(code, entry) : await this.#lookSoon()
    // It may be an original, and there is only one. So it's only thrown away when the server says that they are no longer here.
    for (let tries = 1; answer.ok && isHere() && (presence === 'silent' || presence === 'unavailable'); tries += 1) {
      // One that fails at once and comes back at once is nothing to say.
      if (tries > 1 || performance.now() - came > 1_000) setHeld?.(true)
      await this.#wait(Math.min(tries * 500, 5_000))
      presence = await this.#lookSoon()
    }
    stop()
    if (!isHere()) return never()
    const isMine = presence === 'here' && !giveUp.signal.aborted
    if (presence === 'away') await this.#entry(isHere)
    return answer.ok && !isMine ? NO_ANSWER : answer
  }
}

/** Milliseconds. */
const SOON = 10_000
const NO_ANSWER = { ok: false, problem: null, outdated: false } as const
const pause = (milliseconds: number) => new Promise<void>((resolve) => setTimeout(resolve, milliseconds))

const mayBeAboutThem = (answer: { ok: true } | { ok: false; problem: Pick<Problem, 'code'> | null }) =>
  !answer.ok && (answer.problem?.code === 'not_found' || answer.problem?.code === 'not_allowed')

function sessionCode(answer: { ok: true } | { ok: false; problem: Pick<Problem, 'code'> | null }): SessionCode | null {
  const code = answer.ok ? undefined : answer.problem?.code
  return code === 'signed_out' || code === 'must_change_password' || code === 'other_entry' ? code : null
}
