# D: bounded production-client phase collector

This change provides an offline-tested manual diagnostic entry. It has not run against the installed pipe and does not replace the [real 100-round availability failure](rust-hardening-d-real-overlap.md). D remains pending; E/F and the public-distribution license gate remain unchanged.

## Path and fixed corpus

The parent starts exactly two owned OS CLI-helper processes, each with three fresh connection attempts (six attempts, at most six Status requests). They use the same public production APIs in order: `connect_pipe()` → `PipeClient::hello()` → the first `PipeClient::call(Request::Status)`. This is the production transport used by `client::call_pipe`, not the installed CLI parser, formatter or binary bytes. The service, protocol, ordinary CLI arguments, UI, original 100-round collector and isolated A fixture are unchanged.

The first short Status retains the original absolute two-second open + hello + request deadline. Open failure skips Hello and Status; Hello failure skips Status. There is no replay, replacement attempt, budget renewal, service delay or current-state cache. Parent GO synchronization and child startup are outside measured intervals. Each worker waits at least 100 ms after the complete attempt before its next attempt; the parent validates actual QPC gaps too. Both helpers are offered each round, but this tiny diagnosis does not certify 100 overlapping rounds or service-side parallelism.

Only local QPC/Instant samples and small fixed structures occur between phase calls. Typed results are captured before their fixed classification, and all attempt rows remain in RAM until the last issued phase finishes and the connection is dropped. No stdout, file writes, IPC, formatting/logging or parent barrier occurs between Open, Hello and Status. Pure event-sequence tests exercise the same `collect_attempt` function used by the worker.

## Timing and remaining budget

Each executed phase has QPC start/end adjacent to its public call, before fixed result classification. The duration is a public-client phase, including local sampling/dispatch overhead; it does not identify a server lock, WFP duration, response-write time or receipt by the service. QPC frequency must be positive and agree between workers; missing/reversed readings fail collection. Cross-process ordering within one tick is ambiguous and must not be used as proof of phase ordering. QPC is not an external UTC clock.

The internal deadline creation Instant is private. No new public API exposes it. Let I0 be the local Instant observation before Open, I1 immediately after Open, and I2 after successful Hello. The deadline creation lies within [I0,I1]. The `BUDGET` row reports **estimated remaining nanoseconds at the after-Hello observation**:

- min = `2s.saturating_sub(I2 - I0)`;
- max = `2s.saturating_sub(I2 - I1)`;
- exact = `null`, basis = `internal_creation_bracket` in the RUN/SUMMARY contract.

These are conservative bounds, not the exact transport deadline or remaining budget at the later Status-entry instant. Subsequent local bookkeeping consumes the same budget. QPC ticks and local Instant-derived nanoseconds are separately labelled. Failed Open/Hello yields `null null`; skipped phases have no fabricated interval. A Read Timeout still covers the shared deadline and does not establish a two-second WFP operation.

## Manual gate and output

Build and test only (no live entry):

```text
cargo test --locked -p nextfo-cli --test client_phases --test overlap_measurement --bins
cargo clippy --locked -p nextfo-cli --example service_client_phases --test client_phases --bins -- -D warnings
cargo build --locked -p nextfo-cli --example service_client_phases
cargo fmt --all -- --check
```

After Root source/CI review and separate real-run approval, Root pins the actual source, lockfile and executable before/after and invokes once from a fresh result directory:

```text
<approved-helper-absolute-path> --run-live-client-phases
```

No argument or invalid argument performs no pipe, process or result-file operation. Console usage text is fixed. Ordinary tests only call pure fake clocks, phase callbacks, classifiers and in-memory readers; they never invoke this manual gate. A worker also requires the bounded stdin coordination handshake. The handshake is coordination, not an additional authorization boundary. Root runs outside the sandbox as the ordinary interactive user; tool `require_escalated` does not mean Windows RunAs.

Root may keep actual installed F1 UI on Promises with its unchanged production backend/poll path. The collector neither launches UI nor authenticates its presence; `ui_poll_count=not_measured`. Root records UI identity/scenario and safe baseline independently. It does not read configuration, import, connect/disconnect, manipulate guard/SCM/tasks, or create a new blocking watchdog.

The parent first uses CreateNew for `manual-client-phases-result.txt`; an existing file rejects the run before children start. Each accepted row is flushed and synced. Fixed output consists of:

- `PHASE <open|hello|status> SAMPLE 1 <A|B> <round 0..2> <qpc-start> <qpc-end> <outcome> <stage> <kind> <code> <unknown 0|1>`;
- `SKIP 1 <role> <round> <phase>` and `BUDGET 1 <role> <round> <min-ns|null> <max-ns|null>`;
- phase/outcome counts, skipped counts, frequency, completion/owner/cooldown flags, and separate `measurement_accepted` / `availability_all_ok`.

Classification reuses the original collector's fixed production ClientFailure / rejection mapping, without copying the pipe implementation. It never formats raw StatusReport, Hello server string, ProtocolError.message, guard errors, paths, nodes or URLs. Collector clock failures have independent fixed enums (`clock_unconfirmed`, `clock_nonmonotonic`); IPC/owner failures remain `ipc_or_owner_unconfirmed`, not a transport Timeout. Incomplete attempts can leave already durably recorded fixed rows; final counts only cover fully validated attempts, so row counts and incomplete SUMMARY must be assessed together. A clock failure before an attempt can be published leaves that attempt unconfirmed, not a fabricated transport failure.

Worker stdout IPC buffers at most 256 input bytes per line and accepts at most 16 frames (three Ready, twelve phase/budget, one Done). Parent SUMMARY is not subject to this IPC line bound. Unknown/malformed/over-budget/trailing frames remain sticky failures even after Done and receiver closure. stderr is drained and counted without persisting its content; nonempty stderr rejects collection. Two Child handles and reader threads remain owned through actual exit/join. Failure closes input/releases bounded sends, never kills or detaches children or retries the corpus; OS exit uncertainty retains ownership and waits, with a fixed message.

`measurement_accepted` means complete fixed collection, matching frequency, actual cooldown, protocol and owner cleanup. Typed Busy/Timeout/Rejected may coexist with it. `availability_all_ok` separately requires every phase in all six attempts to succeed; neither flag passes the earlier availability gate or all D. Missing/unknown collection facts cannot become success. Root preserves failure evidence and performs independent safe postflight checks; an unexplained blocked owner requires Root handling, not automatic control requests or another run.

## Offline evidence and limits

New pure tests cover gate rejection, contiguous phase/close/emit order, typed failure skips/no replay, budget bracketing/exhaustion, clock failures, ordering/cooldown, fixed protocol/limits, privacy and sticky malformed tails after Done. Local validation passed: 9 new pure tests, 10 existing overlap pure tests, 26 CLI binary unit tests, workspace fmt check, targeted clippy with warnings denied, and example build without execution. No native child, installed pipe, GUI, service, WFP or task is used by these tests. The example build compiles the Windows ownership/production-client path but does not execute it.

No new dependency, feature, package or lockfile change is needed. Pure tests cannot establish actual request latency, cause of the old timeouts, live process scheduling, real UI cadence or availability. Any later service-stage instrumentation or remediation needs a new evidence-based Plan; extending timeouts or caching current status is outside this collector.
