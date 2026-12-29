// SPDX-License-Identifier: AGPL-3.0-or-later
// Uses the code of an invitation, or of someone who forgot the password. The code is never in the address nor
// saved in the browser.
import { useRef, useState, type FormEvent } from 'react'
import * as requests from '../contract/requests.ts'
import type { CodeUse, Problem, RedeemCode, Session } from '../contract/types.ts'
import { Button } from '../parts/button.tsx'
import { Field, PasswordField } from '../parts/field.tsx'
import { cursorAfter } from '../parts/focus.ts'
import { Notice, Refused, unsure, type Refusal } from '../parts/problem.tsx'
import { Title } from '../parts/title.tsx'
import { useTurn, type Still } from '../parts/turn.ts'
import { go } from '../route.ts'
import { t } from '../texts/index.ts'
import { Entrance } from './entrance.tsx'
import { redeemCode } from './lost.ts'
import { NewPassword } from './new-password.tsx'

type Props = { company: string; onSession: (session: Session, still: Still) => void }

export function UseCode({ company, onSession }: Props) {
  const [code, setCode] = useState('')
  const [use, setUse] = useState<CodeUse | null>(null)
  if (use) return <Redeem company={company} code={code.trim()} use={use} onSession={onSession} onBack={() => setUse(null)} />
  return <WriteCode company={company} code={code} onCode={setCode} onUse={setUse} />
}

type WriteProps = { company: string; code: string; onCode: (code: string) => void; onUse: (use: CodeUse) => void }

function WriteCode({ company, code, onCode, onUse }: WriteProps) {
  const [isWorking, setWorking] = useState(false)
  const [refusal, setRefusal] = useState<Refusal | null>(null)
  const [wasTried, setTried] = useState(false)
  const turn = useTurn('anything')
  const submit = async (event: FormEvent) => {
    event.preventDefault()
    if (isWorking) return
    setTried(true)
    if (!code.trim()) return
    setWorking(true)
    setRefusal(null)
    // Another code that they write meanwhile isn't this one.
    const still = turn.begin()
    const answer = await requests.aboutCode(company, { code: code.trim() })
    setWorking(false)
    if (answer.ok) still(() => onUse(answer.body))
    else setRefusal(unsure(answer, t.code.unsure))
  }
  return (
    <Entrance>
      <Title>{t.code.title}</Title>
      <p>{t.code.text}</p>
      {refusal && <Refused {...refusal} />}
      <form onSubmit={submit} noValidate>
        <Field
          label={t.code.label}
          value={code}
          onChange={onCode}
          error={wasTried && !code.trim() ? t.code.missing : null}
          autoComplete="one-time-code"
          autoCapitalize="none"
          spellCheck={false}
        />
        <Button look="main" type="submit" working={isWorking && t.code.working}>
          {t.code.next}
        </Button>
      </form>
      <p className="actions">
        <Button onClick={() => go({ at: 'company', company })}>{t.code.signInInstead}</Button>
      </p>
    </Entrance>
  )
}

type RedeemProps = Props & { code: string; use: CodeUse; onBack: () => void }

function Redeem({ company, code, use, onSession, onBack }: RedeemProps) {
  const [login, setLogin] = useState('')
  const [password, setPassword] = useState('')
  /** Someone who comes back and has to change the password that they had. The code waits here, and never leaves the page. */
  const [mustChange, setMustChange] = useState<Session | null>(null)
  const [wasChanged, setChanged] = useState(false)
  const [isWorking, setWorking] = useState(false)
  const [wasTried, setTried] = useState(false)
  const [result, setResult] = useState<Problem | 'silent' | null>(null)
  const form = useRef<HTMLFormElement>(null)
  const turn = useTurn()
  const isInvitation = use.for === 'invitation'
  const problem = typeof result === 'string' ? null : result

  const errorOf = (name: 'login' | 'password', value: string) => {
    if (wasTried && !value.trim()) return t.password.missing
    if (name === 'login' && problem?.code === 'login_taken') return problem.detail
    return problem?.errors.find((it) => it.field === name)?.detail
  }
  const submit = async (event: FormEvent) => {
    event.preventDefault()
    if (isWorking) return
    setTried(true)
    if (!password || (isInvitation && !login.trim())) return
    const body: RedeemCode = isInvitation
      ? { action: 'join', code, login: login.trim(), password }
      : { action: 'recover', code, password }
    setWorking(true)
    setResult(null)
    const still = turn.begin()
    const cursor = cursorAfter()
    const done = await redeemCode(requests, company, body, use.for === 'recovery' ? use.login : login.trim())
    if (done.is === 'done') return onSession(done.session, still)
    // It was done. Signing in with what they chose is the next step, and the code has no more use.
    if (done.is === 'sign_in') return void still(() => go({ at: 'company', company }, 'replace'))
    if (done.is === 'refused' && done.problem.code === 'must_change_password') {
      const old = await requests.signIn(company, { login: login.trim(), password })
      setWorking(false)
      if (old.ok) return setMustChange(old.body)
    }
    setWorking(false)
    setResult(done.is === 'refused' ? done.problem : 'silent')
    cursor(() => form.current?.querySelector<HTMLInputElement>('input[aria-invalid=true]'))
  }
  if (mustChange) {
    return (
      <NewPassword
        session={mustChange}
        onSession={onSession}
        onAway={() => setMustChange(null)}
        onSignOut={async () => {
          await requests.signOut(mustChange.entry, company)
          setMustChange(null)
          return 'out'
        }}
        onChanged={(now) => {
          setPassword(now)
          setChanged(true)
          setMustChange(null)
        }}
      />
    )
  }
  const isInField = problem?.code === 'login_taken' || problem?.code === 'invalid_fields'

  return (
    <Entrance>
      <Title>{use.for === 'invitation' ? t.code.invitation(use.company_name) : t.code.recovery}</Title>
      <p>{use.for === 'invitation' ? t.code.invitationFor(use.name) : t.code.recoveryText(use.login)}</p>
      {isInvitation && !wasChanged && <p className="soft">{t.code.comesBack}</p>}
      {wasChanged && !problem && (
        <Notice look="plain">
          <p>{t.code.wasChanged}</p>
        </Notice>
      )}
      {problem && !isInField && <Refused {...unsure({ problem }, 'isRepeat' in problem ? t.code.mayBeUsed(isInvitation) : t.code.unsure)} />}
      {result === 'silent' && (
        <Notice isUrgent>
          <p>{t.code.silent(isInvitation)}</p>
        </Notice>
      )}
      <form ref={form} onSubmit={submit} noValidate>
        {isInvitation && (
          <Field
            label={t.code.login}
            name="login"
            value={login}
            onChange={setLogin}
            hint={t.code.loginHint}
            error={errorOf('login', login)}
            autoComplete="username"
            autoCapitalize="none"
            spellCheck={false}
          />
        )}
        {use.for === 'recovery' && (
          <input type="text" name="login" value={use.login} autoComplete="username" readOnly hidden />
        )}
        <PasswordField
          label={isInvitation ? t.code.password : t.password.new}
          name="password"
          value={password}
          onChange={setPassword}
          hint={t.code.passwordHint}
          error={errorOf('password', password)}
          autoComplete="new-password"
        />
        <Button look="main" type="submit" working={isWorking && t.code.working}>
          {isInvitation ? t.code.join : t.code.recover}
        </Button>
      </form>
      <p className="actions">
        <Button onClick={onBack}>{t.common.back}</Button>
      </p>
    </Entrance>
  )
}
