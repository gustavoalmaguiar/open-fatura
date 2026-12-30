// SPDX-License-Identifier: AGPL-3.0-or-later
// Nobody has to know if they want to cancel, to credit or to debit. They know what happened, and this starts from there.
// The address says what they answered, so the Back button goes back one question.
import { useEffect } from 'react'
import { usePlaceOf } from '../company/place.tsx'
import * as requests from '../contract/requests.ts'
import type { Document, DocumentReference, ReceiptSummary } from '../contract/types.ts'
import type { AnyAnswer } from '../draft/saver.ts'
import { Button } from '../parts/button.tsx'
import { Link } from '../parts/link.tsx'
import { useLoaded } from '../parts/loaded.ts'
import { MayBeOut } from '../parts/may-be-out.tsx'
import { Refused } from '../parts/problem.tsx'
import { Loading, Title } from '../parts/title.tsx'
import { addressOf, go, goBackTo, type Why } from '../route.ts'
import { t } from '../texts/index.ts'
import { Attempted, useAttempt } from './attempted.tsx'
import { Cancel } from './cancel.tsx'
import { isInvoice, whysOf } from './change.ts'
import { discardNote } from './discard.ts'
import { NoteForm } from './note-form.tsx'
import { readKnown, type Known } from './notes.tsx'

export type Subject = {
  document: Document
  /** Of an invoice. A note is only cancelled. */
  known: Known | null
  /** The ones that still count, and that keep it from being cancelled. */
  receipts: ReceiptSummary[]
  /** Of a note: the invoice in the place of the one that it corrects. It counts with what the note took, so it goes first. */
  replacedBy: DocumentReference | null
}

export function CorrectScreen({ id, why }: { id: string; why: Why | null }) {
  const place = usePlaceOf()
  const { company, ask, canWrite, shelf } = place
  const attempt = useAttempt(id)
  // The note of another answer isn't what they want any more, and nobody would look for it among the drafts.
  useEffect(() => {
    const note = shelf.noteOf.get(id)
    if (!why || !note || note.why === why || shelf.attemptOf(id)) return
    void discardNote(place, note.draft).then((it) => {
      if (it.is !== 'refused' && shelf.noteOf.get(id) === note) shelf.noteOf.delete(id)
    })
  }, [id, why, shelf])
  const [loaded, reload] = useLoaded<Subject>(`correct ${id}`, async (): Promise<AnyAnswer<Subject>> => {
    const document = await ask((entry) => requests.getDocument(entry, company, id))
    if (!document.ok) return document
    if (!isInvoice(document.body)) {
      const { corrects } = document.body
      const invoice = corrects && (await ask((entry) => requests.getDocument(entry, company, corrects.id)))
      if (invoice && !invoice.ok) return invoice
      return { ok: true, body: { document: document.body, known: null, receipts: [], replacedBy: invoice?.body.replaced_by ?? null } }
    }
    const [known, receipts] = await Promise.all([
      readKnown({ ask, company }, id),
      ask((entry) => requests.listReceipts(entry, company, { customer_id: null, document_id: id, after: null, limit: null })),
    ])
    if (!known.ok) return known
    if (!receipts.ok) return receipts
    const counting = receipts.body.items.filter((it) => !it.is_cancelled)
    return { ok: true, body: { document: document.body, known: known.body, receipts: counting, replacedBy: null } }
  })
  const back = () => goBackTo({ at: 'document', company, id })
  const subject = loaded.body
  if (!subject) {
    return (
      <main className="page narrow">
        {loaded.is === 'failed' ? (
          <>
            <Title>{t.correct.start}</Title>
            <Refused {...loaded.refusal} onRetry={reload}>
              <MayBeOut />
            </Refused>
            <p className="actions">
              <Button onClick={back}>{t.common.back}</Button>
            </p>
          </>
        ) : (
          <Loading>
            <div className="panel skeleton" />
          </Loading>
        )}
      </main>
    )
  }
  const { document, known } = subject
  const correctable = known?.correctable ?? null
  const { cancellation, document_number: number } = document
  if (attempt) return <Attempted id={id} number={number} attempt={attempt} onReload={reload} />
  const whys = whysOf(document.kind, correctable ?? { cancelled: cancellation !== null, credited: false, lines: [] })
  if (canWrite && why && whys.includes(why)) {
    const onBack = () => goBackTo({ at: 'correct', company, id, why: null })
    if (why === 'data' || why === 'mistake' || why === 'exemption') return <Cancel key={why} subject={subject} why={why} onBack={onBack} onReload={reload} />
    if (why === 'unpaid') return <Unpaid of={document} onBack={onBack} />
    if (known) return <NoteForm key={why} document={document} start={known} why={why} onBack={onBack} />
  }
  return (
    <main className="page narrow">
      <Title>{t.correct.title(number)}</Title>
      {!canWrite && <p>{t.correct.reader}</p>}
      {canWrite && cancellation && <p>{t.correct.alreadyCancelled}</p>}
      {canWrite && correctable?.credited && !cancellation && <p>{whys.length > 0 ? t.correct.allCredited : t.correct.nothingLeft}</p>}
      {canWrite && whys.length > 0 && (
        <>
          <h2 id="why">{t.correct.what}</h2>
          {shelf.noteOf.has(id) && <p>{t.correct.pending}</p>}
          <ul className="rows panel" aria-labelledby="why">
            {whys.map((it) => {
              const { name, more } = t.correct.whys[document.kind === 'NC' || document.kind === 'ND' ? 'note' : it]
              return (
                <li key={it}>
                  <Link className="row" to={addressOf({ at: 'correct', company, id, why: it })}>
                    <b>{name}</b>
                    <span className="soft">{more}</span>
                  </Link>
                </li>
              )
            })}
          </ul>
        </>
      )}
      <p className="actions">
        <Button onClick={back}>{t.correct.toDocument}</Button>
      </p>
    </main>
  )
}

/** It isn't a reason to correct anything, but whoever has this problem looks for it here. */
function Unpaid({ of: { id, kind, document_number }, onBack }: { of: Document; onBack: () => void }) {
  const { company } = usePlaceOf()
  // It says that it's paid, so without the money it's wrong.
  const saysPaid = kind === 'FR'
  return (
    <main className="page narrow">
      <Title>{t.correct.unpaid.title}</Title>
      {saysPaid ? <p>{t.received.didNotCome}</p> : <p>{t.correct.unpaid.text(document_number)}</p>}
      {!saysPaid && <p>{t.correct.unpaid.vat}</p>}
      <p className="actions">
        {saysPaid && <Button onClick={() => go({ at: 'correct', company, id, why: 'data' })}>{t.received.cancelIt}</Button>}
        <Button onClick={onBack}>{t.common.back}</Button>
      </p>
    </main>
  )
}

/** To each document that is in the way. */
export function References({ items }: { items: DocumentReference[] }) {
  const { company } = usePlaceOf()
  return (
    <ul>
      {items.map((it) => (
        <li key={it.id}>
          <Link className="link" to={addressOf({ at: 'document', company, id: it.id })}>
            {it.document_number}
          </Link>
        </li>
      ))}
    </ul>
  )
}

export const newInvoice = (company: string) => go({ at: 'draft', company, id: crypto.randomUUID(), isNew: true })
