// SPDX-License-Identifier: AGPL-3.0-or-later
// Who is in the company, and the invitations that nobody accepted. Only for administrators, as in the server.
import { useEffect, useRef, useState } from 'react'
import { serverNow } from '../call.ts'
import { usePlaceOf } from '../company/place.tsx'
import * as requests from '../contract/requests.ts'
import type { Day, Invitation, Person } from '../contract/types.ts'
import { dayOf } from '../days.ts'
import { Button } from '../parts/button.tsx'
import { useLoaded } from '../parts/loaded.ts'
import { Notice, Refused, type Refusal } from '../parts/problem.tsx'
import { Link } from '../parts/link.tsx'
import { Loading, Title } from '../parts/title.tsx'
import { useTurn } from '../parts/turn.ts'
import { addressOf, go } from '../route.ts'
import { useMine } from '../session/mine.ts'
import { t } from '../texts/index.ts'
import { GivenCode, type Given } from './given.tsx'
import { isSameCode } from './user-code.ts'

export function NotForYou() {
  const { company } = usePlaceOf()
  return (
    <main className="page narrow">
      <Title>{t.people.title}</Title>
      <p>{t.people.notAllowed}</p>
      <p className="actions">
        <Button onClick={() => go({ at: 'company', company })}>{t.document.toList}</Button>
      </p>
    </main>
  )
}

/** The only one who can still give anyone access. One who can't sign in doesn't count, as in the server. */
export const isAlone = (people: Person[]): boolean => people.filter((it) => it.role === 'admin' && it.can_sign_in).length === 1

type What = 'code' | 'withdraw'
/** What became of an invitation, when the row that would say it is no longer there. */
type News = { about: Invitation; is: 'withdrawn' | 'came_in' | 'gone' | 'changed' }

export function PeopleScreen() {
  const { company, role, userCode, details, ask, askMine } = usePlaceOf()
  const isAdmin = role === 'admin'
  const [loaded, reload] = useLoaded(isAdmin ? 'people' : null, () => ask((entry) => requests.listPeople(entry, company)))
  /** What someone wants to do with an invitation, before doing it. */
  const [asked, setAsked] = useState<{ id: string; what: What } | null>(null)
  const [workingOn, setWorkingOn] = useState<string | null>(null)
  /** It's said of the one that it's about, whatever they opened meanwhile. */
  const [failed, setFailed] = useState<{ about: Invitation; what: What; refusal: Refusal } | null>(null)
  const [given, setGiven] = useMine<Given>()
  const [isHeld, setHeld] = useState(false)
  const [news, setNews] = useState<News | null>(null)
  const turn = useTurn()
  /** The row that they pressed is gone, and with many of them this is far above. */
  const said = useRef<HTMLDivElement>(null)
  useEffect(() => {
    if (news) said.current?.scrollIntoView({ block: 'center' })
  }, [news])
  const text = t.people
  if (!isAdmin) return <NotForYou />
  const people = loaded.body
  if (given) {
    const inviter = people?.items.find((it) => it.user_code === userCode)?.name ?? userCode
    const done = () => {
      setGiven(null)
      void reload()
    }
    return <GivenCode given={given} inviter={inviter} onDone={done} />
  }

  /** `null` if it's still there, as they saw it. Someone may have used it, or another administrator changed it. */
  const whatBecameOf = async (about: Invitation): Promise<News['is'] | Refusal | null> => {
    const now = await ask((entry) => requests.listPeople(entry, company))
    if (!now.ok) return now
    const it = now.body.invitations.find((it) => isSameCode(it.user_code, about.user_code))
    if (it) return it.name === about.name && it.role === about.role ? null : 'changed'
    return now.body.items.some((it) => isSameCode(it.user_code, about.user_code)) ? 'came_in' : 'gone'
  }
  const giveAnother = async (about: Invitation): Promise<void> => {
    const still = turn.begin()
    const { user_code, name, role } = about
    // Asking for a code makes the invitation again if there is none, and nobody wanted that.
    let is = await whatBecameOf(about)
    if (is === null) {
      // With the same three it's the same invitation, with another code.
      const answer = await askMine((entry, signal) => requests.invitePerson(entry, company, { user_code, name, role }, signal), { setHeld })
      setHeld(false)
      if (answer.ok) {
        setAsked(null)
        return void still(() => setGiven({ code: answer.body, name, for: role }))
      }
      const code = answer.problem?.code
      is = code === 'user_code_taken' ? 'came_in' : code === 'already_invited' ? 'changed' : answer
    }
    if (typeof is === 'object') return setFailed({ about, what: 'code', refusal: is })
    setAsked(null)
    setNews({ about, is })
    await reload()
  }
  const withdraw = async (about: Invitation): Promise<void> => {
    const answer = await ask((entry) => requests.withdrawInvitation(entry, company, about.id))
    // Also after a refusal: someone may have used it, and then the person is in the list above.
    await reload()
    if (answer.ok) {
      setAsked((now) => (now?.id === about.id ? null : now))
      setNews({ about, is: 'withdrawn' })
    } else if (answer.problem?.code === 'invitation_used') setNews({ about, is: 'came_in' })
    else setFailed({ about, what: 'withdraw', refusal: answer })
  }
  const act = async (it: Invitation, what: What) => {
    if (workingOn !== null) return
    setWorkingOn(it.id)
    setFailed(null)
    setNews(null)
    await (what === 'code' ? giveAnother : withdraw)(it)
    setWorkingOn(null)
  }
  const here = people?.items.filter((it) => !it.has_left) ?? []
  const left = people?.items.filter((it) => it.has_left) ?? []
  const invitations = people?.invitations ?? []
  const now = Date.now() / 1000
  /** Another administrator may have invited the same person meanwhile, with a code that still works. */
  const hasAnother = news?.is === 'withdrawn' && invitations.some((it) => isSameCode(it.user_code, news.about.user_code))
  return (
    <main className="page">
      <div className="heading">
        <Title>{text.title}</Title>
        <Button look="main" onClick={() => go({ at: 'invite', company })}>
          {text.invite}
        </Button>
      </div>
      {loaded.is === 'failed' && <Refused {...loaded.refusal} onRetry={() => void reload()} />}
      {loaded.is === 'loading' && people === null && <Loading />}
      {people && (
        <>
          {isAlone(here) && (
            <Notice look="plain" title={text.alone}>
              <p>{text.aloneText}</p>
            </Notice>
          )}
          <List people={here} userCode={userCode} />
          {(invitations.length > 0 || news) && <h2 className="second">{text.invitations}</h2>}
          {news && (
            <div ref={said}>
              <Notice look="plain" isUrgent>
                <p>
                  {text.news[news.is](news.about.name)} {hasAnother && text.hasAnother}
                </p>
              </Notice>
            </div>
          )}
          {invitations.length > 0 && (
            <ul className="panel rows">
              {invitations.map((it) => {
                const until = t.moment(dayOf(it.ends_at, details.time_zone), t.hour(it.ends_at, details.time_zone))
                const isMine = asked?.id === it.id
                return (
                  <li key={it.id}>
                    <div className="row">
                      <b>{it.name}</b>
                      <span className="side">{t.roles[it.role]}</span>
                      <span className="soft">
                        {it.user_code} · {it.ends_at < now ? text.ended(until) : text.until(until)}
                      </span>
                      {failed?.about.id === it.id && (
                        <div className="whole">
                          <Failed what={failed.what} refusal={failed.refusal} />
                        </div>
                      )}
                      {isMine ? (
                        <div className="whole">
                          <p>{asked.what === 'code' ? text.newCodeText : text.withdrawText}</p>
                          {isHeld && workingOn === it.id && <p role="status">{t.given.held}</p>}
                          <p className="actions">
                            <Button look={asked.what === 'code' ? 'neutral' : 'danger'} isOff={workingOn !== null} working={workingOn === it.id && t.common.working} onClick={() => void act(it, asked.what)}>
                              {asked.what === 'code' ? text.newCode : text.withdraw}
                            </Button>
                            <Button onClick={() => setAsked(null)}>{t.common.cancel}</Button>
                          </p>
                        </div>
                      ) : (
                        <p className="whole actions">
                          <Button look="link" onClick={() => setAsked({ id: it.id, what: 'code' })}>
                            {text.newCode}
                            <span className="only-read"> {it.name}</span>
                          </Button>
                          <Button look="link" onClick={() => setAsked({ id: it.id, what: 'withdraw' })}>
                            {text.withdraw}
                            <span className="only-read"> {it.name}</span>
                          </Button>
                        </p>
                      )}
                    </div>
                  </li>
                )
              })}
            </ul>
          )}
          {/* The row is no longer there to say it. */}
          {failed && !invitations.some((it) => it.id === failed.about.id) && <Failed what={failed.what} refusal={failed.refusal} name={failed.about.name} />}
          {left.length > 0 && (
            <>
              <h2 className="second">{text.left}</h2>
              <p className="soft">{text.leftText}</p>
              <List people={left} userCode={userCode} />
            </>
          )}
        </>
      )}
      <p className="actions">
        <Button onClick={() => go({ at: 'company', company })}>{t.document.toList}</Button>
      </p>
    </main>
  )
}

function Failed({ what, refusal, name }: { what: What; refusal: Refusal; name?: string }) {
  return <Refused {...refusal} {...(name && { title: name })} {...(refusal.problem === null && !refusal.outdated && { text: t.people.lost[what] })} />
}

/** Someone new stands out. Nobody says that they don't know who invited them: it can also be whoever runs the installation. */
export function CameIn({ person: { joined_at: at, invited_by: by } }: { person: Person }) {
  const { details, userCode } = usePlaceOf()
  if (at === null) return null
  const [day, today] = [at, serverNow() ?? Date.now() / 1000].map((it) => dayOf(it, details.time_zone)) as [Day, Day]
  return <span className="soft">{t.people.cameIn(day, day.slice(0, 4) !== today.slice(0, 4), by === null ? null : by === userCode ? 'me' : { code: by })}</span>
}

export function List({ people, userCode }: { people: Person[]; userCode: string }) {
  const { company } = usePlaceOf()
  const text = t.people
  return (
    <ul className="panel rows">
      {people.map((it) => (
        <li key={it.id}>
          {it.has_left ? (
            <div className="row">
              <b>{it.name}</b>
              <span className="soft">{it.user_code}</span>
            </div>
          ) : (
            <Link className="row" to={addressOf({ at: 'person', company, id: it.id })}>
              <b>
                {it.name}
                {it.user_code === userCode && <span className="soft"> {text.you}</span>}
              </b>
              <span className="side">{t.roles[it.role]}</span>
              <span className="soft">
                {it.user_code}
                {!it.can_sign_in && ` · ${text.cannotSignIn}`}
              </span>
              <CameIn person={it} />
            </Link>
          )}
        </li>
      ))}
    </ul>
  )
}
