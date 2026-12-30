// SPDX-License-Identifier: AGPL-3.0-or-later
import { useLayoutEffect, useRef, type MouseEvent, type SyntheticEvent } from 'react'
import { beginTurn } from './turn.ts'

type OfField = SyntheticEvent<HTMLInputElement>
type OfPointer = MouseEvent<HTMLInputElement>
/** In pixels. A hand always moves a little, and whoever chooses a part of an amount goes further. */
const STILL = 6
/** Where a field without the focus is being pressed. */
let pressed: { field: Element; x: number; y: number } | null = null
/** The field that had the focus when the person went to another tab. */
let left: Element | null = null
/** For `selectsWhole`: what happens outside of a field, and only the window hears. */
export function watchFields(): void {
  // Also when the finger comes up somewhere else, or was only going through the page.
  for (const end of ['mouseup', 'pointercancel']) addEventListener(end, () => void (pressed = null))
  // The window gives the focus back to the field where it was. That isn't going to it: they are still in the middle of what they wrote.
  addEventListener('blur', () => void (left = document.activeElement))
  // Some give it to the window first, and others to the field.
  addEventListener('focus', () => void setTimeout(() => (left = null), 100))
}
/** Whether this field lost the focus only because the person went to another tab. */
export const isStillThere = (field: Element): boolean => document.activeElement === field

/**
 * For a field where writing takes the place of what is there, as with an amount. The browsers put the cursor where it was pressed after all
 * that was selected, and then whoever writes 5 over a quantity of 12 gets 512. A second press is for correcting a part of it.
 */
export const selectsWhole = {
  onPointerDown: ({ currentTarget: field, clientX: x, clientY: y }: OfPointer) => void (pressed = document.activeElement === field ? null : { field, x, y }),
  onFocus: ({ currentTarget }: OfField) => {
    // While it's pressed there is still a part to choose, and it would begin at the wrong end.
    if (left !== currentTarget && pressed?.field !== currentTarget) currentTarget.select()
  },
  // They do it when the finger comes up, and only then can it be stopped.
  onMouseUp: (event: OfPointer) => {
    const { currentTarget: field, clientX, clientY } = event
    if (pressed?.field !== field) return
    // Going further without going over any letter chooses nothing, and then it's as if they hadn't moved.
    const isPart = field.selectionStart !== field.selectionEnd && Math.hypot(clientX - pressed.x, clientY - pressed.y) >= STILL
    if (isPart) return
    event.preventDefault()
    field.select()
  },
}

/**
 * Gives the focus to something, and shows where it begins: what it has to say is there. Firefox leaves it where it is if a part of it
 * shows, and then nothing seems to happen.
 */
export function goToElement(element: HTMLElement): void {
  element.focus()
  const { top, height } = element.getBoundingClientRect()
  // The room that the bars take (styles/base.css).
  const bar = Number.parseFloat(getComputedStyle(document.documentElement).scrollPaddingTop) || 0
  if (height < innerHeight / 2) element.scrollIntoView({ block: 'nearest' })
  else if (top < bar || top > innerHeight / 2) element.scrollIntoView({ block: 'start' })
}

/**
 * Puts the focus in something that only appears with what is changing now. It's there at the same time as the
 * field: a moment later, whoever already went to another one would be writing in the wrong place.
 */
export function useFocusNext(): (id: string) => void {
  const next = useRef<string | null>(null)
  useLayoutEffect(() => {
    if (next.current === null) return
    const element = document.getElementById(next.current)
    if (element) goToElement(element)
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
        if (it) goToElement(it)
        if (selects && it instanceof HTMLInputElement) it.select()
      })
    })
}
