// SPDX-License-Identifier: AGPL-3.0-or-later
import { useId, useState, type ComponentProps, type ReactNode } from 'react'
import { selectsWhole } from './focus.ts'
import { t } from '../texts/index.ts'

type Props = Omit<ComponentProps<'input'>, 'onChange' | 'value'> & {
  label: ReactNode
  value: string
  onChange: (value: string) => void
  hint?: ReactNode
  error?: string | null | undefined
  /** Inside the field, such as `€`. */
  suffix?: ReactNode
}

/** A field with its name on top, and what is wrong with it right below. */
export function Field({ label, value, onChange, hint, error, suffix, className, id: given, ...input }: Props) {
  const made = useId()
  const id = given ?? made
  const noteId = `${id}-note`
  return (
    <div className={`field ${className ?? ''}`}>
      <label htmlFor={id}>{label}</label>
      <div className="around">
        <input
          {...input}
          // An amount is written again, and a date or a NIF is corrected in the middle.
          {...(input.inputMode === 'decimal' && selectsWhole)}
          id={id}
          className="input"
          value={value}
          aria-invalid={error ? true : undefined}
          aria-describedby={hint || error ? noteId : undefined}
          onChange={(event) => onChange(event.target.value)}
        />
        {suffix}
      </div>
      {(hint || error) && (
        <p id={noteId} className="note">
          {error ? <span className="error">{error}</span> : hint}
        </p>
      )}
    </div>
  )
}

export function PasswordField(props: Omit<Props, 'type' | 'suffix'>) {
  const [isShown, setShown] = useState(false)
  return (
    <Field
      {...props}
      type={isShown ? 'text' : 'password'}
      className="password"
      spellCheck={false}
      autoCapitalize="none"
      suffix={
        <button type="button" className="inside" aria-pressed={isShown} onClick={() => setShown(!isShown)}>
          {isShown ? t.signIn.hide : t.signIn.show}
          <span className="only-read"> {props.label}</span>
        </button>
      }
    />
  )
}

type RadioProps<Value extends string> = {
  label: string
  hint?: string
  value: Value | null
  options: { value: Value; label: string }[]
  onChange: (value: Value) => void
  /** What they have to know to answer. It stays there with an error, and a hint doesn't. */
  about?: string
  /** One under the other. */
  error?: string | readonly string[] | null | undefined
  /** Long answers, one under the other. */
  isDown?: boolean
}

export function Radios<Value extends string>({ label, about, hint, value, options, onChange, error, isDown }: RadioProps<Value>) {
  const id = useId()
  const errors = typeof error === 'string' ? [error] : (error ?? [])
  return (
    <fieldset className={isDown ? 'radios down' : 'radios'} aria-describedby={[about && `${id}-about`, (hint || errors.length > 0) && `${id}-note`].filter(Boolean).join(' ') || undefined}>
      <legend>{label}</legend>
      {about && <p id={`${id}-about`}>{about}</p>}
      <div>
        {options.map((it) => (
          <label key={it.value} className="check">
            <input type="radio" name={id} checked={it.value === value} onChange={() => onChange(it.value)} />
            <span>{it.label}</span>
          </label>
        ))}
      </div>
      {(hint || errors.length > 0) && (
        <p id={`${id}-note`} className="note">
          {errors.length > 0 ? errors.map((it) => <span key={it} className="error">{it} </span>) : hint}
        </p>
      )}
    </fieldset>
  )
}
