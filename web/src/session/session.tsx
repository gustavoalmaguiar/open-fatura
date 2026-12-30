// SPDX-License-Identifier: AGPL-3.0-or-later
// The only place that knows about sessions, and about which companies there are. Each company has its own session, and
// the same name in two of them is two accounts. What is inside a company gets a `Member`, and asks everything through
// it, without knowing that there are others.
import { createContext, useContext, useEffect, useMemo, useRef, useState, useSyncExternalStore, type ReactNode } from 'react'
import * as requests from '../contract/requests.ts'
import type { Role, Session } from '../contract/types.ts'
import { Button } from '../parts/button.tsx'
import { IsHidden } from '../parts/contact.tsx'
import { useAskBeforeLeaving } from '../parts/leaving.ts'
import { MayBeOut } from '../parts/may-be-out.tsx'
import { Refused } from '../parts/problem.tsx'
import { Loading, Title } from '../parts/title.tsx'
import { beginTurn, type Still } from '../parts/turn.ts'
import { go, useRoute } from '../route.ts'
import { t } from '../texts/index.ts'
import { Changed } from './changed.tsx'
import { Companies, goesIn, StillOpen } from './companies.tsx'
import { UseCode } from './code.tsx'
import { Entrance } from './entrance.tsx'
import { Gone } from './gone.tsx'
import type { Person } from './keeper.ts'
import { keeperOf, keepers } from './keepers.ts'
import type { SignOut } from './leaving.tsx'
import { NewPassword } from './new-password.tsx'
import { SignIn } from './sign-in.tsx'
import { onMaybeChanged, tellTabs } from './tabs.ts'

/** Someone in a company, which always comes from the address. */
export type Member = Person & {
  company: string
  /** Goes in the documents that they issue. */
  userCode: string
  role: Role
  signOut: SignOut
}

const MemberContext = createContext<Member | null>(null)

export function useMember(): Member {
  const member = useContext(MemberContext)
  if (!member) throw new Error('outside a company')
  return member
}

/** Leaves this company, and stays at its door: whoever comes next signs in there without writing its NIF. */
const signOutOf = (company: string): SignOut => async (isSure = false) => {
  const still = beginTurn('another company')
  const keeper = keeperOf(company)
  const { entry } = keeper
  if (!isSure && !(await keeper.saveAll())) return 'unsaved'
  // It changed while this was saving, and nobody signs out someone that they didn't mean to.
  if (entry === null || keeper.entry !== entry) return 'out'
  const answer = await requests.signOut(entry, company)
  if (!answer.ok && answer.problem?.code === 'other_entry') {
    await keeper.look()
    return 'out'
  }
  if (!answer.ok) return 'stayed'
  keeper.signedOut()
  tellTabs()
  still(() => go({ at: 'company', company }, 'replace'))
  return 'out'
}

/** Shows what is inside a company to whoever can be there, and before that what is missing to get in. */
export function SessionGate({ children }: { children: ReactNode }) {
  useAskBeforeLeaving(() => keepers.hasUnsaved)
  const route = useRoute()
  /** Whoever is in only one company goes straight there when the page opens, but can still come back to the list. */
  const goesOn = useRef(true)
  const isElsewhere = route.at !== 'companies'
  useEffect(() => {
    if (isElsewhere) goesOn.current = false
  }, [isElsewhere])

  if (route.at === 'companies' || route.at === 'nowhere') return <Companies goesOn={goesOn} />
  if (route.at === 'sign_in') return <SignIn onSession={goesIn} onList={() => go({ at: 'companies' })} />
  const { company } = route
  if (route.at === 'code') return <UseCode key={company} company={company} onSession={goesIn} />
  return (
    <Door key={company} company={company}>
      {children}
    </Door>
  )
}

function Door({ company, children }: { company: string; children: ReactNode }) {
  const keeper = keeperOf(company)
  const state = useSyncExternalStore(keeper.subscribe, () => keeper.state)
  /** What someone was doing in the last session of this page stays where it was, but can't be seen. */
  const [turn, setTurn] = useState(0)
  /** The entry of someone else that whoever was here before is going to replace with their own. */
  const [signsIn, setSignsIn] = useState<string | null>(null)

  useEffect(() => {
    void keeper.open()
    return onMaybeChanged(() => void keeper.look())
  }, [keeper])

  /** Whoever comes next never goes on from where the other one was, or a sale of one goes out in the name of the other. */
  const startAgain = (still: Still) => {
    setTurn(turn + 1)
    still(() => go({ at: 'company', company }, 'replace'))
  }
  /** Someone left through here, so they have to know where they are still signed in. */
  const [hasLeft, setHasLeft] = useState(false)
  const signOut = useMemo<SignOut>(() => {
    const leave = signOutOf(company)
    return async (isSure) => {
      const left = await leave(isSure)
      if (left === 'out') setHasLeft(true)
      return left
    }
  }, [company])
  const onSession = (it: Session) => {
    setHasLeft(false)
    keeper.signedIn(it)
    tellTabs()
  }
  const onList = () => go({ at: 'companies' })
  const onCode = () => go({ at: 'code', company })

  if (state.is === 'reading') return <Loading />
  if (state.is === 'silent') {
    return (
      <Entrance>
        <Title>{t.signIn.silent}</Title>
        <Refused problem={state.problem} onRetry={() => void keeper.open()}>
          <MayBeOut />
        </Refused>
        <p className="actions">
          <Button onClick={onList}>{t.account.change}</Button>
        </p>
      </Entrance>
    )
  }
  if (state.is === 'signed_out') {
    return <SignIn company={company} onSession={onSession} onList={onList} onCode={onCode} aside={hasLeft && <StillOpen except={company} />} />
  }

  const { session } = state
  const isAway = state.is !== 'signed_in' || session.must_change_password
  const missing = () => {
    if (state.is === 'gone') return <Gone company={company} />
    if (state.is === 'ended') {
      return (
        <SignIn
          company={company}
          before={session.login}
          onSession={onSession}
          onLeave={() => {
            startAgain(beginTurn('another company'))
            keeper.signedOut()
          }}
        />
      )
    }
    if (state.is !== 'changed') {
      return <NewPassword session={session} onSession={onSession} onAway={() => void keeper.look()} onSignOut={signOut} />
    }
    const { now } = state
    if (signsIn === now.entry) return <SignIn company={company} before={session.login} onSession={onSession} onBack={() => setSignsIn(null)} />
    return (
      <Changed
        before={session.login}
        now={now.login}
        hasUnsaved={keeper.hasUnsaved}
        onSignIn={async () => {
          // If she already came back, nobody asks for her password.
          await keeper.look()
          setSignsIn(now.entry)
        }}
        onGoOn={() => {
          const still = beginTurn('another company')
          return keeper.goOn(() => startAgain(still))
        }}
      />
    )
  }
  return (
    <>
      {isAway && missing()}
      {/* While they are away nobody sees what is here, and nothing of it is lost. */}
      <Kept key={turn} isAway={isAway}>
        <Inside company={company} session={session} signOut={signOut}>
          {children}
        </Inside>
      </Kept>
    </>
  )
}

function Kept({ isAway, children }: { isAway: boolean; children: ReactNode }) {
  const lastFocus = useRef<HTMLElement | null>(null)
  const wasAway = useRef(false)
  useEffect(() => {
    if (wasAway.current && !isAway) lastFocus.current?.focus()
    wasAway.current = isAway
  }, [isAway])
  return (
    <IsHidden value={isAway}>
      <div className="kept" hidden={isAway} onFocus={(event) => (lastFocus.current = event.target)}>
        {children}
      </div>
    </IsHidden>
  )
}

type InsideProps = { company: string; session: Session; signOut: SignOut; children: ReactNode }

/** Whoever has to change the password has no role until they do it, so this remembers the last one. */
function Inside({ company, session, signOut, children }: InsideProps) {
  const known = useRef(session.membership)
  known.current = session.membership ?? known.current
  const role = known.current?.role
  const userCode = known.current?.user_code
  const member = useMemo<Member | null>(
    () => {
      if (!role || userCode === undefined) return null
      const person = keeperOf(company).person()
      // Whoever goes to another company is no longer the one who asked, also with this session still open.
      const askMine: Member['askMine'] = (request, around) => person.askMine(request, { ...around, isThere: beginTurn('another company') })
      return { company, userCode, role, ...person, askMine, signOut }
    },
    [company, session.login, userCode, role, signOut],
  )
  return member && <MemberContext value={member}>{children}</MemberContext>
}
