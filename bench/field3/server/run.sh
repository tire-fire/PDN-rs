#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")"
r=$(realpath "${PDN_SRC:-../../cli-src}")
mkdir -p build
if [[ ! -f "$r/target/original/native" ]];then
  (cd "$r"; mkdir -p target/original; bash build-native-cli.sh reference/pdn reference/deps target/original)
fi
python3 prepare.py "$r"
ref="$r/reference/pdn"
deps="$r/reference/deps"
g++ -std=c++17 -DNATIVE_BUILD -DPERF_BUILD -ffunction-sections -fdata-sections -I"$r" -I"$ref" -I"$ref/src/pdn" -I"$ref/src" -I"$ref/lib/native-drivers/include" -I"$ref/lib/core/include" -I"$ref/lib/alleycat-server/include" -I"$deps/ArduinoJson/src" -I"$deps/nanopb" server.cpp $(find "$r/target/original" -name '*.o' ! -name cli-main.cpp.o) -pthread -Wl,--gc-sections -o build/cpp
rustc --edition 2021 --crate-name pdn_link --crate-type lib "$r/src/lib.rs" -o build/libpdn_link.rlib
rustc --edition 2021 server.rs --extern pdn_link=build/libpdn_link.rlib -o build/rust
python3 compare.py
