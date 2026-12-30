// SPDX-License-Identifier: AGPL-3.0-or-later
// Someone signed in in another tab of this browser, and the two tabs share the session. Nothing goes on by itself: the
// name that is there now goes in what is saved and issued, so whoever is here sees it first, and says it.
import { useState } from 'react'
import { Button } from '../parts/button.tsx'
import { Refused } from '../parts/problem.tsx'
import { Title } from '../parts/title.tsx'
import { t } from '../texts/index.ts'
import { Entrance } from './entrance.tsx'
import type { Presence } from './keeper.ts'

type Props = {
  /** Who this page was of, and who the browser is with. */
  before: string
  now: string
  /** Something of the first one isn't saved, and it's lost if the other one goes on. */
  hasUnsaved: boolean
  /** `silent` or `unavailable` if nobody could say whose the session is now. */
  onGoOn: () => Promise<Presence>
  onSignIn: () => Promise<void>
}

export function Changed({ before, now, hasUnsaved, onGoOn, onSignIn }: Props) {
  const text = t.signIn.changed
  const [isWorking, setWorking] = useState(false)
  const [presence, setPresence] = useState<Presence>('here')
  const goOn = async () => {
    if (isWorking) return
    setWorking(true)
    setPresence('here')
    setPresence(await onGoOn())
    setWorking(false)
  }
  const refused = presence === 'unavailable' ? <Refused problem={null} isUnavailable text={t.problem.unavailable} /> : presence === 'silent' && <Refused problem={null} />
  if (before === now) {
    return (
      <Entrance>
        <Title key="same">{text.same}</Title>
        <p>{text.sameText(now)}</p>
        {refused}
        <p className="actions">
          <Button look="main" onClick={() => void goOn()}>
            {text.goOn(now)}
          </Button>
        </p>
      </Entrance>
    )
  }
  return (
    <Entrance>
      <Title key="other">{text.other}</Title>
      <p>{text.otherText(before, now)}</p>
      <p>{hasUnsaved ? text.loses(before, now) : text.mayLose(before, now)}</p>
      {refused}
      <p className="actions">
        <Button onClick={() => void onSignIn()}>{text.signIn(before)}</Button>
        <Button onClick={() => void goOn()}>{text.goOn(now)}</Button>
      </p>
    </Entrance>
  )
}
