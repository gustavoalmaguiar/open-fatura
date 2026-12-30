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
import { hasPayment, partOf } from './received.ts'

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
  const { allSeries, paidSeries, userCode } = usePlaceOf()
  const [choice, setChoice] = useState<Partial<Record<Field, 'mine' | 'theirs'>>>({})
  const text = t.draft.conflict
  const who = whoChanged(theirs, userCode)
  const other = writtenFrom(theirs)

  const codeOf = ({ series_id }: Written) => allSeries.find(({ id }) => id === series_id)?.code ?? series_id
  const say = (field: Field, it: Written) => {
    if (field === 'date') return it.date === null ? text.dayOfIssue : t.day(it.date)
    if (field === 'customer') return customerName(it.customer) || t.company.noCustomer
    if (field === 'series_id') {
      const code = codeOf(it)
      if (paidSeries.length === 0) return code
      const part = partOf(it.received)
      const answer = it.received?.is === 'not_yet' ? t.received.notYet : it.received?.is === 'part' ? t.received.onlyPart(part) : text.notReceived
      // The one of invoices and the one of invoice-receipts can have the same name. What was paid tells them apart, or else its kind does.
      const isOtherKind = codeOf(written) === codeOf(other) && written.series_id !== other.series_id && hasPayment(written.paid) === hasPayment(other.paid)
      const isOther = codeOf(written) !== codeOf(other) || isOtherKind
      const kind = isOtherKind ? `, ${text.kindOf(paidSeries.some(({ id }) => id === it.series_id))}` : ''
      return [it.paid.payments.length > 0 ? t.received.everything(it.paid) : answer, ...(isOther ? [`${text.field.series_id} ${code}${kind}`] : [])].join('\n')
    }
    return it.lines.length === 0 ? text.noLines : it.lines.map(lineText).join('\n')
  }
  const isDone = fields.every((field) => choice[field])
  return (
    <Notice title={text.title(who)} isUrgent>
      <p>{text.text}</p>
      {fields.map((field) => (
        <Radios
          key={field}
          label={field === 'series_id' && paidSeries.length > 0 ? text.received : text.field[field]}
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
