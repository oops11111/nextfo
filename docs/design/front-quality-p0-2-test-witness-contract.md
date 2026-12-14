# P0-2 test-only same-flow path witness contract

Date: 2026-12-11 (Perth). Base: main `bd24e6a3daec6ee7d67771ac6ef2c903697543e9`.

**Design only. P0-2 remains NOT ACCEPTED.** This contract defines a candidate for a future isolated validation fixture. It does not add a production detector, privilege, runtime dependency, OS call, sidecar behavior, or live-test authorization. It preserves the full actual-path objective and all fail-closed measurement gates. An absent, ambiguous, stale, incomplete, or lossy witness is `Unknown`; it never counts as a direct result or measurement permission.

**Current direction (2026-12-12):** the primary fake contract is
provider-independent: an exclusive owned-socket reservation and matching
post-I/O tuple, independent endpoint receipt, and a qualifying same-flow
boundary observation. The Packet Monitor steps below describe an optional
provider path only. Missing Packet Monitor capability blocks that provider,
not the provider-independent core or a separately evaluated boundary source.
Privacy, attempt identity, readiness-before-I/O, independent evidence,
loss/failure handling, owned cleanup, and separate authorization for any native
experiment remain required. P0-2's full actual-path goal is unchanged.

## Bounded claim

For one test-owned measurement socket and one attempt, the fixture may claim only that: (a) before first connect/send, the reviewed child announced its process instance, socket identity, family, transport, exclusively reserved local source port and intended remote tuple over a private inherited control channel, explicitly leaving the local source IP unspecified; (b) the parent prepared a non-empty matching Packet Monitor constraint and same-generation component map before acknowledging that attempt; and (c) after connect/first I/O, the child resolved the actual source IP from that same socket, a matching packet header was validated against the resulting exact tuple at a named component boundary, and the independent controlled endpoint recorded the same test attempt. No path claim is made before that post-I/O validation. The report may summarize the observed boundary as a fixed enum such as `physical_nic_tx`, `virtual_adapter`, `other_component`, or `unknown`, plus counts. It does not claim universal absence of interception, an end-to-end route beyond the observation points, or the onward route from a front proxy to a nested landing/VPS.

When an optional front is selected, the Clash-RS profile places `connect-via` on the landing proxy and points it to the front. The observed host-side first hop is the front connection; the landing is a nested protocol destination. With no front, the first hop is the landing/VPS. A first-hop observation alone cannot establish the remote front's onward path.

## C1 — Exact actor, socket and attempt identity

1. The fixture binds every attempt to the exact test-sidecar child instance (PID plus process creation identity and verified executable identity), not a process name alone. The private control channel is an explicitly inherited handle restricted to the authorized child. Endpoint values are never carried in CLI arguments, environment variables, stdout/stderr or shared logs. The channel is not a public named channel. Child standard streams remain closed/null; diagnostics contain fixed enums/counts only.
2. Before any network connect or UDP send, the child creates the actual socket, applies separately reviewed `SO_EXCLUSIVEADDRUSE` semantics for its address family (including explicit IPv6 dual-stack policy), binds a wildcard ephemeral endpoint, reserves the assigned local port, and retains exclusive ownership of that exact socket. The preconnect announcement contains an in-memory `attempt_id`, family, transport, reserved source port, and exact intended remote IP/port; its source IP is explicitly `UNSPECIFIED`, not a fictional packet address. The parent installs a non-empty capture constraint for family, transport, reserved source port, exact remote IP and port, with no source-IP predicate. This narrowly identifies the exclusively owned attempt without binding to a physical NIC or forcing the measured route. Microsoft documents both the wildcard local-address limitation before connection and the exclusive-address behavior; those docs do not prove this exact socket lifecycle/profile works for the fixture. Public examples use `<EGRESS>`; any actual controlled-test endpoint is a separately reviewed test-owned input retained privately, never a production node or subscription URL.
3. Only after connect (TCP) or the first I/O that makes the datagram socket's local endpoint available does the child obtain the actual local address from that same socket. Before any path claim, the observer must correlate the buffered packet header's source IP and reserved source port, destination IP/port, family and transport with that socket and attempt. The exact socket handle cannot be replaced, retried silently or treated as advisory. If exclusivity, exact-socket ownership, endpoint retrieval or buffered-packet correlation is unavailable or ambiguous, return Unknown. Raw addresses/ports remain in memory for matching and are never serialized or logged.
4. TCP and UDP are separate coverage claims; IPv4 and IPv6 are separate coverage claims. A TCP/v4 pass cannot imply UDP, IPv6, or general protocol support. Every Happy Eyeballs/candidate-address socket attempt must get its own preconnect announcement and acknowledgement. Missing, duplicate, re-ordered, rejected or timed-out acknowledgements leave the affected attempt Unknown and do not permit it to connect/send. No unsupported protocol may be counted as covered.
5. This preconnect hook does not exist in the current Nextfo sidecar API. It requires a separately reviewed test-sidecar fixture or an upstream/socket-source change. Do not claim the current upstream sidecar already exposes a safe reservation hook, and do not mutate normal product socket behavior under this document.

## C2 — Capture readiness before first packet

1. Initialize a distinct Packet Monitor session. Enumerate sources with `showHidden=false` for selecting data sources and `showHidden=true` for correlating stream `ComponentId` values; map every hidden/duplicate alias to the same current-generation source. Never equate component ID with ifIndex/LUID. Match a source to an adapter only through a separately reviewed unique identity relation. If the source API does not provide a unique mapping to the observed adapter identity, preserve Unknown. See [PacketMonitorEnumDataSources](https://learn.microsoft.com/en-us/windows/win32/pktmon/packetmonitor/nf-packetmonitor-packetmonitorenumdatasources).
2. Build a non-empty narrow packet constraint for the announced attempt before acknowledging it: family, transport, reserved local source port, exact remote address and port. The local source-address field is intentionally unspecified until the child later queries the same connected/used socket and verifies the observed packet header against it. Packet Monitor constraints are ORed across entries, while fields within a constraint are matched together; activating with no constraints captures all packets. The fixture must fail closed if any required field is absent/invalid, the constraint list is empty, source-port exclusivity is unproved, a source map is missing/ambiguous, or the real-time stream is not ready. It must never activate an empty-filter session.
3. Only after the session, source map, exact filter and stream are ready may the parent send the private ready acknowledgement. The child may then issue the network operation on that same socket. Any source/stream/filter setup failure denies acknowledgement and leaves the run Unknown.
4. A Pktmon packet is not associated with a process by Pktmon itself; it is associated with this attempt through the private child-owned socket lifetime and the exact tuple validated after connect/first I/O. Optional ETW may independently cross-check TCP connect PID+tuple, but it is not required by default and cannot replace the component observation. ETW header PID alone is not accepted as process attribution.
5. If Packet Monitor API/session support, ETW alternatives, or the required OS version is absent/unsupported, do not fall back to all-packet capture or route-only evidence. Return Unknown.

## C3 — Bounded memory, observation loss and cleanup

- Capture only the constrained attempt. Real-time buffers hold raw packet bytes in memory; parser input is limited to the required IP/transport headers. Do not retain payload, emit raw addresses/ports, write PCAP/ETL, persist packet bytes, or log proxy configuration, node material, secrets or URLs. Truncated/malformed headers produce Unknown.
- Bound ring buffers, callback work, packet counts and observation window in the reviewed fixture policy. Read Packet Monitor missed-write/read counts and ETW event-loss counts when ETW is enabled. Any nonzero, unavailable, overflowed or unverified loss counter makes the attempt Unknown; observed absence is never a passing direct result.
- On stop, call `PacketMonitorSetSessionActive(false)` and require its success result before treating monitoring as stopped. Microsoft documents that monitoring stops before this call returns, but publishes no hard maximum duration. Closing stream/session APIs include void-returning calls; required closes must still run. A timeout, cancellation request or process kill does not prove native work terminal, callback quiescence, or resource release. Keep owner/context memory alive until callback quiescence is established by reviewed API semantics and observed state. If that cannot be established, retain pending ownership and report Unknown; do not detach, free callback state or report successful cleanup.
- Existing Packet Monitor sessions must not be taken over or stopped. If a separate owned session cannot be created, fail closed with Unknown. Exact API version, OS support, dynamic ABI, privileges/token, callback quiescence and teardown behavior remain gating reviews. Windows system DLLs are not bundled; no new binary/dependency is approved here.

## C4 — Independent ground truth without touching Clash Verge

The witness is useful only with a separately controlled endpoint receipt for the same test attempt. Future finite validation may cover:

1. A direct control: the operator-controlled environment establishes the expected path independently; the endpoint acknowledges the unique synthetic attempt marker; host capture observes the corresponding exact socket at the expected component.
2. A TUN control: a test-owned controlled TUN environment provides an independent expected non-direct condition; capture separately observes the original flow at its virtual component and the sidecar first-hop flow at its own component; the independent endpoint confirms the test attempt.
3. A dedicated controlled-proxy control: a proxy and endpoint owned only by the test fixture establish that the attempt was routed through that proxy. A system proxy setting alone is not ground truth. Do not inspect, stop, read, configure or bind this contract to Clash Verge.

The endpoint receipt is a fixed status/expected-class result, not an IP address. Host capture and endpoint receipt must bind to the same attempt independently of detector output. If either side is missing or disagrees, the row is missing/Unknown; do not retry-to-green. These finite controls test only the named fixture paths and do not prove absence of arbitrary interception outside the observed host/endpoint boundaries. No live matrix is authorized here.

## C5 — Candidate API facts and deliberate non-guarantees

The reviewed Microsoft Packet Monitor API is dynamically loaded and has no Windows SDK header/import library; `PacketMonitorInitialize` requires administrator privileges. `PacketMonitorCreateLiveSession` creates an independent session; `PacketMonitorAddCaptureConstraint` filters packet fields and an empty constraint set captures all; `PacketMonitorEnumDataSources` exposes source identifiers and optional identity fields; stream metadata reports component/edge/direction/time and missed-packet counters. `PacketMonitorCreateRealtimeStream` uses an in-memory ring buffer and warns that slow callbacks can miss packets. Deactivation stops monitoring before it returns, but no maximum duration is specified. Stream/session close calls do not by themselves prove a hard callback-quiescence deadline.

ETW's TCP/IP event schema can provide payload PID and endpoint tuple for documented TCP connect events, while event-header PID may belong to another logging thread. ETW adds shared session/permission/event-loss concerns and is an optional audit alternative, not a default requirement for broader capture. UDP schema/coverage must be separately reviewed. `IP_UNICAST_IF`/`IPV6_UNICAST_IF` select/query a socket's outgoing-interface policy, not an independent end-to-end path witness. `GetBestRoute2` is route evidence only. `SIO_QUERY_WFP_CONNECTION_REDIRECT_RECORDS` applies to an accepted redirected connection handled by a companion WFP redirect service; it is not a generic query for an arbitrary initiating sidecar socket. Missing redirect records never prove direct.

Primary references: [PacketMonitorInitialize](https://learn.microsoft.com/en-us/windows/win32/pktmon/packetmonitor/nf-packetmonitor-packetmonitorinitialize), [CreateLiveSession](https://learn.microsoft.com/en-us/windows/win32/pktmon/packetmonitor/nf-packetmonitor-packetmonitorcreatelivesession), [AddCaptureConstraint](https://learn.microsoft.com/en-us/windows/win32/pktmon/packetmonitor/nf-packetmonitor-packetmonitoraddcaptureconstraint), [EnumDataSources](https://learn.microsoft.com/en-us/windows/win32/pktmon/packetmonitor/nf-packetmonitor-packetmonitorenumdatasources), [CreateRealtimeStream](https://learn.microsoft.com/en-us/windows/win32/pktmon/packetmonitor/nf-packetmonitor-packetmonitorcreaterealtimestream), [SetSessionActive](https://learn.microsoft.com/en-us/windows/win32/pktmon/packetmonitor/nf-packetmonitor-packetmonitorsetsessionactive), [CloseRealtimeStream](https://learn.microsoft.com/en-us/windows/win32/pktmon/packetmonitor/nf-packetmonitor-packetmonitorcloserealtimestream), [CloseSessionHandle](https://learn.microsoft.com/en-us/windows/win32/pktmon/packetmonitor/nf-packetmonitor-packetmonitorclosesessionhandle), [TCP/IP ETW v4 schema](https://learn.microsoft.com/en-us/windows/win32/etw/tcpip-typegroup2), [TCP/IP ETW v6 schema](https://learn.microsoft.com/en-us/windows/win32/etw/tcpip-typegroup4), [system-trace session setup](https://learn.microsoft.com/en-us/windows/win32/etw/configuring-and-starting-a-systemtraceprovider-session), [StartTraceW limits](https://learn.microsoft.com/en-us/windows/win32/api/evntrace/nf-evntrace-starttracew), [IPv4 socket option](https://learn.microsoft.com/en-us/windows/win32/winsock/ipproto-ip-socket-options), [IPv6 socket option](https://learn.microsoft.com/en-us/windows/win32/winsock/ipproto-ipv6-socket-options), [exclusive address use](https://learn.microsoft.com/en-us/windows/win32/winsock/using-so-reuseaddr-and-so-exclusiveaddruse), [GetBestRoute2](https://learn.microsoft.com/en-us/windows/win32/api/netioapi/nf-netioapi-getbestroute2), [WFP redirect-record scope](https://learn.microsoft.com/en-us/windows/win32/winsock/sio-query-wfp-connection-redirect-records), [getsockname local-address semantics](https://learn.microsoft.com/en-us/windows/win32/api/winsock/nf-winsock-getsockname).

## C6 — Stages, evidence and release gates

| Stage | Dependency / scope | Deliverable and tests | Acceptance / stop |
| --- | --- | --- | --- |
| W-contract (this document) | P0-2 source review and official API docs | Test-only same-flow contract; no code/API call | Root review and doc CI only accept the contract text, not path detection. Contradiction or unsupported guarantee returns to HOLD. |
| W-ABI/source design | W-contract review; no runtime/API calls | Pinned Packet Monitor ABI/API-version/OS support, privilege and session-conflict contract; exact component-to-adapter identity mapping; sidecar preconnect socket hook; `SO_EXCLUSIVEADDRUSE` and IPv6 dual-stack semantics; same-socket post-connect endpoint retrieval and packet correlation; callback quiescence and teardown review. ETW/UDP coverage is a separately evaluated alternative. | Source/API review only. If exclusive source-port reservation or exact-socket post-connect correlation cannot be established without changing the measured route, or ABI/identity/cleanup remains unknown, stop as infeasible and keep HOLD. No helper code is written yet. |
| W-pure | W-ABI/source design accepted; API-free Rust only | Bounded parser/state helpers for synthetic IPv4/IPv6 TCP/UDP headers, exact tuple/attempt matching, source aliases, capture loss, readiness ordering and cleanup states; negative vectors for empty filters, missing ack, malformed/truncated packets, duplicate attempts, Happy Eyeballs omissions, ambiguous mappings, nonzero/unavailable loss and failed deactivation | Pure tests, fmt, strict clippy, relevant build and source review. Tests prove parser/state behavior only. No FFI, OS API, collector hookup, product gate, dependency or feature change. Any source-scope expansion stops for review. |
| W-implementation | W-pure and W-ABI review accepted; separate implementation release | One isolated test fixture implementation; no production detector wiring | Static and fake checks plus Root review/CI. No route-only shortcut, no Unknown-to-pass, no loosening of P0-2 actual-path goal. |
| W-native | W-implementation reviewed, separate live authorization and recovery/lifecycle plan | Finite controlled direct/TUN/test-proxy matrix with endpoint receipts, per-flow observations, loss counters and resource closure | Every row has independent same-flow endpoint and host evidence; any missing/lost/ambiguous/cleanup-unknown row remains HOLD. No retries-to-green, no Clash Verge interaction, no P0-2 acceptance from source/CI alone. |

Rollback: remove the isolated test-only fixture and keep the accepted P0-2 plan on HOLD; do not fall back to a route-only detector or broaden capture. This document does not authorize the next stage, a real address, a production landing URL, a live capture, service/WFP mutation, or runtime privilege.

## Status

Contract candidate only. It does not itself establish API binding, native operation or live authorization. P0-2 actual-path objective and no-leak/no-detach/real-cleanup/no-early-Stopped requirements remain unchanged; Unknown never passes.

## Provider-independent fake contract checkpoint (2026-12-12)

The test-only `provider_witness_contract` is a synthetic model layered beside
the earlier Packet Monitor-oriented fixtures. It has no production wiring,
native API, socket, ETW, or `PathEvidence` conversion. The separate PC1 fake
checks only exact-name lookup of `PacketMonitorInitialize`; a missing export
fails the Packet Monitor provider without falling back to `PktmonStart` or
`PktmonStop`. `GetProcAddress` integration remains NOT IMPLEMENTED / NOT RUN.

The provider-independent fake accepts only one externally supplied active
attempt/challenge/epoch context and a trace retaining the same exclusive
reservation, complete ready acknowledgement, and terminal state. Reservation,
announcement, matching readiness/filter acknowledgement, then first IO are
ordered; wrong ACKs do not increment the fake IO count. Cancel, timeout, or a
failed transition is retained and cannot be repaired into success. The final
candidate must match that trace, so a self-consistent old trace cannot be
replayed against another socket or a newer context.

The remaining legs are a post-IO observation on that same socket and concrete
tuple; an independent challenge-bound service receipt for the intended
transport/target (its observed peer may differ under NAT); and a separate
same-attempt/socket/epoch boundary fixture with both direction-correct positive
counter intervals and no loss. Each synthetic counter interval has an explicit
continuity input; only `SameGenerationNoReset` is accepted, and subtraction is
checked. Explicit `Reset`, `Wrap`, `Unknown`, missing, or zero-delta intervals
reject even if the numeric value rises. This fixture cannot detect an
unreported reset. Interface totals, ETW-only, route, GUID, and unknown
observations cannot replace the correlated-flow leg.

`CorrelatedFlowBoundary` is only a synthetic fixture assumption. No qualifying
real same-flow physical-boundary counter API has been identified, implemented,
or verified. Interface row counters are aggregate; TCP connection statistics
describe connection transfer/path metrics and do not establish physical NIC
crossing. Combining those observations does not create same-flow proof. ETW
remains auxiliary and does not prove a physical boundary. All protocol, tuple,
receipt, boundary, and lifecycle values in this module are fake inputs, not
measured Windows behavior. P0-2 remains **NOT ACCEPTED**.

## Offline P0-2 self-check

Build on the development machine with Rust 1.99.0. Run the resulting Windows
example with its one accepted argument. The Windows x64 test machine needs
the VC v14 x64 runtime (`vcruntime140.dll`) already installed. No DLL is
bundled and no Rust tools are needed on that machine.

```powershell
cargo build --locked --release -p nextfo-netwatch --example p02_self_check
.\target\release\examples\p02_self_check.exe --self-check
```

The example calls the same Rust fixture assertions as the unit tests. It opens
no sockets, loads no Packet Monitor provider and reads no user configuration.
The cases include a complete synthetic flow, a successful receipt belonging
to an attempt whose proxy upstream uses a different socket and tuple,
missing evidence, loss, cancellation, timeout and unknown helper cleanup.
A mismatched, stale or future readiness acknowledgement must prevent even
the first simulated I/O. No real helper is launched.

Exit 0 means the fixture expectations held. Exit 1 reports a failed assertion.
Missing, unknown or extra arguments return 2 without running the checks.
Only a fixed JSON summary is printed, for example

```json
{"mode":"SYNTHETIC","self_check":"PASS","live":"NOT_RUN","p0_2":"HOLD"}
```

A pass leaves actual-path acceptance on HOLD. This example cannot run a
live experiment or confirm any real route.
