// SPDX-License-Identifier: AGPL-3.0-or-later
// What is open in a company. It goes on being saved after the person goes to another screen, or to another company.
import * as requests from '../contract/requests.ts'
import type { Document, DocumentSummary, Draft, SaveProduct, SavedProduct } from '../contract/types.ts'
import type { Written } from '../draft/content.ts'
import { Creations } from '../draft/creations.ts'
import { draftText } from '../draft/line-text.ts'
import { OpenDraft } from '../draft/open.ts'
import type { HowItWentOut } from '../draft/reviewed.ts'
import type { Pending, Stuck } from '../session/keeper.ts'
import type { Member } from '../session/session.tsx'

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
  /** What the page of a document has to say when someone arrives there. */
  arrival: { id: string; how: HowItWentOut | 'already_issued' } | null = null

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
    this.#drafts.delete(id)
    this.#mark(id, null)
    this.#markUnsure(id, false)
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
    this.#markUnsure(draft.id, draft.state.wasLost || draft.state.isAsking)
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
