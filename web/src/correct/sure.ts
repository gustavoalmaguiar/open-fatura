// SPDX-License-Identifier: AGPL-3.0-or-later
// What issues a note or cancels a document, and can't be undone. If the answer gets lost, the only thing that proves
// that it was done is what the server has afterwards.
import { useEffect, useRef, useState } from 'react'
import { isOfStopped, useOnceOpen, usePlaceOf } from '../company/place.tsx'
import type { Attempt } from '../company/shelf.ts'
import type { Unknown } from '../draft/doubt.tsx'
import { issueForSure, type IssueRequests, type Outcome } from '../draft/issuing.ts'
import type { Still } from '../parts/turn.ts'
import { t } from '../texts/index.ts'

type Tries<Body> = Pick<IssueRequests<Body>, 'find'> & {
  /** What can't be undone goes inside `send`, right before it leaves: before that it may still wait for someone to sign in. */
  issue: (send: Send) => ReturnType<IssueRequests<Body>['issue']>
  what: Attempt['what']
  /** Of whoever asked, from before they asked. */
  still: Still
  /**
   * After a refusal, whether what `find` read is enough to know that nothing was done. It never is for a note: an earlier
   * request can still be on its way, and someone who starts again would make two.
   */
  isProved?: () => boolean
}

export type Send = <Said>(request: () => Promise<Said>) => Promise<Said | typeof NOT_SENT>

/** Nobody is there to read it. */
const NOT_SENT = { ok: false, problem: null, outdated: false } as const

const wait = (milliseconds: number) => new Promise<void>((resolve) => setTimeout(resolve, milliseconds))

/**
 * `run` tries until it knows, and gives `null` if the person already went somewhere else. Leaving stops the tries, because
 * whoever left may be doing something else about the same invoice. What was already sent can't be called back, so what came
 * of it stays in the shelf, by `id`, for whoever comes back. A refusal is an answer, also while nobody knows what happened to
 * the request before it, so the screen always deals with it.
 */
export function useForSure(id: string) {
  const { look, details, shelf } = usePlaceOf()
  const [phase, setPhase] = useState<'ready' | 'working' | 'silence'>('ready')
  const [unknown, setUnknown] = useState<Unknown | null>(() => (shelf.attemptOf(id)?.state === 'unknown' ? { is: 'unknown', problem: null, outdated: false } : null))
  /** Someone asked again, and nothing changed. */
  const [stillUnknown, setStillUnknown] = useState<string | null>(null)
  useOnceOpen(isOfStopped(unknown), () => {
    if (isOfStopped(unknown)) setUnknown({ is: 'unknown', problem: null, outdated: false })
  })
  /** Of the request that is going now. */
  const leaving = useRef<AbortController | null>(null)
  useEffect(
    () => () => {
      leaving.current?.abort()
      const attempt = shelf.attemptOf(id)
      if (attempt) shelf.setAttempt(id, { ...attempt, isThere: false })
    },
    [id, shelf],
  )
  const run = async <Body>({ what, still, issue, find, isProved }: Tries<Body>): Promise<Outcome<Body> | null> => {
    if (phase !== 'ready') return null
    // Of when it was asked: with a slow answer it could have been done in the meantime.
    const hour = t.hour(Date.now() / 1000, details.time_zone)
    setPhase('working')
    setStillUnknown(null)
    leaving.current = new AbortController()
    const { signal: left } = leaving.current
    // Another request may still be without an answer.
    let wasSent = unknown !== null
    const send: Send = async (request) => {
      if (left.aborted) return NOT_SENT
      wasSent = true
      shelf.setAttempt(id, { what, state: 'going', isThere: true })
      return request()
    }
    const said = await issueForSure({ issue: () => issue(send), find, look, wait, onSilence: () => setPhase('silence'), left }, unknown !== null)
    const { problem = null } = said.is === 'unknown' ? said : {}
    const isRefusal = problem !== null && problem.code !== 'internal_error' && problem.code !== 'try_again'
    const outcome: Outcome<Body> = isRefusal && isProved?.() ? { is: 'refused', problem } : said
    const isHere = still()
    if (!wasSent) shelf.setAttempt(id, null)
    else if (outcome.is === 'unknown') shelf.setAttempt(id, { what, state: 'unknown', isThere: isHere })
    // Whoever is here hears it from the screen. Whoever left has to see it when they come back.
    else shelf.setAttempt(id, isHere ? null : { what, state: outcome.is === 'issued' ? 'done' : 'nothing', isThere: false })
    setPhase('ready')
    if (!isHere) return null
    setUnknown(outcome.is === 'unknown' ? outcome : null)
    if (outcome.is === 'unknown' && unknown) setStillUnknown(t.review.stillUnknown(hour))
    return outcome
  }
  return { phase, unknown, stillUnknown, run }
}
