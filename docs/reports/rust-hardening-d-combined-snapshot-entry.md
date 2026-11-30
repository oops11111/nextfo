# Combined passive UI snapshot candidate — not live acceptance

`read_snapshot` / `snapshot` are additive protocol-v2 tags. Old Status / Diagnose shapes, version,
CLI commands, guard algorithm and batch256 stay unchanged. A capable service holds the original
core mutex once, performs the original owner observation/stamp logic and one fresh guard.status,
then derives both existing DiagnosticReport and StatusReport. The UI retains both logical views.

The new path uses Diagnose authorization and no audit mutation. Standalone Diagnose/Status use
shared small derivation helpers with their existing ordering. No native result is cached across
requests and no enumerator is reused. This is a candidate to remove a same-poll duplicate capture,
not proof that the original100round/200request availability gate passes.

The stateless client first tries combined using the original LOCAL_BUDGET absolute2s. Any passive
fallback consumes the same original diagnostic4s total, including combined open/Hello/request time;
the worker's separate legacy Status remains<=2s. Returned BadRequest, malformed response, transport
failure or Hello rejection never implies ExplicitUnsupported; only the existing issued Diagnose
Unsupported rule does. Fixed combined failure provenance is retained in SnapshotRead; no raw error
text is returned. No capability latch or mutation replay is introduced. Old-service fallback can
have less remaining time due to the probe; it reports failure rather than adding budget.

The worker publishes Diagnostic with the existing ticket, then checks queued control/Stop before
publishing the already captured Status. A queued job discards that Status. Recovery and Check keep
their existing short Status and diagnostic-proof paths. Ticket/backoff/poll interval/views remain.

Private schema2 selects only the old CLI Status request. Marked Hello followed by ReadSnapshot
cannot reserve a role, sample tokens/clocks or consume the selected capture; subsequent Status
still uses the unchanged nine-point/core-lock/guard semantics. No schema or runtime-tool update.

Offline evidence includes actual Core and serde paths, real Client Cursor+codec/core roundtrip,
factory/clock shared deadlines and legacy fallbacks, actual framed server blocking guard/stop and
writer failure, actual worker publication/queued-control/blocking-stop, and default/private-feature
marked-request boundaries. All new tests use fake backends/in-memory framing; no WFP or installed
pipe call is required. Local CLI checks use --bins, excluding existing help integration that may
contact an installed service. Manual native and UI-window tests stay ignored; Windows native tests
are excluded locally and hosted CI retains its existing platform checks.

Root reviews exact source and full Windows/Ubuntu CI before merge. Deployment of BOTH new service
and UI requires a separate restoration/on-site gate. The actual original workload remains real UI
polling with both views and two OS CLI helpers each100 requests, strict100overlaps, unchanged2s,
complete classifications and all200Ok. Do not substitute this pure suite or a two-request diagnostic.
Original F1/78timeouts/later2timeouts and failed cases remain immutable; D pending / E-F wait.

Local validation on this candidate (no produced executable was run as a product):
- `cargo test -p nextfo-service -p nextfo-guard -p nextfo-ui --lib --locked --offline -- --skip windows::`: service249passed/54filtered; guard64passed/1manualignored; UI103passed/1manualignored.
- Same command with `--features nextfo-service/private-native-status-timing`: service252passed/54filtered, guard64passed/1ignored, UI103passed/1ignored. New snapshot-focused filter: service12passed/UI4passed (includes two existing matching-name tests).
- `cargo test -p nextfo-cli --bins --locked --offline`:26passed; no installed-pipe integration executed.
- Related service/guard/UI/CLI `cargo clippy --all-targets -- -D warnings` default+explicit privatefeature passed; `cargo fmt --all -- --check` and diff whitespace passed.
- Release CLI+UI default build, then opt1+privatefeature CLI build passed without executing the products. These worktree compile checks are not deployment provenance or installation permission. Cargo.lock/dependency features/WFP source stayed unchanged.
