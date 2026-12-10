# P0-2 notifier cancellation owner: source mitigation

Date: 2026-12-10. This bounded source stage addresses the cancellation failure
path in `ChangeNotifier` and its existing service and guarded-CLI callers. It
does not establish a cancellation time bound, wire a new publisher, or accept
D3b/P0-2. The existing D3b HOLD and P0-2 NOT ACCEPTED decisions remain.

## Contract and acceptance

| ID | Contract | Evidence |
| --- | --- | --- |
| F1 | If either notification registration fails after a handle may exist, the error returns its still-live owner and callback context. Event delivery stays disabled until both registrations succeed and is disabled before cancellation. | Pure registration-state and callback-gate tests; no IP Helper API call. |
| F2 | Shutdown attempts each active handle once. Only `NO_ERROR` retires it; failed handles are not retried automatically. | Fake cancellation status test. |
| F3 | Callback context is released only after all registrations are confirmed cancelled. | Captured drop-counter test. |
| F4 | Service closes event intake, joins the pipe worker and completes fail-closed core cleanup before cancellation. Phase 3 and service-timing publication follow notifier quiescence only. An unresolved owner remains in StopPending. | Source ordering plus fake publication-gate test. |
| F5 | Guarded CLI retains the notifier owner outside the wait closure. A post-restore barrier runs after the route/DNS restoration attempt and before unlock-on-exit. Barrier failure preserves the block and keeps the CLI owner alive. Unguarded CLI is unchanged. | Fake flow tests and Windows-target source compilation. |
| F6 | Dropping an unresolved owner never frees its callback context: after its one-shot cancellation attempt, it parks without retrying. Spurious wakeups re-enter the park. | Static Drop review; parked/native behavior not exercised. |

## Limits

`CancelMibChangeNotify2` remains a synchronous call without a documented maximum
latency. Permanent OS cancellation failure therefore has no guaranteed eventual
cleanup under the current no-leak, no-detach, no-abort constraints. The safe
state is retained ownership and noncompletion: service StopPending or a guarded
CLI that has attempted route/DNS restoration, retains protection, and does not
return success or unlock. This mitigation does not prove bounded shutdown,
runtime callback quiescence, or lifecycle behavior on Windows.

## Verification

Agent checks (all offline; Cargo build output was redirected to an authorized
local target directory):

| Command | Result |
| --- | --- |
| `cargo +1.99.1 fmt --all` | Exit 0 |
| `cargo +1.99.1 fmt --all -- --check` | Exit 0 |
| `cargo +1.99.1 test --locked --offline -p nextfo-netwatch --lib cancellation_tests` | Exit 0; 3 passed |
| `cargo +1.99.1 test --locked --offline -p nextfo-session --lib post_restore_` | Exit 0; 3 passed |
| `cargo +1.99.1 test --locked --offline -p nextfo-service --lib notifier_` | Exit 0; 2 passed |
| `cargo +1.99.1 check --locked --offline -p nextfo-cli -p nextfo-service` | Exit 0 |
| `cargo +1.99.1 build --locked --offline -p nextfo-cli -p nextfo-service` | Exit 0; build only, executable not run |
| `cargo +1.99.1 clippy --locked --offline -p nextfo-netwatch -p nextfo-session -p nextfo-service -p nextfo-cli --all-targets --features nextfo-service/private-native-status-timing -- -D warnings` | Exit 0 |
| `git diff --check` | Exit 0 |

Root independently ran `cargo +1.99.1 test --locked --offline -p
nextfo-session --lib`: 54 passed, 1 ignored; the ignored test was not run. Root
also reran the netwatch cancellation filter (3 passed), service notifier filter
(2 passed), and `git diff --check` (exit 0). These are separate reviewer runs,
not additional agent test counts.

No notification registration/cancellation API, service, WFP, TUN, route/DNS,
network, ignored/native fixture, or product executable is run by this stage.
Required CI and Root post-push review remain separate acceptance gates.
