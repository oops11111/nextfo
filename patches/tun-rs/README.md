# tun-rs 2.8.16 helper-removal candidate (local review only)

Base: tun-rs commit `97eeaedbb76a9149d7445ec82de96ddbeffc9f9a`.
Current status: a local conflict-resolved git revert snapshot (`f998a78`) plus
the separate bounded-retry/fmt follow-up (`796bc56`); no public fork yet.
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

## Proposed Cargo integration (not applied)

The consumer is the separate clash-rs workspace, not Nextfo's root Cargo graph.
A reviewed fork must preserve the pinned source and publish a new exact commit
containing this candidate. Its clash-rs workspace root could then add:

```toml
[patch.crates-io]
tun-rs = { git = "<reviewed-fork-url>", rev = "<full-reviewed-commit>" }
```

These are deliberately unresolved placeholders, not executable recipe values.
Do not add them to product manifests. A local path patch may be used only in a
fresh private clash-rs source copy for validation. Both substitutions change
Cargo source identity and require a newly reviewed lock/active graph; the old
505-package/checksum evidence does not automatically apply. No extra package
or Windows feature is intended. Existing sock2proc-removal patch stays separate.

Fork creation/push and public Git-source integration remain gates. The archive's
standalone offline check cannot resolve cached `async-ctrlc`; the exact consumer
lock avoids that dev-only dependency and permits a private path-patched build.
See the decision record for actual outcomes and retained failures. No network
fallback was used. Build success is not runtime or ownership acceptance.

R2/R4, DLL material, final NOTICE/payload, signing and live acceptance remain
HOLD. This candidate neither proves GPL derivation nor clears source licensing.

## Original commit hunk disposition

Original [319409c](https://github.com/tun-rs/tun-rs/commit/319409c70675d889505d067b840036d3bc852166)
changed six paths. Every original hunk is accounted for below. A real local
git revert completed with conflict resolution; the separate follow-up adds v3
retry/fmt. Neither commit has been published in a fork.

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

## External workflow status

No fork URL or commit is fabricated. The available GitHub connector has no fork
creation/general authenticated POST operation. Local gh is installed but its
active keyring token was reported invalid by `gh auth status`. Connector read
access and Nextfo PR permissions do not establish upstream-fork permission.
Root opened the upstream repository in Chrome and observed Sign in / Sign up,
so that browser was logged out. No login or external write occurred. The CUA
takeover/kernel-assets attempt failed because its kernel assets path did not
exist. Browser authentication and a functioning takeover remain unavailable;
this observation does not establish fork write permission.
