# R4: Actions-only fixed CLI/setup graph attempt

## Plan and acceptance boundary

Dependencies: [R4a](release-r4a-msi-tool-surface.md), [fixed-source graph attempt](release-r4-cli-setup-graph-attempt.md) and [isolated local toolchain failure](release-r4-isolated-toolchain-preflight.md). Base main `942c237c9e459c5938a0bc02e30f71fa0a549ac2`. The [Windows-only workflow](../../.github/workflows/r4-cli-graphs.yml) triggers only for its own path and this report, on main pushes/PRs; ordinary required CI is unchanged.

Scope: fetch exact public embala `a9da33563504e8b9848b8159d95e817aa5cb18d5`, require its committed lock blob/bytes, install only official Rust 1.100.0 MSVC minimal host toolchain in isolated runner homes, then run six locked tree queries. Selections are `embala`, `embala-setup`, `embala-setup-runtime`, Windows x64, unchanged default features; each has `normal,build` and `normal,build,dev` views. No source/lock substitution, alternate toolchain, mirrors or retry route. Ordinary Cargo retrieval is limited by the unchanged upstream lock and original source manifests; no product dependencies change.

Deliverable: Actions artifact with command exits/logs, tool versions, six depth-prefixed package/source/feature outputs, canonical LF output SHA-256/size, lock before/after hashes and a completeness flag. Canonical graph outputs replace the runner workspace path with a stable placeholder; raw errors remain Actions evidence, not committed source. Any source/toolchain/service/lock failure stops the sequence and preserves the error. No graphs are claimed resolved until all six outputs and unchanged lock are independently reviewed.

Validation: local PowerShell AST syntax, relative links/privacy and whitespace checks; Actions supplies the actual graph evidence. There are no build/test/generator/script targets, stub/MSI/payload production, binary execution or installer/system operations in the graph job. Reading Cargo manifests/resolving trees does not execute build.rs or proc macros. Existing ordinary CI remains separately authorized and unchanged.

Acceptance requires Root review of exact workflow/head, all six successful query exits, complete ledger and fixed lock identity, plus required CI. Full material/NOTICE applicability, generated stub/payload identity, installability and product integration remain unverified. **R2/R4 HOLD.** At authoring time this is an execution contract, not a successful graph-resolution report; results may be added only after complete outputs.

## Follow-up: exact setup-stub target graph plan

Dependencies: [fixed producer map](release-r4-setup-stub-static-binding.md), the existing
MSVC graph/material and Lua54 records, and unchanged embala `a9da33563504e8b9848b8159d95e817aa5cb18d5`.
Scope: append only setup-runtime `normal,build` tree queries with unchanged default features
for `x86_64-pc-windows-gnu` and `aarch64-pc-windows-gnullvm` in the same isolated audit job.
The existing fixed source fetch, exact Rust 1.100.0 host toolchain and lock blob/SHA checks
remain mandatory. This extends the existing graph-only retrieval boundary; no build,
`just stubs`, generator, installer, stub binary creation/execution or product dependency change.

Deliverable after successful CI: target-labeled canonical outputs/hashes, exact package/source/
feature sets and material deltas against the MSVC/Lua records. Current status is **pending
artifact review**, not resolved target evidence. Validation requires successful commands,
unchanged lock and unambiguous source identities; failed source/toolchain/query or unknown/
incompatible material remains HOLD. Root reviews actual output and final report/head with
required CI before merge; a workflow-only change is not evidence acceptance.
