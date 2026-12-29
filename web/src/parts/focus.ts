// SPDX-License-Identifier: AGPL-3.0-or-later
import { useLayoutEffect, useRef } from 'react'
import { beginTurn } from './turn.ts'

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

/**
 * For taking the cursor to what is wrong, when an answer says it. Call it before waiting, and what it gives moves the cursor only if
 * the person did nothing meanwhile: whoever is already writing would have the next letters in another field.
 */
export function cursorAfter(): (field: () => HTMLElement | null | undefined, selects?: boolean) => void {
  const still = beginTurn('anything')
  const before = document.activeElement
  return (field, selects = false) =>
    // The field only says that it's wrong once it's drawn.
    void requestAnimationFrame(() => {
      const now = document.activeElement
      if (now !== before && now !== document.body) return
      still(() => {
        const it = field()
        it?.focus()
        if (selects && it instanceof HTMLInputElement) it.select()
      })
    })
}
