// SPDX-License-Identifier: AGPL-3.0-or-later
// One number that the law wants next to who does some trade: a licence, a register. It depends on the trade, and not on the kind of company.
import { useState } from 'react'
import type { Registration } from '../contract/types.ts'
import { ChoiceField } from '../parts/choice.tsx'
import { Field } from '../parts/field.tsx'
import { t } from '../texts/index.ts'
import { DataForm, problemsOf, useDataForm } from './data-form.tsx'
import { DataScreen, nameOf, useParticulars } from './data.tsx'
import { activityOf, isSameOne, withOne, workOf, type Trade } from './particulars.ts'
import { usePlaceOf } from './place.tsx'

const text = t.data.registrations

/** `line` counts from 1, as in the list. */
export function RegistrationScreen({ line }: { line: number | null }) {
  const { role, details } = usePlaceOf()
  // The one that they chose, also if the list changes while they write.
  const [was] = useState(() => (line === null ? null : (details.particulars.registrations?.[line - 1] ?? null)))
  // This version can't say what an unknown one is, so nobody changes it here.
  const isThere = line === null || (was !== null && workOf(was.activity) !== null)
  return role === 'admin' && isThere ? <RegistrationForm was={was} /> : <DataScreen />
}

function RegistrationForm({ was }: { was: Registration | null }) {
  const save = useParticulars()
  const before = was && workOf(was.activity)
  const [trade, setTrade] = useState<Trade | null>(before?.trade ?? null)
  const [of, setOf] = useState(before?.of ?? '')
  const [number, setNumber] = useState(was?.number ?? '')
  const hasOf = trade === 'producer' || trade === 'local_lodging' || trade === 'other'
  const it: Registration | null = trade && { activity: activityOf({ trade, of }), number: number.trim() }
  const isMissing = { trade: trade === null, of: hasOf && of.trim() === '', number: number.trim() === '' }
  /** `from` is what they saw. If they were told that the one from before is gone and save again, it's one more. */
  const listOf = (from: Registration[] | null, now = from) => withOne(now, was && from?.some((one) => isSameOne(one, was)) ? was : null, it)
  const data = useDataForm({
    isRight: () => !Object.values(isMissing).some(Boolean),
    save: (from) =>
      save(
        from,
        ({ particulars }) => {
          const registrations = listOf(from.particulars.registrations, particulars.registrations)
          return registrations && { particulars: { ...particulars, registrations }, confirms_equity: false }
        },
        // Whether it's still there is what matters, and `listOf` says it.
        () => true,
      ),
    saved: () => ({ part: 'registration', isAddress: false }),
  })
  const { base, wasTried, refusal } = data
  const sent = listOf(base.particulars.registrations) ?? []
  const mine = it === null ? 0 : sent.lastIndexOf(it) + 1
  const problems = problemsOf(refusal)
  const isMine = (field: string) => problems.find((one) => one.field === `registrations.${field}` && one.line === mine)?.detail
  const errorOf = (field: keyof typeof isMissing) => (wasTried && isMissing[field] ? text.missing[field] : null)
  const change = <Value,>(set: (value: Value) => void) => (value: Value) => {
    data.touch()
    set(value)
  }
  return (
    <DataForm
      title={was ? text.change : text.add}
      data={data}
      isInFields={problems.length > 0 && problems.every((one) => one.line === mine && (one.field === 'registrations.number' || (one.field === 'registrations.activity' && hasOf)))}
      factsOf={({ particulars: { registrations } }) => (
        <ul>
          {(registrations ?? []).map((one, i) => (
            <li key={i}>
              {nameOf(one) ?? text.newer}, {one.number}
            </li>
          ))}
        </ul>
      )}
      button={was ? t.data.save : text.addButton}
    >
      <ChoiceField
        id="data-trade"
        label={text.trade}
        value={trade}
        groups={[{ options: (Object.keys(text.trades) as Trade[]).map((value) => ({ value, label: text.trades[value] })) }]}
        onChange={change((value: string) => {
          setTrade(value as Trade)
          // What a producer produces isn't the name of a house.
          if (value !== trade) setOf('')
        })}
        hint={trade === 'producer' ? text.producerHint : null}
        error={errorOf('trade')}
      />
      {trade === 'producer' && (
        <ChoiceField
          id="data-producer-of"
          label={text.producerOf}
          value={of || null}
          groups={[{ options: Object.entries(text.products).map(([value, product]) => ({ value, ...product })) }]}
          onChange={change(setOf)}
          error={errorOf('of') ?? isMine('activity')}
        />
      )}
      {(trade === 'local_lodging' || trade === 'other') && (
        <Field
          key={trade}
          label={trade === 'other' ? text.otherName : text.lodging}
          hint={trade === 'other' ? text.otherNameHint : text.lodgingHint}
          value={of}
          onChange={change(setOf)}
          error={errorOf('of') ?? isMine('activity')}
          autoComplete="off"
        />
      )}
      <Field
        label={trade === 'producer' ? text.producerNumber : text.number}
        hint={trade === 'producer' ? text.producerNumberHint : undefined}
        value={number}
        onChange={change(setNumber)}
        error={errorOf('number') ?? isMine('number')}
        className="third"
        autoComplete="off"
        autoCapitalize="characters"
        spellCheck={false}
      />
    </DataForm>
  )
}
