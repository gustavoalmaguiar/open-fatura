// SPDX-License-Identifier: AGPL-3.0-or-later
// Saves one part of what the company says of itself. The server has a single revision for all of it, so someone who changed another part
// meanwhile isn't in the way, and someone who changed the same one is.
import type { Company, NewRevision, Problem } from '../contract/types.ts'
import type { AnyAnswer } from '../draft/saver.ts'

export type Saved =
  | { is: 'saved'; revision: number }
  /** Someone else changed this same part. Nothing was saved, and this is how it is. */
  | { is: 'changed'; now: Company }
  | { is: 'refused'; refusal: { problem: Problem | null; outdated?: boolean } }

type Requests<Body> = { save: (revision: number, body: Body) => Promise<AnyAnswer<NewRevision>>; read: () => Promise<AnyAnswer<Company>> }

/** As many as people can be changing it at the same time. */
const TRIES = 4

/** `bodyOf` gives nothing when what it was about is no longer there. Asking for the same twice is safe (docs/contrato.md). */
export async function savePart<Body>(
  { save, read }: Requests<Body>,
  from: Company,
  bodyOf: (now: Company) => Body | null,
  isSamePart: (one: Company, other: Company) => boolean,
): Promise<Saved> {
  let now = from
  let last: Problem | null = null
  for (let tries = 0; tries < TRIES; tries += 1) {
    const body = bodyOf(now)
    if (body === null) return { is: 'changed', now }
    const answer = await save(now.revision, body)
    if (answer.ok) return { is: 'saved', revision: answer.body.revision }
    if (answer.problem?.code !== 'changed_meanwhile') return { is: 'refused', refusal: answer }
    last = answer.problem
    const there = await read()
    if (!there.ok) return { is: 'refused', refusal: there }
    if (!isSamePart(from, there.body)) return { is: 'changed', now: there.body }
    now = there.body
  }
  return { is: 'refused', refusal: { problem: last } }
}
