# R2: selected tun-rs fork and Wintun API boundary

Date: 2026-12-06 (Perth). Nextfo source baseline: `dc28e986021a40b00a57b6ab24e7f4534925a85a`.
**R2/R4 HOLD. This source map is not a legal or distribution clearance.**

Current selection update (2026-12-07): see the [8b9148b candidate section](#current-candidate-8b9148b-2026-12-07).
Earlier selection/PR/notice statements below, including their use of “current”, describe the dated 796/670 checkpoints, not today's candidate or a revocation of later evidence.


## Stage contract and selection

Dependencies are [M2](../m2-clash-rs-license.md), [M3](../m3-wintun.md), [binary terms](release-r2-wintun-binary-terms.md), and [PR #218](https://github.com/oops11111/nextfo/pull/218) (reviewed head `fbdebe96b430e25c853d0d19623fe31d9cb5f55f`, merged as `feccf8484f1ee73812cb1c69feeca42322ca34c6`). Deliverable/scope: map the fixed recipe's selected x64 source calls, removed helpers and remaining attribution limits. Validation is fixed public text/tree reading, manifest/graph consistency, links/privacy/whitespace; no archive/binary download, Cargo/build/tests/runtime/system action or maintainer contact. Acceptance is a reproducible source boundary with unknowns preserved, followed by Root review and required CI. Stop on identity ambiguity or incompatible-source evidence; never substitute source inspection for actual DLL/notice verification.

The current [recipe manifest](../../patches/clash-rs/manifest.json) records #218's review/merge/CI. Its [consumer manifest](../../patches/clash-rs/tun-rs-git-manifest.json) and [patch](../../patches/clash-rs/2f624526-tun-rs-git.patch) select `tun-rs` 2.8.16 at fork revision **`796bc563fb94b683763189f91d03d4db76749a6c`**, against clash-rs `2f62452678211746348b97e72fee0e78b8dc1b40`. The [recorded selected graph](../../patches/clash-rs/audit/windows-x64-tun-git-selected.json) has 505 packages/1615 edges; its incoming tun-rs normal edge is from clash-lib. Selected tun-rs features are `address-management`, `async`, `async_framed`, `async_tokio`, `blocking`, `default`, `futures`, `futures-core`, `tokio`; not `bindgen`.

This proves the recorded candidate recipe/graph selection, not current product Cargo/lock integration, an arbitrary executable's contents, or a newly resolved graph. Both manifests explicitly retain the non-integrated/non-release-cleared boundary.

## Consumer and fixed source map

All fork links below use that full revision. The [clash-lib manifest](https://github.com/Watfaq-legacy/clash-rs/blob/2f62452678211746348b97e72fee0e78b8dc1b40/clash-lib/Cargo.toml#L154) enables tun-rs async/framed under TUN. The [runner](https://github.com/Watfaq-legacy/clash-rs/blob/2f62452678211746348b97e72fee0e78b8dc1b40/clash-lib/src/proxy/tun/runner.rs#L155-L205) sets name/MTU, optional addresses and Windows GUID, then `build_async`; [framing](https://github.com/Watfaq-legacy/clash-rs/blob/2f62452678211746348b97e72fee0e78b8dc1b40/clash-lib/src/proxy/tun/runner.rs#L349-L352) wraps the resulting device. These runner paths are not modified by either recipe patch. Fork [builder](https://github.com/oops11111/tun-rs/blob/796bc563fb94b683763189f91d03d4db76749a6c/src/builder.rs#L1380-L1395) constructs/configures DeviceImpl before the async wrapper; [DeviceImpl](https://github.com/oops11111/tun-rs/blob/796bc563fb94b683763189f91d03d4db76749a6c/src/platform/windows/device.rs#L30-L115) defaults to L3 and separates Tun from L2 Tap.

The [x64 binding](https://github.com/oops11111/tun-rs/blob/796bc563fb94b683763189f91d03d4db76749a6c/src/platform/windows/tun/bindings_x86_64.rs#L320-L394) resolves exactly the following 14 DLL exports. All have corresponding public function typedefs in the [fixed public API header](https://github.com/oops11111/tun-rs/blob/796bc563fb94b683763189f91d03d4db76749a6c/src/platform/windows/tun/wintun.h), blob `6b7e0da1341cd3f8d17a465db5ffb5174ae58660` (GPL-2.0 OR MIT, already reviewed in M3). Resolution is distinct from conditional execution.

| DLL exports | Actual fork call sites / conditions |
| --- | --- |
| WintunOpenAdapter; WintunCreateAdapter; WintunGetAdapterLUID | [TunDevice::open/create](https://github.com/oops11111/tun-rs/blob/796bc563fb94b683763189f91d03d4db76749a6c/src/platform/windows/tun/mod.rs#L386-L529). Explicit existing name opens; open failure propagates. Create retries only NULL/raw 183, at most three attempts with 250/500 ms waits. |
| WintunCloseAdapter; WintunDeleteDriver | [adapter Drop](https://github.com/oops11111/tun-rs/blob/796bc563fb94b683763189f91d03d4db76749a6c/src/platform/windows/tun/mod.rs#L50-L62); DeleteDriver is conditional on delete_driver. |
| WintunStartSession; WintunGetReadWaitEvent; WintunEndSession; WintunGetRunningDriverVersion | [session enable/version](https://github.com/oops11111/tun-rs/blob/796bc563fb94b683763189f91d03d4db76749a6c/src/platform/windows/tun/mod.rs#L106-L145) and [session Drop](https://github.com/oops11111/tun-rs/blob/796bc563fb94b683763189f91d03d4db76749a6c/src/platform/windows/tun/mod.rs#L190-L200). |
| WintunAllocateSendPacket; WintunSendPacket; WintunReceivePacket; WintunReleaseReceivePacket | [packet send/receive](https://github.com/oops11111/tun-rs/blob/796bc563fb94b683763189f91d03d4db76749a6c/src/platform/windows/tun/mod.rs#L263-L315). |
| WintunSetLogger | [logger wrapper](https://github.com/oops11111/tun-rs/blob/796bc563fb94b683763189f91d03d4db76749a6c/src/platform/windows/tun/wintun_log.rs#L7-L10); open/create only install it when wintun_log is true. |

## Windows OS calls are a separate boundary

| Source surface | Classification and limit |
| --- | --- |
| L3 TunDevice event/wait, LUID/index/alias and DeviceImpl address/MTU/name operations | Windows synchronization/IP Helper/network configuration, not DLL exports. See [TunDevice](https://github.com/oops11111/tun-rs/blob/796bc563fb94b683763189f91d03d4db76749a6c/src/platform/windows/tun/mod.rs), [device methods](https://github.com/oops11111/tun-rs/blob/796bc563fb94b683763189f91d03d4db76749a6c/src/platform/windows/device.rs#L238-L517) and [ffi](https://github.com/oops11111/tun-rs/blob/796bc563fb94b683763189f91d03d4db76749a6c/src/platform/windows/ffi.rs). Their presence is not itself proof of forbidden DLL use or independent source authorship. |
| Retained tap/iface.rs and ffi SetupDi wrappers | L2 TAP device creation/driver selection/registry/device state/removal: [fixed TAP source](https://github.com/oops11111/tun-rs/blob/796bc563fb94b683763189f91d03d4db76749a6c/src/platform/windows/tap/iface.rs). SetupDiCreateDeviceInfoList/GetClassDevs/EnumDeviceInfo, driver-info/property/installer calls and DeviceIoControl are Windows APIs, not Wintun exports. DeviceImpl dispatch selects the separate L2 branch; compiled source presence does not prove runtime use by this L3 consumer. |
| Former adapter.rs / adapter_win7.rs | Absent from the [complete fixed recursive tree](https://api.github.com/repos/oops11111/tun-rs/git/trees/796bc563fb94b683763189f91d03d4db76749a6c?recursive=1) (`truncated=false`). Their orphan check, CM/private-property and owning-process branches are removed, not replaced by a new enumerator. DeviceImpl no longer calls them. Historical source concerns remain historical evidence, not current-file claims. |

Fixed blobs: DeviceImpl `1823b414f66cedc06da75cbe3466f2460610e70f`; tun/mod `5cdc020651c3ba58287cd5e372a604cbf8ecbf17`; x64 bindings `27c87d692fff7440d17501bd979fe7e413c5bac0`; ffi `306b1c911958971a173d140cad8eacf2131496ac`; tap/iface `e4e04231a8ce27e1e3840d4fdca30342416ed150`.

## Remaining gate

The map supports the narrow observation that the inspected x64 loader's Wintun symbol set is public-header-only and the two orphan helpers are removed in the selected recipe. It does not interpret whether every auxiliary OS operation satisfies the agreement's API-only integration condition, prove every retained fragment's authorship, or establish compliance of a final package. Retained TAP/OS source attribution and applicable header/tun-rs notices still need final material-to-payload mapping. Unknown lineage is neither proven GPL derivation nor proven independence.

Actual official DLL bytes/architecture/signature, unchanged notices/agreement payload and complete final integration remain the [separate binary distribution gate](release-r2-wintun-binary-terms.md). The [sock2proc source/removal gap](../m2-clash-rs-license.md#23-待处理sock2proc) is independent. R2/R4 and runtime/release acceptance remain HOLD; no candidate was launched or re-built here.

## Follow-up: candidate changed-source and notice readiness

2026-12-06; Nextfo base `ec4e067e8909da1d3d815d6f37a8fff5c266bd93`.
Dependencies: this fixed API map, #218's Git consumer recipe/material delta, upstream
`97eeaedbb76a9149d7445ec82de96ddbeffc9f9a` and candidate `796bc563fb94b683763189f91d03d4db76749a6c`.
Scope/deliverable: only the two fixed trees' named root materials and seven changed paths,
plus an evidence checklist against published Apache redistribution text. No fork edit,
source-origin re-audit, dependency graph rerun, final NOTICE or packaging change.
Validation: complete tree/diff, raw fixed text and object identities, official terms,
links/privacy/whitespace and Root/current-head CI review. Unknown notice/applicability stays
HOLD; identity mismatch or confirmed incompatible material stops that component route.

### Fixed source/material observations

The [candidate tree](https://github.com/oops11111/tun-rs/tree/796bc563fb94b683763189f91d03d4db76749a6c) has 82 blobs;
both recursive base/candidate tree responses were `truncated=false`.
Named LICENSE/NOTICE/COPYRIGHT inventory finds root LICENSE only in these trees.
[LICENSE](https://github.com/oops11111/tun-rs/blob/796bc563fb94b683763189f91d03d4db76749a6c/LICENSE)
is unchanged from base: blob `81825a2dd0f94f54f181f8372fdef9e8c8a27e1e`,
11,337 bytes, SHA-256 `71c1eb4a9b4476c4ce38f5d723fbdd3572a743fcc9338fa23a3c5b9d40a6547a`
as bound by the existing [Git-material delta](../../patches/clash-rs/audit/windows-x64-tun-git-material-delta.json).
That prior SHA observation was reused, not recomputed from an archive in this stage.

The [complete two-commit comparison](https://github.com/oops11111/tun-rs/compare/97eeaedbb76a9149d7445ec82de96ddbeffc9f9a...796bc563fb94b683763189f91d03d4db76749a6c)
contains f998a785's reversal followed by 796bc563's bounded retry, seven paths,
142 additions / 350 deletions. Removed-file hashes below are preimages, not candidate files.

| Changed path | Status | Git blob | Bounded source-notice observation |
| --- | --- | --- | --- |
| `Cargo.toml` | modified | `f14c4b8786de45d2cb1074b0c222380b1881d4a0` | Apache-2.0 declaration; no explicit fork-modification notice observed. |
| `src/platform/windows/device.rs` | modified | `1823b414f66cedc06da75cbe3466f2460610e70f` | No explicit fork attribution/modification notice observed in inspected file text. |
| `src/platform/windows/tap/iface.rs` | modified | `e4e04231a8ce27e1e3840d4fdca30342416ed150` | No explicit fork attribution/modification notice observed in inspected file text. |
| `src/platform/windows/tun/adapter.rs` | removed | `4a05ae81a947fc02d9f978d42d9738aff3b9cf4e` | Preimage identity only; absent from candidate tree. |
| `src/platform/windows/tun/adapter_win7.rs` | removed | `be33ec2f6e91b16a90e5cdbed84fb817006810e0` | Preimage identity only; absent from candidate tree. |
| `src/platform/windows/tun/create_retry.rs` | added | `3411b1e601e80292f548bc0489864b8d5862de4d` | New policy module/comment and fake tests; no explicit fork attribution/modification notice observed. |
| `src/platform/windows/tun/mod.rs` | modified | `5cdc020651c3ba58287cd5e372a604cbf8ecbf17` | No explicit fork attribution/modification notice observed in inspected file text. |

All five surviving changed/new files were read at the fixed head. The observations concern
explicit modification/attribution statements, not an automatic license-compliance test.
A code comment describing current behavior is not here assumed to be a prominent change
notice; conversely this audit does not declare the public fork unlawful. The new file is
separately identified rather than silently treated as an unchanged upstream file.
No prior copyright text is authored, guessed or replaced by this report.

### Published text versus delivery evidence

The [official Apache License 2.0](https://www.apache.org/licenses/LICENSE-2.0) §4 separately
describes providing the license, marking modified files, retaining applicable source notices,
and carrying applicable NOTICE attribution when the Work includes such a file.
This is a summary of published conditions, not a compatibility/applicability determination.

| Condition / boundary | Current evidence | Release readiness still required |
| --- | --- | --- |
| License copy | Exact root LICENSE exists unchanged. | Bind actual distributed source/object materials and recipient-facing license delivery. Source-file declarations alone do not establish complete release materials. |
| Modified-file notices | Changed paths and commits are reproducible; no explicit fork-modification notice was observed in the inspected files as described above. | Review prominent notice content/placement for the actual changed-source delivery. Git history and a separate Nextfo report do not by themselves prove what exported/distributed files carry. No notice patch is made here. |
| Retained attribution / NOTICE | No named NOTICE/COPYRIGHT file was found in these two fixed trees; that is only a named-file inventory. | Absence of that filename does not mean absence of attribution duties, embedded notices or third-party origin gaps. Retained TAP/OS/header source attribution and final applicability remain unresolved. |
| Removed helpers / added retry | Exact removals/addition are bound independently. | Removal does not establish provenance of all retained code or grant additional permissions; new-source authorship/notice delivery is not inferred solely from commit attribution. |

At this observation, [fork PR #1](https://github.com/oops11111/tun-rs/pull/1) remains OPEN,
unmerged at the fixed head, with zero Actions runs and zero check runs for that head.
This snapshot does not identify whether Actions is disabled; it is not a CI pass.
The existing consumer is still a **candidate recipe**, not formal product dependency
integration or permission to distribute a TUN package.

This evidence exposes a changed-file notice/readiness gap independently of the Actions
blocker; resolving it requires a separately reviewed source/material delivery change, not
a binary or live test. No final NOTICE is generated. Official DLL terms/bytes/signature,
other package materials, source permission, actual payload and **R2/R4 HOLD remain**.
No archive/binary download, Cargo/build/test, upstream contact, system or runtime action
was performed by this static audit; ordinary required repository CI is separate.

## Current candidate 8b9148b (2026-12-07)

Nextfo base `70887d2f62e6ec9092460f6d3d1f2ce8440417f0`. Dependencies are the merged
[consumer recipe](../../patches/clash-rs/tun-rs-git-manifest.json), its
[selected graph/material records](../../patches/clash-rs/audit/windows-x64-tun-git-material-delta.json),
[adopted R1 direction](../plans/release-r1-adopted-planning-baseline.md) and the
[official payload/source observations](release-r2-official-wintun-payload-review.md).
Scope/deliverable: refresh only this exact x64 source/API map and M3 pointer;
validation is fixed public objects, declaration/call-site matching and document
links/privacy/whitespace. No Cargo, build/test, binary download, installer or runtime.
Identity ambiguity stops the observation; source mapping never replaces final
payload/license applicability. Root reviews the exact diff and required CI.

The staged tun-rs 2.8.16 revision is **`8b9148b4891c4b4676c7467d1a265b29b2f42527`**,
merged fork [PR #2](https://github.com/oops11111/tun-rs/pull/2), not its pre-merge head.
The current graph's incoming normal edge is clash-lib, with features
`address-management,async,async_framed,async_tokio,blocking,default,futures,futures-core,tokio`;
`bindgen` is not selected. This is staged consumer evidence, not Nextfo product Cargo integration.
[Cargo.toml](https://github.com/oops11111/tun-rs/blob/8b9148b4891c4b4676c7467d1a265b29b2f42527/Cargo.toml)
blob `5dc06bf038ec2a16d394effba810146924ab9a86` declares 2.8.16, Apache-2.0 and
libloading 0.9, with no wintun-embed dependency/feature.

The [selector](https://github.com/oops11111/tun-rs/blob/8b9148b4891c4b4676c7467d1a265b29b2f42527/src/platform/windows/tun/wintun_raw.rs#L8-L17)
(blob `614109c357dd97c768629265ff3a43dbb42cc051`) uses pregenerated x64 bindings
for the selected target/features. The [loader](https://github.com/oops11111/tun-rs/blob/8b9148b4891c4b4676c7467d1a265b29b2f42527/src/platform/windows/tun/bindings_x86_64.rs#L320-L394)
(blob `27c87d692fff7440d17501bd979fe7e413c5bac0`) loads an external library and
resolves exactly 14 unique Wintun names at lines359–378, not embedded DLL bytes.
The fork [header](https://github.com/oops11111/tun-rs/blob/8b9148b4891c4b4676c7467d1a265b29b2f42527/src/platform/windows/tun/wintun.h)
and fixed official [api/wintun.h](https://github.com/WireGuard/wintun/blob/bfef136abfa1665c2592be09a7e383d646cdbe6e/api/wintun.h)
are the same blob `6b7e0da1341cd3f8d17a465db5ffb5174ae58660`; their fetched text also
matched. All 14 resolved exports have the following public typedef and source call sites.

| Resolved export | Matching public typedef | Calls at this exact revision |
| --- | --- | --- |
| WintunCreateAdapter | WINTUN_CREATE_ADAPTER_FUNC | tun/mod.rs:498, create path |
| WintunCloseAdapter | WINTUN_CLOSE_ADAPTER_FUNC | tun/mod.rs:61, adapter Drop |
| WintunOpenAdapter | WINTUN_OPEN_ADAPTER_FUNC | tun/mod.rs:417, open path |
| WintunGetAdapterLUID | WINTUN_GET_ADAPTER_LUID_FUNC | tun/mod.rs:422,514, open/create |
| WintunGetRunningDriverVersion | WINTUN_GET_RUNNING_DRIVER_VERSION_FUNC | tun/mod.rs:141, version query |
| WintunDeleteDriver | WINTUN_DELETE_DRIVER_FUNC | tun/mod.rs:63, conditional delete_driver |
| WintunSetLogger | WINTUN_SET_LOGGER_FUNC | tun/wintun_log.rs:9, optional logger |
| WintunStartSession | WINTUN_START_SESSION_FUNC | tun/mod.rs:119 |
| WintunEndSession | WINTUN_END_SESSION_FUNC | tun/mod.rs:125,201, failure/session Drop |
| WintunGetReadWaitEvent | WINTUN_GET_READ_WAIT_EVENT_FUNC | tun/mod.rs:123 |
| WintunReceivePacket | WINTUN_RECEIVE_PACKET_FUNC | tun/mod.rs:301 |
| WintunReleaseReceivePacket | WINTUN_RELEASE_RECEIVE_PACKET_FUNC | tun/mod.rs:313,318 |
| WintunAllocateSendPacket | WINTUN_ALLOCATE_SEND_PACKET_FUNC | tun/mod.rs:275 |
| WintunSendPacket | WINTUN_SEND_PACKET_FUNC | tun/mod.rs:285 |

Call-site sources: [tun/mod.rs](https://github.com/oops11111/tun-rs/blob/8b9148b4891c4b4676c7467d1a265b29b2f42527/src/platform/windows/tun/mod.rs)
blob `3239f4aacafa46c31e2aec92106663c414c103df`, and
[wintun_log.rs](https://github.com/oops11111/tun-rs/blob/8b9148b4891c4b4676c7467d1a265b29b2f42527/src/platform/windows/tun/wintun_log.rs)
blob `ea96c994f3219d3d995c98b911de4c7ca5fe8491`. Resolution/source references are not
proof that every call ran, a complete ABI audit or interpretation of PBL compliance.
Windows SetupAPI/CM/synchronization/IP Helper and separate L2 TAP operations are
OS calls, not additional DLL exports; their source/attribution is not cleared by this list.

The [complete fixed tree](https://api.github.com/repos/oops11111/tun-rs/git/trees/8b9148b4891c4b4676c7467d1a265b29b2f42527?recursive=1)
returns truncated=false and has neither adapter.rs nor adapter_win7.rs. The five
modified-file notices and [NEXTFO-MODIFICATIONS.md](https://github.com/oops11111/tun-rs/blob/8b9148b4891c4b4676c7467d1a265b29b2f42527/NEXTFO-MODIFICATIONS.md)
(blob `bdd5ef38f33cbdb9f34c67f55dc0bedbab6f3788`) identify fork changes but explicitly
do not establish the audit trailer's author/rights holder or cure that uncertainty.
Removed-helper historical provenance, retained auxiliary source attribution and
full applicable notices remain distinct unresolved questions; no new legal grant is inferred.

Selected distribution direction remains the official original-byte 0.14.1 DLL as
an independent side-by-side file next to its actual consumer, not embedded in a
Nextfo EXE, with the [full unmodified PBL text](../../licenses/wintun-prebuilt-binaries-license.txt).
This is the adopted plan/candidate, not evidence of an actual final MSI/payload.
Prior official DLL/signature observations remain bounded to the reviewed artifact;
actual final DLL/path/signature/payload binding, recipient-facing license delivery,
all applicable notices and whole-integration review are still required.
The independent sock2proc/other-material boundaries above and **R2/R4 HOLD remain**;
this stage downloads no DLL/ZIP and authorizes no distribution, installation or runtime.
