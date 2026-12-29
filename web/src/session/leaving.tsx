// SPDX-License-Identifier: AGPL-3.0-or-later
// Signing out, from wherever the person is. Whatever they wrote there is saved first.
import { useState } from 'react'
import { Button } from '../parts/button.tsx'
import { Notice } from '../parts/problem.tsx'
import { t } from '../texts/index.ts'

export type Left = 'out' | 'unsaved' | 'stayed'
export type SignOut = (isSure?: boolean) => Promise<Left>

/** `leave` tries, and `notice` is what the person has to know if they are still here. */
export function useLeaving(signOut: SignOut) {
  const [left, setLeft] = useState<Left>('out')
  const leave = async (isSure = false) => setLeft(await signOut(isSure))
  const notice = left !== 'out' && (
    <Notice look="bad" isUrgent>
      <p>{t.account[left]}</p>
      {left === 'unsaved' && (
        <p className="actions">
          <Button onClick={() => void leave(true)}>{t.account.leaveAnyway}</Button>
          <Button onClick={() => setLeft('out')}>{t.account.stay}</Button>
        </p>
      )}
    </Notice>
  )
  return { leave: () => void leave(), notice }
}
