// SPDX-License-Identifier: AGPL-3.0-or-later
import { defineConfig } from 'vite'

export default defineConfig({
  build: {
    // docs/contrato.md says why these.
    target: ['chrome111', 'edge111', 'firefox119', 'safari16.4'],
    // The server only lets files of its own be used, and never what is written inside another one.
    assetsInlineLimit: 0,
    modulePreload: { polyfill: false },
    // The licenses of what goes in the screens go with them.
    license: { fileName: 'licenses.txt' },
  },
})
