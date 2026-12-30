// SPDX-License-Identifier: AGPL-3.0-or-later
// What is left of an invoice, and the notes that already changed it. Two people can correct the same one at the same
// time, and the server can't tell a second discount from the same one twice: only a person can, if they see it.
import { usePlaceOf, type Place } from '../company/place.tsx'
import type { Owed } from './change.ts'
import * as requests from '../contract/requests.ts'
import type { Correctable, Decimal, DocumentKind, DocumentReference } from '../contract/types.ts'
import type { AnyAnswer } from '../draft/saver.ts'
import { Link } from '../parts/link.tsx'
import { addressOf } from '../route.ts'
import { t } from '../texts/index.ts'

/** `at` is the local time, as in the document. */
export type Note = DocumentReference & { kind: DocumentKind; gross: Decimal; user_code: string; at: string }
/** `owed` is what the invoice and its debit notes have now without a receipt, for who is about to change it. */
export type Known = { correctable: Correctable; notes: Note[]; owed: Owed }

export async function readKnown({ ask, company }: Pick<Place, 'ask' | 'company'>, invoice: string): Promise<AnyAnswer<Known>> {
  const [correctable, document] = await Promise.all([ask((entry) => requests.getCorrectable(entry, company, invoice)), ask((entry) => requests.getDocument(entry, company, invoice))])
  if (!correctable.ok) return correctable
  if (!document.ok) return document
  const { outstanding, outstanding_in_debit_notes } = document.body
  const notes: Note[] = []
  for (const answer of await Promise.all(correctable.body.notes.map(({ id }) => ask((entry) => requests.getDocument(entry, company, id))))) {
    if (!answer.ok) return answer
    const { id, document_number, kind, totals, user_code, system_entry_date: at } = answer.body
    notes.push({ id, document_number, kind, gross: totals.gross, user_code, at })
  }
  return { ok: true, body: { correctable: correctable.body, notes, owed: { outstanding: outstanding ?? '0', outstanding_in_debit_notes: outstanding_in_debit_notes ?? '0' } } }
}

/** With the value and who issued each one, to know if it's for the same thing that someone is about to do. */
export function Notes({ notes }: { notes: Note[] }) {
  const { company } = usePlaceOf()
  return (
    <ul>
      {notes.map((it) => (
        <li key={it.id}>
          <Link className="link" to={addressOf({ at: 'document', company, id: it.id })}>
            {it.document_number}
          </Link>{' '}
          {t.correct.noteBy(it.kind === 'ND' ? 'ND' : 'NC', it.gross, it.user_code)}
        </li>
      ))}
    </ul>
  )
}
