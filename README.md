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

### Selecting the ring protocol

The board defaults to the cable roster and numbered proposals used by
[comms-rewrite at 2b61a7d](https://github.com/alleycatassetacquisitions/pdn/commit/2b61a7d0b8e7c1494990533e96c4f177900efbb7).
For rings with the original 4f33f50 firmware build the board with
`--features legacy-roster`. Use one protocol throughout a ring. There is no
automatic negotiation between the two C++ generations. Host nodes default to
the original protocol for the existing mixed simulations. Call
`use_cable_roster()` before handling frames and transmit both `jack_frames()`
outputs separately to exercise the current protocol.

## Regression suite

Run `cargo test --locked --release` for Rust unit and integration tests. Run `bash bench/run.sh` on Linux with Bash, Python 3, Rust 1.85 and GCC/G++ with C++17 for the cross-language campaign. Use a path without spaces. The bench links the Rust crate and board sources directly. The vendored C++ subset under bench/cli-src/reference is the locally patched comparison fixture, derived from the revision above.

The suite regenerates 400 seeded cases and 88 stress cases for four layouts, plus 90 component cases. Eight extra one-way outage cases run in each layout. The runner fails on new regressions. The 13 known C++ component failures are listed individually in bench/known-failures.csv. Check the generated results.csv files for the actual outcomes and the network directories for gzip traces. A host pass does not prove board behavior.

## Pull request checks

Every pull request runs the locked release tests, native CLI build, Rust 1.85.0 formatting and Clippy, all 578 scenarios and the additional 32 outage runs. The simulator compares the known C++ failures against the checked-in list. Two separate ESP32-S3 jobs run Clippy and link the default and all-features release configurations. The toolchain installer verifies the SHA-256 of each archive. Builds use no deployment credentials.

For Rust, run `cargo fmt --all --check`, `cargo fmt --manifest-path board/Cargo.toml --all --check`, `git ls-files -z 'bench/*.rs' | xargs -0 -r rustfmt --edition 2021 --check` and `cargo clippy --locked --all-targets -- -D warnings`. Run board Clippy from the board directory with the Xtensa toolchain.

For C++, run `bash bench/run.sh` before `bash scripts/check-cpp.sh origin/main` with Clang 18. This uses the original PDN diff checker, formatting and tidy rules. The checker compares all maintained C++ files with the PR base and excludes the vendored reference tree under bench/cli-src/reference. The native compile database covers the simulator translation units. Header-only files without a matching translation unit receive the original checker's format and source checks.

## Provisioning and recovery

See [the trust model](THREAT_MODEL.md) before building for an event. Online builds need
`PDN_BASE_URL` (HTTPS), `PDN_CA_DER` (file path), `PDN_LEAF_SHA256` (exact leaf DER digest),
`PDN_SSID` and `PDN_PASSWORD`. PR builds omit them. The receiver also requires
`PDN_UPDATE_ELF`, `PDN_UPDATE_LENGTH`, `PDN_UPDATE_SHA256` and `PDN_SIGNING_KEY_DIGEST`.
Digests use 64 hexadecimal characters.

Without an OTA metadata partition, a standalone bench disables firmware reception.
Boot storage initialization failure or an indeterminate OTA state displays a storage warning. Check
the partition table and boot metadata before restarting. A genuine pending trial
keeps watchdog rollback enabled until confirmation.

In a Rust shootout, equal effective times use the same winner as two silent players
(the higher sorted MAC). The head aborts a missing result after 20 seconds. Members time out after 25 seconds without progression.
Ordinary duel ties keep their previous behavior.

### Upgrading an original eight MiB PDN

The exact six-entry C++ partition table, the previous seven-entry Rust table
and the eight-entry table in `board/partitions.csv` share the same OTA slots.
The app can use the reserved tail without rewriting the partition table. The
96 KiB journal starts at 0x7E1000. The 28 KiB auxiliary area at 0x7F9000 holds
512 migration receipts and two rotating sectors of diagnostic records. Confirm
the tail is available before an app-only deployment. Other layouts need an
explicit valid pdnlog partition for online play and do not get this fallback.

The board reads the original unencrypted NVS `matches` namespace without
writing to it. Online builds replay the original JSON with its existing match
and player IDs during startup, PIN entry and sleep. A successful HTTP 2xx
response commits a receipt keyed by the match ID and content checksum.
Interrupted acknowledgments can repeat a PUT. The server must deduplicate by
match ID. Rolling back to C++ also exposes its original queue again. Preserve
NVS and inspect serial diagnostics if a source record fails validation.
Session scores and reaction statistics start together at registration. The
journal still retains outstanding Rust matches for the original owner.

Send `CRASHLOG` followed by a newline over USB Serial/JTAG to inspect the
last ten numbered reset reports and their delivery status. Reports survive
reboots. Online builds retry pending reports when the radio is available
during PIN entry or sleep.

Before deployment use spare boards to check an app-only upgrade with pending
matches, reset between PUT and acknowledgment, compare IDs on the server,
and verify USB output after two offline faults. Test three- and four-device
rings with a C++ member and a C++ head separately, including a cable pull.
The host tests cover the current wire format with Rust nodes. The mixed
campaign uses the older patched C++ fixture.

## Display artwork and framebuffer checks

The board includes `src/app/ui/art.bin` directly. The pack contains SSD1306 page
images for four allegiances, the match card, five symbols and the inverted text
glyphs used for live statistics. The display uses the same allegiance byte as the
local player profile. Unregistered devices use Alleycat. Artwork stays in flash
and drawing uses the existing 1,024-byte frame buffer.

For the host comparison, check out [U8g2](https://github.com/olikraus/u8g2)
at `414efcdb7a908667ea461c9e3a3a31da14fc4ea5`, the revision in the reference
firmware's `src/idf_component.yml`. With GCC, G++, Python 3 and Rust installed, run

```sh
python3 bench/artwork/reference.py /path/to/u8g2
```

The script compiles display operations from the vendored C++ states and driver
against a U8g2 RAM buffer, checks the binary pack, then runs the Rust comparison.
Pass `--update` to regenerate only the pack. Run the check again after updating.
Normal Rust builds and tests require no U8g2 checkout.

The comparison covers 228 full logical frames, including PIN entry, role
selection, demo, failure and welcome screens, shootout prompts and names,
startup, sleep, wake, idle, supporter feedback, countdown, draw, results
and FDN submission and acceptance. Separate timed tests cover loading
motion, wake pulses, transmit light and symbol acceptance. Random loading
patterns, physical orientation and transfer timing need hardware checks.

The reference uses TenFatGuys, TenThinnerGuys and TwelveDings by Geoff,
Open Iconic by Waybury and GNU Unifont by Roman Czyborra, Paul Hardy and
contributors under the [SIL Open Font License](bench/artwork/FONT-LICENSE).
