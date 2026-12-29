// SPDX-License-Identifier: AGPL-3.0-or-later
import { useEffect, useRef } from 'react'

/** Closing or reloading the page now would lose something, so the browser asks first. */
export function useAskBeforeLeaving(wouldLose: () => boolean): void {
  const latest = useRef(wouldLose)
  latest.current = wouldLose
  useEffect(() => {
    const ask = (event: BeforeUnloadEvent) => {
      if (!latest.current()) return
      event.preventDefault()
      // For Chrome before 119.
      event.returnValue = true
    }
    addEventListener('beforeunload', ask)
    return () => removeEventListener('beforeunload', ask)
  }, [])
}
