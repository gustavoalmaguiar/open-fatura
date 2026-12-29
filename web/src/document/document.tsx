// SPDX-License-Identifier: AGPL-3.0-or-later
// What was issued, and its PDF. Only the first one that is asked for is the original, so this never asks for it by
// itself, and never twice.
import { useEffect, useRef, useState } from 'react'
import { usePlaceOf } from '../company/place.tsx'
import type { Shelf } from '../company/shelf.ts'
import * as requests from '../contract/requests.ts'
import type { Day, Document, PrintedDocument } from '../contract/types.ts'
import { useAttempt } from '../correct/attempted.tsx'
import { isInvoice, leftOf } from '../correct/change.ts'
import { References } from '../correct/correct.tsx'
import { Button } from '../parts/button.tsx'
import { Link } from '../parts/link.tsx'
import { useAskBeforeLeaving } from '../parts/leaving.ts'
import { useLoaded } from '../parts/loaded.ts'
import { Notice, Refused, type Refusal } from '../parts/problem.tsx'
import { Loading, Title } from '../parts/title.tsx'
import { addressOf, go } from '../route.ts'
import { t } from '../texts/index.ts'
import { sameSale, useRepeat } from '../draft/repeat.ts'
import { ofDocument, Paper } from './paper.tsx'
import { addressOfPdf, saveFile } from './pdf.ts'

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
  const { company, details, canWrite, userCode } = usePlaceOf()
  const { customer, cancellation, corrects, kind, document_number: number } = document
  const text = t.document
  const place = [customer.postal_code, customer.city].filter(Boolean).join(' ')
  const address = [customer.address, place].filter(Boolean).join(', ')
  const isNew = arrival !== null && arrival !== 'already_issued' && arrival !== 'cancelled'
  // What was cancelled for a mistake needs another one, of the same day. The others are repeated for the next month.
  const { repeat, isRepeating, refusal } = useRepeat(document, cancellation ? sameSale : undefined)
  const canCorrect = canWrite && !details.stopped && !cancellation
  const attempt = useAttempt(document.id)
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
      {attempt && (
        <Notice title={t.correct.attempted[attempt.what.is][attempt.state].title} isUrgent>
          <p className="actions">
            <Button onClick={() => go({ at: 'correct', company, id: document.id, why: null })}>{t.correct.attempted.see}</Button>
          </p>
        </Notice>
      )}
      {isInvoice(document) && !cancellation && <Notes id={document.id} />}

      <Download document={document} onReload={onReload} />

      <Paper
        label={text.label}
        name={customer.id === null ? t.draft.customer.final : customer.name}
        details={customer.id === null ? null : [t.draft.customer.nif(customer.nif), address].filter(Boolean).join(' · ')}
        lines={document.lines.map((it) => ofDocument(it, document.date))}
        totals={document.totals}
        day={document.date}
      />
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

/** What already changed this invoice, and whether anything is left. */
function Notes({ id }: { id: string }) {
  const { company, ask } = usePlaceOf()
  const [loaded] = useLoaded(`notes ${id}`, () => ask((entry) => requests.getCorrectable(entry, company, id)))
  const it = loaded.body
  if (!it || it.notes.length === 0) return null
  return (
    <Notice title={it.credited ? t.document.allCredited : t.document.hasNotes}>
      <References items={it.notes} haveScreen />
      {/* Everything was credited and nothing came back. The new invoice has to say which one it replaces (Ofício-Circulado n.º
          25131/2026, 66), and the server can't do it yet (docs/duvidas-at.md, 7.16). When it can, the button to make it goes here. */}
      {it.credited && it.lines.some((line) => leftOf(line) !== null) && <p>{t.document.afterCredited}</p>}
    </Notice>
  )
}

type Got = { printed: PrintedDocument; address: string }

function Download({ document, onReload }: { document: Document; onReload: () => void }) {
  const { company, canWrite, askOnce, details } = usePlaceOf()
  const [isWorking, setWorking] = useState(false)
  const [got, setGot] = useState<Got | null>(null)
  const [refusal, setRefusal] = useState<Refusal | null>(null)
  const [isSure, setSure] = useState(canWrite)
  const text = t.document
  const addresses = useRef<string[]>([])
  useEffect(
    () => () => {
      for (const address of addresses.current) URL.revokeObjectURL(address)
    },
    [],
  )

  const isOriginalLeft = !document.original_printed && got === null
  // It's being made, and there is only one.
  useAskBeforeLeaving(() => isWorking && isOriginalLeft)
  const download = async () => {
    if (isWorking) return
    setWorking(true)
    setRefusal(null)
    const answer = await askOnce((entry) => requests.printDocument(entry, company, document.id))
    setWorking(false)
    if (!answer.ok) {
      setRefusal(answer)
      // It may have been the original, even if it never got here.
      return onReload()
    }
    const address = addressOfPdf(answer.body)
    addresses.current.push(address)
    setGot({ printed: answer.body, address })
    saveFile(address, answer.body.file_name)
    onReload()
  }
  // The person who only reads usually isn't who gives it to the customer.
  const asksFirst = isOriginalLeft && !isSure
  return (
    <div className="download">
      {refusal &&
        (refusal.problem && refusal.problem.code !== 'internal_error' ? (
          <Refused {...refusal} />
        ) : (
          <Notice look="bad" isUrgent>
            <p>{text.lost}</p>
          </Notice>
        ))}
      {got && (
        <p role="status">
          {got.printed.is_original ? text.gotOriginal(got.printed.file_name) : text.gotSecond(got.printed.file_name)}{' '}
          <a className="link" href={got.address} download={got.printed.file_name}>
            {text.again}
          </a>
        </p>
      )}
      {asksFirst && (
        <Notice>
          <p>{text.reader(details.training)}</p>
        </Notice>
      )}
      <p className="actions">
        <Button
          look={isOriginalLeft && !asksFirst ? 'main' : 'neutral'}
          working={isWorking && text.downloading}
          onClick={() => {
            setSure(true)
            void download()
          }}
        >
          {asksFirst ? text.readerSure : text.download}
        </Button>
      </p>
      <p className="soft">{isOriginalLeft ? text.original(details.training) : text.second}</p>
    </div>
  )
}
