// SPDX-License-Identifier: AGPL-3.0-or-later
// An address where the postal code never goes on in the next line. No style alone stops a line from ending at a hyphen, and another
// character in its place would go with whoever copies it.
export function WithPostalCode({ text }: { text: string }) {
  return text.split(/(\b\d{4}-\d{3}\b)/).map((it, i) => (i % 2 === 1 ? <span key={i} className="postal-code">{it}</span> : it))
}
