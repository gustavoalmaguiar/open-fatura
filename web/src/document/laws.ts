// SPDX-License-Identifier: AGPL-3.0-or-later
// What fits in the paper of an invoice-receipt, about the tax that was withheld.
import type { WithholdingKind } from '../contract/types.ts'

/** As the paper counts them. With a single law, the reasons already say it all. */
const MOST_IN_THE_PAPER = 3
export function hasOnlySums(withholdings: readonly { kind: WithholdingKind; description: string }[]): boolean {
  const laws = new Map<WithholdingKind, Set<string>>()
  for (const { kind, description } of withholdings) laws.set(kind, (laws.get(kind) ?? new Set()).add(description))
  return [...laws.values()].filter((it) => it.size > 1).reduce((all, it) => all + it.size, 0) > MOST_IN_THE_PAPER
}
