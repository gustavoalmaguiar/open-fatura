// SPDX-License-Identifier: AGPL-3.0-or-later
// A receipt that was issued: what it settled, how it came in, and its PDF.
import { useEffect, useState } from 'react'
import { usePlaceOf } from '../company/place.tsx'
import * as requests from '../contract/requests.ts'
import type { Day, Receipt, ReceiptLine } from '../contract/types.ts'
import { Download } from '../document/download.tsx'
import { isSameAmount } from '../numbers.ts'
import { Button } from '../parts/button.tsx'
import { Link } from '../parts/link.tsx'
import { useLoaded } from '../parts/loaded.ts'
import { Notice, Refused } from '../parts/problem.tsx'
import { Loading, Title } from '../parts/title.tsx'
import { addressOf, go } from '../route.ts'
import { whoIs } from '../parts/who.ts'
import { t } from '../texts/index.ts'

const moment = (it: string) => t.document.at(it.slice(0, 10), it.slice(11, 16))

export function ReceiptScreen({ id }: { id: string }) {
  const { company, ask, shelf } = usePlaceOf()
  const [arrival] = useState(() => (shelf.arrival?.id === id ? shelf.arrival.how : null))
  useEffect(() => {
    shelf.arrival = null
  }, [shelf])
  const [loaded, reload] = useLoaded(`receipt ${id}`, () => ask((entry) => requests.getReceipt(entry, company, id)))
  if (loaded.body) return <Shown receipt={loaded.body} arrival={arrival} onReload={reload} />
  const isGone = loaded.is === 'failed' && loaded.refusal.problem?.code === 'not_found'
  return (
    <main className="page narrow">
      {loaded.is === 'failed' ? (
        <>
          <Title>{isGone ? t.receipt.gone : t.receipt.label}</Title>
          {isGone ? <p>{t.document.goneText}</p> : <Refused {...loaded.refusal} onRetry={reload} />}
          <p className="actions">
            <Button onClick={() => go({ at: 'company', company })}>{t.document.toList}</Button>
          </p>
        </>
      ) : (
        <Loading>
          <div className="panel paper skeleton" />
        </Loading>
      )}
    </main>
  )
}

/** The only thing that says why, once it's cancelled, is what the person wrote. */
const isRepeated = (reason: string) => t.cancelReceipt.reasons.repeated.some((it) => it === reason)

type Props = { receipt: Receipt; arrival: string | null; onReload: () => void }

function Shown({ receipt, arrival, onReload }: Props) {
  const { company, details, userCode, askMine, canWrite } = usePlaceOf()
  const { customer, document_number: number, lines, payments, withholdings, totals, cancellation } = receipt
  const text = t.receipt
  return (
    <main className="page narrow">
      <Title isForever>{arrival === 'issued' ? text.issued(number) : text.title(number)}</Title>
      {arrival === 'already_issued' && (
        <Notice look="plain">
          <p>{text.alreadyIssued(receipt.user_code === userCode ? null : receipt.user_code)}</p>
        </Notice>
      )}
      {arrival === 'by_other' && (
        <Notice title={t.document.byOther(receipt.user_code)}>
          <p>{text.byOtherText}</p>
        </Notice>
      )}
      {cancellation && (
        <Notice look="bad" title={text.cancelled}>
          <p>{t.document.cancelled(t.day(cancellation.system_entry_date.slice(0, 10) as Day), cancellation.reason)}</p>
        </Notice>
      )}
      {/* There is already another receipt of this money, so none is missing. */}
      {cancellation && isRepeated(cancellation.reason) && <p>{t.cancelReceipt.wasRepeated}</p>}
      {cancellation && !isRepeated(cancellation.reason) && canWrite && !details.stopped && <RightOne lines={lines} />}
      <Download isPrinted={receipt.original_printed} print={(setHeld) => askMine((entry, signal) => requests.printReceipt(entry, company, receipt.id, signal), { setHeld })} onReload={onReload} />
      <section className="panel paper" aria-label={text.label}>
        <div>
          <p className="pair name">
            <span>{customer.id === null ? t.draft.customer.final : whoIs(customer)}</span>
            <span>
              <span className="soft">{text.settled}</span> {t.euros(totals.total)}
            </span>
          </p>
          {customer.id !== null && <p className="soft">{t.draft.customer.nif(customer.nif)}</p>}
        </div>
        <ul aria-label={text.paid}>
          {lines.map((it) => (
            <li key={it.document_id}>
              <p className="pair">
                <Link className="link" to={addressOf({ at: 'document', company, id: it.document_id })}>
                  {it.document_number}
                </Link>
                <span>{t.euros(it.amount)}</span>
              </p>
              <p className="soft">{t.day(it.document_date)}</p>
            </li>
          ))}
        </ul>
        <div>
          <dl className="sums">
            {payments.map((it, i) => (
              <div key={i} className="long">
                <dt>
                  {/* In the words of the paper, that the customer has. */}
                  {t.received.paper.by(it.mechanism)}, {t.dayAndMonth(it.date)}
                  {it.mechanism === 'OU' && <span className="soft">. {t.received.paper.isMbWay}</span>}
                </dt>
                <dd>{t.euros(it.amount)}</dd>
              </div>
            ))}
            {withholdings.map((it, i) => (
              <div key={`kept ${i}`} className="long">
                <dt>
                  {t.withholding.kept(it.kind)}
                  {/* The customer may ask for it, because the paper only has the sums when there are many. */}
                  {lines.length > 1 && (
                    <>
                      {' '}
                      {t.withholding.keptOf}{' '}
                      <Link className="link" to={addressOf({ at: 'document', company, id: it.document_id })}>
                        {lines.find((line) => line.document_id === it.document_id)?.document_number}
                      </Link>
                    </>
                  )}{' '}
                  <span className="soft">{t.withholding.reason(it.kind, it.description)}</span>
                </dt>
                <dd>{t.euros(it.amount)}</dd>
              </div>
            ))}
            <div className="gross">
              <dt>{text.settled}</dt>
              <dd>{t.euros(totals.total)}</dd>
            </div>
          </dl>
          {!isSameAmount(totals.withheld, '0') && <p className="soft">{t.withholding.cameIn(totals.received)}</p>}
          {receipt.waives_withholding && (
            <p className="soft">
              {withholdings.some((it) => it.kind !== 'IS') && t.received.paper.rest} {t.withholding.waived}
            </p>
          )}
        </div>
        <p className="pair day">
          <span>{t.review.date}</span>
          <span>{t.day(receipt.date)}</span>
        </p>
      </section>
      <p className="soft">
        {t.document.by(details.name, receipt.user_code, moment(receipt.system_entry_date))}
        {'. '}
        {t.document.atcud} {receipt.atcud}.
      </p>
      <p className="actions">
        <Button onClick={() => go({ at: 'company', company })}>{t.document.toList}</Button>
        <Button onClick={() => go({ at: 'outstanding', company, customer: customer.id, credited: false })}>{t.outstanding.title}</Button>
        {canWrite && !cancellation && !details.stopped && <Button onClick={() => go({ at: 'cancel_receipt', company, id: receipt.id, why: null })}>{t.cancelReceipt.open}</Button>}
      </p>
    </main>
  )
}

/** Some of what it paid may still be paid. Nobody chooses for them which ones. */
function RightOne({ lines }: { lines: ReceiptLine[] }) {
  const { company } = usePlaceOf()
  const [chosen, setChosen] = useState<ReadonlySet<string>>(new Set(lines.length === 1 ? lines.map((it) => it.document_id) : []))
  const text = t.cancelReceipt
  const toggle = (id: string) => setChosen((old) => (old.has(id) ? new Set([...old].filter((it) => it !== id)) : new Set([...old, id])))
  return (
    <section className="settled" aria-labelledby="right">
      <h2 id="right">{text.right}</h2>
      <p>{lines.length > 1 ? text.rightText : text.rightOne}</p>
      {lines.length > 1 &&
        lines.map((it) => (
          <label key={it.document_id} className="check">
            <input type="checkbox" checked={chosen.has(it.document_id)} onChange={() => toggle(it.document_id)} />
            <span>
              {it.document_number}, {t.euros(it.amount)}
            </span>
          </label>
        ))}
      <p className="actions">
        <Button isOff={chosen.size === 0} onClick={() => go({ at: 'receive', company, id: crypto.randomUUID(), of: [...chosen], wasLost: false })}>
          {text.register}
        </Button>
      </p>
    </section>
  )
}
