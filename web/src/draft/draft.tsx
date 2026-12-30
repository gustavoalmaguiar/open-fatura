// SPDX-License-Identifier: AGPL-3.0-or-later
// Opens the draft of the address, to write it, to review it, or only to read it.
import { useCallback, useEffect, useState, type ComponentProps } from 'react'
import { saysStopped, useAskIfOpen, useOpen, usePlaceOf } from '../company/place.tsx'
import { Attempted, useAttempt } from '../correct/attempted.tsx'
import { NoteScreen } from '../correct/note.tsx'
import { readKnown, type Known } from '../correct/notes.tsx'
import * as requests from '../contract/requests.ts'
import type { Draft, DraftCheck } from '../contract/types.ts'
import { ofDraft, Paper } from '../document/paper.tsx'
import { Button } from '../parts/button.tsx'
import { Copy } from '../parts/copy.tsx'
import { useLoaded } from '../parts/loaded.ts'
import { Notice, type Refusal } from '../parts/problem.tsx'
import { Loading, Title } from '../parts/title.tsx'
import { useTurn } from '../parts/turn.ts'
import { whoIs } from '../parts/who.ts'
import { go } from '../route.ts'
import { t } from '../texts/index.ts'
import { emptyDraft } from './content.ts'
import { customerDetails } from './customer.tsx'
import { Doubt, Unreadable } from './doubt.tsx'
import { Editor } from './editor.tsx'
import { draftText } from './line-text.ts'
import type { OpenDraft } from './open.ts'
import { Review } from './review.tsx'
import type { AnyAnswer } from './saver.ts'

type Opened =
  | { is: 'open'; draft: OpenDraft }
  /** A note, or an invoice for someone who can only read. */
  | { is: 'read'; draft: Draft; check: DraftCheck | null; note: { known: Known; kind: 'NC' | 'ND' } | null }
  | { is: 'issued' }
  | { is: 'gone'; code: 'draft_deleted' | 'not_found' }

type Props = { id: string; step: 'write' | 'review'; isNew: boolean; wasLost: boolean }

export function DraftScreen({ id, step, isNew, wasLost }: Props) {
  const { company, ask, shelf, series, canWrite } = usePlaceOf()
  const [loaded, reload] = useLoaded<Opened>(`draft ${id}`, async (): Promise<AnyAnswer<Opened>> => {
    const known = shelf.get(id)
    if (known) return { ok: true, body: { is: 'open', draft: known } }
    const answer = await ask((entry) => requests.getDraft(entry, company, id))
    if (answer.ok) {
      const draft = answer.body
      if (canWrite && draft.corrects === null) {
        const open = shelf.put(id, draft)
        if (wasLost) open.setAskedBefore()
        return { ok: true, body: { is: 'open', draft: open } }
      }
      const check = await ask((entry) => requests.checkDraft(entry, company, id))
      if (!canWrite || !draft.corrects) return { ok: true, body: { is: 'read', draft, check: check.ok ? check.body : null, note: null } }
      if (!check.ok) return check
      // After the check, whose fingerprint has the notes of the invoice: one that comes in between can't be missed.
      const [known, all] = await Promise.all([readKnown({ ask, company }, draft.corrects.id), ask((entry) => requests.listSeries(entry, company))])
      if (!known.ok) return known
      if (!all.ok) return all
      // Read now, because the page can be older than the series. Without it nobody knows what this is, and nothing goes out.
      const kind = all.body.items.find((it) => it.id === draft.series_id)?.kind
      if (kind !== 'NC' && kind !== 'ND') return { ok: false, problem: null, outdated: false }
      const note = { known: known.body, kind }
      // What shows is never older than what would be issued.
      if (check.body.fingerprint !== draft.fingerprint) {
        const again = await ask((entry) => requests.getDraft(entry, company, id))
        if (!again.ok) return again
        return { ok: true, body: { is: 'read', draft: again.body, check: check.body, note } }
      }
      return { ok: true, body: { is: 'read', draft, check: check.body, note } }
    }
    const code = answer.problem?.code
    if (code === 'draft_issued') return { ok: true, body: { is: 'issued' } }
    const [first] = series
    if (code === 'not_found' && isNew && canWrite && first) {
      return { ok: true, body: { is: 'open', draft: shelf.put(id, emptyDraft(first.id)) } }
    }
    if (code === 'draft_deleted' || code === 'not_found') return { ok: true, body: { is: 'gone', code } }
    return answer
  })
  const { body } = loaded
  if (loaded.is === 'failed') {
    return (
      <main className="page">
        <Title>{t.draft.unread.page}</Title>
        <Unreadable failure={loaded.refusal} onRetry={reload} />
      </main>
    )
  }
  if (!body) {
    return (
      <main className="page">
        <Loading>
          <div className="heading" />
          <div className="panel skeleton tall" />
        </Loading>
      </main>
    )
  }
  if (body.is === 'issued') return <AlreadyIssued id={id} />
  if (body.is === 'gone') return <Gone code={body.code} />
  if (body.is === 'read') {
    if (!body.check || !body.note) return <ReadOnly draft={body.draft} check={body.check} />
    return <NoteHere draft={body.draft} check={body.check} {...body.note} wasLost={wasLost} onReload={reload} />
  }
  return <Opened draft={body.draft} step={step} isNew={isNew} wasLost={wasLost} />
}

/**
 * A note, or what someone asked about its invoice and still has no answer. Only this same note can be asked for again, and
 * never while it's on its way.
 */
function NoteHere(props: ComponentProps<typeof NoteScreen>) {
  const { shelf } = usePlaceOf()
  const { id, corrects } = props.draft
  const attempt = useAttempt(corrects?.id ?? id)
  const isThis = attempt?.what.is === 'note' && attempt.what.draft === id
  const isRefused = isThis && attempt.state === 'nothing'
  useEffect(() => {
    if (isRefused && corrects) shelf.setAttempt(corrects.id, null)
  }, [isRefused, corrects, shelf])
  if (!attempt || !corrects || isRefused || (isThis && attempt.state === 'unknown')) return <NoteScreen {...props} />
  return <Attempted id={corrects.id} number={corrects.document_number} attempt={attempt} onReload={props.onReload} />
}

function Opened({ draft, step, isNew, wasLost }: Omit<Props, 'id'> & { draft: OpenDraft }) {
  const { company, details, paidSeries } = usePlaceOf()
  const { written, saving, revision, isAsking, isIssued, hasAsker, wasLost: isUnsure, wasLooked, wasAskedBefore, mayBeOut, checked } = useOpen(draft)
  const exists = revision !== null

  // Once it's saved, the address stops saying that it's new.
  useEffect(() => {
    if (isNew && exists) go({ at: 'draft', company, id: draft.id, isNew: false }, 'replace')
  }, [isNew, exists, company, draft.id])
  // Whoever loads the page again finds the same doubt, until the server says that it went out or what is saved is another thing. The
  // review does it by itself, before it asks.
  useEffect(() => {
    // Once it's out, they are on the way to its page, and this would bring them back.
    if (step === 'write' && !isNew && !isIssued && wasLost !== mayBeOut) go({ at: 'draft', company, id: draft.id, isNew: false, wasLost: mayBeOut }, 'replace')
  }, [step, isNew, isIssued, wasLost, mayBeOut, company, draft.id])
  const asksHow = paidSeries.length > 0 || written.received !== null
  // As a text, because the list is another one each time that the company is read.
  const paid = paidSeries.map((it) => it.id).join()
  useEffect(() => draft.asksHow(asksHow, paid === '' ? [] : paid.split(',')), [draft, asksHow, paid])
  // What it said while the company was stopped isn't true once it's open again.
  useEffect(() => {
    if (!details.stopped && saysStopped(draft.state.checked?.check)) draft.recordChanged()
  }, [details, draft])
  useAskIfOpen(saysStopped(checked?.check))
  // Someone else may have changed it while this was in the back, or issued it while it was being reviewed.
  useEffect(() => {
    const look = () => {
      if (document.visibilityState === 'visible') void draft.saver.refresh()
    }
    look()
    document.addEventListener('visibilitychange', look)
    return () => document.removeEventListener('visibilitychange', look)
  }, [draft, step])

  const code = saving.is === 'refused' ? saving.problem.code : null
  // It went out while they were writing, from another tab or from someone else. Whoever is issuing it hears that from the screen where they
  // asked: a reading can know it before the answer comes, and would say that it was already issued.
  if ((code === 'draft_issued' || isIssued) && !hasAsker) {
    return draft.hasUnsaved || draft.loose.length > 0 ? <WentOut draft={draft} /> : <AlreadyIssued id={draft.id} />
  }
  if (code === 'draft_deleted' || code === 'not_found') return <Gone code={code} draft={draft} />
  // Nobody writes nor asks again before knowing of the one that is on its way. The screen that asked says it by itself.
  if ((isAsking && !hasAsker) || (step === 'write' && ((isUnsure && !wasLooked) || wasAskedBefore))) return <Unsure draft={draft} isAsking={isAsking} isMine={isAsking || isUnsure} />
  // A draft that was never saved has nothing to review.
  return step === 'review' && exists ? <Review key={draft.id} draft={draft} wasLost={wasLost} /> : <Editor key={draft.id} draft={draft} />
}

function AlreadyIssued({ id }: { id: string }) {
  const { company, shelf } = usePlaceOf()
  useEffect(() => {
    shelf.drop(id)
    shelf.arrival = { id, how: 'already_issued' }
    go({ at: 'document', company, id }, 'replace')
  }, [company, id, shelf])
  return null
}

/**
 * Someone asked to issue it, left, and came back to write in it. The invoice may be out, as it was when they reviewed it, so
 * they see that first. Without an answer nobody writes here: it could be lost with the draft.
 */
function Unsure({ draft, isAsking, isMine }: { draft: OpenDraft; isAsking: boolean; /** It was asked from this page. */ isMine: boolean }) {
  const { company, ask, shelf } = usePlaceOf()
  const { id } = draft
  const [failure, setFailure] = useState<Refusal | null>(null)
  const turn = useTurn()
  const text = t.draft.unsure
  const look = useCallback(async () => {
    setFailure(null)
    const still = turn.begin()
    const answer = await ask((entry) => requests.getDocument(entry, company, id))
    // Whoever comes back to this screen makes it look again.
    if (answer.ok) {
      return void still(() => {
        shelf.drop(id)
        shelf.arrival = { id, how: 'already_issued' }
        go({ at: 'document', company, id }, 'replace')
      })
    }
    if (answer.problem?.code === 'not_found') return draft.setLooked()
    setFailure(answer)
  }, [ask, company, draft, id, shelf, turn])
  useEffect(() => {
    if (!isAsking) void look()
  }, [isAsking, look])
  return (
    <main className="page narrow">
      <Title key={failure ? 'failed' : 'looking'}>{failure ? t.review.unknown : text.title}</Title>
      {!failure && <p role="status">{isAsking ? text.asking : text.looking(isMine)}</p>}
      <Doubt isGoing={!failure} unknown={failure && { is: 'unknown', problem: failure.problem, outdated: failure.outdated ?? false }} how={() => text.failed(isMine)} />
      <p className="actions">
        <Button onClick={() => go({ at: 'company', company })}>{t.draft.gone.toList}</Button>
        {failure && (
          <Button look="main" onClick={() => void look()}>
            {t.common.retry}
          </Button>
        )}
      </p>
    </main>
  )
}

/** What was written after the invoice went out isn't in it, and there is nowhere to save it. */
function WentOut({ draft }: { draft: OpenDraft }) {
  const { company, ask, shelf, userCode } = usePlaceOf()
  const { id } = draft
  const [written] = useState(() => [draftText(draft.state.written), ...draft.loose].join('\n'))
  const [loaded] = useLoaded(`went out ${id}`, () => ask((entry) => requests.getDocument(entry, company, id)))
  const by = loaded.body?.user_code
  const text = t.draft.wentOut
  const how = loaded.is === 'loading' ? null : !by ? text.somehow : by !== userCode ? text.byOther(by) : draft.wasSent ? text.byYou : text.elsewhere
  return (
    <main className="page narrow">
      <Title>{text.title}</Title>
      <p>
        {how} {text.text}
      </p>
      <section className="panel empty" aria-label={text.written}>
        <p className="written">{written}</p>
      </section>
      <p className="actions">
        <Copy text={written} />
        <Button
          look="main"
          onClick={() => {
            shelf.drop(id)
            shelf.arrival = { id, how: 'already_issued' }
            go({ at: 'document', company, id }, 'replace')
          }}
        >
          {text.see}
        </Button>
      </p>
    </main>
  )
}

/** `draft` is there if someone was writing it, and then it can go on in another one. */
function Gone({ code, draft }: { code: 'draft_deleted' | 'not_found'; draft?: OpenDraft }) {
  const { company, shelf } = usePlaceOf()
  const { gone } = t.draft
  const written = draft?.state.written
  const canGoOn = written !== undefined && (written.lines.length > 0 || written.customer.is !== 'missing')
  const goOn = () => {
    if (!written || !draft) return
    // A draft that was deleted can't be issued any more, so another one never makes two invoices.
    const id = crypto.randomUUID()
    shelf.drop(draft.id)
    shelf.put(id, emptyDraft(written.series_id)).write(written)
    go({ at: 'draft', company, id, isNew: true }, 'replace')
  }
  return (
    <main className="page narrow">
      <Title>{gone[code].title}</Title>
      <p>{code === 'not_found' ? gone.not_found.text : canGoOn ? gone.draft_deleted.text : gone.draft_deleted.textOnly}</p>
      <p className="actions">
        <Button
          onClick={() => {
            if (draft) shelf.drop(draft.id)
            go({ at: 'company', company }, 'replace')
          }}
        >
          {gone.toList}
        </Button>
        {canGoOn && code === 'draft_deleted' && (
          <Button look="main" onClick={goOn}>
            {gone.draft_deleted.action}
          </Button>
        )}
      </p>
    </main>
  )
}

function ReadOnly({ draft, check }: { draft: Draft; check: DraftCheck | null }) {
  const { company } = usePlaceOf()
  const text = t.draft.readOnly
  const { customer } = draft
  const day = check?.date ?? draft.date ?? draft.today
  return (
    <main className="page narrow">
      <Title>{draft.corrects ? text.noteTitle : text.title}</Title>
      <Notice look="plain">
        <p>{text.reader}</p>
      </Notice>
      {day && (
        <Paper
          label={t.review.label}
          name={customer ? whoIs(customer) : draft.customer_missing ? t.company.noCustomer : t.draft.customer.final}
          details={customer ? customerDetails(customer) : null}
          lines={draft.lines.map((it, index) => ofDraft(it, check?.lines[index] ?? null))}
          totals={check?.totals ?? null}
          day={day}
          {...(draft.date === null && { dayNote: t.review.wasDate })}
        />
      )}
      <p className="actions">
        <Button onClick={() => go({ at: 'company', company })}>{t.draft.gone.toList}</Button>
      </p>
    </main>
  )
}
