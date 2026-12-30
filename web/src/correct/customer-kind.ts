// SPDX-License-Identifier: AGPL-3.0-or-later
// Whether a document is of someone who can deduct its VAT. What is right for a company can be wrong for them, or too much to ask. The
// document doesn't say it, and neither does the draft of its note, which begins from it. Only the record does.
import { usePlaceOf } from '../company/place.tsx'
import * as requests from '../contract/requests.ts'
import { NO_NIF } from '../draft/content.ts'
import { useLoaded } from '../parts/loaded.ts'

/** `unknown` while nobody wrote in the record if the customer has an activity. Without a `customer`, there is nobody to ask about yet. */
export function useCustomerKind(customer: { id: string | null; nif: string | null } | null | undefined): 'private' | 'business' | 'unknown' {
  const { company, ask } = usePlaceOf()
  const id = customer?.id ?? null
  const [loaded] = useLoaded(id && `customer ${id}`, () => ask((entry) => requests.getCustomer(entry, company, id ?? '')))
  if (customer === undefined) return 'unknown'
  // Without a NIF in the invoice, the server also takes them for a final consumer.
  if (customer === null || id === null || customer.nif === null || customer.nif === NO_NIF) return 'private'
  const isTaxable = loaded.body?.customer.is_taxable_person
  return isTaxable === undefined || isTaxable === null ? 'unknown' : isTaxable ? 'business' : 'private'
}
