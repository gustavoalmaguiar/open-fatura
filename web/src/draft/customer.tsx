// SPDX-License-Identifier: AGPL-3.0-or-later
// Who the invoice is for. A final consumer is a choice, and never what happens when someone forgets.
import { useEffect, useLayoutEffect, useRef, useState, type ReactNode } from 'react'
import { usePlaceOf } from '../company/place.tsx'
import * as requests from '../contract/requests.ts'
import type { Customer, DocumentSummary } from '../contract/types.ts'
import { Button } from '../parts/button.tsx'
import { useDebounced } from '../parts/debounced.ts'
import { useFocusNext } from '../parts/focus.ts'
import { useLoaded } from '../parts/loaded.ts'
import { Refused, type Refusal } from '../parts/problem.tsx'
import { say } from '../parts/say.tsx'
import { Search, type Option } from '../parts/search.tsx'
import { useTurn } from '../parts/turn.ts'
import { WithPostalCode } from '../parts/postal-code.tsx'
import { inThrees, isOfEntity, whoIs } from '../parts/who.ts'
import { t } from '../texts/index.ts'
import { NO_NIF, type WrittenCustomer } from './content.ts'
import { CustomerForm, type Sent, type Values } from './customer-form.tsx'
import { at } from './found.ts'
import { useOnlyNif } from './only-nif.ts'

/** The number may be wrong, or the record is still being made. */
export type Waits = 'doubtful' | 'making'

export const customerName = (customer: WrittenCustomer): string =>
  customer.is === 'record' ? whoIs(customer.customer) : customer.is === 'final_consumer' ? t.draft.customer.final : ''

/** The NIF and the address, in one line. A document has a number also for whoever gave none. */
export function customerDetails({ name, nif, address, postal_code, city, is_taxable_person }: Pick<Customer, 'name' | 'nif' | 'address' | 'postal_code' | 'city'> & Partial<Pick<Customer, 'is_taxable_person'>>): string {
  const place = [postal_code, city].filter(Boolean).join(' ')
  // The NIF is already in the place of the name.
  if (name === null) return [t.draft.customer.nameless, [address, place].filter(Boolean).join(', ')].filter(Boolean).join(' · ')
  return [
    nif && nif !== NO_NIF ? t.draft.customer.nif(nif) : t.draft.customer.noNif,
    [address, place].filter(Boolean).join(', ') || t.draft.customer.noAddress,
    is_taxable_person === false && t.draft.customer.private,
  ]
    .filter(Boolean)
    .join(' · ')
}

type Form = { is: 'new'; start: Pick<Values, 'name' | 'nif'> & Partial<Values> } | { is: 'edit'; customer: Customer; change?: Partial<Values> } | null

/** To an invoice for an activity the name and the address are missing, and the form begins by them. */
const forActivity = (customer: Customer): Form => ({ is: 'edit', customer, change: { buysAs: 'company', ...(customer.country === null && { country: 'PT' }) } })

type Props = {
  /** What it asks, if it isn't who an invoice is for. */
  label?: string
  customer: WrittenCustomer
  onChoose: (customer: WrittenCustomer) => void
  /** The same customer, with other data. */
  onChange: (customer: Customer) => void
  /** What the record of another one has now. It isn't chosen any more, and going back can still bring it. */
  onPast?: (customer: Customer) => void
  /** A search that is half written. `null` if there is none. */
  search: string | null
  onSearch: (text: string | null) => void
  error: string | null
  onForm: (isOpen: boolean) => void
  /** They came back from the review to say that it's for an activity. */
  startsForActivity?: boolean
  /** What someone who asks to review the invoice has to do or wait for here, after they chose. */
  onWait?: (forWhat: Waits | null) => void
  /** What the server says of a customer without a name. */
  nameless?: string | null
  children: ReactNode
}

/** How many show before anyone searches. */
const LATELY = 5

export function CustomerPart({ label = t.draft.customer.label, customer, onChoose, onChange, onPast, search, onSearch, error, onForm, startsForActivity = false, onWait, nameless: warning = null, children }: Props) {
  const { company, ask } = usePlaceOf()
  const [form, setForm] = useState<Form>(() => (startsForActivity && customer.is === 'record' ? forActivity(customer.customer) : null))
  useEffect(() => {
    if (form) onForm(true)
    // Only when it opens with the page. After that, whoever opens it says so.
  }, [])
  const latest = useRef(customer)
  latest.current = customer
  const focusNext = useFocusNext()
  const name = customerName(customer)
  const text = search ?? name
  const query = useDebounced(search ?? '').trim()
  const isChosen = customer.is !== 'missing'

  // The last ones that were invoiced come before the others, with what they had.
  const [recent] = useLoaded(`recent ${company}`, () =>
    ask((entry) => requests.listDocuments(entry, company, { customer_id: null, after: null, limit: 50 })),
  )
  const [wasOpened, setOpened] = useState(false)
  const isSearching = search !== null || !isChosen || wasOpened
  const [found] = useLoaded(
    isSearching ? `customers ${query}` : null,
    async () => {
      const answer = await ask((entry) => requests.listCustomers(entry, company, { q: query || null, after: null, limit: query ? 20 : 50 }))
      // The ones of before stay while the next ones come, and they are still of what was written then.
      return answer.ok ? { ok: true, body: { ...answer.body, of: query } } : answer
    },
    true,
  )
  // What was found with another text is still there while the next one comes, but it's not the ones of before a search.
  const items = found.body && (query !== '' || found.body.of === '') ? found.body.items : []
  // The newest comes first, and it's the one that stays.
  const lastOf = new Map<string, DocumentSummary>()
  for (const it of recent.body?.items ?? []) {
    const isNote = it.kind === 'NC' || it.kind === 'ND'
    if (it.customer_id !== null && !isNote && !lastOf.has(it.customer_id)) lastOf.set(it.customer_id, it)
  }
  // An invoice doesn't say where the customer is, and they can be beyond the first ones by name.
  const beyond = isSearching && query === '' && found.is === 'ready' ? [...lastOf.keys()].slice(0, LATELY).filter((id) => !items.some((it) => it.id === id)) : []
  const [others] = useLoaded(beyond.length > 0 ? `customers ${beyond.join(' ')}` : null, async () => {
    const read: Customer[] = []
    for (const id of beyond) {
      const answer = await ask((entry) => requests.getCustomer(entry, company, id))
      if (answer.ok) read.push(answer.body.customer)
    }
    return { ok: true, body: read }
  })

  /** Whatever someone does here is the same choice, and only the last one counts. */
  const turn = useTurn()
  /** One of the last ones that were invoiced, that didn't open. */
  const [failure, setFailure] = useState<Refusal | null>(null)
  /** The one that they gave up on while it was being created. */
  const [sent, setSent] = useState<Sent | null>(null)
  const acts = () => {
    turn.end()
    nameless.stop()
    setFailure(null)
    setSent(null)
  }
  const chooses = (it: WrittenCustomer) => {
    acts()
    nameless.forgets()
    onChoose(it)
  }
  const nameless = useOnlyNif((it) => chooses({ is: 'record', customer: it }))
  const searches = (it: string | null) => {
    acts()
    onSearch(it)
  }
  const openForm = (next: Form) => {
    acts()
    setForm(next)
    onForm(next !== null)
  }
  const doubtful = nameless.making?.is === 'doubtful' ? nameless.making : null
  const waits = nameless.making?.is === 'doubtful' || nameless.making?.is === 'making' ? nameless.making.is : null
  // Before the page is painted, or the text would still be there for a moment after they answered.
  useLayoutEffect(() => {
    onWait?.(waits)
    return () => onWait?.(null)
  }, [waits])
  if (form) {
    return (
      <section className="part" id={at.customer} tabIndex={-1} aria-label={label}>
        {error && <p className="error">{error}</p>}
        <CustomerForm
          start={form.is === 'edit' ? form.customer : form.start}
          change={form.is === 'edit' ? form.change : undefined}
          onCancel={(it) => {
            openForm(null)
            setSent(it)
            focusNext(at.customer)
          }}
          onSaved={(saved, isOther) => {
            nameless.forgets()
            openForm(null)
            // Of the one that the invoice has, `onRecord` already said it.
            const isChosen = customer.is === 'record' && customer.customer.id === saved.id
            if (isOther || !isChosen) chooses({ is: 'record', customer: saved })
          }}
          onRecord={(it) => {
            const { current: now } = latest
            if (now.is === 'record' && now.customer.id === it.id) onChange(it)
            else onPast?.(it)
          }}
        />
      </section>
    )
  }

  const written = text.trim()
  const isFinal = written.length > 3 && t.draft.customer.final.toLowerCase().startsWith(written.toLowerCase())
  const digits = written.replace(/\s/g, '')
  const isNumber = /^\d+$/.test(digits)
  const isOld = found.is === 'loading' || query !== (search ?? '').trim()
  /** Nothing has what was written. These only look like it, so nobody is ever chosen by pressing Enter. */
  const isSimilar = search !== null && written !== '' && (found.body?.approximate ?? false)
  // Without a search, the ones that were invoiced last, and then the first ones by name.
  type Shown = Pick<Customer, 'id' | 'name' | 'nif'> & Partial<Pick<Customer, 'city'>>
  const lately = [...lastOf].slice(0, LATELY).map(([id, last]): Shown => {
    const nif = last.customer_nif === NO_NIF ? null : last.customer_nif
    return [...items, ...(others.body ?? [])].find((it) => it.id === id) ?? { id, name: last.customer_name, nif }
  })
  const byName = items.filter((it) => !lastOf.has(it.id))
  const shown: Shown[] = query === '' ? [...lately, ...byName].slice(0, LATELY) : items
  const choose = async (it: Shown) => {
    const known = [...items, ...(others.body ?? [])].find((other) => other.id === it.id)
    if (known) return chooses({ is: 'record', customer: known })
    setFailure(null)
    const still = turn.begin()
    const answer = await ask((entry) => requests.getCustomer(entry, company, it.id))
    if (answer.ok) return void still(() => chooses({ is: 'record', customer: answer.body.customer }))
    if (still()) setFailure(answer)
  }
  const options: Option[] = shown.map((it) => {
    const last = lastOf.get(it.id)
    return {
      id: it.id,
      is: 'found',
      title: whoIs(it),
      // Two names can be the same, or read too much like each other. Without the record nobody says that it has no place.
      sub: [
        // Without a name, the NIF is already in its place.
        it.name === null ? t.draft.customer.nameless : it.nif ? t.draft.customer.nif(it.nif) : t.draft.customer.noNif,
        it.name === null || it.city === undefined ? null : it.city || t.draft.customer.noCity,
        last && t.draft.customer.lastOne(last.document_number, last.date),
      ]
        .filter(Boolean)
        .join(' · '),
      ...(last && { side: t.euros(last.gross) }),
      choose: () => void choose(it),
    }
  })
  /** The whole NIF, and what there is of it once the list is about it. */
  const nif = search !== null && /^\d{9}$/.test(digits) ? digits : null
  const withNif = nif === null ? undefined : items.find((it) => it.nif === nif)
  /** Only for a person nobody knows how they buy. The number says it of the others. */
  const asksHow = nif !== null && !isOld && !withNif && !isOfEntity(nif)
  /** The number that the law gives to whoever doesn't give theirs. There is no record to make with it. */
  const isNobody = nif === NO_NIF
  const openNew = (start: Partial<Values>) => {
    const wrong = nameless.wrong()
    openForm(wrong && nif !== null ? { is: 'edit', customer: wrong, change: { country: 'PT', ...start } } : { is: 'new', start: { name: '', nif: '', ...start } })
  }
  const forNew: Option[] =
    nif === null
      ? [
          {
            id: 'new',
            is: 'other',
            title: search === null || written === '' ? t.draft.customer.new : isNumber ? t.draft.customer.newWithNif(digits) : t.draft.customer.newWith(written),
            choose: () => openNew(isNumber ? { nif: digits } : { name: search === null ? '' : written }),
          },
        ]
      : isOld || isNobody
        ? []
        : withNif?.name === null
          ? [{ id: 'activity', is: 'other', title: t.draft.customer.isForActivity, choose: () => openForm(forActivity(withNif)) }]
          : withNif
            ? [{ id: 'new', is: 'other', title: t.draft.customer.newWithNif(nif), choose: () => openNew({ nif }) }]
            : asksHow
              ? [
                  { id: 'person', is: 'other', title: t.draft.customer.onlyNif(inThrees(nif)), sub: t.draft.customer.onlyNifSub, choose: () => nameless.use(nif) },
                  { id: 'new', is: 'other', title: t.draft.customer.forActivity, sub: t.draft.customer.forActivitySub, choose: () => openNew({ nif, buysAs: 'company' }) },
                ]
              : [{ id: 'new', is: 'other', title: t.draft.customer.addName, sub: t.draft.customer.newWithNif(inThrees(nif)), choose: () => openNew({ nif }) }]
  const always: Option[] = [
    ...forNew,
    {
      id: 'final',
      is: 'other',
      title: t.draft.customer.final,
      side: t.draft.customer.noNif,
      choose: () => chooses({ is: 'final_consumer' }),
    },
  ]
  // If only one matches, Enter takes it. Two that look the same are always for a person to choose.
  const [one, ...more] = options
  const first = search === null || written === '' || isSimilar ? null : one ? (more.length === 0 ? one.id : null) : isFinal || isNobody ? 'final' : (isNumber && digits.length < 9) || asksHow ? null : 'new'
  const nobody = query !== '' && !isOld && items.length === 0
  const message =
    found.is === 'failed'
      ? t.draft.customer.failed
      : nobody
        ? nif === null ? t.draft.customer.nobody(query) : isNobody ? t.draft.customer.isNobody(inThrees(nif)) : t.draft.customer.unknownNif(inThrees(nif), asksHow)
        : isSimilar && found.body
          ? t.draft.similar(found.body.of)
          : null
  const cancelSearch = () => {
    searches(null)
    if (isChosen) say(t.draft.customer.stays(name))
  }

  const record = customer.is === 'record' ? customer.customer : null
  return (
    <section className="part" aria-label={label}>
      <Search
        id={at.customer}
        label={label}
        hint={t.draft.customer.hint}
        text={text}
        onText={(it) => searches(it === '' && !isChosen ? null : it)}
        onFocus={() => setOpened(true)}
        options={doubtful ? [] : [...options, ...always]}
        first={first}
        isLoading={isSearching && isOld && found.is !== 'failed'}
        isInline={!isChosen}
        listLabel={t.draft.customer.list}
        message={doubtful ? null : message}
        found={isSimilar ? t.draft.customer.foundSimilar : t.draft.customer.found}
        many={doubtful ? doubtful.why : isSimilar ? t.draft.customer.onlySimilar : asksHow ? t.draft.customer.whichOne : t.draft.customer.many}
        error={error}
        describedBy="customer-details customer-odd"
        onEscape={search === null ? undefined : cancelSearch}
      />
      {failure && <Refused {...failure} />}
      {nameless.making?.is === 'making' && <p role="status" className="soft">{t.draft.customer.waits.making.why}</p>}
      {nameless.making?.is === 'failed' && <Refused {...nameless.making.refusal} {...(nif !== null && { onRetry: () => nameless.use(nif) })} />}
      {doubtful && (
        <div className="odd-box" role="alert">
          <p>{doubtful.why}</p>
          <p className="choices">
            <Button
              look="link"
              onClick={() => {
                nameless.corrects(doubtful.saved)
                focusNext(at.customer)
              }}
            >
              {t.draft.customer.correctNif}
            </Button>
            <Button look="link" onClick={() => chooses({ is: 'record', customer: doubtful.saved.customer })}>
              {t.draft.customer.rightNif(inThrees(doubtful.saved.customer.nif ?? ''))}
            </Button>
          </p>
        </div>
      )}
      {sent && <p role="status">{(sent.is === 'new' ? t.draft.customer.mayExist : t.draft.customer.mayChange)(sent.name)}</p>}
      {isChosen && search === null && (
        <p className="details soft" id="customer-details">
          {/* The server says the same with more words, once it checked the invoice. */}
          <span>{!record ? t.draft.customer.noNif : (record.name === null && warning) || <WithPostalCode text={customerDetails(record)} />}</span>
          {record && record.name !== null && (
            <Button look="link" onClick={() => openForm({ is: 'edit', customer: record })}>
              {record.nif && record.address ? t.draft.customer.correct : t.draft.customer.complete}
            </Button>
          )}
        </p>
      )}
      {record?.name === null && search === null && (
        <p className="details">
          <Button look="link" onClick={() => openForm(forActivity(record))}>
            {t.draft.customer.isForActivity}
          </Button>
        </p>
      )}
      {children}
    </section>
  )
}
