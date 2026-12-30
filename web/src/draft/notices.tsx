// SPDX-License-Identifier: AGPL-3.0-or-later
// What stands above an invoice that is being written: what keeps it from being saved, what someone else changed, and
// what is missing.
import { usePlaceOf } from '../company/place.tsx'
import { Button } from '../parts/button.tsx'
import { ContactFor } from '../parts/contact.tsx'
import { Notice, Refused, type Refusal } from '../parts/problem.tsx'
import { t } from '../texts/index.ts'
import { Conflict, whoChanged } from './conflict.tsx'
import { Stopped } from './doubt.tsx'
import { at, type Found } from './found.ts'
import type { OpenDraft, OpenState } from './open.ts'

/** The title of the list of what is missing, to go there. */
export const ERRORS = 'errors-title'

type Props = {
  draft: OpenDraft
  state: OpenState
  refusal: Refusal | null
  cannotReview: boolean
  shown: readonly Found[]
  onReview: () => void
  onGo: (id: string) => void
}

export function Notices({ draft, state, refusal, cannotReview, shown, onReview, onGo }: Props) {
  const { userCode, details } = usePlaceOf()
  const { written, saving, isCurrent, wasTried, mayBeOut } = state
  const isStopped = mayBeOut && (details.stopped || (state.checked?.check.problems ?? []).some((it) => it.code === 'company_stopped'))
  return (
    <>
      {isStopped && (
        <div id={at.stopped} tabIndex={-1}>
          <Stopped mayBeOut what="invoice" see={{ draft: draft.id }} />
        </div>
      )}
      {state.wasLost && !isStopped && (
        <Notice title={t.review.unknown}>
          <p>{t.review.unknownInDraft}</p>
        </Notice>
      )}
      {saving.is === 'waiting' && (
        <Notice look="bad">
          <p>{t.draft.waiting(saving.problem?.code ?? null)}</p>
          <ContactFor refusal={saving.problem} />
          <p className="actions">
            <Button onClick={() => void draft.saver.retry()}>{t.common.retry}</Button>
          </p>
        </Notice>
      )}
      {saving.is === 'outdated' && <Refused problem={null} outdated />}
      {saving.is === 'refused' && saving.problem.code !== 'invalid_fields' && (
        <Refused problem={saving.problem} onRetry={() => void draft.saver.retry()} />
      )}
      {saving.is === 'conflict' && (
        <div id={at.conflict} tabIndex={-1}>
          <Conflict key={saving.theirs.revision} written={written} theirs={saving.theirs} fields={saving.fields} onChoose={(it) => void draft.saver.choose(it)} />
        </div>
      )}
      {state.joinedFrom && saving.is !== 'conflict' && (
        <Notice look="plain">
          <p role="status">{t.draft.joined(whoChanged(state.joinedFrom.draft, userCode), state.joinedFrom.fields, state.asksReceived)}</p>
          <Button look="link" onClick={() => draft.dismissJoined()}>
            {t.draft.dismiss}
          </Button>
        </Notice>
      )}
      {refusal && <Refused {...refusal} />}
      {cannotReview && saving.is === 'saved' && !isCurrent && (
        <Refused problem={null} onRetry={onReview} />
      )}
      {wasTried && shown.length > 1 && (
        <div className="notice bad">
          <h2 id={ERRORS} tabIndex={-1}>
            {t.draft.missing(shown.length)}
          </h2>
          <ul>
            {shown.map((it) => (
              <li key={it.at + it.text}>
                <Button look="link" onClick={() => onGo(it.at)}>
                  {it.text}
                </Button>
              </li>
            ))}
          </ul>
        </div>
      )}
    </>
  )
}
