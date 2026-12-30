// SPDX-License-Identifier: AGPL-3.0-or-later
// Someone who asks for their NIF in the invoice and says nothing else. The record makes itself, so that nobody at a counter fills in a
// form for it (docs/contrato.md, "Um cliente que só dá o NIF").
import { useRef, useState } from 'react'
import { usePlaceOf } from '../company/place.tsx'
import * as requests from '../contract/requests.ts'
import type { Customer, SaveCustomer, SavedCustomer } from '../contract/types.ts'
import type { Refusal } from '../parts/problem.tsx'
import { useTurn } from '../parts/turn.ts'
import { contentOfRecord, RecordSaver } from './record.ts'
import type { AnyAnswer } from './saver.ts'

export const onlyNif = (nif: string): SaveCustomer => ({
  code: null, nif, name: null, address: null, city: null, postal_code: null, country: null, is_taxable_person: false,
})

type Making =
  | { is: 'making' }
  | { is: 'failed'; refusal: Refusal }
  /** The record is made, and the server says that the number may be wrong. After the first document it can't be corrected. */
  | { is: 'doubtful'; saved: SavedCustomer; why: string }

export function useOnlyNif(onChosen: (customer: Customer) => void) {
  const { company, ask, shelf } = usePlaceOf()
  const [making, setMaking] = useState<Making | null>(null)
  /**
   * A record is never deleted, so the right number goes in the one that was made with the wrong one. An answer that got lost, or a form
   * that they gave up on, doesn't forget it, or it would stay there and another would be made. Whoever ends up chosen does: from then on
   * the next number is of someone else, and this record would become theirs.
   */
  const wrong = useRef<{ customer: Customer; saver: RecordSaver } | null>(null)
  const turn = useTurn()

  const save = async (nif: string): Promise<AnyAnswer<SavedCustomer>> => {
    const before = wrong.current
    if (before) {
      const done = await before.saver.save({ ...contentOfRecord(before.customer), nif })
      // Someone issued an invoice with it meanwhile, and then its number stays. It's one more reason to make another one.
      const isInUse = done.is === 'refused' && done.problem.errors.some((it) => it.code === 'has_documents')
      if (done.is === 'refused' && !isInUse) return { ok: false, problem: done.problem }
      if (done.is === 'silent') return { ok: false, problem: null, outdated: done.outdated }
      if (wrong.current === before) wrong.current = null
      if (done.is === 'saved') return { ok: true, body: done.saved }
      // Someone else gave it another number, so it's of another customer now.
    }
    const body = onlyNif(nif)
    const answer = await shelf.nameless.create(body, {
      create: (id) => ask((entry) => requests.saveCustomer(entry, company, id, null, body)),
      read: (id) => ask((entry) => requests.getCustomer(entry, company, id)),
    })
    // The list finds it from now on.
    if (answer.ok) shelf.nameless.taken(body)
    return answer
  }

  const use = async (nif: string) => {
    setMaking({ is: 'making' })
    const still = turn.begin()
    // One that they gave up on is still on its way, and it can be this same one.
    await Promise.all(shelf.creating)
    const known = await ask((entry) => requests.listCustomers(entry, company, { q: nif, after: null, limit: 20 }))
    if (!still()) return
    // Someone else may have made it since the list was read.
    const same = known.ok ? known.body.items.find((it) => it.nif === nif) : undefined
    if (same) return void still(() => onChosen(same))
    if (!known.ok) return setMaking({ is: 'failed', refusal: known })
    const saving = save(nif)
    shelf.creating.add(saving)
    const answer = await saving
    shelf.creating.delete(saving)
    if (!still()) return
    if (!answer.ok) return setMaking({ is: 'failed', refusal: answer })
    const why = answer.body.warnings.find((it) => it.code === 'nif_check_digit')?.detail
    if (why !== undefined) return setMaking({ is: 'doubtful', saved: answer.body, why })
    still(() => onChosen(answer.body.customer))
  }

  return {
    making,
    use: (nif: string) => void (making?.is !== 'making' && use(nif)),
    /** They are doing something else. */
    stop: () => {
      turn.end()
      setMaking(null)
    },
    /** Its record waits for another number. */
    corrects: (saved: SavedCustomer) => {
      const { id } = saved.customer
      const saver = new RecordSaver(
        {
          save: (revision, body) => ask((entry) => requests.saveCustomer(entry, company, id, revision, body)),
          read: () => ask((entry) => requests.getCustomer(entry, company, id)),
        },
        saved,
      )
      wrong.current = { customer: saved.customer, saver }
      setMaking(null)
    },
    /** For whoever says, after correcting the number, that it's for an activity. */
    wrong: (): Customer | null => wrong.current?.customer ?? null,
    /** The invoice has a customer, or another one. */
    forgets: () => {
      wrong.current = null
    },
  }
}
