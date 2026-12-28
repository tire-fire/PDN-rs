# PDN firmware trust model

The firmware maintainers own the review. Review changes to the boundaries below in the same PR as the code. The release operator owns build timestamps, signing and distribution. This describes the intended release procedure. The repository has no provisioning or deployment job.

## Principals and assets

1. The release operator controls the offline signing key and trusted build inputs. A signing mistake affects the fleet. Only the public key digest belongs in receiving firmware.
2. The network operator supplies Wi-Fi credentials, the player service endpoint and certificate pins. Treat provisioned binaries, build caches and logs as restricted to release staff. Players have physical possession of devices. Assume embedded credentials could be recovered and scope network access accordingly.
3. Players supply their PIN to the player service. The device retains an owner-scoped match journal. Service identity, player identity and nearby device identity are distinct. The PIN is not a signing credential. No delegated cloud token or application-level AEAD sealing domain is defined here.

## Boundaries and controls

```mermaid
flowchart TD
    Peer[Nearby PDNs and FDNs] -->|Cable and ESP-NOW| Node[PDN]
    Player[Player] -->|Buttons and PIN| Node
    Node -->|HTTPS and leaf pin| API[Player service]
    Node -->|Owner and commit checks| Flash[Match journal]
    Peer -->|Candidate image| Verify[Pin and signature checks]
    Verify -->|Staged image| Boot[Boot selection and trial]
```

- **Spoofing and denial of service.** Radio traffic is untrusted. The reception budget and frame checks limit processing (`src/shared/transport.rs:133`, `board/src/main.rs:367`). Peer MAC checks and duplicate filters support gameplay consistency. ESP-NOW peers have no link encryption here (`board/src/airlink.rs:37`). Physical peer identity, availability during jamming and protection against a malicious participant are outside these guarantees.
- **Disclosure and service impersonation.** Build with the online feature and an HTTPS `PDN_BASE_URL`, a DER CA file at `PDN_CA_DER`, the exact leaf certificate DER SHA-256 in `PDN_LEAF_SHA256`, plus `PDN_SSID` and `PDN_PASSWORD` (`board/build.rs:4`, `board/src/net.rs:55`, `board/src/net.rs:79`). Missing inputs prevent exchanges. Coordinate device reprovisioning with certificate replacement. A single leaf pin does not overlap rotations. Plan a maintenance window or parallel endpoint.
- **Tampering and repudiation.** The journal checks committed rows and rejects damaged checksums (`src/shared/journal.rs:43`). These checks address torn writes. They provide neither cryptographic attribution nor physical tamper resistance. Keep event reconciliation available during prolonged partitions.
- **Privilege and update integrity.** The release operator obtains the next signed image and descriptor, independently verifies its provenance, then provisions the receiving build with the descriptor ELF SHA-256 (`PDN_UPDATE_ELF`), decimal signed byte count (`PDN_UPDATE_LENGTH`), complete image SHA-256 (`PDN_UPDATE_SHA256`) and authorized public key digest (`PDN_SIGNING_KEY_DIGEST`). Without all four, the receiver stays disabled (`board/src/storage.rs:170`). Radio admission during registration (`board/src/main.rs:374`, `src/app/registration.rs:46`) is separate from staging authorization. The payload signature excludes the signature sector, while the image pin covers the entire transfer (`board/src/verify.rs:41`, `board/src/storage.rs:137`). Only the activate feature selects a trial. Preserve rollback on failed trial confirmation (`board/src/storage.rs:126`).

## Player service operations

The registration GET includes the four-digit PIN in the URL path. HTTPS protects it in transit. Configure the service, reverse proxies and tracing tools to redact the PIN before recording request paths. Verify redaction with a synthetic registration before provisioning devices.

Online firmware can POST reset reports to `/device-logs` before anyone signs in. Reports include the device MAC, reset reason, uptime, version and optional fault metadata such as the program counter, cause and task name. Restrict read access to incident responders and delete identifiable reports when the investigation ends. The service operator must enforce access and retention.

The original eight MiB layout reserves the tail for journal and recovery
data. Treat that range and the original NVS queue as persistent player
data. The USB Serial/JTAG CRASHLOG command exposes the last ten fault
summaries to anyone with physical access, including task names and fault
addresses. Include both storage areas in device retirement procedures.

## CI and release

Treat PR contents and bench fixtures as untrusted build inputs. PR jobs have read-only repository permissions and no deployment credentials. Firmware jobs use the commit time, lint, link and size two configurations (`.github/workflows/pr-checks.yml:3`, `.github/workflows/pr-checks.yml:52`). They do not sign, flash or test provisioned boards. For release use an isolated build with a strictly increasing UTC `SOURCE_DATE_EPOCH` (`board/build.rs:13`). Keep private signing material outside the source tree and PR jobs. Verify the actual target partition layout, update path and rollback on hardware before distribution.

## Relay and boot recovery

The relay feature can broadcast the running image on unencrypted ESP-NOW
(`board/src/main.rs:313`, `board/src/airlink.rs:37`). Enable it only for images
approved for public distribution. Keep relay off on provisioned releases. The
board refuses to seed an image built with a Wi-Fi password.

A successful partition lookup proving OTA metadata absent selects standalone mode
and disables firmware reception. Boot storage errors, unsupported metadata layouts
and indeterminate OTA states halt gameplay and display a recovery warning.
A pending trial retains watchdog rollback until confirmed
(`board/src/main.rs:60`, `board/src/main.rs:137`, `board/src/storage.rs:106`).
