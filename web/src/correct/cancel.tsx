// SPDX-License-Identifier: AGPL-3.0-or-later
// Only what should never have been issued is cancelled, and only an administrator does it. Whoever isn't one goes the
// same way until the end, and there finds what to send to someone who is.
import { useState } from 'react'
import { usePlaceOf } from '../company/place.tsx'
import * as requests from '../contract/requests.ts'
import type { Document, Warning } from '../contract/types.ts'
import { Confirm, withIt } from '../draft/confirm.tsx'
import { Doubt, OnceKnown } from '../draft/doubt.tsx'
import { Button } from '../parts/button.tsx'
import { Copy } from '../parts/copy.tsx'
import { isSecondHalf } from '../parts/echo.ts'
import { Radios } from '../parts/field.tsx'
import { Notice, Refused, type Refusal } from '../parts/problem.tsx'
import { Title } from '../parts/title.tsx'
import { useTurn } from '../parts/turn.ts'
import { addressOf, go } from '../route.ts'
import { t } from '../texts/index.ts'
import { isInvoice } from './change.ts'
import { References, type Subject } from './correct.tsx'
import { News } from './news.tsx'
import { Notes } from './notes.tsx'
import { Reason } from './reason.tsx'
import { useForSure } from './sure.ts'

type Original = 'never' | 'back' | 'kept'
type Props = {
  subject: Subject
  why: 'data' | 'mistake' | 'exemption'
  onBack: () => void
  /** Ends when what there is now is here. */
  onReload: () => Promise<void>
}

export function Cancel({ subject: { document, known, receipts }, why, onBack, onReload }: Props) {
  const { company, details, role, ask, askOnce, shelf } = usePlaceOf()
  const { id, document_number: number } = document
  /** Only what the person said here. Nothing answers for them. */
  const [said, setSaid] = useState<Original | null>(null)
  /** After someone restored a backup, the server may not know that the original left, and the person may. */
  const [saysItLeft, setSaysItLeft] = useState(false)
  const hasLeft = document.original_printed || saysItLeft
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
  const { phase, unknown, stillUnknown, run } = useForSure(id)
  const turn = useTurn()
  const text = t.correct.cancel
  const isNote = !isInvoice(document)
  const notes = known?.notes ?? []
  const isAdmin = role === 'admin'
  const toConfirm = [...new Set(asked.map((it) => it.code))]
  const missing = toConfirm.find((it) => !confirmed.has(it))
  const mustConfirm = missing !== undefined

  const read = () => ask((entry) => requests.getDocument(entry, company, id))
  const readAgain = async () => {
    setReading(true)
    await onReload()
    setReading(false)
  }
  const cancel = async () => {
    setTried(true)
    if (isReading || original === null || original === 'kept' || reason.trim() === '') return
    if (missing) return globalThis.document.getElementById(`confirm-${missing}`)?.focus()
    setRefusal(null)
    let isAsItWas = false
    const still = turn.begin()
    const outcome = await run({
      what: { is: 'cancel', why },
      still,
      // It can't be done twice, so once it's read as it was, the refusal is all there is to say.
      isProved: () => isAsItWas,
      issue: async (send) => {
        const answer = await askOnce((entry) =>
          send(() =>
            requests.cancelDocument(entry, company, id, {
              reason: reason.trim(), original_printed: hasLeft, original_recovered: hasLeft, confirmed: [...confirmed],
            }),
          ),
        )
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
      return void still(() => {
        shelf.arrival = { id, how: 'cancelled' }
        go({ at: 'document', company, id }, 'replace')
      })
    }
    if (outcome.is === 'not_asked') {
      if (outcome.why === 'silent') setRefusal({ problem: null })
      if (outcome.why === 'unavailable') setRefusal({ problem: null, text: text.unavailable })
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

  const title = isNote ? t.correct.whys.note.name : t.correct.whys[why].name
  // The sale is as true with a wrong reason as with a wrong name.
  const inTheWay = text.blockedBy[why === 'exemption' ? 'data' : why]
  const isBlocked = notes.length > 0 || receipts.length > 0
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
      {isNote && <p>{text.trueNote}</p>}
      {isBlocked ? (
        // If it came in between, the button that they pressed is no longer here.
        <News count={refusal ? 1 : 0}>
          <Notice title={text.blocked(number)}>
            {notes.length > 0 && (
              <>
                <p>{inTheWay.notes}</p>
                <Notes notes={notes} />
              </>
            )}
            {receipts.length > 0 && (why === 'mistake' || notes.length === 0) && (
              <>
                <p>{inTheWay.receipts}</p>
                <References items={receipts} haveScreen={false} />
                <p>{text.noReceiptScreen}</p>
              </>
            )}
            {(why === 'mistake' || notes.length > 0) && <p>{inTheWay.end}</p>}
          </Notice>
        </News>
      ) : (
        <>
          {!document.original_printed && (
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
              options={(document.original_printed ? (['never', 'back', 'kept'] as const) : (['back', 'kept'] as const)).map((value) => ({ value, label: text.original[value] }))}
              onChange={setSaid}
              error={wasTried && original === null ? t.common.choose : null}
            />
          )}
          {original === 'kept' && (
            <Notice title={text.kept.title}>
              <p>{text.kept[why]}</p>
            </Notice>
          )}
          {original !== null && original !== 'kept' && (
            <>
              <Reason
                value={reason}
                onChange={setReason}
                suggestions={isNote ? t.correct.reasons.note : t.correct.reasons[why]}
                hint={text.reasonHint}
                error={wasTried && reason.trim() === '' ? t.correct.noReason : null}
              />
              <Effects items={[isNote ? text.effects.noteEnds : text.effects.ends(number), isNote ? text.effects.customerNote : text.effects.customer, ...(isNote ? [text.effects.note] : why === 'mistake' ? [text.effects.vat] : [text.effects[why]]), ...(details.training ? [] : [text.effects.saft])]} />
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
      <OnceKnown isGoing={phase !== 'ready'} unknown={unknown}>{refusal && !isBlocked && <Refused {...refusal} />}</OnceKnown>
      {stillUnknown && <p role="status">{stillUnknown}</p>}
      {!isBlocked && original !== null && original !== 'kept' && !isAdmin && <ForAdministrator document={document} why={why} />}
      <p className="actions">
        <Button isOff={phase !== 'ready'} onClick={onBack}>
          {t.common.back}
        </Button>
        {!isBlocked && original !== null && original !== 'kept' && isAdmin && (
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
function ForAdministrator({ document, why }: { document: Document; why: Props['why'] }) {
  const { company } = usePlaceOf()
  const address = location.origin + addressOf({ at: 'correct', company, id: document.id, why })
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
