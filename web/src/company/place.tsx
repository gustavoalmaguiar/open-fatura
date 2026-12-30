// SPDX-License-Identifier: AGPL-3.0-or-later
// The company of the address: its data, its series, and the drafts that are open. Every screen inside a company
// gets this, and none of them knows that others exist.
import { createContext, useContext, useEffect, useMemo, useRef, useState, useSyncExternalStore, type ReactNode } from 'react'
import * as requests from '../contract/requests.ts'
import type { Company, Problem, Series } from '../contract/types.ts'
import type { OpenDraft, OpenState } from '../draft/open.ts'
import { useLoaded } from '../parts/loaded.ts'
import { MayBeOut } from '../parts/may-be-out.tsx'
import { Refused } from '../parts/problem.tsx'
import { Loading } from '../parts/title.tsx'
import { useRoute, visits } from '../route.ts'
import { useMember, type Member } from '../session/session.tsx'
import { Frame } from './frame.tsx'
import { Shelf } from './shelf.ts'

export type Place = Member & {
  details: Company
  /** The series of invoices that are open. */
  series: Series[]
  /** Also the ones of notes and receipts. */
  allSeries: Series[]
  canWrite: boolean
  shelf: Shelf
  reload: () => void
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
    return { ok: true, body: { details: details.body, series: series.body.items } } as const
  })

  const { body } = loaded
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
  useEffect(() => {
    if (!isStopped) return
    const look = () => {
      if (document.visibilityState === 'visible') void reload()
    }
    document.addEventListener('visibilitychange', look)
    return () => document.removeEventListener('visibilitychange', look)
  }, [isStopped, reload])
  const place = useMemo<Place | null>(
    () =>
      body && {
        ...member,
        details: body.details,
        series: body.series.filter((it) => it.kind === 'FT'),
        allSeries: body.series,
        canWrite: role !== 'reader',
        shelf,
        reload,
      },
    [body, member, role, shelf, reload],
  )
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

/** What the server said because the company was stopped. */
export const isOfStopped = (said: { problem?: Problem | null } | null | undefined): boolean => said?.problem?.code === 'company_stopped'

/**
 * Each time that the company is read again and is open. What was refused because it was stopped isn't true any more, and it can be
 * open even before the first time that it's read.
 */
export function useOnceOpen(then: () => void): void {
  const { details } = usePlaceOf()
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
