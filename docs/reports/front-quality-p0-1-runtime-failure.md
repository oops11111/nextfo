# Front quality P0-1: bounded synthetic runtime failure

Date: 2026-12-03 (Perth). Source baseline: main `4ba3776`.
**P0-1 is NOT ACCEPTED. No HTTPS CONNECT data-plane result was obtained.**
The earlier [configuration-parse subgate](front-quality-p0-1-parser.md) remains
separate, limited evidence; its success does not override this failed run.

## Reviewed scope

One authorized case used the existing locally patched clash-rs v0.10.12 build,
upstream `2f624526`, with the reviewed [no-process-rules recipe](../../patches/clash-rs/README.md).
Its features remained `shadowsocks,aws-lc-rs,tun`, with defaults disabled.
The exact artifact and scratch source hashes were checked before launch.

A private Rust harness used only cached dependencies, with offline resolution
and a license-metadata review. It added no persistent Nextfo dependency.
The proposed path was an explicit WinHTTP named proxy, a loopback-only mixed
inbound, two synthetic SOCKS hops linked by `connect-via`, and a local TLS origin.
Both hops checked exact synthetic destinations before opening an outbound socket.
The certificate and private key existed only in memory; no global certificate
store change was made. WinHTTP retained hostname/date checks, allowed the
ephemeral unknown CA, and required an exact peer-certificate match before reading
the response body. This describes the reviewed harness, not successful execution
of those checks.

No real nodes, external requests, user proxy values, Clash Verge inspection,
service, WFP, installation directory or system-setting changes were in scope.
The configuration, harness, certificate material and raw receipts are not
published with this report.

## Single actual result

The one run began at 12:17:06.4080446Z; its owner recorded actual terminal state
at 12:17:07.1778893Z. Actual exit was **1**, with actual Wait and standard
redirected-stream completion. The fixed failure was `winhttp_send`.
The harness reported 579 ms elapsed, zero front-hop completions, zero landing-hop
completions, zero TLS completions, zero allowlist rejections and one loopback
connection attempt. These counters do not establish traversal or a completed
request. No retry was performed.

The failure record contains no underlying operating-system error code, so its
cause remains unknown. It does not prove a sidecar HTTP-inbound incompatibility,
a TLS problem, a WinHTTP policy restriction or a product defect. It provides no
data-plane timing or reachability acceptance.

## Cleanup evidence and limits

The cleanup aggregate remained **false**: worker-join outcomes were not all
successful. The owner confirmed the harness had actually exited and its owned
configuration was absent. Root subsequently performed read-only checks and
confirmed the harness process absent, no process named for the sidecar present,
and the configuration absent. These are post-run observations, not a successful
cleanup aggregate.

The agent's independent child-process query was denied. An independent check of
all four owned ports was unavailable; it is not marked passed. The reviewed
cleanup code attempts bounded termination/wait of its held child and owned-port
checks, but that source path cannot replace missing per-check execution evidence.

The original failure and cleanup limits remain unchanged. Further diagnosis or
another runtime case requires a separately reviewed bounded plan; none is
authorized by this report. P0-2 and N1–N4 remain gated. No product code changed.

## R3 follow-up: one valid attempt (2026-12-04)

The separately reviewed R3 synthetic follow-up had exactly one valid invocation.
It exited **1** and reported **accepted=false**. An earlier incorrect opt-in was
rejected before output-root creation; it did not count as a run. The one-run
claim remains retained, and the valid attempt was not repeated.

The worker's actual terminal state was confirmed. No `prepared`,
`create-sidecar-inflight` or `sidecar-started` record appeared. A subsequent
read-only check found the exact worker identity absent and the synthetic
configuration absent. These observations do not identify the worker's failure
stage or establish completed cleanup.

The owned ports were **not observed**. The supervisor's false-valued port and
configuration-absence fields were unobserved defaults on this path, not evidence
of an attempted rebind failure or an observed configuration-presence result.
The independent later configuration-absence observation does not retroactively
turn those fields into executed checks. **Cleanup is not accepted.**

There is no HTTP CONNECT, TLS or two-hop result from this attempt. The cause is
not established; neither the stage-record absence nor the exit code proves a
network, sidecar or product defect. Earlier failure evidence remains unchanged.

The [R3 offline diagnosis repair plan](../plans/front-quality-p0-1-r3-offline-diagnostics.md)
covers private diagnostic preparation only. It authorizes no runtime, dependency
or product change. Any next runtime requires a new plan, fresh reviewed
source/owner/input bindings and a specific one-shot release. **P0-1 remains
NOT ACCEPTED; P0-2 and N1–N4 remain gated.** Private source, artifacts, raw receipts
and configuration are not published here.

## Offline diagnostic preparation accepted (2026-12-04)

Under the R3 offline diagnosis repair plan, Step A mapped the existing producer
and consumer paths read-only. Steps B and C prepared private worker-stage,
actual-exit and authenticated per-owned-port diagnostics. Missing or invalid
observations remain NotObserved or Unknown. The reservation fact does not
establish that the sidecar bound a listener; a failed rebind does not establish
a leak or ownership. Diagnostic results do not change acceptance policy.

Root reviewed the private source differences and accepted this offline
preparation after validation: cargo fmt and its check exited 0; strict clippy
exited 0; **47 pure library tests passed, 0 failed and 0 ignored**, offline and
locked. The tests used pure/fake inputs. No cargo build, candidate executable,
runtime harness, sidecar, network, port operation or native operation was run.
Cargo, compiler and library-test runner processes are distinct from a harness
or sidecar launch. Dependencies, manifests and lock remained unchanged.

Source remains private and non-distributed. This section publishes no source,
configuration or raw receipt. R3's one-shot claim is retained; no runtime was
repeated. This is **not runtime acceptance**: cleanup, HTTP CONNECT, TLS and
two-hop traversal remain unaccepted, and **P0-1 remains NOT ACCEPTED**.

Any next runtime requires a separate plan, fresh source/artifact/input/owner
binding, Root review and a specific one-shot release. This offline acceptance
does not authorize that run or advance P0-2 or N1–N4.
