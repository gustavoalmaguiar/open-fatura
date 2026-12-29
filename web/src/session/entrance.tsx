// SPDX-License-Identifier: AGPL-3.0-or-later
import type { ReactNode } from 'react'
import { t } from '../texts/index.ts'

/** What people see before being in a company: one narrow column, that takes as many fields as it needs. */
export function Entrance({ children }: { children: ReactNode }) {
  return (
    <main className="entrance">
      <p className="brand">{t.app}</p>
      {children}
    </main>
  )
}
