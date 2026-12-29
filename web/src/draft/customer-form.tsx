// SPDX-License-Identifier: AGPL-3.0-or-later
// The record of a customer, created or corrected without leaving the invoice. A record is never deleted, so before
// making another one with the same NIF or the same name, the person sees the one that exists.
import { useEffect, useRef, useState, type FormEvent } from 'react'
import { usePlaceOf } from '../company/place.tsx'
import * as requests from '../contract/requests.ts'
import type { Customer, Problem, SaveCustomer, SavedCustomer } from '../contract/types.ts'
import { Button } from '../parts/button.tsx'
import { Field, Radios } from '../parts/field.tsx'
import { Notice, Refused, type Refusal } from '../parts/problem.tsx'
import { Loading } from '../parts/title.tsx'
import { useTurn, type Still } from '../parts/turn.ts'
import { t } from '../texts/index.ts'
import { contentOfRecord, RecordSaver, type SavedRecord } from './record.ts'

type Values = Record<'nif' | 'name' | 'address' | 'postal_code' | 'city' | 'country', string> & {
  buysAs: 'company' | 'private' | 'unknown'
}

const NEW: Values = { nif: '', name: '', address: '', postal_code: '', city: '', country: 'PT', buysAs: 'unknown' }

const valuesOf = (it: Customer): Values => ({
  nif: it.nif ?? '',
  name: it.name,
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
    name: values.name.trim(),
    address: text(values.address),
    city: text(values.city),
    postal_code: text(postalCode(values.postal_code.trim(), country)),
    country: country || null,
    is_taxable_person: values.buysAs === 'unknown' ? null : values.buysAs === 'company',
  }
}

const plain = (text: string) => text.normalize('NFD').replace(/\p{M}/gu, '').toLowerCase().replace(/[^\p{L}\p{N}]+/gu, ' ').trim()

type Props = {
  /** Whoever exists, or what was already written of someone new. */
  start: Customer | { name: string; nif: string }
  onSaved: (customer: Customer, isOther: boolean) => void
  /** With the name of the one that may exist by now, if it was being created. */
  onCancel: (mayExist: string | null) => void
}

export function CustomerForm({ start, onSaved, onCancel }: Props) {
  const { company, ask } = usePlaceOf()
  const known = 'id' in start ? start : null
  const [values, setValues] = useState<Values>('id' in start ? valuesOf(start) : { ...NEW, ...start })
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
      setValues(valuesOf(answer.body.customer))
    })
    return () => {
      isHere = false
    }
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
      values={values}
      onValues={setValues}
      onSaved={(it) => onSaved(it, known !== null && it.id !== known.id)}
      onCancel={onCancel}
      onAnother={() => setRecord('new')}
    />
  )
}

type FieldsProps = {
  record: SavedCustomer | null
  values: Values
  onValues: (values: Values) => void
  onSaved: (customer: Customer) => void
  onCancel: (mayExist: string | null) => void
  onAnother: () => void
}

function Fields({ record, values, onValues, onSaved, onCancel, onAnother }: FieldsProps) {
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
  /** It was already asked for, so giving up doesn't mean that it won't exist. */
  const [isCreating, setCreating] = useState(false)
  const [result, setResult] = useState<Exclude<SavedRecord, { is: 'saved' }> | null>(null)
  const [same, setSame] = useState<{ customer: Customer; by: 'nif' | 'name' } | null>(null)
  /** Nobody knows if this customer already exists. */
  const [isUnseen, setUnseen] = useState(false)
  const form = useRef<HTMLFormElement>(null)
  const sawTheSame = useRef(new Set<string>())
  const text = t.draft.customerForm

  useEffect(() => {
    const [first, second] = ['nif', 'name'].map((it) => form.current?.querySelector<HTMLInputElement>(`#customer-${it}`))
    if (record) form.current?.querySelector<HTMLInputElement>('input:not([readonly])')?.focus()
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
      (await lookFor('name', body.name, (it) => plain(it.name) === plain(body.name)))
    )
  }

  // Whoever gave up, or went somewhere else, may have chosen another one by now.
  const turn = useTurn()
  const finish = (saved: SavedRecord, still: Still) => {
    setWorking(false)
    if (saved.is === 'saved') return void still(() => onSaved(saved.saved.customer))
    setResult(saved)
    if (saved.is === 'refused') requestAnimationFrame(() => form.current?.querySelector<HTMLInputElement>('[aria-invalid=true]')?.focus())
  }
  const submit = async (event?: FormEvent, isSure = false) => {
    event?.preventDefault()
    event?.stopPropagation()
    if (isWorking) return
    const body = bodyOf(values, record?.customer.code ?? null)
    setWorking(true)
    setResult(null)
    setUnseen(false)
    const still = turn.begin()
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
    const isNew = record === null
    if (isNew) {
      shelf.creating.add(saving)
      setCreating(true)
    }
    const saved = await saving
    shelf.creating.delete(saving)
    setCreating(false)
    finish(saved, still)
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
    finish(await saver.choose(bodyOf(values, record?.customer.code ?? null), conflict, choice), still)
  }

  const country = values.country.trim().toUpperCase()
  const unknownErrors = problem && (problem.code !== 'invalid_fields' || !problem.errors.some((it) => it.field && it.field in values))
  return (
    <form ref={form} className="record" onSubmit={submit} noValidate>
      <h2>{record ? text.edit(record.customer.name) : text.new}</h2>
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
          hint={locksName ? text.lockedName : undefined}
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
            {same.by === 'nif' ? text.sameNif(same.customer.name) : text.sameName(same.customer.name)} {text.forever}
          </p>
          <p className="actions">
            <Button onClick={() => onSaved(same.customer)}>{text.use(same.customer.name)}</Button>
            <Button onClick={createAnyway}>{text.createAnyway}</Button>
          </p>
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
          {record ? text.save : text.create}
        </Button>
        <Button onClick={() => onCancel(isCreating ? values.name.trim() : null)}>{t.common.cancel}</Button>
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
