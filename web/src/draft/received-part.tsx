// SPDX-License-Identifier: AGPL-3.0-or-later
// "Como recebeu?", right after the total. It's only there in a company with a series of invoice-receipts, and nobody answers for them:
// forgetting to choose would say that it was paid, or that it wasn't.
import { useState, type ReactNode } from 'react'
import { usePlaceOf } from '../company/place.tsx'
import { listOutstanding } from '../contract/requests.ts'
import type { Day, Decimal, PaymentMechanism } from '../contract/types.ts'
import { readDay, writeDay } from '../days.ts'
import { Button } from '../parts/button.tsx'
import { Choice } from '../parts/choice.tsx'
import { Field, Radios } from '../parts/field.tsx'
import { Refused, type Refusal } from '../parts/problem.tsx'
import { useTurn } from '../parts/turn.ts'
import { canWaive, newKept, type Wrong } from '../receive/content.ts'
import { WithheldPart } from '../receive/parts.tsx'
import { go } from '../route.ts'
import { t } from '../texts/index.ts'
import { at } from './found.ts'
import { COMMON, newWay, RARE, type Received, type Way, type Whole } from './received.ts'

const EUROS = { inputMode: 'decimal', autoComplete: 'off', suffix: <span className="suffix">€</span> } as const
type Answer = PaymentMechanism | 'not_yet' | 'other' | 'part'

type Props = {
  received: Received | null
  wrong: readonly Wrong[]
  /** Of the document. */
  day: Day
  today: Day
  /** What is left to receive without what was withheld, of what is on the screen now. */
  toReceive: Decimal | null
  /** A final consumer, and whoever buys as a person, keeps no tax. What was already written still shows, or nobody could take it out. */
  mayKeep: boolean
  /** They asked to review, so what is missing shows. */
  wasTried: boolean
  /** What the server says of it, or that nobody answered. */
  errors: readonly string[]
  /** The invoice was in cash accounting, and an invoice-receipt can't be. */
  wasCashVat: boolean
  /** What is worth a look, and stops nobody. */
  odds: ReactNode
  /** With a `group`, writing in the same field is one step to undo. */
  onChange: (received: Received, group?: string) => void
}

export function ReceivedPart({ received, wrong, day, today, toReceive, mayKeep, wasTried, errors, wasCashVat, odds, onChange }: Props) {
  const { details } = usePlaceOf()
  const text = t.received
  const whole = received?.is === 'all' ? received : null
  // Whatever they answer, the question stays in its place while they are here.
  const [wasAsked, setAsked] = useState(false)
  const asksTax = wasAsked || whole?.withheld === 'yes' || whole?.withheld === 'no'
  const [first, ...more] = whole?.ways ?? []
  const say = (place: string): string | null => {
    const it = wrong.find((one) => one.at === place)
    if (!it) return null
    const isMissing = it.why === 'empty' || it.why === 'choose' || it.why === 'sure'
    return isMissing && !wasTried ? null : t.receive.wrong[it.why]
  }
  const value: Answer | null = !received ? null : received.is !== 'all' ? received.is : !first ? null : first.isRare ? 'other' : first.how
  const answer = (next: Answer) => {
    if (next === 'not_yet') return onChange({ is: 'not_yet' })
    if (next === 'part') return onChange({ is: 'part', amount: '' })
    const isRare = next === 'other'
    const how = isRare ? null : next
    onChange(whole && first ? { ...whole, ways: [{ ...first, how, isRare }, ...more] } : { is: 'all', ways: [newWay(how, isRare)], withheld: null, alsoWaived: false, kept: [] })
  }
  return (
    <section className="question received" id={at.received} tabIndex={-1} aria-label={text.ask}>
      <Radios
        label={text.ask}
        value={value}
        options={[...COMMON.map((how) => ({ value: how as Answer, label: text.ways[how] })), { value: 'other', label: text.other }, { value: 'part', label: text.part }, { value: 'not_yet', label: text.notYet }]}
        onChange={answer}
        error={errors}
      />
      {odds}
      {whole && wasCashVat && (
        <div className="odd-box">
          <p>{text.notCashVat}</p>
        </div>
      )}
      {received?.is === 'part' && (
        <Field
          id="part"
          label={text.howMuch}
          value={received.amount}
          onChange={(amount) => onChange({ is: 'part', amount }, 'part')}
          hint={text.partHint}
          error={say('part')}
          className="third"
          {...EUROS}
        />
      )}
      {whole && <WholePart {...{ whole, day, today, toReceive, say }} onChange={onChange} />}
      {whole && mayKeep && (
        <WithheldPart
          written={{ lines: [{ document: 'this', received: '' }], payments: [], withheld: whole.withheld, about: '', alsoWaived: whole.alsoWaived, kept: whole.kept }}
          write={(change) => onChange({ ...whole, ...keptOf(change) }, 'withheld')}
          say={say}
          nameOf={() => ''}
          canWaive={canWaive(details)}
          less=""
          isAsked={asksTax}
          words={text.withheld}
        />
      )}
      {whole && mayKeep && !asksTax && (
        <p className="tools">
          <Button
            look="link"
            onClick={() => {
              setAsked(true)
              onChange({ ...whole, withheld: 'yes', kept: whole.kept.length > 0 ? whole.kept : [newKept()] })
            }}
          >
            {text.keepsTax}
          </Button>
        </p>
      )}
    </section>
  )
}

/** Before saying that it's another sale. The server says the number of that invoice, and the list of what is missing has it. */
export function PayThat({ number, customer }: { number: string; customer: string | null }) {
  const { company, ask } = usePlaceOf()
  const [isLooking, setLooking] = useState(false)
  const [refusal, setRefusal] = useState<Refusal | null>(null)
  const turn = useTurn('anything')
  const look = async () => {
    if (isLooking) return
    setLooking(true)
    setRefusal(null)
    const still = turn.begin()
    const answer = await ask((entry) => listOutstanding(entry, company, { customer_id: customer, filter: null, after: null, limit: 200 }))
    still(() => {
      setLooking(false)
      if (!answer.ok) return setRefusal(answer)
      const it = answer.body.items.find((one) => one.document_number === number)
      if (it) go({ at: 'receive', company, id: crypto.randomUUID(), of: [it.id], wasLost: false })
      else setRefusal({ problem: null, text: t.received.noLonger(number) })
    })
  }
  return (
    <>
      <p className="actions">
        <Button working={isLooking && t.common.loading} onClick={() => void look()}>
          {t.received.payThat(number)}
        </Button>
      </p>
      {refusal && <Refused {...refusal} />}
    </>
  )
}

/** Only what is of the tax. Saying that there was none takes out what was written of it. */
const keptOf = (change: { withheld?: 'no' | 'yes' | 'waived' | null; alsoWaived?: boolean; kept?: Whole['kept'] }): Partial<Whole> => ({
  ...(change.alsoWaived !== undefined && { alsoWaived: change.alsoWaived }),
  ...(change.kept !== undefined && { kept: change.kept }),
  ...(change.withheld !== undefined && (change.withheld === 'yes' ? { withheld: 'yes' as const } : { withheld: change.withheld, alsoWaived: false, kept: [] })),
})

type WholeProps = Pick<Props, 'day' | 'today' | 'toReceive'> & { whole: Whole; say: (place: string) => string | null; onChange: Props['onChange'] }

/** How much and when are already said. Only whoever was paid in another way has something else to write. */
function WholePart({ whole, day, today, toReceive, say, onChange }: WholeProps) {
  const text = t.received
  const { ways } = whole
  const [first] = ways
  const isSeveral = ways.length > 1
  if (!first) return null
  const change = (index: number, it: Partial<Way>, group?: string) => onChange({ ...whole, ways: ways.map((old, i) => (i === index ? { ...old, ...it } : old)) }, group)
  const paidAt = first.day === '' ? day : readDay(first.day, today)
  const which = (it: Way, index: number, codes: readonly PaymentMechanism[]) => (
    <div className="field">
      <label id={`way-${it.key}-label`} htmlFor={`payments/${index}/mechanism`}>
        {text.which}
      </label>
      <Choice
        id={`payments/${index}/mechanism`}
        labelledBy={`way-${it.key}-label`}
        value={it.how}
        isWrong={say(`payments/${index}/mechanism`) !== null}
        groups={[{ options: codes.map((how) => ({ value: how, label: t.receive.mechanisms[how] })) }]}
        onChange={(how) => change(index, { how: how as PaymentMechanism })}
      />
      {say(`payments/${index}/mechanism`) && <p className="error">{say(`payments/${index}/mechanism`)}</p>}
    </div>
  )
  return (
    <>
      {first.isRare && which(first, 0, RARE)}
      {!isSeveral && toReceive !== null && paidAt !== null && <p>{text.all(toReceive, paidAt === today ? null : paidAt)}</p>}
      {isSeveral &&
        ways.map((it, index) => (
          <div key={it.key} className="way">
            {index > 0 && which(it, index, [...new Set([...COMMON, ...RARE])])}
            <Field
              id={`payments/${index}/amount`}
              label={it.how === null ? text.howMuch : text.howMuchBy(it.how)}
              value={it.amount}
              onChange={(amount) => change(index, { amount }, `payments/${index}/amount`)}
              error={say(`payments/${index}/amount`)}
              className="third"
              {...EUROS}
            />
            {index > 0 && (
              <p className="tools">
                <Button look="link" onClick={() => onChange({ ...whole, ways: without(ways, it.key) })}>
                  {text.drop(index + 1)}
                </Button>
              </p>
            )}
          </div>
        ))}
      {isSeveral && toReceive !== null && <p className="soft">{text.adds(toReceive)}</p>}
      {first.day !== '' && (
        // One day for all of it: with two, it isn't the day of the sale in at least one of them, and that is an invoice.
        <Field
          id="payments/0/date"
          label={text.when}
          value={first.day}
          onChange={(value) => onChange({ ...whole, ways: ways.map((it) => ({ ...it, day: value })) }, 'payments/date')}
          inputMode="numeric"
          autoComplete="off"
          hint={paidAt === null ? t.receive.whenHint : t.day(paidAt)}
          error={say('payments/0/date')}
          className="third"
        />
      )}
      <p className="tools">
        <Button look="link" onClick={() => onChange({ ...whole, ways: [...ways, { ...newWay(null), day: first.day }] })}>
          {t.receive.twoWays}
        </Button>
        {first.day === '' && (
          <Button look="link" onClick={() => onChange({ ...whole, ways: ways.map((it) => ({ ...it, day: writeDay(day) })) })}>
            {text.otherDay}
          </Button>
        )}
      </p>
    </>
  )
}

/** With only one left it's all of it again, and nobody has to say how much. */
const without = (ways: readonly Way[], key: string): Way[] => {
  const left = ways.filter((it) => it.key !== key)
  return left.length === 1 ? left.map((it) => ({ ...it, amount: '' })) : left
}
