# Audit-only MSI dependency resolution

This isolated Cargo root is not a product dependency or installer prototype.
It pins embala-msi to upstream commit `a9da33563504e8b9848b8159d95e817aa5cb18d5`
with root default features disabled. Do not build or execute it.
The SHA-256 expansion pins `sha2=0.10.9`, default features off and `std` on.
Root reviewed its eight added Windows normal/build packages and original
materials in run 47144459827/artifact 15742939826; no prototype uses it yet.
The exact expanded lock SHA-256 is
`CF47F9974B5C22C2B1ED60B74320DA629E23E2BBE72652F9601FF512E867679A`.
Locked audit run 47147385076/artifact 15748760127 passed. Root verified the
committed lock/hash, all eight added license-material hashes and sha2/std with
no asm in the Windows tree. Final-head CI and review remain required to merge.

The dedicated CI runs only Cargo metadata/tree, not compilation or build scripts.
It filters the Windows x86_64 target, follows normal/build edges, and preserves
raw metadata, feature tree, generated lock, toolchain identity and original
license/NOTICE material. The committed audit-root lock is the exact expanded lock
from successful resolution run 47144459827, artifact 15742939826. Both metadata and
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
