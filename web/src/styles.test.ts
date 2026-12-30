// SPDX-License-Identifier: AGPL-3.0-or-later
import assert from 'node:assert/strict'
import { globSync, readFileSync } from 'node:fs'
import { join } from 'node:path'
import { test } from 'node:test'

/** Where something says how big the letters are, or in which width the page changes, in pixels. */
export function inPixels(file: string, text: string): string[] {
  const code = text.replace(/\/\*[\s\S]*?\*\//g, (it) => it.replace(/[^\n]/g, ' '))
  const rules = [
    // In a style, also when it's all in one line.
    /(?:^|[{;"'\s])(?:font|font-size|line-height)\s*:[^;}"']*?\dpx/gm,
    /@(?:media|container)[^{]*?\dpx/g,
    // From the code, and in a drawing with text.
    /\b(?:fontSize|lineHeight|font)\s*[:=]\s*\{?\s*["'`]?[^,;}\n]*?\dpx/g,
    /\b(?:fontSize|lineHeight)\s*[:=]\s*\{?\s*["'`]?\d+(?:\.\d+)?["'`]?\s*[,;}\s/>]/g,
    /\bfont-size\s*=\s*["'][^"']*\d/g,
    /setProperty\(\s*["'](?:font|font-size|line-height)["'][^)]*\dpx/g,
  ]
  return [...new Set(rules.flatMap((rule) => [...code.matchAll(rule)].map((it) => `${file}:${code.slice(0, it.index).split('\n').length + (it[0].startsWith('\n') ? 1 : 0)}`)))]
}

test('letters have the size that each person chose in the browser, so nothing says it in pixels', () => {
  const folder = join(import.meta.dirname, '..')
  const files = globSync(['src/**/*.{css,ts,tsx,svg}', 'public/**/*.{css,svg,html}', 'index.html'], { cwd: folder }).filter((it) => !it.endsWith('.test.ts'))
  assert.ok(files.some((it) => it.endsWith('invoice.css')) && files.includes('index.html'))
  assert.deepEqual(files.flatMap((it) => inPixels(it, readFileSync(join(folder, it), 'utf8'))), [])
})

test('it sees them wherever they are written', () => {
  const found = [
    'a { font-size: 14px }', '.a{color:red;font:600 14px/20px Inter}', 'p {\n  line-height: 20px;\n}', '@media (max-width: 640px) {', '@container (min-width: 20rem) and (max-width: 680px) {',
    '<text font-size="12">', '<text fontSize="12">', '<text fontSize={12}/>', '<p style="font-size: 12px">', 'style={{ fontSize: 14 }}', "style={{ fontSize: '14px' }}", "it.style.fontSize = '14px'", "it.style.setProperty('font-size', '14px')",
  ]
  for (const it of found) assert.equal(inPixels('a', it).length, 1, it)
  const right = ['a { font-size: 0.875rem; padding: 14px }', '/* font-size: 14px */', '@media (min-width: 40rem) { a { margin: 4px } }', 'const lineHeight = Number.parseFloat(it)', 'a { font: inherit; border: 1px solid }']
  for (const it of right) assert.deepEqual(inPixels('a', it), [], it)
})
