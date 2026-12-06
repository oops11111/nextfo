# R3: main backend worker start failure

Date: 2026-12-06. Source baseline: `4aa55475b2bb0acef09f3f335790794c54eba728`.
R3 and release acceptance remain pending; this is an offline failure-path repair.

## Stage contract

Dependencies: the existing UI async backend/fake contracts and [R3 gap table](release-r3-first-run-gaps.md).
Scope: constructor main-worker `Builder::spawn` failure and subsequent first-run Import,
Subscribe, ListFronts and Connect dispatch. No running-worker crash recovery or automatic restart.
Deliverables: a recorded start result, fixed truthful failure text, synchronous settlement of
unsent first-run actions, injected tests, and this evidence note. No new dependency or feature.
Acceptance: focused UI tests, fmt, strict clippy and required Windows/Ubuntu CI; Root reviews
exact head. Any need to change installer/picker ownership, service or I/O policy stops scope expansion.

## Behavior and evidence

Previously the production constructor ignored spawn failure. Its closure owned the receiver,
so no worker could produce replies; later first-run actions could remain Busy indefinitely.
The [production constructor and dispatch](../../crates/nextfo-ui/src/app.rs) now retain the
start result. A rejected starter does not invoke work. Initial state records
WorkerNotStarted and shows fixed bilingual text directing a Nextfo restart (Chinese uses existing covered glyphs).
The initial list request is not sent when startup failed.

For that recorded failure only, the four backend actions are rejected before queueing;
[first_run](../../crates/nextfo-ui/src/first_run.rs) clears only its backend-owned Busy state,
preserves the current step and existing choices, and records the fixed failure. Subscription
input is cleared as before. No result is reported as a service response or successful request.
This rejection does not enter metadata/marker persistence or Connect completion.
The failed starter is not retried. A later action still fails locally; no restart is performed
by this change. Successfully started workers retain existing dispatch/order/tickets.
Install/picker actions remain independent. A panel picker may still finish, but its local
result is settled without starting an import when the backend never started. Exit UI remains
available. Ordinary main/secondary/tray command sends, refresh/list reads and the subscription,
unlock/cleanup confirmation and automatic-check submissions also reject this recorded failure
before creating backend pending state; queue itself rejects as a final defensive boundary.
These guards do not handle a worker that started successfully and later disconnected.

[Six injected/windowless tests](../../crates/nextfo-ui/src/backend_worker_start_tests.rs)
cover rejected starter/no work, initial Guard/error, synchronous successful fake starter,
all four real perform dispatch branches with no jobs/side messages or metadata changes,
and preservation of independent Install/Pick Busy owners. Bare existing fixtures explicitly
retain the successful-start state. No production constructor, thread, window, process,
service, picker or network call is used by the new tests.

## Validation and limits

- `cargo test --locked --offline -p nextfo-ui --lib backend_worker_start_tests`: exit 0, 6 passed.
- `cargo test --locked --offline -p nextfo-ui --lib`: exit 0, 162 passed, 0 failed, 3 ignored
  native/live tests. Existing Skip None fake-backend, StartedUnknown, layout, copy and font tests passed.
- `cargo fmt --all` and `cargo fmt --all -- --check`: exit 0.
- `cargo clippy --locked --offline -p nextfo-ui --all-targets -- -D warnings`: exit 0.

The first targeted compile failed because one bare layout fixture lacked the new field and
the synchronous fake starter needed an explicit trait-object conversion. Both were corrected
before the successful runs above; no failed run is presented as passing evidence.
Root review then corrected the initial action-retry wording to an explicit Nextfo restart;
exact bilingual key/text assertions and the full checks above were rerun afterward.
Root then identified the same constructor-failure hole in normal-panel send/refresh; the
additional guards and two fake tests were added. The initial synthetic picker-owner test
lacked the resident precondition for panel_pick and failed; its explicitly synthetic setup
was corrected. Final totals above include the added normal-action/Exit and picker-settlement tests.

Persistence assertions are memory-only with absent test persistence paths. No UI/UAC/install,
real configuration, service, network or release candidate was exercised. Actual first-run,
helper/process terminal, config/ACL preservation and clean-VM evidence remain required under
the [R3 contract](../plans/release-r3-clean-vm-first-run-contract.md). Running-worker failure
and recovery are deliberately unchanged, not claimed repaired by the startup flag.

## Platform cfg correction

Required CI run `47622563037` failed Ubuntu strict clippy: the app-only
backend_not_started method was unused in the non-Windows production library. It is now
compiled for Windows production or tests only. A first_run test, outside the Windows app
module, exercises initial failure, all four backend Busy settlements and independent
Install/Pick preservation on both platforms. Its exact local test passed (1/0/0); the full
Windows lib count above is 162/0/3 ignored. Local fmt/check and strict all-target clippy
were rerun successfully. Ubuntu results remain a required current-head CI gate, not a
claim based on Windows checks. No production behavior changed in this cfg correction.
