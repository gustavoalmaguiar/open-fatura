// SPDX-License-Identifier: AGPL-3.0-or-later
// When somebody has to talk to whoever runs the program, and the links to do it (docs/contrato.md, "Com quem falar").
import type { Code, FieldCode } from '../contract/types.ts'

/** Only these two links. The server takes no letter that would change what they do. */
export const mailTo = (email: string): string => `mailto:${email.replaceAll('+', '%2B')}`
export const callTo = (phone: string): string => `tel:${phone.replaceAll(' ', '')}`

type Any = Code | FieldCode
/** Asking again solves none of these. */
const AT_ONCE: ReadonlySet<Any> = new Set<Any>([
  'code_for_oneself', 'company_unavailable', 'company_stopped', 'key_reused', 'key_not_proved', 'second_copy_stopped', 'series_before_certificate', 'newer_document', 'not_the_same_amount',
])
/** The first time it's enough to ask again. */
const IF_AGAIN: ReadonlySet<Any> = new Set<Any>(['internal_error', 'signing_unavailable', 'month_takes_too_long'])

/** The first refusal of each of these since the page was loaded. Another one is another time that it happened. */
const first = new Map<Any, object>()

/** Whether whoever reads this refusal needs somebody else. `refusal` is always the same object while it's the same refusal. */
export function needsSomeone(refusal: { code: Any; errors?: readonly { code: Any }[] } | null | undefined): boolean {
  if (!refusal) return false
  if ([refusal, ...(refusal.errors ?? [])].some((it) => AT_ONCE.has(it.code))) return true
  if (!IF_AGAIN.has(refusal.code)) return false
  const before = first.get(refusal.code)
  if (!before) first.set(refusal.code, refusal)
  return before !== undefined && before !== refusal
}
