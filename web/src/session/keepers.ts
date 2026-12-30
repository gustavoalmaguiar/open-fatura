// SPDX-License-Identifier: AGPL-3.0-or-later
// One keeper for each company where someone was in this page. What isn't saved in one goes on being saved while the
// person is in another.
import * as requests from '../contract/requests.ts'
import { Keeper, type StuckHere } from './keeper.ts'

export type StuckIn = StuckHere & { company: string; name: string | null }

const all = new Map<string, Keeper>()
const listeners = new Set<() => void>()
const tell = () => {
  for (const listener of listeners) listener()
}

export function keeperOf(company: string): Keeper {
  const known = all.get(company)
  if (known) return known
  const keeper = new Keeper({
    session: (signal) => requests.getSession(company, signal),
    visit: (entry, signal) => requests.getCompany(entry, company, signal),
  })
  keeper.subscribe(tell)
  all.set(company, keeper)
  return keeper
}

export const keepers = {
  subscribe(listener: () => void): () => void {
    listeners.add(listener)
    return () => listeners.delete(listener)
  },

  nameOf: (company: string): string | null => all.get(company)?.name ?? null,

  /** Closing the page now would lose something, in whatever company. */
  get hasUnsaved(): boolean {
    return [...all.values()].some((it) => it.hasUnsaved)
  },

  get stuck(): StuckIn[] {
    return [...all].flatMap(([company, { stuck, name }]) => (stuck ? [{ ...stuck, company, name }] : []))
  },

  /** Where something may have been issued or cancelled, and whoever asked for it still didn't see what came of it. */
  get unsure(): { company: string; name: string | null; what: 'invoice' | 'other' }[] {
    return [...all].flatMap(([company, { isUnsure, hasAsked, name }]) => [
      ...(isUnsure ? [{ company, name, what: 'invoice' as const }] : []),
      ...(hasAsked ? [{ company, name, what: 'other' as const }] : []),
    ])
  },

  /** `false` if something couldn't be saved. */
  async saveAll(): Promise<boolean> {
    const saved = await Promise.all([...all.values()].map((it) => it.saveAll()))
    return saved.every(Boolean)
  },

  /** Where something couldn't be saved, to know if the person can still go there. */
  async lookAtStuck(): Promise<void> {
    await Promise.all([...all.values()].filter((it) => it.stuck).map((it) => it.look()))
  },

  /** The person left them all, except these. */
  signedOut(except: readonly string[]): void {
    for (const [company, keeper] of all) if (!except.includes(company)) keeper.signedOut()
  },
}
