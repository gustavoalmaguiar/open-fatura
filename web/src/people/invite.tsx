// SPDX-License-Identifier: AGPL-3.0-or-later
// Invites someone. The role is asked as what the person is going to do, because an accountant with more than they need can issue a
// document in the name of the company, and that can't be undone (docs/contrato.md, "Pessoas").
import { useRef, useState, type FormEvent } from 'react'
import { usePlaceOf } from '../company/place.tsx'
import * as requests from '../contract/requests.ts'
import type { InvitePerson, Role } from '../contract/types.ts'
import type { AnyAnswer } from '../draft/saver.ts'
import { Button } from '../parts/button.tsx'
import { Field, Radios } from '../parts/field.tsx'
import { cursorAfter } from '../parts/focus.ts'
import { useLoaded } from '../parts/loaded.ts'
import { Notice, Refused, type Refusal } from '../parts/problem.tsx'
import { Title } from '../parts/title.tsx'
import { useTurn } from '../parts/turn.ts'
import { go } from '../route.ts'
import { useMine } from '../session/mine.ts'
import { t } from '../texts/index.ts'
import { GivenCode, type Given } from './given.tsx'
import { NotForYou } from './people.tsx'
import { isSameCode, isSameName, proposedCode } from './user-code.ts'

type Answer = 'yes' | 'no'

const firstWrong = (form: HTMLElement | null) => form?.querySelector('.error')?.closest('fieldset, .field')?.querySelector('input')

export function InviteScreen() {
  const { company, role, userCode, ask, askMine } = usePlaceOf()
  const isAdmin = role === 'admin'
  // For the names that are taken, and for who is inviting. Without it people can still be invited.
  const [people] = useLoaded(isAdmin ? 'people' : null, () => ask((entry) => requests.listPeople(entry, company)))
  const [onlyReads, setOnlyReads] = useState<Answer | null>(null)
  const [manages, setManages] = useState<Answer | null>(null)
  const [name, setName] = useState('')
  /** `null` while it's still the one that follows the name. */
  const [written, setWritten] = useState<string | null>(null)
  /** There may already be an invitation for this one. For the same person it's always the same code, or they would be invited twice. */
  const [invited, setInvited] = useState<{ name: string; code: string } | null>(null)
  const [wasTried, setTried] = useState(false)
  const [isWorking, setWorking] = useState(false)
  const [refusal, setRefusal] = useState<Refusal | null>(null)
  const [given, setGiven] = useMine<Given>()
  /** The code was here, and went away with the session or the page. */
  const [wasGiven, setWasGiven] = useState(false)
  const [isHeld, setHeld] = useState(false)
  const form = useRef<HTMLFormElement>(null)
  const turn = useTurn()
  const text = t.invite
  if (!isAdmin) return <NotForYou />
  const back = () => go({ at: 'people', company })
  if (given) {
    const inviter = people.body?.items.find((it) => it.user_code === userCode)?.name ?? userCode
    return <GivenCode given={given} inviter={inviter} onDone={back} />
  }

  const taken = people.body ? [...people.body.items, ...people.body.invitations].map((it) => it.user_code) : []
  const code = written ?? (invited && isSameName(invited.name, name) ? invited.code : proposedCode(name, taken))
  const isAnother = (it: { name: string; user_code: string }) => isSameName(it.name, name) && !isSameCode(it.user_code, code)
  const same = people.body?.items.find(isAnother)
  const sameInvited = people.body?.invitations.find(isAnother)
  const chosen: Role | null = onlyReads === 'yes' ? 'reader' : onlyReads === null || manages === null ? null : manages === 'yes' ? 'admin' : 'member'
  const problem = refusal?.problem
  const isOfCode = problem?.code === 'user_code_taken' || problem?.code === 'already_invited'
  const errorOf = (field: 'name' | 'user_code', value: string) => {
    if (wasTried && !value.trim()) return text.missing[field]
    if (field === 'user_code' && isOfCode) return problem?.detail
    return problem?.errors.find((it) => it.field === field)?.detail
  }
  const submit = async (event: FormEvent) => {
    event.preventDefault()
    if (isWorking) return
    setTried(true)
    const cursor = cursorAfter()
    if (chosen === null || !name.trim() || !code.trim()) {
      return cursor(() => firstWrong(form.current))
    }
    setWorking(true)
    setRefusal(null)
    setWasGiven(false)
    const body: InvitePerson = { user_code: code.trim(), name: name.trim(), role: chosen }
    const still = turn.begin()
    const answer: AnyAnswer<{ code: string; ends_at: number }> = await askMine((entry, signal) => requests.invitePerson(entry, company, body, signal), { setHeld })
    setWorking(false)
    setHeld(false)
    // Any other refusal says that nothing was made.
    if (answer.ok || !answer.problem || answer.problem.code === 'internal_error') setInvited({ name, code })
    if (answer.ok) {
      setWasGiven(true)
      return void still(() => setGiven({ code: answer.body, name: body.name, for: body.role }))
    }
    setRefusal(answer)
    cursor(() => firstWrong(form.current))
  }
  const isInField = isOfCode || (problem?.code === 'invalid_fields' && problem.errors.every((it) => it.field === 'name' || it.field === 'user_code'))
  const options = (yes: string, no: string) => [
    { value: 'yes' as const, label: yes },
    { value: 'no' as const, label: no },
  ]
  return (
    <main className="page narrow">
      <Title>{text.title}</Title>
      {wasGiven && (
        <Notice isUrgent>
          <p>{text.gone}</p>
        </Notice>
      )}
      {isHeld && (
        <Notice isUrgent>
          <p>{t.given.held}</p>
        </Notice>
      )}
      {refusal && !isInField && <Refused {...refusal} {...(refusal.problem === null && !refusal.outdated && { text: text.lost })} />}
      <form ref={form} className="invite" onSubmit={submit} noValidate>
        <Radios
          label={text.isAccountant}
          value={onlyReads}
          options={options(text.accountant, text.issues)}
          onChange={setOnlyReads}
          hint={onlyReads === 'yes' ? text.can.reader : undefined}
          error={wasTried && onlyReads === null ? text.missing.answer : null}
        />
        {onlyReads === 'no' && (
          <Radios
            label={text.manages}
            value={manages}
            options={options(text.yes, text.no)}
            onChange={setManages}
            hint={manages === null ? undefined : manages === 'yes' ? text.can.admin : text.can.member}
            error={wasTried && manages === null ? text.missing.answer : null}
          />
        )}
        <Field label={text.name} value={name} onChange={setName} error={errorOf('name', name)} autoComplete="off" />
        {(same || sameInvited) && (
          <Notice>
            <p>{same ? (same.has_left ? text.cameBack(same.user_code) : text.same(same.user_code)) : text.sameInvited(sameInvited!.user_code)}</p>
          </Notice>
        )}
        <Field
          label={text.code}
          value={code}
          onChange={setWritten}
          // Whoever erases it goes back to the proposed one, but not while they are still writing another.
          onBlur={() => written?.trim() === '' && setWritten(null)}
          error={errorOf('user_code', code)}
          hint={text.codeHint}
          autoComplete="off"
          autoCapitalize="none"
          spellCheck={false}
        />
        <p className="actions">
          <Button look="main" type="submit" working={isWorking && text.working}>
            {text.submit}
          </Button>
          <Button onClick={back}>{t.common.cancel}</Button>
        </p>
      </form>
    </main>
  )
}
