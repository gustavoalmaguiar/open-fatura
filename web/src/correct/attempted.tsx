// SPDX-License-Identifier: AGPL-3.0-or-later
// Someone asked to cancel an invoice or to issue a note about it, and left before knowing if it was done. Whoever comes
// back sees what came of it, or that nobody knows, before choosing anything else.
import { useEffect, useState, useSyncExternalStore } from 'react'
import { usePlaceOf } from '../company/place.tsx'
import type { Attempt } from '../company/shelf.ts'
import * as requests from '../contract/requests.ts'
import type { Document, Receipt } from '../contract/types.ts'
import type { AnyAnswer } from '../draft/saver.ts'
import { Button } from '../parts/button.tsx'
import { Refused, type Refusal } from '../parts/problem.tsx'
import { Title } from '../parts/title.tsx'
import { useTurn } from '../parts/turn.ts'
import { go } from '../route.ts'
import { t } from '../texts/index.ts'
import { discardNote } from './discard.ts'

/** What was asked about this document, if it isn't the screen that asked for it that is open. */
export function useAttempt(id: string): Attempt | null {
  const { shelf } = usePlaceOf()
  const attempt = useSyncExternalStore(shelf.subscribe, () => shelf.attemptOf(id))
  return attempt && !attempt.isThere ? attempt : null
}

/** Cancelling is said in the same words, whatever it is. */
export const saidOf = ({ what }: Attempt) => t.correct.attempted[what.is === 'cancel_receipt' ? 'cancel' : what.is]

type Props = { id: string; number: string; attempt: Attempt; /** Ends when what there is now is here. */ onReload: () => Promise<void> }

export function Attempted({ id, number, attempt, onReload }: Props) {
  const here = usePlaceOf()
  const { company, ask, shelf, details } = here
  const { what, state } = attempt
  /** When someone looked, and it still wasn't done. */
  const [seenAt, setSeenAt] = useState<string | null>(null)
  const [isWorking, setWorking] = useState(false)
  const [refusal, setRefusal] = useState<Refusal | null>(null)
  const turn = useTurn()
  const text = saidOf(attempt)
  useEffect(() => setSeenAt(null), [state])

  const isDone = (found: Document | Receipt) => what.is === 'note' || what.is === 'receipt' || what.is === 'replacement' || found.cancellation !== null
  const isOfReceipt = what.is === 'receipt' || what.is === 'cancel_receipt'
  const place = isOfReceipt ? ({ at: 'receipt', company, id } as const) : ({ at: 'document', company, id: what.is === 'note' ? what.draft : what.is === 'replacement' ? what.invoice : id } as const)
  const look = async () => {
    if (isWorking) return
    setWorking(true)
    setRefusal(null)
    // Of when it was asked: with a slow answer it could have been done in the meantime.
    const hour = t.hour(Date.now() / 1000, details.time_zone)
    const answer: AnyAnswer<Document | Receipt> = isOfReceipt
      ? await ask((entry) => requests.getReceipt(entry, company, id))
      : await ask((entry) => requests.getDocument(entry, company, place.id))
    setWorking(false)
    if (answer.ok && isDone(answer.body)) return shelf.setAttempt(id, { ...attempt, state: 'done' })
    // A note that isn't a document yet is `not_found`, and that's an answer.
    if (answer.ok || answer.problem?.code === 'not_found') return setSeenAt(hour)
    setRefusal(answer)
  }
  /** What is in the way comes off, and what there is now is read before anyone chooses. */
  const goOn = async () => {
    if (isWorking) return
    setWorking(true)
    setRefusal(null)
    const still = turn.begin()
    if (what.is === 'note' && state !== 'done') {
      // Once it's deleted, not even a request that is still on its way can issue it.
      const gone = await discardNote(here, what.draft)
      if (gone.is === 'issued') {
        setWorking(false)
        return shelf.setAttempt(id, { ...attempt, state: 'done' })
      }
      if (gone.is === 'refused') {
        setWorking(false)
        return setRefusal(gone.refusal)
      }
      if (shelf.noteOf.get(id)?.draft === what.draft) shelf.noteOf.delete(id)
    }
    await onReload()
    // Whoever went somewhere else meanwhile finds this again when they come back.
    still(() => {
      go({ at: what.is === 'cancel_receipt' ? 'cancel_receipt' : 'correct', company, id, why: null }, 'replace')
      shelf.setAttempt(id, null)
    })
  }
  const show = () => {
    shelf.forget(id)
    shelf.setAttempt(id, null)
    go(place, 'replace')
  }
  /** The same thing once more, which never makes two. The screen that asks for it says it from there on. */
  const again = () => {
    shelf.setAttempt(id, { ...attempt, isThere: true })
    go(
      what.is === 'note' ? { at: 'draft', company, id: what.draft, isNew: false }
        : what.is === 'receipt' ? { at: 'receive', company, id, of: [...what.of], wasLost: true }
          : what.is === 'cancel_receipt' ? { at: 'cancel_receipt', company, id, why: what.why }
            : what.is === 'replacement' ? { at: 'replace', company, id, invoice: what.invoice, note: what.note, step: 'answer', wasLost: true }
              : { at: 'correct', company, id, why: what.why },
      'replace',
    )
  }
  return (
    <main className="page narrow">
      <Title key={state} isForever>
        {text[state].title}
      </Title>
      {number !== '' && <p>{t.correct.of(number)}</p>}
      <p role="status">{text[state].text(number)}</p>
      {seenAt && <p role="status">{text.seen(seenAt)}</p>}
      {refusal && <Refused {...refusal} isAside={state === 'unknown'} />}
      <p className="actions">
        <Button onClick={() => go({ at: 'company', company })}>{t.document.toList}</Button>
        {state === 'done' && (
          <Button look="main" onClick={show}>
            {text.show}
          </Button>
        )}
        {state === 'nothing' && (
          <Button look="main" working={isWorking && t.common.loading} onClick={() => void goOn()}>
            {t.correct.attempted.other}
          </Button>
        )}
        {state === 'unknown' && (
          <>
            {seenAt && (
              <Button isOff={isWorking} onClick={() => void goOn()}>
                {t.correct.attempted.other}
              </Button>
            )}
            <Button isOff={isWorking} onClick={() => void look()}>
              {t.correct.attempted.look}
            </Button>
            <Button look="main" isOff={isWorking} onClick={again}>
              {text.again}
            </Button>
          </>
        )}
      </p>
    </main>
  )
}
