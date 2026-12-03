# Nextfo-only clash-rs build without process rules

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

This gate runs eight synthetic single/two-hop SOCKS/TUN profiles with `-t` only.
It must report one executed test, not zero selected tests. No tunnel or listener
is started. Nextfo renderer source/inputs are unchanged, so the same inputs
produce identical profile text; the gate separately checks patched-sidecar
acceptance. Neither observation proves live routing, performance or leak safety.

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
