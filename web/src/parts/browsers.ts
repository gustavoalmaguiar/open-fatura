// SPDX-License-Identifier: AGPL-3.0-or-later
// Where the browsers don't agree about the focus.

// WebKit gives the focus to nothing when a button, a box or a radio is clicked, and the other browsers give it to what was clicked. Without
// it, the next key goes to no one: Ctrl+Enter doesn't review the invoice, the arrows don't move in a list that was just opened, and nothing
// tells that list to close.
const PRESSED = 'button, input[type=checkbox], input[type=radio]'

/** What gets the focus when this is pressed: also the box or the radio of a label. */
function pressedAt(target: EventTarget | null): HTMLElement | null {
  if (!(target instanceof Element)) return null
  const control = target.closest('label')?.control
  return target.closest<HTMLElement>(PRESSED) ?? (control?.matches(PRESSED) ? control : null)
}

export function focusWhatIsPressed(): void {
  // The others already do it. In Firefox, stopping the press would also stop how a button looks while it's down.
  if (navigator.vendor !== 'Apple Computer, Inc.') return
  document.addEventListener('mousedown', (event) => {
    // A list keeps the focus in its field, and says so by stopping this one.
    const pressed = event.defaultPrevented || event.button !== 0 ? null : pressedAt(event.target)
    if (!pressed) return
    // It would take the focus from whatever has it. An open list closes with that, and then the click on its own button opens it again.
    event.preventDefault()
    if (!pressed.contains(document.activeElement)) pressed.focus({ preventScroll: true })
  })
}

/** Firefox leaves what gets the focus where it is if a part of it shows, also when the rest is below a bar (WCAG 2.2, 2.4.11). */
export function showWhatHasTheFocus(): void {
  /** With a finger down, nothing can move under it. */
  let isByKeyboard = false
  document.addEventListener('keydown', ({ key }) => void (isByKeyboard = key === 'Tab'), true)
  document.addEventListener('pointerdown', () => void (isByKeyboard = false), true)
  document.addEventListener('focusin', ({ target }) => {
    if (isByKeyboard && target instanceof Element) target.scrollIntoView({ block: 'nearest', inline: 'nearest' })
  })
}
