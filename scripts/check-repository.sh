#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# Checks the rules in AGENTS.md that a machine can check.
# Usage: scripts/check-repository.sh [commit-range]
# Without a range, it checks the whole history of HEAD.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"

range="${1:-HEAD}"
git rev-list "$range" -- >/dev/null
failed=0

report() {
  printf 'ERROR: %s\n' "$1" >&2
  printf '%s\n' "$2" | sed 's/^/  /' >&2
  failed=1
}

# Files that were committed and later deleted are still public, so look at history too.
names="$({ git ls-files; git log --format= --name-only "$range" --; } | sort -u)"
secret_files="$(grep -iE '(^|/)(\.env(\..*)?|id_(rsa|dsa|ecdsa|ed25519))$|\.(pem|key|p12|pfx|jks)$' <<<"$names" || true)"
[ -z "$secret_files" ] || report 'files that must never be committed' "$secret_files"

key_pattern='-----BEGIN [A-Z ]*PRIVATE KEY-----'
key_commits="$(git log --format='%h %s' -G"$key_pattern" "$range" --)"
[ -z "$key_commits" ] || report 'commits that add or remove a private key' "$key_commits"

# SAF-T files may only use the example NIF published by the AT.
while IFS= read -r file; do
  [ -n "$file" ] || continue
  other="$(LC_ALL=C grep -oE '<TaxRegistrationNumber>[^<]*' "$file" | LC_ALL=C grep -v '>599999993$' | sort -u || true)"
  [ -z "$other" ] || report "SAF-T file with a NIF other than 599999993: $file" "$other"
done <<<"$(git grep -lIF '<AuditFile' -- '*.xml' || true)"

unsigned="$(git log --no-merges --format='%h %(trailers:key=Signed-off-by,valueonly,separator=%x2C)' "$range" -- | awk 'NF < 2 {print $1}')"
[ -z "$unsigned" ] || report 'commits without Signed-off-by (use: git commit -s)' "$unsigned"

[ "$failed" -eq 0 ] && echo 'Repository rules: OK'
exit "$failed"
