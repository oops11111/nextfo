# P0-2 isolated actual-path experiment plan

Date: 2026-12-11 (Perth). Status: design only; P0-2 remains **NOT ACCEPTED**.
This plan preserves the full actual-path quality objective. It is not a
production-detector design, an API implementation release, or authorization to
query an operating system, capture packets, start a sidecar, or run a live test.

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
