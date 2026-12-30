// SPDX-License-Identifier: AGPL-3.0-or-later
// Saves a draft by itself while someone writes it. One request at a time, always with the revision that was
// read, so that two tabs or two people never erase each other. docs/contrato.md says what to do after a 412.
import type { Answer } from '../call.ts'
import type { Draft, Problem, SaveDraft, SavedDraft } from '../contract/types.ts'
import { contentOf, FIELDS, isSameContent, joined, whose, writtenFrom, type Field, type Written } from './content.ts'

/** Typed loosely, because the screen reads the code. */
export type AnyAnswer<Body> = Answer<Body, never> | { ok: false; problem: Problem }

export type Requests = {
  save: (revision: number | null, content: SaveDraft) => Promise<AnyAnswer<SavedDraft>>
  read: () => Promise<AnyAnswer<Draft>>
}

export type Saving =
  /** What is on the screen is what the server has. */
  | { is: 'saved' }
  /** Something was written, and it goes in a moment, or is going. */
  | { is: 'saving' }
  /** There was no answer. It tries again by itself. */
  | { is: 'waiting'; problem: Problem | null }
  /** Someone else changed the same thing, and a person has to choose. */
  | { is: 'conflict'; theirs: Draft; fields: Field[] }
  /** The server said no, and asking again changes nothing until the person does something. */
  | { is: 'refused'; problem: Problem }
  /** This page is older than the server. */
  | { is: 'outdated' }

export type Snapshot = {
  written: Written
  /** `null` until it's saved for the first time. */
  revision: number | null
  saving: Saving
  /** In seconds. */
  savedAt: number | null
  /** The last time that someone else's changes came in, and what they changed. */
  joinedFrom: { draft: Draft; fields: Field[] } | null
}

/** How long to wait after the last key, and after each request without an answer. */
const PAUSE = 600
const RETRIES = [2_000, 5_000, 15_000, 30_000]
/** The same for a reading. One that fails this many times waits until someone asks again, as when they come back to the page. */
const READ_AGAIN = [2_000, 5_000, 15_000]

/** Also when nothing can be saved for now: whoever wrote it may be gone when it can. */
const AGAIN: readonly Problem['code'][] = ['try_again', 'internal_error', 'second_copy_stopped']
const isAgain = (problem: Problem) => AGAIN.includes(problem.code)

export class Saver {
  #requests: Requests
  #state: Snapshot
  /** What the server had the last time that this page knew, and what the person started from. */
  #read: SaveDraft
  /** What went in requests that had no answer. If it's there now, it was this page that saved it. */
  #lost: SaveDraft[] = []
  #failures = 0
  #timer: ReturnType<typeof setTimeout> | undefined
  #running: Promise<void> | null = null
  #reading: Promise<void> = Promise.resolve()
  #isReading = false
  /** Something may have changed on the server since the last reading began. */
  #isBehind = false
  /** How many readings in a row served for nothing: they failed, or came from before what was saved meanwhile. */
  #misses = 0
  #readTimer: ReturnType<typeof setTimeout> | undefined
  #listeners = new Set<() => void>()

  constructor(requests: Requests, start: Written | Draft) {
    this.#requests = requests
    const draft = 'revision' in start ? start : null
    const written = draft ? writtenFrom(draft) : (start as Written)
    this.#read = contentOf(written)
    this.#state = {
      written,
      revision: draft?.revision ?? null,
      saving: { is: 'saved' },
      savedAt: draft?.changed_at ?? null,
      joinedFrom: null,
    }
  }

  get state(): Snapshot {
    return this.#state
  }

  subscribe = (listener: () => void): (() => void) => {
    this.#listeners.add(listener)
    return () => this.#listeners.delete(listener)
  }

  #set(change: Partial<Snapshot>): void {
    this.#state = { ...this.#state, ...change }
    for (const listener of this.#listeners) listener()
  }

  /** Something that the server still doesn't have. After a lost answer nobody knows what it has. */
  get isDirty(): boolean {
    return this.#isDirty(this.#state.written)
  }

  #isDirty(written: Written): boolean {
    return this.#lost.length > 0 || !isSameContent(contentOf(written), this.#read)
  }

  /** What the server has, as far as this page knows. */
  get saved(): SaveDraft {
    return this.#read
  }

  write(written: Written): void {
    const isDirty = this.#isDirty(written)
    // While someone has to choose, what they write waits with the rest.
    const waits = this.#waits
    const saving: Saving = isDirty ? { is: 'saving' } : { is: 'saved' }
    // Both at once, or whoever is looking would see something new that says that it's saved.
    this.#set({ written, ...(!waits && (isDirty || !this.#running) && { saving }) })
    if (waits) return
    if (isDirty) this.#later(PAUSE)
    else if (!this.#running) {
      clearTimeout(this.#timer)
      // It's as it was, so nothing goes, and whoever was waiting for that can read now.
      if (this.#isBehind) void this.#readNow()
    }
  }

  #later(pause: number): void {
    clearTimeout(this.#timer)
    this.#timer = setTimeout(() => void this.flush(), pause)
  }

  #settle(saving: Saving): void {
    clearTimeout(this.#timer)
    this.#set({ saving })
  }

  /** Saves now. It ends when there is nothing left to save, or when something is in the way. */
  flush(): Promise<void> {
    clearTimeout(this.#timer)
    this.#running ??= this.#run().finally(() => {
      this.#running = null
      if (this.#isBehind) void this.#readNow()
    })
    return this.#running
  }

  /** Someone has to choose, or to load the page again, also if everything that is written here is already saved. */
  get #waits(): boolean {
    const { is } = this.#state.saving
    return is === 'conflict' || is === 'outdated'
  }

  async #run(): Promise<void> {
    if (this.#waits) return
    while (this.isDirty) {
      if (this.#waits) return
      this.#set({ saving: { is: 'saving' } })
      const sent = contentOf(this.#state.written)
      const answer = await this.#requests.save(this.#state.revision, sent)
      if (answer.ok) {
        const { revision, changed_at } = answer.body
        this.#read = sent
        this.#lost = []
        this.#failures = 0
        this.#set({ revision, savedAt: changed_at })
      } else if (!answer.problem) {
        this.#lost.push(sent)
        if (answer.outdated) return this.#settle({ is: 'outdated' })
        return this.#tryLater(null)
      } else if (isAgain(answer.problem)) {
        if (answer.problem.code === 'internal_error') this.#lost.push(sent)
        return this.#tryLater(answer.problem)
      } else if (answer.problem.code === 'changed_meanwhile') {
        if (!(await this.#join())) return
      } else if (isSameContent(contentOf(this.#state.written), sent)) {
        return this.#settle({ is: 'refused', problem: answer.problem })
      }
      // The refusal was about something that the person already corrected.
    }
    this.#settle({ is: 'saved' })
  }

  #tryLater(problem: Problem | null): void {
    const pause = RETRIES[Math.min(this.#failures, RETRIES.length - 1)] as number
    this.#failures += 1
    this.#set({ saving: { is: 'waiting', problem } })
    this.#later(Math.max(pause, (problem?.retry_after ?? 0) * 1000))
  }

  /** Puts together what someone else saved and what is on the screen. `false` if something is in the way. */
  async #join(): Promise<boolean> {
    const answer = await this.#requests.read()
    if (!answer.ok) {
      if (answer.problem && !isAgain(answer.problem)) this.#settle({ is: 'refused', problem: answer.problem })
      else if (!answer.problem && answer.outdated) this.#settle({ is: 'outdated' })
      else this.#tryLater(answer.problem)
      return false
    }
    const theirs = writtenFrom(answer.body)
    const there = contentOf(theirs)
    const { revision, changed_at } = answer.body
    if (this.#lost.some((it) => isSameContent(it, there))) {
      // Nobody else was here: it was a request whose answer got lost.
      this.#read = there
      this.#lost = []
      this.#set({ revision, savedAt: changed_at })
      return true
    }
    const decided = whose(this.#read, contentOf(this.#state.written), there, this.#state.written.received)
    const fields = FIELDS.filter((field) => decided[field] === 'both')
    if (fields.length > 0) {
      this.#settle({ is: 'conflict', theirs: answer.body, fields })
      return false
    }
    this.#adopt(answer.body, decided as Record<Field, 'mine' | 'theirs'>)
    return true
  }

  #adopt(draft: Draft, choice: Record<Field, 'mine' | 'theirs'>, mine = this.#state.written): void {
    const theirs = writtenFrom(draft)
    const there = contentOf(theirs)
    const before = contentOf(mine)
    const written = joined(mine, theirs, choice)
    const after = contentOf(written)
    const fields = FIELDS.filter((field) => !isSameContent({ ...before, [field]: after[field] }, before))
    this.#read = there
    this.#lost = []
    this.#failures = 0
    this.#set({
      written,
      revision: draft.revision,
      savedAt: draft.changed_at,
      ...(fields.length > 0 && { joinedFrom: { draft, fields } }),
    })
  }

  /** What the person chose for each field that both changed. The others are decided as before. */
  choose(choice: Partial<Record<Field, 'mine' | 'theirs'>>): Promise<void> {
    const { saving, written } = this.#state
    if (saving.is !== 'conflict') return Promise.resolve()
    const decided = whose(this.#read, contentOf(written), contentOf(writtenFrom(saving.theirs)), written.received)
    const all = Object.fromEntries(
      FIELDS.map((field) => [field, decided[field] === 'both' ? (choice[field] ?? 'mine') : decided[field]]),
    ) as Record<Field, 'mine' | 'theirs'>
    // Whoever chose what the other one says of how it was paid leaves out all that they said of it, and not only what a draft has.
    const isLeftOut = decided.series_id === 'both' && all.series_id === 'theirs'
    this.#adopt(saving.theirs, all, isLeftOut ? { ...written, received: null, wrongReceived: [] } : written)
    this.#set({ saving: { is: 'saving' } })
    return this.flush()
  }

  /** Someone may have changed it, or the record of its customer, while nobody was looking at this page. */
  refresh(): Promise<void> {
    this.#misses = 0
    return this.#readNow()
  }

  #readNow(): Promise<void> {
    if (this.#state.revision === null) return Promise.resolve()
    clearTimeout(this.#readTimer)
    this.#isBehind = true
    if (!this.#isReading) this.#reading = this.#catchUp()
    return this.#reading
  }

  /** More and more apart, so that whoever never stops writing isn't followed by a reading that is always too late. */
  #readLater(): void {
    const pause = READ_AGAIN[Math.min(this.#misses, READ_AGAIN.length - 1)]
    this.#misses += 1
    this.#readTimer = setTimeout(() => void this.#readNow(), pause)
  }

  async #catchUp(): Promise<void> {
    // Not when the promise ends: whoever asked just before that would be asking someone who already left.
    this.#isReading = true
    try {
      while (this.#isBehind) {
        // Whoever is writing saves first, and then it's read.
        if (this.isDirty || this.#running) return
        this.#isBehind = false
        const { revision } = this.#state
        const answer = await this.#requests.read()
        // It can be from before what changed in the meantime. The revision of the draft doesn't say it, if it was the record.
        if (this.#isBehind) continue
        // They wrote while it was on its way, and it may already be saved.
        if (this.isDirty || this.#running || this.#state.revision !== revision) return this.#readLater()
        if (answer.ok) {
          this.#misses = 0
          this.take(answer.body)
        } else if (answer.problem && !isAgain(answer.problem)) this.#settle({ is: 'refused', problem: answer.problem })
        else if ((answer.problem || !answer.outdated) && this.#misses < READ_AGAIN.length) this.#readLater()
      }
    } finally {
      this.#isReading = false
    }
  }

  /** What the server has now, if there is nothing here that it doesn't have. */
  take(draft: Draft): void {
    if (this.isDirty || this.#running) return
    // It was read before the last time that this page saved.
    if (this.#state.revision !== null && draft.revision < this.#state.revision) return
    if (draft.revision !== this.#state.revision) {
      // Everything here is saved, but not everything that was said is in a draft.
      const { written } = this.#state
      const { series_id } = whose(this.#read, contentOf(written), contentOf(writtenFrom(draft)), written.received)
      if (series_id === 'both') return this.#settle({ is: 'conflict', theirs: draft, fields: ['series_id'] })
      this.#adopt(draft, { series_id: 'theirs', date: 'theirs', customer: 'theirs', lines: 'theirs' })
      return this.#settle({ is: 'saved' })
    }
    // Correcting the record of a customer doesn't change the revision of the draft.
    const { customer } = writtenFrom(draft)
    const { written } = this.#state
    if (JSON.stringify(customer) !== JSON.stringify(written.customer)) this.#set({ written: { ...written, customer } })
  }

  /** The person corrected what the server refused, or wants to try again now. */
  retry(): Promise<void> {
    const { is } = this.#state.saving
    if (is === 'waiting' || is === 'refused') this.#set({ saving: { is: 'saving' } })
    return this.flush()
  }
}
