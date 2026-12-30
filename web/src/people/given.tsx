// SPDX-License-Identifier: AGPL-3.0-or-later
// A code that was just made. It's shown only here and only once, and whoever has it gets in instead of the person that it's for. So it's
// never in the address, never saved in the browser, and never in a message that says that something failed.
import { usePlaceOf } from '../company/place.tsx'
import type { NewCode, Role } from '../contract/types.ts'
import { dayOf } from '../days.ts'
import { Button } from '../parts/button.tsx'
import { Copy } from '../parts/copy.tsx'
import { useAskBeforeLeaving } from '../parts/leaving.ts'
import { Notice } from '../parts/problem.tsx'
import { Title } from '../parts/title.tsx'
import { addressOf } from '../route.ts'
import { t } from '../texts/index.ts'

export type Given = { code: NewCode; name: string; for: Role | 'recovery' }

/** `inviter`: the name of whoever is inviting, as the person who gets this knows them. */
export function GivenCode({ given, inviter, onDone }: { given: Given; inviter: string; onDone: () => void }) {
  const { company, details } = usePlaceOf()
  const { code, name, for: use } = given
  const isRecovery = use === 'recovery'
  useAskBeforeLeaving(() => true)
  const text = t.given
  const address = location.origin + addressOf({ at: 'code', company })
  const until = t.moment(dayOf(code.ends_at, details.time_zone), t.hour(code.ends_at, details.time_zone))
  const letter = (isRecovery ? text.recovery : text.letter)({
    inviter,
    company: details.name,
    address,
    everyCompany: location.origin + addressOf({ at: 'sign_in' }),
    code: code.code,
    until,
    isReader: use === 'reader',
    isTraining: details.training,
  })
  return (
    <main className="page narrow">
      <Title>{isRecovery ? text.recoveryTitle(name) : text.title(name)}</Title>
      <Notice title={text.onlyNow}>
        <p>{text.onlyFor}</p>
      </Notice>
      <dl className="given">
        <dt>{text.code}</dt>
        <dd>
          <code>{code.code}</code> <Copy text={code.code} look="link" what={text.code} />
        </dd>
        <dt>{text.address}</dt>
        <dd>
          <span>{address}</span> <Copy text={address} look="link" what={text.address} />
        </dd>
        <dt>{text.works}</dt>
        <dd>{text.until(until)}</dd>
      </dl>
      <section className="invite" aria-labelledby="letter">
        <h2 id="letter">{text.toSend}</h2>
        <p>{text.toSendText}</p>
        <p className="panel letter">{letter}</p>
        <p className="actions">
          <Copy text={letter} what={text.toSend} />
        </p>
      </section>
      <p className="actions">
        <Button look="main" onClick={onDone}>
          {text.done}
        </Button>
      </p>
      <p className="soft">{isRecovery ? text.recoveryWrongPerson : text.wrongPerson}</p>
    </main>
  )
}
