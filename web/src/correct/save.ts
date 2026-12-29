// SPDX-License-Identifier: AGPL-3.0-or-later
// Saves the draft of a note and goes to its review, unless someone corrected the same invoice in the meantime.
import { useRef, useState } from 'react'
import { usePlaceOf } from '../company/place.tsx'
import type { Shelf } from '../company/shelf.ts'
import * as requests from '../contract/requests.ts'
import type { SavedDraft, SaveNote } from '../contract/types.ts'
import type { AnyAnswer } from '../draft/saver.ts'
import type { Refusal } from '../parts/problem.tsx'
import { useTurn, type Still } from '../parts/turn.ts'
import { go, wasWriting, writes, type Why } from '../route.ts'
import { readKnown, type Known } from './notes.tsx'

type Stopped = { is: 'refused'; refusal: Refusal } | { is: 'changed'; known: Known }

/** The one that this same answer left among the drafts. */
const pending = ({ noteOf }: Shelf, invoice: string, why: Why) => {
  const note = noteOf.get(invoice)
  return note?.why === why ? note.draft : null
}

/** `save` gives what stopped it. With `null` the person is already in the review, went somewhere else, or is changing the form. */
export function useSaveNote(invoice: string, why: Why) {
  const { company, ask, shelf } = usePlaceOf()
  const [isWorking, setWorking] = useState(false)
  /** The same one if the answer gets lost, or if they come back here, so that there is never another one ready to go out. */
  const draft = useRef(wasWriting() ?? pending(shelf, invoice, why) ?? crypto.randomUUID())
  /** Going to the review is only for whoever is still waiting for it. What they change meanwhile isn't in the draft yet. */
  const turn = useTurn('anything')
  /** Being on the screen is enough for the draft to be the one of this form. */
  const visit = useTurn()

  const write = async (content: SaveNote, isHere: Still): Promise<AnyAnswer<SavedDraft>> => {
    writes(draft.current)
    const put = (revision: number | null) => ask((entry) => requests.saveNote(entry, company, draft.current, revision, content))
    const answer = await put(null)
    const code = answer.ok ? null : answer.problem?.code
    if (code === 'changed_meanwhile') {
      // It's already there: the answer got lost, or they came back. Only this page knows the identifier.
      const there = await ask((entry) => requests.getDraft(entry, company, draft.current))
      return there.ok ? put(there.body.revision) : there
    }
    if ((code === 'draft_issued' || code === 'draft_deleted') && isHere()) {
      draft.current = crypto.randomUUID()
      writes(draft.current)
      return put(null)
    }
    return answer
  }

  /** `seen` is what the invoice had when the person said what is in the note. */
  const save = async (content: Pick<SaveNote, 'series_id' | 'reason' | 'correction'>, seen: Known): Promise<Stopped | null> => {
    if (isWorking) return null
    setWorking(true)
    const still = turn.begin()
    const isHere = visit.begin()
    const now = await readKnown({ ask, company }, invoice)
    if (!isHere()) return null
    const isSame = now.ok && JSON.stringify(now.body.correctable) === JSON.stringify(seen.correctable)
    // Whoever is already changing something asks again when it's done.
    if (!isSame || !still()) {
      setWorking(false)
      return !now.ok ? { is: 'refused', refusal: now } : isSame ? null : { is: 'changed', known: now.body }
    }
    const answer = await write({ ...content, date: null, invoice_id: invoice }, isHere)
    // Whoever went somewhere else meanwhile stays there, and the draft is in the list.
    if (!isHere()) return null
    setWorking(false)
    if (!answer.ok) return { is: 'refused', refusal: answer }
    shelf.noteOf.set(invoice, { draft: draft.current, why })
    shelf.counted.set(draft.current, seen.notes.map((it) => it.id))
    still(() => go({ at: 'draft', company, id: draft.current, isNew: false }))
    return null
  }
  return { isWorking, save }
}
