# P0-2 isolated actual-path experiment plan

Date: 2026-12-11 (Perth). Status: design only; P0-2 remains **NOT ACCEPTED**.
This plan preserves the full actual-path quality objective. It is not a
production-detector design, an API implementation release, or authorization to
query an operating system, capture packets, start a sidecar, or run a live test.

**Current direction (2026-12-12):** the primary fake contract is
provider-independent: exclusive owned-socket reservation and same-socket tuple,
independent endpoint receipt, and a qualifying same-flow boundary observation.
The Packet Monitor and C1/C2-specific steps below apply only to that optional
provider. Missing or unavailable Packet Monitor blocks that provider, not the
core or another independently reviewed provider. Privacy, identity,
readiness-before-I/O, independent evidence, loss handling, owned cleanup, and
separate authorization for any native experiment remain required. The actual-
path objective is unchanged.

## Objective and evidence boundary

The [same-flow witness contract](../design/front-quality-p0-2-test-witness-contract.md)
is a candidate for a test-only fixture. The [W-ABI review](../reports/front-quality-p0-2-wabi-feasibility.md)
records important gaps: reviewed Packet Monitor references do not establish a
component-GUID-to-interface-LUID relationship or a callback-context quiescence
barrier. The mapping below is therefore a testable hypothesis, not an assumed
API contract. Any successful conversion/round-trip can support an observation
only for that recorded profile and generation; it cannot establish a universal
mapping guarantee.

The experiment records one target Windows build, architecture, Packet Monitor
API version/capability, and the exact loaded API-module identity before making a
profile-specific claim. An undocumented global minimum client OS version is not
invented: capability on the recorded experiment build does not imply support on
other Windows versions. Current metadata APIs include
[ConvertInterfaceGuidToLuid](https://learn.microsoft.com/en-us/windows/win32/api/netioapi/nf-netioapi-convertinterfaceguidtoluid),
[GetIfTable2](https://learn.microsoft.com/en-us/windows/win32/api/netioapi/nf-netioapi-getiftable2),
[FreeMibTable](https://learn.microsoft.com/en-us/windows/win32/api/netioapi/nf-netioapi-freemibtable),
[ConvertInterfaceLuidToGuid](https://learn.microsoft.com/en-us/windows/win32/api/netioapi/nf-netioapi-convertinterfaceluidtoguid),
and Winsock [`getsockname`](https://learn.microsoft.com/en-us/windows/win32/api/winsock/nf-winsock-getsockname).
Their existence alone does not prove the candidate's full mapping or packet
observation semantics.

No current source hook or helper implementation is claimed. The existing
sidecar does not yet expose the proposed child-owned socket reservation and
parent ready-ack. NDIS ETW is not an automatic fallback; its per-flow filter and
observation boundary would require a separate reviewed design. Before a capture
can be activated, the exact API/ABI, memory
ownership, source mapping, filter behavior, privacy fields, and cleanup lifetime
must be reviewed. If those cannot be established for a bounded profile, stop the
candidate and retain P0-2 HOLD; do not substitute route-only assessment or
broader capture.

## Ordered stages

Each stage depends on written acceptance of its predecessor. Every stage that
invokes a native API, captures data, or starts a helper requires its own fresh,
explicit authorization. No batch authorization for E1–E3 is implied.

| Stage | Dependencies and scope | Deliverable and verification | Acceptance / stop |
| --- | --- | --- | --- |
| E0 — ABI, memory, privacy and lifecycle review | Existing witness contract and W-ABI findings. Source/document review only; no API calls. Treat component/interface mapping as a hypothesis. Record the exact proposed operation profile rather than assuming a product-wide OS minimum. | Reviewable ABI/API declarations, struct layout and calling convention, OS capability checks, privilege requirements, source-field map, callback ownership, stream/session shutdown order, privacy whitelist, and failure/cleanup state graph. Include `GetIfTable2` allocation ownership, row-layout/alignment handling, and `FreeMibTable` pairing. Identify an independently reviewable generation source from the existing generation contract; a helper nonce or matching before/after snapshots alone do not prove an atomic generation. Document session deactivation as stopping monitoring only; it is not a callback-drain barrier or a hard latency bound. Separately account for stream and session close semantics. | Accept E0 per exact operation profile. E1 needs only its metadata API/memory/identity prerequisites and its own review/release; E2 additionally requires the capture callback, stream/session, and owned-flow lifecycle to pass review. The GUID-to-LUID relation need not be presumed proven here; E1 is the observation that tests it. If E2 callback context cannot be retained safely through completion, or E2 resource completion cannot be observed, HOLD before capture work. If generation cannot be established, E1 may record a conversion observation only; it cannot claim a valid same-generation witness or P0 pass. |
| E1 — metadata-only interface observation | E0 accepted for metadata operations; separate implementation review and one-shot authorization before any metadata API call. No sidecar, packet capture, proxy, route, WFP, or DNS changes. E1 does not use the E2 stream/callback. | A narrowly owned helper converts the observed component GUID to an interface LUID, obtains one `GetIfTable2` snapshot, and round-trips the LUID to GUID. Associate the observation with the E0-reviewed generation source if it is available; do not treat a nonce or before/after snapshots as generation proof. Pure fake tests cover exact single match, missing row, stale/unproven generation, API failure, duplicate/ambiguous IDs, hidden/duplicate aliases, and mixed/union results. A separately released metadata-only observation records fixed enums/counts and distinguishes `conversion_observed` from `generation_valid`. | A unique round-trip is an observation for that profile only. It is a valid same-generation witness only when the generation source is independently established; otherwise generation status remains `Unknown`. Missing, mixed, ambiguous, duplicate, partial, stale, or failed evidence is `Unknown`; it is never coerced to physical/direct. Unsupported versions remain unclaimed. |
| E2 — exact-flow filter and callback lifetime | E0 and E1 accepted; source/ABI/flow and memory-safety review plus a separate code-stage release. The child socket hook is new work, not existing behavior. | Before first TCP connect or UDP send, the child reserves and retains its actual socket using reviewed per-family exclusive-address semantics, with explicit IPv6-only/dual-stack policy. It announces attempt identity, family, transport, reserved source port, and intended remote tuple through an inherited private control handle; source IP remains explicitly unspecified until observed on the same socket. The parent installs a non-empty exact-flow filter, validates the interface mapping, activates capture, and confirms readiness before ACK. Only after that ACK may the child connect/send. Missing or unknown readiness means no ACK and no traffic. After connect/first I/O, correlate the packet header to `getsockname` on that same socket and the attempt. Pure tests cover filter-empty rejection, mismatches, loss, alias ambiguity, timeout, callback/close races, and original failure preservation. | No broad capture followed by in-consumer discard. Unavailable/mismatched source IP, UDP endpoint still unspecified, loss, stale mapping, or ambiguous tuple means `Unknown`. A finite run with zero late callbacks does not prove a universal callback barrier. Do not free callback context or unload code based only on a close call returning. If a child-process-isolated helper is considered, retain its pinned code/API module and context through actual process exit, `Wait`/reap, and Job-empty observation; separately verify Packet Monitor stream/session resource completion. Process exit or a kill request alone is not resource-cleanup proof. If either lifetime or resource completion cannot be established, stop this candidate before E3. |
| E3 — controlled actual-path matrix | E2 source/tests accepted; independent endpoint/path ground truth and control conditions reviewed; separate one-shot live authorization and recovery plan. The operator prepares each control state under its own authorization; the fixture does not toggle it. | Preserve the existing [three-cell matrix](front-quality-p0-2-readonly-detector.md): clean physical/direct control, controlled system-proxy condition, and controlled TUN condition. Obtain three independent complete observations per cell, at most nine total. Bind each row to the exact attempt, host-side flow observation, detector result, and independent controlled endpoint/path evidence. | No retries-to-green. Full detection-capability acceptance requires the independently proven clean control to classify direct and each independently proven non-direct control to classify non-direct. Incomplete or unverified physical control is a missing row. Any false-direct or a clean direct control reported non-direct is a HOLD. Unknown on a proven non-direct row may support only the safety-refusal subgate, never detection capability; direct Unknown and missing/unknown ground truth cannot count as rows. Mismatched endpoint, lost/ambiguous flow, or unknown cleanup keeps HOLD. Only the tested profile/protocol/family is covered; untested combinations remain Unknown. This finite matrix is not universal proof against arbitrary interception. |

## Boundary and failure vectors

| ID | Input or event | Required result |
| --- | --- | --- |
| X1 | ABI, memory ownership, or cleanup prerequisites for a requested operation are unresolved. | Do not invoke that operation's API. An E2 capture-lifetime gap does not block a separately reviewed metadata-only E1; it does block E2/E3. |
| X2 | E1 GUID/LUID/table round-trip is absent, mixed, duplicate, ambiguous, stale, or fails. | Record `Unknown` for that profile; do not label it physical/direct. |
| X3 | E2 readiness, filter installation, interface mapping, or capture-active result is missing/unknown. | Send no parent ACK; child performs no connect/send. |
| X4 | UDP source endpoint remains unspecified after first I/O, or packet tuple does not match the same socket/attempt. | `Unknown`; no path claim. |
| X5 | Callback count is zero after a bounded observation window. | Record only that bounded observation; do not infer universal callback quiescence. |
| X6 | Any owned process, callback context, stream/session, socket, or capture resource has unknown cleanup state. | Stop; do not free/unload/detach or proceed to the next stage. |
| X7 | E3 lacks independent ground truth, exceeds nine observations, retries a failed row, or changes a control/profile mid-matrix. | Missing row or HOLD; no replacement attempt-to-green. |
| X8 | E3 reports direct for an independently proven non-direct path, or non-direct for the clean direct control. | HOLD; false-direct safety allowance is zero and the clean-control false-positive is not discarded. |

## Privacy, containment, and recovery

- Do not read, change, stop, or use Clash Verge configuration/processes/ports.
- Do not alter proxy settings, routes, DNS, WFP filters, or service state. Do not use a system-wide/default-route change to manufacture a control result.
- Capture constraints must be non-empty and established before activation. No global capture, empty-filter capture, or broad capture with unrelated packets discarded afterward.
- Raw adapter names, GUIDs, LUIDs, IP/MAC addresses, ports, packets, endpoint values, and process identifiers may exist only in the authorized fixture actors' ephemeral memory and the private inherited control channel needed for that attempt. Capture buffers must remain memory-only. They must not enter command lines, general environment values, logs, disk, or public evidence; public results contain fixed enums/counts and reviewed profile identifiers only.
- Any setup, API, identity, loss, callback, wait, or cleanup uncertainty stops the affected stage. Preserve `Unknown`; do not retry or widen the capture. Recovery is limited to the exact owned helper, stream/session, and sockets under the reviewed cleanup sequence. Do not detach, infer cleanup from a kill request, or free a callback context before the reviewed completion condition.
- If cleanup cannot be independently established, stop later stages and report the remaining owned resource status. No system repair or third-party process handling is implied.

## Verification and rollback

This design document can be accepted only for links, privacy, consistency, and
whitespace. Later E0 source review, E1 fake/metadata work, E2 exact-flow code,
and E3 native observations each require their own artifact, review, checks, and
stop decision. Source review, pure tests, CI, and one profile's metadata result
cannot by themselves satisfy actual-path acceptance. Reverting this plan and
its status note restores the prior design record; no implementation, release
gate, or product scope is changed by this document.

## API-free fake-contract preparation (2026-12-12)

The `nextfo-netwatch` test-only `pktmon_contract` module exercises a bounded
synthetic contract before any ABI/helper implementation. It has no FFI, unsafe
code, native API call, dependency, capture, or production `PathEvidence`
connection. Its results are named `PathObservation`; the former
`CompleteSyntheticWitness` evaluation in this module was removed (S-21) and
the provider witness contract is the only witness contract. Neither is actual
path evidence.

| Vectors | Fake inputs and check | Limit |
| --- | --- | --- |
| F1–F6 | Scripted bytes-needed/row/error responses, bounded and filled-byte layout projection to owned source IDs/GUIDs, partial/failed conversion, and buffer overwrite/drop. | Capacity or conversion alone does not validate an OS ABI, interface mapping, generation, or path. |
| F7 | Event sequence models close return, a callback entering after close, callback leave, simulated wait/reap, job-empty, and separate stream/session completion observations. | The sequence is synthetic; zero callbacks or fake Wait/Job values do not prove native quiescence or cleanup. |
| F8–F9 | Fake-received channel ID, one complete socket result, nonzero attempt/source/socket/channel identities, successful waited exit, concrete same-family addresses and nonzero ports; malformed/short-filled data is rejected. | A sufficient bytes-needed value does not establish a valid native layout. |
| F10–F13 | `PathWitness` correlates the same synthetic attempt/socket/tuple, direction-correct packet events at the declared boundary, and a distinct accepted service receipt. Missing or duplicate channel output, reused source identity, mismatched/incomplete socket or receipt, contradictory direction/tuple, nonphysical boundary, or invalid tuple evidence is rejected. Duplicate packet events alone are not rejected. | IPv4/IPv6 and TCP/UDP values are fixture shapes only; this adds no native protocol/family coverage. |

The module is not E0 ABI review, E1 metadata evidence, E2 capture/helper
implementation, or E3 actual-path testing. Those remain separate reviewed
stages with their own authorization and stop conditions; P0-2 stays
**NOT ACCEPTED**.

## Remaining gated work

The stages below link this API-free preparation to existing release plans; they
do not authorize implementation, installation, or live observation.

| Stage | Dependency and bounded scope | Deliverable and verification | Acceptance / stop |
| --- | --- | --- | --- |
| 1. P0-2 controlled witness experiment | Current pure fakes are preparation only. Requires reviewed ABI/helper stages, independent endpoint/path ground truth, and separate authorization for each native experiment. | Complete the existing direct/proxy/TUN matrix with the same-flow socket, packet, and endpoint witnesses; record fixed results and owned cleanup. | All required controls must be independently identified and correctly classified; false-direct, direct-control false-positive, missing ground truth, or unknown cleanup keeps P0-2 HOLD. |
| 2. ABI and isolated helper | The fake contract does not implement E0–E2. Review one operation profile, then separately implement metadata projection, owned socket/ready-ack, exact non-empty flow filter, and isolated helper lifecycle. | ABI/memory/privacy review, metadata and channel fixtures, helper source/CI review, then separately authorized native profile checks with Wait/Job/stream/session evidence. | No socket I/O before verified readiness. Unresolved ABI, ambiguous mapping, loss, callback lifetime, or resource completion stops before Stage 1. |
| 3. N1–N4 cancellation and side effects | P0 acceptance and dependency/cancellation boundaries in the [quality plan](front-quality-p0-2-readonly-detector.md). Production N1–N4 work is not implemented here. | Implement each dependent phase with cancellation/late-result behavior and focused regression coverage; preserve current system state on unknown results. | A phase cannot bypass P0 dependencies; unknown or late results must not be promoted to success or trigger unsafe side effects. |
| 4. Durable transaction and recovery | Existing manifest validator and in-memory synthetic transaction model are inputs, not a journal or installer. Requires approved package identity and service/upgrade/rollback decisions. | Implement real journal persistence, service upgrade, crash recovery, and rollback with fault-injection tests and isolated integration review. | Corrupt/unknown journal, pending side effect, or unconfirmed owner state remains HOLD; do not replay an unknown operation or report a clean recovery. |
| 5. Selected product graph and payload notices | Actual selected UI/CLI/sidecar/installer graph and candidate bytes; source-permission/notice mappings are bounded inputs, not proof of final recipient delivery. Work can proceed independently where its exact graph is known. | Bind each selected artifact and applicable notice to the final payload inventory using the [manifest contract](../../tools/payload-manifest-contract/README.md); preserve source permissions and recipient notices. | Missing applicable permission/notice, unresolved selected identity, byte mismatch, or incomplete payload mapping blocks that release path. Missing historical pins alone do not automatically block release when applicable permissions and notices are otherwise evidenced. |
| 6. Signing and clean-VM release acceptance | Stages 1, 3, 4, and 5 accepted; requires the approved signing identity and an isolated clean VM. | Verify the signed package, then record clean-VM install, startup/function, upgrade, uninstall, and rollback results. | Signing, install behavior, notices, or recovery not observed in the required environment remains unaccepted; no source fake or CI result substitutes for this external gate. |

## Current synthetic witness implementation (2026-12-12)

The `nextfo-netwatch` test-only modules now include the earlier F1–F13
Packet-Monitor-shaped fixtures and a separate provider-independent witness
model. PC1 simulates exact-name `PacketMonitorInitialize` lookup only; missing
initialization does not fall back to legacy exports. Actual
`GetProcAddress`/DLL integration is NOT IMPLEMENTED / NOT RUN. PC2 does not
depend on Packet Monitor and is still synthetic only.

The PC2 gate stores the fake exclusive reservation and full ready ACK, checks
attempt/socket/epoch/filter/stream before allowing first IO, and records
cancel/timeout/failure terminal state. The witness receives the current
attempt/challenge/epoch independently of the candidate records and binds the
trace, reservation, post-IO socket tuple, independent challenge-bound endpoint
receipt, and correlated boundary fixture. NAT may change the receipt's observed
peer; copying the client's socket tuple into the receipt is not required or
accepted as independent observation. Interface aggregates, ETW, route, and
GUID observations remain auxiliary. The synthetic boundary requires positive,
checked counter intervals in both directions. Each interval has a declared
continuity input; only `SameGenerationNoReset` is accepted. Explicit reset,
wrap, unknown, missing, or zero-delta intervals reject even when the numeric
value rises. The model cannot detect an unreported reset.

No actual same-flow physical-boundary counter API is identified or connected.
[`GetIfTable2`](https://learn.microsoft.com/en-us/windows/win32/api/netioapi/nf-netioapi-getiftable2)
returns interface rows such as
[`MIB_IF_ROW2`](https://learn.microsoft.com/en-us/windows/win32/api/netioapi/ns-netioapi-mib_if_row2),
while
[`GetPerTcpConnectionEStats`](https://learn.microsoft.com/en-us/windows/win32/api/iphlpapi/nf-iphlpapi-getpertcpconnectionestats)
describes connection measurements; neither, alone or combined, establishes
that packets crossed a physical boundary. ETW tuple events remain auxiliary.
The fake does not prove provider availability, ABI, readiness, interception
absence, cleanup, or a real path. The full P0-2 objective and all E0–E3/native
gates remain unchanged and **NOT ACCEPTED**. These source/test additions do not
authorize native Packet Monitor, ETW, capture, sidecar, or live-network work.
