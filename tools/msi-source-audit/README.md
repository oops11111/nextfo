# Audit-only MSI dependency resolution

## Committed CLI material-evidence integrity

Design decision (2026-12-06): the #228/#229 evidence JSON is a different
surface from the library-only Cargo graph below. Its fixed schemas have
215 registry packages (212 production, three dev-only), seven workspace
packages, 399 named materials, a 73-string lzma input array, and four zstd
file groups (25/38/2/7). `material-integrity.ps1` validates those actual fields;
it does not invent a package license graph or interpret license expressions.

Run with existing PowerShell 7/.NET only:

~~~powershell
./tools/msi-source-audit/check-material-integrity.ps1
./tools/msi-source-audit/test-material-integrity.ps1
~~~

The reader opens only four fixed files in `docs/reports`, requires strict
UTF-8/LF without BOM, and rejects reparse points along those repository paths.
No path supplied by JSON is opened. Package/archive URLs and exact VCS context
are checked as strings only: no network, Cargo, external package/source cache,
archive reads, process launch or generated output. The pure function checks
identity uniqueness, lock/observed digest equality, strict material-key lists
(no license excerpts), bounded declaration/observation fields, relative paths
without traversal/encoding ambiguity, production/dev-only membership,
workspace inheritance and zstd source/material cross-references. It compares
the zstd file's actual SHA against its inventory reference and the lzma file's
actual SHA against the reviewed canonical baseline. Source-file hashes are
validated structurally, not re-proven against unavailable source archives.

Fixtures mutate deep in-memory copies of the current schema-bearing evidence:
valid/key-reordered data, duplicate identities/paths, malformed or mismatched
hashes, source/URL mismatches, path traversal/absolute/encoded paths, missing or
wrong scope, workspace/VCS exceptions, text fields, byte types and zstd
cross-reference/count/feature drift. They never modify the evidence files.
The stable Windows audit job is in ordinary `ci.yml`, with no path filter or
change to existing Rust jobs/required-status settings. No new dependency or
product Cargo/lock edit is needed.

Acceptance is **data integrity only**. Equal recorded hashes do not establish
that an archive was independently fetched again, that all source grants apply,
that a final NOTICE is complete, or that an installer is safe/distributable.
R2/R4 material, artifact, license and release HOLDs remain. Deliberate reviewed
baseline/schema changes require corresponding checker/fixture review; do not
silently normalize missing fields or mark unknown evidence as cleared.

The fourth file, `release-r4-lua54-static-inputs.json`, binds the inventory
digest one-way and carries three fixed archive/VCS identities, runtime feature
selection, 32 Lua54 C inputs and 27 directory-context headers. The checker pins
its reviewed file digest and cross-checks package/manifests/root materials with
the existing inventory; header-context is not promoted to preprocessing proof.
Additional in-memory fixtures cover the Lua54/LuaJIT branch distinction,
source/package/VCS drift, path/duplicate errors, hash chains and text-field
rejection. No Lua code or build method is run by these scripts.

## Library-only Cargo audit root

This isolated Cargo root is not a product dependency or release installer.
It pins embala-msi to upstream commit `a9da33563504e8b9848b8159d95e817aa5cb18d5`
with root default features disabled. The source-audit workflow still never
compiles it. The separately authorized synthetic prototype workflow builds/tests
only this tool root on the reviewed Windows x64 graph; it never executes an MSI.
The SHA-256 expansion pins `sha2=0.10.9`, default features off and `std` on.
Root reviewed its eight added Windows normal/build packages and original
materials in run 47144459827/artifact 15742939826. The synthetic prototype now
uses that exact audited sha2=0.10.9 with default features off and std enabled.
The exact expanded lock SHA-256 is
`CF47F9974B5C22C2B1ED60B74320DA629E23E2BBE72652F9601FF512E867679A`.
Locked audit run 47147385076/artifact 15748760127 passed. Root verified the
committed lock/hash, all eight added license-material hashes and sha2/std with
no asm in the Windows tree. Final-head CI and review remain required to merge.
The prototype adds only direct-root cab/msi edges to that graph; its exact
Cargo-generated lock from run 47151407955/artifact 15750515056 has SHA-256
`5EFEAFFFEA3BF242879B3C9EB4237C43D7BDB6E417556FDCF3D387BA5322A71F`.
All package records except the audit root remain byte-for-byte TOML-equivalent;
the pre-compilation guard also checks all external selected features/checksums.

## Active graph versus legacy metadata projection

The release-graph guard now uses `active-packages.json`: Windows x64 `cargo tree`
normal/build package-and-feature union, uniquely mapped to metadata identities and
locked source/checksums. It currently records 41 external packages. The exact
formatter is `--prefix none --no-dedupe --format '{p}|{f}'`; every query records
Cargo/rustc, target/edge/format contract, lock and raw tree/metadata hashes.
`active-graph.ps1` rejects ambiguous identities, absent source qualifiers (except
the root), unknown format/features, duplicate feature tokens and incomplete text.
Repeated dependency entries merge only features actually printed by this tree.
Metadata enabled-node features and optional edges never decide active membership.

`expected-packages.json` remains byte-for-byte historical evidence (42 metadata
projection packages, SHA-256 `cdc198a2dd55649c479434fb1e3b86e0926ec66c1171b8b2182f5baf0f4357b5`);
it is NOT the release graph gate. Active comparison omits inactive serde_core
and the four syn features not printed by normal/build tree. This does not undo
historical license/material review or establish a final compiler unit graph.
Pure parser/comparator fixtures never run package code. Existing authorized
synthetic MSI CI retains its format/clippy/test steps and never installs MSI.
Source audit itself remains source-only. A graph match is not license clearance,
installer lifecycle acceptance or permission to distribute a final payload.

## Synthetic feasibility prototype

`prototype::synthetic_fixture()` accepts no payload/path/command parameters.
It creates exactly two known TXT files under its own fresh tool-target directory,
validates their fixed SHA-256/length/manifest, authors an MSI with service=None,
and removes exactly the approved four-row shortcut tuple after full-field guards.
The fixed tuple is bound to upstream a9da335's generated schema/identity; this is
not a general MSI editor. It retains the unused ProgramMenuFolder directory,
all file components and ARP properties, reopens the result, checks all table-row
differences, and decompresses the actual cabinet back to the exact fixture bytes.
No Start Menu shortcut or registry row remains. No MSI is installed or launched.

Exact direct `msi=0.11.1` and `cab=0.6.0` reuse existing audited packages/features.
`expected-packages.json` records the historical metadata projection from artifact
15742939826; it is preserved, not used as the active release gate. Prototype CI
compares the active tree-derived identities/checksums/features to
`active-packages.json` before compilation; mismatch stops the job.
Standard product CI remains unchanged. Linux prototype compilation is not part
of this Windows-only graph clearance; it could activate lock-only libc.

Owned cleanup deletes only tracked exact files and the empty self-created case
directory, never recursively. Unknown files or links retain evidence and fail.
Ancestor/symlink/reparse checks are explicit, but not an atomic handle-based
no-follow guarantee against a hostile concurrent writer. Windows reparse flag
refusal is pure-tested; native junction/symlink creation requiring privileges
is not attempted. This prototype is not guard-aware install/upgrade/uninstall,
crash recovery, signature, clean-VM or final package-format acceptance.

The dedicated CI runs only Cargo metadata/tree, not compilation or build scripts.
It filters the Windows x86_64 target, follows normal/build edges, and preserves
raw metadata, feature tree, generated lock, toolchain identity and original
license/NOTICE material. The committed audit-root lock is the exact direct-edge
update from successful prototype run 47151407955, artifact 15750515056. Both metadata and
tree require `--locked`; no product lock is changed. A workspace lock union
is not substituted for this evidence. Review tree/metadata feature unification,
host proc-macro/build dependencies and target predicates before declaring exactness.

`audit.json` records expressions/materials, not license compatibility. Missing
materials, unclear source/resource provenance or mismatched graphs remain HOLD.
Source files and build scripts can still contain additional notices/resources;
the copied root-level license files do not prove their absence. Review every
active source before any later prototype PR. No DLL/binary is downloaded or
published, no Lua/stub is selected intentionally, and no MSI is installed.
Before copying either enumerated or declared license material, the collector
rejects missing/outside paths and symlink/reparse files or package ancestors.
This check is not a handle-based atomic no-follow guarantee against a concurrently
hostile writer; the dedicated audit runner must not run untrusted build scripts.

This workflow requires ordinary CI source/index access. A resolution failure
preserves diagnostics; do not change TLS or substitute an installer to bypass it.
Product Cargo files, service/WFP behavior and live machines remain untouched.

## Embedded-font repository material gate (2026-12-08)

The existing Windows R4 integrity job also checks the committed font, material
and cmap bytes plus the two fixed `EMBEDDED_CJK` / `EMBEDDED_CJK_UNICODES` includes
in `crates/nextfo-ui/src/fonts.rs`. It uses fixed repository paths and rejects
missing/extra/case-different keys, wrong byte types, size/digest changes and
redirected/duplicate textual declarations. This is a source-text guard, not a
Rust parser or proof of the compiled executable. The reader refuses reparse components;
this is a repository audit, not an atomic filesystem trust guarantee.

| Repository asset basename | Bytes | SHA-256 (Git LF for text) |
| --- | --- | --- |
| noto-sans-cjk-sc-subset.ttf | 70848 | eb06229212c39b89e2fe10051aed7fe54f3f83a5963b3d4abae41aa489ba6834 |
| OFL-1.1-Noto-Sans-CJK.txt | 4301 | 6a73f9541c2de74158c0e7cf6b0a58ef774f5a780bf191f2d7ec9cc53efe2bf2 |
| subset-unicodes.txt | 3038 | 3371dbdc8297bc9bbbb844958da6b6089a4ac46464e54d01f80e86af954ba2da |

Run `pwsh -NoProfile -File tools/msi-source-audit/check-material-integrity.ps1`
and `pwsh -NoProfile -File tools/msi-source-audit/test-material-integrity.ps1`
from the repository root. New negative fixtures mutate only in-memory bytes,
keys and source text; no system fonts, font parsing/generation, Cargo, network,
product/native entry or artifact creation is involved. The text bytes are checked
without line-ending normalization; `.gitattributes` pins repository text to LF.

These constants bind current repository objects and their include relationships.
They do not prove the exact original upstream TTC version, independently validate
the cmap, establish full attribution/legal applicability, or bind a built EXE/MSI
to recipient-facing material delivery. The existing asset README remains the
subset/source statement. R2/R4 and final embedded/payload/notice gates remain HOLD;
no full license/source text is copied into this audit output.

## Supplemental notice-material byte gate (2026-12-11)

The same Windows integrity job also binds six fixed repository files: the Deno
and Rust Project MIT texts, the flate2 `BufReader` source notice, the simdutf8
and cfb source-attribution texts, and the Unicode 3.0 text associated with the
cfb table. The reader opens only those constant paths, rejects reparse
components, and checks exact byte lengths and SHA-256 values. It does not scan
the licenses directory or decide whether a notice is legally sufficient. The
reparse check is path-level and is not an atomic no-follow guarantee against a
concurrent writer.

The pure fixtures accept the six committed byte arrays and reject an in-memory
single-byte edit, truncation, missing/extra path, or case alias. They write no
files. These checks protect reviewed repository evidence from unnoticed edits;
they do not establish that these materials are in a final MSI or recipient
NOTICE, or provide license clearance or package acceptance.
