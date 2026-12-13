# tun-rs 2.8.16 helper-removal candidate (not release-cleared)

## Current status: notice-follow-up candidate 8b9148b (2026-12-07)

The [consumer candidate](../clash-rs/tun-rs-git-manifest.json) now pins
revision `8b9148b4891c4b4676c7467d1a265b29b2f42527` (merged fork PR #2), a
notice-only follow-up to merged revision
`670271e3302e735089ac867912d8747be8ca3c67`: runtime code and manifest
semantics match 670 after removing only the new notices. The consumer
manifest records the fresh locked/offline graph and build evidence for this
revision; see [the clash-rs candidate notes](../clash-rs/README.md). The
670/796 checkpoints below are historical and do not describe the current
pin. No product integration, license or release clearance; R2/R4 HOLD
remains.

Patch reproduction scope: the two patches in this directory reproduce only
up to `796bc563fb94b683763189f91d03d4db76749a6c`. The notice changes in
670..8b9148b (five file notices and `NEXTFO-MODIFICATIONS.md`) are not in
these patches and are bound only by the consumer manifest hashes.

## Historical checkpoint: fork merged, consumer pin unchanged (2026-12-06)

[oops11111/tun-rs PR #1](https://github.com/oops11111/tun-rs/pull/1) is merged as squash commit [`670271e3302e735089ac867912d8747be8ca3c67`](https://github.com/oops11111/tun-rs/commit/670271e3302e735089ac867912d8747be8ca3c67). Its [final PR workflow run](https://github.com/oops11111/tun-rs/actions/runs/47646313177) completed successfully, **18/18 jobs**, on the final PR head; that head and the squash commit have the same tree. The merged tree removes `src/platform/windows/tun/adapter.rs` and `adapter_win7.rs` and retains `create_retry.rs`. These are source-tree/CI facts, not a provenance or legal clearance.

Nextfo's [consumer candidate](../clash-rs/tun-rs-git-manifest.json) still pins pre-merge revision `796bc563fb94b683763189f91d03d4db76749a6c`; it is not product-integrated or release-cleared. Final-pin consumer resolution was attempted with `cargo metadata --locked --offline --format-version 1 --filter-platform x86_64-pc-windows-msvc`, but exited **101** because the exact `bitrs 0.11.0` archive was absent from the authorized existing caches. The index checksum was known, but an index entry is not the missing archive. No tests, build or new binary were produced for the merged pin; earlier build/artifact records remain historical and are not relabeled as merged-commit validation.

This documentation update changes no patch, manifest, lock, graph or artifact hash. Source/notice, official DLL and final R2/R4 distribution gates remain **HOLD**. The OPEN/no-checks observations below are retained as pre-merge history and are superseded by this dated status only; they do not describe the current fork state.

## Historical pre-merge checkpoint

Base: tun-rs commit `97eeaedbb76a9149d7445ec82de96ddbeffc9f9a`.
Current status (2026-12-06): the conflict-resolved revert (`f998a78`) and
bounded-retry/fmt follow-up (`796bc56`) are published in
[oops11111/tun-rs PR #1](https://github.com/oops11111/tun-rs/pull/1), OPEN and
not merged, head `796bc563fb94b683763189f91d03d4db76749a6c` on branch
`nextfo/tun-rs-2.8.16-revert-helper`. No GitHub checks, commit statuses or PR
reviews were present at this review; this is not a fork CI pass.
No Nextfo product manifest, lock or installed file is changed. A new private
sidecar was built for validation, not installed or run.
The base patch/manifest below retain their historical v2 meaning. The current v3
candidate additionally applies `796bc56-bounded-create-retry.patch`; its explicit
Root-selected policy and separate validation are in [decision-record](decision-record.md).

## Source identity and patch structure

`manifest.json` binds the published archive and canonical UTF-8/LF before/after
file hashes. The archive's `Cargo.toml.orig` equals the fixed upstream manifest
after newline normalization. Restore it as `Cargo.toml` when auditing the crate
archive; do not patch Cargo's registry-generated normalized manifest instead.

Apply `97eeaed-no-orphan-helper.patch` only after all before hashes match.
Then remove exactly the two `remove_after_patch` paths, checking their bound
before hashes first. Removal is an explicit part of the recipe, not optional.
The patch deliberately does not reproduce the disputed helper files as deleted
source text. Verify all after hashes and absence of removed files afterward.
Keep all remaining upstream files and LICENSE materials unchanged.

## Behavior decision

- Explicit same-name adapter: call the existing `TunDevice::open` signature
  including the logging flag. Return its error directly; never fall back to
  creation, overwrite or ownership takeover after open failure.
- No matching adapter: use existing `TunDevice::create`, GUID and logging
  arguments. In current v3, only WintunCreateAdapter returning NULL with an
  immediately captured raw ERROR_ALREADY_EXISTS (183) is retried, after 250ms
  and 500ms, at most three calls total. All other errors return immediately.
  Event creation, DLL loading, LUID conversion and OpenAdapter are not retried;
  there is no open fallback. This bounded policy does not prove transient
  conflict, ownership or synchronous orphan cleanup.
- Automatic naming still skips names already observed before attempting create.
  That enumeration is not an ownership proof or race-free reservation.
- Remove helper modules, export and their exclusive Windows features. Move
  the network-adapter GUID back into TAP iface.rs; preserve modern TAP/SetupAPI
  callers and imports. After helper removal no remaining device.rs use needs
  the GUID or its GUID type import.

This intentionally gives up the helper's orphan-name recovery behavior and the
old generic create retries. It is not behavior-equivalent orphan recovery.
The DLL queues its own cleanup asynchronously; this does not guarantee cleanup
before create/open returns, successful reopen, or permission to use another
actor's live adapter. No clean-room replacement helper is supplied.

## Consumer recipe status (not product integration)

The consumer is the separate clash-rs workspace, not Nextfo's root Cargo graph.
The reviewed [Git-source recipe](../clash-rs/README.md) and
[consumer manifest](../clash-rs/tun-rs-git-manifest.json) already bind the public
fork URL and exact revision above; unresolved placeholder URLs are not needed.
That recipe/evidence was merged in Nextfo PR #218, not merged upstream in tun-rs
and not integrated into Nextfo product Cargo/lock. The old path-source checks,
lock failures and v2/v3 artifacts below remain historical evidence, not a
replacement for the recorded Git-source graph.

Root's 2026-12-06 independent local reproduction passed four create_retry pure
unit tests and the clash-rs v0.10.12 locked/offline detailed-release build.
The new temporary artifact is 29,587,456 bytes, SHA-256
`0136B7BD72A2DE190BA3FBE7444C5D0F08BA271865C58767B2000E2E1EDDC0CA`.
It was not executed, installed or distributed. These are Root-reported local
results, not a new test run by this documentation change, public fork CI, or
runtime/ownership acceptance; details are in the decision record.

R2/R4, DLL material, final NOTICE/payload, signing and live acceptance remain
HOLD. This candidate neither proves GPL derivation nor clears source licensing.

## Original commit hunk disposition

Original [319409c](https://github.com/tun-rs/tun-rs/commit/319409c70675d889505d067b840036d3bc852166)
changed six paths. Every original hunk is accounted for below. A real local
git revert completed with conflict resolution; the separate follow-up adds v3
retry/fmt. Both commits were published on the fixed fork branch above;
the fork PR has since merged (see Current status).

| Original path/hunk | Later dependency or overlap | Candidate resolution |
| --- | --- | --- |
| Cargo.toml: two Windows features | #46 (`8fa58d1`) and #83 (`a6309fc`) migrate windows-sys; merge commits carry the same feature additions | Remove only Properties/SystemInformation; retain 0.61 and all unrelated features |
| device.rs: reorder imports/add helper import | Later DNS, bytes, RwLock and LUID imports | Remove helper import only; retain modern imports |
| device.rs: introduce shared GUID | Modern TAP #140 (`deacea7`) adds another GUID use in enable_adapter; helpers use it too | Both helpers removed; move constant/type import back to iface.rs. All remaining callers are in that same module, so no cross-module dependency requires its new location |
| device.rs: orphan branch around open | Debug log removed by `ae85778`; #69 (`bdea5a3`) changes open/create logging signature | Restore unconditional open for explicit existing name, retain five-argument open and error propagation; no open-error create fallback |
| tap/iface.rs: import shared GUID/remove local GUID | MAC/WMIC/netsh changes (`c844f54`, `a315f36`, `3060443`, `4005e51`), SetupAPI #140 and LUID #155 (`a91074f`) evolve surrounding imports/code | Restore local constant and GUID type, remove cross-module import; do not restore old import block, WMIC or bitfield implementation |
| adapter.rs: new file | #46 changes DEVPROPKEY import | Remove complete file, not an old revision of it |
| adapter_win7.rs: new file | `cc73862` clippy; #156 (`24bc81e`) fixes unaligned access | Remove complete file including later changes, no replacement implementation |
| tun/mod.rs: two module declarations and re-export | Later I/O/lifetime/logging changes in same module | Remove only these declarations/export, retaining all other modern implementation |

The generic create retry removal is an additional explicit conservative policy
choice, not a claim that this retry loop originated in 319409c. It is recorded
as historical v2 behavior; v3 adds only the explicitly selected call-local 183
retry, not restoration of the old generic loop.

## Exact local commit/patch mapping

- `97eeaed-no-orphan-helper.patch` plus the manifest deletion list maps the
  pinned upstream to resolved-revert v2 `f998a785a6ba6457a7439bda7fabf852a37aa9ce`;
  canonical patch SHA-256 `8d5b53714c72f7d5499df10e8344be781c389ca4f0874aeb5b9e1c745438c540`.
- `796bc56-bounded-create-retry.patch` maps v2 to v3
  `796bc563fb94b683763189f91d03d4db76749a6c`; SHA-256
  `1b734ec2966b81e0137282a4b409850e65ab094f6ed787912bec76bae7969f40`.
- The original manifest file hashes remain v2 hashes; they are not relabeled
  as v3 source or artifact hashes. Final v3 validation is recorded separately.

## External workflow status (historical)

At the pre-merge checkpoint the public fork existed at
<https://github.com/oops11111/tun-rs> with PR #1 OPEN and no
checks/statuses/reviews observed. PR #1 has since merged as `670271e` and
PR #2 as `8b9148b` (see Current status); this section is retained history
only and does not describe the current fork state.

Historical evidence remains: local gh authentication was invalid; Chrome
showed Sign in / Sign up, and the CUA kernel-assets/takeover attempt failed.
Those observations described the earlier attempt and do not establish the
current fork's CI, merge, write permissions or runtime acceptance.
