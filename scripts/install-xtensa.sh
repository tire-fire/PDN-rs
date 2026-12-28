#!/usr/bin/env bash
# Install the same ESP Rust, rust-src and linker used by the tested board builds.
set -euo pipefail
prefix=${RUNNER_TEMP:?}/pdn-esp
mkdir -p "$prefix"
cd "$prefix"
download() {
  curl --fail --location --silent --show-error --retry 3 "$1" -o "$2"
  echo "$3  $2" | sha256sum --check -
  tar -xJf "$2"
}
release=https://github.com/esp-rs/rust-build/releases/download/v1.100.0.0
download "$release/rust-1.100.0.0-x86_64-unknown-linux-gnu.tar.xz" rust.tar.xz 5a9fad3e2f842dd72719e47e38d58d76dfb8e26074c641083e02d7f66a340a0c
download "$release/rust-src-1.100.0.0.tar.xz" src.tar.xz bec4a2e7d914c237391f9dda1f530975d92fda6fb15b3c7ccc3053cb116f9d4e
download https://github.com/espressif/crosstool-NG/releases/download/esp-14.2.0_20251107/xtensa-esp-elf-14.2.0_20251107-x86_64-linux-gnu.tar.xz gcc.tar.xz b0065b3b28d2b5d3bf4868f2fda6bc95d6081025583d1c17b286884bead0305d
bash rust-nightly-x86_64-unknown-linux-gnu/install.sh --prefix="$prefix/toolchain" --disable-ldconfig --without=rust-docs,rust-docs-json
bash rust-src-nightly/install.sh --prefix="$prefix/toolchain" --disable-ldconfig
printf '%s\n' "$prefix/toolchain/bin" "$prefix/xtensa-esp-elf/bin" >> "$GITHUB_PATH"
