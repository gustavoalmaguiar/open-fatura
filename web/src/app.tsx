// SPDX-License-Identifier: AGPL-3.0-or-later
import { CompanyGate } from './company/place.tsx'
import { Home } from './company/home.tsx'
import { CorrectScreen } from './correct/correct.tsx'
import { DocumentScreen } from './document/document.tsx'
import { DraftScreen } from './draft/draft.tsx'
import { Saying } from './parts/say.tsx'
import { TestNotice } from './parts/test-notice.tsx'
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
      return <DraftScreen key={route.id} id={route.id} step="write" isNew={route.isNew} wasLost={false} />
    case 'review':
      return <DraftScreen key={route.id} id={route.id} step="review" isNew={false} wasLost={route.wasLost} />
    case 'document':
      return <DocumentScreen key={route.id} id={route.id} />
    case 'correct':
      return <CorrectScreen key={route.id} id={route.id} why={route.why} />
    default:
      return null
  }
}
