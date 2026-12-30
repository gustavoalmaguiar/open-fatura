// SPDX-License-Identifier: AGPL-3.0-or-later
// What a page says of something that can't be undone, from when someone asks for it: an invoice, a note, a cancellation or a receipt.
// Until the server says what came of it, nobody knows if it was done, and whoever reads that it wasn't does it again in another way.
// So whatever speaks of the result goes through here. A refusal of a request only speaks of that one, and never of one before it whose
// answer got lost, so what the server wrote isn't shown: only what helps to go on, in words of the screens.
import { useEffect, useRef, useState, type ReactNode } from 'react'
import { PATIENCE } from '../call.ts'
import { usePlaceOf } from '../company/place.tsx'
import { getDocument } from '../contract/requests.ts'
import type * as requests from '../contract/requests.ts'
import type { Code } from '../contract/types.ts'
import { Button } from '../parts/button.tsx'
import { Contact, ContactFor } from '../parts/contact.tsx'
import { Link } from '../parts/link.tsx'
import { MayBeOut } from '../parts/may-be-out.tsx'
import { Notice, problemText, Support, type Refusal } from '../parts/problem.tsx'
import { say } from '../parts/say.tsx'
import { useTurn } from '../parts/turn.ts'
import { go } from '../route.ts'
import { t } from '../texts/index.ts'
import type { AskedCode, CodeOf, Outcome } from './issuing.ts'

/**
 * After each refusal, whether pressing the same button again is all that there is to do. If not, someone has to do something else
 * first, and until then nobody is told that it will go out.
 */
const isEnough = {
  try_again: true,
  internal_error: true,
  signing_unavailable: true,
  signed_out: true,
  must_change_password: true,
  other_entry: true,
  needs_confirmation: true,
  draft_changed: true,
  receipt_changed: true,
  already_issued: true,
  already_replaced: false,
  replacement_changed: true,
  company_unavailable: false,
  second_copy_stopped: false,
  company_stopped: false,
  key_reused: false,
  key_not_proved: false,
  no_producer: false,
  not_allowed: false,
  not_found: false,
  series_closed: false,
  series_before_certificate: false,
  draft_deleted: false,
  invalid_draft: false,
  invalid_receipt: false,
  invalid_replacement: false,
  invalid_fields: false,
  invalid_request: false,
  other_site: false,
  too_large: false,
} satisfies Record<AskedCode, boolean>

export type Unknown = Extract<Outcome, { is: 'unknown' }>

type Props = {
  /** From when they press the button until there is an answer. */
  isGoing: boolean
  /** The answer got lost. */
  unknown: Unknown | null
  /** What to do to know it, at once or after someone solves what the last refusal was about. */
  how: (isLater: boolean) => string
  /** The same, if the page is outdated. */
  reload?: string
  /** What was known before they asked, such as a refusal. It's of another request, and from then on it can be false. */
  children?: ReactNode
}

/** The same, for what was said somewhere else on the page. */
export const OnceKnown = ({ isGoing, unknown, children }: Omit<Props, 'how' | 'reload'>) => (isGoing || unknown ? null : children)

export function Doubt({ isGoing, unknown, how, reload = t.review.unknownOutdated, children }: Props) {
  if (!unknown) return <OnceKnown {...{ isGoing, unknown }}>{children}</OnceKnown>
  const { problem, outdated, isUnavailable } = unknown
  const lastTry = isUnavailable ? t.review.unknownUnavailable : problem ? (t.review.lastTry as Partial<Record<Code, string>>)[problem.code] : t.review.noAnswer
  const isLater = isUnavailable === true || (problem !== null && !((isEnough as Partial<Record<Code, boolean>>)[problem.code] ?? true))
  return (
    <Notice isUrgent>
      {/* The title says what nobody knows. Here goes why, and then what to do. */}
      {!outdated && lastTry && <p>{lastTry}</p>}
      <p>{outdated ? reload : how(isLater)}</p>
      {problem?.support_id && <Support id={problem.support_id} />}
      {isUnavailable ? <Contact /> : <ContactFor refusal={problem} />}
      {outdated && (
        <p className="actions">
          <Button onClick={() => location.reload()}>{t.common.reload}</Button>
        </p>
      )}
    </Notice>
  )
}

/**
 * Why there is no button, once the company stopped. What it says also tells where else to issue, so whoever may already have
 * issued this one first reads that they have to look, and where. Everything can still be read there.
 */
export function Stopped({ mayBeOut, what, see }: { mayBeOut: boolean; what: 'invoice' | 'note' | 'both' | 'receipt'; see: { to: string; label: string } | { draft: string } }) {
  // Nobody makes a note or a receipt of these anywhere else.
  const isOnlyHere = what === 'note' || what === 'receipt'
  if (!mayBeOut) {
    return (
      <>
        <p className="error">{isOnlyHere ? t.company.stoppedOnly : t.company.stoppedText}</p>
        <Contact />
      </>
    )
  }
  return (
    <Notice isUrgent title={t.review.stoppedBut[what]}>
      {'draft' in see ? (
        <AskIfOut id={see.draft} />
      ) : (
        <p>
          <Link className="link" to={see.to}>
            {see.label}
          </Link>
        </p>
      )}
      {'to' in see && <p>{t.review.stoppedBut.look}</p>}
      {!isOnlyHere && <p>{'draft' in see ? t.review.stoppedBut.thenAsked : t.review.stoppedBut.then}</p>}
      <p>{t.company.stoppedOnly}</p>
      <Contact />
    </Notice>
  )
}

/** The list doesn't have it if it didn't go out, so this asks for it. It can go out later, so whoever hears that it didn't asks again. */
function AskIfOut({ id }: { id: string }) {
  const { company, ask, details, shelf } = usePlaceOf()
  const [isAsking, setAsking] = useState(false)
  const [said, setSaid] = useState<string | null>(null)
  const [failure, setFailure] = useState<Refusal | null>(null)
  const turn = useTurn()
  const look = async () => {
    if (isAsking) return
    setAsking(true)
    setFailure(null)
    // Of when it was asked: with a slow answer it could have gone out in the meantime.
    const hour = t.hour(Date.now() / 1000, details.time_zone)
    const still = turn.begin()
    const answer = await ask((entry) => getDocument(entry, company, id))
    if (answer.ok) {
      return void still(() => {
        shelf.drop(id)
        shelf.arrival = { id, how: 'already_issued' }
        go({ at: 'document', company, id }, 'replace')
      })
    }
    setAsking(false)
    if (answer.problem?.code !== 'not_found') return setFailure(answer)
    setSaid(t.review.stoppedBut.notYet(hour))
  }
  return (
    <>
      <p className="actions">
        <Button working={isAsking && t.review.stoppedBut.asking} onClick={() => void look()}>
          {t.review.stoppedBut.ask}
        </Button>
      </p>
      {failure ? <p className="error">{problemText(failure)}</p> : <p role="status">{said ?? t.review.stoppedBut.askLater}</p>}
    </>
  )
}

type Reading = CodeOf<typeof requests.getDraft> | CodeOf<typeof requests.checkDraft>
/** A new refusal of these doesn't compile without a sentence. One that was issued goes to its document. */
const whyUnread: Record<Exclude<Reading, 'draft_issued'>, string> = t.review.lastTry

/**
 * A draft that couldn't be read. The page doesn't know if someone asked to issue it, so it says what matters if they did. The refusal
 * is of reading it, and the words of the server would be taken for the ones of what they asked before.
 */
export function Unreadable({ failure: { problem, outdated }, onRetry }: { failure: Refusal; onRetry: () => void }) {
  const isOld = outdated === true || problem?.code === 'invalid_request'
  return (
    <Notice look="bad" title={t.draft.unread.title} isUrgent>
      <MayBeOut />
      <p>{isOld ? whyUnread.invalid_request : problem ? (whyUnread as Partial<Record<Code, string>>)[problem.code] : t.review.noAnswer}</p>
      {problem?.support_id && <Support id={problem.support_id} />}
      <ContactFor refusal={problem} />
      <p className="actions">
        <Button onClick={isOld ? () => location.reload() : onRetry}>{isOld ? t.common.reload : t.common.retry}</Button>
      </p>
    </Notice>
  )
}

/** Between looking and looking again. Nobody waits for it, so there is no hurry. */
const PAUSE = 5_000

/**
 * The address says that someone asked, and this page doesn't know what came of it: it was loaded again, or it's of someone else. The
 * request can still be on its way, so it looks by itself for as long as one can take, and then says what happens to whoever asks.
 */
export function Tried({ find, onFound, text }: { find: () => Promise<{ ok: boolean }>; onFound: () => void; text: (isOver: boolean) => string }) {
  const [isOver, setOver] = useState(false)
  const turn = useTurn()
  const latest = useRef({ find, onFound, text })
  latest.current = { find, onFound, text }
  useEffect(() => {
    const still = turn.begin()
    const end = Date.now() + PATIENCE
    let timer = setTimeout(look, PAUSE)
    async function look() {
      const { ok } = await latest.current.find()
      if (ok) {
        return void still(() => {
          latest.current.onFound()
          say(t.review.cameOut)
        })
      }
      if (!still()) return
      if (Date.now() >= end) {
        // Nobody is at this sentence when it changes.
        say(latest.current.text(true))
        return setOver(true)
      }
      timer = setTimeout(look, PAUSE)
    }
    return () => {
      clearTimeout(timer)
      turn.end()
    }
  }, [turn])
  return (
    <Notice>
      <p>{text(isOver)}</p>
    </Notice>
  )
}
