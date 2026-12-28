#!/usr/bin/env bash
set -euo pipefail
ref=$(realpath "$1")
deps=$(realpath "$2")
out=$(realpath "$3")
base=$(realpath "$(dirname "$0")")
cd "$ref"
export inc="-I. -Isrc/pdn -Isrc -Ilib/native-drivers/include -Ilib/core/include -Ilib/alleycat-server/include -I$deps/ArduinoJson/src -I$deps/nanopb"
export out
files=$(find lib/core/src lib/alleycat-server/src src/pdn lib/native-drivers/src -name '*.cpp' ! -name main.cpp)
printf '%s\n' $files "$deps"/nanopb/pb_{common,encode,decode}.c lib/alleycat-server/src/device_api.pb.c src/cli/cli-main.cpp | xargs -P5 -n1 bash -c '
f="$0"
obj="$out/$(basename "$f").o"
if [[ $f == *.cpp ]]; then cc="g++ -std=c++17";else cc=gcc; fi
$cc -O2 -DNATIVE_BUILD -ffunction-sections -fdata-sections $inc -c "$f" -o "$obj"
'
g++ -Wl,--gc-sections "$out"/*.o -pthread -o "$out/native"
