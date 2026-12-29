// SPDX-License-Identifier: AGPL-3.0-or-later
import { usePlaceOf } from '../company/place.tsx'
import { Choice } from '../parts/choice.tsx'
import { t } from '../texts/index.ts'
import { at } from './found.ts'

/** Only for a company with more than one series of invoices. */
export function SeriesPart({ value, error, onChange }: { value: string; error: string | null; onChange: (id: string) => void }) {
  const { series } = usePlaceOf()
  return (
    <div className="series">
      <span className="label-always" id="series-label">
        {t.draft.series.label}
      </span>
      <Choice
        id={at.series}
        labelledBy="series-label"
        describedBy="series-note"
        value={value}
        isWrong={error !== null}
        groups={[{ options: series.map((it) => ({ value: it.id, label: it.code, ...(it.cash_vat && { sub: t.draft.series.cashVat }) })) }]}
        onChange={onChange}
      />
      <p id="series-note" className="note">
        {error && <span className="error">{error}</span>}
      </p>
    </div>
  )
}
