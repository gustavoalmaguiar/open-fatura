// SPDX-License-Identifier: AGPL-3.0-or-later
// What the three pages that change something of the company have in common.
import { useRef, useState, type FormEvent, type ReactNode } from 'react'
import type { Company, FieldProblem } from '../contract/types.ts'
import { Button } from '../parts/button.tsx'
import { cursorAfter } from '../parts/focus.ts'
import { Notice, Refused, type Refusal } from '../parts/problem.tsx'
import { Title } from '../parts/title.tsx'
import { useTurn } from '../parts/turn.ts'
import { goBackTo } from '../route.ts'
import { t } from '../texts/index.ts'
import { refusalOf } from './data.tsx'
import { usePlaceOf } from './place.tsx'
import type { Saved } from './saving.ts'
import type { Shelf } from './shelf.ts'

const text = t.data

const firstWrong = (form: HTMLElement | null) =>
  form?.querySelector('.error')?.closest('fieldset, .field, .sure')?.querySelector<HTMLElement>('input, button')

type Options = {
  /** Whether something has to be right before it's sent. */
  isRight: () => boolean
  save: (from: Company) => Promise<Saved>
  /** Something that was answered has to be answered again. */
  onRefused?: (problems: FieldProblem[]) => void
  saved: () => Omit<NonNullable<Shelf['saved']>, 'revision'>
}

export function useDataForm({ isRight, save, saved, onRefused }: Options) {
  const { company, details, reload, shelf } = usePlaceOf()
  /** What the person saw when they began to write, or when they were told that someone else had changed it. */
  const [base, setBase] = useState(details)
  /** Someone else changed the same thing, and this is how it is. */
  const [theirs, setTheirs] = useState<Company | null>(null)
  const [wasTried, setTried] = useState(false)
  const [isWorking, setWorking] = useState(false)
  const [refusal, setRefusal] = useState<Refusal | null>(null)
  const form = useRef<HTMLFormElement>(null)
  const notice = useRef<HTMLDivElement>(null)
  const turn = useTurn()
  const back = () => goBackTo({ at: 'company_data', company, part: null })

  const submit = async (event: FormEvent) => {
    event.preventDefault()
    if (isWorking) return
    setTried(true)
    const cursor = cursorAfter()
    if (!isRight()) return cursor(() => firstWrong(form.current))
    setWorking(true)
    setRefusal(null)
    setTheirs(null)
    const still = turn.begin()
    const answer = await save(base)
    if (answer.is !== 'refused') await reload()
    setWorking(false)
    if (answer.is === 'saved') {
      return void still(() => {
        shelf.saved = { ...saved(), revision: answer.revision }
        back()
      })
    }
    if (answer.is === 'changed') {
      // Whoever saves again has seen it.
      setBase(answer.now)
      setTheirs(answer.now)
      return cursor(() => notice.current)
    }
    setRefusal(answer.refusal)
    still(() => onRefused?.(problemsOf(answer.refusal)))
    cursor(() => firstWrong(form.current))
  }
  /** What the server said is about what was sent. */
  const touch = () => setRefusal(null)
  return { base, theirs, wasTried, isWorking, refusal, form, notice, submit, touch, back }
}

export const problemsOf = (refusal: Refusal | null): FieldProblem[] => (refusal?.problem?.code === 'invalid_fields' ? refusal.problem.errors : [])

type FormProps = {
  title: string
  data: ReturnType<typeof useDataForm>
  /** All that is wrong is already said next to its field. */
  isInFields: boolean
  factsOf: (company: Company) => ReactNode
  button?: string
  children: ReactNode
}

export function DataForm({ title, data, isInFields, factsOf, button = text.save, children }: FormProps) {
  const { form, notice, refusal, theirs, isWorking, submit, back } = data
  return (
    <main className="page narrow">
      <Title>{title}</Title>
      {theirs && (
        <div ref={notice} tabIndex={-1}>
          <Notice isUrgent>
            <p>{text.changedHere}</p>
            <div className="facts inside-notice">{factsOf(theirs)}</div>
            <p>{text.notSaved(button)}</p>
            <p className="actions">
              <Button onClick={back}>{text.keepTheirs}</Button>
            </p>
          </Notice>
        </div>
      )}
      {refusal && !isInFields && <Refused {...refusalOf(refusal)} />}
      <form ref={form} className="panel facts" onSubmit={submit} noValidate>
        {children}
        <p className="actions">
          <Button look="main" type="submit" working={isWorking && text.working}>
            {button}
          </Button>
          <Button onClick={back}>{t.common.cancel}</Button>
        </p>
      </form>
    </main>
  )
}

type SureProps = { texts: string[]; label: string; isChecked: boolean; onChange: (isChecked: boolean) => void; isMissing: boolean; id: string }

/** Something to read, that someone has to say that they read before it's saved. */
export function Sure({ texts, label, isChecked, onChange, isMissing, id }: SureProps) {
  return (
    <div className="sure">
      <Notice>
        <div id={`${id}-about`}>
          {texts.map((it) => (
            <p key={it}>{it}</p>
          ))}
        </div>
        <label className="check">
          <input type="checkbox" checked={isChecked} aria-invalid={isMissing || undefined} aria-describedby={`${id}-about${isMissing ? ` ${id}-note` : ''}`} onChange={(event) => onChange(event.target.checked)} />
          <span>{label}</span>
        </label>
        {isMissing && (
          <p id={`${id}-note`} className="error">
            {text.confirm}
          </p>
        )}
      </Notice>
    </div>
  )
}
