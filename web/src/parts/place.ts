// SPDX-License-Identifier: AGPL-3.0-or-later
import { useLayoutEffect, type RefObject } from 'react'

/** What is fixed at the bottom and at the top of the page. */
const BOTTOM = 76
const TOP = 56

/** Opens a list where there is more room for it, as high as it fits there, and never outside the page. */
export function usePlace(list: RefObject<HTMLElement | null>, isOpen: boolean, size: number): void {
  useLayoutEffect(() => {
    const element = list.current
    const field = element?.parentElement
    if (!isOpen || !element || !field) return
    element.classList.remove('up', 'left')
    element.style.removeProperty('--room')
    const { top, bottom } = field.getBoundingClientRect()
    const [above, below] = [top - TOP, innerHeight - BOTTOM - bottom]
    const height = element.offsetHeight + 8
    const goesUp = height > below && above > below
    element.classList.toggle('up', goesUp)
    // Less the space around the options.
    element.style.setProperty('--room', `${Math.max(goesUp ? above : below, 160) - 16}px`)
    if (element.getBoundingClientRect().right > document.documentElement.clientWidth - 8) element.classList.add('left')
  }, [list, isOpen, size])
}
