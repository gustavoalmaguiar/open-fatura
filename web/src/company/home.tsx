// SPDX-License-Identifier: AGPL-3.0-or-later
// What is still to be issued, and what was issued last.
import { useEffect, useRef, useState, useSyncExternalStore } from 'react'
import * as requests from '../contract/requests.ts'
import type { DocumentSummary, DraftSummary, Page } from '../contract/types.ts'
import { dayOf } from '../days.ts'
import { customerName } from '../draft/customer.tsx'
import type { AnyAnswer } from '../draft/saver.ts'
import { Button } from '../parts/button.tsx'
import { Link } from '../parts/link.tsx'
import { useLoaded } from '../parts/loaded.ts'
import { Notice, Refused, type Refusal } from '../parts/problem.tsx'
import { Loading, Title } from '../parts/title.tsx'
import { addressOf, go } from '../route.ts'
import { t } from '../texts/index.ts'
import { usePlaceOf } from './place.tsx'

/** The first page of a list, and the next ones when someone asks for them. Reading it again keeps as many open. */
function usePages<Item>(key: string, read: (after: string | null) => Promise<AnyAnswer<Page<Item>>>) {
  const open = useRef(1)
  const [first, reload] = useLoaded(key, async (): Promise<AnyAnswer<Page<Item> & { pages: number }>> => {
    const start = await read(null)
    if (!start.ok) return start
    let { items, next } = start.body
    let pages = 1
    for (; pages < open.current && next !== null; pages += 1) {
      const more = await read(next)
      // Less than there was would move everything, so the old ones stay.
      if (!more.ok) return more
      items = [...items, ...more.body.items]
      next = more.body.next
    }
    return { ok: true, body: { items, next, pages } }
  })
  const [more, setMore] = useState<{ of: Page<Item>; items: Item[]; next: string | null } | null>(null)
  const [isWorking, setWorking] = useState(false)
  const [refusal, setRefusal] = useState<Refusal | null>(null)
  const page = first.body
  // The next pages are of another list, if the first one was read again.
  const rest = more && more.of === page ? more : null
  const next = rest ? rest.next : (page?.next ?? null)
  const readMore = async () => {
    if (!page || next === null || isWorking) return
    setWorking(true)
    const answer = await read(next)
    setWorking(false)
    setRefusal(answer.ok ? null : answer)
    if (!answer.ok) return
    open.current += 1
    setMore({ of: page, items: [...(rest?.items ?? []), ...answer.body.items], next: answer.body.next })
  }
  // The list was read again in the meantime, too early to have the page that someone had just asked for.
  const isShort = more !== null && page !== null && more.of !== page && page.next !== null && page.pages < open.current
  useEffect(() => {
    if (isShort) void reload()
  }, [isShort, reload])
  const items = page ? [...page.items, ...(rest?.items ?? [])] : null
  return { items, failed: first.is === 'failed' ? first.refusal : null, reload, next, isWorking, readMore, refusal }
}

/** How long the documents wait for the drafts, which decide where they are. */
const PATIENCE = 4_000

export function Home() {
  const { company, details, series, canWrite, ask, shelf } = usePlaceOf()
  const drafts = usePages<DraftSummary>(`drafts ${company}`, async (after) => {
    // Whoever left a draft right after writing in it finds it here.
    if (after === null) await shelf.saveAll()
    return ask((entry) => requests.listDrafts(entry, company, { after, limit: 20 }))
  })
  // One that is saved, or stops being saved, while this is here changes what both lists have.
  const stuck = useSyncExternalStore(shelf.subscribe, () => shelf.stuckOnes)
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
  const canBegin = canWrite && series.length > 0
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
          <p>{t.company.stoppedText}</p>
        </Notice>
      )}
      {canWrite && series.length === 0 && (
        <Notice title={t.company.noSeries}>
          <p>{t.company.noSeriesText}</p>
        </Notice>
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

type ListProps<Item> = {
  of: ReturnType<typeof usePages<Item>>
  label: string
  empty: React.ReactNode
  children: (item: Item) => React.ReactNode
}

function List<Item>({ of, label, empty, children }: ListProps<Item>) {
  const { items, failed, reload, next, isWorking, readMore, refusal } = of
  if (failed && !items) return <Refused {...failed} onRetry={reload} />
  if (!items) {
    return (
      <Loading>
        <div className="panel rows">
          <div className="row skeleton" />
          <div className="row skeleton" />
        </div>
      </Loading>
    )
  }
  if (items.length === 0) return <div className="panel empty">{empty}</div>
  return (
    <>
      <ul className="panel rows" aria-label={label}>
        {items.map(children)}
      </ul>
      {refusal && <Refused {...refusal} onRetry={() => void readMore()} />}
      {next !== null && !refusal && (
        <p className="actions">
          <Button onClick={() => void readMore()} working={isWorking && t.common.loading}>
            {t.common.more}
          </Button>
        </p>
      )}
    </>
  )
}

function DraftRow({ draft, isUnsaved }: { draft: DraftSummary; isUnsaved: boolean }) {
  const { company, details, shelf } = usePlaceOf()
  const { changed_at: at } = draft
  const open = shelf.get(draft.id)?.state
  const wasLost = open !== undefined && (open.wasLost || open.isAsking)
  const who = draft.changed_by?.name ?? null
  const day = at === null ? null : dayOf(at, details.time_zone)
  const isToday = day !== null && day === dayOf(Date.now() / 1000, details.time_zone)
  const when = at === null || day === null ? t.company.unknownWhen : isToday ? t.company.today(t.hour(at, details.time_zone)) : t.dayAndMonth(day)
  const name = draft.customer_name ?? (draft.customer_missing ? t.company.noCustomer : t.company.finalConsumer)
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
        <b>{document.customer_id === null ? t.company.finalConsumer : document.customer_name}</b>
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
