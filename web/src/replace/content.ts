// SPDX-License-Identifier: AGPL-3.0-or-later
// What someone answers to put the right invoice in the place of one with the wrong customer, and what goes to the server of it
// (docs/contrato.md, "Uma fatura no lugar de outra").
import type { EarlierNote, FieldProblem, ReplacementContent, ReplacementNote } from '../contract/types.ts'
import type { WrittenCustomer } from '../draft/content.ts'

/** What a note before the last one was: something that happened to the sale, or only a way to undo the invoice. */
export type NoteWas = {
  was: 'real' | 'undone' | null
  /** Only asked if the note says that units came back, and it was only to undo the invoice. */
  cameBack: 'no' | 'yes' | null
}
export type Answers = {
  /** Whoever got the wrong invoice is the right customer, with a wrong name or NIF. */
  isSamePerson: 'yes' | 'no' | null
  customer: WrittenCustomer
  /** `null` while it's the proposed one. */
  reason: string | null
  notes: Record<string, NoteWas>
}
export const nothing: Answers = { isSamePerson: null, customer: { is: 'missing' }, reason: null, notes: {} }

/** What the note says, if nobody writes anything else. */
export const reasonOf = ({ reason, isSamePerson }: Answers, proposed: { same: string; other: string }): string =>
  reason ?? (isSamePerson === 'yes' ? proposed.same : proposed.other)

export const isUndone = (it: NoteWas | undefined): boolean => it?.was === 'undone' && it.cameBack !== 'yes'
export const asksIfTheyCameBack = (note: EarlierNote, it: NoteWas | undefined): boolean => it?.was === 'undone' && note.returned.length > 0
/** The program can't know what each one was, so nothing goes on while one has no answer. */
export const isAnswered = (note: EarlierNote, it: NoteWas | undefined): boolean => it != null && it.was !== null && (!asksIfTheyCameBack(note, it) || it.cameBack !== null)

type Around = {
  invoice: string
  series: string
  note: ReplacementNote
  /** The ones that the server still counts, or `null` before it says it. Someone may cancel one after they answered. */
  earlier: EarlierNote[] | null
}

export function contentOf({ customer, notes }: Answers, { invoice, series, note, earlier }: Around): ReplacementContent {
  return {
    invoice_id: invoice,
    series_id: series,
    customer: customer.is === 'record' ? { record: customer.customer.id } : customer.is,
    note,
    undone_notes: Object.keys(notes)
      .filter((id) => isUndone(notes[id]) && (!earlier || earlier.some((it) => it.id === id)))
      .sort(),
  }
}

/** Where each thing that keeps them from being issued is said: next to what can solve it, or at the top if nothing here can. */
export function placeOf({ field }: Pick<FieldProblem, 'field'>): 'customer' | 'reason' | 'top' {
  if (field?.startsWith('customer')) return 'customer'
  return field === 'note.new.reason' ? 'reason' : 'top'
}
