#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# Builds the engine for the browser into target/web/ and fails if it gets too big.
# Needs: cargo install wasm-bindgen-cli --version 0.2.131 --locked
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."

limit=300000 # bytes, compressed with gzip
# Keeps the folders of whoever builds it, and their user name, out of the file. It isn't in
# Cargo.toml because CodeQL reads that file with an older Cargo, which refuses the option.
export CARGO_PROFILE_RELEASE_TRIM_PATHS=all
cargo build --locked --release --target wasm32-unknown-unknown -p open-fatura-motor-wasm
wasm-bindgen --target web --remove-name-section --remove-producers-section \
  --out-dir target/web --out-name motor \
  target/wasm32-unknown-unknown/release/open_fatura_motor_wasm.wasm

size=0
for file in target/web/motor_bg.wasm target/web/motor.js; do
  raw="$(wc -c <"$file" | tr -d ' ')"
  gz="$(gzip -9 -c "$file" | wc -c | tr -d ' ')"
  echo "$file: $raw bytes, $gz compressed"
  size=$((size + gz))
done
echo "Total: $size bytes compressed (limit $limit)"
[ "$size" -le "$limit" ]

for folder in "$HOME" "$PWD"; do
  if grep -aqF "$folder/" target/web/motor_bg.wasm; then
    echo 'motor_bg.wasm contains local paths.' >&2
    exit 1
  fi
done
