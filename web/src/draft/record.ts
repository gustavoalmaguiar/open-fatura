// SPDX-License-Identifier: AGPL-3.0-or-later
// Saves the record of a customer without making two of them and without erasing what someone else corrected. It
// follows the same rules as a draft (docs/contrato.md), once, when the person asks.
import type { Customer, Problem, SaveCustomer, SavedCustomer } from '../contract/types.ts'
import type { AnyAnswer } from './saver.ts'

export type RecordRequests = {
  save: (revision: number | null, body: SaveCustomer) => Promise<AnyAnswer<SavedCustomer>>
  read: () => Promise<AnyAnswer<SavedCustomer>>
}

/** An address is one thing, or one that nobody wrote could come out. */
export const PARTS = {
  code: ['code'],
  nif: ['nif'],
  name: ['name'],
  address: ['address', 'city', 'postal_code', 'country'],
  is_taxable_person: ['is_taxable_person'],
} as const satisfies Record<string, readonly (keyof SaveCustomer)[]>
export type Part = keyof typeof PARTS

export type SavedRecord =
  | { is: 'saved'; saved: SavedCustomer }
  | { is: 'refused'; problem: Problem }
  /** Asking again with the same identifier is safe. */
  | { is: 'silent'; outdated: boolean }
  /** Both changed the same parts, and the person has to choose. */
  | { is: 'conflict'; theirs: SavedCustomer; parts: Part[] }

export const contentOfRecord = ({ id: _, ...rest }: Customer): SaveCustomer => rest

const isSame = (part: Part, a: SaveCustomer, b: SaveCustomer) => PARTS[part].every((field) => a[field] === b[field])
const allParts = Object.keys(PARTS) as Part[]

const pick = (part: Part, from: SaveCustomer): Partial<SaveCustomer> =>
  Object.fromEntries(PARTS[part].map((field) => [field, from[field]]))

/** What the person chose, about what was there when they chose it. */
type Decision = { part: Part; choice: 'mine' | 'theirs'; mine: SaveCustomer; theirs: SaveCustomer }

export class RecordSaver {
  #requests: RecordRequests
  /** What the form started from. `null` if it's new. The form never shows what comes in later, so this never changes. */
  readonly #read: SaveCustomer | null
  /** The last version of the server that this page knows. */
  #there: SavedCustomer | null
  /** What this person already sent from here, saved or without an answer, and which parts of it were theirs. */
  #sent: { body: SaveCustomer; parts: Part[] }[] = []
  #decisions: Decision[] = []

  constructor(requests: RecordRequests, start: SavedCustomer | null) {
    this.#requests = requests
    this.#read = start && contentOfRecord(start.customer)
    this.#there = start
  }

  /** Each part is of whoever changed it. */
  #whose(part: Part, mine: SaveCustomer): 'mine' | 'theirs' | 'both' {
    const there = this.#there && contentOfRecord(this.#there.customer)
    if (!there || isSame(part, mine, there)) return 'mine'
    // The server chose the code, if nobody did.
    if (part === 'code' && mine.code === null) return 'theirs'
    if (this.#sent.some((it) => it.parts.includes(part) && isSame(part, it.body, there))) return 'mine'
    if (this.#read && isSame(part, this.#read, mine)) return 'theirs'
    if (this.#read && isSame(part, this.#read, there)) return 'mine'
    const decided = this.#decisions.filter((it) => it.part === part && isSame(part, it.theirs, there)).at(-1)
    if (!decided) return 'both'
    return decided.choice === 'theirs' && isSame(part, decided.mine, mine) ? 'theirs' : 'mine'
  }

  async save(mine: SaveCustomer): Promise<SavedRecord> {
    // Someone else can change it again in between, but not forever.
    for (let tries = 0; tries < 4; tries += 1) {
      const there = this.#there
      const parts = allParts.filter((part) => this.#whose(part, mine) === 'both')
      if (there && parts.length > 0) return { is: 'conflict', theirs: there, parts }
      const isMine = allParts.filter((part) => this.#whose(part, mine) === 'mine')
      const body = { ...mine }
      for (const part of allParts) if (there && !isMine.includes(part)) Object.assign(body, pick(part, contentOfRecord(there.customer)))

      const answer = await this.#requests.save(there?.revision ?? null, body)
      if (answer.ok) {
        this.#sent.push({ body, parts: isMine })
        this.#there = answer.body
        return { is: 'saved', saved: answer.body }
      }
      if (!answer.problem || answer.problem.code === 'internal_error') this.#sent.push({ body, parts: isMine })
      if (!answer.problem) return { is: 'silent', outdated: answer.outdated }
      if (answer.problem.code !== 'changed_meanwhile') return { is: 'refused', problem: answer.problem }

      const now = await this.#requests.read()
      if (!now.ok) return now.problem ? { is: 'refused', problem: now.problem } : { is: 'silent', outdated: now.outdated }
      this.#there = now.body
    }
    return { is: 'silent', outdated: false }
  }

  /** After a conflict: what the person wrote, or what is there, in the parts that both changed. */
  choose(mine: SaveCustomer, conflict: Extract<SavedRecord, { is: 'conflict' }>, choice: 'mine' | 'theirs'): Promise<SavedRecord> {
    const theirs = contentOfRecord(conflict.theirs.customer)
    this.#decisions.push(...conflict.parts.map((part) => ({ part, choice, mine, theirs })))
    return this.save(mine)
  }
}
