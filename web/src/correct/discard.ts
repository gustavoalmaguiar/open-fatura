// SPDX-License-Identifier: AGPL-3.0-or-later
import type { Place } from '../company/place.tsx'
import * as requests from '../contract/requests.ts'
import type { Refusal } from '../parts/problem.tsx'

type Gone = { is: 'gone' } | { is: 'issued' } | { is: 'refused'; refusal: Refusal }

/** Deletes the draft of a note, whatever its revision. Once it's deleted nothing can issue it any more. */
export async function discardNote({ ask, company }: Pick<Place, 'ask' | 'company'>, draft: string): Promise<Gone> {
  const there = await ask((entry) => requests.getDraft(entry, company, draft))
  const answer = there.ok ? await ask((entry) => requests.deleteDraft(entry, company, draft, there.body.revision)) : there
  if (answer.ok) return { is: 'gone' }
  const code = answer.problem?.code
  if (code === 'draft_deleted' || code === 'not_found') return { is: 'gone' }
  return code === 'draft_issued' ? { is: 'issued' } : { is: 'refused', refusal: answer }
}
