// SPDX-License-Identifier: AGPL-3.0-or-later
import type { ComponentProps, MouseEvent } from 'react'

type Props = Omit<ComponentProps<'button'>, 'disabled'> & {
  /** `main` appears once in each screen. */
  look?: 'main' | 'neutral' | 'link' | 'danger'
  /** What to say while it works. The button keeps its place, and can't be pressed again. */
  working?: string | false | undefined
  /** It says why somewhere else, so it can still have the focus. */
  isOff?: boolean
}

export function Button({ look = 'neutral', working, isOff, className, onClick, children, type = 'button', ...rest }: Props) {
  const press = (event: MouseEvent<HTMLButtonElement>) => {
    if (working || isOff) event.preventDefault()
    else onClick?.(event)
  }
  return (
    <button
      {...rest}
      type={type}
      className={[look === 'link' ? 'link' : `button ${look}`, className].filter(Boolean).join(' ')}
      aria-disabled={working || isOff ? true : undefined}
      onClick={press}
      onKeyDown={(event) => {
        // A key that stays down never presses twice.
        if (event.key === 'Enter' && event.repeat) event.preventDefault()
        rest.onKeyDown?.(event)
      }}
    >
      {working || children}
    </button>
  )
}
