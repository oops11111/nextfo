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

## Apache contribution terms and exact package binding supplement

Reviewed: 2026-12-04; base main `101f2379b6c545c308a89fcab6f28fe525d7823e`.
This supplement distinguishes a traceable contribution/licensing path from
proof of original authorship or third-party rights.

[PR #34](https://github.com/tun-rs/tun-rs/pull/34) was submitted by GitHub
account luoffei and merged; its body links issue #33.
[Commit 319409c](https://github.com/tun-rs/tun-rs/commit/319409c70675d889505d067b840036d3bc852166)
adds both helper files, with original blobs
`9b4e31be48586436f38c19563dc5ff2997486ee0` (adapter.rs) and
`2e1f0bb19254e03dd69d71abd96924b64fc8a9b9` (adapter_win7.rs).
The same commit's [manifest](https://github.com/tun-rs/tun-rs/blob/319409c70675d889505d067b840036d3bc852166/Cargo.toml)
declares Apache-2.0; its [LICENSE](https://github.com/tun-rs/tun-rs/blob/319409c70675d889505d067b840036d3bc852166/LICENSE)
contains the Apache contribution terms. The reviewed PR body and issue-comment
response disclosed no explicit contribution exclusion or separate license;
this is a bounded observation, not proof that no other agreement exists.

Under official [Apache-2.0 §§1, 2, 5 and 7](https://www.apache.org/licenses/LICENSE-2.0),
intentional contributions default to Apache terms unless expressly stated
otherwise, subject also to separate agreements. Section 1 defines a contribution
as submitted by its copyright owner or an authorized submitter; §5 does not
independently prove that prerequisite for any third-party material. The license
also disclaims title/non-infringement warranties. The evidence supports a
traceable contribution path and the applicable default Apache contribution
terms, **not a demonstrated independent/original implementation or cleared
third-party provenance**. No legal conclusion is made.

The cached 2.8.16 archive independently hashes to the locked
`280a6cc03289f9254d9268eadd5712c476dbd7a47ef51aae86e8b9d0b45dcd43`.
Its two raw file SHA-256 values match the earlier table above.
Raw Git blobs are `d9e1485e419d6d7f66d40738ff9cb86fd5707445` and
`98b2444f0d7483597d125090e70031a1ba6c229f`; these archive files use CRLF.
Only after in-memory CRLF-to-LF normalization do their blobs exactly match
the pinned upstream files: `4a05ae81a947fc02d9f978d42d9738aff3b9cf4e` and
`be33ec2f6e91b16a90e5cdbed84fb817006810e0`. Thus normalized content matches;
raw byte/blob equality is not claimed. No cache file was rewritten or vendored.

At fixed endpoint 97eeaed, per-path history returned two commits for adapter.rs
(319409c, then 8fa58d1 Windows bindings update) and three for adapter_win7.rs
(319409c, cc73862 clippy, 24bc81e unaligned-read correction). Each response was
below the 100-item page bound and reached the addition; no rename was reported
in these reviewed paths. This supports the bounded history, not unseen branches.
The pinned [wintun.h](https://github.com/tun-rs/tun-rs/blob/97eeaedbb76a9149d7445ec82de96ddbeffc9f9a/src/platform/windows/tun/wintun.h)
still has GPL-2.0 OR MIT; that separate public-header option is not evidence of
a permissive grant over Wintun implementation files.

No GPL copying or independent authorship was established by this review.
Existing private-property/layout/control-flow correspondence and the static
Win7 predicate concern remain unresolved; similar functions/APIs alone are not
copying proof. **R2 and external Windows TUN distribution remain HOLD** pending
the residual provenance/right-to-submit evidence and other release gates.
No upstream contact, source/dependency change, vendoring, build or execution.

## Fixed Git consumer candidate (2026-12-06)

This supplement is a new consumer-source checkpoint; the preceding review's
no-change/no-build statement describes that earlier checkpoint only.
Nextfo base `2a4f0707464eb50f168db9d060d00eb056c05f82`.
The separate clash-rs workspace remains fixed to
`2f62452678211746348b97e72fee0e78b8dc1b40`/v0.10.12 and its existing
no-process-rules patch. A second [consumer patch](../../patches/clash-rs/tun-rs-git-manifest.json)
adds a real crates.io override for
[fork PR #1](https://github.com/oops11111/tun-rs/pull/1), exact head
`796bc563fb94b683763189f91d03d4db76749a6c`, still version 2.8.16.
No Nextfo product manifest/lock is changed and no source is vendored.

The fork contains the local conflict-resolved revert `f998a785...` followed by
bounded CreateAdapter retries/fmt `796bc563...`, as recorded in the
[reviewed decision record](../../patches/tun-rs/decision-record.md).
Both adapter helper files and their module/export/caller branch are absent;
the class GUID returns to TAP iface.rs while modern TAP/SetupAPI, windows-sys
0.61, I/O and logging signatures remain. Existing-name open failure does not
fall back to create. Only CreateAdapter NULL with immediately captured raw183
allows two waits (250/500ms), at most three calls. This does not prove a conflict
is transient or authorize ownership takeover. Original source-provenance
uncertainty is not reclassified as proven GPL derivation or independence.

### Complete bounded history and upgrade stop

Read-only local Git traversal covers all 352 commits in
`319409c70675d889505d067b840036d3bc852166..a34a1c256cc05a6427bce1c8085df858fe37b898`.
For Cargo.toml, Windows device.rs, tap/iface.rs, both helper files and tun/mod.rs,
`git log --full-history` finds 144 entries (ordinary path history gives 132).
First-parent diffs classify 94 manifest-only entries, 43 source entries and
7 merges without a net change in those paths; merge-parent/history coverage
is not silently replaced by the simplified log. Symbol searches and the fixed
endpoint confirm the helpers remain called upstream. Their two blobs are
unchanged from 97eeaed to a34a; there is no newly established provenance grant.

After 97eeaed, ten relevant entries require retaining the four version bumps
(`b2eea471`, `5bf46b3e`, `106cc2af`, `2214eb2b`), nix update `0173258b`,
Windows lock-poison recovery `ddd67857` (#233), prefix validation `16bd5dc0`
(#234), and the following distinct upgrade gates:

- [#243 / 2c5e2321](https://github.com/tun-rs/tun-rs/commit/2c5e23212b9d65671b2090e9babd6d9c2e0d9347):
  open/create DLL input becomes Option<&str>, WintunApi/logger owners replace
  the old loader owner, TAP net_luid moves to ffi, and optional memory-module
  0.5.1/module-registration plus embedded official DLL assets appear.
- [#244 / 9ea2f40b](https://github.com/tun-rs/tun-rs/commit/9ea2f40bd1350d19c723bf2b64739a3749e7e3fe):
  target-specific dependency scopes change; the Windows graph needs a new review.
- [#247 / a34a1c25](https://github.com/tun-rs/tun-rs/commit/a34a1c256cc05a6427bce1c8085df858fe37b898):
  windows-sys 0.61 becomes 0.101 and UseAutomaticMetric changes bool to u8.

These changes do not prove orphan helpers are necessary, but prevent treating
the 2.8.16 patch/build as a verified transplant to current upstream. This
candidate deliberately remains on 2.8.16; upgrading, DLL embedding or changing
the source graph is outside it and requires separate review. No build or
runtime test of a34a was performed.

### Resolver and evidence boundary

Source validation used a fresh isolated source root, CARGO_HOME and target.
Every original patch after-hash was verified before the consumer patch was
formed. One rejected nested-directory attempt had exit-0 Git path filtering;
its unchanged original-lock hash exposed the failure and none of its graph or
build output was accepted. The corrected source has its own Git root.

For cache preparation an empty resolver root used only the exact public fork
patch; crates.io was replaced with an empty local directory and credential
helpers/providers disabled. It fetched only the fixed public Git source.
Actual consumer metadata/tree/build/test operations then used locked/offline
resolution. There was no registry refresh/version update, installed-file or
service/WFP action, third-party proxy inspection or sidecar runtime.

The 1,065-entry lock changes only tun-rs's registry source/checksum to the exact
Git source. The [new selected graph](../../patches/clash-rs/audit/windows-x64-tun-git-selected.json)
has 505 packages and 1,615 edges; every version is unchanged and every edge
matches after replacing the tun-rs identity. Tree-observed host/target feature
occurrences are unioned per uniquely bound package; metadata supplies source,
checksum and edge-kind mapping, not its broader node-feature union. The sole
other feature difference is removal of Win32_Devices_Properties from windows-sys
0.61.2; SystemInformation remains selected elsewhere. No sock2proc is selected.

The [material delta](../../patches/clash-rs/audit/windows-x64-tun-git-material-delta.json)
binds all 82 fork tracked files to exact Git blobs and separately hashes its
root LICENSE. The old archive material inventory remains historical. Other
504 package identities/checksums stay unchanged; prior evidence is referenced,
not rerun or promoted to full source/license/NOTICE clearance. Material presence
and successful compilation are not a legal conclusion or final payload mapping.

Required release gates remain R2/R4 HOLD, actual DLL/third-party notices,
candidate/signature/payload binding and separately authorized live acceptance.

Recorded Windows x64 validation: Rust/Cargo 1.99.1 with upstream configuration;
locked/offline detailed-release build exit 0 (5m57s); actual no-process parsing
integration tests 4/0/0; exact Git-source retry-helper fake tests 4/0/0; changed
Windows sources rustfmt check and helper-only strict clippy exit 0. The latter
is a std-only fixture including the exact helper, not all tun-rs/clash-rs lint
coverage. The new binary is 29,774,848 bytes, SHA-256
`29cfe63560366ed872fd12b3c17c05463bd9a17a068997e8afe1e40a70c386d5`.
Build identity/commands and source-lock/graph hashes are in the consumer manifest;
private raw outputs, caches and binaries are excluded from the repository.
No sidecar executable, network data path, adapter creation or installed service
was run. CI and Root review remain required; local success is not acceptance
of runtime cleanup, source/DLL license compatibility or external distribution.
