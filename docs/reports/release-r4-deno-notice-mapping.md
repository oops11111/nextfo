# R4: bounded Deno notice mapping for embala-msi source

Date: 2026-12-11 (Perth). Scope: current `embala-msi` authoring-source notice
mapping only. This supplements, and does not rewrite, the historical lineage
record in [the four-lineage report](release-r4-four-lineage-followup.md).

## Current source and retained attribution

The reviewed current source is `hurricanehrndz/embala` commit
[`a9da335`](https://github.com/hurricanehrndz/embala/tree/a9da33563504e8b9848b8159d95e817aa5cb18d5),
package `embala-msi` 0.17.1. Each of the six library files below has the same
two-line header: it says portions were ported from Deno's `desktop.rs`, names
the Deno authors with 2018–2026 copyright, and identifies MIT. The exact file
blobs were fetched from that fixed source commit:

| Current file | Git blob | Header evidence |
| --- | --- | --- |
| [`lib.rs`](https://github.com/hurricanehrndz/embala/blob/a9da33563504e8b9848b8159d95e817aa5cb18d5/crates/embala-msi/src/lib.rs) | `d8538ead171a968f77fa631a37aca912a31bdf96` | Deno port, authors, copyright, MIT |
| [`cabinet.rs`](https://github.com/hurricanehrndz/embala/blob/a9da33563504e8b9848b8159d95e817aa5cb18d5/crates/embala-msi/src/cabinet.rs) | `6afa35b31db7ca14c317a7a0d4df006074904662` | Same retained header |
| [`guids.rs`](https://github.com/hurricanehrndz/embala/blob/a9da33563504e8b9848b8159d95e817aa5cb18d5/crates/embala-msi/src/guids.rs) | `c00f83deb0c551bb4b2148c7fa276629ff3922cf` | Same retained header |
| [`resort.rs`](https://github.com/hurricanehrndz/embala/blob/a9da33563504e8b9848b8159d95e817aa5cb18d5/crates/embala-msi/src/resort.rs) | `d71a473a115c77d56c737aef1fe0d4d3a249817a` | Same retained header |
| [`summary.rs`](https://github.com/hurricanehrndz/embala/blob/a9da33563504e8b9848b8159d95e817aa5cb18d5/crates/embala-msi/src/summary.rs) | `4514226c9febed8832e293d227678a7e5799775b` | Same retained header |
| [`tables.rs`](https://github.com/hurricanehrndz/embala/blob/a9da33563504e8b9848b8159d95e817aa5cb18d5/crates/embala-msi/src/tables.rs) | `7dbb496613fc40868397f8abd92f1c52d36b233d` | Same retained header |

For conservative source-side notice mapping, this review covers each whole file,
not a guessed set of copied lines. The headers establish Deno attribution for
portions; they do not establish exclusive authorship or the exact Deno snapshot
used. The exact historical import revision remains unknown and is not inferred
from the license-text source commit below. The existing embala/Carlos root MIT
material remains separately applicable to its own scope and is not replaced by
this Deno attribution.

## Full MIT text and evidence boundary

The complete unmodified MIT text is preserved at
[`licenses/deno-MIT.txt`](../../licenses/deno-MIT.txt). It was retrieved from
Deno [`1d0ea858`](https://github.com/denoland/deno/blob/1d0ea85880cbaff6ceb5dfc1cd7f8ad5c9921af5/LICENSE.md)
only as an authoritative text source; this is **not** asserted to be the
historical import revision. The retrieved file is 1,074 bytes, Git blob
`b641c75c0b04ccfddcb1145d2554ab49b6ca9411`, SHA-256
`f62497fffecc0852960c8d3e6934b9db86d16396e9b604072e923892cae3a588`. The text
contains the Deno authors' 2018–2026 copyright notice, permission grant, and
disclaimer. MIT requires those copyright and permission notices to accompany
copies or substantial portions; this mapping preserves them for the bounded
six-file source scope.

This closes the bounded **current source permission/notice mapping** for the
six identified embala library files, subject to Root review under the adopted
R4 evidence policy. It does not assert an exact historical Deno revision,
line-level import scope, legal opinion, final NOTICE selection, or that these
files/data are present in the generated MSI. Final payload membership and
recipient-facing delivery remain separate R4 gates. cfb/ICU, flate2/Rust, and
simdutf8 lineage reviews remain open; overall R4/R2 and release remain HOLD.

## Acceptance and verification

| ID | Acceptance item | Result/evidence |
| --- | --- | --- |
| D1 | License bytes match the fixed Deno license blob without editing. | PASS: fetched Git blob matches the repository copy; byte length, SHA-256, and Git blob are recorded above. |
| D2 | Current embala source identity and all six retained headers are bound. | PASS: each exact source file blob and its Deno/MIT attribution header is listed above. |
| D3 | Scope is conservative and does not invent exact imported lines or revision. | PASS: whole six files are mapped as authoring-source scope; import revision stays unknown. |
| D4 | License retrieval provenance is distinct from import provenance. | PASS: Deno `1d0ea858` is only the MIT text source. |
| D5 | Source notice mapping is distinct from package/payload delivery. | PASS: final MSI membership and recipient-facing delivery remain open. |
| D6 | Other components and overall release gates are unchanged. | PASS: three other lineage reviews and R2/R4 remain HOLD. |

Checks: exact-byte/hash/blob comparison; source-header and blob comparison;
relative-link, privacy, and whitespace review. No product tests, Cargo, build,
MSI authoring, or native execution were run for this documentation/material stage.
