// SPDX-License-Identifier: AGPL-3.0-or-later
// What went wrong, and what to do. Each code of the contract says who can do something about it, so that nobody is
// told to try again when that changes nothing.
import { useState, type ReactNode } from 'react'
import type { Code } from '../contract/types.ts'
import { t } from '../texts/index.ts'
import { Button } from './button.tsx'
import { Contact, ContactFor } from './contact.tsx'
import { Copy } from './copy.tsx'
import { problemText, type Refusal } from './refusal.ts'

export { problemText, unsure, type Refusal } from './refusal.ts'

/**
 * - `person`: something here has to change first.
 * - `again`: the same request can work later.
 * - `administrator` and `installation`: someone else has to do something, and the text says who.
 * - `reload`: this page is old.
 */
type Who = 'person' | 'again' | 'administrator' | 'installation' | 'reload'

/** A new code in the contract doesn't compile until someone chooses. */
export const whoActs: Record<Code, Who> = {
  invalid_request: 'reload',
  signed_out: 'person',
  wrong_credentials: 'person',
  wrong_password: 'person',
  must_change_password: 'person',
  not_allowed: 'administrator',
  other_site: 'installation',
  not_found: 'person',
  draft_changed: 'person',
  receipt_changed: 'person',
  replacement_changed: 'person',
  email_changed: 'person',
  needs_confirmation: 'person',
  series_closed: 'person',
  series_before_certificate: 'installation',
  company_stopped: 'installation',
  key_reused: 'installation',
  key_not_proved: 'installation',
  no_producer: 'installation',
  newer_document: 'installation',
  login_taken: 'person',
  user_code_taken: 'person',
  already_invited: 'person',
  invitation_used: 'person',
  last_administrator: 'person',
  code_for_oneself: 'administrator',
  needs_invitation: 'person',
  already_issued: 'person',
  series_already_created: 'person',
  already_replaced: 'person',
  draft_deleted: 'person',
  draft_issued: 'person',
  changed_meanwhile: 'again',
  too_large: 'person',
  invalid_draft: 'person',
  invalid_receipt: 'person',
  invalid_replacement: 'person',
  invalid_fields: 'person',
  invalid_code: 'person',
  precondition_required: 'reload',
  too_many_attempts: 'again',
  internal_error: 'again',
  try_again: 'again',
  signing_unavailable: 'again',
  other_entry: 'person',
  invalid_period: 'person',
  nothing_to_export: 'person',
  year_takes_too_long: 'person',
  month_takes_too_long: 'installation',
  company_unavailable: 'installation',
  second_copy_stopped: 'installation',
}

type NoticeProps = { look?: 'warning' | 'bad' | 'plain'; title?: string; children?: ReactNode; isUrgent?: boolean }

/** Something to read before going on. An urgent one is said at once by a screen reader. */
export function Notice({ look = 'warning', title, children, isUrgent }: NoticeProps) {
  return (
    <div className={`notice ${look}`} role={isUrgent ? 'alert' : undefined}>
      {title && <h2>{title}</h2>}
      {children}
    </div>
  )
}

/** The identifier of an error, to say to whoever runs the server. */
export function Support({ id }: { id: string }) {
  return (
    <p className="support">
      {t.problem.support} <code>{id}</code>{' '}
      <Copy text={id} look="link" />
    </p>
  )
}

type RefusedProps = Refusal & { title?: string; onRetry?: (() => void) | undefined; children?: ReactNode }

export function Refused({ problem, outdated, isUnavailable, text, title, isAside, onRetry, children }: RefusedProps) {
  const who = problem ? whoActs[problem.code] : outdated ? 'reload' : 'again'
  return (
    <Notice look="bad" isUrgent {...(title && { title })}>
      <p>{problemText({ problem, ...(outdated !== undefined && { outdated }), ...(text && { text }), ...(isAside && { isAside }) })}</p>
      {problem?.errors.filter((it) => problem.code !== 'invalid_request' && it.detail).map((it, i) => <p key={i}>{it.detail}</p>)}
      {problem?.support_id && <Support id={problem.support_id} />}
      {isUnavailable ? <Contact /> : <ContactFor refusal={problem} />}
      {children}
      {who === 'again' && onRetry && (
        <p className="actions">
          <Button onClick={onRetry}>{t.common.retry}</Button>
        </p>
      )}
      {who === 'reload' && (
        <p className="actions">
          <Button onClick={() => location.reload()}>{t.common.reload}</Button>
        </p>
      )}
    </Notice>
  )
}
