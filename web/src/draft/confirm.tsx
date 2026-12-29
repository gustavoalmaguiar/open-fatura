// SPDX-License-Identifier: AGPL-3.0-or-later
// What the server asks someone to confirm before a document goes out or is cancelled. It can ask for something that these screens
// have no words for yet: then the box comes with what the server says, and nothing is confirmed without being read.
import type { Day, Warning } from '../contract/types.ts'
import { t } from '../texts/index.ts'

type About = {
  /** The one of the document. */
  date?: Day | null
  /** For the server. */
  today?: Day | null
  /** How many lines have a rate that isn't usual, if they are already next to the box. */
  rates?: number
  /** What the server says about it. The same warning can be of several lines, and each one says its own. */
  details: readonly string[]
}

function wordsOf(code: string, { date, today = null, rates = 0, details }: About): { label: string; details: readonly string[] } {
  const { checks } = t.review
  if (code === 'future_date' && date) return { label: checks.future_date(date), details: [] }
  if (code === 'clock_behind') return { label: checks.clock_behind(today), details: [] }
  if (code === 'unusual_vat_rate' && rates > 0) return { label: checks.unusual_vat_rate(rates), details: [] }
  return { label: checks.others[code] ?? checks.read, details: [...new Set(details)] }
}

type Props = {
  code: Warning
  about: About
  isChecked: boolean
  onChange: (isChecked: boolean) => void
  /** They pressed the button without it. */
  isMissing?: boolean
  describedBy?: string | undefined
}

export function Confirm({ code, about, isChecked, onChange, isMissing = false, describedBy }: Props) {
  const { label, details } = wordsOf(code, about)
  const [first, ...more] = details
  return (
    <>
      {more.length > 0 ? (
        <ul id={`about-${code}`}>
          {details.map((it) => (
            <li key={it}>{it}</li>
          ))}
        </ul>
      ) : (
        first && <p id={`about-${code}`}>{first}</p>
      )}
      <label className="check">
        <input
          type="checkbox"
          id={`confirm-${code}`}
          checked={isChecked}
          aria-invalid={isMissing || undefined}
          aria-describedby={[first && `about-${code}`, describedBy].filter(Boolean).join(' ') || undefined}
          onChange={(event) => onChange(event.target.checked)}
        />
        <span>{label}</span>
      </label>
    </>
  )
}

/** The same ones, with this one or without it. */
export const withIt = <Code,>(confirmed: ReadonlySet<Code>, code: Code, isIn: boolean): ReadonlySet<Code> => {
  const next = new Set(confirmed)
  if (isIn) next.add(code)
  else next.delete(code)
  return next
}
