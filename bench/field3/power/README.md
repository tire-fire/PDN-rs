# Match queue interruption and recovery

Run `bash run.sh` here with Python 3, Bash, GCC/G++ and Rust 1.85 or later. The default source directory is `../../cli-src`. Set `PDN_SRC` to an alternate snapshot containing Rust src, reference/pdn and reference/deps. The runner links existing native objects if present or builds temporary objects from that snapshot. It writes results.csv. A failed behavioral check is a result in that file. Tool failures stop the run.

## Results

| Campaign | Stock C++ | Rust |
|---|---:|---:|
| Reboot during append or acknowledged cleanup, including normal return controls | 22/22 | 22/22 |
| Cut and deliberately resubmit the same match UUID on restart | 3/6 | 6/6 |
| Storage explicitly returns a write error before reboot | 4/8 | 8/8 |
| Total | 29/36 | 36/36 |

The seven C++ failures exercise two distinct behaviors.

- After a committed append, explicitly submitting the same UUID after reboot creates a second entry in C++. Rust checks the queued IDs in src/journal.rs at append. This is a storage idempotence requirement. The harness supplies the second request. It does not establish that deployed firmware automatically retries an already committed match.
- If the payload is saved but writing the count returns zero, MatchManager::updateStoredMatchCount logs the error and returns void. MatchManager::finalizeMatch still reports success and clears the active match. The queue lacks the new record after reboot and a later save reuses its index. See reference/pdn/src/pdn/game/match-manager.cpp lines 240–244 and 366–372. The Rust append returns an I/O error on a failed commit marker. Earlier committed records survived on both sides. Error signaling alone does not guarantee that the caller will replay the new match.

## What the simulator exercises

compare.py drives the same ordered, deterministic operations for both programs and checks both complete JSON exports against an independent oracle. Each record includes its UUID, both player identities, both reaction times and the winner. The initial queue has 0, 1, 16 or 254 appends. The cleanup cases start with 1 or 16 already accepted by the simulated server. After each interruption the harness discards runtime state, rebuilds from retained storage, inspects the queue, optionally resubmits the interrupted UUID, adds an unrelated match and reconstructs the queue again. If the first boot proves the queue is full, the harness assumes an acknowledged full drain before the unrelated match. The CSV detail gives the API result and record counts at both inspections.

| Cut | C++ MatchManager and NativePrefsDriver | Rust Journal and modeled flash |
|---|---|---|
| Append before | Stop before the match JSON write | Stop before the first row program |
| Append prepared | JSON persisted but count not advanced | Payload and checksum written but no commit word |
| Append published | Stop after count is stored | Stop after the commit word |
| Cleanup before | Stop before namespace clear | Stop before bank erase |
| Cleanup published | Stop after namespace clear, before count reset | Stop after the alternate bank header is committed |
| Returned | Normal API return followed by restart | Normal API return followed by restart |
| Payload I/O error | Reject JSON write | Reject payload program |
| Commit I/O error | Reject count update | Reject commit word program |

C++ uses the production finalization, clear and export code. NativePrefsDriver persists keys in memory across successive MatchManager instances. Rust calls the actual Journal methods using an in-memory NOR model and exports with the production legacy encoder. The C++ harness unwinds at the cut. The Rust backend signals a cut as an immediate error and the harness discards runtime state before any subsequent operation. Neither approach simulates real flash timing, partially programmed bytes inside a key or word, NVS wear and garbage collection, CPU reset sequencing, real HTTP delivery or hardware power cuts. The controls mark the expected visibility boundary. An unpublished match may be absent without failing the atomicity check.
