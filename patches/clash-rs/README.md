# Nextfo-only clash-rs build without process rules

## Current notice-follow-up candidate (2026-12-07)

The staged consumer now pins tun-rs 2.8.16 at merged fork PR #2 revision
`8b9148b4891c4b4676c7467d1a265b29b2f42527`, not its pre-merge PR head.
The five file notices and `NEXTFO-MODIFICATIONS.md` preserve the uncertainty
about the historical audit trailer's identity/rights holder; they are not legal clearance.
Runtime code and manifest semantics match 670 after removing only the new notices.

Fresh clash-rs `2f62452678211746348b97e72fee0e78b8dc1b40` was hash-gated after
both patches. The implementation agent used an isolated public-cache copy and
isolated target, without copying user config/credentials or enabling prompts.
`cargo +1.99.1 fetch --locked` (no target) exited 0 with identical lock bytes;
bitrs/bitrs-macro 0.11.0 archives were already present and their locked checksums
matched; neither is active in the Windows normal/build tree. This is scratch-only
cache evidence, not a claim about the user's default/global Cargo cache.

Locked/offline metadata and target trees freshly produced 505 packages / 1,615
edges: after only the tun-rs revision remap, all package fields, features and edges
match the 670 projection. Tree-observed feature unions are used, not metadata
node feature unions. The ordinary tree has 1,635 lines; the no-dedupe feature tree
has 176,792. All 83 Git files and 493 active registry archives matched fixed identities.
Canonical LF patched lock SHA-256 is
`6c07a019480ed4829e655b1adcf7c1b6a62e1ccefe0e153319207cf64c32c669`.

No-process tests passed 4/4; the exact new retry source passed four fake tests,
helper-only strict clippy and fork formatting. The offline detailed-release build
passed using incremental reuse of this same-revision test compilation; whole-consumer
strict clippy is not claimed. New EXE: 29,773,824 bytes, SHA-256
`3285be2a097a08a629c4ecf3272ce33ac7a9693babe94ca1334e916e47cb1d6b`;
not executed/installed. Scratch evidence is retained for Root review, not reported cleaned.
See [exact commands/limits](../../docs/reports/release-r2-official-wintun-payload-review.md#notice-follow-up-candidate-8b9148b-2026-12-07).
The current manifest/hash/material/checker chain is refreshed together; 670 and
796 outcomes remain historical. Product integration, final payload/notices/DLL
terms and R2/R4 release gates remain HOLD.

## Historical 670 candidate source/validation notes (superseded)

The following section preserves earlier 670 checkpoint statements, including its
older static projection and Root's later local results; it does not describe the
current 8b candidate or relabel those old outcomes as a new validation.


The superseded 670 candidate applied the then-current version of `2f624526-tun-rs-git.patch` after
the original no-process patch below. That patch version added a workspace-root crates.io override
for tun-rs 2.8.16 at
`https://github.com/oops11111/tun-rs.git`, exact revision
`670271e3302e735089ac867912d8747be8ca3c67` (merged fork PR #1).
The original rebinding was **static source/lock/hash evidence only**. Both complete Git trees
have 82 blobs; 81 are identical, including Cargo.toml, LICENSE and create_retry.rs.
Only device.rs differs, by the reviewed Clippy simplification. The two helper
files remain absent; no package version or feature declaration changes.

**Root's later 670 checkpoint observation: locked fetch, offline tree and offline
detailed-release build succeeded; focused offline tests passed (4 no-process +
4 retry fake), not the full test suite or runtime acceptance.** The prior exit-101
missing-archive attempt remained historical failure evidence; it did not describe
that later 670 resolver/build result. Root subsequently populated the user-local default Cargo
cache (path omitted), without setting an independent CARGO_HOME,
verified the exact archives and completed `cargo fetch --locked` successfully:

| Input / observation | Exact binding and limit |
| --- | --- |
| bitrs-macro 0.11.0 archive checksum | `896dc69748b78a3bc4b815084e15cb51efdedc22a6d0ef5a443f6bd5e92af89a` |
| bitrs 0.11.0 archive checksum | `ad65ba2eda683a8486f72c13f0e1f5afbaa99ccd08029e6a72b1cf46ef0f0309` |
| Patched Cargo.lock SHA-256 | `2e9f66f4097bd4f864c2390d52f2de7c59a1462b270cd44a5404b4fb3626417b`; canonical UTF-8 LF (CRLF normalized), not the raw Windows file hash |
| Toolchain / host / features | Cargo 1.99.1; Windows x64; defaults disabled; `shadowsocks,aws-lc-rs,tun`; isolated target in the scratch source tree; user-local default Cargo cache (path omitted) |
| `cargo tree --locked --offline` | Success with explicit `--target x86_64-pc-windows-msvc`; Root recorded 1,635 output lines, not a claim of 1,635 unique packages |
| Local detailed-release EXE | 29,588,992 bytes; SHA-256 `21934de8d67d6ef209fc06db08d179b6cb52c23d9a02c01258b9ef1e91734c38`; not executed or installed |

Root's successful tree and build commands were:

```text
cargo +1.99.1 tree --locked --offline -p clash-rs --target x86_64-pc-windows-msvc --no-default-features --features shadowsocks,aws-lc-rs,tun -e normal,build --prefix none --format '{p} | {l}'
cargo +1.99.1 build --locked --offline -p clash-rs --profile detailed-release --no-default-features --features shadowsocks,aws-lc-rs,tun
```

That build used the default Windows x64 host target, without an explicit
`--target`; the tree query explicitly selected Windows MSVC x64. These were
**local-cache-specific observations**, recorded in the
[merged source/payload report](../../docs/reports/release-r2-official-wintun-payload-review.md),
not a clean-cache reproducibility claim. No private path or raw receipt is published.
That 670 audit-record update added no new execution evidence; it recorded Root's prior results.

At that checkpoint, the machine-readable manifests recorded Root's local 670 fetch/tree/build
observations and preserved the earlier BLOCKED/NOT_RUN checkpoint explicitly
under historical_670_static_validation, with the missing-archive blocker also
retained in that 670 record's historical_blocker. Successful 796 evidence
remains unchanged under historical_validation, bound to that old source and
graph; it is not substituted for the 670 results above. Hash references and
the read-only integrity checker are updated together. The 670 selected JSON retained
the same statically rebound package/edge structure: its 670 tree validation
does not claim a regenerated/exported full metadata graph. Root subsequently
reported the focused 670 tests below; source/license/NOTICE review, product integration and final package
acceptance remain separate HOLD gates. No sidecar was run or installed.
That 670 candidate did not upgrade to upstream 2.8.20/a34a, add DLL embedding, or change Nextfo's
product dependency graph. The 670 fork candidate removed the two orphan helpers via a real
conflict-resolved revert and added only bounded CreateAdapter raw-183 retries.

At the 670 checkpoint, `manifest.json` retained the original patch/file hashes and pointed to
`tun-rs-git-manifest.json`, which binds the second patch, its before/after
Cargo.toml/lock and the then-selected 670 graph. Verify every original after hash
before applying the second patch; verify every second-stage after hash afterward.
When working below another Git repository, first initialize a separate Git root
in the disposable source directory: otherwise Git may filter patch paths relative
to the ancestor repository despite an exit-0 apply. Hash verification is mandatory.

The following reproduction block described the then-current 670 patch; use the
current pin/manifest in the first section for 8b. Set `$tunPatch` to that second
patch version and, after the original application:

```powershell
git apply --check $tunPatch
if ($LASTEXITCODE -ne 0) { throw "tun patch check failed" }
git apply $tunPatch
if ($LASTEXITCODE -ne 0) { throw "tun patch failed" }
cargo tree --locked --offline -p clash-rs --target x86_64-pc-windows-msvc --no-default-features --features shadowsocks,aws-lc-rs,tun -e normal,build --no-dedupe --prefix depth --format "{p} | {l} | {f}"
cargo test --locked --offline -p clash-rs --test nextfo_no_process_rules --profile detailed-release --no-default-features --features shadowsocks,aws-lc-rs,tun
cargo build --locked --offline -p clash-rs --profile detailed-release --no-default-features --features shadowsocks,aws-lc-rs,tun
```

Run from the upstream source directory so its pinned Rust 1.99.1 toolchain and
`.cargo/config.toml` (including upstream RUSTC_BOOTSTRAP) apply.
Root's actual run used the user-local default Cargo
cache (path omitted) and a scratch-source-tree target. Repeating offline checks
requires the exact fixed Git sources and locked registry archives already cached.
Do not refresh registries or update dependency versions. Every subsequent
graph/test/build query is locked/offline; commands here are reproduction
instructions; only the specifically recorded executions below are test evidence.

### Root-observed focused tests (2026-12-07, merged 670 candidate)

Root ran the exact `cargo test --locked --offline -p clash-rs --test nextfo_no_process_rules --profile detailed-release --no-default-features --features shadowsocks,aws-lc-rs,tun`
command: exit 0, 4 passed / 0 failed, 5m38s. A temporary pure Rust wrapper
compiled with `rustc --test` separately exercised the fixed fork's
`src/platform/windows/tun/create_retry.rs` with fake closures: 4 passed / 0 failed.
These are Root-reported executions, not a rerun by this documentation update.
No real network, Wintun/adapter, service or installation calls were made;
temporary source/target files were cleaned. This establishes only those focused
cases, not the full suite, live routing, source/license clearance or release
acceptance. The prior EXE identity is unchanged and was not executed or installed.

### Historical restricted one-time Git cache seed (796 only)

The commands and observed outcomes in this subsection describe the pre-merge
796 validation only. They were not rerun for 670 and do not authorize a new
network seed or downloading the missing archive in this static stage.

The validated bootstrap is a resolver-only seed, not `cargo fetch` against the
consumer workspace. Run it in a dedicated PowerShell 7 child shell with installed
Rust/Cargo 1.99.1. Set `$seedRoot` to a fresh private absolute directory and
`$cachedHome` to the existing, read-only audited cache source. Neither value is
committed. Only index/archive/Git cache directories are copied; do not copy
Cargo config, credentials or tokens. The later locked graph/checksum verification
still applies to every selected source; cached presence is not identity proof.

```powershell
$ErrorActionPreference = 'Stop'
if (Test-Path -LiteralPath $seedRoot) { throw "seed root must be fresh" }
New-Item -ItemType Directory -Path $seedRoot | Out-Null
$env:CARGO_HOME = Join-Path $seedRoot 'cargo-home'
$env:CARGO_TARGET_DIR = Join-Path $seedRoot 'target'
New-Item -ItemType Directory -Path $env:CARGO_HOME | Out-Null
foreach ($rel in @('registry/index', 'registry/cache', 'git/db', 'git/checkouts')) {
    $dest = Join-Path $env:CARGO_HOME $rel
    New-Item -ItemType Directory -Path (Split-Path $dest) -Force | Out-Null
    Copy-Item -LiteralPath (Join-Path $cachedHome $rel) -Destination $dest -Recurse
}
$seed = Join-Path $seedRoot 'git-seed'
$empty = Join-Path $seedRoot 'empty-registry'
New-Item -ItemType Directory -Path $seed, $empty | Out-Null
@'
[package]
name = "nextfo-fixed-git-cache-seed"
version = "0.0.0"
edition = "2021"
[workspace]
[lib]
path = "lib.rs"
[patch.crates-io]
tun-rs = { git = "https://github.com/oops11111/tun-rs.git", rev = "796bc563fb94b683763189f91d03d4db76749a6c" }
'@ | Set-Content -LiteralPath (Join-Path $seed 'Cargo.toml') -Encoding utf8NoBOM
'// Empty resolver root; never compiled or executed.' |
    Set-Content -LiteralPath (Join-Path $seed 'lib.rs') -Encoding utf8NoBOM
$env:CARGO_NET_GIT_FETCH_WITH_CLI = 'true'
$env:GIT_TERMINAL_PROMPT = '0'
$env:GCM_INTERACTIVE = 'Never'
$env:GIT_CONFIG_COUNT = '1'
$env:GIT_CONFIG_KEY_0 = 'credential.helper'
$env:GIT_CONFIG_VALUE_0 = ''
$emptySource = 'source.local-empty.directory="' + $empty.Replace('\', '/') + '"'
Push-Location -LiteralPath $seed
try {
    $env:CARGO_NET_OFFLINE = 'false'
    cargo +1.99.1 --config 'source.crates-io.replace-with="local-empty"' --config $emptySource --config 'registry.global-credential-providers=[]' tree --manifest-path (Join-Path $seed 'Cargo.toml')
    if ($LASTEXITCODE -ne 0) { throw "fixed Git seed failed; do not fall back" }
} finally {
    $env:CARGO_NET_OFFLINE = 'true'
    Pop-Location
}
```

Only this one operation permits network access, to read the fixed public fork
Git source through Git CLI. The seed has no dependencies; crates.io is replaced
with an empty local directory, credential helper/provider use is disabled, and
there is no product build/test. The expected unused-patch warning is acceptable
for this empty seed, not for the actual consumer. `metadata --no-deps` alone
does not resolve/fetch the patch and is not a substitute. Inherited offline mode
caused the retained initial exit101; the explicit seed override above produced
exit0. If any registry refresh, authentication or other source fetch is requested,
stop without removing these restrictions. Git may retrieve repository history
needed for the fixed revision; this is not proof of a minimal-byte fetch.

Close that child shell afterward. Reuse only its isolated CARGO_HOME/target in
the actual, hash-verified consumer source. All actual metadata/tree/build/tests
must use `--locked --offline`; never propagate the seed's temporary online mode
or local registry replacement to consumer resolution. No user/global cache is
written, and no private seed files or raw resolver output enter the repository.

At the earlier static 670 checkpoint, `audit/windows-x64-tun-git-selected.json` retained 505 packages/1615 edges
from the historical resolved 796 graph, with only its tun-rs source identity and
incident edge IDs statically rebound to 670. Its provenance/NOT_RUN status described that early checkpoint, not the later 670
results above or the fresh 8b validation in the first section.
Compared with the original registry-source graph, only tun-rs source identity
changes; windows-sys 0.61.2 loses
Win32_Devices_Properties from its active feature union. SystemInformation remains
selected through other dependencies. The old graph/inventory remain historical;
the 670 `audit/windows-x64-tun-git-material-delta.json` bound the Git LICENSE material
and references unchanged package identities without calling them legally cleared.
That static 670 material record used complete Git-tree object equality for the 81
unchanged blobs and the one declared device.rs change. It was not a new checkout
scan; the old 82-file checkout observation and identical LICENSE raw-byte hashes
retain their historical origin.
No sock2proc appears in the selected graph. No sidecar runtime or distribution
is authorized; R2/R4, actual DLL/payload/NOTICE/signature and live gates remain.

## Original no-process patch and historical evidence

This local build recipe is bound to upstream v0.10.12, commit
`2f62452678211746348b97e72fee0e78b8dc1b40`. Apply
`2f624526-no-process-rules.patch` only to a fresh checkout of that commit;
never to an installed binary or an unrelated working copy. No sidecar binary
is included or distributed by this repository.
`manifest.json` binds the patch and each affected source file using canonical
LF text hashes, so a CRLF working checkout does not change the source identity.

The patch removes `sock2proc`, its now-unused lock entries, the process matcher
module and the two process-rule variants/mappings. `PROCESS-NAME` and
`PROCESS-PATH` are explicit configuration errors, including inside NOT/AND/OR
and classical rule providers. It does not replace process lookup with `false`:
NOT would invert that result. A pure node-type check runs at `RuleType::new`
before composite construction, avoiding the router's later REJECT fallback.
Regex leaf payloads remain opaque, so a regex containing these words is allowed.

This deliberately removes an upstream feature. Do not use the patched binary
with arbitrary upstream process-routing configurations. Nextfo constructs its
own rule list: SOCKS uses MATCH; TUN uses AND/NETWORK/DST-PORT/MATCH. It does not
merge user rules or rule providers. No Nextfo renderer, model, dependency or
generated-profile policy is changed by this patch.

## Reproduce in a separate source directory

Use a fresh checkout, with the upstream LICENSE, NOTICE, toolchain and Cargo
configuration intact. The remote is now `Watfaq-legacy/clash-rs`; the original
Watfaq URL redirects there. Set `$patch` to this patch's absolute path.

```powershell
git checkout --detach 2f62452678211746348b97e72fee0e78b8dc1b40
if ($LASTEXITCODE -ne 0 -or (git rev-parse HEAD) -cne "2f62452678211746348b97e72fee0e78b8dc1b40") { throw "wrong source" }
git apply --check $patch
if ($LASTEXITCODE -ne 0) { throw "patch check failed" }
git apply $patch
if ($LASTEXITCODE -ne 0) { throw "patch failed" }
cargo tree --locked --offline -p clash-rs --target x86_64-pc-windows-msvc --no-default-features --features shadowsocks,aws-lc-rs,tun -e normal,build --prefix none --format "{p} | {l}"
cargo test --locked --offline -p clash-rs --test nextfo_no_process_rules --profile detailed-release --no-default-features --features shadowsocks,aws-lc-rs,tun
cargo build -p clash-rs --profile detailed-release --no-default-features --features shadowsocks,aws-lc-rs,tun
```

Offline commands require the pinned dependencies/toolchain already in the local
cache. Do not enable default/standard/TUIC features: the pinned upstream NOTICE
specifies GPL3 when TUIC is enabled. No dependencies are added. Lock pruning
removes sock2proc and nine otherwise-unused packages, without changing retained
package versions/sources/checksums. The normal/build Windows graph must contain
no sock2proc or incompatible license expression; missing upstream workspace
license metadata is covered by that pinned repository's LICENSE/NOTICE, not by
assuming every missing declaration is acceptable.

Specifically, the graph's two missing manifest-license entries are the local
workspace packages `clash-lib@0.10.12` (`clash-lib/Cargo.toml`) and
`clash-rs@0.10.12` (`clash-bin/Cargo.toml`), both with Cargo source `null`/path.
Their repository/version fields inherit this exact root workspace. Its
[LICENSE](https://github.com/Watfaq-legacy/clash-rs/blob/2f62452678211746348b97e72fee0e78b8dc1b40/LICENSE)
is Apache-2.0 and its
[NOTICE](https://github.com/Watfaq-legacy/clash-rs/blob/2f62452678211746348b97e72fee0e78b8dc1b40/NOTICE.md)
explicitly specifies Apache-2.0 without TUIC. These are not external packages
being assigned the root project's license; any new external package with an
unresolved grant remains a release stop.

The integration test targets the binary package's normal clash-lib dependency,
not clash-lib's full dev-dependency graph. It exercises actual strict config
parsing and real inline classical-provider initialization without a vehicle,
executor, network or file watcher. The provider future must complete on its first
poll. This does not test HTTP/file-provider transport or live packet routing.

For generated-profile compatibility, point `NEXTFO_CLASH_BIN` (child process
environment only) at the new local executable and run Nextfo's existing explicit
offline parser gate:

```powershell
cargo test --locked --offline -p nextfo-dataplane --test sidecar_profile_check clash_rs_binary_accepts_generated_profiles -- --exact --ignored --nocapture
```

This gate invokes the parser with `-t` only. It first requires exit 1 for
deliberately malformed YAML, then exit 0 for each of the eight synthetic
single/two-hop SOCKS/TUN profiles. Check that exactly one ignored test ran
and passed. The harness discards child output and reports fixed case labels
and exit status on mismatches. It creates the temporary directory and inputs
exclusively and fails on cleanup errors. This check starts no tunnel or
listener and does not establish live routing, performance or leak safety.

## Provenance and release boundary

The upstream clash-rs modifications retain Apache-2.0 LICENSE/NOTICE; no
sock2proc source is copied or replaced. The original sock2proc package lacks a
root license and manifest declaration, although its Windows/Linux platform
files carry MIT SPDX headers. Those headers do not establish a package-wide
grant for its common files. Removing the dependency avoids relying on that
unresolved grant; it does not retroactively clear existing binaries.

Record the patch SHA256, source commit, exact feature set/toolchain, effective
dependency graph, command exits and resulting executable hash before any later
deployment review. The upstream version banner alone cannot distinguish this
patched build from an unpatched v0.10.12 binary. Local build/test success is not
distribution approval: the remaining third-party notices, Wintun terms,
packaging/signing and authorized installation/live acceptance remain separate.

## Recorded local verification (2026-12-03, Windows x64)

- Source commit above, Rust/Cargo 1.99.1; effective normal/build graph 505
  packages, no sock2proc or incompatible license expression found. No new lock
  packages; ten packages removed. The two missing license fields are the exact
  same-repository workspace packages identified above.
- Four process-rule integration tests passed under detailed-release; the exact
  build command above exited 0 (normal cache reuse after the tests, not a claim
  of a clean rebuild). Upstream `/threads:0` linker-option warnings remain.
- Nextfo renderer tests: 23 passed. The explicit ignored parser gate executed
  one test covering eight generated profiles, all accepted. Nextfo production
  sources, fixtures and Cargo inputs are unchanged; renderer Git blob remains
  `2d7aa08abf238f46522561cf86b39741430adf84`.
- Patch SHA256:
  `3f4933e642c02dc2d0b73a01b0f40e1fa677b57f09d467ca5c053d74a0c4f18f`.
  A separate fresh-source replay applied the patch, matched all seven source
  hashes, then reversed to the original whole-source bytes.
- Local executable: 29,595,136 bytes, SHA256
  `0b7aaec3c3765e518ebd160f9ab642c169a4c1a663be51c927619d7be1adde15`.
  This hash identifies the local test artifact, not an installed/distributed one.

Earlier attempts are retained as failures: default debug tests failed at MSVC's
PDB size limit before executing tests; the first detailed-release attempt failed
with disk-full error 112 before executing tests. Only this attempt's generated
debug cache was removed after its exact path was reviewed; all source and logs
were preserved. The subsequent detailed-release run above passed. Stable
rustfmt checked the changed files; upstream nightly-only formatting settings
were ignored with warnings. No incompatible license was bypassed, and no
installation, live tunnel, WFP mutation or sidecar distribution was performed.
