// SPDX-License-Identifier: AGPL-3.0-or-later
// The questions about a payment, one after the other: how much, when, how, what the customer kept, and what else it paid.
import type { Day, Decimal, PaymentMechanism, ReceiptSummary } from '../contract/types.ts'
import { usePlaceOf } from '../company/place.tsx'
import { readDay, writeDay } from '../days.ts'
import { inField } from '../draft/content.ts'
import { Button } from '../parts/button.tsx'
import { Choice } from '../parts/choice.tsx'
import { Field, Radios } from '../parts/field.tsx'
import { Notice } from '../parts/problem.tsx'
import { t } from '../texts/index.ts'
import { lawsOf, LONGEST_LAW, needsSure, newKept, newPaid, saidOf, withoutDocuments, withoutPayment, type Ask, type Kept, type Paid, type Written } from './content.ts'
import { Receipts } from './receipts.tsx'
import type { Owed } from './receive.tsx'

/** What is wrong in a place, in the words of the pointers of the server. */
export type Say = (place: string) => string | null
type PartProps = { written: Written; write: (change: Partial<Written>) => void; say: Say }
type Documents = { nameOf: (document: string) => string; owedOf: (document: string) => Decimal }

const EUROS = { inputMode: 'decimal', autoComplete: 'off', suffix: <span className="suffix">€</span> } as const

/** The receipts of each document, and whether someone still has to say that they saw them. */
export type Given = {
  /** `null` while nobody knows. */
  receiptsOf: (document: string) => ReceiptSummary[] | null
  askOf: (document: string) => Ask | null
  isSeen: (document: string) => boolean
  see: (document: string, isSeen: boolean) => void
  /** They pressed the button without it. */
  isTried: boolean
  /** There may be others, and they couldn't be read. */
  isUnsure: (document: string) => boolean
}

/**
 * One document of this payment, and every one of them goes through here: how much came in, the receipts that it already has, and the
 * box if this may be the same money (`whyAsk`).
 */
function Received({ written, write, say, nameOf, owedOf, document, receiptsOf, askOf, isSeen, see, isTried, isUnsure }: PartProps & Documents & Given & { document: string }) {
  const { lines } = written
  const at = lines.findIndex((it) => it.document === document)
  const line = lines[at]
  if (!line) return null
  const owed = owedOf(document)
  const receipts = receiptsOf(document)
  const has = receipts !== null && receipts.length > 0
  const isOld = isUnsure(document)
  // Whoever says now that they saw them didn't see them all.
  const ask = isOld ? null : askOf(document)
  const isMissing = isTried && ask !== null && !isSeen(document)
  const text = t.receive
  return (
    <div className="one">
      <Field
        id={`lines/${at}/received`}
        label={nameOf(document)}
        value={line.received}
        onChange={(received) => write({ lines: lines.map((it) => (it === line ? { ...it, received } : it)) })}
        // What is missing is as old as the receipts are.
        hint={isOld ? null : written.withheld === 'yes' ? t.withholding.withoutIt(owed) : text.owed(owed)}
        error={say(`lines/${at}/received`)}
        {...EUROS}
      />
      {/* It has some, and they take the room of these lines, so that nothing moves when they come. */}
      {receipts === null && !isOld && (
        <Notice look="plain" title={text.hasSome}>
          <p>{text.reading}</p>
          <p>{text.alreadyText}</p>
        </Notice>
      )}
      {isOld && (
        <Notice {...(has && { title: text.unsure.title })}>
          <Receipts items={receipts ?? []} />
          <p>{has ? text.unsure.some : text.unsure.none}</p>
        </Notice>
      )}
      {!isOld && (has || ask !== null) && (
        <Notice {...(ask === null && { look: 'plain' })} title={has ? text.already(receipts.length) : text.none}>
          <Receipts items={receipts ?? []} />
          {ask === null ? (
            <p>{text.alreadyText}</p>
          ) : (
            <label className="check">
              <input type="checkbox" checked={isSeen(document)} aria-invalid={isMissing || undefined} onChange={(event) => see(document, event.target.checked)} />
              <span>{text.seen[ask]}</span>
            </label>
          )}
          {isMissing && <p className="error">{t.review.confirmFirst}</p>}
        </Notice>
      )}
    </div>
  )
}

/** The ones that this began with. The others are where each one is chosen. */
export function ReceivedPart({ of, ...props }: PartProps & Documents & Given & { of: readonly string[] }) {
  return (
    <section className="question" aria-labelledby="received">
      <h2 id="received">{t.receive.howMuch}</h2>
      {of.map((document) => (
        <Received key={document} document={document} {...props} />
      ))}
    </section>
  )
}

/** The most common ones, in this order. The others are one step away, so that nobody reads fourteen. */
const COMMON = ['TB', 'MB', 'CD', 'CC', 'NU'] as const satisfies readonly PaymentMechanism[]
const RARE = ['OU', 'CH', 'CO', 'TR', 'DE', 'CS', 'LC', 'CI', 'PR'] as const satisfies readonly PaymentMechanism[]
const isRare = (how: PaymentMechanism | null) => RARE.some((it) => it === how)

export function PaymentPart({ written, write, say, today }: PartProps & { today: Day }) {
  const { payments } = written
  const text = t.receive
  const change = (at: number, it: Partial<Paid>) => write({ payments: payments.map((old, i) => (i === at ? { ...old, ...it } : old)) })
  const another = () => write({ payments: [...payments, newPaid(payments[0]?.day ?? writeDay(today))] })
  return (
    <>
      {payments.map((it, i) => {
        const day = readDay(it.day, today)
        const isSeveral = payments.length > 1
        return (
          <section key={it.key} className="question" aria-label={isSeveral ? text.payment(i + 1) : undefined}>
            {isSeveral && <h2>{text.payment(i + 1)}</h2>}
            {(isSeveral || it.saysAmount) && <Field id={`payments/${i}/amount`} label={text.amount} value={it.amount} onChange={(amount) => change(i, { amount })} error={say(`payments/${i}/amount`)} {...EUROS} />}
            <Field
              id={`payments/${i}/date`}
              label={text.when}
              value={it.day}
              onChange={(value) => change(i, { day: value })}
              inputMode="numeric"
              autoComplete="off"
              hint={day === null ? text.whenHint : t.day(day)}
              error={say(`payments/${i}/date`)}
            />
            <Radios
              label={text.how}
              value={isRare(it.how) ? 'other' : it.how}
              options={[...COMMON.map((how) => ({ value: how as PaymentMechanism | 'other', label: text.mechanisms[how] })), { value: 'other', label: text.otherWay }]}
              onChange={(how) => change(i, { how: how === 'other' ? RARE[0] : how })}
              error={say(`payments/${i}/mechanism`)}
            />
            {isRare(it.how) && (
              <div className="field">
                <label id={`rare-${it.key}-label`} htmlFor={`rare-${it.key}`}>
                  {text.whichWay}
                </label>
                <Choice
                  id={`rare-${it.key}`}
                  labelledBy={`rare-${it.key}-label`}
                  value={it.how}
                  groups={[{ options: RARE.map((how) => ({ value: how, label: text.mechanisms[how] })) }]}
                  onChange={(how) => change(i, { how: how as PaymentMechanism })}
                />
              </div>
            )}
            {isSeveral && (
              <p className="tools">
                <Button look="link" onClick={() => write(withoutPayment(written, it.key))}>
                  {text.dropPayment(i + 1)}
                </Button>
              </p>
            )}
          </section>
        )
      })}
      <p className="tools">
        <Button look="link" onClick={another}>
          {text.twoWays}
        </Button>
      </p>
    </>
  )
}

export function WithheldPart({ written, write, say, nameOf, canWaive, less, isAsked, words = t.withholding }: PartProps & { nameOf: (document: string) => string; canWaive: boolean; /** What the question is about right now. */ less: string; /** It stays as it was while they write the amount. */ isAsked: boolean; /** In an invoice-receipt nothing is left to receive, so "no" is another thing. */ words?: { ask: string; answers: typeof t.withholding.answers } }) {
  const { withheld, alsoWaived, kept, lines } = written
  const text = t.withholding
  const change = (at: number, it: Partial<Kept>) => write({ kept: kept.map((old, i) => (i === at ? { ...old, ...it } : old)) })
  const answer = (next: Written['withheld']) => write({ withheld: next, about: less, kept: next === 'yes' && kept.length === 0 ? [newKept()] : kept })
  // It all came in, so nobody kept anything. Whoever has the waiver gets it all too, and the receipt has to say it.
  if (!isAsked) {
    return canWaive ? (
      <div className="question">
        <label className="check">
          <input type="checkbox" checked={withheld === 'waived'} onChange={(event) => answer(event.target.checked ? 'waived' : null)} />
          <span>{text.waives}</span>
        </label>
        <Lines of={withheld === 'waived' ? [...text.waivesHint, ...text.waivesMore] : text.waivesHint} />
      </div>
    ) : null
  }
  const answers = canWaive ? (['no', 'yes', 'waived'] as const) : (['no', 'yes'] as const)
  return (
    <section className="question" aria-label={words.ask}>
      <Radios label={words.ask} value={saidOf(written, less)} options={answers.map((value) => ({ value, label: words.answers[value] }))} onChange={answer} hint={text.who} error={say('withheld')} />
      {withheld === 'yes' && <Lines of={text.before} />}
      {withheld === 'waived' && <Waiver />}
      {withheld === 'yes' &&
        kept.map((it, i) => (
          <div key={it.key} className="question">
            {lines.length > 1 && (
              <Radios label={text.of} value={it.document} options={lines.map(({ document }) => ({ value: document, label: nameOf(document) }))} onChange={(document) => change(i, { document })} error={say(`withholdings/${i}/document`)} />
            )}
            <Field id={`withholdings/${i}/amount`} label={text.amount} value={it.amount} onChange={(amount) => change(i, { amount, lawThen: it.law })} error={say(`withholdings/${i}/amount`)} {...EUROS} />
            {it.amount !== '' && it.lawThen !== null && it.lawThen !== it.law && (
              <Notice>
                <p>{text.otherLawThen}</p>
                <p>
                  <Button look="link" onClick={() => change(i, { lawThen: it.law })}>
                    {text.sameAmount}
                  </Button>
                </p>
              </Notice>
            )}
            <LawField
              at={i}
              kept={it}
              // Written before the law, the amount is of the first one that they choose.
              onChange={(law) => change(i, { law, isSure: false, lawThen: it.lawThen ?? law })}
              error={say(`withholdings/${i}/law`)}
            />
            <Sure at={i} kept={it} onChange={(isSure) => change(i, { isSure })} error={say(`withholdings/${i}/sure`)} />
            {it.law === 'stamp' && (
              <Field id={`withholdings/${i}/description`} label={text.item} value={it.item} onChange={(item) => change(i, { item })} hint={text.itemHint} error={say(`withholdings/${i}/description`)} maxLength={LONGEST_LAW} autoComplete="off" className="third" />
            )}
            {it.law === 'other' && (
              <Field id={`withholdings/${i}/description`} label={text.words} value={it.words} onChange={(words) => change(i, { words })} hint={text.wordsHint} error={say(`withholdings/${i}/description`)} maxLength={LONGEST_LAW} autoComplete="off" />
            )}
            {kept.length > 1 && (
              <p className="tools">
                <Button look="link" onClick={() => write({ kept: kept.filter((other) => other !== it) })}>
                  {text.drop(i + 1)}
                </Button>
              </p>
            )}
          </div>
        ))}
      {withheld === 'yes' && (
        <p className="tools">
          <Button look="link" onClick={() => write({ kept: [...kept, newKept()] })}>
            {text.more}
          </Button>
        </p>
      )}
      {withheld === 'yes' && canWaive && (
        <>
          <label className="check">
            <input type="checkbox" checked={alsoWaived} onChange={(event) => write({ alsoWaived: event.target.checked })} />
            <span>{text.also}</span>
          </label>
          {alsoWaived && (
            <>
              <p className="soft">{text.alsoHint}</p>
              <Waiver />
            </>
          )}
        </>
      )}
    </section>
  )
}

const Lines = ({ of }: { of: readonly string[] }) => (
  <ul className="helps soft">
    {of.map((it) => (
      <li key={it}>{it}</li>
    ))}
  </ul>
)

/** Who can use it, before anyone says that they do. */
const Waiver = () => <Lines of={t.withholding.waiver} />

type LawProps<Value> = { at: number; kept: Kept; onChange: (value: Value) => void; error: string | null }

function LawField({ kept, onChange, error }: LawProps<Kept['law']>) {
  const { details } = usePlaceOf()
  const text = t.withholding
  const id = `law-${kept.key}`
  const groups = lawsOf(details).map(({ kind, laws }) => ({
    label: text.groups[kind],
    options: laws.map((it) => ({ value: it.name as string, label: text.laws[it.name], ...(it.percent !== null && { sub: text.usual(it.percent) }) })),
  }))
  const stamp = { label: text.groups.IS, options: [{ value: 'insurance', label: text.insurance }, { value: 'stamp', label: text.otherItem }] }
  const isStamp = kept.law === 'insurance' || kept.law === 'stamp'
  return (
    <div className="field law">
      <label id={`${id}-label`} htmlFor={id}>
        {text.law}
      </label>
      <Choice
        id={id}
        labelledBy={`${id}-label`}
        value={kept.law}
        groups={[...groups, stamp, { options: [{ value: 'other', label: text.otherLaw }] }]}
        onChange={(law) => onChange(law as Kept['law'])}
        isWrong={error !== null}
        describedBy={`${id}-note`}
      />
      <p id={`${id}-note`} className="note">
        {error ? <span className="error">{error}</span> : isStamp ? text.stampHint : text.lawHint}
      </p>
    </div>
  )
}

/** A company with a law of people. It can be right, so it's asked and never refused. */
function Sure({ kept, onChange, error }: LawProps<boolean>) {
  const { details } = usePlaceOf()
  if (!needsSure(details, kept.law)) return null
  const text = t.withholding.notForCompanies
  return (
    <Notice title={text.title}>
      <p>{text.text}</p>
      <label className="check">
        <input type="checkbox" checked={kept.isSure} aria-invalid={error ? true : undefined} onChange={(event) => onChange(event.target.checked)} />
        <span>{text.sure}</span>
      </label>
      {error && <p className="error">{error}</p>}
    </Notice>
  )
}

/** The same money often pays more than one invoice. How much of each one is right below it, where the person is. */
export function Others({ others, hasMore, ...props }: PartProps & Documents & Given & { others: Owed[]; hasMore: boolean }) {
  const { written, write } = props
  const { lines, kept } = written
  const toggle = ({ id, outstanding }: Owed) => {
    const isIn = lines.some((it) => it.document === id)
    if (isIn) return write(withoutDocuments(written, [id]))
    write({
      lines: [...lines, { document: id, received: written.withheld === 'yes' ? '' : inField(outstanding, 2) }],
      // While there was only one, nobody said that it was of that one.
      kept: lines.length === 1 ? kept.map((it) => ({ ...it, document: '' })) : kept,
    })
  }
  return (
    <fieldset className="question radios">
      <legend>{t.receive.alsoPaid}</legend>
      <div>
        {others.map((it) => {
          const isIn = lines.some((line) => line.document === it.id)
          return (
            <div key={it.id}>
              <label className="check">
                <input type="checkbox" checked={isIn} onChange={() => toggle(it)} />
                <span>{t.receive.other(it.number, it.outstanding)}</span>
              </label>
              {isIn && <Received document={it.id} {...props} />}
            </div>
          )
        })}
      </div>
      {hasMore && <p className="note">{t.receive.onlySome(others.length)}</p>}
    </fieldset>
  )
}
