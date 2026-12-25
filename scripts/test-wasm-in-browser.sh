#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# Runs motor/wasm/tests/browser.html in headless Chrome.
# Run scripts/build-wasm.sh first. Set CHROME to use another Chromium browser.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."

chrome="${CHROME:-}"
for candidate in google-chrome chromium '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome'; do
  [ -n "$chrome" ] || chrome="$(command -v "$candidate" || true)"
done
[ -n "$chrome" ] || { echo 'Chrome not found. Set CHROME.' >&2; exit 1; }

cp motor/wasm/tests/browser.html target/web/
profile="$(mktemp -d)"
python3 -I -u -m http.server 0 --bind 127.0.0.1 --directory target/web >"$profile/server.log" 2>&1 &
server=$!
trap 'kill "$server" 2>/dev/null || true; wait "$server" 2>/dev/null || true; rm -rf "$profile"' EXIT

port=''
for _ in $(seq 50); do
  port="$(sed -n 's/.* port \([0-9]*\) .*/\1/p' "$profile/server.log")"
  [ -z "$port" ] || break
  sleep 0.1
done
[ -n "$port" ] || { echo 'The local server did not start.' >&2; exit 1; }

page="$("$chrome" --headless=new --disable-gpu --no-first-run --user-data-dir="$profile/chrome" \
  --virtual-time-budget=10000 --dump-dom "http://127.0.0.1:$port/browser.html" 2>/dev/null)"
result="$(sed -n 's/.*<pre id="result">\(.*\)<\/pre>.*/\1/p' <<<"$page")"
echo "$("$chrome" --version 2>/dev/null): ${result:-no result}"
[ "$result" = PASSED ]
