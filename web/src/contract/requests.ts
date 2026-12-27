// SPDX-License-Identifier: AGPL-3.0-or-later
// Made from servidor/contract. To change it, see docs/contrato.md.

import { call, path } from '../call.ts'
import type * as T from './types.ts'

/**
 * The cookie of the session comes with the answer.
 */
export const signIn = (body: T.SignIn, signal?: AbortSignal) =>
  call<T.Session>()({
    method: 'POST',
    address: path`/app/session`,
    statuses: [200],
    fields: ['login', 'must_change_password', 'companies'],
    errors: ['wrong_credentials', 'too_many_attempts', 'invalid_fields'],
    secrets: ['password'],
    body, signal,
  })

/**
 * Who is signed in, and in which companies they are.
 */
export const getSession = (signal?: AbortSignal) =>
  call<T.Session>()({
    method: 'GET',
    address: path`/app/session`,
    statuses: [200],
    fields: ['login', 'must_change_password', 'companies'],
    errors: ['signed_out'],
    signal,
  })

/**
 * It works even if the session already ended.
 */
export const signOut = (signal?: AbortSignal) =>
  call<null>()({
    method: 'DELETE',
    address: path`/app/session`,
    statuses: [204],
    fields: [],
    errors: [],
    signal,
  })

/**
 * What a code is for, without using it.
 */
export const aboutCode = (body: T.AboutCode, signal?: AbortSignal) =>
  call<T.CodeUse>()({
    method: 'POST',
    address: path`/app/codes/about`,
    statuses: [200],
    fields: ['for'],
    errors: ['invalid_code', 'invalid_fields'],
    secrets: ['code'],
    body, signal,
  })

/**
 * Uses a code. It opens no session: whoever joined or recovered the access signs in next. A code
 * works once, so asking again after a lost answer is always refused. Sign in with the name and the
 * password that were chosen, to know if it was used.
 */
export const redeemCode = (body: T.RedeemCode, signal?: AbortSignal) =>
  call<T.RedeemedCode>()({
    method: 'POST',
    address: path`/app/codes/redeem`,
    statuses: [200],
    fields: ['login'],
    errors: ['signed_out', 'must_change_password', 'invalid_code', 'invalid_fields', 'login_taken', 'already_member', 'too_many_attempts'],
    secrets: ['code', 'password'],
    body, signal,
  })

/**
 * Ends all the sessions of the person, and starts another one here. The cookie comes with the
 * answer. It has nothing else, for the same reason as with a code: ask for the session next.
 * After a lost answer, sign in with the new password, and then with the old one.
 */
export const changePassword = (body: T.ChangePassword, signal?: AbortSignal) =>
  call<null>()({
    method: 'PUT',
    address: path`/app/password`,
    statuses: [204],
    fields: [],
    errors: ['signed_out', 'wrong_password', 'too_many_attempts', 'invalid_fields'],
    secrets: ['current', 'new'],
    body, signal,
  })

export const getCompany = (company: string, signal?: AbortSignal) =>
  call<T.Company>()({
    method: 'GET',
    address: path`/app/companies/${company}`,
    statuses: [200],
    fields: ['id', 'nif', 'name', 'address', 'city', 'postal_code', 'time_zone', 'cash_vat', 'role', 'stopped', 'training'],
    errors: ['signed_out', 'must_change_password', 'not_found'],
    signal,
  })

export const listSeries = (company: string, signal?: AbortSignal) =>
  call<T.SeriesList>()({
    method: 'GET',
    address: path`/app/companies/${company}/series`,
    statuses: [200],
    fields: ['items'],
    errors: ['signed_out', 'must_change_password', 'not_found'],
    signal,
  })

/**
 * By name.
 */
export const listCustomers = (company: string, query: T.Search, signal?: AbortSignal) =>
  call<T.Page<T.Customer>>()({
    method: 'GET',
    address: path`/app/companies/${company}/customers`,
    statuses: [200],
    fields: ['items', 'next'],
    errors: ['signed_out', 'must_change_password', 'not_found'],
    query, signal,
  })

export const getCustomer = (company: string, id: string, signal?: AbortSignal) =>
  call<T.SavedCustomer>()({
    method: 'GET',
    address: path`/app/companies/${company}/customers/${id}`,
    statuses: [200],
    fields: ['customer', 'has_documents', 'warnings'],
    errors: ['signed_out', 'must_change_password', 'not_found'],
    signal,
  })

/**
 * Creates or changes. Whoever creates chooses the identifier, so that asking twice doesn't make
 * two. If two people change it at the same time, the last one wins.
 */
export const saveCustomer = (company: string, id: string, body: T.SaveCustomer, signal?: AbortSignal) =>
  call<T.SavedCustomer>()({
    method: 'PUT',
    address: path`/app/companies/${company}/customers/${id}`,
    statuses: [200, 201],
    fields: ['customer', 'has_documents', 'warnings'],
    errors: ['signed_out', 'must_change_password', 'not_allowed', 'not_found', 'invalid_fields'],
    body, signal,
  })

/**
 * By description.
 */
export const listProducts = (company: string, query: T.Search, signal?: AbortSignal) =>
  call<T.Page<T.Product>>()({
    method: 'GET',
    address: path`/app/companies/${company}/products`,
    statuses: [200],
    fields: ['items', 'next'],
    errors: ['signed_out', 'must_change_password', 'not_found'],
    query, signal,
  })

export const getProduct = (company: string, id: string, signal?: AbortSignal) =>
  call<T.SavedProduct>()({
    method: 'GET',
    address: path`/app/companies/${company}/products/${id}`,
    statuses: [200],
    fields: ['product', 'has_documents'],
    errors: ['signed_out', 'must_change_password', 'not_found'],
    signal,
  })

/**
 * The same as with customers.
 */
export const saveProduct = (company: string, id: string, body: T.SaveProduct, signal?: AbortSignal) =>
  call<T.SavedProduct>()({
    method: 'PUT',
    address: path`/app/companies/${company}/products/${id}`,
    statuses: [200, 201],
    fields: ['product', 'has_documents'],
    errors: ['signed_out', 'must_change_password', 'not_allowed', 'not_found', 'invalid_fields'],
    body, signal,
  })

/**
 * The newest comes first. Saving one doesn't change its place.
 */
export const listDrafts = (company: string, query: T.List, signal?: AbortSignal) =>
  call<T.Page<T.DraftSummary>>()({
    method: 'GET',
    address: path`/app/companies/${company}/drafts`,
    statuses: [200],
    fields: ['items', 'next'],
    errors: ['signed_out', 'must_change_password', 'not_found'],
    query, signal,
  })

export const getDraft = (company: string, id: string, signal?: AbortSignal) =>
  call<T.Draft>()({
    method: 'GET',
    address: path`/app/companies/${company}/drafts/${id}`,
    statuses: [200],
    fields: ['id', 'revision', 'created_by', 'changed_by', 'changed_at', 'fingerprint', 'series_id', 'cash_vat', 'date', 'today', 'customer', 'customer_missing', 'corrects', 'lines'],
    errors: ['signed_out', 'must_change_password', 'not_found', 'draft_deleted', 'draft_issued', 'company_stopped'],
    id, signal,
  })

/**
 * Creates or changes. It takes a draft that isn't finished. If the answer gets lost, ask again:
 * saving the same content twice gives the same answer. A draft of a note isn't saved with this:
 * it's `invalid_fields`, with `unsupported_type`.
 */
export const saveDraft = (company: string, id: string, revision: number | null, body: T.SaveDraft, signal?: AbortSignal) =>
  call<T.SavedDraft>()({
    method: 'PUT',
    address: path`/app/companies/${company}/drafts/${id}`,
    statuses: [200, 201],
    fields: ['id', 'revision', 'changed_at'],
    errors: ['signed_out', 'must_change_password', 'not_allowed', 'not_found', 'invalid_fields', 'precondition_required', 'changed_meanwhile', 'draft_deleted', 'draft_issued'],
    id, revision, body, signal,
  })

/**
 * Deleting it again is a success.
 */
export const deleteDraft = (company: string, id: string, revision: number, signal?: AbortSignal) =>
  call<null>()({
    method: 'DELETE',
    address: path`/app/companies/${company}/drafts/${id}`,
    statuses: [204],
    fields: [],
    errors: ['signed_out', 'must_change_password', 'not_allowed', 'not_found', 'precondition_required', 'changed_meanwhile', 'draft_issued'],
    revision, signal,
  })

/**
 * What is missing to issue the draft that is saved, and its totals.
 */
export const checkDraft = (company: string, id: string, signal?: AbortSignal) =>
  call<T.DraftCheck>()({
    method: 'POST',
    address: path`/app/companies/${company}/drafts/${id}/check`,
    statuses: [200],
    fields: ['revision', 'fingerprint', 'date', 'problems', 'warnings', 'to_confirm', 'totals'],
    errors: ['signed_out', 'must_change_password', 'not_found', 'draft_deleted', 'draft_issued', 'company_stopped'],
    signal,
  })

/**
 * Asking again to issue the same draft is always safe: it gives the same document, and never makes
 * another. If an answer gets lost, no refusal afterwards proves that nothing was issued. Only the
 * document proves that it was. Never offer another draft for the same sale, unless this one was
 * deleted, which can't be issued any more, or its document was cancelled, which is what asking
 * again would give. If someone else issued it first, the document can be different from the draft
 * that was seen: show the document.
 */
export const issueDraft = (company: string, id: string, body: T.IssueDraft, signal?: AbortSignal) =>
  call<T.Document>()({
    method: 'POST',
    address: path`/app/companies/${company}/drafts/${id}/issue`,
    statuses: [200],
    fields: ['id', 'series_id', 'kind', 'document_number', 'atcud', 'date', 'system_entry_date', 'user_code', 'cash_vat', 'training', 'customer', 'corrects', 'lines', 'totals', 'cancellation', 'original_printed'],
    errors: ['signed_out', 'must_change_password', 'not_allowed', 'not_found', 'draft_deleted', 'draft_changed', 'needs_confirmation', 'series_closed', 'company_stopped', 'invalid_draft', 'signing_unavailable'],
    id, body, signal,
  })

/**
 * The last issued comes first. With a customer, it finds their last invoice: notes, and invoices
 * that were cancelled or credited, are also here and say so.
 */
export const listDocuments = (company: string, query: T.ListDocuments, signal?: AbortSignal) =>
  call<T.Page<T.DocumentSummary>>()({
    method: 'GET',
    address: path`/app/companies/${company}/documents`,
    statuses: [200],
    fields: ['items', 'next'],
    errors: ['signed_out', 'must_change_password', 'not_found'],
    query, signal,
  })

export const getDocument = (company: string, id: string, signal?: AbortSignal) =>
  call<T.Document>()({
    method: 'GET',
    address: path`/app/companies/${company}/documents/${id}`,
    statuses: [200],
    fields: ['id', 'series_id', 'kind', 'document_number', 'atcud', 'date', 'system_entry_date', 'user_code', 'cash_vat', 'training', 'customer', 'corrects', 'lines', 'totals', 'cancellation', 'original_printed'],
    errors: ['signed_out', 'must_change_password', 'not_found', 'company_stopped'],
    id, signal,
  })

/**
 * Makes the PDF. Only the first one is the original, so ask for it only when a person wants the
 * file, and never to show a preview or to try again without asking. `original_printed` in the
 * document says if that one is already gone, which also happens when the answer gets lost.
 */
export const printDocument = (company: string, id: string, signal?: AbortSignal) =>
  call<T.PrintedDocument>()({
    method: 'POST',
    address: path`/app/companies/${company}/documents/${id}/pdf`,
    statuses: [200],
    fields: ['pdf', 'is_original', 'file_name'],
    errors: ['signed_out', 'must_change_password', 'not_found', 'company_stopped'],
    signal,
  })
