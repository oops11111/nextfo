# R4: Actions-only fixed CLI/setup graph attempt

## Plan and acceptance boundary

Dependencies: [R4a](release-r4a-msi-tool-surface.md), [fixed-source graph attempt](release-r4-cli-setup-graph-attempt.md) and [isolated local toolchain failure](release-r4-isolated-toolchain-preflight.md). Base main `942c237c9e459c5938a0bc02e30f71fa0a549ac2`. The [Windows-only workflow](../../.github/workflows/r4-cli-graphs.yml) triggers only for its own path and this report, on main pushes/PRs; ordinary required CI is unchanged.

Original #227 scope: fetch exact public embala `a9da33563504e8b9848b8159d95e817aa5cb18d5`, require its committed lock blob/bytes, install only official Rust 1.100.0 MSVC minimal host toolchain in isolated runner homes, then run six locked tree queries. Selections are `embala`, `embala-setup`, `embala-setup-runtime`, Windows x64, unchanged default features; each has `normal,build` and `normal,build,dev` views. No source/lock substitution, alternate toolchain, mirrors or retry route. Ordinary Cargo retrieval is limited by the unchanged upstream lock and original source manifests; no product dependencies change.

Original #227 deliverable: Actions artifact with command exits/logs, tool versions, six depth-prefixed package/source/feature outputs, canonical LF output SHA-256/size, lock before/after hashes and a completeness flag. Canonical graph outputs replace the runner workspace path with a stable placeholder; raw errors remain Actions evidence, not committed source. Any source/toolchain/service/lock failure stops the sequence and preserves the error. No graphs are claimed resolved until all six outputs and unchanged lock are independently reviewed.

Validation: local PowerShell AST syntax, relative links/privacy and whitespace checks; Actions supplies the actual graph evidence. There are no build/test/generator/script targets, stub/MSI/payload production, binary execution or installer/system operations in the graph job. Reading Cargo manifests/resolving trees does not execute build.rs or proc macros. Existing ordinary CI remains separately authorized and unchanged.

Current extension acceptance requires the original six MSVC views plus two exact stub-target views: all eight tree queries successful, with all 14 recorded commands exit 0, complete ledger and fixed lock identity at the evidence head cited below. Root must review the final workflow/report head and required CI separately. The original paragraphs above record the #227 execution contract; the subsequent evidence section records its extension, not a claim that the original authoring plan itself was an observed run. Full material/NOTICE applicability, generated stub/payload identity, installability and product integration remain unverified. **R2/R4 HOLD.**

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
job `146002773300`, at evidence-producing (earlier PR) head `4bbe7eceb6ba5f6964dac6859c487605df661cfd`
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

Thus all 57 registry identity records reuse the [existing checksum-bound table](release-r4-cli-source-material-facts.json);
no new package identity, recorded material set or license-ID delta was found. This does not imply every record contains a package-local material. This is coverage reuse, not a new
whole-source license clearance. Workspace root context is not package-local notice material.
The runtime's selected `mlua 0.12.2` has `lua54,vendored`; `mlua-sys 0.13.0`
has `lua-src,lua54,luajit-src,vendored`, without `luajit`. The existing
[Lua54 archive/source mapping](release-r4-lua54-static-inputs.json) supplies the Lua54 builder
branch and 32 C / 27 header-context facts. LuaJIT remains a build dependency, not the selected
native builder. Matching graph features do not attest compiler flags, preprocessing or linked bytes
for either architecture. No bzip2/lzma/zstd package occurs in these runtime closures.


### Separate MSI-library audit baseline: 10 identities overlap, 47 do not

The 57 runtime registry identities were also compared field-wise against
[`tools/msi-source-audit/expected-packages.json`](../../tools/msi-source-audit/expected-packages.json).
That 42-row file is the preserved **legacy MSI-tool metadata projection**, not the stub graph
or a license/material clearance list. Only 10 match name/version/source/checksum:
`cfg-if@1.0.5`, `flate2@1.1.11`, `proc-macro2@1.0.107`, `quote@1.0.47`, `rustversion@1.0.23`, `scopeguard@1.2.0`, `serde_core@1.0.229`, `syn@3.0.10`, `typenum@1.20.1`, `unicode-ident@1.0.27`.
Matching identity does not mean matching selected features or complete attribution.

The other **47 identities** are outside that legacy inventory:
- `autocfg@1.5.1`, `block-buffer@0.12.1`, `bstr@1.14.0`, `cc@1.11.3`, `const-oid@0.10.3`, `constant_time_eq@0.6.2`, `cpufeatures@0.3.1`.
- `crc32fast@1.5.5`, `crypto-common@0.2.2`, `digest@0.11.3`, `either@1.19.0`, `equivalent@1.0.3`, `find-msvc-tools@0.1.15`, `getrandom@0.4.3`.
- `hashbrown@0.17.1`, `hybrid-array@0.4.15`, `indexmap@2.14.2`, `itoa@1.0.19`, `libc@0.2.191`, `lock_api@0.4.14`, `lua-src@551.0.2`.
- `luajit-src@210.7.5+63c8f1a`, `memchr@2.8.3`, `mlua-sys@0.13.0`, `mlua@0.12.2`, `num-traits@0.2.19`, `parking_lot@0.12.5`, `parking_lot_core@0.9.12`.
- `pkg-config@0.3.34`, `rustc-hash@2.1.3`, `serde@1.0.229`, `serde_derive@1.0.229`, `serde_json@1.0.154`, `sha2@0.11.1`, `shlex@2.0.1`.
- `smallvec@1.16.6`, `syn@2.0.119`, `typed-path@0.13.0`, `which@8.0.6`, `windows-link@0.2.1`, `windows-sys@0.61.2`, `winsafe@0.0.28`.
- `zeroize@1.9.2`, `zeroize_derive@1.5.0`, `zip@9.9.0`, `zlib-rs@0.6.8`, `zmij@1.0.23`.

| Population | Existing evidence mapping | Still not proved |
| --- | --- | --- |
| All 57 registry identities, including the 47 above | #228 [CLI source/material report](release-r4-cli-source-material-facts.md) and its linked JSON: lock/observed archive digest, manifest declaration and available material paths/byte counts/SHA. Every selected checksum matched that table; no archive was reread in this stage. An identity row can have no observed package material, as mlua-sys does. | Whole-source attribution, actual object inclusion, final notice obligations and distribution permission. Presence of material is not legal clearance. |
| `mlua`, `lua-src`, `luajit-src` (3 of the 47) | Existing CLI material records and [Lua54 input mapping](release-r4-lua54-static-inputs.json), with source/notice scope distinctions. | GNU/gnullvm compiler/preprocessor/link outputs; LuaJIT remains a host dependency rather than selected native builder. |
| `mlua-sys@0.13.0` (1 of the 47) | MIT manifest declaration; inventory `materials=[]`. MIT LICENSE was observed at the exact VCS repository root, not as material inside this package archive. Lua54 mapping covers its selector/native inputs only. | Package license/NOTICE delivery remains HOLD; repository-root MIT context and Lua-source notices are separate and do not fill the archive's missing package material. |
| Remaining 43 outside-legacy identities | Existing per-package records in the CLI material JSON; same package/features as #227 MSVC runtime. | No new whole-source or build-tool notice audit was performed here. |
| 10 overlapping identities | Their CLI records plus applicable earlier MSI source evidence; existing flate2/Rust and Unicode/material limits remain. | The 42-row legacy inventory is neither the protected 41-row active MSI graph nor a stub-payload/material approval. |


**mlua-sys material exception:** `mlua-sys@0.13.0` has an MIT manifest declaration,
but its inventory `materials` array is empty: that archive inventory observed no independent
package license material. The previously linked same-commit repository-root MIT context is
separate evidence, not an archived package license/notice file. Lua54 mapping covers its build
selector/native inputs; it does not establish that mlua-sys's own license text or notice delivery
is complete. This package-specific **NOTICE/material HOLD remains**.

Consequently the 59-package equality closes only this exact-target graph comparison.
It does not close the 47-item difference against the MSI-library inventory or promote the
broader CLI material observations into a complete stub license/NOTICE audit.

### Acceptance boundary and next gate

The exact target graph-resolution evidence is complete at the cited audit head. No Cargo build,
build.rs/proc-macro execution, generator, `just stubs`, stub output or installer ran.
This job retains its already-authorized locked official source retrieval. The commands use
`cargo tree --locked`, **not `--offline`**, and actually downloaded locked public crates from
the official registry while resolving. Exact source/lock identity was checked; this is not
evidence that a cold local cache resolves offline. Local toolchain/download failures remain historical facts.

Actual cross-toolchain/CRT/unwind inputs and material applicability, generated stub hashes/signatures,
the independent icon permission gap, final payload/NOTICE and R2/R4 release acceptance remain **HOLD**.
There was no package/feature delta against the earlier MSVC runtime surface; this stage did
not perform a new whole-source incompatibility review. No legal clearance follows.
Next is a separately bounded tool-input/material or actual-output gate, not permission to build,
distribute or install. Root reviews the exact final diff and current-head required CI before merge.

### Current material availability (2026-12-11): `mlua-sys` root license text

The previously missing local copy of the root license text is now available as [`licenses/mlua-sys-MIT.txt`](../../licenses/mlua-sys-MIT.txt), with its exact source binding and byte hashes recorded in the [R4 `mlua-sys` material report](release-r4-mlua-sys-license-material.md). This closes only text-material availability for the inventoried `mlua-sys@0.13.0` source identity. Preserve the historical source-material inventory observation `materials=[]`: the crate archive is unchanged and still contains no observed package-local material. No source attribution, final NOTICE/payload inclusion, licensing applicability, legal clearance, build-output, installer, R2 or R4 release gate is thereby accepted; all remain HOLD until their own evidence is reviewed.
