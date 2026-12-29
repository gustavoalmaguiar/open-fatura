// SPDX-License-Identifier: AGPL-3.0-or-later
import { useMemo } from 'react'
import * as requests from '../contract/requests.ts'
import type { Day, Document, DocumentSummary } from '../contract/types.ts'
import { usePlaceOf, type Place } from '../company/place.tsx'
import { dayOf } from '../days.ts'
import { useLoaded } from '../parts/loaded.ts'
import { doubts as compare, lastInvoice, type Doubt } from './compare.ts'
import type { WrittenCustomer } from './content.ts'
import type { OpenState } from './open.ts'

export type History = { documents: readonly DocumentSummary[]; last: Document | null }

const NOTHING: History = { documents: [], last: null }

/** What this customer already had. A final consumer has no history, because nobody knows who it was. */
export function useHistory(customer: WrittenCustomer) {
  const { company, ask, shelf } = usePlaceOf()
  const id = customer.is === 'record' ? customer.customer.id : null
  const [loaded] = useLoaded<History>(id, async () => {
    const answer = await ask((entry) => requests.listDocuments(entry, company, { customer_id: id, after: null, limit: 20 }))
    if (!answer.ok) return answer
    const summary = lastInvoice(answer.body.items)
    const last = summary ? await shelf.document(summary) : null
    if (summary && !last) return { ok: false, problem: null, outdated: false }
    return { ok: true, body: { documents: answer.body.items, last } }
  })
  if (id === null) return { is: 'ready', history: NOTHING } as const
  return { is: loaded.is, history: loaded.body ?? NOTHING } as const
}

/**
 * The day that the invoice will have. Until the server says it, it's today in this machine, which only serves to
 * propose a month and to compare.
 */
export function dayOfInvoice({ written, checked }: Pick<OpenState, 'written' | 'checked'>, place: Pick<Place, 'details'>): Day {
  if (written.date !== null) return written.date
  // The check may be from when it had a date.
  if (checked && checked.content.date === null) return checked.check.date
  return dayOf(Date.now() / 1000, place.details.time_zone)
}

export function useDoubts(state: OpenState, history: History): Doubt[] {
  const place = usePlaceOf()
  const { written, isCurrent, checked, kept } = state
  const day = dayOfInvoice(state, place)
  const total = isCurrent ? (checked?.check.totals?.gross ?? null) : null
  return useMemo(
    () =>
      compare({ lines: written.lines, day, ...history, total }).filter(
        (it) =>
          !((it.is === 'month' || it.is === 'period') && kept.has(written.lines.find((line) => line.key === it.key)?.description.trim() ?? '')),
      ),
    [written.lines, day, history, total, kept],
  )
}
