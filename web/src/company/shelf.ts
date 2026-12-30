// SPDX-License-Identifier: AGPL-3.0-or-later
// What is open in a company. It goes on being saved after the person goes to another screen, or to another company.
import * as requests from '../contract/requests.ts'
import type { Decimal, Document, DocumentSummary, Draft, SaveCustomer, SavedCustomer, SaveProduct, SavedProduct } from '../contract/types.ts'
import type { Written } from '../draft/content.ts'
import { Creations } from '../draft/creations.ts'
import { draftText } from '../draft/line-text.ts'
import { OpenDraft } from '../draft/open.ts'
import { partOf } from '../draft/received.ts'
import type { HowItWentOut } from '../draft/reviewed.ts'
import type { Seen, Written as Payment } from '../receive/content.ts'
import type { Why, WhyNot } from '../route.ts'
import type { Pending, Stuck } from '../session/keeper.ts'
import type { Member } from '../session/session.tsx'

/**
 * Something that can't be undone, that someone asked for here. It's of the invoice, and not of the screen where it was
 * asked for: whoever leaves and comes back has to see what happened before choosing anything else.
 */
export type Attempt = {
  /** To cancel it, the draft of the note that corrects it, a receipt with the documents that it's of, or another invoice in its place. */
  what: { is: 'cancel'; why: Why } | { is: 'cancel_receipt'; why: WhyNot } | { is: 'note'; draft: string } | { is: 'receipt'; of: readonly string[] } | { is: 'replacement'; invoice: string; note: string }
  /** `going` until the last request ends. `nothing` is when the server said no, and nothing before that got lost. */
  state: 'going' | 'done' | 'nothing' | 'unknown'
  /** The screen that asked for it is still open, and it's the one that says it. */
  isThere: boolean
}

/** What someone wrote to correct an invoice, for when they come back from the review. */
export type Answers = Record<string, unknown>

/** The drafts that were opened, while whoever opened them is here, and the documents that don't change. */
export class Shelf implements Pending {
  #member: Member
  #drafts = new Map<string, OpenDraft>()
  #documents = new Map<string, Document>()
  /** The ones that couldn't be saved. Trying again doesn't change it: only saving does. */
  #stuck = new Map<string, Stuck>()
  /** The ones that may be issued, and nobody knows. */
  #unsure = new Set<string>()
  #listeners = new Set<() => void>()
  /** Customers that are being created, also after the person gave up. Whoever creates another one waits, to see if it's the same. */
  readonly creating = new Set<Promise<unknown>>()
  /** The products that were asked for and that nobody has yet, because the answer got lost or because they gave up. */
  readonly products = new Creations<SaveProduct, SavedProduct>()
  /** The same for the customers who only gave the NIF, whose record makes itself. */
  readonly nameless = new Creations<SaveCustomer, SavedCustomer>()
  /** What the page of a document has to say when someone arrives there. */
  arrival: { id: string; how: HowItWentOut | 'already_issued' | 'cancelled' } | null = null

  /** What was just saved of what the company says of itself, for its page to say it, and the revision that it has since then. */
  saved: { part: 'name' | 'kind' | 'registration'; isAddress: boolean; revision: number } | null = null

  /** What was written about payments that have no receipt yet, for whoever comes back. The server keeps no drafts of them. */
  readonly payments = new Map<string, Payment>()
  /** The invoices of which only a part came in and still has no receipt, with the one that is for it. Nobody else knows of it. */
  readonly parts = new Map<string, { receipt: string; amount: Decimal }>()
  /** The invoices of which they said that nothing came in. Of the others that went out, this page may have forgotten what they said. */
  readonly notPaid = new Set<string>()
  /**
   * What each document had when someone last wrote about a payment of it. Each visit has another receipt, and if
   * somebody else registered money since then, they have to say that they saw it, in whichever one they write.
   */
  readonly owed = new Map<string, Seen & { mustSee: boolean }>()

  /** The notes that an invoice had when someone wrote one more, by the draft of that one. */
  readonly counted = new Map<string, readonly string[]>()
  /** By the invoice and what happened to it. */
  readonly answers = new Map<string, Answers>()
  /**
   * What there was of an invoice when someone last wrote about it, whatever the answer. If somebody else corrected it since
   * then, they have to say that they saw it, also in another answer.
   */
  readonly known = new Map<string, { about: string; mustSee: boolean }>()
  /** The note that an answer made and that still didn't go out, by its invoice. With another answer it isn't what they want. */
  readonly noteOf = new Map<string, { draft: string; why: Why }>()
  /** Whether the new invoice is for whoever got the wrong one, by its identifier. Two records can be of the same customer. */
  readonly samePerson = new Map<string, boolean>()
  #attempts = new Map<string, Attempt>()

  constructor(member: Member) {
    this.#member = member
  }

  get(id: string): OpenDraft | undefined {
    return this.#drafts.get(id)
  }

  put(id: string, start: Written | Draft): OpenDraft {
    const { company, ask } = this.#member
    const draft = new OpenDraft(
      id,
      {
        save: (revision, content) => ask((entry) => requests.saveDraft(entry, company, id, revision, content)),
        read: () => ask((entry) => requests.getDraft(entry, company, id)),
        check: () => ask((entry) => requests.checkDraft(entry, company, id)),
      },
      start,
    )
    this.#drafts.set(id, draft)
    draft.subscribe(() => this.#look(draft))
    return draft
  }

  /** It was issued, deleted, or has to be read again. */
  drop(id: string): void {
    // What came in of it isn't in the draft nor in the document, so whoever finds that it went out still has to hear of it.
    const received = this.#drafts.get(id)?.state.written.received ?? null
    if (received?.is === 'not_yet') this.notPaid.add(id)
    const amount = partOf(received)
    if (amount !== null) this.parts.set(id, { receipt: crypto.randomUUID(), amount })
    this.#drafts.delete(id)
    this.#mark(id, null)
    this.#markUnsure(id, false)
  }

  attemptOf(id: string): Attempt | null {
    return this.#attempts.get(id) ?? null
  }

  /** The receipt that someone asked for and that may have been issued, of any of these. Another one could be of the same money. */
  receiptOf(documents: readonly string[]): { id: string; of: string[] } | null {
    for (const [id, { what, state }] of this.#attempts) {
      if (what.is === 'receipt' && state !== 'nothing' && what.of.some((it) => documents.includes(it))) return { id, of: [...what.of] }
    }
    return null
  }

  setAttempt(id: string, attempt: Attempt | null): void {
    if (attempt) this.#attempts.set(id, attempt)
    else this.#attempts.delete(id)
    for (const listener of this.#listeners) listener()
  }

  /** The receipt went out, so what they wrote about it is of the past. */
  received(id: string, documents: readonly string[]): void {
    this.payments.delete(id)
    for (const it of documents) {
      this.owed.delete(it)
      this.parts.delete(it)
    }
  }

  /** It was corrected or cancelled, so what was written about it is of the past. */
  forget(id: string): void {
    for (const key of [...this.answers.keys()]) if (key.startsWith(id)) this.answers.delete(key)
    this.noteOf.delete(id)
    this.known.delete(id)
  }

  subscribe = (listener: () => void): (() => void) => {
    this.#listeners.add(listener)
    return () => this.#listeners.delete(listener)
  }

  /** What waits for the person comes first, because nothing else solves it. */
  get stuck(): Stuck | null {
    const all = [...this.#stuck.values()]
    return all.includes('person') ? 'person' : (all[0] ?? null)
  }

  #look(draft: OpenDraft): void {
    if (this.#drafts.get(draft.id) !== draft) return
    const { is } = draft.state.saving
    // Also what someone asked for before this page was loaded.
    this.#markUnsure(draft.id, draft.state.mayBeOut)
    if (!draft.hasUnsaved) this.#mark(draft.id, null)
    else if (is !== 'saving') this.#mark(draft.id, is === 'waiting' ? 'waiting' : 'person')
  }

  #mark(id: string, why: Stuck | null): void {
    if ((this.#stuck.get(id) ?? null) === why) return
    if (why) this.#stuck.set(id, why)
    else this.#stuck.delete(id)
    for (const listener of this.#listeners) listener()
  }

  get isUnsure(): boolean {
    return this.#unsure.size > 0
  }

  get hasAsked(): boolean {
    return [...this.#attempts.values()].some((it) => !it.isThere)
  }

  #markUnsure(id: string, isUnsure: boolean): void {
    if (this.#unsure.has(id) === isUnsure) return
    if (isUnsure) this.#unsure.add(id)
    else this.#unsure.delete(id)
    for (const listener of this.#listeners) listener()
  }

  /** Changes when one of them is saved or may be issued, or stops being so. */
  get stuckOnes(): string {
    return [...this.#stuck.keys(), '', ...this.#unsure].join(' ')
  }

  get hasUnsaved(): boolean {
    return this.unsaved.length > 0
  }

  /** The ones that have something that the server doesn't. */
  get unsaved(): OpenDraft[] {
    return [...this.#drafts.values()].filter((it) => it.hasUnsaved)
  }

  get unsavedText(): string {
    return this.unsaved.map((it) => draftText(it.state.written)).join('\n\n')
  }

  /** Before leaving. `false` if something couldn't be saved. */
  async saveAll(): Promise<boolean> {
    await Promise.all([...this.#drafts.values()].map((it) => it.saver.retry()))
    return !this.hasUnsaved
  }

  /** What was issued never changes, except for being cancelled or printed. This is for comparing the lines. */
  async document({ id }: Pick<DocumentSummary, 'id'>): Promise<Document | null> {
    const known = this.#documents.get(id)
    if (known) return known
    const { company, ask } = this.#member
    const answer = await ask((entry) => requests.getDocument(entry, company, id))
    if (answer.ok) this.#documents.set(id, answer.body)
    return answer.ok ? answer.body : null
  }
}
