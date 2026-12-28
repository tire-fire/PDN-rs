#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")"
src=$(realpath "${PDN_SRC:-../../cli-src}")
ref="$src/reference/pdn"
deps="$src/reference/deps"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
objs="$src/target/original"
if ! test -f "$objs/native"; then
    objs="$work/objects"
    mkdir -p "$objs"
    bash "$src/build-native-cli.sh" "$ref" "$deps" "$objs"
fi
g++ -std=c++17 -O1 -ffunction-sections -fdata-sections -DNATIVE_BUILD -DPERF_BUILD \
  -I"$ref" -I"$ref/src/pdn" -I"$ref/src" -I"$ref"/lib/{native-drivers,core,alleycat-server}/include \
  -I"$deps/ArduinoJson/src" -I"$deps/nanopb" power.cpp \
  $(find "$objs" -name '*.o' ! -name 'cli-main.cpp.o') -pthread -Wl,--gc-sections -o "$work/cpp"
rustc -O --edition 2021 --crate-name pdn_link --crate-type lib "$src/src/lib.rs" -o "$work/libpdn_link.rlib"
rustc -O --edition 2021 power.rs --extern pdn_link="$work/libpdn_link.rlib" -o "$work/rust"
python3 compare.py "$work"
