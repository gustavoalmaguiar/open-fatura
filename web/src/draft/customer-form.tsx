// SPDX-License-Identifier: AGPL-3.0-or-later
// The record of a customer, created or corrected without leaving the invoice. A record is never deleted, so before
// making another one with the same NIF or the same name, the person sees the one that exists.
import { useEffect, useRef, useState, type FormEvent } from 'react'
import { usePlaceOf } from '../company/place.tsx'
import * as requests from '../contract/requests.ts'
import type { Customer, Problem, SaveCustomer, SavedCustomer } from '../contract/types.ts'
import { Button } from '../parts/button.tsx'
import { Field, Radios } from '../parts/field.tsx'
import { cursorAfter } from '../parts/focus.ts'
import { Notice, Refused, type Refusal } from '../parts/problem.tsx'
import { Loading } from '../parts/title.tsx'
import { useTurn, type Still } from '../parts/turn.ts'
import { whoIs } from '../parts/who.ts'
import { t } from '../texts/index.ts'
import { plain } from './content.ts'
import { contentOfRecord, RecordSaver, type SavedRecord } from './record.ts'

export type Values = Record<'nif' | 'name' | 'address' | 'postal_code' | 'city' | 'country', string> & {
  buysAs: 'company' | 'private' | 'unknown'
}

const NEW: Values = { nif: '', name: '', address: '', postal_code: '', city: '', country: 'PT', buysAs: 'unknown' }

const valuesOf = (it: Customer): Values => ({
  nif: it.nif ?? '',
  name: it.name ?? '',
  address: it.address ?? '',
  postal_code: it.postal_code ?? '',
  city: it.city ?? '',
  country: it.country ?? '',
  buysAs: it.is_taxable_person === null ? 'unknown' : it.is_taxable_person ? 'company' : 'private',
})

/** `1000001` is `1000-001`, in Portugal. */
const postalCode = (text: string, country: string) =>
  country === 'PT' && /^\d{7}$/.test(text) ? `${text.slice(0, 4)}-${text.slice(4)}` : text

function bodyOf(values: Values, code: string | null): SaveCustomer {
  const text = (it: string) => it.trim() || null
  const country = values.country.trim().toUpperCase()
  return {
    code,
    nif: values.nif.replace(/\s/g, '') || null,
    name: text(values.name),
    address: text(values.address),
    city: text(values.city),
    postal_code: text(postalCode(values.postal_code.trim(), country)),
    country: country || null,
    is_taxable_person: values.buysAs === 'unknown' ? null : values.buysAs === 'company',
  }
}


/** What someone gave up on after asking for it: another record, or a change in one. */
export type Sent = { is: 'new' | 'changed'; name: string }
type Props = {
  /** Whoever exists, or what was already written of someone new. */
  start: Customer | (Pick<Values, 'name' | 'nif'> & Partial<Values>)
  /** What they already said that is different in the record that exists. */
  change?: Partial<Values> | undefined
  onSaved: (customer: Customer, isOther: boolean) => void
  /** What the record has now, also after they gave up on changing it: what was already asked for is still saved. */
  onRecord: (customer: Customer) => void
  /** With what had already been asked for by then, if anything had. */
  onCancel: (sent: Sent | null) => void
}

export function CustomerForm({ start, change, onSaved, onRecord, onCancel }: Props) {
  const { company, ask } = usePlaceOf()
  const known = 'id' in start ? start : null
  const [values, setValues] = useState<Values>('id' in start ? { ...valuesOf(start), ...change } : { ...NEW, ...start })
  /** `null` until it's read. Someone new has nothing to read. */
  const [record, setRecord] = useState<SavedCustomer | 'new' | null>(known ? null : 'new')
  const [refusal, setRefusal] = useState<Refusal | null>(null)
  const id = known && record !== 'new' ? known.id : null

  useEffect(() => {
    if (!known) return
    let isHere = true
    void ask((entry) => requests.getCustomer(entry, company, known.id)).then((answer) => {
      if (!isHere) return
      if (!answer.ok) return setRefusal(answer)
      setRecord(answer.body)
      setValues({ ...valuesOf(answer.body.customer), ...change })
    })
    return () => {
      isHere = false
    }
    // What they said doesn't change while the form is open.
  }, [known, company, ask])

  if (refusal && record === null) {
    return (
      <Refused {...refusal}>
        <p className="actions">
          <Button onClick={() => onCancel(null)}>{t.common.cancel}</Button>
        </p>
      </Refused>
    )
  }
  if (record === null) return <Loading />
  return (
    <Fields
      // Another record has another identifier.
      key={id ?? 'new'}
      record={record === 'new' ? null : record}
      startsAtName={change !== undefined}
      values={values}
      onValues={setValues}
      onSaved={(it) => onSaved(it, known !== null && it.id !== known.id)}
      onRecord={onRecord}
      onCancel={onCancel}
      onAnother={() => setRecord('new')}
    />
  )
}

type FieldsProps = {
  record: SavedCustomer | null
  /** The name is what is missing. */
  startsAtName: boolean
  values: Values
  onValues: (values: Values) => void
  onSaved: (customer: Customer) => void
  onRecord: Props['onRecord']
  onCancel: Props['onCancel']
  onAnother: () => void
}

function Fields({ record, startsAtName, values, onValues, onSaved, onRecord, onCancel, onAnother }: FieldsProps) {
  const { company, ask, shelf } = usePlaceOf()
  const [id] = useState(() => record?.customer.id ?? crypto.randomUUID())
  const [saver] = useState(
    () =>
      new RecordSaver(
        {
          save: (revision, body) => ask((entry) => requests.saveCustomer(entry, company, id, revision, body)),
          read: () => ask((entry) => requests.getCustomer(entry, company, id)),
        },
        record,
      ),
  )
  const [isWorking, setWorking] = useState(false)
  /** It was already asked for, so giving up doesn't call it back. */
  const [wasSent, setSent] = useState(false)
  /** An answer got lost, and what comes after it doesn't say what happened to that one. */
  const wasLost = useRef(false)
  /** It was saved, and they had already changed something else in it. */
  const [isBehind, setBehind] = useState(false)
  const latest = useRef(values)
  latest.current = values
  const [result, setResult] = useState<Exclude<SavedRecord, { is: 'saved' }> | null>(null)
  const [same, setSame] = useState<{ customer: Customer; by: 'nif' | 'name' } | null>(null)
  /** Nobody knows if this customer already exists. */
  const [isUnseen, setUnseen] = useState(false)
  const form = useRef<HTMLFormElement>(null)
  const sawTheSame = useRef(new Set<string>())
  const text = t.draft.customerForm

  useEffect(() => {
    const [first, second] = ['nif', 'name'].map((it) => form.current?.querySelector<HTMLInputElement>(`#customer-${it}`))
    if (record && !startsAtName) form.current?.querySelector<HTMLInputElement>('input:not([readonly])')?.focus()
    else (values.nif && second ? second : first)?.focus()
    // Only when it opens.
  }, [])

  const isLocked = record?.has_documents ?? false
  const hadNif = record?.customer.nif != null
  const locksNif = isLocked && hadNif
  const locksName = isLocked && !hadNif && values.nif.trim() === ''

  const problem: Problem | null = result?.is === 'refused' ? result.problem : null
  const errorOf = (field: string) => problem?.errors.find((it) => it.field === field)?.detail
  const set = (field: keyof Values) => (value: string) => {
    onValues({ ...values, [field]: value })
    setSame(null)
    setUnseen(false)
  }

  /** The one with this NIF, or with this name. The person sees each one once. `unseen` if the search failed. */
  const findTheSame = async (body: SaveCustomer): Promise<{ customer: Customer; by: 'nif' | 'name' } | 'unseen' | null> => {
    const lookFor = async (by: 'nif' | 'name', q: string | null, isIt: (it: Customer) => boolean) => {
      if (!q || (record && record.customer[by] === q)) return null
      const answer = await ask((entry) => requests.listCustomers(entry, company, { q, after: null, limit: 20 }))
      if (!answer.ok) return 'unseen'
      const customer = answer.body.items.find((it) => it.id !== id && !sawTheSame.current.has(it.id) && isIt(it))
      return customer ? { customer, by } : null
    }
    return (
      (await lookFor('nif', body.nif, (it) => it.nif === body.nif)) ??
      (await lookFor('name', body.name, (it) => plain(it.name ?? '') === plain(body.name ?? '')))
    )
  }

  // Whoever gave up, or went somewhere else, may have chosen another one by now.
  const turn = useTurn()
  const finish = (saved: SavedRecord, asked: Values, still: Still, cursor: ReturnType<typeof cursorAfter>) => {
    setWorking(false)
    if (saved.is === 'silent') wasLost.current = true
    setSent(saved.is === 'saved' || wasLost.current)
    if (saved.is === 'saved') {
      if (record) onRecord(saved.saved.customer)
      // Closing it now would lose what they are writing, and the next letters would go somewhere else.
      if (JSON.stringify(latest.current) !== JSON.stringify(asked)) return setBehind(true)
      return void still(() => onSaved(saved.saved.customer))
    }
    setResult(saved)
    if (saved.is === 'refused') cursor(() => form.current?.querySelector<HTMLInputElement>('[aria-invalid=true]'))
  }
  const submit = async (event?: FormEvent, isSure = false) => {
    event?.preventDefault()
    event?.stopPropagation()
    if (isWorking) return
    const body = bodyOf(values, record?.customer.code ?? null)
    setWorking(true)
    setResult(null)
    setUnseen(false)
    setBehind(false)
    const still = turn.begin()
    const cursor = cursorAfter()
    // One that they gave up on is still on its way, and it can be this same one.
    await Promise.all(shelf.creating)
    const found = isSure ? null : await findTheSame(body)
    if (!still()) return
    if (found) {
      if (found === 'unseen') setUnseen(true)
      else setSame(found)
      return setWorking(false)
    }
    const saving = saver.save(body)
    setSent(true)
    if (record === null) shelf.creating.add(saving)
    const saved = await saving
    shelf.creating.delete(saving)
    finish(saved, values, still, cursor)
  }
  const createAnyway = () => {
    if (same) sawTheSame.current.add(same.customer.id)
    setSame(null)
    void submit()
  }
  const choose = async (choice: 'mine' | 'theirs') => {
    if (result?.is !== 'conflict') return
    setWorking(true)
    const conflict = result
    setResult(null)
    const still = turn.begin()
    const cursor = cursorAfter()
    setSent(true)
    const saved = await saver.choose(bodyOf(values, record?.customer.code ?? null), conflict, choice)
    finish(saved, values, still, cursor)
  }

  const country = values.country.trim().toUpperCase()
  const unknownErrors = problem && (problem.code !== 'invalid_fields' || !problem.errors.some((it) => it.field && it.field in values))
  return (
    <form ref={form} className="record" onSubmit={submit} noValidate>
      <h2>{!record ? text.new : (record.customer.name === null ? text.editNameless : text.edit)(whoIs(record.customer))}</h2>
      {unknownErrors && <Refused problem={problem} />}
      {result?.is === 'silent' && (result.outdated ? <Refused problem={null} outdated /> : <Notice isUrgent><p>{text.silent}</p></Notice>)}
      {result?.is === 'conflict' && (
        <Conflict mine={bodyOf(values, null)} conflict={result} onChoose={(it) => void choose(it)} />
      )}
      <div className="fields">
        <Field
          id="customer-nif"
          label={text.nif}
          value={values.nif}
          onChange={set('nif')}
          hint={locksNif ? text.lockedNif : text.nifHint}
          error={errorOf('nif')}
          readOnly={locksNif}
          autoComplete="off"
          data-1p-ignore
          className="third"
        />
        <Field
          id="customer-name"
          label={text.name}
          value={values.name}
          onChange={set('name')}
          hint={locksName ? text.lockedName : values.buysAs === 'private' && values.nif.trim() !== '' ? text.nameOptional : undefined}
          error={errorOf('name')}
          readOnly={locksName}
          autoComplete="off"
          data-1p-ignore
          className="two-thirds"
        />
        <Field label={text.address} value={values.address} onChange={set('address')} error={errorOf('address')} autoComplete="off" className="whole" />
        <Field
          label={text.postalCode}
          value={values.postal_code}
          onChange={set('postal_code')}
          error={errorOf('postal_code')}
          autoComplete="off"
          className="third"
        />
        <Field label={text.city} value={values.city} onChange={set('city')} error={errorOf('city')} autoComplete="off" className="third" />
        <Field
          label={text.country}
          value={values.country}
          onChange={set('country')}
          hint={text.countryHint(/^[A-Z]{2}$/.test(country) ? t.country(country) : null)}
          error={errorOf('country')}
          autoComplete="off"
          autoCapitalize="characters"
          maxLength={2}
          className="third"
        />
      </div>
      <Radios
        label={text.buysAs}
        hint={text.buysAsHint}
        value={values.buysAs}
        onChange={set('buysAs')}
        options={[
          { value: 'company', label: text.company },
          { value: 'private', label: text.private },
          { value: 'unknown', label: text.unknown },
        ]}
        error={errorOf('is_taxable_person')}
      />
      {same && (
        <Notice isUrgent>
          <p>
            {same.by === 'nif' ? text.sameNif(same.customer.name) : text.sameName(whoIs(same.customer))} {text.forever}
          </p>
          <p className="actions">
            <Button onClick={() => onSaved(same.customer)}>{text.use(whoIs(same.customer))}</Button>
            <Button onClick={createAnyway}>{text.createAnyway}</Button>
          </p>
        </Notice>
      )}
      {isBehind && (
        <Notice>
          <p role="status">{text.behind}</p>
        </Notice>
      )}
      {isUnseen && (
        <Notice isUrgent>
          <p>{text.unseen}</p>
          <p className="actions">
            <Button onClick={() => void submit()}>{t.common.retry}</Button>
            <Button onClick={() => void submit(undefined, true)}>{text.saveAnyway}</Button>
          </p>
        </Notice>
      )}
      <p className="actions">
        <Button type="submit" look="main" working={isWorking && text.working}>
          {record || isBehind ? text.save : text.create}
        </Button>
        <Button onClick={() => onCancel(wasSent ? { is: record ? 'changed' : 'new', name: record ? whoIs(record.customer) : values.name.trim() || t.draft.customer.nif(values.nif.trim()) } : null)}>{t.common.cancel}</Button>
        {locksNif && (
          <Button look="link" onClick={onAnother}>
            {text.another}
          </Button>
        )}
      </p>
      {isLocked && <p className="soft">{text.later}</p>}
    </form>
  )
}

type ConflictProps = {
  mine: SaveCustomer
  conflict: Extract<SavedRecord, { is: 'conflict' }>
  onChoose: (choice: 'mine' | 'theirs') => void
}

function Conflict({ mine, conflict, onChoose }: ConflictProps) {
  const text = t.draft.customerForm
  const theirs = contentOfRecord(conflict.theirs.customer)
  const said = (it: SaveCustomer) =>
    conflict.parts
      .map((part) => {
        if (part === 'address') return [it.address, it.postal_code, it.city, it.country].filter(Boolean).join(', ')
        if (part === 'is_taxable_person') return it.is_taxable_person === null ? text.unknown : it.is_taxable_person ? text.company : text.private
        return it[part]
      })
      .map((value) => value || text.empty)
      .join(' · ')
  return (
    <Notice isUrgent title={text.conflict}>
      <p>
        {text.mine}: <b>{said(mine)}</b>
      </p>
      <p>
        {text.theirs}: <b>{said(theirs)}</b>
      </p>
      <p className="actions">
        <Button onClick={() => onChoose('mine')}>{text.mine}</Button>
        <Button onClick={() => onChoose('theirs')}>{text.theirs}</Button>
      </p>
    </Notice>
  )
}
