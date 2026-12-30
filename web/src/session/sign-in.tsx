// SPDX-License-Identifier: AGPL-3.0-or-later
import { useEffect, useRef, useState, type FormEvent, type ReactNode } from 'react'
import * as requests from '../contract/requests.ts'
import type { Session } from '../contract/types.ts'
import { Button } from '../parts/button.tsx'
import { Contact } from '../parts/contact.tsx'
import { Field, PasswordField } from '../parts/field.tsx'
import { cursorAfter } from '../parts/focus.ts'
import { Notice, Refused, unsure, type Refusal } from '../parts/problem.tsx'
import { hasKeyboard, Title } from '../parts/title.tsx'
import { useTurn, type Still } from '../parts/turn.ts'
import { t } from '../texts/index.ts'
import { Entrance } from './entrance.tsx'

type Props = {
  /** Without it, the person writes its NIF, and the answer says which one it is. */
  company?: string
  /** Who was here, if the session ended in the middle of something. Only they can go on with it. */
  before?: string
  onSession: (session: Session, still: Still) => void
  onLeave?: () => void
  /** To the names, if someone else is already in this browser. */
  onBack?: () => void
  /** To the companies where this browser is already signed in. */
  onList?: () => void
  onCode?: () => void
  /** What whoever just left has to know. */
  aside?: ReactNode
}

export function SignIn({ company, before, onSession, onLeave, onBack, onList, onCode, aside }: Props) {
  const [nif, setNif] = useState('')
  const [login, setLogin] = useState(before ?? '')
  const [password, setPassword] = useState('')
  const [isWorking, setWorking] = useState(false)
  const [refusal, setRefusal] = useState<Refusal | 'not_kept' | null>(null)
  const [wasTried, setTried] = useState(false)
  const form = useRef<HTMLFormElement>(null)
  const turn = useTurn()
  const said = refusal === 'not_kept' ? null : refusal?.problem
  const nifProblem = said?.errors.find((it) => it.field === 'nif')?.detail
  const missing = {
    nif: nifProblem ?? (wasTried && !company && !nif.trim() ? t.signIn.missing.nif : null),
    login: wasTried && !login.trim() ? t.signIn.missing.login : null,
    password: wasTried && !password ? t.signIn.missing.password : null,
  }

  const field = (name: string) => form.current?.querySelector<HTMLInputElement>(`input[name=${name}]`)
  useEffect(() => {
    if (hasKeyboard()) field(before ? 'password' : company ? 'login' : 'nif')?.focus()
  }, [before, company])

  const submit = async (event: FormEvent) => {
    event.preventDefault()
    if (isWorking) return
    const isNifMissing = !company && !nif.trim()
    if (isNifMissing || !login.trim() || !password) {
      setTried(true)
      return field(isNifMissing ? 'nif' : login.trim() ? 'password' : 'login')?.focus()
    }
    setWorking(true)
    setRefusal(null)
    const still = turn.begin()
    const cursor = cursorAfter()
    const body = { login: login.trim(), password }
    const answer = await (company ? requests.signIn(company, body) : requests.signInByNif({ ...body, nif: nif.trim() }))
    if (answer.ok) {
      // Safari takes the answer and forgets the cookie, if the address has no HTTPS.
      const session = await requests.getSession(answer.body.company_id)
      if (!session.ok && session.problem?.code === 'signed_out') setRefusal('not_kept')
      else return onSession(session.ok ? session.body : answer.body, still)
    } else {
      const isWrong = answer.problem?.code === 'wrong_credentials'
      // With a NIF, the server never says that it's time to wait, because that would say that the company exists.
      setRefusal(isWrong && !company ? { problem: answer.problem, text: t.signIn.wrongWithNif } : unsure(answer, t.signIn.unsure))
      // What they wrote stays, to correct one letter.
      if (answer.problem?.code === 'invalid_fields' && !company) cursor(() => field('nif'))
      if (isWrong) cursor(() => field('password'), true)
    }
    setWorking(false)
  }

  return (
    <Entrance>
      <Title takesFocus={!hasKeyboard()}>{before ? t.signIn.ended : t.signIn.title}</Title>
      {before && <p>{t.signIn.endedText}</p>}
      {aside}
      {refusal === 'not_kept' ? (
        <Notice look="bad" isUrgent>
          <p>{t.signIn.notKept}</p>
        </Notice>
      ) : (
        refusal && !nifProblem && <Refused {...refusal} />
      )}
      <form ref={form} onSubmit={submit} noValidate>
        {!company && (
          <Field
            label={t.signIn.nif}
            name="nif"
            value={nif}
            onChange={setNif}
            hint={t.signIn.nifHint}
            error={missing.nif}
            inputMode="numeric"
            autoComplete="off"
          />
        )}
        <Field
          label={t.signIn.login}
          name="login"
          value={login}
          onChange={setLogin}
          error={missing.login}
          autoComplete="username"
          autoCapitalize="none"
          spellCheck={false}
          readOnly={before !== undefined}
        />
        <PasswordField
          label={t.signIn.password}
          name="password"
          value={password}
          onChange={setPassword}
          error={missing.password}
          autoComplete="current-password"
        />
        <Button look="main" type="submit" working={isWorking && t.signIn.working}>
          {t.signIn.submit}
        </Button>
      </form>
      {onBack ? (
        <p className="actions">
          <Button onClick={onBack}>{t.common.back}</Button>
        </p>
      ) : before ? (
        <p className="soft">
          {t.signIn.notMe(before)}{' '}
          <Button look="link" onClick={onLeave}>
            {t.signIn.leave}
          </Button>{' '}
          {t.signIn.leaveWarning}
        </p>
      ) : (
        <>
          {(onList || onCode) && (
            <p className="actions">
              {onCode && <Button onClick={onCode}>{t.common.haveCode}</Button>}
              {onList && <Button onClick={onList}>{company ? t.account.change : t.common.back}</Button>}
            </p>
          )}
          <p className="soft">{t.signIn.forgot}</p>
          <Contact />
          {!onCode && <p className="soft">{t.signIn.codeElsewhere}</p>}
        </>
      )}
    </Entrance>
  )
}
