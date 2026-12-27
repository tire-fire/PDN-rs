# Server boundary tests

Run `bash run.sh` from this directory with a Rust 2021 compiler, Python 3, Bash and GCC/G++. By default the sources are at `../../cli-src`. Set PDN_SRC to an absolute snapshot path to use a packaged copy. If several adapters run concurrently, first build the native objects once using the parent runner. The C++ target must use stock comms-rewrite rather than the optional PR control.

## Shared inputs and pass rule

Each row starts a fresh process with the same ordered list of responses, one per attempted transfer. Scripts in traces.csv use a numeric status followed by delay in milliseconds. Zero denotes a dropped transfer. The internal marker 299 represents a successful response carrying a truncated protobuf. The last item repeats until the app exits the state. Clocks advance in 10 ms steps with always-associated simulated Wi-Fi. Times are simulated state durations, not latency measurements.

The acceptance policy in compare.py asks for a successful current session for recoverable transient failures, rejection of invalid or late registration responses, and retention of unacknowledged matches when the service stays unavailable or the four application-level upload attempts have all returned explicit errors. A rejected registration ends at the PIN screen. A retained upload ends at sleep. Successful transfers must reach Welcome with a profile or clear the pending match. Each attempt checks the request route, and PUTs must preserve the expected complete JSON payload. A failed recovery objective does not imply lost data. We check the first terminal state, not a later background callback.

## Results

| Workload | C++ | Rust |
|---|---:|---:|
| PIN lookup | 9/14 | 13/14 |
| Single pending match | 15/16 | 14/16 |
| Combined | 24/30 | 27/30 |

Both pass 21 cases. C++ returns to PIN after a transient 429, 503 or two disconnects. Rust can retry those. C++ also accepts a valid 10.5-second reply during its failure page, after the 10-second fetch timer expired. A first attempt lasting 60 seconds followed by a good response recovers in the Rust session for both operations. C++ has already left the tested state. Rust misses repeated valid three-second PIN responses and nine-second upload responses because of shorter per-attempt limits. The C++ driver permits an additional transport retry per application request, allowing recovery after four disconnects. The Rust failure preserves the record. No case demonstrated deletion without an observed 2xx.

## Fidelity

C++ uses FetchUserState, PlayerApi, UploadMatchesState, MatchesApi, MatchManager and the existing native benchmark drivers. prepare.py takes the transport retry limit and endAttempt and completeFront methods directly from the included ESP32 driver. The adapter supplies callbacks instead of a TCP socket and treats 2xx as success as the real driver does. The mock storage starts with one serialized match. The driver-level 15-second timeout is longer than the tested C++ states, and fixture callbacks stop on exit.

Rust runs the production ClientQueue extracted at build time, Registration, Game upload retry logic and Journal with the existing test flash. Its network exchange future is simulated. The harness applies one-record completion and retry decisions following board/src/main.rs. It reopens the journal to verify the durable count. Neither side models TLS, Wi-Fi handoff, server-side deduplication, throughput, real clocks or hardware. The scripted service does not save records. The comparison concerns client behavior only.
