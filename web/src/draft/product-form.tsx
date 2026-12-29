// SPDX-License-Identifier: AGPL-3.0-or-later
// A service or a product that doesn't exist yet, created without leaving the invoice.
import { useRef, useState, type FormEvent } from 'react'
import { usePlaceOf } from '../company/place.tsx'
import * as requests from '../contract/requests.ts'
import type { Product, SaveProduct } from '../contract/types.ts'
import { Button } from '../parts/button.tsx'
import { Field, Radios } from '../parts/field.tsx'
import { Notice, Refused, type Refusal } from '../parts/problem.tsx'
import { useTurn } from '../parts/turn.ts'
import { t } from '../texts/index.ts'

type Props = {
  start: string
  /** The other one is what it was called before they changed it, if nobody knows whether that one was created. */
  onSaved: (product: Product, mayExist: string | null) => void
  /** With what it's called, if it was being created and may exist by now. */
  onCancel: (mayExist: string | null) => void
}

export function ProductForm({ start, onSaved, onCancel }: Props) {
  const { company, ask, shelf } = usePlaceOf()
  const [body, setBody] = useState<SaveProduct>({ code: null, kind: 'S', description: start, unit: '', usual: null })
  const [isWorking, setWorking] = useState(false)
  const [refusal, setRefusal] = useState<Refusal | null>(null)
  /** What had no answer. If they create something else after that, there may be two. */
  const lost = useRef<SaveProduct | null>(null)
  const form = useRef<HTMLFormElement>(null)
  const turn = useTurn()
  const text = t.draft.productForm

  const submit = async (event: FormEvent) => {
    event.preventDefault()
    if (isWorking) return
    setWorking(true)
    setRefusal(null)
    const still = turn.begin()
    const content = { ...body, description: body.description.trim(), unit: body.unit.trim() }
    const answer = await shelf.products.create(content, {
      create: (id) => ask((entry) => requests.saveProduct(entry, company, id, null, content)),
      read: (id) => ask((entry) => requests.getProduct(entry, company, id)),
    })
    setWorking(false)
    // Whoever gave up doesn't get a line behind them.
    if (answer.ok) {
      return void still(() => {
        shelf.products.taken(content)
        const { current: before } = lost
        onSaved(answer.body.product, before && shelf.products.mayExist(before) ? before.description : null)
      })
    }
    if (shelf.products.mayExist(content)) lost.current = content
    setRefusal(answer)
    requestAnimationFrame(() => form.current?.querySelector<HTMLInputElement>('[aria-invalid=true]')?.focus())
  }
  const problem = refusal?.problem ?? null
  const errorOf = (field: string) => problem?.errors.find((it) => it.field === field)?.detail
  const isInField = problem?.code === 'invalid_fields' && problem.errors.some((it) => it.field && it.field in body)
  const isSilent = refusal !== null && !problem && !refusal.outdated

  return (
    <form ref={form} className="record" onSubmit={submit} noValidate>
      <h2>{text.title}</h2>
      {isSilent ? (
        <Notice isUrgent>
          <p>{text.silent}</p>
        </Notice>
      ) : (
        refusal && !isInField && <Refused {...refusal} />
      )}
      <Field
        label={text.description}
        value={body.description}
        onChange={(description) => setBody({ ...body, description })}
        hint={text.descriptionHint}
        error={errorOf('description')}
        autoComplete="off"
        autoFocus={start === ''}
      />
      <Field
        label={text.unit}
        value={body.unit}
        onChange={(unit) => setBody({ ...body, unit })}
        error={errorOf('unit')}
        autoComplete="off"
        autoCapitalize="none"
        // It opens because the person asked for it, and this is what is missing.
        autoFocus={start !== ''}
        className="third"
        hint={
          <span className="quick">
            {text.units.map((unit) => (
              <Button key={unit} aria-pressed={body.unit === unit} onClick={() => setBody({ ...body, unit })}>
                {unit}
              </Button>
            ))}
          </span>
        }
      />
      <Radios
        label={text.kind}
        value={body.kind}
        onChange={(kind) => setBody({ ...body, kind })}
        options={[
          { value: 'S', label: text.service },
          { value: 'P', label: text.product },
        ]}
        error={errorOf('kind')}
      />
      <p className="actions">
        <Button type="submit" look="main" working={isWorking && text.working}>
          {text.create}
        </Button>
        <Button onClick={() => onCancel(isWorking ? body.description.trim() : (lost.current?.description ?? null))}>{t.common.cancel}</Button>
      </p>
    </form>
  )
}
