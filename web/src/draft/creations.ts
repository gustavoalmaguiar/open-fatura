// SPDX-License-Identifier: AGPL-3.0-or-later
// Creating something once, also when nobody heard the answer or the person gave up in the middle. An identifier is of one request,
// with what it had in it, and only for as long as nobody knows if it arrived. What was created is never written over from here:
// that is only for whoever opens it to change it.
import type { AnyAnswer } from './saver.ts'

type Requests<Made> = {
  /** Refused with `changed_meanwhile` if there is already something with this identifier. */
  create: (id: string) => Promise<AnyAnswer<Made>>
  read: (id: string) => Promise<AnyAnswer<Made>>
}

type Creation<Made> = {
  id: string
  /** Until the last request ends, also after the person gave up. */
  going: Promise<unknown> | null
  /** It exists, and nobody took it yet. */
  made: Made | null
  /** A request with it had no answer. A refusal of the next one says nothing about that one. */
  wasLost: boolean
}

export class Creations<Content, Made> {
  /** By everything that it has. Something else, however alike, is another one. */
  #all = new Map<string, Creation<Made>>()
  #newId: () => string

  constructor(newId: () => string = () => crypto.randomUUID()) {
    this.#newId = newId
  }

  async create(content: Content, requests: Requests<Made>): Promise<AnyAnswer<Made>> {
    const key = JSON.stringify(content)
    // The same one may still be on its way, from when they gave up on it.
    for (let it = this.#all.get(key); it?.going; it = this.#all.get(key)) await it.going
    const before = this.#all.get(key)
    if (before?.made) return { ok: true, body: before.made }
    const creation: Creation<Made> = { id: before?.id ?? this.#newId(), going: null, made: null, wasLost: before?.wasLost ?? false }
    this.#all.set(key, creation)
    const asking = this.#ask(key, creation, requests)
    creation.going = asking
    return asking
  }

  async #ask(key: string, creation: Creation<Made>, { create, read }: Requests<Made>): Promise<AnyAnswer<Made>> {
    let answer = await create(creation.id)
    // It arrived after all, the time that nobody heard the answer. It's this same content, so there is nothing to write.
    if (!answer.ok && answer.problem?.code === 'changed_meanwhile') {
      creation.wasLost = true
      answer = await read(creation.id)
    }
    creation.going = null
    if (answer.ok) creation.made = answer.body
    // After `internal_error` the server may go on (docs/servidor-http.md).
    else if (!answer.problem || answer.problem.code === 'internal_error') creation.wasLost = true
    // A refusal proves that this request created nothing.
    else if (!creation.wasLost) this.#all.delete(key)
    return answer
  }

  /** The person has it now. Creating one more like it is because they want another one. */
  taken(content: Content): void {
    this.#all.delete(JSON.stringify(content))
  }

  /** Whether this one may exist without anyone having it. */
  mayExist(content: Content): boolean {
    return this.#all.has(JSON.stringify(content))
  }
}
