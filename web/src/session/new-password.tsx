// SPDX-License-Identifier: AGPL-3.0-or-later
import { useRef, useState, type FormEvent } from 'react'
import * as requests from '../contract/requests.ts'
import type { Problem, Session } from '../contract/types.ts'
import { Button } from '../parts/button.tsx'
import { PasswordField } from '../parts/field.tsx'
import { cursorAfter } from '../parts/focus.ts'
import { Notice, Refused } from '../parts/problem.tsx'
import { Title } from '../parts/title.tsx'
import { useTurn, type Still } from '../parts/turn.ts'
import { t } from '../texts/index.ts'
import { Entrance } from './entrance.tsx'
import { useLeaving, type SignOut } from './leaving.tsx'
import { changePassword } from './lost.ts'

type Props = {
  session: Session
  onSession: (session: Session, still: Still) => void
  /** The session is no longer this one. */
  onAway: () => void
  onSignOut: SignOut
  /** For someone who only changes it to do something else next, who may have no session after it. */
  onChanged?: (password: string) => void
}

/** Someone asked for another password, and nothing else works until it changes. */
export function NewPassword({ session, onSession, onAway, onSignOut, onChanged }: Props) {
  const { login } = session
  const [current, setCurrent] = useState('')
  const [next, setNext] = useState('')
  const [isWorking, setWorking] = useState(false)
  const [wasTried, setTried] = useState(false)
  const [result, setResult] = useState<Problem | 'silent' | 'unchanged' | 'sign_in' | null>(null)
  const form = useRef<HTMLFormElement>(null)
  const { leave, notice } = useLeaving(onSignOut)
  const problem = result === null || typeof result === 'string' ? null : result

  const errorOf = (name: 'current' | 'new', value: string) => {
    if (wasTried && !value) return t.password.missing
    if (name === 'current' && problem?.code === 'wrong_password') return problem.detail
    return problem?.errors.find((it) => it.field === name)?.detail
  }
  const turn = useTurn()
  const submit = async (event: FormEvent) => {
    event.preventDefault()
    if (isWorking) return
    setTried(true)
    if (!current || !next) return
    setWorking(true)
    setResult(null)
    const still = turn.begin()
    const cursor = cursorAfter()
    const done = await changePassword(requests, session, { current, new: next })
    if (onChanged && (done.is === 'done' || done.is === 'sign_in')) return void still(() => onChanged(next))
    if (done.is === 'done') return onSession(done.session, still)
    setWorking(false)
    // From here on, the requests are of the session that the browser has now.
    if (done.is === 'unchanged') onSession(done.session, still)
    const isAway = done.is === 'refused' && (done.problem.code === 'other_entry' || done.problem.code === 'signed_out')
    if (isAway || done.is === 'sign_in') still(onAway)
    setResult(done.is === 'refused' ? done.problem : done.is)
    const isCurrent = done.is === 'refused' && done.problem.code === 'wrong_password'
    cursor(() => form.current?.querySelector<HTMLInputElement>(`input[name=${isCurrent ? 'current' : 'new'}]`))
  }
  const isInField = problem?.code === 'wrong_password' || problem?.code === 'invalid_fields'

  return (
    <Entrance>
      <Title>{t.password.title}</Title>
      <p>
        <b>{session.company_name}</b> · {t.companies.nif(session.company_nif)}
      </p>
      <p>{t.password.text}</p>
      <p>{t.password.onlyHere}</p>
      {problem && !isInField && <Refused problem={problem} />}
      {typeof result === 'string' && (
        <Notice isUrgent>
          <p>{t.password.after[result]}</p>
        </Notice>
      )}
      <form ref={form} onSubmit={submit} noValidate>
        {/* For the browser to know whose password it is. */}
        <input type="text" name="login" value={login} autoComplete="username" readOnly hidden />
        <PasswordField
          label={t.password.current}
          name="current"
          value={current}
          onChange={setCurrent}
          error={errorOf('current', current)}
          autoComplete="current-password"
        />
        <PasswordField
          label={t.password.new}
          name="new"
          value={next}
          onChange={setNext}
          hint={t.code.passwordHint}
          error={errorOf('new', next)}
          autoComplete="new-password"
        />
        <Button look="main" type="submit" working={isWorking && t.password.working}>
          {t.password.submit}
        </Button>
      </form>
      {notice}
      <p className="actions">
        <Button onClick={leave}>{t.common.signOut}</Button>
      </p>
    </Entrance>
  )
}
