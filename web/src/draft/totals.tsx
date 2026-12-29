// SPDX-License-Identifier: AGPL-3.0-or-later
// The totals, always as the server worked them out. While something changed since then, they say so.
import { useEffect, useRef } from 'react'
import type { Document, Totals } from '../contract/types.ts'
import { isSameAmount } from '../numbers.ts'
import { t } from '../texts/index.ts'

/**
 * The amounts are exact, and shown to the cent, so what is on the page may not add up. Nothing is wrong, and it's explained next to
 * the first one that someone would find that way: the total, or what the lines give, which is the VAT if they only correct that.
 */
export function explains(totals: Totals | null, linesAre: 'net' | 'vat' = 'net'): { at: 'net' | 'vat' | 'gross'; text: string } | null {
  // A note that settles cents isn't what the exact amounts give either, and it says why by itself.
  if (totals === null || totals.settled) return null
  // This one also speaks of the lines.
  if (!totals.totals_add_up) return { at: 'gross', text: t.draft.totals.exact }
  return totals.lines_add_up ? null : { at: linesAre, text: t.draft.totals.dontAddUp }
}

type Explained = { why: ReturnType<typeof explains> }

/** It has no amount, and stays while the new ones come, so that nothing jumps. */
export const Why = ({ why, at }: Explained & { at: 'net' | 'vat' | 'gross' }) => why?.at === at && <dd className="why">{why.text}</dd>

/** With more than one rate, each VAT says over how much it is. */
export function TaxRows({ totals, why }: Explained & { totals: Totals }) {
  const { taxes } = totals
  return taxes.map((it, index) => (
    <div key={`${it.tax_region} ${it.vat_category} ${it.vat_percent}`}>
      <dt>{t.draft.totals.vat(it.vat_category, it.vat_percent, it.tax_region, taxes.length > 1 ? it.base : null)}</dt>
      <dd>{t.euros(it.vat)}</dd>
      {index === taxes.length - 1 && <Why why={why} at="vat" />}
    </div>
  ))
}

export function NetRow({ totals, why, isCurrent = true }: Explained & { totals: Totals | null; isCurrent?: boolean }) {
  return (
    <div>
      <dt>{t.draft.totals.net}</dt>
      <dd>{totals && isCurrent ? t.euros(totals.net) : t.draft.totals.none}</dd>
      <Why why={why} at="net" />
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
  const why = explains(totals)
  const waiting = isComing ? t.draft.totals.updating : t.draft.totals.none
  return (
    <div className="totals" aria-busy={isComing}>
      <dl>
        <NetRow totals={totals} why={why} isCurrent={isCurrent} />
        {shown ? (
          <TaxRows totals={shown} why={why} />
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
          <Why why={why} at="gross" />
        </div>
      </dl>
      <p className="soft">{note ?? (shown ? againstLast(shown.gross, last) : null) ?? '\u00a0'}</p>
    </div>
  )
}
