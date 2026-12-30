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
  /** `isNew` until it's saved for the first time. `wasLost` as in `review`, for as long as it can still go out. */
  | { at: 'draft'; company: string; id: string; isNew: boolean; wasLost?: boolean }
  /** `wasLost` after the answer to issuing got lost, so that whoever loads the page again knows that someone tried. */
  | { at: 'review'; company: string; id: string; wasLost: boolean }
  | { at: 'document'; company: string; id: string }
  /** `why` is what happened, in the words of `WHY`, once the person said it. */
  | { at: 'correct'; company: string; id: string; why: Why | null }
  /** Of the documents in `of`. `id` is of the receipt, also before there is one, so an answer that got lost is found by it. */
  | { at: 'receive'; company: string; id: string; of: string[]; wasLost: boolean }
  | { at: 'receipt'; company: string; id: string }
  /** `why` is what happened, in the words of `WHY_NOT`, once the person said it. */
  | { at: 'cancel_receipt'; company: string; id: string; why: WhyNot | null }
  /** What has no receipt yet or, with `credited`, what was credited after it was paid. */
  | { at: 'outstanding'; company: string; customer: string | null; credited: boolean }
  /** The SAF-T file, for the AT. */
  | { at: 'saft'; company: string }
  /** Who is in the company, and the invitations. A code that was just made is never in the address. */
  | { at: 'people'; company: string }
  | { at: 'invite'; company: string }
  | { at: 'person'; company: string; id: string }
  /** What the company says of itself. `part` is what someone is changing, and `line` is of which registration, from 1, or `null` for one more. */
  | { at: 'company_data'; company: string; part: null | 'name' | 'kind' }
  | { at: 'company_data'; company: string; part: 'registration'; line: number | null }
  /**
   * The right invoice in the place of the one of `id`. `invoice` and `note` are of what goes out, also before there is any, so an answer
   * that got lost is found by them. `wasLost` as in `review`.
   */
  | { at: 'replace'; company: string; id: string; invoice: string; note: string; step: 'answer' | 'review'; wasLost: boolean }
  | { at: 'nowhere' }

/** What happened to a document, as it goes in the address. */
export const WHY = {
  returned: 'devolucao',
  price: 'preco',
  units: 'quantidade',
  vat: 'iva',
  exemption: 'isencao',
  data: 'dados',
  mistake: 'engano',
  unpaid: 'por-pagar',
} as const
export type Why = keyof typeof WHY

/** What happened to a receipt. */
export const WHY_NOT = { bounced: 'nao-chegou', wrong: 'engano', repeated: 'repetido', returned: 'devolvido' } as const
export type WhyNot = keyof typeof WHY_NOT

const UUID = '([0-9a-fA-F-]{36})'
const ONE = new RegExp(`^${UUID}$`)
const pattern = (path: string) => new RegExp(`^${path.replaceAll(':id', UUID)}/?$`)
const COMPANY = pattern('/empresas/:id')
const CODE = pattern('/empresas/:id/codigo')
const DRAFT = pattern('/empresas/:id/rascunhos/:id')
const REVIEW = pattern('/empresas/:id/rascunhos/:id/rever')
const DOCUMENT = pattern('/empresas/:id/documentos/:id')
const CORRECT = pattern('/empresas/:id/documentos/:id/corrigir')
const RECEIVE = pattern('/empresas/:id/recibos/:id/registar')
const RECEIPT = pattern('/empresas/:id/recibos/:id')
const CANCEL_RECEIPT = pattern('/empresas/:id/recibos/:id/anular')
const OUTSTANDING = pattern('/empresas/:id/falta-recibo')
const CREDITED = pattern('/empresas/:id/creditado-depois-de-pago')
const SAFT = pattern('/empresas/:id/saft')
const PEOPLE = pattern('/empresas/:id/pessoas')
const INVITE = pattern('/empresas/:id/pessoas/convidar')
const PERSON = pattern('/empresas/:id/pessoas/:id')
const DATA = pattern('/empresas/:id/dados')
const DATA_NAME = pattern('/empresas/:id/dados/nome-e-morada')
const DATA_KIND = pattern('/empresas/:id/dados/tipo')
const DATA_REGISTRATION = pattern('/empresas/:id/dados/licenca')
const REPLACE = pattern('/empresas/:id/documentos/:id/substituir')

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
  if (draft) return { at: 'draft', company: draft[0], id: draft[1], isNew: marks.has('novo'), ...(marks.has('sem-resposta') && { wasLost: true }) }
  const review = of(REVIEW)
  if (review) return { at: 'review', company: review[0], id: review[1], wasLost: marks.has('sem-resposta') }
  const correct = of(CORRECT)
  if (correct) {
    const word = marks.get('porque')
    const why = (Object.keys(WHY) as Why[]).find((it) => WHY[it] === word) ?? null
    return { at: 'correct', company: correct[0], id: correct[1], why }
  }
  const receive = of(RECEIVE)
  if (receive) {
    const documents = (marks.get('de') ?? '').toLowerCase().split(',').filter((it) => ONE.test(it))
    return { at: 'receive', company: receive[0], id: receive[1], of: [...new Set(documents)], wasLost: marks.has('sem-resposta') }
  }
  const cancel = of(CANCEL_RECEIPT)
  if (cancel) {
    const word = marks.get('porque')
    const why = (Object.keys(WHY_NOT) as WhyNot[]).find((it) => WHY_NOT[it] === word) ?? null
    return { at: 'cancel_receipt', company: cancel[0], id: cancel[1], why }
  }
  const receipt = of(RECEIPT)
  if (receipt) return { at: 'receipt', company: receipt[0], id: receipt[1] }
  const [credited] = of(CREDITED) ?? []
  const [outstanding = credited] = of(OUTSTANDING) ?? []
  if (outstanding) {
    const customer = marks.get('cliente')?.toLowerCase() ?? ''
    return { at: 'outstanding', company: outstanding, customer: ONE.test(customer) ? customer : null, credited: credited !== undefined }
  }
  const [saft] = of(SAFT) ?? []
  if (saft) return { at: 'saft', company: saft }
  const [people] = of(PEOPLE) ?? []
  if (people) return { at: 'people', company: people }
  const [invite] = of(INVITE) ?? []
  if (invite) return { at: 'invite', company: invite }
  const [data] = of(DATA) ?? []
  if (data) return { at: 'company_data', company: data, part: null }
  const [dataName] = of(DATA_NAME) ?? []
  if (dataName) return { at: 'company_data', company: dataName, part: 'name' }
  const [dataKind] = of(DATA_KIND) ?? []
  if (dataKind) return { at: 'company_data', company: dataKind, part: 'kind' }
  const [registration] = of(DATA_REGISTRATION) ?? []
  if (registration) {
    const line = /^[1-9]\d?$/.exec(marks.get('linha') ?? '')
    return { at: 'company_data', company: registration, part: 'registration', line: line && Number(line[0]) }
  }
  const replace = of(REPLACE)
  if (replace) {
    const [invoice, note] = ['fatura', 'nota'].map((it) => marks.get(it)?.toLowerCase() ?? '') as [string, string]
    // Without them nobody would find what went out.
    if (!ONE.test(invoice) || !ONE.test(note)) return { at: 'document', company: replace[0], id: replace[1] }
    return { at: 'replace', company: replace[0], id: replace[1], invoice, note, step: marks.has('rever') ? 'review' : 'answer', wasLost: marks.has('sem-resposta') }
  }
  const person = of(PERSON)
  if (person) return { at: 'person', company: person[0], id: person[1] }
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
      return `${company}/rascunhos/${route.id}${route.isNew ? '?novo' : route.wasLost ? '?sem-resposta' : ''}`
    case 'review':
      return `${company}/rascunhos/${route.id}/rever${route.wasLost ? '?sem-resposta' : ''}`
    case 'document':
      return `${company}/documentos/${route.id}`
    case 'receive':
      return `${company}/recibos/${route.id}/registar?de=${route.of.join(',')}${route.wasLost ? '&sem-resposta' : ''}`
    case 'receipt':
      return `${company}/recibos/${route.id}`
    case 'cancel_receipt':
      return `${company}/recibos/${route.id}/anular${route.why ? `?porque=${WHY_NOT[route.why]}` : ''}`
    case 'outstanding':
      return `${company}/${route.credited ? 'creditado-depois-de-pago' : 'falta-recibo'}${route.customer ? `?cliente=${route.customer}` : ''}`
    case 'saft':
      return `${company}/saft`
    case 'people':
      return `${company}/pessoas`
    case 'invite':
      return `${company}/pessoas/convidar`
    case 'company_data':
      if (route.part === 'registration') return `${company}/dados/licenca${route.line === null ? '' : `?linha=${route.line}`}`
      return `${company}/dados${route.part === 'name' ? '/nome-e-morada' : route.part === 'kind' ? '/tipo' : ''}`
    case 'replace':
      return `${company}/documentos/${route.id}/substituir?fatura=${route.invoice}&nota=${route.note}${route.step === 'review' ? '&rever' : ''}${route.wasLost ? '&sem-resposta' : ''}`
    case 'person':
      return `${company}/pessoas/${route.id}`
    case 'correct':
      return `${company}/documentos/${route.id}/corrigir${route.why ? `?porque=${WHY[route.why]}` : ''}`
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

/** Which draft this page writes, for when the person comes back to it with the Back button. It goes away with the tab. */
export const writes = (draft: string): void => history.replaceState({ ...history.state, draft }, '')
export const wasWriting = (): string | null => ((history.state ?? {}) as { draft?: string }).draft ?? null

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
