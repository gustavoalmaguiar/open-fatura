// SPDX-License-Identifier: AGPL-3.0-or-later
import { useCallback, useEffect, useRef, useState } from 'react'
import type { AnyAnswer } from '../draft/saver.ts'
import type { Refusal } from './problem.tsx'

export type Loaded<Body> =
  | { is: 'loading'; body: Body | null }
  | { is: 'ready'; body: Body }
  /** What was there before is still in `body`, if it was of the same key. */
  | { is: 'failed'; body: Body | null; refusal: Refusal }

/** Reads something when `key` changes. `null` reads nothing. What arrives late, for another key, is forgotten. */
export function useLoaded<Body>(key: string | null, request: () => Promise<AnyAnswer<Body>>, keepsOld = false) {
  const [loaded, setLoaded] = useState<Loaded<Body> & { key: string | null }>({ is: 'loading', body: null, key: null })
  const latest = useRef({ key, request })
  latest.current = { key, request }
  const turn = useRef(0)
  const read = useCallback(async (wanted: string) => {
    const mine = ++turn.current
    const answer = await latest.current.request()
    // A newer one was asked for, and an older answer doesn't take its place.
    if (latest.current.key !== wanted || turn.current !== mine) return
    if (answer.ok) setLoaded({ is: 'ready', body: answer.body, key: wanted })
    else setLoaded((old) => ({ is: 'failed', body: old.key === wanted ? old.body : null, refusal: answer, key: wanted }))
  }, [])
  useEffect(() => {
    if (key !== null) void read(key)
  }, [key, read])
  const isOld = loaded.key !== key
  const now: Loaded<Body> = isOld ? { is: 'loading', body: keepsOld ? loaded.body : null } : loaded
  /** It ends when there is an answer. */
  const reload = useCallback(async () => {
    if (latest.current.key !== null) await read(latest.current.key)
  }, [read])
  return [now, reload] as const
}
