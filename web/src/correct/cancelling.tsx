// SPDX-License-Identifier: AGPL-3.0-or-later
// Cancelling something that was issued, whatever it is. First where the original is, then why, and what happens. Only an
// administrator does it, and whoever isn't one finds at the end what to send to someone who is.
import { useState, type ReactNode } from 'react'
import { usePlaceOf } from '../company/place.tsx'
import type { Attempt } from '../company/shelf.ts'
import type { CancelDocument, Cancellation, Warning } from '../contract/types.ts'
import { Confirm, withIt } from '../draft/confirm.tsx'
import { Doubt, OnceKnown } from '../draft/doubt.tsx'
import type { AnyAnswer } from '../draft/saver.ts'
import { Button } from '../parts/button.tsx'
import { Copy } from '../parts/copy.tsx'
import { isSecondHalf } from '../parts/echo.ts'
import { Radios } from '../parts/field.tsx'
import { Notice, Refused, type Refusal } from '../parts/problem.tsx'
import { Title } from '../parts/title.tsx'
import { useTurn } from '../parts/turn.ts'
import { t } from '../texts/index.ts'
import { News } from './news.tsx'
import { Reason } from './reason.tsx'
import { useForSure, type Send } from './sure.ts'

type Original = 'never' | 'back' | 'kept'
type Props<Body> = {
  id: string
  what: Attempt['what']
  title: string
  number: string
  isPrinted: boolean
  children?: ReactNode
  /** What has to go first. With it nobody is asked anything. */
  inTheWay?: ReactNode
  /** What to do if the customer still has the original. */
  kept: string
  /** And if they never give it back. */
  otherwise?: ReactNode
  suggestions: readonly string[]
  effects: string[]
  /** What else changes with it, to see before pressing. */
  also?: ReactNode
  /** Where an administrator does the same. */
  address: string
  read: () => Promise<AnyAnswer<Body>>
  /** What can't be undone goes inside `send` (sure.ts). */
  ask: (body: CancelDocument, send: Send) => Promise<AnyAnswer<unknown>>
  onDone: () => void
  onBack: () => void
  /** Ends when what there is now is here. */
  onReload: () => Promise<void>
}

export function Cancelling<Body extends { cancellation: Cancellation | null }>(props: Props<Body>) {
  const { id, what, title, number, isPrinted, children, inTheWay, kept, otherwise, suggestions, effects, also, address, read, ask, onDone, onBack, onReload } = props
  /** Only what the person said here. Nothing answers for them. */
  const [said, setSaid] = useState<Original | null>(null)
  /** After someone restored a backup, the server may not know that the original left, and the person may. */
  const [saysItLeft, setSaysItLeft] = useState(false)
  const hasLeft = isPrinted || saysItLeft
  // One that never left can't be with the customer. If it leaves meanwhile, the server says it.
  const original = hasLeft ? said : 'never'
  /** It left while this was open, so what they said was about something else. */
  const [timesLeft, setTimesLeft] = useState(0)
  const [isReading, setReading] = useState(false)
  const [reason, setReason] = useState('')
  const [wasTried, setTried] = useState(false)
  const [asked, setAsked] = useState<{ code: Warning; detail: string }[]>([])
  const [confirmed, setConfirmed] = useState<ReadonlySet<Warning>>(new Set())
  const [refusal, setRefusal] = useState<Refusal | null>(null)
  const { role, shelf } = usePlaceOf()
  const { phase, unknown, stillUnknown, run } = useForSure(id)
  const turn = useTurn()
  const text = t.correct.cancel
  const isAdmin = role === 'admin'
  const toConfirm = [...new Set(asked.map((it) => it.code))]
  const missing = toConfirm.find((it) => !confirmed.has(it))
  const mustConfirm = missing !== undefined

  const readAgain = async () => {
    setReading(true)
    await onReload()
    setReading(false)
  }
  const cancel = async () => {
    setTried(true)
    if (isReading || original === null || original === 'kept' || reason.trim() === '') return
    if (missing) return document.getElementById(`confirm-${missing}`)?.focus()
    setRefusal(null)
    let isAsItWas = false
    const still = turn.begin()
    const outcome = await run({
      what,
      still,
      // It can't be done twice, so once it's read as it was, the refusal is all there is to say.
      isProved: () => isAsItWas,
      issue: async (send) => {
        const answer = await ask({ reason: reason.trim(), original_printed: hasLeft, original_recovered: hasLeft, confirmed: [...confirmed] }, send)
        return answer.ok ? read() : answer
      },
      find: async () => {
        const answer = await read()
        isAsItWas = answer.ok && answer.body.cancellation === null
        // It's there as always, so nothing says that it was cancelled.
        return isAsItWas ? { ok: false, problem: null, outdated: false } : answer
      },
    })
    if (!outcome) return
    if (outcome.is === 'issued') {
      shelf.forget(id)
      return void still(onDone)
    }
    if (outcome.is === 'not_asked') {
      if (outcome.why === 'silent') setRefusal({ problem: null })
      if (outcome.why === 'unavailable') setRefusal({ problem: null, isUnavailable: true, text: text.unavailable })
      return
    }
    const { problem } = outcome
    // Also while nobody knows: asking again without it would be refused forever.
    if (problem?.code === 'needs_confirmation') {
      // Nobody was asked before, so nothing is wrong with what they did.
      setTried(false)
      setAsked(problem.errors.map(({ code, detail }) => ({ code: code as Warning, detail })))
    }
    if (outcome.is === 'unknown' || problem === null || problem.code === 'needs_confirmation') return
    if (problem.errors.some((it) => it.code === 'original_was_printed')) {
      // They were never asked, so there is nothing to forget. What they wrote stays.
      setTried(false)
      await readAgain()
      setTimesLeft(timesLeft + 1)
      // The reason can be wrong too, and it comes together.
      const errors = problem.errors.filter((it) => it.code !== 'original_was_printed')
      return errors.length > 0 ? setRefusal({ problem: { ...problem, errors } }) : undefined
    }
    setRefusal({ problem })
    // A note or a receipt came in between, and it's what the screen has to show now.
    if (problem.code === 'invalid_fields') await readAgain()
  }

  return (
    <main className="page narrow">
      <Title key={unknown ? 'unknown' : 'ask'} isForever>
        {unknown ? text.unknown : title}
      </Title>
      <News count={timesLeft}>
        <Doubt isGoing={phase !== 'ready'} unknown={unknown} how={(isLater) => text.unknownText(number, isLater)}>
          {timesLeft > 0 && (
            <Notice title={text.left.title} isUrgent>
              <p>{text.left.text}</p>
            </Notice>
          )}
        </Doubt>
      </News>
      <p>{t.correct.of(number)}</p>
      {children}
      {inTheWay ? (
        // If it came in between, the button that they pressed is no longer here.
        <News count={refusal ? 1 : 0}>{inTheWay}</News>
      ) : (
        <>
          {!isPrinted && (
            <>
              <p>{text.neverLeft}</p>
              <label className="check">
                <input
                  type="checkbox"
                  checked={saysItLeft}
                  onChange={() => {
                    setSaysItLeft(!saysItLeft)
                    setSaid(null)
                  }}
                />
                <span>{text.itLeft}</span>
              </label>
            </>
          )}
          {hasLeft && (
            <Radios
              label={text.original.label}
              value={original}
              options={(isPrinted ? (['never', 'back', 'kept'] as const) : (['back', 'kept'] as const)).map((value) => ({ value, label: text.original[value] }))}
              onChange={setSaid}
              error={wasTried && original === null ? t.common.choose : null}
            />
          )}
          {original === 'kept' && (
            <Notice title={text.kept.title}>
              <p>{kept}</p>
              {otherwise}
            </Notice>
          )}
          {original !== null && original !== 'kept' && (
            <>
              <Reason value={reason} onChange={setReason} suggestions={suggestions} hint={text.reasonHint} error={wasTried && reason.trim() === '' ? t.correct.noReason : null} />
              <Effects items={effects} />
              {also}
              {toConfirm.map((code) => (
                <Confirm
                  key={code}
                  code={code}
                  about={{ details: asked.filter((it) => it.code === code).map((it) => it.detail) }}
                  isChecked={confirmed.has(code)}
                  isMissing={wasTried && !confirmed.has(code)}
                  onChange={(isChecked) => setConfirmed((old) => withIt(old, code, isChecked))}
                />
              ))}
              {wasTried && mustConfirm && <p className="error">{t.review.confirmFirst}</p>}
            </>
          )}
        </>
      )}
      {phase === 'silence' && <p role="status">{text.silence}</p>}
      <OnceKnown isGoing={phase !== 'ready'} unknown={unknown}>{refusal && !inTheWay && <Refused {...refusal} />}</OnceKnown>
      {stillUnknown && <p role="status">{stillUnknown}</p>}
      {!inTheWay && original !== null && original !== 'kept' && !isAdmin && <ForAdministrator address={address} />}
      <p className="actions">
        <Button isOff={phase !== 'ready'} onClick={onBack}>
          {t.common.back}
        </Button>
        {!inTheWay && original !== null && original !== 'kept' && isAdmin && (
          <Button
            look="main"
            working={(phase !== 'ready' || isReading) && text.working}
            onClick={(event) => {
              if (!isSecondHalf(event)) void cancel()
            }}
          >
            {text.button(number)}
          </Button>
        )}
      </p>
    </main>
  )
}

/** Never a credit note as a shortcut: it's for something else. */
function ForAdministrator({ address }: { address: string }) {
  const text = t.correct.cancel.administrator
  return (
    <Notice title={text.title}>
      <p>{text.text}</p>
      <p className="written">{address}</p>
      <p className="actions">
        <Copy text={address} />
      </p>
    </Notice>
  )
}

/** What happens to the invoice, to the customer and to the VAT, before anyone presses anything. */
export function Effects({ items }: { items: string[] }) {
  const { details } = usePlaceOf()
  return (
    <section className="effects" aria-labelledby="effects">
      <h2 id="effects">{t.correct.whatHappens(details.training)}</h2>
      <ul>
        {items.map((it) => (
          <li key={it}>{it}</li>
        ))}
      </ul>
    </section>
  )
}
