// SPDX-License-Identifier: AGPL-3.0-or-later
// What comes back or changes in an invoice, line by line. It's saved as the draft of a note, which someone reviews
// before issuing it. The only thing that is worked out here is a difference of prices, and it shows.
import { useEffect, useId, useRef, useState, type FormEvent, type ReactNode } from 'react'
import { usePlaceOf } from '../company/place.tsx'
import * as requests from '../contract/requests.ts'
import { exemptionReasons } from '../contract/tax.ts'
import type { CorrectableLine, Day, Decimal, Document, VatCategory } from '../contract/types.ts'
import { rateOn } from '../draft/compare.ts'
import { inField, NO_NIF, PRICE_PLACES } from '../draft/content.ts'
import { amountOf, isSameAmount, readNumber, units, withCents } from '../numbers.ts'
import { Button } from '../parts/button.tsx'
import { Choice } from '../parts/choice.tsx'
import { Field, Radios } from '../parts/field.tsx'
import { Link } from '../parts/link.tsx'
import { useLoaded } from '../parts/loaded.ts'
import { Notice, Refused, type Refusal } from '../parts/problem.tsx'
import { Title } from '../parts/title.tsx'
import { addressOf, go, type Why } from '../route.ts'
import { t } from '../texts/index.ts'
import { differenceOf, isAsItReads, isExempt, leftOf, NOTHING, priceOf, readable, returnOf, vatOf, type Change, type Changes, type Wrong } from './change.ts'
import { newInvoice } from './correct.tsx'
import { Changed, News } from './news.tsx'
import { Notes, type Known } from './notes.tsx'
import { Reason } from './reason.tsx'
import { useSaveNote } from './save.ts'

type NoteWhy = Extract<Why, 'returned' | 'price' | 'units' | 'vat'>
type Props = { document: Document; start: Known; why: NoteWhy; onBack: () => void }

/** When it became wrong decides how long there is to correct it. */
type Said = {
  changes: Changes; reason: string; when: When | null; howMany: Units | null; isSaid: boolean; isPrivate: 'yes' | 'no' | null
  /** What there was of the invoice when they said it. After it changes, none of this is an answer. */
  about: string
}
type When = 'wrong' | 'later'
type Units = 'more' | 'less' | 'back'

const aboutOf = ({ correctable }: Known) => JSON.stringify(correctable)

const worksOut = { returned: returnOf, units: returnOf, price: priceOf, vat: vatOf }

export function NoteForm({ document, start, why, onBack }: Props) {
  const { company, allSeries, reload, shelf } = usePlaceOf()
  /** What they wrote here before going to the review, or to one of the notes. */
  const place = `${document.id} ${why}`
  const [{ before, isOld }] = useState(() => {
    const about = aboutOf(start)
    const said = shelf.answers.get(place) as Said | undefined
    const last = shelf.known.get(document.id)
    // Filled in again, it would be the same credit twice. Only what they were here to do stays.
    const before: Partial<Said> | undefined = said && said.about !== about ? { howMany: said.howMany, isSaid: said.isSaid } : said
    return { before, isOld: last !== undefined && (last.about !== about || last.mustSee) }
  })
  const { isWorking, save } = useSaveNote(document.id, why)
  /** What the values on the screen are about. It's read again before saving, and nothing is worked out behind anyone. */
  const [known, setKnown] = useState(start)
  /** Someone else corrected it in the meantime, and the person has to say that they saw it. */
  const [timesChanged, setTimesChanged] = useState(isOld ? 1 : 0)
  const [hasSeen, setSeen] = useState(false)
  const mustSee = timesChanged > 0 && !hasSeen
  const { correctable, notes } = known
  const [changes, setChanges] = useState<Changes>(before?.changes ?? NOTHING)
  const [reason, setReason] = useState(before?.reason ?? '')
  const [when, setWhen] = useState<When | null>(before?.when ?? null)
  const [howMany, setHowMany] = useState<Units | null>(before?.howMany ?? null)
  /** Choosing moves nobody to another page. Whoever uses the arrow keys goes through every option. */
  const [isSaid, setSaid] = useState(before?.isSaid ?? false)
  const [isPrivate, setPrivate] = useState<'yes' | 'no' | null>(before?.isPrivate ?? null)
  useEffect(() => {
    shelf.answers.set(place, { changes, reason, when, howMany, isSaid, isPrivate, about: aboutOf(known) } satisfies Said)
  }, [shelf, place, changes, reason, when, howMany, isSaid, isPrivate, known])
  const hasWritten = changes !== NOTHING || reason !== '' || when !== null || isPrivate !== null
  useEffect(() => {
    if (hasWritten || timesChanged > 0) shelf.known.set(document.id, { about: aboutOf(known), mustSee })
  }, [shelf, document.id, hasWritten, timesChanged, known, mustSee])
  /** How many times they asked to go on. Each one takes to the first thing that is missing, once it says so. */
  const [tries, setTries] = useState(0)
  const wasTried = tries > 0
  const form = useRef<HTMLFormElement>(null)
  useEffect(() => {
    if (tries > 0) form.current?.querySelector<HTMLElement>('[aria-invalid=true], .radios:has(.error) input')?.focus()
  }, [tries])
  const [refusal, setRefusal] = useState<Refusal | null>(null)
  const text = t.correct
  const lines = correctable.lines.filter((it) => leftOf(it) !== null)

  const change = worksOut[why](correctable, changes)
  const customer = useCustomerKind(why === 'vat' ? document : null)
  const isUp = change.is === 'note' && change.kind === 'ND'
  const asksWho = why === 'vat' && isUp && customer === 'unknown'
  /** They already paid the VAT inside the price, so in general nothing is issued. */
  const isForNobody = why === 'vat' && isUp && (customer === 'private' || (asksWho && isPrivate === 'yes'))

  const wrong = change.is === 'wrong' ? change.wrong : []
  const errorOf = (line: number): string | null => {
    const it = wrong.find((other) => other.line === line)
    return it ? wrongText(it, correctable.lines) : null
  }
  const missing = {
    when: why === 'price' && !when,
    who: asksWho && !isPrivate,
    change: change.is === 'nothing',
    reason: reason.trim() === '',
  }
  const series = change.is === 'note' ? allSeries.find((it) => it.kind === change.kind && it.cash_vat === correctable.cash_vat) : undefined

  /** "Desconto" isn't why the price was already wrong. What they wrote themselves stays. */
  const sayWhen = (next: When) => {
    const others = text.reasons[next === 'wrong' ? 'priceLater' : 'priceWrong']
    if (others.includes(reason)) setReason('')
    setWhen(next)
  }
  const submit = async (event: FormEvent) => {
    event.preventDefault()
    if (isWorking) return
    setTries(tries + 1)
    setRefusal(null)
    if (change.is !== 'note' || missing.when || missing.who || missing.reason || !series || mustSee) return
    const stopped = await save({ series_id: series.id, reason: reason.trim(), correction: change.correction }, known)
    if (stopped?.is === 'refused') return setRefusal(stopped.refusal)
    if (stopped?.is === 'changed') {
      setKnown(stopped.known)
      // How much was about the invoice as it was before.
      setChanges(NOTHING)
      setTimesChanged(timesChanged + 1)
      setSeen(false)
      setTries(0)
    }
  }

  if (why === 'units' && !isSaid) {
    return (
      <main className="page narrow">
        <Title key="units">{text.whys.units.name}</Title>
        <Radios
          label={text.units.label}
          value={howMany}
          options={(['more', 'less', 'back'] as const).map((value) => ({ value, label: text.units.options[value] }))}
          onChange={setHowMany}
        />
        {howMany === 'less' && (
          <>
            <p>{text.units.less(document.document_number)}</p>
            <p>{text.units.lessDeadline}</p>
          </>
        )}
        <p className="actions">
          <Button onClick={onBack}>{t.common.back}</Button>
          {howMany === 'less' && (
            <Button look="main" onClick={() => newInvoice(company)}>
              {t.company.new}
            </Button>
          )}
          {(howMany === 'back' || howMany === 'more') && (
            <Button
              look="main"
              onClick={() => (howMany === 'more' ? setSaid(true) : go({ at: 'correct', company, id: document.id, why: 'returned' }, 'replace'))}
            >
              {text.goOn}
            </Button>
          )}
        </p>
      </main>
    )
  }

  if (correctable.cancelled || lines.length === 0) {
    return (
      <main className="page narrow">
        <Title key="nothing">{text.changed.title(document.document_number)}</Title>
        <p>{correctable.cancelled ? text.alreadyCancelled : text.nothingLeft}</p>
        <Notes notes={notes} />
        <p className="actions">
          <Button onClick={onBack}>{t.common.back}</Button>
        </p>
      </main>
    )
  }
  const deadline = deadlineOf(why, change, when)
  return (
    <main className="page narrow">
      <Title key="form">{why === 'units' ? text.units.options.more : text.whys[why].name}</Title>
      <p>{text.of(document.document_number)}</p>
      <form ref={form} className="correct" onSubmit={submit} noValidate>
        {timesChanged > 0 && (
          <News count={timesChanged}>
            <Changed number={document.document_number} text={isOld ? text.changed.wasOld : text.changed.text} known={known} hasSeen={hasSeen} onSeen={setSeen} label={text.changed.seen} mustSee={wasTried && mustSee} />
          </News>
        )}
        {why === 'price' && (
          <Radios
            label={text.when.label}
            value={when}
            options={[
              { value: 'wrong', label: text.when.wrong },
              { value: 'later', label: text.when.later },
            ]}
            onChange={sayWhen}
            error={wasTried && missing.when ? t.common.choose : null}
          />
        )}
        <Lines
          title={text.linesTitle[why]}
          before={
            (why === 'returned' || why === 'units') && (
              <Button
                onClick={() => setChanges({ ...NOTHING, units: Object.fromEntries(lines.map((it) => [it.line_number, inField(it.units_left ?? '0', 0)])) })}
              >
                {why === 'returned' ? text.all : text.allWrong}
              </Button>
            )
          }
          lines={lines}
          field={(line) => {
            const error = errorOf(line.line_number)
            const set = <Key extends keyof Changes>(key: Key, value: Changes[Key][number]) =>
              setChanges((old) => ({ ...old, [key]: { ...old[key], [line.line_number]: value } }))
            if (why === 'price') return <PriceField line={line} value={changes.prices[line.line_number] ?? ''} onChange={(it) => set('prices', it)} error={wasTried ? error : null} />
            if (why === 'vat') return <RateField line={line} day={document.date} value={changes.rates[line.line_number] ?? null} onChange={(it) => set('rates', it)} error={wasTried ? error : null} />
            return <UnitsField line={line} value={changes.units[line.line_number] ?? ''} onChange={(it) => set('units', it)} error={error} />
          }}
        />
        {change.is === 'note' && 'everything' in change.correction && lines.length > 0 && <p className="note">{text.everything}</p>}
        {change.is === 'both_ways' && (
          <Notice look="bad">
            <p>{why === 'vat' ? text.bothRates : text.bothPrices}</p>
          </Notice>
        )}
        {wasTried && missing.change && (
          <Notice look="bad" isUrgent>
            <p>{text.nothing[why]}</p>
          </Notice>
        )}
        {asksWho && (
          <Radios
            label={text.private.label}
            value={isPrivate}
            options={[
              { value: 'no', label: text.private.no },
              { value: 'yes', label: text.private.yes },
            ]}
            onChange={setPrivate}
            error={wasTried && missing.who ? t.common.choose : null}
          />
        )}
        {isForNobody ? (
          <Notice title={text.private.title}>
            <p>{text.private.text}</p>
            {document.customer.nif === NO_NIF && <p>{text.private.noNif}</p>}
          </Notice>
        ) : (
          <>
            <Reason
              value={reason}
              onChange={setReason}
              suggestions={text.reasons[why === 'price' ? (when === 'wrong' ? 'priceWrong' : 'priceLater') : why]}
              hint={text.reasonHint}
              error={wasTried && missing.reason ? text.noReason : null}
            />
            {deadline && (
              <Notice look="plain" title={text.deadline.title}>
                <p>{deadline}</p>
                <p>{text.deadline.confirm}</p>
              </Notice>
            )}
            {change.is === 'note' && !series && (
              <Notice look="bad" title={text.noSeries(change.kind)}>
                <p>{text.noSeriesText}</p>
                <p className="actions">
                  <Button onClick={reload}>{t.common.retry}</Button>
                </p>
              </Notice>
            )}
            {refusal && <Refused {...refusal} />}
          </>
        )}
        <p className="actions">
          <Button onClick={() => (why === 'units' ? setSaid(false) : onBack())}>{t.common.back}</Button>
          {!isForNobody && (
            <Button look="main" type="submit" className={mustSee ? 'faded' : undefined} working={isWorking && t.common.loading}>
              {text.review}
            </Button>
          )}
        </p>
      </form>
      {why === 'vat' && lines.some(isExempt) && (
        <p className="soft">
          {text.onlyExemption}{' '}
          <Link className="link" to={addressOf({ at: 'correct', company, id: document.id, why: 'exemption' })}>
            {text.whys.exemption.name}
          </Link>
        </p>
      )}
      {why === 'returned' && (
        <p className="soft">
          {text.onlyPrice}{' '}
          <Link className="link" to={addressOf({ at: 'correct', company, id: document.id, why: 'price' })}>
            {text.whys.price.name}
          </Link>
        </p>
      )}
    </main>
  )
}

function deadlineOf(why: NoteWhy, change: Change, when: When | null): string | null {
  const text = t.correct.deadline
  if (why === 'returned') return text.later + ' ' + text.goods
  if (why === 'units') return text.tooMuch
  if (change.is !== 'note') return null
  if (why === 'vat') return change.kind === 'NC' ? text.vatTooMuch : text.vatTooLittle
  if (when === null) return null
  if (when === 'later') return change.kind === 'NC' ? text.later : text.debit
  return change.kind === 'NC' ? text.tooMuch : text.tooLittle
}

function wrongText({ line, why }: Wrong, lines: CorrectableLine[]): string {
  const text = t.correct.wrong
  const it = lines.find((other) => other.line_number === line)
  if (why === 'more_than_left') return text.moreThanLeft(withCents(it?.units_left ?? '0', 0), it?.unit ?? '')
  return why === 'no_reason' ? text.noReason : t.problem.number[why]
}

/** `unknown` while nobody wrote in the record if the customer has an activity. */
function useCustomerKind(document: Document | null): 'private' | 'business' | 'unknown' {
  const { company, ask } = usePlaceOf()
  const id = document?.customer.id ?? null
  const [loaded] = useLoaded(id && `customer ${id}`, () => ask((entry) => requests.getCustomer(entry, company, id ?? '')))
  // Without a NIF in the invoice, the server also takes them for a final consumer.
  if (document && (id === null || document.customer.nif === NO_NIF)) return 'private'
  const isTaxable = loaded.body?.customer.is_taxable_person
  return isTaxable === undefined || isTaxable === null ? 'unknown' : isTaxable ? 'business' : 'private'
}

type LinesProps = { title: string; before: ReactNode; lines: CorrectableLine[]; field: (line: CorrectableLine) => ReactNode }

function Lines({ title, before, lines, field }: LinesProps) {
  const id = useId()
  return (
    <section aria-labelledby={id}>
      <div className="pair">
        <h2 id={id}>{title}</h2>
        {before}
      </div>
      <ul className="pieces panel">
        {lines.map((line) => (
          <li key={line.line_number}>
            <b>{line.description}</b>
            {field(line)}
          </li>
        ))}
      </ul>
    </section>
  )
}

/** The line is right above, so only whoever can't see it hears it again. */
const OfLine = ({ name, line }: { name: string; line: CorrectableLine }) => (
  <>
    {name}
    <span className="only-read">: {line.description}</span>
  </>
)

type LineFieldProps<Value> = { line: CorrectableLine; value: Value; onChange: (value: Value) => void; error: string | null }

function UnitsField({ line, value, onChange, error }: LineFieldProps<string>) {
  const text = t.correct
  const most = units(line.units_left) ?? 0n
  const it = readNumber(value, 6)
  const now = it.is === 'number' ? (units(it.value) ?? 0n) : 0n
  const ONE = units('1') ?? 1n
  const step = (by: bigint) => {
    const next = now + by
    onChange(inField(amountOf(next < 0n ? 0n : next > most ? most : next), 0))
  }
  return (
    <div className="units">
      <Button aria-label={text.fewer(line.description)} isOff={now <= 0n} onClick={() => step(-ONE)}>
        −
      </Button>
      <Field label={<span className="only-read">{text.unitsOf(line.description)}</span>} value={value} onChange={onChange} inputMode="decimal" autoComplete="off" placeholder="0" error={error} hint={text.leftOf(withCents(line.units_left ?? '0', 0), line.unit)} />
      <Button aria-label={text.more(line.description)} isOff={now >= most} onClick={() => step(ONE)}>
        +
      </Button>
    </div>
  )
}

function PriceField({ line, value, onChange, error }: LineFieldProps<string>) {
  const text = t.correct
  const now = line.unit_price_now ?? '0'
  const it = readNumber(value, PRICE_PLACES)
  const shown = readable(now)
  const hasDiscount = !isSameAmount(line.discount_percent, '0')
  const sayHow = (written: string): string => {
    if (isAsItReads(now, written)) return text.sameAsItReads(shown.price, inField(shown.price, PRICE_PLACES))
    const difference = differenceOf(now, written)
    if (!difference) return text.samePrice
    const by = readable(difference.by)
    const changes = text.changes(difference.way, by, withCents(line.units_left ?? '0', 0), line.unit)
    // It's the first one that they see in the invoice, and the easiest one to write by mistake.
    return hasDiscount && isSameAmount(written, line.unit_price) ? `${text.withoutDiscount(line.discount_percent)} ${changes}` : changes
  }
  return (
    <Field
      label={<OfLine name={hasDiscount ? text.rightPriceWithDiscount : text.rightPrice} line={line} />}
      value={value}
      onChange={onChange}
      inputMode="decimal"
      autoComplete="off"
      placeholder={inField(shown.price, 2)}
      suffix={<span className="suffix">€</span>}
      error={error}
      hint={it.is === 'number' ? sayHow(it.value) : text.priceNow(shown, hasDiscount ? { price: line.unit_price, percent: line.discount_percent } : null)}
    />
  )
}

function RateField({ line, day, value, onChange, error }: Omit<LineFieldProps<Changes['rates'][number] | null>, 'onChange'> & { day: Day; onChange: (value: Changes['rates'][number]) => void }) {
  const id = useId()
  const text = t.correct
  const now = { vat_category: line.vat_category, vat_percent: line.vat_percent, exemption_code: line.exemption_code }
  const chosen = value ?? now
  // A note changes the tax. With the same rate the server refuses it, so it isn't offered, and neither is only another reason.
  const isWithout = !isExempt(line) && (chosen.vat_category === 'ISE' || chosen.vat_category === 'NS')
  const option = (vat_category: VatCategory, vat_percent: Decimal) => ({
    value: `${vat_category} ${amountOf(units(vat_percent) ?? 0n)}`, label: t.vat(vat_category, vat_percent, line.tax_region) ?? '', vat_category, vat_percent,
  })
  const others = (['NOR', 'INT', 'RED', 'ISE', 'NS'] as const).flatMap((vat_category) => {
    const vat_percent = rateOn(day, line.tax_region, vat_category)
    return vat_percent === null || isSameAmount(vat_percent, line.vat_percent) ? [] : [option(vat_category, vat_percent)]
  })
  // The one of the invoice as it is there, also if the law never had it.
  const same = option(line.vat_category, line.vat_percent)
  const rates = [same, ...others]
  const reasons = exemptionReasons.filter((it) => (it.first_day ?? '') <= day && day <= (it.last_day ?? '9'))
  return (
    <div className="field">
      <label id={`${id}-label`} htmlFor={`${id}-rate`}>
        <OfLine name={text.rightRate} line={line} />
      </label>
      <Choice
        id={`${id}-rate`}
        labelledBy={`${id}-label`}
        value={option(chosen.vat_category, chosen.vat_percent).value}
        groups={[{ options: rates }]}
        onChange={(it) => {
          const rate = rates.find((other) => other.value === it)
          if (rate) onChange({ vat_category: rate.vat_category, vat_percent: rate.vat_percent, exemption_code: rate === same ? line.exemption_code : null })
        }}
      />
      {isWithout && (
        <>
          <span id={`${id}-reason-label`} className="note">
            {text.exemption}
          </span>
          <Choice
            id={`${id}-reason`}
            labelledBy={`${id}-reason-label`}
            value={chosen.exemption_code}
            groups={[{ options: reasons.map((it) => ({ value: it.code, label: it.mention, sub: it.law })) }]}
            onChange={(it) => onChange({ ...chosen, exemption_code: it })}
            isWrong={error !== null}
          />
        </>
      )}
      <p className="note">{error ? <span className="error">{error}</span> : text.rateNow(same.label)}</p>
    </div>
  )
}
