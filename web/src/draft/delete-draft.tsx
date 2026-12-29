// SPDX-License-Identifier: AGPL-3.0-or-later
import { useEffect, useRef, useState } from 'react'
import { useOpen, usePlaceOf } from '../company/place.tsx'
import * as requests from '../contract/requests.ts'
import { Button } from '../parts/button.tsx'
import { Refused, type Refusal } from '../parts/problem.tsx'
import { say } from '../parts/say.tsx'
import { useTurn } from '../parts/turn.ts'
import { go } from '../route.ts'
import { t } from '../texts/index.ts'
import type { OpenDraft } from './open.ts'

/** It can't be undone, so it asks first, in the same place. */
export function DeleteDraft({ draft }: { draft: OpenDraft }) {
  const { company, ask, shelf } = usePlaceOf()
  const { revision } = useOpen(draft)
  const [asks, setAsks] = useState(false)
  const turn = useTurn()
  const [refusal, setRefusal] = useState<Refusal | null>(null)
  /** Someone else changed it after the person asked, so they see it before they decide. */
  const [hasChanged, setChanged] = useState(false)
  const sure = useRef<HTMLParagraphElement>(null)
  useEffect(() => {
    if (asks) sure.current?.focus()
  }, [asks, hasChanged])
  if (revision === null) return null
  const remove = async () => {
    setRefusal(null)
    setChanged(false)
    const still = turn.begin()
    // What is being saved now would come back with another revision.
    await draft.saver.flush()
    const answer = await ask((entry) => requests.deleteDraft(entry, company, draft.id, draft.state.revision ?? revision))
    if (!answer.ok && answer.problem?.code === 'changed_meanwhile') {
      await draft.saver.refresh()
      return setChanged(true)
    }
    if (!answer.ok) {
      setAsks(false)
      return setRefusal(answer)
    }
    shelf.drop(draft.id)
    still(() => {
      go({ at: 'company', company }, 'replace')
      say(t.draft.deleted)
    })
  }
  return (
    <div className="delete">
      {refusal && <Refused {...refusal} onRetry={() => void remove()} />}
      {asks ? (
        <>
          <p ref={sure} tabIndex={-1}>
            {hasChanged ? t.draft.deleteChanged : t.draft.deleteSure}
          </p>
          <Button look="danger" onClick={() => void remove()}>
            {t.draft.deleteYes}
          </Button>
          <Button
            onClick={() => {
              setAsks(false)
              setChanged(false)
            }}
          >
            {t.draft.deleteNo}
          </Button>
        </>
      ) : (
        <Button look="link" onClick={() => setAsks(true)}>
          {t.draft.delete}
        </Button>
      )}
    </div>
  )
}
