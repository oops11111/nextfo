# Selected MSI authoring source materials

## Plan and scope

This bundle preserves the named license/copyright materials for the exact 41-package
Windows x64 MSI authoring graph in `tools/msi-source-audit/active-packages.json`.
It copies only the 83 material entries belonging to those exact package
name/version/source/checksum identities from the reviewed source-material audit
artifact. Package feature selections come from the current active graph, not the
older artifact metadata. The artifact's audit lock and the current tool lock are
recorded separately; matching package identities do not assert lock-byte equality.

Deliverables are the original material bytes under package/version directories,
an [index](index.json) that maps each active identity and selected features to
source artifact entry, original source filename, source digest/length and
repository path, and a coverage note in the
[active-source report](../../docs/reports/release-r4-active-source-coverage.md).
A local [`.gitattributes`](.gitattributes) rule preserves the original material
bytes, including CRLF where present; the
index and this README remain LF text. These are repository source-material paths,
not recipient-facing package destinations. No source code, package archive,
build output, final NOTICE or installer payload is created by this bundle.

## Acceptance matrix

| ID | Check | Acceptance condition |
| --- | --- | --- |
| M1 | Selected graph binding | All 41 current active identities match source-material artifact records by name, version, source and checksum; features are copied from the current graph. |
| M2 | Material bytes | Each of the 83 selected source entries is copied without normalization and matches its recorded length and SHA-256. |
| M3 | License declarations | Original license expressions and all selected material records are preserved; no OR branch is selected and no compatibility/legal conclusion is made. |
| M4 | Scope | No inactive `serde_core`, audit-root record, CLI/Lua graph-only material or unrelated source is included. Historical reports remain intact. |
| M5 | Repository bytes | Git blob IDs computed from source-member bytes match the copied repository bytes; SHA-256 and lengths match the artifact records; `.gitattributes` prevents text conversion for copied materials. |
| M6 | Review | Index references resolve, repository paths are unique and safe, documentation is privacy/whitespace checked, and Root reviews the diff plus all required triggered CI before merge. |

## Verification and limits

Verification is mechanical: compare the current graph to the artifact by exact
package identity, hash each selected ZIP member, compare the copied repository
bytes and Git blob IDs, validate index links/paths/counts, and run whitespace
checks. The originals contain 20 CRLF sequences and no trailing ASCII spaces or
tabs; source-owned line endings are preserved without normalization and bound by
each indexed source digest/length. Authored index, README and coverage report are
checked separately for LF and whitespace. No Cargo,
package code, native executable, MSI authoring or installation is run for this
material-only stage.

The staged repository whitespace check reports warnings in two preserved source
files: CRLF in `generic-array-0.14.7/LICENSE` and an extra final blank line in
`crc32fast-1.5.6/LICENSE-APACHE`. Their source bytes remain unchanged. The authored
README, index, attributes and coverage report are checked clean; no global
configuration or whitespace-check suppression was used.

This is source-material availability and mapping for one authoring graph, not
license compatibility, legal clearance, final notice selection or proof that a
future MSI contains these files. The cfb/ICU generation, Deno port, flate2/Rust,
simdutf8 lineage and final tool/stub/payload gates remain separate and unresolved.
R2/R4 release acceptance remains HOLD.

## Results at the reviewed source snapshot

| ID | Result | Evidence |
| --- | --- | --- |
| M1 | PASS | The source artifact has 43 audit records; exact identity projection matched all 41 current active package rows. The two nonmatching audit records were excluded. Current active features and current graph/lock digests are recorded separately from the artifact audit lock. |
| M2 | PASS | 83 selected material entries (403,566 bytes) were read from the ZIP and copied byte-for-byte; each source ZIP member length and SHA-256 matched its audit row. |
| M3 | PASS, bounded | Original license expressions and all observed material rows are preserved. No OR branch is selected and no legal conclusion is made. |
| M4 | PASS | Only the 41 matched package identities are included; no inactive package, artifact root record, CLI/Lua-only source or unrelated material was copied. |
| M5 | PASS | Repository copies match source entry bytes and hashes; nested attributes preserve material bytes and keep the index/README as LF text. |
| M6 | PENDING | Root diff review and all required triggered CI are required before merge. |

The source artifact's audit lock SHA-256 differs from the current tool lock SHA-256;
these remain separately identified in the index and are not described as equal. The
index fields `audit_record_compiled_flag` and
`audit_record_license_compatibility_decided_flag` are audit-record flags only; they are not
treated as outcomes for the artifact-producing workflow. Exporter
ordinals were removed from repository filenames while the original source basenames and
artifact-entry names remain in the index. Material availability is accepted for this
collection only. Final notice composition, compatibility, source-lineage issues and
inclusion in an eventual MSI remain HOLD.
