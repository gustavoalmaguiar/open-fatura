// SPDX-License-Identifier: AGPL-3.0-or-later
// Lists that come in pages.
import { useEffect, useRef, useState, type ReactNode } from 'react'
import type { Page } from '../contract/types.ts'
import type { AnyAnswer } from '../draft/saver.ts'
import { Button } from '../parts/button.tsx'
import { useLoaded } from '../parts/loaded.ts'
import { Refused, type Refusal } from '../parts/problem.tsx'
import { Loading } from '../parts/title.tsx'
import { t } from '../texts/index.ts'

/** The first page of a list, and the next ones when someone asks for them. Reading it again keeps as many open. */
export function usePages<Item>(key: string, read: (after: string | null) => Promise<AnyAnswer<Page<Item>>>) {
  const open = useRef(1)
  const [first, reload] = useLoaded(key, async (): Promise<AnyAnswer<Page<Item> & { pages: number }>> => {
    const start = await read(null)
    if (!start.ok) return start
    let { items, next } = start.body
    let pages = 1
    for (; pages < open.current && next !== null; pages += 1) {
      const more = await read(next)
      // Less than there was would move everything, so the old ones stay.
      if (!more.ok) return more
      items = [...items, ...more.body.items]
      next = more.body.next
    }
    return { ok: true, body: { items, next, pages } }
  })
  const [more, setMore] = useState<{ of: Page<Item>; items: Item[]; next: string | null } | null>(null)
  const [isWorking, setWorking] = useState(false)
  const [refusal, setRefusal] = useState<Refusal | null>(null)
  const page = first.body
  // The next pages are of another list, if the first one was read again.
  const rest = more && more.of === page ? more : null
  const next = rest ? rest.next : (page?.next ?? null)
  const readMore = async () => {
    if (!page || next === null || isWorking) return
    setWorking(true)
    const answer = await read(next)
    setWorking(false)
    setRefusal(answer.ok ? null : answer)
    if (!answer.ok) return
    open.current += 1
    setMore({ of: page, items: [...(rest?.items ?? []), ...answer.body.items], next: answer.body.next })
  }
  // The list was read again in the meantime, too early to have the page that someone had just asked for.
  const isShort = more !== null && page !== null && more.of !== page && page.next !== null && page.pages < open.current
  useEffect(() => {
    if (isShort) void reload()
  }, [isShort, reload])
  const items = page ? [...page.items, ...(rest?.items ?? [])] : null
  return { items, failed: first.is === 'failed' ? first.refusal : null, reload, next, isWorking, readMore, refusal }
}

type ListProps<Item> = {
  of: ReturnType<typeof usePages<Item>>
  label: string
  empty: ReactNode
  children: (item: Item) => ReactNode
}

export function List<Item>({ of, label, empty, children }: ListProps<Item>) {
  const { items, failed, reload, next, isWorking, readMore, refusal } = of
  if (failed && !items) return <Refused {...failed} onRetry={reload} />
  if (!items) {
    return (
      <Loading>
        <div className="panel rows">
          <div className="row skeleton" />
          <div className="row skeleton" />
        </div>
      </Loading>
    )
  }
  if (items.length === 0) return <div className="panel empty">{empty}</div>
  return (
    <>
      <ul className="panel rows" aria-label={label}>
        {items.map(children)}
      </ul>
      {refusal && <Refused {...refusal} onRetry={() => void readMore()} />}
      {next !== null && !refusal && (
        <p className="actions">
          <Button onClick={() => void readMore()} working={isWorking && t.common.loading}>
            {t.common.more}
          </Button>
        </p>
      )}
    </>
  )
}
