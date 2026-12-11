# P0-2 W-ABI source feasibility

Date: 2026-12-11 (Perth). **W-ABI is not accepted; P0-2 remains HOLD.** This report records a bounded review of Microsoft API documentation and the existing unconnected Nextfo facts source. It does not authorize API use, capture, implementation, or a live test.

## Acceptance matrix

| ID | Requirement | Status | Evidence and limit |
| --- | --- | --- | --- |
| W1 | State source-backed contracts and their limits accurately. | PASS | Packet Monitor and ETW lifecycle facts below link to Microsoft references. They do not establish an end-to-end path witness. |
| W2 | A same-flow controlled witness preserves the actual-path goal and establishes flow identity, family/protocol coverage, event filtering, loss accounting, and endpoint ground truth. | PARTIAL / NOT ESTABLISHED | Exclusive wildcard-port reservation is a candidate for socket ownership, not proof of source-address identity or packet attribution. Packet Monitor source-to-interface mapping, capture filtering and UDP timing remain open. |
| W3 | ABI, OS range, callback/context lifetime and shutdown are reviewable before parser or fixture implementation. | FAIL | Packet Monitor is dynamically obtained from `Pktmonapi.dll`; reviewed references do not establish a supported minimum client OS, a unique interface identity mapping, or a callback-quiescence barrier for its data callback. Do not advance to W-pure for this candidate. |
| W4 | Preserve all P0-2 product requirements and failure-closed behavior. | PASS | This result does not replace actual-path evidence with routes, interface labels, proxy settings, or an all-Unknown result. No product behavior or requirement changes. |
| W5 | Keep this report bounded, private-data-free, linkable and whitespace-clean. | PENDING | Verify the two changed documents and required CI before merge. No product tests are applicable to this documentation-only change. |

## Stage record

- **Dependencies:** the accepted test-only witness design and the bounded Packet Monitor/NDIS ETW source reviews. Neither candidate is presumed implementable.
- **Scope and deliverables:** this report and a dated status update in the P0-2 plan. No source, dependency, API declaration, or production collector changes.
- **Verification:** check relative links, privacy and whitespace in both changed documents; Root reviews the exact diff and all triggered CI before merge. Product tests and native execution are not applicable and will not be run for this stage.
- **Acceptance:** W1–W5 above. Any undocumented identity, filtering, callback lifetime, OS/ABI or privilege prerequisite keeps the candidate rejected and P0-2 on HOLD.
- **Rollback:** revert these two documentation changes without changing the existing witness contract or product scope.

## Current source boundary

The existing [`nextfo-netwatch` fact collector](../../crates/nextfo-netwatch/src/fact_collector.rs) describes unconnected interface and route facts. It is not a detector or publisher and does not provide per-flow path evidence. Interface metadata, a default route, an OS-reported proxy setting, a sidecar interface label, or a WFP redirect flag alone cannot establish the physical path of the tested flow.

The earlier test-only witness contract remains a proposal. The sidecar does not yet expose its required reviewed pre-connect reservation and ready-ack hook. Winsock documents setting `SO_EXCLUSIVEADDRUSE` before binding; wildcard port-0 binding can reserve a port, but does not assert the packet's source IP before connection or first I/O. The same socket's later address must be correlated with captured flow evidence before any path claim. IPv4, IPv6-only, dual-stack, TCP and UDP need separate coverage; no profile has passed ABI or behavior validation. See Microsoft's [exclusive-address-use](https://learn.microsoft.com/en-us/windows/win32/winsock/using-so-reuseaddr-and-so-exclusiveaddruse), [bind](https://learn.microsoft.com/en-us/windows/win32/api/winsock/nf-winsock-bind), [IPv6 socket options](https://learn.microsoft.com/en-us/windows/win32/winsock/ipproto-ipv6-socket-options), and [dual-stack](https://learn.microsoft.com/en-us/windows/win32/winsock/dual-stack-sockets) documentation.

## Packet Monitor: documented limits

Microsoft's `EnumDataSources` describes component identifiers and optional GUID, address and hardware fields. It specifies different enumeration modes for selecting a data source and correlating stream components, but does not document a direct mapping from its component GUID or IDs to `NET_LUID` or `MIB_IF_ROW2.InterfaceGuid`. A field named `Guid` is not enough to assert that mapping.

The Packet Monitor API is obtained dynamically from `Pktmonapi.dll`; the reviewed API reference does not state a minimum supported client Windows version. Initialization requires administrator privileges and an API version argument. These facts do not supply an approved ABI declaration, supported OS range, or privilege policy for Nextfo.

`SetSessionActive(false)` documents that monitoring stops before it returns. `CloseRealtimeStream` documents removal of that stream and that packets are no longer observed on it after the call. The reviewed documentation does not establish that an already running data callback has completed, that no callback is in dispatch, or that the callback context may safely be freed immediately. The data callback is optional in the API, but is required by this candidate to observe packet records. A zero active-callback counter alone is not a documented no-new-entry barrier. `Uninitialize` closes the Packet Monitor handle; Microsoft's [CloseSessionHandle](https://learn.microsoft.com/en-us/windows/win32/pktmon/packetmonitor/nf-packetmonitor-packetmonitorclosesessionhandle) documentation warns that omitting session close can leak driver resources. These gaps mean callback/context reclamation is not established, not that it is impossible.

Packet Monitor stream metadata documents a timestamp based on `KeQuerySystemTime`, along with component and direction fields. That timestamp must not be treated as a monotonic QPC value without a reviewed conversion and generation/correlation contract. Documented direction metadata does not alone establish the required physical/virtual observation boundary.

## ETW alternative: partial lifecycle evidence, open collection contract

For a real-time ETW consumer, Microsoft documents that `ProcessTrace` invokes consumer callbacks and blocks until processing ends. `CloseTrace` can report `ERROR_CTX_CLOSE_PENDING`; this is not completion. The owner must retain callback context until `ProcessTrace` returns and its worker thread is joined. This gives a documented drain sequence without a hard return-time bound; timeout or a kill request cannot be treated as proof of terminal cleanup.

That lifecycle does not yet make NDIS ETW a valid witness. The reviewed material does not establish that the candidate provider configuration can narrow collection to one owned socket before unrelated packet data enters the consumer, nor the precise observation boundary for the candidate interface-index fields. Interface-index conversion primitives do not by themselves prove that an event represents physical transmission. Event loss, schema/version changes, IPv4/IPv6 coverage, session coexistence and source-to-interface mapping also remain gates.

No ETW session or capture was started for this review. Any candidate must use a separately owned session without taking over a reserved/shared logger, and must prove its provider configuration, privilege, version and loss behavior before implementation.

## Next stages and stop conditions

1. **W-ABI source resolution:** inspect a version-pinned, documented provider/API contract for pre-collection flow filtering, interface identity, event boundary/direction, loss reporting, callback/consumer quiescence, OS availability and privilege requirements. Reconcile TCP/UDP and IPv4/IPv6 separately. If any necessary property is undocumented or ambiguous, reject that candidate and keep P0-2 HOLD.
2. **W-pure:** only after W-ABI review passes, define API-free synthetic parsers/state helpers for the accepted fixed schema. Test malformed, missing, ambiguous, stale-generation and event-loss cases as Unknown. These tests cannot establish OS behavior.
3. **Isolated fixture:** only after separate source, privacy, ABI and implementation review, add the owned pre-connect hook and same-flow controlled witness. Any live capture requires separate explicit authorization and recovery planning.
4. **Ground truth:** separately authorize a finite controlled matrix with endpoint evidence and path controls. Route-only or interface-only observations cannot pass it.

Keep the full P0-2 requirement for evidence of the tested flow's actual network path. Do not substitute route classification, broaden capture when filtering is unavailable, treat Unknown as success, or infer successful cleanup from timeout, deactivation request, or kill attempt. No new dependency, feature, native code, system query, capture, or product change is part of this stage.

## Primary references

- [Packet Monitor overview and API availability](https://learn.microsoft.com/en-us/windows/win32/pktmon/pktmon)
- [PacketMonitorInitialize](https://learn.microsoft.com/en-us/windows/win32/pktmon/packetmonitor/nf-packetmonitor-packetmonitorinitialize)
- [PacketMonitorEnumDataSources](https://learn.microsoft.com/en-us/windows/win32/pktmon/packetmonitor/nf-packetmonitor-packetmonitorenumdatasources)
- [PacketMonitorSetSessionActive](https://learn.microsoft.com/en-us/windows/win32/pktmon/packetmonitor/nf-packetmonitor-packetmonitorsetsessionactive)
- [PacketMonitorCreateRealtimeStream](https://learn.microsoft.com/en-us/windows/win32/pktmon/packetmonitor/nf-packetmonitor-packetmonitorcreaterealtimestream)
- [PacketMonitorCloseRealtimeStream](https://learn.microsoft.com/en-us/windows/win32/pktmon/packetmonitor/nf-packetmonitor-packetmonitorcloserealtimestream)
- [PacketMonitorUninitialize](https://learn.microsoft.com/en-us/windows/win32/pktmon/packetmonitor/nf-packetmonitor-packetmonitoruninitialize)
- [PacketMonitorCloseSessionHandle](https://learn.microsoft.com/en-us/windows/win32/pktmon/packetmonitor/nf-packetmonitor-packetmonitorclosesessionhandle)
- [ProcessTrace](https://learn.microsoft.com/en-us/windows/win32/api/evntrace/nf-evntrace-processtrace)
- [CloseTrace](https://learn.microsoft.com/en-us/windows/win32/api/evntrace/nf-evntrace-closetrace)
- [ETW provider filter semantics](https://learn.microsoft.com/en-us/windows/win32/api/evntrace/nf-evntrace-enabletraceex)
