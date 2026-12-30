// SPDX-License-Identifier: AGPL-3.0-or-later
// What is only of whoever asked for it, such as a file, while a page has it. `askMine`, in `keeper.ts`, is how it gets here.
import { useCallback, useEffect, useRef, useState } from 'react'
import { useMember } from './session.tsx'

/**
 * The page lets it go when the session ends or is of someone else, and when they leave the page: a browser can bring a page back as it
 * was. `onGone` is for what isn't only in the page, such as the address of a file.
 */
export function useMine<It>(onGone?: (it: It) => void): readonly [It | null, (it: It | null) => void] {
  const { whenAway } = useMember()
  const [mine, setMine] = useState<It | null>(null)
  const latest = useRef(onGone)
  latest.current = onGone
  const isShown = useRef(true)
  useEffect(() => {
    isShown.current = true
    return () => {
      isShown.current = false
    }
  }, [])
  const set = useCallback((it: It | null) => {
    // They went to another screen before it came, so no page has it.
    if (it !== null && !isShown.current) latest.current?.(it)
    else setMine(() => it)
  }, [])
  useEffect(() => {
    if (mine === null) return
    const drop = () => setMine(null)
    const stop = whenAway(drop)
    addEventListener('pagehide', drop)
    return () => {
      stop()
      removeEventListener('pagehide', drop)
    }
  }, [mine, whenAway])
  // When the page lets it go, another one takes its place, or the screen goes away. A role that changes is none of these.
  useEffect(() => {
    if (mine !== null) return () => latest.current?.(mine)
  }, [mine])
  return [mine, set]
}
