// SPDX-License-Identifier: AGPL-3.0-or-later
// In the page of the new invoice: which one it corrects, and what is left to do. It stays there, because whoever issued it may only
// write to the customers another day (docs/contrato.md, "O que o ecrã diz depois de as emitir").
import { useState } from 'react'
import { usePlaceOf } from '../company/place.tsx'
import * as requests from '../contract/requests.ts'
import type { Document, ReplacedInvoice } from '../contract/types.ts'
import { vatAtRisk } from '../correct/change.ts'
import { readKnown } from '../correct/notes.tsx'
import type { AnyAnswer } from '../draft/saver.ts'
import { Copy } from '../parts/copy.tsx'
import { Radios } from '../parts/field.tsx'
import { Link } from '../parts/link.tsx'
import { useLoaded } from '../parts/loaded.ts'
import { addressOf } from '../route.ts'
import { whoIs } from '../parts/who.ts'
import { t } from '../texts/index.ts'

type Read = { wrong: Document; notes: string[] }

export function InPlaceOf({ document, replaces }: { document: Document; replaces: ReplacedInvoice }) {
  const { company, details, ask, canWrite, shelf } = usePlaceOf()
  const [loaded] = useLoaded<Read>(canWrite && !document.cancellation ? `replaced ${replaces.id}` : null, async (): Promise<AnyAnswer<Read>> => {
    const [wrong, known] = await Promise.all([ask((entry) => requests.getDocument(entry, company, replaces.id)), readKnown({ ask, company }, replaces.id)])
    if (!wrong.ok) return wrong
    if (!known.ok) return known
    return { ok: true, body: { wrong: wrong.body, notes: known.body.notes.filter((it) => it.kind === 'NC').map((it) => it.document_number) } }
  })
  const text = t.replace.next
  const { document_number: number } = replaces
  const read = loaded.body
  /**
   * The server doesn't know it, and what each one has to hear is another thing. Not even the records say it: a wrong NIF is
   * corrected with another one, and the same one may have been changed into another customer.
   */
  const [isSame, setSame] = useState<boolean | null>(shelf.samePerson.get(document.id) ?? null)
  const messages = !read || isSame === null ? [] : isSame
    ? [{ to: text.both, text: text.toBoth(number, read.notes, document.document_number) }]
    : [{ to: text.wrong(read.wrong.customer.id === null ? t.draft.customer.final : whoIs(read.wrong.customer)), text: text.toWrong(number, read.notes) }, { to: text.right(document.customer.id === null ? t.draft.customer.final : whoIs(document.customer)), text: text.toRight }]
  return (
    <>
      <p>
        {text.corrects}{' '}
        <Link className="link" to={addressOf({ at: 'document', company, id: replaces.id })}>
          {number}
        </Link>
        {text.of(replaces.date)}
      </p>
      {read && (
        <section className="invite sending" aria-labelledby="next">
          <h2 id="next">{text.title(details.training)}</h2>
          {isSame === null && (
            <Radios
              label={text.isSame(number)}
              value={null as 'yes' | 'no' | null}
              options={(['yes', 'no'] as const).map((value) => ({ value, label: text[value] }))}
              onChange={(it) => {
                shelf.samePerson.set(document.id, it === 'yes')
                setSame(it === 'yes')
              }}
            />
          )}
          {messages.map((it) => (
            <div key={it.to} className="message">
              <p>
                <b>{it.to}</b>
              </p>
              <p className="panel letter">{it.text}</p>
              <p className="actions">
                <Copy text={it.text} what={it.to} />
              </p>
            </div>
          ))}
          <ul>
            {text.then(vatAtRisk(read.wrong.totals.vat, read.wrong.cash_vat)).map((it) => (
              <li key={it}>{it}</li>
            ))}
          </ul>
        </section>
      )}
    </>
  )
}
