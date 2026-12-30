// SPDX-License-Identifier: AGPL-3.0-or-later
// Only what should never have been issued is cancelled. This is what is said of an invoice or of a note, and what is in
// the way.
import { usePlaceOf } from '../company/place.tsx'
import * as requests from '../contract/requests.ts'
import { Notice } from '../parts/problem.tsx'
import { addressOf, go } from '../route.ts'
import { Receipts } from '../receive/receipts.tsx'
import { t } from '../texts/index.ts'
import { Cancelling } from './cancelling.tsx'
import { isInvoice } from './change.ts'
import type { Subject } from './correct.tsx'
import { Notes } from './notes.tsx'

type Props = {
  subject: Subject
  why: 'data' | 'mistake' | 'exemption'
  onBack: () => void
  onReload: () => Promise<void>
}

export function Cancel({ subject: { document, known, receipts }, why, onBack, onReload }: Props) {
  const { company, details, ask, askOnce, shelf } = usePlaceOf()
  const { id, document_number: number } = document
  const text = t.correct.cancel
  const isNote = !isInvoice(document)
  const notes = known?.notes ?? []
  // The sale is as true with a wrong reason as with a wrong name.
  const inTheWay = text.blockedBy[why === 'exemption' ? 'data' : why]
  const what = isNote ? text.effects.note : why === 'mistake' ? text.effects.vat : text.effects[why]
  return (
    <Cancelling
      id={id}
      what={{ is: 'cancel', why }}
      title={isNote ? t.correct.whys.note.name : t.correct.whys[why].name}
      number={number}
      isPrinted={document.original_printed}
      kept={text.kept[why]}
      suggestions={isNote ? t.correct.reasons.note : t.correct.reasons[why]}
      effects={[
        isNote ? text.effects.noteEnds : text.effects.ends(number), isNote ? text.effects.customerNote : text.effects.customer, what,
        ...(details.training ? [] : [text.effects.saft]),
      ]}
      address={location.origin + addressOf({ at: 'correct', company, id, why })}
      read={() => ask((entry) => requests.getDocument(entry, company, id))}
      ask={(body, send) => askOnce((entry) => send(() => requests.cancelDocument(entry, company, id, body)))}
      onDone={() => {
        shelf.arrival = { id, how: 'cancelled' }
        go({ at: 'document', company, id }, 'replace')
      }}
      onBack={onBack}
      onReload={onReload}
      inTheWay={
        (notes.length > 0 || receipts.length > 0) && (
          <Notice title={text.blocked(number)}>
            {notes.length > 0 && (
              <>
                <p>{inTheWay.notes}</p>
                <Notes notes={notes} />
              </>
            )}
            {receipts.length > 0 && (why === 'mistake' || notes.length === 0) && (
              <>
                <p>{inTheWay.receipts}</p>
                <Receipts items={receipts} />
              </>
            )}
            {(why === 'mistake' || notes.length > 0) && <p>{inTheWay.end}</p>}
          </Notice>
        )
      }
    >
      {isNote && <p>{text.trueNote}</p>}
    </Cancelling>
  )
}
