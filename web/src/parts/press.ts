// SPDX-License-Identifier: AGPL-3.0-or-later
import { useCallback, useEffect, useRef } from 'react'

/**
 * Pressing something takes the focus from the field before it, and what the field then says about itself moves the
 * page: the finger comes up in another place, and nothing happens. So whatever shows after leaving a field waits
 * for the finger to come up. Without a finger down, it's at once.
 */
export function useAfterPress(): (what: () => void) => void {
  const isDown = useRef(false)
  const waiting = useRef<(() => void)[]>([])
  useEffect(() => {
    const down = () => {
      isDown.current = true
    }
    const up = () => {
      isDown.current = false
      // After the click, which comes right behind.
      setTimeout(() => {
        for (const what of waiting.current.splice(0)) what()
      }, 0)
    }
    addEventListener('pointerdown', down, true)
    addEventListener('pointerup', up, true)
    addEventListener('pointercancel', up, true)
    // On a Mac, the menu of the right button takes the finger that comes up, and nobody hears it.
    addEventListener('contextmenu', up, true)
    return () => {
      removeEventListener('pointerdown', down, true)
      removeEventListener('pointerup', up, true)
      removeEventListener('pointercancel', up, true)
      removeEventListener('contextmenu', up, true)
    }
  }, [])
  return useCallback((what) => {
    if (isDown.current) waiting.current.push(what)
    else what()
  }, [])
}
