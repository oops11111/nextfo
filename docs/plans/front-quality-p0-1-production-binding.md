# P0-1: production WinHTTP binding plan

Date: 2026-12-08 (Perth). Baseline: main `97106d552c610e66f30d005c359ce7113a494898`.

## Goal and boundary

P0-1 must show that the pinned sidecar HTTP/mixed ingress can carry a fixed
WinHTTP HTTPS request through the synthetic two-hop route and TLS origin, with
bounded, independently confirmed cleanup. The 2026-12-08 private run exercised
WinHTTP and the sidecar through a standalone harness, but not the product's
`nextfo-service` WinHTTP engine. It remains diagnostic evidence because its
retained pre-run authorization does not bind the recorded run preparation
digest. The [private runtime follow-up](../reports/front-quality-p0-1-runtime-followup-2026-12-08.md)
records the narrow result. Later historical v10-v14 records also remain
unchanged; the exact v15 synthetic Phase-C case is accepted as recorded in the
[v15 closeout report](../reports/front-quality-p0-1-phase-c-v15-acceptance.md).

This plan binds the next synthetic test to the production WinHTTP implementation
without enabling a new product measurement feature. Subscription fetches and
the existing egress check keep their current NO_PROXY behavior. No service,
Core, guard, WFP, protocol, DNS, UI, route, or persistent configuration change
is included. The test must use only a test-owned loopback proxy and fixed
synthetic request data. No external destination or third-party proxy is
permitted.

## Phases

| Phase | Dependencies | Scope | Deliverable | Tests and acceptance |
| --- | --- | --- | --- | --- |
| A. Source contract | Latest main and the adopted P0-1 plan | Root source review of `ServiceSession::egress_probe`, `WindowsHost::http_get`, `winhttp::Native`, and `winhttp_async::execute`; mark existing production defaults and missing binding | This plan and an exact file/function inventory | Review confirms the current production path remains NO_PROXY and the private harness is not treated as product evidence; no product or OS action |
| B. Shared-engine test seam | A accepted; existing `windows-sys`, no new dependency | Make WinHTTP open policy explicit internally. Keep all production callers on NO_PROXY. Add a test-only, fixed-input named-proxy path that accepts only an owned numeric loopback address and reuses the same `Native`, callback, async state machine, cancellation and close/drain code | Small source diff and focused Windows unit/native test entry | Pure/fake tests reject missing, non-loopback, malformed or expired inputs before a native call; existing NO_PROXY defaults and redirect/cookie/auth/TLS behavior remain unchanged; fmt, strict clippy, targeted tests and product build pass |
| C. One synthetic production-engine run | B merged; offline tests and Root pinned pre-run review | Execute the exact `nextfo-service` WinHTTP engine through the exact hash-pinned v0.10.12 sidecar, two loopback SOCKS fixtures and a synthetic TLS origin; no service, WFP or external network | Fresh private candidate, exact source/EXE/sidecar/input pins, one-shot release, bounded result and independent cleanup receipts | WinHTTP send/receive/read and fixed response observed; two hops and TLS complete; exact child terminal; every owned worker/socket/listener/port/config closes or is independently confirmed absent; any unknown or mismatch is HOLD, no retry |
| D. P0-1 closeout | C passes and evidence is Root reviewed | Add a sanitized report and update the release plan status | Documentation-only evidence record | Preserve the earlier failed attempt. Accept only the exact reviewed run; public record contains fixed enums/counts and approved digests, no private paths, ports, raw receipts, credentials, URL or address |

## Transport and TLS constraints

- The test-only proxy path is a typed/internal capability, never a general URL
  or user-selectable proxy API. Its address must be numeric loopback and owned
  by the current test. It cannot read WinHTTP, user, PAC, WPAD, or third-party
  proxy settings.
- The production entry point continues to call `WinHttpOpen` with
  `WINHTTP_ACCESS_TYPE_NO_PROXY`; the test proxy entry is unavailable to
  normal service requests. Redirects stay disabled; cookies and authentication
  stay disabled; body and operation budgets remain unchanged.
- Do not add a TLS validation exception to production code. If the synthetic
  self-signed origin needs a test-only exception, it must be limited to the
  exact synthetic certificate, verify its exact DER pin before accepting the
  fixed response, preserve hostname/date checks where supported, and be
  reviewed call-by-call. If WinHTTP cannot provide that contract without a
  broad validation bypass or persistent trust-store change, stop; do not add
  a crate, import a global root, or weaken production TLS.
- No runtime result may disclose the synthetic listener addresses/ports,
  private paths, raw WinHTTP text, certificate/private key, or arbitrary
  response content. Logs use only fixed phases, error classes, booleans and
  bounded counts.

## Microsoft primary references

- [WinHTTP option flags](https://learn.microsoft.com/en-us/windows/win32/winhttp/option-flags): review the exact `WINHTTP_OPTION_SECURITY_FLAGS` meanings and certificate-error flags; do not infer that pinning alone preserves the platform's normal checks.
- [SSL in WinHTTP](https://learn.microsoft.com/en-us/windows/win32/winhttp/ssl-in-winhttp): use the documented certificate and TLS APIs when assessing whether the synthetic-certificate contract is implementable without changing production validation.
- [WinHTTP Security Considerations](https://learn.microsoft.com/en-us/windows/win32/winhttp/winhttp-security-considerations): account for session-scoped certificate validation and keep automatic proxy discovery outside the test path.

## Stop conditions

Only the Phase-C synthetic TLS fixture may add exact dev-dependencies rcgen
0.14.10 (`ring`, `crypto`, defaults disabled) and rustls 0.23.46 (`ring`, `std`,
`tls12`, defaults disabled), after locked offline closure/license review and
confirmation that the production normal/build graph is unchanged. This does not
authorize their use in production code or a runtime attempt.

Any other new dependency or feature, changed production NO_PROXY behavior, arbitrary
proxy/URL input, certificate policy weakening, global trust-store mutation,
external endpoint, service/WFP/install action, or unbounded child/worker/socket
cleanup stops the phase. P0-2 and N1–N4 remain separate prerequisites; this
plan does not release or implement them.

## Phase C preparation contract (source-only, 2026-12-08)

The ignored unit-test fixture is inside the service test crate, so it calls
Phase B's private Case/get and the unchanged production Native/async engine.
Two explicit opt-ins are required in addition to Root's fresh private approval;
none is an authorization supplied by CI or by this plan. An initial preparation
approval must bind the exact source/test executable/sidecar and fresh case ID
before any fixture bind or certificate creation. Preparation holds its own
listeners/certificate in memory and publishes only a private prepared digest.
A separately supplied manifest, Root review, and one-shot release must all bind
that same prepared digest and case, and their content hashes must link, before
any sidecar launch or WinHTTP call. A mismatched/missing/old record refuses;
no retry, no grant generation, and no automatic release repair is permitted.
The attempt-33 records being mutually consistent does not bind them to v48.

Default/offline checks exercise only pure validation and fake facts; they never
invoke the ignored entry or generate/consume an authorization. Any future run
requires Root's exact pre-run source/artifact/owner review, an externally owned
exact inherited process Job with KILL_ON_JOB_CLOSE and no breakaway flags
(the runner validates membership/flags and closes its inherited duplicate before
fixture creation), explicit preparation permission, and the separate final release.
This source-preparation PR does not execute Phase C or accept P0-1.

Configuration/readiness address equality alone is not ingress ownership. The
fixture must check the held Child is live before/after a read-only IPv4
OWNER_PID_LISTENER table query and find exactly its PID on the loopback port;
wrong/duplicate/wildcard/unknown evidence refuses before WinHTTP. The native
query is not part of default checks.

This PR does not supply a reviewed external owner launcher. The v48 supervisor
is not such an entry for the new test executable/approval chain. Therefore the
dynamic test is not yet executable for acceptance: a separate reviewed Rust
launcher must create the exact kill-on-close/no-breakaway Job, create this exact
test process suspended with a restricted inherited-handle list, assign the Job,
resume it, and retain exact process/thread/Job handles with bounded terminal
confirmation. No implicit Codex/CI host Job is accepted. This remains a hard
pre-run blocker, not permission to launch with guessed handles.

## Owner-launcher source stage

See the [owner-launcher contract](front-quality-p0-1-owner-launcher.md). A separate
workspace tool creates only the fixed service unit-test process. Its compiled
source inventory, executable SHA and workspace manifest SHA are mandatory in
Preparation and all later pins; workspace Cargo.toml/lock and launcher lifecycle
sources are covered by fixture source identity. A future Job handle is not a
pre-approval field: only the reviewed tool's sole inherited Job is delivered in
the private environment, validated by the child and incorporated into same-run
prepared identity. Owner/source/env mismatch refuses before fixture resources.
At the time, this source/fake/compile stage created or consumed no authorization
and started no launcher, Job, test executable, sidecar, socket or WinHTTP
operation. Native owner behavior remained unaccepted until its later exact
pre-run review and separate release.


## 2026-12-10 test-sidecar pin update

The owner launcher and Phase-C fixture now share one test-only pin for the
source-bound candidate recorded in the [sidecar build-binding report](../reports/front-quality-p0-1-sidecar-build-binding.md).
The prior `745eb080…` digest remains historical. At the time, the new candidate
was not reproducible from the then-current evidence, had not been run or
installed, and did not change the Phase-C authorization contract. P0-1 was not
yet accepted at that stage; its current status is recorded in the v15 closeout
section below. R2/R4 remain HOLD. A fresh exact pre-run review and separate
authorization were still required at that stage.

## Future-only review-window amendment (2026-12-10)

For future separately authorized Phase-C groups after this source change, the fixture’s Root approval window is 60 seconds and the owner’s child-process observation wait is 120 seconds. This extends only the human review opportunity and owner observation budget. The 10-second fixture run budget, 4-second I/O budget, 3-second readiness budget, fresh one-shot approval, exact pin binding, and all child/Job/cleanup checks remain unchanged. Earlier group timings and results remain historical evidence and are not reclassified or extended by this amendment. Source/fake checks and CI do not prove the new window at runtime.
This is a child-process observation bound, not a hard bound on total owner lifetime; native process and Job operations are outside this timed wait.

## Sanitized v6 diagnostic follow-up (2026-12-10)

The consumed v6 attempt remains **NOT ACCEPTED**: the owner returned `failed`,
and `workers_success` was false even though the child was terminal, workers
joined, sockets shut down, config absent, and four listeners independently
rebound. The exact primary stage is unknown; release consumption does not prove
that the sidecar started or WinHTTP ran. See the [sanitized diagnostic
follow-up](../reports/front-quality-p0-1-phase-c-v6-diagnostics.md). The fixture
now records fixed primary-stage/category values and named worker outcomes in a
private CreateNew diagnostic alongside, and separate from, cleanup evidence.
No new runtime result or acceptance is implied by this source change.

## Future-only WinHTTP phase trace (2026-12-11)

Root's separately authorized v7 attempt (source commit
`cd4898581f66fc3623420a09fdef6bc5bc859d8c`, 2026-12-10 Australia/Perth)
remains **NOT ACCEPTED**. Its pre-change record identified only `win_http_get`
/ `network`; all three workers failed with completion request counts of zero.
Those counts do not establish zero attempts or accepts. Fixture cleanup
evidence reported worker joins, socket shutdown and config absence; independent
checks observed config absence, four of four listener-port rebinds, and no
matching candidate process, while worker success remained false. The record
does not identify a WinHTTP API or cause;
see the [sanitized v7 follow-up](../reports/front-quality-p0-1-phase-c-v7-diagnostic-followup.md).

This source change adds per-request `cfg(test)` diagnostic evidence to private
failure-evidence schema v2. The consumed v7 run used schema v1 and keeps its
original result. The new trace records fixed stage/error enums and secure
failure booleans only; production WinHTTP behavior, test proxy/TLS policy,
async sequencing, budgets, owner protocol, and release authorization are
unchanged. Source/fake tests and compilation do not validate a new live run.

## Future-only timeout and close context (2026-12-11)

The separately authorized v8 run used private failure-evidence schema v2 and
remains **NOT ACCEPTED**; its sanitized result and limits are recorded in the
[v8 diagnostic follow-up](../reports/front-quality-p0-1-phase-c-v8-timeout-context.md).
This source amendment adds the stage immediately before the first failure and
keeps close-drain completion separate from context expiry observed after close.
Future candidates use private schema v3; the consumed v8 schema-v2 record is
unchanged. No runtime cause, product behavior change, or new release acceptance
is inferred.

## Future-only first-deadline progress snapshot (2026-12-11)

The separately authorized v9 attempt used source `b02220bb` and private failure-
evidence schema v3; its record remains unchanged. A future candidate may use
schema v4 with a fixed first-deadline progress snapshot: current admitted
operation, API returned/in-API booleans, queued completion kind, and failed,
closing, and closed booleans. A queued read completion records only `read`, not
its byte count. `null` means no snapshot was captured. The snapshot is taken
from the async machine's `Progress` at a deadline check and is attached only if
that deadline is the first recorded failure. Native initialization deadline
checks do not capture this snapshot.

The sanitized v9 result and source-derived limits are recorded in the
[v9 deadline-state follow-up](../reports/front-quality-p0-1-phase-c-v9-deadline-state.md).

This is test-only diagnostic evidence. It does not change deadline precedence,
callback consumption, WinHTTP behavior, proxy/TLS policy, budgets, or release
gates; source/fake checks do not establish live runtime behavior.

## Future-only worker progress snapshots (2026-12-11)

The separately authorized v10 result remains **NOT ACCEPTED** and is recorded in
the [sanitized v10 worker-progress follow-up](../reports/front-quality-p0-1-phase-c-v10-worker-progress.md).
Its worker completion counters do not localize progress through the SOCKS
handlers or the origin TLS/HTTP exchange. A future candidate may use private
failure-evidence schema v5 with each worker's fixed `last_stage` and
`first_error_stage` copied immediately before cleanup and again after cleanup.
These three worker snapshots are independent reads, not one cross-worker atomic
instant. `first_error_stage` means the last marker when the worker returned
`Err`; it is not an I/O, protocol, or root-cause classification. `None` does
not mean success, and an error first recorded in the later snapshot does not
by itself prove cleanup caused it. The consumed v10 schema-v4 record is
unchanged.

This diagnostic leaves worker I/O and protocol bytes, completion counters,
deadlines, owner behavior and release gates unchanged. Fake tests and source
review do not validate live phase progress or establish runtime acceptance.

## Future-only sidecar-readiness sub-stages (2026-12-11)

The separately authorized v11 run (source `90aea647`) failed earlier than v10:
its primary stage was `sidecar_ready` with `winhttp_trace` null, so no WinHTTP
operation began. That stage previously collapsed three distinct `Err` exits —
the sidecar had already exited, the readiness window expired while it stayed
alive, or readiness was reached — into one value. All three workers were still
blocked in their accept loops with zero completed requests, which is consistent
with no inbound connection ever arriving but does not by itself prove it.

A future candidate may record `sidecar_exited_early` when `try_wait` observes an
exited child, and `sidecar_unready` when the 3-second readiness window elapses
with the child still alive. These are fixed diagnostic enums only. The
readiness window, poll interval, connect timeout, worker I/O order, protocol
bytes, completion counters, owner protocol and release chain are unchanged.
`sidecar_ready` itself remains for a readiness-path failure that is not one of
the two exits above.

Recording a sub-stage localizes where the fixture stopped; it is not a cause
classification and does not attribute the failure to the sidecar binary, its
configuration, the loopback path or any external proxy. The consumed v11 record
is unchanged, and no live result or acceptance is implied by this source change.

## Future-only sidecar exit observations (2026-12-11)

The WorkBuddy-reported 2026-12-11 Australia/Perth v12 record used source
`4a78ce1c75edff552f25b00216646df6754dcbf8`; Root reviewed its retained receipts
without rerunning it. The recorded stage was `sidecar_exited_early` before a
WinHTTP operation and the trace was null. The readiness poll observed a
terminal child, but the prior evidence did not retain `ExitStatus::code()`. This
differs from
the v10 Send/deadline failure recorded in
[the v10 worker-progress report](../reports/front-quality-p0-1-phase-c-v10-worker-progress.md).
The v12 outcome remains NOT ACCEPTED and is summarized in
[the v12 exit-observation report](../reports/front-quality-p0-1-phase-c-v12-exit-observation.md).

A future-only failure-evidence schema v6 may record spawn state, fixed poll
phase/outcome, the first terminal observation retained by this recorder, its
optional numeric exit code and fixed zero/nonzero/unavailable class, and the
actual `kill_attempted` fact. The observation phases are readiness, listener
ownership checks, cleanup before a kill attempt, and cleanup after a kill
attempt. “First” means first captured by this recorder's existing call sites;
it does not claim the earliest system-wide termination observation.
`try_wait -> Ok(None)` means only that poll returned no terminal status; a
readiness window ending after that poll does not establish the child state at
the deadline, and a window ending before any poll is recorded distinctly. A
null `first_recorded_termination` means this recorder did not retain a terminal
observation; a null `exit_code` inside a non-null termination means a terminal
status was observed but the numeric code was unavailable. A code observed after
a kill attempt is not evidence the kill caused that exit.

All five existing `try_wait` call sites in `phase_c.rs` are wrapped in place,
without adding polls or changing their order. The existing stdin, stdout, and
stderr remain null; no pipe, reader thread, dependency, command argument,
environment, budget, protocol, owner, or success-gate change is included. Exit
codes are diagnostic facts only and do not classify a cause or establish
runtime acceptance. The consumed v12 schema-v5 record remains unchanged.

## v13 front SOCKS target encoding correction (2026-12-11)

Root's retained v13 record showed the front worker failed at
`SocksConnectCheck`; it did not retain request-address or port bytes. Source
inspection explains a strict fixture mismatch without asserting a wire capture:
the fixture config sets both SOCKS proxy server fields to the same loopback
literal, and the landing proxy uses `connect-via: front`. In the pinned
sidecar source, the SOCKS converter carries `connect_via`, the outbound manager
registers a `ProxyConnector`, and that connector constructs
`SocksAddr::Domain(address, port)` for the next proxy's configured server.
The SOCKS client handshake serializes that `Domain` variant as domain ATYP and
the original domain bytes. The fixture previously expected the front request
host as raw IPv4 octets, so its strict byte comparison rejected the
source-defined domain form before attempting its fixed landing-listener dial.

The fixture now represents the parsed target as a typed IPv4-or-domain host
plus port. Its front expectation is the exact configured loopback domain and
landing listener port; its landing expectation remains the exact synthetic
origin domain and port. Unsupported address types, a different host, or a
different port remain failures. The target used for `connect_timeout` stays
the fixture's original bound loopback socket; the checker does not dial an
observed address. Pure tests cover the expected front domain form, wrong host,
wrong port, address-type confusion, unsupported ATYP, and the unchanged landing
domain target.

The seven relevant sidecar source files were byte-identical between the
candidate source copy and the clean sidecar checkout at revision
`2f62452678211746348b97e72fee0e78b8dc1b40`. This is source-derived reasoning;
the retained v13 evidence contains no target bytes. The v13 run remains NOT
ACCEPTED. This source fix and its pure tests do not retroactively accept it or
establish runtime success; another native run requires separate authorization.

## Future-only v14 fixture socket-closure evidence (2026-12-11)

The Root-retained v14 record remains failed: front and landing completion
counts were zero, origin completed once, and `sockets_shutdown` was false.
Cleanup also recorded a failed worker aggregate. Independent closure checks
reported the fixture resources absent and the four reserved loopback ports
rebindable, but those observations do not convert the worker or shutdown
failures into acceptance. The record used schema v6 and is not rewritten.

Source review found two bounded fixture issues. The origin server flushed TLS
`close_notify` and waited for peer closure without explicitly shutting down its
TCP write half. Separately, cleanup used short-circuiting `Iterator::all`, so a
first shutdown error prevented later registered sockets from being attempted.
These are plausible explanations for delayed relay completion and incomplete
shutdown evidence, not proof of the v14 runtime cause.

Future schema v7 records fixed shutdown attempt/success/exact-disconnected/
other-failure counts, terminal status, and owned-handle release. Cleanup now
attempts every registered socket in both the initial and post-join passes. A
terminal result accepts only syscall success or the documented raw Windows
`WSAENOTCONN` result; rawless `NotConnected`, reset, and other failures remain
failures. `sockets_shutdown` remains the strict all-calls-succeeded fact.
`sockets_terminal` and `socket_handles_released` are separate facts: release is
true only after workers joined and the registry was cleared and observed empty.
The fixture success gate uses those explicit facts while retaining all three
existing per-worker completion-count requirements. This is an explicit
test-fixture resource-contract correction, not a product-policy change.

The origin worker now requests TCP write shutdown after the TLS close-notify
flush and before waiting for peer close; any error still fails that worker.
Relay pump behavior, WinHTTP, budgets, owner behavior, and product code are
unchanged. This source-only change makes no new native-run claim and does not
retroactively accept v14. See the sanitized
[v14 relay closure report](../reports/front-quality-p0-1-phase-c-v14-relay-closure.md).

## v15 exact synthetic Phase-C closeout (2026-12-11)

The one reviewed v15 run passed the production-engine synthetic Phase-C gate.
It is bound to source `63db407a46752983311421791bc22e459eee0622` and sidecar
SHA-256 `bd90ec88d904dde98f9b9345cb6d8cc9ef56fcb3785e10e52fb9df28f0040772`;
the test/owner executable identities and one-use preparation/release chain
also matched the reviewed candidate. See the [sanitized acceptance report](../reports/front-quality-p0-1-phase-c-v15-acceptance.md).

The retained WinHTTP trace completed, the synthetic DER leaf pin and exact
fixed response gates passed, and all three workers completed exactly one
request. The owner success path requires the child terminal and Job active
count zero before returning its verified status. Cleanup joined successful
workers and confirmed socket terminal state and handle release. The strict
`sockets_shutdown` result remains `false`: 6 of 10 calls succeeded, 4 returned
exact `WSAENOTCONN`, and none had another failure. The synthetic config was
absent and four reserved ports were independently rebindable. A post-kill
nonzero child exit is recorded only as an observation; no cause is inferred.

This closes P0-1 only for the exact reviewed synthetic case. It does not
establish real-node or VPS behavior, P0-2, license clearance, installer
acceptance, signing, or release. Earlier failed attempts remain historical
evidence and are not rewritten.
