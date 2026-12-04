# tun-rs Windows TUN source provenance review

Date: 2026-12-04 (Australia/Perth)

## Scope and outcome

This is a source and license provenance review of the existing clash-rs v0.10.12
`tun` feature dependency. It does not add a Nextfo crate dependency, patch the
upstream checkout, build a binary, run a tunnel, or authorize distribution.

**Outcome: unresolved provenance hold for the Windows adapter helper files.**
The package-level Apache-2.0 declaration and the Wintun header's MIT alternative
are not enough to establish the provenance of all Windows Rust implementation
files. Do not distribute a TUN-enabled sidecar until the hold is resolved.

## Fixed artifact examined

- Upstream repository: <https://github.com/tun-rs/tun-rs>
- crates.io package: `tun-rs 2.8.16`
- Cargo.lock checksum: `280a6cc03289f9254d9268eadd5712c476dbd7a47ef51aae86e8b9d0b45dcd43`
- `.cargo_vcs_info.json` source revision: `97eeaedbb76a9149d7445ec82de96ddbeffc9f9a`
- Package metadata: `Apache-2.0`
- Cargo feature path: clash-lib `tun` enables optional `tun-rs`; the pinned lockfile
  resolves the crate above.

## Evidence inspected

The registry source copy was inspected locally. SHA-256 values:

| File | SHA-256 |
| --- | --- |
| `src/platform/windows/tun/adapter.rs` | `EEDF7E3E5238B0F169A49A8DE8DCE68509DB40FA23726B179E3354E3BA54BBE7` |
| `src/platform/windows/tun/adapter_win7.rs` | `0F8C9D26E1D04ADF693587483CD969EAE3C2A4F08EAFD048B6B2BB5FA6AAEBC1` |
| `src/platform/windows/tun/wintun_raw.rs` | `D32ED60A4C30CD0ACE1044AADBB77B195DA01756D2C7304F16D3AFE292DCADF5` |
| `src/platform/windows/tun/wintun.h` | `510A5984FBF73EFD21A61ADA60EDFE05E1A38A77C8C47F6D62E0AB1CDBDD460F` |
| `src/platform/windows/tun/wintun_functions.h` | `C76BD6438471775EB2F0C5CDFD04ACBB517AA346E3A8D71C473795648B2768C4` |
| `src/platform/windows/tun/bindings_x86_64.rs` | `1F20977E8B9B4EB449320754AA34C62D0EF0341F4A1944C55D87DD34A253E935` |

The bundled `wintun.h` begins with `SPDX-License-Identifier: GPL-2.0 OR MIT`
and a WireGuard copyright notice. That is a dual-license expression with an
explicit MIT option; the header is not GPL-only. `bindings_x86_64.rs` identifies
itself as bindgen-generated. If retained, the project must preserve the relevant
notices and use the permissive MIT grant for this header/binding path.

Wintun's official Git repository is <https://git.zx2c4.com/wintun>;
the GitHub `WireGuard/wintun` repository is a mirror. The official
[`api/wintun.h`](https://git.zx2c4.com/wintun/tree/api/wintun.h) carries the
same dual-license marker. The official
[`api/adapter.c`](https://git.zx2c4.com/wintun/tree/api/adapter.c) is marked
`GPL-2.0-only`. The tun-rs
`adapter.rs` and `adapter_win7.rs` implement Windows adapter enumeration and
orphaned-adapter handling in the same functional area. Similar purpose and
Windows API use do not by themselves prove copying. Conversely, the package-level
Apache-2.0 declaration does not establish that these Rust files were independently
written. This review did not find file-level source attribution or a maintainer
statement establishing their provenance.

Wintun's own site distinguishes its GPL source from separately licensed
prebuilt DLL downloads: <https://www.wintun.net/>. The DLL is not part of this
crate source review and must receive a separate distribution-license review;
this project has not bundled it in this audit.

## Gate and next evidence

The product constraint prohibits GPL code. Keep the TUN-enabled sidecar out of
external release until the two Rust helper files' provenance/license is
established from the exact pinned upstream revision. Acceptable evidence is an
upstream source attribution/license statement or a reviewable upstream change
that resolves the provenance. If they are GPL-derived with no permissive grant,
stop using this path. No dependency, source, or binary was introduced into the
Nextfo product by this review.

This is a technical provenance assessment, not a legal opinion or a finding of
infringement.

## Verification and acceptance

- Read the locked `tun-rs` package identity and checksum from clash-rs `Cargo.lock`.
- Read package metadata, `.cargo_vcs_info.json`, and the listed Windows source files
  from the cached crates.io package; recorded SHA-256 for each inspected file.
- Checked the Wintun upstream `api/adapter.c` license marker and the dual-license
  marker in `wintun.h` against the local cached header.
- Ran `git diff --check` for the documentation change; it passed. No code tests were
  applicable because no code or build inputs changed.

This review stage is accepted as a **provenance finding and release gate**, not as
license clearance. License clearance acceptance requires source/license evidence
for both Rust helper files and a separate license decision for any redistributed
`wintun.dll`.

## Fixed Win7 source comparison supplement (2026-12-04)

The fixed package/revision above includes helpers introduced by
[PR #34](https://github.com/tun-rs/tun-rs/pull/34), through
[commit 319409c](https://github.com/tun-rs/tun-rs/commit/319409c70675d889505d067b840036d3bc852166),
which links the orphan-adapter problem in [issue #33](https://github.com/tun-rs/tun-rs/issues/33).
That history supplies design context, not an independent-source or permissive-license grant.

The pinned [Rust Win7 helper](https://github.com/tun-rs/tun-rs/blob/97eeaedbb76a9149d7445ec82de96ddbeffc9f9a/src/platform/windows/tun/adapter_win7.rs)
and fixed [Wintun Win7 implementation](https://github.com/WireGuard/wintun/blob/bfef136abfa1665c2592be09a7e383d646cdbe6e/api/adapter_win7.h)
([official Wintun source](https://git.zx2c4.com/wintun/tree/api/adapter_win7.h))
use the same private owning-process property identifier, PID plus FILETIME
layout, and OpenProcess/GetProcessTimes stale-process check. The property GUID
is defined in the pinned Rust adapter module and the Wintun implementation.
The Wintun implementation's SPDX marker is GPL-2.0; the public header's MIT
alternative does not grant permission for that implementation file.

There is also a concrete behavioral difference: Rust process_is_stale returns
true when the queried and recorded creation times are equal, whereas Wintun
ProcessIsStale uses a nonzero memcmp result, meaning different creation times.
Both callers skip an entry when the stale predicate is false. Consequently,
a successful query for the same live owning process can reach the Rust
orphan-name match instead of being skipped. This is a **static inference of a
possible Win7 live-process misclassification**, not an executed reproduction;
no effect on a current Windows runtime or deletion outcome is established.

Shared identifiers and control flow raise a source-lineage concern but prove
neither GPL derivation nor independent implementation. Under Nextfo's no-GPL
policy, treat the selected helpers as an uncleared provenance risk until
verifiable independent-source/permissive-license evidence is available.
**External distribution of the Windows TUN sidecar remains STOP/HOLD.**
No upstream contact, code/dependency change, build, runtime or installation was
performed for this supplement.
