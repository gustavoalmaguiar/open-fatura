// SPDX-License-Identifier: AGPL-3.0-or-later
// One person of the company: what they may do, their access, and taking them out (docs/contrato.md, "Pessoas"). Someone who can't sign in
// is asked about by what happened, and not by which request to make: a code for whoever forgot the password isn't enough if someone else
// knows it.
import { useState, type FormEvent } from 'react'
import { usePlaceOf } from '../company/place.tsx'
import * as requests from '../contract/requests.ts'
import type { NewCode, Person, Role } from '../contract/types.ts'
import type { AnyAnswer } from '../draft/saver.ts'
import { Button } from '../parts/button.tsx'
import { Field, Radios } from '../parts/field.tsx'
import { useLoaded } from '../parts/loaded.ts'
import { Notice, Refused, type Refusal } from '../parts/problem.tsx'
import { Loading, Title } from '../parts/title.tsx'
import { useTurn } from '../parts/turn.ts'
import { go } from '../route.ts'
import { useMine } from '../session/mine.ts'
import { t } from '../texts/index.ts'
import { GivenCode, type Given } from './given.tsx'
import { CameIn, isAlone, List, NotForYou } from './people.tsx'

export function PersonScreen({ id }: { id: string }) {
  const { company, role, userCode, ask } = usePlaceOf()
  const isAdmin = role === 'admin'
  const [loaded, reload] = useLoaded(isAdmin ? 'people' : null, () => ask((entry) => requests.listPeople(entry, company)))
  const [given, setGiven] = useMine<Given>()
  /** The code was here, and went away with the session or the page. */
  const [wasGiven, setWasGiven] = useState(false)
  /** What the server already did here, and to which revision. It's true even if the list can't be read after it. */
  const [done, setDone] = useState<Done | null>(null)
  const isDone = (it: Person) => done !== null && it.id === id && it.revision <= done.to
  const people = (loaded.body?.items ?? []).map((it) => (isDone(it) ? { ...it, ...done?.change } : it))
  const person = people.find((it) => it.id === id)
  const text = t.person
  if (!isAdmin) return <NotForYou />
  if (given) {
    const inviter = people.find((it) => it.user_code === userCode)?.name ?? userCode
    return <GivenCode given={given} inviter={inviter} onDone={() => {
          setWasGiven(false)
          setGiven(null)
        }}
      />
  }
  const back = (
    <p className="actions">
      <Button onClick={() => go({ at: 'people', company })}>{t.people.title}</Button>
    </p>
  )
  if (!person) {
    return (
      <main className="page narrow">
        {loaded.is === 'loading' ? (
          <Loading />
        ) : loaded.is === 'failed' ? (
          <Refused {...loaded.refusal} onRetry={() => void reload()} />
        ) : (
          <>
            <Title>{text.nobody}</Title>
            {back}
          </>
        )}
      </main>
    )
  }
  if (person.has_left) {
    return (
      <main className="page narrow">
        <Title key="left">{text.left(person.name)}</Title>
        <p>{text.leftText}</p>
        <p>{text.leftKnown}</p>
        <section className="invite" aria-labelledby="here">
          <h2 id="here">{text.here}</h2>
          <p>{text.hereText}</p>
          {loaded.is === 'failed' ? (
            <Refused {...loaded.refusal} onRetry={() => void reload()} />
          ) : (
            <List people={byRole(people.filter((it) => !it.has_left))} userCode={userCode} />
          )}
        </section>
        <p className="actions">
          <Button onClick={() => go({ at: 'people', company })}>{t.people.title}</Button>
          <Button onClick={() => go({ at: 'company', company })}>{t.document.toList}</Button>
        </p>
      </main>
    )
  }
  const isMe = person.user_code === userCode
  /** The company would have nobody left who can give access to anyone. The server refuses it, and here it's said before. */
  const hasToStay = person.role === 'admin' && person.can_sign_in && isAlone(people)
  return (
    <main className="page narrow">
      <Title>{person.name}</Title>
      <p className="soft">
        {text.code(person.user_code)}
        {!person.can_sign_in && ` · ${t.people.cannotSignIn}`}
        <br />
        <CameIn person={person} />
      </p>
      {wasGiven && (
        <Notice isUrgent>
          <p>{text.gone}</p>
        </Notice>
      )}
      {hasToStay && (
        <Notice look="plain" title={t.people.alone}>
          <p>{text.hasToStay}</p>
        </Notice>
      )}
      <Change person={person} hasToStay={hasToStay} isMe={isMe} reload={reload} setDone={setDone} />
      {!isMe && (
        <Access
          person={person}
          setGiven={(it) => {
            setWasGiven(true)
            setGiven(it)
          }}
          reload={reload}
        />
      )}
      {!hasToStay && <Remove person={person} isMe={isMe} reload={reload} setDone={setDone} />}
      {back}
    </main>
  )
}

type Done = { to: number; change: Partial<Person> }
type PartProps = { person: Person; reload: () => Promise<void> }
type ChangeProps = PartProps & { isMe: boolean; setDone: (done: Done) => void }

/** Whoever can give access to others comes first, and then whoever came last: it's where someone that nobody knows is. */
const byRole = (people: Person[]): Person[] =>
  [...people].sort((one, other) => Number(other.role === 'admin') - Number(one.role === 'admin') || (other.joined_at ?? 0) - (one.joined_at ?? 0))

/** Someone else changed them since they were read. The page already has them as they are now, and the person says again what they want. */
const isOld = (refusal: Refusal | null) => refusal?.problem?.code === 'changed_meanwhile'
/** Another administrator may have taken them out, and then this isn't about what was asked for. */
const maybeLeft = (refusal: Refusal) => refusal.problem?.code === 'not_found'

function Change({ person, hasToStay, isMe, reload, setDone }: ChangeProps & { hasToStay: boolean }) {
  const { company, ask, look } = usePlaceOf()
  /** Only what they wrote. The rest is always as the server has it. */
  const [name, setName] = useState<string | null>(null)
  const [role, setRole] = useState<Role | null>(null)
  const [isWorking, setWorking] = useState(false)
  const [refusal, setRefusal] = useState<Refusal | null>(null)
  const [wasSaved, setSaved] = useState(false)
  const text = t.person
  const now = { name: (name ?? person.name).trim(), role: role ?? person.role }
  const isSame = now.name === person.name && now.role === person.role
  const change = (act: () => void) => {
    act()
    setSaved(false)
  }
  const save = async (event: FormEvent) => {
    event.preventDefault()
    if (isWorking || isSame) return
    setWorking(true)
    setRefusal(null)
    const answer: AnyAnswer<{ revision: number }> = await ask((entry) => requests.changePerson(entry, company, person.id, person.revision, now))
    if (answer.ok) setDone({ to: person.revision, change: { ...now, revision: answer.body.revision } })
    // Whoever changes their own role finds out now what they may still do.
    if (answer.ok && isMe) await look()
    if (answer.ok || isOld(answer) || maybeLeft(answer)) await reload()
    setWorking(false)
    if (!answer.ok) return setRefusal(answer)
    setName(null)
    setRole(null)
    setSaved(true)
  }
  const nameError = !now.name ? t.invite.missing.name : refusal?.problem?.errors.find((it) => it.field === 'name')?.detail
  const losesRole = person.role === 'admin' && now.role !== 'admin'
  return (
    <form className="invite" onSubmit={save} noValidate>
      <Field label={t.invite.name} value={name ?? person.name} onChange={(it) => change(() => setName(it))} error={nameError} autoComplete="off" />
      {!hasToStay && (
        <Radios
          label={text.can}
          value={now.role}
          options={(['reader', 'member', 'admin'] as const).map((value) => ({ value, label: t.roles[value] }))}
          onChange={(it) => change(() => setRole(it))}
          hint={t.invite.can[now.role]}
        />
      )}
      {losesRole && <p>{text.losesRole(isMe)}</p>}
      {refusal && !nameError && (isOld(refusal) ? <Meanwhile person={person} /> : <Refused {...refusal} />)}
      {wasSaved && <p role="status">{text.saved}</p>}
      <p className="actions">
        <Button look="main" type="submit" isOff={isSame} working={isWorking && t.common.working}>
          {text.save}
        </Button>
      </p>
    </form>
  )
}

function Meanwhile({ person }: { person: Person }) {
  return (
    <Notice isUrgent>
      <p>{t.person.meanwhile(person.name, t.roles[person.role])}</p>
    </Notice>
  )
}

const HAPPENED = ['forgot', 'known', 'time'] as const
type Happened = (typeof HAPPENED)[number]

function Access({ person, setGiven, reload }: PartProps & { setGiven: (given: Given) => void }) {
  const { company, ask, askMine } = usePlaceOf()
  const [happened, setHappened] = useState<Happened | null>(null)
  const [workingOn, setWorkingOn] = useState<Happened | null>(null)
  /** Of what was asked for, whatever they choose meanwhile. Without a refusal, it was done. */
  const [became, setBecame] = useState<{ of: 'forgot' | 'time'; refusal: Refusal | null } | null>(null)
  const [isHeld, setHeld] = useState(false)
  const turn = useTurn()
  const text = t.person.access
  const act = async (what: 'forgot' | 'time') => {
    if (workingOn !== null) return
    setWorkingOn(what)
    setBecame(null)
    const still = turn.begin()
    const answer: AnyAnswer<NewCode | null> =
      what === 'forgot'
        ? await askMine((entry, signal) => requests.offerRecovery(entry, company, person.id, signal), { setHeld })
        : await ask((entry) => requests.requireNewPassword(entry, company, person.id))
    if (!answer.ok && maybeLeft(answer)) await reload()
    setWorkingOn(null)
    setHeld(false)
    if (!answer.ok) return setBecame({ of: what, refusal: answer })
    const code = answer.body
    if (code === null) return setBecame({ of: what, refusal: null })
    still(() => setGiven({ code, name: person.name, for: 'recovery' }))
  }
  return (
    <section className="invite" aria-labelledby="access">
      <h2 id="access">{text.title}</h2>
      <Radios
        label={text.what}
        value={happened}
        options={HAPPENED.map((value) => ({ value, label: text.happened[value] }))}
        onChange={setHappened}
      />
      {happened === 'known' && (
        <Notice title={text.knownTitle}>
          <ol>
            {text.known.map((it) => (
              <li key={it}>{it}</li>
            ))}
          </ol>
        </Notice>
      )}
      {(happened === 'forgot' || happened === 'time') && (
        <>
          <p>
            {text.then[happened]}
            {happened === 'time' && person.role === 'admin' && ` ${t.person.losesRole(false)}`}
          </p>
          <p className="actions">
            <Button isOff={workingOn !== null} working={workingOn === happened && t.common.working} onClick={() => void act(happened)}>
              {text.button[happened]}
            </Button>
          </p>
        </>
      )}
      {isHeld && <p role="status">{t.given.held}</p>}
      {became?.refusal && (
        <Refused
          title={text.button[became.of]}
          {...became.refusal}
          {...(became.refusal.problem === null && !became.refusal.outdated && { text: text.lost[became.of] })}
        />
      )}
      {became && !became.refusal && <p role="status">{text.asked}</p>}
    </section>
  )
}

function Remove({ person, isMe, reload, setDone }: ChangeProps) {
  const { company, ask, look } = usePlaceOf()
  const [isAsking, setAsking] = useState(false)
  const [isWorking, setWorking] = useState(false)
  const [refusal, setRefusal] = useState<Refusal | null>(null)
  const text = t.person.remove
  const remove = async () => {
    if (isWorking) return
    setWorking(true)
    setRefusal(null)
    const answer: AnyAnswer<unknown> = await ask((entry) => requests.removePerson(entry, company, person.id, person.revision))
    if (answer.ok) setDone({ to: person.revision, change: { has_left: true, can_sign_in: false } })
    if (answer.ok && isMe) await look()
    else if (answer.ok || isOld(answer) || maybeLeft(answer)) await reload()
    setWorking(false)
    if (!answer.ok) setRefusal(answer)
  }
  return (
    <section className="invite" aria-labelledby="remove">
      <h2 id="remove">{text.title}</h2>
      {isAsking ? (
        <>
          <ul>
            {text.what(isMe, person.role === 'admin').map((it) => (
              <li key={it}>{it}</li>
            ))}
          </ul>
          {refusal && (isOld(refusal) ? <Meanwhile person={person} /> : <Refused {...refusal} {...(refusal.problem === null && !refusal.outdated && { text: text.lost })} />)}
          <p className="actions">
            <Button look="danger" working={isWorking && t.common.working} onClick={() => void remove()}>
              {isMe ? text.buttonMe : text.button(person.name)}
            </Button>
            <Button onClick={() => setAsking(false)}>{t.common.cancel}</Button>
          </p>
        </>
      ) : (
        <p className="actions">
          <Button onClick={() => setAsking(true)}>{isMe ? text.askMe : text.ask}</Button>
        </p>
      )}
    </section>
  )
}
