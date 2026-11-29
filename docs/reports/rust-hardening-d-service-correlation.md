# D: finite service-private Status correlation entry

This PR supplies an **offline-only** S diagnostic, not a deployment or a runtime result. The [Medium native read](rust-hardening-d-native-status-medium.md) stopped at enum creation; the [client phase](rust-hardening-d-client-phases-live.md) and [100-round availability](rust-hardening-d-real-overlap.md) failures remain unchanged. D is pending, E/F wait for D, and the distribution license gate is unchanged.

## Build gate and startup ownership

A normal build has `option_env!("NEXTFO_SERVICE_TIMING_CANDIDATE") != Some("1")`: it does not even probe a control file. Ordinary disabled/unmarked request paths do no timing-clock, token, disk or additional status work. The small private hooks do not add protocol fields, guard APIs, Cargo features/dependencies, a runtime CLI service flag, timeout/cache changes or policy decisions.

Only a separately compiled diagnostic candidate (`NEXTFO_SERVICE_TIMING_CANDIDATE=1` in that build process) probes the fixed service-owned `status-timing` directory below Nextfo ProgramData. Root must provision it; this PR contains no provisioning, deployment or recovery script. Missing/invalid control or failed readiness leaves tracing disabled and original service authorization/availability unchanged. Candidate probing is explicitly different from the zero-probe normal build. Cargo tracks the `option_env!` input and rebuilds when it changes; Root must record compile environment, source/tree/lock/toolchain and actual artifact hash. Installed CLI 04D is not described as this candidate.

`control.json` is bounded to 4096 bytes and deny-unknown-fields schema: `v=1`, fresh 32-hex `marker`, 64-hex `candidate_sha256`, valid `caller_sid`, and `expires_unix_ms` (future, at most 15 minutes on startup validation). Actual marker/SID live only in that protected file/RAM, never report rows. Same-handle no-follow reading and read-share-only pinning reuse the existing trust adapter; the pin remains owned until final publication. Root/ancestor replacement permissions are checked with existing policy; the leaf directory/control/output must be ordinary non-reparse objects, non-null DACL, owned by System/Admin and allow only System/Admin. Output permissions are checked through the just-created file handle before payload writes. No ACL reset or privilege change is performed by tracing.

Startup hashes the actual image, verifies the expected hash, and rechecks expiry after expensive work. A UTC/QPC bracket gives a conservative admission window of at most 120 seconds, anchored **before readiness publication**, not 120 seconds after Root reads it. Expiry/readiness failure does not activate capture. `ready.json` uses CreateNew and binds candidate hash, control-content digest, actual process ID/creation, frequency and QPC window/bracket; copied source labels alone are not provenance. Root independently matches the held service process/image and fresh protected case before issuing any sample. A stale ready file is not an armed capture.

## Exactly two marked Status attempts

A separate manual service-crate example owns two OS helper children, A/B, one fresh attempt each. It calls existing production `client::call_pipe(Status)` (connect → Hello → first Status) with the unchanged shared two-second absolute deadline. Hello.client carries the synthetic case marker/role; it is observation selection, never authorization. Only successful Hello plus matching protected caller/marker tags that connection. Ordinary F1 UI/background calls remain unmarked; actual UI polling count is unknown.

Wrong diagnostic selector/caller, expiry, duplicate role or second selected Status cannot create another slot and preserves a fixed failure. Requests still follow original business/authorization behavior; tracing does not block or replay a request. There are at most two captured guard calls, not a claim that the whole service performs only two calls while UI polling exists. The future scenario is fixed: actual installed F1 UI on Promises, two ordinary helper OS children; no UI automation, control, subscription, import or new session operation in this workload.

The helper defaults to fixed usage with no pipe/process/result-file work. Its only parent gate is:

```text
<approved-helper> --run-live-service-correlation <protected-case-marker>
```

This is **Root-only after separate approval**, not a command run by this PR. It creates `manual-service-correlation.txt` with CreateNew before spawning, uses bounded stdin coordination and 256-input-byte IPC lines (three frames per child), and keeps invalid/trailing data sticky even after Done. No output/IPC occurs between public client phase calls. Reply classes contain no raw status/errors or marker. Incomplete/zero corpus cannot report replies_all_ok. Actual Child handles/reader threads remain owned through wait/join; no kill, retry, detach or invented timeout success. The helper does not authenticate UI presence or service provenance.

## Fixed nine-point record and token context

Each private RAM slot has QPC points in this array order:

| Index | Meaning |
| ---: | --- |
| 0 | Marked Status fully decoded / selected |
| 1 | Before original core mutex acquisition |
| 2 | After acquisition; original stop recheck still precedes handler |
| 3 | Handler returned, before actual mutex guard Drop |
| 4 | After actual mutex guard Drop |
| 5 / 6 | Existing RealGuard.status body start / return |
| 7 / 8 | Existing response encode/write/flush start / return |

The logical ordered sequence is 0,1,2,5,6,3,4,7,8. Acquired/handler-start share a boundary; the stop recheck remains in the original scope. Handler end and release are distinct observations. Guard-total includes original mapping and fixed tracing/mutex/bookkeeping overhead; token samples are outside that span but inside handler duration. Nothing is subtracted to pretend uninstrumented latency. There are no native leaf hooks or new guard queries. Provider OR sublayer OR filter-key-prefix ownership, full enumeration, original stop/cancellation and cleanup owners remain unchanged.

The service-private observer retains an available numeric `GuardError::Wfp` code before original String mapping, without saving the op/error text. The token observer compares TOKEN_USER.Sid directly with IsWellKnownSid / WinLocalSystemSid in RAM; a false result is a non-match, with no SID text formatting or GetLastError inference. The original client identity parser is unchanged. Token snapshots bracket the guard body: process System/elevation bool-or-null, thread none/present/query-error, fixed query code and effective System bool-or-null. OpenAsSelf only selects query access-check context. Only ERROR_NO_TOKEN means no thread token; any other failure is unknown, not evidence of no impersonation. A thread token supplies the effective context when present; unknown thread queries never fall back to process System. No impersonation/revert, token-setting, privilege enable or identity string output is added. Query handles reuse `OwnedToken` RAII on all return paths; this is a source audit, **not independent native-close observation**.

A completed send means existing encode/write/flush returned, not client receipt. A client Timeout and a later service handler/send outcome stay separate. Decoded reception is not queue entry; no measurement makes all client Open time proven queue residence. Same-machine QPC needs matching frequency, preserves the one-tick cross-process ambiguity and is not external UTC authority. Missing/reversed/duplicate points, partial stops, write failures and token unknown remain explicit; later success never clears first failure.

## Publication and missing evidence

Exactly two fixed rows plus a sticky first-failure enum remain in RAM. Unmarked paths perform no clock/token probes. After the real pipe worker has joined and final core owner has been cleaned/dropped, normal teardown publishes bounded (16 KiB maximum) CreateNew `final.json` before Stopped. It carries only fixed scalar/enums, candidate hash/control digest and process-instance metadata; no marker/SID, arbitrary client string, message, node, address or raw response is serialized.

No file writes/formatting occur in the measured request path, and no publisher thread/controller is introduced. The window closes admission, never abandons an already running owner. Crash/abnormal exit, failed final write, partial/missing JSON, stale process or missing row is collection-unconfirmed; first failure in RAM is not claimed durably recovered after a crash. Ready is not completion. No automatic retry/rearm or control request repairs missing evidence.

## Offline checks and future Root gate

Pure contracts cover compile/default closure, readiness failure, expiry during startup, strict trust facts, token no-token vs denied, two-slot/duplicate/stop/write failure, numeric native code/privacy and clock bounds. Actual in-memory `serve_connection` framing with a wrapped fake guard covers successful marked Hello+Status per A/B, exactly one backend call per request, ordered output and writer failure. An actual unmarked memory request leaves fake clock/token counters untouched. No installed pipe, WFP or token query is used by those tests; handle closure claims remain source-audited.

Commands used for offline checking (no manual example invocation):

```text
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked -p nextfo-service --lib -- --skip windows::
cargo test --locked -p nextfo-service --lib windows::service::tests
cargo test --locked -p nextfo-service --example service_status_correlation
cargo test --locked -p nextfo-guard --lib
cargo test --locked -p nextfo-cli --bins
cargo build --locked --release -p nextfo-cli
cargo build --locked --release -p nextfo-service --example service_status_correlation
```

Service pure run: 237 passed with 54 Windows cases filtered; separately six existing pure teardown tests passed and one lifecycle/native-event test stayed ignored. This is not a full Windows service-suite pass; actual existing token/native tests were not run by this agent. Guard: 58 passed / one native ignored; CLI bins: 26 passed; example: two pure tests passed. The initial fake-clock RefCell reentry and incorrect fake trust-mask assumption were corrected without widening production trust policy. Earlier compile-shape and items-after-test-module findings were fixed; final checks/build evidence is reported with the PR. Dependency manifests, lock and features remain unchanged.

A baseline normal CLI was built to completion from the original tracked inputs before registration/tracked edits; it is separate from installed 04D. Final normal/candidate artifacts must be rebuilt from coherent fixed source, copied independently and pinned with their respective compile environment. The candidate build command additionally sets the process-only build variable above; neither produced executable is run here. Hash equality is not assumed across different source/build metadata.

Root must first review final source/CI and separately approve protected startup preparation, fresh verified ten-minute recovery, exact candidate deployment/backup and rollback with manual UAC. No such script or service install/control operation is included/authorized in this PR. Root later verifies source/image/process/token provenance, finite two-attempt output, actual owners exited, exact original CLI restoration and independent Idle/Clean/DHCP/whole-route/network/resource/task cleanup. No cache, budget increase, permission loosening, System probe task or automatic Admin comparison is selected. A large guard-total could motivate a later leaf Plan, not a performance fix or acceptance of old availability failures.
