// SPDX-License-Identifier: AGPL-3.0-or-later
// What a refusal says to the person, apart from how it looks.
import type { Code, Problem } from '../contract/types.ts'
import { t } from '../texts/index.ts'

/** What `call.ts` gives when it isn't a success. */
export type Refusal = {
  problem: (Problem & { isReading?: true; isRepeat?: true }) | null
  outdated?: boolean
  /** The company doesn't open, and who said it was another request, whose code isn't here. */
  isUnavailable?: true
  /** Where the screen knows more than the code says. */
  text?: string
  /** Next to something else that nobody knows whether it was done, and whoever reads this would take it for that. */
  isAside?: boolean
}

/** Where the server only says that it couldn't, and the person could think that what they wrote is wrong. */
export const unsure = (refusal: Refusal, text: string): Refusal => ({ ...refusal, ...(refusal.problem?.code === 'try_again' && { text }) })

export function problemText({ problem, outdated, text: known, isAside }: Refusal): string {
  if (known) return known
  if (!problem) return outdated ? t.problem.outdated : t.problem.silent
  // What the server says of this one is true, and what it says that wasn't done may be done.
  const apart = problem.isReading || problem.isRepeat || isAside ? t.problem.reading[problem.code] : null
  if (apart && problem.isRepeat) return `${apart} ${t.problem.before}`
  const text = apart ?? t.problems[problem.code]?.(problem) ?? problem.detail
  return problem.retry_after && problem.code !== 'try_again' ? `${text} ${t.problem.wait(problem.retry_after)}` : text
}
