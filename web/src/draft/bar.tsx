// SPDX-License-Identifier: AGPL-3.0-or-later
// What never leaves the screen while someone writes: whose invoice it is, how much it is, and the way on.
import type { Decimal } from '../contract/types.ts'
import { Button } from '../parts/button.tsx'
import { t } from '../texts/index.ts'

const isMac = /Mac|iPhone|iPad/.test(navigator.userAgent)

type Props = {
  name: string
  /** `null` while the server doesn't say it. */
  gross: Decimal | null
  isEmpty: boolean
  isComing: boolean
  /** The total is on the screen, so the bar doesn't repeat it. */
  showsTotals: boolean
  /** How many things there are to look at. */
  odds: number
  isReviewing: boolean
  onLook: () => void
  onReview: () => void
}

export function Bar({ name, gross, isEmpty, isComing, showsTotals, odds, isReviewing, onLook, onReview }: Props) {
  return (
    <footer className="bar">
      <div>
        <p className={showsTotals ? 'mini seen' : 'mini'}>
          <span>{name}</span>
          <b className={gross === null ? 'waiting' : ''}>
            {gross !== null ? t.euros(gross) : isEmpty ? '\u00a0' : isComing ? t.draft.totals.updating : t.draft.totals.none}
          </b>
        </p>
        {odds > 0 && (
          <Button className="look" onClick={onLook}>
            {t.draft.look(odds)}
            <span className="only-read">. {t.draft.seeFirst}</span>
          </Button>
        )}
        <Button
          look="main"
          id="review"
          working={isReviewing && t.draft.reviewing}
          aria-keyshortcuts="Control+Enter Meta+Enter"
          onClick={onReview}
        >
          {t.draft.review}
          <kbd aria-hidden="true">{isMac ? '⌘↵' : 'Ctrl ↵'}</kbd>
        </Button>
      </div>
    </footer>
  )
}
