// SPDX-License-Identifier: AGPL-3.0-or-later
import { usePlaceOf } from '../company/place.tsx'
import { Button } from '../parts/button.tsx'
import { go } from '../route.ts'
import { t } from '../texts/index.ts'
import type { Line } from './content.ts'
import type { Odd } from './found.ts'
import type { LineActions } from './lines.tsx'

type OddsProps = {
  odds: Odd[]
  written: readonly Line[]
  onChange: LineActions['change']
  onKeep: (description: string) => void
  onPrivate: (() => void) | undefined
}

/** What to look at, next to the field, with what can be done about it. */
export function Odds({ odds, written, onChange, onKeep, onPrivate }: OddsProps) {
  const { company } = usePlaceOf()
  const isAboutPrivate = odds.some((it) => it.code === 'customer_without_nif' || it.code === 'customer_without_address')
  return (
    <div className="odd-box">
      {odds.map(({ text, doubt }) => {
        const line = doubt && 'key' in doubt ? written.find((it) => it.key === doubt.key) : undefined
        const change = doubt?.is === 'month' ? doubt.change : null
        return (
          <div key={text}>
            <p>{text}</p>
            {doubt?.is === 'repeated' && (
              <p className="choices">
                <Button look="link" onClick={() => go({ at: 'document', company, id: doubt.id })}>
                  {t.doubt.open(doubt.number)}
                </Button>
              </p>
            )}
            {doubt && line && (doubt.is === 'month' || doubt.is === 'period') && (
              <p className="choices">
                {change && doubt.is === 'month' && (
                  <Button look="link" onClick={() => onChange(line.key, { description: change.description }, t.draft.did.month(doubt.line))}>
                    {t.draft.line.changeTo(t.month(change.month, doubt.withYear))}
                  </Button>
                )}
                <Button look="link" onClick={() => onKeep(line.description.trim())}>
                  {t.draft.line.keep}
                </Button>
              </p>
            )}
          </div>
        )
      })}
      {isAboutPrivate && onPrivate && (
        <p className="choices">
          <Button look="link" onClick={onPrivate}>
            {t.draft.customer.isPrivate}
          </Button>
        </p>
      )}
    </div>
  )
}
