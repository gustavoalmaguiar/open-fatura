// SPDX-License-Identifier: AGPL-3.0-or-later
// The totals, always as the server worked them out. While something changed since then, they say so.
import { useEffect, useRef } from 'react'
import type { Document, Totals } from '../contract/types.ts'
import { isSameAmount } from '../numbers.ts'
import { t } from '../texts/index.ts'

/** With more than one rate, or more than one line, each VAT says over how much it is. */
export function TaxRows({ totals, saysBase }: { totals: Totals; saysBase: boolean }) {
  return totals.taxes.map((it) => (
    <div key={`${it.tax_region} ${it.vat_category} ${it.vat_percent}`}>
      <dt>{t.draft.totals.vat(it.vat_category, it.vat_percent, it.tax_region, saysBase || totals.taxes.length > 1 ? it.base : null)}</dt>
      <dd>{t.euros(it.vat)}</dd>
    </div>
  ))
}

/**
 * The total without VAT is the one that may not be the sum of the lines, so it's there that it's explained. The
 * explanation has no amount, and stays while the new ones come, so that nothing jumps.
 */
export function NetRow({ totals, isCurrent = true }: { totals: Totals | null; isCurrent?: boolean }) {
  return (
    <div>
      <dt>{t.draft.totals.net}</dt>
      <dd>{totals && isCurrent ? t.euros(totals.net) : t.draft.totals.none}</dd>
      {/* In a note that takes the cents of the ones before it the reason is another one, and it's said below. */}
      {totals && !totals.lines_add_up && !totals.settled && <dd className="why">{t.draft.totals.dontAddUp}</dd>}
    </div>
  )
}

/** What the total is next to the one of the last invoice. */
export const againstLast = (gross: string, last: Document | null): string | null => {
  if (!last) return null
  return isSameAmount(gross, last.totals.gross) ? t.draft.totals.same(last.document_number) : t.draft.totals.last(last.totals.gross)
}

type Props = {
  totals: Totals | null
  /** They are of what is on the screen. If not, nobody sees the old ones. */
  isCurrent: boolean
  /** The new ones are on their way. */
  isComing: boolean
  last: Document | null
  note: string | null
  /** Whether the total can be seen, and isn't behind the bar. */
  onSeen: (isSeen: boolean) => void
}

/** Every line stays in its place while the server works it out. */
export function TotalsPart({ totals, isCurrent, isComing, last, note, onSeen }: Props) {
  const gross = useRef<HTMLDivElement>(null)
  useEffect(() => {
    if (!gross.current) return
    const watch = new IntersectionObserver((all) => onSeen(all.at(-1)?.isIntersecting ?? false), { rootMargin: '0px 0px -64px' })
    watch.observe(gross.current)
    return () => watch.disconnect()
  }, [onSeen])
  const shown = isCurrent ? totals : null
  const waiting = isComing ? t.draft.totals.updating : t.draft.totals.none
  return (
    <div className="totals" aria-busy={isComing}>
      <dl>
        <NetRow totals={totals} isCurrent={isCurrent} />
        {shown ? (
          <TaxRows totals={shown} saysBase={false} />
        ) : (
          // As many as before, so that nothing jumps.
          (totals?.taxes ?? []).map((_, i) => (
            <div key={i}>
              <dt>{t.draft.line.vat}</dt>
              <dd>{t.draft.totals.none}</dd>
            </div>
          ))
        )}
        <div className="gross" ref={gross}>
          <dt>{t.draft.totals.gross}</dt>
          <dd className={shown ? '' : 'waiting'}>{shown ? t.euros(shown.gross) : waiting}</dd>
        </div>
      </dl>
      <p className="soft">{note ?? (shown ? againstLast(shown.gross, last) : null) ?? '\u00a0'}</p>
    </div>
  )
}
