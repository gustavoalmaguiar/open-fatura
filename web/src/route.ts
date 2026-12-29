// SPDX-License-Identifier: AGPL-3.0-or-later
// Where the person is. The address says it all, so reloading, going back and a link always bring back the same
// thing. A password or a code never goes here.
import { useSyncExternalStore } from 'react'

export type Route =
  | { at: 'companies' }
  /** To sign in to one more company, with its NIF. */
  | { at: 'sign_in' }
  /** A code only works in the company that gave it. */
  | { at: 'code'; company: string }
  | { at: 'company'; company: string }
  /** `isNew` until it's saved for the first time. */
  | { at: 'draft'; company: string; id: string; isNew: boolean }
  /** `wasLost` after the answer to issuing got lost, so that whoever loads the page again knows that someone tried. */
  | { at: 'review'; company: string; id: string; wasLost: boolean }
  | { at: 'document'; company: string; id: string }
  | { at: 'nowhere' }

const UUID = '([0-9a-fA-F-]{36})'
const pattern = (path: string) => new RegExp(`^${path.replaceAll(':id', UUID)}/?$`)
const COMPANY = pattern('/empresas/:id')
const CODE = pattern('/empresas/:id/codigo')
const DRAFT = pattern('/empresas/:id/rascunhos/:id')
const REVIEW = pattern('/empresas/:id/rascunhos/:id/rever')
const DOCUMENT = pattern('/empresas/:id/documentos/:id')

export function readRoute(address: string): Route {
  const [path = '', search = ''] = address.split('?')
  if (path === '/' || path === '') return { at: 'companies' }
  if (/^\/entrar\/?$/.test(path)) return { at: 'sign_in' }
  // The same company with other letters would be another one here, with what isn't saved in the first.
  const of = (it: RegExp) => it.exec(path)?.slice(1).map((id) => id.toLowerCase()) as [string, string] | undefined
  const marks = new URLSearchParams(search)
  const [company] = of(COMPANY) ?? []
  if (company) return { at: 'company', company }
  const [codeOf] = of(CODE) ?? []
  if (codeOf) return { at: 'code', company: codeOf }
  const draft = of(DRAFT)
  if (draft) return { at: 'draft', company: draft[0], id: draft[1], isNew: marks.has('novo') }
  const review = of(REVIEW)
  if (review) return { at: 'review', company: review[0], id: review[1], wasLost: marks.has('sem-resposta') }
  const document = of(DOCUMENT)
  return document ? { at: 'document', company: document[0], id: document[1] } : { at: 'nowhere' }
}

export function addressOf(route: Exclude<Route, { at: 'nowhere' }>): string {
  if (route.at === 'companies') return '/'
  if (route.at === 'sign_in') return '/entrar'
  const company = `/empresas/${route.company}`
  switch (route.at) {
    case 'company':
      return company
    case 'code':
      return `${company}/codigo`
    case 'draft':
      return `${company}/rascunhos/${route.id}${route.isNew ? '?novo' : ''}`
    case 'review':
      return `${company}/rascunhos/${route.id}/rever${route.wasLost ? '?sem-resposta' : ''}`
    case 'document':
      return `${company}/documentos/${route.id}`
  }
}

const CHANGED = 'open-fatura:route'

const here = () => location.pathname + location.search

/** What is on the screen. What only says how someone got there isn't another one. */
function screenOf(address: string): string {
  const { isNew: _, wasLost: __, ...screen } = readRoute(address) as Route & { isNew?: boolean; wasLost?: boolean }
  return JSON.stringify(screen)
}

const companyOf = (address: string): string | null => {
  const route = readRoute(address)
  return 'company' in route ? route.company : null
}

const visit = { screen: 0, company: 0 }
if (typeof window !== 'undefined') {
  let [screen, company] = [screenOf(here()), companyOf(here())]
  const look = () => {
    const [nowScreen, nowCompany] = [screenOf(here()), companyOf(here())]
    if (nowScreen !== screen) visit.screen += 1
    if (nowCompany !== company) visit.company += 1
    ;[screen, company] = [nowScreen, nowCompany]
  }
  addEventListener('popstate', look)
  addEventListener(CHANGED, look)
}

/** Goes up each time that another screen comes, or another company, however the person got there. */
export const visits = (of: 'screen' | 'company'): number => visit[of]

export function go(route: Exclude<Route, { at: 'nowhere' }>, how: 'push' | 'replace' = 'push'): void {
  const address = addressOf(route)
  if (address === here()) return
  if (how === 'push') history.pushState({ from: here() }, '', address)
  else history.replaceState(history.state, '', address)
  dispatchEvent(new Event(CHANGED))
}

/** The same as the Back button, if that's where the person came from. */
export function goBackTo(route: Exclude<Route, { at: 'nowhere' }>): void {
  const { from } = (history.state ?? {}) as { from?: string }
  if (from === addressOf(route)) history.back()
  else go(route, 'replace')
}

function subscribe(listener: () => void): () => void {
  addEventListener('popstate', listener)
  addEventListener(CHANGED, listener)
  return () => {
    removeEventListener('popstate', listener)
    removeEventListener(CHANGED, listener)
  }
}

export function useRoute(): Route {
  return readRoute(useSyncExternalStore(subscribe, here))
}
