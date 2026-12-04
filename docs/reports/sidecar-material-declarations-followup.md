# Sidecar material gaps: declaration and Git-link follow-up

Base: `d06e72e46ded3fc873ad1fcdefde46ec8b5f809d`; 2026-12-04.
Scope is exactly the prior ten no-name packages and rustls package links.
The fixed graph SHA-256 remains
`96cb72e3944bd9c611f7427704c789115daae74dc3b5534e131b816e84bb572a`;
prior inventory is 457537 bytes, SHA-256
`ac34a18efde956333b1e3984eb22f06ef11e7f448f8fc32598c8cc9c68f04e7d`.
Registry bytes were rechecked against their fixed checksum; Git documents and
links were read only as exact commit/tree/blob objects, not mutable source files.

## Findings before changing the inventory

| Packages | Bounded evidence | Remaining gap |
| --- | --- | --- |
| boring-noise 0.1.0 | Manifest BSD-3-Clause; no package README found in the reviewed root | No named full license/copyright material; declaration alone is not clearance |
| delegate 0.13.5, etherparse 0.21.0, public-suffix 0.1.3, trait-variant 0.1.2 | Manifest and packaged README explicitly state MIT/Apache choices | README references do not supply missing full license/copyright material |
| pageant 0.2.5, russh-cryptovec 0.61.0, russh-util 0.52.0, russh 0.61.1 | Manifest Apache-2.0; russh README read, no additional explicit license statement identified there | Existing package declarations do not establish original materials/notice completeness |
| tonic-prost 0.14.6 | Manifest MIT; packaged README read, no explicit license statement identified there | Same material gap; no incompatibility finding |
| rustls 0.23.45 | Manifest Apache-2.0 OR ISC OR MIT; package symlink blobs bind three regular root targets in the same exact commit | Safe material access is established, not rights clearance or complete notices |

None of these eleven manifests declares license_file. For the registry packages,
both normalized Cargo.toml and available Cargo.toml.orig were recorded; workspace
inheritance in an original manifest is not interpreted as missing normalized
metadata. The four README license choices remain declarations, not replacement
license bodies. No remote repository was contacted to fill a missing material.

## Rustls: package links and root targets are different evidence

At fixed commit `63d10d50f2308478f366f14f9f81e378f5911e3c`,
the package's three LICENSE-* entries are mode 120000 link blobs. Only their
target text was read; each relative target normalized inside the same Git tree
to the corresponding repository-root regular blob (mode 100644).
The JSON records source scope/path/blob and target scope/path/blob/SHA-256.
No filesystem link was followed, and no link chain, absolute target or
out-of-tree target was accepted. Same-name root materials remain explicitly
repository-root context, not silently relabeled package files. The manifest's
parent README reference was likewise bound to the root README Git blob as
context, not as a declared package license_file.

## Candidate and acceptance boundary

The updated JSON is UTF-8/LF without BOM, 475792 bytes, SHA-256
`dab7e64b0efd627b7ade4352ec2b17d6461d8c0d1682db396c17df2c55b48081`.
Original 505 identities, statuses, 913 material entries and issues are retained
unchanged; declaration_followup is attached only to these eleven packages,
plus a bounded top-level summary. Prior 494 present / one partial / ten no-name
counts remain the original filename-scan result, not a new authorization verdict.

Validation includes fixed source identities, document hashes, exact Git target
kind/containment, unchanged baseline entries, package uniqueness, relative
evidence/privacy and whitespace checks. An initial private console print hit
a character-encoding error after all facts were saved; UTF-8 output corrected
the diagnostic presentation, not source or results. No Cargo/build/test/crate,
download, upstream contact, product/lock change or dirty-worktree edit occurred.

Only declaration and safe-material binding gaps are narrowed. Full applicable
copyright/permission/notice mapping and third-party source provenance still
require review. **R2/R4 remain HOLD; no final NOTICE or release clearance.**
