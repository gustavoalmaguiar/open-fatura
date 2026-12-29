// SPDX-License-Identifier: AGPL-3.0-or-later
// Two people, or two tabs, changed the same thing. Only what both changed is a question.
import { useState } from 'react'
import { usePlaceOf } from '../company/place.tsx'
import type { Draft } from '../contract/types.ts'
import { Button } from '../parts/button.tsx'
import { Radios } from '../parts/field.tsx'
import { Notice } from '../parts/problem.tsx'
import { t } from '../texts/index.ts'
import type { Who } from '../texts/pt.ts'
import { writtenFrom, type Field, type Written } from './content.ts'
import { customerName } from './customer.tsx'
import { lineText } from './line-text.ts'

/** Drafts say the user code. The same person can have two tabs. */
export function whoChanged({ changed_by }: Draft, userCode: string): Who {
  const isMe = changed_by?.kind === 'person' && changed_by.name === userCode
  return isMe ? { is: 'me' } : { is: 'other', name: changed_by?.name ?? null }
}

type Props = {
  written: Written
  theirs: Draft
  fields: Field[]
  onChoose: (choice: Partial<Record<Field, 'mine' | 'theirs'>>) => void
}

export function Conflict({ written, theirs, fields, onChoose }: Props) {
  const { series, userCode } = usePlaceOf()
  const [choice, setChoice] = useState<Partial<Record<Field, 'mine' | 'theirs'>>>({})
  const text = t.draft.conflict
  const who = whoChanged(theirs, userCode)
  const other = writtenFrom(theirs)

  const say = (field: Field, it: Written) => {
    if (field === 'date') return it.date === null ? text.dayOfIssue : t.day(it.date)
    if (field === 'customer') return customerName(it.customer) || t.company.noCustomer
    if (field === 'series_id') return series.find(({ id }) => id === it.series_id)?.code ?? it.series_id
    return it.lines.length === 0 ? text.noLines : it.lines.map(lineText).join('\n')
  }
  const isDone = fields.every((field) => choice[field])
  return (
    <Notice title={text.title(who)} isUrgent>
      <p>{text.text}</p>
      {fields.map((field) => (
        <Radios
          key={field}
          label={text.field[field]}
          value={choice[field] ?? null}
          onChange={(it) => setChoice({ ...choice, [field]: it })}
          options={[
            { value: 'mine', label: `${text.mine}:\n${say(field, written)}` },
            { value: 'theirs', label: `${text.theirs(who)}:\n${say(field, other)}` },
          ]}
        />
      ))}
      <p className="actions">
        <Button isOff={!isDone} onClick={() => onChoose(choice)}>
          {text.done}
        </Button>
      </p>
    </Notice>
  )
}
