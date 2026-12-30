// SPDX-License-Identifier: AGPL-3.0-or-later
// An invoice to read, before and after it's issued. It isn't what the customer gets, which is the PDF.
import type { ReactNode } from 'react'
import { exemptionReasons } from '../contract/tax.ts'
import type { Day, Decimal, DocumentLine, DraftLine, LineAmounts, Totals } from '../contract/types.ts'
import { explains, NetRow, TaxRows, Why } from '../draft/totals.tsx'
import { isSameAmount, withCents } from '../numbers.ts'
import { WithPostalCode } from '../parts/postal-code.tsx'
import { t } from '../texts/index.ts'

export type PaperLine = {
  description: string
  unit: string
  quantity: Decimal | null
  unit_price: Decimal | null
  discount_percent: Decimal
  tax_region: string
  vat_category: string | null
  vat_percent: Decimal | null
  exemption: string | null
  delivered: Day | null
  /** As the server says it. Nobody works it out here. */
  amounts: LineAmounts | null
}

/** `amounts` is what the check says of this line. */
export const ofDraft = (line: DraftLine, amounts: LineAmounts | null): PaperLine => ({
  ...line,
  description: line.description ?? line.product?.description ?? '',
  unit: line.product?.unit ?? '',
  exemption: exemptionReasons.find((it) => it.code === line.exemption_code)?.mention ?? line.exemption_code,
  delivered: line.tax_point_date,
  amounts,
})

export const ofDocument = (line: DocumentLine, date: Day): PaperLine => ({
  ...line,
  exemption: line.exemption_mention,
  delivered: line.tax_point_date === date ? null : line.tax_point_date,
})

/** A line that corrects just the VAT doesn't change the price. */
const worth = ({ net, corrected_vat }: LineAmounts): string | null =>
  net !== null ? t.euros(net) : corrected_vat !== null ? t.draft.line.onlyVat(corrected_vat) : null

/** Where a value can be marked, or say what it was in the last invoice. */
export type Part = 'description' | 'quantity' | 'price' | 'vat'

type Props = {
  label: string
  name: ReactNode
  details: string | null
  /** What there is to say of who it's for. */
  underDetails?: ReactNode
  lines: PaperLine[]
  totals: Totals | null
  day: Day
  dayNote?: string
  value?: (line: number, part: Part, text: string) => ReactNode
  underDescription?: (line: number, text: string) => ReactNode
  afterLines?: ReactNode
  afterTotal?: ReactNode
  dayValue?: (text: string) => ReactNode
}

export function Paper(props: Props) {
  const { label, name, details, lines, totals, day, dayNote, value = (_, __, text) => text, dayValue = (text) => text } = props
  const why = explains(totals, lines.some((it) => (it.amounts?.corrected_vat ?? null) !== null) ? 'vat' : 'net')
  return (
    <section className="panel paper" aria-label={label}>
      <div>
        <p className="pair name">
          <span>{name}</span>
          {totals && (
            <span>
              <span className="soft">{t.review.total}</span> {t.euros(totals.gross)}
            </span>
          )}
        </p>
        {details && <p className="soft"><WithPostalCode text={details} /></p>}
        {props.underDetails}
      </div>
      <ul>
        {lines.map((line, index) => (
          <li key={index}>
            <p className="pair">
              <span className="description">{value(index, 'description', line.description)}</span>
              {line.amounts && <span>{worth(line.amounts)}</span>}
            </p>
            {props.underDescription?.(index, line.description)}
            <p>
              {line.quantity !== null && value(index, 'quantity', `${t.number(withCents(line.quantity, 0))}\u00a0${line.unit}`)}
              {line.unit_price !== null && <> × {value(index, 'price', t.price(line.unit_price))}</>}
              {line.vat_category !== null && (
                <>
                  {' · '}
                  {value(
                    index,
                    'vat',
                    line.vat_category === 'ISE' || line.vat_category === 'NS'
                      ? (t.vat(line.vat_category, line.vat_percent, line.tax_region) ?? '')
                      : `${t.draft.line.vat} ${t.vat(line.vat_category, line.vat_percent, line.tax_region) ?? ''}`,
                  )}
                </>
              )}
            </p>
            {!isSameAmount(line.discount_percent, '0') && (
              <p className="soft">{t.draft.line.discount(withCents(line.discount_percent, 0))}</p>
            )}
            {line.exemption && <p className="soft">{line.exemption}</p>}
            {line.delivered && <p className="soft">{t.draft.line.delivered(line.delivered)}</p>}
          </li>
        ))}
      </ul>
      {props.afterLines}
      {totals && (
        <div>
          <dl className="sums">
            <NetRow totals={totals} why={why} />
            <TaxRows totals={totals} why={why} />
            <div className="gross">
              <dt>{t.review.total}</dt>
              <dd>{t.euros(totals.gross)}</dd>
              <Why why={why} at="gross" />
            </div>
          </dl>
          {totals.settled && (
            <p className="soft">
              {t.draft.totals.settled(totals.settled)}
              {/* The server already took away what it settles, so this is of something else. */}
              {!(totals.lines_add_up && totals.totals_add_up) && ` ${t.draft.totals.rounded}`}
            </p>
          )}
          {props.afterTotal}
        </div>
      )}
      <p className="pair day">
        <span>{t.review.date}</span>
        <span>
          {dayValue(t.day(day))}
          {dayNote && <span className="soft"> ({dayNote})</span>}
        </span>
      </p>
    </section>
  )
}
