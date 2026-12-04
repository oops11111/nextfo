# Audit-only MSI dependency resolution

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
