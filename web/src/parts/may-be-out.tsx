// SPDX-License-Identifier: AGPL-3.0-or-later
import { useRoute } from '../route.ts'
import { t } from '../texts/index.ts'

/**
 * For whatever fails before the draft of the address can be read: the session, the company, or the draft. Whoever loads the page again
 * may have asked to issue it, or to cancel what it corrects, and nothing here remembers it.
 */
export function MayBeOut() {
  const { at } = useRoute()
  if (at === 'draft' || at === 'review') return <p>{t.draft.unread.text}</p>
  if (at === 'receive') return <p>{t.receive.unread}</p>
  if (at === 'replace') return <p>{t.replace.unread}</p>
  return at === 'correct' || at === 'cancel_receipt' ? <p>{t.correct.unread}</p> : null
}
