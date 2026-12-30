// SPDX-License-Identifier: AGPL-3.0-or-later
// The SAF-T file of a month or of a year (docs/contrato.md). It has the names and the NIF of every customer, so it goes to whoever asked and
// stays nowhere here.
//
// Until when and how it's delivered to the AT isn't here. While there is no certificate every file is only a test, and nothing of that is
// true for one. It has to come before the first real one, with the dates confirmed in the law.
import { useEffect, useId, useRef, useState } from 'react'
import { serverNow } from '../call.ts'
import { isOfStopped, useOnceOpen, usePlaceOf } from '../company/place.tsx'
import * as requests from '../contract/requests.ts'
import { dayOf, monthOf } from '../days.ts'
import { letGo, saveFile } from '../document/pdf.ts'
import { Button } from '../parts/button.tsx'
import { Contact } from '../parts/contact.tsx'
import { Choice } from '../parts/choice.tsx'
import { isSecondHalf } from '../parts/echo.ts'
import { Radios } from '../parts/field.tsx'
import { Notice, Refused, type Refusal } from '../parts/problem.tsx'
import { Title } from '../parts/title.tsx'
import { useTurn } from '../parts/turn.ts'
import { go } from '../route.ts'
import { onMaybeChanged } from '../session/tabs.ts'
import { t } from '../texts/index.ts'
import { isRunning, monthsUntil, periodOf, yearsUntil, type Asked } from './period.ts'

/** The server ends a file that nobody waits for any more, and until then there is no room for another one of the same company. */
const BETWEEN = 2_000
const TIME_TO_SEE = 1_500
/** It gives up a file after 55 seconds, so after this the busy one isn't that. */
const LONGEST_WAIT = 60_000

export function SaftScreen() {
  const { company, details, role, askMine, look, reload } = usePlaceOf()
  // This machine only says which months there are to choose from. Which one is proposed takes the word of the server.
  const readToday = () => dayOf(serverNow() ?? Date.now() / 1000, details.time_zone)
  const [today, setToday] = useState(readToday)
  /** When another month came to be proposed. Whoever comes back to the page by pressing the button didn't see it yet. */
  const changedAt = useRef(-Infinity)
  // The page may stay open until another month, and any answer says what day it is.
  useEffect(
    () =>
      onMaybeChanged(() =>
        void look().then(() => {
          const now = readToday()
          if (monthOf(now) !== monthOf(today)) changedAt.current = performance.now()
          setToday(now)
        }),
      ),
    [look, details.time_zone, today],
  )
  /** The one that they saw is no longer the one that would be asked for. */
  const [hasChanged, setHasChanged] = useState(false)
  const [waits, setWaits] = useState<'turn' | 'network' | null>(null)
  const [asked, setAsked] = useState<Asked>(() => ({ what: serverNow() === null ? null : 'last_month', month: null, year: null }))
  const [wasTried, setTried] = useState(false)
  const [isWorking, setWorking] = useState(false)
  const [got, setGot] = useState<string | null>(null)
  const [refusal, setRefusal] = useState<Refusal | null>(null)
  const turn = useTurn()
  const leaving = useRef<AbortController | null>(null)
  // Nobody is waiting for it any more.
  useEffect(() => () => leaving.current?.abort(), [])
  const text = t.saft
  const back = (
    <p className="actions">
      <Button onClick={() => go({ at: 'company', company })}>{t.document.toList}</Button>
    </p>
  )
  // Issuing invoices doesn't need it, and it takes the data of every customer at once.
  if (role === 'member') {
    return (
      <main className="page narrow">
        <Title>{text.title}</Title>
        <p>{text.notAllowed}</p>
        {back}
      </main>
    )
  }

  const period = periodOf(asked, today)
  const change = (it: Partial<Asked>) => {
    setAsked({ ...asked, ...it })
    // What was on its way, and what the page says, is about the one before.
    turn.end()
    leaving.current?.abort()
    setWorking(false)
    setWaits(null)
    setHasChanged(false)
    setGot(null)
    setRefusal(null)
  }
  const make = async () => {
    if (isWorking) return
    setTried(true)
    setGot(null)
    setRefusal(null)
    setHasChanged(false)
    if (!period) return
    const now = readToday()
    setToday(now)
    const isSame = JSON.stringify(periodOf(asked, now)) === JSON.stringify(period)
    const wasJust = asked.what === 'last_month' && performance.now() - changedAt.current < TIME_TO_SEE
    if (!isSame || wasJust) {
      changedAt.current = -Infinity
      return setHasChanged(true)
    }
    setWorking(true)
    const still = turn.begin()
    const giveUp = new AbortController()
    leaving.current = giveUp
    const ends = performance.now() + LONGEST_WAIT
    const ask = () =>
      askMine(
        (entry, signal) => {
          signal.addEventListener('abort', () => giveUp.abort())
          return requests.exportSaft(entry, company, period, giveUp.signal)
        },
        { setHeld: () => still(() => setWaits('network')) },
      )
    let answer = await ask()
    while (!answer.ok && answer.problem?.code === 'try_again' && performance.now() < ends && still(() => setWaits('turn'))) {
      await new Promise((resolve) => setTimeout(resolve, BETWEEN))
      if (still()) answer = await ask()
    }
    still(() => {
      setWorking(false)
      setWaits(null)
      if (!answer.ok) {
        setRefusal(answer)
        // The list has to know it too.
        if (isOfStopped(answer)) reload()
        return
      }
      const { content, file_name: name } = answer.body
      const address = URL.createObjectURL(content)
      saveFile(address, name)
      letGo(address)
      setGot(name)
    })
  }
  const isStopped = details.stopped || isOfStopped(refusal)
  useOnceOpen(isOfStopped(refusal), () => {
    if (isOfStopped(refusal)) setRefusal(null)
  })
  return (
    <main className="page narrow">
      <Title>{text.title}</Title>
      <p>{text.what(details.training)}</p>
      {!isStopped && <p>{text.has}</p>}
      {isStopped ? (
        <Notice look="bad" title={text.stopped} isUrgent={refusal !== null}>
          <p>{text.stoppedText}</p>
          <Contact />
        </Notice>
      ) : (
        <>
          <Radios
            label={text.period}
            hint={text.inspection}
            value={asked.what}
            options={(['last_month', 'month', 'year'] as const).map((value) => ({
              value,
              label: value === 'last_month' ? text.lastMonth(monthsUntil(today)[0]! - 1) : text.others[value],
            }))}
            onChange={(what) => change({ what })}
            error={wasTried && asked.what === null ? text.missing.period : null}
          />
          {asked.what === 'month' && (
            <Which
              label={text.which.month}
              value={asked.month}
              options={monthsUntil(today).map((it) => ({ value: it, label: t.month(it, true) }))}
              onChange={(month) => change({ month })}
              missing={wasTried && period === null && text.missing.month}
            />
          )}
          {asked.what === 'year' && (
            <Which
              label={text.which.year}
              value={asked.year}
              options={yearsUntil(today).map((it) => ({ value: it, label: String(it) }))}
              onChange={(year) => change({ year })}
              missing={wasTried && period === null && text.missing.year}
            />
          )}
          {period && isRunning(period, today) && <p>{period.month === null ? text.yearRunning : text.monthRunning}</p>}
          <Notice title={details.training ? text.onlyTest : text.private}>
            <p>{details.training ? text.onlyTestText : text.privateText}</p>
          </Notice>
          {refusal?.problem?.code === 'nothing_to_export' ? (
            // It's an answer, and nothing failed.
            <Notice look="plain" isUrgent>
              <p>{refusal.problem.detail}</p>
            </Notice>
          ) : (
            refusal && <Refused {...refusal} {...(refusal.problem === null && !refusal.outdated && { text: text.lost })} />
          )}
          {got && <p role="status">{text.got(got)}</p>}
          {hasChanged && (
            <Notice isUrgent>
              <p>{text.changed}</p>
            </Notice>
          )}
          {isWorking && <p role="status">{waits === null ? text.slow : text.waits[waits]}</p>}
          <p className="actions">
            <Button look="main" working={isWorking && text.making} onClick={(event) => {
                if (!isSecondHalf(event)) void make()
              }}>
              {text.make}
            </Button>
          </p>
        </>
      )}
      {back}
    </main>
  )
}

type WhichProps = { label: string; value: number | null; options: { value: number; label: string }[]; onChange: (value: number) => void; missing: string | false }

function Which({ label, value, options, onChange, missing }: WhichProps) {
  const id = useId()
  return (
    <div className="field third">
      <label id={`${id}-label`} htmlFor={id}>
        {label}
      </label>
      <Choice
        id={id}
        labelledBy={`${id}-label`}
        value={value === null ? null : String(value)}
        groups={[{ options: options.map((it) => ({ value: String(it.value), label: it.label })) }]}
        onChange={(it) => onChange(Number(it))}
        describedBy={missing ? `${id}-error` : undefined}
        isWrong={missing !== false}
      />
      {missing && (
        <p id={`${id}-error`} className="note">
          <span className="error">{missing}</span>
        </p>
      )}
    </div>
  )
}
