// SPDX-License-Identifier: AGPL-3.0-or-later
// What a person does to an invoice: each step can be undone, is said, and leaves the focus where the work goes on.
import { useRef } from 'react'
import { usePlaceOf } from '../company/place.tsx'
import * as requests from '../contract/requests.ts'
import type { Customer } from '../contract/types.ts'
import type { Refusal } from '../parts/problem.tsx'
import { say } from '../parts/say.tsx'
import { hasKeyboard } from '../parts/title.tsx'
import { t } from '../texts/index.ts'
import type { Line, WrittenCustomer } from './content.ts'
import { customerName } from './customer.tsx'
import { addLines, changeLine, doubleLine, hasNoVat, moveLine, removeLine } from './edit.ts'
import { at, type LinePlace } from './found.ts'
import type { LineActions } from './lines.tsx'
import type { OpenDraft } from './open.ts'
import { contentOfRecord, RecordSaver } from './record.ts'

type Screen = {
  setSearch: (search: string | null) => void
  setNewText: (text: string) => void
  setTyping: (id: string) => void
  setRefusal: (refusal: Refusal | null) => void
  focusOn: (id: string | null) => void
}

/** Whoever is already writing somewhere else goes on there, when something slow ends. */
const isWritingElsewhere = (): boolean => {
  const field = document.activeElement
  return field !== null && field.matches('.input') && !field.closest('.record') && field.id !== at.customer && field.id !== at.newLine
}

export function useActions(draft: OpenDraft, screen: Screen) {
  const { company, ask } = usePlaceOf()
  const { setSearch, setNewText, setTyping, setRefusal, focusOn } = screen
  /** The lines that came from the last invoice, while nobody touches them. They leave with that customer. */
  const repeatedLines = useRef<readonly Line[] | null>(null)
  const write: OpenDraft['write'] = (next, label, group) => draft.write(next, label, group)
  /** Creating a customer or a service takes time, and in the meantime people go on writing. */
  const now = () => draft.state.written
  const goOnAt = (id: string) => {
    if (!isWritingElsewhere()) focusOn(id)
  }

  const choose = (customer: WrittenCustomer) => {
    const written = now()
    const leaves = repeatedLines.current === written.lines && written.lines.length > 0
    const isOther = JSON.stringify(customer) !== JSON.stringify(written.customer)
    write({ ...written, customer, lines: leaves && isOther ? [] : written.lines }, t.draft.did.customer)
    setSearch(null)
    say(`${customerName(customer)}.${leaves && isOther ? ` ${t.draft.customer.linesOut}` : ''}`)
    if (hasKeyboard()) goOnAt(at.newLine)
  }
  const customerChanged = (customer: Customer) => {
    const written = now()
    // In the meantime the person may have chosen another one, and that's the one that stays. Going back can still bring this one.
    if (written.customer.is === 'record' && written.customer.customer.id === customer.id) draft.write({ ...written, customer: { is: 'record', customer } })
    draft.recordChanged(customer)
  }
  /** Then nobody asks again for the NIF and the address, in this invoice and in the next ones. */
  const isPrivate = async (customer: Customer) => {
    setRefusal(null)
    const read = await ask((entry) => requests.getCustomer(entry, company, customer.id))
    if (!read.ok) return setRefusal(read)
    const saver = new RecordSaver(
      {
        save: (revision, body) => ask((entry) => requests.saveCustomer(entry, company, customer.id, revision, body)),
        read: () => ask((entry) => requests.getCustomer(entry, company, customer.id)),
      },
      read.body,
    )
    const done = await saver.save({ ...contentOfRecord(read.body.customer), is_taxable_person: false })
    if (done.is === 'saved') customerChanged(done.saved.customer)
    else setRefusal({ problem: done.is === 'refused' ? done.problem : null, outdated: done.is === 'silent' && done.outdated })
  }

  const lineActions: LineActions = {
    change: (key, change, label, group) => write(changeLine(now(), key, change), label, group),
    onTyping: (id) => {
      // Leaving the field is with `leave`.
      if (id !== null) setTyping(id)
      else draft.endGroup()
    },
    move: (key, step) => {
      const written = now()
      const from = written.lines.findIndex((it) => it.key === key) + 1
      const next = moveLine(written, key, step)
      if (next === written) return
      const label = t.draft.did.moved(from, from + step)
      write(next, label)
      say(label)
      focusOn(document.activeElement?.id || at.line('actions', key))
    },
    double: (key) => {
      const written = now()
      const next = doubleLine(written, key)
      const index = written.lines.findIndex((it) => it.key === key) + 1
      write(next, t.draft.did.doubled(index))
      say(t.draft.did.doubled(index))
      const copy = next.lines[index]
      if (copy) focusOn(at.line('description', copy.key))
    },
    remove: (key) => {
      const written = now()
      const index = written.lines.findIndex((it) => it.key === key)
      const next = removeLine(written, key)
      write(next, t.draft.did.removed(index + 1))
      say(t.draft.did.removed(index + 1))
      const near = next.lines[index] ?? next.lines.at(-1)
      focusOn(near ? at.line('description', near.key) : at.newLine)
    },
    advance: (key) => {
      const { lines } = now()
      const line = lines.find((it) => it.key === key)
      if (!line) return
      const missing: [LinePlace, boolean][] = [
        ['description', line.description.trim() === ''],
        ['quantity', line.quantity.trim() === ''],
        ['price', line.price.trim() === ''],
        ['vat', line.vat_category === null],
        ['exemption', hasNoVat(line) && line.exemption_code === null],
      ]
      const [field] = missing.find(([, isMissing]) => isMissing) ?? []
      if (field) return focusOn(at.line(field, key))
      const next = lines.slice(lines.indexOf(line) + 1).find((it) => it.quantity.trim() === '')
      focusOn(next ? at.line('quantity', next.key) : at.newLine)
    },
  }
  const addLine = (line: Line, isWriting = false) => {
    const next = addLines(now(), [line])
    write(next, t.draft.did.added(next.lines.length))
    setNewText('')
    if (!isWriting) goOnAt(at.line('quantity', line.key))
  }
  const repeat = (lines: Line[], number: string) => {
    const written = now()
    const next = addLines(written, lines)
    write(next, t.draft.did.repeated(number))
    if (written.lines.length === 0) repeatedLines.current = next.lines
    setNewText('')
    const missing = lines.find((it) => hasNoVat(it) && it.exemption_code === null)
    if (missing) focusOn(at.line('exemption', missing.key))
    else if (hasKeyboard()) focusOn(at.newLine)
  }
  const undo = () => {
    const label = draft.undo()
    if (label === null) return
    setSearch(null)
    say(t.draft.undone(label))
    // The button is gone with the last step.
    if (draft.state.undo === null) focusOn(at.newLine)
  }

  return { write, choose, customerChanged, isPrivate, lineActions, addLine, repeat, undo }
}
