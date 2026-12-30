// SPDX-License-Identifier: AGPL-3.0-or-later
// A user code to propose for someone who is being invited. It goes in every document that they issue and never changes, and nobody
// else can ever have it, also after they left (Despacho n.º 8632/2014, 3.3.6).

const LONGEST = 30
const wordsOf = (name: string): string[] =>
  name
    .normalize('NFD')
    .replace(/\p{M}/gu, '')
    .toLowerCase()
    .split(/[^a-z0-9]+/)
    .filter(Boolean)

/** As people read them: without accents, capitals or the spaces around. */
export const isSameName = (one: string, other: string): boolean => wordsOf(one).join(' ') === wordsOf(other).join(' ') && wordsOf(one).length > 0
/** The server takes `Rita` and `rita` for the same one. */
export const isSameCode = (one: string, other: string): boolean => one.toLowerCase() === other.toLowerCase()

/** The first name. If someone has it, also the last one, and then a number. Empty while there is no letter to use. */
export function proposedCode(name: string, taken: Iterable<string>): string {
  const [first, ...others] = wordsOf(name)
  if (first === undefined) return ''
  const used = new Set([...taken].map((it) => it.toLowerCase()))
  const last = others.at(-1)
  const names = [first, ...(last === undefined ? [] : [`${first}.${last}`])].map((it) => it.slice(0, LONGEST).replace(/\.$/, ''))
  const free = names.find((it) => !used.has(it))
  if (free !== undefined) return free
  for (let i = 2; ; i += 1) {
    const it = `${first.slice(0, LONGEST - String(i).length)}${i}`
    if (!used.has(it)) return it
  }
}
