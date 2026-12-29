// SPDX-License-Identifier: AGPL-3.0-or-later
// What went wrong, and what to do. Each code of the contract says who can do something about it, so that nobody is
// told to try again when that changes nothing.
import { useState, type ReactNode } from 'react'
import type { Code, Problem } from '../contract/types.ts'
import { t } from '../texts/index.ts'
import { Button } from './button.tsx'
import { Copy } from './copy.tsx'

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
  needs_confirmation: 'person',
  series_closed: 'person',
  company_stopped: 'installation',
  key_reused: 'installation',
  key_not_proved: 'installation',
  no_producer: 'installation',
  login_taken: 'person',
  user_code_taken: 'person',
  already_invited: 'person',
  invitation_used: 'person',
  last_administrator: 'person',
  code_for_oneself: 'administrator',
  needs_invitation: 'person',
  already_issued: 'person',
  draft_deleted: 'person',
  draft_issued: 'person',
  changed_meanwhile: 'again',
  too_large: 'person',
  invalid_draft: 'person',
  invalid_receipt: 'person',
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
  company_unavailable: 'installation',
  second_copy_stopped: 'installation',
}

/** What `call.ts` gives when it isn't a success. */
export type Refusal = {
  problem: Problem | null
  outdated?: boolean
  /** Where the screen knows more than the code says. */
  text?: string
}

/** Where the server only says that it couldn't, and the person could think that what they wrote is wrong. */
export const unsure = (refusal: Refusal, text: string): Refusal => ({ ...refusal, ...(refusal.problem?.code === 'try_again' && { text }) })

export function problemText({ problem, outdated, text: known }: Refusal): string {
  if (known) return known
  if (!problem) return outdated ? t.problem.outdated : t.problem.silent
  const text = t.problems[problem.code]?.(problem) ?? problem.detail
  return problem.retry_after && problem.code !== 'try_again' ? `${text} ${t.problem.wait(problem.retry_after)}` : text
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
function Support({ id }: { id: string }) {
  return (
    <p className="support">
      {t.problem.support} <code>{id}</code>{' '}
      <Copy text={id} look="link" />
    </p>
  )
}

type RefusedProps = Refusal & { title?: string; onRetry?: (() => void) | undefined; children?: ReactNode }

export function Refused({ problem, outdated, text, title, onRetry, children }: RefusedProps) {
  const who = problem ? whoActs[problem.code] : outdated ? 'reload' : 'again'
  return (
    <Notice look="bad" isUrgent {...(title && { title })}>
      <p>{problemText({ problem, ...(outdated !== undefined && { outdated }), ...(text && { text }) })}</p>
      {problem?.errors.filter((it) => problem.code !== 'invalid_request' && it.detail).map((it, i) => <p key={i}>{it.detail}</p>)}
      {problem?.support_id && <Support id={problem.support_id} />}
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
