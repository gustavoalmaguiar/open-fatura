// SPDX-License-Identifier: AGPL-3.0-or-later
// Where there is no series of a kind. An administrator creates it right there, with one button, and goes on with what they were doing.
// Everyone else reads whom to ask. Whoever has a company doesn't know what a series is, so nothing here asks them to.
import { useEffect, useId, useLayoutEffect, useRef, useState, type KeyboardEvent, type ReactNode } from 'react'
import * as requests from '../contract/requests.ts'
import type { FieldProblem, Series, SeriesToCreate } from '../contract/types.ts'
import { Button } from '../parts/button.tsx'
import { Contact } from '../parts/contact.tsx'
import { Field, Radios } from '../parts/field.tsx'
import { cursorAfter, goToElement } from '../parts/focus.ts'
import { Notice, Refused, type Refusal } from '../parts/problem.tsx'
import { say } from '../parts/say.tsx'
import { beginTurn } from '../parts/turn.ts'
import { t } from '../texts/index.ts'
import { asksIfUsed, bodyOf, createSeries, usedOf, wrongOf, type Creatable, type Used, type Written } from './new-series.ts'
import { usePlaceOf } from './place.tsx'

type Props = {
  kind: Creatable
  isMissing: boolean
  /** What nobody can do until there is one. */
  without: string
  /** The one that is missing is of cash accounting, and only whoever runs the program creates those. */
  isCashVat?: boolean
  onCreated?: () => void
  /** They pressed something to see it, and that is gone. */
  isAskedFor?: boolean
  /** What they have to know before they create it. */
  about?: string
  /** There is something else to do in the page, and this is only a suggestion. */
  isSecond?: boolean
  /** What they can do now that they created it. */
  children?: ReactNode
}

/** The code goes to the next line whole, and only breaks where not even a line is enough for it. */
const WithCode = ({ text, code }: { text: string; code: string }) => {
  const [before, after] = code ? [text.slice(0, text.lastIndexOf(code)), text.slice(text.lastIndexOf(code) + code.length)] : [text, '']
  return (
    <>
      {before}
      {code && <span className="unbroken">{code}</span>}
      {after}
    </>
  )
}

export function MissingSeries({ kind, isMissing, without, isCashVat = false, isAskedFor = false, about, isSecond = false, onCreated, children }: Props) {
  const { toCreate, reload, unread } = usePlaceOf()
  const id = useId()
  /** Said here, because the place where it was missing isn't about it any more. */
  const [made, setMade] = useState<{ said: string; code: string } | null>(null)
  /** The button is gone, and what they are taken to isn't there yet: it comes with what this says to the rest of the page. */
  const goes = useRef<{ cursor: ReturnType<typeof cursorAfter>; said: string | null } | null>(null)
  useLayoutEffect(() => {
    if (isMissing || !goes.current) return
    // Whoever only looked again created nothing, and goes on from the beginning.
    goes.current.cursor(() => document.getElementById(id) ?? document.querySelector<HTMLElement>('main h1'))
    goes.current = null
  }, [isMissing, made, id])
  useLayoutEffect(
    () => () => {
      if (!goes.current) return
      // In a page that was only about it being missing, the rest is there now.
      say(goes.current.said)
      goes.current.cursor(() => document.querySelector<HTMLElement>('main h1'))
    },
    [],
  )
  const text = t.newSeries
  const [isLooking, setLooking] = useState(false)
  /** How many times they looked again. */
  const [looks, setLooks] = useState(0)
  useEffect(() => {
    // Nothing in the page changes, so nobody would hear that it was read.
    if (looks > 0 && isMissing && unread === null) say(text.missing(kind))
  }, [looks])
  const lookAgain = async () => {
    if (isLooking) return
    setLooking(true)
    goes.current = { cursor: cursorAfter(), said: null }
    await reload()
    setLooking(false)
    setLooks((it) => it + 1)
  }
  if (!isMissing) {
    return (
      made && (
        <section className="panel confirm" id={id} tabIndex={-1} aria-label={made.said}>
          <h2>
            <WithCode text={made.said} code={made.code} />
          </h2>
          {children}
        </section>
      )
    )
  }
  if (!toCreate || isCashVat) {
    return (
      <Notice title={text.missing(kind)}>
        <p>
          {without} {isCashVat ? text.askInstallation : text.askAdministrator}
        </p>
        {isCashVat && <Contact />}
        {looks > 0 && !isLooking && unread && <Refused {...unread} />}
        <p className="actions">
          <Button onClick={() => void lookAgain()} working={isLooking && t.common.loading}>
            {t.common.retry}
          </Button>
        </p>
      </Notice>
    )
  }
  const goesOn = (series: Series, isMine: boolean, cursor: ReturnType<typeof cursorAfter>) => {
    const said = isMine ? text.created(series.code) : text.there(series.code)
    goes.current = { cursor, said }
    setMade({ said, code: series.code })
    onCreated?.()
  }
  return <Create kind={kind} toCreate={toCreate} isAskedFor={isAskedFor} about={about} isSecond={isSecond} onSeries={goesOn} />
}

type CreateProps = { kind: Creatable; toCreate: SeriesToCreate; isAskedFor: boolean; about: string | undefined; isSecond: boolean; onSeries: (it: Series, isMine: boolean, cursor: ReturnType<typeof cursorAfter>) => void }

function Create({ kind, toCreate: start, isAskedFor, about, isSecond, onSeries }: CreateProps) {
  const { company, ask, addSeries } = usePlaceOf()
  /** The same one each time that they press, so that a lost answer never leaves two. */
  const [id] = useState(() => crypto.randomUUID())
  /** After a refusal, what the server says now. */
  const [toCreate, setToCreate] = useState(start)
  const asks = toCreate.asks_if_used
  const offered = toCreate.codes.find((it) => it.kind === kind)?.code ?? ''
  /** `null` while it's the one that is offered. */
  const [typed, setTyped] = useState<string | null>(null)
  const [used, setUsed] = useState<Written['used']>(null)
  const written: Written = { code: typed ?? offered, used }
  const [wasTried, setTried] = useState(false)
  const [isWorking, setWorking] = useState(false)
  const [refusal, setRefusal] = useState<(Refusal & { of: string }) | null>(null)
  const place = useRef<HTMLElement>(null)
  useLayoutEffect(() => {
    if (isAskedFor && place.current) goToElement(place.current)
  }, [])
  const text = t.newSeries

  const wrong = wrongOf(written, asks, offered)
  const answer = usedOf(written)
  const code = written.code.trim()
  // What was refused was another code, or nobody had answered yet.
  const problems = refusal?.of === code ? (refusal.problem?.errors ?? []) : []
  const ofCode = problems.find((it) => it.field === 'code')?.detail
  const isAsked = asksIfUsed(asks, written.code, offered)
  const refused = refusal?.problem?.code === 'invalid_fields' ? refusal.problem.errors : []
  const isOfCode = (it: FieldProblem) => it.field === 'code' || it.field === 'confirms_never_used'
  const isOfAnother = refusal !== null && refusal.of !== code
  const wasTaken = refused.length > 0 && refused.every(isOfCode) && typed === null && isOfAnother ? refusal!.of : null
  /** Only what they can see in the card. A page from before a copy was put back has no question yet, and nobody would know why it stopped. */
  const isInField = refused.length > 0 && refused.every((it) => isOfCode(it) && (isOfAnother || (it.field === 'code' ? typed !== null : isAsked)))

  const firstWrong = () => place.current?.querySelector<HTMLElement>('[aria-invalid=true], .radios:has(.error) input')
  /** They were refused before there was a question, and it comes with the list. */
  const waits = useRef<ReturnType<typeof cursorAfter> | null>(null)
  useLayoutEffect(() => {
    const { current: cursor } = waits
    waits.current = null
    if (!cursor || !isAsked) return
    let wentThere = false
    cursor(() => {
      wentThere = true
      return place.current?.querySelector<HTMLElement>('.radios input')
    })
    // They are already doing something else, and have to hear of it.
    requestAnimationFrame(() => {
      if (!wentThere) say(text.used.label)
    })
  }, [toCreate])
  const create = async () => {
    if (isWorking) return
    setTried(true)
    setRefusal(null)
    const cursor = cursorAfter()
    if (wrong.code || wrong.used) {
      if (!wrong.code) return cursor(firstWrong)
      setTyped(typed ?? offered)
      return cursor(() => document.getElementById(`${id}-code`), true)
    }
    setWorking(true)
    // Asking again doesn't give up the one before: what it finds is what is there, and someone has to hear of it.
    const still = beginTurn()
    let wasSaid = false
    const body = bodyOf(kind, written, asks, offered)
    const result = await createSeries(
      {
        create: () => ask((entry) => requests.createSeries(entry, company, id, body)),
        list: () => ask((entry) => requests.listSeries(entry, company)),
      },
      id,
      (it) => it.kind === kind && !it.cash_vat,
      still,
      (refused) => {
        wasSaid = true
        setWorking(false)
        setRefusal({ ...refused, of: body.code })
        cursor(firstWrong)
      },
    )
    if (result.is !== 'refused') {
      setWorking(false)
      // It's there also for whoever went somewhere else in the meantime.
      addSeries(result.series)
      return void still(() => onSeries(result.series, result.is === 'created', cursor))
    }
    if (wasSaid && !isAsked) waits.current = cursor
    if (result.toCreate) setToCreate(result.toCreate)
    // They may already be writing another code, and this one was said before the list came.
    if (wasSaid) return
    setWorking(false)
    setRefusal({ ...result.refusal, ...(result.mayBeThere && { text: text.mayBeThere }), of: body.code })
    cursor(firstWrong)
  }
  const onKeyDown = (event: KeyboardEvent) => {
    if (event.key !== 'Enter' || event.nativeEvent.isComposing) return
    // It can be inside the form of a note, and this isn't asking for that one.
    event.preventDefault()
    void create()
  }
  /** Without a code written there is none to say. */
  const named = typed === null ? offered : code
  return (
    <section className="panel confirm" ref={place} tabIndex={-1} aria-label={text.missing(kind)}>
      <h2>{text.missing(kind)}</h2>
      <p>
        <WithCode text={text.start(`${kind} ${code || offered}`)} code={code || offered} />
      </p>
      {about && <p>{about}</p>}
      {asks !== 'never' && (
        <Notice>
          <p>{text.fromACopy}</p>
        </Notice>
      )}
      {typed !== null && (
        <Field
          id={`${id}-code`}
          label={text.code}
          value={typed}
          onChange={(it) => setTyped(it)}
          onKeyDown={onKeyDown}
          hint={text.forever}
          error={ofCode ?? (wasTried && wrong.code === 'missing' ? text.missingCode : null)}
          autoComplete="off"
          autoCapitalize="characters"
          spellCheck={false}
        />
      )}
      {isAsked && (
        <Radios<Used>
          label={text.used.label}
          about={typed === null ? text.used.nobodyKnows : text.used.why}
          value={answer}
          options={(['no', 'yes', 'unsure'] as const).map((value) => ({ value, label: text.used[value] }))}
          onChange={(is) => setUsed({ is, of: written.code })}
          error={wrong.code === 'another' ? text.another(asks === 'always' ? null : offered) : wasTried && wrong.used ? t.common.chooseOne : null}
        />
      )}
      {wasTaken && (
        <p className="error" role="alert">
          {text.wasTaken(wasTaken)}
        </p>
      )}
      {refusal && !isInField && <Refused {...refusal} />}
      <p className="actions">
        <Button look={isSecond ? 'neutral' : 'main'} onClick={() => void create()} working={isWorking && t.common.working} className={!isSecond && (wrong.code || wrong.used) ? 'faded' : undefined}>
          <span>
            <WithCode text={text.create(kind, named)} code={named} />
          </span>
        </Button>
        {typed === null ? (
          <Button look="link" onClick={() => setTyped(offered)} isOff={isWorking}>
            {text.change}
          </Button>
        ) : (
          <Button
            look="link"
            isOff={isWorking}
            onClick={() => {
              setTyped(null)
              setRefusal(null)
              setTried(false)
            }}
          >
            {text.use(offered)}
          </Button>
        )}
      </p>
    </section>
  )
}
