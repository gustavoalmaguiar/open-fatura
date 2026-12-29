// SPDX-License-Identifier: AGPL-3.0-or-later
import { useState } from 'react'
import { t } from '../texts/index.ts'
import { Button } from './button.tsx'

/** Without HTTPS no browser lets a page copy, so there is no button. The text is next to it, to be selected. */
export function Copy({ text, look }: { text: string; look?: 'link' }) {
  const [isCopied, setCopied] = useState(false)
  if (!navigator.clipboard) return null
  const copy = () => navigator.clipboard.writeText(text).then(() => setCopied(true), () => setCopied(false))
  return (
    <Button look={look} onClick={() => void copy()}>
      {isCopied ? t.common.copied : t.common.copy}
    </Button>
  )
}
