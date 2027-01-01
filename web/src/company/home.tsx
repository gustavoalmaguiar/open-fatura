// SPDX-License-Identifier: AGPL-3.0-or-later
// What is still to be issued, and what was issued last.
import { useEffect, useRef, useState, useSyncExternalStore } from 'react'
import * as requests from '../contract/requests.ts'
import type { DocumentSummary, DraftSummary } from '../contract/types.ts'
import { dayOf } from '../days.ts'
import { customerName } from '../draft/customer.tsx'
import { Button } from '../parts/button.tsx'
import { Contact } from '../parts/contact.tsx'
import { Link } from '../parts/link.tsx'
import { Notice } from '../parts/problem.tsx'
import { Title } from '../parts/title.tsx'
import { addressOf, go } from '../route.ts'
import { whoIs } from '../parts/who.ts'
import { t } from '../texts/index.ts'
import { MissingSeries } from './missing-series.tsx'
import { List, usePages } from './pages.tsx'
import { usePlaceOf } from './place.tsx'

/** How long the documents wait for the drafts, which decide where they are. */
const PATIENCE = 4_000

export function Home() {
  const { company, details, series, canWrite, role, ask, shelf } = usePlaceOf()
  const drafts = usePages<DraftSummary>(`drafts ${company}`, async (after) => {
    // Whoever left a draft right after writing in it finds it here.
    if (after === null) await shelf.saveAll()
    return ask((entry) => requests.listDrafts(entry, company, { after, limit: 20 }))
  })
  // One that is saved, or stops being saved, while this is here changes what both lists have.
  const stuck = useSyncExternalStore(shelf.subscribe, () => shelf.stuckOnes)
  const { isUnsure } = shelf
  const lastStuck = useRef(stuck)
  const { reload } = drafts
  useEffect(() => {
    if (lastStuck.current !== stuck) reload()
    lastStuck.current = stuck
  }, [stuck, reload])
  // Everything that is only here and that the list doesn't have: someone issued it or deleted it, it's further down,
  // or it was never saved.
  const isRead = drafts.items !== null || drafts.failed !== null
  const stranded = isRead ? shelf.unsaved.filter(({ id }) => !drafts.items?.some((it) => it.id === id)) : []
  const documents = usePages<DocumentSummary>(`documents ${company}`, (after) =>
    ask((entry) => requests.listDocuments(entry, company, { customer_id: null, after, limit: 5 })),
  )
  /** They didn't come in time, so they go below the documents, where they move nothing when they do. */
  const [isLate, setLate] = useState(false)
  useEffect(() => {
    if (isRead) return
    const timer = setTimeout(() => setLate(true), PATIENCE)
    return () => clearTimeout(timer)
  }, [isRead])
  /** The button is with what says that there is a series now. */
  const [wasCreated, setCreated] = useState(false)
  const canBegin = canWrite && series.length > 0 && !wasCreated
  const begin = () => go({ at: 'draft', company, id: crypto.randomUUID(), isNew: true })

  const own = (
    <>
      {stranded.length > 0 && (
        <ul className="panel rows">
          {stranded.map((it) => (
            <li key={it.id}>
              <Link className="row" to={addressOf({ at: 'draft', company, id: it.id, isNew: it.state.revision === null })}>
                <b>{customerName(it.state.written.customer) || t.company.noCustomer}</b>
                <span className="side">
                  <span className="tag warning">{t.company.unsaved}</span>
                </span>
                <span className="soft">{t.company.lines(it.state.written.lines.length)}</span>
              </Link>
            </li>
          ))}
        </ul>
      )}
      <List of={drafts} label={t.company.title} empty={<Empty canWrite={canWrite} />}>
        {(it) => <DraftRow key={it.id} draft={it} isUnsaved={shelf.get(it.id)?.hasUnsaved ?? false} />}
      </List>
    </>
  )
  const issued = (
    <>
      <h2 className="second">{t.company.documents}</h2>
      <p className="tabs">
        <Link className="link" to={addressOf({ at: 'outstanding', company, customer: null, credited: false })}>
          {t.outstanding.title}
        </Link>
        {/* Whoever only issues can't make it. */}
        {role !== 'member' && (
          <Link className="link" to={addressOf({ at: 'saft', company })}>
            {t.saft.title}
          </Link>
        )}
      </p>
      <List of={documents} label={t.company.documents} empty={<p className="soft">{t.company.noDocuments}</p>}>
        {(it) => <DocumentRow key={it.id} document={it} />}
      </List>
    </>
  )

  return (
    <main className="page">
      <div className="heading">
        <Title>{t.company.title}</Title>
        {canBegin && (
          <Button look="main" onClick={begin}>
            {t.company.new}
          </Button>
        )}
      </div>
      {details.stopped && (
        <Notice look="bad" title={t.company.stopped}>
          {isUnsure && (
            <p>
              <b>{t.company.stoppedUnsure}</b>
            </p>
          )}
          <p>{t.company.stoppedText}</p>
          <Contact />
        </Notice>
      )}
      {canWrite && (
        <MissingSeries kind="FT" isMissing={series.length === 0} without={t.company.withoutSeries} about={t.newSeries.cashVat} onCreated={() => setCreated(true)}>
          <p className="actions">
            <Button look="main" onClick={begin}>
              {t.company.new}
            </Button>
          </p>
        </MissingSeries>
      )}
      {isLate ? (
        <>
          <p className="soft" role="status">
            {isRead ? t.company.draftsBelow : t.company.draftsLate}
          </p>
          {issued}
          <h2 className="second">{t.company.title}</h2>
          {own}
        </>
      ) : (
        <>
          {own}
          {/* What is above decides where these are, so before it comes they would move under someone's finger. */}
          {isRead && issued}
        </>
      )}
    </main>
  )
}

function Empty({ canWrite }: { canWrite: boolean }) {
  if (!canWrite) return <p className="soft">{t.company.noneToRead}</p>
  return (
    <>
      <p>
        <b>{t.company.none}</b>
      </p>
      <p className="soft">{t.company.noneText}</p>
    </>
  )
}

function DraftRow({ draft, isUnsaved }: { draft: DraftSummary; isUnsaved: boolean }) {
  const { company, details, shelf } = usePlaceOf()
  const { changed_at: at } = draft
  const open = shelf.get(draft.id)?.state
  const wasLost = open?.mayBeOut ?? false
  const who = draft.changed_by?.name ?? null
  const day = at === null ? null : dayOf(at, details.time_zone)
  const isToday = day !== null && day === dayOf(Date.now() / 1000, details.time_zone)
  const when = at === null || day === null ? t.company.unknownWhen : isToday ? t.company.today(t.hour(at, details.time_zone)) : t.dayAndMonth(day)
  const name = whoIs({ name: draft.customer_name, nif: draft.customer_nif }) || (draft.customer_missing ? t.company.noCustomer : t.company.finalConsumer)
  return (
    <li>
      <Link className="row" to={addressOf({ at: 'draft', company, id: draft.id, isNew: false })}>
        <b>{name}</b>
        <span className="side">
          {wasLost || isUnsaved ? (
            <span className="tag warning">{wasLost ? t.company.maybeIssued : t.company.unsaved}</span>
          ) : (
            t.company.lines(draft.lines)
          )}
        </span>
        <span className="soft">
          {draft.corrects !== null && `${t.company.note(draft.corrects)} · `}
          {t.company.changed(when, who)}
        </span>
      </Link>
    </li>
  )
}

function DocumentRow({ document }: { document: DocumentSummary }) {
  const { company } = usePlaceOf()
  const { kind, corrects, is_cancelled, is_credited } = document
  const isNote = kind === 'NC' || kind === 'ND'
  const state = is_cancelled ? t.company.cancelled : is_credited ? t.company.creditedInPart : null
  return (
    <li>
      <Link className={`row ${is_cancelled ? 'over' : ''}`} to={addressOf({ at: 'document', company, id: document.id })}>
        <b>{document.customer_id === null ? t.company.finalConsumer : whoIs({ name: document.customer_name, nif: document.customer_nif })}</b>
        <span className="side amount">{t.euros(document.gross)}</span>
        <span className="soft">
          {isNote && `${t.company.kinds[kind]} · `}
          {document.document_number}, {t.dayAndMonth(document.date)}
          {corrects && ` · ${t.company.corrects(corrects.document_number)}`}
          {state && <span className="tag">{state}</span>}
        </span>
      </Link>
    </li>
  )
}
