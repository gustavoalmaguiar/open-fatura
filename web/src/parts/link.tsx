// SPDX-License-Identifier: AGPL-3.0-or-later
import type { ComponentProps } from 'react'
import { go, readRoute } from '../route.ts'

/** A real link, that opens without loading the page again. With Ctrl or Cmd, the browser opens another tab. */
export function Link({ to, onClick, ...rest }: Omit<ComponentProps<'a'>, 'href'> & { to: string }) {
  return (
    <a
      {...rest}
      href={to}
      onClick={(event) => {
        onClick?.(event)
        if (event.defaultPrevented || event.button !== 0 || event.metaKey || event.ctrlKey || event.shiftKey) return
        event.preventDefault()
        const route = readRoute(to)
        if (route.at !== 'nowhere') go(route)
      }}
    />
  )
}
