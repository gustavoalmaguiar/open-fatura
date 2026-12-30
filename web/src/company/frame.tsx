// SPDX-License-Identifier: AGPL-3.0-or-later
// What stands around every screen of a company: which one it is, that nothing here is real, and who is here.
import type { ReactNode } from 'react'
import { Link } from '../parts/link.tsx'
import { Menu } from '../parts/menu.tsx'
import { InCompany } from '../parts/title.tsx'
import { addressOf, go } from '../route.ts'
import { useIsOnlyHere } from '../session/companies.tsx'
import { useLeaving } from '../session/leaving.tsx'
import { t } from '../texts/index.ts'
import { usePlaceOf } from './place.tsx'

/** AGPL-3.0, section 13: whoever uses a modified version through a network can get its source. */
const SOURCE = 'https://github.com/gustavoalmaguiar/open-fatura'

export function Frame({ children }: { children: ReactNode }) {
  const { company, details, login, role, signOut } = usePlaceOf()
  const { leave, notice } = useLeaving(signOut)
  const { isOnlyHere, lookAgain } = useIsOnlyHere(company)
  return (
    <>
      <header className="top">
        <div>
          <Link className="company" to={addressOf({ at: 'company', company })}>
            {details.name}{' '}
            {details.training && <span className="test-word">{t.test.word}</span>}
          </Link>
          <Menu
            className="account"
            label={t.account.label(login)}
            onOpen={lookAgain}
            actions={[
              { label: t.data.title, run: () => go({ at: 'company_data', company, part: null }) },
              ...(role === 'admin' ? [{ label: t.people.title, run: () => go({ at: 'people', company }) }] : []),
              { label: t.account.change, run: () => go({ at: 'companies' }) },
              { label: t.account.source, href: SOURCE },
              { label: isOnlyHere ? t.common.signOut : t.account.signOutHere, run: leave },
            ]}
          >
            {login}
          </Menu>
        </div>
      </header>
      {notice && <div className="page narrow">{notice}</div>}
      <InCompany value={details.name}>{children}</InCompany>
    </>
  )
}
