// SPDX-License-Identifier: AGPL-3.0-or-later
import { t } from '../texts/index.ts'

/** Until the program is certified, no company can use it, not even to train (docs/duvidas-at.md, 6.1). */
export function TestNotice() {
  return (
    <p className="test-strip">
      <span>{t.test.text}</span>
    </p>
  )
}
