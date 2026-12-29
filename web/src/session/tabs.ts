// SPDX-License-Identifier: AGPL-3.0-or-later
// The tabs of a browser share the session, and two of them can be side by side. Whoever signs in or out in one tells
// the others to look again. It says nothing else, and nothing stays anywhere. The server is still who knows.
const channel = 'BroadcastChannel' in globalThis ? new BroadcastChannel('open-fatura:session') : null

export const tellTabs = (): void => channel?.postMessage('look')

/** Calls it when the session may have changed: another tab says so, or the person came back to this one. */
export function onMaybeChanged(look: () => void): () => void {
  const lookIfSeen = () => {
    if (document.visibilityState === 'visible') look()
  }
  document.addEventListener('visibilitychange', lookIfSeen)
  addEventListener('focus', look)
  channel?.addEventListener('message', look)
  return () => {
    document.removeEventListener('visibilitychange', lookIfSeen)
    removeEventListener('focus', look)
    channel?.removeEventListener('message', look)
  }
}
