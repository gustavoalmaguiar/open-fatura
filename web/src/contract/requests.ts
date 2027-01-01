// SPDX-License-Identifier: AGPL-3.0-or-later
// Made from servidor/contract. To change it, see docs/contrato.md.

import { call, download, path } from '../call.ts'
import type * as T from './types.ts'

/**
 * The cookie of the session comes with the answer. It's only for this company: a session in another one stays
 * as it was. A company that doesn't exist answers as a wrong password.
 */
export const signIn = (company: string, body: T.SignIn, signal?: AbortSignal) =>
  call<T.Session>()({
    method: 'POST',
    address: path`/app/companies/${company}/session`,
    statuses: [200],
    fields: ['entry', 'company_id', 'company_name', 'company_nif', 'login', 'must_change_password', 'membership'],
    errors: ['wrong_credentials', 'too_many_attempts', 'invalid_fields'],
    secrets: ['password'],
    body, signal,
  })

/**
 * The same, for someone who only knows the NIF of the company. It never says whether there is a company with
 * that NIF, so whatever is only of that company is also `wrong_credentials`: having to wait after too many
 * attempts, or a database that doesn't answer. The screen has to say that it can be that.
 */
export const signInByNif = (body: T.SignInByNif, signal?: AbortSignal) =>
  call<T.Session>()({
    method: 'POST',
    address: path`/app/session`,
    statuses: [200],
    fields: ['entry', 'company_id', 'company_name', 'company_nif', 'login', 'must_change_password', 'membership'],
    errors: ['wrong_credentials', 'invalid_fields'],
    secrets: ['password'],
    body, signal,
  })

/**
 * Who is signed in to this company.
 */
export const getSession = (company: string, signal?: AbortSignal) =>
  call<T.Session>()({
    method: 'GET',
    address: path`/app/companies/${company}/session`,
    statuses: [200],
    fields: ['entry', 'company_id', 'company_name', 'company_nif', 'login', 'must_change_password', 'membership'],
    errors: ['signed_out'],
    signal,
  })

/**
 * It works even if the session already ended. It only ends the one that the screen says, and only in this
 * company.
 */
export const signOut = (entry: string, company: string, signal?: AbortSignal) =>
  call<null>()({
    method: 'DELETE',
    address: path`/app/companies/${company}/session`,
    statuses: [204],
    fields: [],
    errors: ['other_entry'],
    entry, signal,
  })

/**
 * Whom to talk to when the program can't help. Anyone can ask, and it answers even when a company doesn't open or
 * when there are too many requests for anything else. Ask when the page opens, and keep it: later there may be no
 * network. If it fails, the screens are as if there was no contact.
 */
export const getInstallation = (signal?: AbortSignal) =>
  call<T.Installation>()({
    method: 'GET',
    address: path`/app/installation`,
    statuses: [200],
    fields: ['contact'],
    errors: [],
    signal,
  })

/**
 * Where this browser is signed in. It only looks at the cookies of this request, so it says nothing to anyone
 * else. Without any, the list is empty.
 */
export const listSessions = (signal?: AbortSignal) =>
  call<T.Sessions>()({
    method: 'GET',
    address: path`/app/sessions`,
    statuses: [200],
    fields: ['items', 'unanswered'],
    errors: [],
    signal,
  })

/**
 * Leaves every company of this browser at once. It has no entry, because all that it can do is leave.
 */
export const signOutOfAll = (signal?: AbortSignal) =>
  call<T.SignedOutOfAll>()({
    method: 'DELETE',
    address: path`/app/sessions`,
    statuses: [200],
    fields: ['unanswered'],
    errors: [],
    signal,
  })

/**
 * What a code is for, without using it. A company that doesn't exist answers as a wrong code.
 */
export const aboutCode = (company: string, body: T.AboutCode, signal?: AbortSignal) =>
  call<T.CodeUse>()({
    method: 'POST',
    address: path`/app/companies/${company}/codes/about`,
    statuses: [200],
    fields: ['for'],
    errors: ['invalid_code', 'invalid_fields'],
    secrets: ['code'],
    body, signal,
  })

/**
 * Uses a code. It opens no session: whoever joined or recovered the access signs in next. A code works
 * once, so asking again after a lost answer is always refused. Sign in with the name and the password that
 * were chosen, to know if it was used.
 */
export const redeemCode = (company: string, body: T.RedeemCode, signal?: AbortSignal) =>
  call<T.RedeemedCode>()({
    method: 'POST',
    address: path`/app/companies/${company}/codes/redeem`,
    statuses: [200],
    fields: ['login'],
    errors: ['invalid_code', 'invalid_fields', 'login_taken', 'too_many_attempts', 'must_change_password'],
    secrets: ['code', 'password'],
    body, signal,
  })

/**
 * Ends all the sessions of the person in this company, and starts another one here. The password in other
 * companies stays the same, and the screen has to say so. The cookie comes with the answer, which only says
 * which session it is, for the next requests. It has nothing else, for the same reason as with a code.
 * After a lost answer, sign in with the new password, and then with the old one.
 */
export const changePassword = (entry: string, company: string, body: T.ChangePassword, signal?: AbortSignal) =>
  call<T.NewEntry>()({
    method: 'PUT',
    address: path`/app/companies/${company}/password`,
    statuses: [200],
    fields: ['entry'],
    errors: ['signed_out', 'other_entry', 'wrong_password', 'too_many_attempts', 'invalid_fields'],
    secrets: ['current', 'new'],
    entry, body, signal,
  })

export const getCompany = (entry: string, company: string, signal?: AbortSignal) =>
  call<T.Company>()({
    method: 'GET',
    address: path`/app/companies/${company}`,
    statuses: [200],
    fields: ['id', 'revision', 'nif', 'name', 'address', 'city', 'postal_code', 'email', 'email_changed', 'email_is_from_a_copy', 'time_zone', 'particulars', 'equity_due', 'lines', 'cash_vat', 'role', 'stopped', 'training', 'rates_to_review'],
    errors: ['signed_out', 'other_entry', 'must_change_password', 'not_found'],
    entry, signal,
  })

/**
 * Only for administrators, as everything about people. No document that was issued changes. Saving the same
 * content twice gives the same answer.
 */
export const changeCompany = (entry: string, company: string, revision: number, body: T.ChangeCompany, signal?: AbortSignal) =>
  call<T.NewRevision>()({
    method: 'PUT',
    address: path`/app/companies/${company}`,
    statuses: [200],
    fields: ['revision'],
    errors: ['signed_out', 'other_entry', 'must_change_password', 'not_allowed', 'not_found', 'invalid_fields', 'precondition_required', 'changed_meanwhile'],
    entry, revision, body, signal,
  })

/**
 * Only for administrators. The revision is the one of the company. Saving the same twice gives the same answer.
 */
export const changeCompanyEmail = (entry: string, company: string, revision: number, body: T.ChangeCompanyEmail, signal?: AbortSignal) =>
  call<T.NewRevision>()({
    method: 'PUT',
    address: path`/app/companies/${company}/email`,
    statuses: [200],
    fields: ['revision'],
    errors: ['signed_out', 'other_entry', 'must_change_password', 'not_allowed', 'not_found', 'invalid_fields', 'precondition_required', 'changed_meanwhile'],
    entry, revision, body, signal,
  })

/**
 * Only for administrators. The revision is the one of the company. Saving the same twice gives the same answer.
 */
export const changeParticulars = (entry: string, company: string, revision: number, body: T.ChangeParticulars, signal?: AbortSignal) =>
  call<T.NewRevision>()({
    method: 'PUT',
    address: path`/app/companies/${company}/particulars`,
    statuses: [200],
    fields: ['revision'],
    errors: ['signed_out', 'other_entry', 'must_change_password', 'not_allowed', 'not_found', 'invalid_fields', 'precondition_required', 'changed_meanwhile'],
    entry, revision, body, signal,
  })

/**
 * Someone looked at the rates in the records of the products. Only for administrators, who can correct them: an
 * accountant sees `rates_to_review` too, and tells them what to change. Saying it twice is the same as once. Read
 * the company again afterwards: a page that was open since December said the year before.
 */
export const reviewRates = (entry: string, company: string, body: T.ReviewRates, signal?: AbortSignal) =>
  call<null>()({
    method: 'POST',
    address: path`/app/companies/${company}/rates/review`,
    statuses: [204],
    fields: [],
    errors: ['signed_out', 'other_entry', 'must_change_password', 'not_allowed', 'not_found', 'invalid_fields'],
    entry, body, signal,
  })

/**
 * Who is in the company. Only for administrators: the others see their own role in the session.
 */
export const listPeople = (entry: string, company: string, signal?: AbortSignal) =>
  call<T.People>()({
    method: 'GET',
    address: path`/app/companies/${company}/people`,
    statuses: [200],
    fields: ['items', 'invitations'],
    errors: ['signed_out', 'other_entry', 'must_change_password', 'not_allowed', 'not_found'],
    entry, signal,
  })

/**
 * Gives a code that works for 72 hours, and shows it only this once. If the answer gets lost, ask again: the
 * same person gets another code, and the one before stops working.
 */
export const invitePerson = (entry: string, company: string, body: T.InvitePerson, signal?: AbortSignal) =>
  call<T.NewCode>()({
    method: 'POST',
    address: path`/app/companies/${company}/invitations`,
    statuses: [200],
    fields: ['code', 'ends_at'],
    errors: ['signed_out', 'other_entry', 'must_change_password', 'not_allowed', 'not_found', 'invalid_fields', 'user_code_taken', 'already_invited'],
    entry, body, signal,
  })

/**
 * The code stops working. It's also a success if there is no such invitation any more.
 */
export const withdrawInvitation = (entry: string, company: string, id: string, signal?: AbortSignal) =>
  call<null>()({
    method: 'DELETE',
    address: path`/app/companies/${company}/invitations/${id}`,
    statuses: [204],
    fields: [],
    errors: ['signed_out', 'other_entry', 'must_change_password', 'not_allowed', 'not_found', 'invitation_used'],
    entry, signal,
  })

/**
 * The name and the role. It counts from the next request of that person, also with a session open.
 */
export const changePerson = (entry: string, company: string, id: string, revision: number, body: T.ChangePerson, signal?: AbortSignal) =>
  call<T.NewRevision>()({
    method: 'PUT',
    address: path`/app/companies/${company}/people/${id}`,
    statuses: [200],
    fields: ['revision'],
    errors: ['signed_out', 'other_entry', 'must_change_password', 'not_allowed', 'not_found', 'invalid_fields', 'precondition_required', 'changed_meanwhile', 'last_administrator'],
    entry, revision, body, signal,
  })

/**
 * The next request of that person in this company gets `not_found`. Their other companies stay the same.
 * Asking twice changes nothing, and it never takes out someone who came back in the meantime.
 */
export const removePerson = (entry: string, company: string, id: string, revision: number, signal?: AbortSignal) =>
  call<null>()({
    method: 'DELETE',
    address: path`/app/companies/${company}/people/${id}`,
    statuses: [204],
    fields: [],
    errors: ['signed_out', 'other_entry', 'must_change_password', 'not_allowed', 'not_found', 'precondition_required', 'changed_meanwhile', 'last_administrator'],
    entry, revision, signal,
  })

/**
 * For someone who forgot the password: a code that works for 24 hours, shown only this once. If the answer
 * gets lost, ask again, and the one before stops working. It ends nothing until the person uses it.
 */
export const offerRecovery = (entry: string, company: string, id: string, signal?: AbortSignal) =>
  call<T.NewCode>()({
    method: 'POST',
    address: path`/app/companies/${company}/people/${id}/recovery`,
    statuses: [200],
    fields: ['code', 'ends_at'],
    errors: ['signed_out', 'other_entry', 'must_change_password', 'not_allowed', 'not_found', 'code_for_oneself', 'needs_invitation'],
    entry, signal,
  })

/**
 * Ends the sessions of that person, who signs in with the old password and has to choose another one. If
 * someone else may know the old one, this isn't enough (docs/contrato.md).
 */
export const requireNewPassword = (entry: string, company: string, id: string, signal?: AbortSignal) =>
  call<null>()({
    method: 'POST',
    address: path`/app/companies/${company}/people/${id}/new-password`,
    statuses: [204],
    fields: [],
    errors: ['signed_out', 'other_entry', 'must_change_password', 'not_allowed', 'not_found', 'needs_invitation'],
    entry, signal,
  })

export const listSeries = (entry: string, company: string, signal?: AbortSignal) =>
  call<T.SeriesList>()({
    method: 'GET',
    address: path`/app/companies/${company}/series`,
    statuses: [200],
    fields: ['items', 'to_create'],
    errors: ['signed_out', 'other_entry', 'must_change_password', 'not_found'],
    entry, signal,
  })

/**
 * Only for administrators. Today it's always a series for training. Whoever creates it chooses the identifier. If the
 * answer gets lost, ask again: with the same content it's the same series, and with another one it's
 * `series_already_created`. Nobody can delete or change a series, and its code never serves again for that kind.
 */
export const createSeries = (entry: string, company: string, id: string, body: T.CreateSeries, signal?: AbortSignal) =>
  call<T.Series>()({
    method: 'PUT',
    address: path`/app/companies/${company}/series/${id}`,
    statuses: [200],
    fields: ['id', 'kind', 'code', 'cash_vat', 'training'],
    errors: ['signed_out', 'other_entry', 'must_change_password', 'not_allowed', 'not_found', 'invalid_fields', 'series_already_created'],
    entry, id, body, signal,
  })

/**
 * By name.
 */
export const listCustomers = (entry: string, company: string, query: T.Search, signal?: AbortSignal) =>
  call<T.Found<T.Customer>>()({
    method: 'GET',
    address: path`/app/companies/${company}/customers`,
    statuses: [200],
    fields: ['items', 'next', 'approximate'],
    errors: ['signed_out', 'other_entry', 'must_change_password', 'not_found'],
    entry, query, signal,
  })

export const getCustomer = (entry: string, company: string, id: string, signal?: AbortSignal) =>
  call<T.SavedCustomer>()({
    method: 'GET',
    address: path`/app/companies/${company}/customers/${id}`,
    statuses: [200],
    fields: ['customer', 'revision', 'has_documents', 'warnings'],
    errors: ['signed_out', 'other_entry', 'must_change_password', 'not_found'],
    entry, signal,
  })

/**
 * Creates or changes, with the revision that was read, so that nobody puts back what someone else
 * already corrected. Whoever creates chooses the identifier. If the answer gets lost, ask again: saving
 * the same content twice gives the same answer.
 */
export const saveCustomer = (entry: string, company: string, id: string, revision: number | null, body: T.SaveCustomer, signal?: AbortSignal) =>
  call<T.SavedCustomer>()({
    method: 'PUT',
    address: path`/app/companies/${company}/customers/${id}`,
    statuses: [200, 201],
    fields: ['customer', 'revision', 'has_documents', 'warnings'],
    errors: ['signed_out', 'other_entry', 'must_change_password', 'not_allowed', 'not_found', 'invalid_fields', 'precondition_required', 'changed_meanwhile'],
    entry, revision, body, signal,
  })

/**
 * Where the customer receives documents by email. Without any, everything is `null`, and it isn't an error. Whoever
 * only reads sees it too.
 */
export const getCustomerEmail = (entry: string, company: string, id: string, signal?: AbortSignal) =>
  call<T.CustomerEmail>()({
    method: 'GET',
    address: path`/app/companies/${company}/customers/${id}/email`,
    statuses: [200],
    fields: ['revision', 'email', 'answer', 'is_from_a_copy'],
    errors: ['signed_out', 'other_entry', 'must_change_password', 'not_found'],
    entry, signal,
  })

/**
 * Writes down the address, and what the customer said. The two always go together, so nobody can change one and leave
 * the answer of the other. As with the record, saving the same content twice gives the same answer. It
 * doesn't move the revision of the record.
 */
export const saveCustomerEmail = (entry: string, company: string, id: string, revision: number | null, body: T.SaveCustomerEmail, signal?: AbortSignal) =>
  call<T.CustomerEmail>()({
    method: 'PUT',
    address: path`/app/companies/${company}/customers/${id}/email`,
    statuses: [200, 201],
    fields: ['revision', 'email', 'answer', 'is_from_a_copy'],
    errors: ['signed_out', 'other_entry', 'must_change_password', 'not_allowed', 'not_found', 'invalid_fields', 'precondition_required', 'changed_meanwhile'],
    entry, revision, body, signal,
  })

/**
 * All that was ever written, the last one first.
 */
export const listCustomerEmails = (entry: string, company: string, id: string, query: T.List, signal?: AbortSignal) =>
  call<T.Page<T.CustomerEmailChange>>()({
    method: 'GET',
    address: path`/app/companies/${company}/customers/${id}/email/changes`,
    statuses: [200],
    fields: ['items', 'next'],
    errors: ['signed_out', 'other_entry', 'must_change_password', 'not_found'],
    entry, query, signal,
  })

/**
 * Takes an address out of the history, from every change of this customer that has it. What the customer said, who wrote
 * it down and when stay. Not the address that counts now (`email_in_use`), nor one that the customer accepted
 * (`email_was_accepted`), unless it was someone else's. Asking twice changes nothing.
 */
export const eraseCustomerEmail = (entry: string, company: string, id: string, body: T.EraseCustomerEmail, signal?: AbortSignal) =>
  call<null>()({
    method: 'POST',
    address: path`/app/companies/${company}/customers/${id}/email/erase`,
    statuses: [204],
    fields: [],
    errors: ['signed_out', 'other_entry', 'must_change_password', 'not_allowed', 'not_found', 'invalid_fields'],
    entry, body, signal,
  })

/**
 * By description.
 */
export const listProducts = (entry: string, company: string, query: T.Search, signal?: AbortSignal) =>
  call<T.Found<T.ListedProduct>>()({
    method: 'GET',
    address: path`/app/companies/${company}/products`,
    statuses: [200],
    fields: ['items', 'next', 'approximate'],
    errors: ['signed_out', 'other_entry', 'must_change_password', 'not_found'],
    entry, query, signal,
  })

export const getProduct = (entry: string, company: string, id: string, signal?: AbortSignal) =>
  call<T.SavedProduct>()({
    method: 'GET',
    address: path`/app/companies/${company}/products/${id}`,
    statuses: [200],
    fields: ['product', 'revision', 'has_documents', 'usual', 'dropped_price'],
    errors: ['signed_out', 'other_entry', 'must_change_password', 'not_found'],
    entry, signal,
  })

/**
 * What a new line with a product probably has. Only for whoever can write it.
 */
export const proposeLine = (entry: string, company: string, id: string, query: T.ProposeLine, signal?: AbortSignal) =>
  call<T.LineProposal>()({
    method: 'GET',
    address: path`/app/companies/${company}/products/${id}/proposal`,
    statuses: [200],
    fields: ['date', 'tax_point_date', 'price_options', 'vat_options', 'ended_exemption', 'usual'],
    errors: ['signed_out', 'other_entry', 'must_change_password', 'not_allowed', 'not_found'],
    entry, query, signal,
  })

/**
 * The same as with customers.
 */
export const saveProduct = (entry: string, company: string, id: string, revision: number | null, body: T.SaveProduct, signal?: AbortSignal) =>
  call<T.SavedProduct>()({
    method: 'PUT',
    address: path`/app/companies/${company}/products/${id}`,
    statuses: [200, 201],
    fields: ['product', 'revision', 'has_documents', 'usual', 'dropped_price'],
    errors: ['signed_out', 'other_entry', 'must_change_password', 'not_allowed', 'not_found', 'invalid_fields', 'precondition_required', 'changed_meanwhile'],
    entry, revision, body, signal,
  })

/**
 * The newest comes first. Saving one doesn't change its place.
 */
export const listDrafts = (entry: string, company: string, query: T.List, signal?: AbortSignal) =>
  call<T.Page<T.DraftSummary>>()({
    method: 'GET',
    address: path`/app/companies/${company}/drafts`,
    statuses: [200],
    fields: ['items', 'next'],
    errors: ['signed_out', 'other_entry', 'must_change_password', 'not_found'],
    entry, query, signal,
  })

export const getDraft = (entry: string, company: string, id: string, signal?: AbortSignal) =>
  call<T.Draft>()({
    method: 'GET',
    address: path`/app/companies/${company}/drafts/${id}`,
    statuses: [200],
    fields: ['id', 'revision', 'created_by', 'changed_by', 'changed_at', 'fingerprint', 'series_id', 'cash_vat', 'date', 'today', 'customer', 'customer_missing', 'corrects', 'lines', 'payments', 'withholdings', 'waives_withholding'],
    errors: ['signed_out', 'other_entry', 'must_change_password', 'not_found', 'draft_deleted', 'draft_issued', 'company_stopped'],
    entry, id, signal,
  })

/**
 * Creates or changes. It takes a draft that isn't finished. If the answer gets lost, ask again:
 * saving the same content twice gives the same answer. A draft of a note isn't saved with this:
 * it's `invalid_fields`, with `other_draft`.
 */
export const saveDraft = (entry: string, company: string, id: string, revision: number | null, body: T.SaveDraft, signal?: AbortSignal) =>
  call<T.SavedDraft>()({
    method: 'PUT',
    address: path`/app/companies/${company}/drafts/${id}`,
    statuses: [200, 201],
    fields: ['id', 'revision', 'changed_at'],
    errors: ['signed_out', 'other_entry', 'must_change_password', 'not_allowed', 'not_found', 'invalid_fields', 'precondition_required', 'changed_meanwhile', 'draft_deleted', 'draft_issued'],
    entry, id, revision, body, signal,
  })

/**
 * The same, for a credit or debit note. What it corrects is worked out when it's saved, so save it again to
 * count with a note that was issued in the meantime. An invoice never becomes a note, nor the other way
 * around: that's `invalid_fields`, with `other_draft`.
 *
 * The invoice and its notes are checked first, because the lines come from them. If one was changed, it's
 * `company_stopped`, and nothing is saved.
 */
export const saveNote = (entry: string, company: string, id: string, revision: number | null, body: T.SaveNote, signal?: AbortSignal) =>
  call<T.SavedDraft>()({
    method: 'PUT',
    address: path`/app/companies/${company}/drafts/${id}/note`,
    statuses: [200, 201],
    fields: ['id', 'revision', 'changed_at'],
    errors: ['signed_out', 'other_entry', 'must_change_password', 'not_allowed', 'not_found', 'invalid_fields', 'precondition_required', 'changed_meanwhile', 'draft_deleted', 'draft_issued', 'company_stopped'],
    entry, id, revision, body, signal,
  })

/**
 * Deleting it again is a success.
 */
export const deleteDraft = (entry: string, company: string, id: string, revision: number, signal?: AbortSignal) =>
  call<null>()({
    method: 'DELETE',
    address: path`/app/companies/${company}/drafts/${id}`,
    statuses: [204],
    fields: [],
    errors: ['signed_out', 'other_entry', 'must_change_password', 'not_allowed', 'not_found', 'precondition_required', 'changed_meanwhile', 'draft_issued'],
    entry, revision, signal,
  })

/**
 * What is missing to issue the draft that is saved, and its totals.
 */
export const checkDraft = (entry: string, company: string, id: string, signal?: AbortSignal) =>
  call<T.DraftCheck>()({
    method: 'POST',
    address: path`/app/companies/${company}/drafts/${id}/check`,
    statuses: [200],
    fields: ['revision', 'fingerprint', 'date', 'problems', 'warnings', 'to_confirm', 'lines', 'totals', 'to_receive', 'invoice_after'],
    errors: ['signed_out', 'other_entry', 'must_change_password', 'not_found', 'draft_deleted', 'draft_issued', 'series_before_certificate', 'company_stopped'],
    entry, signal,
  })

/**
 * Asking again to issue the same draft is always safe: it gives the same document, and never makes
 * another. If an answer gets lost, no refusal afterwards proves that nothing was issued. Only the
 * document proves that it was. Never offer another draft for the same sale, unless this one was
 * deleted, which can't be issued any more, or its document was cancelled, which is what asking
 * again would give. If someone else issued it first, the document can be different from the draft
 * that was seen: show the document.
 */
export const issueDraft = (entry: string, company: string, id: string, body: T.IssueDraft, signal?: AbortSignal) =>
  call<T.Document>()({
    method: 'POST',
    address: path`/app/companies/${company}/drafts/${id}/issue`,
    statuses: [200],
    fields: ['id', 'series_id', 'kind', 'document_number', 'atcud', 'date', 'system_entry_date', 'user_code', 'cash_vat', 'training', 'customer', 'corrects', 'replaces', 'replaced_by', 'lines', 'totals', 'outstanding', 'to_return', 'withheld', 'outstanding_in_debit_notes', 'payments', 'withholdings', 'waives_withholding', 'cancellation', 'original_printed'],
    errors: ['signed_out', 'other_entry', 'must_change_password', 'not_allowed', 'not_found', 'draft_deleted', 'draft_changed', 'needs_confirmation', 'series_closed', 'series_before_certificate', 'company_stopped', 'key_reused', 'key_not_proved', 'no_producer', 'invalid_draft', 'signing_unavailable'],
    entry, id, body, signal,
  })

/**
 * The last issued comes first. With a customer, it finds their last invoice: notes, and invoices
 * that were cancelled or credited, are also here and say so.
 */
export const listDocuments = (entry: string, company: string, query: T.ListDocuments, signal?: AbortSignal) =>
  call<T.Page<T.DocumentSummary>>()({
    method: 'GET',
    address: path`/app/companies/${company}/documents`,
    statuses: [200],
    fields: ['items', 'next'],
    errors: ['signed_out', 'other_entry', 'must_change_password', 'not_found'],
    entry, query, signal,
  })

export const getDocument = (entry: string, company: string, id: string, signal?: AbortSignal) =>
  call<T.Document>()({
    method: 'GET',
    address: path`/app/companies/${company}/documents/${id}`,
    statuses: [200],
    fields: ['id', 'series_id', 'kind', 'document_number', 'atcud', 'date', 'system_entry_date', 'user_code', 'cash_vat', 'training', 'customer', 'corrects', 'replaces', 'replaced_by', 'lines', 'totals', 'outstanding', 'to_return', 'withheld', 'outstanding_in_debit_notes', 'payments', 'withholdings', 'waives_withholding', 'cancellation', 'original_printed'],
    errors: ['signed_out', 'other_entry', 'must_change_password', 'not_found', 'company_stopped'],
    entry, id, signal,
  })

/**
 * What is left to correct in an invoice. Of any other document, it's `not_found`: a note that is wrong is
 * cancelled, and never corrected.
 */
export const getCorrectable = (entry: string, company: string, id: string, signal?: AbortSignal) =>
  call<T.Correctable>()({
    method: 'GET',
    address: path`/app/companies/${company}/documents/${id}/correctable`,
    statuses: [200],
    fields: ['id', 'document_number', 'date', 'cash_vat', 'cancelled', 'credited', 'notes', 'left', 'lines'],
    errors: ['signed_out', 'other_entry', 'must_change_password', 'not_found', 'company_stopped'],
    entry, id, signal,
  })

/**
 * What would be issued in the place of a wrong invoice, and what keeps it from being issued. Nothing stays
 * saved. Only for whoever can issue: the server prepares the two documents, and then undoes it.
 */
export const checkReplacement = (entry: string, company: string, id: string, body: T.ReplacementContent, signal?: AbortSignal) =>
  call<T.ReplacementCheck>()({
    method: 'POST',
    address: path`/app/companies/${company}/replacements/${id}/check`,
    statuses: [200],
    fields: ['fingerprint', 'date', 'problems', 'warnings', 'to_confirm', 'earlier_notes', 'customer', 'wrong_customer', 'lines', 'note', 'invoice'],
    errors: ['signed_out', 'other_entry', 'must_change_password', 'not_allowed', 'not_found', 'already_replaced', 'series_before_certificate', 'company_stopped'],
    entry, body, signal,
  })

/**
 * Issues the credit note for what is left of the wrong invoice and the new invoice, in this order, or none of
 * them. The screen chooses the identifiers when the person starts, and they are always the same until there
 * are documents. Asking again gives the same two, and with other content it's `already_replaced`. If an answer
 * gets lost, no refusal afterwards proves that nothing was issued. Only the new invoice proves that it was.
 */
export const issueReplacement = (entry: string, company: string, id: string, body: T.IssueReplacement, signal?: AbortSignal) =>
  call<T.IssuedReplacement>()({
    method: 'POST',
    address: path`/app/companies/${company}/replacements/${id}/issue`,
    statuses: [200],
    fields: ['id', 'note', 'invoice'],
    errors: ['signed_out', 'other_entry', 'must_change_password', 'not_allowed', 'not_found', 'already_replaced', 'replacement_changed', 'needs_confirmation', 'series_before_certificate', 'company_stopped', 'key_reused', 'key_not_proved', 'no_producer', 'invalid_replacement', 'signing_unavailable'],
    entry, id, body, signal,
  })

/**
 * Only for administrators. The document stays as it was, and its number isn't used again.
 *
 * `invalid_fields` says one of `has_notes`, `has_receipts`, `has_later_notes` and `has_replacement`, which are about the whole
 * request, or what is wrong with the reason and with the original (`original_not_recovered` or
 * `original_was_printed`), these two together. `being_sent` is said by itself. Asking again gives the cancellation that exists, even with
 * another reason. If an answer gets lost, no refusal afterwards proves that it wasn't cancelled: read the
 * document, and look at `cancellation`.
 */
export const cancelDocument = (entry: string, company: string, id: string, body: T.CancelDocument, signal?: AbortSignal) =>
  call<T.Cancellation>()({
    method: 'POST',
    address: path`/app/companies/${company}/documents/${id}/cancel`,
    statuses: [200],
    fields: ['system_entry_date', 'user_code', 'reason'],
    errors: ['signed_out', 'other_entry', 'must_change_password', 'not_allowed', 'not_found', 'invalid_fields', 'needs_confirmation', 'company_stopped'],
    entry, body, signal,
  })

/**
 * Makes the PDF. Only the first one is the original, so ask for it only when a person wants the
 * file, and never to show a preview or to try again without asking. `original_printed` in the
 * document says if that one is already gone, which also happens when the answer gets lost.
 */
export const printDocument = (entry: string, company: string, id: string, signal?: AbortSignal) =>
  call<T.PrintedDocument>()({
    method: 'POST',
    address: path`/app/companies/${company}/documents/${id}/pdf`,
    statuses: [200],
    fields: ['pdf', 'is_original', 'file_name'],
    errors: ['signed_out', 'other_entry', 'must_change_password', 'not_found', 'company_stopped', 'newer_document'],
    entry, signal,
  })

/**
 * What would go to the customer by email, and what already did. It draws nothing, so the original stays where it is.
 */
export const getDocumentEmails = (entry: string, company: string, id: string, signal?: AbortSignal) =>
  call<T.DocumentEmails>()({
    method: 'GET',
    address: path`/app/companies/${company}/documents/${id}/emails`,
    statuses: [200],
    fields: ['fingerprint', 'next', 'problems', 'sent', 'may_have_been_sent'],
    errors: ['signed_out', 'other_entry', 'must_change_password', 'not_found', 'company_stopped'],
    entry, signal,
  })

/**
 * Sends the PDF to the customer. The answer comes after the mail server's: up to 40 seconds, after drawing the PDF. `sent` says
 * what happened, also when it didn't go: that isn't an error. It goes on even if the browser leaves. If an answer gets
 * lost, ask again with the same `id`.
 * It never sends twice.
 */
export const sendDocument = (entry: string, company: string, id: string, body: T.SendByEmail, signal?: AbortSignal) =>
  call<T.DocumentEmails>()({
    method: 'POST',
    address: path`/app/companies/${company}/documents/${id}/emails`,
    statuses: [200],
    fields: ['fingerprint', 'next', 'problems', 'sent', 'may_have_been_sent'],
    errors: ['signed_out', 'other_entry', 'must_change_password', 'not_allowed', 'not_found', 'invalid_fields', 'email_changed', 'company_stopped'],
    entry, body, signal,
  })

/**
 * Someone says that it went to the wrong person. Only for administrators. The revision is how many `marks` it has, so that
 * asking again after a lost answer never undoes what someone else said. While it's a mistake, asking again gives the same.
 */
export const markEmailMistake = (entry: string, company: string, id: string, revision: number, signal?: AbortSignal) =>
  call<T.SentEmail>()({
    method: 'POST',
    address: path`/app/companies/${company}/emails/${id}/mistake`,
    statuses: [200],
    fields: ['id', 'to', 'revision', 'user_code', 'at', 'is_original', 'outcome', 'refused', 'mistake', 'marks', 'erase_from', 'erased'],
    errors: ['signed_out', 'other_entry', 'must_change_password', 'not_allowed', 'not_found', 'precondition_required', 'changed_meanwhile'],
    entry, id, revision, signal,
  })

/**
 * Takes the mark away. Only for administrators, and only while there is an address. The revision is the one of
 * `MarkEmailMistake`.
 */
export const takeBackEmailMistake = (entry: string, company: string, id: string, revision: number, signal?: AbortSignal) =>
  call<T.SentEmail>()({
    method: 'POST',
    address: path`/app/companies/${company}/emails/${id}/not-a-mistake`,
    statuses: [200],
    fields: ['id', 'to', 'revision', 'user_code', 'at', 'is_original', 'outcome', 'refused', 'mistake', 'marks', 'erase_from', 'erased'],
    errors: ['signed_out', 'other_entry', 'must_change_password', 'not_allowed', 'not_found', 'invalid_fields', 'precondition_required', 'changed_meanwhile'],
    entry, id, revision, signal,
  })

/**
 * The emails with something to settle, or all of a customer, from the newest to the oldest.
 */
export const listEmails = (entry: string, company: string, query: T.ListEmails, signal?: AbortSignal) =>
  call<T.Page<T.ListedEmail>>()({
    method: 'GET',
    address: path`/app/companies/${company}/emails`,
    statuses: [200],
    fields: ['items', 'next'],
    errors: ['signed_out', 'other_entry', 'must_change_password', 'not_found'],
    entry, query, signal,
  })

/**
 * Takes an email out of the ones with something to settle, without sending another. Asking twice gives the same.
 */
export const settleEmail = (entry: string, company: string, id: string, body: T.SettleEmail, signal?: AbortSignal) =>
  call<null>()({
    method: 'POST',
    address: path`/app/companies/${company}/emails/${id}/settled`,
    statuses: [204],
    fields: [],
    errors: ['signed_out', 'other_entry', 'must_change_password', 'not_allowed', 'not_found', 'invalid_fields'],
    entry, body, signal,
  })

/**
 * Only for administrators, and from `erase_from` on. Of a mistake, also before. Everything else about it stays.
 */
export const eraseSentAddress = (entry: string, company: string, id: string, body: T.EraseSentAddress, signal?: AbortSignal) =>
  call<T.SentEmail>()({
    method: 'POST',
    address: path`/app/companies/${company}/emails/${id}/erase`,
    statuses: [200],
    fields: ['id', 'to', 'revision', 'user_code', 'at', 'is_original', 'outcome', 'refused', 'mistake', 'marks', 'erase_from', 'erased'],
    errors: ['signed_out', 'other_entry', 'must_change_password', 'not_allowed', 'not_found', 'invalid_fields'],
    entry, id, body, signal,
  })

/**
 * Makes the SAF-T file of a year or of a month. For administrators, and for whoever only reads, such as an
 * accountant. Asking again is always safe, and makes another file with what there is by then. While
 * `training` in `GetCompany` is true, say before asking that the file is only for development, and that it
 * goes neither to the AT nor to an accountant (docs/contrato.md). It checks every document of the company first,
 * even for a month, and can take almost a minute: say so while they wait, and that the page has to stay open.
 */
export const exportSaft = (entry: string, company: string, body: T.ExportSaft, signal?: AbortSignal) =>
  download({
    method: 'POST',
    address: path`/app/companies/${company}/saft`,
    statuses: [200],
    fields: ['file_name'],
    errors: ['signed_out', 'other_entry', 'must_change_password', 'not_allowed', 'not_found', 'invalid_period', 'nothing_to_export', 'year_takes_too_long', 'company_stopped', 'no_producer', 'month_takes_too_long'],
    entry, body, signal,
  })

/**
 * What is wrong with a receipt, what has to be confirmed, its totals and what would still be outstanding. It takes
 * what `IssueReceipt` takes.
 */
export const checkReceipt = (entry: string, company: string, id: string, body: T.ReceiptContent, signal?: AbortSignal) =>
  call<T.ReceiptCheck>()({
    method: 'POST',
    address: path`/app/companies/${company}/receipts/${id}/check`,
    statuses: [200],
    fields: ['fingerprint', 'date', 'problems', 'warnings', 'to_confirm', 'lines', 'totals'],
    errors: ['signed_out', 'other_entry', 'must_change_password', 'not_found', 'already_issued', 'series_before_certificate', 'company_stopped'],
    entry, body, signal,
  })

/**
 * The screen chooses the identifier when someone starts to write down what was received, and it's
 * always the same one until there is a receipt. Asking again with the same content gives the same
 * receipt, and with another content it's `already_issued`. With the same one, nobody looks at `seen`: it
 * was this receipt that changed what is outstanding. If an answer gets lost, no refusal
 * afterwards proves that nothing was issued. Only the receipt proves that it was.
 */
export const issueReceipt = (entry: string, company: string, id: string, body: T.ReceiptContent, signal?: AbortSignal) =>
  call<T.Receipt>()({
    method: 'POST',
    address: path`/app/companies/${company}/receipts/${id}/issue`,
    statuses: [200],
    fields: ['id', 'series_id', 'document_number', 'atcud', 'date', 'system_entry_date', 'user_code', 'training', 'customer', 'lines', 'payments', 'withholdings', 'waives_withholding', 'totals', 'cancellation', 'original_printed'],
    errors: ['signed_out', 'other_entry', 'must_change_password', 'not_allowed', 'not_found', 'already_issued', 'receipt_changed', 'needs_confirmation', 'series_before_certificate', 'company_stopped', 'no_producer', 'invalid_receipt', 'signing_unavailable', 'key_reused', 'key_not_proved'],
    entry, id, body, signal,
  })

/**
 * The last issued comes first. The cancelled ones are also here, and say so.
 */
export const listReceipts = (entry: string, company: string, query: T.ListReceipts, signal?: AbortSignal) =>
  call<T.Page<T.ReceiptSummary>>()({
    method: 'GET',
    address: path`/app/companies/${company}/receipts`,
    statuses: [200],
    fields: ['items', 'next'],
    errors: ['signed_out', 'other_entry', 'must_change_password', 'not_found'],
    entry, query, signal,
  })

export const getReceipt = (entry: string, company: string, id: string, signal?: AbortSignal) =>
  call<T.Receipt>()({
    method: 'GET',
    address: path`/app/companies/${company}/receipts/${id}`,
    statuses: [200],
    fields: ['id', 'series_id', 'document_number', 'atcud', 'date', 'system_entry_date', 'user_code', 'training', 'customer', 'lines', 'payments', 'withholdings', 'waives_withholding', 'totals', 'cancellation', 'original_printed'],
    errors: ['signed_out', 'other_entry', 'must_change_password', 'not_found', 'company_stopped'],
    entry, id, signal,
  })

/**
 * The same as with documents: only the first one is the original, even if the answer gets lost.
 */
export const printReceipt = (entry: string, company: string, id: string, signal?: AbortSignal) =>
  call<T.PrintedDocument>()({
    method: 'POST',
    address: path`/app/companies/${company}/receipts/${id}/pdf`,
    statuses: [200],
    fields: ['pdf', 'is_original', 'file_name'],
    errors: ['signed_out', 'other_entry', 'must_change_password', 'not_found', 'company_stopped', 'newer_document'],
    entry, signal,
  })

/**
 * The same as with documents.
 */
export const getReceiptEmails = (entry: string, company: string, id: string, signal?: AbortSignal) =>
  call<T.DocumentEmails>()({
    method: 'GET',
    address: path`/app/companies/${company}/receipts/${id}/emails`,
    statuses: [200],
    fields: ['fingerprint', 'next', 'problems', 'sent', 'may_have_been_sent'],
    errors: ['signed_out', 'other_entry', 'must_change_password', 'not_found', 'company_stopped'],
    entry, signal,
  })

/**
 * Sends the PDF to the customer. The answer comes after the mail server's: up to 40 seconds, after drawing the PDF. `sent` says
 * what happened, also when it didn't go: that isn't an error. It goes on even if the browser leaves. If an answer gets
 * lost, ask again with the same `id`.
 * It never sends twice.
 */
export const sendReceipt = (entry: string, company: string, id: string, body: T.SendByEmail, signal?: AbortSignal) =>
  call<T.DocumentEmails>()({
    method: 'POST',
    address: path`/app/companies/${company}/receipts/${id}/emails`,
    statuses: [200],
    fields: ['fingerprint', 'next', 'problems', 'sent', 'may_have_been_sent'],
    errors: ['signed_out', 'other_entry', 'must_change_password', 'not_allowed', 'not_found', 'invalid_fields', 'email_changed', 'company_stopped'],
    entry, body, signal,
  })

/**
 * Only for administrators. What it settled is outstanding again. Asking twice gives the cancellation
 * that exists, whatever the reason.
 */
export const cancelReceipt = (entry: string, company: string, id: string, body: T.CancelDocument, signal?: AbortSignal) =>
  call<T.Cancellation>()({
    method: 'POST',
    address: path`/app/companies/${company}/receipts/${id}/cancel`,
    statuses: [200],
    fields: ['system_entry_date', 'user_code', 'reason'],
    errors: ['signed_out', 'other_entry', 'must_change_password', 'not_allowed', 'not_found', 'invalid_fields', 'needs_confirmation', 'company_stopped'],
    entry, body, signal,
  })

/**
 * What is still to be received or, with a filter, what is to be given back. The oldest comes first: by
 * date, and then by number.
 */
export const listOutstanding = (entry: string, company: string, query: T.ListOutstanding, signal?: AbortSignal) =>
  call<T.Page<T.OutstandingDocument>>()({
    method: 'GET',
    address: path`/app/companies/${company}/outstanding`,
    statuses: [200],
    fields: ['items', 'next'],
    errors: ['signed_out', 'other_entry', 'must_change_password', 'not_found'],
    entry, query, signal,
  })
