// SPDX-License-Identifier: AGPL-3.0-or-later
import { useSyncExternalStore } from 'react'
import { Button } from '../parts/button.tsx'
import { Copy } from '../parts/copy.tsx'
import { Title } from '../parts/title.tsx'
import { go } from '../route.ts'
import { t } from '../texts/index.ts'
import { Entrance } from './entrance.tsx'
import { keeperOf } from './keepers.ts'

/** They were removed from the company while they were here. Signing in again wouldn't work, and only a code would. */
export function Gone({ company }: { company: string }) {
  const keeper = keeperOf(company)
  const text = useSyncExternalStore(keeper.subscribe, () => (keeper.stuck?.why === 'gone' ? keeper.stuck.text : null))
  return (
    <Entrance>
      <Title>{t.companies.gone(keeper.name)}</Title>
      <p>{t.companies.goneText}</p>
      {text !== null && <Unsaved text={text} />}
      <p className="actions">
        <Button onClick={() => go({ at: 'companies' })}>{t.account.change}</Button>
        <Button onClick={() => go({ at: 'code', company })}>{t.common.haveCode}</Button>
      </p>
    </Entrance>
  )
}

/** There is no way back into the company, so what was written there is here to take. */
export function Unsaved({ text }: { text: string }) {
  return (
    <>
      <p>{t.companies.notSaved}</p>
      <p className="written">{text}</p>
      <p className="actions">
        <Copy text={text} />
      </p>
    </>
  )
}
