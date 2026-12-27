#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")"
a=${PDN_RUST_ROOT:-../../cli-src}
p=$a/reference/pdn
w=$(mktemp -d ./work.XXXXXX)
trap 'rm -rf "$w"' EXIT
for h in esp_app_format esp_image_format esp_ota_ops esp_partition esp_system esp_task_wdt spi_flash_mmap; do touch "$w/$h.h"; done
g++ -std=c++17 -O1 -DNATIVE_BUILD -I"$w" -I"$p/lib/core/include" -I"$p/lib/esp32-drivers/include" cpp.cpp "$p/lib/core/src/device/firmware-update-manager.cpp" "$p/lib/core/src/utils/simple-timer.cpp" -o "$w/cpp"
rustc --edition 2021 --crate-type lib --crate-name pdn_link "$a/src/lib.rs" -o "$w/libpdn_link.rlib"
python3 extract.py "$a/board/src/main.rs" "$w"
cp rust.rs "$w"/
rustc --edition 2021 "$w"/rust.rs --extern pdn_link="$w/libpdn_link.rlib" -o "$w/rust"
python3 compare.py "$w"
