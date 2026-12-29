// SPDX-License-Identifier: AGPL-3.0-or-later
// Where this browser is signed in. Each company has its own session, so this can be of more than one person.
import { useEffect, useState, useSyncExternalStore, type RefObject } from 'react'
import * as requests from '../contract/requests.ts'
import type { Session } from '../contract/types.ts'
import { Button } from '../parts/button.tsx'
import { Link } from '../parts/link.tsx'
import { useLoaded } from '../parts/loaded.ts'
import { Notice, Refused } from '../parts/problem.tsx'
import { Loading, Title } from '../parts/title.tsx'
import type { Still } from '../parts/turn.ts'
import { addressOf, go, useRoute } from '../route.ts'
import { t } from '../texts/index.ts'
import { Entrance } from './entrance.tsx'
import { Unsaved } from './gone.tsx'
import { keeperOf, keepers, type StuckIn } from './keepers.ts'
import { useLeaving, type SignOut } from './leaving.tsx'
import { SignIn } from './sign-in.tsx'
import { onMaybeChanged, tellTabs } from './tabs.ts'

/** What the list said when they still answered. */
const names = new Map<string, string>()
const nameOf = (company: string): string | null => names.get(company) ?? keepers.nameOf(company)

/** The companies where this browser is signed in, read again when someone may have changed it. */
function useSessions() {
  const [loaded, reload] = useLoaded('sessions', () => requests.listSessions())
  useEffect(() => onMaybeChanged(reload), [reload])
  for (const it of loaded.body?.items ?? []) names.set(it.company_id, it.company_name)
  return [loaded, reload] as const
}

/** Whether this is the only company in this browser. Until the server says it, nobody knows. */
export function useIsOnlyHere(company: string) {
  const [{ body }, lookAgain] = useSessions()
  const isOnlyHere = body !== null && body.unanswered.length === 0 && body.items.every((it) => it.company_id === company)
  return { isOnlyHere, lookAgain }
}

function useLeavingAll(reload: () => void) {
  /** The companies that didn't answer when the person left them all. */
  const [stillIn, setStillIn] = useState<(string | null)[]>([])
  const signOut: SignOut = async (isSure = false) => {
    if (!isSure && !(await keepers.saveAll())) return 'unsaved'
    const answer = await requests.signOutOfAll()
    if (!answer.ok) return 'stayed'
    const { unanswered: left } = answer.body
    setStillIn(left.map(nameOf))
    keepers.signedOut(left)
    tellTabs()
    reload()
    return 'out'
  }
  return { ...useLeaving(signOut), stillIn }
}

const StillIn = ({ names: left }: { names: (string | null)[] }) => (
  <Notice look="bad" title={t.companies.stillIn(left)} isUrgent>
    <p>{t.companies.stillInText}</p>
  </Notice>
)

/** Whoever just left a company may think that they left them all. */
export function StillOpen({ except }: { except: string }) {
  const [{ is, body }, reload] = useSessions()
  const { leave, notice, stillIn } = useLeavingAll(reload)
  const { items = [], unanswered = [] } = body ?? {}
  const others = items.filter((it) => it.company_id !== except)
  if (stillIn.length > 0 && unanswered.length > 0) return <StillIn names={stillIn} />
  /** Saying nothing would be saying that there is none. */
  const isUnsure = is === 'failed' || unanswered.some((it) => it !== except)
  if (others.length === 0 && !isUnsure) return null
  return (
    // The cursor is already in the name, so without this whoever can't see it wouldn't hear it.
    <Notice title={others.length > 0 ? t.companies.stillOpen(others.map((it) => it.company_name)) : t.companies.mayBeOpen} isUrgent>
      {others.length > 0 && isUnsure && <p>{t.companies.mayBeOpen}.</p>}
      <p>{others.length > 0 ? t.companies.stillOpenText : t.companies.mayBeOpenText}</p>
      {notice}
      <p className="actions">
        <Button onClick={leave}>{t.companies.leaveAll}</Button>
      </p>
    </Notice>
  )
}

export function Companies({ goesOn }: { goesOn: RefObject<boolean> }) {
  const { at } = useRoute()
  const [loaded, reload] = useSessions()
  /** One text, because a new list each time would draw everything again. */
  const stuck = JSON.parse(useSyncExternalStore(keepers.subscribe, () => JSON.stringify(keepers.stuck))) as StuckIn[]
  const unsure = JSON.parse(useSyncExternalStore(keepers.subscribe, () => JSON.stringify(keepers.unsure))) as typeof keepers.unsure
  const { leave, notice, stillIn } = useLeavingAll(reload)

  useEffect(() => {
    // Whoever comes here may have just left something behind.
    void keepers.saveAll().then(() => keepers.lookAtStuck())
  }, [])

  const { body } = loaded
  const { items = [], unanswered = [] } = body ?? {}
  const isNowhere = at === 'nowhere'
  const only = !isNowhere && items.length === 1 && unanswered.length === 0 && stuck.length === 0 && unsure.length === 0 ? items[0] : undefined
  const [wasFirst] = useState(goesOn.current)
  const goesTo = wasFirst ? only?.company_id : undefined
  useEffect(() => {
    if (goesTo) go({ at: 'company', company: goesTo }, 'replace')
  }, [goesTo])

  if (!body) {
    if (loaded.is !== 'failed') return <Loading />
    return (
      <Entrance>
        <Title>{t.signIn.silent}</Title>
        <Refused {...loaded.refusal} onRetry={reload} />
      </Entrance>
    )
  }
  if (goesTo) return null
  const isNobody = items.length === 0 && unanswered.length === 0 && stuck.length === 0 && unsure.length === 0
  if (isNobody && !isNowhere) return <SignIn onSession={goesIn} />
  return (
    <Entrance>
      <Title>{isNowhere ? t.common.nowhere : t.companies.title}</Title>
      {isNowhere && <p>{t.common.nowhereText}</p>}
      {loaded.is === 'failed' && <Refused {...loaded.refusal} onRetry={reload} />}
      {unsure.map((it) => (
        <Notice key={`${it.what} ${it.company}`} title={t.companies.unsure[it.what](it.name)} isUrgent>
          <p>{t.companies.unsureText[it.what]}</p>
          <p>
            <Link className="link" to={addressOf({ at: 'company', company: it.company })}>
              {t.companies.seeUnsure}
            </Link>
          </p>
        </Notice>
      ))}
      {stuck.map((it) => (
        <Notice key={it.company} title={t.companies.stuck(it.name)} isUrgent>
          {it.why === 'gone' ? (
            <Unsaved text={it.text} />
          ) : (
            <>
              <p>{t.companies.stuckText[it.why]}</p>
              <p>
                <Link className="link" to={addressOf({ at: 'company', company: it.company })}>
                  {it.why === 'away' ? t.signIn.submit : t.companies.seeStuck}
                </Link>
              </p>
            </>
          )}
        </Notice>
      ))}
      {items.length > 0 && (
        <ul className="rows panel" aria-label={t.companies.title}>
          {items.map((it) => (
            <li key={it.company_id}>
              <Link className="row" to={addressOf({ at: 'company', company: it.company_id })}>
                <b>{it.company_name}</b>
                <span className="soft">{t.companies.as(it.company_nif, it.login, it.membership?.role ?? null)}</span>
              </Link>
            </li>
          ))}
        </ul>
      )}
      {stillIn.length > 0 && unanswered.length > 0 && <StillIn names={stillIn} />}
      {unanswered.length > 0 && stillIn.length === 0 && (
        <Notice title={t.companies.unanswered(unanswered.map(nameOf))}>
          <p>{t.companies.unansweredText}</p>
          <p className="actions">
            <Button onClick={reload}>{t.common.retry}</Button>
          </p>
        </Notice>
      )}
      {notice}
      <p className="actions">
        <Button onClick={() => go({ at: 'sign_in' })}>{isNobody ? t.signIn.submit : t.companies.another}</Button>
        {!isNobody && <Button onClick={leave}>{items.length + unanswered.length > 1 ? t.companies.leaveAll : t.common.signOut}</Button>}
      </p>
    </Entrance>
  )
}

/** The browser has this session, wherever the person is by now. Whoever went somewhere else stays there. */
export const goesIn = (session: Session, still: Still): void => {
  keeperOf(session.company_id).signedIn(session)
  tellTabs()
  still(() => go({ at: 'company', company: session.company_id }, 'replace'))
}
