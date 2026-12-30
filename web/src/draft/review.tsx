// SPDX-License-Identifier: AGPL-3.0-or-later
// The last look before issuing. What is here is what the server has, and issuing sends its fingerprint: if
// anything changes in between, nothing is issued, and the person sees what changed.
import { useCallback, useEffect, useRef, useState } from 'react'
import { isOfStopped, useOnceOpen, useOpen, usePlaceOf } from '../company/place.tsx'
import * as requests from '../contract/requests.ts'
import type { Decimal, DocumentLine, DraftLine, FieldProblem, PaymentMechanism, Problem, Warning, WithholdingKind } from '../contract/types.ts'
import { HowPaid } from '../document/how-paid.tsx'
import { ofDraft, Paper, type Part } from '../document/paper.tsx'
import { isSameAmount, withCents } from '../numbers.ts'
import { Button } from '../parts/button.tsx'
import { isSecondHalf, screenChanged } from '../parts/echo.ts'
import { Notice, Refused, type Refusal } from '../parts/problem.tsx'
import { say } from '../parts/say.tsx'
import { Loading, Title } from '../parts/title.tsx'
import { useTurn, type Still } from '../parts/turn.ts'
import { whoIs } from '../parts/who.ts'
import { addressOf, go, goBackTo } from '../route.ts'
import { t } from '../texts/index.ts'
import { pairs } from './compare.ts'
import { Confirm, withIt } from './confirm.tsx'
import { contentOf } from './content.ts'
import { customerDetails } from './customer.tsx'
import { Doubt, Stopped, Tried, Unreadable, type Unknown } from './doubt.tsx'
import { at, namelessOf, oddsOf, unsaidOf } from './found.ts'
import { issueForSure, type IssueRequests, type Outcome } from './issuing.ts'
import { useDoubts, useHistory } from './last.ts'
import type { OpenDraft } from './open.ts'
import { partOf } from './received.ts'
import { PayThat } from './received-part.tsx'
import { differences, howItWentOut, type Reviewed } from './reviewed.ts'
import { againstLast } from './totals.tsx'

/** The value in the last invoice, if it was another one. */
function whatItWas(was: DocumentLine, now: DraftLine, part: Part, text: string): string | null {
  switch (part) {
    case 'description':
      return was.description === text ? null : `«${was.description}»`
    case 'quantity':
      return isSameAmount(was.quantity, now.quantity) ? null : `${t.number(withCents(was.quantity, 0))}\u00a0${was.unit}`
    case 'price':
      return isSameAmount(was.unit_price, now.unit_price) ? null : t.price(was.unit_price)
    case 'vat':
      return was.vat_category === now.vat_category && isSameAmount(was.vat_percent, now.vat_percent)
        ? null
        : t.vat(was.vat_category, was.vat_percent, was.tax_region)
  }
}

const wait = (milliseconds: number) => new Promise<void>((resolve) => setTimeout(resolve, milliseconds))

type Props = {
  draft: OpenDraft
  /** The address says that someone asked to issue it and lost the answer. It doesn't say who. */
  wasLost: boolean
}

/** Nobody is there to read it. */
const NOT_SENT = { ok: false, problem: null, outdated: false } as const

export function Review({ draft, wasLost: isInAddress }: Props) {
  const { company, login, userCode, ask, askOnce, look, details, paidSeries, shelf, reload } = usePlaceOf()
  const state = useOpen(draft)
  const asksHow = paidSeries.length > 0
  // These change while it's being issued: the address says that someone asked, and the company can be read again. Reading the invoice again
  // because of that would give up what is being asked, so `read` only looks at what they are when it runs.
  const latest = useRef({ isInAddress, asksHow })
  latest.current = { isInAddress, asksHow }
  const { id } = draft
  const [reviewed, setReviewed] = useState<Reviewed | null>(null)
  /** What is no longer as the person saw it. It has to be seen before anything is issued. */
  const [changes, setChanges] = useState<string[] | null>(null)
  const [hasSeen, setSeen] = useState(false)
  const [failure, setFailure] = useState<Refusal | null>(null)
  const [refusal, setRefusal] = useState<Refusal | null>(null)
  const [unknown, setUnknown] = useState<Unknown | null>(
    state.wasLost ? { is: 'unknown', problem: null, outdated: false } : null,
  )
  /** What to say when someone asked again and nothing changed. */
  const [stillUnknown, setStillUnknown] = useState<string | null>(null)
  const [phase, setPhase] = useState<'ready' | 'issuing' | 'silence'>('ready')
  const [confirmed, setConfirmed] = useState<ReadonlySet<Warning>>(new Set())
  /** What only issuing found. */
  const [toConfirmToo, setToConfirmToo] = useState<FieldProblem[]>([])
  const [mustConfirm, setMustConfirm] = useState(false)
  useOnceOpen(isOfStopped(refusal) || isOfStopped(unknown), () => {
    if (isOfStopped(refusal)) setRefusal(null)
    if (isOfStopped(unknown)) setUnknown({ is: 'unknown', problem: null, outdated: false })
  })
  const reading = useTurn()
  const issuing = useTurn()
  /** Of the request that is going now. */
  const leaving = useRef<AbortController | null>(null)
  useEffect(
    () => () => {
      leaving.current?.abort()
      draft.setAsker(false)
    },
    [draft],
  )

  // This page didn't ask, so nothing else remembers it when they go back to write.
  const [wasAskedBefore] = useState(isInAddress && !state.wasLost)
  useEffect(() => {
    if (wasAskedBefore) draft.setAskedBefore()
  }, [wasAskedBefore, draft])

  const edit = useCallback(
    (field: string | null = null) => {
      if (field !== null) draft.goTo = field
      goBackTo({ at: 'draft', company, id, isNew: false })
    },
    [draft, company, id],
  )

  /** The invoice that may be the same sale. The Back button brings back here. */
  const open = (other: string) => go({ at: 'document', company, id: other })

  /** What the server has now, with what it thinks of it. They have to be of the same moment. */
  const read = useCallback(async (): Promise<Reviewed | null> => {
    setFailure(null)
    const still = reading.begin()
    await draft.settle()
    // Something is in the way of saving, and it's there that the person sees what. How it was paid is only in the page where they said it,
    // so whoever loads this one says it again, unless someone already asked to issue it. What they said has to make sense however they came
    // here: the browser goes forward without pressing any button of ours, and the server knows nothing of it.
    const isInTheWay = (gross: Decimal | null) => {
      if (draft.state.saving.is !== 'saved') {
        if (draft.state.saving.is === 'conflict') draft.goTo = at.conflict
        return true
      }
      const { current: now } = latest
      const wasAsked = now.isInAddress || draft.state.wasLost
      const unsaid = unsaidOf(draft.state.written, gross, now.asksHow && !wasAsked, draft.state.asksSeries)
      if (!unsaid) return false
      draft.setTried(true)
      draft.goTo = unsaid.at
      return true
    }
    if (isInTheWay(draft.state.checked?.check.totals?.gross ?? null)) {
      still(edit)
      return null
    }
    for (let tries = 0; tries < 4; tries += 1) {
      const [content, check] = await Promise.all([
        ask((entry) => requests.getDraft(entry, company, id)),
        ask((entry) => requests.checkDraft(entry, company, id)),
      ])
      if (!still()) return null
      const refused = !content.ok ? content : !check.ok ? check : null
      if (refused) {
        if (refused.problem?.code === 'draft_issued') {
          still(() => {
            shelf.drop(id)
            shelf.arrival = { id, how: 'already_issued' }
            go({ at: 'document', company, id }, 'replace')
          })
        } else setFailure(refused)
        return null
      }
      if (content.ok && check.ok && content.body.fingerprint === check.body.fingerprint) {
        draft.saver.take(content.body)
        // Someone else took it out, or answered another thing, while this was being read.
        if (isInTheWay(check.body.totals?.gross ?? null)) {
          still(edit)
          return null
        }
        if (check.body.problems.length > 0) {
          draft.setTried(true)
          draft.recordChanged()
          still(edit)
          return null
        }
        return { draft: content.body, check: check.body }
      }
    }
    setFailure({ problem: null })
    return null
  }, [ask, company, draft, edit, id, reading, shelf])

  const shown = useRef<Reviewed | null>(null)
  const load = useCallback(async () => {
    const now = await read()
    if (!now) return
    const before = shown.current
    if (before && before.check.fingerprint !== now.check.fingerprint) {
      setChanges(differences(before, now))
      setSeen(false)
      setConfirmed(new Set())
      setToConfirmToo([])
    }
    shown.current = now
    setReviewed(now)
  }, [read])
  useEffect(() => {
    void load()
  }, [load])

  const { history, is: historyIs } = useHistory(state.written.customer)
  const isReady = reviewed !== null && historyIs !== 'loading'
  // What can issue only appears now, however long it took.
  useEffect(() => {
    if (isReady) screenChanged(true)
  }, [isReady])
  // What the person has to read is at the top, and the button that they pressed is at the bottom.
  const notices = useRef<HTMLDivElement>(null)
  useEffect(() => {
    if (!notices.current) return
    screenChanged(true)
    notices.current.focus({ preventScroll: true })
    scrollTo(0, 0)
  }, [refusal, changes])
  const doubts = useDoubts(state, history)
  const { last } = history

  /** Whoever loads the page again knows that someone tried. */
  const setLost = (wasLost: boolean, still: Still) => void still(() => go({ at: 'review', company, id, wasLost }, 'replace'))

  /** What the refusal asks for. `true` if the person already left this screen. */
  const deal = async (problem: Problem, still: Still): Promise<boolean> => {
    if (problem.code === 'draft_changed') await load()
    else if (problem.code === 'draft_deleted') {
      // It can't be issued any more, not even by the request that got lost. The page of the draft says so.
      await draft.saver.refresh()
      return draft.state.saving.is === 'refused'
    } else if (problem.code === 'needs_confirmation') {
      setToConfirmToo(problem.errors)
      setMustConfirm(true)
    } else if (problem.code === 'invalid_draft') {
      draft.setTried(true)
      draft.recordChanged()
      still(edit)
      return true
    } else if (problem.code === 'company_stopped') reload()
    return false
  }

  /** `hour` is of when it was asked: with a slow answer it could have gone out in the meantime. */
  const settle = async (outcome: Outcome, still: Still, hour: string) => {
    if (outcome.is === 'issued') {
      const { document } = outcome
      const how = howItWentOut(reviewed, document, userCode)
      shelf.drop(id)
      const part = shelf.parts.get(id)
      still(() => {
        shelf.arrival = { id, how }
        // What they already have in hand comes next, unless there is something to read first in the page of the invoice.
        if (!part || how === 'different' || isSameAmount(document.outstanding, '0')) return go({ at: 'document', company, id }, 'replace')
        go({ at: 'receive', company, id: part.receipt, of: [id], wasLost: false }, 'replace')
      })
      return
    }
    // They are somewhere else, and nothing of this takes them away from there. The draft says it when they come back.
    if (!still()) return
    if (outcome.is === 'unknown') {
      setLost(true, still)
      const again = unknown ? t.review.stillUnknown(hour) : null
      setStillUnknown(again)
      setUnknown(outcome)
      say(again)
      // Asking again with what was reviewed before would be refused forever.
      if (outcome.problem && (await deal(outcome.problem, still))) return
      return setPhase('ready')
    }
    // A refusal of this request says nothing about one that someone asked for before.
    setLost(draft.state.mayBeOut, still)
    if (outcome.is === 'not_asked') {
      // Whoever comes back finds everything as it was.
      if (outcome.why === 'silent') setRefusal({ problem: null })
      if (outcome.why === 'unavailable') setRefusal({ problem: null, isUnavailable: true, text: t.review.notIssued.company_unavailable })
      return setPhase('ready')
    }
    const { problem } = outcome
    if (await deal(problem, still)) return
    const { code } = problem
    const isKnown = code === 'signed_out' || code === 'must_change_password' || code === 'other_entry' || code === 'company_unavailable'
    const text = isKnown ? t.review.notIssued[code] : null
    if (problem.code !== 'needs_confirmation') setRefusal({ problem, ...(text && { text }) })
    setPhase('ready')
  }

  if (failure) return <Failed draft={draft} failure={failure} onRetry={() => void load()} />
  // Only the page that asked can ask again as if nothing had happened. For whoever opens the address, the draft is
  // still there, so nothing went out. It's a question again, and it can be of someone else.
  const wasTried = isInAddress && !state.wasLost && !unknown
  // Nobody knows if this is still a question.
  const isPaid = (reviewed?.draft.payments.length ?? 0) > 0
  const part = partOf(state.written.received)
  const title = unknown ? t.review.unknown : isPaid ? t.received.title : t.review.title
  if (!reviewed || !isReady) {
    return (
      <main className="page narrow">
        <Title key={title} isForever>
          {title}
        </Title>
        <Loading>
          <div className="panel paper skeleton" />
        </Loading>
      </main>
    )
  }

  const { check } = reviewed
  const { customer, lines } = reviewed.draft
  const warnings = [...check.warnings, ...toConfirmToo.filter((it) => !check.warnings.some((other) => other.code === it.code))]
  const toConfirm = [...new Set([...check.to_confirm, ...toConfirmToo.map((it) => it.code as Warning)])]
  /** The invoice that this money may be of. */
  const thatOne = [...check.warnings, ...toConfirmToo].find((it) => it.code === 'may_pay_invoice')?.value ?? null
  const left = [...(changes && !hasSeen ? ['changed'] : []), ...toConfirm.filter((it) => !confirmed.has(it))]

  const requestsOf = (left: AbortSignal): IssueRequests => ({
    left,
    look,
    issue: () =>
      // It waits for someone to sign in, and by then whoever asked may be somewhere else.
      askOnce(async (entry) =>
        left.aborted
          ? NOT_SENT
          : draft.asks(() => requests.issueDraft(entry, company, id, { fingerprint: check.fingerprint, confirmed: [...confirmed] })),
      ),
    find: () => ask((entry) => requests.getDocument(entry, company, id)),
    wait,
    onSilence: () => setPhase('silence'),
  })
  const issue = async () => {
    if (phase !== 'ready' || details.stopped) return
    if (left.length > 0) {
      setMustConfirm(true)
      return document.getElementById(`confirm-${left[0]}`)?.focus()
    }
    const wasLost = draft.state.wasLost
    const hour = t.hour(Date.now() / 1000, details.time_zone)
    setRefusal(null)
    setStillUnknown(null)
    setPhase('issuing')
    const still = issuing.begin()
    // If the page closes now, whoever comes back knows that it may have been issued.
    setLost(true, still)
    leaving.current = new AbortController()
    draft.setAsker(true)
    const outcome = await issueForSure(requestsOf(leaving.current.signal), wasLost)
    await settle(outcome, still, hour)
    // Whoever left already said it, and another screen may be asking by now.
    if (still()) draft.setAsker(false)
  }
  const written = state.written.lines
  const checked = { check: { ...check, warnings }, keys: written.map((it) => it.key), content: contentOf(state.written), customer: state.written.customer }
  const odds = oddsOf({ checked, written: state.written }, doubts)
  /** One tick is for all of them, so they are all next to it. */
  const rates = odds.filter((it) => it.code === 'unusual_vat_rate').map((it) => it.text)
  /** With the line that each one is about. */
  const textsOf = (code: Warning) => odds.filter((it) => it.code === code).map((it) => it.text)
  const isOdd = (place: string) => odds.some((it) => it.at === place)
  const before = pairs(written, last?.lines ?? [])
  const used = [...before.values()]
  const missing = last && used.length > 0 ? last.lines.filter((it) => !used.includes(it)) : []

  const wasOf = (index: number, part: Part, text: string) => {
    const line = written[index]
    const was = line && before.get(line.key)
    const now = lines[index]
    const then = was && now ? whatItWas(was, now, part, text) : null
    return then && t.draft.line.was(then)
  }
  const value = (index: number, part: Part, text: string) => {
    const line = written[index]
    // The description is a line of its own, and what it was goes below it.
    const was = part === 'description' ? null : wasOf(index, part, text)
    return (
      <>
        {line && isOdd(at.line(part, line.key)) ? <mark>{text}</mark> : text}
        {was && <span className="was"> ({was})</span>}
      </>
    )
  }
  const name = customer ? whoIs(customer) : t.draft.customer.final
  const isBusy = phase !== 'ready'
  const isStopped = details.stopped || isOfStopped(refusal) || isOfStopped(unknown)

  return (
    <main
      className="page narrow review"
      onKeyDown={(event) => {
        if (event.key === 'Escape' && !isBusy && !event.defaultPrevented) edit()
      }}
    >
      {/* When the answer gets lost it's another screen: the focus and the page go back to the top. */}
      <Title key={title} isForever>
        {title}
      </Title>

      {(unknown || refusal || changes || wasTried) && (
        <div ref={notices} className="notices" tabIndex={-1}>
          <Doubt isGoing={isBusy} unknown={unknown} how={(isLater) => t.review.unknownText(login, isLater)}>
            {wasTried && (
              <Tried
                find={() => ask((entry) => requests.getDocument(entry, company, id))}
                onFound={() => {
                  shelf.drop(id)
                  shelf.arrival = { id, how: 'already_issued' }
                  go({ at: 'document', company, id }, 'replace')
                }}
                text={(isOver) => t.review.wasTried(login, isOver, t.review.issue)}
              />
            )}
            {refusal && !isStopped && <Refused {...refusal} />}
          </Doubt>
          {changes && (
            <Notice title={t.review.changed}>
              <ul>
                {changes.map((it) => (
                  <li key={it}>{it}</li>
                ))}
              </ul>
            </Notice>
          )}
        </div>
      )}
      {odds.length > 0 && (
        <section className="looks" aria-labelledby="looks-title">
          <h2 id="looks-title">{t.draft.lookThings(odds.length)}</h2>
          <ul>
            {odds.map((it) => (
              <li key={it.at + it.text}>
                {it.code !== null && it.at === at.newLine ? (
                  // It's about the whole document, so there is no place to go to.
                  <p>{it.text}</p>
                ) : (
                  <button type="button" onClick={() => !isBusy && (it.doubt?.is === 'repeated' ? open(it.doubt.id) : edit(it.at))}>
                    <span>
                      {it.text}
                      <span className="only-read"> {it.doubt?.is === 'repeated' ? t.review.open : t.review.correct}</span>
                    </span>
                  </button>
                )}
              </li>
            ))}
          </ul>
        </section>
      )}

      <Paper
        label={t.review.label}
        name={isOdd(at.customer) ? <mark>{name}</mark> : name}
        details={!customer ? t.draft.customer.noNif : customer.name === null ? null : customerDetails(customer)}
        underDetails={
          customer?.name === null && (
            <>
              <p className="soft">{namelessOf({ checked, written: state.written }) ?? t.draft.customer.nameless}</p>
              {/* Whoever said by mistake that it's a person would leave them without the invoice that they need. */}
              <Button look="link" onClick={() => !isBusy && edit(at.activity)}>
                {t.draft.customer.isForActivity}
              </Button>
            </>
          )
        }
        lines={lines.map((it, index) => ofDraft(it, check.lines[index] ?? null))}
        totals={check.totals}
        day={check.date}
        {...(reviewed.draft.date === null && { dayNote: t.review.wasDate })}
        value={value}
        underDescription={(index, text) => {
          const line = written[index]
          const isOther = last && line && !before.has(line.key)
          const said = isOther ? t.draft.line.notInTheLast(last.document_number) : wasOf(index, 'description', text)
          return said && <p className="was">{said}</p>
        }}
        afterLines={
          last && missing.length > 0 ? (
            <p className="soft">
              {t.review.missingLines(last.document_number, missing.map((it) => `${it.description}, ${t.number(withCents(it.quantity, 0))}\u00a0${it.unit}`))}
            </p>
          ) : null
        }
        afterTotal={check.totals && last && <p className="soft">{againstLast(check.totals.gross, last)}</p>}
        dayValue={(text) => (isOdd(at.date) ? <mark>{text}</mark> : text)}
      />

      <HowPaid
        payments={reviewed.draft.payments.flatMap((it) => {
          const amount = it.amount ?? check.to_receive
          const mechanism = it.mechanism as PaymentMechanism | null
          return amount === null || mechanism === null ? [] : [{ mechanism, amount, date: it.date ?? check.date }]
        })}
        withholdings={reviewed.draft.withholdings.flatMap((it) => (it.kind === null || it.description === null || it.amount === null ? [] : [{ kind: it.kind as WithholdingKind, description: it.description, amount: it.amount }]))}
        waives={reviewed.draft.waives_withholding}
        isMbWay={state.written.received?.is === 'all' && state.written.received.ways.some((it) => it.how === 'OU' && !it.isRare)}
      />
      {part !== null && <p>{t.received.next(part)}</p>}
      {asksHow && state.written.received === null && (
        <Notice>
          <p>{t.received.forgotten}</p>
        </Notice>
      )}

      <p>{t.review.forever}</p>
      <p className="soft">{t.review.number}</p>

      <section className="panel confirm" aria-label={t.review.confirm}>
        <p>
          {t.review.issuer} <b>{details.name}</b> · {t.companies.nif(details.nif)}
        </p>
        <p className="pair name">
          <span>{name}</span>
          {check.totals && <span>{t.euros(check.totals.gross)}</span>}
        </p>
        <p>{t.test.text}</p>
        {changes && (
          <label className="check">
            <input
              type="checkbox"
              id="confirm-changed"
              checked={hasSeen}
              aria-describedby={mustConfirm ? 'must-confirm' : undefined}
              onChange={(event) => {
                setSeen(event.target.checked)
                setMustConfirm(false)
              }}
            />
            <span>{t.review.seen}</span>
          </label>
        )}
        {rates.length > 0 && (
          <div id="rates" className="rates">
            <ul>
              {rates.map((it) => (
                <li key={it}>{it}</li>
              ))}
            </ul>
            <p>{t.review.askAboutVat}</p>
          </div>
        )}
        {!isBusy && !unknown && thatOne && <PayThat number={thatOne} customer={reviewed.draft.customer?.id ?? null} />}
        {toConfirm.map((it) => (
          <Confirm
            key={it}
            code={it}
            about={{ date: check.date, today: reviewed.draft.today, rates: rates.length, details: textsOf(it) }}
            isChecked={confirmed.has(it)}
            describedBy={[it === 'unusual_vat_rate' && 'rates', mustConfirm && 'must-confirm'].filter(Boolean).join(' ')}
            onChange={(isChecked) => {
              setConfirmed(withIt(confirmed, it, isChecked))
              setMustConfirm(false)
            }}
          />
        ))}
        {mustConfirm && left.length > 0 && (
          <p id="must-confirm" className="error" role="alert">
            {t.review.confirmFirst}
          </p>
        )}
        {isStopped && !isBusy && (
          <Stopped mayBeOut={unknown !== null || state.mayBeOut} what="invoice" see={{ draft: id }} />
        )}
        {phase === 'silence' && <p role="status">{t.review.silence}</p>}
        {/* Here, and not in the notice at the top: it's where the person is looking when they ask again. */}
        {stillUnknown && <p>{stillUnknown}</p>}
        <p className="actions">
          <Button onClick={() => edit()} isOff={isBusy}>
            {t.review.back}
          </Button>
          {!isStopped && !unknown?.outdated && (
            <Button
              look="main"
              className={left.length > 0 ? 'faded' : undefined}
              working={isBusy && t.review.issuing}
              onClick={(event) => {
                if (!isSecondHalf(event)) void issue()
              }}
            >
              {unknown ? t.review.issueAgain : t.review.issue}
            </Button>
          )}
        </p>
      </section>
    </main>
  )
}

/** It couldn't be read, or it doesn't exist any more. */
function Failed({ draft, failure, onRetry }: { draft: OpenDraft; failure: Refusal; onRetry: () => void }) {
  const { company, shelf } = usePlaceOf()
  const isDeleted = failure.problem?.code === 'draft_deleted'
  const { gone } = t.draft
  useEffect(() => {
    if (isDeleted) shelf.drop(draft.id)
  }, [isDeleted, shelf, draft.id])
  return (
    <main className="page narrow">
      <Title>{isDeleted ? gone.draft_deleted.title : t.draft.unread.page}</Title>
      {isDeleted ? <p>{gone.draft_deleted.textOnly}</p> : <Unreadable failure={failure} onRetry={onRetry} />}
      <p className="actions">
        <Button onClick={() => go({ at: 'company', company })}>{gone.toList}</Button>
      </p>
    </main>
  )
}
