// SPDX-License-Identifier: AGPL-3.0-or-later
// What has no receipt yet, and what was credited after it was paid. The two are never together: one is money that may
// still come, and the other is money that may have to go back.
import { usePlaceOf } from '../company/place.tsx'
import { List, usePages } from '../company/pages.tsx'
import * as requests from '../contract/requests.ts'
import type { OutstandingDocument } from '../contract/types.ts'
import { isSameAmount } from '../numbers.ts'
import { Button } from '../parts/button.tsx'
import { Link } from '../parts/link.tsx'
import { Title } from '../parts/title.tsx'
import { addressOf, go } from '../route.ts'
import { whoIs } from '../parts/who.ts'
import { t } from '../texts/index.ts'
import { dutyOf } from './content.ts'

export function OutstandingScreen({ customer, credited }: { customer: string | null; credited: boolean }) {
  const { company, ask, details } = usePlaceOf()
  const documents = usePages<OutstandingDocument>(`outstanding ${credited} ${customer}`, (after) =>
    ask((entry) => requests.listOutstanding(entry, company, { customer_id: customer, filter: credited ? 'to_return' : 'outstanding', after, limit: 20 })),
  )
  const text = t.outstanding
  const title = credited ? text.credited : text.title
  const first = documents.items?.[0]
  const one = first && whoIs({ name: first.customer_name, nif: first.customer_nif })
  return (
    <main className="page">
      <Title>{title}</Title>
      <p>{credited ? text.creditedText : text.text}</p>
      {!credited && <p>{text.duty[dutyOf(details)]}</p>}
      <nav className="tabs" aria-label={text.which}>
        {([false, true] as const).map((it) => (
          <Link key={String(it)} className="link" aria-current={it === credited ? 'page' : undefined} to={addressOf({ at: 'outstanding', company, customer, credited: it })}>
            {it ? text.credited : text.title}
          </Link>
        ))}
      </nav>
      {customer !== null && (
        <p>
          {one && text.only(one)}{' '}
          <Link className="link" to={addressOf({ at: 'outstanding', company, customer: null, credited })}>
            {text.everyone}
          </Link>
        </p>
      )}
      <List of={documents} label={title} empty={<p className="soft">{customer === null ? (credited ? text.noneCredited : text.none) : credited ? text.noneCreditedOfOne : text.noneOfOne}</p>}>
        {(it) => (
          <li key={it.id}>
            <Link className="row" to={addressOf({ at: 'document', company, id: it.id })}>
              <b>{it.customer_id === null ? t.company.finalConsumer : whoIs({ name: it.customer_name, nif: it.customer_nif })}</b>
              <span className="side amount">{t.euros(credited ? it.to_return : it.outstanding)}</span>
              <span className="soft">
                {it.document_number}, {t.dayAndMonth(it.date)} · {text.of(it.total)}
                {!isSameAmount(it.credited, '0') && ` · ${text.wasCredited(it.credited)}`}
                {!isSameAmount(it.settled, '0') && ` · ${text.wasSettled(it.settled)}`}
                {it.cash_vat && ` · ${text.cashVat}`}
              </span>
            </Link>
          </li>
        )}
      </List>
      <p className="actions">
        <Button onClick={() => go({ at: 'company', company })}>{t.document.toList}</Button>
      </p>
    </main>
  )
}
