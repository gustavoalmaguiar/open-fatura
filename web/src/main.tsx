// SPDX-License-Identifier: AGPL-3.0-or-later
import { StrictMode } from 'react'
import { createRoot } from 'react-dom/client'
import { App } from './app.tsx'
import { listenToEchoes } from './parts/echo.ts'
import { t } from './texts/index.ts'
import './styles/index.css'

document.documentElement.lang = t.language
listenToEchoes()

const root = document.getElementById('root')
if (root) {
  createRoot(root).render(
    <StrictMode>
      <App />
    </StrictMode>,
  )
}
