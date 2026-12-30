// SPDX-License-Identifier: AGPL-3.0-or-later
import { CompanyGate } from './company/place.tsx'
import { DataScreen } from './company/data.tsx'
import { KindScreen } from './company/data-kind.tsx'
import { NameScreen } from './company/data-name.tsx'
import { RegistrationScreen } from './company/data-registration.tsx'
import { Home } from './company/home.tsx'
import { CorrectScreen } from './correct/correct.tsx'
import { DocumentScreen } from './document/document.tsx'
import { DraftScreen } from './draft/draft.tsx'
import { Saying } from './parts/say.tsx'
import { TestNotice } from './parts/test-notice.tsx'
import { CancelReceiptScreen } from './receive/cancel-receipt.tsx'
import { SaftScreen } from './export/saft.tsx'
import { InviteScreen } from './people/invite.tsx'
import { PeopleScreen } from './people/people.tsx'
import { PersonScreen } from './people/person.tsx'
import { ReplaceScreen } from './replace/replace.tsx'
import { OutstandingScreen } from './receive/outstanding.tsx'
import { ReceiptScreen } from './receive/receipt.tsx'
import { ReceiveScreen } from './receive/receive.tsx'
import { useRoute } from './route.ts'
import { SessionGate } from './session/session.tsx'

export function App() {
  return (
    <>
      {/* Here, and in no screen, so that none can be without it, not even one that is still opening or that failed. */}
      <TestNotice />
      <SessionGate>
        <CompanyGate>
          <Inside />
        </CompanyGate>
      </SessionGate>
      <Saying />
    </>
  )
}

/** The screens of a company. */
function Inside() {
  const route = useRoute()
  switch (route.at) {
    case 'company':
      return <Home />
    case 'draft':
      return <DraftScreen key={route.id} id={route.id} step="write" isNew={route.isNew} wasLost={route.wasLost ?? false} />
    case 'review':
      return <DraftScreen key={route.id} id={route.id} step="review" isNew={false} wasLost={route.wasLost} />
    case 'document':
      return <DocumentScreen key={route.id} id={route.id} />
    case 'correct':
      return <CorrectScreen key={route.id} id={route.id} why={route.why} />
    case 'receive':
      return <ReceiveScreen key={route.id} id={route.id} of={route.of} wasLost={route.wasLost} />
    case 'receipt':
      return <ReceiptScreen key={route.id} id={route.id} />
    case 'cancel_receipt':
      return <CancelReceiptScreen key={route.id} id={route.id} why={route.why} />
    case 'outstanding':
      return <OutstandingScreen key={`${route.credited} ${route.customer}`} customer={route.customer} credited={route.credited} />
    case 'saft':
      return <SaftScreen />
    case 'people':
      return <PeopleScreen />
    case 'invite':
      return <InviteScreen />
    case 'company_data':
      if (route.part === 'name') return <NameScreen />
      if (route.part === 'kind') return <KindScreen />
      return route.part === 'registration' ? <RegistrationScreen key={route.line} line={route.line} /> : <DataScreen />
    case 'replace':
      return <ReplaceScreen key={route.invoice} {...route} />
    case 'person':
      return <PersonScreen key={route.id} id={route.id} />
    default:
      return null
  }
}
