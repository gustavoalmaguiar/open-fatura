// SPDX-License-Identifier: AGPL-3.0-or-later
// The company of the address: its data, its series, and the drafts that are open. Every screen inside a company
// gets this, and none of them knows that others exist.
import { createContext, useContext, useMemo, useState, useSyncExternalStore, type ReactNode } from 'react'
import * as requests from '../contract/requests.ts'
import type { Company, Series } from '../contract/types.ts'
import type { OpenDraft, OpenState } from '../draft/open.ts'
import { useLoaded } from '../parts/loaded.ts'
import { MayBeOut } from '../parts/may-be-out.tsx'
import { Refused } from '../parts/problem.tsx'
import { Loading } from '../parts/title.tsx'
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

export function useOpen(draft: OpenDraft): OpenState {
  return useSyncExternalStore(draft.subscribe, () => draft.state)
}
