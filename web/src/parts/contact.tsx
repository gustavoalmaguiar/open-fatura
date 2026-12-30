// SPDX-License-Identifier: AGPL-3.0-or-later
// Whom to talk to when the program can't help (docs/contrato.md, "Com quem falar"). It's asked for when the page opens and kept, because
// later there may be no network. Without it the texts still say whoever runs the program, and nothing says that it failed.
import { createContext, useContext, useId, useLayoutEffect, useSyncExternalStore } from 'react'
import { getInstallation } from '../contract/requests.ts'
import type { Contact as Person } from '../contract/types.ts'
import { t } from '../texts/index.ts'
import { callTo, mailTo, needsSomeone } from './whom.ts'

/** `null` if whoever runs the program wrote none, and `undefined` while nobody knows. */
let person: Person | null | undefined
/** What is here stays where it was while someone signs in again, and nobody can see it. */
export const IsHidden = createContext(false)

/** Every place that would show it and can be seen. Only the first one does. */
let places: readonly string[] = []
const listeners = new Set<() => void>()
const changed = () => {
  for (const listener of listeners) listener()
}
const subscribe = (listener: () => void) => {
  listeners.add(listener)
  return () => listeners.delete(listener)
}

export async function askWhomToTalkTo(): Promise<void> {
  const answer = await getInstallation()
  if (!answer.ok) return
  person = answer.body.contact
  changed()
}

export function Contact() {
  const id = useId()
  const isHidden = useContext(IsHidden)
  useLayoutEffect(() => {
    if (isHidden) return
    places = [...places, id]
    changed()
    return () => {
      places = places.filter((it) => it !== id)
      changed()
    }
  }, [id, isHidden])
  const who = useSyncExternalStore(subscribe, () => (places[0] === id ? person : undefined))
  if (who === undefined) return null
  if (who === null) return <p className="soft">{t.contact.none}</p>
  const { name, email, phone } = who
  return (
    <div className="contact">
      <p>
        {t.contact.is} {name && <b>{name}</b>}
      </p>
      {(email || phone) && (
        <p className="actions">
          {email && (
            <a className="link" href={mailTo(email)}>
              {email}
            </a>
          )}
          {phone && (
            <a className="link" href={callTo(phone)}>
              {phone}
            </a>
          )}
        </p>
      )}
    </div>
  )
}

/** For what refuses something. The one that sign-in shows is always there. */
export const ContactFor = ({ refusal }: { refusal: Parameters<typeof needsSomeone>[0] }) => (needsSomeone(refusal) ? <Contact /> : null)
