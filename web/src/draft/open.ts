// SPDX-License-Identifier: AGPL-3.0-or-later
// One draft that is open: what is written, what the server says about it, and how to go back. It lives as long as
// the company is open, and not only while its screen is, so nothing is lost by going to another one.
import type { Customer, Draft, DraftCheck, SaveDraft } from '../contract/types.ts'
import { contentOf, isSameContent, isSameCustomer, type Written, type WrittenCustomer } from './content.ts'
import { isOnlyHere } from './received.ts'
import { Saver, type AnyAnswer, type Requests, type Snapshot } from './saver.ts'

export type Checked = {
  check: DraftCheck
  /** The lines that were checked, because the problems only say their number. */
  keys: string[]
  content: SaveDraft
  /** With the record as it was, because correcting it doesn't change the draft. */
  customer: WrittenCustomer
}

export type OpenState = Snapshot & {
  checked: Checked | null
  /** What the server said is about what is on the screen. */
  isCurrent: boolean
  /** How many tries to check had no answer, one after the other. */
  checkFailures: number
  /** What "undo" takes back. */
  undo: string | null
  /** The person asked to review, so now everything that is missing shows. */
  wasTried: boolean
  /** Someone asked to issue what is saved now, and nobody knows what happened. The server may still do it, however long it takes. */
  wasLost: boolean
  /** A request to issue it is still on its way, whichever screen it came from. */
  isAsking: boolean
  /** An answer came with the document. The draft is still here only until a screen says it. */
  isIssued: boolean
  /** The screen that asked is still open, and it's the one that says what comes of it. */
  hasAsker: boolean
  /** After it was lost, someone looked, and it was still a draft. Before that nobody writes in it. */
  wasLooked: boolean
  /** The address said that someone had asked to issue it, and since then nobody looked. */
  wasAskedBefore: boolean
  /** Someone asked to issue what is saved, here or before, and it can still go out: also after the company stopped. */
  mayBeOut: boolean
  /** The descriptions that a person already said are right. */
  kept: ReadonlySet<string>
  /** The company has a series of invoice-receipts, so someone has to say how it was paid. */
  asksReceived: boolean
  /** The invoice still has a series of invoice-receipts, and only the person knows which one it had before. */
  asksSeries: boolean
}

type Step = { label: string; written: Written; group: string | null }

export type OpenRequests = Requests & { check: () => Promise<AnyAnswer<DraftCheck>> }

export class OpenDraft {
  readonly id: string
  readonly saver: Saver
  #requests: OpenRequests
  #checked: Checked | null = null
  #checkFailures = 0
  #checking: Promise<void> | null = null
  /** How many times a record changed, and how many of them the last check knows about. */
  #records = 0
  #checkedRecords = 0
  #steps: Step[] = []
  #wasTried = false
  /**
   * What was asked for without an answer. Only the document proves that it went out, and only another content proves that it
   * can't any more: the server refuses the old one. So nothing here ends because a screen gave up.
   */
  #lost: SaveDraft[] = []
  /** How many requests are still on their way. */
  #going = 0
  #wasSent = false
  #isIssued = false
  #hasAsker = false
  #wasLooked = false
  #wasAskedBefore = false
  #asksReceived = false
  /** The ones of invoice-receipts. */
  #paidSeries: readonly string[] = []
  /** What someone asked for from another page. Nobody knows what came of it either. */
  #askedBefore: SaveDraft | null = null
  /** What is still in a field, and in no line. The editor says it, because it's the only one that knows. */
  loose: readonly string[] = []
  #kept: ReadonlySet<string> = new Set()
  /** The field to go to when the person comes back from the review. */
  goTo: string | null = null
  #joined: Snapshot['joinedFrom'] = null
  #dismissed: Snapshot['joinedFrom'] = null
  #state: OpenState
  #listeners = new Set<() => void>()

  constructor(id: string, requests: OpenRequests, start: Written | Draft) {
    this.id = id
    this.#requests = requests
    this.saver = new Saver(requests, start)
    this.#state = this.#now()
    this.saver.subscribe(() => this.#changed())
    if (this.saver.state.revision !== null) void this.check()
  }

  get state(): OpenState {
    return this.#state
  }

  subscribe = (listener: () => void): (() => void) => {
    this.#listeners.add(listener)
    return () => this.#listeners.delete(listener)
  }

  #now(): OpenState {
    const snapshot = this.saver.state
    const checked = this.#checked
    return {
      ...snapshot,
      joinedFrom: snapshot.joinedFrom === this.#dismissed ? null : snapshot.joinedFrom,
      checked,
      isCurrent:
        checked !== null &&
        this.#checkedRecords === this.#records &&
        isSameCustomer(checked.customer, snapshot.written.customer) &&
        isSameContent(checked.content, contentOf(snapshot.written)),
      checkFailures: this.#checkFailures,
      undo: this.#steps.at(-1)?.label ?? null,
      wasTried: this.#wasTried,
      wasLost: this.#isSaved(this.#lost),
      isAsking: this.#going > 0,
      isIssued: this.#isIssued,
      hasAsker: this.#hasAsker,
      wasLooked: this.#wasLooked,
      wasAskedBefore: this.#wasAskedBefore,
      mayBeOut: this.#going > 0 || this.#isSaved(this.#askedBefore ? [...this.#lost, this.#askedBefore] : this.#lost),
      kept: this.#kept,
      asksReceived: this.#asksReceived,
      asksSeries: isOnlyHere(snapshot.written.received) && this.#paidSeries.includes(snapshot.written.series_id),
    }
  }

  #isSaved(asked: readonly SaveDraft[]): boolean {
    return asked.some((it) => isSameContent(it, this.saver.saved))
  }

  #emit(): void {
    this.#state = this.#now()
    for (const listener of this.#listeners) listener()
  }

  #changed(): void {
    const { joinedFrom, saving, revision } = this.saver.state
    if (joinedFrom !== this.#joined) {
      // Going back would erase what someone else did.
      this.#joined = joinedFrom
      this.#steps = []
    }
    const { customer } = this.saver.state.written
    if (customer.is === 'record') this.#bringToSteps(customer.customer)
    this.#emit()
    if (saving.is === 'saved' && revision !== null && !this.#state.isCurrent) void this.check()
  }

  /**
   * Something that a person did. Letters in the same field are one step, with the same `group`. Without a label it
   * can't be undone.
   */
  write(written: Written, label: string | null = null, group: string | null = null): void {
    const last = this.#steps.at(-1)
    if (label !== null && (group === null || last?.group !== group)) {
      this.#steps.push({ label, written: this.saver.state.written, group })
    }
    this.saver.write(written)
  }

  /** The next letter in this field is another step. */
  endGroup(): void {
    const last = this.#steps.at(-1)
    if (last) last.group = null
  }

  undo(): string | null {
    const step = this.#steps.pop()
    if (!step) return null
    const before = this.saver.state.written.customer
    this.saver.write(step.written)
    // Their record may have changed in another tab while someone else was chosen.
    if (step.written.customer.is === 'record' && !isSameCustomer(before, step.written.customer)) void this.saver.refresh()
    this.#emit()
    return step.label
  }

  /** The screen is the one that knows the series of the company. */
  asksHow(asksReceived: boolean, paidSeries: readonly string[]): void {
    if (asksReceived === this.#asksReceived && paidSeries.join() === this.#paidSeries.join()) return
    this.#asksReceived = asksReceived
    this.#paidSeries = paidSeries
    this.#emit()
  }

  dismissJoined(): void {
    this.#dismissed = this.saver.state.joinedFrom
    this.#emit()
  }

  /** What the server thinks of what is saved. One at a time, and again if something changed in between. */
  check(): Promise<void> {
    this.#checking ??= this.#check().finally(() => {
      this.#checking = null
      const { saving, revision } = this.saver.state
      const isBehind = saving.is === 'saved' && revision !== null && !this.#state.isCurrent
      if (isBehind && this.#checkFailures === 0) void this.check()
    })
    return this.#checking
  }

  async #check(): Promise<void> {
    const { written, revision } = this.saver.state
    // It's about what the server has, and not about what is still on the way there.
    if (this.saver.isDirty) return
    const content = this.saver.saved
    const records = this.#records
    const answer = await this.#requests.check()
    this.#checkFailures = answer.ok ? 0 : this.#checkFailures + 1
    if (answer.ok && answer.body.revision === revision) {
      this.#checked = { check: answer.body, keys: written.lines.map((it) => it.key), content, customer: written.customer }
      this.#checkedRecords = records
    } else if (answer.ok || answer.problem) {
      // Someone else changed it, issued it or deleted it.
      await this.saver.refresh()
      if (answer.ok && this.saver.state.revision !== answer.body.revision) this.#checkFailures += 1
    }
    this.#emit()
  }

  /**
   * The record of the customer changed, which doesn't change the revision of the draft. The invoice goes out with what the record has, so
   * going back never brings what it had. Without a `customer`, only what the server thinks of it can have changed.
   */
  recordChanged(customer?: Customer): void {
    if (customer) {
      this.#bringToSteps(customer)
      const { customer: now } = this.saver.state.written
      // The invoice is already of someone else.
      if (now.is !== 'record' || now.customer.id !== customer.id) return
      // Two answers can come in another order.
      void this.saver.refresh()
    }
    this.#records += 1
    this.#emit()
    if (this.saver.state.saving.is === 'saved' && this.saver.state.revision !== null) void this.check()
  }

  #bringToSteps(customer: Customer): void {
    for (const step of this.#steps) {
      const { customer: before } = step.written
      if (before.is === 'record' && before.customer.id === customer.id) step.written = { ...step.written, customer: { is: 'record', customer } }
    }
  }

  /** Saves and checks what is on the screen. `true` if the server has it and said what it thinks. */
  async settle(): Promise<boolean> {
    await this.saver.retry()
    // Nobody wrote anything, so there is nothing to ask about.
    if (this.saver.state.revision === null) return false
    // What changed while it was being checked needs another one.
    for (let tries = 0; tries < 3 && this.saver.state.saving.is === 'saved' && !this.#state.isCurrent; tries += 1) {
      await this.check()
    }
    return this.saver.state.saving.is === 'saved' && this.#state.isCurrent
  }

  keep(description: string): void {
    this.#kept = new Set([...this.#kept, description])
    this.#emit()
  }

  setTried(wasTried: boolean): void {
    if (this.#wasTried === wasTried) return
    this.#wasTried = wasTried
    this.#emit()
  }

  /** Sends a request to issue what is saved, and remembers it for as long as it can still do it. */
  async asks<Said extends AnyAnswer<unknown>>(request: () => Promise<Said>): Promise<Said> {
    const sent = this.saver.saved
    this.#going += 1
    this.#wasSent = true
    this.#emit()
    const answer = await request()
    this.#going -= 1
    if (answer.ok) this.#isIssued = true
    // After `internal_error` the server goes on with it (docs/servidor-http.md).
    if (!answer.ok && (!answer.problem || answer.problem.code === 'internal_error')) {
      this.#lost.push(sent)
      this.#wasLooked = false
    }
    this.#emit()
    return answer
  }

  setAsker(hasAsker: boolean): void {
    if (this.#hasAsker === hasAsker) return
    this.#hasAsker = hasAsker
    this.#emit()
  }

  /** Someone asked from this page, whatever came of it. */
  get wasSent(): boolean {
    return this.#wasSent
  }

  /** Someone asked to issue it from another page, and the request can still be on its way. */
  setAskedBefore(): void {
    if (this.#wasAskedBefore) return
    this.#wasAskedBefore = true
    this.#askedBefore = this.saver.saved
    this.#emit()
  }

  setLooked(): void {
    this.#wasLooked = true
    this.#wasAskedBefore = false
    this.#emit()
  }

  /** What would be lost by closing the page. */
  get hasUnsaved(): boolean {
    return this.saver.isDirty
  }
}
