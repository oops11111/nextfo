# Local tun-rs removal review checkpoint

## Current status: notice-follow-up candidate 8b9148b (2026-12-07)

The consumer candidate now pins `8b9148b4891c4b4676c7467d1a265b29b2f42527`
(merged fork PR #2), a notice-only follow-up to `670271e`; the consumer
manifest records the fresh locked/offline graph and build evidence. The
patches in this directory reproduce only up to `796bc56`; the notice
changes in 670..8b9148b are not in them. R2/R4 HOLD remains; this is not
provenance or legal clearance. The 670 checkpoint below is historical.

## Historical checkpoint: fork merged, consumer pin unchanged (2026-12-06)

[oops11111/tun-rs PR #1](https://github.com/oops11111/tun-rs/pull/1) is merged as squash commit [`670271e3302e735089ac867912d8747be8ca3c67`](https://github.com/oops11111/tun-rs/commit/670271e3302e735089ac867912d8747be8ca3c67). Its [final PR workflow run](https://github.com/oops11111/tun-rs/actions/runs/47646313177) completed successfully, **18/18 jobs**, on the final PR head; that head and the squash commit have the same tree. The merged tree removes `src/platform/windows/tun/adapter.rs` and `adapter_win7.rs` and retains `create_retry.rs`. These are source-tree/CI facts, not a provenance or legal clearance.

Nextfo's [consumer candidate](../clash-rs/tun-rs-git-manifest.json) still pins pre-merge revision `796bc563fb94b683763189f91d03d4db76749a6c`; it is not product-integrated or release-cleared. Final-pin consumer resolution was attempted with `cargo metadata --locked --offline --format-version 1 --filter-platform x86_64-pc-windows-msvc`, but exited **101** because the exact `bitrs 0.11.0` archive was absent from the authorized existing caches. The index checksum was known, but an index entry is not the missing archive. No tests, build or new binary were produced for the merged pin; earlier build/artifact records remain historical and are not relabeled as merged-commit validation.

This documentation update changes no patch, manifest, lock, graph or artifact hash. Source/notice, official DLL and final R2/R4 distribution gates remain **HOLD**. The OPEN/no-checks observations below are retained as pre-merge history and are superseded by this dated status only; they do not describe the current fork state.

## Historical pre-merge checkpoint

Date: 2026-12-05 (Perth). Nextfo base:
`f6e70a4e36ae681968e48e6f8184a9d90d19dac2` for the original review.
Nextfo candidate/evidence PR [#216](https://github.com/oops11111/nextfo/pull/216)
merged on 2026-12-05 (Perth) as
`481772cfbe1cc84d7af5ae9608afc98f214c755b`.
The candidate patches and evidence are public in Nextfo. As of 2026-12-06,
[oops11111/tun-rs PR #1](https://github.com/oops11111/tun-rs/pull/1) is OPEN,
not merged, head `796bc563fb94b683763189f91d03d4db76749a6c`; no GitHub checks,
commit statuses or PR reviews were observed. The public Git-source consumer
recipe was merged in Nextfo PR #218, but product Cargo/lock integration,
source/license clearance, official DLL permission and release/runtime acceptance
remain incomplete. R2/R4 HOLD.

## Historical review and communication boundary

The 2026-12-04 public review of tun-rs PR #34 and issue #33 found design
discussion about orphaned adapters, but no maintainer answer establishing the
disputed helper's provenance in the pages reviewed. This is a statement about
those public pages, not an assertion that a private answer does not exist.
No direct upstream query was sent in that review. Existing reports record no
outbound upstream contact; no venue, query date or unanswered direct request is
invented here.

- [PR #34](https://github.com/tun-rs/tun-rs/pull/34)
- [Issue #33](https://github.com/tun-rs/tun-rs/issues/33)
- [Original commit](https://github.com/tun-rs/tun-rs/commit/319409c70675d889505d067b840036d3bc852166)
- [Pinned source](https://github.com/tun-rs/tun-rs/tree/97eeaedbb76a9149d7445ec82de96ddbeffc9f9a)

The README hunk matrix and manifest describe v2. The generic create-retry
removal is an additional conservative choice, not part of the original commit.
Source-lineage uncertainty remains distinct from proof of GPL derivation.

## Disposable history experiment

Public HTTPS clone succeeded without write credentials. A disposable branch at
the exact pinned commit ran `git revert --no-edit 319409c70675d889505d067b840036d3bc852166`.
It returned 1: Cargo.toml, device.rs and tap/iface.rs content conflicts, plus
modify/delete conflicts for the two helper files. tun/mod.rs merged automatically.
Resolving those paths to the reviewed v2 candidate and deleting both helpers,
then `git revert --continue`, succeeded locally as
`f998a785a6ba6457a7439bda7fabf852a37aa9ce`.
This is a conflict-resolved semantic reversal with the explicitly noted retry
choice, not a clean automatic historical revert. At that checkpoint it was
local only; it is now published in the fork as the parent of 796bc56.
No disputed helper source is included in this report.

## Offline consumer resolution

A fresh archive of clash-rs `2f62452678211746348b97e72fee0e78b8dc1b40`
received the existing hash-bound no-process-rules patch. The v2 dependency was
provided solely through `cargo --config 'patch.crates-io.tun-rs.path="<private-copy>"'`;
no Nextfo/product workspace or original checkout was edited.

Standalone tun-rs resolution failed offline for `async-ctrlc`, which its fixed
manifest lists under dev-dependencies. As a dependency of the locked clash-rs
workspace, that dev dependency is not needed. The first locked consumer check
refused the expected source-identity lock update. A subsequent offline tree
query succeeded and mechanically removed only tun-rs's registry source and
checksum fields; package version/dependency lists stayed unchanged. This is a
new path-source lock identity, not reuse of the old registry checksum as proof
of modified source. Original and new locks are retained privately.

The command uses Windows x64, no defaults, features
`shadowsocks,aws-lc-rs,tun`, edges normal/build. A locked/offline consumer check
was then run. The corrected check from the upstream working directory exited
0 (2m55s), using installed Rust/Cargo 1.99.1 and the fixed upstream bootstrap
configuration. This is a type/API check, not a complete binary build or test.
The prescribed locked/offline detailed-release binary build is separate.

The initial check reached clash-bin/build.rs but failed with E0554 under the
outer Nextfo directory's Rust 1.98 stable configuration. The session ended 1.
Using --manifest-path does not load the dependency workspace's .cargo/config
or select its toolchain. The fixed upstream config explicitly sets
RUSTC_BOOTSTRAP=1 and its toolchain file pins installed 1.99.1. A corrected
check is run from the disposable source directory, preserving both files;
this is a wrapper/cwd correction, not a source or feature change.

## Optional retry assessment (public API contract only)

Fixed wintun.h's Create/Open declarations promise NULL plus GetLastError on
failure, without specifying a name-conflict/asynchronous-cleanup error subset
or a completion indication for pending cleanup. TunDevice::create maps a null
adapter immediately to io::Error::last_os_error, but other errors also arise
from event creation, DLL loading and later LUID-to-index lookup. It has no
typed stage discriminator. Consequently matching a raw code or ErrorKind alone
does not prove the failed operation is an ownership-safe transient name
conflict. The initial v2 assessment therefore introduced no delayed retries;
the later explicit v3 decision below supersedes that policy, not this API limit.

During this review Root checked the official
[Wintun api/adapter.c](https://git.zx2c4.com/wintun/tree/api/adapter.c?id=bfef136abfa1665c2592be09a7e383d646cdbe6e)
name-conflict ERROR_ALREADY_EXISTS origin for CreateAdapter. That narrow error
source check was not used to implement SetupAPI enumeration or orphan detection.
The retry policy implementation uses the Rust wrapper's immediate error capture,
the existing Win32 constant and an injected bounded create/wait loop; no C helper
algorithm or source text was copied. This is not a claim that the project or its
reviewers never inspected Wintun C source. The user's clean-room fallback was
not triggered: no replacement adapter-enumeration/orphan helper was implemented.

The existing product failure/retry surface remains: first_run.rs connect_finished
keeps Ready and displays Problem::Service on non-success, clearing busy without
writing completion; connect permits another explicit action only when Ready
and idle. model.rs maps ConnectFailed to LinkFailed and the explicit Retry
button. This is source evidence of a retry entry, not a test that these exact
new dependency errors propagate through a running sidecar/service. No new
name-specific public message or live retry success is claimed.

No binary was launched, installed or distributed. A successful check would
establish type/API compatibility only, not equivalent orphan handling, adapter
ownership, DLL clearance, live cleanup or R2/R4 acceptance.

## Subsequent validation outcomes

The prescribed command from that same private source directory succeeded:
`cargo --config '<path override>' build --locked --offline -p clash-rs --profile detailed-release --no-default-features --features shadowsocks,aws-lc-rs,tun`.
Exit 0, elapsed 5m40s. Resulting clash-rs.exe: 29,582,336 bytes, SHA-256
`7e665479c8de7b887e5b8f4470988c79d581d7fb6ba7db836c3dd474fafe1d49`.
The executable was not launched or copied outside its private build directory.

The separate local Git-source check used exact resolved revert commit f998a78
through a file URL in a fresh consumer copy. It failed offline because Cargo
could not checkout that uncached Git source. No network/cache bypass or claim
of Git-source integration success followed from that failed attempt. The later
public Git-source recipe and current fork state are recorded above; public fork
checks/reviews and merge remain absent.

`cargo +1.99.1 fmt --all -- --check` on the v2 dependency exited 1: extra blank
lines in device.rs/tun/mod.rs and GUID import order in tap/iface.rs. This is a
format failure at that historical checkpoint, subsequently corrected in v3.
Built v2 source and historical revert evidence remain
unchanged; formatting would require a new candidate/hash and corresponding
validation, not retroactive reuse of this exact executable hash.

## Follow-up policy decision (v3, separate local commit)

Root subsequently selected a narrower optional retry policy: only a NULL return
from the WintunCreateAdapter call with immediately captured raw code 183 may
retry, after 250ms and 500ms, at most three calls total. This is a deliberate
bounded policy choice, not a claim that the API proves conflict is transient.
OpenAdapter, event creation, DLL loading and LUID conversion are outside the
retry helper. No open fallback, SetupAPI classifier or ownership takeover is
introduced. Later non-183 error and the third conflicting error return directly.

Commit `796bc563fb94b683763189f91d03d4db76749a6c`, after the real resolved
revert, adds the injected std-only create/wait policy and fixes the three fmt
items. Its tree is `ab267422c01402f26a55d211cfe10f644bc49cf0`.
Cargo.toml is byte-identical to the resolved-revert parent. The v2 patch and
manifest remain historical; apply the separate follow-up patch for v3.
The base v2 patch SHA-256 is
`8d5b53714c72f7d5499df10e8344be781c389ca4f0874aeb5b9e1c745438c540`;
the v3 follow-up patch SHA-256 is
`1b734ec2966b81e0137282a4b409850e65ab094f6ed787912bec76bae7969f40`.
These map the upstream-to-v2 and v2-to-v3 transitions respectively; the v2
manifest retains its original source-hash scope.

Four pure Windows-host tests passed (0 failed/ignored), invoking only fake
create/wait closures through the actual helper source. They cover repeated 183
and exact call/wait order, immediate non-183 failure, success at each possible
attempt, and a later non-183 failure. No Wintun API or real sleep is executed.
Fmt/check passed on the history clone. Cargo clippy for the externally patched
package was unavailable under the consumer locked selection: specifying features
for a non-workspace package was rejected, and the corrected package-only query
required a lock update. No dev graph/version change was made to force it through.
The final v3 detailed-release build is tracked separately from v2 evidence.

Final v3 binary build exited 0 (2m50s), same consumer command/feature set with
the v3 path override. Artifact size 29,587,456 bytes; SHA-256
`0196ebebcacc375e9f529c01497db5e7541b7259766025bfd529165484270cf0`.
The final no-process-rules integration suite then passed 4/0/0 (exit 0), using
the actual v3 dependency. These tests cover process-rule parsing, not adapter
creation or retries. No candidate sidecar executable was launched.

A separate no-dependency std-only lint harness includes the exact new helper
source by path. `cargo +1.99.1 clippy --locked --offline --all-targets -- -D warnings`
exited 0, covering that helper and its tests only. It does not establish strict
clippy success for all tun-rs native files or the entire clash-rs workspace.
The complete dependency's Windows API/type integration is supported by the
consumer build, not by this limited lint harness. Local source/hash/diff checks
remain separate from public fork/CI, licensing or runtime gates.

## Independent local reproduction and current public state (2026-12-06)

Root independently reported four create_retry unit tests passed, and a local
clash-rs v0.10.12 locked/offline detailed-release build passed against this
fixed 2.8.16 candidate. The prescribed consumer build is:

```text
cargo build --locked --offline -p clash-rs --profile detailed-release --no-default-features --features shadowsocks,aws-lc-rs,tun
```

The source/override and build output remained in temporary copies, not the
Nextfo product workspace. The resulting executable is 29,587,456 bytes,
SHA-256 `0136B7BD72A2DE190BA3FBE7444C5D0F08BA271865C58767B2000E2E1EDDC0CA`.
It was not launched, installed or distributed. This is a separate reproduction;
the earlier artifact hashes and failures above are not relabeled or overwritten.
This documentation update ran no compiler, unit tests, sidecar or native API.

The [fixed branch](https://github.com/oops11111/tun-rs/tree/796bc563fb94b683763189f91d03d4db76749a6c)
and OPEN PR #1 contain the two reviewed commits. No GitHub check runs, commit
statuses or PR reviews were present when read; local tests/build success does
not substitute for those gates or prove unchanged orphan behavior. The already
merged [Nextfo consumer recipe](../clash-rs/tun-rs-git-manifest.json) is candidate
evidence, not product Cargo/lock integration or release approval. Source and
license uncertainty, official DLL distribution terms/bytes/notices, final
payload/signature and runtime/ownership acceptance remain separate. **R2/R4 HOLD.**
