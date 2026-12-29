// SPDX-License-Identifier: AGPL-3.0-or-later
// The months in the description of a line. Whoever repeats last month's invoice has to change them, and what
// is forgotten goes out wrong. The program only changes a month by itself when it can't be anything else: a
// whole name, without a day before it, at the end of the description. In a street, a contract or a date it
// changes nothing. When in doubt, it warns and leaves the text alone.
import type { Day } from '../contract/types.ts'
import { monthOf } from '../days.ts'

const NAMES = [
  'janeiro', 'fevereiro', 'março', 'abril', 'maio', 'junho',
  'julho', 'agosto', 'setembro', 'outubro', 'novembro', 'dezembro',
]

type Range = readonly [start: number, end: number]

/** A place in the text that says a month. */
export type Mention = {
  /** From the day, if there is one, to the year. */
  range: Range
  /** From 0. */
  month: number
  year: number | null
  /** It's a day: "12 de novembro". */
  hasDay: boolean
  /** The program can change it without asking. */
  canChange: boolean
  nameRange: Range
  yearRange: Range | null
}

/** Without accents or capitals. Each letter stays in its place. */
function plain(text: string): string {
  return Array.from(text, (it) => (it.length > 1 ? '  ' : (it.normalize('NFD')[0] ?? it).toLowerCase())).join('')
}

const PLAIN_NAMES = NAMES.map(plain)
const SHORT_NAMES = PLAIN_NAMES.map((it) => it.slice(0, 3))

const either = (words: string) => `(?:${words.trim().split(/\s+/).join('|')})`

// Where the work is can have a date in its name. All of these are only the words, in the order of the alphabet.
const PLACE = either(`alameda av\\.? avenida bairro beco calcada clube colegio edificio escolas? estadio estrada hospital
  jardim largo liceu parque ponte praca praceta r\\. rotunda rua travessa urbanizacao`)
// Papers with a number that looks like a month, or signed in another one.
const REFERENCE = either(`acordo adenda apolice contratos? encomendas? faturas? ft licenca notas? orcamentos? pedidos?
  processos? projetos? propostas? protocolo ref\\.?\\s*[ªº]?\\.? referencia requisicao requisicoes`)
/** Up to thirty-one, and some that nobody says, like "vinte e doze". */
const NUMBER = `(?:(?:vinte|trinta)\\s+e\\s+)?${either(`primeiro um dois tres quatro cinco se(?:is|te) oito nove
  dez(?:[ae](?:sse(?:is|te)|nove)|oito)? onze doze treze (?:ca|qua)torze quinze vinte trinta`)}`
// The month is only where something begins or ends, or when something else was done.
const LIMIT = either('a ao antes apos ate com depois desde e entre inicio na no para partir por')
const DONE = `${either('adquirid assinad celebrad comprad concluid encomendad entregu iniciad pag')}[oae]s?`

const HAS_PLACE = new RegExp(`\\b${PLACE}(?![a-z])`)
const HAS_REFERENCE = new RegExp(`\\b${REFERENCE}(?![a-z])`)
const HAS_ANOTHER_TIME = new RegExp(`\\b${LIMIT}\\s+(?:de\\s+)?$|\\b${DONE}\\b`)
/** "Rua ", "Escola Secundária " or "Largo do ", right before a day. */
const ENDS_IN_PLACE = new RegExp(`\\b${PLACE}(?:\\s+(?!(?:de|do|da|em|a)\\b)[a-z.]+|\\s+do)?\\s*$`)
/** "Contrato " or "Encomenda n.º ", right before a number. */
const ENDS_IN_REFERENCE = new RegExp(`\\b${REFERENCE}\\s*(?:n\\.?\\s*[ºo°]?\\.?\\s*|numero\\s+)?$`)
const ENDS_IN_DAY = new RegExp(`(?:\\d+\\s*(?:\\.?\\s*[ºoª°])?|\\b${NUMBER})\\s*(?:de\\s+|[/-]\\s*)?$`)
/** "4.º trimestre", "1.ª quinzena": the program doesn't know which one comes next. */
const PERIOD =
  /(?:(?:primeir|segund|terceir|quart|últim)[oa]|\d+\s*\.?\s*[ºª°oa]?)\s*(?:semana|quinzena|(?:bi|tri|quadri|se)mestre)(?!\p{L})|semana\s+\d+/iu

/** Also words of their own: "mar", "set", "out", "dez" and "ago". */
const AMBIGUOUS = [2, 7, 8, 9, 11].map((month) => SHORT_NAMES[month])

type Found = Omit<Mention, 'canChange'> & { inDigits: boolean; isWhole: boolean }

/** `11/2026`, `2026-11`, `11/26`, `25/11/2026`, `2026-11-25` and `25/11`. */
function inDigits(text: string): Found[] {
  const found: Found[] = []
  for (const it of text.matchAll(/(?<![\d/.-])(\d{1,4})([/.-])(\d{1,4})(?:\2(\d{1,4}))?(?!\d)/g)) {
    const [whole, a = '', separator, b = '', c] = it
    const next = text[it.index + whole.length]
    const isMonth = (part: string) => /^(0?[1-9]|1[0-2])$/.test(part)
    const isYear = (part: string) => /^20\d\d$/.test(part)
    const add = (month: string, year: string | null, hasDay: boolean) => {
      const at = (part: string, from: number): Range => [it.index + from, it.index + from + part.length]
      const second = a.length + 1
      found.push({
        range: [it.index, it.index + whole.length],
        month: Number(month) - 1,
        year: year === null ? null : Number(year.length === 2 ? `20${year}` : year),
        hasDay,
        nameRange: month === a ? at(a, 0) : at(b, second),
        yearRange: year === null ? null : year === a ? at(a, 0) : at(year, year === b ? second : whole.length - year.length),
        inDigits: true,
        isWhole: false,
      })
    }
    if (c !== undefined) {
      if (isYear(a) && b.length === 2 && isMonth(b) && c.length === 2) add(b, a, true)
      else if (a.length <= 2 && isMonth(b) && (isYear(c) || c.length === 2) && next !== '/' && next !== '-') add(b, c, true)
    } else if (isYear(a) && b.length === 2 && isMonth(b)) add(b, a, false)
    else if (isMonth(a) && isYear(b)) add(a, b, false)
    else if (separator !== '/' || next === '/') continue
    else if (a.length === 2 && isMonth(a) && /^2\d$/.test(b)) add(a, b, false)
    else if (/^(1[3-9]|2\d|3[01])$/.test(a) && isMonth(b)) add(b, null, true)
  }
  return found
}

/** "novembro", "Novembro de 2026", "nov.", "nov/26", with the day before it. */
function inWords(original: string, text: string): Found[] {
  const found: Found[] = []
  for (const it of text.matchAll(/(?<![a-z0-9])[a-z]{3,}/g)) {
    const [word] = it
    const isWhole = PLAIN_NAMES.includes(word)
    const month = isWhole ? PLAIN_NAMES.indexOf(word) : SHORT_NAMES.indexOf(word)
    const start = it.index
    let end = start + word.length
    if (month < 0 || (!isWhole && /[0-9]/.test(text[end] ?? ''))) continue
    const before = text.slice(0, start)
    if (before.endsWith('rio de ')) continue

    const hasPoint = !isWhole && text[end] === '.'
    if (hasPoint) end += 1
    const rest = text.slice(end)
    const year = /^(\s*(?:de|[,/-])?\s*)(20\d\d)(?!\d)/.exec(rest) ?? /^([/-])(\d\d)(?!\d)/.exec(rest)
    // "o Marco" isn't a month, and "um maiô" isn't either.
    const isSpelled = NAMES.includes(original.slice(start, start + word.length).toLowerCase())
    if (isWhole && !isSpelled && !year) continue
    if (!isWhole && !year) {
      if (/[a-z]-$/.test(before)) continue // check-out
      const isLast = rest.trim() === '' && ['dez', 'ago'].includes(word)
      if (AMBIGUOUS.includes(word) && !hasPoint && !isLast && !/[,(]\s*$/.test(before)) continue
    }
    const day = ENDS_IN_DAY.exec(before)
    const yearStart = end + (year?.[1]?.length ?? 0)
    const digits = year?.[2] ?? ''
    end = year ? yearStart + digits.length : end
    found.push({
      range: [day ? day.index : start, end],
      month,
      year: year ? Number(digits.length === 2 ? `20${digits}` : digits) : null,
      hasDay: day !== null,
      nameRange: [start, start + word.length],
      yearRange: year ? [yearStart, end] : null,
      inDigits: false,
      isWhole: isWhole && isSpelled && digits.length !== 2,
    })
  }
  return found
}

/** Part of the name of a street, or the number of a contract. It has nothing to do with the work. */
function isAName(text: string, it: Found): boolean {
  const before = text.slice(0, it.range[0])
  return it.inDigits ? !it.hasDay && ENDS_IN_REFERENCE.test(before) : it.hasDay && !it.year && ENDS_IN_PLACE.test(before)
}

/** It's the month of the work, and nothing else that it could be. */
function isTheMonthOfTheWork(original: string, text: string, it: Found): boolean {
  const [start, end] = it.range
  if (!it.isWhole || it.hasDay || !/^[\s.)]*$/.test(text.slice(end))) return false
  const before = text.slice(0, start)
  const part = before.slice(before.search(/[^,;:(–—]*$/))
  if (part.trim() === '' || /\s-\s+$/.test(part)) return true
  if (HAS_PLACE.test(part) || HAS_REFERENCE.test(part) || HAS_ANOTHER_TIME.test(part) || /[-/]\s*$/.test(part)) return false
  const isUpper = original === original.toUpperCase()
  const isCapital = !isUpper && /\p{Lu}/u.test(original[start] ?? '')
  if (/\bde\s+$/.test(part)) {
    // "Quota de Novembro", but not "Retrato de Joana de Abril".
    return !(isCapital && /\s\p{Lu}/u.test(original.slice(start - part.length, start).trimStart()))
  }
  // "Tradução novembro" and "Quota Novembro 2026", but not "Joana Abril".
  return (!isCapital || /^\S+\s+20\d\d/.test(text.slice(start))) && /(?:[a-z]{4,}|em)\s+$/.test(part)
}

/** The months that a description speaks of, in order. */
export function mentions(description: string): Mention[] {
  const original = description.normalize('NFC')
  const text = plain(original)
  const digits = inDigits(text)
  const words = inWords(original, text).filter(
    ({ range: [start, end] }) => !digits.some(({ range }) => start < range[1] && end > range[0]),
  )
  return [...digits, ...words]
    .filter((it) => !isAName(text, it))
    .sort((a, b) => a.range[0] - b.range[0])
    .map(({ inDigits: _, isWhole: __, ...it }) => ({
      ...it,
      canChange: isTheMonthOfTheWork(original, text, { ...it, inDigits: _, isWhole: __ }),
    }))
}

/** The only month of a description that the program can change by itself. */
function changeable(description: string): Mention | null {
  const [only, ...others] = mentions(description)
  return only?.canChange && others.length === 0 && !PERIOD.test(description) ? only : null
}

/** Counted from the year 0. Without a year, it's the nearest one with that name. */
function resolve({ year, month }: Mention, near: number): number {
  if (year !== null) return year * 12 + month
  const back = (((near - month) % 12) + 12) % 12
  return back > 6 ? near - back + 12 : near - back
}

/** `name` with the capitals that `like` has. */
function inTheStyleOf(like: string, name: string): string {
  if (like === like.toUpperCase()) return name.toUpperCase()
  return /^\p{Lu}/u.test(like) ? name.charAt(0).toUpperCase() + name.slice(1) : name
}

/** The same description with another month, written in the same way. */
function withMonth(description: string, { nameRange, yearRange }: Mention, month: number): string {
  const text = description.normalize('NFC')
  const name = inTheStyleOf(text.slice(...nameRange), NAMES[month % 12] ?? '')
  const after = yearRange ? text.slice(nameRange[1], yearRange[0]) + Math.floor(month / 12) + text.slice(yearRange[1]) : text.slice(nameRange[1])
  return text.slice(0, nameRange[0]) + name + after
}

export type MonthChange = { description: string; from: string; to: string; month: number }

function change(description: string, mention: Mention, month: number): MonthChange {
  const changed = withMonth(description, mention, month)
  const written = mentions(changed)[0]
  const said = (text: string, it: Mention | undefined) => (it ? text.normalize('NFC').slice(...it.range) : '')
  return { description: changed, from: said(description, mention), to: said(changed, written), month }
}

/**
 * What to propose when someone repeats an invoice: the month after the one of the last, and never after the
 * month of the new one. `null` if there is nothing to change.
 */
export function nextMonth(description: string, last: Day, now: Day): MonthChange | null {
  const mention = changeable(description)
  if (!mention) return null
  const billed = monthOf(last)
  const was = resolve(mention, billed)
  const next = Math.min(was + 1, monthOf(now))
  return (was === billed || was === billed - 1) && next > was ? change(description, mention, next) : null
}

/** The same description with the month of the invoice, if the program can change it. */
export function toMonthOf(description: string, day: Day): MonthChange | null {
  const mention = changeable(description)
  return mention && change(description, mention, monthOf(day))
}

export type MonthDoubt =
  /** "4.º trimestre", as in the last invoice. */
  | { is: 'period'; said: string }
  | {
      is: 'month'
      /** As it's written. */
      said: string
      month: number
      /** The one of the date, counted from the year 0. */
      now: number
      /** How the description would be with the right month, if the program can change it. */
      change: MonthChange | null
      /** There is another year involved, so the text has to say it. */
      withYear: boolean
      asInTheLast: boolean
    }

/** What a line says about a month that doesn't agree with the date of the invoice. */
export function monthDoubt(
  description: string,
  day: Day,
  last: { description: string; day: Day } | null,
): MonthDoubt | null {
  const all = mentions(description)
  const asInTheLast = last?.description === description
  if (all.length === 0) {
    const period = PERIOD.exec(description)
    return period && asInTheLast ? { is: 'period', said: period[0] } : null
  }
  const now = monthOf(day)
  const month = Math.max(...all.map((it) => resolve(it, now)))
  // Whoever always invoices in the month after the work, or before it, doesn't need to hear it every time.
  let usual = 0
  let billed: number | null = null
  if (last) {
    const then = monthOf(last.day)
    const months = mentions(last.description).map((it) => resolve(it, then))
    const away = months.length > 0 ? then - Math.max(...months) : 0
    if (Math.abs(away) === 1) [usual, billed] = [away, then - away]
  }
  const expected = usual !== 0 && now - usual !== billed ? now - usual : now
  if (month === now || (usual !== 0 && month === now - usual && month !== billed)) return null
  // A day that is still to come is an appointment.
  if (month > now && all.every((it) => it.hasDay)) return null
  const mention = changeable(description)
  const [first, end] = [all[0], all.at(-1)]
  return {
    is: 'month',
    said: description.normalize('NFC').slice(first?.range[0], end?.range[1]),
    month,
    now,
    change: mention && change(description, mention, expected),
    withYear: month % 12 === expected % 12 || (mention ?? { year: null }).year !== null,
    asInTheLast,
  }
}
