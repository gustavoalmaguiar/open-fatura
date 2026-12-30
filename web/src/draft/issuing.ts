// SPDX-License-Identifier: AGPL-3.0-or-later
// Issues a draft without ever giving two documents to the customer. A sale is always the same draft, so asking
// again is safe. No refusal proves that a request whose answer got lost issued nothing: only the document
// proves that it did (docs/contrato.md).
import type * as requests from '../contract/requests.ts'
import type { Document, Problem } from '../contract/types.ts'
import type { Presence } from '../session/keeper.ts'
import type { AnyAnswer } from './saver.ts'

export type CodeOf<Ask extends (...given: never[]) => Promise<unknown>> = Extract<Awaited<ReturnType<Ask>>, { problem: { code: unknown } }>['problem']['code']
/** Every refusal of what can't be undone. */
export type AskedCode = CodeOf<typeof requests.issueDraft> | CodeOf<typeof requests.cancelDocument> | CodeOf<typeof requests.issueReceipt> | CodeOf<typeof requests.cancelReceipt> | CodeOf<typeof requests.issueReplacement>

export type Outcome<Body = Document> =
  | { is: 'issued'; document: Body }
  /** No answer got lost, so this is what happened. */
  | { is: 'refused'; problem: Problem }
  /** Nothing was asked: it's no longer the same person, or nobody could say who it is. */
  | { is: 'not_asked'; why: Exclude<Presence, 'here'> }
  /**
   * Nobody knows. The person can only come back to this same draft. `problem` is the last refusal, if there was
   * one. If the page is `outdated`, asking again is no use before reloading, and if the company doesn't open, it's no use
   * before someone looks at it.
   */
  | { is: 'unknown'; problem: Problem | null; outdated: boolean; isUnavailable?: true }

export type IssueRequests<Body = Document> = {
  /** Whoever issues goes in the document forever, so this comes before each try, and not only the first. */
  look: () => Promise<Presence>
  issue: () => Promise<AnyAnswer<Body>>
  /** Reads the document with the identifier of the draft. */
  find: () => Promise<AnyAnswer<Body>>
  wait: (milliseconds: number) => Promise<void>
  /**
   * Aborted when the person goes somewhere else, whichever way they go. Nothing is asked after that: they may already be
   * writing in this same draft, or doing the same thing in another way. What was already sent can't be called back.
   */
  left: AbortSignal
  /** To say that it's taking long. */
  onSilence?: () => void
}

const PAUSES = [1_000, 3_000, 8_000]

/** `wasLost` is whether an earlier request of this draft had no answer. */
export async function issueForSure<Body>(requests: IssueRequests<Body>, wasLost: boolean): Promise<Outcome<Body>> {
  let isLost = wasLost
  let last: Problem | null = null
  let outdated = false
  let wasAsked = false
  const rest = (pause: number) => Promise.race([requests.wait(pause), whenLeft(requests.left)])
  for (const pause of [...PAUSES, null]) {
    const presence = requests.left.aborted ? 'away' : await requests.look()
    if (presence === 'away' || requests.left.aborted) return isLost ? { is: 'unknown', problem: last, outdated } : { is: 'not_asked', why: 'away' }
    if (presence === 'unavailable') {
      return isLost ? { is: 'unknown', problem: last, outdated, isUnavailable: true } : { is: 'not_asked', why: 'unavailable' }
    }
    if (presence === 'silent') {
      if (pause === null) break
      requests.onSilence?.()
      await rest(pause)
      continue
    }
    wasAsked = true
    const answer = await requests.issue()
    if (answer.ok) return { is: 'issued', document: answer.body }
    last = answer.problem
    if (!answer.problem) {
      isLost = true
      outdated = answer.outdated
      if (outdated) break
    } else if (answer.problem.code === 'internal_error') isLost = true
    else if (answer.problem.code !== 'try_again') break
    if (pause === null) break
    if (isLost) requests.onSilence?.()
    await rest(Math.max(pause, (answer.problem?.retry_after ?? 0) * 1000))
  }
  if (!isLost && last) return { is: 'refused', problem: last }
  if (!isLost && !wasAsked) return { is: 'not_asked', why: 'silent' }
  return find(requests, last, outdated)
}

const whenLeft = (left: AbortSignal) =>
  new Promise<void>((resolve) => {
    if (left.aborted) resolve()
    else left.addEventListener('abort', () => resolve(), { once: true })
  })

async function find<Body>(requests: IssueRequests<Body>, problem: Problem | null, outdated: boolean): Promise<Outcome<Body>> {
  const answer = await requests.find()
  return answer.ok ? { is: 'issued', document: answer.body } : { is: 'unknown', problem, outdated }
}
