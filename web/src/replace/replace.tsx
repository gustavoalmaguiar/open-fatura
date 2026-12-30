// SPDX-License-Identifier: AGPL-3.0-or-later
// The right invoice, in the place of one with the wrong customer that they kept. Two pages: in the first one people answer, and
// nothing goes out from there. In the second one there is nothing to write, so what goes out is what they are looking at.
import { useEffect, useState } from 'react'
import { usePlaceOf } from '../company/place.tsx'
import * as requests from '../contract/requests.ts'
import type { Document, EarlierNote, ReceiptSummary, ReplacementCheck } from '../contract/types.ts'
import { Attempted, useAttempt } from '../correct/attempted.tsx'
import { isInvoice } from '../correct/change.ts'
import { readKnown, type Known, type Note } from '../correct/notes.tsx'
import type { AnyAnswer } from '../draft/saver.ts'
import { Stopped } from '../draft/doubt.tsx'
import { Button } from '../parts/button.tsx'
import { useDebounced } from '../parts/debounced.ts'
import { Link } from '../parts/link.tsx'
import { useLoaded } from '../parts/loaded.ts'
import { MayBeOut } from '../parts/may-be-out.tsx'
import { Refused } from '../parts/problem.tsx'
import { Loading, Title } from '../parts/title.tsx'
import { addressOf, go, goBackTo, type Route } from '../route.ts'
import { t } from '../texts/index.ts'
import { AnswerPage } from './answer.tsx'
import { contentOf, isAnswered, nothing, placeOf, reasonOf, type Answers } from './content.ts'
import { ReviewPage } from './review.tsx'

export type Wrong = { document: Document; known: Known; receipts: ReceiptSummary[]; /** Everything was already credited, and this is the last note. */ last: Note | null }

type Checked = { check: ReplacementCheck; /** What was written then. */ of: string }

type Props = Extract<Route, { at: 'replace' }>

export function ReplaceScreen({ id, invoice, note, step, wasLost }: Props) {
  const { company, details, ask, canWrite } = usePlaceOf()
  const attempt = useAttempt(id)
  const [loaded, reload] = useLoaded<Wrong>(`replace ${id}`, async (): Promise<AnyAnswer<Wrong>> => {
    const [document, known, receipts] = await Promise.all([
      ask((entry) => requests.getDocument(entry, company, id)),
      readKnown({ ask, company }, id),
      ask((entry) => requests.listReceipts(entry, company, { customer_id: null, document_id: id, after: null, limit: null })),
    ])
    if (!document.ok) return document
    if (!known.ok) return known
    if (!receipts.ok) return receipts
    const credits = known.body.notes.filter((it) => it.kind === 'NC').sort((one, other) => one.at.localeCompare(other.at))
    const last = known.body.correctable.credited ? (credits.at(-1) ?? null) : null
    return { ok: true, body: { document: document.body, known: known.body, receipts: receipts.body.items.filter((it) => !it.is_cancelled), last } }
  })
  const wrong = loaded.body
  // It's this same one that went out, and the page was loaded again.
  const isDone = wrong?.document.replaced_by?.id === invoice
  useEffect(() => {
    if (isDone) go({ at: 'document', company, id: invoice }, 'replace')
  }, [isDone, company, invoice])
  const back = () => goBackTo({ at: 'document', company, id })
  if (!wrong || isDone) {
    return (
      <main className="page narrow">
        {loaded.is === 'failed' ? (
          <>
            <Title>{t.replace.title}</Title>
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
  const { document } = wrong
  if (attempt) return <Attempted id={id} number={document.document_number} attempt={attempt} onReload={reload} />
  const other = document.replaced_by
  const why = !canWrite ? t.correct.reader : document.cancellation ? t.correct.alreadyCancelled : !isInvoice(document) ? t.replace.onlyInvoices : document.kind === 'FR' ? t.received.noSwap : null
  if (other || why) {
    return (
      <main className="page narrow">
        <Title>{other ? t.replace.already : t.replace.title}</Title>
        {other ? (
          <p>
            {t.replace.replacedBy(document.document_number)}{' '}
            <Link className="link" to={addressOf({ at: 'document', company, id: other.id })}>
              {other.document_number}
            </Link>
            .
          </p>
        ) : (
          <p>{why}</p>
        )}
        <p className="actions">
          <Button onClick={back}>{t.correct.toDocument}</Button>
        </p>
      </main>
    )
  }
  // The review says it itself: they may have tried to issue them there.
  if (details.stopped && step === 'answer') {
    return (
      <main className="page narrow">
        <Title>{t.company.stopped}</Title>
        <Stopped mayBeOut={wasLost} what="both" see={{ to: addressOf({ at: 'document', company, id }), label: t.review.stoppedBut.see(document.document_number) }} />
        <p className="actions">
          <Button onClick={back}>{t.correct.toDocument}</Button>
        </p>
      </main>
    )
  }
  return <Replace key={invoice} ids={{ invoice, note }} wrong={wrong} step={step} wasLost={wasLost} onReload={reload} />
}

type ReplaceProps = { ids: { invoice: string; note: string }; wrong: Wrong; step: 'answer' | 'review'; wasLost: boolean; onReload: () => Promise<void> }

function Replace({ ids, wrong, step, wasLost, onReload }: ReplaceProps) {
  const { company, ask, series, allSeries, reload } = usePlaceOf()
  const [answers, setAnswers] = useState<Answers>(nothing)
  /** They came back from the review to say it. */
  const [isForActivity, setForActivity] = useState(false)
  const { document, known, last } = wrong
  const { cash_vat } = known.correctable
  // The one of the wrong invoice, if it's still open.
  const ofInvoice = series.find((it) => it.id === document.series_id) ?? series.find((it) => it.cash_vat === cash_vat)
  const ofNote = allSeries.find((it) => it.kind === 'NC' && it.cash_vat === cash_vat)
  const reason = reasonOf(answers, t.replace.reasons).trim()
  const [earlier, setEarlier] = useState<EarlierNote[] | null>(null)
  const content = contentOf(answers, {
    invoice: document.id,
    series: ofInvoice?.id ?? document.series_id,
    note: last ? { issued: last.id } : { new: { id: ids.note, series_id: ofNote?.id ?? document.series_id, reason } },
    earlier,
  })
  const written = JSON.stringify([content, answers.customer])
  const asked = useDebounced(written)
  const [checked, checkAgain] = useLoaded<Checked>(
    `check ${ids.invoice} ${asked}`,
    async (): Promise<AnyAnswer<Checked>> => {
      const [body] = JSON.parse(asked) as [typeof content]
      const answer = await ask((entry) => requests.checkReplacement(entry, company, ids.invoice, body))
      return answer.ok ? { ok: true, body: { check: answer.body, of: asked } } : answer
    },
    true,
  )
  /** `null` while the server didn't say it of what is written now. */
  const check = checked.body?.of === written ? checked.body.check : null
  const notes = checked.body?.check.earlier_notes ?? []
  useEffect(() => setEarlier(checked.body?.check.earlier_notes ?? null), [checked.body])
  const isComplete = answers.isSamePerson !== null && answers.customer.is !== 'missing' && notes.every((it) => isAnswered(it, answers.notes[it.id])) && check !== null && check.problems.length === 0
  const missing = !ofInvoice ? 'FT' : !last && !ofNote ? 'NC' : null
  const goTo = (to: 'answer' | 'review', how?: 'replace') => go({ at: 'replace', company, id: document.id, ...ids, step: to, wasLost }, how)
  // The answers aren't in the address, so whoever loads the review again answers first.
  const isReview = step === 'review' && answers !== nothing
  useEffect(() => {
    if (step === 'review' && !isReview) goTo('answer', 'replace')
  }, [])
  const failure = checked.is === 'failed' ? checked.refusal : null
  if (isReview) {
    return (
      <ReviewPage
        ids={ids}
        wrong={wrong}
        answers={answers}
        content={content}
        // What was read before may not be how it is any more, and nobody can tell.
        check={failure ? null : (check ?? checked.body?.check ?? null)}
        isCurrent={check !== null}
        failure={failure}
        hasUnanswered={notes.some((it) => !isAnswered(it, answers.notes[it.id]))}
        wasLost={wasLost}
        onReload={async () => {
          await onReload()
          await checkAgain()
        }}
        onBack={(isForActivity) => {
          setForActivity(isForActivity)
          goBackTo({ at: 'replace', company, id: document.id, ...ids, step: 'answer', wasLost })
        }}
      />
    )
  }
  return (
    <AnswerPage
      ids={ids}
      wrong={wrong}
      answers={answers}
      onAnswer={(it) => setAnswers((old) => ({ ...old, ...it }))}
      check={check}
      notes={notes}
      reason={reasonOf(answers, t.replace.reasons)}
      top={(checked.body?.check.problems ?? []).filter((it) => placeOf(it) === 'top')}
      missing={missing}
      onSeries={reload}
      failure={failure}
      onRetry={() => void checkAgain()}
      wasLost={wasLost}
      isComplete={isComplete}
      startsForActivity={isForActivity}
      onReview={() => {
        setForActivity(false)
        goTo('review')
      }}
    />
  )
}
