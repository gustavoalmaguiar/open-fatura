// SPDX-License-Identifier: AGPL-3.0-or-later
// The date of the invoice. Almost always it's the day in which it's issued, and then nobody has to write it.
import { useEffect, useState } from 'react'
import type { Day } from '../contract/types.ts'
import { readDay, writeDay } from '../days.ts'
import { Button } from '../parts/button.tsx'
import { Field } from '../parts/field.tsx'
import { useFocusNext } from '../parts/focus.ts'
import { t } from '../texts/index.ts'
import { at } from './found.ts'

type Props = {
  date: Day | null
  today: Day
  /** The first day that the series still takes, if the server said it. */
  first: Day | null
  error: string | null
  onDate: (date: Day | null) => void
  /** Something is written that isn't a day. */
  onWrong: (text: string | null) => void
}

export function DatePart({ date, today, first, error, onDate, onWrong }: Props) {
  const [text, setText] = useState<string | null>(date === null ? null : writeDay(date))
  // Someone else changed it, or the person went back.
  const [known, setKnown] = useState(date)
  if (date !== known) {
    setKnown(date)
    // Without a date, whatever is written there is from before.
    if (text === null || date === null || readDay(text, today) !== date) setText(date === null ? null : writeDay(date))
  }
  const [wasLeft, setLeft] = useState(false)
  const focusNext = useFocusNext()
  const day = text === null ? null : readDay(text, today)
  const isWrong = text !== null && day === null
  // Also when what is in the field came from somewhere else.
  const wrong = isWrong ? text : null
  useEffect(() => onWrong(wrong), [wrong])

  const write = (next: string) => {
    setText(next)
    setLeft(false)
    const read = readDay(next, today)
    if (read !== null && read !== date) {
      setKnown(read)
      onDate(read)
    }
  }
  const automatic = () => {
    setText(null)
    setKnown(null)
    onDate(null)
    focusNext(at.date)
  }

  if (text === null) {
    return (
      <div className="date">
        <p className="label-always">{t.draft.date.label}</p>
        <p>
          {t.draft.date.onIssue(today)}{' '}
          <Button
            look="link"
            id={at.date}
            onClick={() => {
              setText('')
              focusNext(at.date)
            }}
          >
            {t.draft.date.other}
          </Button>
        </p>
        {error && (
          <p className="note">
            <span className="error">{error}</span>
            {first && (
              <Button look="link" onClick={() => write(writeDay(first))}>
                {t.draft.date.use(first)}
              </Button>
            )}
          </p>
        )}
      </div>
    )
  }
  return (
    <div className="date">
      <Field
        id={at.date}
        label={t.draft.date.field}
        value={text}
        onChange={write}
        onBlur={() => {
          setLeft(true)
          if (day !== null) setText(writeDay(day))
        }}
        inputMode="numeric"
        autoComplete="off"
        hint={day !== null ? t.day(day) : t.draft.date.hint}
        error={isWrong && wasLeft && text !== '' ? t.problem.date : error}
      />
      <p>
        {first && error && (
          <>
            <Button look="link" onClick={() => write(writeDay(first))}>
              {t.draft.date.use(first)}
            </Button>{' '}
          </>
        )}
        <Button look="link" onClick={automatic}>
          {t.draft.date.automatic}
        </Button>
      </p>
    </div>
  )
}
