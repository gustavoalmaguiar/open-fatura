// SPDX-License-Identifier: AGPL-3.0-or-later
// How an invoice-receipt was paid, before and after it goes out, with the words of the paper: a customer who reads "MB WAY" here and
// "por outro meio" there would ask which one is right.
import type { Day, Decimal, PaymentMechanism, WithholdingKind } from '../contract/types.ts'
import { t } from '../texts/index.ts'
import { hasOnlySums } from './laws.ts'

type Props = {
  payments: readonly { mechanism: PaymentMechanism; amount: Decimal; date: Day }[]
  withholdings: readonly { kind: WithholdingKind; description: string; amount: Decimal }[]
  waives: boolean
  /** In the review. In the document nobody knows if it was MB WAY or something else without a code of its own. */
  isMbWay?: boolean
}

export function HowPaid({ payments, withholdings, waives, isMbWay = false }: Props) {
  const text = t.received.paper
  // All of them have the day of the sale.
  const day = payments[0]?.date
  if (day === undefined) return null
  return (
    <section className="panel paper paid" aria-label={text.label}>
      <p>{text.paid(day, withholdings.length === 0)}</p>
      <dl className="sums">
        {withholdings.map((it, i) => (
          <div key={`kept ${i}`} className="long">
            <dt>
              {text.withheld(it.kind)} <span className="soft">{t.withholding.reason(it.kind, it.description)}</span>
            </dt>
            <dd>{t.euros(it.amount)}</dd>
          </div>
        ))}
        {payments.map((it, i) => (
          <div key={i} className="long">
            <dt>
              {text.by(it.mechanism)}
              {isMbWay && it.mechanism === 'OU' && <span className="soft">. {text.isMbWay}</span>}
            </dt>
            <dd>{t.euros(it.amount)}</dd>
          </div>
        ))}
      </dl>
      {hasOnlySums(withholdings) && <p className="soft">{text.askForEach}</p>}
      {waives && (
        <p className="soft">
          {withholdings.some((it) => it.kind !== 'IS') && text.rest} {t.withholding.waived}
        </p>
      )}
    </section>
  )
}
