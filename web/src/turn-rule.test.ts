// SPDX-License-Identifier: AGPL-3.0-or-later
// Reads all the code of the screens, and fails if an answer that took its time can take someone to another screen, or choose
// something for them, or move the cursor, without going through `parts/turn.ts`. Meanwhile they may have gone somewhere else, chosen
// another one, or be writing in another field.
//
// It follows the functions by their names, also from one file to another and through the ones that a hook gives. What it doesn't
// see: a function that is kept in an object or in a list and called from there, and an effect that looks at what was read.
import assert from 'node:assert/strict'
import { globSync, readFileSync } from 'node:fs'
import { dirname, join, normalize } from 'node:path'
import { test } from 'node:test'
import { parseSync } from 'vite'

type Node = { type: string; start: number; end: number; [key: string]: any }
type Files = Record<string, string>
type Fn = {
  file: string
  name: string | null
  node: Node
  /** It runs right there, inside the function around it. */
  isInline: boolean
  around: Fn | null
  /** The call that it's an argument of. */
  given: string | null
  params: Set<string>
  awaits: Node[]
  loops: Node[]
}
type Call = { fn: Fn; name: string; of: string | null; node: Node; /** Nobody uses what it gives. */ isAlone: boolean }
type Module = {
  functions: Fn[]
  calls: Call[]
  imports: Map<string, { file: string; name: string }>
  /** What came out of a hook or of another function, by the name that it has here: `const { repeat } = useRepeat()`. */
  given: Map<string, string>
  turns: { fn: Fn | null; node: Node }[]
}

/** They run what they are given later, when an answer comes. */
const LATER = new Set(['then', 'catch', 'finally', 'setTimeout', 'setInterval', 'goOn'])
/** They run what they are given at another time, or never, so it's like any other function. */
const APART = new Set(['useEffect', 'useLayoutEffect', 'useCallback', 'useMemo', 'useSyncExternalStore', 'useLoaded', 'subscribe', 'addEventListener', 'afterPress'])
/** They read again or say something, and nobody goes anywhere. */
const HARMLESS = new Set(['onReload', 'onRetry', 'onSilence'])

/** Each one was seen by a person, and says why it's right as it is. */
const EXCEPTIONS: { file: string; name: string; why: string }[] = [
  { file: 'draft/actions.ts', name: 'customerChanged', why: 'It only brings what the record of the same customer has now, and looks first if it is still the one of the invoice.' },
  { file: 'draft/customer-form.tsx', name: 'onRecord', why: 'What was already asked for is saved, also after they gave up on it. The invoice shows what the record has, and nothing is chosen.' },
  { file: 'session/keeper.ts', name: 'starts', why: 'Whoever calls `goOn` begins the turn, and what is of the other person has to go even if nobody is there.' },
]

const isFunction = (it: Node) => ['ArrowFunctionExpression', 'FunctionExpression', 'FunctionDeclaration'].includes(it.type)
const isLoop = (it: Node) => /^(For|While|DoWhile)/.test(it.type)
const isNode = (it: unknown): it is Node => typeof it === 'object' && it !== null && typeof (it as Node).type === 'string'

function* children(node: Node): Generator<Node> {
  for (const [key, value] of Object.entries(node)) {
    if (key === 'parent') continue
    if (Array.isArray(value)) yield* value.filter(isNode)
    else if (isNode(value)) yield value
  }
}

/** What is inside parentheses, `as`, `!` and `?.`. */
const bare = (node: Node): Node => (node.expression && /^(TS|Parenthesized|Chain)/.test(node.type) ? bare(node.expression) : node)

function calleeOf(node: Node): { name: string; of: string | null } | null {
  const callee = bare(node.callee)
  if (callee.type === 'Identifier') return { name: callee.name, of: null }
  if (callee.type !== 'MemberExpression' || callee.computed) return null
  const object = bare(callee.object)
  return { name: callee.property.name, of: object.type === 'Identifier' ? object.name : object.type === 'MemberExpression' ? (object.property.name ?? '?') : '?' }
}

const namesIn = (pattern: Node): string[] =>
  pattern.type === 'Identifier' ? [pattern.name]
    : pattern.type === 'Property' ? namesIn(pattern.value)
      : pattern.type === 'AssignmentPattern' ? namesIn(pattern.left)
        : pattern.type === 'TSParameterProperty' ? namesIn(pattern.parameter)
          : [...(pattern.properties ?? []), ...(pattern.elements ?? []).filter(Boolean)].flatMap(namesIn)

function read(file: string, source: string, files: Files): Module {
  const { program, errors } = parseSync(file, source)
  assert.deepEqual(errors, [], file)
  const module: Module = { functions: [], calls: [], imports: new Map(), given: new Map(), turns: [] }

  const walk = (node: Node, above: Node[], fn: Fn | null): void => {
    const parent = above.at(-1)
    let inside = fn
    if (node.type === 'ImportDeclaration' && node.source.value.startsWith('.')) {
      const from = normalize(join(dirname(file), node.source.value))
      if (from in files) for (const it of node.specifiers) if (it.imported) module.imports.set(it.local.name, { file: from, name: it.imported.name })
    }
    if (node.type === 'VariableDeclarator' && node.init) {
      const init = bare(node.init)
      const callee = init.type === 'CallExpression' ? calleeOf(init) : null
      if (callee && !APART.has(callee.name)) for (const name of namesIn(node.id)) module.given.set(name, callee.name)
      if (node.id.name === 'still') module.turns.push({ fn, node })
      // `const { close } = props` is another way of getting `close`.
      if (fn && init.type === 'Identifier' && fn.params.has(init.name)) for (const name of namesIn(node.id)) fn.params.add(name)
    }
    if (isFunction(node)) {
      const call = [...above].reverse().find((it) => !/^(TS|Parenthesized)/.test(it.type))
      const isGiven = call?.type === 'CallExpression' && call.arguments.some((it: Node) => bare(it) === node)
      const given = isGiven ? (calleeOf(call)?.name ?? '?') : null
      const isReturned = parent?.type === 'ReturnStatement' || (parent && isFunction(parent) && parent.body === node)
      const holder = [...above].reverse().find((it) => ['VariableDeclarator', 'Property', 'PropertyDefinition', 'MethodDefinition', 'JSXAttribute'].includes(it.type) || isFunction(it))
      const held = holder && !isFunction(holder) ? (holder.id?.name ?? holder.key?.name ?? null) : null
      const isInline = given !== null && !APART.has(given)
      inside = {
        file, node, given, isInline, around: fn,
        name: node.id?.name ?? (isReturned ? (fn?.name ?? null) : isInline ? null : held),
        params: new Set(node.params.flatMap((it: Node) => namesIn(it.type === 'RestElement' ? it.argument : it))),
        awaits: [], loops: [],
      }
      module.functions.push(inside)
    }
    if (inside && isLoop(node)) inside.loops.push(node)
    if (inside && (node.type === 'AwaitExpression' || (node.type === 'ForOfStatement' && node.await))) inside.awaits.push(node)
    if (inside && node.type === 'CallExpression') {
      const callee = calleeOf(node)
      const isBody = parent === inside.node && inside.node.body === node && inside.given !== null && (LATER.has(inside.given) || inside.given === 'still')
      const isAlone = isBody || ['ExpressionStatement', 'ReturnStatement'].includes(parent?.type ?? '') || (parent?.type === 'UnaryExpression' && parent.operator === 'void')
      if (callee) module.calls.push({ fn: inside, ...callee, node, isAlone })
      // Giving a function to something that runs it when an answer comes is the same as running it then.
      if (callee && LATER.has(callee.name)) {
        for (const it of node.arguments) if (it.type === 'Identifier') module.calls.push({ fn: { ...inside, given: callee.name, isInline: true, around: inside, awaits: [], loops: [] }, name: it.name, of: null, node: it, isAlone: false })
      }
    }
    for (const child of children(node)) walk(child, [...above, node], inside)
  }
  walk(program as unknown as Node, [], null)
  return module
}

/** From the function where the call is to the one that whoever calls it knows. */
function* inPlace(fn: Fn): Generator<Fn> {
  for (let it: Fn | null = fn; it; it = it.isInline ? it.around : null) yield it
}

/** Something was waited for before this call. In a loop, the wait of the last time around also counts. */
function isLate({ fn, node }: Call): boolean {
  // `go(await ask())` waits before going.
  if (fn.awaits.some((wait) => node.start < wait.start && wait.end <= node.end)) return true
  for (const it of inPlace(fn)) {
    if (it.given && LATER.has(it.given)) return true
    if (it.awaits.some((wait) => wait.end <= node.start && !(wait.type === 'AwaitExpression' && wait.start <= node.start && node.end <= wait.end))) return true
    if (it.loops.some((loop) => loop.start <= node.start && node.end <= loop.end && it.awaits.some((wait) => loop.start <= wait.start && wait.end <= loop.end && !(wait.start <= node.start && node.end <= wait.end)))) return true
  }
  return false
}

/** Inside `still(…)`, or passing it on to whoever is going to use it. */
const isGuarded = ({ fn, node }: Call): boolean =>
  [...inPlace(fn)].some((it) => it.given === 'still') || (node.arguments ?? []).some((it: Node) => it.type === 'Identifier' && it.name === 'still')

export function lateAnswers(files: Files): string[] {
  const modules = new Map(Object.entries(files).map(([file, source]) => [file, read(file, source, files)]))
  /** The functions that take someone somewhere, or choose something, by where they are. */
  const acts = new Set<Fn>()

  const named = (file: string, name: string) => modules.get(file)?.functions.filter((it) => it.name === name) ?? []
  /** What this name is, in this file. `null` if it comes from somewhere that nobody here can follow. */
  const meant = (file: string, name: string): Fn[] | null => {
    const local = named(file, name)
    if (local.length > 0) return local
    const module = modules.get(file)
    const from = module?.imports.get(name)
    if (from) return named(from.file, from.name)
    const maker = module?.given.get(name)
    if (!maker) return null
    const makers = module?.imports.get(maker)?.file ?? (named(file, maker).length > 0 ? file : null)
    return makers ? named(makers, name) : null
  }
  const isAct = ({ fn, name, of, isAlone }: Call): boolean => {
    if (HARMLESS.has(name)) return false
    if (of === 'history') return true
    if (of !== null) {
      if (name === 'write') return true
      if (name === 'focus' || (of === 'location' && ['assign', 'replace', 'reload'].includes(name))) return true
      // `props.onSaved()` is as much of whoever gave it as `onSaved()`.
      if (/^on[A-Z]/.test(name)) return true
      const module = modules.get(fn.file)
      const maker = module?.given.get(of)
      const file = maker && module?.imports.get(maker)?.file
      return file ? named(file, name).some((it) => acts.has(it)) : false
    }
    if (name === 'go' || name === 'goBackTo') return true
    const known = meant(fn.file, name)
    if (known) return known.some((it) => acts.has(it))
    if (/^on[A-Z]/.test(name)) return true
    // Something that whoever calls this gave it, and that isn't another request.
    let isParam = false
    for (let it: Fn | null = fn; it; it = it.around) isParam ||= it.params.has(name)
    return isParam && isAlone && name !== 'still' && !/^set[A-Z]/.test(name) && !/^(resolve|reject|letGo)$/.test(name)
  }

  for (let before = -1; before !== acts.size; ) {
    before = acts.size
    for (const { calls } of modules.values()) {
      for (const call of calls) {
        if (isGuarded(call) || !isAct(call)) continue
        const whole = [...inPlace(call.fn)].at(-1)
        if (whole) acts.add(whole)
      }
    }
  }

  const found: string[] = []
  const used = new Set<object>()
  const say = (call: { file: string; node: Node }, text: string) => found.push(`${call.file}:${files[call.file]!.slice(0, call.node.start).split('\n').length} ${text}`)
  for (const [file, { calls, turns }] of modules) {
    for (const call of calls) {
      if (!isAct(call) || isGuarded(call)) continue
      const wasGiven = [...inPlace(call.fn)].some((it) => it.params.has('still'))
      if (!isLate(call) && !wasGiven) continue
      const exception = EXCEPTIONS.find((it) => it.file === file && it.name === call.name)
      if (exception) used.add(exception)
      else say({ file, node: call.node }, `${call.name}() ${isLate(call) ? 'comes after waiting for an answer, and not through a turn' : "is in a function that was given the turn, and doesn't use it"}`)
    }
    for (const { fn, node } of turns) {
      if (fn?.awaits.some((it) => it.end <= node.start)) say({ file, node }, 'the turn begins after waiting, when the person may already be doing something else')
    }
  }
  for (const it of EXCEPTIONS) if (it.file in files && !used.has(it)) found.push(`${it.file} doesn't need the exception for ${it.name}() any more`)
  return found
}

const ROUTE = "export function go(route) { history.pushState({}, '', route) }"
/** The lines where something is wrong. */
const linesOf = (screen: string, others: Files = {}) =>
  lateAnswers({ 'route.ts': ROUTE, 'screen.tsx': `import { go } from './route.ts'\n${screen}`, ...others }).map((it) => it.replace(/^screen\.tsx:(\d+) (\w+).*/, '$1 $2'))

test('an answer that takes someone somewhere has to go through a turn', () => {
  assert.deepEqual(linesOf('const save = async () => {\n  await ask()\n  go("/")\n}'), ['4 go'])
  assert.deepEqual(linesOf('const save = async () => {\n  const still = turn.begin()\n  await ask()\n  still(() => go("/"))\n}'), [])
  // Before waiting it's what the person just asked for.
  assert.deepEqual(linesOf('const save = async () => {\n  go("/")\n  await ask()\n}'), [])
  assert.deepEqual(linesOf('const save = () => {\n  void ask().then(() => go("/"))\n}'), ['3 go'])
  assert.deepEqual(linesOf('const save = () => {\n  const still = turn.begin()\n  void ask().then(() => still(() => go("/")))\n}'), [])
})

test('it is found inside other functions, also of other files', () => {
  assert.deepEqual(linesOf('const leave = () => go("/")\nconst save = async () => {\n  await ask()\n  leave()\n}'), ['5 leave'])
  assert.deepEqual(linesOf('import { leave } from "./leave.ts"\nconst save = async () => {\n  await ask()\n  leave()\n}', { 'leave.ts': "import { go } from './route.ts'\nconst out = () => go('/')\nexport const leave = () => out()" }), ['5 leave'])
  assert.deepEqual(linesOf('import { useLeave } from "./leave.ts"\nconst save = async () => {\n  const { leave } = useLeave()\n  await ask()\n  leave()\n}', { 'leave.ts': "import { go } from './route.ts'\nexport function useLeave() { const leave = () => go('/'); return { leave } }" }), ['6 leave'])
  // One that goes through a turn by itself is like any other.
  assert.deepEqual(linesOf('const leave = (still) => still(() => go("/"))\nconst save = async () => {\n  const still = turn.begin()\n  await ask()\n  leave(still)\n}'), [])
})

test('what a component was given to choose something counts too', () => {
  assert.deepEqual(linesOf('function Form({ onSaved }) {\n  const save = async () => {\n    await ask()\n    onSaved(1)\n  }\n}'), ['5 onSaved'])
  assert.deepEqual(linesOf('const goOn = async (starts) => {\n  await ask()\n  starts()\n}'), ['4 starts'])
  // Another request isn't a choice, and neither is reading again.
  assert.deepEqual(linesOf('const twice = async (request, onReload) => {\n  await request()\n  await request()\n  onReload()\n}'), [])
  assert.deepEqual(linesOf('const save = async () => {\n  await ask()\n  draft.write(1)\n}'), ['4 write'])
})

test('it is the same however it is written', () => {
  const after = (what: string, props = '{ onSaved }') => linesOf(`function Form(${props}) {\n  const save = async () => {\n    await ask()\n    ${what}\n  }\n}`)
  assert.deepEqual(after('props.onSaved(1)', 'props'), ['5 onSaved'])
  assert.deepEqual(linesOf('function Form(props) {\n  const { close } = props\n  const save = async () => {\n    await ask()\n    close()\n  }\n}'), ['6 close'])
  assert.deepEqual(after('location.assign("/")'), ['5 assign'])
  assert.deepEqual(linesOf('const save = async () => {\n  go(await ask())\n}'), ['3 go'])
  assert.deepEqual(linesOf('const watch = () => {\n  setInterval(() => go("/"), 1000)\n}'), ['3 go'])
  // Before waiting, or inside the turn, they are like any other.
  assert.deepEqual(linesOf('function Form(props) {\n  const { close } = props\n  const save = async () => {\n    close()\n    await ask()\n  }\n}'), [])
  assert.deepEqual(linesOf('const save = async () => {\n  const still = turn.begin()\n  const to = await ask()\n  still(() => location.assign(to))\n}'), [])
})

test('the cursor only moves for whoever did nothing meanwhile', () => {
  assert.deepEqual(linesOf('const save = async () => {\n  await ask()\n  field.current?.focus()\n}'), ['4 focus'])
  assert.deepEqual(linesOf('const save = async () => {\n  await ask()\n  requestAnimationFrame(() => form.current?.querySelector("input")?.focus())\n}'), ['4 focus'])
  assert.deepEqual(linesOf('const save = async () => {\n  const cursor = cursorAfter()\n  await ask()\n  cursor(() => field.current)\n}'), [])
  // Saying at once what is missing isn't an answer.
  assert.deepEqual(linesOf('const save = async () => {\n  if (!name) return field.current?.focus()\n  await ask()\n}'), [])
})

test('in a loop, the wait of the last time around counts', () => {
  assert.deepEqual(linesOf('const save = async () => {\n  for (const it of all) {\n    go(it)\n    await ask()\n  }\n}'), ['4 go'])
  assert.deepEqual(linesOf('const save = async () => {\n  for (const it of all) await ask(it)\n}\nconst leave = () => go("/")'), [])
})

test('the turn can be passed on, and whoever gets it has to use it', () => {
  assert.deepEqual(linesOf('const save = async () => {\n  const still = turn.begin()\n  await ask()\n  onSession(1, still)\n}'), [])
  assert.deepEqual(linesOf('export const goesIn = (session, still) => {\n  go("/")\n}'), ['3 go'])
  assert.deepEqual(linesOf('const starts = () => go("/")\nconst save = () => keeper.goOn(starts)'), ['3 starts'])
})

test('a turn that begins after waiting is no turn', () => {
  assert.deepEqual(linesOf('const save = async () => {\n  await ask()\n  const still = turn.begin()\n  still(() => go("/"))\n}'), ['4 the'])
})

test('a button that is made after waiting is still of whoever presses it', () => {
  assert.deepEqual(linesOf('const load = async () => {\n  await ask()\n  return <button onClick={() => go("/")} />\n}'), [])
})

/** All the code of the screens. */
function screens(): Files {
  const root = import.meta.dirname
  return Object.fromEntries(
    globSync('**/*.{ts,tsx}', { cwd: root })
      .filter((it) => !it.endsWith('.test.ts') && !it.startsWith('contract') && it !== 'route.ts' && it !== join('parts', 'turn.ts'))
      .map((it) => [it, readFileSync(join(root, it), 'utf8')]),
  )
}

test('no answer goes around the turn in the screens', () => {
  const files = screens()
  assert.ok(Object.keys(files).length > 50, 'it read almost nothing')
  assert.deepEqual(lateAnswers(files), [])
})

/** The requests that answer with a file, or with a code that gives access. They come from the contract, so a new one counts too. */
const ONLY_MINE = [...readFileSync(join(import.meta.dirname, 'contract', 'requests.ts'), 'utf8').matchAll(/^export const (\w+) = .*\n {2}(?:download\(|call<T\.(?:PrintedDocument|NewCode)>)/gm)].map(([, name]) => name!)

/** Where one of them isn't asked through `askMine`, which gives it only to whoever asked for it. */
export function handedOver(files: Files, only: readonly string[] = ONLY_MINE): string[] {
  return Object.entries(files).flatMap(([file, source]) =>
    read(file, source, files)
      .calls.filter(({ name, fn }) => only.includes(name) && ![...inPlace(fn)].some((it) => it.given === 'askMine'))
      .map(({ name, node }) => `${file}:${source.slice(0, node.start).split('\n').length} ${name}() is only of whoever asks for it, so it goes through askMine`),
  )
}

test('a file or a code is only asked for through askMine', () => {
  assert.deepEqual([...ONLY_MINE].sort(), ['exportSaft', 'invitePerson', 'offerRecovery', 'printDocument', 'printReceipt'])
  const linesOf = (source: string) => handedOver({ 'screen.tsx': source }).map((it) => it.replace(/^screen\.tsx:(\d+) (\w+).*/, '$1 $2'))
  assert.deepEqual(linesOf('const save = () =>\n  askOnce((entry) => requests.printDocument(entry))'), ['2 printDocument'])
  assert.deepEqual(linesOf('const save = () => ask((entry) => requests.exportSaft(entry))'), ['1 exportSaft'])
  assert.deepEqual(linesOf('const save = () => askMine((entry, signal) => requests.printDocument(entry, signal))'), [])
  assert.deepEqual(linesOf('const save = () => askMine((entry, signal) => {\n  watch(signal)\n  return requests.exportSaft(entry)\n})'), [])
  assert.deepEqual(linesOf('const save = () => person.askMine((entry) => requests.printReceipt(entry))'), [])
  assert.deepEqual(handedOver(screens()), [])
})
