// SPDX-License-Identifier: AGPL-3.0-or-later
// The lines of an invoice. A table where there is room for one, and a block for each line where there isn't.
import { useLayoutEffect, useRef, useState, type KeyboardEvent, type ReactNode } from 'react'
import { usePlaceOf } from '../company/place.tsx'
import { exemptionReasons } from '../contract/tax.ts'
import type { Day, Decimal, Document, DocumentLine } from '../contract/types.ts'
import { monthOf } from '../days.ts'
import { isSameAmount, readNumber, withCents } from '../numbers.ts'
import { Button } from '../parts/button.tsx'
import { isStillThere, selectsWhole } from '../parts/focus.ts'
import { Choice, type Group } from '../parts/choice.tsx'
import { Menu } from '../parts/menu.tsx'
import { t } from '../texts/index.ts'
import { priceOf, quantityOf, rateOn } from './compare.ts'
import { inField, PRICE_PLACES, QUANTITY_PLACES, type Line } from './content.ts'
import { hasNoVat, vatFrom, vatValue } from './edit.ts'
import { at, type LinePlace } from './found.ts'
import { nextMonth, toMonthOf, type MonthChange } from './months.ts'

export type LineActions = {
  change: (key: string, change: Partial<Line>, label: string, group?: string) => void
  /** Each field says which one is being written, so that its warnings wait. */
  onTyping: (id: string | null) => void
  move: (key: string, step: -1 | 1) => void
  double: (key: string) => void
  remove: (key: string) => void
  /** To the next thing that is missing. */
  advance: (key: string) => void
}

type Props = {
  lines: readonly Line[]
  day: Day
  last: Document | null
  before: ReadonlyMap<string, DocumentLine>
  typing: string | null
  errorAt: (id: string) => string | null
  isOddAt: (id: string) => boolean
  oddities: (id: string) => ReactNode
  /** What each line is worth, by its key, as the server says it. Without it, the place stays empty. */
  nets: ReadonlyMap<string, Decimal>
  actions: LineActions
  /** The row where the next line begins. */
  children: ReactNode
}

export function Lines({ lines, children, ...rest }: Props) {
  const text = t.draft.line
  return (
    <table className={lines.length === 0 ? 'lines empty' : 'lines'} role="table">
      <caption className="only-read">{text.caption}</caption>
      <thead role="rowgroup">
        <tr role="row">
          <th scope="col" role="columnheader" id="column-description">{text.description}</th>
          <th scope="col" role="columnheader" id="column-quantity" className="number">{text.quantity}</th>
          <th scope="col" role="columnheader" id="column-price" className="number">{text.price}</th>
          <th scope="col" role="columnheader" id="column-vat">{text.vat}</th>
          <th scope="col" role="columnheader" className="net">{text.net}</th>
          <th scope="col" role="columnheader" className="actions-cell">
            <span className="only-read">{text.actions}</span>
          </th>
        </tr>
      </thead>
      <tbody role="rowgroup">
        {lines.map((line, index) => (
          <LineRows key={line.key} line={line} number={index + 1} count={lines.length} {...rest} />
        ))}
        <tr role="row" className="next">
          <td role="cell" colSpan={6}>
            {children}
          </td>
        </tr>
      </tbody>
    </table>
  )
}

type RowProps = Omit<Props, 'lines' | 'children'> & { line: Line; number: number; count: number }

function LineRows({ line, number, count, day, last, before, typing, errorAt, isOddAt, oddities, nets, actions }: RowProps) {
  const { key } = line
  const text = t.draft.line
  const was = before.get(key)
  const net = nets.get(key)
  const id = (field: LinePlace) => at.line(field, key)
  const by = (field: string) => `column-${field} line-${key}`
  const about = (field: LinePlace) => `${id(field)}-note ${id(field)}-odd`

  const vatGroups = useVatGroups(line, day)
  /** What the person wrote last in an amount. Leaving the field writes it in full, and that isn't theirs. */
  const [typed, setTyped] = useState('')
  const press = (event: KeyboardEvent) => {
    if (event.key === 'Enter' && !event.ctrlKey && !event.metaKey) {
      event.preventDefault()
      if (!event.repeat) actions.advance(key)
    } else if (event.altKey && (event.key === 'ArrowUp' || event.key === 'ArrowDown')) {
      event.preventDefault()
      actions.move(key, event.key === 'ArrowUp' ? -1 : 1)
    }
  }

  const amount = (field: 'quantity' | 'price', places: number, suffix: string) => {
    const read = readNumber(line[field], places)
    const shown = (value: string) => (field === 'price' ? t.price(value) : `${t.number(value)} ${suffix}`)
    const then = field === 'price' ? was?.unit_price : was?.quantity
    const now = field === 'price' ? priceOf(line) : quantityOf(line)
    const error = errorAt(id(field))
    // "1.234" is a thousand and something here, and the person has to know that it was read like that. It's about
    // what they wrote, or it would come or go when they leave the field, and move the page under the finger.
    const isUnclear = read.is === 'number' && typing === id(field) && /[.,\s]/.test(typed)
    const note = error ? (
      <span className="error">{error}</span>
    ) : isUnclear ? (
      text.read(shown(read.value))
    ) : then && now !== null && !isSameAmount(then, now) ? (
      text.was(shown(then))
    ) : null
    return (
      <td role="cell" className={`number ${field}`}>
        <label className="label" htmlFor={id(field)}>
          {text[field]}
        </label>
        <div className="around">
          <input
            id={id(field)}
            className={`input ${isOddAt(id(field)) ? 'odd' : ''} ${suffix.length > 2 ? 'wide' : ''}`}
            inputMode="decimal"
            autoComplete="off"
            data-1p-ignore
            value={line[field]}
            aria-labelledby={by(field)}
            aria-describedby={about(field)}
            aria-invalid={error ? true : undefined}
            {...selectsWhole}
            onChange={(event) => {
              setTyped(event.target.value)
              actions.onTyping(id(field))
              actions.change(key, { [field]: event.target.value }, t.draft.did.written(field, number), id(field))
            }}
            onBlur={({ currentTarget }) => {
              // In another tab they are still in the middle of it, and the next digit would go after the cents.
              if (isStillThere(currentTarget)) return
              // `40.5` is written as `40,50`, so that the person sees what was understood.
              const written = read.is === 'number' ? inField(read.value, field === 'price' ? 2 : 0) : line[field]
              if (written !== line[field]) actions.change(key, { [field]: written }, t.draft.did.written(field, number), id(field))
              actions.onTyping(null)
            }}
            onKeyDown={press}
          />
          <span className={suffix.length > 2 ? 'suffix wide' : 'suffix'} aria-hidden="true">
            {suffix}
          </span>
        </div>
        <Note id={id(field)}>{note}</Note>
      </td>
    )
  }

  const month = was && last ? nextMonth(was.description, last.date, day) : null
  const isNextMonth = month !== null && month.description === line.description.normalize('NFC')
  const description = line.description
  const descriptionError = errorAt(id('description'))
  const vatError = errorAt(id('vat'))
  const oldVat = was && line.vat_category !== null && vatValue(was) !== vatValue(line) ? t.vat(was.vat_category, was.vat_percent, was.tax_region) : null

  return (
    <>
      <tr role="row" className="line">
        <th scope="row" role="rowheader" className="description">
          <span className="only-read" id={`line-${key}`}>
            {text.heading(number)}
          </span>
          <label className="label" htmlFor={id('description')}>
            {count > 1 ? `${text.description}, ${text.heading(number).toLowerCase()}` : text.description}
          </label>
          <Growing
            id={id('description')}
            className={`input ${isOddAt(id('description')) ? 'odd' : ''}`}
            value={description}
            aria-labelledby={by('description')}
            aria-describedby={about('description')}
            aria-invalid={descriptionError ? true : undefined}
            onChange={(value) => {
              actions.onTyping(id('description'))
              actions.change(key, { description: value }, t.draft.did.written('description', number), id('description'))
            }}
            onBlur={() => {
              if (description.trim() === '' && line.product) {
                actions.change(key, { description: line.product.description }, t.draft.did.written('description', number), id('description'))
              }
              actions.onTyping(null)
            }}
            onKeyDown={press}
          />
          <Note id={id('description')}>
            {descriptionError ? (
              <span className="error">{descriptionError}</span>
            ) : isNextMonth && was && last && !isOddAt(id('description')) ? (
              <MonthNote
                month={month}
                day={day}
                number={last.document_number}
                was={was.description}
                onChange={(it) => actions.change(key, { description: it }, t.draft.did.month(number))}
              />
            ) : was && was.description !== description ? (
              text.was(`«${was.description}»`)
            ) : last && !was ? (
              text.notInTheLast(last.document_number)
            ) : null}
          </Note>
        </th>
        {amount('quantity', QUANTITY_PLACES, line.product?.unit ?? '')}
        {amount('price', PRICE_PLACES, '€')}
        <td role="cell" className="vat">
          <span className="label">{text.vat}</span>
          <Choice
            id={id('vat')}
            labelledBy={by('vat')}
            describedBy={about('vat')}
            value={vatValue(line)}
            groups={vatGroups}
            isWrong={vatError !== null}
            isOdd={isOddAt(id('vat'))}
            onChange={(value) => {
              const vat = vatFrom(value)
              const keepsReason = hasNoVat({ ...line, ...vat }) && hasNoVat(line)
              actions.change(key, { ...vat, ...(!keepsReason && { exemption_code: null }) }, t.draft.did.vat(number))
            }}
            onNext={() => actions.advance(key)}
          />
          <Note id={id('vat')}>{vatError ? <span className="error">{vatError}</span> : oldVat ? text.was(oldVat) : null}</Note>
        </td>
        <td role="cell" className="net">
          <span className="label">{text.net}</span>
          <span>{net === undefined ? '\u00a0' : t.euros(net)}</span>
        </td>
        <td role="cell" className="actions-cell">
          <Menu
            id={id('actions')}
            className="dots"
            label={text.actionsOf(number)}
            actions={[
              ...(number > 1 ? [{ label: text.up, run: () => actions.move(key, -1) }] : []),
              ...(number < count ? [{ label: text.down, run: () => actions.move(key, 1) }] : []),
              { label: text.double, run: () => actions.double(key) },
              { label: text.remove, run: () => actions.remove(key) },
            ]}
          >
            <span aria-hidden="true">•••</span>
          </Menu>
        </td>
      </tr>
      <tr role="row" className="more">
        <td role="cell" colSpan={6}>
          {hasNoVat(line) && (
            <Exemption line={line} number={number} day={day} was={was} error={errorAt(id('exemption'))} actions={actions} />
          )}
          <Extras line={line} number={number} actions={actions} />
          {(['description', 'quantity', 'price', 'vat', 'exemption'] as const).map((field) => (
            <div key={field} id={`${id(field)}-odd`}>
              {oddities(id(field))}
            </div>
          ))}
        </td>
      </tr>
    </>
  )
}

/** Always there, so that a field never points at something that doesn't exist. */
const Note = ({ id, children }: { id: string; children: ReactNode }) => (
  <div className="note" id={`${id}-note`}>
    {children}
  </div>
)

type MonthNoteProps = { month: MonthChange; day: Day; number: string; was: string; onChange: (description: string) => void }

/** What the program changed by itself, and how to put it back. */
function MonthNote({ month, day, number, was, onChange }: MonthNoteProps) {
  const text = t.draft.line
  const now = monthOf(day)
  const other = month.month === now ? null : toMonthOf(month.description, day)
  return (
    <>
      {text.monthWas(month.from, number)} {other && text.monthPut(month.month, now)}{' '}
      <Button look="link" onClick={() => onChange(was)}>
        {text.putBack(month.from)}
      </Button>
      {other && (
        <>
          {' '}
          <Button look="link" onClick={() => onChange(other.description)}>
            {text.changeTo(other.to)}
          </Button>
        </>
      )}
    </>
  )
}

const HOME: Record<string, string> = { 'Atlantic/Azores': 'PT-AC', 'Atlantic/Madeira': 'PT-MA' }

/** Where the company is. It only decides which rates come first: the person chooses in each line. */
export const homeRegion = (timeZone: string): string => HOME[timeZone] ?? 'PT'

function useVatGroups(line: Line, day: Day): Group[] {
  const { details } = usePlaceOf()
  const home = homeRegion(details.time_zone)
  const text = t.draft.line
  const regions = [home, ...['PT', 'PT-AC', 'PT-MA'].filter((it) => it !== home)]
  const taxed = regions.map((tax_region) => ({
    label: t.region(tax_region),
    options: (['NOR', 'INT', 'RED'] as const).flatMap((vat_category) => {
      const vat_percent = rateOn(day, tax_region, vat_category)
      if (vat_percent === null) return []
      const label = t.vat(vat_category, vat_percent, tax_region) ?? ''
      return [{ value: vatValue({ tax_region, vat_category, vat_percent }) ?? '', label }]
    }),
  }))
  // Without VAT the region stays, or a new one if the line is from another country.
  const without = {
    label: text.withoutVat,
    options: [
      { value: `${line.tax_region} ISE 0`, label: text.exempt },
      { value: `${line.tax_region} NS 0`, label: text.notSubject },
    ],
  }
  const [first, ...others] = taxed
  const groups: Group[] = [...(first ? [first] : []), without, ...others]
  const value = vatValue(line)
  if (value === null || groups.some((it) => it.options.some((option) => option.value === value))) return groups
  // A rate that this list doesn't have, such as one of another country or of another time.
  return [{ options: [{ value, label: t.vat(line.vat_category, line.vat_percent, line.tax_region) ?? value }] }, ...groups]
}

type ExemptionProps = {
  line: Line
  number: number
  day: Day
  was: DocumentLine | undefined
  error: string | null
  actions: LineActions
}

function Exemption({ line, number, day, was, error, actions }: ExemptionProps) {
  const text = t.draft.line
  const id = at.line('exemption', line.key)
  const reasons = exemptionReasons.filter((it) => (it.first_day ?? day) <= day && day <= (it.last_day ?? day))
  // "Não sujeito" has a reason of its own, so it goes first there.
  const isFirst = (code: string) => line.vat_category === 'NS' && code === 'M99'
  const options = [...reasons.filter((it) => isFirst(it.code)), ...reasons.filter((it) => !isFirst(it.code))].map((it) => ({
    value: it.code,
    label: it.mention,
    sub: it.mention.includes(it.law) ? it.code : `${it.code} · ${it.law}`,
  }))
  const lastOne = line.exemption_code === null ? reasons.find((it) => it.code === was?.exemption_code) : undefined
  const choose = (exemption_code: string) => actions.change(line.key, { exemption_code }, t.draft.did.exemption(number))
  return (
    <div className="exemption">
      <span className="label-always" id={`${id}-label`}>
        {text.exemption}
      </span>
      <Choice
        id={id}
        labelledBy={`${id}-label line-${line.key}`}
        describedBy={`${id}-note`}
        value={line.exemption_code}
        groups={[{ options }]}
        isWrong={error !== null}
        onChange={choose}
        onNext={() => actions.advance(line.key)}
      />
      <Note id={id}>
        {error && <span className="error">{error} </span>}
        {lastOne && (
          <>
            {text.lastReason(lastOne.mention)}{' '}
            <Button look="link" onClick={() => choose(lastOne.code)}>
              {text.useReason}
            </Button>
          </>
        )}
      </Note>
    </div>
  )
}

/** What these screens don't let people write yet, but that goes in the document, so it has to be seen. */
function Extras({ line, number, actions }: { line: Line; number: number; actions: LineActions }) {
  const text = t.draft.line
  const hasDiscount = !isSameAmount(line.discount_percent, '0')
  return (
    <>
      {hasDiscount && (
        <p className="note">
          {text.discount(withCents(line.discount_percent, 0))}{' '}
          <Button look="link" onClick={() => actions.change(line.key, { discount_percent: '0' }, t.draft.did.written('price', number))}>
            {text.removeDiscount}
          </Button>
        </p>
      )}
      {line.tax_point_date !== null && (
        <p className="note">
          {text.delivered(line.tax_point_date)}{' '}
          <Button look="link" onClick={() => actions.change(line.key, { tax_point_date: null }, t.draft.did.date)}>
            {text.removeDelivered}
          </Button>
        </p>
      )}
    </>
  )
}

type GrowingProps = Omit<React.ComponentProps<'textarea'>, 'onChange' | 'value'> & { value: string; onChange: (value: string) => void }

/** A field that is as high as its text, so that everything can be read. */
function Growing({ value, onChange, ...rest }: GrowingProps) {
  const field = useRef<HTMLTextAreaElement>(null)
  useLayoutEffect(() => {
    const element = field.current
    if (!element) return
    const fit = () => {
      element.style.height = 'auto'
      element.style.height = `${element.scrollHeight + element.offsetHeight - element.clientHeight}px`
    }
    fit()
    // Where it breaks depends on the width. Its height only changes in the next frame: while the sizes are being read, it's an error of the page.
    let width = element.offsetWidth
    let next = 0
    const watch = new ResizeObserver(() => {
      if (element.offsetWidth === width) return
      width = element.offsetWidth
      cancelAnimationFrame(next)
      next = requestAnimationFrame(fit)
    })
    watch.observe(element)
    return () => {
      watch.disconnect()
      cancelAnimationFrame(next)
    }
  }, [value])
  return <textarea {...rest} ref={field} rows={1} value={value} onChange={(event) => onChange(event.target.value.replace(/\n/g, ' '))} />
}
