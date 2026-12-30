// SPDX-License-Identifier: AGPL-3.0-or-later
// The draft of a note, before it goes out. Its lines come from the invoice, so there is nothing to edit here: whoever
// wants something else deletes it and answers again. If someone corrects the same invoice first, nothing goes out until
// the person says that they saw it.
import { useEffect, useState } from 'react'
import { isOfStopped, saysStopped, useOnceOpen, usePlaceOf } from '../company/place.tsx'
import * as requests from '../contract/requests.ts'
import type { Decimal, Draft, DraftCheck, FieldProblem, Problem, Warning } from '../contract/types.ts'
import { ofDraft, Paper } from '../document/paper.tsx'
import { Confirm, withIt } from '../draft/confirm.tsx'
import { customerDetails } from '../draft/customer.tsx'
import { Doubt, OnceKnown, Stopped, Tried } from '../draft/doubt.tsx'
import { howItWentOut } from '../draft/reviewed.ts'
import { isSameAmount } from '../numbers.ts'
import { Button } from '../parts/button.tsx'
import { isSecondHalf } from '../parts/echo.ts'
import { Link } from '../parts/link.tsx'
import { Notice, Refused, type Refusal } from '../parts/problem.tsx'
import { Title } from '../parts/title.tsx'
import { useTurn } from '../parts/turn.ts'
import { whoIs } from '../parts/who.ts'
import { addressOf, go } from '../route.ts'
import { t } from '../texts/index.ts'
import { Effects } from './cancelling.tsx'
import { cameAfter, effectOf, vatAtRisk, withoutReceipt } from './change.ts'
import { useCustomerKind } from './customer-kind.ts'
import { Changed, News } from './news.tsx'
import { Notes, type Known } from './notes.tsx'
import { useForSure } from './sure.ts'

/** They explain the totals of a credit note, so they go below them. Nothing is wrong, and there is nothing to confirm. */
const isOfTotals = ({ code }: FieldProblem) => code === 'base_moves' || code === 'vat_does_not_fit'

type Props = {
  draft: Draft
  check: DraftCheck
  known: Known
  kind: 'NC' | 'ND'
  /** The address says that someone tried and lost the answer. */
  wasLost: boolean
  /** Ends when the new version is here. */
  onReload: () => Promise<void>
}

export function NoteScreen({ draft, check, known, kind, wasLost, onReload }: Props) {
  const { company, login, userCode, ask, askOnce, shelf, details, reload } = usePlaceOf()
  /** Whoever wrote this didn't count with them, also if the page was loaded again since then. */
  const [wasOvertaken] = useState(() => {
    const notes = shelf.counted.get(draft.id)
    return cameAfter(known.notes, notes ? { notes } : { writtenAt: draft.changed_at, timeZone: details.time_zone }).length > 0
  })
  const [refusal, setRefusal] = useState<Refusal | null>(null)
  const [isChanged, setChanged] = useState(wasOvertaken)
  const [hasSeen, setSeen] = useState(false)
  const [news, setNews] = useState(wasOvertaken ? 1 : 0)
  const [isReading, setReading] = useState(false)
  const [found, setFound] = useState<FieldProblem[]>([])
  const [confirmed, setConfirmed] = useState<ReadonlySet<Warning>>(new Set())
  const [mustConfirm, setMustConfirm] = useState(false)
  const [isDeleting, setDeleting] = useState(false)
  const { id, corrects, customer } = draft
  const kindOfCustomer = useCustomerKind(customer)
  const { phase, unknown, stillUnknown, run } = useForSure(corrects?.id ?? id)
  const turn = useTurn()
  const text = t.correct.note
  const toConfirm = [...new Set([...check.to_confirm, ...found.map((it) => it.code as Warning)])]
  const toRead = check.warnings.filter((it) => !isOfTotals(it))
  /** Of what these screens have no words of their own for. It can be about several lines. */
  const detailsOf = (code: Warning) => [...check.warnings, ...found].filter((it) => it.code === code).map((it) => it.detail)
  const mustSee = isChanged && !hasSeen
  useEffect(() => setConfirmed(new Set()), [check.fingerprint])
  useOnceOpen(isOfStopped(refusal) || saysStopped(check), () => {
    if (isOfStopped(refusal)) setRefusal(null)
    if (saysStopped(check)) void onReload()
  })
  if (!corrects) return null

  /** What the refusal asks for, also while nobody knows what happened to an earlier request. */
  const deal = async (problem: Problem, isUnknown: boolean) => {
    const { code } = problem
    if (code === 'needs_confirmation') {
      setFound(problem.errors)
      return setMustConfirm(true)
    }
    // One that was deleted can't be issued any more, not even by a request that got lost. The page of the draft says it.
    if (code === 'draft_changed' || code === 'invalid_draft' || code === 'draft_deleted') {
      setReading(true)
      await onReload()
      setReading(false)
      setFound([])
      setMustConfirm(false)
      if (code === 'draft_changed') {
        setChanged(true)
        setSeen(false)
      }
      return setNews((count) => count + 1)
    }
    if (code === 'company_stopped') reload()
    // While nobody knows, it's said at the top, next to that.
    if (isUnknown) return setNews((count) => count + 1)
    const isKnown = code === 'signed_out' || code === 'must_change_password' || code === 'other_entry' || code === 'company_unavailable'
    const text = isKnown ? t.review.notIssued[code] : null
    setRefusal({ problem, ...(text && { text }) })
  }

  const issue = async () => {
    if (phase !== 'ready' || isReading || isDeleting) return
    if (mustSee || toConfirm.some((it) => !confirmed.has(it))) {
      setMustConfirm(true)
      return document.getElementById(mustSee ? 'confirm-changed' : `confirm-${toConfirm.find((it) => !confirmed.has(it))}`)?.focus()
    }
    setRefusal(null)
    // Whoever loads the page again knows that someone tried.
    go({ at: 'review', company, id, wasLost: true }, 'replace')
    const still = turn.begin()
    const outcome = await run({
      what: { is: 'note', draft: id },
      still,
      issue: (send) => askOnce((entry) => send(() => requests.issueDraft(entry, company, id, { fingerprint: check.fingerprint, confirmed: [...confirmed] }))),
      find: () => ask((entry) => requests.getDocument(entry, company, id)),
    })
    if (!outcome) return
    if (outcome.is === 'issued') {
      // The fingerprint is of what is on the screen, so the only thing that can be different is who it was.
      const how = howItWentOut(null, outcome.document, userCode)
      shelf.forget(corrects.id)
      return void still(() => {
        shelf.arrival = { id, how }
        go({ at: 'document', company, id }, 'replace')
      })
    }
    if (outcome.is === 'unknown') return outcome.problem ? deal(outcome.problem, true) : undefined
    still(() => go({ at: 'draft', company, id, isNew: false }, 'replace'))
    if (outcome.is === 'refused') return deal(outcome.problem, false)
    if (outcome.why === 'silent') setRefusal({ problem: null })
    if (outcome.why === 'unavailable') setRefusal({ problem: null, isUnavailable: true, text: t.review.notIssued.company_unavailable })
  }
  const startAgain = async () => {
    if (isDeleting) return
    setDeleting(true)
    const still = turn.begin()
    const answer = await ask((entry) => requests.deleteDraft(entry, company, id, draft.revision))
    setDeleting(false)
    if (!answer.ok) return setRefusal(answer)
    // By now they may have begun another one about the same invoice.
    if (shelf.noteOf.get(corrects.id)?.draft === id) shelf.noteOf.delete(corrects.id)
    const what = shelf.attemptOf(corrects.id)?.what
    if (what?.is === 'note' && what.draft === id) shelf.setAttempt(corrects.id, null)
    still(() => go({ at: 'correct', company, id: corrects.id, why: null }, 'replace'))
  }

  const gross = check.totals?.gross ?? null
  const { settled } = check.totals ?? {}
  const saysBase = settled != null && !isSameAmount(settled.net, '0')
  const effect = effectOf(kind, draft.lines, corrects.correction)
  const left = check.invoice_after
  const isThere = (it: Decimal) => !isSameAmount(it, '0')
  // Someone may have paid what this note takes, and nobody registered it.
  const mayHavePaid = kind === 'NC' && gross !== null && left !== null ? withoutReceipt(known.owed, gross, left) : null
  // As the server says them, without adding them up. Nothing is said of the ones at zero, except of the total.
  const after = left === null ? text.after.notYet : [
    text.after.total(left.total),
    isThere(left.outstanding) && text.after.outstanding(left.outstanding),
    isThere(left.to_return) && text.after.toReturn(left.to_return),
    mayHavePaid && (mayHavePaid === 'rest' ? text.after.ifPaidTheRest : text.after.ifPaid(!isThere(left.total))),
    isThere(left.to_return) && left.withheld !== null && text.after.withheld(left.withheld),
    isThere(left.outstanding_in_debit_notes) && text.after.inDebitNotes(left.outstanding_in_debit_notes),
  ].filter(Boolean).join(' ')
  // Correcting the note solves nothing here, and what is wrong is already said.
  const isOver = corrects.cancelled || (kind === 'NC' && known.correctable.credited)
  const atRisk = check.totals && vatAtRisk(check.totals.vat, known.correctable.cash_vat)
  const effects = isOver ? [] : gross === null ? [after] : text.effects[effect](corrects.document_number, gross, after, text.proof(kindOfCustomer === 'private', atRisk))
  const isStopped = details.stopped || isOfStopped(refusal) || isOfStopped(unknown)
  const canIssue = check.problems.length === 0 && !isStopped
  const isBusy = phase !== 'ready' || isReading
  return (
    <main className="page narrow review">
      <Title key={unknown ? 'unknown' : 'ask'} isForever>
        {unknown ? text.unknown : text.title(t.company.kinds[kind])}
      </Title>
      <News count={news}>
        <Doubt isGoing={isBusy} unknown={unknown} how={(isLater) => text.unknownText(login, isLater)}>
          {wasLost && (
            <Tried
              find={() => ask((entry) => requests.getDocument(entry, company, id))}
              onFound={() => {
                shelf.forget(corrects.id)
                shelf.arrival = { id, how: 'already_issued' }
                go({ at: 'document', company, id }, 'replace')
              }}
              text={(isOver) => t.review.wasTried(login, isOver, text.issue(t.company.kinds[kind]))}
            />
          )}
        </Doubt>
        {isChanged ? (
          <Changed
            number={corrects.document_number}
            text={text.changed}
            known={known}
            hasSeen={hasSeen}
            onSeen={(it) => {
              setSeen(it)
              setMustConfirm(false)
            }}
            label={text.seen}
            mustSee={mustConfirm && mustSee}
          />
        ) : (
          known.notes.length > 0 && (
            <Notice title={text.already(corrects.document_number)}>
              <Notes notes={known.notes} />
              <p>{text.sameThing}</p>
            </Notice>
          )
        )}
        {check.problems.length > 0 && (
          <Notice look="bad" title={text.cannot}>
            <ul>
              {check.problems.map((it) => (
                <li key={it.pointer + it.code}>{it.detail}</li>
              ))}
            </ul>
          </Notice>
        )}
      </News>
      <p>
        {text.corrects}{' '}
        <Link className="link" to={addressOf({ at: 'document', company, id: corrects.id })}>
          {corrects.document_number}
        </Link>
        {corrects.reason && `. ${text.reason(corrects.reason)}`}
      </p>
      {effects.length > 0 && <Effects items={effects} />}
      {toRead.length > 0 && (
        <Notice>
          <ul>
            {toRead.map((it) => (
              <li key={it.pointer + it.code}>{it.detail}</li>
            ))}
          </ul>
        </Notice>
      )}
      <Paper
        label={t.review.label}
        name={customer ? whoIs(customer) : t.draft.customer.final}
        details={customer ? customerDetails(customer) : null}
        lines={draft.lines.map((it, index) => ofDraft(it, check.lines[index] ?? null))}
        totals={check.totals}
        day={check.date}
        {...(draft.date === null && { dayNote: t.review.wasDate })}
        // What it settles already says how far the base is from its lines.
        afterTotal={check.warnings.filter((it) => isOfTotals(it) && !(it.code === 'base_moves' && saysBase)).map(({ code, detail }) =>
          code === 'base_moves' ? (
            <p key={code} className="soft">{detail}</p>
          ) : (
            // The only one with something to do afterwards.
            <Notice key={code}>
              <p>{detail}</p>
            </Notice>
          ),
        )}
      />
      {canIssue && <p>{t.review.forever}</p>}
      {toConfirm.map((it) => (
        <Confirm
          key={it}
          code={it}
          about={{ date: check.date, today: draft.today, details: detailsOf(it) }}
          isChecked={confirmed.has(it)}
          onChange={(isChecked) => setConfirmed((old) => withIt(old, it, isChecked))}
        />
      ))}
      {mustConfirm && !mustSee && toConfirm.some((it) => !confirmed.has(it)) && <p className="error">{t.review.confirmFirst}</p>}
      {phase === 'silence' && <p role="status">{t.review.silence}</p>}
      {isStopped && !isBusy && (
        <Stopped
          mayBeOut={unknown !== null || wasLost}
          what="note"
          see={{ to: addressOf({ at: 'document', company, id: corrects.id }), label: t.review.stoppedBut.see(corrects.document_number) }}
        />
      )}
      <OnceKnown isGoing={isBusy} unknown={unknown}>{refusal && !isStopped && <Refused {...refusal} isAside={wasLost} />}</OnceKnown>
      {stillUnknown && <p role="status">{stillUnknown}</p>}
      {canIssue && (
        <p>
          {t.review.issuer} <b>{details.name}</b> · {t.companies.nif(details.nif)}
        </p>
      )}
      <p className="actions">
        <Button isOff={isBusy} onClick={() => go({ at: 'company', company })}>
          {t.draft.gone.toList}
        </Button>
        {!unknown && (
          <Button working={isDeleting && t.common.loading} isOff={isBusy} onClick={() => void startAgain()}>
            {text.startAgain}
          </Button>
        )}
        {canIssue && !unknown?.outdated && (
          <Button
            look="main"
            isOff={isDeleting}
            className={mustSee ? 'faded' : undefined}
            working={isBusy && (isReading ? t.common.loading : t.review.issuing)}
            onClick={(event) => {
              if (!isSecondHalf(event)) void issue()
            }}
          >
            {unknown ? t.review.issueAgain : text.issue(t.company.kinds[kind])}
          </Button>
        )}
      </p>
    </main>
  )
}
