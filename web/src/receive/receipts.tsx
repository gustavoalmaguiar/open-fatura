// SPDX-License-Identifier: AGPL-3.0-or-later
// The receipts that a document already has. Seeing them is the first thing that keeps anyone from giving two for the same money.
import { usePlaceOf } from '../company/place.tsx'
import type { ReceiptSummary } from '../contract/types.ts'
import { Link } from '../parts/link.tsx'
import { addressOf } from '../route.ts'
import { t } from '../texts/index.ts'

export function Receipts({ items }: { items: ReceiptSummary[] }) {
  const { company } = usePlaceOf()
  if (items.length === 0) return null
  return (
    <ul>
      {items.map((it) => (
        <li key={it.id}>
          <Link className="link" to={addressOf({ at: 'receipt', company, id: it.id })}>
            {it.document_number}
          </Link>{' '}
          {t.receive.receiptOf(it.date, it.of_document ?? it.totals.total)}
        </li>
      ))}
    </ul>
  )
}
