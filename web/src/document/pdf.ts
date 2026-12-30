// SPDX-License-Identifier: AGPL-3.0-or-later
import type { PrintedDocument } from '../contract/types.ts'

/** The bytes of a PDF. `Uint8Array.fromBase64` is too new (docs/contrato.md). */
export function bytesOf(base64: string): Uint8Array<ArrayBuffer> {
  const text = atob(base64)
  const bytes = new Uint8Array(text.length)
  for (let i = 0; i < text.length; i += 1) bytes[i] = text.charCodeAt(i)
  return bytes
}

/** An address for the file, that only works in this page. */
export const addressOfPdf = ({ pdf }: PrintedDocument): string =>
  URL.createObjectURL(new Blob([bytesOf(pdf)], { type: 'application/pdf' }))

/** The browser reads the file after the press, and some take a while to begin. After that nothing here can open it. */
const TIME_TO_SAVE = 40_000
export const letGo = (address: string): void => void setTimeout(() => URL.revokeObjectURL(address), TIME_TO_SAVE)

export function saveFile(address: string, name: string): void {
  const link = document.createElement('a')
  link.href = address
  link.download = name
  link.click()
}
