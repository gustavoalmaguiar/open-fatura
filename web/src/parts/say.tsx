// SPDX-License-Identifier: AGPL-3.0-or-later
// What only a screen reader has to be told: what changed without the focus going there.
import { useSyncExternalStore } from 'react'

let text = ''
let waiting: string[] = []
let timer: ReturnType<typeof setTimeout> | undefined
const listeners = new Set<() => void>()

function set(next: string): void {
  text = next
  for (const listener of listeners) listener()
}

/** Everything that is said at the same time is read together. */
export function say(what: string | null | undefined): void {
  if (!what || waiting.includes(what)) return
  waiting.push(what)
  clearTimeout(timer)
  // Empty first, or the same text twice wouldn't be read again.
  set('')
  timer = setTimeout(() => {
    set(waiting.join(' '))
    waiting = []
    // Whoever reads the page later doesn't find a total that is no longer that one.
    timer = setTimeout(() => set(''), 5_000)
  }, 80)
}

export function Saying() {
  const said = useSyncExternalStore(
    (listener) => {
      listeners.add(listener)
      return () => listeners.delete(listener)
    },
    () => text,
  )
  return (
    <div className="only-read" role="status">
      {said}
    </div>
  )
}
