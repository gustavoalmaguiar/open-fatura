// SPDX-License-Identifier: AGPL-3.0-or-later
// A second tap in the same place, right after the screen changed, was meant for what was there before. Without
// this, two taps in "Rever" could issue, and two in "Emitir" could take the original of the PDF. The keyboard
// doesn't need it, because the focus goes to the title of the new screen. In the other screens nothing is lost by
// pressing too soon, and ignoring someone who is quick would be worse.

type Tap = { x: number; y: number; time: number }

const NEAR = 32
const SOON = 1_500

let last: Tap | null = null
let ignored: Tap | null = null
/** Whether something was already pressed in this screen, before what is being pressed now. */
let wasPressed = false
let isPressed = false

export function listenToEchoes(): void {
  addEventListener(
    'click',
    (event) => {
      // Zero is the keyboard, or a screen reader.
      if (event.detail === 0) return
      const time = performance.now()
      const isNear = ignored && Math.hypot(event.clientX - ignored.x, event.clientY - ignored.y) < NEAR
      if (ignored && isNear && time - ignored.time < SOON) {
        ignored.time = time
        event.preventDefault()
        event.stopPropagation()
        return
      }
      ignored = null
      wasPressed = isPressed
      isPressed = true
      last = { x: event.clientX, y: event.clientY, time }
    },
    true,
  )
}

/** Each screen says it when it appears, and whether something there can't be undone. */
export function screenChanged(isForever: boolean): void {
  isPressed = false
  ignored = isForever && last ? { ...last, time: performance.now() } : null
}

/**
 * The second half of a double click that began in the screen before isn't a decision, wherever it lands. The browser
 * counts any two quick presses as one, so inside a screen it says nothing: ticking a box and pressing the button next
 * to it are two decisions.
 */
export const isSecondHalf = ({ detail }: { detail: number }): boolean => detail > 1 && !wasPressed
