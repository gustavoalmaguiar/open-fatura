// SPDX-License-Identifier: AGPL-3.0-or-later
import { useLayoutEffect, type RefObject } from 'react'

/** The space that is left around the list. */
const AROUND = 8

/** One option. A phone that lies down always has this much on one side of a field, also with a text above the options. */
const LEAST = 48

/** Where the bar at the bottom begins, if it's over the page. It's higher with bigger letters, and then it can also go away with the page. */
const endOfPage = () => {
  const bar = document.querySelector('.bar')
  const isOver = bar !== null && getComputedStyle(bar).position === 'sticky'
  return (isOver ? Math.min(bar.getBoundingClientRect().top, innerHeight) : innerHeight) - AROUND
}

/** Where the page begins to be seen. The strip above the header goes away with the page, so the header isn't always in the same place. */
const topOfPage = () => Math.max(document.querySelector('header.top')?.getBoundingClientRect().bottom ?? 0, 0) + AROUND

/** Opens a list where there is more room for it, as high as it fits there, and never outside the page. */
export function usePlace(list: RefObject<HTMLElement | null>, isOpen: boolean, size: number | string): void {
  useLayoutEffect(() => {
    const element = list.current
    const field = element?.parentElement
    if (!isOpen || !element || !field) return
    element.classList.remove('up', 'left')
    element.style.removeProperty('--room')
    const { top, bottom } = field.getBoundingClientRect()
    const [above, below] = [top - topOfPage(), endOfPage() - bottom]
    const height = element.offsetHeight + 8
    const goesUp = height > below && above > below
    element.classList.toggle('up', goesUp)
    // Less what is around the options, such as a text above them.
    const options = element.querySelector<HTMLElement>('[role=listbox]')?.offsetHeight ?? 0
    element.style.setProperty('--room', `${Math.max((goesUp ? above : below) - (height - options), LEAST)}px`)
    if (element.getBoundingClientRect().right > document.documentElement.clientWidth - 8) element.classList.add('left')
  }, [list, isOpen, size])
}
