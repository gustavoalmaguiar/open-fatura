// SPDX-License-Identifier: AGPL-3.0-or-later
// What a person saw before issuing, against what there is now: another version of the draft, or the document.
import type { Customer, Document, DocumentCustomer, DocumentLine, Draft, DraftCheck, DraftLine } from '../contract/types.ts'
import { isSameAmount } from '../numbers.ts'
import { t } from '../texts/index.ts'
import { NO_NIF } from './content.ts'

export type Reviewed = { draft: Draft; check: DraftCheck }

/** What a person has to know that is different from what they had seen. */
export function differences(before: Reviewed, after: Reviewed): string[] {
  const text = t.review.differences
  const isSame = (a: unknown, b: unknown) => JSON.stringify(a) === JSON.stringify(b)
  const found: string[] = []
  if (!isSame(before.draft.customer, after.draft.customer)) found.push(text.customer)
  if (before.check.date !== after.check.date) found.push(text.date(after.check.date))
  if (!isSame(before.draft.lines, after.draft.lines)) found.push(text.lines)
  const [old, now] = [before.check.totals?.gross ?? null, after.check.totals?.gross ?? null]
  if (now !== null && !isSameAmount(old, now)) found.push(text.total(now))
  return found.length > 0 ? found : [text.other]
}

function isSameCustomer(seen: Customer | null, issued: DocumentCustomer): boolean {
  if (seen === null || issued.id === null) return seen === null && issued.id === null
  const isSame = (['id', 'name', 'address', 'city', 'postal_code', 'country'] as const).every((it) => seen[it] === issued[it])
  return isSame && (seen.nif ?? NO_NIF) === issued.nif
}

const AMOUNTS = ['quantity', 'unit_price', 'discount_percent', 'vat_percent'] as const
const CODES = ['tax_region', 'vat_category', 'exemption_code'] as const

function isSameLine(seen: DraftLine, issued: DocumentLine, date: string): boolean {
  return (
    seen.product?.id === issued.product_id &&
    (seen.description ?? seen.product?.description) === issued.description &&
    AMOUNTS.every((it) => isSameAmount(seen[it], issued[it])) &&
    CODES.every((it) => seen[it] === issued[it]) &&
    // Without a day of its own, it's the one of the document.
    (seen.tax_point_date ?? date) === issued.tax_point_date
  )
}

/** Whether the document says everything that the person reviewed. Someone else can change the draft and issue it first. */
export function isWhatWasReviewed({ draft, check }: Reviewed, document: Document): boolean {
  return (
    draft.series_id === document.series_id &&
    check.date === document.date &&
    isSameCustomer(draft.customer, document.customer) &&
    draft.lines.length === document.lines.length &&
    draft.lines.every((it, index) => isSameLine(it, document.lines[index] as DocumentLine, document.date)) &&
    isSameAmount(check.totals?.gross ?? null, document.totals.gross)
  )
}

/** `different` if it isn't what the person saw, and `by_other` if it is, but with the name of someone else. */
export type HowItWentOut = 'issued' | 'by_other' | 'different'

/** Only one document goes out of a draft. If two people press at the same time, it's the one of whoever got there first. */
export function howItWentOut(reviewed: Reviewed | null, document: Document, userCode: string): HowItWentOut {
  if (reviewed && !isWhatWasReviewed(reviewed, document)) return 'different'
  return document.user_code === userCode ? 'issued' : 'by_other'
}
