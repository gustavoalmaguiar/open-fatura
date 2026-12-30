// SPDX-License-Identifier: AGPL-3.0-or-later
// One value out of a short list, as in the ARIA pattern for a combobox that only selects.
import { useEffect, useRef, useState, type KeyboardEvent } from 'react'
import { t } from '../texts/index.ts'
import { usePlace } from './place.ts'

export type Group = { label?: string; options: { value: string; label: string; sub?: string }[] }

type Props = {
  id: string
  /** The names of the field: a column, a line, a label. */
  labelledBy: string
  value: string | null
  groups: Group[]
  onChange: (value: string) => void
  /** Enter, when it's closed and already has a value. */
  onNext?: () => void
  describedBy?: string | undefined
  isWrong?: boolean
  isOdd?: boolean
}

type FieldProps = Omit<Props, 'labelledBy' | 'describedBy' | 'isWrong'> & { label: string; hint?: string | null | undefined; error?: string | null | undefined }

/** One with its name on top and what is wrong with it right below, as in a `Field`. */
export function ChoiceField({ label, hint, error, id, ...choice }: FieldProps) {
  return (
    <div className="field">
      <span id={`${id}-label`} className="label-always">
        {label}
      </span>
      <Choice {...choice} id={id} labelledBy={`${id}-label`} describedBy={hint || error ? `${id}-note` : undefined} isWrong={!!error} />
      {(hint || error) && (
        <p id={`${id}-note`} className="note">
          {error ? <span className="error">{error}</span> : hint}
        </p>
      )}
    </div>
  )
}

const plain = (text: string) => text.normalize('NFD').replace(/\p{M}/gu, '').toLowerCase()

export function Choice({ id, labelledBy, value, groups, onChange, onNext, describedBy, isWrong, isOdd }: Props) {
  const options = groups.flatMap((it) => it.options)
  const chosen = options.findIndex((it) => it.value === value)
  const [isOpen, setOpen] = useState(false)
  const [at, setAt] = useState(-1)
  const list = useRef<HTMLDivElement>(null)
  const typed = useRef({ text: '', time: 0 })
  usePlace(list, isOpen, options.length)

  useEffect(() => {
    if (isOpen && at >= 0) document.getElementById(`${id}-${at}`)?.scrollIntoView({ block: 'nearest' })
  }, [isOpen, at, id])

  const open = () => {
    setAt(chosen)
    setOpen(true)
  }
  const choose = (index: number) => {
    const option = options[index]
    setOpen(false)
    if (option) onChange(option.value)
  }
  const press = (event: KeyboardEvent) => {
    if (event.ctrlKey || event.metaKey || event.altKey) return
    const last = options.length - 1
    if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
      event.preventDefault()
      if (!isOpen) return open()
      setAt(event.key === 'ArrowDown' ? (at >= last ? 0 : at + 1) : at <= 0 ? last : at - 1)
    } else if (event.key === 'Home' || event.key === 'End') {
      if (!isOpen) return
      event.preventDefault()
      setAt(event.key === 'Home' ? 0 : last)
    } else if (event.key === 'Enter' || event.key === ' ') {
      event.preventDefault()
      if (event.repeat) return
      if (isOpen && at >= 0) choose(at)
      else if (isOpen) setOpen(false)
      else if (event.key === 'Enter' && chosen >= 0 && onNext) onNext()
      else open()
    } else if (event.key === 'Escape' && isOpen) {
      event.preventDefault()
      event.stopPropagation()
      setOpen(false)
    } else if (/^[\p{L}\d]$/u.test(event.key)) {
      event.preventDefault()
      const now = performance.now()
      const text = plain((now - typed.current.time < 700 ? typed.current.text : '') + event.key)
      typed.current = { text, time: now }
      const index = options.findIndex((it) => plain(it.label).startsWith(text))
      if (!isOpen) setOpen(true)
      if (index >= 0) setAt(index)
    }
  }

  let index = -1
  return (
    <div className="around">
      <button
        type="button"
        id={id}
        role="combobox"
        aria-haspopup="listbox"
        aria-expanded={isOpen}
        aria-controls={isOpen ? `${id}-list` : undefined}
        aria-activedescendant={isOpen && at >= 0 ? `${id}-${at}` : undefined}
        aria-labelledby={`${labelledBy} ${id}`}
        aria-describedby={describedBy}
        aria-invalid={isWrong || undefined}
        className={`input choice ${isOdd ? 'odd' : ''}`}
        onClick={() => (isOpen ? setOpen(false) : open())}
        onBlur={() => setOpen(false)}
        onKeyDown={press}
      >
        {options[chosen]?.label ?? t.common.choose}
      </button>
      {isOpen && (
        <div ref={list} className="list floating choices" onMouseDown={(event) => event.preventDefault()}>
          <div id={`${id}-list`} role="listbox" aria-labelledby={labelledBy}>
            {groups.map((group, i) => (
              <div key={i} role="group" aria-labelledby={group.label ? `${id}-group-${i}` : undefined}>
                {group.label && (
                  <div id={`${id}-group-${i}`} className="group" role="presentation">
                    {group.label}
                  </div>
                )}
                {group.options.map((it) => {
                  index += 1
                  const mine = index
                  return (
                    <div
                      key={it.value}
                      id={`${id}-${mine}`}
                      role="option"
                      aria-selected={mine === chosen}
                      className={`option small ${mine === at ? 'active' : ''}`}
                      onClick={() => choose(mine)}
                    >
                      <b>{it.label}</b>
                      {it.sub && <div className="sub">{it.sub}</div>}
                    </div>
                  )
                })}
              </div>
            ))}
          </div>
        </div>
      )}
    </div>
  )
}
