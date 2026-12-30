// SPDX-License-Identifier: AGPL-3.0-or-later
import { StrictMode } from 'react'
import { createRoot } from 'react-dom/client'
import { App } from './app.tsx'
import { askWhomToTalkTo } from './parts/contact.tsx'
import { listenToEchoes } from './parts/echo.ts'
import { focusWhatIsPressed, showWhatHasTheFocus } from './parts/browsers.ts'
import { watchFields } from './parts/focus.ts'
import { t } from './texts/index.ts'
import './styles/index.css'

document.documentElement.lang = t.language
listenToEchoes()
focusWhatIsPressed()
showWhatHasTheFocus()
watchFields()
void askWhomToTalkTo()

const root = document.getElementById('root')
if (root) {
  createRoot(root).render(
    <StrictMode>
      <App />
    </StrictMode>,
  )
}
