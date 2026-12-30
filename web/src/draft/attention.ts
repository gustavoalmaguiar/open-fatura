// SPDX-License-Identifier: AGPL-3.0-or-later
// What is wrong with an invoice and what is worth a look, and when it's time to show it.
import { useEffect, useState } from 'react'
import { useAfterPress } from '../parts/press.ts'
import { t } from '../texts/index.ts'
import type { Doubt } from './compare.ts'
import { customerName, type Waits } from './customer.tsx'
import { at, oddsOf, problemsOf, type Found } from './found.ts'
import type { OpenDraft, OpenState } from './open.ts'

/** What someone began to write, and still isn't in the invoice. */
export type HalfWritten = {
  search: string | null
  /** Someone was chosen, and there is still something to do or to wait for. */
  waits: Waits | null
  newText: string
  wrongDate: string | null
  openForms: ReadonlySet<string>
}

export function useAttention(draft: OpenDraft, state: OpenState, doubts: readonly Doubt[], half: HalfWritten) {
  const { search, waits, newText, wrongDate, openForms } = half
  const { written, isCurrent, wasTried } = state
  /** While someone writes in a field, what is wrong with it waits: "4" on the way to "40" isn't a mistake. */
  const [typing, setTyping] = useState<string | null>(null)
  const [focused, setFocused] = useState<string | null>(null)
  const afterPress = useAfterPress()
  /** The last field that was left, unless the person came back to it before the finger came up. */
  const leave = (id: string | null) =>
    afterPress(() => {
      setTyping((now) => (now === id ? null : now))
      setFocused((now) => (now === id ? null : now))
    })

  /** Another field has the focus. The one before it only says what is wrong when the finger comes up, wherever it is by then. */
  const arrive = () => afterPress(() => setFocused(document.activeElement?.id || null))

  const halfWritten: Found[] = []
  const add = (id: string, text: string) => halfWritten.push({ at: id, text, isMissing: false })
  // Nobody has to be told while they write in it.
  for (const id of openForms) halfWritten.push({ at: id, text: t.draft.openForm, isMissing: true })
  const chosen = customerName(written.customer)
  // What was searched for is already in the form that is open.
  if (waits !== null) halfWritten.push({ at: at.customer, text: t.draft.customer.waits[waits].why, isMissing: true })
  else if (search !== null && !openForms.has(at.customer) && (search.trim() !== '' || chosen !== '')) {
    const text = t.draft.customer
    const stay = chosen ? ` ${text.stay(chosen)}` : ''
    add(at.customer, (search.trim() === '' ? t.problem.missing.customer : text.onlySearch(search.trim())) + stay)
  }
  if (newText.trim() !== '' && !openForms.has(at.newLine)) add(at.newLine, t.draft.line.halfWritten(newText.trim()))
  if (wrongDate !== null) add(at.date, t.problem.date)
  const problems = [
    ...halfWritten,
    ...problemsOf(state).filter((it) => !halfWritten.some((other) => other.at === it.at)),
  ]
  const shown = problems.filter((it) => {
    if (it.at === typing) return false
    if (wasTried) return true
    return !it.isMissing && !(halfWritten.includes(it) && (it.at === focused || it.at === at.date))
  })
  const errorsAt = (id: string) => shown.filter((it) => it.at === id).map((it) => it.text)
  const errorAt = (id: string) => errorsAt(id)[0] ?? null
  const odds = oddsOf(state, doubts).filter((it) => it.at !== typing)
  const isOddAt = (id: string) => errorAt(id) === null && odds.some((it) => it.at === id)

  useEffect(() => {
    if (wasTried && isCurrent && problems.length === 0) draft.setTried(false)
  })

  return { typing, setTyping, arrive, leave, halfWritten, shown, errorAt, errorsAt, odds, isOddAt }
}

export type Attention = ReturnType<typeof useAttention>
