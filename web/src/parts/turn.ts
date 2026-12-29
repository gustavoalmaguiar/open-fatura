// SPDX-License-Identifier: AGPL-3.0-or-later
// What someone asks for takes time, and meanwhile they can go somewhere else or do something else. Whatever takes them to another
// screen, or chooses something for them, because of an answer goes through here and nowhere else. `turn-rule.test.ts` reads all
// the code of the screens, and fails if anything goes around it.
import { useEffect, useMemo, useRef } from 'react'
import { visits } from '../route.ts'

/** Does it only if it's still what the person is waiting for, and says whether it was. Without anything to do, it only says. */
export type Still = (act?: () => void) => boolean

/**
 * `leaving`: only going to another screen gives it up. It's for what already happened, such as an invoice that went out, and for
 * what people wait for while they write something else.
 * `anything`: so does writing or pressing something. It's for whoever only asked to go somewhere.
 * `another company`: anywhere in this one is still here. It's for what ends or begins a session.
 */
type GivesUp = 'leaving' | 'anything' | 'another company'

/** Goes up each time that someone writes or presses something in the page. */
let acts = 0
if (typeof document !== 'undefined') {
  const CAN_BE_PRESSED = 'a, button, input, select, textarea, label, summary, [role=option], [role=menuitem]'
  document.addEventListener('input', () => (acts += 1), true)
  document.addEventListener(
    'click',
    ({ target }) => {
      const pressed = (target as Element | null)?.closest?.(CAN_BE_PRESSED)
      // The button that is working does nothing, and pressing it again isn't doing something else.
      if (pressed && pressed.getAttribute('aria-disabled') !== 'true') acts += 1
    },
    true,
  )
}

function still(isMine: () => boolean, givesUp: GivesUp): Still {
  const place = givesUp === 'another company' ? 'company' : 'screen'
  const [visit, act] = [visits(place), acts]
  return (then) => {
    const isStill = isMine() && visits(place) === visit && (givesUp !== 'anything' || acts === act)
    if (isStill) then?.()
    return isStill
  }
}

/** For what isn't of any screen, such as signing out. */
export const beginTurn = (givesUp: GivesUp = 'leaving'): Still => still(() => true, givesUp)

/**
 * For what a screen asks for. `begin` comes before the first `await`. Beginning again gives up the one before, and so does `end`,
 * for whatever else is the same choice. When what asked is no longer on the screen, nothing of it goes on.
 */
export function useTurn(givesUp: GivesUp = 'leaving') {
  const turn = useRef(0)
  useEffect(
    () => () => {
      turn.current += 1
    },
    [],
  )
  return useMemo(
    () => ({
      begin: (): Still => {
        turn.current += 1
        const mine = turn.current
        return still(() => turn.current === mine, givesUp)
      },
      end: () => {
        turn.current += 1
      },
    }),
    [givesUp],
  )
}
