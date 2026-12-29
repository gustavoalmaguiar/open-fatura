// SPDX-License-Identifier: AGPL-3.0-or-later
// The changes that a person makes to the lines. Each one gives a new content, so that going back is easy.
import type { Product, VatCategory } from '../contract/types.ts'
import { withCents } from '../numbers.ts'
import { newKey, type Line, type Written } from './content.ts'

export const changeLine = (written: Written, key: string, change: Partial<Line>): Written => ({
  ...written,
  lines: written.lines.map((it) => (it.key === key ? { ...it, ...change } : it)),
})

export const addLines = (written: Written, lines: readonly Line[]): Written => ({
  ...written,
  lines: [...written.lines, ...lines],
})

export const removeLine = (written: Written, key: string): Written => ({
  ...written,
  lines: written.lines.filter((it) => it.key !== key),
})

export function doubleLine(written: Written, key: string): Written {
  const lines = written.lines.flatMap((it) => (it.key === key ? [it, { ...it, key: newKey() }] : [it]))
  return { ...written, lines }
}

/** One place up (`-1`) or down (`1`). */
export function moveLine(written: Written, key: string, step: -1 | 1): Written {
  const from = written.lines.findIndex((it) => it.key === key)
  const to = from + step
  if (from < 0 || to < 0 || to >= written.lines.length) return written
  const lines = [...written.lines]
  lines.splice(to, 0, ...lines.splice(from, 1))
  return { ...written, lines }
}

/** With no VAT chosen, because the program doesn't know the one of a service that this customer never had. */
export const emptyLine = (product: Pick<Product, 'id' | 'description' | 'unit'>, tax_region: string): Line => ({
  key: newKey(),
  product: { id: product.id, description: product.description, unit: product.unit },
  description: product.description,
  quantity: '',
  price: '',
  discount_percent: '0',
  tax_region,
  vat_category: null,
  vat_percent: null,
  exemption_code: null,
  tax_point_date: null,
})

/** The value of a rate in a list: `PT NOR 23`. */
export const vatValue = (line: Pick<Line, 'tax_region' | 'vat_category' | 'vat_percent'>): string | null =>
  line.vat_category === null || line.vat_percent === null
    ? null
    : `${line.tax_region} ${line.vat_category} ${withCents(line.vat_percent, 0)}`

export function vatFrom(value: string): Pick<Line, 'tax_region' | 'vat_category' | 'vat_percent'> {
  const [tax_region = '', category, vat_percent = ''] = value.split(' ')
  return { tax_region, vat_category: category as VatCategory, vat_percent }
}

export const hasNoVat = (line: Line): boolean => line.vat_category === 'ISE' || line.vat_category === 'NS'
