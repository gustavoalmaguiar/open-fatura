// SPDX-License-Identifier: AGPL-3.0-or-later
// The PDF of a document or of a receipt. Only the first one that is asked for is the original, so this never asks for it
// by itself, and never twice.
import { useState } from 'react'
import { usePlaceOf } from '../company/place.tsx'
import type { PrintedDocument } from '../contract/types.ts'
import type { AnyAnswer } from '../draft/saver.ts'
import { Button } from '../parts/button.tsx'
import { useAskBeforeLeaving } from '../parts/leaving.ts'
import { Notice, Refused, type Refusal } from '../parts/problem.tsx'
import { useMine } from '../session/mine.ts'
import { t } from '../texts/index.ts'
import { addressOfPdf, letGo, saveFile } from './pdf.ts'

type Got = { printed: PrintedDocument; address: string }

type Props = {
  /** Someone already asked for it, so the next one says that it's a copy. */
  isPrinted: boolean
  /** `setHeld`: it came, and it waits for the server to say that whoever asked is still here. */
  /** Something else comes first in the page. */
  isSecond?: boolean
  print: (setHeld: (isHeld: true) => void) => Promise<AnyAnswer<PrintedDocument>>
  onReload: () => void
}

export function Download({ isPrinted, isSecond = false, print, onReload }: Props) {
  const { canWrite, details } = usePlaceOf()
  const [isWorking, setWorking] = useState(false)
  /** To save it again. It goes away with whoever asked for it. */
  const [got, setGot] = useMine<Got>(({ address }) => letGo(address))
  const [refusal, setRefusal] = useState<Refusal | null>(null)
  const [isHeld, setHeld] = useState(false)
  const [isSure, setSure] = useState(canWrite)
  const text = t.document

  const isOriginalLeft = !isPrinted && got === null
  // It's being made, and there is only one.
  useAskBeforeLeaving(() => isWorking && isOriginalLeft)
  const download = async () => {
    if (isWorking) return
    setWorking(true)
    setRefusal(null)
    const answer = await print(setHeld)
    setWorking(false)
    setHeld(false)
    if (!answer.ok) {
      setRefusal(answer)
      // It may have been the original, even if it never got here.
      return onReload()
    }
    const address = addressOfPdf(answer.body)
    setGot({ printed: answer.body, address })
    saveFile(address, answer.body.file_name)
    onReload()
  }
  // The person who only reads usually isn't who gives it to the customer.
  const asksFirst = isOriginalLeft && !isSure
  return (
    <div className="download">
      {refusal &&
        (refusal.problem && refusal.problem.code !== 'internal_error' ? (
          <Refused {...refusal} />
        ) : (
          <Notice look="bad" isUrgent>
            <p>{text.lost}</p>
          </Notice>
        ))}
      {isHeld && (
        <Notice isUrgent>
          <p>{text.held}</p>
        </Notice>
      )}
      {got && (
        <p role="status">
          {got.printed.is_original ? text.gotOriginal(got.printed.file_name) : text.gotSecond(got.printed.file_name)}{' '}
          <a className="link" href={got.address} download={got.printed.file_name}>
            {text.again}
          </a>
        </p>
      )}
      {asksFirst && (
        <Notice>
          <p>{text.reader(details.training)}</p>
        </Notice>
      )}
      <p className="actions">
        <Button
          look={isOriginalLeft && !asksFirst && !isSecond ? 'main' : 'neutral'}
          working={isWorking && text.downloading}
          onClick={() => {
            setSure(true)
            void download()
          }}
        >
          {asksFirst ? text.readerSure : text.download}
        </Button>
      </p>
      <p className="soft">{isOriginalLeft ? text.original(details.training) : text.second}</p>
    </div>
  )
}
