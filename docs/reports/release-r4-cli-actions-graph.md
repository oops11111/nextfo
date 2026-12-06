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
feature sets and material deltas against the MSVC/Lua records. At the initial workflow-only commit the status was **pending
artifact review**; the evidence section below records the subsequent successful run. Validation requires successful commands,
unchanged lock and unambiguous source identities; failed source/toolchain/query or unknown/
incompatible material remains HOLD. Root reviews actual output and final report/head with
required CI before merge; a workflow-only change is not evidence acceptance.

## Exact setup-stub target graph evidence

Graph-only [run 47624496530](https://github.com/oops11111/nextfo/actions/runs/47624496530),
job `146002773300`, at PR head `4bbe7eceb6ba5f6964dac6859c487605df661cfd`
completed all 14 recorded commands with exit 0; `complete=true`.
Cargo was `1.100.0 (3acc79c0c 2026-11-05)`, rustc `1.100.0 (0ef1bc386 2026-11-09)`.
The workflow checked fixed commit and Cargo.lock Git blob
`780efeaf80d3c867dffbe785b32a49aec16d40f6`; lock SHA-256 before and after was
`bbe084eeea018f82c9006f48248bdeee344a35c94bab47807c23ed49066e2ed1`.

[Artifact 15976782318](https://github.com/oops11111/nextfo/actions/runs/47624496530/artifacts/15976782318)
is 59,996 bytes, published ZIP digest
`e5a625daa3e92273848dc97dca04eec96e64cccd23eafae01cbf2883e43bf104`.
Its bounded ledger was also read through the successful job's text log; no stub or product executable was downloaded.
Canonical means UTF-8/no BOM, LF and stable workspace placeholder, as implemented in the workflow;
raw logs remain separate artifact members.

| Target; package `embala-setup-runtime`, edges `normal,build`, unchanged defaults | Tree rows / unique packages | Registry / workspace | Canonical bytes / SHA-256 |
| --- | --- | --- | --- |
| `x86_64-pc-windows-gnu` | 117 / 59 | 57 / 2 | 4,420 / `5a583c42d0ce8a827257cd1c59ccb4ca087ae0eddd973f99290e1c408d273fde` |
| `aarch64-pc-windows-gnullvm` | 117 / 59 | 57 / 2 | 4,420 / `5a583c42d0ce8a827257cd1c59ccb4ca087ae0eddd973f99290e1c408d273fde` |

The commands append `--target <target> -p embala-setup-runtime -e normal,build --no-dedupe
--prefix depth --format '{p}|{f}'` to the same pinned Cargo tree invocation.
These are target-specific resolver facts, not an inference from MSVC or a request to install target std.
The ledger's original top-level target describes the six original MSVC views; the two new output
records explicitly carry their own target/package/edges/features fields.

### Identity, feature and material reconciliation

Each of the 59 name/version pairs maps uniquely to the fixed 262-entry lock inventory.
All 57 external identities have source `registry+https://github.com/rust-lang/crates.io-index`;
each lock checksum equals the existing material table's separate lock checksum and
observed archive SHA-256. The two source-null workspace identities are setup-runtime and
setup-overlay 0.17.1 at the fixed embala tree, with the previously recorded root MIT context.

Comparison parsed tree rows at each root boundary, treating `(proc-macro)` as an annotation,
then compared name/version/source/checksum fields and sorted feature sets rather than JSON
key order, duplicate traversal counts or whole log bytes. Both target sets equal the current
MSVC runtime view and the prior #227 runtime record: **zero added/removed packages and zero
feature-set changes**. Canonical logs can contain retrieval/status text, so package equivalence
is not inferred from an unrelated whole-log digest.

Thus all 57 registry material identities reuse the [existing checksum-bound table](release-r4-cli-source-material-facts.json);
no new package/material or license-ID delta was found. This is coverage reuse, not a new
whole-source license clearance. Workspace root context is not package-local notice material.
The runtime's selected `mlua 0.12.2` has `lua54,vendored`; `mlua-sys 0.13.0`
has `lua-src,lua54,luajit-src,vendored`, without `luajit`. The existing
[Lua54 archive/source mapping](release-r4-lua54-static-inputs.json) supplies the Lua54 builder
branch and 32 C / 27 header-context facts. LuaJIT remains a build dependency, not the selected
native builder. Matching graph features do not attest compiler flags, preprocessing or linked bytes
for either architecture. No bzip2/lzma/zstd package occurs in these runtime closures.

### Acceptance boundary and next gate

The exact target graph-resolution evidence is complete at the cited audit head. No Cargo build,
build.rs/proc-macro execution, generator, `just stubs`, stub output or installer ran.
This job retains its already-authorized locked official source retrieval; it is not evidence
that a cold local cache resolves offline. Local toolchain/download failures remain historical facts.

Actual cross-toolchain/CRT/unwind inputs and material applicability, generated stub hashes/signatures,
the independent icon permission gap, final payload/NOTICE and R2/R4 release acceptance remain **HOLD**.
No incompatible new selected package was identified; no legal clearance follows.
Next is a separately bounded tool-input/material or actual-output gate, not permission to build,
distribute or install. Root reviews the exact final diff and current-head required CI before merge.
