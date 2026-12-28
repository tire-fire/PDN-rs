# PDN in Rust

A Rust implementation of Portable Data Node gameplay, discovery, match storage and ESP32-S3 integration. This is a working prototype. Validate the firmware on a physical bench before using it at an event.

Run the host CLI with `cargo run --locked --release --bin pdn-cli`. Type `help` for the commands. The host crate uses Rust 2021 with no external dependencies.

The separate `board` crate requires the Xtensa Rust toolchain, ESP32-S3 linker and Rust sources for build-std. From that directory run `cargo build --release --locked`. Network credentials and the CA certificate must be supplied outside the repository when using online mode.

For release builds, set `SOURCE_DATE_EPOCH` to the release timestamp in UTC seconds. Use a strictly increasing timestamp for each update. The board writes an ESP-IDF-compatible date and time into the application descriptor. The receiver checks that the candidate is newer before erasing the inactive slot. The existing image pin and signature checks still apply.

## Responsibilities

- `src/shared` owns serial framing, button debounce, discovery, radio transport, scheduling, the flash journal and firmware updates.
- `src/api` owns HTTP parsing, server requests, crash reports and wire codecs.
- `src/app` owns PDN gameplay, PIN entry, UI, upload policy and conversion between server, match and storage formats.
- `board/src` owns the ESP32-S3 drivers and main loop that connects these modules.
- `src/lib.rs` keeps existing public imports available to the board, CLI and tests.

Run `bash bench/check-layers.sh` to compile shared and API modules independently without the standard library, then compile the application against both without the compatibility exports. These are Rust modules within one host crate. The ESP32-S3 build remains a separate crate.

## Protocol changes

New peers advertise draw receipt support in the high bit of the unused boost field of match ID and ID acknowledgment packets. Command 11 acknowledges a result for a specific match and opponent. The packet width stays unchanged. Legacy peers lack that guarantee. A sustained network partition can still require server reconciliation.

Based on Alleycat Asset Acquisitions PDN firmware, comms-rewrite at 4f33f50c6860f208dd2b77ea6cc5111749b1a08a. See LICENSE for AGPL terms.

## Regression suite

Run `cargo test --locked --release` for Rust unit and integration tests. Run `bash bench/run.sh` on Linux with Bash, Python 3, Rust 1.85 and GCC/G++ with C++17 for the cross-language campaign. Use a path without spaces. The bench links the Rust crate and board sources directly. The vendored C++ subset under bench/cli-src/reference is the locally patched comparison fixture, derived from the revision above.

The suite regenerates 400 seeded cases and 88 stress cases for four layouts, plus 90 component cases. Eight extra one-way outage cases run in each layout. The runner fails on new regressions. The 13 known C++ component failures are listed individually in bench/known-failures.csv. Check the generated results.csv files for the actual outcomes and the network directories for gzip traces. A host pass does not prove board behavior.
