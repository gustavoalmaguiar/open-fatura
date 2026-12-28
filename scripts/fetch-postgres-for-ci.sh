#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# Downloads Postgres 18.7 for Ubuntu 24.04 (amd64) from the PostgreSQL project, checks it by hash
# and unpacks it into a folder, without installing it. The tests start their own servers.
#
# Usage: scripts/fetch-postgres-for-ci.sh <folder>
set -euo pipefail
source "$(dirname "${BASH_SOURCE[0]}")/download.sh"
folder="$1"
mkdir -p "$folder"

fetch() {
  local expected="$1" file="$2"
  # This server also keeps the old versions, so the addresses don't stop working.
  download "the PostgreSQL project" \
    "https://apt-archive.postgresql.org/pub/repos/apt/pool/main/p/postgresql-18/$file" "$folder/package.deb" 120
  echo "$expected  $folder/package.deb" | sha256sum --check --quiet
  dpkg-deb --extract "$folder/package.deb" "$folder"
  rm "$folder/package.deb"
}

fetch 2cb84cff0a725659c598993990a27227cea22ab69219efaad9600bb01ef54ed3 \
  postgresql-18_18.7-1.pgdg24.04+5_amd64.deb
fetch 15d01aed36b9faf84765e113cc658e24aa5b8ec47ec7d012b49d0564f1993679 \
  postgresql-client-18_18.7-1.pgdg24.04+5_amd64.deb

"$folder/usr/lib/postgresql/18/bin/postgres" --version
