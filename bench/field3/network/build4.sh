#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")"
here=$PWD
mkdir -p build
cd ../../cli-src
if ! test -e target/fast/native;then mkdir -p target/fast; bash build-fast.sh reference/pdn reference/deps target/fast;fi
out=$here/build
sed -e '/^#\[derive(Default)\]/,$d' -e '/storage(self.j.ack/i\            for row in \&batch {unsafe {receipt(i,row.id.as_ptr())}}' fuzz/cli.rs > "$out/stress.rs"
sed '/let ev = d.node.tick/i\    d.node.blocked = d.node.game.state == 8 \&\& d.j.count()==LIMIT;' "$here/bridge.rs" >> "$out/stress.rs"
cat "$here/extra.rs" >> "$out/stress.rs"
rustc --edition 2021 -O --crate-name pdn_link --crate-type lib src/lib.rs -o "$out/libpdn_link.rlib"
rustc --edition 2021 -O -A unused --crate-type staticlib "$out/stress.rs" --extern pdn_link="$out/libpdn_link.rlib" -o "$out/libstress.a"
p=device/drivers/native/native-peer-comms-driver.hpp
mkdir -p "$out/overlay/$(dirname "$p")"
sed '/generateUniqueMac(macAddress_);/a\        if(rebootSuffix)macAddress_[5]=rebootSuffix;' "side/$p" >"$out/overlay/$p"
g++ -O2 -DFIELD4 -I"$here" -I"$out/overlay" -DNATIVE_BUILD -std=c++17 -Ifuzz -Iside -Ireference/pdn/src -Ireference/pdn/src/pdn -Ireference/pdn/lib/{native-drivers,core,alleycat-server}/include -Ireference/deps/ArduinoJson/src -Ireference/deps/nanopb "$here/stress.cpp" $(find target/fast -name '*.o' ! -name cli-main.cpp.o) "$out/libstress.a" -pthread -ldl -Wl,--gc-sections -o "$out/stress"
