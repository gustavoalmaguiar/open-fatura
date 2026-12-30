// SPDX-License-Identifier: AGPL-3.0-or-later
// Both documents before they go out, or only the invoice if the note already did. There is nothing to write here. They go out
// together or none does, and asking again gives the same two.
import { useEffect, useState } from 'react'
import { isOfStopped, saysStopped, useOnceOpen, usePlaceOf } from '../company/place.tsx'
import * as requests from '../contract/requests.ts'
import type { DocumentCustomer, FieldProblem, Problem, ReplacementCheck, ReplacementContent, Warning } from '../contract/types.ts'
import { exemptionReasons } from '../contract/tax.ts'
import { Effects } from '../correct/cancelling.tsx'
import { News } from '../correct/news.tsx'
import { useForSure } from '../correct/sure.ts'
import { Paper, type PaperLine } from '../document/paper.tsx'
import { Confirm, withIt } from '../draft/confirm.tsx'
import { customerDetails } from '../draft/customer.tsx'
import { Doubt, OnceKnown, Stopped, Tried } from '../draft/doubt.tsx'
import { howItWentOut } from '../draft/reviewed.ts'
import { Button } from '../parts/button.tsx'
import { isSecondHalf } from '../parts/echo.ts'
import { Notice, Refused, type Refusal } from '../parts/problem.tsx'
import { Loading, Title } from '../parts/title.tsx'
import { useTurn } from '../parts/turn.ts'
import { addressOf, go } from '../route.ts'
import { whoIs } from '../parts/who.ts'
import { t } from '../texts/index.ts'
import { isUndone, type Answers } from './content.ts'
import type { Wrong } from './replace.tsx'

type Props = {
  ids: { invoice: string; note: string }
  wrong: Wrong
  answers: Answers
  content: ReplacementContent
  check: ReplacementCheck | null
  /** `false` while the check is of what there was before. */
  isCurrent: boolean
  failure: Refusal | null
  /** Another note went out since they answered, and nobody said what it was. */
  hasUnanswered: boolean
  wasLost: boolean
  /** Ends when what there is now is here. */
  onReload: () => Promise<void>
  /** To say that it's for an activity, the record opens there. */
  onBack: (isForActivity: boolean) => void
}

/** They said it in the page before, and the server asks for it with its own name. */
const ALREADY_SAID: Warning = 'units_not_returned'

export function ReviewPage({ ids, wrong, answers, content, check, isCurrent, failure, hasUnanswered, wasLost, onReload, onBack }: Props) {
  const { company, login, userCode, ask, askOnce, shelf, details, reload } = usePlaceOf()
  const { document, last } = wrong
  const { id, document_number: number } = document
  const [refusal, setRefusal] = useState<Refusal | null>(null)
  const [found, setFound] = useState<FieldProblem[]>([])
  const [confirmed, setConfirmed] = useState<ReadonlySet<Warning>>(new Set())
  const [mustConfirm, setMustConfirm] = useState(false)
  /** The server said that it isn't what they saw any more. */
  const [hasChanged, setChanged] = useState(false)
  const [hasSeen, setSeen] = useState(false)
  const [news, setNews] = useState(0)
  const [isReading, setReading] = useState(false)
  const { phase, unknown, stillUnknown, run } = useForSure(id)
  const turn = useTurn()
  const text = t.replace
  const both = last === null
  const fingerprint = check?.fingerprint ?? null
  useEffect(() => setConfirmed(new Set()), [fingerprint])
  useOnceOpen(isOfStopped(refusal) || saysStopped(check), () => {
    if (isOfStopped(refusal)) setRefusal(null)
    if (saysStopped(check)) void onReload()
  })
  const toConfirm = [...new Set([...(check?.to_confirm ?? []), ...found.map((it) => it.code as Warning)])].filter((it) => it !== ALREADY_SAID)
  const detailsOf = (code: Warning) => [...(check?.warnings ?? []), ...found].filter((it) => it.code === code).map((it) => it.detail)
  const mustSee = hasChanged && !hasSeen
  const missing = mustSee ? 'changed' : toConfirm.find((it) => !confirmed.has(it))

  const deal = async (problem: Problem, isUnknown: boolean) => {
    const { code } = problem
    if (code === 'needs_confirmation') {
      setFound(problem.errors)
      return setMustConfirm(true)
    }
    if (code === 'replacement_changed' || code === 'invalid_replacement' || code === 'already_replaced') {
      setReading(true)
      // Someone else may have put another one in its place, and then there is nothing to issue here.
      await onReload()
      setReading(false)
      setFound([])
      setMustConfirm(false)
      // What was refused had no problem when they saw it.
      if (code !== 'already_replaced') {
        setChanged(true)
        setSeen(false)
      }
      return setNews((count) => count + 1)
    }
    if (code === 'company_stopped') reload()
    if (isUnknown) return setNews((count) => count + 1)
    const isKnown = code === 'signed_out' || code === 'must_change_password' || code === 'other_entry' || code === 'company_unavailable'
    setRefusal({ problem, ...(isKnown && { text: t.review.notIssued[code] }) })
  }
  const issue = async () => {
    if (phase !== 'ready' || isReading || !check || !isCurrent) return
    if (missing) {
      setMustConfirm(true)
      return window.document.getElementById(`confirm-${missing}`)?.focus()
    }
    setRefusal(null)
    const undone = Object.values(answers.notes).some(isUndone)
    const said = undone && check.to_confirm.includes(ALREADY_SAID) ? [ALREADY_SAID] : []
    // Whoever loads the page again knows that someone tried.
    go({ at: 'replace', company, id, ...ids, step: 'review', wasLost: true }, 'replace')
    const still = turn.begin()
    const outcome = await run({
      what: { is: 'replacement', ...ids },
      still,
      issue: (send) =>
        askOnce(async (entry) => {
          const answer = await send(() => requests.issueReplacement(entry, company, ids.invoice, { content, fingerprint: check.fingerprint, confirmed: [...confirmed, ...said] }))
          return answer.ok ? { ok: true, body: answer.body.invoice } : answer
        }),
      // Only the new invoice proves that they went out.
      find: () => ask((entry) => requests.getDocument(entry, company, ids.invoice)),
    })
    if (!outcome) return
    if (outcome.is === 'issued') {
      const how = howItWentOut(null, outcome.document, userCode)
      shelf.forget(id)
      if (answers.isSamePerson) shelf.samePerson.set(ids.invoice, answers.isSamePerson === 'yes')
      return void still(() => {
        shelf.arrival = { id: ids.invoice, how }
        go({ at: 'document', company, id: ids.invoice }, 'replace')
      })
    }
    if (outcome.is === 'unknown') return outcome.problem ? deal(outcome.problem, true) : undefined
    still(() => go({ at: 'replace', company, id, ...ids, step: 'review', wasLost: false }, 'replace'))
    if (outcome.is === 'refused') return deal(outcome.problem, false)
    if (outcome.why === 'silent') setRefusal({ problem: null })
    if (outcome.why === 'unavailable') setRefusal({ problem: null, isUnavailable: true, text: t.review.notIssued.company_unavailable })
  }

  const isBusy = phase !== 'ready' || isReading || !isCurrent
  const problems = check?.problems ?? []
  const isStopped = details.stopped || isOfStopped(refusal) || isOfStopped(unknown)
  const canIssue = check !== null && problems.length === 0 && !hasUnanswered && !isStopped
  // The ones that the documents have, and never what a search had found of them.
  const nameOf = (it: DocumentCustomer | null) => (it === null ? '' : it.id === null ? t.draft.customer.final : whoIs(it))
  const { customer = null, wrong_customer = null } = check ?? {}
  const right = nameOf(customer)
  /** Nobody confirms it, so it only shows below who the invoice is for, as in any other one. */
  const nameless = check?.warnings.find((it) => it.code === 'customer_without_name')?.detail ?? null
  const lines = (check?.lines ?? []).map((it): PaperLine => ({
    ...it,
    exemption: exemptionReasons.find(({ code }) => code === it.exemption_code)?.mention ?? it.exemption_code,
    delivered: it.tax_point_date === check?.date ? null : it.tax_point_date,
    amounts: { net: it.net, corrected_vat: null },
  }))
  return (
    <main className="page narrow review">
      <Title key={unknown ? 'unknown' : 'ask'} isForever>
        {unknown ? text.unknown[both ? 'both' : 'one'] : text.ask[both ? 'both' : 'one']}
      </Title>
      <News count={news}>
        <Doubt isGoing={isBusy} unknown={unknown} how={(isLater) => text.unknownText(login, isLater)}>
          {wasLost && (
            <Tried
              find={() => ask((entry) => requests.getDocument(entry, company, ids.invoice))}
              onFound={() => {
                shelf.arrival = { id: ids.invoice, how: 'already_issued' }
                go({ at: 'document', company, id: ids.invoice }, 'replace')
              }}
              text={(isOver) => text.wasTried(login, isOver)}
            />
          )}
        </Doubt>
        {hasUnanswered && (
          <Notice title={text.cannot} isUrgent>
            <p>{text.newNote}</p>
          </Notice>
        )}
        {check && hasChanged && !hasUnanswered && problems.length === 0 && (
          <Notice title={text.changed} isUrgent>
            <p>{text.changedText}</p>
            <label className="check">
              <input type="checkbox" id="confirm-changed" checked={hasSeen} aria-invalid={(mustConfirm && mustSee) || undefined} onChange={(event) => setSeen(event.target.checked)} />
              <span>{text.seen}</span>
            </label>
          </Notice>
        )}
        {problems.length > 0 && (
          <Notice look="bad" title={text.cannot}>
            <ul>
              {problems.map((it) => (
                <li key={it.pointer + it.code}>{it.detail}</li>
              ))}
            </ul>
          </Notice>
        )}
      </News>
      {check === null ? (
        failure ? <Refused {...failure} onRetry={() => void onReload()} /> : <Loading />
      ) : (
        <>
          <Effects
            items={[
              both ? text.effects.credits(number, check.note?.gross ?? null) : text.effects.credited(number, last.document_number),
              answers.isSamePerson === 'yes' ? text.effects.toTheSame(both) : text.effects.toEach(both, nameOf(wrong_customer), right),
              text.effects.sale,
              text.effects.vat,
            ]}
          />
          <Paper
            label={text.newOne}
            name={right}
            details={customer && customer.id !== null && !nameless ? customerDetails(customer) : null}
            underDetails={
              nameless && (
                <>
                  <p className="soft">{nameless}</p>
                  {!unknown && (
                    <Button look="link" onClick={() => phase === 'ready' && onBack(true)}>
                      {t.draft.customer.isForActivity}
                    </Button>
                  )}
                </>
              )
            }
            lines={lines}
            totals={check.invoice}
            day={check.date}
          />
          {canIssue && <p>{t.review.forever}</p>}
          {toConfirm.map((it) => (
            <Confirm
              key={it}
              code={it}
              about={{ date: check.date, details: detailsOf(it) }}
              isChecked={confirmed.has(it)}
              isMissing={mustConfirm && !confirmed.has(it)}
              onChange={(isChecked) => setConfirmed((old) => withIt(old, it, isChecked))}
            />
          ))}
        </>
      )}
      {isStopped && phase === 'ready' && (
        <Stopped mayBeOut={unknown !== null || wasLost} what="both" see={{ to: addressOf({ at: 'document', company, id }), label: t.review.stoppedBut.see(number) }} />
      )}
      {mustConfirm && missing && <p className="error">{t.review.confirmFirst}</p>}
      {phase === 'silence' && <p role="status">{text.silence}</p>}
      <OnceKnown isGoing={isBusy} unknown={unknown}>{refusal && !isStopped && <Refused {...refusal} isAside={wasLost} />}</OnceKnown>
      {stillUnknown && <p role="status">{stillUnknown}</p>}
      {canIssue && (
        <p>
          {t.review.issuer} <b>{details.name}</b> · {t.companies.nif(details.nif)}
        </p>
      )}
      <p className="actions">
        {!unknown && (
          <Button isOff={phase !== 'ready'} onClick={() => onBack(false)}>
            {t.common.back}
          </Button>
        )}
        {canIssue && !unknown?.outdated && (
          <Button
            look="main"
            className={mustSee ? 'faded' : undefined}
            working={isBusy && (phase === 'ready' ? t.common.loading : t.review.issuing)}
            onClick={(event) => {
              if (!isSecondHalf(event)) void issue()
            }}
          >
            {unknown ? t.review.issueAgain : text.issue[both ? 'both' : 'one']}
          </Button>
        )}
      </p>
    </main>
  )
}
