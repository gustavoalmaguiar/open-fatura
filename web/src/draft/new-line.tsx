// SPDX-License-Identifier: AGPL-3.0-or-later
// Where the next line begins. In an invoice without lines, the last one of this customer is the first thing to
// choose, with what is going to change written in it.
import { useState } from 'react'
import { usePlaceOf } from '../company/place.tsx'
import * as requests from '../contract/requests.ts'
import type { Day, Document, Product } from '../contract/types.ts'
import { useDebounced } from '../parts/debounced.ts'
import { useFocusNext } from '../parts/focus.ts'
import { useLoaded } from '../parts/loaded.ts'
import { Search, type Option } from '../parts/search.tsx'
import { t } from '../texts/index.ts'
import { repeated, type Line } from './content.ts'
import { emptyLine } from './edit.ts'
import { at } from './found.ts'
import { homeRegion } from './lines.tsx'
import { nextMonth } from './months.ts'
import { ProductForm, type Changed } from './product-form.tsx'
import { changesOf, repeatedLines } from './repeat.ts'

type Props = {
  hasLines: boolean
  hasCustomer: boolean
  last: Document | null
  /** Of the last invoice. */
  isLoadingLast: boolean
  lastFailed: boolean
  day: Day
  text: string
  onText: (text: string) => void
  onRepeat: (lines: Line[], number: string) => void
  /** Whoever is writing in the middle of it keeps the cursor. */
  onAdd: (line: Line, isWriting?: boolean) => void
  onForm: (isOpen: boolean) => void
  error: string | null
}

export function NewLine(props: Props) {
  const { hasLines, hasCustomer, last, isLoadingLast, lastFailed, day, text, onText, onRepeat, onAdd, onForm, error } = props
  const { company, ask, details } = usePlaceOf()
  const [creates, setCreates] = useState<string | null>(null)
  /** The one that they gave up on while it was being created. */
  const [mayExist, setMayExist] = useState<string | null>(null)
  /** Created as it was asked for, and they changed it after that. */
  const [wasBefore, setWasBefore] = useState<{ product: Product; changed: Changed } | null>(null)
  const focusNext = useFocusNext()
  const query = useDebounced(text).trim()
  const written = text.trim()
  const isInline = !hasLines && hasCustomer
  const [found] = useLoaded(
    isInline || query !== '' ? `products ${query}` : null,
    async () => {
      const answer = await ask((entry) => requests.listProducts(entry, company, { q: query || null, vat_category: null, after: null, limit: query ? 20 : 5 }))
      return answer.ok ? { ok: true, body: { ...answer.body, of: query } } : answer
    },
    true,
  )

  const openForm = (name: string | null) => {
    if (name !== null) {
      setMayExist(null)
      setWasBefore(null)
    }
    setCreates(name)
    onForm(name !== null)
  }
  /** `called` is what they wrote for this line after asking for the product. */
  const add = (product: Product, called: string | null = null, isWriting = false) => {
    // The price and the VAT are the ones that this customer had. The program doesn't know any others.
    const was = last?.lines.find((it) => it.product_id === product.id)
    const line = was ? { ...repeated(was, product.description), quantity: '', product } : emptyLine(product, homeRegion(details.time_zone))
    onAdd({ ...line, ...(called && { description: called }) }, isWriting)
  }
  if (creates !== null) {
    return (
      <div id={at.newLine} tabIndex={-1}>
        {error && <p className="error">{error}</p>}
        <ProductForm
          start={creates}
          onSaved={(product, { mayExist, changed }) => {
            setMayExist(mayExist)
            setWasBefore(changed && { product, changed })
            openForm(null)
            add(product, changed?.name ?? null, changed !== null)
          }}
          onCancel={(mayExist) => {
            setMayExist(mayExist)
            openForm(null)
            focusNext(at.newLine)
          }}
        />
      </div>
    )
  }

  const isAsking = isInline || written !== ''
  const isOld = isAsking && (found.is === 'loading' || query !== written)
  const items = isAsking ? (found.body?.items ?? []) : []
  /** Nothing has what was written. These only look like it, so nothing is ever chosen by pressing Enter. */
  const isSimilar = isAsking && (found.body?.approximate ?? false)
  const options: Option[] = items.map((it) => {
    const was = last?.lines.find((line) => line.product_id === it.id)
    return {
      id: it.id,
      is: 'found',
      title: it.description,
      ...(was && { side: `${t.price(was.unit_price)} / ${it.unit}`, sub: `${t.draft.line.vat} ${t.vat(was.vat_category, was.vat_percent, was.tax_region)}` }),
      choose: () => add(it),
    }
  })
  const showsLast = isInline && written === '' && last !== null
  if (showsLast) {
    options.unshift({
      id: 'last',
      is: 'found',
      isBig: true,
      title: t.draft.repeat.title(last.document_number, last.date),
      side: t.euros(last.totals.gross),
      sub: (
        <>
          {last.lines.slice(0, 6).map((it, i) => (
            <div key={i}>
              {nextMonth(it.description, last.date, day)?.description ?? it.description} · {t.number(it.quantity)}&nbsp;{it.unit} ×{' '}
              {t.price(it.unit_price)} · {t.vat(it.vat_category, it.vat_percent, it.tax_region)}
            </div>
          ))}
          {last.lines.length > 6 && <div>{t.company.lines(last.lines.length)}</div>}
          <div>{changesOf(last, day)}</div>
        </>
      ),
      choose: () => onRepeat(repeatedLines(last, day), last.document_number),
    })
  }
  const isThere = items.some((it) => it.description.toLowerCase() === written.toLowerCase())
  if (written !== '' && !isThere) {
    options.push({ id: 'create', is: 'other', title: t.draft.line.create(written), choose: () => openForm(written) })
  }

  const [one, ...others] = items
  const isNothing = !isOld && found.is === 'ready' && items.length === 0
  const first = written === '' ? (showsLast ? 'last' : null) : isSimilar ? null : one ? (others.length === 0 ? one.id : null) : 'create'
  const message =
    found.is === 'failed'
      ? t.draft.line.failed
      : written !== '' && isNothing
        ? t.draft.line.nothing(written)
        : written !== '' && isSimilar && found.body
          ? t.draft.similar(found.body.of)
        : written === '' && isInline && lastFailed
          ? t.draft.repeat.failed
          : written === '' && isInline && isNothing && !last
            ? t.draft.line.none
            : null
  return (
    <>
      <Search
        id={at.newLine}
        label={t.draft.line.new}
        hint={t.draft.line.newHint}
        text={text}
        onText={(it) => {
          setMayExist(null)
          setWasBefore(null)
          onText(it)
        }}
        options={options}
        first={first}
        isLoading={(isOld && found.is !== 'failed') || (isInline && written === '' && isLoadingLast)}
        isInline={isInline}
        listLabel={t.draft.line.list}
        message={message}
        found={isSimilar ? t.draft.line.foundSimilar : t.draft.line.found}
        many={isSimilar ? t.draft.line.onlySimilar : t.draft.line.many}
        error={error}
        {...(written !== '' && { onEscape: () => onText('') })}
      />
      {mayExist && <p role="status">{t.draft.line.mayExist(mayExist)}</p>}
      {wasBefore && <p role="status">{t.draft.line.wasBefore(wasBefore.product, wasBefore.changed)}</p>}
    </>
  )
}
