// SPDX-License-Identifier: AGPL-3.0-or-later
// What changed while someone was here. It shows at the top, and on a phone what they pressed is far below, so the page
// goes there. Pressing the same button again isn't having seen it: only the box is.
import { useEffect, useRef, type ReactNode } from 'react'
import { screenChanged } from '../parts/echo.ts'
import { withCents } from '../numbers.ts'
import { Notice } from '../parts/problem.tsx'
import { t } from '../texts/index.ts'
import { leftOf } from './change.ts'
import { Notes, type Known } from './notes.tsx'

/** `count` goes up each time there is something new to read here. With zero nobody is taken from where they are. */
export function News({ count, children }: { count: number; children: ReactNode }) {
  const box = useRef<HTMLDivElement>(null)
  useEffect(() => {
    if (count === 0) return
    screenChanged(true)
    box.current?.focus({ preventScroll: true })
    scrollTo(0, 0)
  }, [count])
  return (
    <div ref={box} className="notices" tabIndex={-1}>
      {children}
    </div>
  )
}

type Props = { number: string; text: string; known: Known; hasSeen: boolean; onSeen: (hasSeen: boolean) => void; label: string; mustSee: boolean }

export function Changed({ number, text, known: { notes, correctable }, hasSeen, onSeen, label, mustSee }: Props) {
  const left = correctable.lines.filter((it) => leftOf(it) !== null)
  return (
    <Notice title={t.correct.changed.title(number)} isUrgent>
      <p>{text}</p>
      {notes.length > 0 && (
        <>
          <p>{t.correct.changed.notes}</p>
          <Notes notes={notes} />
        </>
      )}
      {left.length > 0 && (
        <>
          <p>{t.correct.changed.left}</p>
          <ul>
            {left.map((it) => (
              <li key={it.line_number}>{t.correct.changed.leftOf(it.description, withCents(it.units_left ?? '0', 0), it.unit, it.value_left)}</li>
            ))}
          </ul>
        </>
      )}
      <label className="check">
        <input
          type="checkbox"
          id="confirm-changed"
          checked={hasSeen}
          aria-invalid={mustSee || undefined}
          aria-describedby={mustSee ? 'must-see' : undefined}
          onChange={(event) => onSeen(event.target.checked)}
        />
        <span>{label}</span>
      </label>
      {mustSee && (
        <p id="must-see" className="error">
          {t.review.confirmFirst}
        </p>
      )}
    </Notice>
  )
}
