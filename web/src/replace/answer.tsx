// SPDX-License-Identifier: AGPL-3.0-or-later
// Who the right customer is, and what the notes before were. Nothing goes out from this page.
import { useEffect, useState } from 'react'
import { usePlaceOf } from '../company/place.tsx'
import * as requests from '../contract/requests.ts'
import type { EarlierNote, FieldProblem, ReplacementCheck } from '../contract/types.ts'
import { Reason } from '../correct/reason.tsx'
import { withCents } from '../numbers.ts'
import { CustomerPart, type Waits } from '../draft/customer.tsx'
import { Tried } from '../draft/doubt.tsx'
import { Button } from '../parts/button.tsx'
import { Contact } from '../parts/contact.tsx'
import { Radios } from '../parts/field.tsx'
import { Link } from '../parts/link.tsx'
import { Notice, Refused, type Refusal } from '../parts/problem.tsx'
import { Title } from '../parts/title.tsx'
import { Receipts } from '../receive/receipts.tsx'
import { addressOf, go, goBackTo } from '../route.ts'
import { t } from '../texts/index.ts'
import { asksIfTheyCameBack, isAnswered, placeOf, type Answers, type NoteWas } from './content.ts'
import type { Wrong } from './replace.tsx'

type Props = {
  ids: { invoice: string; note: string }
  wrong: Wrong
  answers: Answers
  onAnswer: (it: Partial<Answers>) => void
  /** Of what is written now. */
  check: ReplacementCheck | null
  notes: EarlierNote[]
  reason: string
  /** What nothing in this page can solve. */
  top: FieldProblem[]
  /** The kind of series that there is none of. */
  missing: 'FT' | 'NC' | null
  onSeries: () => void
  failure: Refusal | null
  onRetry: () => void
  /** The address says that someone tried and lost the answer. */
  wasLost: boolean
  isComplete: boolean
  startsForActivity: boolean
  onReview: () => void
}

export function AnswerPage({ ids, wrong, answers, onAnswer, check, notes, reason, top, missing, onSeries, failure, onRetry, wasLost, isComplete, startsForActivity, onReview }: Props) {
  const { company, login, ask } = usePlaceOf()
  const [search, setSearch] = useState<string | null>(null)
  const [isInForm, setInForm] = useState(false)
  /** They asked to review with the record open, or while it was still being saved. */
  const [wasInForm, setWasInForm] = useState(false)
  const [wasTried, setTried] = useState(false)
  const [waits, setWaits] = useState<Waits | null>(null)
  /** What they had searched for, without choosing anyone, when they asked to review it. */
  const [triedWith, setTriedWith] = useState<string | null>(null)
  const { document, receipts, last } = wrong
  const { id, document_number: number } = document
  const text = t.replace
  const problems = check?.problems ?? []
  const ofCustomer = problems.find((it) => placeOf(it) === 'customer')
  const isMissing = answers.customer.is === 'missing'
  const isSame = ofCustomer?.code === 'same_customer'
  const isHalf = search !== null && search === triedWith
  const customerError = wasInForm ? t.draft.openForm : isHalf ? (waits !== null ? t.draft.customer.waits[waits].why : search.trim() === '' ? t.problem.missing.customer : t.draft.customer.onlySearch(search.trim())) : isSame ? text.sameRecord : isMissing ? (wasTried ? t.common.choose : null) : (ofCustomer?.detail ?? null)
  const ofReason = problems.find((it) => placeOf(it) === 'reason')
  const back = () => goBackTo({ at: 'document', company, id })
  /** They pressed the button before the server said anything of what is written, and did nothing since then. */
  const [isWaiting, setWaiting] = useState(false)
  const isReady = isComplete && search === null && !isInForm
  useEffect(() => {
    if (isWaiting && isReady) onReview()
  }, [isWaiting, isReady])
  const review = () => {
    setTried(true)
    setTriedWith(search)
    if (isInForm) return setWasInForm(true)
    // What they go on doing in the search isn't a yes to the review.
    if (search !== null) return
    if (isReady) onReview()
    else setWaiting(check === null)
  }
  const answer = (it: Partial<Answers>) => {
    setWaiting(false)
    onAnswer(it)
  }
  const says = (note: string, it: Partial<NoteWas>) =>
    answer({ notes: { ...answers.notes, [note]: { ...(answers.notes[note] ?? { was: null, cameBack: null }), ...it } } })
  return (
    <main className="page narrow">
      <Title>{text.title}</Title>
      {wasLost && (
        <Tried
          find={() => ask((entry) => requests.getDocument(entry, company, ids.invoice))}
          onFound={() => go({ at: 'document', company, id: ids.invoice }, 'replace')}
          text={(isOver) => text.wasTried(login, isOver)}
        />
      )}
      <p>
        {last ? text.credited(last.document_number) : text.of}{' '}
        <Link className="link" to={addressOf({ at: 'document', company, id })}>
          {number}
        </Link>
      </p>
      {top.length > 0 || missing ? (
        <>
          {top.map((it) => (
            <Notice key={it.code} look="bad" title={text.cannot}>
              <p>{it.detail}</p>
              {it.code === 'receipts_stay' && receipts.length > 0 && <Receipts items={receipts} />}
            </Notice>
          ))}
          {missing && (
            <Notice look="bad" title={missing === 'NC' ? t.correct.noSeries('NC') : t.company.noSeries}>
              <p>{missing === 'NC' ? t.correct.noSeriesText : t.company.noSeriesText}</p>
              <Contact />
              <p className="actions">
                <Button onClick={onSeries}>{t.common.retry}</Button>
              </p>
            </Notice>
          )}
          <p className="actions">
            <Button onClick={back}>{t.correct.toDocument}</Button>
          </p>
        </>
      ) : (
        // Not a form: the record of a customer is one, and it opens inside.
        <div className="correct">
          <Notice look="plain">
            <p>{text.onlyCustomer}</p>
            <p>{text.otherVat}</p>
          </Notice>
          <Radios
            label={text.isSame}
            value={answers.isSamePerson}
            options={(['yes', 'no'] as const).map((value) => ({ value, label: text.same[value] }))}
            onChange={(isSamePerson) => answer({ isSamePerson })}
            hint={answers.isSamePerson === 'yes' ? text.fixRecord : undefined}
            error={wasTried && answers.isSamePerson === null ? t.common.chooseOne : null}
          />
          {answers.isSamePerson !== null && (
            <div className="panel">
              <CustomerPart
                label={text.who[answers.isSamePerson]}
                customer={answers.customer}
                onChoose={(customer) => {
                  answer({ customer })
                  setSearch(null)
                }}
                onChange={(customer) => answer({ customer: { is: 'record', customer } })}
                search={search}
                onSearch={setSearch}
                error={customerError}
                startsForActivity={startsForActivity}
                onWait={setWaits}
                onForm={(isOpen) => {
                  setInForm(isOpen)
                  setWasInForm(false)
                }}
              >
                {null}
              </CustomerPart>
            </div>
          )}
          {notes.map((it) => (
            <Earlier key={it.id} note={it} was={answers.notes[it.id]} onSay={(said) => says(it.id, said)} wasTried={wasTried} />
          ))}
          {!last && answers.isSamePerson !== null && (
            <Reason
              value={reason}
              onChange={(it) => answer({ reason: it })}
              suggestions={[text.reasons.other, text.reasons.same]}
              hint={text.reasonHint}
              error={ofReason?.detail ?? (wasTried && reason.trim() === '' ? t.correct.noReason : null)}
            />
          )}
          {failure && <Refused {...failure} onRetry={onRetry} />}
          <p className="actions">
            <Button onClick={back}>{t.common.back}</Button>
            <Button look="main" onClick={review} working={isWaiting && check === null && !failure && t.common.loading}>
              {text.review}
            </Button>
          </p>
        </div>
      )}
    </main>
  )
}

type EarlierProps = { note: EarlierNote; was: NoteWas | undefined; onSay: (it: Partial<NoteWas>) => void; wasTried: boolean }

/** The program doesn't know what it was for, and nobody answers for them. */
function Earlier({ note, was, onSay, wasTried }: EarlierProps) {
  const text = t.replace.earlier
  const isMissing = wasTried && !isAnswered(note, was)
  return (
    <>
      <Radios
        label={text.label(note.document_number, note.gross)}
        hint={text.about(note.date, note.reason)}
        value={was?.was ?? null}
        options={(['real', 'undone'] as const).map((value) => ({ value, label: text[value] }))}
        onChange={(it) => onSay({ was: it, cameBack: null })}
        error={isMissing && !was?.was ? t.common.chooseOne : null}
      />
      {asksIfTheyCameBack(note, was) && (
        <Radios
          label={text.cameBack(note.returned.map((it) => text.units(withCents(it.quantity, 0), it.unit, it.description)))}
          value={was?.cameBack ?? null}
          options={(['no', 'yes'] as const).map((value) => ({ value, label: text.came[value] }))}
          onChange={(it) => onSay({ cameBack: it })}
          hint={was?.cameBack === 'yes' ? text.thenItCounts : undefined}
          error={isMissing && !was?.cameBack ? t.common.chooseOne : null}
        />
      )}
    </>
  )
}
