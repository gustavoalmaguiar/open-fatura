// SPDX-License-Identifier: AGPL-3.0-or-later
// Where an invoice is written. It saves itself, and the server says what is wrong and how much it is.
import { useEffect, useLayoutEffect, useMemo, useRef, useState, type KeyboardEvent, type ReactNode } from 'react'
import { serverNow } from '../call.ts'
import { useOpen, usePlaceOf } from '../company/place.tsx'
import type { Day } from '../contract/types.ts'
import { dayOf } from '../days.ts'
import { Button } from '../parts/button.tsx'
import { goToElement } from '../parts/focus.ts'
import type { Refusal } from '../parts/problem.tsx'
import { say } from '../parts/say.tsx'
import { hasKeyboard, Title } from '../parts/title.tsx'
import { useTurn } from '../parts/turn.ts'
import { go } from '../route.ts'
import { t } from '../texts/index.ts'
import { useActions } from './actions.ts'
import { useAttention } from './attention.ts'
import { Bar } from './bar.tsx'
import { pairs } from './compare.ts'
import { customerName, CustomerPart, type Waits } from './customer.tsx'
import { DatePart } from './date-part.tsx'
import { DeleteDraft } from './delete-draft.tsx'
import { at, namelessOf, netsOf, problemsOf } from './found.ts'
import { dayOfInvoice, useDoubts, useHistory } from './last.ts'
import { Lines } from './lines.tsx'
import { NewLine } from './new-line.tsx'
import { ERRORS, Notices } from './notices.tsx'
import { Odds } from './odds.tsx'
import type { OpenDraft } from './open.ts'
import { isWithheld, leavesCashVat, paidOf, seriesFor, type Received } from './received.ts'
import { ReceivedPart } from './received-part.tsx'
import { repeatedLines } from './repeat.ts'
import { SeriesPart } from './series-part.tsx'
import { useSpoken } from './spoken.ts'
import { TotalsPart } from './totals.tsx'

export function Editor({ draft }: { draft: OpenDraft }) {
  const place = usePlaceOf()
  const { company, details, series, paidSeries } = place
  const state = useOpen(draft)
  const { written, checked, isCurrent, saving } = state
  const { history, is: historyIs } = useHistory(written.customer)
  const { last } = history
  const day = dayOfInvoice(state, place)
  const chosen = customerName(written.customer)
  const doubts = useDoubts(state, history)
  const before = useMemo(() => pairs(written.lines, last?.lines ?? []), [written.lines, last])

  /** What is half written, and still isn't in the invoice. */
  const [search, setSearch] = useState<string | null>(null)
  const [waits, setWaits] = useState<Waits | null>(null)
  const [newText, setNewText] = useState('')
  const [wrongDate, setWrongDate] = useState<string | null>(null)
  /** The forms of a record that are open, by the place where they are. */
  const [openForms, setOpenForms] = useState<ReadonlySet<string>>(new Set())
  const onForm = (id: string) => (isOpen: boolean) =>
    setOpenForms((now) => new Set(isOpen ? [...now, id] : [...now].filter((it) => it !== id)))
  const lastField = useRef<string | null>(null)
  const [isReviewing, setReviewing] = useState(false)
  /** Whoever does something else after asking to review it stays here, with what they are doing. */
  const turn = useTurn('anything')
  /** The total is on the screen, so the bar doesn't repeat it. */
  const [showsTotals, setShowsTotals] = useState(false)
  const [cannotReview, setCannotReview] = useState(false)
  const [refusal, setRefusal] = useState<Refusal | null>(null)
  // If the invoice goes out meanwhile, this is nowhere else.
  useEffect(() => {
    draft.loose = [search, wrongDate, newText].flatMap((it) => it?.trim() || [])
  }, [draft, search, wrongDate, newText])

  const [start] = useState(() => draft.goTo ?? (hasKeyboard() ? at.customer : null))
  const [wanted, setWanted] = useState<{ id: string } | null>(start === null ? null : { id: start })
  useEffect(() => {
    draft.goTo = null
  }, [draft])
  const focusOn = (id: string | null) => setWanted(id === null ? null : { id })
  useLayoutEffect(() => {
    if (!wanted) return
    const element = document.getElementById(wanted.id)
    if (element) goToElement(element)
    if (element instanceof HTMLInputElement) element.select()
  }, [wanted])

  const attention = useAttention(draft, state, doubts, { search, waits, newText, wrongDate, openForms })
  const { typing, setTyping, halfWritten, shown, errorAt, errorsAt, odds } = attention
  // Without an answer about the total, it asks again by itself.
  useEffect(() => {
    if (state.checkFailures === 0 || isCurrent || saving.is !== 'saved') return
    const timer = setTimeout(() => void draft.check(), 5_000)
    return () => clearTimeout(timer)
  }, [state.checkFailures, isCurrent, saving.is, draft])

  const totals = checked?.check.totals ?? null
  const gross = written.lines.length > 0 && isCurrent ? (totals?.gross ?? null) : null
  useSpoken(state, attention, gross)

  const actions = useActions(draft, { setSearch, setNewText, setTyping, setRefusal, focusOn })
  const { write, repeat, undo } = actions

  const review = async () => {
    if (isReviewing) return
    setCannotReview(false)
    draft.endGroup()
    setTyping(null)
    const [half] = halfWritten
    if (half) {
      draft.setTried(true)
      say(half.text)
      return focusOn(half.at)
    }
    setReviewing(true)
    const still = turn.begin()
    const isSettled = await draft.settle()
    setReviewing(false)
    if (!still()) return
    const [first, ...others] = problemsOf(draft.state)
    if (first) {
      draft.setTried(true)
      say(others.length > 0 ? t.draft.missing(others.length + 1) : first.text)
      return focusOn(others.length > 0 ? ERRORS : first.at)
    }
    if (!isSettled) {
      setCannotReview(true)
      if (draft.state.saving.is === 'conflict') focusOn(at.conflict)
      return say(t.draft.cannotReview)
    }
    // Whoever comes back begins where they were.
    draft.goTo = lastField.current
    still(() => go({ at: 'review', company, id: draft.id, wasLost: draft.state.mayBeOut }))
  }

  const press = (event: KeyboardEvent) => {
    if (!event.ctrlKey && !event.metaKey) return
    // In the form of a record, undoing is of what is written there.
    const isInForm = (event.target as HTMLElement).closest('.record') !== null
    if (event.key === 'Enter') {
      event.preventDefault()
      if (!event.repeat) void review()
    } else if (!isInForm && event.key.toLowerCase() === 'z' && !event.shiftKey && !event.altKey && typing === null && search === null && newText === '') {
      event.preventDefault()
      undo()
    }
  }

  const nameless = namelessOf(state)
  const oddities = (id: string): ReactNode => {
    const here = odds.filter((it) => it.at === id)
    const { customer } = written
    if (here.length === 0) return null
    return (
      <Odds
        odds={here}
        written={written.lines}
        onChange={actions.lineActions.change}
        onKeep={(description) => draft.keep(description)}
        onPrivate={customer.is === 'record' ? () => void actions.isPrivate(customer.customer) : undefined}
      />
    )
  }
  const todayHere = dayOf(serverNow() ?? Date.now() / 1000, details.time_zone)
  const documentDay = written.date ?? todayHere
  const receives = (received: Received, group?: string) => {
    const now = draft.state.written
    const { paid, wrong } = paidOf(received, { today: todayHere, company: details })
    const series_id = seriesFor(received, { now: now.series_id, before: now.seriesBefore }, { series, paidSeries })
    const seriesBefore = series_id === now.series_id ? now.seriesBefore : now.series_id
    write({ ...now, series_id, seriesBefore, paid, received, wrongReceived: wrong }, t.draft.did.received, group && `received ${group}`)
  }
  const ofThisKind = written.received?.is === 'all' ? paidSeries : series
  const dateError = checked?.check.problems.find((it) => it.code === 'date_before_last')
  const canRepeat = last !== null && written.lines.length > 0 && before.size === 0
  const isEmpty = written.lines.length === 0
  /** Someone wrote something, and the server is still to say how much it is. */
  const isComing = !isCurrent && state.checkFailures === 0 && (saving.is === 'saving' || (saving.is === 'saved' && state.revision !== null))
  const name = waits === null ? chosen || t.company.noCustomer : t.draft.customer.waits[waits].name
  // Whoever only chose the customer chooses another one.
  const canUndo = state.undo !== null && !(isEmpty && state.undo === t.draft.did.customer)

  return (
    <>
      <main
        className="page editor"
        onKeyDown={press}
        onFocus={({ target }) => {
          attention.arrive()
          if (target.matches('.input')) lastField.current = target.id
        }}
        onBlur={(event) => attention.leave((event.target as HTMLElement).id)}
      >
        <div className="heading">
          <Title takesFocus={start === null}>{state.revision === null ? t.draft.new : t.draft.title}</Title>
          <p className="soft">
            {saving.is === 'saving'
              ? t.draft.saving
              : saving.is === 'saved'
                ? state.revision === null
                  ? t.draft.notStarted
                  : t.draft.saved(state.savedAt === null ? null : t.hour(state.savedAt, details.time_zone))
                : t.draft.unsaved}
          </p>
        </div>

        <Notices
          draft={draft}
          state={state}
          refusal={refusal}
          cannotReview={cannotReview}
          shown={shown}
          onReview={() => void review()}
          onGo={focusOn}
        />

        <div className="panel invoice">
          <CustomerPart
            customer={written.customer}
            onChoose={actions.choose}
            onChange={actions.customerChanged}
            onPast={actions.customerChanged}
            search={search}
            onSearch={setSearch}
            error={errorAt(at.customer)}
            onForm={onForm(at.customer)}
            startsForActivity={start === at.activity}
            onWait={setWaits}
            nameless={nameless}
          >
            <div id="customer-odd">{oddities(at.customer)}</div>
          </CustomerPart>

          <Lines
            lines={written.lines}
            day={day}
            last={last}
            before={before}
            typing={typing}
            errorAt={errorAt}
            isOddAt={attention.isOddAt}
            oddities={oddities}
            nets={netsOf(state)}
            actions={actions.lineActions}
          >
            <NewLine
              hasLines={!isEmpty}
              hasCustomer={chosen !== '' && search === null}
              last={last}
              isLoadingLast={historyIs === 'loading'}
              lastFailed={historyIs === 'failed'}
              day={day}
              text={newText}
              onText={setNewText}
              onRepeat={repeat}
              onAdd={actions.addLine}
              onForm={onForm(at.newLine)}
              error={errorAt(at.newLine)}
            />
          </Lines>
          {(canRepeat || canUndo) && (
            <p className="tools">
              {canRepeat && (
                <Button look="link" onClick={() => repeat(repeatedLines(last, day), last.document_number)}>
                  {t.draft.line.addLast(last.document_number)}
                </Button>
              )}
              {canUndo && (
                <Button look="link" onClick={undo}>
                  {t.draft.undo}
                  <span className="only-read">: {state.undo}</span>
                </Button>
              )}
            </p>
          )}

          <div className="foot">
            <div>
              <DatePart
                date={written.date}
                today={checked && checked.content.date === null ? checked.check.date : dayOf(Date.now() / 1000, details.time_zone)}
                first={(dateError?.value as Day | undefined) ?? null}
                error={errorAt(at.date)}
                onDate={(date) => write({ ...draft.state.written, date }, t.draft.did.date, at.date)}
                onWrong={setWrongDate}
              />
              {oddities(at.date)}
              {(ofThisKind.length > 1 || errorAt(at.series) !== null) && (
                <SeriesPart
                  of={ofThisKind}
                  value={written.series_id}
                  error={errorAt(at.series)}
                  onChange={(series_id) => write({ ...draft.state.written, series_id }, t.draft.did.series)}
                />
              )}
            </div>
            <TotalsPart
              onSeen={setShowsTotals}
              totals={totals}
              isCurrent={isCurrent}
              isComing={isComing}
              last={isEmpty ? null : last}
              note={
                state.checkFailures > 0 && !isCurrent
                  ? t.draft.totals.failed
                  : !totals && !isEmpty && isCurrent
                    ? t.draft.totals.incomplete
                    : null
              }
            />
          </div>
          {state.asksReceived && (
            <ReceivedPart
              received={written.received}
              wrong={written.wrongReceived}
              day={documentDay}
              today={todayHere}
              toReceive={isCurrent ? (checked?.check.to_receive ?? null) : null}
              mayKeep={isWithheld(written.received) || (written.customer.is === 'record' && written.customer.customer.is_taxable_person !== false)}
              wasTried={state.wasTried}
              errors={errorsAt(at.received)}
              wasCashVat={leavesCashVat(written.seriesBefore, series)}
              odds={oddities(at.received)}
              onChange={receives}
            />
          )}
        </div>
        <DeleteDraft draft={draft} />
      </main>

      <Bar
        name={name}
        gross={gross}
        isEmpty={isEmpty}
        isComing={isComing}
        showsTotals={showsTotals}
        odds={odds.length}
        isReviewing={isReviewing}
        onLook={() => focusOn(odds[0]?.at ?? null)}
        onReview={() => void review()}
      />
    </>
  )
}
