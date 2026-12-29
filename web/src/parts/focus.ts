// SPDX-License-Identifier: AGPL-3.0-or-later
import { useLayoutEffect, useRef } from 'react'

/**
 * Puts the focus in something that only appears with what is changing now. It's there at the same time as the
 * field: a moment later, whoever already went to another one would be writing in the wrong place.
 */
export function useFocusNext(): (id: string) => void {
  const next = useRef<string | null>(null)
  useLayoutEffect(() => {
    if (next.current === null) return
    document.getElementById(next.current)?.focus()
    next.current = null
  })
  return (id) => {
    next.current = id
  }
}
