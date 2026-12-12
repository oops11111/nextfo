# Patched sidecar: offline license-material availability candidate

Base: Nextfo `a3529fa56d4821b818e2bf925a25a10f68d741e5` (2026-12-04).
Dependency: the published Windows x64 selected graph, canonical SHA-256
`96cb72e3944bd9c611f7427704c789115daae74dc3b5534e131b816e84bb572a`.
This inventory is availability/identity evidence, not legal clearance, a final
NOTICE, final payload inventory or release authorization. **R2/R4 remain HOLD.**

## Inputs and method

All 505 graph entries were considered: 494 registry, seven Git and four fixed
upstream-workspace packages. The graph was rechecked at the fixed main.
Registry cache archives were read only after their full SHA-256 matched the
graph checksum. No package was downloaded. Git materials were read from exact
commit/tree/blob objects using the graph's complete commit identity, rather
than trusting mutable checkout contents. Workspace source was compared against
the original fixed upstream archive and every authorized patch change;
that full file comparison passed. None of the user source snapshots changed.

Only standard-library audit code and read-only Git object commands were used;
no Cargo/build/test/generator/proc-macro/crate or product execution occurred.
The audit script is private; no third-party source or license text is copied
into this candidate.

Candidate names: LICENSE/LICENCE/COPYING/COPYRIGHT/NOTICE/AUTHORS/PATENTS/
UNLICENSE (including dot/hyphen/underscore suffixes), APACHE/MIT, plus the
declared license_file. Nested paths are included. Package materials and
repository-root context are labeled separately; a repository-root license is
not automatically a grant for every package. Unsafe/outside paths, links,
nonregular entries or materials over 2 MiB are not followed/read as a license.
The cap is an audit read bound, not a product policy. This filename inventory
does not discover every inline notice, generated-data attribution or renamed
license material.

## Observed availability and gaps

| State | Packages |
| --- | --- |
| Identity verified; named materials present | 494 |
| Identity verified; materials partial | 1 |
| Identity verified; no candidate-name material found | 10 |

913 material entries have relative names and SHA-256; all 505 package identities
were bound, with no missing/checksum-mismatched archive recorded in this run.
No named material was found for boring-noise 0.1.0, delegate 0.13.5,
etherparse 0.21.0, pageant 0.2.5, public-suffix 0.1.3, russh-cryptovec 0.61.0,
russh-util 0.52.0, russh 0.61.1, tonic-prost 0.14.6 and trait-variant 0.1.2.
This means only that the bounded naming scan found none; it is not an assertion
that these packages are unlicensed or incompatible.

Rustls 0.23.45 is partial: three named license paths are Git symlink/nonregular
entries and were rejected instead of followed. The rejected paths are explicitly package-scoped rustls/LICENSE-* symlinks;
the same-named repository-root LICENSE-* entries are separate regular files
and are inventoried only as repository-root context. They are not equivalent
package-file observations. No link target was followed or treated as a verified
package license; the exact
commit-bound safe target/material mapping is a later gate.

## Candidate identity and acceptance limits

The proposed JSON is UTF-8/LF without BOM, 457537 bytes, SHA-256
`ac34a18efde956333b1e3984eb22f06ef11e7f448f8fc32598c8cc9c68f04e7d`.
It contains package identities, status, material relative path/scope/size/hash,
and explicit issues; no local paths, raw metadata, license bodies or source.
Earlier private draft classified the rustls package as present despite its
rejected paths; v2 explicitly labels it partial. The private draft is retained.

Checks: graph digest, archive checksums, Git commit/blob ownership, workspace
archive/patch comparison, package uniqueness, inventory counts, path/privacy
and whitespace. Material existence and hashes do not establish rights,
compatibility, complete notices or whether an item ships in the final package.
This is the 505-package patched-sidecar graph, not the 42-package MSI tool graph.

Next gates are exact material review and resolution of the ten empty-name
inventories and rustls link mapping, then applicable notices/source lineage and
actual payload binding. Existing TUN/Wintun/lineage and release gates remain.
Root must review this candidate before any commit/PR; this document records no
runtime, installation, product change or final NOTICE.

## Current sidecar source/notice crosswalk (2026-12-12)

The current selected Windows x64 sidecar normal/build graph now has a separate 505-identity source and notice crosswalk: [machine-readable record](../../patches/clash-rs/audit/windows-x64-tun-git-material-crosswalk.json) and [bounded-scope report](release-r4-sidecar-current-notice-mapping.md). This additive record keeps recipient payload binding `NOT_BOUND`; it does not alter this historical availability inventory or the MSI authoring index. Exact source materials and selected license texts are retained in the sidecar pool, but final NOTICE placement, payload membership, signing, installation and release acceptance remain open gates.
