// SPDX-License-Identifier: AGPL-3.0-or-later
// A receipt says that money came in. If it didn't, or if the receipt is wrong, it's cancelled. If the money was given back,
// the receipt is still true, and it's the invoice that changes.
import { usePlaceOf } from '../company/place.tsx'
import * as requests from '../contract/requests.ts'
import type { ReceiptLine } from '../contract/types.ts'
import { Attempted, useAttempt } from '../correct/attempted.tsx'
import { Cancelling } from '../correct/cancelling.tsx'
import { Button } from '../parts/button.tsx'
import { Link } from '../parts/link.tsx'
import { useLoaded } from '../parts/loaded.ts'
import { MayBeOut } from '../parts/may-be-out.tsx'
import { Refused } from '../parts/problem.tsx'
import { Loading, Title } from '../parts/title.tsx'
import { addressOf, go, goBackTo, WHY_NOT, type WhyNot } from '../route.ts'
import { t } from '../texts/index.ts'

export function CancelReceiptScreen({ id, why }: { id: string; why: WhyNot | null }) {
  const { company, ask, askOnce, canWrite, shelf } = usePlaceOf()
  const read = () => ask((entry) => requests.getReceipt(entry, company, id))
  const [loaded, reload] = useLoaded(`cancel ${id}`, read)
  const attempt = useAttempt(id)
  const { body: receipt } = loaded
  const text = t.cancelReceipt
  const back = () => goBackTo({ at: 'receipt', company, id })
  if (!receipt) {
    return (
      <main className="page narrow">
        {loaded.is === 'failed' ? (
          <>
            <Title>{text.open}</Title>
            <Refused {...loaded.refusal} onRetry={reload}>
              <MayBeOut />
            </Refused>
            <p className="actions">
              <Button onClick={back}>{t.common.back}</Button>
            </p>
          </>
        ) : (
          <Loading>
            <div className="panel skeleton" />
          </Loading>
        )}
      </main>
    )
  }
  const { document_number: number, lines, cancellation } = receipt
  if (attempt) return <Attempted id={id} number={number} attempt={attempt} onReload={reload} />
  const canCancel = canWrite && !cancellation
  const onBack = () => goBackTo({ at: 'cancel_receipt', company, id, why: null })
  if (canCancel && why === 'returned') {
    return (
      <main className="page narrow">
        <Title>{text.whys.returned.name}</Title>
        <p>{text.returned.text}</p>
        <Lines lines={lines} isToCorrect />
        <p className="actions">
          <Button onClick={onBack}>{t.common.back}</Button>
        </p>
      </main>
    )
  }
  if (canCancel && why && why !== 'returned') {
    return (
      <Cancelling
        key={why}
        id={id}
        what={{ is: 'cancel_receipt', why }}
        title={text.whys[why].name}
        number={number}
        isPrinted={receipt.original_printed}
        kept={text.kept}
        suggestions={text.reasons[why]}
        effects={[text.ends(number), t.correct.cancel.effects.customer, text.vat]}
        // One receipt can pay several, and nobody would remember the others.
        also={
          <section aria-labelledby="again">
            <h2 id="again">{text.again}</h2>
            <Lines lines={lines} />
          </section>
        }
        address={location.origin + addressOf({ at: 'cancel_receipt', company, id, why })}
        read={read}
        ask={(body, send) => askOnce((entry) => send(() => requests.cancelReceipt(entry, company, id, body)))}
        onDone={() => {
          shelf.arrival = { id, how: 'cancelled' }
          go({ at: 'receipt', company, id }, 'replace')
        }}
        onBack={onBack}
        onReload={reload}
      />
    )
  }
  return (
    <main className="page narrow">
      <Title>{text.title(number)}</Title>
      {!canWrite && <p>{text.reader}</p>}
      {canWrite && cancellation && <p>{t.correct.alreadyCancelled}</p>}
      {canCancel && (
        <>
          <h2 id="why">{t.correct.what}</h2>
          <ul className="rows panel" aria-labelledby="why">
            {(Object.keys(WHY_NOT) as WhyNot[]).map((it) => (
              <li key={it}>
                <Link className="row" to={addressOf({ at: 'cancel_receipt', company, id, why: it })}>
                  <b>{text.whys[it].name}</b>
                  <span className="soft">{text.whys[it].more}</span>
                </Link>
              </li>
            ))}
          </ul>
        </>
      )}
      <p className="actions">
        <Button onClick={back}>{text.toReceipt}</Button>
      </p>
    </main>
  )
}

/** The documents of a receipt, with how much of it is of each one. */
function Lines({ lines, isToCorrect = false }: { lines: ReceiptLine[]; isToCorrect?: boolean }) {
  const { company } = usePlaceOf()
  return (
    <ul className="amounts">
      {lines.map(({ document_id: id, document_number: number, amount }) => (
        <li key={id} className="pair">
          <Link className="link" to={addressOf(isToCorrect ? { at: 'correct', company, id, why: null } : { at: 'document', company, id })}>
            {number}
          </Link>
          <span>{t.euros(amount)}</span>
        </li>
      ))}
    </ul>
  )
}
