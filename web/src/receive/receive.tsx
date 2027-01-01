// SPDX-License-Identifier: AGPL-3.0-or-later
// Someone paid, and this says how much, when and how. There are no drafts of receipts: what is written here is only
// here. The server adds up, and says what each invoice still has to receive.
import { useEffect, useRef, useState } from 'react'
import { MissingSeries } from '../company/missing-series.tsx'
import { isOfStopped, useOnceOpen, usePlaceOf } from '../company/place.tsx'
import * as requests from '../contract/requests.ts'
import type { Day, Decimal, DocumentKind, FieldProblem, ListReceipts, OutstandingDocument, ReceiptCheck, ReceiptSummary, Warning } from '../contract/types.ts'
import { News } from '../correct/news.tsx'
import { Attempted, useAttempt } from '../correct/attempted.tsx'
import { useForSure } from '../correct/sure.ts'
import { writeDay } from '../days.ts'
import { Confirm, withIt } from '../draft/confirm.tsx'
import { Doubt, OnceKnown, Stopped, Tried } from '../draft/doubt.tsx'
import { inField } from '../draft/content.ts'
import type { AnyAnswer } from '../draft/saver.ts'
import { isSameAmount } from '../numbers.ts'
import { Button } from '../parts/button.tsx'
import { useDebounced } from '../parts/debounced.ts'
import { isSecondHalf } from '../parts/echo.ts'
import { useAskBeforeLeaving } from '../parts/leaving.ts'
import { useLoaded } from '../parts/loaded.ts'
import { MayBeOut } from '../parts/may-be-out.tsx'
import { useAfterPress } from '../parts/press.ts'
import { Notice, Refused, type Refusal } from '../parts/problem.tsx'
import { say as speak } from '../parts/say.tsx'
import { Loading, Title } from '../parts/title.tsx'
import { beginTurn, useTurn } from '../parts/turn.ts'
import { addressOf, go, goBackTo } from '../route.ts'
import { whoIs } from '../parts/who.ts'
import { t } from '../texts/index.ts'
import { amountIn, canWaive, contentOf, isOther, lessIn, newPaid, placeOf, saidOf, toIssue, whyAsk, withoutDocuments, type Seen, type Written } from './content.ts'
import { Others, PaymentPart, ReceivedPart, WithheldPart, type Say } from './parts.tsx'
import { Receipts } from './receipts.tsx'

/** The receipts of one document that still count. */
type Listed = { document: string; items: ReceiptSummary[] }
/**
 * What the page knows of the receipts of one document. Only reading them changes it, and never what someone writes, nor what is
 * read of another document.
 */
type Known =
  | { is: 'unread' }
  | { is: 'read'; items: ReceiptSummary[] }
  /** There may be others by now, and they couldn't be read. `items` are the ones from before. */
  | { is: 'unsure'; items: ReceiptSummary[] }
const itemsOf = (known: Known): ReceiptSummary[] | null => (known.is === 'unread' ? null : known.items)
/** A document that this receipt can have. */
export type Owed = { id: string; kind: DocumentKind; number: string; outstanding: Decimal }
export type Subject = {
  documents: Owed[]
  customer: { id: string | null; name: string }
  /** By document. One that isn't here wasn't read. */
  known: ReadonlyMap<string, Known>
  /** Of the same customer, and without a receipt. */
  others: Owed[]
  /** There are others that aren't here. */
  hasMore: boolean
  /** The day of the server. */
  today: Day
  /** Sold today, and paid today: one document could have said both. */
  isOfToday: boolean
  /** Of what there was in these documents, from before everything else here was read. */
  readThen: { together: string; fingerprint: string }
  why: 'cash_vat' | 'cancelled' | 'nothing' | 'series' | null
}

const owed = (it: OutstandingDocument): Owed => ({ id: it.id, kind: it.kind, number: it.document_number, outstanding: it.outstanding })
/** The most that the server gives at once. Together with the one of the page, they fit in one receipt. */
const MOST_OTHERS = 200
/** Of each page. The cancelled ones also count. */
const MOST_RECEIPTS = 200

type ScreenProps = { id: string; of: string[]; wasLost: boolean }

/**
 * What someone asked for and left comes first. Each visit has another receipt, so while that one may be out, the same
 * documents always open it, and never a second one of the same money.
 */
export function ReceiveScreen(props: ScreenProps) {
  const { id, of } = props
  const { company, shelf } = usePlaceOf()
  const attempt = useAttempt(id)
  const state = attempt?.what.is === 'receipt' ? attempt.state : null
  const [other] = useState(() => shelf.receiptOf(of))
  const isOther = other !== null && other.id !== id
  useEffect(() => {
    if (isOther) go({ at: 'receive', company, ...other, wasLost: true }, 'replace')
    else if (state === 'nothing') shelf.setAttempt(id, null)
    else if (state === 'done') {
      shelf.setAttempt(id, null)
      shelf.received(id, attempt?.what.is === 'receipt' ? attempt.what.of : of)
      shelf.arrival = { id, how: 'already_issued' }
      go({ at: 'receipt', company, id }, 'replace')
    }
  }, [state, isOther, other, company, id, shelf])
  if (isOther || state === 'done') return null
  if (attempt && state === 'going') return <Attempted id={id} number="" attempt={attempt} onReload={async () => {}} />
  return <Fresh {...props} />
}

function Fresh({ id, of, wasLost }: ScreenProps) {
  const { company, ask, allSeries, canWrite, shelf } = usePlaceOf()
  const series = allSeries.find((it) => it.kind === 'RG' && !it.cash_vat)?.id ?? null
  const [first] = of
  const isOver = useRef(false)
  const listed = useListed()
  const turn = useTurn()
  /** `lines` are the documents of the payment. While nothing is written, they are the ones of the address. */
  const read = async (lines: readonly string[]): Promise<AnyAnswer<Subject>> => {
    const also = lines.length > 0 ? lines : of
    const still = turn.begin()
    // It says what day it is there, whether this receipt already exists, and what there is now. Whatever changes after this is seen
    // when the amounts are checked.
    const start = await ask((entry) => requests.checkReceipt(entry, company, id, {
      series_id: series ?? crypto.randomUUID(), date: null, lines: also.map((document_id) => ({ document_id, received: '0' })), payments: [], withholdings: [], waives_withholding: false, seen: null, confirmed: [],
    }))
    if (!start.ok && start.problem?.code === 'already_issued') {
      isOver.current = true
      still(() => {
        shelf.arrival = { id, how: 'already_issued' }
        go({ at: 'receipt', company, id }, 'replace')
      })
    }
    if (!start.ok) return start
    const found = await Promise.all(of.map((it) => ask((entry) => requests.getDocument(entry, company, it))))
    const documents = []
    for (const it of found) {
      if (!it.ok) return it
      documents.push(it.body)
    }
    const [main] = documents
    if (!main) return { ok: false, problem: null, outdated: true }
    const { customer } = main
    const others = customer.id === null ? null : await ask((entry) => requests.listOutstanding(entry, company, { customer_id: customer.id, filter: null, after: null, limit: MOST_OTHERS }))
    if (others && !others.ok) return others
    const more = (others?.body.items ?? []).filter((it) => !it.cash_vat && !of.includes(it.id))
    // Each one takes a request, so the ones that nobody added wait until then. Nothing was received of the ones without any.
    const receipts = await listed([...new Set([...of, ...also])])
    if (!receipts.ok) return receipts
    const known = new Map<string, Known>(more.filter((it) => isSameAmount(it.settled, '0')).map((it) => [it.id, { is: 'read', items: [] }]))
    for (const { document, items } of receipts.body) known.set(document, { is: 'read', items })
    const why = documents.some((it) => it.cancellation) ? 'cancelled' : documents.some((it) => it.cash_vat) ? 'cash_vat'
      : documents.every((it) => isSameAmount(it.outstanding ?? '0', '0')) ? 'nothing' : series === null ? 'series' : null
    return {
      ok: true,
      body: {
        documents: documents.map((it) => ({ id: it.id, kind: it.kind, number: it.document_number, outstanding: it.outstanding ?? '0' })),
        customer: { id: customer.id, name: customer.id === null ? t.draft.customer.final : whoIs(customer) },
        known,
        others: more.map(owed),
        hasMore: (others?.body.next ?? null) !== null,
        today: start.body.date ?? main.date,
        isOfToday: main.date === start.body.date,
        readThen: { together: also.join(' '), fingerprint: start.body.fingerprint },
        why,
      },
    }
  }
  const [loaded, reload] = useLoaded<Subject>(`receive ${id}`, () => read((shelf.payments.get(id)?.lines ?? []).map((it) => it.document)))
  const wasStopped = loaded.is === 'failed' && isOfStopped(loaded.refusal)
  useOnceOpen(wasStopped, () => {
    if (wasStopped) void reload()
  })
  // Someone created it here. What was read before was for none.
  const canGoOn = series !== null && loaded.body?.why === 'series'
  useEffect(() => {
    if (canGoOn) void reload()
  }, [canGoOn, reload])
  /** There was something to receive when they arrived, and by now there isn't. */
  const [over, setOver] = useState<Over | null>(null)
  const back = () => (first ? goBackTo({ at: 'document', company, id: first }) : go({ at: 'company', company }))
  const subject = over?.subject ?? loaded.body
  if (subject && canWrite && subject.why === null && series !== null) {
    return <Receive id={id} of={of} series={series} subject={subject} wasLost={wasLost} onBack={back} read={read} onOver={setOver} />
  }
  const why = !canWrite ? 'reader' : subject?.why
  return (
    <main className="page narrow">
      {subject || !canWrite || (loaded.is === 'failed' && !isOver.current) ? (
        <>
          <Title>{t.receive.title}</Title>
          {over && <p>{t.receive.meanwhile(over.mayBeOut)}</p>}
          {/* It's there, and what was read before was for none. Whoever can't read it again now has to be able to ask. */}
          {canGoOn && loaded.is === 'failed' && <Refused {...loaded.refusal} onRetry={reload} />}
          {why === 'series' ? <MissingSeries kind="RG" isMissing={series === null} without={t.receive.withoutSeries} /> : why ? <p>{why === 'nothing' ? t.receive.nothing(of.length) : t.receive.cannot[why]}</p> : loaded.is === 'failed' && (isOfStopped(loaded.refusal) ? <StoppedReceipt of={first} mayBeOut={wasLost} /> : <Refused {...loaded.refusal} onRetry={reload}><MayBeOut /></Refused>)}
          {subject && <Listing of={of.map((document) => ({ document, items: itemsOf(knownOf(subject, document)) ?? [] }))} main={of} nameOf={(id) => subject.documents.find((it) => it.id === id)?.number ?? ''} />}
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

/** Whoever registers the money on the same day could have said both in one document. */
function SuggestPaid({ isMissing }: { isMissing: boolean }) {
  const { toCreate } = usePlaceOf()
  const [isOpen, setOpen] = useState(false)
  if (isOpen) {
    return (
      <MissingSeries kind="FR" isMissing={isMissing} isAskedFor isSecond without="" about={`${t.received.nowAsks} ${t.newSeries.stays}`}>
        <p>{t.received.nowAsks}</p>
      </MissingSeries>
    )
  }
  if (!isMissing) return null
  return (
    <p className="soft">
      {t.received.suggest} {toCreate ? <Button look="link" onClick={() => setOpen(true)}>{t.received.createIt}</Button> : t.newSeries.askAdministrator}
    </p>
  )
}

/** What the server says of a stopped company tells where else to issue an invoice, and a receipt of these is made nowhere else. */
const StoppedReceipt = ({ of, mayBeOut }: { of: string | undefined; mayBeOut: boolean }) => {
  const { company } = usePlaceOf()
  const to = addressOf(of ? { at: 'document', company, id: of } : { at: 'company', company })
  return <Stopped mayBeOut={mayBeOut} what="receipt" see={{ to, label: t.review.stoppedBut.invoiceOf }} />
}

/** In our words where the screen has the list that it speaks of. */
const problemOf = (it: FieldProblem | undefined): string | null => (it?.code === 'not_an_item' ? t.withholding.notAnItem : (it?.detail ?? null))

const owedOf = ({ documents, others }: Subject, id: string): Decimal => [...documents, ...others].find((it) => it.id === id)?.outstanding ?? '0'

const knownOf = ({ known }: Subject, id: string): Known => known.get(id) ?? { is: 'unread' }
const withKnown = (subject: Subject, all: readonly (readonly [string, Known])[]): Subject => ({ ...subject, known: new Map([...subject.known, ...all]) })
const seenOf = (subject: Subject, id: string): Seen => ({
  outstanding: owedOf(subject, id),
  receipts: itemsOf(knownOf(subject, id))?.map((it) => it.id) ?? null,
})

function useListed() {
  const { company, ask } = usePlaceOf()
  /** Every page of them. One that is missing from here is money that nobody would be asked about. */
  const of = async (document: string): Promise<AnyAnswer<Listed>> => {
    const items: ReceiptSummary[] = []
    for (let after: string | null = null; ; ) {
      const query: ListReceipts = { customer_id: null, document_id: document, after, limit: MOST_RECEIPTS }
      const answer = await ask((entry) => requests.listReceipts(entry, company, query))
      if (!answer.ok) return answer
      items.push(...answer.body.items.filter((it) => !it.is_cancelled))
      after = answer.body.next
      if (after === null) return { ok: true, body: { document, items } }
    }
  }
  return async (documents: readonly string[]): Promise<AnyAnswer<Listed[]>> => {
    const all: Listed[] = []
    for (const answer of await Promise.all(documents.map(of))) {
      if (!answer.ok) return answer
      all.push(answer.body)
    }
    return { ok: true, body: all }
  }
}

/** Each document with its receipts. It says which one, unless there is only the one that the page is about. */
const Listing = ({ of, main, nameOf }: { of: readonly Listed[]; main: readonly string[]; nameOf: (document: string) => string }) =>
  of.filter(({ items }) => items.length > 0).map(({ document, items }) => (
    <div key={document}>
      {(main.length > 1 || document !== main[0]) && <p>{t.receive.receiptsOf(nameOf(document))}</p>}
      <Receipts items={items} />
    </div>
  ))

/** There is nothing left to receive. `mayBeOut` if nobody knows whether this receipt went out. */
type Over = { subject: Subject; mayBeOut: boolean }
type Props = { id: string; of: string[]; series: string; subject: Subject; wasLost: boolean; onBack: () => void; read: (also: readonly string[]) => Promise<AnyAnswer<Subject>>; onOver: (over: Over) => void }

/**
 * Pressing again right after a new sum appears isn't having seen it, with the mouse or with the keyboard. It counts from when it's
 * there, so whoever presses now and then gets through. In a new screen it's another thing (parts/echo.ts): there nobody read yet
 * what the button does, and pressing again never issues.
 */
const TIME_TO_SEE = 1_500

function Receive({ id, of, series, subject: start, wasLost, onBack, read, onOver }: Props) {
  const { company, details, allSeries, userCode, login, ask, askOnce, shelf, reload } = usePlaceOf()
  /** What they said that came in of an invoice, before it went out. It's of this receipt, and of no other. */
  const partIn = (document: string) => {
    const it = shelf.parts.get(document)
    return it?.receipt === id ? it : null
  }
  const [{ before, isOld }] = useState(() => {
    const kept = shelf.payments.get(id)
    const isOld = [...of, ...(kept?.lines ?? []).map((it) => it.document)].some((it) => {
      const last = shelf.owed.get(it)
      return last !== undefined && (last.mustSee || isOther(last, seenOf(start, it)))
    })
    return { before: kept, isOld }
  })
  // Filled in again after someone else registered it, it would be the same money twice.
  const [written, setWritten] = useState<Written>(() => (!isOld && before) || {
    lines: start.documents.filter((it) => !isSameAmount(it.outstanding, '0')).map((it) => ({ document: it.id, received: inField(partIn(it.id)?.amount ?? it.outstanding, 2) })),
    payments: [newPaid(writeDay(start.today))], withheld: null, about: '', alsoWaived: false, kept: [],
  })
  /** What the person is looking at. It only changes together with saying that it did. */
  const [subject, setSubject] = useState(start)
  const { documents, customer, others, hasMore, today } = subject
  /** It went out for the total, and this is of what came in. */
  const [part] = of.flatMap((document) => { const it = partIn(document); return it ? [{ document, amount: it.amount }] : [] })
  const canSuggest = start.isOfToday && of.length === 1 && !allSeries.some((it) => it.kind === 'FR' || (it.kind === 'FT' && it.cash_vat))
  const [isTouched, setTouched] = useState(before !== undefined && !isOld)
  const write = (change: Partial<Written>) => {
    setTouched(true)
    setMustLook(false)
    setWritten({ ...written, ...change })
    // What they said was about the amount that was there. With another one, or in one that went away, nobody said anything.
    const same = new Set((change.lines ?? written.lines).filter((it) => written.lines.some((old) => old.document === it.document && old.received === it.received)).map((it) => it.document))
    setChanged((old) => new Set([...old].filter((it) => same.has(it) || !isSeen(it))))
    setSeen((old) => new Map([...old].filter(([it]) => same.has(it))))
  }
  // Nothing of this is anywhere else, and it goes with the page.
  useAskBeforeLeaving(() => (isTouched && shelf.payments.has(id)) || of.some((it) => partIn(it) !== null))

  /** Where they are writing right now, which isn't wrong yet. Having the cursor there isn't enough: it's where it goes to be read. */
  const [typing, setTyping] = useState<string | null>(null)
  const afterPress = useAfterPress()
  const [tries, setTries] = useState(0)
  /** They pressed the button before seeing what they had just written. It's shown, and only another press is about it. */
  const [mustLook, setMustLook] = useState(false)
  /** What was here and is no longer missing. */
  const [gone, setGone] = useState<Pick<Owed, 'id' | 'number'>[]>([])
  const nameOf = (document: string) => [...documents, ...others, ...gone].find((it) => it.id === document)?.number ?? ''
  /** The documents that changed since the person saw them. */
  const [changed, setChanged] = useState<ReadonlySet<string>>(new Set(isOld ? written.lines.map((it) => it.document) : []))
  /** The ones that they said that they saw, with the receipts that they had then. */
  const [seen, setSeen] = useState<ReadonlyMap<string, string>>(new Map())
  const receiptsOf = (document: string) => itemsOf(knownOf(subject, document))
  const stateOf = (document: string, now = subject) => (itemsOf(knownOf(now, document)) ?? []).map((it) => it.id).join(' ')
  const isSeen = (document: string, now = subject) => seen.get(document) === stateOf(document, now)
  const see = (document: string, isIn: boolean) => {
    setSeen((old) => new Map([...old].filter(([it]) => it !== document).concat(isIn ? [[document, stateOf(document)]] : [])))
  }
  const unseen = [...changed].filter((it) => !isSeen(it)).join(' ')
  const [round, setRound] = useState(0)
  /** Each time that there is something new to read at the top, whatever it is. */
  const [news, setNews] = useState(isOld ? 1 : 0)
  /** Something changed in these documents: since they left this half written, or while they were here. */
  const [change, setChange] = useState<'before' | 'now' | null>(isOld ? 'before' : null)
  const isChanged = change !== null
  useEffect(() => {
    if (!isTouched && !isChanged) return
    if (isTouched) shelf.payments.set(id, written)
    for (const it of new Set([...of, ...written.lines.map((line) => line.document)])) shelf.owed.set(it, { ...seenOf(subject, it), mustSee: unseen.split(' ').includes(it) })
  }, [shelf, id, of, subject, written, isTouched, isChanged, unseen])
  /** What they confirmed, and what the server asked for when issuing. Both are only of what was written then. */
  const [answers, setAnswers] = useState<{ of: string | null; confirmed: ReadonlySet<Warning>; found: FieldProblem[] }>({ of: null, confirmed: new Set(), found: [] })
  const [refusal, setRefusal] = useState<Refusal | null>(null)
  const { phase, unknown, stillUnknown, run } = useForSure(id)
  /** Someone asked for this receipt. Until there is an answer, nothing here says that it didn't go out. */
  const mayBeOut = unknown !== null || wasLost
  const issuing = useTurn()
  const looking = useTurn()
  const text = t.receive

  const isFinal = customer.id === null
  /** The question about the tax is about less money. While they write how much, it neither comes nor goes. */
  const less = isFinal ? '' : lessIn(written, (it) => owedOf(subject, it))
  const isAsked = useRef(false)
  const answer = saidOf(written, less)
  if (!typing?.endsWith('/received')) {
    isAsked.current = less !== ''
    if (answer !== written.withheld || (answer !== null && written.about !== less)) setWritten({ ...written, withheld: answer, about: less })
  }
  /** What they are writing changes that part of the page, which waits for them. What would go out isn't what shows, so nothing does. */
  const isHeld = isAsked.current !== (less !== '') || answer !== written.withheld
  const { content: ready, wrong, isTooLong } = contentOf(written, { series, today, company: details, owedOf: isFinal ? null : (it) => owedOf(subject, it) })
  const content = isHeld ? null : ready
  const asked = content && JSON.stringify(content)
  const settled = useDebounced(asked ?? '', 250)
  const [checked, checkAgain] = useLoaded<ReceiptCheck>(
    settled === '' ? null : `check ${id} ${round} ${settled}`,
    () => ask((entry) => requests.checkReceipt(entry, company, id, JSON.parse(settled))),
    true,
  )
  /** Only of what is written now. An old total next to a new amount would be a mistake waiting to happen. */
  const answered = asked !== null && asked === settled && checked.is === 'ready' ? checked.body : null
  /**
   * What the server had when all of these documents were read, by the documents. Something else there is never taken in silence:
   * someone may have registered this same money, and it would still fit in what is missing. For documents that were never read
   * together it only says so before the receipt goes out, because reading them takes a request for each one.
   */
  const [readThen, setReadThen] = useState<ReadonlyMap<string, string>>(() => new Map([[start.readThen.together, start.readThen.fingerprint]]))
  const together = written.lines.map((it) => it.document).join(' ')
  const isAsRead = answered !== null && readThen.get(together) === answered.fingerprint
  const check = isAsRead || !readThen.has(together) ? answered : null
  /** Why some receipts couldn't be read. It goes away when they are, and not before. */
  const [unread, setUnread] = useState<Refusal | null>(null)
  /** The server refused to issue because of it, so it's said even if it's again as it was. */
  const wasRefused = useRef(false)
  const listed = useListed()

  /** The receipts of the ones that were just added, or that couldn't be read. The others stay as they are. */
  const going = useRef(new Set<string>())
  const readThese = async (these: readonly string[]) => {
    const wanted = these.filter((it) => !going.current.has(it))
    if (wanted.length === 0) return
    for (const it of wanted) going.current.add(it)
    const still = beginTurn()
    const answer = await listed(wanted)
    for (const it of wanted) going.current.delete(it)
    if (!still()) return
    if (!answer.ok) {
      setUnread(answer)
      return setSubject((old) => withKnown(old, wanted.map((it) => [it, { is: 'unsure', items: itemsOf(knownOf(old, it)) ?? [] }])))
    }
    // There were others when they came, so what is missing changed too.
    if (answer.body.some(({ document, items }) => isOther({ ...seenOf(subject, document) }, { outstanding: owedOf(subject, document), receipts: items.map((it) => it.id) }))) return void lookAgain()
    // It says nothing of another one that couldn't be read: that goes away when it is.
    setSubject((old) => withKnown(old, answer.body.map(({ document, items }) => [document, { is: 'read', items }])))
  }

  /**
   * Reads everything again, and says what changed. Gives what there is now, or `null` if it couldn't, or if something did. The sums are
   * always the ones of what was read: if the last ones are of before, they are asked for again, and until then none shows.
   */
  const lookAgain = async (): Promise<Subject | null> => {
    const still = looking.begin()
    const documents = written.lines.map((it) => it.document)
    const now = await read(documents)
    if (!still()) return null
    if (!now.ok) {
      setUnread(now)
      setSubject((old) => withKnown(old, documents.map((it) => [it, { is: 'unsure', items: itemsOf(knownOf(old, it)) ?? [] }])))
      return null
    }
    setUnread(null)
    if (now.body.why !== null) {
      still(() => onOver({ subject: now.body, mayBeOut }))
      return null
    }
    const others = documents.filter((it) => isOther(seenOf(subject, it), seenOf(now.body, it)))
    const isOld = answered !== null && answered.fingerprint !== now.body.readThen.fingerprint
    // Also if it doesn't show in what is missing nor in the receipts: whoever pressed the button hears why nothing went out.
    const hasChanged = wasRefused.current || others.length > 0 || isOld
    wasRefused.current = false
    // Someone received all of these, or cancelled them. They would stay here without a field.
    const paid = documents.filter((it) => isSameAmount(owedOf(now.body, it), '0'))
    if (paid.length > 0) {
      setWritten((old) => ({ ...old, ...withoutDocuments(old, paid) }))
      setGone((old) => [...old, ...paid.map((it) => ({ id: it, number: nameOf(it) }))])
    }
    setSubject(now.body)
    const { readThen: then } = now.body
    setReadThen((old) => new Map(old).set(then.together, then.fingerprint))
    if (isOld) setRound((it) => it + 1)
    if (!hasChanged) return now.body
    // It's all one payment. If only what went away changed, the money may be the one of those that stay.
    const left = documents.filter((it) => !paid.includes(it))
    const mine = left.filter((it) => others.includes(it))
    const asked = mine.length > 0 && paid.length === 0 ? mine : left
    setChange('now')
    setChanged((old) => new Set([...old, ...asked]))
    setSeen((old) => new Map([...old].filter(([it]) => !asked.includes(it))))
    setNews((it) => it + 1)
    return null
  }
  /** What the check says only makes sense if there is less to receive than what is on the page. */
  const isNews = answered !== null && answered.problems.some((it) => {
    const document = written.lines[(it.line ?? 0) - 1]?.document
    if (it.code === 'nothing_outstanding' || it.code === 'document_cancelled') return true
    return it.code === 'more_than_outstanding' && document !== undefined && it.value !== null && !isSameAmount(it.value, owedOf(subject, document))
  })
  // Something else is there than what was read, and it's shown at once.
  useEffect(() => {
    if (answered && (!check || isNews || wasRefused.current)) void lookAgain()
  }, [answered?.fingerprint, together, check === null, isNews])
  // An invoice that someone adds is read right then, also if it had none when they came.
  const wasHere = useRef(new Set(written.lines.map((it) => it.document)))
  useEffect(() => {
    const here = written.lines.map((it) => it.document)
    const added = here.filter((it) => !wasHere.current.has(it))
    wasHere.current = new Set(here)
    if (added.length > 0) void readThese(added)
  }, [together])
  const { confirmed: said, found } = answers.of === asked ? answers : { confirmed: new Set<Warning>(), found: [] }
  /** They pressed the button, and the receipts of all of them are being looked at. */
  const [isLooking, setLooking] = useState(false)
  const pressing = useTurn('anything')
  const isBusy = phase !== 'ready' || isLooking
  const failure = checked.is === 'failed' ? checked.refusal : null
  const isStopped = details.stopped || isOfStopped(refusal) || isOfStopped(unknown) || isOfStopped(failure)
  useOnceOpen(isOfStopped(refusal) || isOfStopped(failure), () => {
    if (isOfStopped(refusal)) setRefusal(null)
    if (isOfStopped(failure)) void checkAgain()
  })
  const warnings = [...(check?.warnings ?? []), ...found.filter((it) => !check?.warnings.some((other) => other.code === it.code && other.pointer === it.pointer))]
  const toConfirm = [...new Set([...(check?.to_confirm ?? []), ...found.map((it) => it.code as Warning)])]
  /** What each line pays with what was withheld of it, as the server said it. It's kept while something of another one is worked out. */
  const worth = useRef(new Map<string, { of: string; settled: Decimal | null }>())
  const lineOf = (document: string) => JSON.stringify([written.lines.find((it) => it.document === document)?.received, written.kept.filter((it) => it.document === document || it.document === '').map((it) => it.amount)])
  const worthOf = (document: string) => {
    const last = worth.current.get(document)
    return check?.lines.find((it) => it.document_id === document)?.settled ?? (last?.of === lineOf(document) ? last.settled : null)
  }
  useEffect(() => {
    if (check) worth.current = new Map(check.lines.map((it) => [it.document_id, { of: lineOf(it.document_id), settled: it.settled }]))
  }, [check])
  const askOf = (document: string, now = subject) => {
    const at = written.lines.findIndex((it) => it.document === document)
    return whyAsk({
      hasChanged: changed.has(document),
      isRepeated: warnings.some((it) => it.code === 'repeated_receipt' && (it.line === null || it.line === at + 1)),
      receipts: (itemsOf(knownOf(now, document)) ?? []).map((it) => it.of_document ?? it.totals.total),
      amounts: [amountIn(written.lines[at]?.received ?? ''), worthOf(document)],
    })
  }
  const hasUnseen = (now: Subject) => written.lines.some((it) => askOf(it.document, now) !== null && !isSeen(it.document, now))
  const isUnseen = hasUnseen(subject)
  // The server asks once for all of them, and here it's said next to the receipts of each one.
  const confirmed: ReadonlySet<Warning> = withIt(said, 'repeated_receipt', toConfirm.includes('repeated_receipt') && !isUnseen)
  const asksToo = toConfirm.filter((it) => it !== 'repeated_receipt')
  const isTried = tries > 0
  /** The ones to confirm are said next to their box. */
  const toRead = warnings.filter((it) => !toConfirm.some((code) => code === it.code))
  const detailsOf = (code: Warning) => warnings.filter((it) => it.code === code).map((it) => it.detail)

  const at = (place: string) => (place === typing ? null : problemOf(check?.problems.find((it) => placeOf(it.pointer) === place)))
  const say: Say = (place) => {
    const mine = wrong.find((it) => it.at === place)
    if (!mine) return at(place)
    const isMissing = mine.why === 'empty' || mine.why === 'choose' || mine.why === 'sure'
    return place === typing || (isMissing && !isTried) ? null : text.wrong[mine.why]
  }
  // What has no field here is said next to the button.
  const shown = new Set([
    ...written.lines.map((_, i) => `lines/${i}/received`), ...written.payments.flatMap((_, i) => [`payments/${i}/amount`, `payments/${i}/date`, `payments/${i}/mechanism`]),
    ...written.kept.flatMap((_, i) => [`withholdings/${i}/amount`, `withholdings/${i}/description`]),
  ])
  const rest = check?.problems.filter((it) => !shown.has(placeOf(it.pointer))) ?? []

  // It went out after all: from another page, or from a request whose answer got lost.
  const isThere = checked.is === 'failed' && checked.refusal.problem?.code === 'already_issued'
  useEffect(() => {
    if (isThere && !isBusy) arrive('already_issued')
  }, [isThere, isBusy])

  // Whoever can't see the amounts hears them once they are there, with what may be a mistake.
  const heard = check ? [check.problems.length === 0 && check.totals && text.heard(check.totals.total), ...rest.map((it) => it.detail), ...warnings.map((it) => it.detail)].filter(Boolean).join(' ') : ''
  useEffect(() => {
    if (heard && isTouched) speak(heard)
  }, [heard])

  const form = useRef<HTMLElement>(null)
  useEffect(() => {
    // The error of a question is its own. The list of the other invoices has fields inside, and an error there is of the field.
    if (tries > 0) form.current?.querySelector<HTMLElement>('[aria-invalid=true], .radios:has(> [id$=-note] > .error) input')?.focus()
  }, [tries])

  const arrive = (how: 'issued' | 'by_other' | 'already_issued') => {
    shelf.received(id, [...of, ...written.lines.map((it) => it.document)])
    shelf.arrival = { id, how }
    go({ at: 'receipt', company, id }, 'replace')
  }
  const issue = async () => {
    if (isBusy) return
    setRefusal(null)
    // Whoever presses the button is done writing, and what is wrong shows up.
    setTyping(null)
    const isUnread = isHeld || (content !== null && !check && checked.is !== 'failed' && !trouble)
    if (isNewSum && performance.now() - newSince.current < TIME_TO_SEE) return
    setMustLook(isUnread)
    if (isUnread) return setTries(tries + 1)
    if (!content || isUnseen || toConfirm.some((it) => !confirmed.has(it))) return setTries(tries + 1)
    if (checked.is === 'failed') return void checkAgain()
    if (trouble) return trouble.again()
    const body = check && toIssue(content, check, [...confirmed])
    if (!body) return setTries(tries + 1)
    const [still, isStill] = [issuing.begin(), pressing.begin()]
    // Each one was read when it was added, and someone may have registered this money since then.
    if (!isAsRead) {
      setLooking(true)
      const now = await lookAgain()
      setLooking(false)
      if (!now || !isStill()) return
      if (hasUnseen(now)) return setTries(tries + 1)
    }
    const here = { at: 'receive', company, id, of } as const
    // Whoever loads the page again knows that someone tried.
    if (!still(() => go({ ...here, wasLost: true }, 'replace'))) return
    const outcome = await run({
      still,
      what: { is: 'receipt', of: body.lines.map((it) => it.document_id) },
      issue: (send) => askOnce((entry) => send(() => requests.issueReceipt(entry, company, id, body))),
      find: () => ask((entry) => requests.getReceipt(entry, company, id)),
    })
    if (!outcome) return
    if (outcome.is === 'issued') {
      const { user_code: by } = outcome.document
      return void still(() => arrive(by === userCode ? 'issued' : 'by_other'))
    }
    const problem = outcome.is === 'not_asked' ? null : outcome.problem
    if (problem?.code === 'already_issued') return void still(() => arrive('already_issued'))
    if (outcome.is !== 'unknown') still(() => go({ ...here, wasLost: false }, 'replace'))
    // Checking it again finds what changed, and shows it.
    if (problem?.code === 'receipt_changed') {
      wasRefused.current = true
      return setRound((it) => it + 1)
    }
    if (problem?.code === 'needs_confirmation') {
      setAnswers({ of: asked, confirmed: said, found: problem.errors })
      return setTries(tries + 1)
    }
    if (problem?.code === 'invalid_receipt') setRound((it) => it + 1)
    if (problem?.code === 'company_stopped') reload()
    if (outcome.is === 'unknown') return setNews((it) => it + 1)
    if (outcome.is === 'refused') return setRefusal({ problem: outcome.problem })
    if (outcome.why === 'silent') setRefusal({ problem: null })
    if (outcome.why === 'unavailable') setRefusal({ problem: null, isUnavailable: true, text: text.unavailable })
  }

  const hasReceipts = (document: string) => (receiptsOf(document) ?? []).length > 0
  const isUnsure = (document: string) => knownOf(subject, document).is === 'unsure'
  const unsure = written.lines.map((it) => it.document).filter(isUnsure)
  const trouble = unread && unsure.length > 0 ? { refusal: unread, again: () => void (answered && !check ? lookAgain() : readThese(unsure)) } : null
  const isComing = content !== null && !check && checked.is !== 'failed' && !trouble
  /** The sum that they hadn't seen is there, and it says so next to the button. */
  const isNewSum = mustLook && Boolean(check?.totals)
  const newSince = useRef(0)
  useEffect(() => {
    if (isNewSum) newSince.current = performance.now()
  }, [isNewSum])
  const parts = { written, write, say, nameOf, owedOf: (it: string) => owedOf(subject, it), receiptsOf, askOf, isSeen, see, isTried, isUnsure }
  return (
    <main className="page narrow receive" ref={form} onInput={({ target }) => setTyping((target as HTMLElement).id || null)} onBlur={({ target }) => afterPress(() => setTyping((now) => (now === target.id ? null : now)))}>
      <Title key={unknown ? 'unknown' : 'write'}>{unknown ? text.unknown : text.title}</Title>
      {part && !unknown && (
        <Notice>
          <p>{hasReceipts(part.document) ? t.received.maybeThat(receiptsOf(part.document)?.length ?? 0, part.amount) : t.received.leftToDo(nameOf(part.document), part.amount)}</p>
        </Notice>
      )}
      <News count={news}>
        <Doubt isGoing={phase !== 'ready'} unknown={unknown} how={(isLater) => text.unknownText(login, isLater)} reload={text.unknownOutdated}>
          {wasLost && (
            <Tried
              find={() => ask((entry) => requests.getReceipt(entry, company, id))}
              onFound={() => arrive('already_issued')}
              text={(isOver) => text.wasTried(login, isOver)}
            />
          )}
        </Doubt>
        {isChanged && (
          <Notice title={text.changed} isUrgent>
            <p>{change === 'before' ? text.wasOld : text.changedText(mayBeOut)}</p>
            {gone.length > 0 && <p>{text.gone(gone.map((it) => it.number))}</p>}
            <Listing of={gone.map((it) => ({ document: it.id, items: receiptsOf(it.id) ?? [] }))} main={[]} nameOf={nameOf} />
          </Notice>
        )}
      </News>
      <p>
        <b>{customer.name}</b>
      </p>
      <ReceivedPart {...parts} of={documents.map((it) => it.id)} />
      <PaymentPart written={written} write={write} say={say} today={today} />
      {!isFinal && <WithheldPart {...parts} canWaive={canWaive(details)} less={less} isAsked={isAsked.current} />}
      {others.length > 0 && <Others {...parts} others={others} hasMore={hasMore} />}
      {isTooLong && (
        <Notice title={text.tooLong} isUrgent>
          <p>{text.tooLongText}</p>
        </Notice>
      )}

      <section className="panel summary" aria-labelledby="summary">
        <h2 id="summary">{text.summary}</h2>
        {!content && !isTooLong && <p className="soft">{isHeld && ready ? text.whenDone : text.fillIn}</p>}
        {isComing && <p className="soft">{t.draft.totals.updating}</p>}
        {content && checked.is === 'failed' && !isStopped && <Refused {...checked.refusal} onRetry={checkAgain} />}
        {trouble && <Refused {...trouble.refusal} onRetry={trouble.again} />}
        {check?.totals && (
          <dl className="sums">
            {check.lines.map((it) => (
              <div key={it.document_id}>
                <dt>{text.stays(nameOf(it.document_id))}</dt>
                <dd>{it.outstanding_after === null ? '' : t.euros(it.outstanding_after)}</dd>
              </div>
            ))}
            <div>
              <dt>{text.cameIn}</dt>
              <dd>{t.euros(check.totals.received)}</dd>
            </div>
            {content?.withholdings.map((it, i) => (
              <div key={i}>
                <dt>
                  {t.withholding.kept(it.kind)} <span className="soft">{t.withholding.reason(it.kind, it.description)}</span>
                </dt>
                <dd>{t.euros(it.amount)}</dd>
              </div>
            ))}
            <div className="gross">
              <dt>{text.total}</dt>
              <dd>{t.euros(check.totals.total)}</dd>
            </div>
          </dl>
        )}
        {check?.date && check.totals && <p className="soft">{text.dated(check.date)}</p>}
      </section>
      {rest.length > 0 && (
        <Notice look="bad">
          {rest.map((it) => (
            <p key={it.pointer + it.code}>{it.detail}</p>
          ))}
        </Notice>
      )}
      {toRead.length > 0 && (
        <Notice>
          {toRead.map((it) => (
            <p key={it.pointer + it.code}>{it.detail}</p>
          ))}
        </Notice>
      )}
      {asksToo.map((it) => (
        <Confirm
          key={it}
          code={it}
          about={{ today, details: detailsOf(it) }}
          isChecked={confirmed.has(it)}
          isMissing={isTried && !confirmed.has(it)}
          onChange={(isChecked) => setAnswers({ of: asked, found, confirmed: withIt(said, it, isChecked) })}
        />
      ))}
      {isTried && (isUnseen || asksToo.some((it) => !confirmed.has(it))) && <p className="error">{t.review.confirmFirst}</p>}
      {phase === 'silence' && <p role="status">{text.silence}</p>}
      {isStopped && phase === 'ready' && <StoppedReceipt of={of[0]} mayBeOut={unknown !== null || wasLost} />}
      <OnceKnown isGoing={phase !== 'ready'} unknown={unknown}>{refusal && !isStopped && <Refused {...refusal} isAside={wasLost} />}</OnceKnown>
      {stillUnknown && <p role="status">{stillUnknown}</p>}
      <p>
        {t.review.issuer} <b>{details.name}</b> · {t.companies.nif(details.nif)}
      </p>
      <p className="soft">{text.forever}</p>
      <SuggestPaid isMissing={canSuggest} />
      {isNewSum && <p role="status">{text.lookFirst}</p>}
      <p className="actions">
        <Button isOff={isBusy} onClick={onBack}>{t.common.back}</Button>
        {!unknown?.outdated && !isStopped && (
          <Button
            look="main"
            working={isBusy && (isLooking ? text.looking : t.review.issuing)}
            onClick={(event) => {
              if (!isSecondHalf(event)) void issue()
            }}
          >
            {unknown ? t.review.issueAgain : text.issue}
          </Button>
        )}
        {unknown?.outdated && <Button onClick={() => location.reload()}>{t.common.reload}</Button>}
      </p>
    </main>
  )
}
