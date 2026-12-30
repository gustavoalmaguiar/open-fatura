// SPDX-License-Identifier: AGPL-3.0-or-later
// What was issued, and its PDF. Only the first one that is asked for is the original, so this never asks for it by
// itself, and never twice.
import { useEffect, useState, useSyncExternalStore } from 'react'
import { usePlaceOf } from '../company/place.tsx'
import type { Shelf } from '../company/shelf.ts'
import * as requests from '../contract/requests.ts'
import type { Day, Document } from '../contract/types.ts'
import { saidOf, useAttempt } from '../correct/attempted.tsx'
import { isInvoice, leftOf } from '../correct/change.ts'
import { References } from '../correct/correct.tsx'
import { isSameAmount } from '../numbers.ts'
import { Button } from '../parts/button.tsx'
import { Link } from '../parts/link.tsx'
import { useFocusNext } from '../parts/focus.ts'
import { useAskBeforeLeaving } from '../parts/leaving.ts'
import { useLoaded } from '../parts/loaded.ts'
import { Notice, Refused } from '../parts/problem.tsx'
import { Loading, Title } from '../parts/title.tsx'
import { Receipts } from '../receive/receipts.tsx'
import { addressOf, go } from '../route.ts'
import { whoIs } from '../parts/who.ts'
import { t } from '../texts/index.ts'
import { replaceIt } from '../correct/cancel.tsx'
import { InPlaceOf } from '../replace/next.tsx'
import { sameSale, useRepeat } from '../draft/repeat.ts'
import { HowPaid } from './how-paid.tsx'
import { ofDocument, Paper } from './paper.tsx'
import { Download } from './download.tsx'

/** `2026-12-28T10:15:30`, which is already the hour where the company is. */
const moment = (it: string) => t.document.at(it.slice(0, 10), it.slice(11, 16))

export function DocumentScreen({ id }: { id: string }) {
  const { company, ask, shelf } = usePlaceOf()
  const [arrival] = useState(() => (shelf.arrival?.id === id ? shelf.arrival : null))
  useEffect(() => {
    shelf.arrival = null
  }, [shelf])
  const [loaded, reload] = useLoaded(`document ${id}`, () => ask((entry) => requests.getDocument(entry, company, id)))
  const document = loaded.body
  if (!document) {
    const isGone = loaded.is === 'failed' && loaded.refusal.problem?.code === 'not_found'
    return (
      <main className="page narrow">
        {loaded.is === 'failed' ? (
          <>
            <Title>{isGone ? t.document.gone : t.document.label}</Title>
            {isGone ? <p>{t.document.goneText}</p> : <Refused {...loaded.refusal} onRetry={reload} />}
            <p className="actions">
              <Button onClick={() => go({ at: 'company', company })}>{t.document.toList}</Button>
            </p>
          </>
        ) : (
          <Loading>
            <div className="panel paper skeleton" />
          </Loading>
        )}
      </main>
    )
  }
  return <Shown document={document} arrival={arrival?.how ?? null} onReload={reload} />
}

type ShownProps = {
  document: Document
  arrival: NonNullable<Shelf['arrival']>['how'] | null
  onReload: () => void
}

function Shown({ document, arrival, onReload }: ShownProps) {
  const { company, details, canWrite, userCode, askMine } = usePlaceOf()
  const { customer, cancellation, corrects, replaces, replaced_by, kind, document_number: number } = document
  const text = t.document
  const place = [customer.postal_code, customer.city].filter(Boolean).join(' ')
  const address = [customer.address, place].filter(Boolean).join(', ')
  const isNew = arrival !== null && arrival !== 'already_issued' && arrival !== 'cancelled'
  // What was cancelled for a mistake needs another one, of the same day. The others are repeated for the next month.
  const { repeat, isRepeating, refusal } = useRepeat(document, cancellation ? sameSale : undefined)
  // What has another one in its place takes no more notes, and isn't cancelled before that one.
  const canCorrect = canWrite && !details.stopped && !cancellation && !replaced_by
  const attempt = useAttempt(document.id)
  const settled = useSettled(document)
  const note = kind === 'NC' || kind === 'ND' ? t.company.kinds[kind] : null
  return (
    <main className="page narrow">
      <Title isForever>{isNew ? text.issued(note, number) : text.title(note, number)}</Title>
      {arrival === 'already_issued' && (
        <Notice look="plain">
          <p>{t.draft.gone.alreadyIssued(document.user_code === userCode ? null : document.user_code)}</p>
        </Notice>
      )}
      {arrival === 'different' && (
        <Notice title={text.different}>
          <p>{text.differentText}</p>
        </Notice>
      )}
      {arrival === 'by_other' && (
        <Notice title={text.byOther(document.user_code)}>
          <p>{text.byOtherText}</p>
        </Notice>
      )}
      {cancellation && (
        <Notice look="bad" title={t.company.cancelled}>
          <p>{text.cancelled(t.day(cancellation.system_entry_date.slice(0, 10) as Day), cancellation.reason)}</p>
          {repeat && <p>{text.afterCancelled}</p>}
          {repeat && kind === 'FR' && <p>{t.received.ifKept(onlyAmount(document))}</p>}
        </Notice>
      )}
      {corrects && (
        <p>
          {text.corrects}{' '}
          <Link className="link" to={addressOf({ at: 'document', company, id: corrects.id })}>
            {corrects.document_number}
          </Link>
          . {text.reason(corrects.reason)}
        </p>
      )}
      {replaces && <InPlaceOf document={document} replaces={replaces} />}
      {replaced_by && (
        <Notice look="plain">
          <p>
            {t.replace.replacedBy(number)}{' '}
            <Link className="link" to={addressOf({ at: 'document', company, id: replaced_by.id })}>
              {replaced_by.document_number}
            </Link>
            .
          </p>
        </Notice>
      )}
      {attempt && (
        <Notice title={saidOf(attempt)[attempt.state].title} isUrgent>
          <p className="actions">
            <Button onClick={() => go({ at: 'correct', company, id: document.id, why: null })}>{t.correct.attempted.see}</Button>
          </p>
        </Notice>
      )}
      {isInvoice(document) && !cancellation && <Notes document={document} />}
      {!cancellation && document.outstanding !== null && <Settled document={document} arrival={arrival} settled={settled} />}

      <Download isPrinted={document.original_printed} isSecond={settled.canRegister && settled.part !== null && settled.hasNone} print={(setHeld) => askMine((entry, signal) => requests.printDocument(entry, company, document.id, signal), { setHeld })} onReload={onReload} />

      <Paper
        label={text.label}
        name={customer.id === null ? t.draft.customer.final : whoIs(customer)}
        details={customer.id === null || customer.name === null ? address || null : [t.draft.customer.nif(customer.nif), address].filter(Boolean).join(' · ')}
        lines={document.lines.map((it) => ofDocument(it, document.date))}
        totals={document.totals}
        day={document.date}
      />
      <HowPaid payments={document.payments} withholdings={document.withholdings} waives={document.waives_withholding} />
      <p className="soft">
        {text.by(details.name, document.user_code, moment(document.system_entry_date))}
        {'. '}
        {text.atcud} {document.atcud}.
      </p>
      {refusal && <Refused {...refusal} />}
      <p className="actions">
        <Button onClick={() => go({ at: 'company', company })}>{text.toList}</Button>
        {repeat && (
          <Button working={isRepeating && t.common.loading} onClick={() => void repeat()}>
            {cancellation ? text.sameSale : text.repeat}
          </Button>
        )}
        {canCorrect && <Button onClick={() => go({ at: 'correct', company, id: document.id, why: null })}>{text.correct}</Button>}
        {canWrite && (
          <Button onClick={() => go({ at: 'draft', company, id: crypto.randomUUID(), isNew: true })}>{text.new}</Button>
        )}
      </p>
    </main>
  )
}

/** What came in, if it was in one way. Nobody adds them up here. */
const onlyAmount = ({ payments: [first, ...more] }: Document) => (more.length > 0 ? null : (first?.amount ?? null))

/** What came in of an invoice, as the server and this page know it. */
function useSettled(document: Document) {
  const { ask, canWrite, company, details, shelf } = usePlaceOf()
  const isAsked = !document.cancellation && document.outstanding !== null
  const [loaded, reload] = useLoaded(isAsked ? `receipts ${document.id}` : null, () =>
    ask((entry) => requests.listReceipts(entry, company, { customer_id: null, document_id: document.id, after: null, limit: null })),
  )
  const [part, setPart] = useState(() => shelf.parts.get(document.id) ?? null)
  const receipts = (loaded.body?.items ?? []).filter((it) => !it.is_cancelled)
  const isLeft = isAsked && !isSameAmount(document.outstanding, '0')
  // Only this page knows that it came in.
  useAskBeforeLeaving(() => isLeft && part !== null)
  return {
    receipts, isLeft, part, reload, failed: loaded.is === 'failed',
    /** Nobody registered anything of it. */
    hasNone: loaded.is === 'ready' && receipts.length === 0,
    canRegister: isLeft && canWrite && !details.stopped,
    forget: () => {
      shelf.parts.delete(document.id)
      setPart(null)
    },
  }
}

/** What has no receipt yet, the receipts that there are, and the way to another one. */
function Settled({ document, arrival, settled }: Pick<ShownProps, 'document' | 'arrival'> & { settled: ReturnType<typeof useSettled> }) {
  const { company, shelf, paidSeries, userCode } = usePlaceOf()
  const { receipts, isLeft, part, hasNone, canRegister } = settled
  const focusNext = useFocusNext()
  const asked = useSyncExternalStore(shelf.subscribe, () => shelf.receiptOf([document.id])?.id ?? null)
  const attempt = useAttempt(asked ?? '')
  const { outstanding, to_return, withheld } = document
  // They asked for it from a page that loaded again since then, so nobody knows if a part of it came in.
  const wasForgotten = paidSeries.length > 0 && document.kind === 'FT' && document.user_code === userCode && arrival !== null && !part && !shelf.notPaid.has(document.id)
  const text = t.receive
  return (
    <section className="settled" aria-label={text.receipts}>
      {asked && attempt?.what.is === 'receipt' && (
        <Notice title={saidOf(attempt)[attempt.state].title} isUrgent>
          <p className="actions">
            <Button onClick={() => go({ at: 'receive', company, id: asked, of: [document.id], wasLost: true })}>{t.correct.attempted.see}</Button>
          </p>
        </Notice>
      )}
      {/* Somebody else may have registered it meanwhile, so nobody hears that it's missing before the receipts are here. */}
      {isLeft && part && settled.failed && (
        <Notice>
          <p>{t.received.cannotTell(part.amount)}</p>
          <p className="actions">
            <Button onClick={() => void settled.reload()}>{t.common.retry}</Button>
          </p>
        </Notice>
      )}
      {isLeft && part && hasNone && (
        <Notice>
          <p>{t.received.leftToDo(document.document_number, part.amount)}</p>
        </Notice>
      )}
      {isLeft && wasForgotten && hasNone && (
        <Notice look="plain">
          <p>{t.received.registerNow}</p>
        </Notice>
      )}
      {isLeft && outstanding !== null && <p>{text.left(outstanding)}</p>}
      {receipts.length > 0 && (
        <>
          <p className="soft" id="has-receipts" tabIndex={-1}>
            {text.already(receipts.length)}
          </p>
          <Receipts items={receipts} />
        </>
      )}
      {isLeft && part && receipts.length > 0 && (
        <Notice>
          <p>{t.received.maybeThat(receipts.length, part.amount)}</p>
          <p className="actions">
            <Button
              onClick={() => {
                settled.forget()
                // The button goes away with what it's about.
                focusNext('has-receipts')
              }}
            >
              {t.received.itIs}
            </Button>
          </p>
        </Notice>
      )}
      {to_return !== null && !isSameAmount(to_return, '0') && (
        <p>
          {text.toReturn(to_return)} {withheld !== null && t.correct.note.after.withheld(withheld)}
        </p>
      )}
      {canRegister && (
        <p className="actions">
          <Button look={part && hasNone ? 'main' : 'neutral'} onClick={() => go({ at: 'receive', company, id: part?.receipt ?? crypto.randomUUID(), of: [document.id], wasLost: false })}>
            {part && hasNone ? t.received.register(part.amount) : text.title}
          </Button>
        </p>
      )}
    </section>
  )
}

/** What already changed this invoice, and whether anything is left. */
function Notes({ document }: { document: Document }) {
  const { id, kind, replaced_by } = document
  const { company, ask, canWrite, details } = usePlaceOf()
  const [loaded] = useLoaded(`notes ${id}`, () => ask((entry) => requests.getCorrectable(entry, company, id)))
  const it = loaded.body
  if (!it || it.notes.length === 0) return null
  return (
    <Notice title={it.credited ? t.document.allCredited : t.document.hasNotes}>
      <References items={it.notes} />
      {/* Everything was credited and nothing came back, so the sale may have no invoice. The new one has to say which one it
          replaces (Ofício-Circulado n.º 25131/2026, 66). */}
      {it.credited && kind === 'FR' && it.lines.some((line) => leftOf(line) !== null) && <p>{t.received.ifCredited(onlyAmount(document))}</p>}
      {it.credited && kind !== 'FR' && !replaced_by && it.lines.some((line) => leftOf(line) !== null) && (
        <>
          <p>{t.document.afterCredited}</p>
          {canWrite && !details.stopped && (
            <p className="actions">
              <Button onClick={() => replaceIt(company, id)}>{t.replace.start.rightOne}</Button>
            </p>
          )}
        </>
      )}
    </Notice>
  )
}
