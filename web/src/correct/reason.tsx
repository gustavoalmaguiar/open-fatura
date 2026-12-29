// SPDX-License-Identifier: AGPL-3.0-or-later
import { Button } from '../parts/button.tsx'
import { Field } from '../parts/field.tsx'
import { t } from '../texts/index.ts'

/** What SAF-T takes (Portaria n.º 302/2016, annex I). */
const MOST = 50

type Props = { value: string; onChange: (value: string) => void; suggestions: readonly string[]; hint: string; error: string | null }

/** It goes in the document, and it's what explains it to whoever gets it. */
export function Reason({ value, onChange, suggestions, hint, error }: Props) {
  return (
    <div className="reason">
      <Field label={t.correct.reason} name="reason" value={value} onChange={onChange} hint={`${hint} ${t.correct.left(MOST - [...value].length)}`} error={error} maxLength={MOST} autoComplete="off" />
      <p className="actions" aria-label={t.correct.suggestions} role="group">
        {suggestions.map((it) => (
          <Button key={it} aria-pressed={it === value} onClick={() => onChange(it)}>
            {it}
          </Button>
        ))}
      </p>
    </div>
  )
}
