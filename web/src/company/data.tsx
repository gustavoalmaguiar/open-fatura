// SPDX-License-Identifier: AGPL-3.0-or-later
// What the company says of itself: who it is, what the law wants in its papers, and how that is going to be written there
// (docs/contrato.md, "Dados da empresa"). Everyone sees it, and only an administrator changes it.
import { useEffect, useState, type ReactNode } from 'react'
import * as requests from '../contract/requests.ts'
import type { ChangeParticulars, Company, Particulars, Registration } from '../contract/types.ts'
import { Button } from '../parts/button.tsx'
import { cursorAfter, useFocusNext } from '../parts/focus.ts'
import { WithPostalCode } from '../parts/postal-code.tsx'
import { Notice, Refused, type Refusal } from '../parts/problem.tsx'
import { say } from '../parts/say.tsx'
import { Title } from '../parts/title.tsx'
import { inThrees } from '../parts/who.ts'
import { go } from '../route.ts'
import { t } from '../texts/index.ts'
import { asksOf, isIncomplete, isSameKind, isSameOne, MOST, withOne, workOf } from './particulars.ts'
import { usePlaceOf } from './place.tsx'
import { savePart, type Saved } from './saving.ts'

const text = t.data

/** Nobody knows if it was saved, and asking again does no harm. */
export const refusalOf = (refusal: Refusal): Refusal => ({ ...refusal, ...(refusal.problem === null && !refusal.outdated && { text: text.lost }) })

/** How each part is saved, with what the others have by then. */
export function useParticulars() {
  const { company, ask } = usePlaceOf()
  return (from: Company, bodyOf: (now: Company) => ChangeParticulars | null, isSamePart: (one: Company, other: Company) => boolean): Promise<Saved> =>
    savePart(
      {
        save: (revision, body) => ask((entry) => requests.changeParticulars(entry, company, revision, body)),
        read: () => ask((entry) => requests.getCompany(entry, company)),
      },
      from,
      bodyOf,
      isSamePart,
    )
}

export function DataScreen() {
  const { company, role, details, reload, shelf } = usePlaceOf()
  const isAdmin = role === 'admin'
  const [saved] = useState(() => shelf.saved)
  useEffect(() => {
    shelf.saved = null
    // Someone else may have changed it since the company was read. Whoever comes from saving has just read it.
    if (!saved) void reload()
  }, [shelf, saved, reload])
  const name = <NameCard key="name" company={details} isAdmin={isAdmin} />
  const kind = <KindCard key="kind" isAdmin={isAdmin} />
  const isBehind = saved !== null && details.revision < saved.revision
  return (
    <main className="page narrow">
      <Title>{text.title}</Title>
      {isBehind ? (
        <Notice isUrgent>
          <p>{text.behind}</p>
          <p className="actions">
            <Button onClick={() => void reload()}>{t.common.retry}</Button>
          </p>
        </Notice>
      ) : (
        saved && (
          <Notice look="plain" isUrgent>
            <p>{text.saved}</p>
            {saved.isAddress && Object.values(text.savedName).map((it) => <p key={it}>{it}</p>)}
          </Notice>
        )
      )}
      {!isAdmin && <p className="soft">{text.onlyAdmin}</p>}
      {/* Until someone says what it is, nobody knows what the rest is for. */}
      {details.particulars.kind === null ? [kind, name] : [name, kind]}
      <Registrations isAdmin={isAdmin} />
      <Paper company={details} />
      <p className="actions">
        <Button onClick={() => go({ at: 'company', company })}>{t.document.toList}</Button>
      </p>
    </main>
  )
}

type CardProps = { id: string; title: string; act?: { label: string; run: () => void } | false; children: ReactNode }

function Card({ id, title, act, children }: CardProps) {
  return (
    <section className="panel facts" aria-labelledby={id}>
      <div className="head">
        <h2 id={id} tabIndex={-1}>
          {title}
        </h2>
        {act && (
          <Button look="link" onClick={act.run}>
            {act.label}
            <span className="only-read"> {title}</span>
          </Button>
        )}
      </div>
      {children}
    </section>
  )
}

function NameCard({ company: { id, name, nif, address, postal_code, city, time_zone }, isAdmin }: { company: Company; isAdmin: boolean }) {
  return (
    <Card id="data-name" title={text.name.title} act={isAdmin && { label: text.correct, run: () => go({ at: 'company_data', company: id, part: 'name' }) }}>
      <NameFacts {...{ name, address, postal_code, city, time_zone }} nif={nif} />
    </Card>
  )
}

/** Also what someone else wrote there meanwhile. */
export function NameFacts({ name, nif, address, postal_code, city, time_zone }: Pick<Company, 'name' | 'address' | 'postal_code' | 'city' | 'time_zone'> & { nif?: string }) {
  return (
    <>
      <div>
        <p>
          <b>{name}</b>
        </p>
        {nif && <p className="soft">{t.draft.customer.nif(inThrees(nif))}</p>}
      </div>
      <div>
        <p>{address}</p>
        <p>
          <WithPostalCode text={`${postal_code} ${city}`} />
        </p>
      </div>
      <p className="soft">{text.name.hourOf[time_zone]}</p>
    </>
  )
}

function KindCard({ isAdmin }: { isAdmin: boolean }) {
  const { company, details } = usePlaceOf()
  const { particulars, equity_due } = details
  const isMissing = isIncomplete(particulars)
  return (
    <Card
      id="data-kind"
      title={text.kind.title}
      act={isAdmin && { label: isMissing ? text.fill : text.correct, run: () => go({ at: 'company_data', company, part: 'kind' }) }}
    >
      <KindFacts particulars={particulars} />
      {isMissing && <p className="soft">{particulars.kind === null ? text.kind.noKind : text.kind.law}</p>}
      {isAdmin && equity_due && particulars.equity !== null && <Due />}
    </Card>
  )
}

export function KindFacts({ particulars }: { particulars: Particulars }) {
  const { kind, registry, capital, paid_in, equity, in_liquidation, origin } = particulars
  const { facts, kinds } = text.kind
  if (kind === null) return <p className="missing">{text.unanswered}</p>
  const asks = asksOf(kind)
  const all: [string, string | null, isAsked: boolean][] = [
    [facts.registry, registry, asks.registry === 'asked'],
    [facts.capital, capital && (paid_in === null ? facts.allPaid(capital) : facts.partPaid(capital, paid_in)), asks.capital === 'asked'],
    [facts.equity, asks.equity ? (equity === null ? facts.notYet : equity === 'above_half' ? facts.above : facts.low(equity.half_or_less)) : null, false],
    [facts.origin, origin && [origin.kind, origin.seat, origin.registry, origin.number].join(', '), asks.origin],
    [facts.state, in_liquidation ? facts.liquidation : null, false],
  ]
  const shown = all.filter(([, value, isAsked]) => value !== null || isAsked)
  return (
    <>
      <p>{kind === 'sole_trader' ? text.kind.alone : kinds[kind].label}</p>
      {shown.length > 0 ? (
        <dl>
          {shown.map(([label, value]) => (
            <div key={label}>
              <dt>{label}</dt>
              <dd>{value ?? <span className="missing">{text.blank}</span>}</dd>
            </div>
          ))}
        </dl>
      ) : (
        !isIncomplete(particulars) && <p className="soft">{text.kind.nothing}</p>
      )}
    </>
  )
}

/** What each of these says when it doesn't go well, next to what was pressed. */
type Failure = { is: 'changed' } | { is: 'refused'; refusal: Refusal }

function Failed({ failure }: { failure: Failure | null }) {
  if (failure === null) return null
  if (failure.is === 'refused') return <Refused {...refusalOf(failure.refusal)} />
  return (
    <Notice look="plain" isUrgent>
      <p>{text.changed}</p>
    </Notice>
  )
}

/** Changes something without leaving the page, one thing at a time. */
function useChange() {
  const { details, reload } = usePlaceOf()
  const save = useParticulars()
  const [workingOn, setWorkingOn] = useState<string | null>(null)
  const [failure, setFailure] = useState<(Failure & { of: string }) | null>(null)
  const change = async (what: string, bodyOf: (now: Company) => ChangeParticulars | null, isSamePart: (one: Company, other: Company) => boolean): Promise<boolean> => {
    if (workingOn !== null) return false
    setWorkingOn(what)
    setFailure(null)
    const answer = await save(details, bodyOf, isSamePart)
    // Also after a refusal: someone may have changed it.
    await reload()
    setWorkingOn(null)
    if (answer.is === 'changed') setFailure({ is: 'changed', of: what })
    else if (answer.is === 'refused') setFailure({ is: 'refused', refusal: answer.refusal, of: what })
    return answer.is === 'saved'
  }
  return { workingOn, failure, change }
}

/** The answer about the equity is of the balance of another year. */
function Due() {
  const { company, details } = usePlaceOf()
  const { workingOn, failure, change } = useChange()
  const { equity } = details.particulars
  const { due, title } = text.kind
  const confirm = async () => {
    const cursor = cursorAfter()
    const isDone = await change('equity', ({ particulars }) => ({ particulars, confirms_equity: true }), (one, other) => isSameKind(one.particulars, other.particulars))
    if (!isDone) return
    say(text.saved)
    cursor(() => document.getElementById('data-kind'))
  }
  return (
    <Notice look="plain">
      <p>{equity === 'above_half' || equity === null ? due.above : due.low(equity.half_or_less)}</p>
      <Failed failure={failure} />
      <p className="actions">
        <Button working={workingOn !== null && text.working} onClick={() => void confirm()}>
          {due.same}
        </Button>
        <Button onClick={() => go({ at: 'company_data', company, part: 'kind' })}>
          {due.other}
          <span className="only-read"> ({title})</span>
        </Button>
      </p>
    </Notice>
  )
}

/** The name of one, as in the list. `null` if this version doesn't know it. */
export function nameOf({ activity }: Registration): string | null {
  const work = workOf(activity)
  if (!work) return null
  const { trades, products, producer } = text.registrations
  if (work.trade === 'producer') return producer(products[work.of as keyof typeof products].label)
  if (work.trade === 'local_lodging') return `${trades.local_lodging} ${work.of}`
  return work.trade === 'other' ? work.of : trades[work.trade]
}

const NONE = 'none'

function Registrations({ isAdmin }: { isAdmin: boolean }) {
  const { company, details } = usePlaceOf()
  const { registrations: all } = details.particulars
  const { workingOn, failure, change } = useChange()
  /** The one that someone wants to take out, before doing it. */
  const [asked, setAsked] = useState<Registration | null>(null)
  const focusNext = useFocusNext()
  const words = text.registrations
  const id = 'data-registrations'
  const add = () => go({ at: 'company_data', company, part: 'registration', line: null })

  const saysNone = async () => {
    const cursor = cursorAfter()
    const isDone = await change(
      NONE,
      ({ particulars }) => ({ particulars: { ...particulars, registrations: [] }, confirms_equity: false }),
      (one, other) => JSON.stringify(one.particulars.registrations) === JSON.stringify(other.particulars.registrations),
    )
    if (!isDone) return
    say(text.saved)
    cursor(() => document.getElementById(id))
  }
  const remove = async (it: Registration) => {
    const cursor = cursorAfter()
    const isDone = await change(
      it.number,
      ({ particulars }) => {
        const registrations = withOne(particulars.registrations, it, null)
        // Without the last one nobody said that there are none, so it's asked again.
        return registrations && { particulars: { ...particulars, registrations: registrations.length === 0 ? null : registrations }, confirms_equity: false }
      },
      // Only this one matters, and whether it's still there.
      () => true,
    )
    if (!isDone) return
    setAsked(null)
    say(words.removed)
    cursor(() => document.getElementById(id))
  }

  const hasUnknown = all?.some((it) => nameOf(it) === null) ?? false
  return (
    <Card id={id} title={words.title} act={isAdmin && all !== null && all.length < MOST && { label: all.length === 0 ? words.addOne : words.addAnother, run: add }}>
      {all === null ? (
        isAdmin ? (
          <>
            <p>{words.ask}</p>
            <Failed failure={failure} />
            <p className="actions">
              <Button working={workingOn !== null && text.working} onClick={() => void saysNone()}>
                {words.noneButton}
              </Button>
              <Button onClick={add}>{words.addOne}</Button>
            </p>
          </>
        ) : (
          <p className="missing">{text.unanswered}</p>
        )
      ) : (
        <>
          {all.length === 0 && <p>{words.none}</p>}
          {/* The row that was pressed may be gone. */}
          {!asked && <Failed failure={failure} />}
          {asked && !all.some((it) => isSameOne(it, asked)) && <Failed failure={failure} />}
          {all.length > 0 && (
            <ul className="registrations">
              {all.map((it, i) => {
                const name = nameOf(it)
                const isAsked = asked !== null && isSameOne(it, asked)
                return (
                  <li key={i}>
                    <div>
                      <b>{name ?? words.newer}</b>
                      <p className="soft">{it.number}</p>
                    </div>
                    {isAdmin && name !== null && !isAsked && (
                      <p className="actions apart">
                        <Button look="link" onClick={() => go({ at: 'company_data', company, part: 'registration', line: i + 1 })}>
                          {text.correct}
                          <span className="only-read"> {name}</span>
                        </Button>
                        <Button
                          id={`remove-${i}`}
                          look="link"
                          onClick={() => {
                            setAsked(it)
                            // What does nothing comes first, for whoever presses Enter again.
                            focusNext(`keep-${i}`)
                          }}
                        >
                          {words.remove}
                          <span className="only-read"> {name}</span>
                        </Button>
                      </p>
                    )}
                    {isAsked && (
                      <Notice look="plain">
                        <p id={`about-${i}`}>{words.removeText}</p>
                        <Failed failure={failure} />
                        <p className="actions">
                          <Button look="danger" working={workingOn !== null && text.working} aria-describedby={`about-${i}`} onClick={() => void remove(it)}>
                            {words.remove}
                            <span className="only-read"> {name}</span>
                          </Button>
                          <Button
                            id={`keep-${i}`}
                            isOff={workingOn !== null}
                            aria-describedby={`about-${i}`}
                            onClick={() => {
                              setAsked(null)
                              focusNext(`remove-${i}`)
                            }}
                          >
                            {words.keep}
                          </Button>
                        </p>
                      </Notice>
                    )}
                  </li>
                )
              })}
            </ul>
          )}
          {hasUnknown && <p className="soft">{words.newerText}</p>}
          {isAdmin && all.length >= MOST && <p className="soft">{words.most(all.length)}</p>}
        </>
      )}
    </Card>
  )
}

/** As the server wrote them. The screen never writes its own (docs/contrato.md). */
function Paper({ company: { lines } }: { company: Company }) {
  const all = [...(lines.company === null ? [] : [lines.company]), ...lines.registrations]
  if (all.length === 0) return null
  return (
    <Card id="data-paper" title={text.paper.title}>
      <div className="on-paper">
        {all.map((it, i) => (
          <p key={i}>{it}</p>
        ))}
      </div>
      <p className="soft">{text.paper.text}</p>
    </Card>
  )
}
