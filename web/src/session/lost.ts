// SPDX-License-Identifier: AGPL-3.0-or-later
// A code works only once and a password only changes once, so asking again after a lost answer says nothing. What
// proves that it was done is to sign in with what the person chose (docs/contrato.md).
import type { Answer } from '../call.ts'
import type * as requests from '../contract/requests.ts'
import type { ChangePassword, Problem, RedeemCode, Session } from '../contract/types.ts'

export type Done =
  | { is: 'done'; session: Session }
  | { is: 'refused'; problem: Problem }
  /** Nobody knows. The person can try again. */
  | { is: 'silent' }
  /** The password is still the old one, because it works. To know it, someone had to sign in with it. */
  | { is: 'unchanged'; session: Session }
  /** It was done, but the person has to sign in by themselves. */
  | { is: 'sign_in' }

type Requests = Pick<typeof requests, 'signIn' | 'getSession' | 'redeemCode' | 'changePassword'>

/** `internal_error` also doesn't say if it was done. */
const isLost = (answer: Answer<unknown, never> | { ok: false; problem: Problem }) =>
  !answer.ok && (answer.problem === null || answer.problem.code === 'internal_error')

export async function changePassword(ask: Requests, now: Session, body: ChangePassword): Promise<Done> {
  const { entry, company_id: company, login } = now
  const answer = await ask.changePassword(entry, company, body)
  if (answer.ok) {
    const session = await ask.getSession(company)
    return session.ok ? { is: 'done', session: session.body } : { is: 'sign_in' }
  }
  if (!isLost(answer) && answer.problem) return { is: 'refused', problem: answer.problem }
  const withNew = await ask.signIn(company, { login, password: body.new })
  if (withNew.ok) return { is: 'done', session: withNew.body }
  // Only the one that works says which one it is.
  const withOld = withNew.problem?.code === 'wrong_credentials' ? await ask.signIn(company, { login, password: body.current }) : null
  if (withOld?.ok) return { is: 'unchanged', session: withOld.body }
  return { is: withOld?.problem?.code === 'wrong_credentials' ? 'sign_in' : 'silent' }
}

export async function redeemCode(ask: Requests, company: string, body: RedeemCode, login: string): Promise<Done> {
  const answer = await ask.redeemCode(company, body)
  const refusal = answer.ok || isLost(answer) ? null : answer.problem
  // It works only once, so whoever tries again after a lost answer hears that it no longer works.
  const wasUsed = refusal?.code === 'invalid_code'
  if (refusal && !wasUsed) return { is: 'refused', problem: refusal }
  const signedIn = await ask.signIn(company, { login: answer.ok ? answer.body.login : login, password: body.password })
  if (signedIn.ok) return { is: 'done', session: signedIn.body }
  if (answer.ok) return { is: 'sign_in' }
  return refusal && signedIn.problem?.code === 'wrong_credentials' ? { is: 'refused', problem: refusal } : { is: 'silent' }
}
