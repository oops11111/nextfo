# P0-1 owner-launcher source preparation

Date: 2026-12-08. Base: `828d4f5f967a3887e54b282f981a34eacd693a9d`.
Status: **SOURCE_ONLY / NATIVE_NOT_ACCEPTED / P0-1_NOT_ACCEPTED**.

## Stage contract

Depends on the merged Phase C fixture and the
[owner-launcher acceptance matrix](../plans/front-quality-p0-1-owner-launcher.md).
Scope is the independent audit tool, pure lifecycle projections, fixture identity
bindings and plans. There are no new external packages, production requests or
service/SessionHost/WFP changes. Rollback is removal of this source-only stage;
old approvals are not migrated or repaired. A missing or mismatched identity,
unsupported lifecycle observation or unconfirmed termination refuses or remains
Unknown. No authorization is created or consumed by these checks.

## Source evidence

The tool accepts only the fixed service test harness naming rule and exact ignored
Phase C filter. Job flags must read back exactly KILL_ON_JOB_CLOSE; a one-entry
handle list carries that Job. Creation is suspended, followed by assignment and
exact membership confirmation before resume. Bounded wait/termination checks
require both process terminal confirmation and zero active Job processes.
Requesting termination alone never establishes cleanup or success. Handles and
attribute lists have RAII owners; abnormal OS failures remain Unknown.

Preparation and subsequent pins now require launcher source, executable and
workspace-manifest identities. Fixture source identity covers workspace
Cargo.toml/Cargo.lock and all launcher lifecycle source and its manifest. The
future numeric Job handle is excluded from pre-approval; the child checks the
runtime inherited handle and includes it only in the same-run prepared identity.

The child uses Toolhelp32 to project a unique current-process/parent relationship,
opens that parent with limited query/synchronization rights, requires an earlier
creation time and live state, and locks/hashes the actual queried parent image.
Environment strings only cross-check these observations. The parent proof and
image lock remain held through fixture setup. This is documented parent-image
binding, not cryptographic execution-flow or anti-administrator attestation.

Only the tool's Windows windows-sys feature list gains ToolHelp. Lock comparison
adds one local tool package and the service dev-dependency edge; existing external
package identities/checksums are unchanged. Service Windows normal/build output
before/after ToolHelp is byte-identical. Against the previous snapshot, replacing
only each exact workspace path prefix with `$WORKSPACE` also gives identical
normal/build output (SHA-256
`45e24b737f2b1c2af3fb9ff0f454410b5b7b40bfc29745f2e2047e810e5e3527`).
These are dependency-graph observations, not material or license clearance.

## Offline checks

Cargo 1.99.1, locked/offline, isolated target; no launcher or ignored test execution.

| Command (after `cargo +1.99.1`) | Result |
| --- | --- |
| `test --locked --offline -p nextfo-p01-owner-launcher --lib` | 15 passed, 0 failed |
| `test --locked --offline -p nextfo-service --lib phase_c::tests` | 9 passed, 0 failed |
| `test --locked --offline -p nextfo-service --lib windows::winhttp` | 31 passed, 0 failed, 3 ignored |
| `fmt --all -- --check` | exit 0 |
| `clippy --locked --offline -p nextfo-p01-owner-launcher -p nextfo-service --all-targets -- -D warnings` | completed successfully |
| `build --locked --offline -p nextfo-p01-owner-launcher -p nextfo-service --lib` | exit 0 |
| `build --locked --offline -p nextfo-p01-owner-launcher --bin nextfo-p01-owner-launcher` | exit 0; artifact not executed |

The 9 fixture tests are included in the 31 WinHTTP results: 46 distinct pure/fake
tests, not 55. Cases cover lifecycle ordering, inheritance/flags, assignment/resume,
timeout and unconfirmed termination, partial process creation, mandatory identity
pins, missing/duplicate parent rows, zero parent, time inversion and image mismatch.
Native functions were compiled, not called by these tests. A source-edit matcher
initially failed on formatted text before writing; its corrected matcher preserved
the intended change. A local lock-diff helper initially used an incorrect relative
base; it was corrected without modifying either lock. Neither was a runtime test.

## Remaining acceptance

Actual Windows Job, restricted inheritance, parent-image observations, descendant
cleanup and the ignored Phase C fixture remain **NOT_RUN**. Source/fake/compile
success does not make Phase C accepted or authorize execution. A separate fresh
source/artifact/owner/manifest review and explicit one-shot release are mandatory
before any native invocation. No release, installer or R2/R4 gate is cleared here.
