// SPDX-License-Identifier: AGPL-3.0-or-later
// Made from servidor/contract. To change it, see docs/contrato.md.

import { call, download, path } from '../call.ts'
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
    fields: ['id', 'revision', 'nif', 'name', 'address', 'city', 'postal_code', 'time_zone', 'cash_vat', 'role', 'stopped', 'training'],
    errors: ['signed_out', 'must_change_password', 'not_found'],
    signal,
  })

/**
 * Only for administrators, as everything about people. No document that was issued changes. Saving the same
 * content twice gives the same answer.
 */
export const changeCompany = (company: string, revision: number, body: T.ChangeCompany, signal?: AbortSignal) =>
  call<T.NewRevision>()({
    method: 'PUT',
    address: path`/app/companies/${company}`,
    statuses: [200],
    fields: ['revision'],
    errors: ['signed_out', 'must_change_password', 'not_allowed', 'not_found', 'invalid_fields', 'precondition_required', 'changed_meanwhile'],
    revision, body, signal,
  })

/**
 * Who is in the company. Only for administrators: the others see their own role in the session.
 */
export const listPeople = (company: string, signal?: AbortSignal) =>
  call<T.People>()({
    method: 'GET',
    address: path`/app/companies/${company}/people`,
    statuses: [200],
    fields: ['items', 'invitations'],
    errors: ['signed_out', 'must_change_password', 'not_allowed', 'not_found'],
    signal,
  })

/**
 * Gives a code that works for 72 hours, and shows it only this once. If the answer gets lost, ask again: the
 * same person gets another code, and the one before stops working.
 */
export const invitePerson = (company: string, body: T.InvitePerson, signal?: AbortSignal) =>
  call<T.NewCode>()({
    method: 'POST',
    address: path`/app/companies/${company}/invitations`,
    statuses: [200],
    fields: ['code', 'ends_at'],
    errors: ['signed_out', 'must_change_password', 'not_allowed', 'not_found', 'invalid_fields', 'user_code_taken', 'already_invited'],
    body, signal,
  })

/**
 * The code stops working. It's also a success if there is no such invitation any more.
 */
export const withdrawInvitation = (company: string, id: string, signal?: AbortSignal) =>
  call<null>()({
    method: 'DELETE',
    address: path`/app/companies/${company}/invitations/${id}`,
    statuses: [204],
    fields: [],
    errors: ['signed_out', 'must_change_password', 'not_allowed', 'not_found', 'invitation_used'],
    signal,
  })

/**
 * The name and the role. It counts from the next request of that person, also with a session open.
 */
export const changePerson = (company: string, id: string, revision: number, body: T.ChangePerson, signal?: AbortSignal) =>
  call<T.NewRevision>()({
    method: 'PUT',
    address: path`/app/companies/${company}/people/${id}`,
    statuses: [200],
    fields: ['revision'],
    errors: ['signed_out', 'must_change_password', 'not_allowed', 'not_found', 'invalid_fields', 'precondition_required', 'changed_meanwhile', 'last_administrator'],
    revision, body, signal,
  })

/**
 * The next request of that person in this company gets `not_found`. Their other companies stay the same.
 * Asking twice changes nothing, and it never takes out someone who came back in the meantime.
 */
export const removePerson = (company: string, id: string, revision: number, signal?: AbortSignal) =>
  call<null>()({
    method: 'DELETE',
    address: path`/app/companies/${company}/people/${id}`,
    statuses: [204],
    fields: [],
    errors: ['signed_out', 'must_change_password', 'not_allowed', 'not_found', 'precondition_required', 'changed_meanwhile', 'last_administrator'],
    revision, signal,
  })

/**
 * For someone who forgot the password: a code that works for 24 hours, shown only this once. If the answer
 * gets lost, ask again, and the one before stops working. It ends nothing until the person uses it.
 */
export const offerRecovery = (company: string, id: string, signal?: AbortSignal) =>
  call<T.NewCode>()({
    method: 'POST',
    address: path`/app/companies/${company}/people/${id}/recovery`,
    statuses: [200],
    fields: ['code', 'ends_at'],
    errors: ['signed_out', 'must_change_password', 'not_allowed', 'not_found', 'only_installation', 'code_for_oneself', 'needs_invitation'],
    signal,
  })

/**
 * Ends the sessions of that person, who signs in with the old password and has to choose another one. If
 * someone else may know the old one, this isn't enough (docs/contrato.md).
 */
export const requireNewPassword = (company: string, id: string, signal?: AbortSignal) =>
  call<null>()({
    method: 'POST',
    address: path`/app/companies/${company}/people/${id}/new-password`,
    statuses: [204],
    fields: [],
    errors: ['signed_out', 'must_change_password', 'not_allowed', 'not_found', 'only_installation', 'needs_invitation'],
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
    fields: ['customer', 'revision', 'has_documents', 'warnings'],
    errors: ['signed_out', 'must_change_password', 'not_found'],
    signal,
  })

/**
 * Creates or changes, with the revision that was read, so that nobody puts back what someone else
 * already corrected. Whoever creates chooses the identifier. If the answer gets lost, ask again: saving
 * the same content twice gives the same answer.
 */
export const saveCustomer = (company: string, id: string, revision: number | null, body: T.SaveCustomer, signal?: AbortSignal) =>
  call<T.SavedCustomer>()({
    method: 'PUT',
    address: path`/app/companies/${company}/customers/${id}`,
    statuses: [200, 201],
    fields: ['customer', 'revision', 'has_documents', 'warnings'],
    errors: ['signed_out', 'must_change_password', 'not_allowed', 'not_found', 'invalid_fields', 'precondition_required', 'changed_meanwhile'],
    revision, body, signal,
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
    fields: ['product', 'revision', 'has_documents'],
    errors: ['signed_out', 'must_change_password', 'not_found'],
    signal,
  })

/**
 * The same as with customers.
 */
export const saveProduct = (company: string, id: string, revision: number | null, body: T.SaveProduct, signal?: AbortSignal) =>
  call<T.SavedProduct>()({
    method: 'PUT',
    address: path`/app/companies/${company}/products/${id}`,
    statuses: [200, 201],
    fields: ['product', 'revision', 'has_documents'],
    errors: ['signed_out', 'must_change_password', 'not_allowed', 'not_found', 'invalid_fields', 'precondition_required', 'changed_meanwhile'],
    revision, body, signal,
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
 * it's `invalid_fields`, with `other_draft`.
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
 * The same, for a credit or debit note. What it corrects is worked out when it's saved, so save it again to
 * count with a note that was issued in the meantime. An invoice never becomes a note, nor the other way
 * around: that's `invalid_fields`, with `other_draft`.
 *
 * The invoice and its notes are checked first, because the lines come from them. If one was changed, it's
 * `company_stopped`, and nothing is saved.
 */
export const saveNote = (company: string, id: string, revision: number | null, body: T.SaveNote, signal?: AbortSignal) =>
  call<T.SavedDraft>()({
    method: 'PUT',
    address: path`/app/companies/${company}/drafts/${id}/note`,
    statuses: [200, 201],
    fields: ['id', 'revision', 'changed_at'],
    errors: ['signed_out', 'must_change_password', 'not_allowed', 'not_found', 'invalid_fields', 'precondition_required', 'changed_meanwhile', 'draft_deleted', 'draft_issued', 'company_stopped'],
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
    fields: ['revision', 'fingerprint', 'date', 'problems', 'warnings', 'to_confirm', 'lines', 'totals'],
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
    fields: ['id', 'series_id', 'kind', 'document_number', 'atcud', 'date', 'system_entry_date', 'user_code', 'cash_vat', 'training', 'customer', 'corrects', 'lines', 'totals', 'outstanding', 'to_return', 'cancellation', 'original_printed'],
    errors: ['signed_out', 'must_change_password', 'not_allowed', 'not_found', 'draft_deleted', 'draft_changed', 'needs_confirmation', 'series_closed', 'company_stopped', 'key_reused', 'key_not_proved', 'no_producer', 'invalid_draft', 'signing_unavailable'],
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
    fields: ['id', 'series_id', 'kind', 'document_number', 'atcud', 'date', 'system_entry_date', 'user_code', 'cash_vat', 'training', 'customer', 'corrects', 'lines', 'totals', 'outstanding', 'to_return', 'cancellation', 'original_printed'],
    errors: ['signed_out', 'must_change_password', 'not_found', 'company_stopped'],
    id, signal,
  })

/**
 * What is left to correct in an invoice. Of any other document, it's `not_found`: a note that is wrong is
 * cancelled, and never corrected.
 */
export const getCorrectable = (company: string, id: string, signal?: AbortSignal) =>
  call<T.Correctable>()({
    method: 'GET',
    address: path`/app/companies/${company}/documents/${id}/correctable`,
    statuses: [200],
    fields: ['id', 'document_number', 'date', 'cash_vat', 'cancelled', 'credited', 'notes', 'left', 'lines'],
    errors: ['signed_out', 'must_change_password', 'not_found', 'company_stopped'],
    id, signal,
  })

/**
 * Only for administrators. The document stays as it was, and its number isn't used again.
 *
 * `invalid_fields` says one of `has_notes`, `has_receipts` and `has_later_notes`, which are about the whole
 * request, or what is wrong with the reason and `original_not_recovered`, these two together. Asking again gives the cancellation that exists, even with
 * another reason. If an answer gets lost, no refusal afterwards proves that it wasn't cancelled: read the
 * document, and look at `cancellation`.
 */
export const cancelDocument = (company: string, id: string, body: T.CancelDocument, signal?: AbortSignal) =>
  call<T.Cancellation>()({
    method: 'POST',
    address: path`/app/companies/${company}/documents/${id}/cancel`,
    statuses: [200],
    fields: ['system_entry_date', 'user_code', 'reason'],
    errors: ['signed_out', 'must_change_password', 'not_allowed', 'not_found', 'invalid_fields', 'needs_confirmation', 'company_stopped'],
    body, signal,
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

/**
 * Makes the SAF-T file of a year or of a month. For administrators, and for whoever only reads, such as an
 * accountant. Asking again is always safe, and makes another file with what there is by then. While
 * `training` in `GetCompany` is true, say before asking that the file is only for development, and that it
 * goes neither to the AT nor to an accountant (docs/contrato.md).
 */
export const exportSaft = (company: string, body: T.ExportSaft, signal?: AbortSignal) =>
  download({
    method: 'POST',
    address: path`/app/companies/${company}/saft`,
    statuses: [200],
    fields: ['file_name'],
    errors: ['signed_out', 'must_change_password', 'not_allowed', 'not_found', 'invalid_period', 'receipts_not_exported', 'nothing_to_export', 'company_stopped', 'no_producer'],
    body, signal,
  })

/**
 * What is wrong with a receipt, what has to be confirmed, and its totals. It takes what `IssueReceipt`
 * takes.
 */
export const checkReceipt = (company: string, id: string, body: T.ReceiptContent, signal?: AbortSignal) =>
  call<T.ReceiptCheck>()({
    method: 'POST',
    address: path`/app/companies/${company}/receipts/${id}/check`,
    statuses: [200],
    fields: ['date', 'problems', 'warnings', 'to_confirm', 'totals'],
    errors: ['signed_out', 'must_change_password', 'not_found', 'already_issued', 'company_stopped'],
    body, signal,
  })

/**
 * The screen chooses the identifier when someone starts to write down what was received, and it's
 * always the same one until there is a receipt. Asking again with the same content gives the same
 * receipt, and with another content it's `already_issued`. If an answer gets lost, no refusal
 * afterwards proves that nothing was issued. Only the receipt proves that it was.
 */
export const issueReceipt = (company: string, id: string, body: T.ReceiptContent, signal?: AbortSignal) =>
  call<T.Receipt>()({
    method: 'POST',
    address: path`/app/companies/${company}/receipts/${id}/issue`,
    statuses: [200],
    fields: ['id', 'series_id', 'document_number', 'atcud', 'date', 'system_entry_date', 'user_code', 'training', 'customer', 'lines', 'payments', 'withholdings', 'waives_withholding', 'totals', 'cancellation', 'original_printed'],
    errors: ['signed_out', 'must_change_password', 'not_allowed', 'not_found', 'already_issued', 'needs_confirmation', 'company_stopped', 'no_producer', 'invalid_receipt', 'signing_unavailable', 'key_reused', 'key_not_proved'],
    id, body, signal,
  })

/**
 * The last issued comes first. The cancelled ones are also here, and say so.
 */
export const listReceipts = (company: string, query: T.ListReceipts, signal?: AbortSignal) =>
  call<T.Page<T.ReceiptSummary>>()({
    method: 'GET',
    address: path`/app/companies/${company}/receipts`,
    statuses: [200],
    fields: ['items', 'next'],
    errors: ['signed_out', 'must_change_password', 'not_found'],
    query, signal,
  })

export const getReceipt = (company: string, id: string, signal?: AbortSignal) =>
  call<T.Receipt>()({
    method: 'GET',
    address: path`/app/companies/${company}/receipts/${id}`,
    statuses: [200],
    fields: ['id', 'series_id', 'document_number', 'atcud', 'date', 'system_entry_date', 'user_code', 'training', 'customer', 'lines', 'payments', 'withholdings', 'waives_withholding', 'totals', 'cancellation', 'original_printed'],
    errors: ['signed_out', 'must_change_password', 'not_found', 'company_stopped'],
    id, signal,
  })

/**
 * The same as with documents: only the first one is the original, even if the answer gets lost.
 */
export const printReceipt = (company: string, id: string, signal?: AbortSignal) =>
  call<T.PrintedDocument>()({
    method: 'POST',
    address: path`/app/companies/${company}/receipts/${id}/pdf`,
    statuses: [200],
    fields: ['pdf', 'is_original', 'file_name'],
    errors: ['signed_out', 'must_change_password', 'not_found', 'company_stopped'],
    signal,
  })

/**
 * Only for administrators. What it settled is outstanding again. Asking twice gives the cancellation
 * that exists, whatever the reason.
 */
export const cancelReceipt = (company: string, id: string, body: T.CancelDocument, signal?: AbortSignal) =>
  call<T.Cancellation>()({
    method: 'POST',
    address: path`/app/companies/${company}/receipts/${id}/cancel`,
    statuses: [200],
    fields: ['system_entry_date', 'user_code', 'reason'],
    errors: ['signed_out', 'must_change_password', 'not_allowed', 'not_found', 'invalid_fields', 'needs_confirmation', 'company_stopped'],
    body, signal,
  })

/**
 * What is still to be received or, with a filter, what is to be given back. The oldest comes first: by
 * date, and then by number.
 */
export const listOutstanding = (company: string, query: T.ListOutstanding, signal?: AbortSignal) =>
  call<T.Page<T.OutstandingDocument>>()({
    method: 'GET',
    address: path`/app/companies/${company}/outstanding`,
    statuses: [200],
    fields: ['items', 'next'],
    errors: ['signed_out', 'must_change_password', 'not_found'],
    query, signal,
  })
