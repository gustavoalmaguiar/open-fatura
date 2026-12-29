// SPDX-License-Identifier: AGPL-3.0-or-later
import { createContext, useContext, useEffect, useRef, type ReactNode } from 'react'
import { t } from '../texts/index.ts'
import { screenChanged } from './echo.ts'

/** The name of the company, for whoever has several open. It comes first, because a tab only shows the beginning. */
export const InCompany = createContext<string | null>(null)

type TitleProps = {
  children: string
  takesFocus?: boolean
  /** Something in this screen can't be undone, so a tap that was for the one before doesn't count. */
  isForever?: boolean
}

/**
 * The name of the screen. It takes the focus when the screen appears, so that a screen reader says where the person
 * is, and so that one more Enter does nothing. A screen that begins with a field says `takesFocus={false}`.
 */
export function Title({ children, takesFocus = true, isForever = false }: TitleProps) {
  const heading = useRef<HTMLHeadingElement>(null)
  const company = useContext(InCompany)
  useEffect(() => {
    const before = document.title
    document.title = company === null ? `${children} · ${t.app}` : `${company} · ${children}`
    return () => {
      document.title = before
    }
  }, [children, company])
  useEffect(() => {
    screenChanged(isForever)
    if (takesFocus) heading.current?.focus({ preventScroll: true })
    // A field that already has the focus is where the person asked to go, and it's already in view.
    else if (document.activeElement && document.activeElement !== document.body) return
    scrollTo(0, 0)
    // Only when the screen appears. A title that changes while someone writes never takes the focus.
  }, [])
  return (
    <h1 ref={heading} tabIndex={-1}>
      {children}
    </h1>
  )
}

/** With a mouse there is a keyboard. With a finger, a focus opens the one on the screen. */
export const hasKeyboard = (): boolean => matchMedia('(pointer: fine)').matches

export function Loading({ children }: { children?: ReactNode }) {
  return (
    <div className="loading" aria-busy="true">
      <span className="only-read" role="status">
        {t.common.loading}
      </span>
      {children}
    </div>
  )
}
