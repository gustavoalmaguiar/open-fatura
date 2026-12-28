#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# Downloads the official AT files used by the tests into .cache/at/ and checks
# them by hash. They stay out of Git because the AT's answer was to use a link to its
# site (docs/duvidas-at.md, 6.5).
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."
source scripts/download.sh
mkdir -p .cache/at

sha256() { if command -v sha256sum >/dev/null; then sha256sum "$1"; else shasum -a 256 "$1"; fi | cut -d' ' -f1; }

fetch() {
  local name="$1" expected="$2" url="$3" file=".cache/at/$1"
  if [ -f "$file" ] && [ "$(sha256 "$file")" = "$expected" ]; then
    echo "$name: already here"
    return
  fi
  download "the AT" "$url" "$file.part" 60
  local actual
  actual="$(sha256 "$file.part")"
  if [ "$actual" != "$expected" ]; then
    rm -f "$file.part"
    echo "$name: the hash changed. Expected $expected, got $actual. Read the new file before updating this script." >&2
    return 1
  fi
  mv "$file.part" "$file"
  echo "$name: downloaded"
}

fetch saft-demo.xml 87682e231428790f3e4133d9fafbba77524b97581bd10b76353a28ebc40387b6 \
  https://info.portaldasfinancas.gov.pt/apps/saft-pt01/local/saft_idemo599999999.xml
# The public half of the example key pair that signed the demo file.
fetch public-key.txt da393954e5d91064ec7e958a16459f9415afdace5aa23fdd0658c69700b32d3d \
  https://info.portaldasfinancas.gov.pt/pt/apoio_ao_contribuinte/Negocios/Faturacao/Regras_mecanismos_comunicacao/Certificacao_programas/Certificacao_software_faturacao/Documents/Chave_Publica.txt
fetch saft-schema.xsd 292c0ab4611e3f5a0cdf2abb4e62d9bd41254dc2e76a1fae4d35a8b132d79350 \
  https://info.portaldasfinancas.gov.pt/apps/saft-pt04/saftpt1.04_01.xsd
