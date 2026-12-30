// SPDX-License-Identifier: AGPL-3.0-or-later
// A field with a list of what it finds, as in the ARIA pattern for a combobox. The focus never leaves the field.
// Enter takes the option that is marked, and never before the list is there: nobody can choose what they don't see. Tab never
// chooses. If more than one matches, a person has to choose.
import { useEffect, useRef, useState, type KeyboardEvent, type ReactNode } from 'react'
import { usePlace } from './place.ts'
import { t } from '../texts/index.ts'
import { say } from './say.tsx'
import { hasKeyboard } from './title.tsx'

export type Option = {
  id: string
  title: string
  side?: string
  sub?: ReactNode
  /** What was found, or something else that can always be chosen. */
  is: 'found' | 'other'
  isBig?: boolean
  choose: () => void
}

type Props = {
  id: string
  label: string
  hint?: string
  text: string
  onText: (text: string) => void
  options: Option[]
  /** The one that Enter takes before anyone moves. */
  first: string | null
  /** The options are still the ones of another text. */
  isLoading: boolean
  /** Always there, in its own place in the page. */
  isInline: boolean
  listLabel: string
  /** Above the options. */
  message?: ReactNode
  /** How many were found, for who can't see them. */
  found: (many: number) => string
  /** When Enter doesn't know which one. */
  many: string
  error?: string | null | undefined
  describedBy?: string
  onEscape?: (() => void) | undefined
  onFocus?: () => void
  onBlur?: () => void
}

export function Search(props: Props) {
  const { id, label, hint, text, options, first, isLoading, isInline, message, error, describedBy } = props
  const [isAsked, setAsked] = useState(false)
  const [marked, setMarked] = useState<string | null>(null)
  const [hasFocus, setFocus] = useState(false)
  /** Why Enter took nothing. */
  const [doubt, setDoubt] = useState<string | null>(null)
  /** They pressed it before the list was there. */
  const [isEarly, setEarly] = useState(false)
  /** What they had marked isn't in the list any more, so Enter doesn't take another one in its place. */
  const [isLost, setLost] = useState(false)
  /** What was chosen before is also in the field, and that isn't a search. */
  const isSearch = useRef(false)
  const list = useRef<HTMLDivElement>(null)

  const isOpen = isInline || (isAsked && hasFocus)
  const known = options.map((it) => it.id).join(' ')
  // What is marked is what Enter takes, so before the list comes only what they went to with the arrows is.
  const active = options.find((it) => it.id === (marked ?? (isLost || isLoading ? null : first))) ?? null
  usePlace(list, isOpen && !isInline, `${options.length} ${message ? 'message' : ''} ${doubt ?? ''}`)

  useEffect(() => {
    setMarked(null)
    setLost(false)
  }, [text])
  useEffect(() => {
    if (marked === null || options.some((it) => it.id === marked)) return
    setMarked(null)
    setLost(true)
  }, [known])
  useEffect(() => {
    setDoubt(null)
    setEarly(false)
  }, [text])
  // The list is almost always here before anyone could read why. If it isn't, they have to know that it's still coming.
  useEffect(() => {
    if (!isLoading) {
      if (isEarly) setDoubt(null)
      return setEarly(false)
    }
    if (!isEarly) return
    const timer = setTimeout(() => tellWhy(t.draft.search.waiting), 300)
    return () => clearTimeout(timer)
  }, [isLoading, isEarly])

  const tellWhy = (why: string) => {
    setDoubt(why)
    say(why)
  }
  const enter = () => {
    if (isLoading && !active) return setEarly(true)
    if (active) {
      setAsked(false)
      isSearch.current = false
      active.choose()
    } else if (text.trim() !== '' || isLost) {
      setAsked(true)
      tellWhy(isLost ? t.draft.search.lost : props.many)
    }
  }

  const found = options.filter((it) => it.is === 'found').length
  useEffect(() => {
    if (!isLoading && isSearch.current && text.trim() !== '' && document.activeElement?.id === id) say(props.found(found))
  }, [isLoading, text, found])

  useEffect(() => {
    if (!isInline && active && isOpen) document.getElementById(`${id}-${active.id}`)?.scrollIntoView({ block: 'nearest' })
  }, [active?.id, isOpen])

  const press = (event: KeyboardEvent) => {
    if (event.ctrlKey || event.metaKey || event.altKey) return
    if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
      event.preventDefault()
      setAsked(true)
      if (options.length === 0) return
      const at = active ? options.indexOf(active) : -1
      const step = event.key === 'ArrowDown' ? 1 : -1
      const next = at < 0 ? (step > 0 ? 0 : options.length - 1) : (at + step + options.length) % options.length
      setMarked(options[next]?.id ?? null)
    } else if (event.key === 'Enter') {
      event.preventDefault()
      if (!event.repeat) enter()
    } else if (event.key === 'Escape') {
      if (props.onEscape) props.onEscape()
      setAsked(false)
    }
  }

  const notes = [error || doubt ? `${id}-note` : null, describedBy].filter(Boolean).join(' ')
  const isListed = isOpen && options.length > 0
  const isOver = !isInline && isOpen && (options.length > 0 || Boolean(message))
  // An open list is over what is below the field, so why Enter took nothing goes in the list.
  const isInList = isOver && doubt !== null
  const listing = (
    // Pressing in the list doesn't take the focus from the field.
    <div ref={list} className={isInline ? 'list' : 'list floating'} onMouseDown={(event) => event.preventDefault()}>
      {message && <div className="info">{message}</div>}
      {isInList && (
        <p id={`${id}-note`} className="info">
          <span className="error">{doubt}</span>
        </p>
      )}
      {options.length > 0 && (
        <div id={`${id}-list`} role="listbox" aria-label={props.listLabel}>
          {options.map((it, index) => (
            <div
              key={it.id}
              id={`${id}-${it.id}`}
              role="option"
              aria-selected={hasFocus && it === active}
              className={['option', it.isBig && 'big', it.is === 'other' && options[index - 1]?.is === 'found' && 'apart']
                .filter(Boolean)
                .join(' ')}
              onClick={() => {
                setAsked(false)
                isSearch.current = false
                it.choose()
              }}
            >
              <b>{it.title}</b>
              <span className="side">
                {it.side}
                {hasKeyboard() && <kbd className="enter" aria-hidden="true">↵</kbd>}
              </span>
              {it.sub && <div className="sub">{it.sub}</div>}
            </div>
          ))}
        </div>
      )}
    </div>
  )
  return (
    <div className="search">
      <label htmlFor={id}>
        {label} {hint && <span className="soft">{hint}</span>}
      </label>
      <div className="around">
        <input
          id={id}
          className="input"
          type="text"
          role="combobox"
          autoComplete="off"
          spellCheck={false}
          data-1p-ignore
          data-lpignore="true"
          value={text}
          aria-autocomplete="list"
          aria-expanded={isListed}
          aria-controls={isListed ? `${id}-list` : undefined}
          aria-activedescendant={isListed && hasFocus && active ? `${id}-${active.id}` : undefined}
          aria-invalid={error ? true : undefined}
          aria-describedby={notes || undefined}
          onChange={(event) => {
            isSearch.current = true
            setAsked(true)
            props.onText(event.target.value)
          }}
          onClick={() => setAsked(true)}
          onFocus={() => {
            setFocus(true)
            props.onFocus?.()
          }}
          onBlur={() => {
            setFocus(false)
            setAsked(false)
            props.onBlur?.()
          }}
          onKeyDown={press}
        />
        {isOver && listing}
      </div>
      {(error || doubt) && !isInList && (
        <p id={`${id}-note`} className="note">
          <span className="error">{doubt ?? error}</span>
        </p>
      )}
      {isInline && listing}
    </div>
  )
}
