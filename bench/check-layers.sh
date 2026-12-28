#!/usr/bin/env bash
# Each reusable module must compile in isolation without the application or HAL.
set -euo pipefail
cd "$(dirname "$0")/../src"
out=$(mktemp -d)
trap 'rm -rf "$out"' EXIT
for layer in shared api; do
  printf '#![no_std]\n#![forbid(unsafe_code)]\npub mod %s;\n' "$layer" |
    rustc --edition 2021 --crate-type lib --emit metadata -A dead_code -o "$out/layer.rmeta" -
done
# Check the app without the public compatibility exports in lib.rs.
printf '#![no_std]\n#![forbid(unsafe_code)]\npub mod shared; pub mod api; pub mod app;\n' |
  rustc --edition 2021 --crate-type lib --emit metadata -o "$out/layer.rmeta" -
