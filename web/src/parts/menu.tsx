// SPDX-License-Identifier: AGPL-3.0-or-later
// A button that opens a few actions, as in the ARIA pattern for a menu.
import { useEffect, useRef, useState, type KeyboardEvent, type ReactNode } from 'react'
import { usePlace } from './place.ts'

export type Action = { label: string; run: () => void } | { label: string; href: string }

type Props = { id?: string; label: string; className?: string; actions: Action[]; onOpen?: () => void; children: ReactNode }

export function Menu({ id, label, className, actions, onOpen, children }: Props) {
  const [isOpen, setOpen] = useState(false)
  const button = useRef<HTMLButtonElement>(null)
  const list = useRef<HTMLDivElement>(null)
  usePlace(list, isOpen, actions.length)
  useEffect(() => {
    if (isOpen) list.current?.querySelector<HTMLElement>('[role=menuitem]')?.focus()
  }, [isOpen])

  const close = () => {
    setOpen(false)
    button.current?.focus()
  }
  const press = (event: KeyboardEvent) => {
    const items = [...(list.current?.querySelectorAll<HTMLElement>('[role=menuitem]') ?? [])]
    const at = items.indexOf(document.activeElement as HTMLElement)
    const go = (index: number) => {
      event.preventDefault()
      items[(index + items.length) % items.length]?.focus()
    }
    if (event.key === 'ArrowDown') go(at + 1)
    else if (event.key === 'ArrowUp') go(at - 1)
    else if (event.key === 'Home') go(0)
    else if (event.key === 'End') go(-1)
    else if (event.key === 'Tab') setOpen(false)
    else if (event.key === 'Escape') {
      event.preventDefault()
      event.stopPropagation()
      close()
    }
  }
  return (
    <div
      className="around"
      onBlur={(event) => {
        if (!event.currentTarget.contains(event.relatedTarget)) setOpen(false)
      }}
    >
      <button
        ref={button}
        type="button"
        id={id}
        className={className}
        aria-haspopup="menu"
        aria-expanded={isOpen}
        aria-label={label}
        onClick={() => {
          if (!isOpen) onOpen?.()
          setOpen(!isOpen)
        }}
      >
        {children}
      </button>
      {isOpen && (
        <div ref={list} className="list floating menu" role="menu" aria-label={label} onKeyDown={press}>
          {actions.map((it) =>
            'href' in it ? (
              <a key={it.label} role="menuitem" tabIndex={-1} className="option small" href={it.href} target="_blank" rel="noreferrer">
                {it.label}
              </a>
            ) : (
              <button
                key={it.label}
                type="button"
                role="menuitem"
                tabIndex={-1}
                className="option small"
                onClick={() => {
                  close()
                  it.run()
                }}
              >
                {it.label}
              </button>
            ),
          )}
        </div>
      )}
    </div>
  )
}
