// SPDX-License-Identifier: AGPL-3.0-or-later
import { useRoute } from '../route.ts'
import { t } from '../texts/index.ts'

/**
 * For whatever fails before the draft of the address can be read: the session, the company, or the draft. Whoever loads the page again
 * may have asked to issue it, and nothing here remembers it.
 */
export function MayBeOut() {
  const { at } = useRoute()
  return at === 'draft' || at === 'review' ? <p>{t.draft.unread.text}</p> : null
}
