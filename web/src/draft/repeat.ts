// SPDX-License-Identifier: AGPL-3.0-or-later
// An invoice that begins as a copy of another one, with the month of the work already changed.
import { useState } from 'react'
import { usePlaceOf } from '../company/place.tsx'
import * as requests from '../contract/requests.ts'
import type { Day, Document } from '../contract/types.ts'
import { dayOf } from '../days.ts'
import type { Refusal } from '../parts/problem.tsx'
import { useTurn } from '../parts/turn.ts'
import { go } from '../route.ts'
import { t } from '../texts/index.ts'
import { emptyDraft, repeated, type Line, type WrittenCustomer } from './content.ts'
import { monthDoubt, nextMonth } from './months.ts'

/** The lines of the last invoice as they would be in this one. */
export function repeatedLines(last: Document, day: Day): Line[] {
  return last.lines.map((it) => repeated(it, nextMonth(it.description, last.date, day)?.description))
}

/** What changes and what stays, in words. */
export function changesOf(last: Document, day: Day): string {
  const changes = last.lines.flatMap((it) => nextMonth(it.description, last.date, day) ?? [])
  const stays = last.lines.flatMap(({ description }) => {
    if (nextMonth(description, last.date, day)) return []
    const doubt = monthDoubt(description, day, { description, day: last.date })
    return doubt ? [doubt.said] : []
  })
  const said = [changes.length > 0 && t.draft.repeat.changes(changes), stays.length > 0 && t.draft.repeat.stays(stays)]
  return said.filter(Boolean).join(' ') || t.draft.repeat.nothing
}

/**
 * The same sale again, after an invoice with a mistake was cancelled. It was delivered when it was, and it's always written:
 * without it, the delivery would be on the day of the new invoice, whichever someone gives it.
 */
export function sameSale(wrong: Document): Line[] {
  return wrong.lines.map((it) => ({ ...repeated(it), exemption_code: it.exemption_code, tax_point_date: it.tax_point_date }))
}

/** Begins another invoice from this one. `repeat` is `null` if this person or this document can't. */
export function useRepeat(document: Document, linesOf = repeatedLines) {
  const { company, ask, shelf, series, canWrite, details } = usePlaceOf()
  const [isRepeating, setRepeating] = useState(false)
  const [refusal, setRefusal] = useState<Refusal | null>(null)
  const turn = useTurn('anything')
  // The same series, if it's still open.
  const place = series.find((it) => it.id === document.series_id) ?? series[0]
  const isInvoice = document.kind === 'FT' || document.kind === 'FS' || document.kind === 'FR'
  if (!canWrite || !place || !isInvoice) return { repeat: null, isRepeating, refusal }

  const repeat = async () => {
    if (isRepeating) return
    setRefusal(null)
    // Whoever does something else in the meantime stays there, and nothing begins behind them.
    const still = turn.begin()
    let customer: WrittenCustomer = { is: 'final_consumer' }
    if (document.customer.id !== null) {
      // The address may be another one since then, and the new invoice takes the one of today.
      setRepeating(true)
      const { id } = document.customer
      const answer = await ask((entry) => requests.getCustomer(entry, company, id))
      setRepeating(false)
      if (!answer.ok) return setRefusal(answer)
      customer = { is: 'record', customer: answer.body.customer }
    }
    const id = crypto.randomUUID()
    const lines = linesOf(document, dayOf(Date.now() / 1000, details.time_zone))
    const empty = emptyDraft(place.id)
    still(() => {
      shelf.put(id, empty).write({ ...empty, customer, lines })
      go({ at: 'draft', company, id, isNew: true })
    })
  }
  return { repeat, isRepeating, refusal }
}
