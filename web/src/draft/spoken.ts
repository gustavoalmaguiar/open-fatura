// SPDX-License-Identifier: AGPL-3.0-or-later
// What a screen reader has to hear while someone writes an invoice, because it changes far from the focus.
import { useEffect, useRef } from 'react'
import type { Decimal } from '../contract/types.ts'
import { say } from '../parts/say.tsx'
import { t } from '../texts/index.ts'
import type { Attention } from './attention.ts'
import type { OpenState } from './open.ts'

export function useSpoken(state: OpenState, { odds, shown }: Pick<Attention, 'odds' | 'shown'>, gross: Decimal | null): void {
  const { saving, wasTried } = state
  // Each new thing once.
  const said = useRef(new Set<string>())
  const toSay = [...odds.map((it) => `${t.draft.look1} ${it.text}`), ...(wasTried ? [] : shown.map((it) => it.text))]
  const sayKey = toSay.join('\n')
  useEffect(() => {
    for (const text of toSay) if (!said.current.has(text)) say(text)
    said.current = new Set(toSay)
  }, [sayKey])

  const saidTotal = useRef(gross)
  useEffect(() => {
    if (gross === null || gross === saidTotal.current) return
    saidTotal.current = gross
    say(t.draft.totals.say(gross))
  }, [gross])
  const wasSaved = useRef(state.revision !== null)
  useEffect(() => {
    if (saving.is !== 'saved' || state.revision === null || wasSaved.current) return
    wasSaved.current = true
    say(t.draft.savedOnce)
  }, [saving.is, state.revision])
}
