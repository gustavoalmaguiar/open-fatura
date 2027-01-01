// SPDX-License-Identifier: AGPL-3.0-or-later
// The company of the address: its data, its series, and the drafts that are open. Every screen inside a company
// gets this, and none of them knows that others exist.
import { createContext, useContext, useEffect, useMemo, useRef, useState, useSyncExternalStore, type ReactNode } from 'react'
import * as requests from '../contract/requests.ts'
import type { Company, Problem, Series, SeriesToCreate } from '../contract/types.ts'
import type { OpenDraft, OpenState } from '../draft/open.ts'
import { useLoaded } from '../parts/loaded.ts'
import { MayBeOut } from '../parts/may-be-out.tsx'
import { Refused, type Refusal } from '../parts/problem.tsx'
import { Loading } from '../parts/title.tsx'
import { useRoute, visits } from '../route.ts'
import { useMember, type Member } from '../session/session.tsx'
import { Frame } from './frame.tsx'
import { Shelf } from './shelf.ts'

export type Place = Member & {
  details: Company
  /** The series of invoices that are open. */
  series: Series[]
  /** The ones of invoice-receipts. Without any, nobody hears of them while writing an invoice. In cash accounting they aren't issued yet. */
  paidSeries: Series[]
  /** Also the ones of notes and receipts. */
  allSeries: Series[]
  canWrite: boolean
  shelf: Shelf
  /** It ends once there is an answer. */
  reload: () => Promise<void>
  /** Why it couldn't be read again, and everything here is from before. */
  unread: Refusal | null
  /** What an administrator needs to create a series. `null` for everyone else. */
  toCreate: SeriesToCreate | null
  /** One that was just created, before anyone reads them again. */
  addSeries: (it: Series) => void
}

const PlaceContext = createContext<Place | null>(null)

export function usePlaceOf(): Place {
  const place = useContext(PlaceContext)
  if (!place) throw new Error('outside a company')
  return place
}

export function CompanyGate({ children }: { children: ReactNode }) {
  const member = useMember()
  const { company, ask, role } = member
  const [shelf] = useState(() => member.keep(() => new Shelf(member)))
  const [loaded, reload] = useLoaded(company, async () => {
    const [details, series] = await Promise.all([
      ask((entry) => requests.getCompany(entry, company)),
      ask((entry) => requests.listSeries(entry, company)),
    ])
    if (!details.ok) return details
    if (!series.ok) return series
    return { ok: true, body: { details: details.body, ...series.body } } as const
  })
  const [added, setAdded] = useState<Series[]>([])

  const { body } = loaded
  const unread = loaded.is === 'failed' ? loaded.refusal : null
  // Nobody here hears that it's open again. It's asked when they change to another screen or come back to the tab, and only while
  // it's stopped: then the screens send people to issue somewhere else.
  const isStopped = body?.details.stopped ?? false
  useRoute()
  const screen = visits('screen')
  const last = useRef(screen)
  useEffect(() => {
    if (last.current === screen) return
    last.current = screen
    if (isStopped) void reload()
  }, [screen, isStopped, reload])
  useReadOnReturn(isStopped, reload)
  const place = useMemo<Place | null>(() => {
    if (!body) return null
    const all = [...body.items, ...added.filter((it) => !body.items.some(({ id }) => id === it.id))]
    return {
      ...member,
      details: body.details,
      series: all.filter((it) => it.kind === 'FT'),
      paidSeries: all.filter((it) => it.kind === 'FR' && !it.cash_vat),
      allSeries: all,
      toCreate: body.to_create,
      canWrite: role !== 'reader',
      shelf,
      reload,
      unread,
      addSeries: (it) => {
        setAdded((old) => [...old, it])
        // The codes that are offered next are others.
        void reload()
      },
    }
  }, [body, added, member, role, shelf, reload, unread])
  if (place) {
    return (
      <PlaceContext value={place}>
        <Frame>{children}</Frame>
      </PlaceContext>
    )
  }
  return (
    <main className="page">{loaded.is === 'failed' ? <Refused {...loaded.refusal} onRetry={reload}><MayBeOut /></Refused> : <Loading />}</main>
  )
}

/** Reads the company each time that they come back to the tab, for as long as someone has to know if it's open. */
function useReadOnReturn(isNeeded: boolean, reload: () => void): void {
  useEffect(() => {
    if (!isNeeded) return
    const read = () => {
      if (document.visibilityState === 'visible') reload()
    }
    document.addEventListener('visibilitychange', read)
    return () => document.removeEventListener('visibilitychange', read)
  }, [isNeeded, reload])
}

/**
 * A page can hear that the company is stopped when the company itself doesn't say it: from a refusal, if reading it after that failed,
 * or from a check. Then it's this page that asks when they come back to the tab.
 */
export function useAskIfOpen(hasHeard: boolean): void {
  const { details, reload } = usePlaceOf()
  useReadOnReturn(hasHeard && !details.stopped, reload)
}

/** What the server said because the company was stopped. */
export const isOfStopped = (said: { problem?: Problem | null } | null | undefined): boolean => said?.problem?.code === 'company_stopped'
export const saysStopped = (check: { problems: readonly { code: string }[] } | null | undefined): boolean => check?.problems.some((it) => it.code === 'company_stopped') ?? false

/**
 * Each time that the company is read again and is open. What was refused because it was stopped isn't true any more, and it can be
 * open even before the first time that it's read. `hasHeard` while the page still shows it.
 */
export function useOnceOpen(hasHeard: boolean, then: () => void): void {
  const { details } = usePlaceOf()
  useAskIfOpen(hasHeard)
  const latest = useRef(then)
  latest.current = then
  const last = useRef(details)
  useEffect(() => {
    if (last.current === details) return
    last.current = details
    if (!details.stopped) latest.current()
  }, [details])
}

export function useOpen(draft: OpenDraft): OpenState {
  return useSyncExternalStore(draft.subscribe, () => draft.state)
}
